use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use skillharbor_audit::llm::{audit_dir_with_llm, LlmAuditor};
use skillharbor_audit::permissions::{audit_dir_with_permissions, check_permissions};
use skillharbor_audit::scan::{audit_dir, quarantine};
use skillharbor_audit::Decision;
use skillharbor_bench::{load_tasks, run_route_bench, run_synthetic_bench, BenchOptions};
use skillharbor_catalog::init_central_repo;
use skillharbor_catalog::sources::{
    add_source as catalog_add_source, load_sources as catalog_load_sources,
    remove_source as catalog_remove_source, SourceEntry as CatalogSourceEntry,
};
use skillharbor_catalog::sync::{apply_sync, plan_sync, render_pr_body, SyncOptions};
use skillharbor_core::hash::hash_directory;
use skillharbor_core::lock::Scope;
use skillharbor_core::manifest::{SkillManifest, SKILL_FILE_NAME};
use skillharbor_core::paths::{self, Agent};
use skillharbor_core::source::SourceRef;
use skillharbor_evolve::{list_gaps, open_gaps, record_gap, resolve_gap, scaffold_skill};
use skillharbor_format::{lint_dir, normalize_dir, normalize_str, Severity};
use skillharbor_index::embed::{build_vectors, ApiEmbedder, CachedEmbedder, Embedder};
use skillharbor_index::{
    build_index, full_search, index_status, route, RouteOptions, SearchOptions,
};
use skillharbor_install::publish::{publish_skill, registry_list};
use skillharbor_install::sources::{default_registry_root, fetch_with_sources, load_sources};
use skillharbor_install::{install_prepared, list_installed, uninstall_skill, InstallOptions};
use skillharbor_mcp::{
    adopt_local_skills, serve_stdio, setup_mcp_configs, AdoptOptions, ServerConfig, SetupMcpOptions,
};
use skillharbor_site::{build_site, load_scenarios, write_static_artifacts};
use skillharbor_store::ledger::{summarize, why, Event, Ledger};
use skillharbor_store::sign::{
    add_trusted_key, load_trusted_keys, signing_payload, verify_base64, verify_trusted, KeyPair,
};

#[derive(Parser)]
#[command(
    name = "harbor",
    version,
    about = "Agent skill harbor: aggregate, normalize, route and deploy Agent Skills"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, ValueEnum)]
enum AgentArg {
    #[value(alias = "claude-code")]
    Claude,
    #[value(alias = "agents", alias = "cursor")]
    Codex,
    #[value(alias = "vscode-copilot", alias = "github-copilot")]
    Copilot,
    #[value(name = "opencode", alias = "open-code")]
    OpenCode,
    All,
    #[value(alias = "skillharbor", alias = "all-agents")]
    Every,
}

impl From<AgentArg> for Agent {
    fn from(a: AgentArg) -> Self {
        match a {
            AgentArg::Claude => Agent::Claude,
            AgentArg::Codex => Agent::Codex,
            AgentArg::Copilot => Agent::Copilot,
            AgentArg::OpenCode => Agent::OpenCode,
            AgentArg::All => Agent::All,
            AgentArg::Every => Agent::Every,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum ScopeArg {
    Project,
    Global,
}

impl From<ScopeArg> for Scope {
    fn from(s: ScopeArg) -> Self {
        match s {
            ScopeArg::Project => Scope::Project,
            ScopeArg::Global => Scope::Global,
        }
    }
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
    /// Install a skill from a local directory or a GitHub repo
    Install {
        /// Spec: local path, `local:<path>`, `owner/repo[@ref][:subpath]`, `owner/repo#subpath`
        source: String,
        #[arg(long, value_enum, default_value = "project")]
        scope: ScopeArg,
        #[arg(long, value_enum, default_value = "all")]
        agent: AgentArg,
        /// Override project root (project scope) or home dir (global scope)
        #[arg(long)]
        root: Option<PathBuf>,
        /// Optional security scan (legacy 45-rule scan); off by default
        #[arg(long)]
        scan: bool,
        #[arg(long)]
        json: bool,
    },
    /// Uninstall a skill and remove its lockfile entry
    Uninstall {
        name: String,
        #[arg(long, value_enum, default_value = "project")]
        scope: ScopeArg,
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// List installed skills from skills-lock.json
    List {
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Verify installed skills against lockfile hashes and catalog revocation (Kill Switch)
    VerifyLock {
        /// Optional central catalog repo root to check revoked/deprecated/outdated status
        #[arg(long)]
        repo: Option<PathBuf>,
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Statically audit a skill directory and print the compliance verdict
    Audit {
        path: PathBuf,
        /// Also run the optional LLM-assisted audit (HARBOR_LLM_AUDIT_URL)
        #[arg(long)]
        llm: bool,
        /// Also enforce the declared permissions manifest (network/exec/fs)
        #[arg(long)]
        permissions: bool,
        #[arg(long)]
        json: bool,
    },
    /// Show declared permissions and static permission violations
    Permissions {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Copy a skill directory into the quarantine area
    Quarantine {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Build or inspect the local skill retrieval index
    Index {
        #[command(subcommand)]
        action: IndexAction,
    },
    /// Search indexed skills; returns metadata only
    Search {
        query: String,
        #[arg(short, long, default_value_t = 5)]
        k: usize,
        #[arg(long)]
        index_dir: Option<PathBuf>,
        /// Harbor central repo root; uses <repo>/catalog/_index/tantivy
        #[arg(long)]
        repo: Option<PathBuf>,
        /// Disable the dense (embedding) half of hybrid retrieval
        #[arg(long)]
        no_dense: bool,
        /// Disable reranking (fell back to raw fused order)
        #[arg(long)]
        no_rerank: bool,
        #[arg(long)]
        json: bool,
    },
    /// Route a task description to the best skills within a hard token budget
    Route {
        query: String,
        #[arg(short, long, default_value_t = 3)]
        k: usize,
        #[arg(long, default_value_t = 300)]
        budget: usize,
        #[arg(long)]
        index_dir: Option<PathBuf>,
        /// Harbor central repo root; uses <repo>/catalog/_index/tantivy
        #[arg(long)]
        repo: Option<PathBuf>,
        #[arg(long)]
        no_dense: bool,
        #[arg(long)]
        no_rerank: bool,
        #[arg(long)]
        json: bool,
    },
    /// Run the MCP stdio server exposing the five skill tools to agents
    Serve {
        /// Harbor central repo root (contains catalog/)
        #[arg(long)]
        repo: Option<PathBuf>,
        /// Agent project root (install target)
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        home: Option<PathBuf>,
    },
    /// Deterministically merge skillharbor MCP server config into VS Code Copilot, OpenCode, and Claude/Codex JSON files
    SetupMcp {
        /// Harbor central repo root (contains catalog/)
        #[arg(long)]
        repo: Option<PathBuf>,
        /// Agent project root
        #[arg(long)]
        root: Option<PathBuf>,
        /// skillharbor data home (defaults to $HARBOR_HOME or ~/.harbor)
        #[arg(long)]
        home: Option<PathBuf>,
        #[arg(long, value_enum, default_value = "every")]
        agent: AgentArg,
        #[arg(long, value_enum, default_value = "project")]
        scope: ScopeArg,
        /// Path to harbor binary written into MCP command
        #[arg(long)]
        bin: Option<PathBuf>,
        /// Optional GitHub Enterprise host (e.g. github.internal.corp)
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Adopt resident local skills from host agent directories into ~/.harbor/adopted/ on-demand BM25 index
    Adopt {
        /// Project root containing .github/skills, .opencode/skills, .claude/skills, or .agents/skills
        #[arg(long)]
        root: Option<PathBuf>,
        /// skillharbor data home (defaults to $HARBOR_HOME or ~/.harbor)
        #[arg(long)]
        home: Option<PathBuf>,
        #[arg(long, value_enum, default_value = "every")]
        agent: AgentArg,
        /// Additional skill names to keep pinned in host directories alongside skill-ops
        #[arg(long)]
        keep: Vec<String>,
        /// Also scan common user-global skill directories matching --agent
        #[arg(long)]
        include_global: bool,
        /// Preview skills that would be adopted without modifying disk
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },
    /// Show the human-readable timeline of recorded actions (god view)
    Timeline {
        #[arg(long)]
        subject: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Explain why skillharbor did something (matches skill name or event id)
    Why {
        query: String,
        #[arg(long)]
        json: bool,
    },
    /// Replay all recorded events
    Replay {
        #[arg(long)]
        json: bool,
    },
    /// Show one recorded event by id
    Trace {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Manage aggregation sources in a harbor central repo (sources.yaml)
    Source {
        #[command(subcommand)]
        action: SourceAction,
    },
    /// Aggregate sources into the catalog (plan by default; --apply writes catalog/)
    Sync {
        #[arg(long)]
        repo: Option<PathBuf>,
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        offline: bool,
        #[arg(long)]
        pr_body: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Write static search artifacts (catalog/_index/search-index.json, stats.json)
    StaticIndex {
        #[arg(long)]
        repo: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Build the static GitHub Pages portal (search, scenario cards, skill pages)
    BuildSite {
        #[arg(long)]
        repo: Option<PathBuf>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// List scenario cards from scenarios.yaml (or built-in defaults)
    Scenarios {
        #[arg(long)]
        repo: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Scaffold a harbor central repository (sources.yaml, workflows, ISSUE templates)
    Init {
        #[arg(default_value = ".")]
        dir: PathBuf,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        json: bool,
    },
    /// Publish an audited skill to the private registry
    Publish {
        path: PathBuf,
        #[arg(long)]
        registry: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Inspect the private registry
    Registry {
        #[command(subcommand)]
        action: RegistryAction,
    },
    /// Generate an ed25519 signing keypair (secret written to a file)
    Keygen {
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Sign a skill directory: writes `<dir>.sig` JSON next to it
    Sign {
        path: PathBuf,
        #[arg(long)]
        key_file: Option<PathBuf>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Manage trusted signing keys
    Trust {
        #[command(subcommand)]
        action: TrustAction,
    },
    /// Verify a skill directory against its signature
    Verify {
        path: PathBuf,
        #[arg(long)]
        sig: Option<PathBuf>,
        #[arg(long)]
        pubkey: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Run the routing benchmark: Hit@1/Hit@k, recall, latency, token budget
    Bench {
        /// Tasks JSONL file (query + expected skill names)
        #[arg(long)]
        tasks: Option<PathBuf>,
        /// Skills library root to index before running tasks
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        index_dir: Option<PathBuf>,
        /// Build the index from --root before running tasks
        #[arg(long)]
        build: bool,
        /// Run a self-contained synthetic benchmark with N generated skills
        #[arg(long)]
        synthetic: Option<usize>,
        #[arg(short, long, default_value_t = 3)]
        k: usize,
        #[arg(long, default_value_t = 300)]
        budget: usize,
        #[arg(long)]
        no_rerank: bool,
        #[arg(long)]
        json: bool,
    },
    /// Record, scaffold and resolve skill gaps (self-evolution loop)
    Gap {
        #[command(subcommand)]
        action: GapAction,
    },
    /// Restore the most recent backup of an installed skill (rollback)
    Rollback {
        name: String,
        #[arg(long, value_enum, default_value = "project")]
        scope: ScopeArg,
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Check a skill against Canonical SKILL.md v1 (non-blocking spec lint)
    Lint {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Normalize a SKILL.md to the canonical v1 format (in place with --fix)
    Convert {
        path: PathBuf,
        #[arg(long)]
        fix: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum GapAction {
    /// Record a missing capability
    Add {
        query: String,
        #[arg(long, default_value = "")]
        reason: String,
        #[arg(long)]
        json: bool,
    },
    /// List recorded gaps
    List {
        #[arg(long)]
        open: bool,
        #[arg(long)]
        json: bool,
    },
    /// Scaffold a candidate skill directory from a gap
    Scaffold {
        id: String,
        #[arg(long, default_value = ".")]
        out: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Mark a gap resolved by a skill name
    Resolve {
        id: String,
        skill: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum TrustAction {
    /// Trust a publisher public key
    Add { name: String, public_key: String },
    /// List trusted keys
    List {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum RegistryAction {
    /// List skills published in the private registry
    List {
        #[arg(long)]
        registry: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SourceAction {
    /// List sources in sources.yaml
    List {
        #[arg(long)]
        repo: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Add or replace a source (kind: dir|github; tier: corp|dept|team)
    Add {
        name: String,
        kind: String,
        location: String,
        #[arg(long)]
        subpath: Option<String>,
        #[arg(long, default_value = "main")]
        branch: String,
        #[arg(long, default_value = "org")]
        visibility: String,
        #[arg(long)]
        team: Option<String>,
        /// Explicit compliance governance tier: corp | dept | team
        #[arg(long)]
        tier: Option<String>,
        #[arg(long, default_value = "commit")]
        on_change: String,
        #[arg(long)]
        repo: Option<PathBuf>,
    },
    /// Remove a source
    Remove {
        name: String,
        #[arg(long)]
        repo: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum IndexAction {
    /// Build or incrementally refresh the index from a skills root
    Build {
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        index_dir: Option<PathBuf>,
        /// Also build dense vectors using HARBOR_EMBED_API_URL
        #[arg(long)]
        vectors: bool,
        #[arg(long)]
        json: bool,
    },
    /// Show index status
    Status {
        #[arg(long)]
        index_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
}

pub fn run() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.cmd {
        Cmd::Parse { path } => cmd_parse(&path),
        Cmd::Doctor => cmd_doctor(),
        Cmd::Install {
            source,
            scope,
            agent,
            root,
            scan,
            json,
        } => cmd_install(&source, scope.into(), agent.into(), root, scan, json),
        Cmd::Uninstall {
            name,
            scope,
            root,
            json,
        } => cmd_uninstall(&name, scope.into(), root, json),
        Cmd::List { root, json } => cmd_list(root, json),
        Cmd::VerifyLock { repo, root, json } => cmd_verify_lock(repo, root, json),
        Cmd::Audit {
            path,
            llm,
            permissions,
            json,
        } => cmd_audit(&path, llm, permissions, json),
        Cmd::Permissions { path, json } => cmd_permissions(&path, json),
        Cmd::Quarantine { path, json } => cmd_quarantine(&path, json),
        Cmd::Index { action } => cmd_index(action),
        Cmd::Search {
            query,
            k,
            index_dir,
            repo,
            no_dense,
            no_rerank,
            json,
        } => cmd_search(&query, k, index_dir, repo, no_dense, no_rerank, json),
        Cmd::Route {
            query,
            k,
            budget,
            index_dir,
            repo,
            no_dense,
            no_rerank,
            json,
        } => cmd_route(
            &query, k, budget, index_dir, repo, no_dense, no_rerank, json,
        ),
        Cmd::Serve { repo, root, home } => cmd_serve(repo, root, home),
        Cmd::SetupMcp {
            repo,
            root,
            home,
            agent,
            scope,
            bin,
            host,
            json,
        } => cmd_setup_mcp(
            repo,
            root,
            home,
            agent.into(),
            scope.into(),
            bin,
            host,
            json,
        ),
        Cmd::Adopt {
            root,
            home,
            agent,
            keep,
            include_global,
            dry_run,
            json,
        } => cmd_adopt(
            root,
            home,
            agent.into(),
            keep,
            include_global,
            dry_run,
            json,
        ),
        Cmd::Timeline {
            subject,
            limit,
            json,
        } => cmd_timeline(subject.as_deref(), limit, json),
        Cmd::Why { query, json } => cmd_why(&query, json),
        Cmd::Replay { json } => cmd_replay(json),
        Cmd::Trace { id, json } => cmd_trace(&id, json),
        Cmd::Source { action } => cmd_source(action),
        Cmd::Sync {
            repo,
            apply,
            source,
            offline,
            pr_body,
            json,
        } => cmd_sync(repo, apply, source, offline, pr_body, json),
        Cmd::Init { dir, force, json } => cmd_init(&dir, force, json),
        Cmd::Scenarios { repo, json } => cmd_scenarios(repo, json),
        Cmd::StaticIndex { repo, json } => cmd_static_index(repo, json),
        Cmd::BuildSite { repo, out, json } => cmd_build_site(repo, out, json),
        Cmd::Publish {
            path,
            registry,
            json,
        } => cmd_publish(&path, registry, json),
        Cmd::Registry { action } => cmd_registry(action),
        Cmd::Keygen { out, json } => cmd_keygen(out, json),
        Cmd::Sign {
            path,
            key_file,
            out,
            json,
        } => cmd_sign(&path, key_file, out, json),
        Cmd::Trust { action } => cmd_trust(action),
        Cmd::Verify {
            path,
            sig,
            pubkey,
            json,
        } => cmd_verify(&path, sig, pubkey.as_deref(), json),
        Cmd::Bench {
            tasks,
            root,
            index_dir,
            build,
            synthetic,
            k,
            budget,
            no_rerank,
            json,
        } => cmd_bench(
            tasks, root, index_dir, build, synthetic, k, budget, no_rerank, json,
        ),
        Cmd::Gap { action } => cmd_gap(action),
        Cmd::Rollback {
            name,
            scope,
            root,
            json,
        } => cmd_rollback(&name, scope.into(), root, json),
        Cmd::Lint { path, json } => cmd_lint(&path, json),
        Cmd::Convert { path, fix, json } => cmd_convert(&path, fix, json),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn resolve_root(root: Option<PathBuf>, scope: Scope) -> Result<PathBuf, String> {
    if let Some(r) = root {
        return Ok(r);
    }
    match scope {
        Scope::Project => std::env::current_dir().map_err(|e| format!("cannot resolve cwd: {e}")),
        Scope::Global => Ok(paths::home_dir()),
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
    let home = paths::skillharbor_home();
    let host_env = skillharbor_core::env::HostEnvironment::detect();
    let out = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "skillharbor_home": home.to_string_lossy(),
        "exists": home.exists(),
        "library": paths::library_dir().to_string_lossy(),
        "adopted": paths::adopted_dir().to_string_lossy(),
        "index": paths::index_dir().to_string_lossy(),
        "ledger": paths::ledger_file().to_string_lossy(),
        "github_web_base": skillharbor_core::github::github_web_base(None),
        "github_api_base": skillharbor_core::github::github_api_base(None),
        "github_raw_base": skillharbor_core::github::github_raw_base(None),
        "ca_bundle": skillharbor_core::github::active_ca_bundle_label(),
        "host_environment": host_env,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn resolve_catalog_skill_dir(
    repo: &Path,
    ce: &skillharbor_catalog::catalog::CatalogEntry,
) -> PathBuf {
    let normalized = ce.path.trim().replace('\\', "/");
    let rel_trimmed = normalized.trim_matches('/');
    let rel_path = Path::new(rel_trimmed);
    let is_safe = !rel_trimmed.is_empty()
        && !rel_path.is_absolute()
        && rel_path.components().all(|c| {
            matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        });
    if is_safe {
        let candidate = repo.join(rel_trimmed);
        if candidate.is_dir() {
            return candidate;
        }
    }
    repo.join(skillharbor_catalog::catalog::CATALOG_DIR)
        .join(&ce.name)
}

fn expected_catalog_hash_for_verify(
    repo: &Path,
    ce: &skillharbor_catalog::catalog::CatalogEntry,
) -> String {
    if let Some(hash) = ce.catalog_hash.as_deref().filter(|s| !s.is_empty()) {
        return hash.to_string();
    }
    if !ce.visibility.trim().eq_ignore_ascii_case("restricted") {
        let dir = resolve_catalog_skill_dir(repo, ce);
        if dir.is_dir() {
            if let Ok(hash) = hash_directory(&dir) {
                return hash;
            }
        }
    }
    ce.expected_installed_hash().to_string()
}

fn evaluate_verify_lock(
    repo: Option<&Path>,
    root: &Path,
) -> Result<(Vec<serde_json::Value>, usize), String> {
    let lock = list_installed(root).map_err(|e| e.to_string())?;
    let manifest = match repo {
        Some(r) => Some(skillharbor_catalog::catalog::load_manifest(r).map_err(|e| e.to_string())?),
        None => None,
    };
    let mut reports = Vec::new();
    let mut blocked = 0usize;
    for entry in &lock.skills {
        let installed = PathBuf::from(&entry.installed_path);
        let abs = if installed.is_absolute() {
            installed
        } else {
            root.join(installed)
        };
        let mut issues = Vec::new();
        if !abs.is_dir() {
            issues.push("missing_dir".to_string());
        } else if let Ok(actual) = hash_directory(&abs) {
            if actual != entry.content_hash {
                issues.push(format!(
                    "hash_mismatch: expected {}, got {actual}",
                    entry.content_hash
                ));
            }
        }
        if let (Some(repo_root), Some(m)) = (repo, manifest.as_ref()) {
            if let Some(ce) = m.entries.iter().find(|e| e.name == entry.name) {
                if ce.revoked {
                    let reason = ce.revoked_reason.as_deref().unwrap_or("revoked upstream");
                    issues.push(format!("revoked: {reason}"));
                } else if ce.deprecated {
                    issues.push("deprecated".to_string());
                } else {
                    let expected = expected_catalog_hash_for_verify(repo_root, ce);
                    if !expected.is_empty() && expected != entry.content_hash {
                        issues.push("outdated".to_string());
                    }
                }
            }
        }
        let status = if issues.iter().any(|i| i.starts_with("revoked")) {
            "revoked"
        } else if issues
            .iter()
            .any(|i| i.starts_with("hash_mismatch") || i == "missing_dir")
        {
            "tampered"
        } else if !issues.is_empty() {
            "warning"
        } else {
            "ok"
        };
        if matches!(status, "revoked" | "tampered") {
            blocked += 1;
        }
        reports.push(serde_json::json!({
            "name": entry.name,
            "status": status,
            "installed_path": entry.installed_path,
            "issues": issues,
        }));
    }
    Ok((reports, blocked))
}

fn cmd_verify_lock(repo: Option<PathBuf>, root: Option<PathBuf>, json: bool) -> Result<(), String> {
    let root = resolve_root(root, Scope::Project)?;
    let (reports, blocked) = evaluate_verify_lock(repo.as_deref(), &root)?;
    if json {
        let out = serde_json::json!({
            "checked": reports.len(),
            "blocked": blocked,
            "skills": reports,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else if reports.is_empty() {
        println!("no installed skills to verify");
    } else {
        for r in &reports {
            let name = r["name"].as_str().unwrap_or("");
            let status = r["status"].as_str().unwrap_or("ok");
            let issues = r["issues"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str())
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .unwrap_or_default();
            if issues.is_empty() {
                println!("[{status}] {name}");
            } else {
                println!("[{status}] {name}: {issues}");
            }
        }
    }
    if blocked > 0 {
        return Err(format!(
            "{blocked} skill verification blocker(s) found (revoked or tampered)"
        ));
    }
    Ok(())
}

fn cmd_install(
    source: &str,
    scope: Scope,
    agent: Agent,
    root: Option<PathBuf>,
    scan: bool,
    json: bool,
) -> Result<(), String> {
    let root = resolve_root(root, scope)?;
    let sources_path = paths::skillharbor_home().join("sources.json");
    let sources = load_sources(&sources_path).map_err(|e| e.to_string())?;
    let registry_root = default_registry_root();
    let work = tempfile::tempdir().map_err(|e| e.to_string())?;
    let fetched = fetch_with_sources(source, work.path(), &sources, &registry_root)
        .map_err(|e| e.to_string())?;
    let scan_decision = if scan {
        let verdict = audit_dir(&fetched.dir).map_err(|e| e.to_string())?;
        Some(match verdict.decision {
            Decision::Allow => "allow".to_string(),
            Decision::Warn => "warn".to_string(),
            Decision::Deny => "deny".to_string(),
        })
    } else {
        None
    };
    let res = install_prepared(
        &fetched,
        &InstallOptions {
            root,
            scope,
            agent,
            audit: scan_decision.clone(),
        },
    )
    .map_err(|e| e.to_string())?;
    open_ledger()
        .append(
            "install",
            "cli",
            Some(&res.name),
            serde_json::json!({
                "source": source,
                "content_hash": res.content_hash,
                "installed_paths": res.installed_paths.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
                "scan": scan_decision,
                "replaced": res.replaced,
            }),
        )
        .ok();
    if json {
        let out = serde_json::json!({
            "name": res.name,
            "installed_paths": res.installed_paths.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
            "content_hash": res.content_hash,
            "source_commit": res.source_commit,
            "replaced": res.replaced,
            "scan": scan_decision,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        let paths = res
            .installed_paths
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "installed {} -> {} ({}){}",
            res.name,
            paths,
            res.content_hash,
            scan_decision
                .as_deref()
                .map(|d| format!(" [scan: {d}]"))
                .unwrap_or_default()
        );
    }
    Ok(())
}

fn cmd_uninstall(
    name: &str,
    scope: Scope,
    root: Option<PathBuf>,
    json: bool,
) -> Result<(), String> {
    let root = resolve_root(root, scope)?;
    let removed = uninstall_skill(name, &root, scope).map_err(|e| e.to_string())?;
    open_ledger()
        .append(
            "uninstall",
            "cli",
            Some(name),
            serde_json::json!({
                "installed_path": removed.installed_path,
                "content_hash": removed.content_hash,
            }),
        )
        .ok();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&removed).map_err(|e| e.to_string())?
        );
    } else {
        println!("uninstalled {} ({})", removed.name, removed.installed_path);
    }
    Ok(())
}

fn cmd_list(root: Option<PathBuf>, json: bool) -> Result<(), String> {
    let root = match root {
        Some(r) => r,
        None => std::env::current_dir().map_err(|e| format!("cannot resolve cwd: {e}"))?,
    };
    let lock = list_installed(&root).map_err(|e| e.to_string())?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&lock).map_err(|e| e.to_string())?
        );
    } else if lock.skills.is_empty() {
        println!("no skills installed in {}", root.display());
    } else {
        for s in &lock.skills {
            println!(
                "{}\t{}\t{}\t{}",
                s.name,
                s.installed_path,
                s.source.describe(),
                s.content_hash
            );
        }
    }
    Ok(())
}

fn cmd_audit(path: &Path, llm: bool, permissions: bool, json: bool) -> Result<(), String> {
    let verdict = if llm {
        let auditor =
            LlmAuditor::from_env().ok_or_else(|| "HARBOR_LLM_AUDIT_URL is not set".to_string())?;
        let cache_dir = paths::skillharbor_home().join("cache").join("llm-audit");
        let (verdict, _llm) =
            audit_dir_with_llm(path, &auditor, Some(&cache_dir)).map_err(|e| e.to_string())?;
        verdict
    } else if permissions {
        audit_dir_with_permissions(path).map_err(|e| e.to_string())?
    } else {
        audit_dir(path).map_err(|e| e.to_string())?
    };
    let decision = match verdict.decision {
        Decision::Allow => "allow",
        Decision::Warn => "warn",
        Decision::Deny => "deny",
    };
    open_ledger()
        .append(
            "audit",
            "cli",
            None,
            serde_json::json!({
                "path": path.to_string_lossy(),
                "decision": decision,
                "score": verdict.score,
                "findings": verdict.findings.len(),
            }),
        )
        .ok();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&verdict).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "decision: {} (score {}, files scanned: {})",
            decision, verdict.score, verdict.scanned_files
        );
        for f in &verdict.findings {
            println!(
                "  [{}] {} {}:{} {} — {}",
                f.severity.as_str(),
                f.rule_id,
                f.file,
                f.line,
                f.category,
                f.excerpt
            );
        }
    }
    Ok(())
}

fn cmd_permissions(path: &Path, json: bool) -> Result<(), String> {
    let check = check_permissions(path).map_err(|e| e.to_string())?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&check).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "declared: network={} exec={:?} fs={:?}",
            check.declared.network, check.declared.exec, check.declared.fs
        );
        if check.violations.is_empty() {
            println!("no permission violations");
        } else {
            for v in &check.violations {
                println!("[{}] {} — {}", v.rule_id, v.file, v.message);
            }
        }
    }
    Ok(())
}

fn cmd_quarantine(path: &Path, json: bool) -> Result<(), String> {
    let verdict = audit_dir(path).map_err(|e| e.to_string())?;
    let dest = quarantine(path, &paths::quarantine_dir()).map_err(|e| e.to_string())?;
    open_ledger()
        .append(
            "quarantine",
            "cli",
            None,
            serde_json::json!({
                "path": path.to_string_lossy(),
                "destination": dest.to_string_lossy(),
                "decision": verdict.decision,
            }),
        )
        .ok();
    if json {
        let out = serde_json::json!({
            "quarantined_to": dest.to_string_lossy(),
            "decision": verdict.decision,
            "score": verdict.score,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!("quarantined -> {}", dest.display());
    }
    Ok(())
}

fn cmd_index(action: IndexAction) -> Result<(), String> {
    match action {
        IndexAction::Build {
            root,
            index_dir,
            vectors,
            json,
        } => {
            let skills_root = root.unwrap_or_else(paths::library_dir);
            let idx = index_dir.unwrap_or_else(paths::index_dir);
            let stats = build_index(&skills_root, &idx).map_err(|e| e.to_string())?;
            let mut vector_count: Option<usize> = None;
            if vectors {
                let api = ApiEmbedder::from_env().ok_or_else(|| {
                    "HARBOR_EMBED_API_URL is not set; cannot build dense vectors".to_string()
                })?;
                let cached = CachedEmbedder::new(api, paths::embed_cache_dir());
                let embedder: &dyn Embedder = &cached;
                vector_count = Some(build_vectors(&idx, embedder).map_err(|e| e.to_string())?);
            }
            if json {
                let mut out = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
                if let Some(n) = vector_count {
                    out["vectors"] = serde_json::json!(n);
                }
                println!(
                    "{}",
                    serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "indexed {} of {} skills ({} unchanged, {} removed) in {} ms",
                    stats.indexed, stats.total, stats.skipped, stats.removed, stats.duration_ms
                );
                if let Some(n) = vector_count {
                    println!("vectors: {n} skills embedded");
                }
            }
            Ok(())
        }
        IndexAction::Status { index_dir, json } => {
            let idx = index_dir.unwrap_or_else(paths::index_dir);
            let status = index_status(&idx).map_err(|e| e.to_string())?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).map_err(|e| e.to_string())?
                );
            } else if !status.exists {
                println!("index not built ({})", idx.display());
            } else {
                println!(
                    "index: {} docs, skills_root={:?}, last_built_unix={:?}",
                    status.docs, status.skills_root, status.last_built_unix
                );
            }
            Ok(())
        }
    }
}

fn catalog_index_dir(repo: &Path) -> PathBuf {
    repo.join("catalog").join("_index").join("tantivy")
}

fn cmd_search(
    query: &str,
    k: usize,
    index_dir: Option<PathBuf>,
    repo: Option<PathBuf>,
    no_dense: bool,
    no_rerank: bool,
    json: bool,
) -> Result<(), String> {
    let idx = match (repo, index_dir) {
        (Some(r), _) => catalog_index_dir(&r),
        (None, Some(i)) => i,
        (None, None) => paths::index_dir(),
    };
    let opts = SearchOptions {
        k,
        use_dense: !no_dense,
        use_rerank: !no_rerank,
    };
    let hits = full_search(&idx, query, &opts).map_err(|e| e.to_string())?;
    open_ledger()
        .append(
            "search",
            "cli",
            None,
            serde_json::json!({
                "query": query,
                "k": k,
                "results": hits.iter().map(|h| h.name.clone()).collect::<Vec<_>>(),
            }),
        )
        .ok();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&hits).map_err(|e| e.to_string())?
        );
    } else if hits.is_empty() {
        println!("no matches");
    } else {
        for h in &hits {
            println!("{:.4}\t{}\t{}\t{}", h.score, h.name, h.description, h.path);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn cmd_route(
    query: &str,
    k: usize,
    budget: usize,
    index_dir: Option<PathBuf>,
    repo: Option<PathBuf>,
    no_dense: bool,
    no_rerank: bool,
    json: bool,
) -> Result<(), String> {
    let idx = match (repo, index_dir) {
        (Some(r), _) => catalog_index_dir(&r),
        (None, Some(i)) => i,
        (None, None) => paths::index_dir(),
    };
    let opts = RouteOptions {
        k,
        token_budget: budget,
        use_dense: !no_dense,
        use_rerank: !no_rerank,
    };
    let res = route(&idx, query, &opts).map_err(|e| e.to_string())?;
    open_ledger()
        .append(
            "route",
            "cli",
            None,
            serde_json::json!({
                "query": query,
                "k": k,
                "budget": budget,
                "tokens": res.estimated_tokens,
                "results": res.skills.iter().map(|s| s.name.clone()).collect::<Vec<_>>(),
            }),
        )
        .ok();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&res).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "strategy: {} | tokens: {}/{}",
            res.strategy, res.estimated_tokens, budget
        );
        for s in &res.skills {
            println!(
                "{:.4}\t{}\t[{}] {} tokens\t{}",
                s.score, s.name, s.reason, s.estimated_tokens, s.description
            );
        }
    }
    Ok(())
}

fn cmd_serve(
    repo: Option<PathBuf>,
    root: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Result<(), String> {
    let mut cfg = ServerConfig::from_env();
    if let Some(r) = repo {
        cfg.catalog_repo = r;
    }
    if let Some(r) = root {
        cfg.root = r;
    }
    if let Some(h) = home {
        cfg.home = h;
    }
    let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    rt.block_on(serve_stdio(cfg)).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
fn cmd_setup_mcp(
    repo: Option<PathBuf>,
    root: Option<PathBuf>,
    home: Option<PathBuf>,
    agent: Agent,
    scope: Scope,
    bin: Option<PathBuf>,
    host: Option<String>,
    json: bool,
) -> Result<(), String> {
    let mut cfg = ServerConfig::from_env();
    if let Some(r) = repo {
        cfg.catalog_repo = r;
    }
    if let Some(r) = root {
        cfg.root = r;
    } else {
        cfg.root = resolve_root(None, scope)?;
    }
    if let Some(h) = home {
        cfg.home = h;
    }
    let opts = SetupMcpOptions::from_server_config(&cfg, agent, scope, bin, host);
    let written = setup_mcp_configs(&opts)?;
    open_ledger()
        .append(
            "setup-mcp",
            "cli",
            None,
            serde_json::json!({
                "agent": agent.as_str(),
                "scope": format!("{scope:?}").to_ascii_lowercase(),
                "files": written.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
            }),
        )
        .ok();
    if json {
        let out = serde_json::json!({
            "agent": agent.as_str(),
            "written": written.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        for p in &written {
            println!("configured MCP client -> {}", p.display());
        }
    }
    Ok(())
}

fn cmd_adopt(
    root: Option<PathBuf>,
    home: Option<PathBuf>,
    agent: Agent,
    keep: Vec<String>,
    include_global: bool,
    dry_run: bool,
    json: bool,
) -> Result<(), String> {
    let root = resolve_root(root, Scope::Project)?;
    let home = home.unwrap_or_else(paths::skillharbor_home);
    let report = adopt_local_skills(&AdoptOptions {
        root,
        home,
        agent,
        keep,
        include_global,
        dry_run,
    })?;
    if !dry_run {
        open_ledger()
            .append(
                "adopt",
                "cli",
                None,
                serde_json::json!({
                    "adopted": report.adopted,
                    "kept": report.kept,
                    "adopted_repo": report.adopted_repo,
                    "indexed_skills": report.indexed_skills,
                }),
            )
            .ok();
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else if report.adopted.is_empty() {
        println!(
            "no unmanaged host skills to adopt (kept: {})",
            if report.kept.is_empty() {
                "none".to_string()
            } else {
                report.kept.join(", ")
            }
        );
    } else if report.dry_run {
        println!(
            "[dry-run] would adopt {} skill(s): {}",
            report.adopted.len(),
            report.adopted.join(", ")
        );
    } else {
        println!(
            "adopted {} skill(s) into {} ({} indexed): {}",
            report.adopted.len(),
            report.adopted_repo,
            report.indexed_skills,
            report.adopted.join(", ")
        );
    }
    Ok(())
}

fn open_ledger() -> Ledger {
    Ledger::new(paths::ledger_file())
}

fn print_events(events: &[Event], json: bool) -> Result<(), String> {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(events).map_err(|e| e.to_string())?
        );
    } else {
        for e in events {
            println!(
                "{}\t{}\t{}\t{}",
                e.ts,
                e.kind,
                e.subject.clone().unwrap_or_default(),
                summarize(e)
            );
        }
    }
    Ok(())
}

fn cmd_timeline(subject: Option<&str>, limit: usize, json: bool) -> Result<(), String> {
    let all = open_ledger().read_all().map_err(|e| e.to_string())?;
    let mut events: Vec<Event> = match subject {
        Some(s) => all
            .into_iter()
            .filter(|e| {
                e.subject
                    .as_deref()
                    .map(|x| x.eq_ignore_ascii_case(s))
                    .unwrap_or(false)
            })
            .collect(),
        None => all,
    };
    if events.len() > limit {
        events = events[events.len() - limit..].to_vec();
    }
    print_events(&events, json)
}

fn cmd_why(query: &str, json: bool) -> Result<(), String> {
    let all = open_ledger().read_all().map_err(|e| e.to_string())?;
    let events = why(&all, query);
    if events.is_empty() && !json {
        println!("no events match `{query}`");
        return Ok(());
    }
    print_events(&events, json)
}

fn cmd_replay(json: bool) -> Result<(), String> {
    let all = open_ledger().read_all().map_err(|e| e.to_string())?;
    print_events(&all, json)
}

fn cmd_trace(id: &str, json: bool) -> Result<(), String> {
    let event = open_ledger()
        .find(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("event not found: {id}"))?;
    print_events(std::slice::from_ref(&event), json)
}

fn cmd_lint(path: &Path, json: bool) -> Result<(), String> {
    let report = lint_dir(path).map_err(|e| e.to_string())?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "{}: {} ({} issues)",
            report.name,
            if report.conforms {
                "conforms"
            } else {
                "NON-CONFORMING"
            },
            report.issues.len()
        );
        for issue in &report.issues {
            let tag = match issue.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            println!("  [{tag}] {} — {}", issue.field, issue.message);
        }
    }
    Ok(())
}

fn cmd_convert(path: &Path, fix: bool, json: bool) -> Result<(), String> {
    if fix {
        let dir = if path.is_dir() {
            path.to_path_buf()
        } else {
            path.parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."))
        };
        let res = normalize_dir(&dir).map_err(|e| e.to_string())?;
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&res).map_err(|e| e.to_string())?
            );
        } else if res.changed {
            println!(
                "normalized {} ({} changes)",
                dir.display(),
                res.changes.len()
            );
            for c in &res.changes {
                println!("  - {c}");
            }
        } else {
            println!("already canonical: {}", dir.display());
        }
        Ok(())
    } else {
        let file = if path.is_dir() {
            path.join(SKILL_FILE_NAME)
        } else {
            path.to_path_buf()
        };
        let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let res = normalize_str(&text).map_err(|e| e.to_string())?;
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&res).map_err(|e| e.to_string())?
            );
        } else if res.changed {
            println!("{} would change ({}):", file.display(), res.changes.len());
            for c in &res.changes {
                println!("  - {c}");
            }
        } else {
            println!("already canonical: {}", file.display());
        }
        Ok(())
    }
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn cmd_rollback(name: &str, scope: Scope, root: Option<PathBuf>, json: bool) -> Result<(), String> {
    let root = resolve_root(root, scope)?;
    let mut lock = list_installed(&root).map_err(|e| e.to_string())?;
    let entry = lock
        .find(name)
        .cloned()
        .ok_or_else(|| format!("not installed: {name}"))?;
    let backup_root = paths::backups_dir().join(name);
    if !backup_root.exists() {
        return Err(format!("no backup found for {name}"));
    }
    let mut backups: Vec<PathBuf> = std::fs::read_dir(&backup_root)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    backups.sort();
    let latest = backups
        .last()
        .cloned()
        .ok_or_else(|| format!("no backup found for {name}"))?;
    let agent = Agent::parse(&entry.agent).unwrap_or(Agent::All);
    let mut restored = Vec::new();
    for dir in paths::skill_target_dirs(&root, agent) {
        let dest = dir.join(name);
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
        }
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        copy_dir_all(&latest, &dest).map_err(|e| e.to_string())?;
        restored.push(dest);
    }
    let new_hash = hash_directory(&latest).map_err(|e| e.to_string())?;
    let mut updated = entry;
    updated.content_hash = new_hash.clone();
    updated.installed_at = skillharbor_core::now_unix();
    lock.upsert(updated);
    lock.save(&root.join(skillharbor_core::lock::LOCKFILE_NAME))
        .map_err(|e| e.to_string())?;
    open_ledger()
        .append(
            "rollback",
            "cli",
            Some(name),
            serde_json::json!({
                "from_backup": latest.to_string_lossy(),
                "content_hash": new_hash,
                "restored": restored.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
            }),
        )
        .ok();
    if json {
        println!(
            "{}",
            serde_json::json!({
                "name": name,
                "from_backup": latest.to_string_lossy(),
                "content_hash": new_hash,
            })
        );
    } else {
        println!(
            "rolled back {} to {} ({})",
            name,
            latest.display(),
            new_hash
        );
    }
    Ok(())
}

fn cmd_gap(action: GapAction) -> Result<(), String> {
    let home = paths::skillharbor_home();
    match action {
        GapAction::Add {
            query,
            reason,
            json,
        } => {
            let gap = record_gap(&home, &query, &reason).map_err(|e| e.to_string())?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&gap).map_err(|e| e.to_string())?
                );
            } else {
                println!("gap {} recorded: {}", gap.id, gap.query);
            }
            Ok(())
        }
        GapAction::List { open, json } => {
            let gaps = if open {
                open_gaps(&home)
            } else {
                list_gaps(&home)
            }
            .map_err(|e| e.to_string())?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&gaps).map_err(|e| e.to_string())?
                );
            } else if gaps.is_empty() {
                println!("no gaps");
            } else {
                for g in &gaps {
                    println!(
                        "{}\t{}\t{}\t{}",
                        g.id,
                        if g.resolved_by.is_some() {
                            "resolved"
                        } else {
                            "open"
                        },
                        g.query,
                        g.resolved_by.clone().unwrap_or_default()
                    );
                }
            }
            Ok(())
        }
        GapAction::Scaffold { id, out, json } => {
            let gaps = list_gaps(&home).map_err(|e| e.to_string())?;
            let gap = gaps
                .iter()
                .find(|g| g.id == id)
                .ok_or_else(|| format!("gap not found: {id}"))?;
            let dir = scaffold_skill(gap, &out).map_err(|e| e.to_string())?;
            open_ledger()
                .append(
                    "scaffold",
                    "cli",
                    Some(&gap.id),
                    serde_json::json!({"dir": dir.to_string_lossy()}),
                )
                .ok();
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "gap_id": gap.id,
                        "scaffold_dir": dir.to_string_lossy(),
                    })
                );
            } else {
                println!("scaffolded {} -> {}", gap.id, dir.display());
            }
            Ok(())
        }
        GapAction::Resolve { id, skill, json } => {
            let gap = resolve_gap(&home, &id, &skill).map_err(|e| e.to_string())?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&gap).map_err(|e| e.to_string())?
                );
            } else {
                println!("resolved {} by {}", gap.id, skill);
            }
            Ok(())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn cmd_bench(
    tasks: Option<PathBuf>,
    root: Option<PathBuf>,
    index_dir: Option<PathBuf>,
    build: bool,
    synthetic: Option<usize>,
    k: usize,
    budget: usize,
    no_rerank: bool,
    json: bool,
) -> Result<(), String> {
    let idx = index_dir.unwrap_or_else(paths::index_dir);
    let opts = BenchOptions {
        k,
        token_budget: budget,
        use_dense: false,
        use_rerank: !no_rerank,
    };
    let report = if let Some(n) = synthetic {
        let work = tempfile::tempdir().map_err(|e| e.to_string())?;
        run_synthetic_bench(work.path(), &idx, n, &opts).map_err(|e| e.to_string())?
    } else {
        let tasks_path =
            tasks.ok_or_else(|| "--tasks <jsonl> or --synthetic <N> is required".to_string())?;
        let task_list = load_tasks(&tasks_path).map_err(|e| e.to_string())?;
        let mut rep = if build {
            let skills_root = root.unwrap_or_else(paths::library_dir);
            let stats = build_index(&skills_root, &idx).map_err(|e| e.to_string())?;
            let mut r = run_route_bench(&idx, &task_list, &opts).map_err(|e| e.to_string())?;
            r.build_ms = Some(stats.duration_ms as f64);
            r
        } else {
            run_route_bench(&idx, &task_list, &opts).map_err(|e| e.to_string())?
        };
        rep.build_ms = rep.build_ms.or(None);
        rep
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "tasks: {}\thit@1: {:.3}\thit@k: {:.3}\trecall: {:.3}",
            report.tasks, report.hit1, report.hitk, report.recall
        );
        println!(
            "p50: {:.2} ms\tp95: {:.2} ms\tmean tokens: {:.1}\tstrategy: {}",
            report.p50_ms, report.p95_ms, report.mean_tokens, report.strategy
        );
        if let Some(b) = report.build_ms {
            println!("build: {:.1} ms", b);
        }
    }
    Ok(())
}

fn cmd_keygen(out: Option<PathBuf>, json: bool) -> Result<(), String> {
    let out = out.unwrap_or_else(|| paths::skillharbor_home().join("keys").join("default.key"));
    if out.exists() {
        return Err(format!("key file already exists: {}", out.display()));
    }
    let kp = KeyPair::generate();
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&out, kp.secret_base64()).map_err(|e| e.to_string())?;
    if json {
        let o = serde_json::json!({
            "key_file": out.to_string_lossy(),
            "public_key": kp.public_base64(),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&o).map_err(|e| e.to_string())?
        );
    } else {
        println!("key file: {}", out.display());
        println!("public key: {}", kp.public_base64());
    }
    Ok(())
}

fn read_signing_key(key_file: Option<PathBuf>) -> Result<KeyPair, String> {
    let secret = match key_file {
        Some(f) => std::fs::read_to_string(&f)
            .map_err(|e| format!("cannot read key file {}: {e}", f.display()))?
            .trim()
            .to_string(),
        None => std::env::var("HARBOR_SIGNING_KEY")
            .map_err(|_| "no signing key: pass --key-file or set HARBOR_SIGNING_KEY".to_string())?,
    };
    KeyPair::from_secret_base64(secret.trim()).map_err(|e| e.to_string())
}

fn cmd_sign(
    path: &Path,
    key_file: Option<PathBuf>,
    out: Option<PathBuf>,
    json: bool,
) -> Result<(), String> {
    let kp = read_signing_key(key_file)?;
    let manifest = SkillManifest::from_path(path).map_err(|e| e.to_string())?;
    let dir = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent().unwrap_or(path).to_path_buf()
    };
    let content_hash = hash_directory(&dir).map_err(|e| e.to_string())?;
    let source = SourceRef::Local {
        path: dir.to_string_lossy().to_string(),
    };
    let payload = signing_payload(&manifest.name, &content_hash, &source);
    let signature = kp.sign_base64(&payload);
    let out_path = out.unwrap_or_else(|| PathBuf::from(format!("{}.sig", dir.display())));
    let sig_doc = serde_json::json!({
        "name": manifest.name,
        "content_hash": content_hash,
        "source": source,
        "public_key": kp.public_base64(),
        "signature": signature,
    });
    std::fs::write(
        &out_path,
        serde_json::to_string_pretty(&sig_doc).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    open_ledger()
        .append(
            "sign",
            "cli",
            Some(&manifest.name),
            serde_json::json!({"content_hash": content_hash, "sig_file": out_path.to_string_lossy()}),
        )
        .ok();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&sig_doc).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "signed {} ({}) -> {}",
            manifest.name,
            content_hash,
            out_path.display()
        );
    }
    Ok(())
}

fn cmd_trust(action: TrustAction) -> Result<(), String> {
    let path = paths::trusted_keys_path();
    match action {
        TrustAction::Add { name, public_key } => {
            add_trusted_key(&path, &name, &public_key).map_err(|e| e.to_string())?;
            println!("trusted key {} ({})", name, public_key);
            Ok(())
        }
        TrustAction::List { json } => {
            let keys = load_trusted_keys(&path).map_err(|e| e.to_string())?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&keys).map_err(|e| e.to_string())?
                );
            } else if keys.keys.is_empty() {
                println!("no trusted keys");
            } else {
                for k in &keys.keys {
                    println!("{}\t{}\t{}", k.name, k.public_key, k.added_at);
                }
            }
            Ok(())
        }
    }
}

fn cmd_verify(
    path: &Path,
    sig: Option<PathBuf>,
    pubkey: Option<&str>,
    json: bool,
) -> Result<(), String> {
    let dir = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent().unwrap_or(path).to_path_buf()
    };
    let sig_path = sig.unwrap_or_else(|| PathBuf::from(format!("{}.sig", dir.display())));
    let text = std::fs::read_to_string(&sig_path)
        .map_err(|e| format!("cannot read signature {}: {e}", sig_path.display()))?;
    let doc: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let name = doc["name"]
        .as_str()
        .ok_or("signature missing name")?
        .to_string();
    let signed_hash = doc["content_hash"]
        .as_str()
        .ok_or("signature missing content_hash")?
        .to_string();
    let source: SourceRef = serde_json::from_value(doc["source"].clone())
        .map_err(|e| format!("invalid source in signature: {e}"))?;
    let signature = doc["signature"]
        .as_str()
        .ok_or("signature missing signature")?
        .to_string();
    let content_hash = hash_directory(&dir).map_err(|e| e.to_string())?;
    if content_hash != signed_hash {
        return Err(format!(
            "content hash mismatch: signed {signed_hash}, actual {content_hash}"
        ));
    }
    let payload = signing_payload(&name, &content_hash, &source);
    let verified_by = match pubkey {
        Some(pk) => {
            if verify_base64(pk, &payload, &signature) {
                Some("explicit public key".to_string())
            } else {
                None
            }
        }
        None => {
            let keys = load_trusted_keys(&paths::trusted_keys_path()).map_err(|e| e.to_string())?;
            verify_trusted(&keys, &name, &content_hash, &source, &signature)
        }
    };
    match verified_by {
        Some(signer) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "verified": true,
                        "name": name,
                        "content_hash": content_hash,
                        "signer": signer,
                    })
                );
            } else {
                println!("verified {} ({}) by {}", name, content_hash, signer);
            }
            Ok(())
        }
        None => Err(format!("signature verification failed for {name}")),
    }
}

fn cmd_publish(path: &Path, registry: Option<PathBuf>, json: bool) -> Result<(), String> {
    let verdict = audit_dir(path).map_err(|e| e.to_string())?;
    let decision = match verdict.decision {
        Decision::Allow => "allow",
        Decision::Warn => "warn",
        Decision::Deny => "deny",
    };
    if verdict.decision != Decision::Allow {
        return Err(format!(
            "refusing to publish: audit verdict is {decision} (score {})",
            verdict.score
        ));
    }
    let reg = registry.unwrap_or_else(default_registry_root);
    let entry = publish_skill(path, &reg).map_err(|e| e.to_string())?;
    open_ledger()
        .append(
            "publish",
            "cli",
            Some(&entry.name),
            serde_json::json!({
                "registry": reg.to_string_lossy(),
                "content_hash": entry.content_hash,
                "version": entry.version,
            }),
        )
        .ok();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&entry).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "published {} ({}) -> {}",
            entry.name,
            entry.content_hash,
            reg.display()
        );
    }
    Ok(())
}

fn cmd_registry(action: RegistryAction) -> Result<(), String> {
    match action {
        RegistryAction::List { registry, json } => {
            let reg = registry.unwrap_or_else(default_registry_root);
            let index = registry_list(&reg).map_err(|e| e.to_string())?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&index).map_err(|e| e.to_string())?
                );
            } else if index.skills.is_empty() {
                println!("registry is empty ({})", reg.display());
            } else {
                for s in &index.skills {
                    println!(
                        "{}\t{}\t{}\t{}",
                        s.name,
                        s.version.clone().unwrap_or_default(),
                        s.content_hash,
                        s.published_at
                    );
                }
            }
            Ok(())
        }
    }
}

fn cmd_scenarios(repo: Option<PathBuf>, json: bool) -> Result<(), String> {
    let repo = resolve_repo(repo)?;
    let scenarios = load_scenarios(&repo);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&scenarios).map_err(|e| e.to_string())?
        );
    } else {
        for s in &scenarios {
            println!("{}\t{}\t{}", s.id, s.name, s.keywords.join(", "));
        }
    }
    Ok(())
}

fn cmd_build_site(repo: Option<PathBuf>, out: Option<PathBuf>, json: bool) -> Result<(), String> {
    let repo = resolve_repo(repo)?;
    write_static_artifacts(&repo).map_err(|e| e.to_string())?;
    let out_dir = out.unwrap_or_else(|| repo.join("site"));
    let stats = build_site(&repo, &out_dir).map_err(|e| e.to_string())?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&stats).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "built site: {} pages, {} docs, {} bytes search-index -> {}",
            stats.pages, stats.docs_indexed, stats.search_index_bytes, stats.out_dir
        );
    }
    Ok(())
}

fn cmd_static_index(repo: Option<PathBuf>, json: bool) -> Result<(), String> {
    let repo = resolve_repo(repo)?;
    let files = write_static_artifacts(&repo).map_err(|e| e.to_string())?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({"files": files}))
                .map_err(|e| e.to_string())?
        );
    } else {
        println!("wrote {} static search artifacts", files.len());
        for f in &files {
            println!("  {f}");
        }
    }
    Ok(())
}

fn cmd_init(dir: &Path, force: bool, json: bool) -> Result<(), String> {
    let files = init_central_repo(dir, force).map_err(|e| e.to_string())?;
    if json {
        let out = serde_json::json!({
            "dir": dir.to_string_lossy(),
            "created": files,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "initialized harbor central repo at {} ({} files)",
            dir.display(),
            files.len()
        );
        for f in &files {
            println!("  {f}");
        }
    }
    Ok(())
}

fn resolve_repo(repo: Option<PathBuf>) -> Result<PathBuf, String> {
    match repo {
        Some(r) => Ok(r),
        None => std::env::current_dir().map_err(|e| format!("cannot resolve cwd: {e}")),
    }
}

fn cmd_source(action: SourceAction) -> Result<(), String> {
    match action {
        SourceAction::List { repo, json } => {
            let repo = resolve_repo(repo)?;
            let cfg =
                catalog_load_sources(&repo.join("sources.yaml")).map_err(|e| e.to_string())?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?
                );
            } else if cfg.sources.is_empty() {
                println!(
                    "no sources configured in {}",
                    repo.join("sources.yaml").display()
                );
            } else {
                for s in &cfg.sources {
                    println!(
                        "{}\t{}\t{}\tsubpath={}\tvisibility={}\ttier={}\ton_change={}",
                        s.name,
                        s.kind,
                        s.location,
                        s.subpath.clone().unwrap_or_default(),
                        s.visibility,
                        s.tier.clone().unwrap_or_default(),
                        s.on_change
                    );
                }
            }
            Ok(())
        }
        SourceAction::Add {
            name,
            kind,
            location,
            subpath,
            branch,
            visibility,
            team,
            tier,
            on_change,
            repo,
        } => {
            let repo = resolve_repo(repo)?;
            let entry = CatalogSourceEntry {
                name,
                kind,
                location,
                subpath,
                branch,
                visibility,
                team,
                tier,
                on_change,
            };
            let saved =
                catalog_add_source(&repo.join("sources.yaml"), entry).map_err(|e| e.to_string())?;
            println!(
                "source {} ({} {}) -> {}",
                saved.name,
                saved.kind,
                saved.location,
                repo.join("sources.yaml").display()
            );
            Ok(())
        }
        SourceAction::Remove { name, repo } => {
            let repo = resolve_repo(repo)?;
            let removed = catalog_remove_source(&repo.join("sources.yaml"), &name)
                .map_err(|e| e.to_string())?;
            println!("removed source {}", removed.name);
            Ok(())
        }
    }
}

fn cmd_sync(
    repo: Option<PathBuf>,
    apply: bool,
    source: Option<String>,
    offline: bool,
    pr_body: Option<PathBuf>,
    json: bool,
) -> Result<(), String> {
    let repo = resolve_repo(repo)?;
    let cfg = catalog_load_sources(&repo.join("sources.yaml")).map_err(|e| e.to_string())?;
    let mut opts = SyncOptions::new(repo.clone());
    opts.source_filter = source;
    opts.offline = offline;
    opts.github_token = std::env::var("GITHUB_TOKEN").ok().filter(|s| !s.is_empty());
    let plan = plan_sync(&cfg, &opts).map_err(|e| e.to_string())?;
    if let Some(p) = pr_body.as_ref() {
        std::fs::write(p, render_pr_body(&plan)).map_err(|e| e.to_string())?;
    }
    let stats = if apply {
        Some(apply_sync(&cfg, &plan, &opts).map_err(|e| e.to_string())?)
    } else {
        None
    };
    if json {
        let out = serde_json::json!({"plan": plan, "applied": stats});
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        let changed = plan
            .changes
            .iter()
            .filter(|c| c.kind != "unchanged")
            .count();
        println!(
            "sync plan: {} changes ({} total), {} sources skipped, {} conflicts",
            changed,
            plan.changes.len(),
            plan.skipped_sources.len(),
            plan.conflicts.len()
        );
        for c in plan.changes.iter().filter(|c| c.kind != "unchanged") {
            println!("  {}\t{}\t{}\t{}", c.kind, c.source, c.name, c.diff_summary);
        }
        if let Some(s) = stats {
            println!(
                "applied: +{} ~{} renamed {} -{} conflicts {} (manifest {} entries)",
                s.added, s.changed, s.renamed, s.removed, s.conflicts, s.manifest_entries
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_unified_skillharbor_agents_and_rejects_spark() {
        let parsed_every = Cli::try_parse_from([
            "harbor",
            "setup-mcp",
            "--repo",
            ".",
            "--root",
            ".",
            "--agent",
            "every",
        ]);
        assert!(parsed_every.is_ok());

        let parsed_alias = Cli::try_parse_from([
            "harbor",
            "setup-mcp",
            "--repo",
            ".",
            "--root",
            ".",
            "--agent",
            "skillharbor",
            "--host",
            "github.internal.corp",
        ]);
        assert!(parsed_alias.is_ok());

        let parsed_adopt = Cli::try_parse_from([
            "harbor",
            "adopt",
            "--root",
            ".",
            "--agent",
            "every",
            "--include-global",
            "--dry-run",
        ]);
        assert!(parsed_adopt.is_ok());

        let parsed_tier = Cli::try_parse_from([
            "harbor",
            "source",
            "add",
            "corp-sec",
            "github",
            "corp/audited-skills",
            "--tier",
            "corp",
        ]);
        assert!(parsed_tier.is_ok());

        let rejected_spark =
            Cli::try_parse_from(["harbor", "install", "local:.", "--agent", "spark"]);
        assert!(rejected_spark.is_err());
    }

    fn write_test_skill(root: &Path, dir_name: &str, skill_name: &str, body: &str) {
        let dir = root.join(dir_name);
        std::fs::create_dir_all(&dir).unwrap();
        let text = format!(
            "---\nname: {skill_name}\ndescription: Test skill {skill_name}\nversion: 1.0.0\nlicense: MIT\ntriggers:\n  - {skill_name}\n---\n\n# {skill_name}\n\n{body}\n"
        );
        std::fs::write(dir.join(SKILL_FILE_NAME), text).unwrap();
    }

    #[test]
    fn verify_lock_passes_after_sync_and_mcp_install_and_counts_blocked_once() {
        use skillharbor_catalog::catalog::{
            load_manifest, save_manifest, save_revoked, RevokedEntry, RevokedFile,
        };
        use skillharbor_catalog::sources::{SourceConfig, SourceEntry};

        let td = tempfile::tempdir().unwrap();
        let repo = td.path().join("central");
        let root = td.path().join("project");
        let home = td.path().join("home");
        let corp_src = td.path().join("corp-src");
        let team_src = td.path().join("team-src");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(root.join(".vscode")).unwrap();
        std::fs::write(root.join(".vscode/mcp.json"), "{}\n").unwrap();

        write_test_skill(&corp_src, "audit-guide", "audit-guide", "Corp audit guide.");
        write_test_skill(&team_src, "audit-guide", "audit-guide", "Team audit guide.");

        let cfg = SourceConfig {
            sources: vec![
                SourceEntry {
                    name: "corp-base".to_string(),
                    kind: "dir".to_string(),
                    location: corp_src.to_string_lossy().to_string(),
                    subpath: None,
                    branch: "main".to_string(),
                    visibility: "org".to_string(),
                    team: Some("corp".to_string()),
                    tier: Some("corp".to_string()),
                    on_change: "commit".to_string(),
                },
                SourceEntry {
                    name: "team-b".to_string(),
                    kind: "dir".to_string(),
                    location: team_src.to_string_lossy().to_string(),
                    subpath: None,
                    branch: "main".to_string(),
                    visibility: "org".to_string(),
                    team: Some("b".to_string()),
                    tier: Some("team".to_string()),
                    on_change: "commit".to_string(),
                },
            ],
        };
        let sync_opts = SyncOptions::new(repo.clone());
        let plan = plan_sync(&cfg, &sync_opts).unwrap();
        apply_sync(&cfg, &plan, &sync_opts).unwrap();

        let mcp_cfg = ServerConfig {
            catalog_repo: repo.clone(),
            root: root.clone(),
            home,
            github_token: None,
            actor: "mcp".to_string(),
        };
        skillharbor_mcp::ops::op_install(&mcp_cfg, "audit-guide", None, None).unwrap();
        skillharbor_mcp::ops::op_install(&mcp_cfg, "audit-guide--team-b", None, None).unwrap();

        // 1. Fresh install right after sync passes verify-lock cleanly (blocked == 0, status == "ok").
        let (reports, blocked) = evaluate_verify_lock(Some(&repo), &root).unwrap();
        assert_eq!(blocked, 0, "unexpected blockers: {reports:?}");
        assert_eq!(reports.len(), 2);
        for r in &reports {
            assert_eq!(r["status"], "ok", "unexpected report: {r:?}");
            assert!(r["issues"].as_array().unwrap().is_empty());
        }
        assert!(cmd_verify_lock(Some(repo.clone()), Some(root.clone()), false).is_ok());

        // 2. Legacy manifest compatibility: catalog_hash == None still passes when catalog dir exists.
        let mut legacy_manifest = load_manifest(&repo).unwrap();
        for e in &mut legacy_manifest.entries {
            e.catalog_hash = None;
        }
        save_manifest(&repo, &legacy_manifest).unwrap();
        let (legacy_reports, legacy_blocked) = evaluate_verify_lock(Some(&repo), &root).unwrap();
        assert_eq!(
            legacy_blocked, 0,
            "legacy manifest failed: {legacy_reports:?}"
        );
        assert!(legacy_reports.iter().all(|r| r["status"] == "ok"));

        // 3. Single skill both tampered on disk AND revoked in catalog counts as blocked == 1 (not 2).
        let tampered_md = root.join(".github/skills/audit-guide/SKILL.md");
        let mut text = std::fs::read_to_string(&tampered_md).unwrap();
        text.push_str("\nTAMPERED LINE\n");
        std::fs::write(&tampered_md, text).unwrap();

        save_revoked(
            &repo,
            &RevokedFile {
                revoked: vec![RevokedEntry {
                    name: "audit-guide".to_string(),
                    reason: Some("security incident".to_string()),
                    revoked_at: 10,
                    source: Some("corp-base".to_string()),
                }],
            },
        )
        .unwrap();
        let plan2 = plan_sync(&cfg, &sync_opts).unwrap();
        apply_sync(&cfg, &plan2, &sync_opts).unwrap();

        let (reports_after, blocked_after) = evaluate_verify_lock(Some(&repo), &root).unwrap();
        assert_eq!(
            blocked_after, 1,
            "tampered + revoked single skill must count as 1 blocker, got: {reports_after:?}"
        );
        let primary_report = reports_after
            .iter()
            .find(|r| r["name"] == "audit-guide")
            .unwrap();
        assert_eq!(primary_report["status"], "revoked");
        let issues: Vec<&str> = primary_report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert!(issues.iter().any(|i| i.starts_with("hash_mismatch:")));
        assert!(issues.iter().any(|i| i.starts_with("revoked:")));

        let err = cmd_verify_lock(Some(repo), Some(root), false).unwrap_err();
        assert!(
            err.contains("1 skill verification blocker(s)"),
            "unexpected error: {err}"
        );
    }
}
