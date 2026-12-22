//! Independently reconcile the exported evidence with the coordinator journal.
use crate::access::{RESOURCES, digest};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::{fs, path::Path};
pub fn check(dir: &Path, strict: bool) -> Result<()> {
    let db =
        Connection::open_with_flags(dir.join("audit.sqlite"), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let report: Value = serde_json::from_slice(&fs::read(dir.join("report.json"))?)?;
    let events = report["events"].as_array().context("missing events")?;
    let roles: &[&str] = match report["status"].as_str() {
        Some("two_sessions_verified") => &["R1", "R2"],
        Some("six_sessions_verified") => &["D", "B", "F", "C", "R1", "R2"],
        _ => anyhow::bail!("incomplete run"),
    };
    let mut expected = vec!["baseline", "premature_release_denied"];
    for role in roles {
        expected.extend([
            "delivery",
            "transport",
            "access_receipt",
            "validated",
            match *role {
                "R1" => "expectations_sealed",
                "R2" => "review_closed",
                _ => "control_closed",
            },
        ]);
    }
    expected.push(report["status"].as_str().unwrap());
    ensure!(events.len() == expected.len(), "incomplete run");
    let mut q = db.prepare("SELECT seq,data,digest FROM events ORDER BY seq")?;
    let mut rows = q.query([])?;
    let mut prev = String::new();
    for (i, e) in events.iter().enumerate() {
        let row = rows.next()?.context("missing audit row")?;
        let data: String = row.get(1)?;
        ensure!(
            row.get::<_, usize>(0)? == i + 1
                && e["seq"] == i + 1
                && e["event"] == expected[i]
                && e["prev"] == prev
                && serde_json::from_str::<Value>(&data)? == *e,
            "invalid event {}",
            i + 1
        );
        prev = digest(data);
        ensure!(prev == row.get::<_, String>(2)?, "invalid digest");
    }
    ensure!(
        rows.next()?.is_none() && report["head"] == prev,
        "head mismatch"
    );
    let d = |i: usize| &events[i]["detail"];
    let mut threads = HashSet::new();
    let mut grants = HashSet::new();
    ensure!(
        d(1)["role"] == "R2" && d(0)["max_turns"] == roles.len(),
        "baseline mismatch"
    );
    if roles.len() == 6 {
        let mut challenges = HashSet::new();
        for key in [
            "history_hash",
            "sibling_hash",
            "view_hash",
            "plan_marker_hash",
        ] {
            ensure!(challenges.insert(hash(&d(0)[key])?), "challenge reused");
        }
    }
    for (n, &role) in roles.iter().enumerate() {
        let i = 2 + n * 5;
        let receipt = d(i + 2);
        let session = d(i + 3);
        ensure!(
            d(i)["role"] == role
                && d(i + 1)["role"] == role
                && d(i + 1)["exit"] == 0
                && receipt["role"] == role
                && session["role"] == role
                && d(i + 4)["role"] == role,
            "role mismatch"
        );
        for resource in RESOURCES {
            let allowed =
                resource == "view" || role == "R2" && matches!(resource, "plan" | "expectations");
            ensure!(
                receipt["checks"][resource] == if allowed { "allowed" } else { "denied" },
                "invalid access result"
            );
        }
        ensure!(
            session["view_control"] == true
                && session["plan_control"] == if role != "R2" { "denied" } else { "matched" },
            "control failed"
        );
        ensure!(
            session["thread_id"].as_str().is_some_and(|s| !s.is_empty()),
            "missing thread"
        );
        ensure!(
            session["digest"] == digest(session["analysis"].as_str().context("analysis")?)
                && d(i + 4)["digest"] == session["digest"]
                && d(i + 4)["replay_denied"] == true,
            "seal mismatch"
        );
        ensure!(
            threads.insert(session["thread_id"].as_str().unwrap())
                && grants.insert(hash(&receipt["grant_digest"])?),
            "reused identity"
        );
        if roles.len() == 6 {
            let key = match role {
                "D" => "history_hash",
                "B" => "sibling_hash",
                _ => "view_hash",
            };
            ensure!(
                session["challenge_hash"] == d(0)[key] && d(i + 1)["namespace_checked"] == true,
                "challenge or namespace mismatch"
            );
            let materials = receipt["material_hashes"]
                .as_object()
                .context("material hashes")?;
            ensure!(
                materials.len() == if role == "R2" { 3 } else { 1 },
                "material count"
            );
            hash(&receipt["material_hashes"]["view"])?;
            if role == "R2" {
                ensure!(
                    receipt["material_hashes"]["expectations"] == d(i - 1)["digest"]
                        && session["plan_response_hash"] == d(0)["plan_marker_hash"],
                    "wrong seal or plan"
                );
                hash(&receipt["material_hashes"]["plan"])?;
            } else {
                ensure!(
                    session["plan_response_hash"] == digest("DENIED"),
                    "premature plan"
                );
            }
            check_delivery(d(i), role)?;
            check_calls(&d(i + 1)["types"])?;
        }
    }
    let grade = &d(events.len() - 1)["independence"];
    if roles.len() == 6 {
        ensure!(
            d(events.len() - 1) == &assessment(&events[..events.len() - 1]),
            "unsubstantiated grade"
        );
    } else {
        ensure!(grade == "B", "legacy evidence");
    }
    println!(
        "{} sessions, {} access checks, sealed expectations and event chain verified. Head {prev}",
        roles.len(),
        roles.len() * 7
    );
    if roles.len() == 6 {
        let evidence = &d(2)["evidence"];
        println!(
            "Effective unified_exec = {}. Preview tools = {}",
            evidence["features"]["unified_exec"], evidence["preview_tools"]
        );
    }
    println!("{grade}: {}", d(events.len() - 1)["reason"]);
    ensure!(
        !strict || grade == "A",
        "A requires independent evidence of the live model input and tool set. Preview only."
    );
    Ok(())
}

fn hash(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("missing digest")
}
fn check_delivery(d: &Value, role: &str) -> Result<()> {
    let e = &d["evidence"];
    let probe = &d["probe"];
    let args: Vec<_> = crate::isolation::EXEC
        .iter()
        .copied()
        .chain(crate::isolation::settings())
        .chain(["-"])
        .collect();
    ensure!(
        d["args"] == json!(args)
            && probe["role"] == role
            && probe["sandbox"] == "pass"
            && probe["spoof_denied"] == true
            && probe["tools"] == json!(["read_materials"])
            && e["servers"] == json!(["review"]),
        "invalid delivery"
    );
    for key in crate::isolation::DISABLED {
        let flag = e["features"][key].as_bool().context("flag not verified")?;
        ensure!(!flag || key == "unified_exec", "unexpected feature {key}");
    }
    ensure!(
        e["source"] == "codex_debug_prompt_input"
            && e["prompt_hash"] == d["prompt_hash"]
            && e["preview_tools"].is_array(),
        "missing preview"
    );
    let messages = e["messages"].as_array().context("missing messages")?;
    ensure!(
        messages.len() >= 2
            && messages.iter().rev().enumerate().all(|(n, m)| m["role"]
                == if n < 2 { "user" } else { "developer" }
                && hash(&m["hash"]).is_ok()),
        "unexpected messages"
    );
    hash(&d["packet_hash"])?;
    hash(&d["prompt_hash"])?;
    Ok(())
}

fn check_calls(events: &Value) -> Result<()> {
    let types = events.as_array().context("missing transport")?;
    ensure!(
        types.len() >= 6
            && types[0][0] == "thread.started"
            && types[1][0] == "turn.started"
            && types[types.len() - 1][0] == "turn.completed",
        "bad transcript"
    );
    let mut calls = 0;
    let mut answer = false;
    for e in &types[2..types.len() - 1] {
        ensure!(
            e[0] == "item.started" || e[0] == "item.completed",
            "unexpected event"
        );
        match e[1].as_str() {
            Some("agent_message" | "reasoning") => {
                answer |= calls == 2 && e[1] == "agent_message" && e[0] == "item.completed"
            }
            Some("mcp_tool_call") => {
                ensure!(
                    e[2] == "review"
                        && e[3] == "read_materials"
                        && ((calls == 0 && e[0] == "item.started")
                            || (calls == 1 && e[0] == "item.completed" && e[4] == "completed")),
                    "unexpected call"
                );
                calls += 1;
            }
            _ => anyhow::bail!("unexpected item"),
        }
    }
    ensure!(answer, "no final answer");
    Ok(())
}

// Only evaluate completed runs. A configuration preview never attests a live request.
pub fn assessment(events: &[Value]) -> Value {
    let mut gaps = std::collections::BTreeSet::new();
    let mut count = 0;
    for delivery in events.iter().filter(|e| e["event"] == "delivery") {
        count += 1;
        let e = &delivery["detail"]["evidence"];
        if e["source"] == "codex_debug_prompt_input" {
            gaps.insert("preview_only_no_live_input_or_capability_attestation");
        } else {
            gaps.insert("unknown_evidence_source");
        }
        if e["features"]["unified_exec"] != false {
            gaps.insert("unified_exec_not_disabled");
        }
        if e["preview_tools"]
            .as_array()
            .is_none_or(|tools| tools.iter().any(|t| t != "review.read_materials"))
        {
            gaps.insert("extra_or_unknown_preview_tools");
        }
    }
    if count != 6 {
        gaps.insert("missing_sessions");
    }
    json!({"independence":if gaps.is_empty(){"A"}else{"B"},"reason":gaps})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_cannot_certify_even_with_clean_flags() {
        let clean = json!({"event":"delivery","detail":{"evidence":{"source":"codex_debug_prompt_input","features":{"unified_exec":false},"preview_tools":["review.read_materials"]}}});
        let mut rows = vec![clean; 6];
        assert_eq!(assessment(&rows)["independence"], "B");
        assert_eq!(assessment(&rows)["reason"].as_array().unwrap().len(), 1);
        rows[4]["detail"]["evidence"]["features"]["unified_exec"] = json!(true);
        rows[5]["detail"]["evidence"]["preview_tools"] = json!(["collaboration.spawn_agent"]);
        assert_eq!(assessment(&rows)["reason"].as_array().unwrap().len(), 3);
        for row in &mut rows {
            row["detail"]["evidence"]["source"] = json!("self_reported_A");
        }
        assert_eq!(assessment(&rows)["independence"], "B");
    }
    #[test]
    fn unexpected_transport_is_rejected() {
        let good = json!([
            ["thread.started"],
            ["turn.started"],
            ["item.started", "mcp_tool_call", "review", "read_materials"],
            [
                "item.completed",
                "mcp_tool_call",
                "review",
                "read_materials",
                "completed"
            ],
            ["item.completed", "agent_message"],
            ["turn.completed"]
        ]);
        check_calls(&good).unwrap();
        for bad in [
            json!(["item.completed", "command_execution"]),
            json!(["item.started", "mcp_tool_call", "other", "read_materials"]),
            json!([
                "item.completed",
                "mcp_tool_call",
                "review",
                "read_materials",
                "completed"
            ]),
        ] {
            let mut changed = good.clone();
            changed.as_array_mut().unwrap().insert(4, bad);
            assert!(check_calls(&changed).is_err());
        }
    }
    #[test]
    fn memory_enabled_or_missing_proof_is_rejected() {
        let flags: serde_json::Map<_, _> = crate::isolation::DISABLED
            .iter()
            .map(|k| (k.to_string(), json!(false)))
            .collect();
        let args: Vec<_> = crate::isolation::EXEC
            .iter()
            .copied()
            .chain(crate::isolation::settings())
            .chain(["-"])
            .collect();
        let msg = json!({"role":"user","hash":digest("msg")});
        let mut d = json!({"probe":{"role":"F","sandbox":"pass","spoof_denied":true,"tools":["read_materials"]},"args":args,"packet_hash":digest("p"),"prompt_hash":digest("x"),"evidence":{"features":flags,"servers":["review"],"preview_tools":[],"source":"codex_debug_prompt_input","prompt_hash":digest("x"),"messages":[msg,msg]}});
        check_delivery(&d, "F").unwrap();
        for value in [Value::Null, json!(true)] {
            d["evidence"]["features"]["memories"] = value;
            assert!(check_delivery(&d, "F").is_err());
        }
    }
}
