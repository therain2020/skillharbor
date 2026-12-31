use std::path::PathBuf;

use skillharbor_core::source::SourceRef;
use skillharbor_format::{
    ensure_meta, lint_dir, lint_str, normalize_dir, normalize_str, parse_canonical, read_meta,
    write_meta, FormatError, LintReport, Severity, SkillMeta, META_FILE_NAME, SCHEMA_VERSION,
};

const VALID_MD: &str = r#"---
name: sample-skill
description: A sample skill used for testing lint conformance rules.
version: 1.0.0
license: MIT
triggers:
  - sample
allowed-tools:
  - Read
---

# Sample

This body clearly describes how to use the sample skill in practice.
"#;

const LONG_DESC: &str = "Does things nicely for everyone involved in the workflow.";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn has_issue(report: &LintReport, severity: Severity, field: &str) -> bool {
    report
        .issues
        .iter()
        .any(|i| i.severity == severity && i.field == field)
}

fn error_count(report: &LintReport) -> usize {
    report
        .issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .count()
}

fn doc(frontmatter: &str, body: &str) -> String {
    format!("---\n{frontmatter}\n---\n{body}")
}

// ---------------------------------------------------------------- lint_str

#[test]
fn lint_valid_conforms_without_issues() {
    let report = lint_str(VALID_MD);
    assert!(report.conforms, "{:?}", report.issues);
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    assert_eq!(report.name, "sample-skill");
}

#[test]
fn lint_missing_name_is_error() {
    let md = doc(
        "description: Something long enough to route properly.\nversion: 1.0.0\nlicense: MIT\ntriggers: [a]\nallowed-tools: [Read]",
        "\nEnough body content for the skill description.\n",
    );
    let report = lint_str(&md);
    assert!(!report.conforms);
    assert_eq!(report.name, "<invalid>");
    assert!(has_issue(&report, Severity::Error, "name"));
    assert_eq!(error_count(&report), 1);
}

#[test]
fn lint_bad_name_is_error() {
    for bad in [
        "Bad Name",
        "-leading",
        "trailing-",
        "double--dash",
        "under_score",
    ] {
        let md = doc(
            &format!(
                "name: \"{bad}\"\ndescription: Something long enough to route properly.\nversion: 1.0.0\nlicense: MIT\ntriggers: [a]\nallowed-tools: [Read]"
            ),
            "\nEnough body content for the skill description.\n",
        );
        let report = lint_str(&md);
        assert!(!report.conforms, "{bad}");
        assert!(has_issue(&report, Severity::Error, "name"), "{bad}");
    }
}

#[test]
fn lint_name_too_long_is_error() {
    let md = doc(
        &format!(
            "name: {}\ndescription: Something long enough to route properly.\nversion: 1.0.0\nlicense: MIT\ntriggers: [a]\nallowed-tools: [Read]",
            "a".repeat(65)
        ),
        "\nEnough body content for the skill description.\n",
    );
    let report = lint_str(&md);
    assert!(!report.conforms);
    assert!(has_issue(&report, Severity::Error, "name"));
}

#[test]
fn lint_missing_or_empty_description_is_error() {
    let missing = doc(
        "name: sample-skill\nversion: 1.0.0\nlicense: MIT\ntriggers: [a]\nallowed-tools: [Read]",
        "\nEnough body content for the skill description.\n",
    );
    let report = lint_str(&missing);
    assert!(!report.conforms);
    assert!(has_issue(&report, Severity::Error, "description"));

    let empty = doc(
        "name: sample-skill\ndescription: \"\"\nversion: 1.0.0\nlicense: MIT\ntriggers: [a]\nallowed-tools: [Read]",
        "\nEnough body content for the skill description.\n",
    );
    let report = lint_str(&empty);
    assert!(!report.conforms);
    assert!(has_issue(&report, Severity::Error, "description"));
}

#[test]
fn lint_description_too_long_is_error() {
    let md = doc(
        &format!(
            "name: sample-skill\ndescription: {}\nversion: 1.0.0\nlicense: MIT\ntriggers: [a]\nallowed-tools: [Read]",
            "a".repeat(1025)
        ),
        "\nEnough body content for the skill description.\n",
    );
    let report = lint_str(&md);
    assert!(!report.conforms);
    assert!(has_issue(&report, Severity::Error, "description"));
    assert!(!has_issue(&report, Severity::Warning, "description"));
}

#[test]
fn lint_short_description_is_warning_only() {
    let md = doc(
        "name: sample-skill\ndescription: short\nversion: 1.0.0\nlicense: MIT\ntriggers: [a]\nallowed-tools: [Read]",
        "\nEnough body content for the skill description.\n",
    );
    let report = lint_str(&md);
    assert!(report.conforms, "{:?}", report.issues);
    assert!(has_issue(&report, Severity::Warning, "description"));
    assert_eq!(error_count(&report), 0);
}

#[test]
fn lint_multiline_description_warns() {
    let md = doc(
        "name: sample-skill\ndescription: \"first line\\nsecond line long enough to pass\"\nversion: 1.0.0\nlicense: MIT\ntriggers: [a]\nallowed-tools: [Read]",
        "\nEnough body content for the skill description.\n",
    );
    let report = lint_str(&md);
    assert!(report.conforms);
    assert!(has_issue(&report, Severity::Warning, "description"));
}

#[test]
fn lint_missing_optional_fields_warn() {
    let md = doc("name: sample-skill\ndescription: short", "\nok\n");
    let report = lint_str(&md);
    assert!(report.conforms, "{:?}", report.issues);
    assert_eq!(error_count(&report), 0);
    for field in [
        "version",
        "license",
        "triggers",
        "allowed-tools",
        "description",
        "body",
    ] {
        assert!(
            has_issue(&report, Severity::Warning, field),
            "expected warning for {field}: {:?}",
            report.issues
        );
    }
}

#[test]
fn lint_body_warnings() {
    let empty = doc(
        "name: sample-skill\ndescription: A description that is long enough.\nversion: 1.0.0\nlicense: MIT\ntriggers: [a]\nallowed-tools: [Read]",
        "",
    );
    let report = lint_str(&empty);
    assert!(report.conforms);
    assert!(has_issue(&report, Severity::Warning, "body"));

    let short = doc(
        "name: sample-skill\ndescription: A description that is long enough.\nversion: 1.0.0\nlicense: MIT\ntriggers: [a]\nallowed-tools: [Read]",
        "\n  tiny  \n",
    );
    let report = lint_str(&short);
    assert!(report.conforms);
    assert!(has_issue(&report, Severity::Warning, "body"));

    let long = doc(
        "name: sample-skill\ndescription: A description that is long enough.\nversion: 1.0.0\nlicense: MIT\ntriggers: [a]\nallowed-tools: [Read]",
        "\nThis body has plenty of non whitespace characters to pass.\n",
    );
    let report = lint_str(&long);
    assert!(report.issues.is_empty(), "{:?}", report.issues);
}

#[test]
fn lint_orders_errors_before_warnings() {
    let md = doc(
        "name: Bad Name\ndescription: short\nversion: 1.0.0",
        "\nok\n",
    );
    let report = lint_str(&md);
    assert!(!report.conforms);
    assert_eq!(report.name, "Bad Name");
    assert!(error_count(&report) >= 1);
    assert!(report
        .issues
        .iter()
        .any(|i| i.severity == Severity::Warning));
    let first_warning = report
        .issues
        .iter()
        .position(|i| i.severity == Severity::Warning)
        .unwrap();
    assert!(report.issues[..first_warning]
        .iter()
        .all(|i| i.severity == Severity::Error));
    assert!(report.issues[first_warning..]
        .iter()
        .all(|i| i.severity == Severity::Warning));
}

#[test]
fn lint_frontmatter_structure_errors() {
    for md in [
        "# Not a skill\n\nNo frontmatter here.\n",
        "---\nname: x\n",
        "---\n- a\n- b\n---\nbody\n",
        "---\nname: [unclosed\n---\nbody\n",
    ] {
        let report = lint_str(md);
        assert!(!report.conforms, "{md}");
        assert_eq!(report.name, "<invalid>");
        assert!(has_issue(&report, Severity::Error, "frontmatter"), "{md}");
    }
}

// ---------------------------------------------------------------- lint_dir

#[test]
fn lint_dir_repo_fixtures_conform() {
    let root = repo_root();
    for rel in [
        "fixtures/benign/docx",
        "fixtures/benign/frontend-design",
        "fixtures/benign/changelog-writer",
        "skills/skill-ops",
    ] {
        let report = lint_dir(&root.join(rel)).unwrap();
        assert!(report.conforms, "{rel}: {:?}", report.issues);
        assert_eq!(error_count(&report), 0, "{rel}");
    }

    let docx = lint_dir(&root.join("fixtures/benign/docx")).unwrap();
    assert_eq!(docx.name, "docx");
    assert!(docx.issues.is_empty(), "{:?}", docx.issues);

    let changelog = lint_dir(&root.join("fixtures/benign/changelog-writer")).unwrap();
    assert_eq!(changelog.name, "changelog-writer");
    assert!(changelog.issues.is_empty(), "{:?}", changelog.issues);

    let frontend = lint_dir(&root.join("fixtures/benign/frontend-design")).unwrap();
    assert_eq!(frontend.name, "frontend-design");
    assert!(has_issue(&frontend, Severity::Warning, "version"));

    let ops = lint_dir(&root.join("skills/skill-ops")).unwrap();
    assert_eq!(ops.name, "skill-ops");
    assert!(ops.issues.is_empty(), "{:?}", ops.issues);

    let invalid = lint_dir(&root.join("fixtures/invalid/no-frontmatter")).unwrap();
    assert!(!invalid.conforms);
    assert!(has_issue(&invalid, Severity::Error, "frontmatter"));
}

#[test]
fn lint_dir_accepts_direct_skill_file() {
    let root = repo_root();
    let report = lint_dir(&root.join("fixtures/benign/docx/SKILL.md")).unwrap();
    assert!(report.conforms);
    assert_eq!(report.name, "docx");
    assert!(report.issues.is_empty(), "{:?}", report.issues);
}

#[test]
fn lint_dir_name_mismatch_is_warning_only() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("wrong-dir");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), VALID_MD).unwrap();
    let report = lint_dir(&dir).unwrap();
    assert!(report.conforms);
    assert_eq!(report.issues.len(), 1, "{:?}", report.issues);
    assert_eq!(report.issues[0].severity, Severity::Warning);
    assert_eq!(report.issues[0].field, "name");
    assert!(report.issues[0].message.contains("wrong-dir"));
}

#[test]
fn lint_dir_missing_skill_file_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let err = lint_dir(tmp.path()).unwrap_err();
    assert!(matches!(err, FormatError::NoSkillFile(_)));
}

// ---------------------------------------------------------------- normalize_str

fn normalize_and_parse(
    md: &str,
) -> (
    skillharbor_format::NormalizeResult,
    skillharbor_format::CanonicalSkill,
) {
    let res = normalize_str(md).unwrap();
    let skill = parse_canonical(&res.markdown).unwrap();
    (res, skill)
}

#[test]
fn normalize_alias_mapping() {
    let md = doc(
        &format!(
            "title: My Skill\nsummary: {LONG_DESC}\nallowed_tools: \"Read Write\"\ntags: \"a,b\""
        ),
        "\n# Body\n\nSome body text here.\n",
    );
    let (res, skill) = normalize_and_parse(&md);
    assert!(res.changed);
    let changes = res.changes.join("\n");
    assert!(changes.contains("title -> name"), "{changes}");
    assert!(changes.contains("summary -> description"), "{changes}");
    assert!(
        changes.contains("allowed_tools -> allowed-tools"),
        "{changes}"
    );
    assert!(
        changes.contains("allowed-tools: string -> list"),
        "{changes}"
    );
    assert!(changes.contains("tags -> triggers"), "{changes}");
    assert!(changes.contains("triggers: string -> list"), "{changes}");
    assert_eq!(skill.name, "my-skill");
    assert_eq!(skill.description, LONG_DESC);
    assert_eq!(skill.allowed_tools, vec!["Read", "Write"]);
    assert_eq!(skill.triggers, vec!["a", "b"]);
    let second = normalize_str(&res.markdown).unwrap();
    assert!(!second.changed, "{:?}", second.changes);
}

#[test]
fn normalize_allowed_tools_strings() {
    let comma = doc(
        "name: demo\ndescription: A sufficiently long description for the demo skill.\nallowed_tools: \"Read, Write\"",
        "\n# Demo\n\nBody content for the demo skill is here.\n",
    );
    let (_, skill) = normalize_and_parse(&comma);
    assert_eq!(skill.allowed_tools, vec!["Read", "Write"]);

    let bash = doc(
        "name: demo\ndescription: A sufficiently long description for the demo skill.\nallowed-tools: \"Read, Bash(git log:*)\"",
        "\n# Demo\n\nBody content for the demo skill is here.\n",
    );
    let (res, skill) = normalize_and_parse(&bash);
    assert_eq!(skill.allowed_tools, vec!["Read", "Bash(git log:*)"]);
    assert!(res.markdown.contains("- \"Bash(git log:*)\""));
}

#[test]
fn normalize_name_kebab_case() {
    for (raw, expected) in [
        ("My Skill_Name", "my-skill-name"),
        ("My Skill_Name.v2", "my-skill-name-v2"),
        ("--Foo__Bar--", "foo-bar"),
        ("  Spaced  Out  ", "spaced-out"),
        ("already-good", "already-good"),
    ] {
        let md = doc(
            &format!("name: \"{raw}\"\ndescription: {LONG_DESC}"),
            "\n# Body\n\nBody text that is long enough.\n",
        );
        let (_, skill) = normalize_and_parse(&md);
        assert_eq!(skill.name, expected, "raw: {raw}");
    }
}

#[test]
fn normalize_name_empty_and_long() {
    let empty = doc(
        &format!("name: \"\"\ndescription: {LONG_DESC}"),
        "\n# Body\n\nBody text that is long enough.\n",
    );
    let (_, skill) = normalize_and_parse(&empty);
    assert_eq!(skill.name, "skill");

    let long = doc(
        &format!("name: {}\ndescription: {LONG_DESC}", "a".repeat(70)),
        "\n# Body\n\nBody text that is long enough.\n",
    );
    let (_, skill) = normalize_and_parse(&long);
    assert_eq!(skill.name.chars().count(), 64);
    assert!(skill.name.chars().all(|c| c == 'a'));

    let trailing_dash = doc(
        &format!("name: {}-bbbb\ndescription: {LONG_DESC}", "a".repeat(63)),
        "\n# Body\n\nBody text that is long enough.\n",
    );
    let (_, skill) = normalize_and_parse(&trailing_dash);
    assert_eq!(skill.name.chars().count(), 63);
    assert!(!skill.name.ends_with('-'));
}

#[test]
fn normalize_description_collapse_and_truncate() {
    let md = doc(
        "name: demo\ndescription: \"first   line\\nsecond\\tline  with enough length to pass\"\ntriggers: [x]",
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&md);
    assert_eq!(
        skill.description,
        "first line second line with enough length to pass"
    );
    assert!(res
        .changes
        .iter()
        .any(|c| c.contains("description whitespace collapsed")));

    let long = "word ".repeat(300);
    let md = doc(
        &format!(
            "name: demo\ndescription: \"{}\"\ntriggers: [x]",
            long.trim()
        ),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&md);
    assert_eq!(skill.description.chars().count(), 1024);
    assert!(skill.description.ends_with("..."));
    assert!(res
        .changes
        .iter()
        .any(|c| c.contains("description truncated to 1024 characters")));
    assert!(lint_str(&res.markdown).conforms);
}

#[test]
fn normalize_version_defaults_and_numbers() {
    let missing = doc(
        &format!("name: demo\ndescription: {LONG_DESC}"),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&missing);
    assert_eq!(skill.version, "0.1.0");
    assert!(res.changes.iter().any(|c| c.contains("version defaulted")));

    let number = doc(
        &format!("name: demo\ndescription: {LONG_DESC}\nversion: 2"),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&number);
    assert_eq!(skill.version, "2");
    assert!(res
        .changes
        .iter()
        .any(|c| c.contains("version converted from number")));

    let bool_version = doc(
        &format!("name: demo\ndescription: {LONG_DESC}\nversion: true"),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (_, skill) = normalize_and_parse(&bool_version);
    assert_eq!(skill.version, "0.1.0");

    let string_version = doc(
        &format!("name: demo\ndescription: {LONG_DESC}\nversion: 1.2.3"),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (_, skill) = normalize_and_parse(&string_version);
    assert_eq!(skill.version, "1.2.3");
}

#[test]
fn normalize_is_idempotent() {
    let messy = doc(
        &format!(
            "title: My Skill_Name\nsummary: {LONG_DESC}\nallowed_tools: \"Read, Write\"\ntags: a,b\npermissions:\n  network: true"
        ),
        "\n# Body\n\nSome body text that is long enough.\n",
    );
    for input in [VALID_MD.to_string(), messy] {
        let first = normalize_str(&input).unwrap();
        assert!(first.changed, "{}", input);
        let second = normalize_str(&first.markdown).unwrap();
        assert!(!second.changed, "{:?}", second.changes);
        assert!(second.changes.is_empty(), "{:?}", second.changes);
        assert_eq!(second.markdown, first.markdown);
    }
}

#[test]
fn normalize_preserves_body_verbatim() {
    let body = "\n# Demo\n\nLine with `code` and\n\n  indented block\n\n- item 1\n- item 2";
    let md = format!("---\nname: demo\ndescription: {LONG_DESC}\n---\n{body}");
    let res = normalize_str(&md).unwrap();
    assert!(res
        .markdown
        .ends_with("# Demo\n\nLine with `code` and\n\n  indented block\n\n- item 1\n- item 2\n"));
    let skill = parse_canonical(&res.markdown).unwrap();
    assert_eq!(
        skill.body,
        "\n# Demo\n\nLine with `code` and\n\n  indented block\n\n- item 1\n- item 2\n"
    );
}

#[test]
fn normalize_handles_crlf() {
    let crlf = VALID_MD.replace('\n', "\r\n");
    let res = normalize_str(&crlf).unwrap();
    assert!(!res.markdown.contains('\r'));
    assert_eq!(res.markdown, normalize_str(VALID_MD).unwrap().markdown);
    let second = normalize_str(&res.markdown).unwrap();
    assert!(!second.changed);
    assert_eq!(second.markdown, res.markdown);
}

#[test]
fn normalize_scenarios_aliases() {
    let category = doc(
        &format!("name: demo\ndescription: {LONG_DESC}\ncategory: \"writing, editing\""),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&category);
    assert_eq!(skill.scenarios, vec!["writing", "editing"]);
    assert!(res
        .changes
        .iter()
        .any(|c| c.contains("category -> scenarios")));
    assert!(res
        .changes
        .iter()
        .any(|c| c.contains("scenarios: string -> list")));
    assert!(res.markdown.contains("scenarios:"));

    let scene = doc(
        &format!("name: demo\ndescription: {LONG_DESC}\nscene: [alpha, beta]"),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&scene);
    assert_eq!(skill.scenarios, vec!["alpha", "beta"]);
    assert!(res.changes.iter().any(|c| c.contains("scene -> scenarios")));

    let none = doc(
        &format!("name: demo\ndescription: {LONG_DESC}"),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&none);
    assert!(skill.scenarios.is_empty());
    assert!(!res.markdown.contains("scenarios:"));
}

#[test]
fn normalize_permissions_blocks() {
    let partial = doc(
        &format!("name: demo\ndescription: {LONG_DESC}\npermissions:\n  network: true"),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&partial);
    assert!(skill.permissions.network);
    assert!(skill.permissions.exec.is_empty());
    assert!(skill.permissions.fs.is_empty());
    assert!(res
        .markdown
        .contains("permissions:\n  network: true\n  exec: []\n  fs: []\n"));
    assert!(res
        .changes
        .iter()
        .any(|c| c.contains("permissions: defaults filled")));

    let full = doc(
        &format!(
            "name: demo\ndescription: {LONG_DESC}\npermissions:\n  network: false\n  exec:\n    - python\n  fs:\n    - \"*.docx\""
        ),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&full);
    assert!(!skill.permissions.network);
    assert_eq!(skill.permissions.exec, vec!["python"]);
    assert_eq!(skill.permissions.fs, vec!["*.docx"]);
    let second = normalize_str(&res.markdown).unwrap();
    assert!(!second.changed, "{:?}", second.changes);

    let string_exec = doc(
        &format!("name: demo\ndescription: {LONG_DESC}\npermissions:\n  exec: \"python, node\""),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&string_exec);
    assert_eq!(skill.permissions.exec, vec!["python", "node"]);
    assert!(res
        .changes
        .iter()
        .any(|c| c.contains("permissions.exec: string -> list")));

    let none = doc(
        &format!("name: demo\ndescription: {LONG_DESC}"),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, _) = normalize_and_parse(&none);
    assert!(!res.markdown.contains("permissions:"));
}

#[test]
fn normalize_license_and_empty_triggers() {
    let licensed = doc(
        &format!("name: demo\ndescription: {LONG_DESC}\nlicense: Apache-2.0"),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&licensed);
    assert_eq!(skill.license.as_deref(), Some("Apache-2.0"));
    assert!(res.markdown.contains("license: \"Apache-2.0\""));
    assert!(res.markdown.contains("triggers: []"));
    assert!(res.markdown.contains("allowed-tools: []"));

    let unlicensed = doc(
        &format!("name: demo\ndescription: {LONG_DESC}"),
        "\n# Demo\n\nBody content that is long enough for linting.\n",
    );
    let (res, skill) = normalize_and_parse(&unlicensed);
    assert!(skill.license.is_none());
    assert!(!res.markdown.contains("license:"));
    assert!(res.markdown.contains("triggers: []"));
}

#[test]
fn normalize_output_lints_conforms() {
    let inputs = [
        VALID_MD.to_string(),
        doc(
            &format!(
                "title: My Skill_Name\nsummary: {LONG_DESC}\nallowed_tools: \"Read, Write\"\ntags: a,b\ncategory: writing"
            ),
            "\n# Body\n\nSome body text that is long enough.\n",
        ),
        doc(
            &format!("name: demo\ndescription: {LONG_DESC}\nversion: 3\npermissions:\n  network: true"),
            "\n# Demo\n\nBody content that is long enough for linting.\n",
        ),
    ];
    for input in inputs {
        let res = normalize_str(&input).unwrap();
        let report = lint_str(&res.markdown);
        assert!(report.conforms, "{:?}\n{}", report.issues, res.markdown);
        assert_eq!(error_count(&report), 0, "{}", res.markdown);
        let repo = lint_str(&res.markdown);
        assert!(!repo.name.is_empty());
    }
}

#[test]
fn normalize_missing_frontmatter_errors() {
    let err = normalize_str("# No frontmatter\n\nJust text.\n").unwrap_err();
    assert!(matches!(err, FormatError::Manifest(_)));
    let err = normalize_str("---\nname: x\n").unwrap_err();
    assert!(matches!(err, FormatError::Manifest(_)));
    let err = normalize_str("---\n- a\n- b\n---\nbody\n").unwrap_err();
    assert!(matches!(err, FormatError::Manifest(_)));
}

// ---------------------------------------------------------------- normalize_dir

#[test]
fn normalize_dir_rewrites_skill_and_creates_meta() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("messy-skill");
    std::fs::create_dir_all(&dir).unwrap();
    let messy = doc(
        "title: \"My Skill_Name\"\nsummary: Short\nallowed_tools: Read Write\ntags: alpha, beta",
        "# My Skill\n\nMessy body without canonical frontmatter.\n",
    );
    std::fs::write(dir.join("SKILL.md"), &messy).unwrap();

    let res = normalize_dir(&dir).unwrap();
    assert!(res.changed);
    assert!(res.changes.iter().any(|c| c == "meta.json created"));
    let on_disk = std::fs::read_to_string(dir.join("SKILL.md")).unwrap();
    assert_eq!(on_disk, res.markdown);
    let skill = parse_canonical(&on_disk).unwrap();
    assert_eq!(skill.name, "my-skill-name");
    assert_eq!(skill.version, "0.1.0");
    assert_eq!(skill.description, "Short");
    assert_eq!(skill.allowed_tools, vec!["Read", "Write"]);
    assert_eq!(skill.triggers, vec!["alpha", "beta"]);

    let meta = read_meta(&dir).unwrap().unwrap();
    assert_eq!(meta.schema, SCHEMA_VERSION);
    assert_eq!(meta.name, "my-skill-name");
    assert_eq!(meta.version.as_deref(), Some("0.1.0"));
    assert_eq!(meta.description.as_deref(), Some("Short"));
    assert_eq!(meta.triggers, vec!["alpha", "beta"]);
    let hash = meta.content_hash.clone().unwrap();
    assert!(hash.starts_with("sha256:"));
    assert_eq!(hash.len(), 7 + 64);

    let res2 = normalize_dir(&dir).unwrap();
    assert!(!res2.changed, "{:?}", res2.changes);
    assert!(res2.changes.is_empty(), "{:?}", res2.changes);
    let meta2 = read_meta(&dir).unwrap().unwrap();
    assert_eq!(meta2, meta);
}

#[test]
fn normalize_dir_missing_skill_file_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let err = normalize_dir(tmp.path()).unwrap_err();
    assert!(matches!(err, FormatError::NoSkillFile(_)));
}

#[test]
fn normalize_dir_updates_meta_hash_on_body_change() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("sample-skill");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), VALID_MD).unwrap();

    let first = normalize_dir(&dir).unwrap();
    assert!(first.changed);
    let meta1 = read_meta(&dir).unwrap().unwrap();
    assert!(meta1.content_hash.as_ref().unwrap().starts_with("sha256:"));
    assert_eq!(meta1.name, "sample-skill");
    assert_eq!(meta1.version.as_deref(), Some("1.0.0"));
    assert_eq!(meta1.triggers, vec!["sample"]);

    let on_disk = std::fs::read_to_string(dir.join("SKILL.md")).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("{on_disk}\nMore details about this skill.\n"),
    )
    .unwrap();
    let second = normalize_dir(&dir).unwrap();
    assert!(second.changed);
    assert!(second.changes.iter().any(|c| c == "meta.json updated"));
    let meta2 = read_meta(&dir).unwrap().unwrap();
    assert_ne!(meta2.content_hash, meta1.content_hash);

    let third = normalize_dir(&dir).unwrap();
    assert!(!third.changed, "{:?}", third.changes);
}

// ---------------------------------------------------------------- parse_canonical

#[test]
fn parse_canonical_basic() {
    let skill = parse_canonical(VALID_MD).unwrap();
    assert_eq!(skill.name, "sample-skill");
    assert_eq!(
        skill.description,
        "A sample skill used for testing lint conformance rules."
    );
    assert_eq!(skill.version, "1.0.0");
    assert_eq!(skill.license.as_deref(), Some("MIT"));
    assert_eq!(skill.triggers, vec!["sample"]);
    assert_eq!(skill.allowed_tools, vec!["Read"]);
    assert!(skill.scenarios.is_empty());
    assert!(!skill.permissions.network);
    assert!(skill.body.contains("# Sample"));
}

#[test]
fn parse_canonical_is_lenient() {
    let md = "---\ntitle: \"Not Kebab Name\"\n---\nbody\n";
    let skill = parse_canonical(md).unwrap();
    assert_eq!(skill.name, "not-kebab-name");
    assert_eq!(skill.description, "");
    assert_eq!(skill.version, "0.1.0");
    assert!(skill.license.is_none());
    assert_eq!(skill.body, "body\n");
}

#[test]
fn parse_canonical_missing_frontmatter_errors() {
    assert!(parse_canonical("# nope\n").is_err());
    assert!(parse_canonical("---\nname: x\n").is_err());
}

#[test]
fn parse_canonical_matches_normalized_output() {
    let messy = doc(
        &format!(
            "title: \"My Skill_Name\"\nsummary: {LONG_DESC}\nallowed_tools: Read Write\ntags: a,b\ncategory: writing\nversion: 2\npermissions:\n  network: true"
        ),
        "\n# Body\n\nSome body text that is long enough.\n",
    );
    let before = parse_canonical(&messy).unwrap();
    let res = normalize_str(&messy).unwrap();
    let after = parse_canonical(&res.markdown).unwrap();
    assert_eq!(before.name, after.name);
    assert_eq!(before.description, after.description);
    assert_eq!(before.version, after.version);
    assert_eq!(before.license, after.license);
    assert_eq!(before.triggers, after.triggers);
    assert_eq!(before.allowed_tools, after.allowed_tools);
    assert_eq!(before.scenarios, after.scenarios);
    assert_eq!(before.permissions, after.permissions);
    assert_eq!(before.body.trim_end(), after.body.trim_end());
}

// ---------------------------------------------------------------- meta.json

fn sample_meta() -> SkillMeta {
    SkillMeta {
        schema: SCHEMA_VERSION,
        name: "demo".to_string(),
        version: Some("0.1.0".to_string()),
        description: Some("A demo skill with a long enough description.".to_string()),
        source: Some(SourceRef::Local {
            path: "/tmp/src".to_string(),
        }),
        source_commit: Some("abc123".to_string()),
        source_path: Some("skills/demo".to_string()),
        content_hash: Some("sha256:abc".to_string()),
        triggers: vec!["t1".to_string()],
        scenarios: vec!["s1".to_string()],
        team: Some("platform".to_string()),
        tier: Some("corp".to_string()),
        visibility: Some("org".to_string()),
        synced_at: Some(1_700_000_000),
    }
}

#[test]
fn meta_read_write_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(read_meta(tmp.path()).unwrap().is_none());
    let meta = sample_meta();
    write_meta(tmp.path(), &meta).unwrap();
    let read = read_meta(tmp.path()).unwrap().unwrap();
    assert_eq!(read, meta);
    let raw = std::fs::read_to_string(tmp.path().join(META_FILE_NAME)).unwrap();
    assert!(raw.ends_with('\n'));
    assert!(raw.contains("\"kind\": \"local\""));
    assert!(raw.contains("\"schema\": 1"));
}

#[test]
fn meta_defaults_schema_when_missing() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join(META_FILE_NAME), r#"{"name":"x"}"#).unwrap();
    let meta = read_meta(tmp.path()).unwrap().unwrap();
    assert_eq!(meta.schema, 1);
    assert_eq!(meta.name, "x");
    assert!(meta.triggers.is_empty());
    assert!(meta.scenarios.is_empty());
    assert!(meta.version.is_none());
    assert!(meta.source.is_none());
    assert!(meta.synced_at.is_none());
}

#[test]
fn ensure_meta_builds_from_skill() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("sample-skill");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), VALID_MD).unwrap();
    let meta = ensure_meta(&dir).unwrap();
    assert_eq!(meta.schema, SCHEMA_VERSION);
    assert_eq!(meta.name, "sample-skill");
    assert_eq!(meta.version.as_deref(), Some("1.0.0"));
    assert_eq!(
        meta.description.as_deref(),
        Some("A sample skill used for testing lint conformance rules.")
    );
    assert_eq!(meta.triggers, vec!["sample"]);
    assert!(meta.scenarios.is_empty());
    assert!(meta.content_hash.as_deref().unwrap().starts_with("sha256:"));
    assert_eq!(read_meta(&dir).unwrap().unwrap(), meta);
    let again = ensure_meta(&dir).unwrap();
    assert_eq!(again, meta);
}

#[test]
fn ensure_meta_preserves_existing_fields() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("preserve-me");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), VALID_MD).unwrap();

    let existing = SkillMeta {
        schema: SCHEMA_VERSION,
        name: "stale-name".to_string(),
        version: Some("0.0.1".to_string()),
        description: Some("stale".to_string()),
        source: Some(SourceRef::GitHub {
            repo: "acme/skills".to_string(),
            git_ref: "main".to_string(),
            subpath: Some("skills/demo".to_string()),
        }),
        source_commit: Some("deadbeef".to_string()),
        source_path: Some("upstream/sample-skill".to_string()),
        content_hash: Some("sha256:stale".to_string()),
        triggers: vec![],
        scenarios: vec![],
        team: Some("platform".to_string()),
        tier: Some("dept".to_string()),
        visibility: Some("org".to_string()),
        synced_at: Some(1_700_000_000),
    };
    write_meta(&dir, &existing).unwrap();

    let meta = ensure_meta(&dir).unwrap();
    assert_eq!(meta.name, "sample-skill");
    assert_eq!(meta.version.as_deref(), Some("1.0.0"));
    assert_eq!(meta.triggers, vec!["sample"]);
    assert_eq!(meta.source, existing.source);
    assert_eq!(meta.source_commit, existing.source_commit);
    assert_eq!(meta.source_path, existing.source_path);
    assert_eq!(meta.team, existing.team);
    assert_eq!(meta.visibility, existing.visibility);
    assert_eq!(meta.synced_at, existing.synced_at);
    let hash = meta.content_hash.as_deref().unwrap();
    assert!(hash.starts_with("sha256:"));
    assert_ne!(hash, "sha256:stale");
    assert_eq!(read_meta(&dir).unwrap().unwrap(), meta);
}

#[test]
fn normalize_preserves_environment_runtime_network_and_os() {
    let md = doc(
        &format!(
            "name: live-cve\ndescription: {LONG_DESC}\nversion: \"1.0.0\"\nlicense: MIT\nruntime: python3\nnetwork: internet\nos:\n  - linux\n  - windows\ntriggers:\n  - cve"
        ),
        "\n# Live CVE\n\nNeeds internet access.\n",
    );
    let (res, skill) = normalize_and_parse(&md);
    assert_eq!(skill.environment.runtime.as_deref(), Some("python3"));
    assert_eq!(skill.environment.network.as_deref(), Some("internet"));
    assert_eq!(skill.environment.os, vec!["linux", "windows"]);

    let reparsed =
        skillharbor_core::manifest::SkillManifest::parse_str(&res.markdown).unwrap();
    assert_eq!(reparsed.environment.runtime.as_deref(), Some("python3"));
    assert_eq!(reparsed.environment.network.as_deref(), Some("internet"));
    assert_eq!(reparsed.environment.os, vec!["linux", "windows"]);
}
