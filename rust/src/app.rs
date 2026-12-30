//! 单线程界面状态。网络、Windows OpenSSH、MCP 从不在界面线程内等待回包。
use crate::{
    activity::{Journal, Outcome},
    config,
    discovery::{self, Listener},
    ipc,
    jobs::WindowRights,
    native::{self as ui, Window},
    session::{Broker, Event, Peer, Session},
    system::{self, Account, Service},
    tools::{Grant, HostTools},
    wire,
    workspace::{Access, Workspace},
};
use std::{
    net::Ipv4Addr,
    path::PathBuf,
    sync::mpsc::SyncSender,
    time::{Duration, Instant},
};
mod checks;
mod devices;
mod identity;
mod pages;
mod panels;
mod project;
mod setup_flow;
mod tasks;
mod versions;
mod windows;
use panels::Panel;
#[cfg(test)]
mod tests;
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Page {
    Host,
    Setup,
    Client,
    Starting,
    Waiting,
    Incoming,
    Sharing,
    Connecting,
    Checking,
    Connected,
}
impl Page {
    fn client(self) -> bool {
        matches!(
            self,
            Self::Client | Self::Connecting | Self::Checking | Self::Connected
        )
    }
}
const STATUS: i32 = 10;
const HOST: i32 = 11;
const CLIENT: i32 = 12;
const LOCAL: i32 = 13;
const REFRESH: i32 = 14;
const ADVERTISE: i32 = 15;
const SETUP: i32 = 16;
const HOST_SSH: i32 = 17;
const HOST_BASIC: i32 = 18;
const HOST_NAME: i32 = 19;
const FOLDER: i32 = 20;
const REMOVE: i32 = 21;
const PROJECT: i32 = 22;
const SETTINGS: i32 = 23;
const GUIDE: i32 = 24;
const DEST: i32 = 25;
const PIN: i32 = 26;
const PRECHECK: i32 = 27;
const USER: i32 = 28;
const PORT: i32 = 29;
const PAIR: i32 = 30;
const REGISTER: i32 = 31;
const FOUND: i32 = 32;
const STOP: i32 = 33;
const DENY: i32 = 34;
const ALLOW: i32 = 35;
const CLOCK: i32 = 36;
const VERIFY: i32 = 37;
const FORGET: i32 = 38;
const CLIENT_FEATURES: i32 = 39;
const SCOPE: i32 = 40;
const TIME_LEFT: i32 = 41;
const PAGE_TITLE: i32 = 42;
const PIN_HINT: i32 = 43;
const CHECKS: i32 = 44;
const HISTORY: i32 = 45;
const PAUSE: i32 = 46;
const RECHECK: i32 = 47;
const OLDER: i32 = 48;
const NEWER: i32 = 49;
const LATEST: i32 = 50;
const CLEAR: i32 = 51;
const PANEL_INFO: i32 = 52;
const PAGE_NUMBER: i32 = 53;
const RETURN_FORM: i32 = 54;
const COPY_TEST: i32 = 55;
const RECEIPT: i32 = 56;
const WRITE: i32 = 57;
const SOURCE: i32 = 58;
const POWERSHELL: i32 = 59;
const LOG_ROW: i32 = 60;
const APPLY_PROJECT: i32 = 75;
const READ_ONLY: i32 = 76;
const TASKS: i32 = 84;
const DEVICES: i32 = 77;
const WINDOWS: i32 = 78;
const VERSIONS: i32 = 79;
const QUALITY: i32 = 80;
const START_SETUP: i32 = 81;
const STOP_SSH: i32 = 82;
const SCOPE_SSH: i32 = 83;
const KEY_INFO: i32 = 85;
const SAME_NAME: i32 = 86;
const TRUST_HOST: i32 = 87;
const INSPECT: i32 = 88;
const END_WINDOW: i32 = 89;
const PERMISSION_SUMMARY: i32 = 90;
const PERMIT_LOCATE: i32 = 91;
const PERMIT_TURN: i32 = 92;
const PERMIT_SCREENSHOT: i32 = 93;
const PERMIT_MANAGE: i32 = 94;
const PERMIT_CONTROLS: i32 = 95;
const PERMIT_POINTER: i32 = 96;
const PERMIT_TEXT: i32 = 97;
const PERMIT_CALC: i32 = 98;
const PERMIT_NOTE: i32 = 99;
const WINDOW_OPTIONS: [i32; 10] = [
    INSPECT,
    PERMIT_LOCATE,
    PERMIT_TURN,
    PERMIT_SCREENSHOT,
    PERMIT_MANAGE,
    PERMIT_CONTROLS,
    PERMIT_POINTER,
    PERMIT_TEXT,
    PERMIT_CALC,
    PERMIT_NOTE,
];
const READY: &str = "仅本次配对有效，不接管键盘和鼠标";
const TEST_PROMPT: &str = concat!(
    "请只调用一次 lan_desktop_rust 的 CommandList，核对本次配对状态。",
    "用中文概括是否暂停、本次可直接使用的窗口权限、文档和源码权限、PowerShell 检查和 SSH 验证状态，不要回显 IP、账号或路径。",
    "如果工具不可用，请说明原因并停止。不要调用其他工具、执行命令、操作桌面或读写文件。"
);

struct App {
    w: Window,
    page: Page,
    panel: Option<Panel>,
    journal: Journal,
    log_is_client: bool,
    observed: u64,
    paused: bool,
    queries: u64,
    waiting_for_query: bool,
    status: String,
    problem: bool,
    ips: Vec<Ipv4Addr>,
    local: String,
    service: Service,
    next_check: Instant,
    announce: bool,
    hostname: bool,
    folder: Option<PathBuf>,
    devices: devices::Book,
    window: Option<crate::desktop::Selection>,
    version_space: Option<Workspace>,
    access: Access,
    target: String,
    code: String,
    precheck: bool,
    rights: WindowRights,
    user: String,
    port: String,
    found: Vec<String>,
    discover: Option<Listener>,
    scan_error: bool,
    session: Option<Session>,
    peer: Option<Peer>,
    broker: Broker,
    ipc_started: bool,
    grant: Option<Grant>,
    address: String,
    mark: String,
    deadline: Option<Instant>,
    decision: Option<SyncSender<bool>>,
    verified: bool,
    pending: Option<Account>,
}
impl App {
    fn new() -> Result<Self, String> {
        let ips = discovery::interfaces();
        let local = ips.first().map(ToString::to_string).unwrap_or_default();
        let empty = ips.is_empty();
        Ok(Self {
            w: Window::new()?,
            page: Page::Host,
            panel: None,
            journal: Journal::default(),
            log_is_client: false,
            observed: 0,
            paused: false,
            queries: 0,
            waiting_for_query: false,
            status: if empty {
                "没有可用的局域网地址，请连接网络后刷新。"
            } else {
                READY
            }
            .into(),
            problem: empty,
            ips,
            local,
            service: system::service(),
            next_check: Instant::now(),
            announce: true,
            hostname: false,
            folder: None,
            devices: devices::Book::open(),
            window: None,
            version_space: None,
            access: Access::default(),
            target: String::new(),
            code: String::new(),
            precheck: false,
            rights: WindowRights::default(),
            user: String::new(),
            port: "22".into(),
            discover: None,
            scan_error: false,
            found: vec![],
            session: None,
            peer: None,
            broker: Broker::default(),
            ipc_started: false,
            grant: None,
            address: String::new(),
            mark: String::new(),
            deadline: None,
            decision: None,
            verified: false,
            pending: None,
        })
    }
    fn status(&mut self, text: impl Into<String>, error: bool) {
        self.status = text.into();
        self.problem = error;
        self.w.set(STATUS, &self.status);
        self.w
            .tone(STATUS, if error { ui::ERROR } else { ui::STATUS });
    }
    fn capture(&mut self) {
        if self.page == Page::Incoming
            && self.w.has(INSPECT)
            && let Some(target) = self.window.as_ref()
        {
            self.rights = WindowRights {
                inspect: self.w.checked(INSPECT),
                locate: self.w.checked(PERMIT_LOCATE),
                document_scroll: self.w.checked(PERMIT_TURN),
                screenshot: self.w.checked(PERMIT_SCREENSHOT),
                manage_window: self.w.checked(PERMIT_MANAGE),
                controls: self.w.checked(PERMIT_CONTROLS),
                pointer: self.w.checked(PERMIT_POINTER),
                text: self.w.checked(PERMIT_TEXT),
                calculator: self.w.checked(PERMIT_CALC),
                notepad: self.w.checked(PERMIT_NOTE),
            }
            .for_selection(target);
        }
        if self.w.has(LOCAL) {
            self.local = self.w.get(LOCAL);
            self.announce = self.w.checked(ADVERTISE);
            self.hostname = self.w.checked(HOST_NAME);
        }
        if let Some(Panel::Devices(browser)) = &mut self.panel {
            browser.capture(&self.w);
        }
        if let Some(Panel::Project(project)) = &mut self.panel {
            project.capture(&self.w);
        }
        if self.w.has(DEST) {
            self.target = self.w.get(DEST);
            self.code = self.w.get(PIN);
            self.precheck = self.w.checked(PRECHECK);
        }
        if self.w.has(USER) {
            self.user = self.w.get(USER);
            self.port = self.w.get(PORT);
        }
    }
    fn change(&mut self, page: Page, text: &str, error: bool) {
        if self.page != page {
            self.panel = None;
        }
        self.status = text.into();
        self.problem = error;
        if page != Page::Client {
            self.discover = None;
        }
        self.page = page;
        if page == Page::Client && self.discover.is_none() {
            self.scan_error = false;
            self.found.clear();
            self.discover = Some(Listener::start(self.ips.clone()));
        }
        self.draw()
    }
    fn begin_session(&mut self, session: Session) {
        self.journal = session.journal();
        self.log_is_client = self.page.client();
        self.observed = 0;
        self.paused = false;
        self.queries = 0;
        self.waiting_for_query = false;
        self.session = Some(session);
    }
    fn clear_session(&mut self) {
        self.rights = WindowRights::default();
        self.paused = false;
        self.queries = 0;
        self.waiting_for_query = false;
        self.panel = None;
        self.broker.lock().unwrap().take();
        self.peer = None;
        self.decision = None;
        self.session = None;
        self.grant = None;
        self.deadline = None;
        self.pending = None;
        self.verified = false;
        self.mark.clear();
        self.address.clear();
        self.code.clear();
        self.access = Access::default();
        self.window = None;
        self.precheck = false;
        self.user.clear();
        self.port = "22".into();
    }
    fn disconnect(&mut self, msg: &str, error: bool) {
        let client = self.page.client();
        let ssh = self.grant.is_some_and(|g| g.ssh);
        if self.session.is_some() {
            if self.active() {
                self.journal.record(
                    "连接结束",
                    if error {
                        Outcome::Unknown
                    } else {
                        Outcome::Success
                    },
                );
            } else {
                self.journal.record("建立配对", Outcome::Failed);
            }
        }
        self.clear_session();
        self.hostname = false;
        let mut report = msg.to_string();
        if ssh {
            report.push_str(" 独立 SSH 登录和会话仍由 Windows 管理。");
        }
        self.change(
            if client { Page::Client } else { Page::Host },
            &report,
            error,
        );
    }
    fn refresh(&mut self) {
        self.ips = discovery::interfaces();
        if !self.ips.iter().any(|v| v.to_string() == self.local) {
            self.local = self
                .ips
                .first()
                .map(ToString::to_string)
                .unwrap_or_default();
        }
        self.service = system::service();
        self.discover = None;
        let none = self.ips.is_empty();
        self.change(
            self.page,
            if none {
                "未找到局域网 IPv4 地址，请检查网络连接。"
            } else {
                "已重新检查本机网卡和 OpenSSH 组件。"
            },
            none,
        );
    }
    fn choose_folder(&mut self) -> Result<(), String> {
        if let Some(folder) = self.w.folder() {
            Workspace::new(folder.clone(), false)?;
            self.select_folder(folder);
        }
        Ok(())
    }
    fn share(&mut self, ssh: bool) -> Result<(), String> {
        let ip = self.local.parse().map_err(|_| "请先选择本机局域网地址。")?;
        if ssh {
            self.service = system::service();
            if self.service != Service::Running {
                self.change(Page::Setup, "请先检查被控端 OpenSSH 服务。", true);
                return Ok(());
            }
        }
        if !ssh && self.access.powershell {
            crate::powershell::executable()?;
        }
        let docs = if ssh {
            None
        } else {
            self.folder
                .as_ref()
                .map(|p| Workspace::with_access(p.clone(), self.access))
                .transpose()?
        };
        let window = if ssh { None } else { self.window.clone() };
        if let Some(target) = &window {
            target.validate()?
        }
        let versions = docs.clone();
        let tools = HostTools {
            window,
            ssh,
            hostname: !ssh && self.hostname,
            docs,
        };
        let grant = tools.grant();
        let session = Session::share(ip, tools, self.announce)?;
        if versions.is_some() {
            self.version_space = versions
        }
        self.grant = Some(grant);
        self.begin_session(session);
        self.change(Page::Starting, "正在生成本次配对信息。", false);
        Ok(())
    }
    fn start_client(&mut self) -> Result<(), String> {
        let ip: Ipv4Addr = self
            .target
            .trim()
            .parse()
            .map_err(|_| "请输入有效的被控端 IPv4 地址。")?;
        if !discovery::valid_peer(ip, &self.ips) {
            return Err("请选择本机以外的局域网 IPv4 地址。".into());
        }
        if !wire::valid_pin(&self.code) {
            return Err("请填写四位配对码，保留开头的 0。".into());
        }
        let pending = if self.precheck {
            if !system::client_ready() {
                return Err("缺少 OpenSSH 客户端，请检查主控端的 Windows 可选功能。".into());
            }
            Some(self.login_account(ip)?)
        } else {
            None
        };
        if !self.ipc_started {
            ipc::start(self.broker.clone())
                .map_err(|_| "本机 Codex 通道被占用，请检查是否已打开另一个主控窗口。")?;
            self.ipc_started = true;
        }
        self.address = ip.to_string();
        let session = Session::connect(ip, std::mem::take(&mut self.code))?;
        self.begin_session(session);
        self.pending = pending;
        self.change(Page::Connecting, "正在建立本次局域网连接。", false);
        Ok(())
    }
    fn receipt(&self) -> &'static str {
        if self.waiting_for_query {
            "等待新查询"
        } else if self.queries != 0 {
            "已收到查询"
        } else {
            "待 MCP 查询"
        }
    }
    fn copy_test(
        &mut self,
        copy: impl FnOnce(&Window, &'static str) -> bool,
    ) -> Result<(), String> {
        let session = self.session.as_ref().ok_or("当前没有活动的配对。")?;
        if !copy(&self.w, TEST_PROMPT) {
            return Err("无法复制提示词，请稍后重试。".into());
        }
        // 只认复制之后收到的新查询，不能把上一次响应当成本次测试的结果。
        self.queries = session.queries();
        self.waiting_for_query = true;
        self.w.set(RECEIPT, self.receipt());
        self.w.tone(RECEIPT, ui::NOTE);
        self.status(
            "已复制只读测试提示词。请粘贴到 Codex 并发送，再看这里的查询状态。",
            false,
        );
        Ok(())
    }
    fn register(&mut self) -> Result<(), String> {
        let path = config::target()?;
        let exe = std::env::current_exe().map_err(|_| "无法定位程序路径。")?;
        let prompt = format!(
            "向以下配置中添加 lan_desktop_rust 服务？\n{}\n\nCodex 会通过 --stdio 启动此文件\n{}\n\n配对并授权后，Codex 可以使用获准的工具和已经验证的 SSH 连接资料。只在主控电脑上操作。",
            path.display(),
            exe.display()
        );
        if self.w.confirm("接入本机 Codex", &prompt) {
            let msg = config::register(&path, &exe)?;
            self.status(msg, false);
        }
        Ok(())
    }
    fn action(&mut self, id: i32) -> Result<(), String> {
        if id == ui::TICK {
            self.tick();
            return Ok(());
        }
        if id == ui::ACTIVATED {
            self.next_check = Instant::now();
            return Ok(());
        }
        if id == ui::DPI_CHANGE || id == ui::THEME {
            self.capture();
            if id == ui::THEME {
                self.w.flip_theme();
            }
            self.draw();
            if self.page == Page::Incoming {
                self.w.focus(DENY);
            } else if id == ui::THEME {
                self.w.focus(ui::THEME);
            }
            return Ok(());
        }
        if !self.w.has(id) {
            return Ok(());
        }
        self.capture();
        if self.identity_action(id)?
            || self.tasks_action(id)?
            || self.setup_action(id)?
            || self.device_action(id)?
            || self.window_action(id)?
            || self.versions_action(id)?
            || self.panel_action(id)?
        {
            return Ok(());
        }
        match (self.page, id) {
            (Page::Host | Page::Client | Page::Setup, HOST) => {
                self.change(Page::Host, READY, false)
            }
            (Page::Host | Page::Client, CLIENT) => self.change(
                Page::Client,
                "被控电脑无需安装 Codex，连接前需对方确认",
                false,
            ),
            (Page::Host | Page::Client | Page::Setup, REFRESH) => self.refresh(),
            (Page::Host, SETUP) => self.change(
                Page::Setup,
                if self.service == Service::Running {
                    "服务已运行。可检查本机响应、收紧入站范围或单独停止服务。"
                } else {
                    "点击「分步配置」，每步先说明影响，确认后才在本机执行。"
                },
                false,
            ),
            (Page::Host | Page::Setup, SETTINGS) => {
                let ok = if self.service.optional_features() {
                    self.w.open_optional()
                } else {
                    self.w.open_services()
                };
                if !ok {
                    return Err("无法打开系统设置，请从 Windows 开始菜单打开相应功能。".into());
                }
                self.change(
                    Page::Setup,
                    "返回本窗口后会自动重新检测，无需重启远控MCP。",
                    false,
                )
            }
            (Page::Setup, KEY_INFO) => {
                let summary = system::public_host_summary()?;
                self.w.information("本机 SSH 主机指纹", &summary);
            }
            (Page::Setup, GUIDE) => {
                if !self.w.open_guide() {
                    return Err("无法打开微软帮助页面。".into());
                }
            }
            (Page::Host, FOLDER) => self.choose_folder()?,
            (Page::Host, REMOVE) => {
                self.folder = None;
                self.version_space = None;
                self.access = Access::default();
                self.change(Page::Host, "未共享文件夹。", false)
            }
            (Page::Host, HOST_NAME) => {
                self.w.enabled(
                    HOST_BASIC,
                    !self.local.is_empty()
                        && (self.folder.is_some() || self.hostname || self.window.is_some()),
                );
                self.w.set(SCOPE, self.scope_label());
            }
            (Page::Host | Page::Setup, HOST_SSH) => self.share(true)?,
            (Page::Host, HOST_BASIC) => self.share(false)?,
            (Page::Client, PRECHECK) => {
                self.draw();
                self.w.focus(if self.precheck { USER } else { PRECHECK });
            }
            (Page::Client, PAIR) => self.start_client()?,
            (Page::Client | Page::Connected, REGISTER) => self.register()?,
            (Page::Connected, COPY_TEST) => self.copy_test(Window::copy_text)?,
            (Page::Incoming, key) if WINDOW_OPTIONS.contains(&key) => {
                self.draw();
                self.w.focus(key);
            }
            (Page::Sharing, END_WINDOW) => {
                if let Some(s) = &self.session {
                    s.close_window();
                }
                self.rights = WindowRights::default();
                self.status("应用权限已撤销，其他已选权限保持不变。", false);
                self.draw();
                self.w.focus(PAUSE);
            }
            (Page::Incoming, ALLOW | DENY) => {
                if id == ALLOW && self.w.has(INSPECT) && !self.can_confirm_window() {
                    return Ok(());
                }
                if let Some(tx) = self.decision.take() {
                    let yes = id == ALLOW && self.deadline.is_some_and(|d| Instant::now() < d);
                    if let Some(s) = &self.session {
                        s.choose_window(if yes && self.w.has(INSPECT) {
                            self.rights
                        } else {
                            WindowRights::default()
                        });
                    }
                    if self.w.has(INSPECT) {
                        for key in WINDOW_OPTIONS {
                            self.w.enabled(key, false);
                        }
                    }
                    let _ = tx.try_send(yes);
                    self.w.enabled(ALLOW, false);
                    self.w.enabled(DENY, false);
                }
            }
            (Page::Connected, TRUST_HOST) if !self.verified => self.host_review()?,
            (Page::Connected, VERIFY) if !self.verified => {
                let ip = self.address.parse().map_err(|_| "连接地址无效。")?;
                let candidate = self.login_account(ip)?;
                self.verify(candidate)?;
            }
            (Page::Connected, FORGET) => {
                self.journal.record("停止提供账号信息", Outcome::Success);
                if let Some(p) = &self.peer {
                    p.forget();
                }
                self.verified = false;
                self.user.clear();
                self.port = "22".into();
                self.change(
                    Page::Connected,
                    "已停止提供账号信息。已有 SSH 会话和权限不受影响。",
                    false,
                )
            }
            (_, STOP) => self.disconnect("已断开。", false),
            _ => {}
        }
        Ok(())
    }
    fn tick(&mut self) {
        if self.poll_setup() {
            return;
        }
        let now = Instant::now();
        if self.panel.is_none()
            && matches!(self.page, Page::Host | Page::Setup)
            && now >= self.next_check
        {
            self.next_check = now + Duration::from_secs(3);
            let service = system::service();
            if service != self.service {
                self.capture();
                self.service = service;
                self.status(service.summary(), false);
                self.draw();
            }
        }
        if self.page == Page::Client {
            let update = self
                .discover
                .as_ref()
                .and_then(|d| d.updates.try_iter().last());
            if let Some(result) = update {
                self.scan_error = result.is_err();
                self.found = result
                    .unwrap_or_default()
                    .into_iter()
                    .map(|ip| ip.to_string())
                    .collect();
                if self.w.has(DEST) {
                    self.target = self.w.get(DEST);
                    self.w.choices(DEST, &self.target, &self.found, true);
                    self.w.set(FOUND, &self.candidates());
                }
                if let Some(Panel::Devices(v)) = &mut self.panel {
                    v.update_presence(&self.found, &self.w)
                }
            }
        }
        for _ in 0..32 {
            let Some(event) = self.session.as_ref().and_then(|s| s.events.try_recv().ok()) else {
                break;
            };
            self.event(event)
        }
        self.update_activity();
        if matches!(self.page, Page::Sharing | Page::Connected)
            && self.panel.is_none()
            && self.grant.is_some_and(|g| g.window)
        {
            let current = self.active_window_rights();
            if self.rights != current {
                self.rights = current;
                self.draw();
            }
        }
        self.poll_tasks();
        self.poll_public_host();
        self.poll_login();
        if self.active()
            && self.panel.is_none()
            && let Some(s) = &self.session
        {
            self.w.set(QUALITY, &s.quality())
        }
        self.countdown()
    }
    fn event(&mut self, event: Event) {
        match event {
            Event::Waiting { pin, expires } => {
                self.code = pin;
                self.deadline = Some(expires);
                self.change(
                    Page::Waiting,
                    "仅向你信任的人提供配对码，输错 5 次将失效。",
                    false,
                )
            }
            Event::Incoming {
                ip,
                mark,
                deadline,
                decision,
            } => {
                self.address = ip.to_string();
                self.mark = mark;
                self.deadline = Some(deadline);
                self.rights = WindowRights::default();
                self.decision = Some(decision);
                self.code.clear();
                self.change(
                    Page::Incoming,
                    if self.session.as_ref().is_some_and(Session::choosing_window) {
                        "仅本次连接有效。勾选后可直接执行，未勾选的操作会拒绝。"
                    } else {
                        "未约定的请求请拒绝。确认倒计时结束后自动拒绝。"
                    },
                    false,
                );
                self.w.notify();
                self.w.focus(DENY);
            }
            Event::Checking(mark) => {
                self.mark = mark;
                self.deadline = Some(Instant::now() + wire::DECISION);
                self.change(
                    Page::Checking,
                    "请在被控电脑上核对。两边指纹不一致时请断开。",
                    false,
                )
            }
            Event::Approved(ip) => {
                self.address = ip.to_string();
                self.deadline = None;
                self.decision = None;
                self.change(
                    Page::Sharing,
                    "共享中。关闭此窗口或点「停止共享」可结束本次协作。",
                    false,
                );
                if self.session.is_some() && self.grant.is_some_and(|g| g.ssh) {
                    self.show_identity();
                }
            }
            Event::Connected(grant, peer) => {
                if let Ok(ip) = self.address.parse() {
                    self.devices.remember(ip)
                }
                self.peer = Some(peer.clone());
                *self.broker.lock().unwrap() = Some(peer);
                self.grant = Some(grant);
                self.deadline = None;
                self.change(Page::Connected, "连接已建立。请保持两端程序运行。", false);
                if let Some(a) = self.pending.take() {
                    if !grant.ssh {
                        self.status("对方未授权系统账号，已跳过 SSH 验证。", true)
                    } else if let Err(e) = self.verify(a) {
                        self.status(e, true)
                    }
                }
            }
            Event::Notice(text) => self.status(text, false),
            Event::End(msg) => self.disconnect(&msg, true),
        }
    }
}
pub fn run() -> Result<(), String> {
    let mut app = App::new()?;
    app.draw();
    app.w.show();
    loop {
        let id = app.w.next();
        if id == ui::CLOSE {
            break;
        }
        if let Err(message) = app.action(id) {
            app.status(message, true);
        }
    }
    app.clear_session();
    Ok(())
}
