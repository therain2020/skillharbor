# Exit criteria — 1.0.0 gate

Date: 2026-12-20 · Version: `v0.0.14` · Windows 11 x64 · rustc 1.100.1 (`x86_64-pc-windows-gnu`) · **190 workspace tests green**

| Dimension | Criterion | Evidence | Status |
|---|---|---|---|
| Aggregation | ≥2 source kinds (dir + GitHub) sync; incremental skip; dedupe/conflict; upstream removal → deprecated & hidden | dir source verified in 0.0.4; live GitHub source (`anthropics/skills`, subpath `skills/docx`) verified in 0.0.5; conflict between localdir + gh `docx` recorded in `conflicts.json` (0.0.13 e2e); deprecated/rename covered by catalog crate tests | ✅ |
| Normalization | Canonical SKILL.md v1 + meta.json; `convert --fix`; non-blocking `lint` | `skillharbor-format` 41 tests; `harbor lint/convert` smoke (7 fixes applied on a messy skill, idempotent) | ✅ |
| Retrieval | Eval Hit@1 ≥ 0.9, top-3 ≥ 0.95; route metadata ≤ 300 tokens; p50 < 100 ms | 4-skill catalog / 12 tasks: Hit@1 **0.917**, Hit@k **1.000**, mean **135.9 tokens**, p50 **7.27 ms**; 20k synthetic library (same router): p50 **28.6 ms**, Hit@1 1.000 (debug) | ✅ |
| Portal | `build-site` static Pages portal (search/scenarios/detail/source labels/gap), offline, smoke-tested | site crate 12 tests; smoke: 5 pages / 4 docs / 7381-byte search-index; scenario chips (写周报/做PPT/查数据/代码评审/会议纪要), gap issue link, HTML-escaped SKILL.md | ✅ |
| Drift | `sync --plan/--apply` classification + file-level diff; commit & PR modes; Actions templates | plan/apply + diff_summary + `--pr-body` verified; `sync.yml` template opens a branch + PR with the change table (auto-commit variant documented) | ✅ |
| Agent | MCP exactly 5 tools (`skill_search`, `skill_load`, `skill_install`, `skill_list`, `skill_report_gap`); stdio handshake | stdio handshake verified: `tools/list` = 5 tools; `skill_search("word document")` → docx (28 tokens); e2e load/install/gap via MCP; 7 ops tests | ✅ |
| Permissions | public/org/restricted tiers; restricted pointer-only metadata; user-token check & fetch; Pages excludes restricted | tiers + exclusion from static index/Pages + token-gated MCP search/load implemented and tested; **restricted skills are pointer-only** (`catalog/_restricted/<name>.json`, no content in the central repo; variants too), flips between tiers clean the old tier — 6 new catalog tests cover pointer-only add/change/remove/rename/conflict/flip | ✅ |
| Newcomer | scenario cards + gap GitHub issue template + `harbor init` central-repo scaffold | `harbor scenarios`, `harbor init` (9 files incl. `skill-gap.yml`), gap reported via MCP → `gaps.jsonl` | ✅ |
| Quality | workspace tests green; `harbor bench` numbers recorded; e2e demo passes | 190 tests; eval numbers above; `docs/E2E-DEMO.md` | ✅ |

## 1.0.0 verdict

**All automated gate criteria are met** (after 0.0.15 pointer-only restricted storage): 196 workspace tests green; eval numbers recorded; e2e demo passes; live dir + GitHub sources verified.

Tagged `v1.0.0`.

**Not part of automated acceptance (honest note):** a real intranet pilot with newcomers (time-to-first-successful-task, adoption) has not been run; the restricted token-gated fetch path is covered by code/tests for the no-token denial and manifest logic, but a live restricted GitHub repo was not exercised. A larger real-world eval set is recommended before relying on Hit@1 numbers for capacity planning.
