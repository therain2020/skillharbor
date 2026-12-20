# Exit criteria — 1.0.0 gate

Date: 2026-12-20 · Version: `0.0.1` (plan) — filled in as versions land.

| Dimension | Criterion | Evidence | Status |
|---|---|---|---|
| Aggregation | ≥2 source kinds (dir + GitHub) sync; incremental skip; dedupe/conflict grouping; upstream removal → deprecated & hidden | — | ⏳ |
| Normalization | Canonical SKILL.md v1 + meta.json; `convert --fix`; non-blocking `lint` report | — | ⏳ |
| Retrieval | Internal eval: Hit@1 ≥ 0.9, top-3 ≥ 0.95; route metadata ≤ 300 tokens; 10k p50 < 100 ms | — | ⏳ |
| Portal | `build-site` static Pages portal (search/scenarios/detail/source labels/gap), offline, smoke-tested | — | ⏳ |
| Drift | `sync --plan/--apply` classification + file-level diff; commit & PR modes; Actions templates | — | ⏳ |
| Agent | MCP exactly 5 tools (`skill_search`, `skill_load`, `skill_install`, `skill_list`, `skill_report_gap`); stdio handshake | — | ⏳ |
| Permissions | public/org/restricted tiers; restricted pointer-only; user-token check & fetch; Pages excludes restricted | — | ⏳ |
| Newcomer | scenario cards + gap GitHub issue template + `harbor init` central-repo scaffold | — | ⏳ |
| Quality | workspace tests green; `harbor bench` numbers recorded; e2e demo passes | — | ⏳ |

External validation (real company pilot / real newcomer data) is not part of automated acceptance and will be reported honestly.
