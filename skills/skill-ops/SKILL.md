---
name: skill-ops
description: Operate the skillharbor MCP server to find, load, install and report gaps for Agent Skills on demand. Use when a task needs a capability that is not already installed.
version: 0.2.0
license: MIT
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
scenarios:
  - 找技能
  - 装技能
permissions:
  network: false
  exec: []
  fs: []
---

# Skill Ops (skillharbor)

When a task needs a capability you do not have, use the skillharbor MCP tools instead of improvising.

## Rules

1. **Search first with a capability-shaped query.** Call `skill_search` with `k <= 5`; results are metadata only (name, description, source, scenarios) and are clamped to a 300-token budget.
2. **Load exactly what you picked.** Call `skill_load(name)` for the single best match — never more than two skills.
3. **Install what you use.** `skill_install(name, scope="project")` writes the skill into `.claude/skills` and `.agents/skills`.
4. **Look at the source label.** Results carry their source repository/team; prefer the best match and prefer corporate sources when tied.
5. **If nothing fits, say so.** Reformulate once at most; then call `skill_report_gap(query, reason)` and tell the user what capability is missing. Do not loop.
6. **Never dump multiple skill bodies into context.**

## Typical sequence

`skill_search(query)` → `skill_load(best)` → `skill_install(best)` → do the task. Nothing fits → `skill_report_gap(query, reason)`.
