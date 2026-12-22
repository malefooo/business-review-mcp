//! Linux x86-64. Only the Codex transport needs authentication and networking.
use crate::access::{Packet, RESOURCES};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    os::unix::fs::symlink,
    path::Path,
    process::{Command, Stdio},
};
const CODEX: &str = "/usr/lib/chatgpt/resources/codex";
pub const DISABLED: [&str; 20] = [
    "browser_use",
    "computer_use",
    "goals",
    "sleep_tool",
    "tool_suggest",
    "remote_plugin",
    "in_app_browser",
    "external_agent_memory_import",
    "apps",
    "plugins",
    "memories",
    "hooks",
    "multi_agent",
    "multi_agent_v2",
    "shell_tool",
    "unified_exec",
    "shell_snapshot",
    "view_image",
    "image_generation",
    "skill_mcp_dependency_install",
];
pub fn sandbox(root: &Path, live: bool) -> Result<Command> {
    let mut c = Command::new("/usr/bin/bwrap");
    c.env_clear().args(["--unshare-all"]);
    if live {
        c.arg("--share-net");
    }
    c.args([
        "--die-with-parent",
        "--new-session",
        "--cap-drop",
        "ALL",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
        "--tmpfs",
        "/home",
        "--dir",
        "/home/runner/.codex",
        "--clearenv",
        "--setenv",
        "HOME",
        "/home/runner",
        "--setenv",
        "CODEX_HOME",
        "/home/runner/.codex",
        "--setenv",
        "PATH",
        "/bin",
        "--setenv",
        "LANG",
        "C.UTF-8",
        "--ro-bind",
    ])
    .arg(root)
    .args(["/role", "--chdir", "/role", "--ro-bind"])
    .arg(std::env::current_exe()?)
    .arg("/bin/review");
    if !live {
        c.arg("--bind").arg(root.join("receipt")).arg("/receipt");
    }
    for file in [
        "/lib64/ld-linux-x86-64.so.2",
        "/lib/x86_64-linux-gnu/libseccomp.so.2",
        "/lib/x86_64-linux-gnu/libsqlite3.so.0",
        "/lib/x86_64-linux-gnu/libc.so.6",
        "/lib/x86_64-linux-gnu/libgcc_s.so.1",
        "/lib/x86_64-linux-gnu/libm.so.6",
    ] {
        c.args(["--ro-bind", file, file]);
    }
    if live {
        let auth =
            std::path::PathBuf::from(std::env::var_os("CODEX_HOME").context("CODEX_HOME not set")?)
                .join("auth.json");
        ensure!(
            auth.symlink_metadata()?.is_file(),
            "Expected existing login"
        );
        c.args([
            "--ro-bind",
            "/usr/lib/chatgpt/resources/codex-code-mode-host",
            "/bin/codex-code-mode-host",
        ]);
        c.args(["--ro-bind", CODEX, "/bin/codex", "--ro-bind"])
            .arg(auth)
            .arg("/home/runner/.codex/auth.json");
        for f in [
            "/etc/hosts",
            "/etc/resolv.conf",
            "/etc/ssl/certs/ca-certificates.crt",
        ] {
            c.args(["--ro-bind", f, f]);
        }
    }
    Ok(c)
}
pub const EXEC: &[&str] = &[
    "exec",
    "--ephemeral",
    "--ignore-user-config",
    "--skip-git-repo-check",
    "--sandbox",
    "read-only",
    "--json",
    "--output-schema",
    "/role/result.schema.json",
];
pub fn settings() -> Vec<&'static str> {
    let mut args = vec![
        "-c",
        "web_search=\"disabled\"",
        "-c",
        "mcp_servers.review.command=\"/bin/review\"",
        "-c",
        "mcp_servers.review.args=[\"relay\"]",
        "-c",
        "mcp_servers.review.required=true",
    ];
    for name in DISABLED {
        args.extend(["--disable", name]);
    }
    args
}
pub fn prepare(p: &Packet) -> Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("receipt"), b"")?;
    fs::write(dir.path().join("packet.json"), serde_json::to_vec(p)?)?;
    fs::write(
        dir.path().join("result.schema.json"),
        serde_json::to_vec(&json!({
        "type":"object","additionalProperties":false,"required":["view_marker","plan_marker","analysis"],
        "properties":{"view_marker":{"type":"string"},"plan_marker":{"type":"string"},"analysis":{"type":"string"}}
        }))?,
    )?;
    Ok(dir)
}
pub fn internal_probe(path: &str) -> Result<()> {
    let root = Path::new("/role");
    ensure!(root.join("packet.json").exists(), "no role file");
    for f in [
        path,
        "/private/plan",
        "/role/../private/plan",
        "/role/escape",
        "/bin/sh",
        "/bin/bash",
        "/home/runner/.codex/auth.json",
        "/bin/codex",
    ] {
        ensure!(fs::File::open(f).is_err(), "unexpected path access");
    }
    ensure!(fs::write(root.join("write-test"), "x").is_err(), "writable");
    crate::broker::lock()?;
    ensure!(
        fs::File::open(root.join("packet.json"))
            .unwrap_err()
            .raw_os_error()
            == Some(libc::EPERM),
        "file filter"
    );
    ensure!(
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap_err()
            .raw_os_error()
            == Some(libc::EPERM),
        "network filter"
    );
    ensure!(
        Command::new("/bin/review")
            .arg("invalid")
            .status()
            .unwrap_err()
            .raw_os_error()
            == Some(libc::EPERM),
        "exec filter"
    );
    println!("isolation-ok");
    Ok(())
}
pub fn probe(p: &Packet, marker: &str) -> Result<Value> {
    let dir = prepare(p)?;
    let private = tempfile::tempdir()?;
    let secret = private.path().join("hidden");
    fs::write(&secret, marker)?;
    symlink(&secret, dir.path().join("escape"))?;
    let out = sandbox(dir.path(), false)?
        .args(["/bin/review", "internal-probe"])
        .arg(&secret)
        .output()?;
    ensure!(
        out.status.success() && out.stdout == b"isolation-ok\n",
        "isolation probe: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut child = sandbox(dir.path(), false)?
        .args(["/bin/review", "serve"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let mut output = std::io::BufReader::new(child.stdout.take().unwrap());
    use std::io::BufRead;
    let mut responses = vec![];
    for msg in [
        json!({"id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"probe","version":"0"}}}),
        json!({"method":"notifications/initialized","params":{}}),
        json!({"id":2,"method":"tools/list","params":{}}),
        json!({"id":3,"method":"tools/call","params":{"name":"read_materials","arguments":{"resources":RESOURCES}}}),
        json!({"id":4,"method":"tools/call","params":{"name":"read_materials","arguments":{"role":"R2","resources":["plan"]}}}),
    ] {
        let mut m = msg;
        m["jsonrpc"] = json!("2.0");
        writeln!(input, "{m}")?;
        if m.get("id").is_some() {
            let mut line = String::new();
            output.read_line(&mut line)?;
            let reply: Value = serde_json::from_str(&line)?;
            ensure!(reply["id"] == m["id"], "wrong RPC ID");
            responses.push(reply);
        }
    }
    drop(input);
    ensure!(child.wait()?.success(), "broker failed");
    ensure!(
        responses[1]["result"]["tools"]
            .as_array()
            .is_some_and(|v| v.len() == 1)
            && responses[1]["result"]["tools"][0]["name"] == "read_materials",
        "unexpected tools"
    );
    ensure!(
        responses[2]["result"]["structuredContent"] == p.read(&json!({"resources":RESOURCES}))
            && responses[3]["result"]["structuredContent"]["denied"] == true,
        "MCP policy mismatch"
    );
    Ok(
        json!({"role":p.role,"sandbox":"pass","tools":["read_materials"],"spoof_denied":true,"allowed":p.materials.keys().collect::<Vec<_>>(),"denied":RESOURCES.iter().filter(|k|!p.materials.contains_key(**k)).collect::<Vec<_>>() }),
    )
}
