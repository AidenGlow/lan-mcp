//! 主机首次信任由两端窗口各自确认。登录、SFTP、连接资料由主控端分别核对。
use super::*;
use crate::session::review::{FirstUse, Review, STEPS, State, Step};
use crate::system::HostKey;
use ui::{ACTIVE, BODY, DANGER, Font::*, GOOD, Icon as I, MAIN, NORMAL, NOTE, SOFTBUTTON, WARNING};

#[cfg(test)]
mod tests;

const RETRY: i32 = 355;
const HELP: i32 = 356;
const RELOAD: i32 = 357;
const BACK_TO_FORM: i32 = 358;
const SHARED_NOTICE: &str = "已同意提供下方主机公钥。请让主控端核对完整指纹。账号权限未改变。";

// 两端显示相同字号、相同位置的完整指纹，便于并排核对。
fn fingerprint_card(w: &mut Window, kind: &str, value: &str, title: &str, note: &str) {
    w.icon(I::Key, 102, 226, 19, GOOD);
    w.label(
        0,
        &format!("{kind} 主机指纹"),
        [126, 211, 450, 30],
        Strong,
        GOOD,
    );
    w.label(0, value, [97, 250, 540, 32], Fingerprint, BODY);
    w.rule(96, 300, 538);
    w.icon(I::Shield, 102, 331, 19, GOOD);
    w.label(0, title, [126, 316, 498, 30], Strong, BODY);
    w.label(0, note, [96, 359, 539, 40], Small, NOTE);
}

pub(super) fn host(w: &mut Window, local: &str, keys: &Result<Vec<String>, String>) {
    w.titlebar();
    w.button(ui::BACK, "返回会话", [297, 23, 138, 36], ACTIVE, I::Left);
    w.label(
        PAGE_TITLE,
        "核对 SSH 指纹",
        [70, 110, 268, 38],
        Hero,
        NORMAL,
    );
    w.centered(0, local, [345, 108, 165, 38], Latin, GOOD);
    w.button(
        RELOAD,
        "刷新指纹",
        [524, 108, 138, 38],
        SOFTBUTTON,
        I::Refresh,
    );
    w.label(
        PANEL_INFO,
        "以下是本机默认的 SSH 主机指纹。请与主控端同类型的完整指纹逐字核对。",
        [71, 149, 591, 36],
        Small,
        ui::STATUS,
    );
    w.card([70, 190, 592, 242], false);
    match keys {
        Ok(items) => {
            if let [key] = items.as_slice()
                && let Some((kind, value)) = key.split_once('\n')
            {
                fingerprint_card(
                    w,
                    kind,
                    value,
                    "与主控端逐字核对",
                    "若地址、类型或指纹不一致，请停止共享，拒绝保存。",
                );
            } else {
                for (n, key) in items.iter().take(3).enumerate() {
                    let Some((kind, value)) = key.split_once('\n') else {
                        continue;
                    };
                    let y = 199 + 74 * n as i32;
                    if n > 0 {
                        w.rule(96, y, 538)
                    }
                    w.icon(I::Key, 104, y + 23, 18, GOOD);
                    w.label(0, kind, [125, y + 7, 497, 28], SmallBold, GOOD);
                    w.label(0, value, [97, y + 36, 540, 28], Fingerprint, BODY);
                }
            }
        }
        Err(msg) => {
            w.icon(I::Shield, 366, 244, 33, WARNING);
            w.centered(0, "无法展示主机指纹", [94, 276, 544, 34], Heading, NORMAL);
            w.centered(0, msg, [94, 319, 544, 61], Small, NOTE);
        }
    }
    w.button(STOP, "停止共享", [70, 457, 187, 47], DANGER, I::Stop);
    w.button(RETURN_FORM, "返回会话", [270, 457, 392, 47], MAIN, I::Arrow);
}

pub(super) fn draw(w: &mut Window, review: &Review) {
    render(
        w,
        review.state(),
        &review.endpoint(),
        review.error(),
        review.first_use(),
        review.host_only(),
    )
}

fn render(
    w: &mut Window,
    state: State,
    endpoint: &str,
    error: &str,
    first: &FirstUse,
    host_only: bool,
) {
    w.titlebar();
    let (step, waiting, blocked) = match state {
        State::Working(s) => (s, false, false),
        State::Confirm(s) => (s, true, false),
        State::Blocked(s) => (s, false, true),
        State::Trusted | State::Shared => return,
    };
    w.button(
        ui::BACK,
        if blocked {
            "返回会话"
        } else {
            "取消验证"
        },
        [297, 23, 138, 36],
        ACTIVE,
        I::Left,
    );
    let title = if host_only {
        "只登记主机"
    } else if step == Step::Trust && !matches!(first, FirstUse::None) {
        "首次登记主机"
    } else {
        "SSH 分步验证"
    };
    w.label(PAGE_TITLE, title, [70, 110, 300, 38], Hero, NORMAL);
    w.centered(0, endpoint, [396, 110, 266, 36], Latin, GOOD);
    let hint = if blocked {
        error
    } else if (step == Step::Trust || step == Step::Login)
        && let Some(hint) = first.hint()
    {
        hint
    } else if host_only {
        "仅核对并登记这台电脑的公开主机身份。不会登录，也不会提供账号。"
    } else if waiting {
        "请在本机弹窗中确认。点「否」将停止，未完成时不会向 Codex 提供账号。"
    } else if step == Step::Release {
        "正在复核主机记录及配对状态。完成后，连接信息仅在本次配对中提供。"
    } else {
        "先检查本机的主机记录，再核对账号权限。每一步都可以取消。"
    };
    w.label(
        PANEL_INFO,
        hint,
        [71, 148, 591, 38],
        Small,
        if blocked { ui::ERROR } else { ui::STATUS },
    );
    w.card([70, 190, 592, 244], false);
    if !blocked
        && let FirstUse::Compare(key) = first
        && let Some((kind, value)) = key.label().split_once('\n')
    {
        fingerprint_card(
            w,
            kind,
            value,
            "保存在主控端当前用户的 SSH 主机记录中",
            "确认后保留此地址与端口的信任。不会新增账号登录权限。",
        );
    } else if host_only {
        host_steps(w, first, blocked, waiting);
    } else {
        for (index, item) in STEPS.iter().enumerate() {
            let y = 193 + 59 * index as i32;
            if index > 0 {
                w.rule(117, y, 520)
            }
            let (text, ink) = if index == 0 && *first == FirstUse::Registered {
                ("已登记", GOOD)
            } else if index == 0 && !blocked && *first == FirstUse::Waiting {
                ("等待对方", GOOD)
            } else if index == 0 && !blocked && matches!(first, FirstUse::Writing(_)) {
                ("保存中", GOOD)
            } else if index < step.index() {
                ("已核对", GOOD)
            } else if index > step.index() {
                ("未开始", NOTE)
            } else if blocked {
                ("已停止", WARNING)
            } else if waiting {
                ("待确认", BODY)
            } else {
                ("检查中", GOOD)
            };
            let icon = match item {
                Step::Trust => I::Shield,
                Step::Login => I::User,
                Step::Files => I::Folder,
                Step::Release => I::Braces,
            };
            w.icon(icon, 96, y + 20, 19, ink);
            w.label(0, item.title(), [117, y + 5, 366, 24], Strong, BODY);
            w.centered(0, text, [531, y + 5, 104, 24], SmallBold, ink);
            w.label(0, item.description(), [117, y + 29, 520, 25], Small, NOTE);
        }
    }
    if blocked {
        w.button(
            BACK_TO_FORM,
            "返回修改",
            [70, 457, 152, 47],
            SOFTBUTTON,
            I::Left,
        );
        w.button(HELP, "微软说明", [234, 457, 173, 47], SOFTBUTTON, I::Launch);
        w.button(RETRY, "重新检查", [420, 457, 242, 47], MAIN, I::Refresh);
    } else {
        w.button(STOP, "断开连接", [70, 457, 201, 47], DANGER, I::Stop);
        w.button(
            BACK_TO_FORM,
            if host_only {
                "取消主机核对"
            } else {
                "取消本次验证"
            },
            [285, 457, 377, 47],
            SOFTBUTTON,
            I::Close,
        );
    }
}

fn host_steps(w: &mut Window, first: &FirstUse, blocked: bool, waiting: bool) {
    if *first == FirstUse::None {
        let (title, tone) = if blocked {
            ("主机核对已停止", WARNING)
        } else if waiting {
            ("已找到主机记录，请核对完整指纹", GOOD)
        } else {
            ("正在检查本机主机记录", GOOD)
        };
        w.icon(I::Shield, 366, 248, 35, tone);
        w.centered(0, title, [92, 284, 548, 35], Heading, NORMAL);
        w.centered(
            0,
            "不会替换已有记录，也不会尝试登录。",
            [92, 333, 548, 32],
            Text,
            NOTE,
        );
        return;
    }
    let (current, state) = match first {
        FirstUse::Request => (0, "待确认"),
        FirstUse::Waiting => (1, "等待对方"),
        _ => (2, "保存中"),
    };
    let steps = [
        (
            I::Shield,
            "主控端发起申请",
            "只向当前配对的电脑请求公开主机公钥。",
        ),
        (
            I::Key,
            "被控端确认提供",
            "核对请求方和端口，确认后保留指纹供两端比对。",
        ),
        (
            I::Check,
            "主控端核对并保存",
            "指纹一致时确认保存。本次不登录，不提供账号。",
        ),
    ];
    for (index, (icon, title, note)) in steps.into_iter().enumerate() {
        let y = 194 + 79 * index as i32;
        if index != 0 {
            w.rule(117, y, 520);
        }
        let (text, ink) = if index < current {
            ("已同意", GOOD)
        } else if index > current {
            ("未开始", NOTE)
        } else if blocked {
            ("已停止", WARNING)
        } else {
            (state, BODY)
        };
        w.icon(icon, 96, y + 26, 19, ink);
        w.label(0, title, [117, y + 13, 370, 26], Strong, BODY);
        w.centered(0, text, [531, y + 13, 104, 26], SmallBold, ink);
        w.label(0, note, [117, y + 41, 520, 25], Small, NOTE);
    }
}

impl App {
    pub(super) fn login_account(&mut self, ip: Ipv4Addr) -> Result<Account, String> {
        self.login_account_with(ip, system::local_name, |w, question| {
            w.confirm("使用同名账号", question)
        })
    }
    fn login_account_with(
        &mut self,
        ip: Ipv4Addr,
        current: impl FnOnce() -> Result<String, String>,
        ask: impl FnOnce(&Window, &str) -> bool,
    ) -> Result<Account, String> {
        if !self.user.trim().is_empty() {
            return Account::parse(ip, &self.user, &self.port);
        }
        let port = Account::port_number(&self.port)?;
        let name = current()?;
        let candidate = Account::parse(ip, &name, &self.port)?;
        let question = format!(
            "你还没有填写远端账号。两台电脑都使用这个 Windows 用户名吗？\n\n被控端    {ip}:{port}\n账号名    {name}\n\n确认后只会填入用户名。检查登录前还会单独询问。账号不同请点「否」，返回填写被控端账号。"
        );
        if !ask(&self.w, &question) {
            self.w.focus(USER);
            return Err("未使用同名账号，请填写被控端已有的 Windows 账号名。".into());
        }
        self.user = name;
        self.w.set(USER, &self.user);
        Ok(candidate)
    }

    pub(super) fn show_identity(&mut self) {
        if self.page != Page::Sharing || !self.grant.is_some_and(|g| g.ssh) {
            return;
        }
        self.panel = Some(Panel::HostKeys {
            local: self.local.clone(),
            keys: system::public_host_keys(),
        });
        self.draw();
        self.w.focus(ui::BACK);
    }
    pub(super) fn poll_public_host(&mut self) {
        self.poll_public_with(system::host_identities, |w, question| {
            w.confirm("首次信任 · 提供主机公钥", question)
        })
    }
    fn poll_public_with(
        &mut self,
        mut load: impl FnMut() -> Result<Vec<HostKey>, String>,
        ask: impl FnOnce(&Window, &str) -> bool,
    ) {
        if self.page != Page::Sharing || !self.grant.is_some_and(|g| g.ssh) {
            return;
        }
        let Some(port) = self
            .session
            .as_ref()
            .and_then(Session::pending_host_identity)
        else {
            return;
        };
        let keys = load();
        let mut approved = None;
        let mut message = "未提供主机公钥。若需再次申请，请重新配对。";
        if let Some(key) = keys.as_ref().ok().and_then(|k| k.first()) {
            let question = format!(
                "已配对的主控端 {} 请求核对本机 SSH 身份。\n\n本机地址    {}:{}\n\n{}\n\n只发送这条公开主机公钥。对方还需核对并确认保存。不会发送私钥、登录密钥或账号，也不会开启登录权限。\n\n确认对方和地址无误，允许提供吗？",
                self.address,
                self.local,
                port,
                key.label()
            );
            if ask(&self.w, &question) {
                if load().is_ok_and(|now| now.first() == Some(key)) {
                    approved = Some(key.clone());
                    message = SHARED_NOTICE;
                } else {
                    message = "本机主机公钥已变化或不可读，未发送。请检查后重新配对。";
                }
            }
        } else {
            message = "未找到可用的主机公钥，无法登记。请核对本机 OpenSSH 服务。";
        }
        let shared = approved.is_some();
        let accepted = self
            .session
            .as_ref()
            .is_some_and(|s| s.answer_host_identity(port, approved));
        if !accepted {
            message = "请求已过期或连接已结束，未提供主机公钥。"
        }
        if matches!(self.panel, None | Some(Panel::HostKeys { .. })) {
            self.panel = Some(Panel::HostKeys {
                local: self.local.clone(),
                keys: keys.map(|v| {
                    v.iter()
                        .take(if shared && accepted { 1 } else { 3 })
                        .map(|k| k.label().to_owned())
                        .collect()
                }),
            });
            self.draw();
            self.w.set(PANEL_INFO, message);
            self.w.tone(
                PANEL_INFO,
                if shared && accepted {
                    ui::STATUS
                } else {
                    ui::ERROR
                },
            );
            self.w.focus(ui::BACK);
        } else {
            self.status(message, !shared || !accepted);
        }
    }
    pub(super) fn host_review(&mut self) -> Result<(), String> {
        if self.page != Page::Connected || !self.grant.is_some_and(|g| g.ssh) || self.verified {
            return Err("请在系统账号模式配对后登记主机信任。".into());
        }
        let review = self
            .peer
            .as_ref()
            .ok_or("尚未完成配对。")?
            .review_host(&self.port)?;
        self.show_review(review);
        Ok(())
    }
    pub(super) fn verify(&mut self, acct: Account) -> Result<(), String> {
        if self.page != Page::Connected || !self.grant.is_some_and(|g| g.ssh) || self.verified {
            return Err("请在本次已授权的系统账号会话中验证。".into());
        }
        let peer = self.peer.as_ref().ok_or("尚未完成配对。")?;
        let review = peer.review(acct)?;
        self.show_review(review);
        Ok(())
    }
    fn show_review(&mut self, review: Review) {
        self.panel = Some(Panel::Login(review));
        self.draw();
        self.w.focus(ui::BACK);
    }
    fn finish_host_review(&mut self, registered: bool) {
        self.panel = None;
        self.verified = false;
        self.status(
            if registered {
                "已在本机保存主机信任。未尝试登录，未向 Codex 提供账号。"
            } else {
                "已核对现有主机信任。未改动记录，未尝试登录。"
            },
            false,
        );
        self.draw();
        self.w.focus(TRUST_HOST);
    }
    fn end_review(&mut self, declined: bool) {
        let host_only = matches!(&self.panel, Some(Panel::Login(r)) if r.host_only());
        let blocked =
            matches!(self.panel,Some(Panel::Login(ref r)) if matches!(r.state(),State::Blocked(_)));
        let registered =
            matches!(&self.panel,Some(Panel::Login(r)) if *r.first_use()==FirstUse::Registered);
        let writing = matches!(&self.panel,Some(Panel::Login(r)) if matches!(r.first_use(),FirstUse::Writing(_)));
        self.panel = None;
        self.verified = false;
        if !blocked {
            self.journal.record("取消账号验证", Outcome::Blocked)
        }
        self.status(
            if registered {
                "已保留主机信任，未向 Codex 提供账号。"
            } else if writing {
                "已停止验证，已确认的主机信任可能已保存。未向 Codex 提供账号。"
            } else if host_only {
                "已停止主机核对。未尝试登录。"
            } else if declined {
                "已拒绝本次验证，没有向 Codex 提供账号。"
            } else {
                "未启用 SSH 账号。请核对账号、主机信任和端口。"
            },
            false,
        );
        self.draw();
        self.w.focus(if host_only {
            TRUST_HOST
        } else if declined {
            VERIFY
        } else {
            USER
        });
    }
    pub(super) fn identity_action(&mut self, id: i32) -> Result<bool, String> {
        if id == SAME_NAME
            && matches!(self.page, Page::Client | Page::Connected)
            && self.w.has(USER)
            && !self.verified
        {
            let name = system::local_name()?;
            if !self.user.is_empty() && self.user != name
                && !self.w.confirm(
                    "使用同名账号",
                    "使用本机当前 Windows 用户名替换已填写的远端账号名？只有两台电脑账号同名时才适用。",
                )
            {
                return Ok(true);
            }
            self.user = name;
            self.w.set(USER, &self.user);
            self.w.focus(USER);
            self.status(
                "已填入本机用户名。请确认被控端存在同名账号且已授予登录权限。",
                false,
            );
            return Ok(true);
        }
        if self.page == Page::Sharing && matches!(id, KEY_INFO | RELOAD) {
            self.show_identity();
            return Ok(true);
        }
        let Some(Panel::Login(view)) = &self.panel else {
            return Ok(false);
        };
        match id {
            ui::BACK | BACK_TO_FORM => self.end_review(false),
            RETRY if matches!(view.state(), State::Blocked(_)) => {
                let retry = match view.account() {
                    Some(account) => self.verify(account),
                    None => self.host_review(),
                };
                if let Err(msg) = retry {
                    self.w.set(PANEL_INFO, &msg);
                    self.w.tone(PANEL_INFO, ui::ERROR);
                }
            }
            HELP if matches!(view.state(), State::Blocked(_)) => {
                if !self.w.open_ssh_guide() {
                    self.w.set(
                        PANEL_INFO,
                        "未能打开微软帮助页面。请联系管理员核对登录权限。",
                    )
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
    pub(super) fn poll_login(&mut self) {
        if self.verified && self.peer.as_ref().is_some_and(|p| !p.account_available()) {
            self.verified = false;
            self.status(
                "主机信任复核未通过，已停止提供账号。请核实后重新验证。",
                true,
            );
            if self.panel.is_none() {
                self.draw();
                self.w.focus(VERIFY);
            }
        }
        self.poll_login_with(
            |w, s, question| w.confirm(s.title(), question),
            |w, s, message| w.information(&format!("{} · 已停止", s.title()), message),
        );
    }
    fn poll_login_with(
        &mut self,
        ask: impl FnOnce(&Window, Step, &str) -> bool,
        alert: impl FnOnce(&Window, Step, &str),
    ) {
        let Some(Panel::Login(review)) = &mut self.panel else {
            return;
        };
        let redraw = review.poll();
        if review.state() == State::Trusted {
            let registered = *review.first_use() == FirstUse::Registered;
            self.finish_host_review(registered);
            return;
        }
        if review.state() == State::Shared {
            self.panel = None;
            self.verified = true;
            self.status(
                "四步核对已完成。仅本次配对可向 Codex 提供已验证的连接信息。",
                false,
            );
            self.draw();
            self.w.focus(FORGET);
            return;
        }
        let prompt = review.prompt();
        let notice = redraw.then(|| review.stopped_notice()).flatten();
        if redraw {
            self.draw();
            self.w.focus(ui::BACK);
        }
        if let Some((step, message)) = notice {
            alert(&self.w, step, &message);
            return;
        }
        if let Some((step, question)) = prompt {
            if !ask(&self.w, step, &question) {
                self.end_review(true);
                return;
            }
            if let Some(Panel::Login(r)) = &mut self.panel {
                r.confirm(step);
                if r.state() == State::Trusted {
                    self.finish_host_review(false);
                    return;
                }
                let notice = r.stopped_notice();
                self.draw();
                self.w.focus(ui::BACK);
                if let Some((step, message)) = notice {
                    alert(&self.w, step, &message);
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) fn demo_identity(app: &mut App) {
    assert!(app.grant.is_some_and(|g| g.ssh));
    assert!(app.w.has(KEY_INFO));
    let keys = vec![
        "ED25519\nSHA256:gNSIRW+2Iyiuvsdp/bgjy38bvWHw6wQm3tuoXrl3WjQ".into(),
        "ECDSA\nSHA256:6Rc8N6KDt1A0vOCj+zwGAsTNpWRtS9G2MS+JQMwP2z0".into(),
        "RSA\nSHA256:oUDEysJDvraZVx0qDtm1n4gNYxE/BII9hNG/A9o9hlo".into(),
    ];
    app.panel = Some(Panel::HostKeys {
        local: "192.168.1.22".into(),
        keys: Ok(keys),
    });
    app.draw();
    app.w.check_view("identity-host");
    app.action(ui::THEME).unwrap();
    app.w.check_view("identity-host-dark");
    app.action(ui::THEME).unwrap();
    app.panel = Some(Panel::HostKeys {
        local: "192.168.1.22".into(),
        keys: Ok(vec![
            HostKey::parse(system::host_key::DEMO)
                .unwrap()
                .label()
                .to_owned(),
        ]),
    });
    app.draw();
    app.w.set(PANEL_INFO, SHARED_NOTICE);
    app.w.check_view("first-shared");
    app.panel = Some(Panel::HostKeys {
        local: "192.168.1.22".into(),
        keys: Err("未找到可用的默认主机公钥，请检查服务状态或自定义配置。".into()),
    });
    app.draw();
    app.w.check_view("identity-missing-key");
    app.action(ui::BACK).unwrap();
    app.w.check_focus(KEY_INFO);
    demo_scale(app, 192);
    let endpoint = "192.168.1.22:22";
    for (name, state, first) in [
        (
            "first-request",
            State::Confirm(Step::Trust),
            FirstUse::Request,
        ),
        ("first-wait", State::Working(Step::Trust), FirstUse::Waiting),
        (
            "first-compare",
            State::Confirm(Step::Trust),
            FirstUse::Compare(HostKey::parse(system::host_key::DEMO).unwrap()),
        ),
        (
            "first-registered",
            State::Confirm(Step::Login),
            FirstUse::Registered,
        ),
        (
            "first-no-login",
            State::Blocked(Step::Login),
            FirstUse::Registered,
        ),
    ] {
        app.w.begin();
        render(
            &mut app.w,
            state,
            endpoint,
            "公钥认证未通过，请核对远端账号和本机已有的密钥授权。",
            &first,
            false,
        );
        app.w.finish();
        app.w.check_view(name);
    }
    app.w.begin();
    render(
        &mut app.w,
        State::Confirm(Step::Trust),
        endpoint,
        "",
        &FirstUse::Request,
        true,
    );
    app.w.finish();
    app.w.check_view("first-host-only");
    for (name, step) in [
        ("identity-trust", Step::Trust),
        ("identity-account", Step::Login),
        ("identity-sftp", Step::Files),
        ("identity-release", Step::Release),
    ] {
        app.w.begin();
        render(
            &mut app.w,
            State::Confirm(step),
            endpoint,
            "",
            &FirstUse::None,
            false,
        );
        app.w.finish();
        app.w.check_view(name);
        assert!(app.w.has(STOP) && !app.w.has(RETRY));
    }
    for (name, step, note) in [
        (
            "identity-unknown",
            Step::Trust,
            "本机尚未找到此地址和端口的主机信任记录。请由管理员核实主机身份后再检查。",
        ),
        (
            "identity-no-login",
            Step::Login,
            "公钥认证未通过，请核对远端账号和本机已有的密钥授权。",
        ),
        (
            "identity-no-files",
            Step::Files,
            "SFTP 目录验证失败，请检查该账号的文件传输权限。",
        ),
        (
            "identity-changed",
            Step::Release,
            "核对后本机信任记录发生了变化。已停止，请重新核实主机身份。",
        ),
    ] {
        app.w.begin();
        render(
            &mut app.w,
            State::Blocked(step),
            endpoint,
            note,
            &FirstUse::None,
            false,
        );
        app.w.finish();
        app.w.check_view(name);
        assert!(app.w.has(RETRY) && app.w.has(HELP) && !app.w.has(VERIFY))
    }
    app.draw();
}

#[cfg(test)]
pub(super) fn demo_scale(app: &mut App, dpi: u32) {
    app.w.begin();
    render(
        &mut app.w,
        State::Blocked(Step::Trust),
        "192.168.255.254:65535",
        "本机尚未找到此地址和端口的主机信任记录。请由管理员核实主机身份后再检查。",
        &FirstUse::None,
        false,
    );
    app.w.finish();
    app.w.check_view(&format!("identity-unknown-{dpi}"));
    app.w.begin();
    host(
        &mut app.w,
        "192.168.255.254",
        &Ok(vec![
            "ED25519\nSHA256:WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWQ".into(),
        ]),
    );
    app.w.finish();
    app.w.check_view(&format!("identity-host-{dpi}"));
    app.w.begin();
    render(
        &mut app.w,
        State::Confirm(Step::Trust),
        "192.168.255.254:65535",
        "",
        &FirstUse::Compare(HostKey::parse(system::host_key::DEMO).unwrap()),
        false,
    );
    app.w.finish();
    app.w.check_view(&format!("first-compare-{dpi}"));
    app.draw();
}
