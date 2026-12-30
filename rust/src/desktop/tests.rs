use super::*;
use crate::{
    common::{random_u64, wide},
    session::tests::approved,
    tools::{Call, HostTools},
};
use std::{
    env, fs,
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
};
use windows_sys::core::w;
#[test]
fn screenshot_is_an_rgb_png_and_fits_the_frame() {
    let raw = [
        255, 0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 255, 255, 255, 255, 0,
    ];
    let pic = encode(&raw, 2, 2, &|| false).unwrap();
    let bytes = STANDARD
        .decode(pic["png_base64"].as_str().unwrap())
        .unwrap();
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut data = [0; 12];
    let frame = decoder.next_frame(&mut data).unwrap();
    assert_eq!((frame.width, frame.height), (2, 2));
    assert_eq!(data, [0, 0, 255, 255, 0, 0, 0, 255, 0, 255, 255, 255]);
    assert!(encode(&[0; 16], 2, 2, &|| false).is_err());
    assert!(encode(&raw, 2, 2, &|| true).is_err());
    assert!(role(50004).is_some_and(|(_, name, children)| !name && !children));
    assert!(role(50030).is_some_and(|(_, name, children)| !name && !children));
    assert!(role(50032).is_none());
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
/// 仅创建虚拟屏幕外的自有样例。没有桌面抓屏、键鼠或对其他进程的操作。
#[test]
#[ignore = "仅由单窗回环验证创建样例进程"]
fn fixture_only() {
    let Some(token) = env::var_os("MCP_WINDOW_EXAMPLE") else {
        return;
    };
    let token = token.to_string_lossy();
    assert!(token.len() == 16 && token.bytes().all(|c| c.is_ascii_hexdigit()));
    let file = env::temp_dir().join(format!("owned-{token}.txt"));
    let caption = wide(format!("MCP Test {token}"));
    // SAFETY: 普通 Win32 测试窗，线程退出前销毁。原点位于虚拟桌面左侧，使用 NOACTIVATE。
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN) - 860;
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("STATIC"),
            caption.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            x,
            130,
            520,
            320,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!hwnd.is_null());
        let button = CreateWindowExW(
            0,
            w!("BUTTON"),
            w!("Test button"),
            WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32,
            50,
            60,
            220,
            43,
            hwnd,
            null_mut(),
            null_mut(),
            null(),
        );
        let password = CreateWindowExW(
            0,
            w!("EDIT"),
            w!("fixture_secret"),
            WS_CHILD | WS_VISIBLE | ES_PASSWORD as u32,
            50,
            145,
            220,
            43,
            hwnd,
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!button.is_null() && !password.is_null());
        let option = CreateWindowExW(
            0,
            w!("BUTTON"),
            w!("Enable preview"),
            WS_CHILD | WS_VISIBLE | BS_AUTOCHECKBOX as u32,
            50,
            109,
            220,
            30,
            hwnd,
            null_mut(),
            null_mut(),
            null(),
        );
        let list = CreateWindowExW(
            0,
            w!("LISTBOX"),
            null(),
            WS_CHILD | WS_VISIBLE | WS_VSCROLL | LBS_NOINTEGRALHEIGHT as u32,
            286,
            20,
            195,
            150,
            hwnd,
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!option.is_null() && !list.is_null());
        for i in 0..48 {
            let item = wide(format!("Local item {i}"));
            assert!(SendMessageW(list, LB_ADDSTRING, 0, item.as_ptr() as isize) >= 0);
        }
        let radio = CreateWindowExW(
            0,
            w!("BUTTON"),
            w!("Detailed view"),
            WS_CHILD | WS_VISIBLE | WS_GROUP | BS_AUTORADIOBUTTON as u32,
            286,
            183,
            170,
            30,
            hwnd,
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!radio.is_null());
        let inactive = CreateWindowExW(
            0,
            w!("BUTTON"),
            w!("Disabled action"),
            WS_CHILD | WS_VISIBLE | WS_DISABLED | BS_PUSHBUTTON as u32,
            50,
            198,
            200,
            31,
            hwnd,
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!inactive.is_null());
        assert!(
            SetWindowPos(
                hwnd,
                null_mut(),
                x,
                130,
                520,
                320,
                SWP_NOZORDER | SWP_NOACTIVATE
            ) != 0
        );
        let mut rect = RECT::default();
        assert!(
            GetWindowRect(hwnd, &mut rect) != 0 && rect.right < GetSystemMetrics(SM_XVIRTUALSCREEN)
        );
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        UpdateWindow(hwnd);
        fs::write(&file, (hwnd as usize).to_string()).unwrap();
        let long_test =
            env::var_os("MCP_EXAMPLE_LONG_SESSION").as_deref() == Some(std::ffi::OsStr::new("1"));
        let until = Instant::now() + Duration::from_secs(if long_test { 675 } else { 65 });
        let mut msg = MSG::default();
        let mut changed = false;
        let request = file.with_extension("change");
        while Instant::now() < until && IsWindow(hwnd) != 0 {
            // 模拟用户在识别后自行修改复选框。此窗口只接收本测试写下的单个标记。
            if !changed && request.exists() {
                SendMessageW(option, BM_SETCHECK, 1, 0);
                assert_eq!(SendMessageW(option, BM_GETCHECK, 0, 0), 1);
                changed = true;
                fs::write(file.with_extension("changed"), []).unwrap();
            }
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            thread::sleep(Duration::from_millis(4));
        }
        DestroyWindow(hwnd);
    }
}
fn launch_owned_window(long_test: bool) -> (Process, Target, std::path::PathBuf) {
    let token = format!("{:016x}", random_u64().unwrap());
    let file = env::temp_dir().join(format!("owned-{token}.txt"));
    let mut child = Process(
        Command::new(env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "desktop::tests::fixture_only",
                "--nocapture",
            ])
            .env("MCP_WINDOW_EXAMPLE", &token)
            .env(
                "MCP_EXAMPLE_LONG_SESSION",
                if long_test { "1" } else { "0" },
            )
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let limit = Instant::now() + Duration::from_secs(8);
    let hwnd = loop {
        if let Some(handle) = fs::read_to_string(&file)
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
        {
            break handle;
        }
        assert!(Instant::now() < limit && child.0.try_wait().unwrap().is_none());
        thread::sleep(Duration::from_millis(45));
    };
    fs::remove_file(&file).unwrap();
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd as HWND, &mut pid);
    }
    assert_eq!(pid, child.0.id());
    let target = at(hwnd as HWND).expect("自有样例窗口未通过普通用户窗口检查");
    assert_eq!(target.title, format!("MCP Test {token}"));
    assert!(target.validate().is_ok());
    (child, target, file)
}
/// 从另一进程提供普通 Win32 样例，返回的守卫结束时一起关闭。
pub(crate) fn for_pairing() -> (impl Drop, Target) {
    let (child, mut target, _) = launch_owned_window(false);
    target.allow_interaction(true).unwrap();
    (child, target)
}

#[test]
#[ignore = "真实时间验证原来的十分钟边界，使用项目自己的离屏样例窗口与回环连接"]
fn window_grant_after_ten_minutes_idle() {
    use crate::jobs::WindowRights;
    let (_child, mut target, _) = launch_owned_window(true);
    target.allow_interaction(true).unwrap();
    let rights = WindowRights {
        inspect: true,
        controls: true,
        manage_window: true,
        screenshot: true,
        ..Default::default()
    };
    let (host, guest, peer) = crate::session::tests::approved_with_rights(
        HostTools {
            hostname: false,
            docs: None,
            window: Some(target.into()),
            ssh: false,
        },
        rights,
    );
    let start = Instant::now();
    let check_read = || {
        let scope = peer.call(Call::CommandList {}).unwrap();
        assert_eq!(scope["window_permissions"], json!(rights));
        assert_eq!(scope["window_requests"], json!([]));
        let task = peer.call(Call::Snapshot { window_id: None }).unwrap();
        assert_eq!(task["state"], "running");
        let done = result(&peer, &task);
        assert_eq!(done["state"], "completed", "{done}");
        assert!(
            done["result"]["controls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["label"] == "Test button")
        );
        let control = done["result"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["label"] == "Enable preview")
            .unwrap();
        assert_eq!(control["actions"], json!(["click"]));
        (
            task["task_id"].as_str().unwrap().to_owned(),
            control["control_id"].as_str().unwrap().to_owned(),
        )
    };
    let (first, obsolete) = check_read();
    let idle = Instant::now();
    println!("首次识别完成，接下来的 605 秒仅保留连接心跳。");
    for seconds in [60, 120, 180, 240, 300, 360, 420, 480, 540, 605] {
        thread::sleep(Duration::from_secs(seconds).saturating_sub(idle.elapsed()));
        assert!(!host.paused() && !guest.paused());
        assert_eq!(host.window_rights(), rights);
        assert_eq!(peer.window_rights(), rights);
        println!("已保持连接 {} 秒，授权未变。", start.elapsed().as_secs());
    }
    assert!(idle.elapsed() >= Duration::from_secs(605));
    assert!(
        peer.call(Call::CommandResult(crate::jobs::Query {
            task_id: first.clone(),
            offset: None,
            limit: None,
            include_result: None
        }))
        .is_err()
    );
    let (next, id) = check_read();
    assert_ne!(first, next);
    assert_ne!(obsolete, id);
    assert!(
        peer.call(Call::Click {
            control_id: obsolete
        })
        .is_err()
    );
    assert!(
        peer.call(Call::Locate {
            control_id: id.clone()
        })
        .is_err()
    );
    let click = peer.call(Call::Click { control_id: id }).unwrap();
    assert_eq!(click["state"], "running");
    let clicked = result(&peer, &click);
    assert_eq!(
        clicked["result"]["state_change_verified"], true,
        "{clicked}"
    );
    println!("跨过原来的十分钟边界，实际复选框已切换，未授权的定位仍被拒绝。");
    thread::sleep(Duration::from_millis(3100));
    let shot = peer.call(Call::Screenshot { window_id: None }).unwrap();
    assert_eq!(shot["state"], "running");
    let pic = result(&peer, &shot);
    assert_eq!(pic["state"], "completed");
    let bytes = STANDARD
        .decode(pic["result"]["png_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    println!("长连接中直接取得选中样例的 PNG。");
    thread::sleep(Duration::from_millis(3100));
    let minimize = peer
        .call(Call::Window {
            window_id: None,
            action: WindowAction::Minimize,
        })
        .unwrap();
    assert_eq!(minimize["state"], "running");
    assert_eq!(result(&peer, &minimize)["result"]["state"], "minimized");
    println!("长连接中直接最小化同一离屏样例。");
    host.close_window();
    assert!(peer.call(Call::Snapshot { window_id: None }).is_err());
    assert!(peer.call(Call::Screenshot { window_id: None }).is_err());
    assert!(
        peer.call(Call::Window {
            window_id: None,
            action: WindowAction::Restore
        })
        .is_err()
    );
    assert!(
        !peer.call(Call::CommandList {}).unwrap()["window_approval"]
            .as_bool()
            .unwrap()
    );
    println!(
        "经过 {} 秒，旧结果和旧控件编号失效，识别、操作控件、截图和窗口调整均直接完成。撤销后再次操作被拒绝。",
        start.elapsed().as_secs()
    );
    host.stop();
}
#[test]
#[ignore = "两个独立的离屏测试窗口，授权后跨窗口操作并核对实际状态"]
fn multiple_paired_windows() {
    let (first, one) = for_pairing();
    let (_second, two) = for_pairing();
    assert!(!one.same_window(&two));
    let targets = Selection::new(vec![one, two]).unwrap();
    let (host, _guest, peer) = approved(HostTools {
        window: Some(targets),
        hostname: false,
        ssh: false,
        docs: None,
    });
    let list = peer.call(Call::SharedWindows {}).unwrap();
    assert_eq!(list["requires_window_id"], true);
    assert_eq!(list["windows"].as_array().unwrap().len(), 2);
    assert!(!list.to_string().contains("MCP Test"));
    let id = |index: usize| {
        list["windows"][index]["window_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (a, b) = (id(0), id(1));
    assert_ne!(a, b);
    assert!(peer.call(Call::Snapshot { window_id: None }).is_err());
    assert!(
        peer.call(Call::Screenshot {
            window_id: Some("0000000000000000".into())
        })
        .is_err()
    );
    assert!(
        peer.call(Call::Window {
            action: WindowAction::Minimize,
            window_id: None
        })
        .is_err()
    );
    let wait = || thread::sleep(Duration::from_millis(3050));
    let fetch = |key: &str| {
        let task = peer
            .call(Call::Snapshot {
                window_id: Some(key.into()),
            })
            .unwrap();
        let done = result(&peer, &task);
        assert_eq!(done["state"], "completed", "{done}");
        assert_eq!(done["result"]["window_id"], key);
        let row = done["result"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["label"] == "Enable preview")
            .unwrap();
        (
            row["control_id"].as_str().unwrap().to_string(),
            row["checked"].as_bool().unwrap(),
        )
    };
    let (old, checked) = fetch(&a);
    assert!(!checked);
    wait();
    let (current, checked) = fetch(&b);
    assert!(!checked);
    assert!(peer.call(Call::Click { control_id: old }).is_err());
    let click = peer
        .call(Call::Click {
            control_id: current,
        })
        .unwrap();
    let done = result(&peer, &click);
    assert_eq!(done["result"]["window_id"], b);
    assert_eq!(done["result"]["state_change_verified"], true);
    wait();
    assert!(!fetch(&a).1);
    wait();
    let (target, enabled) = fetch(&b);
    assert!(enabled);
    println!("仅在第二个样例切换复选框。分别复读两窗，第一窗未变，旧编号被拒绝。");
    host.set_paused(true).unwrap();
    assert!(peer.call(Call::SharedWindows {}).is_err());
    host.set_paused(false).unwrap();
    assert_eq!(peer.call(Call::SharedWindows {}).unwrap(), list);
    assert!(peer.call(Call::Click { control_id: target }).is_err());
    drop(first);
    wait();
    let lost = peer
        .call(Call::Snapshot {
            window_id: Some(a.clone()),
        })
        .unwrap();
    assert_eq!(result(&peer, &lost)["state"], "failed");
    let remaining = peer.call(Call::SharedWindows {}).unwrap();
    assert_eq!(remaining["windows"].as_array().unwrap().len(), 1);
    assert_eq!(remaining["windows"][0]["window_id"], b);
    assert_eq!(remaining["windows"][0]["number"], 2);
    assert!(peer.call(Call::Snapshot { window_id: None }).is_err());
    assert!(peer.call(Call::Snapshot { window_id: Some(a) }).is_err());
    wait();
    assert!(fetch(&b).1);
    host.close_window();
    assert!(peer.call(Call::SharedWindows {}).is_err());
    assert!(peer.call(Call::Snapshot { window_id: Some(b) }).is_err());
    println!("第一窗退出后，第二窗保留原编号且可用。暂停清除旧控件，撤销后清单与操作均被拒绝。");
}
#[test]
#[ignore = "仅使用自有离屏测试窗验证真实 UIA 和单张窗口图"]
fn own_window_roundtrip() {
    let (mut child, target, file) = launch_owned_window(false);
    super::marker::offscreen_lifecycle();
    exercise_read_only(&target);
    exercise_inspection(&target);
    exercise_input(&target, &file);
    for req in [
        Call::Window {
            window_id: None,
            action: WindowAction::Info,
        },
        Call::Screenshot { window_id: None },
        Call::Snapshot { window_id: None },
        Call::Window {
            window_id: None,
            action: WindowAction::Minimize,
        },
    ] {
        let (host, _guest, peer) = approved(HostTools {
            hostname: false,
            docs: None,
            window: Some(target.clone().into()),
            ssh: false,
        });
        let kind = req.label();
        let op = match &req {
            Call::Window { action, .. } => Action::Window(*action),
            Call::Screenshot { window_id: None } => Action::Screenshot,
            Call::Snapshot { window_id: None } => Action::Snapshot,
            _ => unreachable!(),
        };
        let result = peer.call(req).unwrap();
        let task_id = result["task_id"].as_str().unwrap().to_owned();
        assert_eq!(result["state"], "running");
        let limit = Instant::now() + Duration::from_secs(10);
        let data = loop {
            let query = Call::CommandResult(crate::jobs::Query {
                task_id: task_id.clone(),
                limit: None,
                offset: None,
                include_result: None,
            });
            let mut r = peer.call(query).unwrap();
            if r["finished"] == true {
                assert_eq!(r["state"], "completed", "{kind} {:?}", r["error"]);
                break r["result"].take();
            }
            assert!(Instant::now() < limit);
            thread::sleep(Duration::from_millis(40))
        };
        match op {
            Action::Window(WindowAction::Info) => assert_eq!(data["state"], "normal"),
            Action::Window(WindowAction::Minimize) => assert_eq!(data["state"], "minimized"),
            Action::Screenshot => {
                let bytes = STANDARD
                    .decode(data["png_base64"].as_str().unwrap())
                    .unwrap();
                assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
                assert!(data["width"].as_u64().unwrap() >= 300);
            }
            Action::Snapshot => {
                assert!(!data.to_string().contains("control_id"));
                assert!(!data.to_string().contains("fixture_secret"));
                assert!(
                    data["controls"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|v| v["type"] == "button" && v["label"] == "Test button"),
                    "{data}"
                );
            }
            _ => unreachable!(),
        }
        host.stop()
    }
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    assert!(target.validate().is_err());
}

fn result(peer: &crate::session::Peer, task: &Value) -> Value {
    let limit = Instant::now() + Duration::from_secs(14);
    loop {
        let data = peer
            .call(Call::CommandResult(crate::jobs::Query {
                task_id: task["task_id"].as_str().unwrap().to_owned(),
                offset: None,
                limit: None,
                include_result: None,
            }))
            .unwrap();
        if data["finished"] == true {
            return data;
        }
        assert!(Instant::now() < limit);
        thread::sleep(Duration::from_millis(40));
    }
}

fn exercise_read_only(target: &Target) {
    use crate::jobs::WindowRights;
    let mut active = target.clone();
    active.allow_interaction(true).unwrap();
    let rights = WindowRights {
        inspect: true,
        ..WindowRights::default()
    };
    let (host, _guest, peer) = crate::session::tests::approved_with_rights(
        HostTools {
            hostname: false,
            docs: None,
            window: Some(active.into()),
            ssh: false,
        },
        rights,
    );
    let caps = peer.call(Call::CommandList {}).unwrap();
    assert_eq!(
        caps["window_direct"],
        json!(["Snapshot", "Window.info", "SharedWindows"])
    );
    assert_eq!(caps["window_requests"], json!([]));
    let job = peer.call(Call::Snapshot { window_id: None }).unwrap();
    assert_eq!(job["state"], "running");
    let snap = result(&peer, &job);
    assert_eq!(snap["state"], "completed");
    let data = &snap["result"];
    assert_eq!(data["actionable_count"], 0);
    assert_eq!(data["expires_in_ms"], 0);
    assert!(
        data["controls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["label"] == "Test button")
    );
    assert!(!data.to_string().contains("control_id"));
    assert!(!data.to_string().contains("fixture_secret"));
    assert!(peer.call(Call::Screenshot { window_id: None }).is_err());
    assert!(
        peer.call(Call::Window {
            window_id: None,
            action: WindowAction::Minimize
        })
        .is_err()
    );
    host.set_paused(true).unwrap();
    assert_eq!(
        peer.call(Call::CommandList {}).unwrap()["window_approval"],
        false
    );
    host.set_paused(false).unwrap();
    assert_eq!(
        peer.call(Call::CommandList {}).unwrap()["window_permissions"],
        json!(rights)
    );
    assert!(
        peer.call(Call::CommandResult(crate::jobs::Query {
            task_id: job["task_id"].as_str().unwrap().to_owned(),
            offset: None,
            limit: None,
            include_result: None
        }))
        .is_err()
    );
    thread::sleep(Duration::from_millis(3100));
    let info = peer
        .call(Call::Window {
            window_id: None,
            action: WindowAction::Info,
        })
        .unwrap();
    assert_eq!(result(&peer, &info)["result"]["state"], "normal");
    host.stop();
    println!("原生窗口 · 仅开查看时无操作编号，跨暂停清除旧结果，继续后沿用查看权限");
}

fn exercise_inspection(target: &Target) {
    let mut active = target.clone();
    active.allow_interaction(true).unwrap();
    for state in [false, true] {
        let (host, _guest, peer) = crate::session::tests::approved_with_rights(
            HostTools {
                hostname: false,
                docs: None,
                window: Some(active.clone().into()),
                ssh: false,
            },
            crate::jobs::WindowRights::SAMPLE,
        );
        let req = if state {
            Call::Window {
                window_id: None,
                action: WindowAction::Info,
            }
        } else {
            Call::Snapshot { window_id: None }
        };
        let job = peer.call(req).unwrap();
        assert_eq!(job["state"], "running");
        let done = result(&peer, &job);
        assert_eq!(done["state"], "completed", "{done}");
        if state {
            assert_eq!(done["result"]["state"], "normal");
        } else {
            assert!(!done.to_string().contains("fixture_secret"));
            let entries = done["result"]["controls"].as_array().unwrap();
            let id = entries
                .iter()
                .find(|v| v["label"] == "Test button")
                .unwrap()["control_id"]
                .as_str()
                .unwrap()
                .to_owned();
            let action = peer
                .call(Call::Click {
                    control_id: id.clone(),
                })
                .unwrap();
            assert_eq!(action["state"], "running");
            assert_eq!(result(&peer, &action)["state"], "completed");
            let history = result(&peer, &job);
            assert_eq!(history["result"]["expires_in_ms"], 0);
            assert_eq!(history["result"]["actionable_count"], 0);
            assert!(!history.to_string().contains("control_id"));
            host.close_window();
            assert!(peer.call(Call::Screenshot { window_id: None }).is_err());
            assert!(peer.call(Call::Click { control_id: id }).is_err());
        }
        host.close_window();
        assert!(
            peer.call(Call::CommandResult(crate::jobs::Query {
                task_id: job["task_id"].as_str().unwrap().to_owned(),
                limit: None,
                offset: None,
                include_result: None
            }))
            .is_err()
        );
        assert_eq!(
            peer.call(Call::CommandList {}).unwrap()["window_approval"],
            false
        );
    }
}
fn exercise_input(target: &Target, file: &std::path::Path) {
    let mut active = target.clone();
    active.allow_interaction(true).unwrap();
    let mut checked = false;
    for scenario in [
        "deny", "pause", "stale", "toggle", "select", "scroll", "invoke",
    ] {
        let mut rights = crate::jobs::WindowRights::SAMPLE;
        rights.controls = scenario != "deny";
        let (host, _guest, peer) = crate::session::tests::approved_with_rights(
            HostTools {
                hostname: false,
                docs: None,
                window: Some(active.clone().into()),
                ssh: false,
            },
            rights,
        );
        let grant = peer.call(Call::CommandList {}).unwrap();
        assert_eq!(
            grant["window_actions"],
            if scenario == "deny" {
                json!(["Scroll", "Locate"])
            } else {
                json!(["Click", "Scroll", "AdjustSlider", "DragSlider", "Locate"])
            }
        );
        assert_eq!(grant["window_requests"], json!([]));
        assert!(
            peer.call(Call::Click {
                control_id: "0".repeat(16)
            })
            .is_err()
        );
        let job = peer.call(Call::Snapshot { window_id: None }).unwrap();
        assert_eq!(job["state"], "running");
        let snap = result(&peer, &job);
        assert_eq!(snap["state"], "completed", "{snap}");
        let data = &snap["result"];
        assert!(!data.to_string().contains("fixture_secret"));
        let rows = data["controls"].as_array().unwrap();
        assert!(
            rows.iter()
                .all(|row| row["label"] != "Disabled action" || row["control_id"].is_null())
        );
        let option = rows
            .iter()
            .find(|row| row["type"] == "checkbox")
            .unwrap_or_else(|| panic!("missing checkbox {data}"));
        assert_eq!(option["checked"], checked, "{data}");
        let selected = match scenario {
            "scroll" => rows.iter().find(|row| row["type"] == "list").unwrap(),
            "select" => rows.iter().find(|row| row["type"] == "radio").unwrap(),
            "invoke" => rows
                .iter()
                .find(|row| row["label"] == "Test button")
                .unwrap(),
            _ => option,
        };
        let id = selected["control_id"]
            .as_str()
            .unwrap_or_else(|| panic!("no token for {scenario} {data}"))
            .to_owned();
        let request = || {
            if scenario == "scroll" {
                Call::Scroll {
                    control_id: id.clone(),
                    direction: Direction::Down,
                }
            } else {
                Call::Click {
                    control_id: id.clone(),
                }
            }
        };
        if scenario != "scroll" {
            assert!(
                peer.call(Call::Scroll {
                    control_id: id.clone(),
                    direction: Direction::Down
                })
                .is_err()
            );
        }
        if scenario == "deny" {
            assert_eq!(selected["actions"], json!(["locate"]));
            assert!(peer.call(request()).is_err());
            assert_eq!(
                host.local_queue().list()["jobs"].as_array().unwrap().len(),
                1
            );
            continue;
        }
        if scenario == "pause" {
            host.set_paused(true).unwrap();
            assert!(peer.call(request()).is_err());
            assert_eq!(
                peer.call(Call::CommandList {}).unwrap()["window_actions"],
                json!([])
            );
            host.set_paused(false).unwrap();
            assert!(peer.call(request()).is_err());
            continue;
        }
        if scenario == "stale" {
            fs::write(file.with_extension("change"), []).unwrap();
            let ack = file.with_extension("changed");
            let timeout = Instant::now() + Duration::from_secs(3);
            while !ack.exists() {
                assert!(Instant::now() < timeout);
                thread::sleep(Duration::from_millis(20));
            }
            fs::remove_file(file.with_extension("change")).unwrap();
            fs::remove_file(ack).unwrap();
            checked = true;
        }
        let submitted = peer.call(request()).unwrap();
        assert_eq!(submitted["state"], "running");
        let reply = result(&peer, &submitted);
        if scenario == "stale" {
            assert_eq!(reply["state"], "failed", "{reply}");
            assert!(reply["error"].as_str().unwrap().contains("状态有变化"));
        } else {
            assert_eq!(reply["state"], "completed", "{scenario} {reply}");
            let action = &reply["result"];
            assert_eq!(action["accepted"], true);
            assert_eq!(action["snapshot_consumed"], true);
            assert_eq!(action["method"], scenario);
            if scenario != "invoke" {
                assert_eq!(action["state_change_verified"], true, "{reply}");
            }
            if scenario == "toggle" {
                checked = !checked;
            }
        }
        assert!(peer.call(request()).is_err());
        assert!(
            peer.call(Call::Click {
                control_id: option["control_id"].as_str().unwrap().into()
            })
            .is_err()
        );
        assert!(!format!("{:?}", host.journal().entries()).contains("Enable preview"));
        host.stop();
    }
}
