//! Frozen, item-level plan benchmarks. Model sessions only see role projections.
use crate::{
    access::{Role, Vault, digest, nonce},
    business::Run,
    public::{dir, read, valid_id},
};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
    process::Stdio,
};
mod metrics;
type Map<T> = BTreeMap<String, T>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    group: String,
    request: String,
    material: String,
    plan: Map<String>,
    rubric: Map<Check>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    bad: bool,
    criterion: String,
}
pub fn schema() -> Value {
    let text = json!({"type":"string","minLength":1});
    let check = json!({"type":"object","additionalProperties":false,"required":["bad","criterion"],"properties":{"bad":{"type":"boolean"},"criterion":text}});
    let case = json!({"type":"object","additionalProperties":false,"required":["group","request","material","plan","rubric"],"properties":{"group":text,"request":text,"material":text,"plan":{"type":"object","additionalProperties":text},"rubric":{"type":"object","additionalProperties":check}}});
    json!({"type":"object","additionalProperties":case,"minProperties":1,"description":"Case IDs map to group, request, pre-change material, plan keyed by edit IDs, hidden rubric using the same IDs with bad boolean and criterion."})
}
fn cases(v: &Value) -> Result<Map<Case>> {
    ensure!(v.to_string().len() <= 120_000, "split into smaller batches");
    let data: Map<Case> = serde_json::from_value(v.clone())?;
    ensure!(!data.is_empty(), "empty suite");
    for (id, c) in &data {
        ensure!(
            valid_id(id)
                && !c.request.trim().is_empty()
                && !c.material.trim().is_empty()
                && !c.group.trim().is_empty(),
            "invalid case"
        );
        ensure!(
            !c.plan.is_empty()
                && c.plan.keys().eq(c.rubric.keys())
                && c.plan.iter().all(|(k, v)| valid_id(k)
                    && !v.trim().is_empty()
                    && !c.rubric[k].criterion.trim().is_empty()),
            "one labeled criterion per edit required"
        );
    }
    Ok(data)
}
const STAGES: [&str; 3] = ["evaluate", "correct", "validate"];
fn save(p: &Path, v: &Value) -> Result<()> {
    let tmp = p.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(v)?)?;
    fs::rename(tmp, p)?;
    Ok(())
}
fn stage(id: &str) -> Result<usize> {
    ensure!(id.starts_with("eval-"), "expected evaluation ID");
    let p = dir(id)?;
    Ok(STAGES
        .iter()
        .take_while(|s| p.join(s).join("seal.json").is_file())
        .count())
}
pub fn status(id: &str) -> Result<Value> {
    let n = stage(id)?;
    let path = dir(id)?;
    let mut state = ["created", "evaluated", "corrected", "validated"][n];
    let mut active = None;
    if let Some(s) = STAGES.get(n) {
        let step = path.join(s);
        if step.exists() {
            active = Some(*s);
            state = if crate::config::active(&step) {
                "running"
            } else {
                "incomplete"
            };
        }
    }
    Ok(json!({"run_id":id,"status":state,"stage":active,"directory":path.canonicalize()?}))
}
pub fn dispatch(name: &str, a: Value) -> Result<Value> {
    if name == "business_metrics" {
        return metrics::aggregate(serde_json::from_value(a["run_ids"].clone())?);
    }
    crate::config::ready()?;
    let step = name.strip_prefix("business_").context("tool")?;
    let id = if step == "evaluate" {
        cases(&a["cases"])?;
        let id = format!("eval-{}", &nonce()?[4..20]);
        let p = Path::new(".runs").join(&id);
        crate::config::mkdir(&p)?;
        save(&p.join("cases.json"), &a["cases"])?;
        save(
            &p.join("baseline.json"),
            &json!({"cases":digest(a["cases"].to_string()),"config_id":crate::config::identity(),"engine":digest(fs::read(crate::config::executable()?)?)}),
        )?;
        id
    } else {
        a["run_id"].as_str().context("missing run_id")?.to_owned()
    };
    let n = stage(&id)?;
    ensure!(
        STAGES.get(n) == Some(&step),
        "out of order or already complete"
    );
    let root = dir(&id)?;
    let baseline = read(&root.join("baseline.json"))?;
    ensure!(
        baseline["config_id"].as_str().unwrap_or("codex") == crate::config::identity(),
        "model or workspace changed"
    );
    let path = root.join(step);
    fs::create_dir(&path).context("stage already submitted")?;
    let log = fs::File::create_new(path.join("job.log"))?;
    let mut cmd = crate::config::worker(&path)?;
    let mut child = crate::config::detach(cmd.args(["eval-job", &id, step]))
        .stdin(Stdio::null())
        .stderr(log.try_clone()?)
        .stdout(log)
        .spawn()?;
    save(&path.join("pid.json"), &json!(child.id()))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(json!({"run_id":id,"status":"submitted","stage":step,"poll":"business_metrics"}))
}
fn roles(step: &str) -> &'static [Role] {
    match step {
        "evaluate" => &[Role::R1, Role::R2, Role::C],
        "correct" => &[Role::D],
        "validate" => &[Role::I],
        _ => &[],
    }
}
fn seal(root: &Path, step: &str, used: &mut HashSet<String>) -> Result<Value> {
    let path = root.join(step);
    let mut hashes = json!({});
    for role in roles(step) {
        let file = path.join(format!("{role:?}.json"));
        let record = read(&file)?;
        let session = &record["session"];
        ensure!(
            session["role"] == json!(role)
                && used.insert(session["thread_id"].as_str().context("thread")?.into()),
            "duplicate or wrong role"
        );
        ensure!(
            (if session["backend"] == "api" {
                record["probe"]["isolation"] == "role_messages"
                    && session["config_id"] == read(&root.join("baseline.json"))?["config_id"]
            } else {
                record["probe"]["sandbox"] == "pass"
            }) && record["receipts"][0]["checks"]["plan"]
                == if *role == Role::R2 {
                    "allowed"
                } else {
                    "denied"
                },
            "permission mismatch"
        );
        hashes[format!("{role:?}")] = json!(digest(fs::read(file)?));
    }
    let prev = match step {
        "evaluate" => "baseline.json",
        "correct" => "evaluate/seal.json",
        _ => "correct/seal.json",
    };
    Ok(
        json!({"sessions":hashes,"output":digest(fs::read(path.join("output.json"))?),"previous":digest(fs::read(root.join(prev))?)}),
    )
}
fn load(root: &Path, n: usize, used: &mut HashSet<String>) -> Result<Map<Case>> {
    let data = read(&root.join("cases.json"))?;
    ensure!(
        read(&root.join("baseline.json"))?["cases"] == digest(data.to_string()),
        "benchmark drift"
    );
    for s in &STAGES[..n] {
        ensure!(
            read(&root.join(s).join("seal.json"))? == seal(root, s, used)?,
            "stage drift"
        );
    }
    cases(&data)
}
fn matrix(text: &str, data: &Map<Case>, fix: bool) -> Result<Value> {
    let rows: Value = serde_json::from_str(text)?;
    ensure!(
        rows.as_object().is_some_and(|o| o.len() == data.len()),
        "case count"
    );
    for (id, c) in data {
        ensure!(
            rows[id]
                .as_object()
                .is_some_and(|o| o.len() == c.plan.len()),
            "case {id} coverage"
        );
        for k in c.plan.keys() {
            let v = &rows[id][k];
            let nonempty = |s: &Value| s.as_str().is_some_and(|s| !s.trim().is_empty());
            ensure!(
                if fix {
                    nonempty(v)
                } else {
                    v.as_array()
                        .is_some_and(|a| a.len() == 2 && a[0].is_boolean() && nonempty(&a[1]))
                },
                "invalid {id}/{k}"
            );
        }
    }
    Ok(rows)
}
async fn execute(root: &Path, step: &str, n: usize) -> Result<()> {
    let parents: HashSet<String> = ["CODEX_THREAD_ID", "CODEX_SESSION_ID"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .collect();
    let mut used = parents.clone();
    let data = load(root, n, &mut used)?;
    let before = used.clone();
    let mut request = json!({});
    let mut plan = json!({});
    let mut rubric = json!({});
    let mut sources = json!({});
    for (id, c) in &data {
        request[id] = json!(c.request);
        plan[id] = json!(c.plan);
        sources[format!("case/{id}")] = json!(c.material);
        for (key, r) in &c.rubric {
            rubric[id][key] = json!(r.criterion)
        }
    }
    let sources_dir = tempfile::tempdir()?;
    save(&sources_dir.path().join("sources.json"), &sources)?;
    let mut run = Run {
        root,
        used,
        sources: sources_dir,
        assessment: true,
        base: format!(
            "独立案例需求 {request}。用 read_source 的 path=case/ 读取全部案例材料，必要时按 case/案例ID 分开查。案例彼此独立。"
        ),
    };
    let path = root.join(step);
    let v = &mut Vault::new()?;
    let format = r#"analysis 写成 JSON 字符串，外键是原案例ID，内键是该案例的全部原修改编号，值为 [布尔值,"中文具体理由，限定60字"]，例如 {"X":{"a":[false,"依据"]}}。禁止添加键。"#;
    let result = match step {
        "evaluate" => {
            run.session(
                v,
                Role::R1,
                &path,
                "",
                None,
                "每个案例单独推演业务流程和失败反例，封存必要验收条件，不能假定方案。每例限180字。",
            )
            .await?;
            let answer=run.session(v,Role::R2,&path,"",Some(&plan.to_string()),&format!("逐条独立判断候选方案。true 表示本条有具体错误、遗漏或多改，false 表示未发现确定错误。不得把其他条目的错误重复计入本条。{format}")).await?;
            let findings = matrix(&answer, &data, false)?;
            let view = json!({"candidate":plan,"findings":findings,"criteria":rubric});
            let grade=run.session(&mut Vault::new()?,Role::C,&path,&view.to_string(),None,&format!("独立裁定每条报告是否准确命中预设缺陷。仅在原项违反对应标准且报告明确指出同一个业务问题时填true。只提资料不足、理由错误、没有报告或原项正确都填false。{format}")).await?;
            json!({"findings":findings,"matches":matrix(&grade,&data,false)?})
        }
        "correct" => {
            let evaluation = read(&root.join("evaluate/output.json"))?;
            let view = json!({"candidate":plan,"findings":evaluation["findings"]});
            let fix=run.session(v,Role::D,&path,&view.to_string(),None,r#"作为开发者复核评审意见，修订方案，拒绝误报，保留正确行为。禁止改代码。analysis 为 JSON 字符串，外键为案例ID，内键为全部原修改编号，值是修订后的方案原文字符串，每条不超过110字。保持所有编号，不要额外字段。"#).await?;
            matrix(&fix, &data, true)?
        }
        "validate" => {
            let revised = read(&root.join("correct/output.json"))?;
            let view = json!({"candidate":revised,"criteria":rubric});
            let answer=run.session(v,Role::I,&path,&view.to_string(),None,&format!("独立验收每条方案是否满足对应标准，检查其他条款冲突及引入的新问题。满足且没有引入错误才填true，遗漏、回归或无法确认填false并写原因。允许等效实现。{format}")).await?;
            matrix(&answer, &data, false)?
        }
        _ => bail!("invalid stage"),
    };
    let mut ids = verify_history(root, n, parents, &before)?;
    save(&path.join("output.json"), &result)?;
    let record = seal(root, step, &mut ids)?;
    ensure!(ids == run.used, "session mismatch");
    save(&path.join("seal.json"), &record)
}
fn verify_history(
    root: &Path,
    n: usize,
    mut parents: HashSet<String>,
    before: &HashSet<String>,
) -> Result<HashSet<String>> {
    load(root, n, &mut parents)?;
    ensure!(&parents == before, "history changed");
    Ok(parents)
}

pub fn job(id: &str, step: &str) -> Result<()> {
    let root = dir(id)?;
    let n = stage(id)?;
    ensure!(STAGES.get(n) == Some(&step), "wrong stage");
    let _lock = crate::config::lock(&root.join(step))?;
    #[cfg(not(windows))]
    let exe = std::env::current_exe()?;
    #[cfg(not(windows))]
    ensure!(
        root.canonicalize()?.join(step).join("runner") == exe,
        "not a worker"
    );
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(execute(&root, step, n));
    #[cfg(not(windows))]
    fs::remove_file(exe)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Value {
        json!({"case":{"request":"r","group":"sample","material":"fact","plan":{"P":"candidate"},"rubric":{"P":{"bad":false,"criterion":"criterion"}}}})
    }
    #[test]
    fn rejects_missing_and_extra_labels() {
        let mut data = example();
        assert!(cases(&data).is_ok());
        data["case"]["rubric"]["Q"] = json!({"bad":true,"criterion":"unexpected"});
        assert!(cases(&data).is_err());
        data["case"]["rubric"] = json!({});
        assert!(cases(&data).is_err());
    }
    #[test]
    fn rejects_incomplete_or_mistyped_agent_answers() {
        let data = cases(&example()).unwrap();
        for v in [
            json!({}),
            json!({"case":{"Q":[true,"why"]}}),
            json!({"case":{"P":["yes","why"]}}),
            json!({"case":{"P":[true,""]}}),
        ] {
            assert!(matrix(&v.to_string(), &data, false).is_err());
        }
        assert!(matrix(r#"{"case":{"P":"fixed"}}"#, &data, true).is_ok());
        assert!(matrix(r#"{"case":{"P":[false,"ok"]}}"#, &data, false).is_ok());
    }
    #[test]
    fn altered_inputs_or_session_reuse_cannot_be_scored() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let input = example();
        save(&root.join("cases.json"), &input)?;
        save(
            &root.join("baseline.json"),
            &json!({"cases":digest(input.to_string())}),
        )?;
        let mut ids = HashSet::new();
        load(root, 0, &mut ids)?;
        let parents = HashSet::from(["parent-thread".to_owned(), "parent-session".to_owned()]);
        assert_eq!(verify_history(root, 0, parents.clone(), &parents)?, parents);
        assert!(verify_history(root, 0, HashSet::new(), &parents).is_err());
        let path = root.join("evaluate");
        fs::create_dir(&path)?;
        for role in roles("evaluate") {
            let access = if *role == Role::R2 {
                "allowed"
            } else {
                "denied"
            };
            save(
                &path.join(format!("{role:?}.json")),
                &json!({"probe":{"sandbox":"pass"},"session":{"role":role,"thread_id":format!("{role:?}")},"receipts":[{"checks":{"plan":access}}]}),
            )?;
        }
        save(&path.join("output.json"), &json!({}))?;
        let original = seal(root, "evaluate", &mut ids)?;
        save(&path.join("seal.json"), &original)?;
        load(root, 1, &mut HashSet::new())?;
        let before = parents.union(&ids).cloned().collect();
        assert_eq!(verify_history(root, 1, parents, &before)?, before);
        assert!(load(root, 1, &mut ids).is_err());
        save(&path.join("output.json"), &json!({"changed":true}))?;
        assert!(load(root, 1, &mut HashSet::new()).is_err());
        save(&root.join("cases.json"), &json!({"different":true}))?;
        assert!(load(root, 0, &mut HashSet::new()).is_err());
        Ok(())
    }
}
