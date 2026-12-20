# Exit criteria read-out — 1.0.0 gate

Date: 2026-12-20 · Version: `0.0.20` · OS: Windows 11 x64 · Toolchain: rustc 1.100.1 (`x86_64-pc-windows-gnu`)

Baselines: **132 tests pass** across 8 crates (`cargo test --workspace`). Eval numbers are from a debug build unless labelled *release*; timing rows use the release binary (includes process spawn).

| Dimension | Criterion | Evidence | Status |
|---|---|---|---|
| 快 | Search returns ≤300 tokens | Route hard budget enforced by tests; eval mean **126.7 tokens** (budget 300); MCP `skill_search` test asserts ≤300 | ✅ |
| 快 | 10 万级索引：query p50 < 100 ms | 20,000-skill index (release, CLI end-to-end, 40 tasks): p50 **28.6 ms**, p95 **37.9 ms**, Hit@1/Hit@k **1.000**, mean **146.2 tokens**; 100k run aborted — Windows fixture generation (100k dirs) dominated wall time, needs in-memory generator | ✅ (at 20k; 100k unmeasured) |
| 快 | Install < 3 s | Local install *release* **52.8 ms** | ✅ |
| 快 | Cold start < 100 ms | `skilld --version` *release* median **16.5 ms** (min 14.2, n=20) | ✅ |
| 准 | Hit@1 meets target | Eval set (12 tasks, 4 skills): Hit@1 **0.917**, Hit@k **1.000**, recall **1.000**; synthetic 300: 1.000/1.000/1.000 | ✅ (eval set is small) |
| 准 | pass@1 ≥ baseline +5pp | Requires a real agent harness run (SkillsBench / OpenHands style) — not executed in this session | ❌ **blocker** |
| 准 | Curated false-block ≤ 2% | 3 benign curated fixtures: 0 findings, decision `allow` (0%) | ✅ (sample small) |
| 狠 | Trusted skills complete with zero intervention ≥ 90% | Allowlisted / `private` skills install without approval (smoke-verified); no automated multi-task statistic | 🟡 partial |
| 狠 | 100% of out-of-policy actions reported | `deny` / `policy` / `require_approval` events asserted in MCP tests and recorded by CLI | ✅ |
| 上帝视角 | 100% of mutating actions replayable | Append-only ledger records install, uninstall, rollback, policy, source, publish, sign, scaffold, inspect, audit, search, route, load | ✅ |
| 上帝视角 | `why` query < 1 s | Release `skilld why docx` median **17.3 ms** | ✅ |
| 上帝视角 | Rollback < 2 s | Release `skilld rollback docx` **29.9 ms** | ✅ |
| 上帝视角 | Redaction tests green | `skilld-core` redaction tests (OpenAI/GitHub/AWS/JWT/private-key/Bearer) | ✅ |
| 合规 | Known-malicious recall ≥ 95% | **12 / 12** malicious fixtures blocked (45 rules, 9 categories) | ✅ (synthetic fixture set) |
| 合规 | Curated 0 critical false positives | **0 / 3** | ✅ |
| 合规 | Un-audited skills cannot be installed | CLI and MCP install paths always fetch → audit → policy; malicious fixture install denied in tests | ✅ |
| 来源 | ≥2 public sources + private source | local dirs, GitHub, `skills-sh:` specs, named `src:` sources, private registry (`publish`/`private:`) | ✅ |
| 来源 | New source adapter < 1 day | Trait-based source adapter; 2 new source kinds + private registry implemented within this build | 🟡 qualitative |
| 来源 | Live GitHub fetch validated | Live `skilld install anthropics/skills@main:skills/docx` succeeded end-to-end: tarball fetch → manifest parse → audit `allow` → installed (sha256:`dd5ffb30…`) | ✅ |
| Agent-native | One sentence → agent finishes search/audit/install/load/execute | MCP stdio handshake verified (initialize + `tools/list`); ops tests cover the full gate sequence incl. approval | 🟡 partial (no real host-agent task run) |
| Agent-native | MCP exposes exactly 5 tools | `tools/list` returns exactly `skill_search`, `skill_audit`, `skill_install`, `skill_load`, `skill_list` | ✅ |
| 自演化 | Gap → scaffold → eval → publish → reindex → hit | End-to-end CLI loop: gap "convert markdown slides to deck" → scaffold `convert-markdown-slides-to` → audit allow → publish → index → route **0.905**, 41 tokens → resolved | ✅ |

## 1.0.0 verdict

**Not tagged.** One hard blocker remains:

1. **Real-agent pass@1 lift** — needs an external agent benchmark run (SkillsBench/OpenHands-style) against a no-skill baseline.

Secondary (not blocking, but should be tightened for 1.0): run `bench` on a larger real-world eval set, replace the 3-skill benign corpus with a larger curated set, and execute one full host-agent task through `skilld serve` (e.g. Claude Code calling the 5 tools).

Release-binary timing evidence (Windows 11, includes process spawn): cold start **16.5 ms** median, route end-to-end **26.9 ms** median, local install **52.8 ms**, rollback **29.9 ms**, `why` **17.3 ms**.

## Scale run (20k skills)

`skilld bench --synthetic 20000` generated 20,000 skills in a temp library and built the index (`index status` → `docs: 20000`). Re-measured with the release binary over the same index (40 tasks, `route --k 3 --budget 300 --no-dense`, CLI end-to-end incl. process spawn):

- Hit@1 **1.000**, Hit@k **1.000**
- p50 **28.64 ms**, p95 **37.89 ms**
- mean context tokens **146.2** (budget 300)

The 100k run was stopped: writing 100k `SKILL.md` folders on NTFS and re-parsing them dominated wall time (the router itself stayed in the tens-of-ms range). A 100k measurement needs the synthetic generator to avoid per-skill directory creation.
