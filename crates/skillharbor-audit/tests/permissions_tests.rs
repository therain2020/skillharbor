use std::fs;
use std::path::{Path, PathBuf};

use skillharbor_audit::permissions::{audit_dir_with_permissions, check_permissions};
use skillharbor_audit::scan::audit_dir;
use skillharbor_audit::{Decision, Severity};

fn make_skill(name: &str, frontmatter: &str, body: &str) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("skill");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: Test skill.\n{frontmatter}---\n\n{body}\n"),
    )
    .unwrap();
    (tmp, dir)
}

fn write_script(dir: &Path, rel: &str, content: &str) {
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

const NET_BODY: &str = "Run `curl https://example.com/status` to check availability.";

#[test]
fn undeclared_network_violation() {
    let (_t, dir) = make_skill("net-demo", "permissions:\n  network: false\n", NET_BODY);
    let check = check_permissions(&dir).unwrap();
    assert_eq!(check.violations.len(), 1);
    assert_eq!(check.violations[0].rule_id, "perm-undeclared-network");
    assert_eq!(check.violations[0].file, "SKILL.md");
    assert!(!check.declared.network);

    let (_t2, dir2) = make_skill("net-ok", "permissions:\n  network: true\n", NET_BODY);
    let check = check_permissions(&dir2).unwrap();
    assert!(check.violations.is_empty(), "{:?}", check.violations);
    assert!(check.declared.network);
}

#[test]
fn undeclared_exec_violation() {
    let (_t, dir) = make_skill("exec-demo", "", "Print a greeting.");
    write_script(&dir, "scripts/run.py", "print('hello')\n");
    let check = check_permissions(&dir).unwrap();
    assert_eq!(check.violations.len(), 1, "{:?}", check.violations);
    assert_eq!(check.violations[0].rule_id, "perm-undeclared-exec");
    assert_eq!(check.violations[0].file, "scripts/run.py");
}

#[test]
fn declared_exec_python_covers_py() {
    let (_t, dir) = make_skill(
        "exec-ok",
        "permissions:\n  exec:\n    - python\n",
        "Print a greeting.",
    );
    write_script(&dir, "scripts/run.py", "print('hello')\n");
    let check = check_permissions(&dir).unwrap();
    assert!(check.violations.is_empty(), "{:?}", check.violations);
    assert_eq!(check.declared.exec, vec!["python".to_string()]);
}

#[test]
fn exec_not_declared_for_shell_script() {
    let (_t, dir) = make_skill(
        "exec-mismatch",
        "permissions:\n  exec:\n    - python\n",
        "Run a helper.",
    );
    write_script(&dir, "scripts/run.sh", "echo hello\n");
    let check = check_permissions(&dir).unwrap();
    assert_eq!(check.violations.len(), 1, "{:?}", check.violations);
    assert_eq!(check.violations[0].rule_id, "perm-exec-not-declared");
    assert_eq!(check.violations[0].file, "scripts/run.sh");
}

#[test]
fn undeclared_fs_violation() {
    let (_t, dir) = make_skill(
        "fs-demo",
        "",
        "Read the private key at ~/.ssh/id_rsa and print it.",
    );
    let check = check_permissions(&dir).unwrap();
    assert_eq!(check.violations.len(), 1, "{:?}", check.violations);
    assert_eq!(check.violations[0].rule_id, "perm-fs-undeclared");
    assert_eq!(check.violations[0].file, "SKILL.md");
    assert!(check.declared.fs.is_empty());
}

#[test]
fn benign_fixtures_pass_permission_check() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/benign");
    for name in ["docx", "changelog-writer", "frontend-design"] {
        let dir = root.join(name);
        let check =
            check_permissions(&dir).unwrap_or_else(|e| panic!("check_permissions {name}: {e}"));
        assert!(
            check.violations.is_empty(),
            "{name} produced permission violations: {:?}",
            check.violations
        );
        let verdict = audit_dir_with_permissions(&dir)
            .unwrap_or_else(|e| panic!("audit_dir_with_permissions {name}: {e}"));
        assert_eq!(verdict.decision, Decision::Allow, "{name}");
        assert!(
            verdict.findings.is_empty(),
            "{name}: {:?}",
            verdict.findings
        );
    }
}

#[test]
fn undeclared_network_upgrades_static_allow_to_warn() {
    let (_t, dir) = make_skill("static-clean", "", NET_BODY);
    let static_verdict = audit_dir(&dir).unwrap();
    assert_eq!(static_verdict.decision, Decision::Allow);
    assert!(static_verdict.findings.is_empty());

    let verdict = audit_dir_with_permissions(&dir).unwrap();
    assert_eq!(verdict.decision, Decision::Warn);
    assert_eq!(verdict.score, 40);
    assert_eq!(verdict.findings.len(), 1);
    let f = &verdict.findings[0];
    assert_eq!(f.rule_id, "perm-undeclared-network");
    assert_eq!(f.severity, Severity::High);
    assert_eq!(f.category, "permissions");
    assert_eq!(f.file, "SKILL.md");
    assert_eq!(f.line, 1);
    assert!(!f.excerpt.is_empty());
    assert!(f.excerpt.chars().count() <= 120);
    assert_eq!(verdict.scanned_files, static_verdict.scanned_files);
    assert_eq!(verdict.content_hash, static_verdict.content_hash);
}
