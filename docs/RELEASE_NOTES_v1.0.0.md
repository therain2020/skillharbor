# skillharbor v1.0.0

**The intranet skill harbor for coding agents.** One GitHub repository aggregates scattered, already-vetted Agent Skills (`SKILL.md`) from team repos and internal marketplaces into a single normalized catalog. Newcomers find skills on a static Pages portal; agents fetch only the one they need over MCP — metadata first, hard 300-token budget, body on demand.

## Highlights

- **One-GitHub deployment** — `harbor init` scaffolds `sources.yaml`, `sync.yml` / `pages.yml` workflows, `skill-gap.yml` ISSUE template and `scenarios.yaml`. No server, no database.
- **Aggregation** — dir + GitHub sources; incremental sync (unchanged sources skipped by commit); added / changed / renamed / removed classification with file-level diff summaries; conflicts with variants (`catalog/_variants/`); deprecated registry; markdown PR body rendered for review.
- **Canonical SKILL.md v1** — `harbor lint` (non-blocking) and `harbor convert --fix` (alias mapping, kebab name, description normalization, list fixes, `meta.json`).
- **Retrieval** — static BM25 over the catalog, metadata-only results clamped to 300 tokens; optional tantivy router (`harbor route --repo`) with rerank, diversity and token budget.
- **Static Pages portal** — `harbor build-site`: index + search app (BM25 in vanilla JS), per-skill pages with source provenance and escaped SKILL.md, scenario cards (写周报 / 做PPT / 查数据 / 代码评审 / 会议纪要), skill-gap issue link.
- **MCP (stdio, exactly 5 tools)** — `skill_search`, `skill_load`, `skill_install` (no approval), `skill_list`, `skill_report_gap`; meta-skill `skills/skill-ops`.
- **Visibility tiers** — `public` / `org` / `restricted`; restricted skills are pointer-only in the central repo (`catalog/_restricted/<name>.json`) and token-gated through GitHub.
- **Gap loop** — `skill_report_gap` records the missing capability; `harbor gap add|list|scaffold|resolve` and the `skill-gap` issue template close it.
- **No compliance audit or approval by design** — source labels (source, repo, commit, team, hash, synced time), source allowlist and a non-blocking spec lint only.

## Evidence

- **196** workspace tests green across 12 workspace members (11 library crates + CLI).
- Eval (4-skill catalog, 12 tasks): **Hit@1 0.917, Hit@k 1.000, mean 135.9 tokens (budget 300), p50 7.27 ms**.
- Live GitHub source sync verified (`anthropics/skills`, subpath `skills/docx`).
- End-to-end demo (init → dir + GitHub sources → sync with conflict → static index → site → MCP search/load/install/gap → timeline): `docs/E2E-DEMO.md`.

## Quick start

```sh
harbor init my-skill-harbor && cd my-skill-harbor
harbor source add team-a github org/team-a-skills --subpath skills/ --team team-a
harbor sync --apply --pr-body sync-pr.md
harbor static-index
harbor build-site --out site
git add -A && git commit -m "sync: initial catalog" && git push
harbor serve --repo .            # MCP stdio for agents
```

See `docs/DEPLOY-github-only.md` for the full GitHub-only deployment guide.

## Assets

- `harbor-linux-x64`, `harbor-macos-x64`, `harbor-windows-x64.exe` — single-binary CLI + MCP server (`harbor serve`).

## Known limitations (honest)

- No real intranet newcomer pilot yet (time-to-first-successful-task, adoption).
- The restricted token-gated fetch path is implemented and covered for no-token denial; not exercised against a live restricted repository.
- Hit@1 numbers come from a 12-task / 4-skill eval set; run a larger real-world set before capacity planning.
- Sync PRs created with the default `GITHUB_TOKEN` don't trigger other workflows (use a GitHub App / PAT token if you need CI on sync PRs).
