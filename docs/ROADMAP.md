# skilld roadmap

Versions increment by `0.0.1`. Every version is tagged (`v0.0.1` … `v0.0.19`) with a CHANGELOG entry.

| Version | Theme | Delivered |
|---|---|---|
| 0.0.1 | Skeleton & parsing | workspace, CLI, `SKILL.md` parser, directory hash, lockfile model, redaction, CI |
| 0.0.2 | Install core | local/GitHub fetch, atomic install into `.claude/skills` + `.agents/skills`, lockfile, uninstall |
| 0.0.3 | Audit gate v0 | 45-rule static pack, verdicts with evidence, quarantine, 12 malicious fixtures |
| 0.0.4 | BM25 index | tantivy index, incremental rebuild, metadata-only search |
| 0.0.5 | Hybrid retrieval | API embeddings + cache, RRF fusion |
| 0.0.6 | Rerank & budget | API reranker with heuristic fallback, top-50 → top-k |
| 0.0.7 | Routing | diversity dedupe, dependency expansion, hard token budget |
| 0.0.8 | MCP read tools | rmcp 3.16 stdio server, 5 tools, `skill-ops` meta-skill |
| 0.0.9 | MCP write gate | audit + policy + approval gating on install |
| 0.0.10 | Event ledger | append-only JSONL, redaction, timeline/why/replay/trace |
| 0.0.11 | Policy engine | allowlist/denylist, trust tiers, approvals |
| 0.0.12 | Multi-source | named sources, `skills-sh:`, `private:`, `src:` specs |
| 0.0.13 | Private registry | publish + registry list + private trust tier |
| 0.0.14 | Signing | ed25519 keygen/sign/trust/verify |
| 0.0.15 | LLM-assisted audit | optional classifier with cache + fallback |
| 0.0.16 | Permissions | declared network/exec/fs checks + audit integration |
| 0.0.17 | Bench harness | eval set, Hit@k/recall/latency/tokens, synthetic generator |
| 0.0.18 | Self-evolution | gap log, scaffold candidate skill, resolve |
| 0.0.19 | God view | rollback to backup + timeline/why/trace/replay |
| 0.0.20 | Alignment | docs, exit-criteria read-out, release build |

1.0.0 requires every criterion in [`EXIT-CRITERIA.md`](EXIT-CRITERIA.md) to be met with evidence.
