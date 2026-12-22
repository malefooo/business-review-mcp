use serde_json::json;
use std::{fs, process::Command};

#[test]
fn reject_untrusted_inputs_before_starting_any_session() {
    let temp = tempfile::tempdir().unwrap();
    let new = temp.path().join("out");
    let file = temp.path().join("request.json");
    fs::write(
        &file,
        json!({"request":"test","repos":{"../ignored":{"commit":"0".repeat(40),"paths":["src"]}}})
            .to_string(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_business-review-mcp"))
        .arg("review")
        .arg(&file)
        .arg(&new)
        .env_remove("CODEX_HOME")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid repo"));
    assert!(!new.join("report.json").exists());
}
#[test]
fn recheck_incomplete_review_is_not_allowed() {
    let temp = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_business-review-mcp"))
        .arg("verify-review")
        .arg(temp.path())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(!temp.path().join("report.json").exists());
}
