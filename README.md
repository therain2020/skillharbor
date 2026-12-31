# skillharbor

**The zero-infrastructure intranet skill harbor for coding agents.** One GitHub / GitHub Enterprise (GHE) repository aggregates already-audited Agent Skills (`SKILL.md`) across company-wide compliance platforms, department catalogs, and team repositories into a single normalized catalog. Developers only need their existing intranet GitHub credentials: newcomers browse by scenario and compliance tier on a pure-static GitHub Pages portal, while VS Code Copilot and OpenCode discover and load only the single best-matching skill on demand over MCP within a hard **300-token metadata budget**.

For the Chinese overview and intranet architecture share deck, see [`README.zh-CN.md`](README.zh-CN.md) and [`docs/SOLUTION-SHARE.zh-CN.md`](docs/SOLUTION-SHARE.zh-CN.md).

```
[Corp / Dept / Team sources] --harbor sync--> catalog/ + _index/ + site/
 ([Corp-Audited] / [Dept-Audited] / [Team-Local])  |-> GitHub Pages portal (3-env guides, tier filter, zero-doc prompt)
                                                   |-> harbor serve (local stdio MCP, 5 tools, <=300 tokens)
```

## SkillHarbor Design Principles

1. **Reuse Before Rebuild** — Run the entire closed loop on a single intranet GitHub repository (Git + Actions + Pages + Releases + Issues) using existing GitHub credentials and upstream compliance approvals; no extra microservices, vector DBs, or second-pass approval queues.
2. **Discover Before Install** — Offline static BM25 search (with CJK + English tokenization and compliance tier filtering) returns compact metadata capped at **≤ 300 tokens**.
3. **Load Only What You Need** — Load only the single best-matching `SKILL.md` on demand; prompt-only skills execute directly in memory without cluttering `.github/skills` or `.opencode/skills`, and `harbor adopt` migrates dozens of pre-existing local skills into an on-demand local BM25 index (`~/.harbor/adopted`).
4. **Trust Before Execute** — Explicit `[Corp-Audited]`, `[Dept-Audited]`, and `[Team-Local]` provenance badges; pointer-only `restricted` skills fetched directly with the user's own `GITHUB_TOKEN`; `revoked.json` kill-switch enforcement and pre-flight runtime/network compatibility checks.
5. **AI Decides, Code Verifies** — The agent interprets user intent and orchestrates tasks while the single-file Rust binary (`harbor`) deterministically merges client MCP configs (`harbor setup-mcp`), verifies SHA-256 lockfiles, and enforces proxy-whitelist / custom CA constraints.
6. **Simple for Users, Governable for Enterprise** — Users remember a single code name (`skillharbor`) to bootstrap and execute tasks in one sentence; platform teams govern sources via `sources.yaml`, sync PRs, and `[skill-gap]` Issues.

## Zero-Doc Bootstrap Across Three Enterprise Environments

Users can simply tell VS Code Copilot or OpenCode:

> *"Search our intranet GitHub for the `skillharbor` repository, run its `bootstrap` script to install and configure MCP for my environment (and run `harbor adopt` if I have extra local skills), then introduce how to use it."*

Or run the one-liner directly:

- **1. VS Code Copilot (Windows / macOS)**:
  ```powershell
  powershell -ExecutionPolicy Bypass -File scripts\bootstrap.ps1 -HostName <ghe-host> -Agent copilot -Adopt
  ```
- **2. Google Cloud (GCP) OpenCode**:
  ```sh
  HARBOR_GITHUB_HOST=<ghe-host> bash scripts/bootstrap.sh --agent opencode --adopt
  ```
- **3. Air-Gapped / Proxy-Whitelist Linux OpenCode inside Windows (with Enterprise Custom CA)**:
  ```sh
  export HTTPS_PROXY=http://<host-proxy-ip:port>
  export HARBOR_NETWORK_MODE=proxy-whitelist
  export HARBOR_GITHUB_HOST=<ghe-host>
  export HARBOR_CA_BUNDLE=/etc/ssl/certs/corp-root-ca.pem   # optional custom PEM root CA
  bash scripts/bootstrap.sh --agent opencode --adopt
  ```

When `--repo` / `-Repo` is omitted, `bootstrap` queries the intranet GHE Search API (`/api/v3/search/repositories?q=skillharbor+in:name`), downloads the static `harbor` binary, clones the central catalog, installs the single `skill-ops` routing meta-skill, and runs `harbor setup-mcp` to non-destructively merge the `skillharbor` MCP entry into `.vscode/mcp.json` or `opencode.json`.

## Central Catalog Deployment (Single GitHub Repository)

```sh
harbor init skillharbor                # sources.yaml, overrides.yaml, scenarios.yaml,
                                       # catalog/_index/, .github/workflows/{sync,pages}.yml,
                                       # .github/ISSUE_TEMPLATE/skill-gap.yml, README, .gitignore
cd skillharbor
harbor source add corp-baseline github corp-sec/audited-skills --subpath skills/ --tier corp
harbor source add data-dept     github data-platform/dept-skills --subpath skills/ --tier dept --team data
harbor source add team-alpha    dir    ../team-alpha/skills --tier team --team alpha
harbor sync --apply --pr-body sync-pr.md     # aggregate -> catalog/ + manifest + conflicts/deprecated
harbor static-index                          # catalog/_index/search-index.json + stats.json
harbor build-site --out site                 # static Pages portal
```

For non-GitHub internal compliance platforms (e.g. an internal REST approval service), add an optional `scripts/pull-compliance-sources.sh` hook backed by GitHub Actions secrets in `sync.yml`—runner jobs stage external skills into a local `dir` source before `harbor sync --apply`, so developer machines still only ever need intranet GitHub credentials. See [`docs/DEPLOY-github-only.md`](docs/DEPLOY-github-only.md).

## For Agents (MCP stdio server, exactly 5 tools)

```sh
harbor serve --repo <central-repo> --root <project> --home <harbor-home>
```

| Tool | What it does |
|---|---|
| `skill_search(query, k?, tier?)` | Static BM25 search across the central catalog + `~/.harbor/adopted` local index; metadata only within a **300-token budget**; returns `[Corp-Audited]` / `[Dept-Audited]` / `[Team-Local]` / `[Local-Adopted]` badges and supports `tier` filtering (`corp` / `dept` / `team` / `local`) |
| `skill_load(name)` | Loads a single `SKILL.md` on demand (enforces `revoked.json` kill switch, environment compatibility, and user-token checks for `restricted` pointers; returns `"recommended_action": "execute_directly_without_install"` for prompt-only skills) |
| `skill_install(name, scope?, agent?)` | Installs skills that bundle scripts/assets (or when explicitly pinned) into `.github/skills` (`copilot`), `.opencode/skills` (`opencode`), `.claude/skills` (`claude`), `.agents/skills` (`codex`), or all four (`every`, alias `skillharbor`) with `skills-lock.json` integrity |
| `skill_list()` | Cross-checks installed skills (`ok / revoked / deprecated / outdated`) and warns when unmanaged resident host skills exceed the context-bloat threshold |
| `skill_report_gap(query, reason?)` | Records a missing capability (`gaps.jsonl` + ledger) and formats a `[skill-gap]` GitHub Issue title |

## CLI Reference

```sh
harbor setup-mcp --repo <dir> [--agent copilot|opencode|claude|codex|every] [--scope project|global]
harbor adopt [--root .] [--agent every] [--keep <skill>] [--dry-run]   # migrate resident host skills into on-demand BM25 index
harbor doctor                            # inspect OS, python3/node, proxy mode, GHE endpoints, and custom CA bundle
harbor lint <path>                       # Canonical SKILL.md v1 conformance (non-blocking)
harbor convert <path> [--fix]            # normalize frontmatter to canonical v1 (+ meta.json)
harbor source list|add|remove --repo .   # manage sources.yaml (kind: dir|github, --tier corp|dept|team)
harbor sync --repo . [--apply] [--source X] [--offline] [--pr-body FILE] [--json]
harbor static-index --repo .             # search-index.json + stats.json
harbor build-site --repo . [--out site]  # static Pages portal
harbor install <local|github spec> [--agent copilot|opencode|claude|codex|every] [--scan]
harbor verify-lock [--repo <dir>] [--root <dir>]
harbor bench --tasks evals/tasks.jsonl --index-dir <repo>/catalog/_index/tantivy
harbor serve --repo <dir>                # MCP stdio server
```

Environment variables: `HARBOR_CATALOG_REPO`, `HARBOR_ROOT`, `HARBOR_HOME` (default `~/.harbor`), `HARBOR_GITHUB_HOST` (or `HARBOR_GITHUB_API_URL` / `HARBOR_GITHUB_RAW_URL`), `HARBOR_NETWORK_MODE` (`internet` | `proxy-whitelist` | `offline`), `HTTPS_PROXY` / `HTTP_PROXY`, `HARBOR_CA_BUNDLE` / `SSL_CERT_FILE`, `GITHUB_TOKEN`.

## Build & Test

```sh
cargo build --release
cargo test --workspace
```

On Windows `x86_64-pc-windows-gnu` without MSVC, put a 64-bit gcc/binutils directory first on `PATH` (needed by `ring` and import-library generation).

## License

MIT
