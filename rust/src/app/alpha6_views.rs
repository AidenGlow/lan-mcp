use super::*;
fn inspect_scales(app: &mut App, label: &str) {
    for dpi in [96, 120, 144, 168, 192] {
        app.w.test_dpi(dpi);
        app.action(ui::DPI_CHANGE).unwrap();
        if app.page == Page::Incoming {
            assert!(app.w.checked(INSPECT));
            app.w.check_focus(DENY);
        }
        if dpi != 192 {
            app.w.check_view(&format!("{label}-{dpi}"));
        }
    }
}
pub(super) fn extra_pages(app: &mut App) {
    use crate::{desktop::Target, tools::Call};
    use std::fs;
    let original = app.w.dark();
    app.clear_session();
    app.devices = devices::Book::sample();
    let ip = Ipv4Addr::new(192, 168, 1, 31);
    app.devices.remember(ip);
    app.ips = vec![Ipv4Addr::new(192, 168, 1, 12)];
    app.local = app.ips[0].to_string();
    app.page = Page::Client;
    app.target = ip.to_string();
    app.code = "0042".into();
    app.precheck = true;
    app.user = "demo".into();
    app.port = "2222".into();
    app.found = (31..38).map(|i| format!("192.168.1.{i}")).collect();
    app.draw();
    app.action(DEVICES).unwrap();
    app.w.check_view("devices");
    if let Some(Panel::Devices(v)) = &mut app.panel {
        v.update_presence(&[], &app.w);
        assert_eq!(app.w.get(234), "未发现");
        v.update_presence(&app.found, &app.w);
        assert_eq!(app.w.get(234), "待配对");
    }
    app.action(226).unwrap();
    app.w.check_view("devices-last");
    app.action(225).unwrap();
    app.action(220).unwrap();
    app.w.check_view("device-name");
    app.action(230).unwrap();
    app.action(210).unwrap();
    assert_eq!(app.target, ip.to_string());
    assert!(app.code.is_empty() && !app.precheck && app.user.is_empty() && app.port == "22");
    app.w.check_focus(PIN);
    assert_eq!(app.w.get(PAIR), "重新配对");
    app.w.check_view("reconnect");
    app.clear_session();
    app.page = Page::Setup;
    setup_flow::check_consent_paths(app);
    app.panel = Some(Panel::Installing(setup_flow::Running::demo(
        crate::setup::Step::Restrict,
    )));
    app.draw();
    app.w.check_view("installing");
    app.action(setup_flow::NO_MORE).unwrap();
    assert!(!app.w.enabled_for_test(setup_flow::NO_MORE));
    app.w.check_view("install-stop");
    app.panel = None;
    app.page = Page::Host;
    app.panel = Some(Panel::Windows(windows::Picker::sample()));
    app.draw();
    app.w.check_view("window-picker");
    // 只操作模拟的选窗草稿。跨页后回到第一页，原选择和顺序保持不变。
    app.action(241).unwrap();
    app.action(243).unwrap();
    assert_eq!(app.w.get(244), "使用这 2 个窗口");
    app.action(247).unwrap();
    app.action(241).unwrap();
    assert_eq!(app.w.get(241), "已选  3");
    app.action(241).unwrap();
    app.action(246).unwrap();
    assert_eq!(app.w.get(241), "已选  1");
    assert_eq!(app.w.get(243), "已选  2");
    app.w.check_view("window-picker-multi");
    inspect_scales(app, "window-picker-multi");
    app.action(ui::THEME).unwrap();
    app.w.check_view("window-picker-dark");
    app.action(ui::THEME).unwrap();
    app.action(ui::BACK).unwrap();
    assert!(app.window.is_none());
    app.panel = Some(Panel::Windows(windows::Picker::sample()));
    app.draw();
    app.action(241).unwrap();
    app.action(245).unwrap();
    assert_eq!(app.w.get(244), "仅启动应用");
    app.action(244).unwrap();
    assert!(app.window.as_ref().unwrap().items().is_empty());
    app.w.check_view("host-launch-only");
    app.window = Some(Target::fixture().into());
    app.folder = Some(PathBuf::from(r"D:\示例项目"));
    app.service = Service::Running;
    app.status(READY, false);
    app.access = Access {
        documents: true,
        sources: true,
        powershell: true,
    };
    app.draw();
    app.w.check_view("host-window");
    let demo = Grant {
        window: true,
        powershell: true,
        hostname: true,
        files: Files::ProjectWrite,
        ssh: false,
    };
    app.grant = Some(demo);
    app.page = Page::Connected;
    app.address = ip.to_string();
    app.draw();
    app.w.check_view("client-window");
    {
        let mut target = Target::sample("msedge.exe", "窗口协作试用页 · 远控 MCP");
        target.allow_interaction(true).unwrap();
        let tools = HostTools {
            window: Some(target.into()),
            hostname: false,
            ssh: false,
            docs: None,
        };
        app.grant = Some(tools.grant());
        let (host, _guest, peer) = crate::session::tests::approved(tools);
        app.peer = Some(peer);
        app.draw();
        app.w.check_view("client-interactive");
        app.peer = None;
        app.grant = Some(demo);
        host.stop();
    }
    {
        let mut target = Target::sample("msedge.exe", "窗口协作试用页 · 远控 MCP");
        target.allow_interaction(true).unwrap();
        let mut other = Target::sample("viewer.exe", "样机预览");
        other.allow_interaction(true).unwrap();
        let selection = crate::desktop::Selection::new(vec![target, other]).unwrap();
        let tools = HostTools {
            window: Some(selection.clone()),
            hostname: false,
            ssh: false,
            docs: None,
        };
        let folder = app.folder.take();
        let saved = app.access;
        app.page = Page::Host;
        app.grant = Some(tools.grant());
        app.window = Some(selection);
        let (host, _guest, decision) = crate::session::tests::pair(tools);
        app.begin_session(host);
        app.event(Event::Incoming {
            ip,
            mark: "B28D  185B  932A  A038  76FF".to_string(),
            deadline: Instant::now() + Duration::from_secs(45),
            decision,
        });
        assert!(app.w.has(INSPECT) && !app.w.checked(INSPECT));
        app.w.check_focus(DENY);
        assert!(!app.w.enabled_for_test(ALLOW));
        assert!(!app.w.enabled_for_test(PERMIT_TURN));
        assert!(!app.w.enabled_for_test(PERMIT_LOCATE));
        app.w.check_view("rights-off");
        let shared = app.window.replace(crate::desktop::Selection::default());
        app.draw();
        for field in [
            INSPECT,
            PERMIT_SCREENSHOT,
            PERMIT_MANAGE,
            PERMIT_TEXT,
            PERMIT_POINTER,
        ] {
            assert!(!app.w.enabled_for_test(field))
        }
        app.w.click_for_test(PERMIT_CALC);
        app.action(PERMIT_CALC).unwrap();
        assert!(app.w.enabled_for_test(ALLOW));
        app.w.check_view("rights-launch-only");
        app.w.click_for_test(PERMIT_CALC);
        app.action(PERMIT_CALC).unwrap();
        app.window = shared;
        app.draw();
        app.action(ALLOW).unwrap();
        assert!(app.decision.is_some());
        app.w.click_for_test(INSPECT);
        app.action(INSPECT).unwrap();
        assert!(app.w.enabled_for_test(PERMIT_TURN));
        assert!(app.w.enabled_for_test(ALLOW));
        app.w.check_view("rights-inspect");
        for key in [
            PERMIT_TURN,
            PERMIT_LOCATE,
            PERMIT_CONTROLS,
            PERMIT_TEXT,
            PERMIT_POINTER,
        ] {
            app.w.click_for_test(key);
            app.action(key).unwrap();
        }
        app.w.click_for_test(INSPECT);
        app.action(INSPECT).unwrap();
        for key in [
            PERMIT_TURN,
            PERMIT_LOCATE,
            PERMIT_CONTROLS,
            PERMIT_TEXT,
            PERMIT_POINTER,
        ] {
            assert!(!app.w.checked(key));
        }
        app.w.click_for_test(PERMIT_SCREENSHOT);
        app.action(PERMIT_SCREENSHOT).unwrap();
        assert!(app.w.enabled_for_test(ALLOW));
        assert!(!app.w.checked(INSPECT));
        app.w.check_view("rights-shot-only");
        app.w.click_for_test(PERMIT_SCREENSHOT);
        app.action(PERMIT_SCREENSHOT).unwrap();
        for key in WINDOW_OPTIONS {
            app.w.click_for_test(key);
            app.action(key).unwrap();
        }
        app.w.check_view("rights-consent");
        inspect_scales(app, "rights-consent");
        app.action(ui::THEME).unwrap();
        assert!(app.w.checked(INSPECT));
        app.w.check_view("rights-consent-dark");
        app.action(ui::THEME).unwrap();
        app.action(ALLOW).unwrap();
        assert!(!app.w.enabled_for_test(INSPECT));
        let deadline = Instant::now() + Duration::from_secs(6);
        while app.page == Page::Incoming {
            app.tick();
            assert!(Instant::now() < deadline, "等待共享页超时");
            std::thread::sleep(Duration::from_millis(12));
        }
        assert!(app.page == Page::Sharing);
        let granted = app.session.as_ref().unwrap().window_rights();
        assert_eq!(granted, WindowRights::ALL);
        assert!(app.w.has(PERMISSION_SUMMARY));
        assert_eq!(
            app.w.get(PERMISSION_SUMMARY),
            "已开启　识别、定位、翻页、截图、窗口、控件、指针、填表、计算器、记事本"
        );
        app.w.check_view("rights-active");
        inspect_scales(app, "rights-active");
        app.action(ui::THEME).unwrap();
        app.w.check_view("rights-active-dark");
        app.action(ui::THEME).unwrap();
        app.action(PAUSE).unwrap();
        assert!(app.paused && app.w.has(END_WINDOW));
        assert!(!app.active_window_rights().any());
        assert_eq!(
            app.w.get(PERMISSION_SUMMARY),
            "已开启　识别、定位、翻页、截图、窗口、控件、指针、填表、计算器、记事本"
        );
        app.w.check_view("rights-paused");
        app.action(PAUSE).unwrap();
        assert!(!app.paused);
        assert_eq!(app.active_window_rights(), granted);
        app.action(END_WINDOW).unwrap();
        assert!(!app.session.as_ref().unwrap().window_rights().any());
        assert!(!app.w.has(PERMISSION_SUMMARY) && !app.w.has(END_WINDOW));
        app.w.check_view("rights-stopped");
        app.clear_session();
        app.folder = folder;
        app.window = Some(Target::fixture().into());
        app.grant = Some(demo);
        app.access = saved;
    }
    let path = std::env::temp_dir().join(format!("gui-{}", crate::common::random_u64().unwrap()));
    fs::create_dir(&path).unwrap();
    let ws = Workspace::new(path.clone(), true).unwrap();
    let file = "任务说明.md";
    let mut hash = None;
    for text in [
        "初稿\n",
        "准备本地项目\n",
        "核对项目\n检查权限\n",
        "阅读文件\n预览更改\n",
        "确认版本\n查看记录\n",
        "检查权限\n预览更改\n保存版本\n",
    ] {
        let res = ws.write(file, text, hash.as_deref()).unwrap();
        hash = Some(res["sha256"].as_str().unwrap().to_string());
    }
    let (host, guest, peer) = crate::session::tests::approved(HostTools {
        window: Some(Target::fixture().into()),
        hostname: false,
        ssh: false,
        docs: Some(ws.clone()),
    });
    app.page = Page::Host;
    app.begin_session(host);
    app.event(Event::Approved(ip));
    app.w.check_view("sharing-window");
    // 模拟句柄不指向真实窗口，授权后直接启动并在身份校验处失败，界面应留在共享页。
    let shot = peer.call(Call::Screenshot { window_id: None }).unwrap();
    assert_eq!(shot["state"], "running");
    app.tick();
    assert_eq!(app.page, Page::Sharing);
    assert!(app.panel.is_none());
    app.action(TASKS).unwrap();
    fn wait_rows(app: &mut App, expected: usize) {
        let until = Instant::now() + Duration::from_secs(6);
        loop {
            app.tick();
            if matches!(&app.panel,Some(Panel::Tasks(v)) if v.finished_rows(expected)) {
                break;
            }
            assert!(Instant::now() < until, "任务页没有自动更新到 {expected} 行");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    wait_rows(app, 1);
    // 任务页保持打开，不点刷新。用实际回环请求验证从已完成列表中自动发现新任务。
    for (i, args) in [
        serde_json::json!({"tool":"FileSearch","input":{"query":"版本"}}),
        serde_json::json!({"tool":"ProjectStats","input":{}}),
    ]
    .into_iter()
    .enumerate()
    {
        let call =
            Call::parse(serde_json::json!({"name":"CommandStart","arguments":args})).unwrap();
        peer.call(call).unwrap();
        wait_rows(app, i + 2);
    }
    app.w.check_view("tasks");
    app.action(ui::BACK).unwrap();
    app.clear_session();
    guest.stop();

    app.page = Page::Host;
    app.folder = Some(path.clone());
    app.version_space = Some(ws);
    app.draw();
    app.action(VERSIONS).unwrap();
    app.w.check_view("versions");
    app.action(261).unwrap();
    app.w.check_view("version-diff");
    assert!(app.w.enabled_for_test(269));
    app.action(270).unwrap();
    app.action(260).unwrap();
    assert!(!app.w.enabled_for_test(269));
    app.w.check_view("version-same");
    app.action(ui::BACK).unwrap();
    app.action(REMOVE).unwrap();
    assert!(app.version_space.is_none());
    fs::remove_file(path.join(file)).unwrap();
    fs::remove_dir(path).unwrap();
    app.found.clear();
    app.devices = devices::Book::default();
    app.target.clear();
    assert_eq!(original, app.w.dark());
}
