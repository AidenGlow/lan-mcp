//! 只在 tests/openssh.ps1 构造的临时 127.0.0.1 服务器和隔离用户记录上运行。
//! 保留真实的页面切换、登录验证与查询时序，只替换 Windows 消息框的回答。
use super::*;
use crate::{
    session::tests::approved,
    tools::{Call, Files},
};
use std::{env, fs, thread};

fn hidden(peer: &Peer) {
    assert!(peer.call(Call::CommandList {}).unwrap()["system_ssh"].is_null());
}

fn wait_until_blocked(app: &mut App, expected: Step, answers: &[Step]) {
    let timeout = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    let mut notifications = 0;
    loop {
        assert!(Instant::now() < timeout);
        app.poll_login_with(
            |_, step, _| {
                assert_eq!(Some(&step), answers.get(seen.len()));
                seen.push(step);
                true
            },
            |_, step, msg| {
                assert_eq!(step, expected);
                assert!(msg.contains("没有向 Codex 提供账号"));
                assert!(msg.contains("编辑源码"));
                notifications += 1;
            },
        );
        let Some(Panel::Login(r)) = &app.panel else {
            panic!("检查期间意外退出")
        };
        if let State::Blocked(step) = r.state() {
            assert_eq!(step, expected);
            assert_eq!(seen, answers);
            assert_eq!(notifications, 1);
            assert!(!r.error().is_empty());
            assert!(app.w.has(RETRY) && app.w.has(BACK_TO_FORM));
            app.poll_login_with(|_, _, _| panic!("已停止"), |_, _, _| panic!("重复提醒"));
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn paired_app() -> (Session, Peer, App, Account) {
    pair(true)
}

fn pair(verify: bool) -> (Session, Peer, App, Account) {
    let port = env::var("MCP_FIXTURE_PORT").unwrap();
    let addr = Ipv4Addr::LOCALHOST;
    let account = Account::parse(addr, "fixture", &port).unwrap();
    let tools = HostTools {
        hostname: false,
        ssh: true,
        window: None,
        docs: None,
    };
    let grant = tools.grant();
    assert_eq!(grant.files, Files::Off);
    let (host, guest, peer) = approved(tools);
    let mut app = App::new().unwrap();
    app.page = Page::Connecting;
    app.address = addr.to_string();
    app.port = port.clone();
    if verify {
        app.user = "fixture".into();
        app.pending = Some(account.clone());
    }
    app.begin_session(guest);
    app.event(Event::Connected(grant, peer.clone()));
    (host, peer, app, account)
}

#[test]
#[ignore = "只用于禁止 SFTP 的本机测试端"]
fn wizard_denied_sftp() {
    assert_eq!(env::var("MCP_FIXTURE_NO_SFTP").unwrap(), "1");
    let (_host, peer, mut app, _account) = paired_app();
    wait_until_blocked(
        &mut app,
        Step::Files,
        &[Step::Trust, Step::Login, Step::Files],
    );
    assert!(app.w.get(PANEL_INFO).contains("SFTP"));
    hidden(&peer);
    app.action(BACK_TO_FORM).unwrap();
    assert!(app.w.has(VERIFY) && !app.verified);
    app.clear_session();
}

#[test]
#[ignore = "仅使用项目构建脚本的回环临时身份和隐藏窗口"]
fn wizard_existing_openssh() {
    let hosts = PathBuf::from(env::var_os("MCP_FIXTURE_DIR").unwrap()).join("known_hosts");
    let before = fs::read(&hosts).unwrap();
    let (host, peer, mut app, account) = paired_app();
    let port = app.port.clone();
    assert!(matches!(app.panel, Some(Panel::Login(_))));
    assert!(app.pending.is_none());
    app.action(ui::BACK).unwrap();
    assert!(app.w.has(VERIFY) && !app.verified);
    hidden(&peer);

    // 空账号在本机额外询问，不把本机名当成远端登录凭据。
    let addr = Ipv4Addr::LOCALHOST;
    app.w.set(USER, "");
    app.capture();
    let same = || Ok("fixture".to_string());
    assert!(
        app.login_account_with(addr, same, |_, msg| {
            assert!(msg.contains("fixture") && msg.contains(&account.endpoint()));
            false
        })
        .is_err()
    );
    assert!(app.user.is_empty() && app.w.get(USER).is_empty());
    hidden(&peer);
    assert_eq!(
        app.login_account_with(addr, same, |_, _| true).unwrap(),
        account
    );
    assert_eq!(app.w.get(USER), "fixture");
    assert_eq!(
        app.login_account_with(addr, || panic!("已有用户"), |_, _| panic!("无需询问"))
            .unwrap(),
        account
    );
    app.user.clear();
    app.port = "65536".into();
    assert!(
        app.login_account_with(addr, || panic!("错误端口"), |_, _| panic!("无需询问"))
            .is_err()
    );
    app.capture();
    hidden(&peer);
    // 不同端口没有既有记录。拒绝首次请求后，不向另一端索要公钥，不进行网络登录。
    let absent = if port == "22" { "2222" } else { "22" };
    app.w.set(PORT, absent);
    app.action(VERIFY).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    let mut asked = false;
    while matches!(app.panel, Some(Panel::Login(_))) {
        app.poll_login_with(
            |_, step, question| {
                assert_eq!(step, Step::Trust);
                assert!(question.contains("首次登记主机信任"));
                asked = true;
                false
            },
            |_, _, msg| panic!("{msg}"),
        );
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(asked && !app.verified);
    assert!(host.pending_host_identity().is_none());
    hidden(&peer);
    assert_eq!(app.w.get(PORT), absent);

    // 仅测试服务器上的无效样例账号。未获授权时不会继续 SFTP。
    app.w.set(USER, "denied");
    app.w.set(PORT, &port);
    app.action(VERIFY).unwrap();
    wait_until_blocked(&mut app, Step::Login, &[Step::Trust, Step::Login]);
    assert!(app.w.get(PANEL_INFO).contains("公钥认证"));
    hidden(&peer);
    app.action(BACK_TO_FORM).unwrap();
    app.w.set(USER, "fixture");

    for reject in STEPS.into_iter().map(Some).chain([None]) {
        assert!(app.w.has(VERIFY));
        app.action(VERIFY).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut seen = Vec::new();
        while matches!(app.panel, Some(Panel::Login(_))) {
            app.poll_login_with(
                |_, step, question| {
                    assert_eq!(Some(&step), STEPS.get(seen.len()));
                    assert!(question.contains(&account.endpoint()));
                    assert!(question.contains(&format!("第 {} / 4 步", step.index() + 1)));
                    assert_eq!(question.contains("SHA256:"), step == Step::Trust);
                    assert_eq!(question.contains("fixture"), step != Step::Trust);
                    hidden(&peer);
                    seen.push(step);
                    reject != Some(step)
                },
                |_, _, msg| panic!("{msg}"),
            );
            if let Some(Panel::Login(r)) = &app.panel {
                assert!(!matches!(r.state(), State::Blocked(_)), "{}", r.error());
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(seen.len(), reject.map_or(4, |s| s.index() + 1));
        assert_eq!(app.verified, reject.is_none());
        if reject.is_some() {
            assert!(app.w.has(VERIFY));
            assert!(app.status.contains("拒绝"));
            hidden(&peer);
        } else {
            assert_eq!(
                peer.call(Call::CommandList {}).unwrap()["system_ssh"],
                account.context()
            );
            assert!(app.w.has(FORGET));
            app.action(FORGET).unwrap();
            hidden(&peer);
            assert!(app.user.is_empty() && !app.verified);
        }
        assert_eq!(fs::read(&hosts).unwrap(), before);
    }
    app.clear_session();
}

#[derive(PartialEq, Eq, Copy, Clone, Debug)]
enum Scenario {
    DenyHost,
    ChangedHost,
    DenySave,
    Revoke,
    Approve,
}
fn share_once(
    host: Session,
    key: HostKey,
    grant: Grant,
    scenario: Scenario,
) -> thread::JoinHandle<Session> {
    thread::spawn(move || {
        let mut app = App::new().unwrap();
        app.page = Page::Sharing;
        app.address = "127.0.0.1".into();
        app.local = app.address.clone();
        app.grant = Some(grant);
        app.begin_session(host);
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut count = 0;
        let mut reads = 0;
        while count == 0 {
            app.poll_public_with(
                || {
                    reads += 1;
                    if reads == 2 && scenario == Scenario::ChangedHost {
                        Ok(vec![HostKey::parse(system::host_key::DEMO).unwrap()])
                    } else {
                        Ok(vec![key.clone()])
                    }
                },
                |_, question| {
                    count += 1;
                    assert!(question.contains(key.label()));
                    assert!(question.contains("127.0.0.1"));
                    assert!(!question.contains(key.line()));
                    scenario != Scenario::DenyHost
                },
            );
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(count, 1);
        assert!(app.w.has(STOP));
        assert_eq!(reads, if scenario == Scenario::DenyHost { 1 } else { 2 });
        app.poll_public_with(|| panic!("重复读取"), |_, _| panic!("重复询问"));
        app.session.take().unwrap()
    })
}

#[test]
#[ignore = "两个隔离的本机窗口，仅使用临时回环 SSH 身份"]
fn wizard_first_trust() {
    assert_eq!(env::var("MCP_FIXTURE_FIRST_TRUST").unwrap(), "1");
    let hosts = system::fixture_hosts().unwrap();
    let original = hosts
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("known_hosts");
    let expected = fs::read_to_string(&original).unwrap();
    let first_record = expected.replace("\r\n", "\n");
    let server = HostKey::parse(expected.trim().split_once(' ').unwrap().1).unwrap();
    assert!(!hosts.exists());
    for scenario in [
        Scenario::DenyHost,
        Scenario::ChangedHost,
        Scenario::DenySave,
        Scenario::Revoke,
        Scenario::Approve,
    ] {
        let (host, peer, mut app, account) = paired_app();
        let responder = share_once(host, server.clone(), app.grant.unwrap(), scenario);
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut seen = 0;
        let mut stopped = false;
        while matches!(app.panel, Some(Panel::Login(_))) && !stopped {
            app.poll_login_with(
                |_, step, question| {
                    assert!(question.contains(&account.endpoint()));
                    hidden(&peer);
                    seen += 1;
                    match seen {
                        1 => {
                            assert_eq!(step, Step::Trust);
                            assert!(question.contains("首次登记主机信任"));
                            assert!(!hosts.exists());
                            true
                        }
                        2 => {
                            assert_eq!(step, Step::Trust);
                            assert!(
                                question.contains("known_hosts")
                                    && question.contains(server.label())
                            );
                            assert!(!question.contains(server.line()) && !hosts.exists());
                            if scenario == Scenario::Revoke {
                                peer.forget()
                            }
                            scenario != Scenario::DenySave
                        }
                        3 => {
                            assert_eq!(step, Step::Login);
                            assert!(question.contains("主机身份已登记"));
                            assert_eq!(fs::read_to_string(&hosts).unwrap(), first_record);
                            false
                        }
                        _ => panic!("不应请求 SFTP 或账号资料"),
                    }
                },
                |_, step, msg| {
                    assert_eq!(step, Step::Trust);
                    assert!(
                        matches!(
                            scenario,
                            Scenario::DenyHost | Scenario::ChangedHost | Scenario::Revoke
                        ),
                        "{scenario:?} {msg}"
                    );
                    stopped = true;
                },
            );
            assert!(Instant::now() < deadline, "超时 {scenario:?}");
            thread::sleep(Duration::from_millis(10));
        }
        let _host = responder.join().unwrap();
        assert!(!app.verified);
        assert_eq!(fs::read_to_string(&original).unwrap(), expected);
        if scenario != Scenario::Approve {
            assert!(!hosts.exists());
            assert_eq!(
                seen,
                if matches!(scenario, Scenario::DenyHost | Scenario::ChangedHost) {
                    1
                } else {
                    2
                }
            );
            app.clear_session();
            continue;
        }
        assert_eq!(seen, 3);
        assert!(app.status.contains("保留主机信任"));
        hidden(&peer);
        // 主机记录本身不产生登录授权。无权测试账号仍然被标准 SSH 拒绝。
        app.w.set(USER, "denied");
        app.action(VERIFY).unwrap();
        wait_until_blocked(&mut app, Step::Login, &[Step::Trust, Step::Login]);
        assert!(app.w.get(PANEL_INFO).contains("公钥认证"));
        hidden(&peer);
        app.action(BACK_TO_FORM).unwrap();
        // 模拟服务器上已有授权的测试账号，必须经过普通核对流程。
        app.w.set(USER, "fixture");
        app.action(VERIFY).unwrap();
        let mut sequence = vec![];
        while matches!(app.panel, Some(Panel::Login(_))) {
            app.poll_login_with(
                |_, step, _| {
                    hidden(&peer);
                    sequence.push(step);
                    true
                },
                |_, _, msg| panic!("{msg}"),
            );
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(sequence, STEPS);
        assert_eq!(
            peer.call(Call::CommandList {}).unwrap()["system_ssh"],
            account.context()
        );
        app.action(FORGET).unwrap();
        hidden(&peer);
        assert_eq!(fs::read_to_string(&hosts).unwrap(), first_record);
        app.clear_session();
    }
}

#[test]
#[ignore = "两个本机窗口与空白的临时主机目录，没有任何测试登录凭据"]
fn wizard_host_only() {
    assert_eq!(env::var("MCP_FIXTURE_FIRST_TRUST").unwrap(), "1");
    let hosts = system::fixture_hosts().unwrap();
    let folder = hosts.parent().unwrap().parent().unwrap();
    assert!(!folder.join("identity").exists() && !hosts.exists());
    let expected = fs::read_to_string(folder.join("known_hosts"))
        .unwrap()
        .replace("\r\n", "\n");
    let key = HostKey::parse(expected.trim().split_once(' ').unwrap().1).unwrap();
    let (host, peer, mut app, account) = pair(false);
    assert!(app.w.has(TRUST_HOST) && app.w.has(VERIFY));
    assert_eq!(app.w.get(USER), "");
    app.w.set(PORT, "0");
    assert!(app.action(TRUST_HOST).is_err());
    assert!(app.panel.is_none());
    app.w.set(PORT, &account.destination().port().to_string());
    let responder = share_once(host, key.clone(), app.grant.unwrap(), Scenario::Approve);
    let timeout = Instant::now() + Duration::from_secs(18);
    // 空白主机记录，随后用同一按钮核对已登记的身份。
    for first in [true, false] {
        app.action(TRUST_HOST).unwrap();
        let mut seen = 0;
        while matches!(app.panel, Some(Panel::Login(_))) {
            app.poll_login_with(
                |_, step, question| {
                    assert_eq!(step, Step::Trust);
                    assert!(question.contains("不登录账号") && !question.contains("fixture"));
                    assert!(question.contains(&account.endpoint()));
                    if first {
                        assert!(!hosts.exists());
                    }
                    if seen != 0 || !first {
                        assert!(question.contains(key.label()));
                    }
                    hidden(&peer);
                    seen += 1;
                    true
                },
                |_, _, msg| panic!("{msg}"),
            );
            assert!(Instant::now() < timeout);
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(seen, if first { 2 } else { 1 });
        assert!(app.status.contains("未尝试登录"));
        assert!(app.status.contains(if first {
            "保存主机信任"
        } else {
            "核对现有"
        }));
        assert_eq!(fs::read_to_string(&hosts).unwrap(), expected);
        assert_eq!(app.w.get(USER), "");
        assert!(!app.verified && !peer.account_available());
        hidden(&peer);
    }
    let _host = responder.join().unwrap();
    app.clear_session();
}
