# skillharbor

**The intranet skill harbor for coding agents** — aggregate scattered, already-vetted Agent Skills (`SKILL.md`) from team repos and internal marketplaces into one normalized catalog; newcomers find by scenario, agents fetch only the one they need.

> Status: **v0.0.1** — baseline re-baselined under the skillharbor name. See [`docs/ROADMAP.md`](docs/ROADMAP.md) for the version plan and [`docs/EXIT-CRITERIA.md`](docs/EXIT-CRITERIA.md) for the 1.0.0 gate.

## What we are solving

1. **Agents load the wrong skill and waste context** → strong retrieval (BM25 + optional vectors + rerank + diversity dedupe + a hard **300-token budget**), metadata-only search, load top-1 body on demand.
2. **Newcomers don't know what skills exist or where they are** (worse on an intranet where only vetted skills are allowed) → one GitHub-backed catalog: static portal (scenario cards, search, detail pages, source labels, gap issues) + MCP for agents.

**Non-goals:** no second-pass audit or approval workflow; no security guarantees. We only aggregate allowlisted sources, keep source labels (source + commit + synced time) and run a non-blocking spec lint.

## Design constraints

- **GitHub-only deployment**: one central repository is the catalog, the search artifacts, the Pages portal, the sync workflow (GitHub Actions) and the gap board (Issues).
- **No server side**: agents run a local MCP binary (`harbor`) that reads the catalog; humans read GitHub Pages.
- **Default offline**: retrieval works without external APIs (optional embedding/rerank endpoints).

## Current state (0.0.1)

This release re-baselines the codebase from the previous iteration (`skilld`) under the new name:

- Binaries: `harbor` and `skillharbor` (alias)
- Data directory: `~/.harbor`; environment variables: `HARBOR_*`
- Crates: `skillharbor-core`, `-install`, `-audit`, `-index`, `-store`, `-mcp`, `-bench`, `-evolve`, `-cli`
- Existing building blocks (manifest/hashing/lockfile, index/route, MCP server, ledger, bench, evolve) are carried over; the harbor-specific pipeline (format normalization, aggregation sync, Pages portal, visibility tiers, gap flow) lands in the versions listed in the roadmap.

## Build

```sh
cargo build --release
cargo test --workspace
```

Note: on Windows `x86_64-pc-windows-gnu` without MSVC, put a 64-bit gcc/binutils directory first on `PATH` (needed by `ring` and windows import libraries).

## License

MIT
