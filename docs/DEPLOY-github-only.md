# Deploying skillharbor with a single GitHub repository

Everything runs on one repository: catalog, static search index, Pages portal, sync (GitHub Actions) and the gap board (Issues). No servers, no databases, no extra services.

## 1. Create the central repository

```sh
harbor init skill-harbor      # creates the skeleton
cd skill-harbor
git init -b main && git add -A && git commit -m "chore: init skillharbor catalog"
gh repo create <org>/skill-harbor --public --source . --push
```

`harbor init` creates:

```
sources.yaml                  # allowlisted sources (edit or use `harbor source add`)
overrides.yaml                # conflict recommendation overrides (recommend: { skill: source })
scenarios.yaml                # scenario cards for the portal (write a report / slides / data / code review / meeting notes)
catalog/_index/.gitkeep       # generated manifest.json, search-index.json, stats.json, sources_state.json, tantivy/
.github/workflows/sync.yml    # hourly + manual + repository_dispatch sync; opens a PR when the catalog changed
.github/workflows/pages.yml   # deploys site/ to GitHub Pages
.github/ISSUE_TEMPLATE/skill-gap.yml   # "missing skill" issue form
README.md  .gitignore
```

## 2. Wire the sources

```sh
harbor source add team-a  dir    ../team-a/skills
harbor source add team-b  github org/team-b-skills --subpath skills/ --team team-b --visibility org
harbor source add market  github org/skill-marketplace --subpath skills/
```

`visibility`: `public` | `org` (default) | `restricted` (excluded from index/Pages; MCP needs a readable user token). `on_change`: `commit` | `pr` | `hold` (bookkeeping field for your workflow).

## 3. Sync, build, publish

```sh
harbor sync --apply --pr-body sync-pr.md     # plan + apply; PR body with change table
harbor static-index                          # catalog/_index/search-index.json + stats.json
harbor build-site --out site                 # portal (index.html, app.js, style.css, skills/<name>/)
git add -A && git commit -m "sync: initial catalog" && git push
```

Enable GitHub Pages: Settings → Pages → Source “Deploy from a branch” → `main` → `/site`.

## 4. How the Actions workflows behave

**sync.yml** (schedule hourly + `workflow_dispatch` + `repository_dispatch: skill-sync`):

1. checkout the central repo;
2. download the harbor binary from `HARBOR_BIN_URL` (repo variable; default points at the latest `skillharbor` release asset `harbor-linux-x64` — change it to your internal mirror if needed);
3. `harbor sync --apply --pr-body sync-pr.md` (uses `GITHUB_TOKEN`; put a read-only PAT/GitHub App token in a secret if your sources are private across orgs);
4. if the working tree changed: create branch `sync/<UTC timestamp>`, commit (`skillharbor[bot]`), push, `gh pr create --body-file sync-pr.md --label sync`.

The PR body contains the change table (kind / source / skill / commit / hash / diff summary), conflicts and skipped sources. To auto-commit instead of opening a PR, replace step 4 with `git add -A && git commit … && git push origin HEAD:${GITHUB_REF_NAME}` (then install a CODEOWNERS or protect `main` as needed).

Note: PRs created with the default `GITHUB_TOKEN` do not trigger other workflows (GitHub limitation). If you want CI on sync PRs, create them with a GitHub App/PAT token.

**pages.yml**: builds the site (`harbor build-site`) if `site/` is not committed and deploys via `actions/upload-pages-artifact` + `actions/deploy-pages`. Set Pages source to “GitHub Actions” if you use the workflow.

**visibility**: Pages visibility follows the repository Pages settings (internal Pages on GitHub Enterprise). Restricted skills are never included in `search-index.json` or generated pages.

## 5. Connect agents (MCP)

Install `harbor` locally (or from your internal binary mirror) and point it at the central repo checkout:

```json
{
  "mcpServers": {
    "skillharbor": {
      "command": "harbor",
      "args": ["serve", "--repo", "C:\\work\\skill-harbor", "--root", ".", "--home", "C:\\Users\\me\\.harbor"],
      "env": { "GITHUB_TOKEN": "<optional, for restricted sources>" }
    }
  }
}
```

The server reads `<repo>/catalog/_index/search-index.json` and `manifest.json`. It never needs a server process or the network except for restricted-skill permission checks / content fetches.

## 6. Operations

- **New/changed skills**: next sync (hourly or dispatch). Unchanged sources are skipped by commit.
- **Conflicts** (same name across sources): winner = first source in `sources.yaml` or `overrides.yaml` → `recommend: { <name>: <source> }`; other versions live under `catalog/_variants/<source>--<name>/`.
- **Removed upstream**: entry goes to `deprecated.json`, disappears from manifest/index/site.
- **Gaps**: user/agent files a `[skill-gap]` issue (template included) or calls `skill_report_gap`; `harbor gap list` shows local records; `harbor gap scaffold <id> --out candidates` generates a starter SKILL.md.
- **Token budget**: MCP `skill_search` clamps results to 300 tokens; agents should `skill_load` at most 1–2 skills (see `skills/skill-ops`).

## 7. Known constraints

- `skillharbor-catalog` currently writes restricted skills' content into `catalog/` too (they are hidden from index/site/MCP unless permitted, but a reader of the central repo can see them). Pointer-only storage is tracked in `docs/EXIT-CRITERIA.md`.
- Conflict losers are stored under `catalog/_variants/`; they are not indexed in the static site.
- GitHub API budget: one commit check per source per sync (skips unchanged), one tarball per changed source. Well within `GITHUB_TOKEN` limits for tens of sources.
