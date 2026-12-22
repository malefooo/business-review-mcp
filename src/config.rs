//! One immutable provider and workspace per server, copied to child processes without secrets.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub workspace: Workspace,
    pub model: Model,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub root: PathBuf,
    pub state_dir: PathBuf,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub api_key_env: Option<String>,
}
static SETTINGS: OnceLock<Config> = OnceLock::new();
pub fn get() -> Option<&'static Config> {
    SETTINGS.get()
}
pub fn init() -> Result<()> {
    let mut c: Config = if let Ok(data) = std::env::var("BRM_CHILD_SETTINGS") {
        serde_json::from_str(&data)?
    } else if let Some(path) = std::env::var_os("BRM_CONFIG") {
        ensure!(
            Path::new(&path).is_absolute(),
            "BRM_CONFIG must be absolute"
        );
        toml::from_str(&fs::read_to_string(path)?)
            .map_err(|_| anyhow::anyhow!("invalid BRM_CONFIG, see config.example.toml"))?
    } else {
        return Ok(());
    };
    let m = &mut c.model;
    ensure!(
        matches!(m.provider.as_str(), "openai-compatible" | "anthropic")
            && !m.model.trim().is_empty(),
        "invalid provider/model"
    );
    m.base_url = m.base_url.trim_end_matches('/').to_string();
    let url = reqwest::Url::parse(&m.base_url)?;
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && (url.scheme() == "https"
                || url.scheme() == "http"
                    && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))),
        "use HTTPS or loopback, no embedded credentials"
    );
    ensure!(
        c.workspace.root.is_absolute()
            && c.workspace.root.is_dir()
            && c.workspace.state_dir.is_absolute(),
        "absolute workspace and state_dir required"
    );
    SETTINGS
        .set(c)
        .map_err(|_| anyhow::anyhow!("duplicate config"))
}
pub fn identity() -> String {
    get()
        .map(|c| crate::access::digest(serde_json::to_vec(c).unwrap()))
        .unwrap_or_else(|| "codex".into())
}
pub fn ready() -> Result<()> {
    if let Some(c) = get() {
        if let Some(key) = &c.model.api_key_env {
            ensure!(
                !std::env::var(key).unwrap_or_default().trim().is_empty(),
                "missing model key environment variable"
            );
        }
    } else {
        ensure!(
            cfg!(feature = "codex"),
            "set BRM_CONFIG to a trusted absolute TOML file"
        )
    }
    Ok(())
}
pub fn child(cmd: &mut Command) -> &mut Command {
    if let Some(c) = get() {
        cmd.env("BRM_CHILD_SETTINGS", serde_json::to_string(c).unwrap());
    }
    cmd
}
pub fn mkdir(p: &Path) -> Result<()> {
    let mut b = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(p).context("create private directory")
}
pub fn detach(cmd: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x00000200);
    }
    child(cmd)
}
pub fn executable() -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        Ok("/proc/self/exe".into())
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(std::env::current_exe()?)
    }
}
pub fn worker(folder: &Path) -> Result<Command> {
    #[cfg(not(windows))]
    {
        let runner = folder.join("runner");
        fs::copy(executable()?, &runner)?;
        Ok(Command::new(runner))
    }
    #[cfg(windows)]
    {
        let _ = folder;
        Ok(Command::new(executable()?))
    }
}
pub fn active(folder: &Path) -> bool {
    let Ok(file) = fs::File::open(folder.join("active.lock")) else {
        // Submission can return before the worker acquires its lock.
        return folder
            .join("job.log")
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d.as_secs() < 5);
    };
    matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock))
}
pub fn lock(folder: &Path) -> Result<fs::File> {
    let f = fs::File::create_new(folder.join("active.lock"))?;
    f.try_lock()?;
    Ok(f)
}
