use super::*;
use crate::workspace::Workspace;
use std::{env, fs};
#[path = "extended.rs"]
mod extended;

fn event(s: &Session) -> Event {
    s.events
        .recv_timeout(Duration::from_secs(7))
        .expect("事件超时")
}
pub(crate) fn local_host(tools: HostTools) -> (Session, u16) {
    let ip = Ipv4Addr::LOCALHOST;
    let socket = TcpListener::bind((ip, 0)).unwrap();
    let port = socket.local_addr().unwrap().port();
    (
        Session::start(move |life, ui| host(socket, ip, tools, false, life, ui)),
        port,
    )
}
pub(crate) fn local_guest(port: u16, pin: String) -> Session {
    let ip = Ipv4Addr::LOCALHOST;
    Session::start(move |life, ui| guest(SocketAddrV4::new(ip, port), pin, life, ui))
}
pub(crate) fn pair(tools: HostTools) -> (Session, Session, SyncSender<bool>) {
    let (h, port) = local_host(tools);
    let Event::Waiting { pin, .. } = event(&h) else {
        panic!("等待配对码")
    };
    let g = local_guest(port, pin);
    let Event::Checking(mark) = event(&g) else {
        panic!("未看到主控端指纹")
    };
    let Event::Incoming {
        mark: other,
        decision,
        ..
    } = event(&h)
    else {
        panic!("未看到被控端指纹")
    };
    assert_eq!(mark, other);
    assert!(g.events.try_recv().is_err());
    (h, g, decision)
}
pub(crate) fn approved(tools: HostTools) -> (Session, Session, Peer) {
    approved_with_rights(tools, WindowRights::SAMPLE)
}
pub(crate) fn approved_with_rights(
    tools: HostTools,
    rights: WindowRights,
) -> (Session, Session, Peer) {
    let has_window = tools.window.is_some();
    let (h, g, tx) = pair(tools);
    assert_eq!(h.choosing_window(), has_window);
    if has_window {
        h.choose_window(rights);
    }
    tx.send(true).unwrap();
    let Event::Approved(_) = event(&h) else {
        panic!("未授权")
    };
    let Event::Connected(_, peer) = event(&g) else {
        panic!("未连接")
    };
    (h, g, peer)
}
#[test]
fn refused() {
    let (h, g, tx) = pair(HostTools {
        window: None,
        hostname: true,
        docs: None,
        ssh: false,
    });
    tx.send(false).unwrap();
    assert!(matches!(event(&h), Event::End(_)));
    assert!(matches!(event(&g), Event::End(_)));
    assert!(h.life.stopped() && g.life.stopped());
}
#[test]
fn cancel_pending() {
    let (h, g, _tx) = pair(HostTools {
        window: None,
        hostname: false,
        docs: None,
        ssh: true,
    });
    h.stop();
    assert!(matches!(event(&g), Event::End(_)));
    assert!(matches!(event(&h), Event::End(_)));
}
#[test]
fn live_roundtrip_and_revoke() {
    let dir = env::temp_dir().join(format!("session-{}", crate::common::random_u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let ws = Workspace::new(dir.clone(), true).unwrap();
    let (h, g, p) = approved(HostTools {
        window: None,
        ssh: false,
        hostname: true,
        docs: Some(ws),
    });
    let acct = Account::parse(Ipv4Addr::LOCALHOST, "test", "22").unwrap();
    assert!(p.review(acct).is_err());
    let rights = p.call(Call::CommandList {}).unwrap();
    assert_eq!(rights["desktop"], false);
    assert_eq!(rights["window_direct"], json!([]));
    assert_eq!(rights["window_requests"], json!([]));
    assert_eq!(rights["window_permissions"], json!(WindowRights::default()));
    assert_eq!(rights["files"], "read-write");
    assert!(rights["system_ssh"].is_null());
    let name = p
        .call(Call::CommandRun {
            name: "hostname".into(),
        })
        .unwrap();
    assert_eq!(name["stdout"], system::computer_name().unwrap());
    let text = "中文".repeat(32000);
    let path = "测试.md";
    let data = p
        .call(Call::FileWrite {
            path: path.into(),
            text: text.clone(),
            overwrite: None,
            sha256: None,
        })
        .unwrap();
    assert_eq!(data["bytes"], text.len());
    assert_eq!(fs::read_to_string(dir.join(path)).unwrap(), text);
    let chunk = p
        .call(Call::FileRead {
            path: path.into(),
            offset: Some(1),
            limit: Some(2),
        })
        .unwrap();
    assert_eq!(chunk["text"], "文中");
    assert_eq!(chunk["sha256"], data["sha256"]);
    h.stop();
    assert!(p.call(Call::CommandList {}).is_err());
    assert!(matches!(event(&g), Event::End(_)));
    assert!(p.call(Call::CommandList {}).is_err());
    fs::remove_file(dir.join(path)).unwrap();
    fs::remove_dir(dir).unwrap();
}
#[test]
fn project_permissions_match_on_both_ends() {
    use crate::{powershell, workspace::Access};
    let dir = env::temp_dir().join(format!("access-{}", crate::common::random_u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    for bits in 0..8 {
        let access = Access {
            documents: bits & 1 != 0,
            sources: bits & 2 != 0,
            powershell: bits & 4 != 0,
        };
        let ws = Workspace::with_access(dir.clone(), access).unwrap();
        let tools = HostTools {
            window: None,
            ssh: false,
            hostname: true,
            docs: Some(ws),
        };
        assert_eq!(tools.grant().access(), access);
        let (host, guest, peer) = approved(tools);
        let view = || peer.call(Call::CommandList {}).unwrap();
        let rights = view();
        assert_eq!(rights["source_write"], access.sources);
        assert_eq!(rights["document_write"], access.documents);
        assert_eq!(
            rights["powershell_commands"],
            if access.powershell {
                json!(powershell::COMMANDS)
            } else {
                json!([])
            }
        );
        let write = |ext: &str| {
            peer.call(Call::FileWrite {
                path: format!("file{bits}.{ext}"),
                text: "测试".to_owned(),
                sha256: None,
                overwrite: None,
            })
        };
        for (ext, permitted) in [
            ("py", access.sources),
            ("rs", access.sources),
            ("md", access.documents),
            ("cmd", false),
            ("ps1", false),
        ] {
            assert_eq!(write(ext).is_ok(), permitted, "{bits}, {ext}");
            let file = dir.join(format!("file{bits}.{ext}"));
            assert_eq!(file.exists(), permitted);
            if permitted {
                fs::remove_file(file).unwrap();
            }
        }
        host.set_paused(true).unwrap();
        let paused = view();
        assert_eq!(paused["writable_extensions"], json!([]));
        assert_eq!(paused["source_write"], false);
        assert_eq!(paused["powershell_commands"], json!([]));
        host.set_paused(false).unwrap();
        assert_eq!(rights, view());
        host.stop();
        assert!(peer.call(Call::CommandList {}).is_err());
        drop(guest);
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn pause_blocks_reads_and_writes_until_resumed() {
    let dir = env::temp_dir().join(format!("pause-{}", crate::common::random_u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("原文.md"), "保持不变").unwrap();
    let (host, guest, peer) = approved(HostTools {
        window: None,
        hostname: true,
        ssh: false,
        docs: Some(Workspace::new(dir.clone(), true).unwrap()),
    });
    let host_log = host.journal();
    let guest_log = guest.journal();
    let view = || peer.call(Call::CommandList {}).unwrap();
    assert_eq!(view()["files"], "read-write");
    assert_eq!(host_log.latest().unwrap().task, "查看授权");
    assert_eq!(guest_log.latest().unwrap().task, "查看授权");
    assert!(guest.set_paused(true).is_err());
    host.set_paused(true).unwrap();
    assert!(host.paused());
    let paused = view();
    assert_eq!(paused["paused"], true);
    assert_eq!(paused["files"], "off");
    assert!(paused["commands"].as_array().unwrap().is_empty());
    assert!(paused["system_ssh"].is_null());
    assert_eq!(host_log.latest().unwrap().task, "查看授权");
    assert!(guest.paused());
    let write = || Call::FileWrite {
        path: "测试.md".into(),
        text: "隐私正文".into(),
        sha256: None,
        overwrite: None,
    };
    for req in [
        Call::CommandRun {
            name: "hostname".into(),
        },
        Call::FileList {
            path: None,
            offset: None,
            limit: None,
        },
        Call::FileRead {
            path: "原文.md".into(),
            offset: None,
            limit: None,
        },
        write(),
        Call::FileManage {
            action: "move".into(),
            path: "原文.md".into(),
            destination: Some("更名.md".into()),
        },
    ] {
        assert_eq!(peer.call(req).unwrap_err(), PAUSED);
    }
    assert!(!dir.join("测试.md").exists() && !dir.join("更名.md").exists());
    assert_eq!(fs::read_to_string(dir.join("原文.md")).unwrap(), "保持不变");
    host.set_paused(false).unwrap();
    assert_eq!(view()["files"], "read-write");
    assert!(!guest.paused());
    peer.call(write()).unwrap();
    assert_eq!(fs::read_to_string(dir.join("测试.md")).unwrap(), "隐私正文");
    assert!(peer.call(write()).is_err());
    for log in [host_log, guest_log] {
        let entries = log.entries();
        assert_eq!(
            entries
                .iter()
                .filter(|v| v.outcome == Outcome::Blocked)
                .count(),
            5
        );
        assert_eq!(entries[0].outcome, Outcome::Failed);
        assert_eq!(entries[1].outcome, Outcome::Success);
        let summary = format!("{entries:?}");
        for private in ["原文.md", "测试.md", "隐私正文", "更名.md"] {
            assert!(!summary.contains(private));
        }
    }
    host.stop();
    assert!(host.set_paused(false).is_err());
    fs::remove_file(dir.join("原文.md")).unwrap();
    fs::remove_file(dir.join("测试.md")).unwrap();
    fs::remove_dir(dir).unwrap();
}
#[test]
fn idle_heartbeat_reports_pause_without_logging_fake_requests() {
    let (host, guest, _peer) = approved(HostTools {
        window: None,
        hostname: true,
        docs: None,
        ssh: false,
    });
    for desired in [true, false] {
        host.set_paused(desired).unwrap();
        let limit = Instant::now() + Duration::from_secs(8);
        while guest.paused() != desired && Instant::now() < limit {
            thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(guest.paused(), desired);
        assert_eq!(guest.queries(), 0);
    }
    for journal in [host.journal(), guest.journal()] {
        let entries = journal.entries();
        assert_eq!(entries.len(), 3);
        assert!(entries.iter().all(|entry| entry.task != "查看授权"));
    }
}
#[test]
fn pause_never_claims_to_stop_system_ssh() {
    let (host, guest, peer) = approved(HostTools {
        window: None,
        hostname: false,
        ssh: true,
        docs: None,
    });
    assert!(host.set_paused(true).is_err() && guest.set_paused(true).is_err());
    assert!(!host.paused() && !guest.paused());
    assert_eq!(
        peer.call(Call::CommandList {}).unwrap()["ssh_approved"],
        true
    );
}
#[test]
fn profile_scope_and_reset() {
    let (_h, g, p) = approved(HostTools {
        window: None,
        ssh: true,
        hostname: false,
        docs: None,
    });
    assert!(
        p.review(Account::parse(Ipv4Addr::new(192, 168, 5, 1), "test", "22").unwrap())
            .is_err()
    );
    assert!(p.call(Call::CommandList {}).unwrap()["system_ssh"].is_null());
    let revision = p.life.reset();
    assert!(p.current(revision));
    assert!(!p.account_available());
    assert!(p.call(Call::CommandList {}).unwrap()["system_ssh"].is_null());
    assert!(
        p.call(Call::CommandRun {
            name: "hostname".into()
        })
        .is_err()
    );
    p.forget();
    assert!(!p.current(revision));
    assert!(p.call(Call::CommandList {}).unwrap()["system_ssh"].is_null());
    g.stop();
    assert!(p.call(Call::CommandList {}).is_err());
}
#[test]
fn only_lan() {
    for ip in [
        Ipv4Addr::LOCALHOST,
        Ipv4Addr::UNSPECIFIED,
        Ipv4Addr::new(1, 1, 1, 1),
    ] {
        assert!(Session::connect(ip, "1234".into()).is_err());
        assert!(
            Session::share(
                ip,
                HostTools {
                    window: None,
                    ssh: true,
                    hostname: false,
                    docs: None
                },
                false
            )
            .is_err()
        );
    }
}
#[test]
#[ignore = "需要隔离的回环 SSH 模拟端"]
fn paired_openssh() {
    let (_h, g, p) = approved(HostTools {
        window: None,
        ssh: true,
        hostname: false,
        docs: None,
    });
    assert!(p.call(Call::CommandList {}).unwrap()["system_ssh"].is_null());
    let port = env::var("MCP_FIXTURE_PORT").unwrap();
    let acct = Account::parse(Ipv4Addr::LOCALHOST, "fixture", &port).unwrap();
    use super::review::{STEPS, State};
    let mut review = p.review(acct.clone()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    for step in STEPS {
        while matches!(review.state(), State::Working(_)) {
            assert!(Instant::now() < deadline);
            review.poll();
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(review.state(), State::Confirm(step), "{}", review.error());
        assert_eq!(review.prompt().unwrap().0, step);
        assert!(p.call(Call::CommandList {}).unwrap()["system_ssh"].is_null());
        review.confirm(step);
    }
    while matches!(review.state(), State::Working(_)) {
        assert!(Instant::now() < deadline);
        review.poll();
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(review.state(), State::Shared, "{}", review.error());
    drop(review);
    assert!(!g.life.stopped());
    assert_eq!(
        p.call(Call::CommandList {}).unwrap()["system_ssh"],
        acct.context()
    );
    p.forget();
    assert!(p.call(Call::CommandList {}).unwrap()["system_ssh"].is_null());
}
