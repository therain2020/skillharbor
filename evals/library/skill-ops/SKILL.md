---
name: skill-ops
description: Operate the skillharbor MCP server to find, audit, install and load Agent Skills on demand. Use when a task needs a capability that is not already installed.
version: 0.1.0
license: MIT
allowed-tools:
  - skill_search
  - skill_audit
  - skill_install
  - skill_load
  - skill_list
triggers:
  - find a skill
  - install a skill
  - skill missing
  - skillharbor
permissions:
  network: false
  exec: []
  fs: []
---

# Skill Ops

When a task needs a capability you do not have, use the skillharbor MCP tools instead of improvising.

## Rules

1. **Search first, with a capability-shaped query** (what you need to do, not the feature name). Call `skill_search` with `k <= 5`; results are metadata only.
2. **Audit before install.** Never call `skill_install` on a skill you have not audited in this conversation. If `skill_audit` returns `deny`, stop and tell the user. If it returns `warn`, install only after the user approves, or skip it.
3. **Load only what you need.** Call `skill_load` for the single best skill (at most two). Do not dump multiple skill bodies into context.
4. **Prefer trusted sources.** Private and verified sources install without asking; community sources require approval.
5. **Respect budget.** If the first search returns nothing useful, reformulate once, then tell the user what capability is missing. Do not loop.
6. **Record gaps.** When a capability is missing, say so explicitly so it can be scaffolded later.

## Typical sequence

`skill_search(query)` → `skill_audit(name)` → `skill_install(name, scope)` → `skill_load(name)` → do the task.
