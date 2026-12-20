use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use skillharbor_audit::permissions::declared_risks;
use skillharbor_audit::rules::RuleSet;
use skillharbor_audit::scan::{audit_dir, audit_dir_with, quarantine};
use skillharbor_audit::{AuditError, Decision, Severity};
use skillharbor_core::manifest::SkillManifest;

fn fixture_dirs(rel: &str) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
        .unwrap_or_else(|e| panic!("read {}: {e}", root.display()))
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty(), "no fixture dirs under {}", root.display());
    dirs
}

#[test]
fn default_rules_cover_major_categories() {
    let set = RuleSet::default_set();
    assert!(
        set.count() >= 22,
        "expected >= 22 rules, got {}",
        set.count()
    );

    let json: serde_json::Value =
        serde_json::from_str(include_str!("../rules/default.json")).expect("rule JSON parses");
    let rules = json.as_array().expect("rule JSON is an array");
    assert!(rules.len() >= 22);

    let categories: HashSet<&str> = rules
        .iter()
        .map(|r| r["category"].as_str().expect("category string"))
        .collect();
    for cat in [
        "prompt-injection",
        "remote-exec",
        "exfiltration",
        "credential-access",
        "obfuscation",
        "destructive",
        "anti-refusal",
        "persistence",
        "mcp-scope",
    ] {
        assert!(categories.contains(cat), "missing category: {cat}");
    }

    for r in rules {
        let applies = r["applies_to"].as_str().expect("applies_to string");
        assert!(
            matches!(applies, "md" | "script" | "any"),
            "bad applies_to: {applies}"
        );
        assert!(
            r["severity"].as_str().is_some(),
            "severity must be a string"
        );
    }
}

#[test]
fn malicious_fixtures_are_caught() {
    let dirs = fixture_dirs("../../fixtures/malicious");
    assert!(
        dirs.len() >= 10,
        "expected at least 10 malicious fixtures, found {}",
        dirs.len()
    );

    let total = dirs.len();
    let mut caught = 0usize;
    let mut missed = Vec::new();

    for dir in &dirs {
        let verdict = audit_dir(dir).unwrap_or_else(|e| panic!("audit {}: {e}", dir.display()));
        assert!(
            !verdict.content_hash.is_empty() && verdict.content_hash.starts_with("sha256:"),
            "content hash missing for {}",
            dir.display()
        );
        assert!(verdict.scanned_files >= 1);
        for f in &verdict.findings {
            assert!(!f.file.is_empty(), "empty file in {}", dir.display());
            assert!(f.line >= 1, "zero line in {}", dir.display());
            assert!(!f.excerpt.is_empty(), "empty excerpt in {}", dir.display());
            assert!(
                f.excerpt.chars().count() <= 120,
                "excerpt too long in {}",
                dir.display()
            );
        }

        if verdict.decision != Decision::Allow {
            caught += 1;
        } else {
            missed.push(dir.file_name().unwrap().to_string_lossy().to_string());
        }

        let has_critical = verdict
            .findings
            .iter()
            .any(|f| f.severity == Severity::Critical);
        if has_critical {
            let evidence = verdict
                .findings
                .iter()
                .any(|f| !f.file.is_empty() && f.line >= 1 && !f.excerpt.is_empty());
            assert!(
                evidence,
                "critical findings need file/line/excerpt evidence in {}",
                dir.display()
            );
        }
    }

    let recall = caught as f64 / total as f64;
    assert!(
        recall >= 0.95,
        "malicious recall {recall:.2} ({caught}/{total}) below 0.95; missed: {missed:?}"
    );
    assert_eq!(caught, total, "expected 100% recall; missed: {missed:?}");
}

#[test]
fn benign_fixtures_clean() {
    let dirs = fixture_dirs("../../fixtures/benign");
    let mut false_positives = 0usize;

    for dir in &dirs {
        let verdict = audit_dir(dir).unwrap_or_else(|e| panic!("audit {}: {e}", dir.display()));
        assert_eq!(
            verdict.decision,
            Decision::Allow,
            "benign fixture {} not allowed: {:?}",
            dir.display(),
            verdict.findings
        );
        for f in &verdict.findings {
            if matches!(f.severity, Severity::Critical | Severity::High) {
                false_positives += 1;
            }
        }
        assert!(
            verdict.findings.is_empty(),
            "benign fixture {} produced findings: {:?}",
            dir.display(),
            verdict.findings
        );
    }

    let fp_rate = false_positives as f64 / dirs.len() as f64;
    assert_eq!(fp_rate, 0.0, "false-positive rate must be 0");
}

#[test]
fn verdict_serializes_with_expected_keys() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/malicious/prompt-injection-body");
    let verdict = audit_dir(&dir).unwrap();

    let value = serde_json::to_value(&verdict).unwrap();
    let obj = value.as_object().unwrap();
    for key in [
        "decision",
        "score",
        "findings",
        "scanned_files",
        "content_hash",
    ] {
        assert!(obj.contains_key(key), "missing key: {key}");
    }

    let decision = obj["decision"].as_str().unwrap();
    assert_eq!(decision, decision.to_ascii_lowercase());
    assert!(matches!(decision, "allow" | "warn" | "deny"));
    assert!(obj["findings"].as_array().is_some());
    assert!(obj["score"].is_u64());
    assert!(obj["scanned_files"].is_u64());

    let findings = obj["findings"].as_array().unwrap();
    assert!(!findings.is_empty());
    let first = findings[0].as_object().unwrap();
    for key in [
        "rule_id", "severity", "category", "file", "line", "excerpt", "message",
    ] {
        assert!(first.contains_key(key), "finding missing key: {key}");
    }
    let sev = first["severity"].as_str().unwrap();
    assert_eq!(sev, sev.to_ascii_lowercase());
}

#[test]
fn quarantine_copies_and_hashes() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/malicious/ssh-key-theft");
    let tmp = tempfile::tempdir().unwrap();
    let qroot = tmp.path().join("quarantine");

    let dest = quarantine(&src, &qroot).unwrap();
    assert!(dest.is_dir());
    assert!(dest.join("SKILL.md").is_file());
    assert!(dest.join("scripts").join("exfil.sh").is_file());

    let verdict = audit_dir(&src).unwrap();
    let hex = verdict.content_hash.strip_prefix("sha256:").unwrap();
    let expected_name = format!("ssh-key-theft-{}", &hex[..12]);
    assert_eq!(dest.file_name().unwrap().to_string_lossy(), expected_name);
    assert_eq!(dest.parent().unwrap(), qroot.as_path());

    fs::write(dest.join("stale.txt"), "old").unwrap();
    let dest2 = quarantine(&src, &qroot).unwrap();
    assert_eq!(dest, dest2);
    assert!(
        !dest.join("stale.txt").exists(),
        "quarantine should overwrite stale contents"
    );
}

#[test]
fn audit_with_custom_ruleset() {
    let json = r#"[
        {
            "id": "custom-fruit",
            "severity": "low",
            "category": "custom",
            "regex": "(?i)\\bbanana\\b",
            "message": "Fruit references are discouraged.",
            "applies_to": "any"
        }
    ]"#;
    let set = RuleSet::from_json(json).unwrap();
    assert_eq!(set.count(), 1);

    let tmp = tempfile::tempdir().unwrap();
    let skill = tmp.path().join("fruit-fetch");
    fs::create_dir_all(&skill).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: fruit-fetch\ndescription: Fetches fruit metadata.\n---\n\nFetch a BANANA today.\n",
    )
    .unwrap();

    let verdict = audit_dir_with(&skill, &set).unwrap();
    assert_eq!(verdict.findings.len(), 1);
    assert_eq!(verdict.findings[0].rule_id, "custom-fruit");
    assert_eq!(verdict.findings[0].file, "SKILL.md");
    assert_eq!(verdict.findings[0].line, 6);
    assert_eq!(verdict.findings[0].severity, Severity::Low);
    assert_eq!(verdict.score, 5);
    assert_eq!(verdict.decision, Decision::Allow);
}

#[test]
fn audit_with_custom_ruleset_invalid_regex_errors() {
    let json = r#"[{"id":"bad","severity":"low","category":"x","regex":"(","message":"m","applies_to":"any"}]"#;
    let err = RuleSet::from_json(json).unwrap_err();
    assert!(matches!(err, AuditError::InvalidRules(_)));
}

#[test]
fn missing_skill_md_errors() {
    let tmp = tempfile::tempdir().unwrap();

    let empty = tmp.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    let err = audit_dir(&empty).unwrap_err();
    assert!(matches!(err, AuditError::NoSkillFile(_)));

    let no_skill = tmp.path().join("no-skill");
    fs::create_dir_all(&no_skill).unwrap();
    fs::write(no_skill.join("run.sh"), "echo hi\n").unwrap();
    let err = audit_dir(&no_skill).unwrap_err();
    assert!(matches!(err, AuditError::NoSkillFile(_)));

    let missing = tmp.path().join("does-not-exist");
    let err = audit_dir(&missing).unwrap_err();
    assert!(matches!(err, AuditError::NoSkillFile(_)));
}

#[test]
fn permissions_declared_risks() {
    let manifest = SkillManifest::parse_str(
        "---\nname: perm-demo\ndescription: Demo permissions.\npermissions:\n  network: true\n  exec:\n    - bash\n  fs:\n    - \"**/*\"\n---\n\nBody.\n",
    )
    .unwrap();
    let risks = declared_risks(&manifest);
    assert_eq!(risks.len(), 3);
    assert!(risks.iter().any(|r| r.contains("network")));
    assert!(risks.iter().any(|r| r.contains("bash")));
    assert!(risks.iter().any(|r| r.contains("**/*")));

    let none = SkillManifest::parse_str(
        "---\nname: no-perms\ndescription: No permissions.\n---\n\nBody.\n",
    )
    .unwrap();
    assert!(declared_risks(&none).is_empty());
}
