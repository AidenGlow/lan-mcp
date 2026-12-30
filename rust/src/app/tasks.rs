//! 双端的任务视图只展示状态，不把模型输出、截图或文件内容搬到界面。
use super::*;
use crate::{
    jobs::{Queue, valid_id},
    tools::Call,
};
use serde_json::Value;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use ui::{ACTIVE, BODY, DANGER, Font::*, GOOD, Icon as I, MAIN, NORMAL, NOTE, SOFTBUTTON, WARNING};

const PREV: i32 = 310;
const NEXT: i32 = 311;
const CANCEL: i32 = 312;
const PER_PAGE: usize = 4;

#[derive(Clone)]
enum Source {
    Local(Queue),
    Remote(Peer),
}
impl Source {
    fn data(&self, cancel: Option<String>) -> Result<Value, String> {
        match self {
            Self::Local(jobs) => {
                if let Some(id) = cancel {
                    jobs.cancel(&id)?;
                }
                Ok(jobs.list())
            }
            Self::Remote(p) => {
                if let Some(task_id) = cancel {
                    p.call(Call::CommandCancel { task_id })?;
                }
                p.call(Call::CommandJobs {})
            }
        }
    }
}
#[derive(Clone, Default)]
struct Row {
    id: String,
    operation: String,
    status: &'static str,
    elapsed: u64,
    log: String,
    done: bool,
    ok: bool,
}
fn label(value: &Value, limit: usize) -> String {
    value
        .as_str()
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_alphanumeric() || " ·、，-".contains(*c))
        .take(limit)
        .collect()
}
impl Row {
    fn parse(v: &Value) -> Option<Self> {
        let id = v["task_id"].as_str()?.to_string();
        if !valid_id(&id) {
            return None;
        }
        let state = v["state"].as_str()?;
        let status = match state {
            "running" => "正在执行",
            "completed" => "已完成",
            "failed" => "未完成",
            "cancelled" => "已取消",
            "cancelling" => "取消中",
            "timeout" => "已超时",
            "denied" => "已拒绝",
            _ => return None,
        };
        Some(Self {
            id,
            operation: label(&v["operation"], 12),
            elapsed: v["duration_ms"].as_u64()?.min(999_999),
            log: label(&v["latest"], 23),
            status,
            done: v["finished"].as_bool()?,
            ok: state == "completed",
        })
    }
}
pub(super) struct View {
    source: Source,
    request: Option<Receiver<Result<Value, String>>>,
    rows: Vec<Row>,
    page: usize,
    next: Instant,
    error: bool,
    revision: Option<u64>,
    queued_cancel: Option<String>,
    expires: Option<Instant>,
}
impl View {
    #[cfg(test)]
    pub(super) fn finished_rows(&self, count: usize) -> bool {
        !self.error
            && self.request.is_none()
            && self.rows.len() == count
            && self.rows.iter().all(|r| r.done)
    }
    fn fetch(&mut self, cancel: Option<String>) {
        if self.request.is_some() {
            // 刷新与确认取消可能同时发生。保留确认时的完整 ID，绝不把操作转向新任务。
            if cancel.is_some() {
                self.queued_cancel = cancel;
            }
            return;
        }
        let src = self.source.clone();
        let (tx, rx) = mpsc::channel();
        self.request = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(src.data(cancel));
        });
    }
    fn apply(&mut self, result: Result<Value, String>) {
        self.expires = None;
        match result {
            Ok(list) if list["jobs"].is_array() => {
                self.expires = list["jobs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .take(12)
                    .filter_map(|j| j["expires_in_ms"].as_u64())
                    .min()
                    .map(|ms| Instant::now() + Duration::from_millis(ms.clamp(100, 300_000)));
                self.rows = list["jobs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .take(12)
                    .filter_map(Row::parse)
                    .collect();
                self.page = self.page.min(self.rows.len().saturating_sub(1) / PER_PAGE);
                self.error = false;
            }
            _ => {
                self.error = true;
                self.rows.clear();
                self.page = 0;
            }
        }
        self.next = Instant::now() + Duration::from_secs(2);
    }
    pub fn draw(&self, w: &mut Window, paused: bool) {
        w.titlebar();
        w.button(ui::BACK, "返回会话", [297, 23, 138, 36], ACTIVE, I::Left);
        w.label(PAGE_TITLE, "后台任务", [70, 110, 305, 38], Hero, NORMAL);
        w.button(
            TASKS,
            "刷新任务",
            [526, 109, 136, 37],
            SOFTBUTTON,
            I::Refresh,
        );
        let hint = if paused {
            "已暂停。继续协作后可重新查询任务。"
        } else if self.error {
            "暂时无法读取任务。请核对连接状态，再点刷新任务。"
        } else if self.request.is_some() {
            "正在核对任务状态…"
        } else {
            "显示本次配对最近 12 项。首页自动更新，详细结果可由 Codex 查询。"
        };
        w.label(
            STATUS,
            hint,
            [71, 149, 591, 37],
            Small,
            if self.error { ui::ERROR } else { ui::STATUS },
        );
        w.enabled(TASKS, !paused && self.request.is_none());
        w.card([70, 193, 592, 240], false);
        if self.rows.is_empty() || paused {
            w.icon(I::Timer, 366, 250, 36, GOOD);
            w.centered(
                0,
                if paused {
                    "协作已暂停"
                } else if self.request.is_some() {
                    "正在查询"
                } else if self.error {
                    "暂时不可用"
                } else {
                    "当前没有后台任务"
                },
                [88, 285, 556, 37],
                Heading,
                NORMAL,
            );
            w.centered(
                0,
                "这里会显示后台检查、项目统计和窗口请求。",
                [88, 333, 556, 39],
                Text,
                NOTE,
            );
        } else {
            for (i, r) in self
                .rows
                .iter()
                .skip(self.page * PER_PAGE)
                .take(PER_PAGE)
                .enumerate()
            {
                let y = 205 + 55 * i as i32;
                w.label(0, &r.operation, [94, y, 238, 24], SmallBold, BODY);
                w.label(
                    0,
                    &format!("{}   ·   {}", &r.id[..6], r.log),
                    [94, y + 24, 415, 23],
                    Small,
                    NOTE,
                );
                w.label(
                    0,
                    &format!("{} ms", r.elapsed),
                    [337, y, 118, 24],
                    Small,
                    NOTE,
                );
                w.centered(
                    0,
                    r.status,
                    [461, y, 85, 24],
                    SmallBold,
                    if r.ok {
                        GOOD
                    } else if r.done {
                        WARNING
                    } else {
                        BODY
                    },
                );
                if !r.done && i == 0 && self.page == 0 {
                    w.button(CANCEL, "取消", [551, y + 3, 87, 37], DANGER, I::Stop);
                    w.enabled(CANCEL, self.request.is_none() && r.status != "取消中");
                }
                if i + 1 < PER_PAGE {
                    w.rule(94, y + 50, 544)
                }
            }
        }
        let pages = self.rows.len().div_ceil(PER_PAGE).max(1);
        w.button(PREV, "上一页", [70, 458, 107, 44], SOFTBUTTON, I::Left);
        w.centered(
            0,
            &format!("{} / {pages}", self.page + 1),
            [182, 458, 85, 44],
            SmallBold,
            BODY,
        );
        w.button(NEXT, "下一页", [271, 458, 107, 44], SOFTBUTTON, I::Right);
        w.enabled(PREV, self.page > 0 && !paused);
        w.enabled(NEXT, (self.page + 1) < pages && !paused);
        w.button(RETURN_FORM, "返回会话", [425, 457, 237, 46], MAIN, I::Arrow);
    }
}
impl App {
    pub(super) fn tasks_action(&mut self, id: i32) -> Result<bool, String> {
        if !self.active() {
            return Ok(false);
        }
        if matches!(self.panel, Some(Panel::Tasks(_))) {
            let Some(Panel::Tasks(v)) = &mut self.panel else {
                unreachable!()
            };
            match id {
                TASKS if !self.paused => v.fetch(None),
                PREV if v.page > 0 => v.page -= 1,
                NEXT if (v.page + 1) * PER_PAGE < v.rows.len() => v.page += 1,
                CANCEL if !self.paused && v.page == 0 => {
                    let Some(row) = v.rows.first().filter(|r| !r.done) else {
                        return Ok(true);
                    };
                    let question = format!(
                        "取消「{}」任务 {}？已经完成的操作无法撤回。",
                        row.operation,
                        &row.id[..6]
                    );
                    if self.w.confirm("取消本次任务", &question) {
                        v.fetch(Some(row.id.clone()))
                    }
                }
                _ => return Ok(false),
            }
        } else if id == TASKS {
            let source = if self.page == Page::Sharing {
                Source::Local(self.session.as_ref().ok_or("连接已结束。")?.local_queue())
            } else {
                Source::Remote(self.peer.clone().ok_or("连接已结束。")?)
            };
            let mut view = View {
                source,
                rows: vec![],
                page: 0,
                request: None,
                next: Instant::now(),
                error: false,
                revision: self.session.as_ref().map(Session::task_revision),
                queued_cancel: None,
                expires: None,
            };
            if !self.paused {
                view.fetch(None)
            }
            self.panel = Some(Panel::Tasks(view))
        } else {
            return Ok(false);
        }
        self.draw();
        self.w.focus(ui::BACK);
        Ok(true)
    }
    pub(super) fn poll_tasks(&mut self) {
        let Some(Panel::Tasks(v)) = &mut self.panel else {
            return;
        };
        if self.paused {
            v.request = None;
            v.queued_cancel = None;
            v.revision = None;
            v.rows.clear();
            v.page = 0;
            return;
        }
        let revision = self.session.as_ref().map(Session::task_revision);
        if let Some(rx) = &v.request {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("任务暂不可用。".into()),
            };
            v.request = None;
            v.apply(result);
            if let Some(id) = v.queued_cancel.take() {
                v.fetch(Some(id));
            }
            self.draw();
        } else if v.page == 0
            && (revision != v.revision
                || v.expires.is_some_and(|t| Instant::now() >= t)
                || v.rows.iter().any(|r| !r.done) && Instant::now() >= v.next)
        {
            v.revision = revision;
            v.fetch(None);
        }
    }
}
