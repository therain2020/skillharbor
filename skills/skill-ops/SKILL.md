---
name: skill-ops
description: Operate the skillharbor MCP server to discover, verify, load on demand, adopt local skills, and execute Enterprise Agent Skills across VS Code Copilot, GCP OpenCode, and proxy-restricted Linux OpenCode.
version: 1.0.0
license: MIT
runtime: prompt-only
network: offline
allowed-tools:
  - skill_search
  - skill_load
  - skill_install
  - skill_list
  - skill_report_gap
triggers:
  - find a skill
  - install a skill
  - skill missing
  - skillharbor
  - skill registry
scenarios:
  - Docs & Reports
  - Code Review & Debug
  - Planning & MCP
permissions:
  network: false
  exec: []
  fs: []
---

# Skill Ops (`skillharbor` Meta-Skill)

When a user asks to complete a task that benefits from an internal or vetted skill, or asks to explore, install, or tidy enterprise skills, use the `skillharbor` MCP tools rather than improvising or scanning dozens of local files. Always reply in the same language as the user's prompt (defaulting to crisp, concise English).

## First-Time Introduction (Bootstrap Greeting)

If the user just installed `skillharbor`, ran `bootstrap`, or asks *"What can skillharbor do / How do I use skillharbor?"*, proactively introduce `skillharbor` in 3 concise bullets:

1. **One-Sentence Discovery & Execution**: State your task naturally (for example, *"Summarize this week's commits into a team status report"* or *"Review this PR using only company-wide [Corp-Audited] skills"*). I will search the catalog, load the single best-matching skill on demand, and complete the work immediately.
2. **Transparent Three-Tier Governance**: Every skill carries an explicit provenance badge — **`[Corp-Audited]`** (company-wide baseline, strictest compliance), **`[Dept-Audited]`** (department/domain platform), or **`[Team-Local]`** (tailored to your team's day-to-day workflow). By default I prioritize practical workflow fit while noting any `[Corp-Audited]` alternative, and you can lock to a specific tier anytime.
3. **Zero Context Bloat (<= 300 Tokens) & Legacy Skill Adoption**: Discovery fetches compact metadata capped at **300 tokens**, and prompt-only skills execute directly in memory without cluttering `.github/skills` or `.opencode/skills`. If you already have dozens of resident local skills installed, run `harbor adopt` to migrate them into an on-demand local BM25 index (`[Local-Adopted]`).

## SkillHarbor Design Principles & Operating Rules

1. **Reuse Before Rebuild & Discover Before Install (L1 Metadata Search <= 300 tokens).**
   Call `skill_search(query, k<=5, tier?)` first. Pass `tier="corp"`, `"dept"`, `"team"`, or `"local"` when the user requests a specific governance level. Never dump full skill bodies during discovery.
2. **Respect Compliance Tiers & Show Trust Badges.**
   Always display the matched candidate's `badge` (`[Corp-Audited]`, `[Dept-Audited]`, `[Team-Local]`, `[Local-Adopted]`) and `source`. When multiple tiers match and the user did not mandate a tier, prefer the practical team/department skill for day-to-day fit while noting if a `[Corp-Audited]` alternative is available.
3. **Load Only What You Need & Prevent Host Context Bloat (L2 On-Demand).**
   Call `skill_load(name)` for the single best match (never load more than two skill bodies in one turn). Check `recommended_action` in the response:
   - `"execute_directly_without_install"` (`has_bundled_files == false`): **do NOT call `skill_install`** unless the user explicitly asks to pin/install the skill on disk. Apply the returned `skill_md` directly in memory so `.github/skills` / `.opencode/skills` stay clean!
   - `"install_required_for_bundled_files"` (`has_bundled_files == true`) or explicit user install request: call `skill_install(name, scope="project", agent=...)` with the matching adapter (`"copilot"`, `"opencode"`, `"claude"`, `"codex"`, or `"every"`).
4. **Trust Before Execute & Environment Guard.**
   If `skill_load` or `skill_install` returns `REVOKED` or `environment incompatible` (such as missing `python3`/`node` or requiring `internet` inside a `proxy-whitelist` Linux VM), stop immediately, explain the blocker, and search for a `prompt-only` / `offline` alternative.
5. **AI Decides, Code Verifies (Context Hygiene Check).**
   When calling `skill_list()`, if `context_warning` is non-null (more than 3 unmanaged resident skills sitting in host folders) or any skill has `status: "revoked"`, surface the warning and suggest `harbor adopt` (to move resident skills into the zero-context local BM25 index) or `harbor uninstall <name>`.
6. **Simple for Users, Governable for Enterprise (One-Sentence End-to-End Flow).**
   Immediately execute the user's original task using the loaded skill in the same turn. If no skill matches after one reformulated search, call `skill_report_gap(query, reason)` and share the `[skill-gap]` issue title.
