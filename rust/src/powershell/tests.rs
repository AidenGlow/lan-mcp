use super::*;
use sha2::{Digest, Sha256};

#[test]
fn check_schemas_strict() {
    for name in COMMANDS {
        let check: Check = serde_json::from_value(json!(name)).unwrap();
        assert_eq!(serde_json::to_value(check).unwrap(), *name);
    }
    for invalid in [
        json!({"command":"Get-Date","path":"a.txt"}),
        json!({"command":"Get-Host","arguments":[]}),
        json!({"command":"Get-Date | Out-String"}),
        json!({"command":"Get-Content"}),
        json!({"command":"Measure-Object","path":"a.md","pattern":"foo"}),
        json!({"command":"Select-String","path":"x.txt"}),
        json!({"command":"Select-String","path":"x.txt","pattern":"one\ntwo"}),
        json!({"command":"Select-Object","path":"x.md","limit":60}),
        json!({"command":"Get-FileHash"}),
        json!({"command":"Compare-Object","path":"a.txt"}),
        json!({"command":"Get-FileHash","path":"a.txt","other_path":"b.txt"}),
    ] {
        assert!(
            !serde_json::from_value::<Request>(invalid.clone()).is_ok_and(|r| r.valid()),
            "{invalid}"
        );
    }
}
#[test]
fn ps_check_version_date_and_cancel() {
    assert!(
        execute(Check::Host, false, vec![], &|| true)
            .unwrap_err()
            .contains("取消")
    );
    let engine = execute(Check::Host, false, vec![], &|| false).unwrap();
    assert!(
        engine["version"]
            .as_str()
            .is_some_and(|v| v.starts_with("5.")),
        "{engine}"
    );
    assert_eq!(engine["edition"], "Desktop");
    let date = execute(Check::Date, false, vec![], &|| false).unwrap();
    assert!(date["iso8601"].as_str().is_some_and(|s| s.contains('T')));
    let mut_called = std::cell::Cell::new(false);
    assert!(
        execute(Check::Date, false, vec![], &|| mut_called.replace(true))
            .unwrap_err()
            .contains("停止")
    );
}

#[test]
fn ps_check_compare_uses_data_and_handles_empty_files() {
    assert_eq!(count_breaks(b"ab\r\nabc\nd\rd\r\n"), 4);
    let compare = |a: &str, b: &str| {
        execute(
            Check::Compare,
            false,
            format!("10\n\n{a}\0{b}").into_bytes(),
            &|| false,
        )
        .unwrap()
    };
    let first = compare("相同\r\n删除\n", "相同\n新增\r\n");
    assert_eq!(first["left_lines"], 2, "{first}");
    assert_eq!(first["right_lines"], 2);
    let diff = first["differences"].as_array().unwrap();
    assert_eq!(diff.len(), 2);
    assert!(diff.contains(&json!({"side":"path","text":"删除","clipped":false})));
    assert!(diff.contains(&json!({"side":"other_path","text":"新增","clipped":false})));
    let empty = compare("", "new");
    assert_eq!(empty["differences"][0]["text"], "new");
    let same = compare("\u{feff}正文\r\n", "正文\n");
    assert_eq!(same["differences"], json!([]));
}

#[test]
fn ps_check_hash_and_count() {
    let source = "\u{feff}hello 中文\r\nsecond line\r\n";
    let raw = source.as_bytes();
    let result = execute(Check::Hash, false, raw.to_vec(), &|| false).unwrap();
    assert_eq!(result["sha256"], format!("{:x}", Sha256::digest(raw)));
    assert_eq!(result["bytes"], raw.len());
    let stats = execute(Check::Measure, false, raw.to_vec(), &|| false).unwrap();
    assert_eq!(stats["lines"], 2, "{stats}");
    assert_eq!(stats["words"], 4);
    assert_eq!(stats["characters"], source.chars().count() - 1);
}
#[test]
fn ps_check_literal_input_and_tail() {
    let needle = r#"$(1+2) ; [a].* | '🚀'"#;
    let body = format!("\u{feff}首行\r\n{needle}\r\n同一段 {needle}\r\n末行\r\n");
    let hits = execute(
        Check::Find,
        false,
        format!("1\n{needle}\n{body}").into_bytes(),
        &|| false,
    )
    .unwrap();
    assert_eq!(
        hits["matches"],
        json!([{"line":2,"text":needle,"clipped":false}]),
        "{hits}"
    );
    assert_eq!(hits["more"], true);
    let lines = execute(
        Check::Lines,
        true,
        format!("2\n\n{body}").into_bytes(),
        &|| false,
    )
    .unwrap();
    assert_eq!(lines["firstLine"], 3, "{lines}");
    assert_eq!(lines["totalLines"], 4);
    assert_eq!(lines["lines"], json!([format!("同一段 {needle}"), "末行"]));
    let long = "x".repeat(511);
    let first = execute(
        Check::Lines,
        false,
        format!("1\n\n{long}🚀\n2").into_bytes(),
        &|| false,
    )
    .unwrap();
    assert_eq!(first["lines"], json!([long]));
    assert_eq!(first["clipped"], true);
}
