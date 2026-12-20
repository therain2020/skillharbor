# Changelog

All notable changes to `skilld` are documented here. Versions increment by 0.0.1.

## 0.0.1 — 2026-12-20

- Initial workspace: `skilld-core`, `skilld` CLI.
- `SKILL.md` frontmatter parser (list/string `allowed-tools`, triggers, permissions).
- Deterministic directory content hashing (`sha256:`).
- `skills-lock.json` model with atomic save and upsert/remove.
- Agent target path resolution (`.claude/skills`, `.agents/skills`).
- Secret redaction utilities for logs and ledger.
- `skilld parse`, `skilld doctor`; fixtures + tests; 3-OS CI.
