# skilld

**The agent-native skill supply-chain engine** — discover, audit, install, route and account for third-party Agent Skills (`SKILL.md`) in one command.

> Status: early development (`0.0.x`). Roadmap: [`D:\GitHub\plans\skilld\roadmap.md`](../plans/skilld/roadmap.md) (workspace-external planning doc).

## What it does

- **One sentence install** — an agent or human asks for a skill; skilld finds, audits, installs and loads it.
- **Compliance gate** — every skill gets a verdict with line-level evidence before it can be installed.
- **Strong retrieval** — hybrid BM25 + dense + rerank keeps irrelevant context out of the agent's window.
- **Extensible sources** — local, GitHub, skills.sh and private registries behind one adapter trait.
- **God-view ledger** — every search, audit, install and load is replayable, answerable (`why`), and reversible.

## Install / build

```sh
cargo build --release
cargo test --workspace
```

## Usage (0.0.1)

```sh
skilld parse path/to/skill        # print manifest + content hash
skilld doctor                     # print data directory status
```
