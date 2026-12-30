//! 一次配对一个队列。后台只运行明确授权的结构化操作，窗口权限只在本次配对生效。
use crate::{
    activity::{Journal, Outcome},
    common::random_u64,
    desktop::{Action, Catalog, Target},
    powershell,
    workspace::{Workspace, index::Index, search::Search},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "tool", content = "input", deny_unknown_fields)]
pub enum Task {
    FileSearch(Search),
    PowerShell(powershell::Request),
    ProjectStats(Index),
}
impl Task {
    pub fn valid(&self) -> bool {
        match self {
            Self::FileSearch(s) => s.valid(),
            Self::PowerShell(p) => p.valid(),
            Self::ProjectStats(i) => i.valid(),
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::FileSearch(_) => "后台搜索",
            Self::PowerShell(c) => c.command.label(),
            Self::ProjectStats(_) => "项目统计",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub task_id: String,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
    pub include_result: Option<bool>,
}
pub fn valid_id(id: &str) -> bool {
    id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[path = "jobs/group.rs"]
mod group;
#[path = "jobs/window.rs"]
mod window;
use group::Group;
pub(crate) use window::{WINDOW_POLICY, WindowRights};
#[derive(Default)]
struct State {
    jobs: VecDeque<Job>,
    last_request: Option<Instant>,
    controls: Option<(String, Catalog)>,
    window_scope: Option<Group>,
    decided: bool,
    last_locate: Option<Instant>,
}
#[derive(Default, Clone)]
pub struct Queue(Arc<Mutex<State>>);
const NOT_FOUND: &str = "本次配对没有该任务，可能已过期或被清理。";
const KEEP: usize = 12;
const LOG_LIMIT: usize = 128;
const LIFETIME: Duration = Duration::from_secs(300);
pub const WINDOW_LIFETIME: Duration = Duration::from_secs(60);

struct Job {
    id: String,
    label: &'static str,
    start: Instant,
    done: Option<Instant>,
    state: &'static str,
    log: Vec<Value>,
    result: Option<Result<Value, String>>,
    cancel: Arc<AtomicBool>,
    window: bool,
    window_id: Option<String>,
}
impl Job {
    fn lifetime(&self) -> Duration {
        if self.window {
            WINDOW_LIFETIME
        } else {
            LIFETIME
        }
    }
    fn info(&self) -> Value {
        let expires = self
            .done
            .map(|done| self.lifetime().saturating_sub(done.elapsed()).as_millis());
        let duration = self
            .done
            .unwrap_or_else(Instant::now)
            .duration_since(self.start);
        json!({"task_id":self.id,"operation":self.label,"state":self.state,
               "duration_ms":duration.as_millis(),"expires_in_ms":expires,"finished":self.done.is_some(),"log_count":self.log.len(),"latest":self.log.last().map(|v|&v["text"]),
               "exit_code":match self.state{"completed"=>Some(0),"failed"=>Some(1),_=>None}})
    }
    fn event(&mut self, msg: &str) {
        if self.log.len() < LOG_LIMIT {
            self.log
                .push(json!({"at_ms":self.start.elapsed().as_millis(),"text":msg}));
        }
    }
    fn request_stop(&mut self) {
        if self.done.is_none() && !self.cancel.swap(true, Ordering::AcqRel) {
            self.state = "cancelling";
            self.event("正在取消");
        }
    }
}
impl State {
    fn close_window(&mut self) -> bool {
        self.close_window_except(None)
    }
    // 窗口发生变化时撤销权限，保留最后一个操作的完成或失败状态，避免误报为取消。
    fn close_window_except(&mut self, last: Option<&str>) -> bool {
        self.decided = true;
        let active = self.window_scope.take().is_some();
        self.controls = None;
        for job in self
            .jobs
            .iter_mut()
            .filter(|j| j.window && Some(j.id.as_str()) != last)
        {
            job.request_stop();
            job.result = None;
        }
        self.jobs.retain(|j| !j.window || j.done.is_none());
        active
    }
    fn expire(&mut self) {
        if self
            .controls
            .as_ref()
            .is_some_and(|(_, catalog)| catalog.expired())
        {
            self.controls = None;
        }
        self.jobs
            .retain(|j| j.done.is_none_or(|t| t.elapsed() < j.lifetime()));
    }
}
type Output = Result<Value, String>;
enum Work {
    Project(Workspace, Task),
    Window(Target, Action, Option<String>),
}
impl Queue {
    // 仅被控端完成配对时传入。未选择任一项也是有效的拒绝决定。
    pub(crate) fn bind_window(
        &self,
        target: &crate::desktop::Selection,
        rights: WindowRights,
    ) -> bool {
        let mut s = self.0.lock().unwrap();
        if s.decided || !s.jobs.is_empty() {
            return false;
        }
        s.decided = true;
        s.window_scope = Group::new(target, rights);
        s.window_scope.is_some()
    }
    pub(crate) fn window_rights(&self) -> WindowRights {
        self.0
            .lock()
            .unwrap()
            .window_scope
            .as_ref()
            .map(|g| g.rights)
            .unwrap_or_default()
    }
    pub(crate) fn close_window(&self) -> bool {
        self.0.lock().unwrap().close_window()
    }
    pub fn revoke(&self) {
        self.0.lock().unwrap().close_window();
        self.pause()
    }
    pub(crate) fn pause(&self) {
        let mut s = self.0.lock().unwrap();
        s.controls = None;
        for job in &mut s.jobs {
            job.request_stop();
            if job.window {
                job.result = None
            }
        }
        s.jobs.retain(|j| !j.window || j.done.is_none());
    }
    pub fn list(&self) -> Value {
        let mut s = self.0.lock().unwrap();
        s.expire();
        json!({"jobs":s.jobs.iter().map(Job::info).collect::<Vec<_>>(),"max_jobs":KEEP})
    }
    pub fn result(&self, q: &Query) -> Output {
        let mut s = self.0.lock().unwrap();
        s.expire();
        let job = s.jobs.iter().find(|j| j.id == q.task_id).ok_or(NOT_FOUND)?;
        let mut answer = job.info();
        let start = q.offset.unwrap_or(0).min(job.log.len());
        let end = (start + q.limit.unwrap_or(25).min(50)).min(job.log.len());
        answer["log"] = json!(&job.log[start..end]);
        answer["nextOffset"] = json!((end < job.log.len()).then_some(end));
        if q.include_result.unwrap_or(true)
            && let Some(result) = &job.result
        {
            match result {
                Ok(data) => {
                    let mut view = data.clone();
                    // 任务结果保留期和可操作编号的有效期不同。历史结果不能重新提供可用编号。
                    if job.window && data.get("actionable_count").is_some() {
                        let remaining = s
                            .controls
                            .as_ref()
                            .filter(|(id, _)| *id == job.id)
                            .map_or(0, |(_, catalog)| catalog.remaining_ms());
                        view["expires_in_ms"] = json!(remaining);
                        if remaining == 0 {
                            view["actionable_count"] = json!(0);
                            if let Some(controls) = view["controls"].as_array_mut() {
                                for row in controls.iter_mut().filter_map(Value::as_object_mut) {
                                    row.remove("control_id");
                                    row.remove("actions");
                                }
                            }
                        }
                    }
                    answer["result"] = view;
                }
                Err(msg) => answer["error"] = json!(msg),
            }
        }
        Ok(answer)
    }
    pub fn cancel(&self, id: &str) -> Output {
        let mut s = self.0.lock().unwrap();
        s.expire();
        let job = s.jobs.iter_mut().find(|j| j.id == id).ok_or(NOT_FOUND)?;
        job.request_stop();
        Ok(job.info())
    }
    pub fn start(
        &self,
        ws: &Workspace,
        task: Task,
        journal: &Journal,
        revoked: &dyn Fn() -> bool,
    ) -> Output {
        if !task.valid() || matches!(task, Task::PowerShell(_)) && !ws.access.powershell {
            return Err("请核对本次项目权限和后台任务的参数。".into());
        }
        self.spawn(Work::Project(ws.clone(), task), journal, revoked)
    }
    fn spawn(&self, work: Work, journal: &Journal, revoked: &dyn Fn() -> bool) -> Output {
        let id = format!("{:016x}", random_u64().map_err(|_| "无法创建任务。")?);
        let mut s = self.0.lock().unwrap();
        s.expire();
        if revoked() {
            return Err("本次协作已暂停或结束。".into());
        }
        if s.jobs.iter().any(|j| j.done.is_none() || j.id == id) {
            return Err("已有后台任务，请通过 CommandJobs 核对，完成或取消后再试。".into());
        }
        let mut selected = None;
        let mut rights = WindowRights::default();
        let mut window_id = None;
        let window = matches!(&work, Work::Window(..));
        let label = match &work {
            Work::Project(_, task) => task.label(),
            Work::Window(target, action, control_id) => {
                let group = s
                    .window_scope
                    .as_ref()
                    .filter(|g| g.contains(target))
                    .ok_or("此窗口未在本次配对中获准。")?;
                rights = group.rights.for_target(target);
                window_id = group.id_for(target);
                let locate = matches!(*action, Action::Locate | Action::MovePointer);
                if action.is_bound() {
                    let token = control_id.as_deref().ok_or("缺少控件编号。")?;
                    let available = s
                        .controls
                        .as_ref()
                        .map(|(_, catalog)| catalog)
                        .ok_or("没有可用的控件编号。")?;
                    selected = Some(available.find(target, token, *action)?);
                }
                rights.permission(*action, selected.as_ref(), target.browser_search())?;
                if locate
                    && s.last_locate
                        .is_some_and(|at| at.elapsed() < Duration::from_secs(3))
                {
                    return Err("定位请求过于频繁。".into());
                }
                // 刚获准的一次识别只可接一个对应动作。其他请求仍然限频。
                if !action.is_bound()
                    && s.last_request
                        .is_some_and(|time| time.elapsed() < Duration::from_secs(3))
                {
                    return Err("窗口请求过于频繁。".into());
                }
                if !matches!(
                    action,
                    Action::Locate
                        | Action::Screenshot
                        | Action::Window(crate::desktop::WindowAction::Info)
                ) {
                    s.controls = None;
                }
                if locate {
                    s.last_locate = Some(Instant::now())
                } else {
                    s.last_request = Some(Instant::now())
                }
                action.label()
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let mut job = Job {
            id: id.clone(),
            label,
            start: Instant::now(),
            done: None,
            state: "running",
            log: vec![],
            result: None,
            cancel: cancel.clone(),
            window,
            window_id: window_id.clone(),
        };
        job.event(if window {
            "沿用本次连接已选择的窗口权限"
        } else {
            "后台任务已开始"
        });
        let reply = job.info();
        s.jobs.push_front(job);
        s.jobs.truncate(KEEP);
        let copy = self.clone();
        let log = journal.clone();
        let spawn = thread::Builder::new()
            .name("mcp-task".into())
            .spawn(move || {
                let cancelled = || cancel.load(Ordering::Acquire);
                let report = |line: String| {
                    let mut state = copy.0.lock().unwrap();
                    if let Some(j) = state.jobs.iter_mut().find(|j| j.id == id)
                        && !cancelled()
                    {
                        j.event(&line)
                    }
                };
                let mut controls = None;
                let result = (|| {
                    if cancelled() {
                        return Err("已取消".into());
                    }
                    match work {
                        Work::Window(target, action, _) => {
                            let (mut data, fresh) =
                                target.perform(action, selected, cancel.clone())?;
                            if let Some(key) = &window_id {
                                data["window_id"] = json!(key);
                            }
                            if action == Action::Snapshot {
                                rights.filter_snapshot(&mut data);
                                if data["actionable_count"].as_u64().unwrap_or(0) > 0 {
                                    controls = fresh;
                                }
                            }
                            Ok(data)
                        }
                        Work::Project(ws, task) => match task {
                            Task::FileSearch(p) => p.run_until(&ws, &cancelled),
                            Task::PowerShell(p) => p.run(&ws, &cancelled),
                            Task::ProjectStats(p) => p.run(&ws, &cancelled, &report),
                        },
                    }
                })();
                let mut state = copy.0.lock().unwrap();
                state.expire();
                if window
                    && match &result {
                        Ok(view) => view.get("needs_reselect").is_some_and(|v| v == true),
                        Err(msg) => msg == crate::desktop::GONE,
                    }
                    && let Some(key) = window_id.as_deref()
                {
                    state.controls = None;
                    state
                        .jobs
                        .retain(|j| j.id == id || j.window_id.as_deref() != Some(key));
                    if state.window_scope.as_mut().is_some_and(|g| g.forget(key)) {
                        state.close_window_except(Some(&id));
                    }
                }
                if result.is_ok() && !cancelled() && controls.is_some() {
                    state.controls = controls.map(|catalog| (id.clone(), catalog));
                }
                if let Some(j) = state.jobs.iter_mut().find(|j| j.id == id) {
                    j.done = Some(Instant::now());
                    let outcome = if cancelled() {
                        j.state = "cancelled";
                        j.event("已取消，未保留结果");
                        Outcome::Blocked
                    } else {
                        let outcome = Outcome::from_result(&result);
                        j.state = if result.is_ok() {
                            "completed"
                        } else {
                            "failed"
                        };
                        j.event(match j.state {
                            "completed" => "任务已完成",
                            _ => "任务未完成",
                        });
                        j.result = Some(result);
                        outcome
                    };
                    log.record(label, outcome)
                }
            });
        if spawn.is_err() {
            s.jobs.pop_front();
            return Err("本机没有可用的后台任务线程。".into());
        }
        Ok(reply)
    }
}

#[cfg(test)]
#[path = "jobs/permission_tests.rs"]
mod permission_tests;
