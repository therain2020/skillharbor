use skillharbor_core::manifest::{Permissions, SkillManifest};
use skillharbor_evolve::{
    gaps_path, list_gaps, open_gaps, record_gap, resolve_gap, scaffold_skill, slugify, EvolveError,
};
use skillharbor_store::ledger::Ledger;
use tempfile::tempdir;

fn assert_valid_slug(slug: &str) {
    assert!(!slug.is_empty(), "slug must not be empty");
    assert!(slug.len() <= 32, "slug too long ({}): {slug}", slug.len());
    assert!(
        slug.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
        "slug has invalid chars: {slug}"
    );
    assert!(!slug.starts_with('-'), "leading hyphen: {slug}");
    assert!(!slug.ends_with('-'), "trailing hyphen: {slug}");
    assert!(!slug.contains("--"), "double hyphen: {slug}");
}

#[test]
fn record_gap_persists_and_logs_ledger_event() {
    let tmp = tempdir().unwrap();
    let home = tmp.path();
    assert_eq!(gaps_path(home), home.join("gaps.jsonl"));

    let gap = record_gap(
        home,
        "Write release notes from git history",
        "no search results above threshold",
    )
    .unwrap();
    assert!(gap.id.starts_with("gap-"), "id = {}", gap.id);
    assert!(gap.created_at > 0);
    assert_eq!(gap.query, "Write release notes from git history");
    assert_eq!(gap.reason, "no search results above threshold");
    assert_eq!(gap.resolved_by, None);
    assert!(gaps_path(home).is_file());

    let listed = list_gaps(home).unwrap();
    assert_eq!(listed, vec![gap.clone()]);
    assert!(open_gaps(home).unwrap().contains(&gap));

    let ledger = Ledger::new(home.join("ledger").join("events.jsonl"));
    let events = ledger.read_all().unwrap();
    assert_eq!(events.len(), 1);
    let event = &events[0];
    assert_eq!(event.kind, "gap");
    assert_eq!(event.actor, "system");
    assert_eq!(event.subject, None);
    assert_eq!(event.payload["id"], gap.id);
    assert_eq!(event.payload["query"], gap.query);
    assert_eq!(event.payload["reason"], gap.reason);

    let second = record_gap(home, "second gap query", "other reason").unwrap();
    assert_ne!(second.id, gap.id);
    assert_eq!(list_gaps(home).unwrap().len(), 2);
}

#[test]
fn slugify_produces_valid_kebab_case() {
    let slug = slugify("Write release notes from git history");
    assert_valid_slug(&slug);
    assert_eq!(slug, "write-release-notes-from");

    let fallback = slugify("帮我写周报");
    assert_valid_slug(&fallback);
    assert_eq!(fallback, "skill-gap");

    let long = slugify("one two three four five six seven eight nine ten");
    assert_valid_slug(&long);
    assert_eq!(long, "one-two-three-four");

    let long_words =
        slugify("supercalifragilistic expialidocious supercalifragilistic expialidocious");
    assert_valid_slug(&long_words);

    let long_token = slugify("abcdefghijklmnopqrstuvwxyz0123456789");
    assert_valid_slug(&long_token);
    assert_eq!(long_token.len(), 32);

    let messy = slugify("  Hello,,, World!! -- FOO_bar  ");
    assert_valid_slug(&messy);
    assert_eq!(messy, "hello-world-foo-bar");

    assert_valid_slug(&slugify(""));
}

#[test]
fn scaffold_skill_writes_parseable_manifest_and_rejects_duplicates() {
    let tmp = tempdir().unwrap();
    let home = tmp.path().join("home");
    let out_dir = tmp.path().join("candidates");
    let gap = record_gap(&home, "Write release notes from git history", "no match").unwrap();

    let dir = scaffold_skill(&gap, &out_dir).unwrap();
    let slug = slugify(&gap.query);
    assert_eq!(dir, out_dir.join(&slug));
    let skill_md = dir.join("SKILL.md");
    assert!(skill_md.is_file());
    let text = std::fs::read_to_string(&skill_md).unwrap();
    let manifest = SkillManifest::parse_str(&text).unwrap();
    assert_eq!(manifest.name, slug);
    assert!(!manifest.description.is_empty());
    assert!(manifest.description.starts_with("Apply when:"));
    assert_eq!(manifest.permissions, Permissions::default());
    assert_eq!(manifest.version.as_deref(), Some("0.1.0"));
    assert_eq!(manifest.license.as_deref(), Some("MIT"));
    assert!(!manifest.triggers.is_empty());
    assert!(manifest.triggers.len() <= 5);
    assert!(manifest.body.contains("## When to use"));
    assert!(manifest.body.contains("## Steps"));
    assert!(manifest.body.contains("## Verify"));
    assert!(manifest.body.contains("TODO"));

    let err = scaffold_skill(&gap, &out_dir).unwrap_err();
    assert!(matches!(err, EvolveError::AlreadyExists(_)));
}

#[test]
fn scaffold_skill_handles_cjk_and_quoted_queries() {
    let tmp = tempdir().unwrap();
    let home = tmp.path().join("home");
    let cjk = record_gap(&home, "帮我写周报", "missing capability").unwrap();
    let dir = scaffold_skill(&cjk, &tmp.path().join("out")).unwrap();
    assert_eq!(dir.file_name().unwrap().to_str().unwrap(), "skill-gap");
    let text = std::fs::read_to_string(dir.join("SKILL.md")).unwrap();
    let manifest = SkillManifest::parse_str(&text).unwrap();
    assert_eq!(manifest.name, "skill-gap");
    assert!(!manifest.description.is_empty());

    let quoted = record_gap(
        &home,
        "Fix \"quoted\" bug\nand second line",
        "bad yaml risk",
    )
    .unwrap();
    let dir = scaffold_skill(&quoted, &tmp.path().join("out")).unwrap();
    let text = std::fs::read_to_string(dir.join("SKILL.md")).unwrap();
    let manifest = SkillManifest::parse_str(&text).unwrap();
    assert!(!manifest.description.contains('\n'));
    assert!(manifest.description.contains("\"quoted\""));
}

#[test]
fn resolve_gap_updates_status_and_ledger() {
    let tmp = tempdir().unwrap();
    let home = tmp.path();
    let gap_a = record_gap(home, "Write release notes from git history", "missing").unwrap();
    let gap_b = record_gap(home, "Analyze csv spreadsheets", "missing").unwrap();
    let dir = scaffold_skill(&gap_a, &tmp.path().join("out")).unwrap();
    let skill_name = dir.file_name().unwrap().to_str().unwrap().to_string();

    let resolved = resolve_gap(home, &gap_a.id, &skill_name).unwrap();
    assert_eq!(resolved.id, gap_a.id);
    assert_eq!(resolved.resolved_by.as_deref(), Some(skill_name.as_str()));

    let listed = list_gaps(home).unwrap();
    assert_eq!(listed.len(), 2);
    let stored = listed.iter().find(|g| g.id == gap_a.id).unwrap();
    assert_eq!(stored.resolved_by.as_deref(), Some(skill_name.as_str()));
    let open = open_gaps(home).unwrap();
    assert_eq!(open, vec![gap_b.clone()]);

    let ledger = Ledger::new(home.join("ledger").join("events.jsonl"));
    let events = ledger.read_all().unwrap();
    let gaps_events: Vec<_> = events.iter().filter(|e| e.kind == "gap").collect();
    assert_eq!(gaps_events.len(), 2);
    let scaffolds: Vec<_> = events.iter().filter(|e| e.kind == "scaffold").collect();
    assert_eq!(scaffolds.len(), 1);
    let event = scaffolds[0];
    assert_eq!(event.actor, "system");
    assert_eq!(event.subject.as_deref(), Some(skill_name.as_str()));
    assert_eq!(event.payload["gap_id"], gap_a.id);
    assert_eq!(event.payload["skill"], skill_name);

    let again = resolve_gap(home, &gap_a.id, &skill_name).unwrap_err();
    assert!(matches!(again, EvolveError::Invalid(_)));
    let missing = resolve_gap(home, "gap-missing", &skill_name).unwrap_err();
    assert!(matches!(missing, EvolveError::Invalid(_)));
    assert_eq!(list_gaps(home).unwrap().len(), 2);
}

#[test]
fn missing_gaps_file_yields_empty_lists() {
    let tmp = tempdir().unwrap();
    let home = tmp.path();
    assert!(list_gaps(home).unwrap().is_empty());
    assert!(open_gaps(home).unwrap().is_empty());
    let err = resolve_gap(home, "gap-none", "skill").unwrap_err();
    assert!(matches!(err, EvolveError::Invalid(_)));
}
