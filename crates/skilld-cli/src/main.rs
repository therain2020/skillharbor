use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use skilld_core::hash::hash_directory;
use skilld_core::manifest::{SkillManifest, SKILL_FILE_NAME};
use skilld_core::paths;

#[derive(Parser)]
#[command(
    name = "skilld",
    version,
    about = "Agent skill supply-chain engine: discover, audit, install, route"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Parse a SKILL.md file or skill directory and print its manifest + content hash
    Parse {
        /// Path to a skill directory or a SKILL.md file
        path: PathBuf,
    },
    /// Print environment and data directory status
    Doctor,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.cmd {
        Cmd::Parse { path } => cmd_parse(&path),
        Cmd::Doctor => cmd_doctor(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_parse(path: &Path) -> Result<(), String> {
    let manifest = SkillManifest::from_path(path).map_err(|e| e.to_string())?;
    let dir = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    };
    let content_hash = hash_directory(&dir).map_err(|e| e.to_string())?;
    let out = serde_json::json!({
        "manifest": {
            "name": manifest.name,
            "description": manifest.description,
            "version": manifest.version,
            "license": manifest.license,
            "allowed_tools": manifest.allowed_tools,
            "triggers": manifest.triggers,
            "permissions": manifest.permissions,
            "body_length": manifest.body.chars().count(),
            "skill_file": dir.join(SKILL_FILE_NAME).to_string_lossy(),
        },
        "content_hash": content_hash,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn cmd_doctor() -> Result<(), String> {
    let home = paths::skilld_home();
    let out = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "skilld_home": home.to_string_lossy(),
        "exists": home.exists(),
        "library": paths::library_dir().to_string_lossy(),
        "index": paths::index_dir().to_string_lossy(),
        "ledger": paths::ledger_file().to_string_lossy(),
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
    );
    Ok(())
}
