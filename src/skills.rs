//! Export a fixed list, never local caches or run artifacts.
use anyhow::Result;
use std::{fs, path::Path};
pub fn export(dest: &Path) -> Result<()> {
    crate::config::mkdir(dest)?;
    macro_rules! write {
        ($path:expr) => {{
            let file = dest.join($path);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, include_bytes!(concat!("../skills/", $path)))?;
        }};
    }
    macro_rules! skills {
        ($($name:literal),*) => {$(
            write!(concat!("business-",$name,"/SKILL.md"));
            write!(concat!("business-",$name,"/agents/openai.yaml"));
        )*}
    }
    skills!(
        "compare",
        "correct",
        "evaluate",
        "flow",
        "list",
        "metrics",
        "plan-review",
        "recheck",
        "validate",
        "verify"
    );
    write!("business-flow/scripts/validate_flow.py");
    write!("business-plan-review/scripts/validate_review.py");
    write!("business-flow/references/format.md");
    write!("business-plan-review/references/format.md");
    Ok(())
}
