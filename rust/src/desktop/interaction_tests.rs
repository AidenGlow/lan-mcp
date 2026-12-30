use super::*;

#[test]
fn consent_names_reject_ambiguous_or_invisible_controls() {
    for name in [
        "",
        " ",
        "前段\n隐藏动作",
        "选中」",
        "确定\u{202e}AA",
        "设置\u{200b}",
        "\u{061c}button",
        "a\u{2028}b",
        &"甲".repeat(27),
    ] {
        assert!(!allowed_name(name), "{name:?}");
    }
    assert!(allowed_name("刷新预览"));
    assert!(allowed_name(&"甲".repeat(26)));
    for app in [
        "cmd.exe",
        "pwsh.exe",
        "regedit.exe",
        "explorer.exe",
        "windowsterminal.exe",
        "lan-mcp.exe",
    ] {
        assert!(Target::sample(app, "demo").allow_interaction(true).is_err());
    }
    assert!(!eligible("app.exe", "ConsoleWindowClass"));
    assert!(!eligible("app.exe", "#32770"));
    assert!(eligible("notepad.exe", "Notepad"));
}

#[test]
fn consent_ids_expire_and_do_not_switch_target_or_operation() {
    let mut t = Target::fixture();
    t.allow_interaction(true).unwrap();
    let mut controls = Catalog {
        target: t.clone(),
        expires: Instant::now() + Duration::from_secs(30),
        entries: vec![],
    };
    let stamp = Stamp {
        runtime: vec![9, 4573, 903],
        role: "checkbox",
        name: "启用预览".into(),
        bounds: [10, 20, 90, 35],
        behavior: Behavior::Toggle(false),
    };
    let mut item = json!({});
    controls.offer(&mut item, stamp.clone()).unwrap();
    assert!(!item.to_string().contains("runtime"));
    assert_eq!(item["checked"], false);
    assert_eq!(item["actions"], json!(["click"]));
    let id = item["control_id"].as_str().unwrap();
    assert!(crate::jobs::valid_id(id));
    assert!(controls.offer(&mut json!({}), stamp).is_err());
    assert!(controls.find(&t, id, Action::Click).is_ok());
    assert!(
        controls
            .find(&t, id, Action::Scroll(Direction::Up))
            .is_err()
    );
    let mut other = t.clone();
    other.created = 1;
    assert!(controls.find(&other, id, Action::Click).is_err());
    other = t.clone();
    other.title.push('2');
    assert!(controls.find(&other, id, Action::Click).is_err());
    assert!(
        controls
            .find(&Target::fixture(), id, Action::Click)
            .is_err()
    );
    controls.expires = Instant::now();
    assert!(controls.find(&t, id, Action::Click).is_err());
    assert_eq!(Behavior::Vertical(0).actions(), &["down"]);
    assert_eq!(Behavior::Vertical(200).actions(), &["up", "down"]);
    assert_eq!(Behavior::Vertical(10000).actions(), &["up"]);
}

#[test]
fn rounding_is_only_for_large_scroll_documents_inside_the_window() {
    let rect = RECT {
        left: -970,
        top: 80,
        right: -30,
        bottom: 840,
    };
    let client = RECT {
        left: -963,
        top: 80,
        right: -36,
        bottom: 833,
    };
    let fits = |bounds, doc| inside_client(bounds, &rect, client, doc).is_some();
    assert!(fits([7, 143, 927, 610], false));
    assert!(fits([7, 143, 927, 611], true));
    assert!(!fits([7, 143, 927, 611], false));
    assert!(!fits([7, 143, 927, 612], true));
    assert!(!fits([6, 143, 927, 610], true));
    assert!(!fits([7, 734, 927, 20], true));
    assert!(!fits([7, 143, i32::MAX, 610], true));
    let exact = RECT {
        left: 0,
        top: 0,
        right: 900,
        bottom: 760,
    };
    assert!(inside_client([0, 0, 901, 760], &exact, exact, true).is_none());
}

#[test]
fn verification_reads_only_as_needed_and_stops_on_revocation() {
    use std::cell::Cell;
    let count = Cell::new(0);
    let eventual = verify_change(&|| false, || {
        count.set(count.get() + 1);
        Some(count.get() >= 2)
    });
    assert_eq!(eventual, Some(true));
    assert_eq!(count.get(), 2);
    assert_eq!(verify_change(&|| true, || panic!("撤销后不得复查")), None);
    assert_eq!(verify_change(&|| false, || None), None);
}

#[test]
fn direct_page_turn_requires_an_actual_document_and_supported_direction() {
    let mut binding = Binding {
        id: "0123456789abcdef".to_owned(),
        stamp: Stamp {
            runtime: vec![12, 34],
            role: "document",
            name: String::new(),
            bounds: [0, 0, 300, 450],
            behavior: Behavior::Vertical(0),
        },
        expires: Instant::now() + Duration::from_secs(10),
    };
    let down = Action::Scroll(Direction::Down);
    assert!(binding.document_turn(down));
    assert!(!binding.document_turn(Action::Scroll(Direction::Up)));
    assert!(!binding.document_turn(Action::Click));
    binding.stamp.role = "list";
    assert!(!binding.document_turn(down));
    binding.stamp.name = "document".to_owned();
    assert!(!binding.document_turn(down));
    binding.stamp.role = "document";
    binding.stamp.behavior = Behavior::Invoke;
    assert!(!binding.document_turn(down));
}
