# skilld

**Agent-native skill supply-chain engine** — find, audit, install, route and account for Agent Skills (`SKILL.md`) in one command.

> Status: `0.0.20` — feature-complete against the roadmap. See [`docs/EXIT-CRITERIA.md`](docs/EXIT-CRITERIA.md) for the 1.0.0 read-out.

## What it does

- **One-sentence install** — an agent or human asks for a skill; skilld finds, audits, installs and loads it.
- **Compliance gate** — 45 static rules across 9 categories + optional LLM assist + permission manifest checks; verdicts are `allow` / `warn` / `deny` with file:line evidence, quarantine, and ed25519 publisher signatures.
- **Strong retrieval** — BM25 (tantivy) + optional dense embeddings (API-backed, cached) fused with RRF, rerank, diversity dedupe, dependency expansion and a **hard 300-token budget**: irrelevant context never reaches the agent.
- **Agent-native** — exactly 5 MCP tools (`skill_search`, `skill_audit`, `skill_install`, `skill_load`, `skill_list`) over stdio, plus a `skill-ops` meta-skill that tells the agent how to use them.
- **Extensible sources** — local dirs, GitHub tarballs, `skills-sh:` specs, named sources (`src:<name>/<skill>`), and a private registry (`skilld publish` / `private:<name>`).
- **God view** — every action is an append-only JSONL event (secrets redacted): `timeline`, `why`, `trace`, `replay`, and `rollback` in seconds.
- **Self-evolution loop** — record a missing capability (`gap add`), scaffold a candidate `SKILL.md`, audit, publish, re-index, and it is retrieved next time.

## Crates

| Crate | Responsibility |
|---|---|
| `skilld-core` | `SKILL.md` manifest, deterministic directory hash, lockfile, agent target paths, redaction |
| `skilld-install` | fetch (local/GitHub/skills-sh/private), atomic install + backup/rollback, lockfile, sources, private registry publish |
| `skilld-audit` | static rule pack, verdicts with evidence, quarantine, permission checks, optional LLM audit |
| `skilld-index` | tantivy BM25, dense embeddings + cache, RRF, rerank (API + heuristic), budgeted routing |
| `skilld-store` | append-only ledger, policy engine, approvals, ed25519 signing/trust store |
| `skilld-mcp` | rmcp 3.x stdio MCP server (5 tools) + testable ops |
| `skilld-bench` | Eval harness: Hit@1/Hit@k, recall, p50/p95, mean tokens, synthetic generator |
| `skilld-evolve` | Gap log, candidate skill scaffolding, resolution tracking |
| `skilld` (CLI) | Unified command line |

## Quick start

```sh
cargo build --release
skilld --help
```

### Audit and install

```sh
skilld audit path/to/skill                 # verdict + line-level evidence
skilld audit path/to/skill --permissions    # + declared-permission enforcement
skilld audit path/to/skill --llm            # + optional LLM assist (SKILLD_LLM_AUDIT_URL)
skilld permissions path/to/skill

skilld policy allow docx                    # auto-approve an allowlisted skill
skilld install path/to/skill                # audit -> policy -> install
skilld install owner/repo@main:skills/x     # GitHub tarball
skilld install skills-sh:owner/repo#docx
skilld install private:docx                 # private registry (highest trust tier)
skilld approve docx sha256:<hash>           # approve a community skill once
skilld list
skilld uninstall docx
skilld rollback docx                        # restore the most recent backup
```

Installs are atomic and write to `.claude/skills/` and `.agents/skills/` (or `~/.claude/skills`, `~/.agents/skills` with `--scope global`), pinned in `skills-lock.json`.

### Retrieval

```sh
skilld index build --root ~/.skilld/library --index-dir ~/.skilld/index
skilld index build --vectors      # also embed via SKILLD_EMBED_API_URL (cached)
skilld search "release notes from git history" -k 5
skilld route "create a word report" --k 3 --budget 300
```

Env for optional model-backed paths:

| Variable | Purpose |
|---|---|
| `SKILLD_EMBED_API_URL` / `_MODEL` / `_KEY` | OpenAI-compatible `/embeddings` for dense retrieval |
| `SKILLD_RERANK_API_URL` / `_MODEL` / `_KEY` | Cohere/Jina-style rerank endpoint (3s timeout, heuristic fallback) |
| `SKILLD_LLM_AUDIT_URL` / `_MODEL` / `_KEY` | OpenAI-compatible chat endpoint for LLM-assisted audit (cached) |
| `SKILLD_HOME`, `SKILLD_ROOT`, `SKILLD_INDEX_DIR`, `SKILLD_REGISTRY_DIR` | Data/root/index/registry overrides |

### MCP server (for agents)

```sh
skilld serve --root . --index-dir ~/.skilld/index
```

```json
{
  "mcpServers": {
    "skilld": { "command": "skilld", "args": ["serve", "--root", ".", "--index-dir", "~/.skilld/index"] }
  }
}
```

Tools: `skill_search` (metadata only, ≤300 tokens) → `skill_audit` → `skill_install` (policy-gated; `deny`/`require_approval` become visible tool errors) → `skill_load` → `skill_list`.

### Sources, publish, signing

```sh
skilld source add mycorp local /path/to/skills-root
skilld source list
skilld install src:mycorp/docx

skilld publish ./my-skill                   # audit must be allow; writes ~/.skilld/registry
skilld registry list

skilld keygen                               # ~/.skilld/keys/default.key
skilld sign ./my-skill --key-file <key>     # writes ./my-skill.sig
skilld trust add alice <public_key>
skilld verify ./my-skill
```

### Ledger (god view)

```sh
skilld timeline --limit 20
skilld timeline --subject docx
skilld why docx
skilld trace <event-id>
skilld replay --json
```

### Bench

```sh
skilld bench --tasks evals/tasks.jsonl --root evals/library --index-dir /tmp/skilld-idx --build
skilld bench --synthetic 300
```

### Self-evolution

```sh
skilld gap add "convert markdown to slides" --reason "no skill matched"
skilld gap list --open
skilld gap scaffold <gap-id> --out ./candidates
skilld gap resolve <gap-id> convert-markdown-to-slides
```

## Measured results (debug build, 2026-12-20)

| Metric | Result |
|---|---|
| Eval set (12 tasks, 4 skills): Hit@1 / Hit@k / recall | **0.917 / 1.000 / 1.000** |
| Eval latency p50 / p95 | **6.5 ms / 10.7 ms** |
| Mean context tokens (budget 300) | **126.7** |
| Synthetic 300 skills: Hit@1 / Hit@k / recall | 1.000 / 1.000 / 1.000 |
| Synthetic 300 skills: p50 router latency | 13.4 ms |
| Synthetic 20,000 skills (release, CLI end-to-end): Hit@1 / Hit@k / p50 / mean tokens | **1.000 / 1.000 / 28.6 ms / 146.2** |
| Malicious fixtures caught | **12 / 12** (1.000) |
| Benign curated false positives | **0 / 3** |
| Release timings (Windows 11): cold start / route / local install / rollback / `why` | **16.5 / 26.9 / 52.8 / 29.9 / 17.3 ms** |
| Live GitHub fetch | `anthropics/skills@main:skills/docx` installed end-to-end (audit allow) |
| Unit + integration tests | **132** across 8 crates |

See [`docs/EXIT-CRITERIA.md`](docs/EXIT-CRITERIA.md) for the full 1.0 read-out and what remains unmeasured.

## Data directory (`~/.skilld`)

```
config.json          policy (allowlist/denylist, trust tiers, approval severities)
sources.json         named sources
library/             installed library root for indexing
index/               tantivy index + vectors.json + hashes.json + meta.json
ledger/events.jsonl  append-only, redacted event ledger
approvals.json       human approvals (skill + content hash)
trusted_keys.json    ed25519 publisher keys
quarantine/          quarantined skills
backups/<name>/<ts>  install backups used by rollback
registry/            private registry (skills/<name>, index.json)
gaps.jsonl           recorded capability gaps
```

## Trust model

- Default trust tiers: `private` (registry) > `verified` (publisher) > `community`.
- Default policy auto-installs `verified` + `private`; allowlisted skills auto-install; everything else needs `skilld approve`.
- Audit `deny` is absolute; `warn` requires approval; undeclared network/exec/fs usage is flagged by `--permissions`.
- Signatures bind `name` + content hash + source; tampering is rejected on `verify`.

## License

MIT
