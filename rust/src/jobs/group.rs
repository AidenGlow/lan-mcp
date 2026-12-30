//! 仅按配对时已经固定的编号找目标。不依赖当前前台窗口，不接受进程、句柄或查询条件。
use super::*;
use crate::desktop::{Builtin, Selection};

struct Entry {
    id: String,
    slot: usize,
    target: Target,
}
pub(super) struct Group {
    pub(super) rights: WindowRights,
    multiple: bool,
    items: Vec<Entry>,
}
impl Group {
    pub(super) fn new(selected: &Selection, rights: WindowRights) -> Option<Self> {
        let rights = rights.for_selection(selected);
        let mut items = Vec::<Entry>::new();
        for (index, t) in selected.items().iter().enumerate() {
            if !rights.for_target(t).has_windows() {
                continue;
            }
            let id = format!("{:016x}", random_u64().ok()?);
            if items
                .iter()
                .any(|row| row.id == id || row.target.same_window(t))
            {
                return None;
            }
            items.push(Entry {
                id,
                slot: index + 1,
                target: t.clone(),
            });
        }
        Some(Self {
            rights,
            multiple: selected.items().len() > 1,
            items,
        })
    }
    pub(super) fn contains(&self, t: &Target) -> bool {
        self.items.iter().any(|row| &row.target == t)
    }
    pub(super) fn id_for(&self, t: &Target) -> Option<String> {
        self.items
            .iter()
            .find(|row| &row.target == t)
            .map(|row| row.id.clone())
    }
    fn by_id(&self, id: Option<&str>) -> Result<&Target, String> {
        match id {
            None if self.multiple => {
                return Err(
                    "本次共享了多个窗口。请先用 SharedWindows 核对清单，并传入 window_id。".into(),
                );
            }
            None => self.items.first().map(|item| &item.target),
            Some(id) => self
                .items
                .iter()
                .find(|row| row.id == id)
                .map(|row| &row.target),
        }
        .ok_or_else(|| "窗口编号无效、已失效或不属于本次共享。".into())
    }
    pub(super) fn forget(&mut self, id: &str) -> bool {
        self.items.retain(|row| row.id != id);
        self.items.is_empty()
    }
    fn list(&self) -> Value {
        let windows = self
            .items
            .iter()
            .map(|row| {
                let r = self.rights.for_target(&row.target);
                json!({"window_id":row.id,"number":row.slot,"app":row.target.app_name(),
                "inspect":r.inspect,"controls":r.controls,"pointer":r.pointer,"text":r.text,
                "web_search":r.controls && row.target.browser_search(),
                "screenshot":r.screenshot,"manage_window":r.manage_window})
            })
            .collect::<Vec<_>>();
        json!({"windows":windows,"requires_window_id":self.multiple,"scope":"paired_windows"})
    }
}

impl Queue {
    pub(crate) fn shared_windows(&self) -> Output {
        let s = self.0.lock().unwrap();
        let group = s
            .window_scope
            .as_ref()
            .filter(|g| !g.items.is_empty())
            .ok_or("本次未授权共享窗口。")?;
        Ok(group.list())
    }
    pub(crate) fn open_app(&self, app: Builtin, cancelled: &dyn Fn() -> bool) -> Output {
        let mut s = self.0.lock().unwrap();
        if !s
            .window_scope
            .as_ref()
            .is_some_and(|g| g.rights.can_open(app))
            || cancelled()
        {
            return Err("本次配对未允许打开此应用。".into());
        }
        if s.jobs.iter().any(|j| j.done.is_none())
            || s.last_request
                .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
        {
            return Err("有任务正在进行或请求过快，未打开应用。".into());
        }
        s.controls = None;
        s.last_request = Some(Instant::now());
        app.open(cancelled)
    }
    pub fn window(
        &self,
        window_id: Option<&str>,
        action: Action,
        control_id: Option<&str>,
        journal: &Journal,
        revoked: &dyn Fn() -> bool,
    ) -> Output {
        let target = {
            let mut s = self.0.lock().unwrap();
            s.expire();
            let group = s.window_scope.as_ref().ok_or("窗口授权已结束。")?;
            if action.is_bound() {
                if window_id.is_some() {
                    return Err("控件操作直接沿用上次识别的窗口。".into());
                }
                s.controls
                    .as_ref()
                    .map(|(_, catalog)| catalog.target())
                    .ok_or("请先识别对应窗口的控件。")?
                    .clone()
            } else {
                group.by_id(window_id)?.clone()
            }
        };
        // spawn 在同一锁下再次验证目标、权限、编号与撤销状态。
        self.spawn(
            Work::Window(target, action, control_id.map(str::to_owned)),
            journal,
            revoked,
        )
    }
}
