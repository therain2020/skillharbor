# skillharbor roadmap

Versions increment by `0.0.1` from `v0.0.1`. Every version is a demonstrable slice with a gate (fmt + clippy + tests + acceptance).

## A Baseline
| Version | Theme | Deliverable |
|---|---|---|
| 0.0.1 | Re-baseline | rename skilld → skillharbor (`harbor` binary, `HARBOR_*`, `~/.harbor`), version reset, tags reset, tests green |
| 0.0.2 | Canonical format v1 | `skillharbor-format`: canonical SKILL.md schema + normalize + lint; `harbor lint`, `harbor convert --fix` |
| 0.0.3 | Remove the gate | install default: no approval, no scan (`--scan` optional); MCP drop audit semantics; policy off by default |

## B Aggregation
| Version | Theme | Deliverable |
|---|---|---|
| 0.0.4 | sources.yaml + dir sync | `harbor source add/list/remove`; `harbor sync` (dir sources) → `catalog/` + meta.json + dedupe + `conflicts.json` |
| 0.0.5 | GitHub source + incremental | skip unchanged sources by commit; added/changed/renamed/removed classification; `deprecated.json` |
| 0.0.6 | Drift & PR mode | `sync-plan.json` with file-level diff; `--branch` / `--pr-body`; workflow templates (sync/pages); `harbor init` |

## C Retrieval & Portal
| Version | Theme | Deliverable |
|---|---|---|
| 0.0.7 | Catalog retrieval & routing | index catalog; BM25 + optional vectors + rerank + diversity + 300-token budget; `harbor search/route` |
| 0.0.8 | Static search artifacts | `_index/manifest.json`, `search-index.json` (precomputed BM25), `stats.json` |
| 0.0.9 | Pages portal | `harbor build-site` → static portal (search, scenario cards, detail pages, source labels, gap entry) |

## D Agent & Governance
| Version | Theme | Deliverable |
|---|---|---|
| 0.0.10 | MCP 5 tools | `skill_search` / `skill_load` / `skill_install` / `skill_list` / `skill_report_gap`; `harbor mcp --repo\|--dir`; updated `skill-ops` meta-skill |
| 0.0.11 | Visibility inheritance | public/org/restricted tiers; restricted = pointer-only metadata; user-token permission check + fetch; Pages excludes restricted |
| 0.0.12 | Gap loop | issue template + label workflow; `harbor gap list`; `scenarios.yaml` |

## E Acceptance
| Version | Theme | Deliverable |
|---|---|---|
| 0.0.13 | Bench & e2e | internal eval set; `harbor bench` (Hit@1/top3/tokens/p50); e2e demo (2 sources → sync → site → MCP → install → timeline) |
| 0.0.14 | Docs & release | README (newcomer/admin/agent), `docs/DEPLOY-github-only.md`, `docs/EXIT-CRITERIA.md`, launch sync; 1.0.0 judgment |
