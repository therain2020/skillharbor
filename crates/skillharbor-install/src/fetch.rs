use std::ffi::OsStr;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::read::GzDecoder;
use skillharbor_core::hash::hash_directory;
use skillharbor_core::manifest::{SkillManifest, SKILL_FILE_NAME};
use skillharbor_core::source::SourceRef;
use skillharbor_core::SkillharborError;
use walkdir::WalkDir;

use crate::{FetchedSkill, InstallError, InstallSource};

const API_TIMEOUT: Duration = Duration::from_secs(8);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// LocalDir: validate manifest + hash, no copy.
/// GitHub: download tarball, extract into `work_dir`, locate skill dir, validate.
pub fn fetch_skill(source: &InstallSource, work_dir: &Path) -> Result<FetchedSkill, InstallError> {
    match source {
        InstallSource::LocalDir(path) => fetch_local(path),
        InstallSource::GitHub {
            repo,
            git_ref,
            subpath,
        } => fetch_github(repo, git_ref, subpath.as_deref(), work_dir),
    }
}

fn fetch_local(path: &Path) -> Result<FetchedSkill, InstallError> {
    let dir = local_skill_dir(path)?;
    let manifest = SkillManifest::from_path(&dir)?;
    if manifest.name.trim().is_empty() {
        return Err(InstallError::Manifest(SkillharborError::Manifest(
            "missing `name`".into(),
        )));
    }
    let content_hash = hash_directory(&dir)?;
    Ok(FetchedSkill {
        manifest,
        source: SourceRef::Local {
            path: dir.to_string_lossy().into_owned(),
        },
        dir,
        source_commit: None,
        content_hash,
    })
}

fn local_skill_dir(path: &Path) -> Result<PathBuf, InstallError> {
    let md = std::fs::metadata(path).map_err(|_| {
        InstallError::NoSkillFound(format!("local skill path not found: {}", path.display()))
    })?;
    let dir = if md.is_dir() {
        path.to_path_buf()
    } else {
        let file_name = path.file_name().and_then(OsStr::to_str).unwrap_or("");
        if !file_name.eq_ignore_ascii_case(SKILL_FILE_NAME) {
            return Err(InstallError::NoSkillFound(format!(
                "expected a directory or {} but got {}",
                SKILL_FILE_NAME,
                path.display()
            )));
        }
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    };
    if !dir.join(SKILL_FILE_NAME).is_file() {
        return Err(InstallError::NoSkillFound(format!(
            "no {} in {}",
            SKILL_FILE_NAME,
            dir.display()
        )));
    }
    Ok(dir)
}

fn fetch_github(
    repo: &str,
    git_ref: &str,
    subpath: Option<&str>,
    work_dir: &Path,
) -> Result<FetchedSkill, InstallError> {
    let resolved = resolve_commit_sha(repo, git_ref);
    let fetch_ref = resolved.unwrap_or_else(|| git_ref.to_string());
    let bytes = download_tarball(repo, &fetch_ref)?;
    std::fs::create_dir_all(work_dir)?;

    let mut archive = tar::Archive::new(GzDecoder::new(Cursor::new(bytes)));
    archive
        .unpack(work_dir)
        .map_err(|e| InstallError::Io(std::io::Error::other(format!("extract tarball: {e}"))))?;

    let dir = match subpath {
        Some(sub) => {
            let root = extracted_root(work_dir);
            let candidate = root.join(sub);
            if !candidate.join(SKILL_FILE_NAME).is_file() {
                return Err(InstallError::NoSkillFound(format!(
                    "no {SKILL_FILE_NAME} at `{sub}` in {repo}@{git_ref}"
                )));
            }
            candidate
        }
        None => locate_skill_dir(work_dir, repo, git_ref)?,
    };

    let manifest = SkillManifest::from_path(&dir)?;
    if manifest.name.trim().is_empty() {
        return Err(InstallError::Manifest(SkillharborError::Manifest(
            "missing `name`".into(),
        )));
    }
    let content_hash = hash_directory(&dir)?;

    Ok(FetchedSkill {
        manifest,
        dir,
        source: SourceRef::GitHub {
            repo: repo.to_string(),
            git_ref: fetch_ref.clone(),
            subpath: subpath.map(ToString::to_string),
        },
        source_commit: Some(fetch_ref),
        content_hash,
    })
}

fn extracted_root(work_dir: &Path) -> PathBuf {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(work_dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    if dirs.len() == 1 {
        dirs.remove(0)
    } else {
        work_dir.to_path_buf()
    }
}

fn locate_skill_dir(work_dir: &Path, repo: &str, git_ref: &str) -> Result<PathBuf, InstallError> {
    let candidates = find_skill_dirs(work_dir);
    match candidates.len() {
        0 => Err(InstallError::NoSkillFound(format!(
            "no {SKILL_FILE_NAME} found in {repo}@{git_ref}"
        ))),
        1 => candidates
            .into_iter()
            .next()
            .ok_or_else(|| InstallError::NoSkillFound(format!("no skill in {repo}@{git_ref}"))),
        _ => {
            let repo_name = repo.rsplit('/').next().unwrap_or(repo);
            let matching: Vec<&PathBuf> = candidates
                .iter()
                .filter(|dir| SkillManifest::from_path(dir).is_ok_and(|m| m.name == repo_name))
                .collect();
            if let [only] = matching.as_slice() {
                return Ok((*only).clone());
            }
            let listed: Vec<String> = candidates
                .iter()
                .map(|p| {
                    p.strip_prefix(work_dir)
                        .unwrap_or(p)
                        .to_string_lossy()
                        .replace('\\', "/")
                })
                .collect();
            Err(InstallError::MultipleSkills(format!(
                "multiple skills found in {repo}@{git_ref}: {}",
                listed.join(", ")
            )))
        }
    }
}

fn find_skill_dirs(work_dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = WalkDir::new(work_dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.file_name() != OsStr::new(".git"))
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_dir() && e.path().join(SKILL_FILE_NAME).is_file())
        .map(|e| e.path().to_path_buf())
        .collect();
    all.sort_by(|a, b| {
        a.components()
            .count()
            .cmp(&b.components().count())
            .then_with(|| a.cmp(b))
    });
    let mut kept: Vec<PathBuf> = Vec::new();
    for candidate in all {
        if !kept.iter().any(|k| candidate.starts_with(k)) {
            kept.push(candidate);
        }
    }
    kept.sort();
    kept
}

fn build_client(timeout: Duration) -> Result<reqwest::blocking::Client, InstallError> {
    let mut builder = reqwest::blocking::Client::builder()
        .user_agent("skillharbor")
        .timeout(timeout)
        .connect_timeout(CONNECT_TIMEOUT);
    if let Some(ca_path) = skillharbor_core::github::active_ca_bundle() {
        if let Ok(pem_bytes) = std::fs::read(&ca_path) {
            if let Ok(certs) = reqwest::Certificate::from_pem_bundle(&pem_bytes) {
                for cert in certs {
                    builder = builder.add_root_certificate(cert);
                }
            } else if let Ok(cert) = reqwest::Certificate::from_pem(&pem_bytes) {
                builder = builder.add_root_certificate(cert);
            }
        }
    }
    builder
        .build()
        .map_err(|e| InstallError::Http(format!("build HTTP client: {e}")))
}

fn github_token() -> Option<String> {
    let token = std::env::var("GITHUB_TOKEN").ok()?;
    let token = token.trim().to_string();
    if token.is_empty() {
        None
    } else {
        Some(token)
    }
}

fn resolve_commit_sha(repo: &str, git_ref: &str) -> Option<String> {
    let client = build_client(API_TIMEOUT).ok()?;
    let api_base = skillharbor_core::github::github_api_base(None);
    let url = format!("{api_base}/repos/{repo}/commits/{git_ref}");
    let mut req = client
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/vnd.github.sha")
        .header(reqwest::header::ACCEPT_ENCODING, "identity");
    if let Some(token) = github_token() {
        req = req.header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let resp = req.send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().ok()?;
    let trimmed = body.trim();
    if trimmed.len() >= 7 && trimmed.len() <= 64 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(trimmed.to_string());
    }
    let parsed: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let sha = parsed.get("sha")?.as_str()?.trim();
    if sha.len() < 7 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(sha.to_string())
}

fn download_tarball(repo: &str, git_ref: &str) -> Result<Vec<u8>, InstallError> {
    let client = build_client(DOWNLOAD_TIMEOUT)?;
    let url = skillharbor_core::github::github_tarball_url(None, repo, git_ref);
    let mut req = client.get(&url);
    if let Some(token) = github_token() {
        req = req.header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let mut resp = req
        .send()
        .map_err(|e| InstallError::Http(format!("GET {url}: {e}")))?;
    if !resp.status().is_success() {
        return Err(InstallError::Http(format!(
            "GET {url}: HTTP status {}",
            resp.status()
        )));
    }
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut resp, &mut buf)
        .map_err(|e| InstallError::Http(format!("read tarball: {e}")))?;
    Ok(buf)
}
