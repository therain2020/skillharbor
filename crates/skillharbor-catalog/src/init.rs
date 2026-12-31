use std::path::Path;

use crate::CatalogError;

const SYNC_WORKFLOW: &str = include_str!("../templates/sync.yml");
const PAGES_WORKFLOW: &str = include_str!("../templates/pages.yml");
const ISSUE_TEMPLATE: &str = include_str!("../templates/skill-gap.yml");
const BOOTSTRAP_SH: &str = include_str!("../../../scripts/bootstrap.sh");
const BOOTSTRAP_PS1: &str = include_str!("../../../scripts/bootstrap.ps1");
const SKILL_OPS_MD: &str = include_str!("../../../skills/skill-ops/SKILL.md");
const PULL_COMPLIANCE_EXAMPLE: &str =
    include_str!("../templates/pull-compliance-sources.example.sh");

const SOURCES_TEMPLATE: &str = "\
# skillharbor central catalog sources.
# Add vetted internal compliance sources with `harbor source add ...` or edit this file directly.
# Tiers:
#   - corp: company-wide compliance platform ([Corp-Audited], universal & strictly vetted)
#   - dept: department / BU compliance platform ([Dept-Audited], domain-specific)
#   - team: team repository ([Team-Local], closest to day-to-day workflows)
sources: []
# Example company-wide compliance platform source:
#   - name: corp-compliance
#     kind: github
#     location: org/corp-audited-skills
#     branch: main
#     subpath: skills
#     tier: corp
#     visibility: org
#     on_change: pr
# Example department compliance source:
#   - name: dept-platform
#     kind: github
#     location: org/dept-audited-skills
#     branch: main
#     subpath: skills
#     tier: dept
#     visibility: org
#     team: dept-platform
#     on_change: pr
# Example team practical source (or dir exported by scripts/pull-compliance-sources.sh):
#   - name: team-a
#     kind: dir
#     location: /repos/team-a-skills
#     tier: team
#     visibility: org
#     team: team-a
#     on_change: commit
";

const OVERRIDES_TEMPLATE: &str = "\
# Conflict recommendations: skill name -> preferred source name.
# The first source in sources.yaml wins when no recommendation is set.
recommend: {}
# Example:
# recommend:
#   shared-skill: team-a
";

const SCENARIOS_TEMPLATE: &str = "\
scenarios:
  - id: weekly-report
    name: Docs & Reports
    name_zh: 写周报与文档
    description: Draft status reports, technical specs, and Word/PDF documents
    description_zh: 撰写周报、技术方案与 Word/PDF 文档
    keywords: [weekly, report, doc, docx, pdf, summary, 周报, 文档, 报告, 总结]
  - id: slides
    name: Slides & Design
    name_zh: 做 PPT 与设计
    description: Build slide decks, UI layouts, and frontend interfaces
    description_zh: 制作演示文稿、UI 布局与前端界面设计
    keywords: [ppt, pptx, slides, presentation, design, frontend, 演示文稿, 幻灯片, 设计, 前端]
  - id: data
    name: Data & Spreadsheets
    name_zh: 查数据与表格
    description: Analyze metrics, audit SQL queries, and process spreadsheets
    description_zh: 分析业务指标、审查 SQL 查询并处理电子表格
    keywords: [data, sql, xlsx, spreadsheet, analytics, metrics, 数据, 表格, 分析, 指标]
  - id: code-review
    name: Code Review & Debug
    name_zh: 代码评审与排障
    description: Audit security baselines, systematically debug, and enforce TDD
    description_zh: 审计安全基线、系统化排查故障并落实测试驱动开发
    keywords: [review, debug, debugging, test, tdd, security, react, 代码评审, 调试, 排障, 安全, 测试]
  - id: meeting-notes
    name: Planning & MCP
    name_zh: 会议纪要与规划
    description: Structure engineering plans, meeting notes, and MCP servers
    description_zh: 梳理工程规划、整理会议纪要并搭建 MCP 服务
    keywords: [plan, notes, minutes, mcp, brainstorming, workflow, 会议纪要, 规划, 纪要, 工作流]
";

const README_TEMPLATE: &str = "\
# skillharbor central catalog

This is a skillharbor central catalog — do not edit catalog/ by hand.

- Add vetted compliance skill sources in `sources.yaml` (`harbor source add --tier corp|dept|team`).
- Run `harbor sync` to plan, `harbor sync --apply` to update `catalog/`.
- Run `harbor static-index` and `harbor build-site --out site` to refresh search & Pages portal.
- Client bootstrap scripts live in `scripts/bootstrap.sh` and `scripts/bootstrap.ps1`.
- The bundled meta-skill lives in `skills/skill-ops/SKILL.md`.
- Copy `scripts/pull-compliance-sources.example.sh` to `scripts/pull-compliance-sources.sh` to integrate non-GitHub compliance platforms.
- Conflict recommendations live in `overrides.yaml`.
- Scenario cards for newcomers live in `scenarios.yaml`.
";

const GITIGNORE_TEMPLATE: &str = "/.tmp/\n/.staging/\n";

pub fn init_central_repo(target_dir: &Path, force: bool) -> Result<Vec<String>, CatalogError> {
    if target_dir.exists() {
        if !target_dir.is_dir() {
            return Err(CatalogError::Invalid(format!(
                "target is not a directory: {}",
                target_dir.display()
            )));
        }
        let non_empty = std::fs::read_dir(target_dir)?.next().is_some();
        if non_empty && !force {
            return Err(CatalogError::Invalid(format!(
                "target directory is not empty (use --force to overwrite): {}",
                target_dir.display()
            )));
        }
    }
    std::fs::create_dir_all(target_dir)?;

    let files: [(&str, &str); 13] = [
        ("sources.yaml", SOURCES_TEMPLATE),
        ("catalog/_index/.gitkeep", ""),
        ("overrides.yaml", OVERRIDES_TEMPLATE),
        ("scenarios.yaml", SCENARIOS_TEMPLATE),
        (".github/workflows/sync.yml", SYNC_WORKFLOW),
        (".github/workflows/pages.yml", PAGES_WORKFLOW),
        (".github/ISSUE_TEMPLATE/skill-gap.yml", ISSUE_TEMPLATE),
        ("README.md", README_TEMPLATE),
        (".gitignore", GITIGNORE_TEMPLATE),
        ("scripts/bootstrap.sh", BOOTSTRAP_SH),
        ("scripts/bootstrap.ps1", BOOTSTRAP_PS1),
        ("skills/skill-ops/SKILL.md", SKILL_OPS_MD),
        (
            "scripts/pull-compliance-sources.example.sh",
            PULL_COMPLIANCE_EXAMPLE,
        ),
    ];

    let mut created = Vec::with_capacity(files.len());
    for (rel, content) in files {
        let path = target_dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if rel.ends_with(".sh") {
            let lf = content.replace("\r\n", "\n");
            std::fs::write(&path, lf)?;
        } else {
            std::fs::write(&path, content)?;
        }
        #[cfg(unix)]
        if rel.ends_with(".sh") {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&path)?.permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&path, perms)?;
        }
        created.push(rel.to_string());
    }
    Ok(created)
}
