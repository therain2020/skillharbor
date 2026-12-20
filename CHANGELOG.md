# Changelog

All notable changes to `skillharbor` are documented here. Versions increment by 0.0.1 from 0.0.1.

## 0.0.2 — 2026-12-20

- New `skillharbor-format` crate: Canonical SKILL.md v1 — lenient parse, deterministic normalize (alias mapping, name/description/list fixes), non-blocking spec lint (errors/warnings), `meta.json` (`SkillMeta`) with schema/hash/triggers/scenarios/source fields.
- CLI: `harbor lint <path> [--json]`, `harbor convert <path> [--fix] [--json]`.

## 0.0.1 — 2026-12-20

- Re-baseline under the `skillharbor` name: workspace/crates/modules/env (`HARBOR_*`)/data dir (`~/.harbor`) renamed from `skilld`; binaries `harbor` and `skillharbor`.
- Version numbering reset to 0.0.1; prior tags removed.
- Harbor roadmap + exit criteria written (`docs/ROADMAP.md`, `docs/EXIT-CRITERIA.md`); existing building blocks carried over.
