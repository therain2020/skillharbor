# skillharbor v1.1.0

**The zero-infrastructure intranet skill harbor for coding agents.** This release completes the enterprise pilot feature set across VS Code Copilot, GCP OpenCode, and proxy-whitelist Linux OpenCode on top of a single intranet GitHub / GitHub Enterprise (GHE) repository—with multi-tier governance, clone-free bootstrap, bilingual portal navigation, context-bloat defense, and static Linux `musl` binaries.

## Highlights

- **Multi-tier governance & variant indexing** — `corp` / `dept` / `team` source tiers carry `[Corp-Audited]` / `[Dept-Audited]` / `[Team-Local]` badges. Open same-name variants under `catalog/_variants/` are indexed as `<skill>--<source>` in `manifest.json` and `search-index.json` with deterministic tie-breaking and idempotent repeat `harbor sync`; `restricted` variants remain pointer-only.
- **Zero-doc 3-environment bootstrap & GHE hardening** — `scripts/bootstrap.sh` and pure 7-bit ASCII `scripts/bootstrap.ps1` auto-detect the GHE host (`gh` `hosts.yml` → `git` remote → `github.com`), discover the central `skillharbor` repository by code name, support transient non-interactive `GITHUB_TOKEN`, honor enterprise self-signed CA bundles (`HARBOR_CA_BUNDLE`), and verify optional SHA-256 checksums.
- **Self-contained `harbor init`** — Scaffolds `scripts/bootstrap.sh`, `scripts/bootstrap.ps1`, `skills/skill-ops/SKILL.md`, and `scripts/pull-compliance-sources.example.sh` (REST/GitLab adapter for non-GitHub compliance platforms). Generated `sync.yml` / `pages.yml` remove hardcoded public URLs and honor `vars.HARBOR_BIN_URL`, `vars.HARBOR_GITHUB_HOST`, `vars.HTTPS_PROXY`, `vars.HARBOR_CA_BUNDLE`, and private GHE token auth.
- **Bilingual static GitHub Pages portal** — EN/zh-CN toggle with browser-language auto-detection and `localStorage` persistence, bilingual scenario cards, compliance-tier filter bar, zero-doc prompt card, and clone-free remote bootstrap one-liners for all three enterprise environments.
- **MCP runtime, client setup & context-bloat defense** —
  - `harbor setup-mcp`: non-destructive merge for VS Code project/global `mcp.json`, OpenCode `opencode.json` (skipping external `$schema` in offline/proxy mode), Claude, and Codex.
  - `harbor adopt [--include-global]`: migrates resident host skills into `~/.harbor/adopted` as an on-demand local BM25 index (`[Local-Adopted]`).
  - `harbor doctor` and `harbor verify-lock`: diagnose OS, runtimes, proxy mode, GHE endpoints, CA bundles, lock hashes, and revocations.
  - `harbor serve`: background TTL `git pull` auto-refresh, `revoked.json` kill-switch enforcement, prompt-only load-without-install (`recommended_action`), smart `skill_install` agent inference, pre-flight runtime/network/OS checks, and automatic `CARGO_PKG_VERSION` server version reporting.
- **Release pipeline** — Static `x86_64-unknown-linux-musl` Linux build (`harbor-linux-x64`) built with `musl-gcc`, macOS (`harbor-macos-x64`), and Windows (`harbor-windows-x64.exe`), each accompanied by a `.sha256` checksum and published by a race-free two-job GitHub Release workflow.

## Evidence

- **219** workspace tests green across 12 workspace members (11 library crates + CLI).
- 6-scenario local MCP stdio end-to-end demo passing via `scripts/run-local-demo.ps1`.
- Local `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and release build verified.

## Assets

- `harbor-linux-x64` (+ `harbor-linux-x64.sha256`) — static `x86_64-unknown-linux-musl` single-binary CLI + MCP server.
- `harbor-macos-x64` (+ `harbor-macos-x64.sha256`) — macOS single-binary CLI + MCP server.
- `harbor-windows-x64.exe` (+ `harbor-windows-x64.exe.sha256`) — Windows single-binary CLI + MCP server.

## Upgrade / Quick Start

Existing `v1.0.0` central repositories should re-run `harbor init --force` (or selectively copy the updated `scripts/`, `skills/skill-ops/SKILL.md`, and `.github/workflows/{sync,pages}.yml`), set `vars.HARBOR_BIN_URL` if mirroring releases on internal GHE, and re-sync:

```sh
harbor sync --apply --pr-body sync-pr.md
harbor static-index
harbor build-site --out site
```

Client bootstrap (or tell Copilot/OpenCode to search intranet GitHub for `skillharbor` and run `bootstrap`):

- **VS Code Copilot (Windows)**:
  ```powershell
  powershell -ExecutionPolicy Bypass -File scripts\bootstrap.ps1 -HostName <ghe-host> -Agent copilot -Adopt
  ```
- **GCP OpenCode**:
  ```sh
  HARBOR_GITHUB_HOST=<ghe-host> bash scripts/bootstrap.sh --agent opencode --adopt
  ```
- **Proxy-whitelist Linux OpenCode (with optional custom CA)**:
  ```sh
  export HTTPS_PROXY=http://<host-proxy-ip:port>
  export HARBOR_NETWORK_MODE=proxy-whitelist
  export HARBOR_GITHUB_HOST=<ghe-host>
  export HARBOR_CA_BUNDLE=/etc/ssl/certs/corp-root-ca.pem
  bash scripts/bootstrap.sh --agent opencode --adopt
  ```

## Known limitations

- Real intranet pilot verification is still pending across live GHE + self-signed CA + proxy-whitelist Linux OpenCode, GCP OpenCode, and VS Code Copilot.
- The restricted token-gated fetch path is covered for no-token denial and pointer-only storage; verify against a live restricted intranet repository during pilot rollout.
- Sync PRs created with the default `GITHUB_TOKEN` do not trigger other workflows (use a GitHub App or PAT secret if CI must run on sync PRs).
