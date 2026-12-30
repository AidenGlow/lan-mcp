//! 主控端本机的 SSH 核对流程。仅可本地登记主机身份，登录仍需独立系统授权。
//! 通过最后一个本机确认之前，CommandList 一律看不到候选账号。
use super::*;
use crate::system::{
    HostKey,
    trust::{self, Existing},
};
use std::sync::mpsc::TryRecvError;

const TTL: Duration = Duration::from_secs(300);
const EXPIRED: &str = "本次验证已过期或被取消。请回到会话重新检查。";
const CHANGED: &str = "核对后本机信任记录发生了变化。已停止，请重新核实主机身份。";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Trust,
    Login,
    Files,
    Release,
}
pub const STEPS: [Step; 4] = [Step::Trust, Step::Login, Step::Files, Step::Release];
impl Step {
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Trust => "登记或核对主机信任",
            Self::Login => "检查登录授权",
            Self::Files => "检查 SFTP",
            Self::Release => "同意提供连接信息",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Trust => "首次连接需双方确认公钥，已有记录只核对",
            Self::Login => "严格校验主机，使用已授权的公钥验证登录",
            Self::Files => "检查远端当前目录，不写入文件",
            Self::Release => "本次连接中允许 Codex 读取账号、地址和端口",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Working(Step),
    Confirm(Step),
    Blocked(Step),
    Trusted,
    Shared,
}
type Check = Result<Existing, String>;
enum Report {
    Existing(Existing),
    Missing,
    Offered(HostKey),
    Saved(Existing),
}
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub enum FirstUse {
    #[default]
    None,
    Request,
    Waiting,
    Compare(HostKey),
    Writing(HostKey),
    Registered,
}
impl FirstUse {
    pub fn hint(&self) -> Option<&'static str> {
        match self {
            Self::Request => Some("当前地址没有 SSH 记录。可向已配对的被控端申请核对主机公钥。"),
            Self::Waiting => Some("请在被控电脑上确认是否提供公开主机指纹。90 秒内未确认将停止。"),
            Self::Compare(_) => {
                Some("请核对两端同类型的完整指纹。仅在一致时保存到本机主机信任文件。")
            }
            Self::Writing(_) => Some("正在本机保存并复核主机身份。不会更改被控端的登录权限。"),
            Self::Registered => Some("已登记主机身份。远端账号仍需独立的系统登录授权。"),
            Self::None => None,
        }
    }
}

#[derive(Clone)]
pub(super) struct Released {
    account: Account,
    keys: Existing,
    revision: u64,
}
impl Peer {
    pub fn account_available(&self) -> bool {
        !self.life.stopped() && self.life.account.lock().unwrap().is_some()
    }
    pub(super) fn rechecked_account(&self, grant: &Released) -> Option<Value> {
        let deadline = Instant::now() + Duration::from_secs(4);
        let cancelled = || !self.current(grant.revision) || Instant::now() >= deadline;
        let result = trust::current(&grant.account.destination(), &cancelled);
        let matches = !cancelled() && result.as_ref().is_ok_and(|keys| keys == &grant.keys);
        self.finish_recheck(grant, matches)
    }
    fn finish_recheck(&self, grant: &Released, matches: bool) -> Option<Value> {
        let mut slot = self.life.account.lock().unwrap();
        if !self.current(grant.revision) || slot.as_ref()?.revision != grant.revision {
            return None;
        }
        if matches {
            return Some(grant.account.context());
        }
        // 复核期间用户可能已经重新验证过。务必只撤销与此请求同一轮的结果。
        self.life.revision.fetch_add(1, Ordering::AcqRel);
        *slot = None;
        drop(slot);
        self.life.journal.record("主机信任复核", Outcome::Blocked);
        None
    }
}

pub struct Review {
    peer: Peer,
    target: SocketAddrV4,
    account: Option<Account>,
    revision: u64,
    expires: Instant,
    existing: Option<Existing>,
    worker: Option<Receiver<Result<Report, String>>>,
    first: FirstUse,
    state: State,
    error: String,
}

impl Peer {
    pub fn review(&self, account: Account) -> Result<Review, String> {
        if !account.matches(self.ip) {
            return Err("账号地址与已配对的电脑不符。".into());
        }
        self.begin_review(account.destination(), Some(account))
    }
    pub fn review_host(&self, port: &str) -> Result<Review, String> {
        self.begin_review(
            SocketAddrV4::new(self.ip, Account::port_number(port)?),
            None,
        )
    }
    fn begin_review(
        &self,
        target: SocketAddrV4,
        account: Option<Account>,
    ) -> Result<Review, String> {
        if target.ip() != &self.ip || !self.grant.ssh || self.life.stopped() {
            return Err("连接已结束，或本次未授权这个地址的系统账号。".into());
        }
        if !system::client_ready() {
            return Err("主控端缺少 Windows OpenSSH 客户端。".into());
        }
        let mut review = Review {
            peer: self.clone(),
            target,
            account,
            revision: self.life.reset(),
            expires: Instant::now() + TTL,
            existing: None,
            worker: None,
            first: FirstUse::None,
            state: State::Working(Step::Trust),
            error: String::new(),
        };
        review.start(Step::Trust)?;
        Ok(review)
    }
}
impl Drop for Review {
    fn drop(&mut self) {
        if self.state != State::Shared {
            let life = &self.peer.life;
            let mut slot = life.account.lock().unwrap();
            if life.revision.load(Ordering::Acquire) == self.revision {
                life.revision.fetch_add(1, Ordering::AcqRel);
                *slot = None;
            }
        }
    }
}

impl Review {
    pub fn first_use(&self) -> &FirstUse {
        &self.first
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn error(&self) -> &str {
        &self.error
    }
    pub fn endpoint(&self) -> String {
        self.account
            .as_ref()
            .map_or_else(|| self.target.to_string(), Account::endpoint)
    }
    pub fn account(&self) -> Option<Account> {
        self.account.clone()
    }
    pub fn host_only(&self) -> bool {
        self.account.is_none()
    }
    fn after_trust(&self) -> State {
        if self.host_only() {
            State::Trusted
        } else {
            State::Confirm(Step::Login)
        }
    }
    fn current(&self) -> bool {
        self.peer.current(self.revision) && Instant::now() < self.expires
    }
    fn start(&mut self, step: Step) -> Result<(), String> {
        if !self.current() {
            return Err(EXPIRED.into());
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let peer = self.peer.clone();
        let account = self.account.clone();
        let target = self.target;
        let expected = self.existing.clone();
        let first = self.first.clone();
        let revision = self.revision;
        let expires = self.expires;
        thread::Builder::new()
            .name("ssh-review".into())
            .spawn(move || {
                let cancelled = || !peer.current(revision) || Instant::now() >= expires;
                let result = (|| {
                    if cancelled() {
                        return Err(EXPIRED.into());
                    }
                    if step == Step::Trust {
                        return match first {
                            FirstUse::None => match trust::initial(&target, &cancelled)? {
                                Some(existing) => Ok(Report::Existing(existing)),
                                None if peer.public_host => Ok(Report::Missing),
                                None => Err(trust::ABSENT.into()),
                            },
                            FirstUse::Waiting => {
                                if trust::initial(&target, &cancelled)?.is_some() {
                                    return Err(CHANGED.into());
                                }
                                let key = peer.ask_for_public_host(target.port(), &cancelled)?;
                                if trust::initial(&target, &cancelled)?.is_some() {
                                    return Err(CHANGED.into());
                                }
                                Ok(Report::Offered(key))
                            }
                            FirstUse::Writing(key) => {
                                trust::remember(&target, &key, &cancelled).map(Report::Saved)
                            }
                            _ => Err(EXPIRED.into()),
                        };
                    }
                    let account = account.ok_or(EXPIRED)?;
                    let keys = trust::current(&target, &cancelled)?;
                    if expected.as_ref() != Some(&keys) {
                        return Err(CHANGED.into());
                    }
                    match step {
                        Step::Login => system::verify_one(&account, false, cancelled)?,
                        Step::Files => system::verify_one(&account, true, cancelled)?,
                        Step::Trust | Step::Release => {}
                    }
                    if cancelled() {
                        return Err(EXPIRED.into());
                    }
                    Ok(Report::Existing(keys))
                })();
                let _ = tx.send(result);
            })
            .map_err(|_| "无法启动本机验证线程。")?;
        self.worker = Some(rx);
        self.state = State::Working(step);
        Ok(())
    }
    fn fail(&mut self, step: Step, reason: String) {
        self.worker = None;
        self.existing = None;
        self.state = State::Blocked(step);
        self.error = reason;
        self.peer.life.journal.record(step.title(), Outcome::Failed)
    }
    fn complete(&mut self, step: Step, result: Check) {
        if self.state != State::Working(step) {
            return;
        }
        self.worker = None;
        if !self.current() {
            self.fail(step, EXPIRED.into());
            return;
        }
        let keys = match result {
            Ok(keys) => keys,
            Err(msg) => {
                self.fail(step, msg);
                return;
            }
        };
        if step != Step::Trust && (self.host_only() || self.existing.as_ref() != Some(&keys)) {
            self.fail(step, CHANGED.into());
            return;
        }
        match step {
            Step::Trust => {
                self.existing = Some(keys);
                self.state = State::Confirm(Step::Trust);
            }
            Step::Login => self.state = State::Confirm(Step::Files),
            Step::Files => self.state = State::Confirm(Step::Release),
            Step::Release => {
                let Some(account) = self.account.clone() else {
                    self.fail(step, EXPIRED.into());
                    return;
                };
                let mut slot = self.peer.life.account.lock().unwrap();
                if !self.current() || slot.is_some() {
                    drop(slot);
                    self.fail(step, EXPIRED.into());
                    return;
                }
                *slot = Some(Released {
                    account,
                    keys,
                    revision: self.revision,
                });
                self.state = State::Shared;
            }
        }
        if step != Step::Trust {
            self.peer
                .life
                .journal
                .record(step.title(), Outcome::Success)
        }
    }
    fn report(&mut self, step: Step, result: Result<Report, String>) {
        if self.state != State::Working(step) {
            return;
        }
        self.worker = None;
        if !self.current() {
            self.fail(step, EXPIRED.into());
            return;
        }
        match result {
            Err(e) => self.fail(step, e),
            Ok(Report::Existing(keys)) if step != Step::Trust || self.first == FirstUse::None => {
                self.complete(step, Ok(keys))
            }
            Ok(Report::Missing) if step == Step::Trust && self.first == FirstUse::None => {
                self.first = FirstUse::Request;
                self.state = State::Confirm(step)
            }
            Ok(Report::Offered(key)) if step == Step::Trust && self.first == FirstUse::Waiting => {
                self.first = FirstUse::Compare(key);
                self.state = State::Confirm(step)
            }
            Ok(Report::Saved(keys))
                if step == Step::Trust
                    && matches!(&self.first,FirstUse::Writing(key) if keys.matches_one(key)) =>
            {
                self.first = FirstUse::Registered;
                self.existing = Some(keys);
                self.peer
                    .life
                    .journal
                    .record("首次登记主机信任", Outcome::Success);
                self.state = self.after_trust();
            }
            _ => self.fail(step, CHANGED.into()),
        }
    }
    pub fn poll(&mut self) -> bool {
        if let State::Confirm(step) = self.state
            && !self.current()
        {
            self.fail(step, EXPIRED.into());
            return true;
        }
        let State::Working(step) = self.state else {
            return false;
        };
        let result = match self.worker.as_ref().map(Receiver::try_recv) {
            Some(Ok(value)) => value,
            Some(Err(TryRecvError::Empty)) if self.current() => return false,
            Some(Err(TryRecvError::Empty)) => Err(EXPIRED.into()),
            _ => Err("本机验证意外终止。没有提供账号资料。".into()),
        };
        self.report(step, result);
        true
    }
    pub fn stopped_notice(&self) -> Option<(Step, String)> {
        let State::Blocked(step) = self.state else {
            return None;
        };
        if self.host_only() {
            return Some((
                step,
                format!(
                    "只登记主机    ·    {}\n\n{}\n\n请核对两端版本、地址、端口和指纹。如有旧记录请先查明原因。不会覆盖原记录或尝试登录账号。",
                    self.endpoint(),
                    self.error
                ),
            ));
        }
        let saved = if self.first == FirstUse::Registered {
            "主机信任已保存，账号尚未启用。\n\n"
        } else {
            ""
        };
        let advice = match step {
            Step::Trust => {
                "请核对地址和端口，并确保两台电脑都使用新版。首次登记需两端同意。发现旧记录或指纹不符时，程序不会替换它。"
            }
            Step::Login => {
                "请核对被控端已有的账号和登录授权。「填同名账号」只会填入用户名。安装服务不会授予登录权限。"
            }
            Step::Files => "请由管理员核对该账号的 SFTP 权限。检查不会创建或改写远端文件。",
            Step::Release => "请核实主机记录和当前配对状态。重新检查时，四个步骤都需要再次确认。",
        };
        Some((
            step,
            format!(
                "第 {} / 4 步    ·    {}\n\n{}\n\n{saved}{advice}\n\n没有向 Codex 提供账号。若只需编辑源码，可结束本次配对，在被控端选择项目文件夹并开启「编辑源码」，再重新配对。",
                step.index() + 1,
                self.endpoint(),
                self.error
            ),
        ))
    }
    pub fn prompt(&self) -> Option<(Step, String)> {
        let State::Confirm(step) = self.state else {
            return None;
        };
        let ip = self.endpoint();
        let name = match self.account.as_ref() {
            Some(account) => account.username(),
            None if step == Step::Trust => "",
            None => return None,
        };
        let saved = if self.first == FirstUse::Registered {
            "主机身份已登记，但这不会授予账号访问权限。\n\n"
        } else {
            ""
        };
        let details = match step {
            Step::Trust => match &self.first {
                FirstUse::Request => concat!(
                    "首次登记主机信任\n\n当前用户还没有此地址和端口的 SSH 主机记录。",
                    "确认后，被控端会弹窗询问是否提供本机的公开主机公钥。\n\n",
                    "收到后还需你在本机核对完整指纹，才会保存。此操作不授予任何账号登录权限。\n\n",
                    "现在请求主机公钥吗？"
                )
                .to_owned(),
                FirstUse::Compare(key) => format!(
                    concat!(
                        "首次保存 SSH 主机信任\n\n请逐字核对被控端显示的完整指纹\n\n{}\n\n",
                        "确认后，仅为 {} 向当前用户的 %USERPROFILE%\\.ssh\\known_hosts 追加这一条主机记录。",
                        "它会在断开后保留，使用该文件的其他 SSH 客户端也会信任此主机。\n\n",
                        "不一致或无法独立核实时请点「否」。已核对一致，保存此主机吗？"
                    ),
                    key.label(),
                    ip
                ),
                FirstUse::None => format!(
                    "{}\n\n这些指纹与应用配对指纹不同。本次核对不会添加、替换或删除任何信任记录。\n\n已独立核对完整指纹，确认一致吗？",
                    self.existing.as_ref()?.prompt()
                ),
                _ => return None,
            },
            Step::Login => format!(
                "远端 Windows 账号    {name}\n\n{saved}仅使用这个账号已有的公钥登录授权。OpenSSH 会严格校验主机身份，登录后只读取电脑名。不会新增登录授权或要求密码。\n\n允许本次登录检查吗？"
            ),
            Step::Files => format!(
                "远端 Windows 账号    {name}\n\n登录已通过。接下来使用同一账号通过 SFTP 查询当前目录，不上传、下载或修改文件。这项检查无法证明目录可写。\n\n允许检查文件传输服务吗？"
            ),
            Step::Release => format!(
                "远端 Windows 账号    {name}\n\nSSH 和 SFTP 检查通过。确认后，Codex 在本次配对中可以读取地址、端口和账号，用系统已有权限访问远端。命令和文件操作受该账号的系统权限约束。\n\n断开配对不会撤销系统权限或关闭独立 SSH 连接。\n\n允许本次提供这些连接信息吗？"
            ),
        };
        let header = if self.host_only() {
            "只登记主机 · 不登录账号".to_owned()
        } else {
            format!("第 {} / 4 步", step.index() + 1)
        };
        Some((step, format!("{header}    ·    {ip}\n\n{details}")))
    }
    /// 只有本机交互界面能推进，网络与 MCP 不接收审批事件。
    pub fn confirm(&mut self, step: Step) {
        if self.state != State::Confirm(step) {
            return;
        }
        if !self.current() {
            self.fail(step, EXPIRED.into());
            return;
        }
        if step == Step::Trust {
            self.first = match &self.first {
                FirstUse::None if self.existing.is_some() => {
                    self.peer
                        .life
                        .journal
                        .record(step.title(), Outcome::Success);
                    self.state = self.after_trust();
                    return;
                }
                FirstUse::Request => FirstUse::Waiting,
                FirstUse::Compare(key) => FirstUse::Writing(key.clone()),
                _ => {
                    self.fail(step, EXPIRED.into());
                    return;
                }
            };
        }
        if let Err(message) = self.start(step) {
            self.fail(step, message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::approved;
    fn session() -> (Session, Session, Peer) {
        approved(HostTools {
            window: None,
            hostname: false,
            docs: None,
            ssh: true,
        })
    }
    fn trial(peer: &Peer, stage: Step) -> Review {
        Review {
            peer: peer.clone(),
            target: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 22),
            account: Some(Account::parse(Ipv4Addr::LOCALHOST, "example", "22").unwrap()),
            revision: peer.life.reset(),
            expires: Instant::now() + TTL,
            existing: Some(Existing::demo()),
            worker: None,
            first: FirstUse::None,
            state: State::Working(stage),
            error: String::new(),
        }
    }
    fn no_account(p: &Peer) {
        assert!(p.call(Call::CommandList {}).unwrap()["system_ssh"].is_null())
    }
    #[test]
    fn host_only_cannot_advance_to_an_account_step() {
        let (_h, _g, p) = session();
        let mut r = trial(&p, Step::Trust);
        r.account = None;
        r.complete(Step::Trust, Ok(Existing::demo()));
        assert!(r.prompt().unwrap().1.contains("不登录账号"));
        r.confirm(Step::Trust);
        assert_eq!(r.state(), State::Trusted);
        for step in [Step::Login, Step::Files, Step::Release] {
            r.confirm(step);
            assert_eq!(r.state(), State::Trusted);
            assert!(r.prompt().is_none());
        }
        no_account(&p);
        for step in [Step::Login, Step::Files, Step::Release] {
            let mut late = trial(&p, step);
            late.account = None;
            late.complete(step, Ok(Existing::demo()));
            assert_eq!(late.state(), State::Blocked(step));
            no_account(&p);
        }
    }
    #[test]
    fn revoked_or_stale_queries_never_see_newer_results() {
        let (_h, _g, p) = session();
        let release = || {
            let mut r = trial(&p, Step::Release);
            r.complete(Step::Release, Ok(Existing::demo()));
            assert_eq!(r.state(), State::Shared);
            p.life.account.lock().unwrap().clone().unwrap()
        };
        let first = release();
        assert_eq!(p.finish_recheck(&first, true).unwrap()["user"], "example");
        let second = release();
        assert!(p.finish_recheck(&first, true).is_none());
        assert!(p.finish_recheck(&first, false).is_none());
        assert!(p.account_available());
        assert!(p.finish_recheck(&second, false).is_none());
        assert!(!p.current(second.revision) && !p.account_available());
        assert!(p.finish_recheck(&second, true).is_none());
        let last = release();
        p.forget();
        assert!(p.finish_recheck(&last, true).is_none());
        no_account(&p);
    }
    #[test]
    fn old_or_incomplete_reviews_cannot_release_an_account() {
        let (_h, _g, p) = session();
        let mut r = trial(&p, Step::Trust);
        r.confirm(Step::Release);
        r.complete(Step::Release, Ok(Existing::demo()));
        assert_eq!(r.state(), State::Working(Step::Trust));
        r.complete(Step::Trust, Ok(Existing::demo()));
        let (_, prompt) = r.prompt().unwrap();
        assert!(prompt.contains("SHA256:") && prompt.contains("127.0.0.1:22"));
        assert!(!prompt.contains("example"));
        r.confirm(Step::Files);
        assert_eq!(r.state(), State::Confirm(Step::Trust));
        r.confirm(Step::Trust);
        assert_eq!(r.state(), State::Confirm(Step::Login));
        no_account(&p);
        let mut later = trial(&p, Step::Release);
        assert!(r.poll());
        assert_eq!(r.state(), State::Blocked(Step::Login));
        drop(r);
        assert!(later.current());
        p.forget();
        later.complete(Step::Release, Ok(Existing::demo()));
        assert_eq!(later.state(), State::Blocked(Step::Release));
        no_account(&p);
    }
    #[test]
    fn no_release_after_record_change_timeout_or_disconnect() {
        let (_host, guest, p) = session();
        for step in [Step::Login, Step::Files, Step::Release] {
            let mut r = trial(&p, step);
            r.complete(step, Ok(Existing::default()));
            assert_eq!(r.state(), State::Blocked(step));
            assert_eq!(r.error(), CHANGED);
            assert!(r.prompt().is_none());
            no_account(&p);
            let mut r = trial(&p, step);
            r.expires = Instant::now();
            r.complete(step, Ok(Existing::demo()));
            assert_eq!(r.state(), State::Blocked(step));
            assert_eq!(r.error(), EXPIRED);
            no_account(&p);
        }
        let mut r = trial(&p, Step::Release);
        guest.stop();
        r.complete(Step::Release, Ok(Existing::demo()));
        assert_eq!(r.state(), State::Blocked(Step::Release));
        assert!(p.life.account.lock().unwrap().is_none());
    }
    #[test]
    fn cancellation_invalidates_result_and_older_drop_cannot_cancel_newer_review() {
        let (_h, _g, p) = session();
        let r = trial(&p, Step::Trust);
        let first = r.revision;
        drop(r);
        assert!(!p.current(first));
        let older = trial(&p, Step::Files);
        let newer = trial(&p, Step::Trust);
        drop(older);
        assert!(newer.current());
        no_account(&p);
    }
}
