# skillharbor

**给企业研发与 Coding Agent 用的内网统一「技能港」。** 仅凭一个内网 GitHub (GHE) 仓库（零新增服务器、数据库或审批系统，客户端仅需内网 GitHub 凭证），把公司级合规平台、部门级规范库与团队实战仓库里已过审的 `SKILL.md` 统一聚合、分级标注；新人在静态门户按场景和合规级别检索，Agent 通过本地 MCP 在 **300 Tokens 硬预算**内按需加载最匹配的 1 个技能并直接干完活。

```
[公司合规平台 / 部门规范库 / 团队实战仓] --harbor sync--> catalog/ + _index/ + site/
  ([Corp-Audited] / [Dept-Audited] / [Team-Local])         |-> GitHub Pages 静态门户（三端教学 + 免文档口令 + 级别筛选）
                                                           |-> harbor serve（本地 stdio MCP，恰 5 工具，≤300 tokens）
```

## SkillHarbor 六大设计原则

1. **Reuse Before Rebuild**：仅依托单个内网 GitHub 仓库（Git + Actions + Pages + Releases + Issues），复用企业既有内网 GitHub 凭证与内部合规平台已过审资产，不做二次安全审批流。
2. **Discover Before Install**：静态 BM25 离线检索（支持中英文分词与三级合规源过滤），检索阶段仅返回元数据并硬性封顶 **≤ 300 Tokens**。
3. **Load Only What You Need**：每次任务仅按需 `skill_load` 最匹配的 1 篇正文；纯 Prompt 技能默认内存态执行**不落盘**，配合 `harbor adopt` 一键收编本地存量冗余技能，彻底消除上下文爆炸。
4. **Trust Before Execute**：显式标注 `[Corp-Audited]` / `[Dept-Audited]` / `[Team-Local]` 信任徽章；`restricted` 机密源仅存指针并由用户自身 `GITHUB_TOKEN` 直连鉴权；支持 `revoked.json` 紧急熔断与环境预检。
5. **AI Decides, Code Verifies**：AI 负责理解意图并编排执行，Rust 单文件二进制 `harbor` 确定性完成 MCP JSON 无损合并注入（`harbor setup-mcp`）、SHA-256 锁校验、运行时/白名单代理与企业自签 CA 兼容性检查。
6. **Simple for Users, Governable for Enterprise**：员工只记一个代号 **`skillharbor`**，一句话免看文档自举并主动自我介绍；企业通过 `sources.yaml` 白名单、同步变更 PR 与 `[skill-gap]` Issue 看板全局可审计。

## 免看教学：一句话代号自举

研发无需翻阅部署文档，直接在 VS Code Copilot 或 OpenCode 中输入：

> **请到内网 GitHub 检索 `skillharbor` 仓库，运行其中的 `bootstrap` 脚本为当前环境完成安装与 MCP 配置（若有冗余本地技能请一并 `harbor adopt` 收编），完成后主动向我介绍使用方法。**

也可在三大终端环境直接执行一键自举命令：

- **1. VS Code Copilot（Windows / macOS）**：
  ```powershell
  powershell -ExecutionPolicy Bypass -File scripts\bootstrap.ps1 -HostName <内网GHE域名> -Agent copilot -Adopt
  ```
- **2. Google Cloud (GCP) OpenCode**：
  ```sh
  HARBOR_GITHUB_HOST=<内网GHE域名> bash scripts/bootstrap.sh --agent opencode --adopt
  ```
- **3. Windows 内无网卡 Linux OpenCode（白名单代理 + 企业自签根证书）**：
  ```sh
  export HTTPS_PROXY=http://<宿主机代理IP:端口>
  export HARBOR_NETWORK_MODE=proxy-whitelist
  export HARBOR_GITHUB_HOST=<内网GHE域名>
  export HARBOR_CA_BUNDLE=/etc/ssl/certs/corp-root-ca.pem   # 可选：企业自签名 CA
  bash scripts/bootstrap.sh --agent opencode --adopt
  ```

`bootstrap` 脚本在未显式传入 `--repo` 时，会自动调用内网 GHE Search API 定位 `skillharbor` 仓库、下载预编译零依赖二进制、安装唯一的入口元技能 `skill-ops`、调用 `harbor setup-mcp` 无损合并写入 `.vscode/mcp.json` 或 `opencode.json`，并触发 Agent 主动自我介绍。

## 中心仓落地：只依赖一个内网 GitHub 仓库

```sh
harbor init skillharbor              # 生成 sources.yaml、scenarios.yaml、overrides.yaml、
                                     # catalog/_index/、.github/workflows/{sync,pages}.yml、
                                     # ISSUE 模板 skill-gap.yml、README、.gitignore
cd skillharbor
harbor source add corp-baseline github corp-sec/audited-skills --subpath skills/ --tier corp
harbor source add data-dept     github data-platform/dept-skills --subpath skills/ --tier dept --team data
harbor source add team-alpha    dir    ../team-alpha/skills --tier team --team alpha
harbor sync --apply --pr-body sync-pr.md   # 聚合 → catalog/ + manifest + 冲突/废弃记录
harbor static-index                        # catalog/_index/search-index.json + stats.json
harbor build-site --out site               # 生成静态门户（含三端教学 + 免文档口令 + 三级合规筛选）
```

若公司或部门的内部合规平台不是 GitHub 仓库（例如内部 Web 合规审批系统的 REST API），可在中心仓放置 `scripts/pull-compliance-sources.sh` 并配置 GitHub Actions Secret（`COMPLIANCE_PLATFORM_TOKEN`）；`sync.yml` 会自动先拉取至 Runner 临时目录再由 `harbor sync --apply` 统一归并开 PR，**终端研发机器始终只需内网 GitHub 凭证**。详见 [`docs/DEPLOY-github-only.md`](docs/DEPLOY-github-only.md) 与方案分享稿 [`docs/SOLUTION-SHARE.zh-CN.md`](docs/SOLUTION-SHARE.zh-CN.md)。

## 给 Agent：本地 stdio MCP（恰 5 个工具）

```sh
harbor serve --repo <中心仓目录> --root <项目目录> --home <harbor-home>
```

| 工具 | 作用 |
|---|---|
| `skill_search(query, k?, tier?)` | 静态 BM25 联合检索中心仓与 `~/.harbor/adopted` 本地收编库；仅返回元数据（硬性封顶 300 tokens），带 `[Corp-Audited]` / `[Dept-Audited]` / `[Team-Local]` / `[Local-Adopted]` 徽章，支持按 `tier`（`corp` / `dept` / `team` / `local`）过滤 |
| `skill_load(name)` | 按需读取单篇 `SKILL.md` 正文（自动拦截 `revoked` 熔断与环境不兼容项；对纯 Prompt 技能返回 `"recommended_action": "execute_directly_without_install"`，引导内存态直接执行不落盘） |
| `skill_install(name, scope?, agent?)` | 带 `runtime / network / os` 兼容性预检的落盘安装（仅在包含辅助脚本或用户要求常驻时调用），支持 `copilot`（`.github/skills`）、`opencode`（`.opencode/skills`）、`claude`、`codex`、`every`（全四端，别名 `skillharbor`） |
| `skill_list()` | 列出已安装技能并交叉校验 `ok / revoked / deprecated / outdated` 状态；当宿主目录常驻野生技能超过阈值时自动发出 `harbor adopt` 瘦身预警 |
| `skill_report_gap(query, reason?)` | 记录能力缺口（`gaps.jsonl` + 审计账本），返回可直接提单的 `[skill-gap]` Issue 标题 |

## 常用 CLI 命令

```sh
harbor setup-mcp --repo <dir> [--agent copilot|opencode|claude|codex|every] [--scope project|global]
harbor adopt [--root .] [--agent every] [--keep <skill>] [--dry-run]   # 收编本地存量技能防上下文爆炸
harbor doctor                                 # 诊断本机 OS/python3/node/代理模式/GHE 地址与企业 CA 证书
harbor lint <path>                            # Canonical SKILL.md v1 规范检查（不阻断）
harbor convert <path> [--fix]                 # 归一化 frontmatter 与 meta.json
harbor source list|add|remove --repo .        # 管理 sources.yaml（支持 --tier corp|dept|team）
harbor sync --repo . [--apply] [--source X] [--offline] [--pr-body FILE]
harbor static-index --repo .
harbor build-site --repo . [--out site]
harbor install <spec> [--agent copilot|opencode|claude|codex|every] [--scan]
harbor verify-lock [--repo <dir>] [--root <dir>]   # 校验本地锁哈希与 revoked 安全熔断
harbor bench --tasks evals/tasks.jsonl --index-dir <repo>/catalog/_index/tantivy
harbor serve --repo <dir>                     # 启动 MCP stdio 服务
```

## 构建与测试

```sh
cargo build --release
cargo test --workspace
```

## 许可证

MIT
