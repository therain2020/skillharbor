use std::path::Path;

use crate::CatalogError;

const SYNC_WORKFLOW: &str = include_str!("../templates/sync.yml");
const PAGES_WORKFLOW: &str = include_str!("../templates/pages.yml");
const ISSUE_TEMPLATE: &str = include_str!("../templates/skill-gap.yml");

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
    description: Draft status reports, technical specs, and Word/PDF documents
    keywords: [weekly, report, doc, docx, pdf, summary]
  - id: slides
    name: Slides & Design
    description: Build slide decks, UI layouts, and frontend interfaces
    keywords: [ppt, pptx, slides, presentation, design, frontend]
  - id: data
    name: Data & Spreadsheets
    description: Analyze metrics, audit SQL queries, and process spreadsheets
    keywords: [data, sql, xlsx, spreadsheet, analytics, metrics]
  - id: code-review
    name: Code Review & Debug
    description: Audit security baselines, systematically debug, and enforce TDD
    keywords: [review, debug, debugging, test, tdd, security, react]
  - id: meeting-notes
    name: Planning & MCP
    description: Structure engineering plans, meeting notes, and MCP servers
    keywords: [plan, notes, minutes, mcp, brainstorming, workflow]
";

const README_TEMPLATE: &str = "\
# skillharbor central catalog

This is a skillharbor central catalog — do not edit catalog/ by hand.

- Add vetted compliance skill sources in `sources.yaml` (`harbor source add --tier corp|dept|team`).
- Run `harbor sync` to plan, `harbor sync --apply` to update `catalog/`.
- Run `harbor static-index` and `harbor build-site --out site` to refresh search & Pages portal.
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
