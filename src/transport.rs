//! The authenticated CLI sees a one-shot Unix socket, never the packet or audit file.
use crate::{access::Packet, isolation};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{self, Read, Write},
    net::Shutdown,
    os::{
        fd::OwnedFd,
        unix::{
            fs::symlink,
            net::{UnixListener, UnixStream},
        },
    },
    path::Path,
    process::{Command, Output, Stdio},
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    process::Command as ChildCommand,
    time::{sleep, timeout},
};

pub fn relay() -> Result<()> {
    let mut socket = UnixStream::connect("/role/channel")?;
    let mut writer = socket.try_clone()?;
    crate::broker::lock()?;
    std::thread::spawn(move || {
        let _ = pump(io::stdin().lock(), &mut writer);
        let _ = writer.shutdown(Shutdown::Write);
    });
    pump(&mut socket, io::stdout().lock())?;
    Ok(())
}
fn pump(mut from: impl Read, mut to: impl Write) -> io::Result<()> {
    let mut buf = [0; 8192];
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        to.write_all(&buf[..n])?;
        to.flush()?;
    }
}

// Runs inside the very same mount namespace as exec, before loading the CLI.
pub fn enter(args: &[String]) -> Result<()> {
    use std::os::unix::process::CommandExt;
    let home = Path::new("/home/runner/.codex");
    ensure!(
        home.join("auth.json").is_file() && fs::read_dir(home)?.count() == 1,
        "dirty home"
    );
    ensure!(
        fs::read_dir("/role")?.count() == 3 && Path::new("/role/result.schema.json").is_file(),
        "role mount"
    );
    let hidden = fs::read_link("/role/escape")?;
    for path in [
        hidden.as_path(),
        Path::new("/role/escape"),
        Path::new("/role/packet.json"),
        Path::new("/receipt"),
        Path::new("/bin/sh"),
        Path::new("/bin/bash"),
        Path::new("/role/../private/plan"),
    ] {
        ensure!(fs::File::open(path).is_err(), "unexpected file");
    }
    ensure!(fs::write("/role/extra", "x").is_err(), "role writable");
    ensure!(
        args.first()
            .is_some_and(|s| matches!(s.as_str(), "exec" | "debug" | "features" | "mcp")),
        "invalid operation"
    );
    eprintln!("BRM_NAMESPACE_OK");
    Err(Command::new("/bin/codex").args(args).exec().into())
}

pub struct Channel {
    dir: tempfile::TempDir,
    listener: UnixListener,
}
impl Channel {
    pub fn new(private: &Path) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        fs::copy(
            private.join("result.schema.json"),
            dir.path().join("result.schema.json"),
        )?;
        symlink(private.join("packet.json"), dir.path().join("escape"))?;
        let listener = UnixListener::bind(dir.path().join("channel"))?;
        listener.set_nonblocking(true)?;
        Ok(Self { dir, listener })
    }
    pub fn command(&self, op: &[&str]) -> Result<Command> {
        let mut cmd = isolation::sandbox(self.dir.path(), true)?;
        cmd.args(["/bin/review", "enter"])
            .args(op)
            .args(isolation::settings());
        Ok(cmd)
    }
    pub async fn run(self, mut cmd: Command, private: &Path, input: &str) -> Result<Output> {
        let future = async {
            cmd.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut cli = ChildCommand::from(cmd).kill_on_drop(true).spawn()?;
            cli.stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .await?;
            let mut wait = std::pin::pin!(cli.wait_with_output());
            let mut broker = None;
            let mut listener = Some(self.listener);
            let out = loop {
                tokio::select! {
                    result=&mut wait=>break result?,
                    _=sleep(Duration::from_millis(10)),if broker.is_none()=>{
                        let stream=match listener.as_ref().unwrap().accept(){
                            Ok((socket,_))=>socket,
                            Err(e) if e.kind()==io::ErrorKind::WouldBlock=>continue,
                            Err(e)=>return Err(e.into()),
                        };
                        drop(listener.take());
                        let mut service=isolation::sandbox(private,false)?;
                        service.args(["/bin/review","serve"])
                          .stdin(OwnedFd::from(stream.try_clone()?)).stdout(OwnedFd::from(stream));
                        broker=Some(ChildCommand::from(service).kill_on_drop(true).spawn()?);

                    }
                }
            };
            drop(listener);
            if let Some(mut child) = broker {
                ensure!(child.wait().await?.success(), "isolated broker failed");
            }
            ensure!(
                String::from_utf8_lossy(&out.stderr)
                    .lines()
                    .any(|s| s == "BRM_NAMESPACE_OK"),
                "live namespace check failed"
            );
            Ok(out)
        };
        timeout(
            Duration::from_secs(if private.join("sources.json").exists() {
                360
            } else {
                120
            }),
            future,
        )
        .await
        .context("session timed out")?
    }
}

pub async fn inspect(p: &Packet, prompt: &str, forbidden: &[&str]) -> Result<serde_json::Value> {
    use serde_json::{Value, json};
    let private = isolation::prepare(p)?;
    let mut evidence =
        json!({"source":"codex_debug_prompt_input","prompt_hash":crate::access::digest(prompt)});
    for op in [
        &["features", "list"][..],
        &["mcp", "list", "--json"],
        &["debug", "prompt-input", prompt],
    ] {
        let channel = Channel::new(private.path())?;
        let cmd = channel.command(op)?;
        let out = channel.run(cmd, private.path(), "").await?;
        ensure!(out.status.success(), "{} inspection failed", op[0]);
        let text = String::from_utf8(out.stdout)?;
        ensure!(
            forbidden.iter().all(|m| !text.contains(m)),
            "private input in preview"
        );
        match op[0] {
            "features" => {
                let mut flags = std::collections::BTreeMap::new();
                for line in text.lines() {
                    let mut fields = line.split_whitespace();
                    if let Some(key) = fields.next().filter(|k| isolation::DISABLED.contains(k)) {
                        flags.insert(
                            key,
                            fields
                                .next_back()
                                .context("feature state")?
                                .parse::<bool>()?,
                        );
                    }
                }
                ensure!(flags.len() == isolation::DISABLED.len(), "missing feature");
                ensure!(
                    flags.iter().all(|(key, on)| !*on || *key == "unified_exec"),
                    "unexpected active feature"
                );
                evidence["features"] = json!(flags);
            }
            "mcp" => {
                let list: Vec<Value> = serde_json::from_str(&text)?;
                ensure!(
                    list.len() == 1
                        && list[0]["name"] == "review"
                        && list[0]["enabled"] == true
                        && list[0]["transport"]["command"] == "/bin/review"
                        && list[0]["transport"]["args"] == json!(["relay"]),
                    "unexpected MCP"
                );
                evidence["servers"] = json!(["review"]);
            }
            _ => {
                let items: Vec<Value> = serde_json::from_str(&text)?;
                let mut tools = vec![];
                let mut messages = vec![];
                for item in &items {
                    match item["type"].as_str() {
                        Some("additional_tools") => {
                            for tool in item["tools"].as_array().context("tools")? {
                                let name = tool["name"].as_str().context("tool name")?;
                                if let Some(nested) = tool["tools"].as_array() {
                                    for t in nested {
                                        tools.push(format!(
                                            "{}.{}",
                                            name,
                                            t["name"].as_str().context("nested name")?
                                        ))
                                    }
                                } else {
                                    tools.push(name.to_owned())
                                }
                            }
                        }
                        Some("message") => {
                            let body = item["content"][0]["text"]
                                .as_str()
                                .context("preview text")?;
                            ensure!(
                                item["content"]
                                    .as_array()
                                    .is_some_and(|v| v.len() == 1 || item["role"] == "developer")
                                    && (item["role"] == "developer"
                                        || item["role"] == "user"
                                            && (body.starts_with("<environment_context>")
                                                || body == prompt)),
                                "unexpected history"
                            );
                            messages.push(
                                json!({"role":item["role"],"hash":crate::access::digest(item["content"].to_string())}),
                            );
                        }
                        _ => anyhow::bail!("unexpected preview entry"),
                    }
                }
                ensure!(
                    items.last().context("empty preview")?["content"][0]["text"] == prompt,
                    "prompt mismatch"
                );
                evidence["preview_tools"] = json!(tools);
                evidence["messages"] = json!(messages);
            }
        }
    }
    ensure!(
        fs::metadata(private.path().join("receipt"))?.len() == 0,
        "preflight read"
    );
    Ok(evidence)
}
