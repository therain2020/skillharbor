use std::env;
use std::path::PathBuf;

pub const DEFAULT_API_BASE: &str = "https://api.github.com";
pub const DEFAULT_RAW_BASE: &str = "https://raw.githubusercontent.com";
pub const DEFAULT_WEB_BASE: &str = "https://github.com";

const CA_BUNDLE_ENV_KEYS: &[&str] = &[
    "HARBOR_CA_BUNDLE",
    "SSL_CERT_FILE",
    "REQUESTS_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
];

fn non_empty_env(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn normalize_host(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    }
}

fn is_public_github_host(host: &str) -> bool {
    let lower = host
        .trim()
        .trim_end_matches('/')
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .to_ascii_lowercase();
    lower == "github.com" || lower == "www.github.com"
}

/// Resolves the GitHub REST API base URL (no trailing slash).
///
/// Priority: explicit `host` > `HARBOR_GITHUB_API_URL` > `GITHUB_API_URL`
/// > `HARBOR_GITHUB_HOST` > `https://api.github.com`.
pub fn github_api_base(host: Option<&str>) -> String {
    if let Some(h) = host.map(str::trim).filter(|s| !s.is_empty()) {
        if is_public_github_host(h) {
            return DEFAULT_API_BASE.to_string();
        }
        let base = normalize_host(h);
        if base.ends_with("/api/v3") {
            return base;
        }
        return format!("{base}/api/v3");
    }
    if let Some(url) = non_empty_env("HARBOR_GITHUB_API_URL")
        .or_else(|| non_empty_env("GITHUB_API_URL"))
    {
        return url.trim_end_matches('/').to_string();
    }
    if let Some(h) = non_empty_env("HARBOR_GITHUB_HOST") {
        return github_api_base(Some(&h));
    }
    DEFAULT_API_BASE.to_string()
}

/// Resolves the GitHub raw content base URL (no trailing slash).
///
/// Priority: explicit `host` > `HARBOR_GITHUB_RAW_URL` > `HARBOR_GITHUB_HOST`
/// > `https://raw.githubusercontent.com`.
pub fn github_raw_base(host: Option<&str>) -> String {
    if let Some(h) = host.map(str::trim).filter(|s| !s.is_empty()) {
        if is_public_github_host(h) {
            return DEFAULT_RAW_BASE.to_string();
        }
        let base = normalize_host(h);
        let stripped = base.strip_suffix("/api/v3").unwrap_or(&base);
        return format!("{stripped}/raw");
    }
    if let Some(url) = non_empty_env("HARBOR_GITHUB_RAW_URL") {
        return url.trim_end_matches('/').to_string();
    }
    if let Some(h) = non_empty_env("HARBOR_GITHUB_HOST") {
        return github_raw_base(Some(&h));
    }
    DEFAULT_RAW_BASE.to_string()
}

/// Resolves the GitHub web base URL (no trailing slash).
pub fn github_web_base(host: Option<&str>) -> String {
    if let Some(h) = host.map(str::trim).filter(|s| !s.is_empty()) {
        if is_public_github_host(h) {
            return DEFAULT_WEB_BASE.to_string();
        }
        let base = normalize_host(h);
        return base.strip_suffix("/api/v3").unwrap_or(&base).to_string();
    }
    if let Some(h) = non_empty_env("HARBOR_GITHUB_HOST") {
        return github_web_base(Some(&h));
    }
    DEFAULT_WEB_BASE.to_string()
}

/// Builds the tarball download URL for a repository and ref.
///
/// Uses `codeload.github.com` for public GitHub and `{api_base}/repos/{repo}/tarball/{ref}`
/// for GitHub Enterprise / custom hosts.
pub fn github_tarball_url(host: Option<&str>, repo: &str, git_ref: &str) -> String {
    let api_base = github_api_base(host);
    if api_base == DEFAULT_API_BASE {
        format!("https://codeload.github.com/{repo}/tar.gz/{git_ref}")
    } else {
        format!("{api_base}/repos/{repo}/tarball/{git_ref}")
    }
}

/// Returns the first configured HTTP(S) proxy environment variable, if any.
pub fn active_proxy() -> Option<String> {
    for key in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
        if let Some(val) = non_empty_env(key) {
            return Some(format!("{key}={val}"));
        }
    }
    None
}

/// Resolves an enterprise custom CA PEM bundle path from standard environment variables
/// (`HARBOR_CA_BUNDLE`, `SSL_CERT_FILE`, `REQUESTS_CA_BUNDLE`, `NODE_EXTRA_CA_CERTS`)
/// when the referenced file exists on disk.
pub fn active_ca_bundle() -> Option<PathBuf> {
    for key in CA_BUNDLE_ENV_KEYS {
        if let Some(val) = non_empty_env(key) {
            let path = PathBuf::from(&val);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// Human-readable `KEY=PATH` diagnostic string for an active enterprise CA bundle.
pub fn active_ca_bundle_label() -> Option<String> {
    for key in CA_BUNDLE_ENV_KEYS {
        if let Some(val) = non_empty_env(key) {
            let path = PathBuf::from(&val);
            if path.is_file() {
                return Some(format!("{key}={val}"));
            }
        }
    }
    None
}
