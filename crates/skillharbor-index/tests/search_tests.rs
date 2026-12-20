mod common;

use std::path::PathBuf;

use common::write_skill;
use skillharbor_index::search::{full_search, SearchOptions};
use skillharbor_index::{build_index, search, IndexError};
use tempfile::{tempdir, TempDir};

fn build_library() -> (TempDir, PathBuf) {
    let tmp = tempdir().unwrap();
    let skills = tmp.path().join("skills");
    write_skill(
        &skills,
        "docx",
        "docx",
        "Create and edit Microsoft Word documents with styles and tracked changes.",
        &["word", "docx", "report"],
        "Use when the user asks for a Word document. Write a structured outline first.",
    );
    write_skill(
        &skills,
        "changelog-writer",
        "changelog-writer",
        "Generate changelog entries from git history and release notes.",
        &["changelog", "release notes"],
        "Run git log to inspect commits and summarize the changes.",
    );
    write_skill(
        &skills,
        "frontend-design",
        "frontend-design",
        "Design polished frontend interfaces with typography and color.",
        &["frontend", "design", "ui"],
        "Focus on hierarchy, spacing and readable type scales.",
    );
    let index_dir = tmp.path().join("index");
    build_index(&skills, &index_dir).unwrap();
    (tmp, index_dir)
}

#[test]
fn search_matches_expected_skill() {
    let (_tmp, index_dir) = build_library();

    let hits = search(&index_dir, "changelog", 10).unwrap();
    assert!(!hits.is_empty());
    assert_eq!(hits[0].name, "changelog-writer");
    assert!(!hits[0].strategy.is_empty());
    assert!(!hits[0].path.is_empty());
    assert!(hits[0].score > 0.0);
    assert!(!hits[0].description.is_empty());
    assert!(hits[0].description.chars().count() <= 240);

    let hits = search(&index_dir, "word document", 10).unwrap();
    assert!(hits.iter().any(|h| h.name == "docx"));
    assert!(hits.iter().all(|h| h.description.chars().count() <= 240));
    assert!(hits.iter().all(|h| !h.description.contains('\n')));

    let hits = search(&index_dir, "typography spacing", 10).unwrap();
    assert!(hits.iter().any(|h| h.name == "frontend-design"));
}

#[test]
fn search_respects_k() {
    let (_tmp, index_dir) = build_library();
    let query = "word changelog design document report";
    let hits = search(&index_dir, query, 1).unwrap();
    assert_eq!(hits.len(), 1);
    let hits = search(&index_dir, query, 2).unwrap();
    assert!(hits.len() <= 2);
    let hits = search(&index_dir, query, 0).unwrap();
    assert!(hits.is_empty());
}

#[test]
fn long_description_is_truncated_in_hit() {
    let tmp = tempdir().unwrap();
    let skills = tmp.path().join("skills");
    let long_desc = format!(
        "Specialized zebra skill. {}",
        "Detailed guidance about zebra workflows and validation. ".repeat(8)
    );
    assert!(long_desc.chars().count() > 240);
    assert!(long_desc.chars().count() <= 1024);
    write_skill(&skills, "zebra", "zebra", &long_desc, &["zebra"], "Body.");
    let index_dir = tmp.path().join("index");
    build_index(&skills, &index_dir).unwrap();

    let hits = search(&index_dir, "zebra", 5).unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].description.ends_with("..."));
    assert!(hits[0].description.chars().count() <= 240);
}

#[test]
fn special_char_and_empty_queries_are_safe() {
    let (_tmp, index_dir) = build_library();

    let hits = search(&index_dir, "c++ / (weird", 5).unwrap();
    assert!(hits.len() <= 5);
    let hits = search(&index_dir, "docx AND (word OR [report", 5).unwrap();
    assert!(hits.len() <= 5);
    let hits = search(&index_dir, "\"unbalanced quote + !^~", 5).unwrap();
    assert!(hits.len() <= 5);

    assert!(search(&index_dir, "", 5).unwrap().is_empty());
    assert!(search(&index_dir, "   \t ", 5).unwrap().is_empty());
    assert!(search(&index_dir, "!!!", 5).unwrap().is_empty());
}

#[test]
fn full_search_options_control_strategy() {
    let (_tmp, index_dir) = build_library();

    let opts = SearchOptions {
        k: 3,
        use_dense: false,
        use_rerank: false,
    };
    let hits = full_search(&index_dir, "changelog", &opts).unwrap();
    assert!(!hits.is_empty());
    assert_eq!(hits[0].strategy, "bm25");

    let opts = SearchOptions {
        k: 3,
        use_dense: false,
        use_rerank: true,
    };
    let hits = full_search(&index_dir, "changelog", &opts).unwrap();
    assert!(!hits.is_empty());
    assert_eq!(hits[0].strategy, "bm25+rerank");

    let hits = full_search(&index_dir, "  ", &opts).unwrap();
    assert!(hits.is_empty());
}

#[test]
fn missing_index_returns_not_indexed() {
    let tmp = tempdir().unwrap();
    let err = search(&tmp.path().join("missing"), "word", 5).unwrap_err();
    assert!(matches!(err, IndexError::NotIndexed(_)));
}
