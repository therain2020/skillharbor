# Deploying `skillharbor` with a Single Intranet GitHub Repository

Everything runs on **one central repository** named `skillharbor`: normalized catalog, static BM25 search index, pure-static GitHub Pages portal, scheduled upstream sync (GitHub Actions), and the capability gap board (GitHub Issues). No microservices, no databases, and no extra client credentials beyond the developer's existing intranet GitHub token.

## 1. Create the Central `skillharbor` Repository

Naming the central repository `skillharbor` lets `scripts/bootstrap.ps1` and `scripts/bootstrap.sh` auto-discover it by code name via the GitHub / GitHub Enterprise (GHE) Search API (`/api/v3/search/repositories?q=skillharbor+in:name`) without requiring users to memorize an organization path.

```sh
harbor init skillharbor
cd skillharbor
git init -b main
git add -A
git commit -m "chore: init skillharbor central catalog"
gh repo create <org>/skillharbor --internal --source . --push
```

`harbor init` scaffolds:

```
sources.yaml                           # allowlisted compliance sources (tier: corp | dept | team)
overrides.yaml                         # conflict winner overrides (recommend: { skill: source })
scenarios.yaml                         # portal scenario cards (写周报 / 做PPT / 查数据 / 代码评审 / 会议纪要)
catalog/_index/.gitkeep                # manifest.json, search-index.json, stats.json, sources_state.json
.github/workflows/sync.yml             # hourly + manual + repository_dispatch sync; opens review PR on drift
.github/workflows/pages.yml            # builds and deploys site/ to GitHub Pages
.github/ISSUE_TEMPLATE/skill-gap.yml   # "[skill-gap]" missing-capability issue template
README.md  .gitignore
```

## 2. Wire Multi-Tier Compliance Sources (`corp` / `dept` / `team`)

Register allowlisted sources in `sources.yaml` with explicit governance tiers:

- `--tier corp` → `[Corp-Audited]` (company-wide audited baseline, highest compliance generality)
- `--tier dept` → `[Dept-Audited]` (department / business-unit domain catalog)
- `--tier team` → `[Team-Local]` (team practical repository tailored to day-to-day project workflows)

```sh
harbor source add corp-baseline github corp-sec/audited-skills --subpath skills/ --tier corp --visibility org
harbor source add data-dept     github data-platform/dept-skills --subpath skills/ --tier dept --team data
harbor source add team-alpha    github alpha/team-skills --subpath skills/ --tier team --team alpha
harbor source add sec-redteam   github corp-sec/redteam-skills --tier corp --visibility restricted
```

### Integrating Non-GitHub Internal Compliance Platforms

If your company or department compliance platform exposes skills over an internal REST API, GitLab instance, or artifact service rather than a GitHub repo:

1. Create `scripts/pull-compliance-sources.sh` in the central `skillharbor` repo to pull approved skills into a runner working directory (for example `.staging/corp-platform/`) using `COMPLIANCE_PLATFORM_TOKEN` from GitHub Actions Secrets.
2. Register that staged directory in `sources.yaml`:
   ```sh
   harbor source add corp-platform dir .staging/corp-platform --tier corp
   ```
3. The generated `.github/workflows/sync.yml` automatically runs `scripts/pull-compliance-sources.sh` whenever the file exists before invoking `harbor sync --apply`. End-user machines never need platform API keys—only intranet GitHub access.

## 3. Sync, Build Static Index, and Publish Portal

```sh
harbor sync --apply --pr-body sync-pr.md     # normalize & aggregate -> catalog/ + manifest.json
harbor static-index                          # catalog/_index/search-index.json + stats.json
harbor build-site --out site                 # static portal (zero-doc prompt, tier filters, 3-env guides)
git add -A
git commit -m "sync: initial skillharbor catalog"
git push
```

Enable GitHub Pages in repository settings (`Deploy from a branch` → `main` → `/site`, or `GitHub Actions` to use `.github/workflows/pages.yml`).

## 4. Rollout Across the Three Enterprise Client Environments

### Environment A: VS Code Copilot (Windows / macOS)

```powershell
powershell -ExecutionPolicy Bypass -File scripts\bootstrap.ps1 -HostName github.internal.corp -Agent copilot -Adopt
```

- Installs `harbor` to `~/.harbor/bin`, clones `<org>/skillharbor` to `~/.harbor/catalog-repo`, installs `.github/skills/skill-ops/SKILL.md`, and runs `harbor setup-mcp --agent copilot` to non-destructively merge `"skillharbor"` under `"servers"` in `.vscode/mcp.json`.

### Environment B: Google Cloud (GCP) OpenCode

```sh
HARBOR_GITHUB_HOST=github.internal.corp bash scripts/bootstrap.sh --agent opencode --adopt
```

- Installs `.opencode/skills/skill-ops/SKILL.md` and runs `harbor setup-mcp --agent opencode` to non-destructively merge `"skillharbor"` under `"mcp"` (`"type": "local"`, `"enabled": true`) in `opencode.json`.

### Environment C: Air-Gapped / Proxy-Whitelist Linux OpenCode inside Windows

For Linux VMs or containers without a external NIC that reach intranet GitHub exclusively through a host proxy whitelist and an enterprise self-signed root CA:

1. Publish the static `x86_64-unknown-linux-musl` `harbor-linux-x64` binary to the central `skillharbor` GitHub Releases so the Linux VM requires zero `glibc`, GCC, or `crates.io` access.
2. Run bootstrap with proxy and CA environment variables:
   ```sh
   export HTTPS_PROXY=http://<windows-host-proxy-ip:port>
   export HARBOR_NETWORK_MODE=proxy-whitelist
   export HARBOR_GITHUB_HOST=github.internal.corp
   export HARBOR_CA_BUNDLE=/etc/ssl/certs/corp-root-ca.pem
   bash scripts/bootstrap.sh --agent opencode --adopt
   ```
3. `harbor setup-mcp` automatically persists `HARBOR_GITHUB_HOST`, `HARBOR_NETWORK_MODE=proxy-whitelist`, `HTTPS_PROXY`, and `HARBOR_CA_BUNDLE` into `opencode.json`, and `harbor` blocks incompatible skills (e.g., `network: internet` or missing `python3`/`node`) before execution.

## 5. Preventing Local Context Bloat (`Load-Only` + `harbor adopt`)

- **Default Load-Only for Prompt Skills**: `skill_load` inspects whether a skill bundles scripts or helper files. For pure prompt skills (`has_bundled_files: false`), it returns `"recommended_action": "execute_directly_without_install"`, keeping `.github/skills` and `.opencode/skills` clean.
- **One-Command Cleanup for Existing Heavy Users**: Running `harbor adopt` (or passing `-Adopt` / `--adopt` to `bootstrap`) backs up and moves unmanaged local skills out of `.github/skills`, `.opencode/skills`, `.claude/skills`, and `.agents/skills` (preserving `skill-ops` and any `--keep <name>` pins) into `~/.harbor/adopted/`, builds a local static BM25 index (`[Local-Adopted]`), and serves them seamlessly through `skill_search` + `skill_load` within the 300-token budget.

## 6. Governance, Visibility & Kill Switch Operations

- **Restricted Skills (`visibility: restricted`)**: Stored pointer-only under `catalog/_restricted/<name>.json` (never in `search-index.json` or Pages). `skill_search` and `skill_load` verify access and fetch `SKILL.md` live using the developer's own `GITHUB_TOKEN`.
- **Emergency Kill Switch (`revoked.json`)**: Listing a skill in `revoked.json` immediately blocks `skill_load`, `skill_install`, and `harbor verify-lock`, and surfaces a critical removal alert in `skill_list`.
- **Conflicts & Gaps**: Same-name skills across sources record variants in `conflicts.json` and `catalog/_variants/` (resolvable via `overrides.yaml`); missing capabilities flow into `[skill-gap]` Issues via the portal or `skill_report_gap`.
