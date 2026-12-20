mod common;

use common::write_skill;
use skillharbor_index::route::estimate_tokens;
use skillharbor_index::{build_index, route, IndexError, RouteOptions, RoutedSkill};
use tempfile::tempdir;

#[test]
fn default_options_match_spec() {
    let opts = RouteOptions::default();
    assert_eq!(opts.k, 3);
    assert_eq!(opts.token_budget, 300);
    assert!(opts.use_dense);
    assert!(opts.use_rerank);
}

#[test]
fn route_respects_k() {
    let tmp = tempdir().unwrap();
    let skills = tmp.path().join("skills");
    write_skill(
        &skills,
        "invoice-tool",
        "invoice-tool",
        "Process data for invoices and billing records.",
        &["invoice"],
        "Billing workflow guidance.",
    );
    write_skill(
        &skills,
        "chart-tool",
        "chart-tool",
        "Process data for charts and dashboards visualization.",
        &["chart"],
        "Visualization workflow guidance.",
    );
    write_skill(
        &skills,
        "notes-tool",
        "notes-tool",
        "Process data for meeting notes and summaries.",
        &["notes"],
        "Note taking workflow guidance.",
    );
    write_skill(
        &skills,
        "email-tool",
        "email-tool",
        "Process data for outgoing email messages.",
        &["email"],
        "Email workflow guidance.",
    );
    write_skill(
        &skills,
        "calendar-tool",
        "calendar-tool",
        "Process data for scheduling calendar events.",
        &["calendar"],
        "Scheduling workflow guidance.",
    );
    let index_dir = tmp.path().join("index");
    build_index(&skills, &index_dir).unwrap();

    let opts = RouteOptions {
        k: 2,
        token_budget: 300,
        use_dense: false,
        use_rerank: true,
    };
    let result = route(&index_dir, "data", &opts).unwrap();
    assert_eq!(result.query, "data");
    assert_eq!(result.skills.len(), 2);
    assert!(result.strategy.contains("diversity"));
    assert!(result.strategy.contains("budget"));
    assert!(result.estimated_tokens <= 300);
    assert!(result.skills.iter().all(|skill| skill.reason == "direct"));
}

#[test]
fn route_hard_token_budget_with_long_descriptions() {
    let tmp = tempdir().unwrap();
    let skills = tmp.path().join("skills");
    write_skill(
        &skills,
        "writer-one",
        "writer-one",
        "Create comprehensive office documents with detailed formatting, headings, tables, and review comments for enterprise teams.",
        &["documents"],
        "Body one.",
    );
    write_skill(
        &skills,
        "writer-two",
        "writer-two",
        "Generate technical manuals and long-form documentation with diagrams, cross references, and version history notes.",
        &["manuals"],
        "Body two.",
    );
    write_skill(
        &skills,
        "writer-three",
        "writer-three",
        "Draft project proposals and executive briefs that include budgets, timelines, risks, and approval sign-off sections.",
        &["proposals"],
        "Body three.",
    );
    let index_dir = tmp.path().join("index");
    build_index(&skills, &index_dir).unwrap();

    let opts = RouteOptions {
        k: 3,
        token_budget: 40,
        use_dense: false,
        use_rerank: true,
    };
    let result = route(&index_dir, "documents manuals proposals", &opts).unwrap();
    assert!(!result.skills.is_empty());
    assert!(result.estimated_tokens <= 40);
    let sum: usize = result
        .skills
        .iter()
        .map(|skill| skill.estimated_tokens)
        .sum();
    assert_eq!(sum, result.estimated_tokens);
    for skill in &result.skills {
        assert_eq!(
            skill.estimated_tokens,
            estimate_tokens(&format!(
                "{} {} {}",
                skill.name, skill.description, skill.path
            ))
        );
        assert!(skill.estimated_tokens >= 1);
    }
}

#[test]
fn route_drops_near_duplicates() {
    let tmp = tempdir().unwrap();
    let skills = tmp.path().join("skills");
    let dup_description = "Summarize quarterly financial reports into concise executive briefings.";
    write_skill(
        &skills,
        "dup-one",
        "dup-one",
        dup_description,
        &["summary"],
        "First duplicate body.",
    );
    write_skill(
        &skills,
        "dup-two",
        "dup-two",
        dup_description,
        &["summary"],
        "Second duplicate body.",
    );
    write_skill(
        &skills,
        "unique-skill",
        "unique-skill",
        "Render animated charts for marketing presentations.",
        &["charts"],
        "Charts body.",
    );
    let index_dir = tmp.path().join("index");
    build_index(&skills, &index_dir).unwrap();

    let opts = RouteOptions {
        k: 3,
        token_budget: 300,
        use_dense: false,
        use_rerank: true,
    };
    let result = route(&index_dir, "summarize quarterly financial reports", &opts).unwrap();
    let dups: Vec<&RoutedSkill> = result
        .skills
        .iter()
        .filter(|skill| skill.name.starts_with("dup-"))
        .collect();
    assert_eq!(dups.len(), 1);
}

#[test]
fn route_expands_related_skills() {
    let tmp = tempdir().unwrap();
    let skills = tmp.path().join("skills");
    write_skill(
        &skills,
        "alpha",
        "alpha",
        "Handles alpha task orchestration.",
        &["alpha", "orchestrate"],
        "Coordinates multi-step work. When a Word file is needed, use docx to produce it.",
    );
    write_skill(
        &skills,
        "docx",
        "docx",
        "Create and edit Microsoft Word documents with styles and headers.",
        &["word", "docx"],
        "Write structured outlines and apply heading styles.",
    );
    let index_dir = tmp.path().join("index");
    build_index(&skills, &index_dir).unwrap();

    let result = route(&index_dir, "alpha task", &RouteOptions::default()).unwrap();
    assert!(result.strategy.contains("budget"));
    assert!(result.strategy.contains("diversity"));
    let alpha = result
        .skills
        .iter()
        .find(|skill| skill.name == "alpha")
        .expect("alpha should be selected");
    assert_eq!(alpha.reason, "direct");
    let docx = result
        .skills
        .iter()
        .find(|skill| skill.name == "docx")
        .expect("docx should be expanded from alpha");
    assert_eq!(docx.reason, "related:alpha");
    assert!(result.estimated_tokens <= 300);
}

#[test]
fn route_empty_query_and_missing_index() {
    let tmp = tempdir().unwrap();
    let err = route(
        &tmp.path().join("missing"),
        "alpha",
        &RouteOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(err, IndexError::NotIndexed(_)));

    let skills = tmp.path().join("skills");
    write_skill(
        &skills,
        "alpha",
        "alpha",
        "Handles alpha task orchestration.",
        &["alpha"],
        "Body.",
    );
    let index_dir = tmp.path().join("index");
    build_index(&skills, &index_dir).unwrap();
    let result = route(&index_dir, "", &RouteOptions::default()).unwrap();
    assert!(result.skills.is_empty());
    assert_eq!(result.estimated_tokens, 0);
}

#[test]
fn estimate_tokens_rounds_up_four_chars() {
    assert_eq!(estimate_tokens(""), 1);
    assert_eq!(estimate_tokens("abcd"), 1);
    assert_eq!(estimate_tokens("abcde"), 2);
    assert_eq!(estimate_tokens("éééé"), 1);
    assert_eq!(estimate_tokens(&"x".repeat(9)), 3);
}
