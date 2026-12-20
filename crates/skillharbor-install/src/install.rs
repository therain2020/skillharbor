use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use skillharbor_core::lock::{LockedSkill, Lockfile, Scope, LOCKFILE_NAME};
use skillharbor_core::paths::{backups_dir, skill_target_dirs, Agent};
use skillharbor_core::{now_unix, SkillharborError};
use walkdir::WalkDir;

use crate::{
    fetch_skill, FetchedSkill, InstallError, InstallOptions, InstallResult, InstallSource,
};

struct Action {
    dest: PathBuf,
    backup: Option<PathBuf>,
}

struct TempWorkDir {
    path: PathBuf,
}

impl TempWorkDir {
    fn new() -> Result<Self, InstallError> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "skillharbor-work-{}-{}-{n}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Copies `fetched.dir` into every target dir for `opts.agent`, atomically with
/// backup/rollback, then updates `<root>/skills-lock.json`.
pub fn install_prepared(
    fetched: &FetchedSkill,
    opts: &InstallOptions,
) -> Result<InstallResult, InstallError> {
    let name = fetched.manifest.name.trim().to_string();
    if !is_safe_name(&name) {
        return Err(InstallError::Manifest(SkillharborError::Manifest(format!(
            "invalid skill name `{}`",
            fetched.manifest.name
        ))));
    }
    let targets = skill_target_dirs(&opts.root, opts.agent);
    if targets.is_empty() {
        return Err(InstallError::InvalidSource(format!(
            "no install targets for agent `{}`",
            opts.agent.as_str()
        )));
    }

    for target_dir in &targets {
        if let Ok(md) = std::fs::symlink_metadata(target_dir) {
            if !md.is_dir() {
                return Err(InstallError::TargetConflict(format!(
                    "{} exists and is not a directory",
                    target_dir.display()
                )));
            }
        }
        let dest = target_dir.join(&name);
        if let Ok(md) = std::fs::symlink_metadata(&dest) {
            if !md.is_dir() {
                return Err(InstallError::TargetConflict(format!(
                    "{} exists and is not a directory",
                    dest.display()
                )));
            }
        }
    }

    let lock_path = opts.root.join(LOCKFILE_NAME);
    let mut lock = load_lock(&lock_path)?;
    let replaced = lock.find(&name).is_some();

    let pid = std::process::id();
    let mut actions: Vec<Action> = Vec::new();
    let step = (|| -> Result<(), InstallError> {
        for target_dir in &targets {
            std::fs::create_dir_all(target_dir).map_err(|e| {
                InstallError::TargetConflict(format!("create {}: {e}", target_dir.display()))
            })?;
            let dest = target_dir.join(&name);
            let staged = target_dir.join(format!(".{name}.tmp-{pid}"));
            if std::fs::symlink_metadata(&staged).is_ok() {
                remove_any(&staged)?;
            }
            copy_tree(&fetched.dir, &staged)?;

            let backup = if std::fs::symlink_metadata(&dest).is_ok() {
                let backup_path = unique_backup_path(&name)?;
                if let Err(e) = move_path(&dest, &backup_path) {
                    let _ = remove_any(&staged);
                    return Err(InstallError::Io(std::io::Error::other(format!(
                        "backup {}: {e}",
                        dest.display()
                    ))));
                }
                Some(backup_path)
            } else {
                None
            };

            if let Err(e) = std::fs::rename(&staged, &dest) {
                let _ = remove_any(&staged);
                if let Some(b) = &backup {
                    let _ = move_path(b, &dest);
                }
                return Err(InstallError::Io(std::io::Error::other(format!(
                    "install {}: {e}",
                    dest.display()
                ))));
            }
            actions.push(Action { dest, backup });
        }

        let entry = LockedSkill {
            name: name.clone(),
            source: fetched.source.clone(),
            scope: opts.scope,
            agent: opts.agent.as_str().to_string(),
            installed_path: installed_path_string(&opts.root, &targets[0].join(&name)),
            content_hash: fetched.content_hash.clone(),
            source_ref: fetched.source_commit.clone(),
            installed_at: now_unix(),
            signature: None,
            audit: opts.audit.clone(),
        };
        lock.upsert(entry);
        save_lock(&lock, &lock_path)
    })();

    if let Err(err) = step {
        rollback(&actions);
        return Err(err);
    }

    let installed_paths: Vec<PathBuf> = targets.iter().map(|t| t.join(&name)).collect();
    Ok(InstallResult {
        name,
        installed_paths,
        content_hash: fetched.content_hash.clone(),
        source_commit: fetched.source_commit.clone(),
        replaced,
    })
}

/// Convenience: fetch into a temp dir then [`install_prepared`].
pub fn install_skill(
    source: &InstallSource,
    opts: &InstallOptions,
) -> Result<InstallResult, InstallError> {
    let work = TempWorkDir::new()?;
    let fetched = fetch_skill(source, work.path())?;
    install_prepared(&fetched, opts)
}

/// Removes installed dirs for `name` and its lockfile entry; returns the removed entry.
pub fn uninstall_skill(name: &str, root: &Path, scope: Scope) -> Result<LockedSkill, InstallError> {
    let lock_path = root.join(LOCKFILE_NAME);
    let mut lock = load_lock(&lock_path)?;
    let entry = lock
        .find(name)
        .cloned()
        .ok_or_else(|| InstallError::NotInstalled(format!("skill `{name}` is not installed")))?;
    if entry.scope != scope {
        return Err(InstallError::NotInstalled(format!(
            "skill `{name}` is not installed in this scope"
        )));
    }

    if let Some(agent) = Agent::parse(&entry.agent) {
        for target in skill_target_dirs(root, agent) {
            let dir = target.join(name);
            if std::fs::symlink_metadata(&dir).is_ok() {
                remove_any(&dir)?;
            }
        }
    }
    let recorded = PathBuf::from(&entry.installed_path);
    let recorded_abs = if recorded.is_absolute() {
        recorded
    } else {
        root.join(recorded)
    };
    if std::fs::symlink_metadata(&recorded_abs).is_ok() {
        remove_any(&recorded_abs)?;
    }

    lock.remove(name);
    save_lock(&lock, &lock_path)?;
    Ok(entry)
}

pub fn list_installed(root: &Path) -> Result<Lockfile, InstallError> {
    load_lock(&root.join(LOCKFILE_NAME))
}

fn rollback(actions: &[Action]) {
    for action in actions.iter().rev() {
        if std::fs::symlink_metadata(&action.dest).is_ok() {
            let _ = remove_any(&action.dest);
        }
        if let Some(backup) = &action.backup {
            let _ = move_path(backup, &action.dest);
            if let Some(parent) = backup.parent() {
                let _ = std::fs::remove_dir(parent);
            }
        }
    }
}

fn load_lock(path: &Path) -> Result<Lockfile, InstallError> {
    Lockfile::load(path).map_err(|e| match e {
        SkillharborError::Io(e) => InstallError::Io(e),
        other => InstallError::Lockfile(other.to_string()),
    })
}

fn save_lock(lock: &Lockfile, path: &Path) -> Result<(), InstallError> {
    lock.save(path).map_err(|e| match e {
        SkillharborError::Io(e) => InstallError::Io(e),
        other => InstallError::Lockfile(other.to_string()),
    })
}

fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn installed_path_string(root: &Path, installed: &Path) -> String {
    let path = installed.strip_prefix(root).unwrap_or(installed);
    path.to_string_lossy().replace('\\', "/")
}

fn unique_backup_path(name: &str) -> Result<PathBuf, InstallError> {
    let base = backups_dir().join(name);
    std::fs::create_dir_all(&base)?;
    let ts = now_unix();
    let first = base.join(ts.to_string());
    if std::fs::symlink_metadata(&first).is_err() {
        return Ok(first);
    }
    (1..10_000u32)
        .map(|i| base.join(format!("{ts}-{i}")))
        .find(|cand| std::fs::symlink_metadata(cand).is_err())
        .ok_or_else(|| InstallError::Io(std::io::Error::other("could not allocate backup path")))
}

fn copy_tree(src: &Path, dst: &Path) -> Result<(), InstallError> {
    if !src.is_dir() {
        return Err(InstallError::NoSkillFound(format!(
            "skill directory not found: {}",
            src.display()
        )));
    }
    copy_dir_all(src, dst).map_err(|e| {
        let _ = remove_any(dst);
        InstallError::Io(std::io::Error::other(format!(
            "copy {} -> {}: {e}",
            src.display(),
            dst.display()
        )))
    })
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in WalkDir::new(src)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.file_name() != OsStr::new(".git"))
    {
        let entry = entry.map_err(std::io::Error::other)?;
        let path = entry.path();
        if path == src {
            continue;
        }
        let rel = path.strip_prefix(src).map_err(std::io::Error::other)?;
        let target = dst.join(rel);
        let ft = entry.file_type();
        if ft.is_dir() {
            std::fs::create_dir_all(&target)?;
        } else if ft.is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(path, &target)?;
        }
    }
    Ok(())
}

fn move_path(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    let md = std::fs::symlink_metadata(src)?;
    let res = if md.is_dir() {
        copy_dir_all(src, dst)
    } else {
        std::fs::copy(src, dst).map(|_| ())
    };
    if let Err(e) = res {
        let _ = remove_any(dst);
        return Err(e);
    }
    if md.is_dir() {
        std::fs::remove_dir_all(src)
    } else {
        std::fs::remove_file(src)
    }
}

fn remove_any(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(md) if md.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
