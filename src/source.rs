use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;
pub type Sources = BTreeMap<String, String>;

// Only in-memory snapshots, never interpret model input as a path or command.
pub fn search(files: &Sources, args: &Value) -> Result<Value> {
    let q = args["q"].as_str().unwrap_or("");
    let path = args["path"].as_str().unwrap_or("");
    let start = args["start"].as_u64().unwrap_or(1);
    ensure!(
        q.len() <= 160 && path.len() <= 512 && start >= 1 && (!path.is_empty() || !q.is_empty()),
        "empty query"
    );
    let mut hits = vec![];
    let mut remaining = 11500usize;
    for (file, body) in files {
        if !file.contains(path) {
            continue;
        }
        for (i, line) in body.lines().enumerate() {
            if i + 1 < start as usize || !line.contains(q) {
                continue;
            }
            let hit = format!(
                "{}:{} {}",
                file,
                i + 1,
                line.chars().take(400).collect::<String>()
            );
            if hit.len() > remaining || hits.len() >= 100 {
                return Ok(json!({"lines":hits,"truncated":true}));
            }
            remaining -= hit.len();
            hits.push(hit);
        }
    }
    Ok(json!({"lines":hits,"truncated":false}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_snapshot_lines_are_searchable() -> Result<()> {
        let files = Sources::from([("repo/x.rs".into(), "abc\nabc2".into())]);
        let hits = search(&files, &json!({"q":"abc","path":"repo/","start":2}))?;
        assert_eq!(hits["lines"], json!(["repo/x.rs:2 abc2"]));
        assert_eq!(
            search(&files, &json!({"path":"../../etc/passwd"}))?["lines"],
            json!([])
        );
        assert!(search(&files, &json!({})).is_err());
        Ok(())
    }
    #[test]
    fn bounded_results() -> Result<()> {
        let files = Sources::from([("repo/test.rs".into(), "repeat\n".repeat(101))]);
        let hits = search(&files, &json!({"q":"repeat"}))?;
        assert_eq!(hits["lines"].as_array().unwrap().len(), 100);
        assert_eq!(hits["truncated"], true);
        Ok(())
    }
}
