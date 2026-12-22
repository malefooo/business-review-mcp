//! Public stdio coordinator. The private material broker stays inside the sandbox.
use anyhow::{Context, Result, bail, ensure};
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt, model::*, service::RequestContext};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const ROOT: &str = ".runs";
struct Coordinator;
fn tools() -> Vec<Tool> {
    let id = json!({"type":"string","pattern":"^[A-Za-z0-9_-][A-Za-z0-9_.-]{0,95}$"});
    let plan = json!({"type":"object","minProperties":1,"additionalProperties":{"type":"string","minLength":1},"description":"Stable edit ID to original proposal text"});
    let repos = json!({"type":"object","minProperties":1,"additionalProperties":{"type":"object","additionalProperties":false,"required":["commit","paths"],"properties":{"commit":{"type":"string","pattern":"^[0-9a-f]{40}$"},"paths":{"type":"array","items":{"type":"string"},"minItems":1}}}});
    let request = json!({"type":"string","minLength":1});
    let catalog = json!({"type":"string","description":"Optional approved local catalog ID for isolated cross-repository discovery before freezing the flow."});
    let cases = crate::evaluation::schema();
    let num = json!({"type":"integer","minimum":1});
    [
 ("business_evaluate","Freeze a labeled plan benchmark and run isolated blind analysis, review and adjudication. Poll business_metrics.",json!({"cases":cases}),vec!["cases"],false),
 ("business_correct","Have a fresh agent revise evaluated plans without labels. Poll business_metrics.",json!({"run_id":id}),vec!["run_id"],false),
 ("business_validate","Independently grade corrected plans against sealed criteria. Poll business_metrics.",json!({"run_id":id}),vec!["run_id"],false),
 ("business_metrics","Poll or aggregate distinct evaluation runs. Ratios use 0 to 1, null if undefined.",json!({"run_ids":{"type":"array","items":id,"minItems":1,"uniqueItems":true}}),vec!["run_ids"],true),
 ("business_flow","Start independent source investigation and freeze business diagrams. Uses independent sessions. Poll business_list.",json!({"request":request,"repos":repos,"catalog":catalog}),vec!["request","repos"],false),
 ("business_review","Start independent investigation and review of a proposal. Uses independent sessions. Poll business_list.",json!({"request":request,"repos":repos,"catalog":catalog,"plan":plan}),vec!["request","repos","plan"],false),
 ("business_recheck","Review a plan using a verified frozen flow and two fresh Codex sessions. Poll business_list.",json!({"run_id":id,"plan":plan}),vec!["run_id","plan"],false),
 ("business_list","List recent local runs or check progress by run_id. Completion is not a business verdict.",json!({"run_id":id}),vec![],true),
 ("business_verify","Rebuild and validate local review evidence, return verdict and artifact paths.",json!({"run_id":id}),vec!["run_id"],true),
 ("business_compare","Verify and compare two rounds of the same run by edit and node ID. Defaults to the last two.",json!({"run_id":id,"from":num,"to":num}),vec!["run_id"],true)
 ].into_iter().map(|(n,d,props,required,ro)|{
 let schema=json!({"type":"object","additionalProperties":false,"properties":props,"required":required});
 Tool::new(n,d,schema.as_object().unwrap().clone()).with_annotations(ToolAnnotations::new().read_only(ro).destructive(false))
 }).collect()
}
pub(crate) fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}
pub(crate) fn dir(id: &str) -> Result<PathBuf> {
    ensure!(valid_id(id), "invalid run_id");
    let p = Path::new(ROOT).join(id);
    ensure!(p.symlink_metadata()?.is_dir(), "invalid run directory");
    Ok(p)
}
pub(crate) fn read(p: &Path) -> Result<Value> {
    ensure!(p.symlink_metadata()?.is_file(), "not a regular file");
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
fn output(p: &Path) -> Result<PathBuf> {
    let out = p.join("result");
    if out.try_exists()? {
        ensure!(out.symlink_metadata()?.is_dir(), "invalid result");
        Ok(out)
    } else {
        Ok(p.into())
    }
}
fn info(id: &str) -> Result<Value> {
    let p = dir(id)?;
    if id.starts_with("eval-") {
        return crate::evaluation::status(id);
    }
    let out = output(&p)?;
    let mut row = json!({"run_id":id,"directory":out.canonicalize()?});
    if out.join("discovery.json").is_file() {
        row["discovery"] = json!(out.join("discovery.json").canonicalize()?);
    }
    if out.join("report.json").is_file() {
        let report = read(&out.join("report.json"))?;
        let rounds = report["rounds"].as_array().context("not a business run")?;
        row["status"] = json!("completed");
        row["rounds"] = json!(rounds.len());
        row["verdict"] = rounds.last().map(|r| r[1].clone()).unwrap_or(Value::Null);
        row["flow"] = json!(out.join("flow.md").canonicalize()?);
        if !rounds.is_empty() {
            row["review"] = json!(
                out.join(format!("round-{}/review.md", rounds.len()))
                    .canonicalize()?
            )
        }
    } else {
        read(&p.join("job.json"))?;
        let active = crate::config::active(&p);
        row["status"] = json!(if active { "running" } else { "incomplete" });
        row["log"] = json!(p.canonicalize()?.join("job.log"));
        let log = fs::read_to_string(p.join("job.log")).unwrap_or_default();
        row["stage"] = json!(
            log.lines()
                .rev()
                .find(|s| s.starts_with("starting "))
                .and_then(|s| if s.ends_with("/scout") {
                    Some("scout")
                } else {
                    s.split_whitespace().nth(1)
                })
        );
    }
    Ok(row)
}
fn validate_request(args: &Value) -> Result<()> {
    ensure!(
        args["request"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty()),
        "missing request"
    );
    let repos = args["repos"]
        .as_object()
        .filter(|o| !o.is_empty())
        .context("missing repos")?;
    for (repo, cfg) in repos {
        ensure!(
            valid_id(repo) && cfg.as_object().is_some_and(|o| o.len() == 2),
            "invalid repo"
        );
        let rev = cfg["commit"].as_str().context("missing commit")?;
        ensure!(
            rev.len() == 40
                && rev
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "expected full commit"
        );
        let paths = cfg["paths"]
            .as_array()
            .filter(|p| !p.is_empty())
            .context("missing paths")?;
        for path in paths {
            let s = path.as_str().context("invalid path")?;
            ensure!(
                !s.is_empty()
                    && !s.starts_with(['/', ':'])
                    && !s.contains("..")
                    && !s.contains(['*', '?', '\0']),
                "invalid source path"
            );
        }
    }
    Ok(())
}
fn submit(name: &str, a: &Value) -> Result<Value> {
    let mut catalog = None;
    let prior = if name == "business_recheck" {
        let p = output(&dir(a["run_id"].as_str().context("missing run_id")?)?)?;
        ensure!(p.join("report.json").is_file(), "prior run incomplete");
        let first = read(&p.join("F.json"))?;
        ensure!(
            first["session"]["config_id"].as_str().unwrap_or("codex") == crate::config::identity(),
            "model or workspace changed, start a new flow"
        );
        Some(p)
    } else {
        validate_request(a)?;
        if let Some(v) = a.get("catalog") {
            let name = v
                .as_str()
                .filter(|s| valid_id(s))
                .context("invalid catalog")?;
            let path = Path::new(ROOT)
                .join("catalogs")
                .join(format!("{name}.json"));
            ensure!(
                path.parent().unwrap().symlink_metadata()?.is_dir(),
                "invalid catalog folder"
            );
            let pool = read(&path)?;
            validate_request(&json!({"request":"catalog","repos":pool}))?;
            ensure!(pool.as_object().unwrap().len() <= 32, "catalog too large");
            catalog = Some(pool);
        }
        None
    };
    let use_plan = name != "business_flow";
    if use_plan {
        ensure!(
            a["plan"].as_object().is_some_and(|o| !o.is_empty()
                && o.iter().all(|(k, v)| !k.trim().is_empty()
                    && v.as_str().is_some_and(|s| !s.trim().is_empty()))),
            "invalid proposal"
        );
    }
    crate::config::ready()?;
    let id = format!("job-{}", &crate::access::nonce()?[4..20]);
    let p = Path::new(ROOT).join(&id);
    crate::config::mkdir(&p)?;
    // A rebuild or atomic reinstall can unlink the live server binary.
    // Bubblewrap needs an existing executable path for every subsequent role.
    let mut cmd = crate::config::worker(&p)?;
    cmd.arg("mcp-job");
    if let Some(old) = prior {
        cmd.arg("recheck").arg(old);
    } else {
        let req = p.join("input.json");
        fs::write(
            &req,
            json!({"request":a["request"],"repos":a["repos"]}).to_string(),
        )?;
        if let Some(pool) = catalog {
            fs::write(p.join("catalog.json"), pool.to_string())?;
            cmd.arg("discover");
        } else {
            cmd.arg("review");
        }
        cmd.arg(req);
    }
    cmd.arg(p.join("result"));
    if use_plan {
        let plan = p.join("proposal.json");
        fs::write(&plan, a["plan"].to_string())?;
        cmd.arg(plan);
    }
    let log = fs::File::create_new(p.join("job.log"))?;
    let mut child = crate::config::detach(&mut cmd)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()?;
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    fs::write(
        p.join("job.json"),
        json!({"pid":pid,"tool":name}).to_string(),
    )?;
    Ok(json!({"run_id":id,"status":"submitted","poll":"business_list"}))
}
fn dispatch(name: &str, a: Value) -> Result<Value> {
    let tool = tools()
        .into_iter()
        .find(|t| t.name == name)
        .context("unknown tool")?;
    let keys = tool.input_schema["properties"].as_object().unwrap();
    ensure!(
        a.as_object()
            .is_some_and(|o| o.keys().all(|k| keys.contains_key(k))),
        "unexpected arguments"
    );
    if matches!(
        name,
        "business_evaluate" | "business_correct" | "business_validate" | "business_metrics"
    ) {
        return crate::evaluation::dispatch(name, a);
    }
    if matches!(
        name,
        "business_flow" | "business_review" | "business_recheck"
    ) {
        return submit(name, &a);
    }
    if name == "business_list" && a.get("run_id").is_none() {
        let mut entries = fs::read_dir(ROOT)?.flatten().collect::<Vec<_>>();
        entries.sort_by_key(|e| std::cmp::Reverse(e.metadata().and_then(|m| m.modified()).ok()));
        let rows = entries
            .iter()
            .filter_map(|e| info(e.file_name().to_str()?).ok())
            .take(40)
            .collect::<Vec<_>>();
        return Ok(json!({"runs":rows}));
    }
    let id = a["run_id"].as_str().context("missing run_id")?;
    let mut data = info(id)?;
    if name == "business_list" {
        return Ok(data);
    }
    ensure!(
        !id.starts_with("eval-"),
        "use business_metrics for evaluations"
    );
    ensure!(data["status"] == "completed", "incomplete run");
    let out = output(&dir(id)?)?;
    let status = crate::config::child(&mut Command::new(crate::config::executable()?))
        .arg("verify-review")
        .arg(&out)
        .stdin(Stdio::null())
        .output()?;
    ensure!(status.status.success(), "review verification failed");
    data["verified"] = json!(true);
    if name == "business_verify" {
        return Ok(data);
    }
    if name != "business_compare" {
        bail!("unknown tool")
    }
    let count = data["rounds"].as_u64().unwrap();
    ensure!(count >= 2, "need two rounds");
    let idx = |k: &str, default: u64| {
        a.get(k)
            .map_or(Some(default), Value::as_u64)
            .context("invalid round")
    };
    let (from, to) = (idx("from", count - 1)?, idx("to", count)?);
    ensure!(from > 0 && from < to && to <= count, "invalid round range");
    let load = |n| read(&out.join(format!("round-{n}/review.json")));
    let (old, new) = (load(from)?, load(to)?);
    data["from"] = json!(from);
    data["to"] = json!(to);
    data["verdicts"] = json!([old["verdict"], new["verdict"]]);
    for group in ["nodes", "edits"] {
        let mut changes = json!({});
        for k in old[group]
            .as_object()
            .context("bad group")?
            .keys()
            .chain(new[group].as_object().context("bad group")?.keys())
        {
            let (x, y) = (&old[group][k], &new[group][k]);
            if x != y {
                changes[k] = json!({"before":x["status"],"after":y["status"],"status_changed":x["status"]!=y["status"],"reason":y["reason"]});
            }
        }
        data[group] = changes;
    }
    Ok(data)
}
impl ServerHandler for Coordinator {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new("business-review-mcp", env!("CARGO_PKG_VERSION")),
        )
    }
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tools()))
    }
    async fn call_tool(
        &self,
        req: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let result = tokio::task::spawn_blocking(move || {
            dispatch(&req.name, Value::Object(req.arguments.unwrap_or_default()))
        })
        .await
        .map_err(|_| ErrorData::internal_error("worker failed", None))?
        .map_err(|e| ErrorData::invalid_params(e.to_string(), None))?;
        Ok(CallToolResponse::Complete(CallToolResult::structured(
            result,
        )))
    }
}
pub fn serve() -> Result<()> {
    if let Some(c) = crate::config::get() {
        fs::create_dir_all(&c.workspace.state_dir)?;
        std::env::set_current_dir(&c.workspace.state_dir)?;
    } else {
        #[cfg(feature = "codex")]
        std::env::set_current_dir(env!("CARGO_MANIFEST_DIR"))?;
        #[cfg(not(feature = "codex"))]
        crate::config::ready()?;
    }
    if !Path::new(ROOT).exists() {
        crate::config::mkdir(Path::new(ROOT))?;
    }
    ensure!(
        Path::new(ROOT).symlink_metadata()?.is_dir(),
        "bad runs root"
    );
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            Coordinator
                .serve(rmcp::transport::stdio())
                .await?
                .waiting()
                .await?;
            Ok(())
        })
}

pub fn job(args: &[String]) -> Result<()> {
    let exe = std::env::current_exe()?;
    let output = Path::new(&args[2]);
    let dir = output.parent().context("worker path")?.canonicalize()?;
    ensure!(
        dir.parent() == Some(Path::new(ROOT).canonicalize()?.as_path())
            && dir
                .file_name()
                .and_then(|v| v.to_str())
                .is_some_and(|s| s.starts_with("job-"))
            && output.file_name().is_some_and(|v| v == "result")
            && (cfg!(windows) || exe == dir.join("runner")),
        "not a job worker"
    );
    let _lock = crate::config::lock(&dir)?;
    let catalog = (args[0] == "discover").then(|| dir.join("catalog.json"));
    let result = crate::business::run(&args[1..], args[0] == "recheck", catalog.as_deref());
    #[cfg(not(windows))]
    fs::remove_file(exe)?;
    result
}
