//! 同一路径的主控端 EXE 也可从本机终端调用。只使用已配对窗口的同一套工具。
//! 所有参数按位置解析，绝不作为命令、脚本、路径或地址执行。
use crate::{
    desktop::{Action, Builtin, Direction, WindowAction},
    ipc, jobs,
    tools::Call,
};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    io::Write,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

const USAGE: &str = "--ui status | windows | snapshot [window_id] [--wait] | info [window_id] [--wait] | window <window_id> activate|left|right|restore|minimize|maximize [--wait] | open calculator|notepad | pointer <control_id> [--wait] | drag-slider <control_id> <percent> [--wait] | fill <control_id> <text> [--wait] | click <control_id> [--wait] | scroll <control_id> up|down [--wait] | locate <control_id> [--wait] | slider <control_id> <value> [--wait] | search <control_id> <term> [--wait] | result <task_id> [--wait]";
fn query(id: &str) -> Call {
    Call::CommandResult(jobs::Query {
        task_id: id.to_owned(),
        offset: None,
        limit: None,
        include_result: Some(true),
    })
}
fn parse(args: &[&str]) -> Result<(Call, bool), String> {
    let (args, wait) = match args {
        [head @ .., "--wait"] => (head, true),
        _ => (args, false),
    };
    let cmd = match args {
        ["status"] if !wait => Call::CommandList {},
        ["windows"] if !wait => Call::SharedWindows {},
        ["open", name] if !wait => Call::OpenApp {
            app: match *name {
                "calculator" => Builtin::Calculator,
                "notepad" => Builtin::Notepad,
                _ => return Err(USAGE.into()),
            },
        },
        [op @ ("snapshot" | "info"), tail @ ..]
            if tail.is_empty() || tail.len() == 1 && jobs::valid_id(tail[0]) =>
        {
            let window_id = tail.first().map(|v| (*v).to_owned());
            if *op == "snapshot" {
                Call::Snapshot { window_id }
            } else {
                Call::Window {
                    window_id,
                    action: WindowAction::Info,
                }
            }
        }
        ["window", id, act] if jobs::valid_id(id) => Call::Window {
            window_id: Some((*id).into()),
            action: match *act {
                "activate" => WindowAction::Activate,
                "left" => WindowAction::Left,
                "right" => WindowAction::Right,
                "restore" => WindowAction::Restore,
                "maximize" => WindowAction::Maximize,
                "minimize" => WindowAction::Minimize,
                _ => return Err(USAGE.into()),
            },
        },
        ["pointer", id] if jobs::valid_id(id) => Call::MovePointer {
            control_id: (*id).into(),
        },
        ["drag-slider", id, p] if jobs::valid_id(id) => Call::DragSlider {
            control_id: (*id).into(),
            percent: p.parse::<u8>().ok().filter(|v| *v <= 100).ok_or(USAGE)?,
        },
        ["fill", id, value] if jobs::valid_id(id) => {
            crate::desktop::FormText::parse(value)?;
            Call::FillText {
                control_id: (*id).into(),
                text: (*value).to_string(),
            }
        }
        ["locate", id] if jobs::valid_id(id) => Call::Locate {
            control_id: (*id).into(),
        },
        ["slider", id, val] if jobs::valid_id(id) => {
            let value = val
                .parse::<i32>()
                .ok()
                .filter(|v| (-1_000_000..=1_000_000).contains(v))
                .ok_or(USAGE)?;
            Call::AdjustSlider {
                control_id: (*id).into(),
                value,
            }
        }
        ["search", id, term] if jobs::valid_id(id) => {
            crate::desktop::SearchText::parse(term)?;
            Call::FillSearch {
                control_id: (*id).into(),
                text: (*term).into(),
            }
        }
        ["click", id] if jobs::valid_id(id) => Call::Click {
            control_id: (*id).into(),
        },
        ["scroll", id, dir] if jobs::valid_id(id) => Call::Scroll {
            control_id: (*id).into(),
            direction: match *dir {
                "up" => Direction::Up,
                "down" => Direction::Down,
                _ => return Err(USAGE.into()),
            },
        },
        ["result", id] if jobs::valid_id(id) => query(id),
        _ => return Err(USAGE.into()),
    };
    Ok((cmd, wait))
}
fn terminal_result(result: &Value) -> Result<(), String> {
    let kind = result["operation"].as_str().ok_or("无效的窗口任务。")?;
    if ![
        Action::Snapshot.label(),
        Action::MovePointer.label(),
        Action::DragSlider(50).label(),
        Action::TEXT_LABEL,
        Action::Window(WindowAction::Activate).label(),
        Action::Window(WindowAction::Left).label(),
        Action::Window(WindowAction::Right).label(),
        Action::Window(WindowAction::Restore).label(),
        Action::Window(WindowAction::Minimize).label(),
        Action::Window(WindowAction::Maximize).label(),
        Action::Locate.label(),
        Action::AdjustSlider(0).label(),
        Action::SEARCH_LABEL,
        Action::Click.label(),
        Action::Scroll(Direction::Down).label(),
        Action::Scroll(Direction::Up).label(),
        Action::Window(WindowAction::Info).label(),
    ]
    .contains(&kind)
        || result.pointer("/result/png_base64").is_some()
    {
        return Err("此入口仅可查看已支持的窗口任务结果。".into());
    }
    Ok(())
}
fn execute(
    args: &[&str],
    handler: &impl Fn(Call) -> Result<Value, String>,
) -> Result<Value, String> {
    if matches!(args, [] | ["help"] | ["--help"]) {
        return Ok(
            json!({"usage":USAGE,"scope":"仅使用已配对窗口。status 的 window_direct 列出本次可直接使用的操作，未开启的操作直接拒绝。","wait":"--wait 等待同一任务完成，不会重发操作。"}),
        );
    }
    let (cmd, wait) = parse(args)?;
    let status = handler(Call::CommandList {})?;
    let active = status["window_approval"] == true && status["paused"] != true;
    let rights = if active {
        serde_json::from_value::<jobs::WindowRights>(status["window_permissions"].clone())
            .unwrap_or_default()
            .normalized(true)
    } else {
        jobs::WindowRights::default()
    };
    let mut scope = json!({"paused":status["paused"]==true});
    let web = status["window_actions"]
        .as_array()
        .is_some_and(|ops| ops.iter().any(|v| v == "FillSearch"));
    rights.publish(&mut scope, web);
    if matches!(cmd, Call::CommandList {}) {
        return Ok(scope);
    }
    if !rights.any() {
        return Err("本次没有可操作的共享窗口，或协作已暂停。".into());
    }
    if let Call::OpenApp { app } = cmd {
        if !rights.can_open(app) {
            return Err("本次未允许打开此应用。".into());
        }
        return handler(cmd);
    }
    if matches!(cmd, Call::SharedWindows {}) {
        if !rights.has_windows() {
            return Err("未授予窗口访问权限。".into());
        }
        return handler(cmd);
    }
    let action = match cmd {
        Call::MovePointer { .. } => Some("MovePointer"),
        Call::DragSlider { .. } => Some("DragSlider"),
        Call::FillText { .. } => Some("FillText"),
        Call::Click { .. } => Some("Click"),
        Call::Locate { .. } => Some("Locate"),
        Call::AdjustSlider { .. } => Some("AdjustSlider"),
        Call::FillSearch { .. } => Some("FillSearch"),
        Call::Scroll { .. } => Some("Scroll"),
        _ => None,
    };
    if (matches!(
        cmd,
        Call::Snapshot { .. }
            | Call::Window {
                action: WindowAction::Info,
                ..
            }
    ) && !rights.inspect)
        || (matches!(cmd,Call::Window{action,..} if action!=WindowAction::Info)
            && !rights.manage_window)
        || action.is_some_and(|op| {
            !scope["window_actions"]
                .as_array()
                .is_some_and(|ops| ops.iter().any(|v| v == op))
        })
    {
        return Err("本次配对未开启此项权限。".into());
    }
    let mut result = handler(cmd)?;
    terminal_result(&result)?;
    let id = result["task_id"]
        .as_str()
        .filter(|s| jobs::valid_id(s))
        .ok_or("没有收到有效的窗口任务编号。")?
        .to_owned();
    let deadline = Instant::now() + Duration::from_secs(72);
    while wait && result["finished"] == false {
        if Instant::now() >= deadline {
            return Err(format!(
                "本地等待超时，操作结果未知。请查询原任务 {id}，不要重复操作。"
            ));
        }
        thread::sleep(Duration::from_millis(350));
        result = handler(query(&id)).map_err(|e| format!("无法继续读取任务 {id}。{e}"))?;
        if result["task_id"] != id {
            return Err("返回的任务编号发生变化。".into());
        }
        terminal_result(&result)?;
    }
    Ok(result)
}

// GUI 程序的管道可能由中文 OEM 代码页、Windows PowerShell 或 UTF-8 终端读取。
// 非 ASCII 字符逐 UTF-16 单元转义，解析 JSON 后名称保持原样，包括代理对。
fn wire(data: &Value) -> String {
    use std::fmt::Write;
    let json = data.to_string();
    let mut out = String::with_capacity(json.len());
    for unit in json.encode_utf16() {
        if unit < 128 {
            out.push(unit as u8 as char);
        } else {
            write!(&mut out, "\\u{unit:04x}").expect("String writes never fail");
        }
    }
    out
}
fn output_ready() -> bool {
    use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, System::Console::*};
    // SAFETY: GUI 程序可能没有标准输出。保留已有管道，仅在没有输出时尝试附加父终端。
    unsafe {
        let valid = || {
            let h = GetStdHandle(STD_OUTPUT_HANDLE);
            !h.is_null() && h != INVALID_HANDLE_VALUE
        };
        valid() || (AttachConsole(ATTACH_PARENT_PROCESS) != 0 && valid())
    }
}
pub(crate) fn run(args: &[OsString]) -> ExitCode {
    if !output_ready() {
        return ExitCode::FAILURE;
    }
    let parsed = args
        .iter()
        .map(|a| a.to_str().ok_or_else(|| USAGE.to_owned()))
        .collect::<Result<Vec<_>, _>>();
    let (json, ok) = match parsed.and_then(|a| execute(&a, &ipc::call)) {
        Ok(data) => {
            let ok = data["finished"] != true || data["state"] == "completed";
            (data, ok)
        }
        Err(error) => (json!({"error":error}), false),
    };
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{}", wire(&json)).is_ok() && out.flush().is_ok() && ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "a301234567891abc";
    #[test]
    fn json_survives_cmd_and_powershell_code_pages() {
        let data = json!({"label":"按钮「开始」 🏁","line":"\r\n","path":r"D:\计划\新建"});
        let bytes = wire(&data);
        assert!(bytes.is_ascii());
        assert_eq!(serde_json::from_str::<Value>(&bytes).unwrap(), data);
    }
    #[test]
    fn no_shell_target_or_coordinate_parameters() {
        for bad in [
            &["cmd", "ver"][..],
            &["powershell", "Get-Date"],
            &["click", "50", "25"],
            &["click", "1234"],
            &["click", ID, "extra"],
            &["click", ID, "--wait", "--wait"],
            &["scroll", ID, "up", "20"],
            &["scroll", ID, "left"],
            &["type", "hello"],
            &["locate", "100", "100"],
            &["slider", ID, "1.1"],
            &["search", ID, "abc\ndef"],
            &["open", "https://example.org"],
            &["status", "--wait"],
        ] {
            assert!(execute(bad, &|_| panic!("非法参数不得联系对端")).is_err());
        }
        assert!(parse(&["click", ID, "--wait"]).unwrap().1);
        assert!(parse(&["scroll", ID, "down"]).is_ok());
    }
    #[test]
    fn wait_polls_the_same_task_and_never_submits_twice() {
        use std::cell::Cell;
        let submitted = Cell::new(false);
        let answer = execute(&["click", ID, "--wait"], &|call|match call {
            Call::CommandList{} => Ok(json!({"window_approval":true,"window_permissions":jobs::WindowRights{inspect:true,controls:true,..Default::default()}, "window_actions":["Click"]})),
            Call::Click{control_id} => {
                assert!(!submitted.replace(true));
                assert_eq!(control_id,ID);
                Ok(json!({"task_id": ID,"operation":Action::Click.label(),"finished":false,"state":"running"}))
            }
            Call::CommandResult(q)=>{
                assert!(submitted.get());
                assert_eq!(q.task_id,ID);
                Ok(json!({"task_id":ID,"operation":Action::Click.label(),"finished":true,"state":"completed"}))
            }
            _=>panic!("只允许查询同一任务"),
        }).unwrap();
        assert_eq!(answer["state"], "completed");
    }
    #[test]
    fn status_does_not_allow_hidden_or_unspecified_actions() {
        let restricted = |c| {
            assert!(matches!(c, Call::CommandList {}));
            Ok(
                json!({"window_approval":true,"window_permissions":jobs::WindowRights{manage_window:true,..Default::default()},
              "window_actions":["Click","Locate"],"window_direct":["Snapshot","unknown"]}),
            )
        };
        let data = execute(&["status"], &restricted).unwrap();
        assert_eq!(data["window_requests"], json!([]));
        assert!(data.get("window_read_seconds").is_none());
        assert_eq!(
            data["window_direct"],
            json!([
                "Window.minimize",
                "Window.maximize",
                "Window.restore",
                "Window.activate",
                "Window.left",
                "Window.right",
                "SharedWindows"
            ])
        );
        assert!(execute(&["snapshot"], &restricted).is_err());
        assert!(execute(&["info"], &restricted).is_err());
        assert!(execute(&["click", ID], &restricted).is_err());
    }
    #[test]
    fn output_contains_only_shared_window_scope() {
        let locked = |c| {
            assert!(matches!(c, Call::CommandList {}));
            Ok(json!({"window_approval":false,"system_ssh":{"user":"personal"}}))
        };
        let data = execute(&["status"], &locked).unwrap();
        assert!(!data.to_string().contains("personal"));
        assert!(execute(&["click", ID], &locked).is_err());
        let restricted = |c| match c {
            Call::CommandList {} => Ok(
                json!({"window_approval":true,"window_permissions":jobs::WindowRights{inspect:true,..Default::default()},"window_actions":[]}),
            ),
            Call::CommandResult(_) => Ok(json!({"operation":"项目统计","result":"private"})),
            _ => panic!("不应触发其他请求"),
        };
        assert!(execute(&["scroll", ID, "down"], &restricted).is_err());
        assert!(execute(&["result", ID], &restricted).is_err());
    }
}
