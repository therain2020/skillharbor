# skillharbor

**给 coding agent 用的内网「技能港」** —— 把散落在各团队仓库、内部技能市场里的（已审核）`SKILL.md` 聚合、归一成一份统一目录；新人按场景找得到，agent 按需求只取最相关的那 1 个。

> 状态：**v0.0.1** —— 在 skillharbor 名下重定基线。版本计划见 [`docs/ROADMAP.md`](docs/ROADMAP.md)，1.0.0 门槛见 [`docs/EXIT-CRITERIA.md`](docs/EXIT-CRITERIA.md)。

## 解决的两个痛点

1. **AI 找不到对的 skill、载入无关上下文** → 强检索（BM25 + 可选向量 + 重排 + 多样性去重 + **硬 300 token 预算**）：先只回元数据，选中才加载正文。
2. **新人不知道有什么 skill、去哪找**（内网更明显，且只能用合规/已审核的）→ 一个 GitHub 仓库撑起全部：静态门户（场景卡、搜索、详情、来源标注、缺口 Issue）+ 给 agent 的 MCP。

**明确不做**：二次审核/审批流/安全承诺。只做源白名单聚合、来源标注（来源 + commit + 同步时间）、不阻断的规范 lint。

## 设计约束

- **只依赖一个 GitHub**：中心仓库 = 目录 + 静态检索产物 + Pages 门户 + Actions 同步 + Issue 缺口看板。
- **无服务端**：agent 用本地 MCP 二进制（`harbor`）读目录；人看 Pages。
- **默认离线可用**：检索不依赖外部 API（向量/重排为可选）。

## 当前状态（0.0.1）

本次把上一代代码（`skilld`）在 skillharbor 名下重定基线：

- 二进制：`harbor`（别名 `skillharbor`）；数据目录 `~/.harbor`；环境变量 `HARBOR_*`
- crate：`skillharbor-core / -install / -audit / -index / -store / -mcp / -bench / -evolve / -cli`
- 已有积木（manifest/哈希/锁文件、检索路由、MCP、账本、bench、evolve）继承；harbor 专属管线（格式归一、聚合同步、Pages 门户、权限继承、缺口流）按路线图后续版本落地。

## 构建

```sh
cargo build --release
cargo test --workspace
```

## 许可证

MIT
