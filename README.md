# skillharbor

**The intranet skill harbor for coding agents.** One GitHub repository aggregates scattered, already-vetted Agent Skills (`SKILL.md`) from team repos and internal marketplaces into a single normalized catalog; newcomers find skills by scenario and search on a static portal, and agents fetch only the one they need over MCP.

```
[team repos / marketplaces / dirs] --harbor sync--> catalog/ + _index/ + site/
                                                       |-> GitHub Pages portal (humans, newcomers)
                                                       |-> harbor serve (MCP, 5 tools, <=300 tokens)
```

## What it solves

1. **Agents load the wrong skill and waste context** → static BM25 search over the catalog returns metadata only, clamped to a **300-token budget**; the agent loads the top-1 body on demand and nothing else.
2. **Newcomers don't know what skills exist or where** (worse on an intranet where only vetted skills are allowed) → a pure-static Pages portal: scenario cards (写周报 / 做PPT / 查数据 / 代码评审 / 会议纪要), search, per-skill pages with source provenance, and a "skill-gap" GitHub Issue hook for missing capabilities.

**Explicit non-goals:** no second-pass security audit, no approval workflow, no security guarantees. We only aggregate allowlisted sources, keep source labels (source + commit + synced time), and run a non-blocking spec lint.

## Install (GitHub-only deployment)

Everything lives in **one central repository** — catalog, static search index, Pages portal, sync workflow (GitHub Actions) and the gap board (Issues).

```sh
harbor init my-skill-harbor            # sources.yaml, overrides.yaml, scenarios.yaml,
                                       # catalog/_index/, .github/workflows/{sync,pages}.yml,
                                       # .github/ISSUE_TEMPLATE/skill-gap.yml, README, .gitignore

cd my-skill-harbor
harbor source add team-a dir  ../team-a/skills
harbor source add team-b github org/team-b-skills --subpath skills/ --team team-b
harbor sync --apply --pr-body sync-pr.md     # aggregate -> catalog/ + manifest + conflicts/deprecated
harbor static-index                          # catalog/_index/search-index.json + stats.json
harbor build-site --out site                 # static portal -> Pages
```

Commit, push, enable Pages (Deploy from branch → `main` → `/site`). The generated `sync.yml` runs hourly + on `workflow_dispatch` / `repository_dispatch`, runs `harbor sync --apply --pr-body sync-pr.md`, and **opens a PR** (`sync: update catalog`) with the change table when the catalog changed. See [`docs/DEPLOY-github-only.md`](docs/DEPLOY-github-only.md).

## For agents (MCP, exactly 5 tools)

```sh
harbor serve --repo <central-repo> --root <project> --home <harbor-home>
```

```json
{
  "mcpServers": {
    "skillharbor": {
      "command": "harbor",
      "args": ["serve", "--repo", "C:\\path\\to\\central-repo", "--root", "."]
    }
  }
}
```

| Tool | What it does |
|---|---|
| `skill_search(query, k)` | static-bm25 over the catalog index; metadata only; 300-token budget |
| `skill_load(name)` | SKILL.md text on demand (restricted entries need a readable GitHub token) |
| `skill_install(name, scope?, agent?)` | copy catalog skill into `.claude/skills` + `.agents/skills`; lockfile; no approval |
| `skill_list()` | installed skills from `skills-lock.json` |
| `skill_report_gap(query, reason?)` | record a missing capability (`gaps.jsonl` + ledger) with a `[skill-gap]` issue title |

Meta-skill `skills/skill-ops/SKILL.md` teaches agents the flow: search (k ≤ 5) → load one → install → report gap if nothing fits.

Env: `HARBOR_CATALOG_REPO`, `HARBOR_ROOT`, `HARBOR_HOME` (default `~/.harbor`), `GITHUB_TOKEN` (for private/restricted sources).

## Admin & CLI reference

```sh
harbor lint <path>                       # Canonical SKILL.md v1 conformance (non-blocking)
harbor convert <path> [--fix]            # normalize frontmatter to canonical v1 (+ meta.json)
harbor source list|add|remove --repo .   # sources.yaml (kind: dir | github, subpath, branch, visibility, on_change)
harbor sync --repo . [--apply] [--source X] [--offline] [--pr-body FILE] [--json]
harbor static-index --repo .             # search-index.json + stats.json
harbor build-site --repo . [--out site]  # static Pages portal
harbor scenarios --repo .                # scenario cards from scenarios.yaml
harbor search/route <query> --repo .     # tantivy BM25 + rerank + diversity + 300-token budget (debug route)
harbor bench --tasks evals/tasks.jsonl --index-dir <repo>/catalog/_index/tantivy
harbor timeline / why / replay / trace   # append-only ledger (secrets redacted)
harbor gap add|list|scaffold|resolve     # self-evolution gap log
harbor install <local|github spec>       # direct install (optional --scan legacy security scan)
harbor serve --repo <dir>                # MCP stdio server
```

Data directory (`~/.harbor`): `ledger/events.jsonl`, `gaps.jsonl`, `backups/`. The central repo holds `catalog/<name>/` (`SKILL.md` + `meta.json`), `catalog/_index/` (`manifest.json`, `search-index.json`, `stats.json`, `tantivy/`, `sources_state.json`), `conflicts.json`, `deprecated.json`, `overrides.yaml`, `scenarios.yaml`, `site/`.

## Trust & visibility

- **Source label, not audit**: every result/page shows source, source repo, commit, team, visibility, `content_hash`, synced time. Sources are allowlisted via `sources.yaml`; run the legacy 45-rule scan optionally (`harbor audit`, `harbor install --scan`) if you want it.
- **Visibility tiers**: `public` | `org` | `restricted`, inherited from the source entry. `restricted` skills are excluded from the static index and Pages; MCP only returns/loads them when the user's `GITHUB_TOKEN` can read the source repo. (Note: see exit criteria — restricted content still lives in `catalog/` in the central repo today.)
- **Drift**: unchanged sources are skipped by recorded commit; changed skills are classified added/changed/renamed/removed with file-level diff summaries; removed skills are marked in `deprecated.json` and hidden from results; conflicts are listed in `conflicts.json` with per-source variants under `catalog/_variants/`.

## Current status

`v1.0.0` — versions v0.0.1 … v0.0.15 tagged, then v1.0.0; 196 workspace tests. Read [`docs/EXIT-CRITERIA.md`](docs/EXIT-CRITERIA.md) for the 1.0.0 read-out (what is verified and what is still open). Eval on the 4-skill catalog (12 tasks): **Hit@1 0.917, Hit@k 1.000, mean 135.9 tokens, p50 7.3 ms**; E2E demo in [`docs/E2E-DEMO.md`](docs/E2E-DEMO.md).

## Build

```sh
cargo build --release
cargo test --workspace
```

On Windows `x86_64-pc-windows-gnu` without MSVC, put a 64-bit gcc/binutils directory first on `PATH` (needed by `ring` and import-library generation).

## License

MIT
