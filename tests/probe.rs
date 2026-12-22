#![cfg(feature = "codex")]
//! Real subprocess and real stdio protocol, without an authenticated Codex run.
use serde_json::Value;
use std::process::Command;

#[test]
fn six_roles_in_fresh_namespaces() {
    let output = Command::new(env!("CARGO_BIN_EXE_business-review-mcp"))
        .arg("probe")
        .env_remove("CODEX_HOME")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let rows = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 6);
    for (role, row) in ["I", "F", "B", "C", "R1", "R2"].into_iter().zip(rows) {
        assert_eq!(row["role"], role);
        assert_eq!(row["spoof_denied"], true);
        assert_eq!(row["tools"], serde_json::json!(["read_materials"]));
        assert_eq!(
            row["allowed"].as_array().unwrap().len(),
            if role == "R2" { 3 } else { 1 }
        );
        assert_eq!(
            row["denied"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("plan")),
            role != "R2"
        );
    }
}
