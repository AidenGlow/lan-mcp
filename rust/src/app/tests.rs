use super::*;
use crate::tools::Files;
#[path = "alpha6_views.rs"]
mod alpha6_views;
#[path = "paired_flow.rs"]
mod paired_flow;
use alpha6_views::extra_pages;

#[test]
#[ignore = "本地隐藏窗口、模拟配对信息和 127.0.0.1 测试会话"]
fn windows_pages() {
    let mut app = App::new().unwrap();
    app.ips = vec![Ipv4Addr::new(192, 168, 1, 22)];
    app.w.test_dpi(192);
    app.local = app.ips[0].to_string();
    app.service = Service::Running;
    app.status = READY.into();
    app.problem = false;
    app.draw();
    app.w.check_view("host");
    assert!(!app.w.checked(HOST_NAME));
    assert!(!app.w.enabled_for_test(HOST_BASIC));
    app.w.click_for_test(HOST_NAME);
    app.action(HOST_NAME).unwrap();
    assert!(app.w.enabled_for_test(HOST_BASIC));
    app.w.click_for_test(HISTORY);
    app.action(HISTORY).unwrap();
    app.w.check_view("history-empty");
    assert!(!app.w.has(CLEAR) && !app.w.has(STOP));
    app.action(ui::BACK).unwrap();
    app.w.check_focus(HISTORY);
    app.panel = Some(Panel::Checks(app.host_report(&app.ips, app.service, false)));
    app.draw();
    app.w.check_view("host-checks");
    assert!(!app.w.has(REGISTER));
    assert!(app.w.get(PANEL_INFO).contains("本机检查通过"));
    app.action(ui::BACK).unwrap();
    assert_eq!(app.w.get(SCOPE), "仅电脑名\n基础共享权限");
    assert_eq!(app.w.get(LOCAL), app.local);
    assert!(app.w.enabled_for_test(HOST_SSH));
    assert!(!app.w.enabled_for_test(PROJECT));
    app.w.click_for_test(ui::THEME);
    app.action(ui::THEME).unwrap();
    assert!(app.w.dark());
    app.w.check_view("host-dark");
    app.action(ui::THEME).unwrap();
    assert!(!app.w.dark());
    app.service = Service::Missing;
    app.draw();
    app.w.check_view("host-missing");
    app.w.click_for_test(HOST_NAME);
    app.action(HOST_NAME).unwrap();
    assert!(!app.w.enabled_for_test(HOST_BASIC));
    assert_eq!(app.w.get(SCOPE), "未选择\n基础共享权限");
    app.panel = Some(Panel::Checks(app.host_report(&app.ips, app.service, false)));
    app.draw();
    assert!(app.w.get(PANEL_INFO).contains("1 项需处理"));
    app.w.check_view("checks-no-permission");
    app.action(ui::BACK).unwrap();
    app.w.click_for_test(HOST_NAME);
    app.action(HOST_NAME).unwrap();
    assert!(app.w.enabled_for_test(HOST_BASIC));
    app.local.clear();
    app.ips.clear();
    app.status("没有可用的局域网地址，请连接网络后刷新。", true);
    app.draw();
    app.w.check_view("host-offline");
    assert!(!app.w.enabled_for_test(HOST_BASIC) && !app.w.enabled_for_test(LOCAL));
    app.ips = vec![Ipv4Addr::new(192, 168, 1, 22)];
    app.local = app.ips[0].to_string();
    app.status(READY, false);
    let vanished = std::env::temp_dir().join(format!(
        "not-present-{}",
        crate::common::random_u64().unwrap()
    ));
    app.folder = Some(vanished.clone());
    app.panel = Some(Panel::Checks(app.host_report(&app.ips, app.service, true)));
    app.draw();
    assert!(!vanished.exists());
    assert!(app.w.get(PANEL_INFO).contains("1 项需处理"));
    app.w.check_view("checks-missing-folder");
    app.action(ui::BACK).unwrap();
    app.select_folder(PathBuf::from(
        r"D:\协作文档\设计方案\这是一个非常长的文件夹名称\会议和讨论记录\新版界面与文档",
    ));
    assert!(!app.w.checked(WRITE) && !app.w.checked(SOURCE) && !app.w.checked(POWERSHELL));
    app.w.check_view("project-readonly");
    app.w.check_focus(WRITE);
    app.w.click_for_test(WRITE);
    app.action(WRITE).unwrap();
    app.action(APPLY_PROJECT).unwrap();
    assert!(app.access.documents);
    app.w.check_focus(PROJECT);
    app.w.check_view("host-folder");
    assert_eq!(app.w.get(SCOPE), "文档读写\n另含电脑名");
    app.w.click_for_test(PROJECT);
    app.action(PROJECT).unwrap();
    assert!(app.w.checked(WRITE));
    app.w.click_for_test(SOURCE);
    app.action(SOURCE).unwrap();
    app.action(ui::BACK).unwrap();
    assert!(app.access.documents && !app.access.sources);
    app.action(PROJECT).unwrap();
    app.w.click_for_test(WRITE);
    app.action(WRITE).unwrap();
    app.action(APPLY_PROJECT).unwrap();
    assert_eq!(app.w.get(SCOPE), "文件夹只读\n另含电脑名");
    app.select_folder(PathBuf::from(r"D:\项目\星图工作台"));
    for id in [WRITE, SOURCE, POWERSHELL] {
        app.w.click_for_test(id);
        app.action(id).unwrap();
    }
    assert_eq!(app.w.get(PANEL_INFO), "文档与源码读写和检查");
    app.w.check_view("project");
    app.action(ui::THEME).unwrap();
    app.w.check_view("project-dark");
    app.action(ui::THEME).unwrap();
    app.action(ui::DPI_CHANGE).unwrap();
    assert!(app.w.checked(WRITE) && app.w.checked(SOURCE) && app.w.checked(POWERSHELL));
    app.action(APPLY_PROJECT).unwrap();
    assert_eq!(
        app.access,
        Access {
            documents: true,
            sources: true,
            powershell: true
        }
    );
    app.w.check_view("host-project");
    app.action(PROJECT).unwrap();
    if let Some(Panel::Project(settings)) = &mut app.panel {
        settings.simulate_missing();
    }
    app.draw();
    assert!(!app.w.enabled_for_test(POWERSHELL) && !app.w.checked(POWERSHELL));
    app.w.check_view("project-missing");
    app.action(READ_ONLY).unwrap();
    assert_eq!(app.access, Access::default());
    app.access.sources = true;
    app.select_folder(PathBuf::from(r"D:\项目\另一个项目"));
    app.action(ui::BACK).unwrap();
    assert_eq!(app.access, Access::default());
    app.action(REMOVE).unwrap();
    assert!(!app.w.enabled_for_test(PROJECT));
    app.w.click_for_test(SETUP);
    app.action(SETUP).unwrap();
    assert_eq!(app.page, Page::Setup);
    app.service = Service::Missing;
    app.draw();
    app.w.check_view("setup");
    assert!(!app.w.enabled_for_test(HOST_SSH));
    app.service = Service::Running;
    app.status(
        "服务已运行。可检查本机响应、收紧入站范围或单独停止服务。",
        false,
    );
    app.draw();
    assert!(app.w.has(KEY_INFO) && app.w.has(SCOPE_SSH) && app.w.has(STOP_SSH));
    app.w.check_view("setup-running");
    assert!(app.w.enabled_for_test(HOST_SSH));
    app.page = Page::Client;
    // 模拟主控端与被控端处于不同地址，保证表单校验不会提前停在“本机地址”。
    app.ips = vec![Ipv4Addr::new(192, 168, 1, 9)];
    app.status = "被控电脑无需安装 Codex，连接前需对方确认".into();
    app.draw();
    app.w.check_view("client-blank");
    app.w.check_field_margin(DEST);
    app.w.set(DEST, "192.168.");
    app.w
        .choices(DEST, "192.168.", &["192.168.1.22".into()], true);
    assert_eq!(app.w.get(DEST), "192.168.");
    app.found = vec!["192.168.1.22".into()];
    app.target = app.found[0].clone();
    app.code = "0041".into();
    app.draw();
    app.w.check_view("client-project");
    assert!(!app.w.checked(PRECHECK));
    assert!(!app.w.enabled_for_test(USER));
    app.w.mark_check(PRECHECK, true);
    app.action(PRECHECK).unwrap();
    assert!(app.w.enabled_for_test(USER));
    assert_eq!(app.w.get(PAIR), "配对并验证");
    app.w.check_view("client-ssh-empty");
    app.w.set(USER, "demo");
    app.w.set(PORT, "65536");
    let message = app.action(PAIR).unwrap_err();
    assert!(
        message.contains("端口") || message.contains("OpenSSH 客户端"),
        "{message}"
    );
    assert!(!app.ipc_started && app.session.is_none());
    app.status(message, true);
    app.w.check_view("client-error");
    app.status("被控电脑无需安装 Codex，连接前需对方确认", false);
    app.w.set(PORT, "22");
    app.capture();
    app.w.check_view("client");
    app.panel = Some(Panel::Checks(app.client_report(
        &app.ips,
        config::Registration::Ready,
        true,
        false,
    )));
    app.draw();
    assert!(!app.w.has(REGISTER));
    app.w.check_view("client-checks");
    assert!(app.w.get(PANEL_INFO).contains("本机检查通过"));
    app.action(ui::THEME).unwrap();
    app.w.check_view("client-checks-dark");
    app.action(ui::THEME).unwrap();
    app.panel = Some(Panel::Checks(app.client_report(
        &[],
        config::Registration::Absent,
        false,
        true,
    )));
    app.draw();
    assert!(app.w.has(REGISTER));
    app.w.check_view("client-checks-missing");
    assert!(app.w.get(PANEL_INFO).contains("3 项需处理"));
    app.action(ui::BACK).unwrap();
    assert_eq!(app.w.get(DEST), "192.168.1.22");
    assert_eq!(app.w.get(USER), "demo");
    assert_eq!(app.w.get(PIN), "0041");
    app.w.click_for_test(PRECHECK);
    app.action(PRECHECK).unwrap();
    assert!(!app.w.has(USER) && !app.w.has(PORT) && !app.precheck);
    assert_eq!(app.w.get(PAIR), "开始配对");
    assert_eq!(app.w.get(PIN), "0041");
    app.w.click_for_test(PRECHECK);
    app.action(PRECHECK).unwrap();
    assert!(app.w.has(USER) && app.precheck);
    assert_eq!(app.w.get(PORT), "22");
    assert_eq!(app.w.get(USER), "demo");
    app.action(ui::THEME).unwrap();
    assert_eq!(app.w.get(DEST), "192.168.1.22");
    assert_eq!(app.w.get(PIN), "0041");
    assert_eq!(app.w.get(USER), "demo");
    assert!(app.w.checked(PRECHECK));
    app.w.check_view("client-dark");
    app.action(ui::THEME).unwrap();
    app.action(ui::DPI_CHANGE).unwrap();
    assert_eq!(app.w.get(PIN), "0041");
    assert_eq!(app.w.get(USER), "demo");
    app.grant = Some(Grant {
        window: false,
        powershell: false,
        ssh: true,
        hostname: false,
        files: Files::Off,
    });
    app.event(Event::Waiting {
        pin: "0041".into(),
        expires: Instant::now() + Duration::from_secs(120),
    });
    app.w.check_view("waiting");
    app.deadline = Some(Instant::now() + Duration::from_secs(60));
    app.countdown();
    assert_eq!(app.w.get(TIME_LEFT), "50%");
    app.w.check_view("halfway");
    app.deadline = Some(Instant::now());
    app.countdown();
    assert_eq!(app.w.get(TIME_LEFT), "0%");
    assert_eq!(app.w.get(PIN), "----");
    assert_eq!(app.w.get(PAGE_TITLE), "配对码已过期");
    assert_eq!(app.w.get(PIN_HINT), "本次配对码已失效");
    app.w.check_view("expired");
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let mark = "B28D  185B  932A  A038  76FF".to_string();
    app.event(Event::Incoming {
        ip: Ipv4Addr::new(192, 168, 1, 9),
        mark: mark.clone(),
        deadline: Instant::now() + Duration::from_secs(45),
        decision: tx,
    });
    app.w.check_view("incoming");
    app.action(ui::THEME).unwrap();
    app.w.check_focus(DENY);
    app.w.check_view("incoming-dark");
    app.action(ui::THEME).unwrap();
    app.w.check_focus(DENY);
    app.deadline = Some(Instant::now());
    app.countdown();
    assert_eq!(app.w.get(TIME_LEFT), "0%");
    assert!(!app.w.enabled_for_test(ALLOW));
    assert_eq!(app.w.get(PAGE_TITLE), "确认已超时");
    assert!(rx.try_recv().is_err());
    app.action(DENY).unwrap();
    assert!(!rx.try_recv().unwrap());
    app.event(Event::Approved(Ipv4Addr::new(192, 168, 1, 9)));
    app.w.check_view("sharing");
    assert!(!app.w.has(PAUSE));
    identity::demo_identity(&mut app);
    app.event(Event::Checking(mark));
    app.address = "192.168.1.22".into();
    app.draw();
    app.w.check_view("checking");
    app.address = "192.168.1.22".into();
    app.user = "dev".into();
    app.verified = true;
    app.change(
        Page::Connected,
        "SSH 与 SFTP 验证通过。文件权限由该 Windows 账号决定。",
        false,
    );
    app.w.check_view("verified");
    assert!(!app.w.enabled_for_test(USER));
    assert!(!app.w.has(TRUST_HOST) && !app.w.has(VERIFY));
    app.action(FORGET).unwrap();
    assert!(app.w.enabled_for_test(USER));
    app.w.check_view("verify-reset");
    app.status("连接已建立。请保持两端程序运行。", false);
    app.draw();
    app.w.check_view("verify");
    assert!(app.w.has(TRUST_HOST) && app.w.has(VERIFY));
    app.grant = Some(Grant {
        window: false,
        powershell: false,
        hostname: true,
        files: Files::ReadOnly,
        ssh: false,
    });
    app.status("连接已建立。请保持两端程序运行。", false);
    app.draw();
    app.w.check_view("connected-basic");
    assert!(!app.w.has(USER) && !app.w.has(VERIFY) && !app.w.has(TRUST_HOST));
    app.grant = Some(Grant {
        window: false,
        hostname: true,
        files: Files::ProjectWrite,
        powershell: true,
        ssh: false,
    });
    app.draw();
    app.w.check_view("connected-project");
    app.access = app.grant.unwrap().access();
    app.folder = Some(PathBuf::from(r"D:\项目\星图工作台"));
    app.event(Event::Waiting {
        pin: "0041".into(),
        expires: Instant::now() + Duration::from_secs(120),
    });
    app.w.check_view("waiting-project");
    let (decision, _rx) = std::sync::mpsc::sync_channel(1);
    app.event(Event::Incoming {
        ip: Ipv4Addr::new(192, 168, 1, 9),
        mark: "B28D  185B  932A  A038  76FF".into(),
        deadline: Instant::now() + Duration::from_secs(45),
        decision,
    });
    app.w.check_view("incoming-project");
    app.w.check_focus(DENY);
    app.event(Event::Approved(Ipv4Addr::new(192, 168, 1, 9)));
    app.w.check_view("sharing-project");
    app.clear_session();
    assert_eq!(app.access, Access::default());
    app.folder = None;
    activity_controls(&mut app);
    extra_pages(&mut app);
    assert!(app.user.is_empty() && app.code.is_empty() && app.pending.is_none());
    assert!(!app.verified && !app.precheck && app.session.is_none());
    app.local = "192.168.255.254".into();
    app.ips = vec![app.local.parse().unwrap()];
    app.page = Page::Starting;
    app.status = "正在生成本次配对信息。".into();
    app.draw();
    app.w.check_view("starting");
    app.page = Page::Connecting;
    app.status = "正在建立本次局域网连接。".into();
    app.address = "192.168.1.22".into();
    app.draw();
    app.w.check_view("connecting");
    for dpi in [96, 120, 144, 168] {
        app.w.test_dpi(dpi);
        identity::demo_scale(&mut app, dpi);
        app.page = Page::Host;
        app.status = READY.into();
        app.service = Service::Unregistered;
        app.draw();
        app.w.check_view(&format!("host-{dpi}"));
        app.select_folder(PathBuf::from(r"D:\项目\星图工作台"));
        for id in [WRITE, SOURCE, POWERSHELL] {
            app.w.click_for_test(id);
            app.action(id).unwrap();
        }
        app.w.check_view(&format!("project-{dpi}"));
        app.action(APPLY_PROJECT).unwrap();
        app.w.check_view(&format!("host-project-{dpi}"));
        app.action(REMOVE).unwrap();
        app.page = Page::Client;
        app.status = "被控电脑无需安装 Codex，连接前需对方确认".into();
        app.draw();
        app.w.check_view(&format!("client-{dpi}"));
        app.panel = Some(Panel::Checks(app.client_report(
            &app.ips,
            config::Registration::Conflict,
            true,
            false,
        )));
        app.draw();
        app.w.check_view(&format!("checks-{dpi}"));
        app.action(ui::BACK).unwrap();
        app.action(HISTORY).unwrap();
        app.w.check_view(&format!("history-{dpi}"));
        app.action(ui::BACK).unwrap();
        app.grant = Some(Grant {
            window: false,
            hostname: true,
            ssh: false,
            files: Files::ProjectWrite,
            powershell: true,
        });
        app.page = Page::Connected;
        app.status = "连接已建立。请保持两端程序运行。".into();
        app.address = "192.168.255.254".into();
        app.draw();
        app.w.check_view(&format!("connected-project-{dpi}"));
        app.clear_session();
    }
}

fn activity_controls(app: &mut App) {
    use crate::tools::Call;
    let (host, guest, peer) = crate::session::tests::approved(HostTools {
        window: None,
        hostname: true,
        ssh: false,
        docs: None,
    });
    app.page = Page::Host;
    app.begin_session(host);
    app.grant = Some(Grant {
        window: false,
        powershell: false,
        hostname: true,
        ssh: false,
        files: Files::Off,
    });
    app.event(Event::Approved(Ipv4Addr::new(192, 168, 1, 9)));
    assert!(app.w.enabled_for_test(PAUSE));
    app.w.check_view("sharing-basic");
    app.w.click_for_test(PAUSE);
    app.action(PAUSE).unwrap();
    assert!(app.paused);
    app.w.check_focus(PAUSE);
    assert_eq!(app.w.get(PAUSE), "继续协作");
    app.w.check_view("sharing-paused");
    assert!(
        peer.call(Call::CommandRun {
            name: "hostname".into()
        })
        .is_err()
    );
    app.action(HISTORY).unwrap();
    assert!(app.w.has(STOP) && !app.w.has(CLEAR));
    app.w.check_view("history-paused");
    assert_eq!(app.w.get(LOG_ROW + 2), "已拦截");
    app.action(ui::BACK).unwrap();
    app.action(PAUSE).unwrap();
    assert!(!app.paused);
    let read = || {
        peer.call(Call::CommandRun {
            name: "hostname".into(),
        })
        .unwrap()
    };
    read();
    app.action(HISTORY).unwrap();
    assert!(!app.w.enabled_for_test(OLDER));
    read();
    app.tick();
    assert!(app.w.enabled_for_test(OLDER));
    app.action(OLDER).unwrap();
    assert_eq!(app.w.get(PAGE_NUMBER), "2 / 2");
    assert_eq!(app.w.get(LOG_ROW + 1), "确认配对");
    read();
    app.tick();
    assert_eq!(app.w.get(LOG_ROW + 1), "确认配对");
    assert_eq!(app.w.get(LATEST), "有更新");
    app.action(LATEST).unwrap();
    assert_eq!(app.w.get(LOG_ROW + 1), "读取电脑名");
    assert_eq!(app.w.get(LATEST), "最新");
    app.action(STOP).unwrap();
    assert!(app.session.is_none() && app.panel.is_none());
    app.action(HISTORY).unwrap();
    assert!(app.w.has(CLEAR) && !app.w.has(STOP));
    assert_eq!(app.w.get(LOG_ROW + 1), "连接结束");
    app.w.check_view("history-ended");
    app.action(ui::BACK).unwrap();
    drop(guest);

    let (host, guest, peer) = crate::session::tests::approved(HostTools {
        window: None,
        hostname: true,
        ssh: false,
        docs: None,
    });
    app.page = Page::Client;
    app.begin_session(guest);
    assert_eq!(app.journal.entries().len(), 1);
    app.grant = Some(Grant {
        window: false,
        powershell: false,
        hostname: true,
        ssh: false,
        files: Files::Off,
    });
    app.address = "192.168.1.22".into();
    app.event(Event::Connected(app.grant.unwrap(), peer.clone()));
    assert_eq!(app.w.get(RECEIPT), "待 MCP 查询");
    assert!(app.copy_test(|_, _| false).is_err());
    assert!(!app.waiting_for_query);
    peer.call(Call::CommandList {}).unwrap();
    app.copy_test(|_, text| {
        assert!(text.contains(config::NAME) && text.contains("CommandList"));
        assert!(!text.contains("192.168.") && !text.contains("demo") && !text.contains("0041"));
        true
    })
    .unwrap();
    app.tick();
    assert!(app.waiting_for_query);
    assert_eq!(app.w.get(RECEIPT), "等待新查询");
    app.w.check_view("query-waiting");
    app.action(HISTORY).unwrap();
    peer.call(Call::CommandList {}).unwrap();
    app.tick();
    assert!(!app.waiting_for_query && app.queries == 2);
    app.action(ui::BACK).unwrap();
    assert_eq!(app.w.get(RECEIPT), "已收到查询");
    app.w.check_view("query-received");
    app.action(TASKS).unwrap();
    std::thread::sleep(Duration::from_millis(180));
    app.tick();
    app.w.check_view("tasks-empty");
    app.action(ui::BACK).unwrap();
    host.set_paused(true).unwrap();
    assert_eq!(peer.call(Call::CommandList {}).unwrap()["paused"], true);
    app.tick();
    assert!(app.paused && !app.w.has(PAUSE));
    app.w.check_view("client-paused");
    host.set_paused(false).unwrap();
    assert_ne!(peer.call(Call::CommandList {}).unwrap()["paused"], true);
    app.tick();
    assert!(!app.paused);
    app.clear_session();
    assert_eq!(app.queries, 0);
    host.stop();
    // 文档预览使用模拟日志，仅包含固定类型与结果。
    app.journal = Journal::default();
    app.log_is_client = false;
    for (kind, result) in [
        ("确认配对", Outcome::Success),
        ("读取电脑名", Outcome::Success),
        ("列出目录", Outcome::Success),
        ("读取文件", Outcome::Success),
        ("新建文档", Outcome::Success),
        ("暂停协作", Outcome::Success),
        ("更新文档", Outcome::Blocked),
        ("继续协作", Outcome::Success),
        ("搜索项目", Outcome::Success),
        ("预览替换", Outcome::Success),
        ("编辑源码", Outcome::Success),
        ("校验文件摘要", Outcome::Success),
    ] {
        app.journal.record(kind, result);
    }
    app.page = Page::Sharing;
    app.draw();
    app.action(HISTORY).unwrap();
    if let Some(Panel::History { entries, .. }) = &mut app.panel {
        for (n, entry) in entries.iter_mut().enumerate() {
            entry.at = [9, 42 - n as u16, ((n * 11 + 7) % 60) as u16];
        }
    }
    app.draw();
    app.w.check_view("history");
    app.action(ui::THEME).unwrap();
    app.w.check_view("history-dark");
    app.action(ui::THEME).unwrap();
    app.action(ui::BACK).unwrap();
    app.clear_session();
}
