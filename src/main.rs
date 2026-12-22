mod access;
mod api;
#[cfg(feature = "codex")]
mod broker;
mod business;
mod config;
mod evaluation;
#[cfg(feature = "codex")]
mod isolation;
mod public;
#[cfg(feature = "codex")]
mod runner;
mod skills;
mod source;
#[cfg(feature = "codex")]
mod transport;
#[cfg(feature = "codex")]
mod verify;
#[cfg(feature = "codex")]
use access::{Role, Vault};
use anyhow::{Result, bail};
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() == 3 && args[1] == "export-skills" {
        return skills::export(std::path::Path::new(&args[2]));
    }
    if args.get(1).is_some_and(|v| v == "--version") {
        println!("business-review-mcp {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.get(1).is_some_and(|v| v == "--help") {
        println!(
            "business-review-mcp mcp | export-skills <new-directory> | verify-review <directory>\nSet BRM_CONFIG to the absolute TOML file for API sessions."
        );
        return Ok(());
    }
    config::init()?;
    match args.get(1).map(String::as_str) {
        Some("checkpoint") if args.len() == 4 => {
            business::helper(std::path::Path::new(&args[2]), "checkpoint", &[&args[3]])
        }
        Some("verify-review") if args.len() == 3 => {
            business::helper(std::path::Path::new(&args[2]), "verify", &[])
        }
        Some("review") if args.len() >= 4 => business::run(&args[2..], false, None),
        Some("recheck") if args.len() >= 5 => business::run(&args[2..], true, None),
        #[cfg(feature = "codex")]
        Some("live") if args.len() == 3 => runner::run(std::path::Path::new(&args[2])),
        #[cfg(feature = "codex")]
        Some("verify") if args.len() == 3 => verify::check(std::path::Path::new(&args[2]), false),
        #[cfg(feature = "codex")]
        Some("verify-a") if args.len() == 3 => verify::check(std::path::Path::new(&args[2]), true),
        #[cfg(feature = "codex")]
        Some("enter") => transport::enter(&args[2..]),
        #[cfg(feature = "codex")]
        Some("relay") => transport::relay(),
        #[cfg(feature = "codex")]
        Some("inspect") => {
            let mut v = Vault::new()?;
            let p = v.begin(Role::R1)?;
            let evidence = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(transport::inspect(&p, "test", &v.forbidden(Role::R1)))?;
            println!("{evidence}");
            Ok(())
        }
        Some("eval-job") if args.len() == 4 => evaluation::job(&args[2], &args[3]),
        Some("mcp-job") if args.len() >= 5 => public::job(&args[2..]),
        Some("mcp") if args.len() == 2 => public::serve(),
        #[cfg(feature = "codex")]
        Some("serve") => broker::serve(),
        #[cfg(feature = "codex")]
        Some("internal-probe") if args.len() == 3 => isolation::internal_probe(&args[2]),
        #[cfg(feature = "codex")]
        Some("probe") => {
            let mut v = Vault::new()?;
            for r in [Role::I, Role::F, Role::B, Role::C, Role::R1, Role::R2] {
                let p = v.begin(r)?;
                println!("{}", isolation::probe(&p, &v.history)?);
                v.finish(&p, "sealed")?;
            }
            Ok(())
        }
        _ => bail!(
            "use review <request.json> <fresh-dir> [plan.json ...] | recheck <old-dir> <fresh-dir> <plan.json> | checkpoint <partial-dir> <new-dir> | verify-review <dir> | probe | inspect | live <new-directory> | verify <directory> | verify-a <directory>"
        ),
    }
}
