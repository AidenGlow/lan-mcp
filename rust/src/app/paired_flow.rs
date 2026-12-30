//! 两个独立测试进程、各一个未显示的实际窗口。只连接 127.0.0.1 的随机端口。
//! 一次性配对码仅通过父子进程管道传递。两端独立生成并比较本次连接指纹。
use super::*;
use crate::{
    session::tests::{local_guest, local_host},
    tools::Call,
};
use serde_json::json;
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

const WAIT: Duration = Duration::from_secs(12);
const NAME: &str = "测试说明.md";
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

fn next(app: &mut App, page: Page) {
    let event = app
        .session
        .as_ref()
        .unwrap()
        .events
        .recv_timeout(WAIT)
        .unwrap();
    assert!(!matches!(event, Event::End(_)));
    app.event(event);
    assert_eq!(app.page, page);
}

#[test]
#[ignore = "只验证独立进程的模拟用户操作，单次连接仅限于本机临时端口"]
fn two_window_processes() {
    let dir = env::temp_dir().join(format!(
        "local-pair-{:016x}",
        crate::common::random_u64().unwrap()
    ));
    fs::create_dir(&dir).unwrap();
    let mut app = App::new().unwrap();
    app.local = Ipv4Addr::LOCALHOST.to_string();
    app.ips = vec![Ipv4Addr::LOCALHOST];
    app.hostname = false;
    app.announce = false;
    app.draw();
    app.select_folder(dir.clone());
    app.w.click_for_test(WRITE);
    app.action(WRITE).unwrap();
    app.action(APPLY_PROJECT).unwrap();
    assert!(app.access.documents && !app.access.sources && !app.access.powershell);
    let ws = Workspace::with_access(dir.clone(), app.access).unwrap();
    let (_sample, window) = crate::desktop::tests::for_pairing();
    app.window = Some(window.clone().into());
    let tools = HostTools {
        hostname: false,
        window: Some(window.into()),
        ssh: false,
        docs: Some(ws.clone()),
    };
    app.grant = Some(tools.grant());
    app.version_space = Some(ws.clone());
    let (host, port) = local_host(tools);
    app.begin_session(host);
    next(&mut app, Page::Waiting);
    assert!(wire::valid_pin(&app.code));
    let mut child = Process(
        Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "app::tests::paired_flow::controlled_fixture",
                "--ignored",
                "--nocapture",
            ])
            .env("MCP_ONLY_LOCAL_UI_TEST", "1")
            .env_remove("MCP_TEST_SCREENS")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap(),
    );
    let (tx, rx) = mpsc::channel::<String>();
    let results = child.0.stderr.take().unwrap();
    let messages = thread::spawn(move || {
        for msg in BufReader::new(results).lines().map_while(Result::ok) {
            if let Some(value) = msg.strip_prefix("PAIR_TEST ") {
                if tx.send(value.to_string()).is_err() {
                    break;
                }
            } else {
                eprintln!("{msg}");
            }
        }
    });
    let reply = || rx.recv_timeout(WAIT).expect("测试主控端没有按时回复");
    let mut stream = child.0.stdin.take().unwrap();
    let mut send = |msg: &str| {
        writeln!(stream, "{msg}").unwrap();
        stream.flush().unwrap();
    };
    send(&format!("{port} {}", app.code));
    next(&mut app, Page::Incoming);
    assert!(app.code.is_empty() && !app.mark.is_empty());
    assert!(app.mark == reply(), "指纹未匹配，测试不继续");
    assert!(ws.local_rows().is_empty() && !dir.join(NAME).exists());
    app.w.check_focus(DENY);
    for key in WINDOW_OPTIONS {
        assert!(!app.w.checked(key));
    }
    app.w.click_for_test(INSPECT);
    app.action(INSPECT).unwrap();
    assert!(app.w.checked(INSPECT));
    for key in [PERMIT_SCREENSHOT, PERMIT_MANAGE, PERMIT_CONTROLS] {
        assert!(!app.w.checked(key));
        app.w.click_for_test(key);
        app.action(key).unwrap();
        assert!(app.w.checked(key));
    }
    assert!(!app.w.checked(PERMIT_TURN) && !app.w.checked(PERMIT_LOCATE));
    app.w.click_for_test(ALLOW);
    app.action(ALLOW).unwrap();
    next(&mut app, Page::Sharing);
    assert_eq!(
        app.w.get(PERMISSION_SUMMARY),
        "已开启　查看与识别、窗口截图、调整窗口、操作控件"
    );
    for state in ["clicked", "captured", "minimized", "written"] {
        assert_eq!(reply(), state);
        app.tick();
        assert!(app.panel.is_none());
        assert_eq!(app.page, Page::Sharing);
    }
    assert_eq!(
        fs::read_to_string(dir.join(NAME)).unwrap(),
        "更新后的内容\n"
    );
    assert_eq!(ws.local_rows().len(), 2);
    app.action(VERSIONS).unwrap();
    app.action(261).unwrap();
    assert!(app.w.enabled_for_test(269));
    app.action(ui::BACK).unwrap();
    app.action(PAUSE).unwrap();
    assert!(app.paused);
    send("paused");
    assert_eq!(reply(), "blocked");
    app.action(PAUSE).unwrap();
    send("resumed");
    assert_eq!(reply(), "verified");
    app.action(END_WINDOW).unwrap();
    assert!(!app.w.has(PERMISSION_SUMMARY));
    send("revoked");
    assert_eq!(reply(), "window_off_project_on");
    app.action(STOP).unwrap();
    assert!(app.session.is_none() && app.access == Access::default());
    send("closed");
    assert_eq!(reply(), "disconnected");
    let until = Instant::now() + WAIT;
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20))
    }
    messages.join().unwrap();
    fs::remove_file(dir.join(NAME)).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
#[ignore = "只由双进程测试经匿名管道启动，不使用真实地址或账号"]
fn controlled_fixture() {
    if env::var("MCP_ONLY_LOCAL_UI_TEST").as_deref() != Ok("1") {
        return;
    }
    let read = || {
        let mut line = String::new();
        assert!(io::stdin().read_line(&mut line).unwrap() > 0);
        line.trim().to_string()
    };
    let first = read();
    let (port, pin) = first.split_once(' ').unwrap();
    assert!(wire::valid_pin(pin));
    let mut app = App::new().unwrap();
    app.page = Page::Connecting;
    app.address = Ipv4Addr::LOCALHOST.to_string();
    app.begin_session(local_guest(port.parse().unwrap(), pin.to_owned()));
    next(&mut app, Page::Checking);
    assert!(app.peer.is_none());
    eprintln!("PAIR_TEST {}", app.mark);
    next(&mut app, Page::Connected);
    assert!(app.broker.lock().unwrap().is_some());
    let peer = app.peer.clone().unwrap();
    let invoke =
        |name: &str, args| peer.call(Call::parse(json!({"name":name,"arguments":args})).unwrap());
    let grant = invoke("CommandList", json!({})).unwrap();
    assert_eq!(
        grant["window_direct"],
        json!([
            "Snapshot",
            "Window.info",
            "Screenshot",
            "Window.minimize",
            "Window.maximize",
            "Window.restore",
            "Window.activate",
            "Window.left",
            "Window.right",
            "Click",
            "AdjustSlider",
            "DragSlider",
            "SharedWindows"
        ])
    );
    assert_eq!(grant["window_requests"], json!([]));
    assert_eq!(
        grant["window_actions"],
        json!(["Click", "AdjustSlider", "DragSlider"])
    );
    assert_eq!(
        app.w.get(PERMISSION_SUMMARY),
        "已开启　查看与识别、窗口截图、调整窗口、操作控件"
    );
    let finish = |task: &serde_json::Value| {
        assert_eq!(task["state"], "running");
        let deadline = Instant::now() + WAIT;
        loop {
            let mut row = invoke("CommandResult", json!({"task_id":task["task_id"]})).unwrap();
            if row["finished"] == true {
                assert_eq!(row["state"], "completed", "{}", row["error"]);
                break row["result"].take();
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(50));
        }
    };
    let job = invoke("Snapshot", json!({})).unwrap();
    let snap = finish(&job);
    let option = snap["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["label"] == "Enable preview")
        .unwrap();
    assert_eq!(option["actions"], json!(["click"]));
    let id = option["control_id"].as_str().unwrap();
    assert!(invoke("Locate", json!({"control_id":id})).is_err());
    let result = finish(&invoke("Click", json!({"control_id":id})).unwrap());
    assert_eq!(result["state_change_verified"], true);
    assert!(invoke("Click", json!({"control_id":id})).is_err());
    eprintln!("PAIR_TEST clicked");
    thread::sleep(Duration::from_millis(3100));
    let screenshot = invoke("Screenshot", json!({})).unwrap();
    let pic = finish(&screenshot);
    assert!(crate::desktop::valid_picture(
        pic["png_base64"].as_str().unwrap(),
        &pic
    ));
    eprintln!("PAIR_TEST captured");
    thread::sleep(Duration::from_millis(3100));
    let current = finish(&invoke("Window", json!({"action":"minimize"})).unwrap());
    assert_eq!(current["state"], "minimized");
    eprintln!("PAIR_TEST minimized");
    assert_eq!(grant["document_write"], true);
    assert_eq!(grant["source_write"], false);
    assert!(grant["system_ssh"].is_null());
    let first = invoke("FileWrite", json!({"path":NAME,"text":"原内容\n"})).unwrap();
    let latest = invoke(
        "FileEdit",
        json!({"path":NAME,"sha256":first["sha256"],"old_text":"原内容","new_text":"更新后的内容"}),
    )
    .unwrap();
    let versions = invoke("FileHistory", json!({"path":NAME})).unwrap();
    assert_eq!(versions["entries"].as_array().unwrap().len(), 2);
    assert_eq!(versions["current_sha256"], latest["sha256"]);
    app.tick();
    assert_eq!(app.w.get(RECEIPT), "已收到查询");
    eprintln!("PAIR_TEST written");
    assert_eq!(read(), "paused");
    let paused = invoke("CommandList", json!({})).unwrap();
    assert_eq!(paused["paused"], true);
    assert_eq!(paused["window_direct"], json!([]));
    assert!(invoke("Snapshot", json!({})).is_err());
    assert!(invoke("FileRead", json!({"path":NAME})).is_err());
    app.tick();
    assert!(app.paused && !app.w.has(PAUSE));
    eprintln!("PAIR_TEST blocked");
    assert_eq!(read(), "resumed");
    let resumed = invoke("CommandList", json!({})).unwrap();
    assert_eq!(resumed["paused"], false);
    assert_eq!(resumed["window_permissions"], grant["window_permissions"]);
    assert!(invoke("CommandResult", json!({"task_id":job["task_id"]})).is_err());
    assert!(invoke("CommandResult", json!({"task_id":screenshot["task_id"]})).is_err());
    assert_eq!(
        invoke("FileRead", json!({"path":NAME})).unwrap()["sha256"],
        latest["sha256"]
    );
    app.tick();
    assert!(!app.paused);
    eprintln!("PAIR_TEST verified");
    assert_eq!(read(), "revoked");
    let closed = invoke("CommandList", json!({})).unwrap();
    assert_eq!(closed["window_approval"], false);
    assert_eq!(closed["window_direct"], json!([]));
    assert_eq!(closed["document_write"], true);
    assert!(invoke("Snapshot", json!({})).is_err());
    assert!(invoke("Screenshot", json!({})).is_err());
    assert!(invoke("Window", json!({"action":"restore"})).is_err());
    assert!(invoke("Click", json!({"control_id":id})).is_err());
    assert_eq!(
        invoke("FileRead", json!({"path":NAME})).unwrap()["sha256"],
        latest["sha256"]
    );
    app.tick();
    assert!(!app.w.has(PERMISSION_SUMMARY));
    eprintln!("PAIR_TEST window_off_project_on");
    assert_eq!(read(), "closed");
    assert!(invoke("CommandList", json!({})).is_err());
    app.clear_session();
    assert!(app.broker.lock().unwrap().is_none());
    eprintln!("PAIR_TEST disconnected");
}
