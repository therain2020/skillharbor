# skilld

**给 agent 用的技能供应链引擎** — 一句话完成 Agent Skills（`SKILL.md`）的发现、审计、安装、强检索与全程留痕。

> 状态：`0.0.20`，roadmap 功能已全部落地；1.0.0 判定见 [`docs/EXIT-CRITERIA.md`](docs/EXIT-CRITERIA.md)。

## 它做什么

- **一句话安装**：agent 或人提出需求，skilld 负责找、审、装、加载。
- **合规闸门**：45 条静态规则（9 类）+ 可选 LLM 辅助审计 + 权限清单检查；verdict 为 `allow` / `warn` / `deny` 并带 `文件:行号` 证据，支持隔离区与 ed25519 发布者签名。
- **强检索省上下文**：tantivy BM25 + 可选稠密向量（API 嵌入 + 本地缓存）RRF 融合、重排、多样性去重、依赖扩展，**硬性 300 token 预算**，无关上下文不进 agent 窗口。
- **Agent 原生**：stdio MCP 只暴露 5 个工具（`skill_search`、`skill_audit`、`skill_install`、`skill_load`、`skill_list`），并附带 `skill-ops` 元 skill 告诉 agent 怎么用。
- **来源可扩展**：本地目录、GitHub tarball、`skills-sh:`、命名源（`src:<name>/<skill>`）以及私有 registry（`skilld publish` / `private:<name>`）。
- **上帝视角**：所有动作写入追加式 JSONL 账本（敏感信息脱敏），支持 `timeline` / `why` / `trace` / `replay` 与秒级 `rollback`。
- **自演化闭环**：`gap add` 记录缺失能力 → `gap scaffold` 生成候选 `SKILL.md` → 审计 → 发布 → 重建索引 → 下次即可被检索命中。

## 快速开始

```sh
cargo build --release
skilld --help
```

### 审计与安装

```sh
skilld audit path/to/skill                 # verdict + 行级证据
skilld audit path/to/skill --permissions    # 额外检查权限声明越权
skilld audit path/to/skill --llm            # 可选 LLM 辅助审计（需设置 SKILLD_LLM_AUDIT_URL）

skilld policy allow docx                    # 加入 allowlist，自动放行
skilld install path/to/skill                # 拉取 -> 审计 -> 策略 -> 安装
skilld install owner/repo@main:skills/x     # GitHub 源
skilld install skills-sh:owner/repo#docx
skilld install private:docx                 # 私有源（最高信任等级）
skilld approve docx sha256:<hash>           # 人工批准 community 技能
skilld list
skilld uninstall docx
skilld rollback docx                        # 回滚到最近一次备份
```

安装是原子的，默认写入 `.claude/skills/` 与 `.agents/skills/`（`--scope global` 写 `~/.claude/skills`、`~/.agents/skills`），并记录在 `skills-lock.json`。

### 检索

```sh
skilld index build --root ~/.skilld/library --index-dir ~/.skilld/index
skilld index build --vectors      # 同时生成稠密向量（SKILLD_EMBED_API_URL，带缓存）
skilld search "release notes from git history" -k 5
skilld route "create a word report" --k 3 --budget 300
```

### MCP（给 agent 用）

```sh
skilld serve --root . --index-dir ~/.skilld/index
```

工具：`skill_search`（仅元数据，≤300 tokens）→ `skill_audit` → `skill_install`（过策略闸门，deny / require_approval 会作为工具错误返回）→ `skill_load` → `skill_list`。

### 来源、发布、签名

```sh
skilld source add mycorp local /path/to/skills-root
skilld install src:mycorp/docx

skilld publish ./my-skill                   # 审计必须为 allow；写入 ~/.skilld/registry
skilld registry list

skilld keygen
skilld sign ./my-skill --key-file <key>     # 生成 ./my-skill.sig
skilld trust add alice <public_key>
skilld verify ./my-skill
```

### 账本（上帝视角）

```sh
skilld timeline --limit 20
skilld why docx
skilld trace <event-id>
skilld replay --json
```

### 评测

```sh
skilld bench --tasks evals/tasks.jsonl --root evals/library --index-dir /tmp/skilld-idx --build
skilld bench --synthetic 300
```

### 自演化

```sh
skilld gap add "convert markdown to slides" --reason "no skill matched"
skilld gap list --open
skilld gap scaffold <gap-id> --out ./candidates
skilld gap resolve <gap-id> convert-markdown-to-slides
```

## 实测结果（debug 构建，2026-12-20）

| 指标 | 结果 |
|---|---|
| 评测集（12 任务 / 4 技能）Hit@1 / Hit@k / recall | **0.917 / 1.000 / 1.000** |
| 评测延迟 p50 / p95 | **6.5 ms / 10.7 ms** |
| 平均上下文 tokens（预算 300） | **126.7** |
| 合成 300 技能：Hit@1 / Hit@k / recall | 1.000 / 1.000 / 1.000 |
| 合成 300 技能：路由 p50 | 13.4 ms |
| 恶意 fixture 召回 | **12 / 12** |
| 精选良性误报 | **0 / 3** |
| 单元 + 集成测试 | **132** 个（8 个 crate） |

## 信任模型

- 信任等级：`private`（私有源）> `verified`（受信发布者）> `community`。
- 默认策略：`verified` + `private` 自动安装；allowlist 内自动放行；其余需 `skilld approve`。
- 审计 `deny` 绝对拦截；`warn` 需审批；未声明的网络/执行/文件访问由 `--permissions` 标出。
- 签名绑定 `name` + 内容哈希 + 来源，篡改后 `verify` 必然失败。

## 许可证

MIT
