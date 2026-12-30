//! 仅本机窗口可以发起。每个确认只允许一个步骤，出错、拒绝或窗口关闭都会终止后续流程。
use super::*;
use crate::setup::{self, Progress, Step};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use ui::{BODY, Font::*, GOOD, Icon as I, NORMAL, NOTE, SOFTBUTTON};
pub(super) const NO_MORE: i32 = 290;

type Completion = Receiver<Result<Progress, String>>;
trait LocalSetup {
    fn service(&self) -> Service;
    fn approve(&mut self, window: &Window, step: Step, number: usize) -> bool;
    fn launch(&mut self, step: Step) -> Result<Completion, String>;
}

// 本机交互是正式程序唯一的驱动。测试另外提供内存实现，全程不触发 UAC。
struct Windows;
impl LocalSetup for Windows {
    fn service(&self) -> Service {
        system::service()
    }
    fn approve(&mut self, w: &Window, step: Step, index: usize) -> bool {
        w.confirm(step.title(), &step.prompt(index))
    }
    fn launch(&mut self, step: Step) -> Result<Completion, String> {
        let (tx, completion) = mpsc::channel();
        std::thread::Builder::new()
            .name("local-setup".into())
            .spawn(move || {
                let _ = tx.send(setup::execute(step));
            })
            .map_err(|_| "无法启动系统配置线程。")?;
        Ok(completion)
    }
}

pub(super) struct Running {
    step: Step,
    index: usize,
    start: Instant,
    stop_after: bool,
    completion: Completion,
}
impl Running {
    #[cfg(test)]
    pub fn demo(step: Step) -> Self {
        Self {
            step,
            index: 2,
            start: Instant::now(),
            stop_after: false,
            completion: mpsc::channel().1,
        }
    }
    pub fn draw(&self, w: &mut Window) {
        w.titlebar();
        w.icon(I::Shield, 323, 41, 17, GOOD);
        w.centered(0, "本机设置", [339, 24, 98, 34], SmallBold, GOOD);
        w.label(PAGE_TITLE, "配置 OpenSSH", [70, 110, 327, 38], Hero, NORMAL);
        w.label(
            STATUS,
            if self.step == Step::Verify {
                "仅检查本机服务和 22 端口的 SSH 响应，不会尝试登录。"
            } else {
                "此操作仅在本机进行。请留意 Windows 的管理员确认窗口。"
            },
            [71, 149, 591, 36],
            Small,
            ui::STATUS,
        );
        w.card([70, 193, 592, 240], false);
        w.centered(
            0,
            &format!("第 {} 步", self.index),
            [88, 221, 556, 30],
            SmallBold,
            GOOD,
        );
        w.centered(0, self.step.title(), [88, 260, 556, 44], Heading, NORMAL);
        w.centered(CLOCK, "正在等待系统结果", [88, 316, 556, 33], Text, BODY);
        w.centered(
            0,
            if self.stop_after {
                "当前步骤结束后将停止。"
            } else {
                "每步分别确认。Windows 正在执行的操作不会被强制中断。"
            },
            [88, 370, 556, 41],
            Small,
            NOTE,
        );
        w.button(
            NO_MORE,
            "完成本步后停止",
            [215, 457, 302, 46],
            SOFTBUTTON,
            I::Stop,
        );
        w.enabled(NO_MORE, !self.stop_after);
    }
}
impl App {
    pub(super) fn setup_action(&mut self, id: i32) -> Result<bool, String> {
        self.setup_action_with(id, &mut Windows)
    }
    fn setup_action_with(&mut self, id: i32, local: &mut impl LocalSetup) -> Result<bool, String> {
        if let Some(Panel::Installing(running)) = &mut self.panel {
            if id == NO_MORE {
                running.stop_after = true;
                self.draw();
            }
            return Ok(true);
        }
        let step = match (self.page, id) {
            (Page::Client, CLIENT_FEATURES) => Step::InstallClient,
            (Page::Setup, START_SETUP) => setup::first(local.service())?,
            (Page::Setup, STOP_SSH) => Step::Stop,
            (Page::Setup, SCOPE_SSH) => Step::Restrict,
            _ => return Ok(false),
        };
        self.approve_step(step, 1, local)?;
        Ok(true)
    }
    fn approve_step(
        &mut self,
        step: Step,
        index: usize,
        local: &mut impl LocalSetup,
    ) -> Result<(), String> {
        if self.session.is_some()
            || self.peer.is_some()
            || !matches!(self.page, Page::Setup | Page::Client)
        {
            return Err("请先结束连接，再在本机打开设置向导。".into());
        }
        if !local.approve(&self.w, step, index) {
            self.panel = None;
            self.service = local.service();
            if step == Step::Restrict && index > 1 {
                self.status(
                    "已停止。Windows 安装时添加的入站规则可能仍有效，请核对网络范围。",
                    true,
                )
            } else {
                self.status("已取消此步骤。之前完成的系统操作仍会保留。", false)
            }
            self.draw();
            return Ok(());
        }
        let completion = local.launch(step)?;
        self.panel = Some(Panel::Installing(Running {
            step,
            index,
            start: Instant::now(),
            stop_after: false,
            completion,
        }));
        self.draw();
        Ok(())
    }
    pub(super) fn poll_setup(&mut self) -> bool {
        self.poll_setup_with(&mut Windows)
    }
    fn poll_setup_with(&mut self, local: &mut impl LocalSetup) -> bool {
        let Some(Panel::Installing(running)) = &self.panel else {
            return false;
        };
        let elapsed = running.start.elapsed().as_secs();
        self.w.set(
            CLOCK,
            &format!(
                "正在等待系统结果  ·  {:02}:{:02}",
                elapsed / 60,
                elapsed % 60
            ),
        );
        let result = match running.completion.try_recv() {
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => {
                Err("配置线程已结束，未取得结果。请重新检查。".into())
            }
            Ok(result) => result,
        };
        let (step, index, stop_after) = (running.step, running.index, running.stop_after);
        self.panel = None;
        self.service = local.service();
        match result {
            Ok(Progress::Next(Step::Restrict)) if stop_after => self.status(
                "已安装并停止向导。系统添加的 SSH 入站规则可能已启用，尚未收紧。",
                true,
            ),
            Ok(Progress::Next(_)) if stop_after => {
                self.status("当前步骤已完成。按你的选择，未执行后续步骤。", false)
            }
            Ok(Progress::Next(next)) => {
                if let Err(error) = self.approve_step(next, index + 1, local) {
                    self.status(error, true)
                }
            }
            Ok(Progress::Done(note)) => self.status(note, false),
            Err(error) if step == Step::Restrict && index > 1 => {
                self.status(format!("{error} 请核对安装时的入站规则。"), true);
            }
            Err(error) => self.status(error, true),
        }
        self.draw();
        true
    }
}

#[cfg(test)]
pub(super) fn check_consent_paths(app: &mut App) {
    use Step::*;
    struct Mock {
        state: Service,
        prompts: Vec<Step>,
        runs: Vec<Step>,
        reject: Option<Step>,
        failure: Option<Step>,
    }
    impl LocalSetup for Mock {
        fn service(&self) -> Service {
            self.state
        }
        fn approve(&mut self, _: &Window, step: Step, number: usize) -> bool {
            assert_eq!(number, self.prompts.len() + 1);
            self.prompts.push(step);
            self.reject != Some(step)
        }
        fn launch(&mut self, step: Step) -> Result<Completion, String> {
            assert_eq!(self.prompts.last(), Some(&step));
            assert_eq!(self.prompts.len(), self.runs.len() + 1);
            self.runs.push(step);
            let (tx, rx) = mpsc::channel();
            let result = if self.failure == Some(step) {
                Err("已取消 Windows 管理员确认，未执行后续步骤。".into())
            } else {
                self.state = match step {
                    InstallServer => Service::Disabled,
                    Restrict | Verify | InstallClient => self.state,
                    Manual | Stop => Service::Stopped,
                    Start => Service::Running,
                };
                setup::following(step, self.state, true)
            };
            tx.send(result).unwrap();
            Ok(rx)
        }
    }
    let fresh = || Mock {
        state: Service::Missing,
        prompts: vec![],
        runs: vec![],
        reject: None,
        failure: None,
    };
    let steps = [InstallServer, Restrict, Manual, Start, Verify];
    app.page = Page::Setup;
    app.panel = None;
    for reject in [
        None,
        Some(InstallServer),
        Some(Restrict),
        Some(Manual),
        Some(Start),
        Some(Verify),
    ] {
        let mut mock = Mock { reject, ..fresh() };
        assert!(app.setup_action_with(START_SETUP, &mut mock).unwrap());
        for _ in 0..6 {
            if !app.poll_setup_with(&mut mock) {
                break;
            }
        }
        let done = steps
            .iter()
            .position(|s| Some(*s) == reject)
            .unwrap_or(steps.len());
        assert_eq!(mock.prompts, steps[..(done + 1).min(steps.len())]);
        assert_eq!(mock.runs, steps[..done]);
        assert!(app.panel.is_none());
        if reject.is_none() {
            assert_eq!(app.service, Service::Running);
            assert!(app.status.contains("检查通过") && !app.problem);
            app.w.check_view("setup-verified")
        }
    }

    let mut admin_cancel = Mock {
        failure: Some(Restrict),
        ..fresh()
    };
    app.setup_action_with(START_SETUP, &mut admin_cancel)
        .unwrap();
    assert!(app.poll_setup_with(&mut admin_cancel));
    assert!(app.poll_setup_with(&mut admin_cancel));
    assert_eq!(admin_cancel.runs, [InstallServer, Restrict]);
    assert!(!app.poll_setup_with(&mut admin_cancel));
    assert!(app.panel.is_none() && app.problem && app.status.contains("入站规则"));
    app.w.check_view("setup-cancelled");

    let mut stop = fresh();
    app.setup_action_with(START_SETUP, &mut stop).unwrap();
    app.setup_action_with(NO_MORE, &mut stop).unwrap();
    assert!(app.poll_setup_with(&mut stop));
    assert_eq!(stop.prompts, [InstallServer]);
    assert!(app.panel.is_none() && app.status.contains("尚未收紧"));

    let mut running = Mock {
        state: Service::Running,
        ..fresh()
    };
    app.setup_action_with(START_SETUP, &mut running).unwrap();
    app.poll_setup_with(&mut running);
    assert_eq!(running.runs, [Verify]);
    let mut shutdown = Mock {
        state: Service::Running,
        ..fresh()
    };
    app.setup_action_with(STOP_SSH, &mut shutdown).unwrap();
    app.poll_setup_with(&mut shutdown);
    assert!(app.panel.is_none() && app.service == Service::Stopped);
    assert_eq!(shutdown.runs, [Stop]);
}
