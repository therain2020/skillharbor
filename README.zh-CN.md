# skillharbor

**给 coding agent 用的内网「技能港」。** 一个 GitHub 仓库把散落在各团队仓库、内部技能市场里的（已审核）`SKILL.md` 聚合、归一成一份统一目录；新人在静态门户上按场景找，agent 通过 MCP 只取最相关的那 1 个。

```
[团队仓库 / 技能市场 / 目录] --harbor sync--> catalog/ + _index/ + site/
                                                 |-> GitHub Pages 门户（人 / 新人）
                                                 |-> harbor serve（MCP，5 工具，≤300 tokens）
```

## 解决的两个痛点

1. **AI 找不到对的 skill、载入无关上下文** → 对聚合目录做静态 BM25 检索，只返回元数据并**硬性封顶 300 token**；agent 按需只 `skill_load` top-1 的正文。
2. **新人不知道有什么、去哪找**（内网更明显，且只能用合规/已审核的 skill）→ 纯静态 Pages 门户：场景卡（写周报/做PPT/查数据/代码评审/会议纪要）、搜索、带来源标注的技能详情页、以及「提交缺口」GitHub Issue 入口。

**明确不做**：二次安全审核、审批流、安全承诺。只做源白名单聚合 + 来源标注（来源/commit/同步时间）+ 不阻断的规范 lint。

## 落地：只依赖一个 GitHub 仓库

```sh
harbor init my-skill-harbor          # 生成 sources.yaml、scenarios.yaml、overrides.yaml、
                                     # catalog/_index/、.github/workflows/{sync,pages}.yml、
                                     # ISSUE 模板 skill-gap.yml、README、.gitignore
cd my-skill-harbor
harbor source add team-a dir  ../team-a/skills
harbor source add team-b github org/team-b-skills --subpath skills/ --team team-b
harbor sync --apply --pr-body sync-pr.md   # 聚合 → catalog/ + manifest + 冲突/废弃记录
harbor static-index                        # catalog/_index/search-index.json + stats.json
harbor build-site --out site               # 静态门户 → Pages
```

提交推送后在仓库开启 Pages（main 分支 `/site`）。`sync.yml` 每小时 + 手动/repository_dispatch 触发，跑完 `harbor sync --apply` 后**有变化就开 PR**（含变更表）。详见 [`docs/DEPLOY-github-only.md`](docs/DEPLOY-github-only.md)。

## 给 agent：MCP 恰 5 个工具

```sh
harbor serve --repo <中心仓> --root <项目目录> --home <harbor-home>
```

| 工具 | 作用 |
|---|---|
| `skill_search(query, k)` | 静态 BM25 检索目录索引；仅元数据；300 token 预算 |
| `skill_load(name)` | 按需取 SKILL.md 正文（restricted 需用户 token 可读源仓） |
| `skill_install(name, scope?, agent?)` | 从 catalog 装到 `.claude/skills` + `.agents/skills`，写 lockfile，无审批 |
| `skill_list()` | 查看已安装 |
| `skill_report_gap(query, reason?)` | 记录缺口（`gaps.jsonl` + 账本），给出 `[skill-gap]` issue 标题 |

元 skill `skills/skill-ops/SKILL.md` 已更新为 harbor 流程。

## 管理员常用命令

```sh
harbor lint <path>                 # Canonical SKILL.md v1 规范检查（不阻断）
harbor convert <path> [--fix]      # 归一化（别名映射/name 归一/admin desc 截断 + meta.json）
harbor source list|add|remove --repo .
harbor sync --repo . [--apply] [--source X] [--offline] [--pr-body FILE]
harbor static-index --repo .
harbor build-site --repo . [--out site]
harbor scenarios --repo .
harbor search/route <query> --repo .
harbor bench --tasks evals/tasks.jsonl --index-dir <repo>/catalog/_index/tantivy
harbor timeline / why / replay / trace
harbor gap add|list|scaffold|resolve
harbor install <spec> [--scan]      # 直接安装；--scan 为可选旧 45 规则扫描
harbor serve --repo <dir>           # MCP stdio server
```

## 信任与可见性

- **来源标注，非二次审核**：结果/页面展示来源、源仓库、commit、团队、visibility、hash、同步时间。来源经 `sources.yaml` 白名单；旧安全扫描可选（`harbor audit` / `install --scan`）。
- **三层可见性**：`public | org | restricted`。`restricted` 不进静态索引与门户，MCP 仅在用户 `GITHUB_TOKEN` 可读源仓时返回/加载（注意：见退出标准——restricted 正文目前仍落在中心仓 `catalog/`）。
- **漂移**：未变源按 commit 跳过；变更分类 added/changed/renamed/removed 并带文件级 diff 摘要；删除标记进 `deprecated.json` 且不再展示；冲突记入 `conflicts.json` 与 `catalog/_variants/`。

## 当前状态

`v1.0.0`：已打 tag `v0.0.1` … `v0.0.15` 与 `v1.0.0`；196 个测试全绿。1.0 判定见 [`docs/EXIT-CRITERIA.md`](docs/EXIT-CRITERIA.md)。4 技能目录 12 题评测：**Hit@1 0.917 / Hit@k 1.000 / 均值 135.9 tokens / p50 7.3ms**；端到端演示见 [`docs/E2E-DEMO.md`](docs/E2E-DEMO.md)。

## 构建

```sh
cargo build --release
cargo test --workspace
```

## 许可证

MIT
