//! 与当前页面独立的本机检查和记录。切换视图时不停止会话，不清空表单。
use super::*;
use crate::activity::{CAPACITY, Entry};
use ui::{
    ACTIVE, BODY, DANGER, Font::*, GOOD, Icon as I, NORMAL, NOTE, QUIET, SOFTBUTTON, WARNING,
};

const PER_PAGE: usize = 5;
pub(super) enum Panel {
    HostKeys {
        local: String,
        keys: Result<Vec<String>, String>,
    },
    Login(crate::session::review::Review),
    Tasks(tasks::View),
    Devices(devices::Browser),
    Windows(windows::Picker),
    Versions(versions::View),
    Installing(setup_flow::Running),
    Project(project::Settings),
    Checks(checks::Report),
    History {
        entries: Vec<Entry>,
        page: usize,
    },
}
impl Panel {
    pub(super) fn draw(&self, w: &mut Window, current: Page, client: bool, paused: bool) {
        match self {
            Self::HostKeys { local, keys } => identity::host(w, local, keys),
            Self::Login(review) => identity::draw(w, review),
            Self::Tasks(view) => view.draw(w, paused),
            Self::Devices(browser) => browser.draw(w),
            Self::Windows(picker) => picker.draw(w),
            Self::Versions(view) => view.draw(w),
            Self::Installing(running) => running.draw(w),
            Self::Project(settings) => settings.draw(w),
            Self::Checks(report) => report.draw(w),
            Self::History { entries, page } => history(w, current, client, paused, entries, *page),
        }
    }
}

fn history(
    w: &mut Window,
    current: Page,
    client: bool,
    paused: bool,
    entries: &[Entry],
    page: usize,
) {
    let active = matches!(current, Page::Sharing | Page::Connected);
    w.titlebar();
    let back = match current {
        Page::Sharing | Page::Connected => "返回会话",
        Page::Client => "返回配对页",
        _ => "返回共享页",
    };
    w.button(ui::BACK, back, [297, 23, 138, 36], ACTIVE, I::Left);
    w.label(PAGE_TITLE, "操作记录", [70, 110, 290, 38], Hero, NORMAL);
    let side = if client { "主控端" } else { "被控端" };
    let note = if entries.is_empty() {
        "配对后的操作只保存在本机内存。".to_owned()
    } else {
        format!("{side}  ·  保留最近 {CAPACITY} 条。独立 SSH 命令和文件内容不在记录内。")
    };
    w.label(0, &note, [71, 149, 591, 34], Small, ui::STATUS);
    let status = if paused {
        "协作已暂停"
    } else if active {
        "当前会话"
    } else {
        "上次会话"
    };
    if !entries.is_empty() {
        w.centered(PANEL_INFO, status, [482, 111, 180, 34], SmallBold, GOOD);
    }
    w.card([70, 187, 592, 247], false);
    if entries.is_empty() {
        w.icon(I::History, 366, 258, 35, GOOD);
        w.centered(0, "暂无操作记录", [90, 290, 552, 35], Heading, NORMAL);
        w.centered(
            0,
            "这里会显示操作时间、类型和结果。",
            [90, 336, 552, 27],
            Text,
            NOTE,
        );
        w.button(RETURN_FORM, back, [219, 457, 294, 47], ui::MAIN, I::Left);
        return;
    }
    w.label(0, "本机时间", [101, 197, 131, 26], SmallBold, NOTE);
    w.label(0, "操作", [268, 197, 208, 26], SmallBold, NOTE);
    w.centered(0, "结果", [516, 197, 110, 26], SmallBold, NOTE);
    w.rule(95, 227, 542);
    for n in 0..PER_PAGE {
        let first = LOG_ROW + (n as i32) * 3;
        let y = 232 + (n as i32) * 38;
        w.label(first, "", [101, y, 142, 34], Latin, NOTE);
        w.label(first + 1, "", [268, y, 220, 34], Text, BODY);
        w.centered(first + 2, "", [516, y, 110, 34], SmallBold, GOOD);
    }
    w.button(NEWER, "上一页", [70, 458, 98, 44], SOFTBUTTON, I::Left);
    w.centered(PAGE_NUMBER, "", [174, 458, 75, 44], SmallBold, BODY);
    w.button(OLDER, "下一页", [255, 458, 98, 44], SOFTBUTTON, I::Right);
    w.button(LATEST, "最新", [364, 458, 92, 44], QUIET, I::Refresh);
    if active {
        w.button(
            STOP,
            if current == Page::Sharing {
                "停止共享"
            } else {
                "断开连接"
            },
            [475, 457, 187, 47],
            DANGER,
            I::Stop,
        );
    } else {
        w.button(CLEAR, "清空记录", [475, 457, 187, 47], SOFTBUTTON, I::Close);
    }
    show_rows(w, entries, page);
}

fn show_rows(w: &Window, entries: &[Entry], page: usize) {
    for n in 0..PER_PAGE {
        let first = LOG_ROW + (n as i32) * 3;
        if let Some(entry) = entries.get(page * PER_PAGE + n) {
            w.set(first, &entry.time());
            w.set(first + 1, entry.task);
            w.tone(
                first + 2,
                if entry.outcome == Outcome::Success {
                    GOOD
                } else {
                    WARNING
                },
            );
            w.set(first + 2, entry.outcome.label());
        } else {
            for id in first..first + 3 {
                w.set(id, "");
            }
        }
    }
    let pages = entries.len().div_ceil(PER_PAGE);
    w.set(PAGE_NUMBER, &format!("{} / {pages}", page + 1));
    w.enabled(NEWER, page > 0);
    if page == 0 {
        w.set(LATEST, "最新");
    }
    w.enabled(LATEST, page > 0);
    w.enabled(OLDER, page + 1 < pages);
}

impl App {
    pub(super) fn active(&self) -> bool {
        matches!(self.page, Page::Sharing | Page::Connected)
    }
    pub(super) fn close_panel(&mut self) {
        let focus = match &self.panel {
            Some(Panel::HostKeys { .. }) => KEY_INFO,
            Some(Panel::Login(_)) => VERIFY,
            Some(Panel::Tasks(_)) => TASKS,
            Some(Panel::Devices(_)) => DEVICES,
            Some(Panel::Versions(_)) => VERSIONS,
            Some(Panel::Windows(_)) => WINDOWS,
            Some(Panel::Project(_)) => PROJECT,
            Some(Panel::Checks(_)) => CHECKS,
            _ => HISTORY,
        };
        self.panel = None;
        self.draw();
        self.w.focus(focus);
    }
    fn open_history(&mut self) {
        self.panel = Some(Panel::History {
            entries: self.journal.entries(),
            page: 0,
        });
        self.draw();
        self.w.focus(ui::BACK);
    }
    fn turn_page(&mut self, id: i32) {
        let Some(Panel::History { entries, page }) = &mut self.panel else {
            return;
        };
        if id == OLDER && (*page + 1) * PER_PAGE < entries.len() {
            *page += 1;
        } else if id == NEWER && *page > 0 {
            *page -= 1;
        } else if id == LATEST {
            *page = 0;
        } else {
            return;
        }
        // 翻旧页时冻结该次快照，避免新操作把当前查看的行顶走。
        if *page == 0 {
            *entries = self.journal.entries();
        }
        show_rows(&self.w, entries, *page);
        let focus = if *page == 0 {
            OLDER
        } else if (*page + 1) * PER_PAGE >= entries.len() {
            NEWER
        } else {
            id
        };
        self.w.focus(focus);
    }
    pub(super) fn panel_action(&mut self, id: i32) -> Result<bool, String> {
        match id {
            PROJECT if self.page == Page::Host && self.folder.is_some() => self.open_project(),
            APPLY_PROJECT | READ_ONLY if matches!(&self.panel, Some(Panel::Project(_))) => {
                self.apply_project(id == READ_ONLY)?
            }
            WRITE | SOURCE | POWERSHELL if matches!(&self.panel, Some(Panel::Project(_))) => {
                if let Some(Panel::Project(settings)) = &self.panel {
                    self.w.set(PANEL_INFO, settings.scope());
                }
            }
            HISTORY => self.open_history(),
            CHECKS | RECHECK => {
                self.panel = Some(Panel::Checks(self.check_local(id == RECHECK)));
                self.draw();
                self.w.focus(if id == RECHECK { RECHECK } else { ui::BACK });
            }
            ui::BACK | RETURN_FORM => self.close_panel(),
            OLDER | NEWER | LATEST => self.turn_page(id),
            CLEAR if !self.active() => {
                if self.w.confirm(
                    "清空本机记录",
                    "清空上次会话的全部操作记录？清空后无法恢复。",
                ) {
                    self.journal = Journal::default();
                    self.open_history();
                }
            }
            PAUSE if self.page == Page::Sharing && self.grant.is_some_and(|g| !g.ssh) => {
                let session = self.session.as_ref().ok_or("连接已结束。")?;
                session.set_paused(!self.paused)?;
                self.update_activity();
                self.w.focus(PAUSE);
            }
            REGISTER if matches!(&self.panel, Some(Panel::Checks(_))) => {
                self.close_panel();
                self.register()?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
    pub(super) fn update_activity(&mut self) {
        if !self.active() {
            return;
        }
        let paused = self.session.as_ref().is_some_and(Session::paused);
        if self.page == Page::Connected
            && let Some(session) = &self.session
        {
            let count = session.queries();
            if count > self.queries {
                self.queries = count;
                if self.waiting_for_query {
                    self.waiting_for_query = false;
                    self.status(
                        "已收到新的 MCP 授权查询。请在 Codex 对话中核对返回结果。",
                        false,
                    );
                }
                self.w.set(RECEIPT, self.receipt());
                self.w.tone(RECEIPT, GOOD);
            }
        }
        let latest = self.journal.latest();
        let changed = paused != self.paused;
        if !changed && latest.is_none_or(|e| e.sequence == self.observed) {
            return;
        }
        if let Some(item) = latest {
            self.observed = item.sequence;
        }
        if changed {
            self.capture();
            self.paused = paused;
            let status = match (self.page, paused) {
                (Page::Sharing, true) => "已暂停新请求和项目检查。已开始的写入可能完成。",
                (Page::Sharing, false) if self.grant.is_some_and(|g| g.window) => {
                    "已继续协作，仍按本次配对权限执行。旧控件编号已失效。"
                }
                (Page::Sharing, false) => "已继续协作，原有共享权限保持不变。",
                (_, true) => "被控端暂停了协作。连接仍然保留。",
                (_, false) => "被控端已继续协作，请重新核对本次授权范围。",
            };
            self.status(status, false);
            if self.panel.is_none() || matches!(self.panel, Some(Panel::Tasks(_))) {
                self.draw();
            }
        } else if self.page == Page::Sharing
            && self.panel.is_none()
            && !paused
            && let Some(item) = latest
            && item.task != "确认配对"
        {
            self.status(
                format!(
                    "{}   ·   {}   ·   {}",
                    item.time(),
                    item.task,
                    item.outcome.label()
                ),
                item.outcome != Outcome::Success,
            );
        }
        if let Some(Panel::History { entries, page }) = &mut self.panel {
            self.w.set(
                PANEL_INFO,
                if paused {
                    "协作已暂停"
                } else {
                    "当前会话"
                },
            );
            if *page == 0 {
                let empty = entries.is_empty();
                *entries = self.journal.entries();
                if empty {
                    self.draw();
                } else {
                    show_rows(&self.w, entries, *page);
                }
            } else {
                self.w.set(LATEST, "有更新");
            }
        }
    }
}
