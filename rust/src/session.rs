//! 配对和断开由窗口所有。只允许一个活动对端；被控端始终手动核对、确认。
use crate::{
    activity::{Journal, Outcome},
    common::{REQUEST_CAP, RESPONSE_CAP, recv, send},
    discovery::{self, Advert},
    system::{self, Account},
    tools::{Call, Grant, HostTools},
    wire::{self, GuestStream, HostStream, Invitation, Ticket},
};
use serde_json::{Value, json};
use std::{
    io,
    net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
pub const PORT: u16 = 43761;
#[cfg(test)]
#[path = "session/tests.rs"]
pub(crate) mod tests;
const CLOSED: &str = "本次连接已结束。";
const NETWORK: &str = "连接已断开，请检查局域网或重新配对。";
const PAUSED: &str = "被控端已暂停基础协作，请等待对方继续。";
const VERSION: u64 = 3;
#[path = "session/disclosure.rs"]
mod disclosure;
#[path = "session/quality.rs"]
mod quality;
#[path = "session/review.rs"]
pub(crate) mod review;
use crate::jobs::{Queue, WINDOW_POLICY, WindowRights};

pub enum Event {
    Waiting {
        pin: String,
        expires: Instant,
    },
    Incoming {
        ip: Ipv4Addr,
        mark: String,
        deadline: Instant,
        decision: SyncSender<bool>,
    },
    Checking(String),
    Approved(Ipv4Addr),
    Connected(Grant, Peer),
    Notice(&'static str),
    End(String),
}
#[derive(Default)]
struct Lifetime {
    ended: AtomicBool,
    journal: Journal,
    jobs: Queue,
    task_revision: AtomicU64,
    meter: Mutex<quality::Meter>,
    can_pause: AtomicBool,
    window_choice: Mutex<Option<WindowRights>>,
    peer_rights: Mutex<WindowRights>,
    paused: AtomicBool,
    pause_epoch: AtomicU64,
    queries: AtomicU64,
    socket: Mutex<Option<TcpStream>>,
    revision: AtomicU64,
    account: Mutex<Option<review::Released>>,
    disclosure: Mutex<disclosure::Disclosure>,
}
impl Lifetime {
    // 只在成功提交 / 取消任务后通知任务页。空列表无需定时向对端查询。
    fn note_task(&self, call: &Call, outcome: Outcome) {
        if outcome == Outcome::Success
            && matches!(
                call,
                Call::CommandStart(_)
                    | Call::CommandCancel { .. }
                    | Call::Window { .. }
                    | Call::Click { .. }
                    | Call::Locate { .. }
                    | Call::FillSearch { .. }
                    | Call::AdjustSlider { .. }
                    | Call::Scroll { .. }
                    | Call::Snapshot { .. }
                    | Call::Screenshot { .. }
                    | Call::MovePointer { .. }
                    | Call::DragSlider { .. }
                    | Call::FillText { .. }
            )
        {
            self.task_revision.fetch_add(1, Ordering::Release);
        }
    }
    fn paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }
    fn observe_pause(&self, paused: bool) {
        if self.paused.swap(paused, Ordering::AcqRel) != paused {
            self.journal.record(
                if paused {
                    "对方暂停协作"
                } else {
                    "对方继续协作"
                },
                Outcome::Success,
            );
        }
    }
    fn stopped(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }
    fn watch(&self, tcp: &TcpStream) -> io::Result<()> {
        let mut slot = self.socket.lock().unwrap();
        if self.stopped() {
            return Err(io::Error::other(CLOSED));
        }
        *slot = Some(tcp.try_clone()?);
        Ok(())
    }
    fn detach(&self) {
        self.socket.lock().unwrap().take();
    }
    fn reset(&self) -> u64 {
        let mut lock = self.account.lock().unwrap();
        let rev = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        *lock = None;
        rev
    }
    fn stop(&self) {
        self.ended.store(true, Ordering::Release);
        self.jobs.revoke();
        self.reset();
        if let Some(tcp) = self.socket.lock().unwrap().take() {
            let _ = tcp.shutdown(Shutdown::Both);
        }
    }
}
enum Request {
    Tool(Call, SyncSender<Result<Value, String>>),
    PublicHost(u16, SyncSender<disclosure::Reply>),
}
#[derive(Clone)]
pub struct Peer {
    ip: Ipv4Addr,
    grant: Grant,
    life: Arc<Lifetime>,
    tx: SyncSender<Request>,
    public_host: bool,
    window_actions: bool,
    window_forms: bool,
    browser_search: bool,
}
impl Peer {
    pub(crate) fn window_rights(&self) -> WindowRights {
        if self.life.stopped() || self.life.paused() {
            WindowRights::default()
        } else {
            *self.life.peer_rights.lock().unwrap()
        }
    }
    pub fn call(&self, call: Call) -> Result<Value, String> {
        if self.life.stopped() {
            return Err(CLOSED.into());
        }
        if matches!(call, Call::Click { .. } | Call::Scroll { .. }) && !self.window_actions {
            return Err("本次配对没有启用控件点击和滚动。".into());
        }
        if matches!(
            call,
            Call::Locate { .. }
                | Call::AdjustSlider { .. }
                | Call::FillSearch { .. }
                | Call::MovePointer { .. }
                | Call::DragSlider { .. }
                | Call::FillText { .. }
        ) && !self.window_forms
        {
            return Err("当前选定窗口或版本未提供该操作。".into());
        }
        if matches!(call, Call::FillSearch { .. }) && !self.browser_search {
            return Err("当前窗口未开放网页搜索框。".into());
        }
        let rights = matches!(call, Call::CommandList {});
        // 查询开始时尚未确认的资料，不会被附加到在途的旧请求。
        let reviewed = if rights && self.grant.ssh {
            self.life.account.lock().unwrap().clone()
        } else {
            None
        };
        let (reply, answer) = mpsc::sync_channel(1);
        self.tx
            .try_send(Request::Tool(call, reply))
            .map_err(|_| "当前连接已断开或忙碌。")?;
        let mut result = answer
            .recv_timeout(Duration::from_secs(16))
            .map_err(|_| "本次请求没有收到回复，请核实连接。")?;
        if self.life.stopped() {
            return Err(CLOSED.into());
        }
        if rights && let Ok(view) = &mut result {
            // 未选择窗口、已暂停和撤销时，同样明确返回空清单。
            self.window_rights().publish(view, self.browser_search);
            // 主机记录的本地复核不占用网络收发线程，不阻塞心跳。
            if let Some(grant) = reviewed
                && let Some(info) = self.rechecked_account(&grant)
            {
                view["system_ssh"] = info;
            }
            if self.life.stopped() {
                return Err(CLOSED.into());
            }
            self.life.queries.fetch_add(1, Ordering::Release);
        }
        result
    }
    pub fn forget(&self) {
        self.life.reset();
    }
    pub fn current(&self, revision: u64) -> bool {
        !self.life.stopped() && self.life.revision.load(Ordering::Acquire) == revision
    }
}
pub type Broker = Arc<Mutex<Option<Peer>>>;

pub struct Session {
    life: Arc<Lifetime>,
    pub events: Receiver<Event>,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Session {
    pub(crate) fn choosing_window(&self) -> bool {
        !self.life.stopped() && self.life.window_choice.lock().unwrap().is_some()
    }
    pub(crate) fn choose_window(&self, rights: WindowRights) {
        if let Some(choice) = self.life.window_choice.lock().unwrap().as_mut() {
            *choice = rights;
        }
    }
    pub(crate) fn window_rights(&self) -> WindowRights {
        if self.life.stopped() || self.life.paused() {
            WindowRights::default()
        } else {
            self.life.jobs.window_rights()
        }
    }
    pub(crate) fn close_window(&self) {
        if self.life.jobs.close_window() {
            self.life.journal.record("撤销窗口共享", Outcome::Success);
        }
    }
    pub fn local_queue(&self) -> Queue {
        self.life.jobs.clone()
    }
    pub fn quality(&self) -> String {
        if self.life.stopped() {
            return "已断开".into();
        }
        self.life
            .meter
            .lock()
            .unwrap()
            .read()
            .map_or_else(|| "测量延迟中".into(), |q| q.label())
    }
    pub fn journal(&self) -> Journal {
        self.life.journal.clone()
    }
    pub fn task_revision(&self) -> u64 {
        self.life.task_revision.load(Ordering::Acquire)
    }
    pub fn queries(&self) -> u64 {
        self.life.queries.load(Ordering::Acquire)
    }
    pub fn paused(&self) -> bool {
        self.life.paused()
    }
    /// 只有已授权基础协作的被控端有本机暂停开关。不中断已进入文件系统的操作。
    pub fn set_paused(&self, on: bool) -> Result<(), String> {
        if self.life.stopped() || !self.life.can_pause.load(Ordering::Acquire) {
            return Err("只有正在共享基础权限的被控端可以暂停。".into());
        }
        if self.life.paused.swap(on, Ordering::AcqRel) != on {
            if on {
                self.life.pause_epoch.fetch_add(1, Ordering::AcqRel);
                self.life.jobs.pause();
            }
            self.life
                .journal
                .record(if on { "暂停协作" } else { "继续协作" }, Outcome::Success);
        }
        Ok(())
    }
    fn start(
        worker: impl FnOnce(Arc<Lifetime>, Sender<Event>) -> Result<(), String> + Send + 'static,
    ) -> Self {
        let life = Arc::new(Lifetime::default());
        let (ui, events) = mpsc::channel();
        let token = life.clone();
        thread::spawn(move || {
            let outcome = worker(token.clone(), ui.clone());
            let reason = if token.stopped() {
                CLOSED.into()
            } else {
                outcome.err().unwrap_or_else(|| CLOSED.into())
            };
            token.stop();
            let _ = ui.send(Event::End(reason));
        });
        Self { life, events }
    }
    pub fn stop(&self) {
        self.life.stop();
    }
    pub fn share(ip: Ipv4Addr, tools: HostTools, announce: bool) -> Result<Self, String> {
        if !ip.is_private() || !discovery::interfaces().contains(&ip) {
            return Err("请选择本机正在使用的局域网地址。".into());
        }
        if !tools.grant().any() {
            return Err("请至少选择一项共享内容。".into());
        }
        let listener = TcpListener::bind((ip, PORT))
            .map_err(|_| "监听失败，请检查网卡，或关闭已在共享的旧版程序。")?;
        Ok(Self::start(move |life, ui| {
            host(listener, ip, tools, announce, life, ui)
        }))
    }
    pub fn connect(ip: Ipv4Addr, pin: String) -> Result<Self, String> {
        if !discovery::valid_peer(ip, &discovery::interfaces()) {
            return Err("请输入局域网内另一台电脑的 IPv4 地址。".into());
        }
        if !wire::valid_pin(&pin) {
            return Err("配对码应为四位数字，请保留开头的 0。".into());
        }
        Ok(Self::start(move |life, ui| {
            guest(SocketAddrV4::new(ip, PORT), pin, life, ui)
        }))
    }
}

fn incoming_ok(local: Ipv4Addr, peer: Ipv4Addr) -> bool {
    #[cfg(test)]
    if local == Ipv4Addr::LOCALHOST && peer == local {
        return true;
    }
    peer.is_private() && peer != local && !discovery::interfaces().contains(&peer)
}

fn host(
    listener: TcpListener,
    ip: Ipv4Addr,
    tools: HostTools,
    announce: bool,
    life: Arc<Lifetime>,
    ui: Sender<Event>,
) -> Result<(), String> {
    let invitation = Invitation::create().map_err(|_| "本次 TLS 初始化失败。")?;
    listener
        .set_nonblocking(true)
        .map_err(|_| "无法监听配对端口。")?;
    let mut ticket = Ticket::new().map_err(|_| "生成配对码失败。")?;
    ui.send(Event::Waiting {
        pin: ticket.code.clone(),
        expires: ticket.expires,
    })
    .map_err(|_| CLOSED)?;
    let mut advert = if announce { Advert::new(ip).ok() } else { None };
    if announce && advert.is_none() {
        let _ = ui.send(Event::Notice("自动发现不可用，请在主控端直接输入 IP。"));
    }
    let mut next = Instant::now();
    while !life.stopped() && ticket.open() {
        if Instant::now() >= next {
            if let Some(a) = &advert
                && a.announce().is_err()
            {
                advert = None;
                let _ = ui.send(Event::Notice("自动发现不可用，可直接输入 IP。"));
            }
            next = Instant::now() + Duration::from_secs(2);
        }
        let (tcp, remote) = match listener.accept() {
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(45));
                continue;
            }
            Err(_) => return Err("等待配对时连接中断。".into()),
        };
        let SocketAddr::V4(source) = remote else {
            continue;
        };
        let remote = *source.ip();
        if !incoming_ok(ip, remote) {
            continue;
        }
        life.watch(&tcp).map_err(|_| NETWORK)?;
        let Ok((mut tls, mark)) = invitation.accept(tcp) else {
            life.detach();
            continue;
        };
        let Ok(req) = recv(&mut tls, 256) else {
            life.detach();
            continue;
        };
        let window_actions = tools.window.as_ref().is_some_and(|t| t.interactive());
        if req["v"] != VERSION
            || (tools.grant().project() && req["project"] != true)
            || (tools.window.is_some() && req["window_permissions"] != WINDOW_POLICY)
            || (window_actions && (req["window_actions"] != 1 || req["window_forms"] != 1))
        {
            let _ = send(&mut tls, &json!({"state":"update"}), 256);
            life.detach();
            continue;
        }
        if !ticket.consume(req["pin"].as_str().unwrap_or("")) {
            let _ = send(&mut tls, &json!({"state":"invalid"}), 256);
            life.detach();
            continue;
        }
        drop(listener);
        drop(advert);
        let (decision, answer) = mpsc::sync_channel(1);
        send(&mut tls, &json!({"state":"pending"}), 256).map_err(|_| NETWORK)?;
        let deadline = Instant::now() + wire::DECISION;
        let window_forms = window_actions && req["window_forms"] == 1;
        *life.window_choice.lock().unwrap() =
            tools.window.as_ref().map(|_| WindowRights::default());
        ui.send(Event::Incoming {
            ip: remote,
            mark,
            deadline,
            decision,
        })
        .map_err(|_| CLOSED)?;
        let allowed = loop {
            if life.stopped() || Instant::now() >= deadline {
                break false;
            }
            match answer.recv_timeout(Duration::from_millis(70)) {
                Ok(v) => break v && Instant::now() < deadline && !life.stopped(),
                Err(RecvTimeoutError::Disconnected) => break false,
                Err(RecvTimeoutError::Timeout) => {}
            }
        };
        let choice = life
            .window_choice
            .lock()
            .unwrap()
            .take()
            .unwrap_or_default();
        if !allowed {
            let _ = send(&mut tls, &json!({"state":"denied"}), 256);
            return Err("未授权或确认超时。原配对码已失效。".into());
        }
        let public_host = tools.grant().ssh && req["public_host"] == 1;
        let mut info = json!({"state":"approved","grant":tools.grant()});
        if let Some(target) = tools.window.as_ref() {
            info["window_policy"] = json!(WINDOW_POLICY);
            info["window_permissions"] = json!(choice.for_selection(target));
        }
        if window_actions {
            info["window_actions"] = json!(1);
        }
        if window_forms {
            info["window_forms"] = json!(1);
            info["browser_search"] =
                json!(tools.window.as_ref().is_some_and(|w| w.browser_search()));
        }
        if public_host {
            info["public_host"] = json!(1)
        }
        send(&mut tls, &info, 1024).map_err(|_| NETWORK)?;
        if recv(&mut tls, 128).map_err(|_| NETWORK)? != json!({"ack":true}) {
            return Err("主控端确认失败。".into());
        }
        life.can_pause.store(!tools.grant().ssh, Ordering::Release);
        life.journal.record("确认配对", Outcome::Success);
        if let Some(target) = tools.window.as_ref() {
            if life.stopped() || !life.jobs.bind_window(target, choice) {
                return Err(CLOSED.into());
            }
            life.journal.record(
                if life.jobs.window_rights().any() {
                    "窗口权限已生效"
                } else {
                    "未授权窗口操作"
                },
                Outcome::Success,
            );
        }
        ui.send(Event::Approved(remote)).map_err(|_| CLOSED)?;
        return serve(
            tls,
            tools,
            &life,
            req["pause_status"] == true,
            public_host,
            window_forms,
        );
    }
    Err("配对码已过期或输错 5 次。请重新开始共享。".into())
}
fn serve(
    mut tls: HostStream,
    tools: HostTools,
    life: &Lifetime,
    pause_status: bool,
    public_host: bool,
    window_forms: bool,
) -> Result<(), String> {
    tls.sock
        .set_read_timeout(Some(Duration::from_secs(15)))
        .map_err(|_| NETWORK)?;
    while !life.stopped() {
        let msg = recv(&mut tls, REQUEST_CAP).map_err(|_| NETWORK)?;
        if life.stopped() {
            break;
        }
        let reply = if msg["ping"] == true
            && msg
                .as_object()
                .is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "ping" | "last_us")))
        {
            if let Some(last) = msg["last_us"].as_u64() {
                life.meter.lock().unwrap().sample(last)
            }
            // 兼容旧版严格匹配的心跳。是否允许实际操作始终由被控端判断。
            if pause_status && life.paused() {
                json!({"pong":true,"paused":true})
            } else if tools.window.is_some() && !life.jobs.window_rights().any() {
                json!({"pong":true,"window_closed":true})
            } else {
                json!({"pong":true})
            }
        } else if public_host
            && tools.grant().ssh
            && let Some(port) = disclosure::requested_port(&msg)
        {
            life.disclosure.lock().unwrap().poll(port)
        } else {
            host_reply(&tools, life, msg, window_forms)
        };
        if life.stopped() {
            break;
        }
        send(&mut tls, &reply, RESPONSE_CAP).map_err(|_| NETWORK)?;
    }
    Ok(())
}
fn host_reply(tools: &HostTools, life: &Lifetime, message: Value, window_forms: bool) -> Value {
    let req = match Call::parse(message) {
        Ok(call) => call,
        Err(err) => {
            life.journal.record("无效请求", Outcome::Blocked);
            return json!({"error":err});
        }
    };
    if life.stopped() {
        return json!({"error":CLOSED});
    }
    if !window_forms
        && matches!(
            req,
            Call::Locate { .. }
                | Call::AdjustSlider { .. }
                | Call::FillSearch { .. }
                | Call::MovePointer { .. }
                | Call::DragSlider { .. }
                | Call::FillText { .. }
        )
    {
        life.journal.record(req.label(), Outcome::Blocked);
        return json!({"error":"本次连接没有协商此窗口功能。"});
    }
    let epoch = life.pause_epoch.load(Ordering::Acquire);
    if life.paused() {
        if matches!(req, Call::CommandList {}) {
            life.journal.record(req.label(), Outcome::Success);
            return json!({"ok":Grant::paused_listing()});
        }
        life.journal.record(req.label(), Outcome::Blocked);
        return json!({"error":PAUSED,"paused":true});
    }
    let result = tools.call_until(&req, &life.jobs, &life.journal, &|| {
        life.stopped() || life.paused() || life.pause_epoch.load(Ordering::Acquire) != epoch
    });
    if life.paused() || life.pause_epoch.load(Ordering::Acquire) != epoch {
        life.journal.record(req.label(), Outcome::Blocked);
        return json!({"error":"权限刚刚暂停过。已开始的写入可能完成，请先核对文件和操作记录。","paused":life.paused()});
    }
    let outcome = Outcome::from_result(&result);
    life.journal.record(req.label(), outcome);
    life.note_task(&req, outcome);
    match result {
        Ok(data) => {
            let mut reply = json!({"ok":data});
            if matches!(req, Call::CommandList {}) && tools.grant().window {
                reply["window_permissions"] = json!(life.jobs.window_rights());
            }
            reply
        }
        Err(text) => json!({"error":text}),
    }
}
fn guest(
    target: SocketAddrV4,
    pin: String,
    life: Arc<Lifetime>,
    ui: Sender<Event>,
) -> Result<(), String> {
    let tcp = TcpStream::connect_timeout(&target.into(), Duration::from_secs(6))
        .map_err(|_| "联系不到被控端。请确认 IP 和对方窗口上的配对码。")?;
    life.watch(&tcp).map_err(|_| NETWORK)?;
    let (mut tls, mark) =
        wire::connect(tcp).map_err(|_| "安全连接失败，请核实两台电脑都在使用 Rust 版。")?;
    send(
        &mut tls,
        &json!({"v":VERSION,"pin":pin,"pause_status":true,"project":true,"public_host":1,"window_actions":1,"window_forms":1,"window_permissions":WINDOW_POLICY}),
        256,
    )
    .map_err(|_| NETWORK)?;
    match recv(&mut tls, 256).map_err(|_| NETWORK)?["state"].as_str() {
        Some("pending") => (),
        Some("update") => return Err("请确认两台电脑使用同一版 EXE。".into()),
        _ => return Err("配对码错误、已过期或两端版本不同。".into()),
    }
    tls.sock
        .set_read_timeout(Some(wire::DECISION + Duration::from_secs(5)))
        .map_err(|_| NETWORK)?;
    ui.send(Event::Checking(mark)).map_err(|_| CLOSED)?;
    let approved = recv(&mut tls, 1024).map_err(|_| NETWORK)?;
    if approved["state"] != "approved" || life.stopped() {
        return Err("被控端拒绝或确认超时。".into());
    }
    let grant: Grant =
        serde_json::from_value(approved["grant"].clone()).map_err(|_| "授权格式无效。")?;
    if !grant.any() {
        return Err("被控端没有授权。".into());
    }
    if grant.window {
        if approved["window_policy"] != WINDOW_POLICY {
            return Err("窗口授权版本不一致，请两台电脑使用同一版程序。".into());
        }
        let rights: WindowRights = serde_json::from_value(approved["window_permissions"].clone())
            .map_err(|_| "共享窗口需要两端都更新到支持配对权限的版本。")?;
        if rights
            != rights.normalized(approved["window_actions"] == 1 && approved["window_forms"] == 1)
        {
            return Err("窗口授权不一致。".into());
        }
        *life.peer_rights.lock().unwrap() = rights;
    }
    send(&mut tls, &json!({"ack":true}), 128).map_err(|_| NETWORK)?;
    tls.sock
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|_| NETWORK)?;
    let (tx, rx) = mpsc::sync_channel(1);
    let peer = Peer {
        ip: *target.ip(),
        public_host: grant.ssh && approved["public_host"] == 1,
        window_actions: grant.window && approved["window_actions"] == 1,
        window_forms: grant.window
            && approved["window_actions"] == 1
            && approved["window_forms"] == 1,
        browser_search: grant.window
            && approved["window_forms"] == 1
            && approved["browser_search"] == true,
        grant,
        life: life.clone(),
        tx,
    };
    life.journal.record("确认配对", Outcome::Success);
    ui.send(Event::Connected(grant, peer)).map_err(|_| CLOSED)?;
    let mut next_ping = Instant::now();
    while !life.stopped() {
        if Instant::now() >= next_ping {
            ping(&mut tls, grant, &life)?;
            next_ping = Instant::now() + Duration::from_secs(3);
        }
        match rx.recv_timeout(next_ping.saturating_duration_since(Instant::now())) {
            Ok(Request::PublicHost(port, respond)) => {
                if grant.ssh && approved["public_host"] == 1 && !life.stopped() {
                    let reply = disclosure::request(&mut tls, port)?;
                    let _ = respond.send(reply);
                }
            }
            Ok(Request::Tool(req, respond)) => {
                let answer = exchange(&mut tls, &req, grant, &life);
                let outcome = match &answer {
                    Ok(Ok(_)) => Outcome::Success,
                    Ok(Err(_)) if life.paused() => Outcome::Blocked,
                    Ok(Err(_)) => Outcome::Failed,
                    Err(_) => Outcome::Unknown,
                };
                life.journal.record(req.label(), outcome);
                life.note_task(&req, outcome);
                let result = answer?;
                if !life.stopped() {
                    let _ = respond.send(result);
                }
            }
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}
fn ping(tls: &mut GuestStream, grant: Grant, life: &Lifetime) -> Result<(), String> {
    let last = life.meter.lock().unwrap().read().map(|q| q.last_us());
    let start = Instant::now();
    send(tls, &json!({"ping":true,"last_us":last}), 128).map_err(|_| NETWORK)?;
    let status = recv(tls, 128).map_err(|_| NETWORK)?;
    let paused = !grant.ssh && status == json!({"pong":true,"paused":true});
    if grant.window && status == json!({"pong":true,"window_closed":true}) {
        *life.peer_rights.lock().unwrap() = WindowRights::default();
    } else if !paused && status != json!({"pong":true}) {
        return Err(NETWORK.into());
    }
    life.meter
        .lock()
        .unwrap()
        .sample(start.elapsed().as_micros().max(1) as u64);
    life.observe_pause(paused);
    Ok(())
}
fn exchange(
    tls: &mut GuestStream,
    req: &Call,
    grant: Grant,
    life: &Lifetime,
) -> Result<Result<Value, String>, String> {
    if life.stopped() {
        return Err(CLOSED.into());
    }
    if matches!(req, Call::ConnectionStatus {}) {
        ping(tls, grant, life)?;
        let state = life
            .meter
            .lock()
            .unwrap()
            .read()
            .map(|v| v.data(life.paused()))
            .ok_or("还没有心跳数据。")?;
        return Ok(Ok(state));
    }
    let msg = serde_json::to_value(req).map_err(|_| "参数错误。")?;
    send(tls, &msg, REQUEST_CAP).map_err(|_| NETWORK)?;
    if matches!(req, Call::CommandList {}) {
        // 明确查询与静默心跳分开。两端都能看到查询，并且只认可本次授权或被控端暂停。
        let mut receipt = recv(tls, 4096).map_err(|_| NETWORK)?;
        if !grant.ssh && receipt == json!({"ok":Grant::paused_listing()}) {
            life.observe_pause(true);
            let mut view = Grant::paused_listing();
            grant.with_capabilities(&mut view);
            return Ok(Ok(view));
        }
        let mut result = grant.listing();
        let received = if grant.window {
            let v = receipt
                .as_object_mut()
                .and_then(|o| o.remove("window_permissions"))
                .ok_or(NETWORK)?;
            Some(serde_json::from_value::<WindowRights>(v).map_err(|_| NETWORK)?)
        } else {
            None
        };
        if receipt != json!({"ok":&result}) {
            return Err("本次授权已变化，请重新配对。".into());
        }
        life.observe_pause(false);
        result["paused"] = Value::Bool(false);
        if let Some(rights) = received {
            let mut original = life.peer_rights.lock().unwrap();
            if rights.any() && rights != *original {
                return Err("本次窗口授权与配对时不一致。".into());
            }
            *original = rights;
        }
        grant.with_capabilities(&mut result);
        // 远端只能确认授权范围。本地账号须在返回调用方之前单独复核。
        return Ok(Ok(result));
    }
    let reply = recv(tls, RESPONSE_CAP).map_err(|_| NETWORK)?;
    life.observe_pause(!grant.ssh && reply["paused"] == true);
    if let Some(ok) = reply.get("ok") {
        if ok.pointer("/result/png_base64").is_some()
            && (!grant.window || !matches!(req, Call::CommandResult(_)))
        {
            return Ok(Err("本次请求不接收窗口图片。".into()));
        }
        Ok(Ok(ok.clone()))
    } else {
        Ok(Err(reply["error"]
            .as_str()
            .unwrap_or("对方工具未返回结果。")
            .to_string()))
    }
}
