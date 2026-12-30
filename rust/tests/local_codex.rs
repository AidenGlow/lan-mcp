//! 隔离的本机联调，独立构建，不进入发布程序。仅限 127.0.0.1 和临时目录。
#![allow(unused_imports, dead_code)]
#[path = "../src/activity.rs"]
mod activity;
#[path = "../src/cli.rs"]
mod cli;
#[path = "../src/common.rs"]
mod common;
#[path = "../src/config.rs"]
mod config;
#[path = "../src/desktop.rs"]
mod desktop;
#[path = "../src/discovery.rs"]
mod discovery;
#[path = "../src/ipc.rs"]
mod ipc;
#[path = "../src/jobs.rs"]
mod jobs;
#[path = "../src/mcp.rs"]
mod mcp;
#[path = "../src/powershell.rs"]
mod powershell;
#[path = "../src/session.rs"]
mod session;
#[path = "../src/storage.rs"]
mod storage;
#[path = "../src/system.rs"]
mod system;
#[path = "../src/tools.rs"]
mod tools;
#[path = "../src/wire.rs"]
mod wire;
#[path = "../src/workspace.rs"]
mod workspace;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};
struct Codex {
    child: Child,
    lines: BufReader<ChildStdout>,
}
#[path = "fixtures/browser.rs"]
mod browser;
impl Drop for Codex {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        for _ in 0..30 {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Codex {
    fn start(home: &Path, exe: &Path) -> Self {
        fs::create_dir_all(home).unwrap();
        let cfg = home.join("config.toml");
        fs::write(
            &cfg,
            "[analytics]\nenabled=false\n[feedback]\nenabled=false\n",
        )
        .unwrap();
        config::register(&cfg, exe).unwrap();
        let mut cmd = Command::new("codex.exe");
        for (k, _) in env::vars_os() {
            let name = k.to_string_lossy().to_ascii_uppercase();
            if [
                "OPENAI_",
                "CODEX_",
                "CHATGPT_",
                "MCP_FIXTURE_",
                "MCP_TEST_SSH_",
            ]
            .iter()
            .any(|v| name.starts_with(v))
            {
                cmd.env_remove(k);
            }
        }
        let mut child = cmd
            .args(["app-server", "--listen", "stdio://"])
            .env("CODEX_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(fs::File::create(home.join("app-server.log")).unwrap())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap());
        Self { child, lines }
    }
    fn rpc(&mut self, id: i32, method: &str, params: Value) -> Value {
        let mut req = json!({"jsonrpc":"2.0","method":method,"params":params});
        if id >= 0 {
            req["id"] = json!(id);
        }
        let input = self.child.stdin.as_mut().unwrap();
        writeln!(input, "{req}").unwrap();
        input.flush().unwrap();
        if id < 0 {
            return Value::Null;
        }
        for l in (&mut self.lines).lines() {
            let resp: Value = serde_json::from_str(&l.unwrap()).unwrap();
            if resp.get("id") == Some(&json!(id)) && resp.get("method").is_none() {
                assert!(resp.get("error").is_none(), "{}: {}", method, resp["error"]);
                return resp["result"].clone();
            }
        }
        panic!("本机 Codex 进程提前退出。")
    }
    fn create_thread(&mut self) -> Value {
        self.rpc(1,"initialize",json!({"clientInfo":{"name":"lan-mcp-local-test","version":"2.0.0"},"capabilities":{"experimentalApi":true}}));
        self.rpc(-1, "initialized", json!({}));
        let r = self.rpc(
            2,
            "mcpServerStatus/list",
            json!({"serverName":config::NAME,"detail":"toolsAndAuthOnly"}),
        );
        let tools = &r["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == config::NAME)
            .expect("缺少本地 MCP 服务")["tools"];
        assert_eq!(tools.as_object().unwrap().len(), tools::TOOL_COUNT);
        for item in tools::inventory().as_array().unwrap() {
            assert!(tools.get(item["name"].as_str().unwrap()).is_some());
        }
        let r = self.rpc(
            3,
            "thread/start",
            json!({"model":"gpt-6.3-astra","cwd":env::current_dir().unwrap(),
            "ephemeral":true,"approvalPolicy":"on-request","sandbox":"read-only"}),
        );
        let id = r["thread"]["id"].clone();
        assert!(id.is_string());
        id
    }
    fn call(&mut self, t: &Value, n: i32, tool: &str, args: Value, error: bool) -> Value {
        let res = self.rpc(
            n,
            "mcpServer/tool/call",
            json!({"threadId":t,"server":config::NAME,"tool":tool,"arguments":args}),
        );
        assert_eq!(
            res["isError"].as_bool().unwrap_or(false),
            error,
            "{tool} {:?}",
            res["content"].as_array().map(|a| a.len())
        );
        if error {
            return Value::Null;
        }
        let data: Value =
            serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap();
        if tool == "CommandResult"
            && data["state"] == "completed"
            && data["operation"] == desktop::Action::Screenshot.label()
        {
            let image = &res["content"][1];
            assert_eq!(image["type"], "image");
            assert_eq!(image["mimeType"], "image/png");
            assert!(desktop::valid_picture(
                image["data"].as_str().unwrap(),
                &data["result"]
            ));
            assert!(data["result"]["png_base64"].is_null());
        }
        data
    }
}
fn main() {
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--ui")) {
        let code = cli::run(&env::args_os().skip(2).collect::<Vec<_>>());
        std::process::exit(if code == std::process::ExitCode::SUCCESS {
            0
        } else {
            1
        })
    }
    if env::args().nth(1).as_deref() == Some("--stdio") {
        mcp::stdio().unwrap();
        return;
    }
    if env::var("MCP_LOCAL_INTEGRATION").as_deref() != Ok("1") {
        println!("隔离 Codex 联调未选中");
        return;
    }
    let dir = env::temp_dir().join(format!("codex-{:016x}", common::random_u64().unwrap()));
    assert!(
        dir.starts_with(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .join("build/rust/tmp")
        )
    );
    let package = PathBuf::from(env::var_os("MCP_TEST_EXE").unwrap());
    if let Ok(kind) = env::var("MCP_TEST_BROWSER")
        && !kind.is_empty()
    {
        assert!(matches!(kind.as_str(), "chrome" | "edge"));
        browser::run(&dir, &kind);
        return;
    }
    let (signal, stop) = mpsc::channel::<()>();
    thread::spawn(move || {
        if stop.recv_timeout(Duration::from_secs(95)).is_err() {
            std::process::exit(124)
        }
    });
    {
        let mut codex = Codex::start(&dir.join("unpaired"), &package);
        let tid = codex.create_thread();
        codex.call(&tid, 4, "CommandList", json!({}), true);
        println!(
            "发布版通过 Codex app-server 列出 {} 个工具，未配对时拒绝调用。",
            tools::TOOL_COUNT
        );
    }
    let docs = dir.join("sample");
    fs::create_dir(&docs).unwrap();
    let (host, guest, peer) = session::tests::approved(tools::HostTools {
        window: None,
        ssh: false,
        hostname: true,
        docs: Some(workspace::Workspace::new(docs.clone(), true).unwrap()),
    });
    let broker = session::Broker::default();
    *broker.lock().unwrap() = Some(peer);
    ipc::start(broker.clone()).unwrap();
    let mut codex = Codex::start(&dir.join("paired"), &env::current_exe().unwrap());
    let tid = codex.create_thread();
    assert_eq!(guest.queries(), 0);
    let grant = codex.call(&tid, 4, "CommandList", json!({}), false);
    assert_eq!(guest.queries(), 1);
    assert_eq!(host.journal().latest().unwrap().task, "查看授权");
    assert_eq!(grant["desktop"], false);
    assert_eq!(grant["paused"], false);
    assert_eq!(grant["files"], "read-write");
    assert!(grant["system_ssh"].is_null());
    let name = codex.call(&tid, 5, "CommandRun", json!({"name":"hostname"}), false);
    assert_eq!(name["stdout"], system::computer_name().unwrap());
    codex.call(
        &tid,
        6,
        "FileManage",
        json!({"path":"临时","action":"mkdir"}),
        false,
    );
    let write = codex.call(
        &tid,
        7,
        "FileWrite",
        json!({"path":"临时/验收.md","text":"这是一份本机测试。"}),
        false,
    );
    let read = codex.call(&tid, 8, "FileRead", json!({"path":"临时/验收.md"}), false);
    assert_eq!(read["sha256"], write["sha256"]);
    assert_eq!(
        fs::read_to_string(docs.join("临时/验收.md")).unwrap(),
        "这是一份本机测试。"
    );
    let list = codex.call(&tid, 9, "FileList", json!({"path":"临时"}), false);
    assert_eq!(list["entries"][0]["name"], "验收.md");
    codex.call(
        &tid,
        10,
        "FileWrite",
        json!({"path":"../越界.md","text":"test"}),
        true,
    );
    host.set_paused(true).unwrap();
    let paused = codex.call(&tid, 11, "CommandList", json!({}), false);
    assert_eq!(guest.queries(), 2);
    assert_eq!(paused["paused"], true);
    assert_eq!(paused["files"], "off");
    assert!(paused["system_ssh"].is_null());
    codex.call(&tid, 12, "FileRead", json!({"path":"临时/验收.md"}), true);
    codex.call(
        &tid,
        13,
        "FileWrite",
        json!({"path":"暂停时.md","text":"不应落盘"}),
        true,
    );
    assert!(!docs.join("暂停时.md").exists());
    for journal in [host.journal(), guest.journal()] {
        let records = journal.entries();
        assert!(
            records
                .iter()
                .any(|r| r.outcome == activity::Outcome::Failed)
        );
        assert_eq!(
            records
                .iter()
                .filter(|r| r.outcome == activity::Outcome::Blocked)
                .count(),
            2
        );
        assert!(!format!("{records:?}").contains("验收.md"));
    }
    host.set_paused(false).unwrap();
    let resumed = codex.call(&tid, 14, "CommandList", json!({}), false);
    assert_eq!(guest.queries(), 3);
    assert_eq!(
        host.journal()
            .entries()
            .iter()
            .filter(|r| r.task == "查看授权")
            .count(),
        3
    );
    assert_eq!(resumed, grant);
    let after = codex.call(&tid, 15, "FileRead", json!({"path":"临时/验收.md"}), false);
    assert_eq!(read, after);
    assert_eq!(grant["source_write"], false);
    assert_eq!(grant["powershell_commands"], json!([]));
    codex.call(
        &tid,
        16,
        "FileWrite",
        json!({"path":"main.rs","text":"fn main() {}"}),
        true,
    );
    codex.call(&tid, 17, "PowerShell", json!({"command":"Get-Host"}), true);
    assert!(!docs.join("main.rs").exists());
    host.stop();
    codex.call(&tid, 18, "CommandList", json!({}), true);
    exercise_project(&mut codex, &tid, &docs, &broker);
    if env::var("MCP_TEST_SSH_REVIEW").as_deref() == Ok("1") {
        exercise_ssh_review(&mut codex, &tid, &broker);
    }
    drop(codex);
    println!(
        "隔离 Codex → stdio → 命名管道 → 回环 TLS，MCP 查询回执、电脑名、文档读写、越界拒绝、暂停及恢复、双端记录、断开拒绝均通过。"
    );
    let _ = signal.send(());
}

/// 只检查 MCP 实际返回的权限，测试端只支持固定电脑名和虚拟工作目录。
/// 回环的临时文件不传给 app-server，由本进程通过测试版 Windows 客户端参数隔离。
fn exercise_ssh_review(codex: &mut Codex, tid: &Value, broker: &session::Broker) {
    use session::review::{FirstUse, STEPS, State, Step};
    use std::{net::Ipv4Addr, time::Instant};
    let dir = PathBuf::from(env::var_os("MCP_FIXTURE_DIR").unwrap());
    let temp = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("build/tmp");
    assert_eq!(
        dir.canonicalize().unwrap().parent().unwrap(),
        temp.canonicalize().unwrap()
    );
    assert!(
        dir.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("回环 SSH ")
    );
    let port = env::var("MCP_FIXTURE_PORT").unwrap();
    let account = system::Account::parse(Ipv4Addr::LOCALHOST, "fixture", &port).unwrap();
    let (host, guest, peer) = session::tests::approved(tools::HostTools {
        hostname: false,
        ssh: true,
        docs: None,
        window: None,
    });
    *broker.lock().unwrap() = Some(peer.clone());
    let hidden = |value: &Value| {
        assert_eq!(value["ssh_approved"], true);
        assert!(value["system_ssh"].is_null());
        let text = value.to_string();
        assert!(
            !text.contains("fixture") && !text.contains("127.0.0.1") && !text.contains("SHA256:")
        );
    };
    hidden(&codex.call(tid, 201, "CommandList", json!({}), false));
    let mut review = peer.review(account.clone()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(35);
    // 新用户的临时主机记录必须从空白开始。测试服务器只支持固定的 hostname 和 pwd。
    let fresh = system::fixture_hosts().unwrap();
    assert_eq!(fresh, dir.join(".ssh").join("known_hosts"));
    assert!(!fresh.exists());
    let expected = fs::read_to_string(dir.join("known_hosts"))
        .unwrap()
        .replace("\r\n", "\n");
    let key = system::HostKey::parse(expected.trim().split_once(' ').unwrap().1).unwrap();
    while matches!(review.state(), State::Working(_)) {
        assert!(Instant::now() < deadline, "首次主机记录查询超时");
        review.poll();
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        review.state(),
        State::Confirm(Step::Trust),
        "{}",
        review.error()
    );
    assert_eq!(review.first_use(), &FirstUse::Request);
    hidden(&codex.call(tid, 210, "CommandList", json!({}), false));
    review.confirm(Step::Trust);
    assert_eq!(review.first_use(), &FirstUse::Waiting);
    let mut answered = false;
    for step in STEPS {
        while matches!(review.state(), State::Working(_)) {
            assert!(Instant::now() < deadline, "SSH 核对超时");
            if let Some(requested) = host.pending_host_identity() {
                assert!(!answered && !fresh.exists());
                assert_eq!(requested, account.destination().port());
                assert!(host.answer_host_identity(requested, Some(key.clone())));
                answered = true;
            }
            review.poll();
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(review.state(), State::Confirm(step), "{}", review.error());
        assert!(answered);
        if step == Step::Trust {
            assert_eq!(review.first_use(), &FirstUse::Compare(key.clone()));
            assert!(!fresh.exists());
        } else {
            assert_eq!(review.first_use(), &FirstUse::Registered);
            assert_eq!(fs::read_to_string(&fresh).unwrap(), expected);
        }
        hidden(&codex.call(
            tid,
            202 + step.index() as i32,
            "CommandList",
            json!({}),
            false,
        ));
        review.confirm(step);
    }
    // 第四步同意后，后台复核结果必须由本机窗口处理才可见。
    hidden(&codex.call(tid, 206, "CommandList", json!({}), false));
    while matches!(review.state(), State::Working(_)) {
        assert!(Instant::now() < deadline);
        review.poll();
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(review.state(), State::Shared, "{}", review.error());
    drop(review);
    let released = codex.call(tid, 207, "CommandList", json!({}), false);
    assert_eq!(released["system_ssh"], account.context());
    assert_eq!(released["files"], "off");
    assert_eq!(released["commands"], json!([]));
    peer.forget();
    hidden(&codex.call(tid, 208, "CommandList", json!({}), false));
    assert_eq!(guest.queries(), 9);
    for journal in [host.journal(), guest.journal()] {
        let log = format!("{:?}", journal.entries());
        assert!(!log.contains("fixture") && !log.contains("127.0.0.1") && !log.contains("SHA256:"));
    }
    host.stop();
    codex.call(tid, 209, "CommandList", json!({}), true);
    println!(
        "SSH 分步验证联调通过。空白主机记录经双端确认后首次登记，Codex 实际发出 9 次已配对权限查询。待确认及复核中未披露账号，完成后只返回指定连接资料，撤回后清空，断开后拒绝。"
    );
}

fn exercise_project(codex: &mut Codex, tid: &Value, root: &Path, broker: &session::Broker) {
    use workspace::{Access, Workspace};
    let rights = Access {
        documents: false,
        sources: true,
        powershell: true,
    };
    let (host, guest, peer) = session::tests::approved(tools::HostTools {
        window: None,
        ssh: false,
        hostname: false,
        docs: Some(Workspace::with_access(root.to_owned(), rights).unwrap()),
    });
    *broker.lock().unwrap() = Some(peer);
    let grant = codex.call(tid, 20, "CommandList", json!({}), false);
    assert_eq!(grant["source_write"], true);
    assert_eq!(grant["document_write"], false);
    assert!(grant["system_ssh"].is_null());
    assert_eq!(grant["powershell_commands"], json!(powershell::COMMANDS));
    let file = "临时/解析器.test.ts";
    let before = "\u{feff}// 测试样本\r\nexport const stride = 2;\r\n";
    let after = before.replace("stride = 2", "stride = 3");
    let created = codex.call(
        tid,
        21,
        "FileWrite",
        json!({"path":file,"text":before}),
        false,
    );
    let previous = "临时/原始.ts";
    let info = codex.call(
        tid,
        42,
        "FileManage",
        json!({"action":"info","path":file}),
        false,
    );
    assert_eq!(info["bytes"], before.len());
    assert_eq!(info["writable"], true);
    let hit = codex.call(
        tid,
        22,
        "FileSearch",
        json!({"query":"stride","extension":"ts"}),
        false,
    );
    assert_eq!(hit["matches"][0]["path"], file);
    assert_eq!(hit["matches"][0]["line"], 2);
    let start = hit["matches"][0]["readOffset"].as_u64().unwrap();
    let portion = codex.call(
        tid,
        41,
        "FileRead",
        json!({"path":file,"offset":start,"limit":20}),
        false,
    );
    assert_eq!(portion["text"], "export const stride ");
    let read = codex.call(tid, 23, "FileRead", json!({"path":file}), false);
    assert_eq!(read["bom"], true);
    assert_eq!(read["writable"], true);
    assert_eq!(read["sha256"], created["sha256"]);
    codex.call(
        tid,
        43,
        "FileManage",
        json!({"action":"copy","path":file,"destination":previous}),
        false,
    );
    let mut edit = json!({"path":file,"old_text":"stride = 2","new_text":"stride = 3",
        "sha256":read["sha256"],"preview":true});
    let preview = codex.call(tid, 24, "FileEdit", edit.clone(), false);
    assert_eq!(preview["written"], false);
    assert_eq!(
        preview["context"]["before"]["text"],
        "export const stride = 2;"
    );
    assert_eq!(
        preview["context"]["after"]["text"],
        "export const stride = 3;"
    );
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), before);
    edit["preview"] = json!(false);
    let updated = codex.call(tid, 25, "FileEdit", edit.clone(), false);
    assert_eq!(updated["sha256"], preview["sha256"]);
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), after);
    codex.call(tid, 26, "FileEdit", edit.clone(), true);
    let hash = json!({"command":"Get-FileHash","path":file});
    let diff = codex.call(
        tid,
        44,
        "PowerShell",
        json!({"command":"Compare-Object","path":previous,"other_path":file}),
        false,
    );
    assert_eq!(diff["result"]["identical_bytes"], false);
    assert_eq!(diff["result"]["differences"].as_array().unwrap().len(), 2);
    codex.call(
        tid,
        45,
        "PowerShell",
        json!({"command":"Compare-Object","path":file,"other_path":"../private.ts"}),
        true,
    );
    let same = codex.call(
        tid,
        46,
        "PowerShell",
        json!({"command":"Compare-Object","path":file,"other_path":file}),
        false,
    );
    assert_eq!(same["result"]["identical_bytes"], true);
    assert_eq!(same["result"]["differences"], json!([]));
    let ps = codex.call(tid, 27, "PowerShell", hash.clone(), false);
    assert_eq!(ps["exit_code"], 0);
    assert_eq!(ps["result"]["sha256"], updated["sha256"]);
    let ps = codex.call(
        tid,
        28,
        "PowerShell",
        json!({"command":"Select-String","path":file,"pattern":"stride = 3"}),
        false,
    );
    assert_eq!(ps["result"]["matches"][0]["line"], 2);
    codex.call(
        tid,
        29,
        "PowerShell",
        json!({"command":"Get-FileHash","path":"../outside.rs"}),
        true,
    );
    codex.call(
        tid,
        30,
        "PowerShell",
        json!({"command":"Get-Date","script":"2+2"}),
        true,
    );
    codex.call(
        tid,
        31,
        "FileWrite",
        json!({"path":"note.md","text":"no"}),
        true,
    );
    codex.call(
        tid,
        32,
        "FileWrite",
        json!({"path":"run.ps1","text":"1"}),
        true,
    );
    assert!(!root.join("note.md").exists() && !root.join("run.ps1").exists());
    host.set_paused(true).unwrap();
    let paused = codex.call(tid, 33, "CommandList", json!({}), false);
    assert_eq!(paused["source_write"], false);
    assert_eq!(paused["powershell_commands"], json!([]));
    assert_eq!(paused["writable_extensions"], json!([]));
    edit["old_text"] = json!("stride = 3");
    edit["new_text"] = json!("stride = 4");
    edit["sha256"] = updated["sha256"].clone();
    codex.call(tid, 34, "FileEdit", edit.clone(), true);
    codex.call(tid, 35, "FileSearch", json!({"query":"stride"}), true);
    codex.call(tid, 36, "PowerShell", hash.clone(), true);
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), after);
    host.set_paused(false).unwrap();
    assert_eq!(codex.call(tid, 37, "CommandList", json!({}), false), grant);
    let ps = codex.call(tid, 38, "PowerShell", hash.clone(), false);
    assert_eq!(ps["result"]["sha256"], updated["sha256"]);
    for journal in [host.journal(), guest.journal()] {
        let entries = journal.entries();
        assert_eq!(
            entries
                .iter()
                .filter(|e| e.outcome == activity::Outcome::Blocked)
                .count(),
            3
        );
        for task in [
            "搜索项目",
            "预览替换",
            "编辑源码",
            "校验文件摘要",
            "比较文件",
        ] {
            assert!(
                entries
                    .iter()
                    .any(|e| e.task == task && e.outcome == activity::Outcome::Success)
            );
        }
        let printed = format!("{entries:?}");
        assert!(!printed.contains(file) && !printed.contains("stride"));
    }
    let status = codex.call(tid, 50, "ConnectionStatus", json!({}), false);
    assert_eq!(status["connected"], true);
    assert!(status["rtt_ms"].as_f64().unwrap() > 0.0);
    let job = codex.call(
        tid,
        51,
        "CommandStart",
        json!({"tool":"ProjectStats","input":{"path":"临时"}}),
        false,
    );
    let jobs = codex.call(tid, 52, "CommandJobs", json!({}), false);
    assert_eq!(jobs["jobs"][0]["task_id"], job["task_id"]);
    let mut result = Value::Null;
    for n in 0..50 {
        result = codex.call(
            tid,
            100 + n,
            "CommandResult",
            json!({"task_id":job["task_id"],"limit":1}),
            false,
        );
        if result["finished"] == true {
            break;
        }
        thread::sleep(Duration::from_millis(100))
    }
    assert_eq!(result["state"], "completed");
    assert_eq!(result["nextOffset"], 1);
    assert!(result["result"]["files"].as_u64().unwrap() >= 2);
    let hist = codex.call(tid, 53, "FileHistory", json!({"path":file}), false);
    assert_eq!(hist["entries"][1]["sha256"], created["sha256"]);
    let v = &hist["entries"][1]["version"];
    let delta = codex.call(tid, 54, "FileDiff", json!({"path":file,"version":v}), false);
    assert_eq!(delta["removed"], 1);
    assert_eq!(delta["added"], 1);
    let mut restore = json!({"path":file,"version":v,"sha256":hist["current_sha256"]});
    let view = codex.call(tid, 55, "FileRestore", restore.clone(), false);
    assert_eq!(view["preview"], true);
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), after);
    restore["preview"] = json!(false);
    let r = codex.call(tid, 56, "FileRestore", restore.clone(), false);
    assert_eq!(r["sha256"], created["sha256"]);
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), before);
    codex.call(tid, 57, "FileRestore", restore, true);
    codex.call(
        tid,
        58,
        "FileRestore",
        json!({"path":file,"version":updated["version"],"sha256":r["sha256"],"preview":false}),
        false,
    );
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), after);
    for (id, name, args) in [
        (59, "Screenshot", json!({})),
        (60, "Snapshot", json!({})),
        (61, "Window", json!({"action":"restore"})),
    ] {
        codex.call(tid, id, name, args, true);
    }
    println!(
        "连接质量、项目统计、日志翻页、版本对比、恢复与反向恢复、过期摘要及未授权窗口拦截均通过。"
    );
    host.stop();
    codex.call(tid, 39, "PowerShell", hash, true);
    codex.call(tid, 40, "FileEdit", edit, true);
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), after);
    println!(
        "无 SSH 项目联调通过。源码创建、搜索、预览、精确替换、冲突拒绝、PowerShell 摘要复核和行匹配、权限隔离、暂停恢复与断开检查均通过。"
    );
}
