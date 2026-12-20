use std::path::Path;

use crate::CatalogError;

const SYNC_WORKFLOW: &str = include_str!("../templates/sync.yml");
const PAGES_WORKFLOW: &str = include_str!("../templates/pages.yml");
const ISSUE_TEMPLATE: &str = include_str!("../templates/skill-gap.yml");

const SOURCES_TEMPLATE: &str = "\
# skillharbor central catalog sources.
# Add sources with `harbor source add ...` or edit this file directly.
sources: []
# Example dir source:
#   - name: team-a
#     kind: dir
#     location: /repos/team-a-skills
#     visibility: org
#     team: team-a
#     on_change: pr
# Example github source:
#   - name: team-b
#     kind: github
#     location: org/team-b-skills
#     branch: main
#     subpath: skills
#     visibility: org
#     team: team-b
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
  - name: 写周报
    description: 汇总本周工作进展并生成周报
    keywords: [周报, 周总结, weekly, 汇报]
  - name: 做PPT
    description: 根据要点快速生成演示文稿
    keywords: [ppt, 幻灯片, slides, 演示]
  - name: 查数据
    description: 查询数据指标、生成 SQL 并分析结果
    keywords: [数据, sql, 指标, 查询, 报表]
  - name: 代码评审
    description: 评审代码改动并给出风险与改进建议
    keywords: [评审, review, pr, 代码, code review]
  - name: 会议纪要
    description: 将会议记录整理为结构化纪要与待办
    keywords: [会议, 纪要, minutes, 待办]
";

const README_TEMPLATE: &str = "\
# skillharbor central catalog

This is a skillharbor central catalog — do not edit catalog/ by hand.

- Add skill sources in `sources.yaml` (`harbor source add`).
- Run `harbor sync` to plan, `harbor sync --apply` to update `catalog/`.
- Conflict recommendations live in `overrides.yaml`.
- Scenario cards for newcomers live in `scenarios.yaml`.
";

const GITIGNORE_TEMPLATE: &str = "/.tmp/\n";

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

    let files: [(&str, &str); 9] = [
        ("sources.yaml", SOURCES_TEMPLATE),
        ("catalog/_index/.gitkeep", ""),
        ("overrides.yaml", OVERRIDES_TEMPLATE),
        ("scenarios.yaml", SCENARIOS_TEMPLATE),
        (".github/workflows/sync.yml", SYNC_WORKFLOW),
        (".github/workflows/pages.yml", PAGES_WORKFLOW),
        (".github/ISSUE_TEMPLATE/skill-gap.yml", ISSUE_TEMPLATE),
        ("README.md", README_TEMPLATE),
        (".gitignore", GITIGNORE_TEMPLATE),
    ];

    let mut created = Vec::with_capacity(files.len());
    for (rel, content) in files {
        let path = target_dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, content)?;
        created.push(rel.to_string());
    }
    Ok(created)
}
