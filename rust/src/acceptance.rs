use super::*;
use serde_json::{Value, json};
use tools::Call;
#[test]
fn manifest_and_input_boundaries() {
    let tools = tools::inventory();
    let tools = tools.as_array().unwrap();
    assert_eq!(tools.len(), 30);
    let mut names = std::collections::BTreeSet::new();
    for tool in tools {
        assert!(names.insert(tool["name"].as_str().unwrap()));
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        for prop in tool["inputSchema"]["required"].as_array().unwrap() {
            assert!(
                tool["inputSchema"]["properties"]
                    .get(prop.as_str().unwrap())
                    .is_some()
            )
        }
    }
    for (name, args) in [
        ("SharedWindows", json!({"all":true})),
        ("OpenApp", json!({"app":"cmd"})),
        ("OpenApp", json!({"app":"notepad","args":"other"})),
        ("OpenApp", json!({"app":"calculator","path":"x"})),
        (
            "FillText",
            json!({"control_id":"1234567890abcdef","text":"x\n"}),
        ),
        (
            "FillText",
            json!({"control_id":"1234567890abcdef","text":"title","submit":true}),
        ),
        (
            "DragSlider",
            json!({"control_id":"1234567890abcdef","percent":101}),
        ),
        (
            "DragSlider",
            json!({"control_id":"1234567890abcdef","percent":0.7}),
        ),
        ("MovePointer", json!({"x":30,"y":40})),
        (
            "MovePointer",
            json!({"control_id":"1234567890abcdef","button":"left"}),
        ),
        ("Window", json!({"action":"activate","window_id":"bad"})),
        ("Window", json!({"action":"activate","pid":1})),
        ("Screenshot", json!({"window_id":"invalid"})),
        ("Snapshot", json!({"window_id":"1"})),
        ("Window", json!({"action":"close"})),
        ("Window", json!({"action":"restore","id":234})),
        ("Screenshot", json!({"hwnd":1})),
        ("Snapshot", json!({"all":true})),
        ("Click", json!({"x":54,"y":22})),
        ("Click", json!({"control_id":"1234567890abcdef","hwnd":18})),
        (
            "Click",
            json!({"control_id":"1234567890abcdef","text":"hello"}),
        ),
        ("Click", json!({"control_id":"../path"})),
        ("Click", json!({"control_id":"ABCDE0123456789F"})),
        (
            "Scroll",
            json!({"control_id":"1234567890abcdef","direction":"all"}),
        ),
        (
            "Scroll",
            json!({"control_id":"1234567890abcdef","direction":"down","count":8}),
        ),
        ("Locate", json!({"x":0,"y":0})),
        (
            "Locate",
            json!({"control_id":"1234567890abcdef","duration":100}),
        ),
        ("Locate", json!({"control_id":"bad"})),
        (
            "AdjustSlider",
            json!({"control_id":"1234567890abcdef","value":1.5}),
        ),
        (
            "AdjustSlider",
            json!({"control_id":"1234567890abcdef","value":-1000001}),
        ),
        (
            "AdjustSlider",
            json!({"control_id":"1234567890abcdef","value":"80"}),
        ),
        (
            "FillSearch",
            json!({"control_id":"1234567890abcdef","text":"演示\n"}),
        ),
        (
            "FillSearch",
            json!({"control_id":"1234567890abcdef","text":"无效;参数"}),
        ),
        (
            "FillSearch",
            json!({"control_id":"1234567890abcdef","text":"测试","submit":true}),
        ),
        (
            "FillSearch",
            json!({"control_id":"1234567890abcdef","text":"汉".repeat(25)}),
        ),
        (
            "FillSearch",
            json!({"control_id":"1234567890abcdef","text":""}),
        ),
        ("CommandList", json!({"window_read_seconds":600})),
        (
            "CommandList",
            json!({"window_permissions":{"inspect":true}}),
        ),
        ("Snapshot", json!({"window_direct":["Snapshot"]})),
        (
            "Scroll",
            json!({"control_id":"1234567890abcdef","direction":"down","type":"document"}),
        ),
        ("Snapshot", json!({"inspection":true})),
        ("Type", json!({"text":"hello"})),
        ("Cmd", json!({"command":"ver"})),
        ("Screenshot", json!({"target":"screen"})),
        ("CommandJobs", json!({"id":2})),
        (
            "CommandStart",
            json!({"tool":"Shell","input":{"code":"whoami"}}),
        ),
        (
            "CommandStart",
            json!({"tool":"PowerShell","input":{"command":"Get-Host","args":[]}}),
        ),
        (
            "CommandStart",
            json!({"tool":"ProjectStats","input":{"all":true}}),
        ),
        (
            "CommandStart",
            json!({"tool":"ProjectStats","input":{},"script":"test"}),
        ),
        (
            "CommandStart",
            json!({"tool":"FileSearch","input":{"query":"a","offset":-1}}),
        ),
        ("CommandCancel", json!({"task_id":"not-valid"})),
        (
            "CommandResult",
            json!({"task_id":"a".repeat(16),"limit":100}),
        ),
        ("FileRestore", json!({"path":"a.md","version":1})),
        (
            "FileRestore",
            json!({"path":"a.md","version":1,"sha256":"anything"}),
        ),
        ("FileHistory", json!({"path":"a.md","limit":0})),
        ("FileDiff", json!({"path":"a.md","version":0})),
        ("Setup", json!({})),
        ("InstallServer", json!({})),
        ("ConnectionStatus", json!({"host":"10.0.0.2"})),
    ] {
        let input = json!({"name":name,"arguments":args});
        assert!(Call::parse(input.clone()).is_err(), "{input}");
    }
    let unsafe_grant: tools::Grant =
        serde_json::from_value(json!({"ssh":true,"window":true,"hostname":false,"files":"off"}))
            .unwrap();
    assert!(!unsafe_grant.any())
}
#[test]
fn mcp_picture_is_a_distinct_image_and_never_text_duplicated() {
    let req = json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"CommandResult","arguments":{"task_id":"0123456789abcdef"}}});
    let operation = desktop::Action::Screenshot.label();
    let raw = desktop::encode(&[255, 0, 0, 0, 0, 0, 255, 0], 1, 2, &|| false).unwrap();
    let image = raw["png_base64"].as_str().unwrap();
    assert!(!desktop::valid_picture(
        image,
        &json!({"width":2,"height":2})
    ));
    let malformed=mcp::respond(req.clone(),&|_|Ok(json!({"state":"completed","operation":operation,"result":{"width":1,"png_base64":"UE5H"}}))).unwrap();
    assert_eq!(malformed["result"]["isError"], true);
    let resp = mcp::respond(req, &|_| {
        Ok(json!({"state":"completed","operation":operation,"result":raw}))
    })
    .unwrap();
    let parts = &resp["result"]["content"];
    assert_eq!(parts[0]["type"], "text");
    assert!(!parts[0]["text"].as_str().unwrap().contains(image));
    let meta: Value = serde_json::from_str(parts[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(meta["result"]["width"], 1);
    assert_eq!(
        parts[1],
        json!({"type":"image","mimeType":"image/png","data":image})
    );
}
