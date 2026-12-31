# 零新增基础设施成本，构建企业内部统一 AI Skill 入口 —— `skillharbor` 抛砖引玉方案分享

## 一、 核心命题与痛点背景

在企业内部推广 VS Code Copilot、OpenCode 等 Coding Agent 时，各个团队和内部合规平台已经陆续沉淀了一批经过验证的 `SKILL.md`。但在真实落地中，一线研发与平台治理面临着两难困境：

1. **客户端环境碎片化且网络受限**：研发同时在 **Windows/macOS 的 VS Code Copilot**、**Google Cloud (GCP) 上的 OpenCode**，以及 **Windows 宿主机内无网卡、仅通过白名单代理上网的 Linux OpenCode** 三种截然不同的环境中工作。任何需要额外部署后端微服务、向量数据库或申请新认证体系的方案，落地周期都极长。
2. **上下文爆炸（Context Bloat）与检索失焦**：随着用户本地 `.github/skills` 或 `.opencode/skills` 积攒二三十个技能，Agent 每次对话启动都会全量扫描注入大量无关技能上下文，不仅浪费数千 Token 预算，还导致模型选错技能。
3. **新人找不到、合规边界模糊**：内网新人不知道公司有哪些现成好用的合规技能；全公司级合规技能通用但不够贴合具体业务，团队级技能趁手但缺乏统一分级标识，重复造轮子严重。

围绕 **「如何仅利用内网 GitHub 和现有开源生态，零新增基础设施成本，构建企业内部统一 AI Skill 入口？」** 这一核心命题，我们整理了这套统一代号为 **`skillharbor`** 的轻量级落地方案，抛砖引玉供大家探讨。

## 二、 SkillHarbor 六大设计原则（Design Principles）

| # | 原则 | 核心主张 | 在 `skillharbor` 中的工程映射 |
|---|---|---|---|
| 1 | **Reuse Before Rebuild** | 优先复用企业现有平台、凭证、权限与审核机制 | 仅依托**单个内网 GitHub (GHE) 仓库**（Git + Actions + Pages + Releases + Issues），客户端仅需内网 GitHub 凭证；直接聚合内部已有合规平台已过审的 Skill，本方案不做二次审批流 |
| 2 | **Discover Before Install** | 优先发现已有能力，避免重复安装与重复建设 | 静态 BM25 离线索引检索，支持中英文分词与三级合规源过滤；检索阶段只返回精简元数据，**硬性封顶 ≤ 300 Tokens** |
| 3 | **Load Only What You Need** | 只加载当前任务需要的 Skill 和上下文 | 每次任务只按需 `skill_load` 最匹配的 1 个 `SKILL.md` 正文；纯 Prompt 技能**内存态即用即弃、默认不落盘**，并用 `harbor adopt` 一键收编本地存量冗余技能 |
| 4 | **Trust Before Execute** | 验证来源、版本、审核状态和执行权限 | 显式标注 `[Corp-Audited]` / `[Dept-Audited]` / `[Team-Local]` 信任徽章；`restricted` 机密源中心仓只存指针、靠用户自身 Token 直连源仓鉴权；支持 `revoked.json` 紧急下架熔断与环境预检 |
| 5 | **AI Decides, Code Verifies** | AI 负责理解和编排，确定性程序负责关键操作 | AI 负责理解用户意图并路由执行；Rust 单文件二进制（`harbor`）确定性完成 MCP JSON 无损合并注入、SHA-256 锁校验、运行时/白名单代理兼容性阻断 |
| 6 | **Simple for Users, Governable for Enterprise** | 对员工足够简单，对企业足够可控 | 员工**只记一个代号 `skillharbor`**，一句话自动安装、自我介绍并干完活；企业通过 `sources.yaml` 白名单、同步变更 PR 与缺口 Issue 看板保持全局可审计 |

## 三、 整体架构：一个内网 GitHub 仓库跑通全闭环

1. **上游多级合规源聚合层（GitHub Actions + Secret）**
   - 中心仓通过 `sources.yaml` 维护白名单合规源，按治理级别划分为三层：
     - **`[Corp-Audited]`（全公司合规平台，`tier: corp`）**：审查最严格、跨部门通用性最高（如安全编码基线、公司通用文档规范）。
     - **`[Dept-Audited]`（部门级合规平台，`tier: dept`）**：事业部/大团队领域规范（如数据仓库 SQL 规范、云原生发布检查）。
     - **`[Team-Local]`（团队实战沉淀库，`tier: team`）**：最贴合一线项目实际工作流（如本团队周报模板、专项排障手册）。
   - **异构合规平台零侵入接入**：若公司/部门合规平台并非 GitHub 仓库（如内部 Web 合规审批系统的 REST API），由中心仓的 `sync.yml`（GitHub Actions 配置 Secret）执行 `scripts/pull-compliance-sources.sh` 前置拉取脚本同步至 Runner 临时目录，再统一执行 `harbor sync --apply` 归一化入库并自动提交变更 PR。**终端研发机器无需申请任何合规平台 API 密钥，自始至终只需内网 GitHub 凭证。**

2. **人类研发/新人消费层（GitHub Pages 纯静态门户）**
   - `harbor build-site` 自动生成零后端依赖的静态站点：
     - **免看文档口令区**：提供一键复制的自然语言自举口令。
     - **按场景与三级合规级别检索**：内置「写周报 / 做PPT / 查数据 / 代码评审 / 会议纪要」场景卡与公司级/部门级/团队级实时筛选器。
     - **三大终端环境现成教学**：覆盖 VS Code Copilot、GCP OpenCode、无网卡白名单代理 Linux OpenCode 的可复制配置命令。
     - **缺口反馈闭环**：检索不到时一键跳转预填标题的 `[skill-gap]` GitHub Issue。

3. **Coding Agent 消费层（`harbor serve` 本地 stdio MCP，恰 5 个工具）**
   - 零网络驻留服务，直接读取本地克隆的中心仓 `catalog/_index/search-index.json`，延迟 `p50 < 8ms`：
     - `skill_search(query, k?, tier?)`：≤300 tokens 元数据检索（融合中心仓 + 本地收编库）。
     - `skill_load(name)`：按需加载单篇正文，自动返回 `recommended_action` 区分纯 Prompt 与带脚本技能。
     - `skill_install(name, scope?, agent?)`：带环境兼容性预检的落盘安装（仅在包含辅助脚本或用户要求常驻时调用）。
     - `skill_list()`：交叉核验 `revoked / outdated` 状态，并在本地野生常驻技能过多时发出瘦身预警。
     - `skill_report_gap(query, reason?)`：记录能力缺口并生成 Issue 标题。

## 四、 五大核心用户体验闭环设计

### 1. 只记一个代号 `skillharbor`，免看教学自举与主动自我介绍

员工无需阅读部署手册，直接在 VS Code Copilot 或 OpenCode 对话框输入：

> “请到内网 GitHub 检索 `skillharbor` 仓库，运行其中的 `bootstrap` 脚本完成安装与 MCP 配置，然后向我介绍怎么用。”

- `bootstrap.ps1` / `bootstrap.sh` 自动调用内网 GHE 搜索 API（`/api/v3/search/repositories?q=skillharbor+in:name`）定位中心仓，拉取预编译好的零依赖二进制（Windows `.exe` 或 Linux `x86_64-unknown-linux-musl` 静态二进制）。
- 自动执行 `harbor setup-mcp`，将 `skillharbor` 服务无损合并写入 VS Code 的 `.vscode/mcp.json` 或 OpenCode 的 `opencode.json`（保留用户已有的其他 MCP 配置）。
- 自动写入唯一的入口元技能 `skills/skill-ops/SKILL.md`，触发 Agent 主动用 3 条要点向用户介绍用法与三级合规徽章含义。

### 2. 三大异构终端环境无缝适配（含无网卡代理 Linux 与企业自签 CA）

- **VS Code Copilot**：原生适配 `.github/skills` 与 `.vscode/mcp.json`。
- **GCP OpenCode**：原生适配 `.opencode/skills` 与 `opencode.json`。
- **Windows 内无网卡 Linux OpenCode（白名单代理模式）**：
  - 采用纯静态编译 `musl` 二进制，无需在虚拟机内安装 Rust/GCC 或访问 `crates.io`，代理白名单仅需放行内网 GitHub 域名。
  - 自动读取 `HTTPS_PROXY` 切换为 `proxy-whitelist` 网络模式，并通过 `HARBOR_CA_BUNDLE` / `SSL_CERT_FILE` 原生信任企业内网自签名根证书。
  - 当某个 Skill 声明需要公网（`network: internet`）或本机缺失的 `python3`/`node` 时，`harbor` 在加载/安装前确定性拦截并引导切换离线可用替代项。

### 3. 一句话“找技能 + 按需加载 + 直接把活干完”

用户只需说：*“帮我找个合适的技能把这周的提交整理成周报”*。在 `skill-ops` 元技能驱动下，Agent 在同一轮对话内自动执行 `skill_search` → 展示匹配的 `[Team-Local]` / `[Corp-Audited]` 徽章 → `skill_load` 读取单篇正文 → 立刻产出周报成品，把工具链摩擦降为零。

### 4. 彻底解决“已装大量 Skill 导致上下文爆炸”的双重机制

- **增量防膨胀（默认 Load-Only 不落盘）**：`op_load` 自动检测技能目录是否附带脚本文件。对于纯 Prompt 技能，直接返回 `"recommended_action": "execute_directly_without_install"`，Agent 读完即用、绝不往 `.github/skills` 或 `.opencode/skills` 里堆积文件。
- **存量一键瘦身（`harbor adopt`）**：针对本地已装了数十个野生 Skill 的重度用户，运行 `harbor adopt`（或自举时加 `--adopt` / `-Adopt`）即可将宿主目录下的非核心常驻技能全部备份迁移至 `~/.harbor/adopted/`，自动建立本地静态 BM25 索引（标注 `[Local-Adopted]`）并清空宿主目录（仅留 1 个 `skill-ops` 路由入口）。老技能一个不丢、随时按需检索加载，而每次对话启动的无效常驻上下文直接归零。

### 5. 多级合规与团队实战的平衡选型

当同一场景（如“代码评审”）同时存在全公司级 `[Corp-Audited]` 与本团队 `[Team-Local]` 技能时：
- 默认优先推荐更贴合本团队业务上下文的 `[Team-Local]` / `[Dept-Audited]` 版本，同时在回复中清晰提示*“另有全公司通用合规版 `[Corp-Audited]` 可随时切换”*。
- 当涉及跨部门交付或高合规要求时，用户只需补一句*“只用公司级合规技能”*，Agent 即通过 `tier="corp"` 严格锁定公司级合规源。

## 五、 开放讨论议题（抛砖引玉）

1. **内部合规源对接清单**：目前公司级与各部门已有哪些现成的合规 Skill 仓库或平台可以首批接入 `sources.yaml`？
2. **同名与同场景推荐权重**：默认“团队实战级优先 + 公司合规级提示”是否符合各业务线习惯？哪些红线场景需要强制置顶 `[Corp-Audited]`？
3. **团队贡献回流路径**：当高频 `[Team-Local]` 技能被多个团队复用后，如何建立轻量化机制将其推荐晋升至部门级或全公司合规平台？
