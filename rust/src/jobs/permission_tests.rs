use super::*;
use crate::desktop::WindowAction;

fn sample() -> Target {
    let mut t = Target::sample("chrome.exe", "示例");
    t.allow_interaction(true).unwrap();
    t
}

#[test]
fn every_combination_only_publishes_what_was_selected() {
    let target = sample();
    for bits in 0u16..1024 {
        let r = WindowRights {
            inspect: bits & 1 != 0,
            locate: bits & 2 != 0,
            document_scroll: bits & 4 != 0,
            screenshot: bits & 8 != 0,
            manage_window: bits & 16 != 0,
            controls: bits & 32 != 0,
            pointer: bits & 64 != 0,
            text: bits & 128 != 0,
            calculator: bits & 256 != 0,
            notepad: bits & 512 != 0,
        }
        .for_target(&target);
        assert_eq!(r.inspect, bits & 1 != 0);
        assert_eq!(r.locate, bits & 3 == 3);
        assert_eq!(r.document_scroll, bits & 5 == 5);
        assert_eq!(r.controls, bits & 33 == 33);
        assert_eq!(r.pointer, bits & 65 == 65);
        assert_eq!(r.text, bits & 129 == 129);
        let mut v = json!({});
        r.publish(&mut v, true);
        assert_eq!(v["desktop"], r.any());
        assert_eq!(v["window_approval"], r.any());
        assert!(v.get("window_read_seconds").is_none());
        assert_eq!(v["window_permissions"], json!(r));
        let direct = v["window_direct"].as_array().unwrap();
        assert_eq!(v["window_requests"], json!([]));
        for (op, enabled) in [
            ("MovePointer", r.pointer),
            ("FillText", r.text),
            ("DragSlider", r.controls),
            ("SharedWindows", r.has_windows()),
            ("OpenApp.calculator", bits & 256 != 0),
            ("OpenApp.notepad", bits & 512 != 0),
        ] {
            assert_eq!(direct.contains(&json!(op)), enabled, "{op}");
        }
        for (op, key, allowed) in [
            (Action::Snapshot, "Snapshot", bits & 1 != 0),
            (
                Action::Window(WindowAction::Info),
                "Window.info",
                bits & 1 != 0,
            ),
            (
                Action::Window(WindowAction::Minimize),
                "Window.minimize",
                bits & 16 != 0,
            ),
            (
                Action::Window(WindowAction::Restore),
                "Window.restore",
                bits & 16 != 0,
            ),
            (
                Action::Window(WindowAction::Maximize),
                "Window.maximize",
                bits & 16 != 0,
            ),
            (
                Action::Window(WindowAction::Activate),
                "Window.activate",
                r.manage_window,
            ),
            (
                Action::Window(WindowAction::Left),
                "Window.left",
                r.manage_window,
            ),
            (
                Action::Window(WindowAction::Right),
                "Window.right",
                r.manage_window,
            ),
            (Action::Screenshot, "Screenshot", bits & 8 != 0),
        ] {
            assert_eq!(r.permission(op, None, true).is_ok(), allowed);
            assert_eq!(direct.contains(&json!(key)), allowed);
        }
        let mut native = json!({});
        r.publish(&mut native, false);
        assert!(
            !native["window_direct"]
                .as_array()
                .unwrap()
                .contains(&json!("FillSearch"))
        );
        for (item, expected) in [("Scroll.document", r.document_scroll), ("Locate", r.locate)] {
            assert_eq!(direct.contains(&json!(item)), expected);
        }
        for key in ["Click", "FillSearch", "AdjustSlider"] {
            assert_eq!(direct.contains(&json!(key)), r.controls);
        }
        assert_eq!(
            direct.contains(&json!("Scroll.region")),
            r.controls && r.document_scroll
        );
        assert!(r.permission(Action::Locate, None, true).is_err());
        assert!(r.permission(Action::Click, None, true).is_err());
        let mut snap = json!({"controls":[
            {"control_id":"a","type":"button","actions":["click","unknown"]},
            {"control_id":"b","type":"document","actions":["up","down"]},
            {"control_id":"c","type":"list","actions":["down"]},
            {"control_id":"d","type":"textbox","actions":["fill_text"]},
            {"control_id":"e","type":"slider","actions":["adjust","drag_slider"]},
            {"type":"text"}
        ],"actionable_count":5,"expires_in_ms":2000});
        r.filter_snapshot(&mut snap);
        let rows = snap["controls"].as_array().unwrap();
        let expected = [
            r.controls || r.locate || r.pointer,
            r.document_scroll || r.locate || r.pointer,
            (r.document_scroll && r.controls) || r.locate || r.pointer,
            r.text || r.locate || r.pointer,
            r.controls || r.locate || r.pointer,
            false,
        ];
        assert_eq!(
            snap["actionable_count"],
            expected.iter().filter(|&&v| v).count()
        );
        for (row, expose) in rows.iter().zip(expected) {
            assert_eq!(row.get("control_id").is_some(), expose);
            assert_eq!(row.get("actions").is_some(), expose);
            if expose {
                let actions = row["actions"].as_array().unwrap();
                assert!(!actions.contains(&json!("unknown")));
                assert_eq!(actions.contains(&json!("locate")), r.locate);
                assert_eq!(actions.contains(&json!("move_pointer")), r.pointer);
                assert_eq!(
                    actions.contains(&json!("fill_text")),
                    r.text && row["type"] == "textbox"
                );
                assert_eq!(
                    actions.contains(&json!("drag_slider")),
                    r.controls && row["type"] == "slider"
                );
            }
        }
        if snap["actionable_count"] == 0 {
            assert_eq!(snap["expires_in_ms"], 0);
        }
    }
}

#[test]
fn selection_cannot_switch_target_escalate_or_restart() {
    let queue = Queue::default();
    let target = sample();
    let other = Target::sample("chrome.exe", "另一个窗口");
    let journal = Journal::default();
    let check = |t: &Target, action| {
        queue.window(
            if t == &other {
                Some("123456789abcdef0")
            } else {
                None
            },
            action,
            None,
            &journal,
            &|| false,
        )
    };
    let group = crate::desktop::Selection::from(target.clone());
    assert!(check(&target, Action::Snapshot).is_err());
    let selected = WindowRights {
        screenshot: true,
        ..WindowRights::default()
    };
    assert!(queue.bind_window(&group, selected));
    assert!(!queue.bind_window(&group, WindowRights::SAMPLE));
    assert!(check(&other, Action::Screenshot).is_err());
    assert!(check(&target, Action::Snapshot).is_err());
    assert_eq!(queue.list()["jobs"], json!([]));
    queue.pause();
    assert_eq!(queue.window_rights(), selected);
    assert!(queue.close_window());
    assert!(!queue.window_rights().any());
    assert!(!queue.bind_window(&group, selected));
    assert!(check(&target, Action::Screenshot).is_err());
    let revoked = Queue::default();
    revoked.revoke();
    assert!(!revoked.bind_window(&group, selected));
}

#[test]
fn parse_only_recognizes_the_fixed_permission_set() {
    let old = json!({"inspect":true,"locate":true,"document_scroll":true,"request_screenshot":true,"request_window":true,"request_controls":true});
    assert!(serde_json::from_value::<WindowRights>(old).is_err());
    let mut s = json!(WindowRights::default());
    s["extra"] = json!(true);
    assert!(serde_json::from_value::<WindowRights>(s).is_err());
    assert!(serde_json::from_value::<WindowRights>(json!({"inspect":true})).is_err());
    let t = Target::sample("cmd.exe", "终端");
    let rights = WindowRights::SAMPLE.for_target(&t);
    assert!(!rights.inspect && !rights.locate && !rights.document_scroll && !rights.controls);
}
