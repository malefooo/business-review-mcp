//! Exercise the installed stdio protocol shape without an account or model.
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
fn exposes_only_coordinator_tools_and_validates_inputs() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("test.toml");
    std::fs::write(
        &path,
        format!(
            r#"[workspace]
root = '{}'
state_dir = '{}'
[model]
provider = "openai-compatible"
base_url = "http://127.0.0.1:1"
model = "mock"
"#,
            temp.path().display(),
            temp.path().display()
        ),
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_business-review-mcp"))
        .arg("mcp")
        .current_dir(temp.path())
        .env("BRM_CONFIG", path)
        .env_remove("CODEX_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut send = |id: u32, method: &str, params: Value| {
        let mut msg = json!({"jsonrpc":"2.0","method":method,"params":params});
        if id != 0 {
            msg["id"] = json!(id);
        }
        writeln!(stdin, "{msg}").unwrap();
        if id == 0 {
            return Value::Null;
        }
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        let result: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(result["id"], id);
        result
    };
    send(
        1,
        "initialize",
        json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}),
    );
    send(0, "notifications/initialized", json!({}));
    let list = send(2, "tools/list", json!({}));
    let names = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "business_evaluate",
            "business_correct",
            "business_validate",
            "business_metrics",
            "business_flow",
            "business_review",
            "business_recheck",
            "business_list",
            "business_verify",
            "business_compare"
        ]
    );
    let result = send(
        3,
        "tools/call",
        json!({"name":"business_list","arguments":{}}),
    );
    assert!(result["result"]["structuredContent"]["runs"].is_array());
    for (i,(tool,arguments)) in [
        ("business_flow",json!({"request":"test","plan":{"P1":"spoiler"}})),
        ("business_review",json!({"request":"test","repos":{"repo":{"paths":["src"],"commit":"HEAD"}}})),
        ("business_review",json!({"request":"test","repos":{"repo":{"paths":["../x"],"commit":"a".repeat(40)}}})),
        ("business_review",json!({"request":"test","repos":{"repo":{"paths":["src"],"commit":"a".repeat(40)}},"plan":{}})),
        ("business_flow",json!({"request":"test","repos":{"repo":{"paths":["src"],"commit":"a".repeat(40)}},"catalog":"../x"})),
        ("business_recheck",json!({"run_id":"sample","catalog":"trial"})),
        ("business_list",json!({"run_id":"../../other"})),
        ("business_recheck",json!({"run_id":"."})),
        ("business_verify",json!({"run_id":"/etc"})),
        ("business_compare",json!({"from":1})),
        ("business_evaluate",json!({"cases":{}})),
        ("business_correct",json!({"run_id":"../x"})),
        ("business_validate",json!({"run_id":"sample"})),
        ("business_metrics",json!({"run_ids":[]})),
        ("read_materials",json!({})),
        ("read_source",json!({})),
    ].into_iter().enumerate(){
        let res=send(4+i as u32,"tools/call",json!({"name":tool,"arguments":arguments}));
        assert!(res["error"].is_object(),"{res}");
    }
    drop(stdin);
    assert!(child.wait().unwrap().success());
}
