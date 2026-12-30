//! 只用独立配置打开测试程序写入的本地静态页面。不会使用日常浏览器资料。
use super::*;
use std::{os::windows::process::CommandExt, time::Instant};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

struct Owned {
    child: Child,
    token: String,
    target: Option<desktop::Target>,
}
impl Drop for Owned {
    fn drop(&mut self) {
        if let Some(t) = &self.target {
            desktop::close_owned_browser(t, self.child.id(), &self.token);
        }
        for _ in 0..25 {
            if self.child.try_wait().is_ok_and(|s| s.is_some()) {
                return;
            }
            thread::sleep(Duration::from_millis(120))
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn launch(dir: &Path, kind: &str) -> Owned {
    let token = format!("{:016x}", common::random_u64().unwrap());
    let page = dir.join("screen.html");
    let profile = dir.join("test-browser");
    assert!(!dir.exists());
    fs::create_dir_all(&profile).unwrap();
    // 用户可直接双击的同一份离线体验页。只给测试副本加随机标题和隐私哨兵。
    let doc=include_str!("../../docs/try-window.html")
        .replace("<title>",&format!("<title>MCP UI test {token} "))
        .replace("<!-- offline-fixture -->",r#"<div style="position:fixed;bottom:2px;left:2px;font-size:11px">
            <input type="password" value="FAKE_PASSWORD_218" aria-label="Secret">
            <input value="FAKE_FIELD_327" aria-label="Private field">
            <span>FAKE_BODY_475</span><button disabled style="display:inline;min-height:1px;padding:1px">Disabled</button></div>"#);
    fs::write(&page, doc).unwrap();
    let exe = match kind {
        "chrome" => PathBuf::from(env::var_os("ProgramFiles").unwrap())
            .join("Google/Chrome/Application/chrome.exe"),
        "edge" => PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap())
            .join("Microsoft/Edge/Application/msedge.exe"),
        _ => unreachable!(),
    };
    let mut command = Command::new(exe);
    let child = command
        .current_dir(dir)
        .arg(format!("--user-data-dir={}", profile.display()))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-sync",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-default-apps",
            "--disable-extensions",
            "--disable-background-mode",
            "--new-window",
            "--window-size=940,760",
            "--window-position=96,80",
            "--disable-session-crashed-bubble",
            "--host-resolver-rules=MAP * ~NOTFOUND",
        ])
        .arg(format!(
            "file:///{}",
            page.to_string_lossy().replace('\\', "/")
        ))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut app = Owned {
        child,
        token,
        target: None,
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(mut t) = desktop::owned_browser(app.child.id(), &app.token) {
            t.allow_interaction(true).unwrap();
            app.target = Some(t);
            break;
        }
        assert!(
            app.child.try_wait().unwrap().is_none(),
            "独立浏览器提前退出"
        );
        assert!(
            Instant::now() < deadline,
            "没有找到当前测试子进程和带随机标题的离线样例"
        );
        thread::sleep(Duration::from_millis(120));
    }
    thread::sleep(Duration::from_millis(950));
    app.target.as_ref().unwrap().validate().unwrap();
    app
}
fn client(kind: &str, verb: &str, token: Option<&str>) -> Value {
    assert!(matches!(
        verb,
        "status"
            | "windows"
            | "snapshot"
            | "click"
            | "scroll"
            | "result"
            | "locate"
            | "slider"
            | "search"
    ));
    let shell = match kind {
        "cmd" => system::system_dir().unwrap().join("cmd.exe"),
        "ps" => PathBuf::from(env::var_os("ProgramFiles").unwrap()).join("PowerShell/7/pwsh.exe"),
        _ => unreachable!(),
    };
    let mut c = Command::new(shell);
    c.env("MCP_LOCAL_TEST_CLIENT", env::current_exe().unwrap());
    if let Some(id) = token {
        assert!(jobs::valid_id(id))
    }
    let suffix = match (verb, token) {
        ("status", None) => "status".to_owned(),
        ("windows", None) => "windows".to_owned(),
        ("snapshot", None) => "snapshot".to_owned(),
        ("result", Some(id)) => format!("result {id} --wait"),
        ("click", Some(id)) => format!("click {id}"),
        ("scroll", Some(id)) => format!("scroll {id} down"),
        ("locate", Some(id)) => format!("locate {id}"),
        ("slider", Some(id)) => format!("slider {id} 55"),
        ("search", Some(id)) => format!("search {id} 另一项"),
        _ => unreachable!(),
    };
    if kind == "cmd" {
        c.args(["/D", "/S", "/C"]).raw_arg(format!(
            "\"\"%MCP_LOCAL_TEST_CLIENT%\" {prefix} {suffix}\"",
            prefix = "--ui"
        ));
    } else {
        c.args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!(
                "& $env:MCP_LOCAL_TEST_CLIENT --ui {suffix} | Out-String"
            ));
    }
    let out = c
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{} CLI failed {:?} {} {}",
        kind,
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn check_direct(host: &session::Session, job: &Value, op: desktop::Action) -> String {
    let rights = host.window_rights();
    if op == desktop::Action::Screenshot {
        assert!(rights.screenshot);
    } else if matches!(op, desktop::Action::Window(_)) {
        assert!(rights.manage_window);
    } else if matches!(op, desktop::Action::FillText(_)) {
        assert!(rights.inspect && rights.text);
    } else if op == desktop::Action::Locate {
        assert!(rights.locate);
    } else if matches!(op, desktop::Action::Scroll(_)) {
        assert!(rights.document_scroll);
    } else if op != desktop::Action::Snapshot {
        assert!(rights.controls);
    }
    assert_eq!(job["state"], "running", "{job}");
    assert_eq!(job["operation"], op.label());
    job["task_id"].as_str().unwrap().to_owned()
}
fn fresh(host: &session::Session, kind: &str) -> Value {
    let job = client(kind, "snapshot", None);
    let id = check_direct(host, &job, desktop::Action::Snapshot);
    let outcome = client(kind, "result", Some(&id));
    assert_eq!(outcome["state"], "completed");
    checked_snapshot(outcome)
}
fn checked_snapshot(outcome: Value) -> Value {
    let text = outcome.to_string();
    for secret in [
        "FAKE_FIELD",
        "FAKE_PASSWORD",
        "FAKE_BODY",
        "Disabled",
        "Private field",
        "Secret",
        "样例A",
        "另一项",
        "项目 A",
        "已被替换",
    ] {
        assert!(!text.contains(secret));
    }
    assert_eq!(outcome["result"]["text_values_included"], false);
    assert!(outcome["result"]["expires_in_ms"].as_u64().unwrap() > 0);
    let entries = outcome["result"]["controls"].as_array().unwrap();
    assert!(entries.iter().all(|row| matches!(
        row["type"].as_str(),
        Some("button" | "link" | "checkbox" | "document" | "slider" | "searchbox" | "textbox")
    )));
    outcome["result"].clone()
}
fn id_for(data: &Value, name: &str) -> String {
    let entries = data["controls"].as_array().unwrap();
    let found = entries.iter().find(|v| v["label"] == name);
    found
        .and_then(|v| v["control_id"].as_str())
        .unwrap_or_else(|| panic!("测试控件不可用 {name} {data}"))
        .to_string()
}

fn finish(codex: &mut Codex, tid: &Value, job: &str, start: i32) -> Value {
    terminal(codex, tid, job, start, "completed")
}
fn terminal(codex: &mut Codex, tid: &Value, job: &str, start: i32, expected: &str) -> Value {
    let until = Instant::now() + Duration::from_secs(12);
    let mut n = start;
    loop {
        let done = codex.call(tid, n, "CommandResult", json!({"task_id":job}), false);
        if done["finished"] == true {
            assert_eq!(done["state"], expected, "{done}");
            return done;
        }
        n += 1;
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(100))
    }
}
pub fn run(dir: &Path, kind: &str) {
    let browser = launch(dir, kind);
    let (host, _guest, peer) = session::tests::approved_with_rights(
        tools::HostTools {
            window: Some(browser.target.as_ref().unwrap().clone().into()),
            ssh: false,
            hostname: false,
            docs: None,
        },
        jobs::WindowRights {
            text: true,
            ..jobs::WindowRights::SAMPLE
        },
    );
    let broker = session::Broker::default();
    *broker.lock().unwrap() = Some(peer);
    ipc::start(broker.clone()).unwrap();
    let mut codex = Codex::start(&dir.join("test-codex"), &env::current_exe().unwrap());
    let tid = codex.create_thread();
    for shell in ["cmd", "ps"] {
        let caps = client(shell, "status", None);
        assert_eq!(
            caps["window_actions"],
            json!([
                "Click",
                "Scroll",
                "AdjustSlider",
                "DragSlider",
                "FillSearch",
                "Locate",
                "FillText"
            ])
        );
        println!("{shell} → --ui status 已确认本次窗口授权");
    }
    let grant = codex.call(&tid, 500, "CommandList", json!({}), false);
    assert_eq!(
        grant["window_actions"],
        json!([
            "Click",
            "Scroll",
            "AdjustSlider",
            "DragSlider",
            "FillSearch",
            "Locate",
            "FillText"
        ])
    );
    assert!(grant.get("window_read_seconds").is_none());
    assert_eq!(
        grant["window_direct"],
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
            "FillText",
            "SharedWindows"
        ])
    );
    assert_eq!(grant["window_requests"], json!([]));
    let selection = codex.call(&tid, 490, "SharedWindows", json!({}), false);
    assert_eq!(selection["windows"].as_array().unwrap().len(), 1);
    assert_eq!(client("cmd", "windows", None), selection);
    assert_eq!(client("ps", "windows", None), selection);
    assert_eq!(selection["windows"][0]["text"], true);
    assert_eq!(selection["windows"][0]["pointer"], false);
    assert!(!selection.to_string().contains("MCP UI test"));
    let target_id = selection["windows"][0]["window_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(jobs::valid_id(&target_id));
    let snap = codex.call(&tid, 501, "Snapshot", json!({"window_id":target_id}), false);
    let job = check_direct(&host, &snap, desktop::Action::Snapshot);
    let before = checked_snapshot(finish(&mut codex, &tid, &job, 502));
    assert_eq!(before["slider_values_included"], true);
    assert_eq!(before["window_id"], target_id);
    let field = id_for(&before, "备注");
    codex.call(&tid, 540, "MovePointer", json!({"control_id":field}), true);
    codex.call(&tid, 541, "OpenApp", json!({"app":"notepad"}), true);
    let original_job = job;
    let id = id_for(&before, "刷新预览");
    let _ = id_for(&before, "预览比例");
    let _ = id_for(&before, "搜索示例");
    let foreground = browser.target.as_ref().unwrap().test_foreground();
    println!("{kind} 样例窗口在前台 {foreground}");
    let mark = if kind == "edge" {
        client("cmd", "locate", Some(&id))
    } else {
        codex.call(&tid, 601, "Locate", json!({"control_id":id}), false)
    };
    let job = check_direct(&host, &mark, desktop::Action::Locate);
    if foreground {
        let marker = finish(&mut codex, &tid, &job, 602);
        assert_eq!(marker["result"]["shown"], true);
        assert_eq!(marker["result"]["mouse_moved"], false);
        assert_eq!(marker["result"]["snapshot_consumed"], false);
        println!("{kind} 已在样例按钮上显示定位标记，未消耗控件编号");
    } else {
        let marker = terminal(&mut codex, &tid, &job, 602, "failed");
        assert!(marker["error"].as_str().unwrap().contains("前台"));
        println!("{kind} 样例在后台，已验证定位被阻止且未消耗控件编号");
    }
    let review = checked_snapshot(finish(&mut codex, &tid, &original_job, 698));
    assert_eq!(id_for(&review, "刷新预览"), id);
    assert!(review["expires_in_ms"].as_u64() < before["expires_in_ms"].as_u64());
    let task = codex.call(&tid, 701, "Click", json!({"control_id":id}), false);
    let job = check_direct(&host, &task, desktop::Action::Click);
    let done = finish(&mut codex, &tid, &job, 702);
    assert_eq!(done["result"]["method"], "invoke");
    let old = finish(&mut codex, &tid, &original_job, 900);
    assert_eq!(old["result"]["actionable_count"], 0);
    assert_eq!(old["result"]["expires_in_ms"], 0);
    assert!(!old.to_string().contains("control_id"));
    codex.call(&tid, 901, "Click", json!({"control_id":id}), true);
    thread::sleep(Duration::from_millis(3100));
    let after = fresh(&host, "ps");
    let _ = id_for(&after, "预览已刷新");
    println!("{kind} 本地测试页按钮通过 Codex app-server 调用，重新识别已确认标签变化");
    let check = id_for(&after, "显示标记");
    let task = client("ps", "click", Some(&check));
    let job = check_direct(&host, &task, desktop::Action::Click);
    let done = client("ps", "result", Some(&job));
    assert_eq!(done["result"]["method"], "toggle", "{done}");
    thread::sleep(Duration::from_millis(3100));
    let state = fresh(&host, "cmd");
    assert!(
        state["controls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["label"] == "显示标记" && c["checked"] == true),
        "{state}"
    );
    println!("{kind} PowerShell 调用 --ui click，CMD 复读已确认勾选，输入框和正文未传输");
    let slider = id_for(&state, "预览比例");
    assert!(
        state["controls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["control_id"] == slider
                && v["current"] == 40
                && v["min"] == 0
                && v["max"] == 100)
    );
    codex.call(
        &tid,
        920,
        "AdjustSlider",
        json!({"control_id":slider,"value":200}),
        true,
    );
    let task = codex.call(
        &tid,
        921,
        "DragSlider",
        json!({"control_id":slider,"percent":75}),
        false,
    );
    let job = check_direct(&host, &task, desktop::Action::DragSlider(75));
    let done = finish(&mut codex, &tid, &job, 922);
    assert_eq!(done["result"]["method"], "range");
    thread::sleep(Duration::from_millis(3100));
    let mut state = fresh(&host, "cmd");
    assert!(
        state["controls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["label"] == "预览比例" && v["current"] == 75),
        "{state}"
    );
    println!("{kind} 拒绝越界值，滑块使用首次授权，复查从 40 调至 75");
    for (seq, value, expected) in [(1001, "项目 A", "completed"), (1101, "已被替换", "failed")]
    {
        let field = id_for(&state, "备注");
        let value_type = desktop::FormText::parse(value).unwrap();
        let task = codex.call(
            &tid,
            seq,
            "FillText",
            json!({"control_id":field,"text":value}),
            false,
        );
        let job = check_direct(&host, &task, desktop::Action::FillText(value_type));
        let done = terminal(&mut codex, &tid, &job, seq + 1, expected);
        assert!(!done.to_string().contains(value));
        if expected == "completed" {
            assert_eq!(done["result"]["method"], "text");
            assert_eq!(done["result"]["state_change_verified"], true, "{done}");
        } else {
            assert!(done.to_string().contains("已有内容"), "{done}");
        }
        thread::sleep(Duration::from_millis(3100));
        state = fresh(&host, "cmd");
    }
    println!(
        "{kind} 通过窗口编号读取，DragSlider 已调到 75%，FillText 在空备注填入中文，拒绝覆盖，未授权移动指针和启动应用均被拒绝"
    );
    for (seq, word, outcome) in [(1200, "样例A", "completed"), (1500, "另一项", "failed")] {
        let search = id_for(&state, "搜索示例");
        let task = if outcome == "failed" {
            assert_eq!(word, "另一项");
            client("ps", "search", Some(&search))
        } else {
            codex.call(
                &tid,
                seq,
                "FillSearch",
                json!({"control_id":search,"text":word}),
                false,
            )
        };
        let job = check_direct(
            &host,
            &task,
            desktop::Action::FillSearch(desktop::SearchText::parse(word).unwrap()),
        );
        let done = terminal(&mut codex, &tid, &job, seq + 1, outcome);
        assert!(!done.to_string().contains(word));
        if outcome == "completed" {
            assert_eq!(done["result"]["method"], "search");
            assert_eq!(done["result"]["state_change_verified"], true, "{done}");
        } else {
            assert!(done.to_string().contains("已有内容"), "{done}");
        }
        thread::sleep(Duration::from_millis(3100));
        state = fresh(&host, "cmd");
    }
    println!("{kind} 仅填入空白搜索框，拒绝覆盖原值，复读未包含搜索词");
    let slider = id_for(&state, "预览比例");
    let task = client("cmd", "slider", Some(&slider));
    let job = check_direct(&host, &task, desktop::Action::AdjustSlider(55));
    let changed = client("ps", "result", Some(&job));
    assert_eq!(changed["result"]["method"], "range");
    thread::sleep(Duration::from_millis(3100));
    let state = fresh(&host, "cmd");
    assert!(
        state["controls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["label"] == "预览比例" && v["current"] == 55)
    );
    assert!(
        host.journal()
            .entries()
            .iter()
            .all(|e| !e.task.contains("样例A") && !e.task.contains("另一项"))
    );
    println!("{kind} CMD 调用 --ui slider 再调到 55，PowerShell 调用 --ui search 尝试覆盖被拒绝");
    let doc = state["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "document" && c["control_id"].is_string());
    if let Some(row) = doc {
        let task = client("cmd", "scroll", row["control_id"].as_str());
        let job = check_direct(
            &host,
            &task,
            desktop::Action::Scroll(desktop::Direction::Down),
        );
        let done = client("cmd", "result", Some(&job));
        assert_eq!(done["result"]["method"], "scroll", "{done}");
        println!(
            "{kind} 滚动后首次状态核对 {}",
            done["result"]["state_change_verified"]
        );
        let mut observed = None;
        for index in 1..=3 {
            thread::sleep(Duration::from_millis(3100));
            let page = fresh(&host, "cmd");
            let rows = page["controls"].as_array().unwrap();
            let amount = rows
                .iter()
                .find(|c| c["type"] == "document")
                .and_then(|v| v["vertical_percent"].as_f64());
            println!("{kind} 第 {index} 次只读复查滚动位置 {amount:?}");
            if amount.is_some_and(|n| n > 0.)
                && rows
                    .iter()
                    .any(|v| v["label"] == "回到顶部" && v["control_id"].is_string())
            {
                observed = Some(page);
                break;
            }
        }
        let state = observed.expect("单次翻页后复查没有发现滚动或链接，未重发动作");
        println!("{kind} CMD 调用 --ui scroll，复读已确认滚动位置变化");
        let link = id_for(&state, "回到顶部");
        let task = codex.call(&tid, 1001, "Click", json!({"control_id":link}), false);
        let job = check_direct(&host, &task, desktop::Action::Click);
        let done = finish(&mut codex, &tid, &job, 1002);
        assert_eq!(done["result"]["method"], "invoke");
        thread::sleep(Duration::from_millis(3100));
        assert!(!done["result"]["needs_reselect"].as_bool().unwrap());
        browser
            .target
            .as_ref()
            .unwrap()
            .validate()
            .expect("测试页标题在配对后发生了改变，不能继续识别");
        let page = fresh(&host, "cmd");
        assert!(
            page["controls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["type"] == "document" && v["vertical_percent"] == 0.0),
            "{page}"
        );
        println!("{kind} 通过 Codex 调用页内链接，已核对滚动位置回到顶部");
    } else {
        panic!("{kind} 当前页面没有暴露可操作的文档滚动接口");
    }
    // 对同一独立浏览器和本机试用页发出真实的 MCP 调用。只验证图像，不写入图片。
    thread::sleep(Duration::from_millis(3100));
    let task = codex.call(&tid, 1200, "Screenshot", json!({}), false);
    let job = check_direct(&host, &task, desktop::Action::Screenshot);
    let pic = finish(&mut codex, &tid, &job, 1201);
    let meta = &pic["result"];
    assert!(meta["width"].as_u64().unwrap() > 0 && meta["height"].as_u64().unwrap() > 0);
    println!(
        "{kind} 同一配对下，Codex 收到 {} × {} 的单窗口 PNG，已解码验证。",
        meta["width"], meta["height"]
    );
    for (index, action, op, state) in [
        (
            1300,
            "minimize",
            desktop::WindowAction::Minimize,
            "minimized",
        ),
        (1500, "restore", desktop::WindowAction::Restore, "normal"),
    ] {
        thread::sleep(Duration::from_millis(3100));
        let task = codex.call(&tid, index, "Window", json!({"action":action}), false);
        let id = check_direct(&host, &task, desktop::Action::Window(op));
        let done = finish(&mut codex, &tid, &id, index + 1);
        assert_eq!(done["result"]["state"], state, "{done}");
        println!("{kind} 同一配对下，Codex 直接执行 {action}，已核对状态 {state}");
    }
    host.close_window();
    let caps = client("cmd", "status", None);
    assert_eq!(caps["window_approval"], false);
    assert_eq!(caps["window_actions"], json!([]));
    assert_eq!(caps["window_direct"], json!([]));
    codex.call(&tid, 1800, "Snapshot", json!({}), true);
    codex.call(&tid, 1801, "Screenshot", json!({}), true);
    codex.call(&tid, 1802, "Window", json!({"action":"minimize"}), true);
    codex.call(&tid, 1803, "CommandResult", json!({"task_id":job}), true);
    println!("{kind} 撤销后主控端权限清空，查看和截图直接拒绝，无确认请求");
    host.stop();

    // 同一个隔离页重新配对。本次只开启识别和文档翻页。
    let rights = jobs::WindowRights {
        inspect: true,
        document_scroll: true,
        ..Default::default()
    };
    let (limited, _guest2, reader) = session::tests::approved_with_rights(
        tools::HostTools {
            window: Some(browser.target.as_ref().unwrap().clone().into()),
            hostname: false,
            docs: None,
            ssh: false,
        },
        rights,
    );
    *broker.lock().unwrap() = Some(reader);
    let caps = client("cmd", "status", None);
    assert_eq!(caps["window_permissions"], json!(rights));
    assert_eq!(
        caps["window_direct"],
        json!([
            "Snapshot",
            "Window.info",
            "Scroll.document",
            "SharedWindows"
        ])
    );
    assert_eq!(caps["window_actions"], json!(["Scroll"]));
    assert_eq!(caps["window_requests"], json!([]));
    let page = fresh(&limited, "cmd");
    let rows = page["controls"].as_array().unwrap();
    assert!(rows.iter().any(|r| r["type"] == "button"));
    assert!(
        rows.iter()
            .filter(|r| r["type"] != "document")
            .all(|r| r.get("control_id").is_none())
    );
    let id = rows.iter().find(|r| r["type"] == "document").unwrap()["control_id"]
        .as_str()
        .unwrap();
    for (n, tool, arg) in [
        (1897, "MovePointer", json!({"control_id":id})),
        (1898, "DragSlider", json!({"control_id":id,"percent":25})),
        (1899, "FillText", json!({"control_id":id,"text":"测试"})),
        (1901, "Click", json!({"control_id":id})),
        (1902, "Locate", json!({"control_id":id})),
        (1903, "Screenshot", json!({})),
        (1904, "Window", json!({"action":"minimize"})),
    ] {
        codex.call(&tid, n, tool, arg, true);
    }
    limited.set_paused(true).unwrap();
    let paused = client("cmd", "status", None);
    assert_eq!(paused["paused"], true);
    assert_eq!(paused["window_direct"], json!([]));
    limited.set_paused(false).unwrap();
    assert_eq!(
        client("ps", "status", None)["window_permissions"],
        json!(rights)
    );
    codex.call(
        &tid,
        1910,
        "Scroll",
        json!({"control_id":id,"direction":"down"}),
        true,
    );
    thread::sleep(Duration::from_millis(3100));
    let page = fresh(&limited, "cmd");
    let rows = page["controls"].as_array().unwrap();
    let renewed = rows.iter().find(|r| r["type"] == "document").unwrap()["control_id"]
        .as_str()
        .unwrap();
    assert_ne!(renewed, id);
    let turn = codex.call(
        &tid,
        1920,
        "Scroll",
        json!({"control_id":renewed,"direction":"down"}),
        false,
    );
    let task = check_direct(
        &limited,
        &turn,
        desktop::Action::Scroll(desktop::Direction::Down),
    );
    let done = finish(&mut codex, &tid, &task, 1921);
    assert_eq!(done["result"]["method"], "scroll");
    println!("{kind} 仅开识别与文档翻页，其他权限直接拒绝。继续后旧编号失效，新编号直接翻页");
    limited.stop();
    // 最后一轮只选窗口管理。测试仅改变刚创建的独立样例窗口的位置，之后即关闭它。
    let (layout, _guest3, manager) = session::tests::approved_with_rights(
        tools::HostTools {
            window: Some(browser.target.as_ref().unwrap().clone().into()),
            hostname: false,
            ssh: false,
            docs: None,
        },
        jobs::WindowRights {
            manage_window: true,
            ..Default::default()
        },
    );
    *broker.lock().unwrap() = Some(manager);
    let items = client("cmd", "windows", None);
    assert_eq!(items["windows"][0]["inspect"], false);
    let next_id = items["windows"][0]["window_id"].as_str().unwrap();
    assert_ne!(next_id, target_id);
    codex.call(
        &tid,
        2100,
        "Window",
        json!({"window_id":target_id,"action":"right"}),
        true,
    );
    codex.call(&tid, 2101, "Snapshot", json!({"window_id":next_id}), true);
    for (i, name, operation) in [
        (2110, "left", desktop::WindowAction::Left),
        (2200, "right", desktop::WindowAction::Right),
    ] {
        if i > 2110 {
            thread::sleep(Duration::from_millis(3100));
        }
        let task = codex.call(
            &tid,
            i,
            "Window",
            json!({"window_id":next_id,"action":name}),
            false,
        );
        let job = check_direct(&layout, &task, desktop::Action::Window(operation));
        let info = finish(&mut codex, &tid, &job, i + 1);
        assert_eq!(info["result"]["side"], name);
        assert_eq!(info["result"]["position_verified"], true);
    }
    println!("{kind} 仅开调整窗口，旧配对编号与识别均被拒绝，新编号左右分屏位置均核对成功。");
    layout.stop();
    drop(codex);
    drop(browser);
    println!("浏览器隔离联调完成 {kind}");
}
