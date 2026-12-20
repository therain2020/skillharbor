mod common;

use std::fs;
use std::path::Path;

use common::write_skill;
use skillharbor_index::{build_index, index_status, IndexStats, IndexStatus};
use tempfile::tempdir;

fn make_skills(root: &Path, count: usize) {
    for i in 0..count {
        let name = format!("skill-{i:02}");
        write_skill(
            root,
            &name,
            &name,
            &format!("Synthetic skill number {i} for workflow tooling."),
            &["workflow"],
            &format!("Body for skill {i}."),
        );
    }
}

#[test]
fn build_and_incremental() {
    let tmp = tempdir().unwrap();
    let skills = tmp.path().join("skills");
    let index_dir = tmp.path().join("index");
    make_skills(&skills, 25);

    let stats = build_index(&skills, &index_dir).unwrap();
    assert_eq!(
        stats,
        IndexStats {
            total: 25,
            indexed: 25,
            skipped: 0,
            removed: 0,
            duration_ms: stats.duration_ms,
        }
    );

    let status = index_status(&index_dir).unwrap();
    assert!(status.exists);
    assert_eq!(status.docs, 25);
    assert!(status.skills_root.as_deref().unwrap().ends_with("skills"));
    assert!(status.last_built_unix.unwrap() > 0);

    let stats = build_index(&skills, &index_dir).unwrap();
    assert_eq!(stats.total, 25);
    assert_eq!(stats.indexed, 0);
    assert_eq!(stats.skipped, 25);
    assert_eq!(stats.removed, 0);

    write_skill(
        &skills,
        "skill-00",
        "skill-00",
        "Updated synthetic skill zero description.",
        &["workflow"],
        "Changed body.",
    );
    let stats = build_index(&skills, &index_dir).unwrap();
    assert_eq!(stats.total, 25);
    assert_eq!(stats.indexed, 1);
    assert_eq!(stats.skipped, 24);
    assert_eq!(stats.removed, 0);
    assert_eq!(index_status(&index_dir).unwrap().docs, 25);

    fs::remove_dir_all(skills.join("skill-01")).unwrap();
    let stats = build_index(&skills, &index_dir).unwrap();
    assert_eq!(stats.total, 24);
    assert_eq!(stats.indexed, 0);
    assert_eq!(stats.skipped, 24);
    assert_eq!(stats.removed, 1);
    assert_eq!(index_status(&index_dir).unwrap().docs, 24);
}

#[test]
fn invalid_skill_is_skipped_and_missing_root_errors() {
    let tmp = tempdir().unwrap();
    let skills = tmp.path().join("skills");
    write_skill(
        &skills,
        "good",
        "good-skill",
        "A valid skill description.",
        &[],
        "Body.",
    );
    let broken = skills.join("broken");
    fs::create_dir_all(&broken).unwrap();
    fs::write(broken.join("SKILL.md"), "no frontmatter here").unwrap();

    let index_dir = tmp.path().join("index");
    let stats = build_index(&skills, &index_dir).unwrap();
    assert_eq!(stats.total, 2);
    assert_eq!(stats.indexed, 1);
    assert_eq!(stats.skipped, 1);
    assert_eq!(stats.removed, 0);

    let missing = skills.join("does-not-exist");
    assert!(build_index(&missing, &index_dir).is_err());
}

#[test]
fn status_on_missing_index() {
    let tmp = tempdir().unwrap();
    let status = index_status(&tmp.path().join("not-built")).unwrap();
    assert_eq!(
        status,
        IndexStatus {
            exists: false,
            docs: 0,
            skills_root: None,
            last_built_unix: None,
        }
    );
}

#[test]
fn status_and_stats_roundtrip_json() {
    let stats = IndexStats {
        total: 4,
        indexed: 3,
        skipped: 1,
        removed: 0,
        duration_ms: 12,
    };
    let json = serde_json::to_string(&stats).unwrap();
    let parsed: IndexStats = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, stats);

    let status = IndexStatus {
        exists: true,
        docs: 3,
        skills_root: Some("skills".into()),
        last_built_unix: Some(42),
    };
    let json = serde_json::to_string(&status).unwrap();
    let parsed: IndexStatus = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, status);
}
