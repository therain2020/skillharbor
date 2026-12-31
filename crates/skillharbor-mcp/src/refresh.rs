//! Lightweight, non-blocking, TTL-throttled catalog repository refresher.
//!
//! Runs `git -C <catalog_repo> pull --ff-only` in the background with strict timeouts and
//! silent error degradation so offline or air-gapped MCP sessions never block or fail.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use skillharbor_core::github::active_ca_bundle;
use skillharbor_core::now_unix;

use crate::ServerConfig;

pub const DEFAULT_AUTO_SYNC_TTL_SECS: u64 = 1800;
pub const AUTO_SYNC_TTL_ENV: &str = "HARBOR_AUTO_SYNC_TTL_SECS";
pub const DEFAULT_REFRESH_TIMEOUT_SECS: u64 = 8;

/// Parses `HARBOR_AUTO_SYNC_TTL_SECS`, defaulting to 1800 seconds when unset or invalid.
/// A value of `0` disables automatic background refresh.
pub fn resolve_auto_sync_ttl_secs() -> u64 {
    match std::env::var(AUTO_SYNC_TTL_ENV) {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                DEFAULT_AUTO_SYNC_TTL_SECS
            } else {
                trimmed
                    .parse::<u64>()
                    .unwrap_or(DEFAULT_AUTO_SYNC_TTL_SECS)
            }
        }
        Err(_) => DEFAULT_AUTO_SYNC_TTL_SECS,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshOutcome {
    SkippedDisabled,
    SkippedNotGitRepo,
    SkippedThrottled,
    SkippedInFlight,
    Pulled,
    Failed,
    TimedOut,
}

#[derive(Debug)]
pub struct CatalogRefresher {
    catalog_repo: PathBuf,
    github_token: Option<String>,
    ttl_secs: u64,
    timeout: Duration,
    last_attempt_unix: AtomicU64,
    in_flight: AtomicBool,
}

struct InFlightGuard<'a>(&'a AtomicBool);

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct OwnedInFlightGuard(Arc<CatalogRefresher>);

impl Drop for OwnedInFlightGuard {
    fn drop(&mut self) {
        self.0.in_flight.store(false, Ordering::Release);
    }
}

impl CatalogRefresher {
    pub fn from_config(cfg: &ServerConfig) -> Self {
        Self::new(
            cfg.catalog_repo.clone(),
            cfg.github_token.clone(),
            resolve_auto_sync_ttl_secs(),
        )
    }

    pub fn new(catalog_repo: PathBuf, github_token: Option<String>, ttl_secs: u64) -> Self {
        Self {
            catalog_repo,
            github_token,
            ttl_secs,
            timeout: Duration::from_secs(DEFAULT_REFRESH_TIMEOUT_SECS),
            last_attempt_unix: AtomicU64::new(0),
            in_flight: AtomicBool::new(false),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn ttl_secs(&self) -> u64 {
        self.ttl_secs
    }

    fn claim_refresh(&self) -> Result<(), RefreshOutcome> {
        if self.ttl_secs == 0 {
            return Err(RefreshOutcome::SkippedDisabled);
        }
        if !self.catalog_repo.join(".git").exists() {
            return Err(RefreshOutcome::SkippedNotGitRepo);
        }
        let now = now_unix();
        let last = self.last_attempt_unix.load(Ordering::Acquire);
        if last != 0 && now.saturating_sub(last) < self.ttl_secs {
            return Err(RefreshOutcome::SkippedThrottled);
        }
        if self
            .in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(RefreshOutcome::SkippedInFlight);
        }
        let last_after = self.last_attempt_unix.load(Ordering::Acquire);
        if last_after != 0 && now.saturating_sub(last_after) < self.ttl_secs {
            self.in_flight.store(false, Ordering::Release);
            return Err(RefreshOutcome::SkippedThrottled);
        }
        self.last_attempt_unix.store(now.max(1), Ordering::Release);
        Ok(())
    }

    fn resolved_token(&self) -> Option<String> {
        self.github_token
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                std::env::var("GITHUB_TOKEN")
                    .ok()
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
            })
    }

    fn execute_pull(&self) -> RefreshOutcome {
        let mut cmd = Command::new("git");
        cmd.env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .arg("-C")
            .arg(&self.catalog_repo);

        if let Some(ca_path) = active_ca_bundle() {
            let mut opt = OsString::from("http.sslCAInfo=");
            opt.push(ca_path.as_os_str());
            cmd.arg("-c").arg(opt);
        }

        if let Some(token) = self.resolved_token() {
            cmd.arg("-c")
                .arg(format!("http.extraHeader=Authorization: Bearer {token}"));
        }

        cmd.args(["pull", "--ff-only", "--quiet"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let Ok(mut child) = cmd.spawn() else {
            return RefreshOutcome::Failed;
        };

        let deadline = Instant::now() + self.timeout;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return if status.success() {
                        RefreshOutcome::Pulled
                    } else {
                        RefreshOutcome::Failed
                    };
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return RefreshOutcome::TimedOut;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return RefreshOutcome::Failed;
                }
            }
        }
    }

    /// Synchronously attempts a fast-forward pull when enabled, backed by `.git`, and past TTL.
    /// All network, git, and timeout errors are silently mapped to a `RefreshOutcome`.
    pub fn refresh_if_due(&self) -> RefreshOutcome {
        if let Err(outcome) = self.claim_refresh() {
            return outcome;
        }
        let _guard = InFlightGuard(&self.in_flight);
        self.execute_pull()
    }

    /// Spawns a background fast-forward pull without blocking the caller when due.
    /// Returns `true` if a background refresh was scheduled.
    pub fn spawn_if_due(self: &Arc<Self>) -> bool {
        if self.claim_refresh().is_err() {
            return false;
        }
        let guard = OwnedInFlightGuard(Arc::clone(self));
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ = tokio::task::spawn_blocking(move || {
                    let _guard = guard;
                    let _ = _guard.0.execute_pull();
                })
                .await;
            });
        } else {
            std::thread::spawn(move || {
                let _guard = guard;
                let _ = _guard.0.execute_pull();
            });
        }
        true
    }
}
