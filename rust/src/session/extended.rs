use super::*;
fn invoke(peer: &Peer, name: &str, args: Value) -> Result<Value, String> {
    peer.call(Call::parse(json!({"name":name,"arguments":args}))?)
}
fn finish(peer: &Peer, task: &Value) -> Value {
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        let job = invoke(peer, "CommandResult", json!({"task_id":task["task_id"]})).unwrap();
        if job["finished"] == true {
            return job;
        }
        assert!(Instant::now() < until, "{job}");
        thread::sleep(Duration::from_millis(40));
    }
}
#[test]
fn tasks_logs_history_and_connection_quality() {
    let dir = env::temp_dir().join(format!("extended-{}", crate::common::random_u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let ws = Workspace::with_access(
        dir.clone(),
        crate::workspace::Access {
            documents: true,
            sources: true,
            powershell: true,
        },
    )
    .unwrap();
    let (host, guest, peer) = approved(HostTools {
        window: None,
        hostname: false,
        ssh: false,
        docs: Some(ws.clone()),
    });
    let list = invoke(&peer, "CommandList", json!({})).unwrap();
    assert_eq!(
        list["background_tools"],
        json!(["ProjectStats", "FileSearch", "PowerShell"])
    );
    assert_eq!(list["file_versions"], true);
    let status = invoke(&peer, "ConnectionStatus", json!({})).unwrap();
    assert!(status["rtt_ms"].as_f64().unwrap() > 0.0);
    assert!(status["samples"].as_u64().unwrap() >= 2);
    assert!(guest.quality().ends_with(" ms") && host.quality().ends_with(" ms"));
    let path = "版本样例.rs";
    fs::write(dir.join(path), "\u{feff}fn demo() {}\r\n").unwrap();
    let before = invoke(&peer, "FileRead", json!({"path":path})).unwrap();
    let edit =
        json!({"path":path,"old_text":"demo","new_text":"version","sha256":before["sha256"]});
    let after = invoke(&peer, "FileEdit", edit.clone()).unwrap();
    assert!(invoke(&peer, "FileEdit", edit).is_err());
    let history = invoke(&peer, "FileHistory", json!({"path":path})).unwrap();
    let versions = &history["entries"];
    assert_eq!(versions.as_array().unwrap().len(), 2);
    assert_eq!(versions[0]["sha256"], after["sha256"]);
    let old = &versions[1]["version"];
    let diff = invoke(
        &peer,
        "FileDiff",
        json!({"path":path,"version":old,"limit":1}),
    )
    .unwrap();
    assert_eq!(diff["removed"], 1);
    assert_eq!(diff["added"], 1);
    assert_eq!(diff["lines"][0]["text"], "fn demo() {}");
    assert_eq!(diff["nextOffset"], 1);
    let mut restore = json!({"path":path,"version":old,"sha256":after["sha256"]});
    let view = invoke(&peer, "FileRestore", restore.clone()).unwrap();
    assert_eq!(view["preview"], true);
    assert_eq!(view["after_sha256"], before["sha256"]);
    assert!(
        fs::read_to_string(dir.join(path))
            .unwrap()
            .contains("version")
    );
    restore["preview"] = json!(false);
    let result = invoke(&peer, "FileRestore", restore.clone()).unwrap();
    assert_eq!(result["sha256"], before["sha256"]);
    assert!(invoke(&peer, "FileRestore", restore).is_err());
    assert_eq!(ws.local_rows().len(), 3);
    assert_eq!(
        fs::read_to_string(dir.join(path)).unwrap(),
        "\u{feff}fn demo() {}\r\n"
    );
    for op in [
        json!({"tool":"ProjectStats","input":{}}),
        json!({"tool":"FileSearch","input":{"query":"demo"}}),
        json!({"tool":"PowerShell","input":{"command":"Get-FileHash","path":path}}),
    ] {
        let revision = host.task_revision();
        assert_eq!(revision, guest.task_revision());
        let task = invoke(&peer, "CommandStart", op.clone()).unwrap();
        assert_eq!(host.task_revision(), revision + 1);
        assert_eq!(guest.task_revision(), revision + 1);
        assert!(task["expires_in_ms"].is_null());
        let job = finish(&peer, &task);
        assert_eq!(job["state"], "completed", "{job}");
        assert_eq!(job["exit_code"], 0);
        assert!((1..=300_000).contains(&job["expires_in_ms"].as_u64().unwrap()));
        let log = invoke(
            &peer,
            "CommandResult",
            json!({"task_id":task["task_id"],"limit":1,"include_result":false}),
        )
        .unwrap();
        assert!(log.get("result").is_none());
        assert_eq!(log["nextOffset"], 1);
        let rest = invoke(
            &peer,
            "CommandResult",
            json!({"task_id":task["task_id"],"offset":1}),
        )
        .unwrap();
        assert_eq!(rest["log"][0], job["log"][1]);
        match op["tool"].as_str().unwrap() {
            "ProjectStats" => assert_eq!(job["result"]["files"], 1),
            "FileSearch" => assert_eq!(job["result"]["matches"][0]["path"], path),
            _ => assert_eq!(job["result"]["result"]["sha256"], before["sha256"]),
        }
    }
    let jobs = invoke(&peer, "CommandJobs", json!({})).unwrap();
    assert_eq!(jobs["jobs"].as_array().unwrap().len(), 3);
    assert_eq!(host.task_revision(), 3);
    assert_eq!(guest.task_revision(), 3);
    let id = jobs["jobs"][0]["task_id"].clone();
    for name in ["Snapshot", "Screenshot"] {
        assert!(invoke(&peer, name, json!({})).is_err())
    }
    assert!(invoke(&peer, "Window", json!({"action":"info"})).is_err());
    host.set_paused(true).unwrap();
    assert!(invoke(&peer, "FileHistory", json!({"path":path})).is_err());
    assert!(invoke(&peer, "CommandResult", json!({"task_id":id})).is_err());
    assert_eq!(
        invoke(&peer, "ConnectionStatus", json!({})).unwrap()["paused"],
        true
    );
    host.set_paused(false).unwrap();
    host.stop();
    let (_new_host, _new_guest, other) = approved(HostTools {
        window: None,
        hostname: false,
        ssh: false,
        docs: Some(Workspace::new(dir.clone(), true).unwrap()),
    });
    assert!(invoke(&other, "CommandResult", json!({"task_id":id})).is_err());
    assert!(invoke(&other, "FileHistory", json!({"path":path})).is_err());
    assert!(
        invoke(
            &other,
            "CommandStart",
            json!({"tool":"PowerShell","input":{"command":"Get-Date"}})
        )
        .is_err()
    );
    fs::remove_file(dir.join(path)).unwrap();
    fs::remove_dir(dir).unwrap();
}
#[test]
fn screenshot_and_window_grants_are_independent() {
    for screenshot in [true, false] {
        let rights = WindowRights {
            screenshot,
            manage_window: !screenshot,
            ..Default::default()
        };
        let (host, _guest, peer) = approved_with_rights(test_window("chrome.exe"), rights);
        let grant = invoke(&peer, "CommandList", json!({})).unwrap();
        assert_eq!(grant["window_requests"], json!([]));
        let direct = if screenshot {
            json!(["Screenshot", "SharedWindows"])
        } else {
            json!([
                "Window.minimize",
                "Window.maximize",
                "Window.restore",
                "Window.activate",
                "Window.left",
                "Window.right",
                "SharedWindows"
            ])
        };
        assert_eq!(grant["window_direct"], direct);
        assert!(invoke(&peer, "Snapshot", json!({})).is_err());
        assert!(invoke(&peer, "Window", json!({"action":"info"})).is_err());
        if screenshot {
            assert!(invoke(&peer, "Window", json!({"action":"restore"})).is_err());
        } else {
            assert!(invoke(&peer, "Screenshot", json!({})).is_err());
        }
        assert_eq!(host.local_queue().list()["jobs"], json!([]));
    }
}
#[test]
fn paused_window_does_not_start_work() {
    let (host, _guest, peer) = approved(test_window("chrome.exe"));
    host.set_paused(true).unwrap();
    for (name, args) in [
        ("Window", json!({"action":"restore"})),
        ("Screenshot", json!({})),
        ("Snapshot", json!({})),
    ] {
        assert!(invoke(&peer, name, args).is_err());
    }
    assert_eq!(host.local_queue().list()["jobs"], json!([]));
    host.set_paused(false).unwrap();
    assert_eq!(
        invoke(&peer, "CommandList", json!({})).unwrap()["window_permissions"],
        json!(WindowRights::SAMPLE)
    );
}
#[test]
fn invalid_target_closes_grant_without_returning_data() {
    let (host, _guest, peer) = approved(test_window("chrome.exe"));
    let req = invoke(&peer, "Screenshot", json!({})).unwrap();
    assert_eq!(req["state"], "running");
    let result = finish(&peer, &req);
    assert_eq!(result["state"], "failed");
    assert!(result.get("result").is_none());
    assert!(!host.window_rights().any());
    assert_eq!(
        invoke(&peer, "CommandList", json!({})).unwrap()["window_direct"],
        json!([])
    );
    assert!(invoke(&peer, "Screenshot", json!({})).is_err());
}
#[test]
fn cancel_power_check_does_not_end_the_session() {
    let dir = env::temp_dir().join(format!("cancel-{}", crate::common::random_u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let ws = Workspace::with_access(
        dir.clone(),
        crate::workspace::Access {
            documents: false,
            sources: false,
            powershell: true,
        },
    )
    .unwrap();
    let (host, _guest, peer) = approved(HostTools {
        window: None,
        hostname: true,
        ssh: false,
        docs: Some(ws),
    });
    let start = || {
        invoke(
            &peer,
            "CommandStart",
            json!({"tool":"PowerShell","input":{"command":"Get-Date"}}),
        )
        .unwrap()
    };
    let job = start();
    invoke(&peer, "CommandCancel", json!({"task_id":job["task_id"]})).unwrap();
    let final_state = finish(&peer, &job);
    assert_eq!(final_state["state"], "cancelled");
    assert!(final_state.get("result").is_none());
    let second = start();
    host.set_paused(true).unwrap();
    host.set_paused(false).unwrap();
    let final_state = finish(&peer, &second);
    assert_eq!(final_state["state"], "cancelled");
    assert!(final_state.get("result").is_none());
    assert_eq!(
        invoke(&peer, "CommandRun", json!({"name":"hostname"})).unwrap()["exit_code"],
        0
    );
    host.stop();
    fs::remove_dir(dir).unwrap();
}

fn test_window(app: &str) -> HostTools {
    let mut window = crate::desktop::Target::sample(app, "单窗口测试");
    window.allow_interaction(true).unwrap();
    HostTools {
        hostname: false,
        docs: None,
        ssh: false,
        window: Some(window.into()),
    }
}
#[test]
fn earlier_window_client_gets_update_before_pairing() {
    let (host, port) = local_host(test_window("chrome.exe"));
    let Event::Waiting { pin, .. } = event(&host) else {
        panic!("未收到配对码")
    };
    {
        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let (mut tls, _) = wire::connect(tcp).unwrap();
        let request = json!({
            "v":VERSION,"pin":pin,"pause_status":true,"project":true,"public_host":1,
            "window_actions":1,"window_forms":1,"window_permissions":1
        });
        send(&mut tls, &request, 256).unwrap();
        assert_eq!(recv(&mut tls, 256).unwrap(), json!({"state":"update"}));
    }
    assert!(!host.choosing_window());
    assert!(!host.window_rights().any());
    assert!(host.events.try_recv().is_err());
    // 版本不匹配不消耗配对码。新版仍须经过本次授权。
    let new_guest = local_guest(port, pin);
    let Event::Checking(mark) = event(&new_guest) else {
        panic!("新主控端未收到指纹")
    };
    let Event::Incoming {
        mark: other,
        decision,
        ..
    } = event(&host)
    else {
        panic!("没有本次授权页")
    };
    assert_eq!(mark, other);
    decision.send(false).unwrap();
    assert!(matches!(event(&new_guest), Event::End(_)));
    assert!(!host.window_rights().any());
}

#[test]
fn earlier_window_host_cannot_grant_direct_actions() {
    let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let guest = local_guest(socket.local_addr().unwrap().port(), "1234".into());
    let (tcp, _) = socket.accept().unwrap();
    let invitation = Invitation::create().unwrap();
    let (mut tls, mark) = invitation.accept(tcp).unwrap();
    let request = recv(&mut tls, 256).unwrap();
    assert_eq!(request["window_permissions"], WINDOW_POLICY);
    send(&mut tls, &json!({"state":"pending"}), 256).unwrap();
    assert!(matches!(event(&guest), Event::Checking(v) if v == mark));
    let old = json!({
        "state":"approved","grant":test_window("chrome.exe").grant(),
        "window_actions":1,"window_forms":1,
        "window_permissions":{
            "inspect":true,"locate":true,"document_scroll":true,
            "request_screenshot":true,"request_window":true,"request_controls":true
        }
    });
    send(&mut tls, &old, 1024).unwrap();
    let Event::End(message) = event(&guest) else {
        panic!("旧授权不得建立窗口连接")
    };
    assert!(message.contains("窗口授权版本不一致"), "{message}");
    assert!(!guest.window_rights().any());
}

#[test]
fn direct_window_actions_have_no_deferred_approval() {
    for (name, args) in [
        ("Screenshot", json!({})),
        ("Window", json!({"action":"restore"})),
        ("Window", json!({"action":"maximize"})),
        ("Window", json!({"action":"minimize"})),
    ] {
        let (host, _guest, peer) = approved(test_window("chrome.exe"));
        let status = invoke(&peer, "CommandList", json!({})).unwrap();
        assert_eq!(
            status["window_direct"],
            json!([
                "Snapshot",
                "Window.info",
                "Scroll.document",
                "Locate",
                "Screenshot",
                "Window.minimize",
                "Window.maximize",
                "Window.restore",
                "Window.activate",
                "Window.left",
                "Window.right",
                "Click",
                "Scroll.region",
                "AdjustSlider",
                "DragSlider",
                "FillSearch",
                "SharedWindows"
            ])
        );
        assert!(status.get("window_read_seconds").is_none());
        assert_eq!(
            status["window_actions"],
            json!([
                "Click",
                "Scroll",
                "AdjustSlider",
                "DragSlider",
                "FillSearch",
                "Locate"
            ])
        );
        let task = invoke(&peer, name, args).unwrap();
        assert_eq!(task["state"], "running");
        assert_eq!(status["window_requests"], json!([]));
        // 样例没有真实句柄，任务执行时必须发现窗口已失效并撤销。
        assert_eq!(finish(&peer, &task)["state"], "failed");
        assert!(!host.window_rights().any());
    }
}
#[test]
fn unchecked_permissions_never_request_consent() {
    for scope in [
        WindowRights::default(),
        WindowRights {
            inspect: true,
            ..WindowRights::default()
        },
    ] {
        let (host, guest, peer) = approved_with_rights(test_window("chrome.exe"), scope);
        assert!(!host.choosing_window() && !guest.choosing_window());
        host.choose_window(WindowRights::SAMPLE);
        guest.choose_window(WindowRights::SAMPLE);
        assert_eq!(host.window_rights(), scope);
        let caps = invoke(&peer, "CommandList", json!({})).unwrap();
        assert_eq!(caps["window_permissions"], json!(scope));
        assert_eq!(caps["window_actions"], json!([]));
        assert_eq!(caps["window_requests"], json!([]));
        for (tool, args) in [
            ("Window", json!({"action":"minimize"})),
            ("Screenshot", json!({})),
            ("Locate", json!({"control_id":"0123456789abcdef"})),
            (
                "Scroll",
                json!({"control_id":"0123456789abcdef","direction":"down"}),
            ),
            ("Click", json!({"control_id":"0123456789abcdef"})),
            (
                "AdjustSlider",
                json!({"control_id":"0123456789abcdef","value":1}),
            ),
            (
                "FillSearch",
                json!({"control_id":"0123456789abcdef","text":"示例"}),
            ),
        ] {
            assert!(invoke(&peer, tool, args).is_err());
        }
        if !scope.inspect {
            assert!(invoke(&peer, "Snapshot", json!({})).is_err())
        }
        assert!(
            host.local_queue().list()["jobs"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
}
#[test]
fn pause_retains_selection_and_revocation_cannot_be_reversed() {
    let (host, guest, peer) = approved(test_window("chrome.exe"));
    let before = invoke(&peer, "CommandList", json!({})).unwrap();
    host.set_paused(true).unwrap();
    let paused = invoke(&peer, "CommandList", json!({})).unwrap();
    assert_eq!(paused["window_direct"], json!([]));
    assert_eq!(paused["window_requests"], json!([]));
    assert!(!host.window_rights().any());
    host.set_paused(false).unwrap();
    let after = invoke(&peer, "CommandList", json!({})).unwrap();
    assert_eq!(before["window_permissions"], after["window_permissions"]);
    host.close_window();
    host.choose_window(WindowRights::SAMPLE);
    guest.choose_window(WindowRights::SAMPLE);
    let off = invoke(&peer, "CommandList", json!({})).unwrap();
    assert_eq!(off["window_approval"], false);
    assert_eq!(off["window_direct"], json!([]));
    assert_eq!(off["window_requests"], json!([]));
    assert!(!peer.window_rights().any());
    assert!(invoke(&peer, "Snapshot", json!({})).is_err());
    assert!(invoke(&peer, "Screenshot", json!({})).is_err());
}
#[test]
fn negotiated_scope_is_enforced_on_host_too() {
    let tools = test_window("chrome.exe");
    let life = Lifetime::default();
    for name in [
        "Locate",
        "AdjustSlider",
        "DragSlider",
        "FillSearch",
        "FillText",
        "MovePointer",
    ] {
        let mut args = json!({"control_id":"0123456789abcdef"});
        if name == "DragSlider" {
            args["percent"] = json!(65);
        }
        if matches!(name, "FillSearch" | "FillText") {
            args["text"] = json!("测试");
        }
        if name == "AdjustSlider" {
            args["value"] = json!(1);
        }
        let answer = host_reply(&tools, &life, json!({"name":name,"arguments":args}), false);
        assert!(answer["error"].as_str().unwrap().contains("协商"));
    }
}

#[test]
fn cancelling_window_sharing_keeps_selected_project_and_never_reopens_on_resume() {
    let dir = env::temp_dir().join(format!("mixed-{}", crate::common::random_u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let path = "示例.md";
    fs::write(dir.join(path), "项目文件").unwrap();
    let mut tools = test_window("msedge.exe");
    tools.docs = Some(Workspace::new(dir.clone(), false).unwrap());
    let scope = WindowRights {
        screenshot: true,
        ..Default::default()
    };
    let (host, _guest, peer) = approved_with_rights(tools, scope);
    let caps = invoke(&peer, "CommandList", json!({})).unwrap();
    assert_eq!(
        caps["window_direct"],
        json!(["Screenshot", "SharedWindows"])
    );
    assert_eq!(caps["window_requests"], json!([]));
    assert!(invoke(&peer, "Snapshot", json!({})).is_err());
    host.set_paused(true).unwrap();
    host.close_window();
    host.set_paused(false).unwrap();
    let off = invoke(&peer, "CommandList", json!({})).unwrap();
    assert_eq!(off["desktop"], false);
    assert_eq!(off["window_requests"], json!([]));
    assert_eq!(off["files"], caps["files"]);
    assert_eq!(off["source_write"], false);
    assert_eq!(off["document_write"], false);
    assert!(invoke(&peer, "Screenshot", json!({})).is_err());
    let read = invoke(&peer, "FileRead", json!({"path":path})).unwrap();
    assert_eq!(read["text"], "项目文件");
    assert!(
        invoke(
            &peer,
            "FileWrite",
            json!({"path":"新文件.md","text":"未授权"})
        )
        .is_err()
    );
    assert!(!dir.join("新文件.md").exists());
    host.stop();
    fs::remove_file(dir.join(path)).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn launch_only_uses_a_fixed_app_and_never_shares_new_windows() {
    use crate::desktop::{Builtin, Selection};
    for (builtin, name, other) in [
        (Builtin::Notepad, "notepad", "calculator"),
        (Builtin::Calculator, "calculator", "notepad"),
    ] {
        let scope = WindowRights {
            calculator: builtin == Builtin::Calculator,
            notepad: builtin == Builtin::Notepad,
            ..Default::default()
        };
        let (host, _guest, peer) = approved_with_rights(
            HostTools {
                window: Some(Selection::default()),
                hostname: false,
                docs: None,
                ssh: false,
            },
            scope,
        );
        let call = |app: &str| invoke(&peer, "OpenApp", json!({"app":app}));
        let caps = invoke(&peer, "CommandList", json!({})).unwrap();
        assert_eq!(caps["window_direct"], json!([format!("OpenApp.{name}")]));
        assert!(invoke(&peer, "SharedWindows", json!({})).is_err());
        assert!(invoke(&peer, "Snapshot", json!({})).is_err());
        assert!(call(other).is_err());
        assert!(call("other").is_err());
        host.set_paused(true).unwrap();
        assert!(call(name).is_err());
        host.set_paused(false).unwrap();
        if builtin.available() {
            let opened = call(name).unwrap();
            assert_eq!(opened["simulated"], true);
            assert_eq!(opened["launch_requested"], true);
            assert_eq!(opened["added_to_share"], false);
            assert!(call(name).is_err());
        } else {
            assert!(call(name).is_err())
        }
        assert!(invoke(&peer, "SharedWindows", json!({})).is_err());
        host.close_window();
        assert!(call(name).is_err());
        assert_eq!(
            invoke(&peer, "CommandList", json!({})).unwrap()["window_direct"],
            json!([])
        );
    }
}
#[test]
fn selected_windows_do_not_expose_titles_or_reuse_ids() {
    use crate::desktop::{Selection, Target};
    let mut first = Target::sample("msedge.exe", "隐私标题一");
    first.allow_interaction(true).unwrap();
    let second = Target::sample("cmd.exe", "隐私标题二");
    assert!(Selection::new(vec![first.clone(), first.clone()]).is_err());
    assert!(
        Selection::new(
            (0..7)
                .map(|index| Target::sample("test.exe", &index.to_string()))
                .collect()
        )
        .is_err()
    );
    let group = Selection::new(vec![first, second]).unwrap();
    let mut old_id = String::new();
    for _ in 0..2 {
        let (host, _guest, peer) = approved_with_rights(
            HostTools {
                window: Some(group.clone()),
                hostname: false,
                docs: None,
                ssh: false,
            },
            WindowRights::ALL,
        );
        let windows = invoke(&peer, "SharedWindows", json!({})).unwrap();
        assert!(!windows.to_string().contains("隐私标题"));
        assert!(!windows.to_string().contains("hwnd"));
        let list = &windows["windows"];
        assert_eq!(list[0]["text"], true);
        assert_eq!(list[1]["inspect"], false);
        assert_eq!(list[1]["text"], false);
        assert_eq!(list[1]["pointer"], false);
        assert_eq!(list[1]["screenshot"], true);
        assert!(invoke(&peer, "Snapshot", json!({"window_id":list[1]["window_id"]})).is_err());
        assert!(invoke(&peer, "Window", json!({"action":"info"})).is_err());
        if !old_id.is_empty() {
            assert!(invoke(&peer, "Screenshot", json!({"window_id":old_id})).is_err());
        }
        old_id = list[0]["window_id"].as_str().unwrap().to_owned();
        assert_eq!(host.local_queue().list()["jobs"], json!([]));
        host.close_window();
        assert!(invoke(&peer, "SharedWindows", json!({})).is_err());
    }
}
