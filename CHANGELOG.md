# Changelog

All notable changes to `skilld` are documented here. Versions increment by 0.0.1.

## 0.0.20 — 2026-12-20

- Docs: README (EN + zh-CN), `docs/ROADMAP.md`, `docs/EXIT-CRITERIA.md` with measured evidence; launch package updated with real numbers.
- 20,000-skill synthetic bench (release, CLI end-to-end): Hit@1/Hit@k 1.000, p50 28.6 ms, mean 146.2 tokens.
- Release timings: cold start 16.5 ms, route 26.9 ms, local install 52.8 ms, rollback 29.9 ms, `why` 17.3 ms; live GitHub fetch verified (`anthropics/skills@main:skills/docx`).
- 1.0.0 not tagged: blocked on a real-agent pass@1 benchmark run.

## 0.0.19 — 2026-12-20

- God view v1: `skilld rollback <name>` restores the most recent install backup (updates lockfile hash, records ledger event), completing timeline / why / trace / replay / rollback.

## 0.0.18 — 2026-12-20

- Self-evolution loop: `skilld gap add|list|scaffold|resolve`; gaps persist to `gaps.jsonl` + ledger, `scaffold` produces a valid candidate `SKILL.md` from a missing-capability query, `resolve` marks it satisfied by a published skill.

## 0.0.17 — 2026-12-20

- Benchmark harness: `skilld bench --tasks <jsonl> [--root --index-dir --build]` and `--synthetic N`; reports Hit@1, Hit@k, recall, p50/p95 latency, mean tokens, strategy, optional build ms.
- `evals/library` (4 curated skills) and `evals/tasks.jsonl` (12 tasks) committed as the baseline eval set.

## 0.0.16 — 2026-12-20

- Permission manifest enforcement: `skilld permissions <dir>` (declared network/exec/fs vs static usage violations); `skilld audit --permissions` upgrades violations to High findings (warn/approval).

## 0.0.15 — 2026-12-20

- Optional LLM-assisted audit for natural-language prompt injection (`skilld audit --llm`, env `SKILLD_LLM_AUDIT_URL/KEY/MODEL`): OpenAI-compatible, cached, 15s timeout, falls back to static verdict on failure; LLM can never downgrade a static deny.

## 0.0.14 — 2026-12-20

- ed25519 signing: `skilld keygen`, `skilld sign <dir> [--key-file]`, `skilld trust add|list`, `skilld verify <dir> [--pubkey]`.
- Signatures bind name + content hash + source; tampered content is rejected on verify; trusted-key store at `~/.skilld/trusted_keys.json`.

## 0.0.13 — 2026-12-20

- Private registry + publish: `skilld publish <dir> [--registry]` (refuses non-allow audit verdicts), `skilld registry list`; private registry dir layout `skills/<name>` + `index.json`.
- `private:<name>` installs get the `private` trust tier and auto-install under default policy.

## 0.0.12 — 2026-12-20

- Multi-source adapters: `skills-sh:owner/repo#<skill>`, `private:<name>`, `src:<source>/<skill>` and named sources config (`sources.json`).
- CLI: `skilld source list|add|remove`; install now fetches through `fetch_with_sources` and assigns the `private` trust tier to registry sources.

## 0.0.11 — 2026-12-20

- Policy engine wired into CLI: `skilld policy show [--json]`, `policy allow <name>`, `policy deny <name>`, `policy unallow/undeny`; mutations are recorded in the ledger.
- Trust tiers (verified/private/community), allowlist/denylist, blocked rules and approval-required severities enforced on install.

## 0.0.10 — 2026-12-20

- Append-only JSONL event ledger with secret redaction, `trace`/`why`/`replay`; CLI actions (install, deny, policy, audit, search, route, uninstall, quarantine) now record events.
- CLI: `skilld timeline [--subject] [--limit]`, `skilld why <query>`, `skilld replay`, `skilld trace <id>` (human + `--json`).

## 0.0.9 — 2026-12-20

- CLI install is now gated: fetch -> audit -> policy -> (approval) -> install; malicious skills are denied, community-tier skills require `skilld approve <name> <hash>`.
- CLI: `skilld approve <name> <content_hash> [--approver]`; install lockfile records the audit decision.

## 0.0.8 — 2026-12-20

- New `skilld-mcp` crate: rmcp 3.16 stdio MCP server with exactly 5 tools (`skill_search`, `skill_audit`, `skill_install`, `skill_load`, `skill_list`) plus a `skill-ops` meta-skill.
- CLI: `skilld serve [--root] [--index-dir] [--home]`; tool errors are agent-visible `CallToolResult::error`.
- 8 offline ops tests (search budget <=300 tokens, audit, install deny/approval/approve flows, load, list, ledger events).

## 0.0.7 — 2026-12-20

- Routing (`skilld-index::route`): BM25+dense RRF -> rerank -> diversity dedupe (MMR/Jaccard) -> 1-hop dependency expansion -> hard token budget.
- CLI: `skilld route <query> [--k 3] [--budget 300] [--no-dense] [--no-rerank] [--json]`.

## 0.0.6 — 2026-12-20

- Reranking: API reranker (`SKILLD_RERANK_API_URL`, 3s timeout, automatic heuristic fallback) + deterministic offline `HeuristicReranker`; top-50 -> top-k.
- CLI: search reranks by default; `--no-rerank` escape hatch.

## 0.0.5 — 2026-12-20

- Hybrid retrieval: API-backed dense embeddings with on-disk cache, RRF fusion (`skilld-index`).
- CLI: `skilld index build --vectors` (uses `SKILLD_EMBED_API_URL`, `SKILLD_EMBED_API_MODEL`, `SKILLD_EMBED_API_KEY`), `skilld search --no-dense` escape hatch.
- Note: local ONNX inference is behind an optional future feature; windows-gnu has no prebuilt `ort` binaries, so API embeddings are the default path.

## 0.0.4 — 2026-12-20

- New `skilld-index` crate: tantivy BM25 index with incremental rebuild, metadata-only search, `IndexStatus`.
- CLI: `skilld index build|status`, `skilld search <query>`.
- 27 index tests incl. 800-skill perf smoke (build ~1.4s, 20 queries ~205ms in debug).

## 0.0.3 — 2026-12-20

- New `skilld-audit` crate: 45-rule static rule pack across 9 categories, `Verdict` (allow/warn/deny) with line-level evidence, quarantine, permission risk listing.
- 12 malicious fixtures under `fixtures/malicious/`; audit recall 12/12, benign false-positive rate 0.
- CLI: `skilld audit <path>` (human + `--json`), `skilld quarantine <path>`.

## 0.0.2 — 2026-12-20

- New `skilld-install` crate: parse source specs, fetch from local dirs or GitHub tarballs, atomic install into `.claude/skills` + `.agents/skills` with backup/rollback, lockfile upsert, uninstall, list.
- CLI: `skilld install`, `skilld uninstall`, `skilld list` (with `--scope`, `--agent`, `--root`, `--audit`, `--json`).
- 10 install tests (idempotent reinstall, rollback on conflict, uninstall, registry resolve).

## 0.0.1 — 2026-12-20

- Initial workspace: `skilld-core`, `skilld` CLI.
- `SKILL.md` frontmatter parser (list/string `allowed-tools`, triggers, permissions).
- Deterministic directory content hashing (`sha256:`).
- `skills-lock.json` model with atomic save and upsert/remove.
- Agent target path resolution (`.claude/skills`, `.agents/skills`).
- Secret redaction utilities for logs and ledger.
- `skilld parse`, `skilld doctor`; fixtures + tests; 3-OS CI.
