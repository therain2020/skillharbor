# Changelog

All notable changes to `skillharbor` are documented here. Versions increment by 0.0.1 from 0.0.1.

## 1.1.0 — 2026-12-31

- **Enterprise 3-tier governance & multi-tier variant indexing**: `corp` / `dept` / `team` source tiers with `[Corp-Audited]` / `[Dept-Audited]` / `[Team-Local]` badges; open same-name variants in `catalog/_variants/` are indexed as `<skill>--<source>` in `manifest.json` and `search-index.json` with deterministic tie-breaking and idempotent repeat `harbor sync`; `restricted` variants remain pointer-only.
- **Zero-doc 3-environment bootstrap & GHE hardening**: `scripts/bootstrap.sh` (Linux/macOS, GCP OpenCode, proxy-whitelist Linux OpenCode) and `scripts/bootstrap.ps1` (Windows VS Code Copilot, pure 7-bit ASCII) with GHE host auto-detection (`gh` `hosts.yml` → `git` remote → `github.com`), code-name repository discovery, transient non-interactive `GITHUB_TOKEN`, custom enterprise CA bundles (`HARBOR_CA_BUNDLE`), and optional SHA-256 verification.
- **Self-contained central-repo `harbor init`**: Bundles `scripts/bootstrap.sh`, `scripts/bootstrap.ps1`, `skills/skill-ops/SKILL.md`, and `scripts/pull-compliance-sources.example.sh` (REST/GitLab compliance platform adapter); generated `sync.yml` / `pages.yml` remove hardcoded public URLs and honor `vars.HARBOR_BIN_URL`, `vars.HARBOR_GITHUB_HOST`, `vars.HTTPS_PROXY`, `vars.HARBOR_CA_BUNDLE`, and private GHE token auth.
- **Bilingual static GitHub Pages portal**: EN/zh-CN toggle (browser language auto-detection + `localStorage` persistence), bilingual scenario cards, compliance-tier filter bar, zero-doc prompt card, and clone-free remote bootstrap one-liners for all three enterprise environments.
- **MCP runtime, client setup & context-bloat defense**: `harbor setup-mcp` (non-destructive merge for VS Code project/global `mcp.json`, OpenCode `opencode.json` skipping external `$schema` in offline/proxy mode, Claude/Codex), `harbor adopt [--include-global]` (migrates resident host skills into `~/.harbor/adopted` on-demand BM25 index as `[Local-Adopted]`), `harbor doctor`, `harbor verify-lock`, `harbor serve` background TTL `git pull` auto-refresh with `revoked.json` kill-switch, prompt-only load-without-install (`recommended_action`), smart `skill_install` agent inference, pre-flight runtime/network/OS checks, and automatic `CARGO_PKG_VERSION` server version reporting.
- **Release pipeline & verification**: Static `x86_64-unknown-linux-musl` Linux build (`harbor-linux-x64`), macOS (`harbor-macos-x64`), and Windows (`harbor-windows-x64.exe`) with `.sha256` checksums and race-free two-job GitHub Release publishing; 219 workspace tests green and 6-scenario local MCP demo verified (`scripts/run-local-demo.ps1`).

## 1.0.0 — 2026-12-20

- All automated exit criteria met (see `docs/EXIT-CRITERIA.md`): dir + live GitHub aggregation with incremental sync/dedupe/conflicts/deprecated; Canonical SKILL.md v1 normalize/lint; static-bm25 routing within a 300-token budget (eval Hit@1 0.917, Hit@k 1.000, mean 135.9 tokens, p50 7.3 ms); static Pages portal; drift plan/PR tooling; MCP 5 tools; visibility tiers with pointer-only restricted storage; gap loop and central-repo `init` scaffold; 196 workspace tests; e2e demo recorded.
- Not part of automated acceptance: real intranet pilot with newcomers and a live restricted-repo token check.

## 0.0.15 — 2026-12-20

- Restricted skills are pointer-only in the central repo: `catalog/_restricted/<name>.json` (metadata, no content); conflict variants for restricted sources become pointers under `catalog/_variants/`; visibility flips clean the old tier. 6 new catalog tests; workspace total 196 tests green.

## 0.0.14 — 2026-12-20

- Documentation: rewritten README (EN + zh-CN) for the harbor product, `docs/DEPLOY-github-only.md`, `docs/E2E-DEMO.md`, updated `docs/EXIT-CRITERIA.md` (190 tests; 8/9 gate dimensions verified; 1.0.0 blocked on pointer-only storage for restricted skills).

## 0.0.13 — 2026-12-20

- E2E demo + eval recorded in `docs/E2E-DEMO.md`: init → dir + live GitHub sources → sync (with conflict) → static index → Pages site → MCP `skill_search / skill_load / skill_install / skill_list / skill_report_gap` → timeline. Workspace tests: 190 passing.

## 0.0.12 — 2026-12-20

- Gap loop closed: MCP `skill_report_gap` records gaps (`gaps.jsonl` + ledger) with an issue title; CLI `harbor gap add|list|scaffold|resolve`; `skills/skill-ops` meta-skill updated to the harbor 5-tool flow.
- `harbor scenarios --repo <dir> [--json]` lists scenario cards from `scenarios.yaml` (5 built-in defaults). Issue template `skill-gap.yml` shipped by `harbor init`.

## 0.0.11 — 2026-12-20

- Visibility inheritance: three tiers (`public`/`org`/`restricted`) carried from `sources.yaml` into manifest entries; static index and Pages portal exclude `restricted`; MCP `skill_search`/`skill_load` include restricted entries only when a user GitHub token can read the source repo (`GITHUB_TOKEN` + `repo_readable`), fetching SKILL.md via raw.githubusercontent; restricted installs are refused in favour of source installs.

## 0.0.10 — 2026-12-20

- MCP server reworked to the harbor 5-tool surface: `skill_search` (static-bm25 over the catalog index, metadata only, 300-token budget), `skill_load` (SKILL.md on demand), `skill_install` (catalog → `.claude/skills` + `.agents/skills`, no approval), `skill_list`, `skill_report_gap`.
- `ServerConfig { catalog_repo, root, home, github_token, actor }` with `HARBOR_CATALOG_REPO / HARBOR_ROOT / HARBOR_HOME`; CLI `harbor serve --repo <dir> [--root] [--home]`.
- Stdio handshake verified: `tools/list` returns exactly the 5 tools; `skill_search("word document")` → docx, 28 tokens.

## 0.0.9 — 2026-12-20

- Pages portal generator: `harbor build-site --repo <dir> [--out site]` writes `index.html`, `app.js` (BM25 search over `search-index.json`), `style.css`, `search-index.json`, and per-skill `skills/<name>/index.html` (source badges, scenarios, escaped SKILL.md body). Smoke: 5 pages / 4 docs on the sample catalog.

## 0.0.8 — 2026-12-20

- New `skillharbor-site` crate: tokenizer (ASCII words + CJK chars/bigrams), `StaticIndex` BM25 JSON (`search-index.json`, `stats.json`) and Rust `search_static` mirroring the browser scoring; restricted and deprecated skills excluded.
- CLI: `harbor static-index --repo <dir>` writes the static artifacts into `catalog/_index/`.

## 0.0.7 — 2026-12-20

- Catalog retrieval wired: `harbor search|route --repo <dir>` resolves `<repo>/catalog/_index/tantivy`; `harbor index build --root <repo>/catalog --index-dir <repo>/catalog/_index/tantivy` builds it.
- Eval on the 4-skill catalog (12 tasks): Hit@1 **0.917**, Hit@k **1.000**, recall **1.000**, p50 7.27 ms, mean 135.9 tokens (budget 300, debug).

## 0.0.6 — 2026-12-20

- `harbor init [<dir>] [--force]` scaffolds a harbor central repository: `sources.yaml`, `catalog/_index/.gitkeep`, `overrides.yaml`, `scenarios.yaml`, `.github/workflows/{sync,pages}.yml`, `.github/ISSUE_TEMPLATE/skill-gap.yml`, README, `.gitignore`.
- Drift plan (`sync-plan.json`), `--pr-body`, and workflow templates complete the sync/drift tooling.

## 0.0.5 — 2026-12-20

- GitHub source aggregation verified live: `harbor sync --apply` on `anthropics/skills` (subpath `skills/docx`) fetched the tarball, classified `added`, normalized into `catalog/docx`, updated manifest; unchanged sources are skipped via recorded commit state.
- `harbor sync --pr-body <file>` renders a markdown PR body (Kind/Source/Skill/Commit/Hash/Diff table + conflicts/skipped).

## 0.0.4 — 2026-12-20

- New `skillharbor-catalog` crate: `sources.yaml` (dir/github sources, subpath, visibility, on_change), incremental sync (commit/content-hash based), added/changed/renamed/removed classification with file-level diff summaries, conflicts/variants, deprecated registry, manifest (`catalog/_index/manifest.json`), PR body renderer and central-repo `init` scaffold.
- CLI: `harbor source list|add|remove --repo <dir>` (sources.yaml), `harbor sync --repo <dir> [--apply] [--source] [--offline] [--json]` — dir sources verified end-to-end (plan → apply → incremental 0 changes).

## 0.0.3 — 2026-12-20

- Install is no longer gated: default fetch → install (no approval prompt, no mandatory audit). `--scan` runs the legacy 45-rule scan as a non-blocking label recorded in the lockfile/ledger.
- CLI: removed `approve` and `policy` subcommands from the default surface.

## 0.0.2 — 2026-12-20

- New `skillharbor-format` crate: Canonical SKILL.md v1 — lenient parse, deterministic normalize (alias mapping, name/description/list fixes), non-blocking spec lint (errors/warnings), `meta.json` (`SkillMeta`) with schema/hash/triggers/scenarios/source fields.
- CLI: `harbor lint <path> [--json]`, `harbor convert <path> [--fix] [--json]`.

## 0.0.1 — 2026-12-20

- Re-baseline under the `skillharbor` name: workspace/crates/modules/env (`HARBOR_*`)/data dir (`~/.harbor`) renamed from `skilld`; binaries `harbor` and `skillharbor`.
- Version numbering reset to 0.0.1; prior tags removed.
- Harbor roadmap + exit criteria written (`docs/ROADMAP.md`, `docs/EXIT-CRITERIA.md`); existing building blocks carried over.
