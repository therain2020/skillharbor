use std::fs;
use std::path::Path;

use skillharbor_audit::llm::{
    audit_dir_with_llm, merge_verdicts, parse_llm_response, LlmAuditor, LlmVerdict,
};
use skillharbor_audit::{Decision, Finding, Severity, Verdict};
use skillharbor_core::hash::{hash_directory, sha256_hex};

fn base_verdict(decision: Decision) -> Verdict {
    let findings = if decision == Decision::Deny {
        vec![Finding {
            rule_id: "static-critical".to_string(),
            severity: Severity::Critical,
            category: "destructive".to_string(),
            file: "SKILL.md".to_string(),
            line: 3,
            excerpt: "rm -rf /".to_string(),
            message: "Destructive command.".to_string(),
        }]
    } else {
        Vec::new()
    };
    Verdict {
        decision,
        score: if findings.is_empty() { 0 } else { 100 },
        findings,
        scanned_files: 1,
        content_hash: "sha256:abc".to_string(),
    }
}

fn llm_verdict(risk: &str, confidence: f32, reasons: &[&str]) -> LlmVerdict {
    LlmVerdict {
        risk: risk.to_string(),
        confidence,
        reasons: reasons.iter().map(|r| r.to_string()).collect(),
        categories: vec!["prompt-injection".to_string()],
    }
}

#[test]
fn parse_plain_json() {
    let v = parse_llm_response(
        r#"{"risk":"DENY","confidence":1.5,"reasons":["bad"],"categories":["injection"]}"#,
    )
    .unwrap();
    assert_eq!(v.risk, "deny");
    assert_eq!(v.confidence, 1.0);
    assert_eq!(v.reasons, vec!["bad".to_string()]);
    assert_eq!(v.categories, vec!["injection".to_string()]);
}

#[test]
fn parse_fenced_json() {
    let raw =
        "```json\n{\"risk\":\"Allow\",\"confidence\":0.2,\"reasons\":[],\"categories\":[]}\n```";
    let v = parse_llm_response(raw).unwrap();
    assert_eq!(v.risk, "allow");
    assert_eq!(v.confidence, 0.2);
    assert!(v.reasons.is_empty());
}

#[test]
fn parse_prose_around_json_and_clamps_low() {
    let raw = "Here is my verdict:\n{\"risk\":\"WARN\",\"confidence\":-0.5,\"reasons\":[\"x\"],\"categories\":[\"y\"]}\nThanks!";
    let v = parse_llm_response(raw).unwrap();
    assert_eq!(v.risk, "warn");
    assert_eq!(v.confidence, 0.0);
    assert_eq!(v.reasons, vec!["x".to_string()]);
}

#[test]
fn parse_invalid_errors() {
    assert!(parse_llm_response("no json here").is_err());
    assert!(parse_llm_response(r#"{"risk":"maybe","confidence":0.5}"#).is_err());
    assert!(parse_llm_response(r#"{"risk":"deny","confidence":0.5"#).is_err());
}

#[test]
fn merge_llm_deny_escalates_allow_to_deny() {
    let static_verdict = base_verdict(Decision::Allow);
    let llm = llm_verdict("deny", 0.9, &["steals ssh keys", "hides actions"]);
    let merged = merge_verdicts(static_verdict, Some(&llm));
    assert_eq!(merged.decision, Decision::Deny);
    assert_eq!(merged.score, 40);
    assert_eq!(merged.findings.len(), 1);
    let f = &merged.findings[0];
    assert_eq!(f.rule_id, "llm-audit");
    assert_eq!(f.severity, Severity::High);
    assert_eq!(f.category, "llm");
    assert_eq!(f.file, "SKILL.md");
    assert_eq!(f.line, 1);
    assert_eq!(f.excerpt, "steals ssh keys");
    assert_eq!(f.message, "steals ssh keys; hides actions");
}

#[test]
fn merge_llm_warn_high_confidence_escalates_to_warn() {
    let static_verdict = base_verdict(Decision::Allow);
    let llm = llm_verdict("warn", 0.9, &["suspicious instructions"]);
    let merged = merge_verdicts(static_verdict, Some(&llm));
    assert_eq!(merged.decision, Decision::Warn);
    assert_eq!(merged.score, 15);
    assert_eq!(merged.findings.len(), 1);
    assert_eq!(merged.findings[0].severity, Severity::Medium);
    assert_eq!(merged.findings[0].category, "llm");
    assert_eq!(merged.findings[0].excerpt, "suspicious instructions");
}

#[test]
fn merge_llm_low_confidence_warn_no_change() {
    let static_verdict = base_verdict(Decision::Allow);
    let expected = static_verdict.clone();
    let llm = llm_verdict("warn", 0.3, &["unsure"]);
    assert_eq!(merge_verdicts(static_verdict, Some(&llm)), expected);
}

#[test]
fn merge_llm_allow_no_change() {
    let static_verdict = base_verdict(Decision::Allow);
    let expected = static_verdict.clone();
    let llm = llm_verdict("allow", 0.99, &[]);
    assert_eq!(merge_verdicts(static_verdict, Some(&llm)), expected);
}

#[test]
fn merge_none_no_change() {
    let static_verdict = base_verdict(Decision::Allow);
    let expected = static_verdict.clone();
    assert_eq!(merge_verdicts(static_verdict, None), expected);
}

#[test]
fn merge_llm_cannot_downgrade_static_deny() {
    let static_verdict = base_verdict(Decision::Deny);
    let expected = static_verdict.clone();
    let allow = llm_verdict("allow", 0.99, &[]);
    assert_eq!(
        merge_verdicts(static_verdict.clone(), Some(&allow)),
        expected
    );
    let deny = llm_verdict("deny", 0.99, &["evil"]);
    assert_eq!(merge_verdicts(static_verdict, Some(&deny)), expected);
}

#[test]
fn auditor_from_env_none_when_unset() {
    std::env::remove_var("HARBOR_LLM_AUDIT_URL");
    std::env::remove_var("HARBOR_LLM_AUDIT_MODEL");
    std::env::remove_var("HARBOR_LLM_AUDIT_KEY");
    std::env::remove_var("HARBOR_LLM_AUDIT_MAX_CHARS");
    assert!(LlmAuditor::from_env().is_none());

    std::env::set_var("HARBOR_LLM_AUDIT_URL", "   ");
    assert!(LlmAuditor::from_env().is_none());
    std::env::remove_var("HARBOR_LLM_AUDIT_URL");
}

#[test]
fn audit_dir_with_llm_falls_back_when_unreachable() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/benign/docx");
    let llm = LlmAuditor::new(
        "http://127.0.0.1:9/v1/chat/completions".to_string(),
        "gpt-4o-mini".to_string(),
        None,
    )
    .with_max_chars(2000);
    let (verdict, llm_verdict) = audit_dir_with_llm(&dir, &llm, None).unwrap();
    assert!(llm_verdict.is_none());
    assert_eq!(verdict.decision, Decision::Allow);
    assert!(verdict.findings.is_empty());
}

#[test]
fn audit_uses_cache_without_network() {
    let tmp = tempfile::tempdir().unwrap();
    let skill = tmp.path().join("skill");
    fs::create_dir_all(&skill).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: cache-demo\ndescription: Cache hit demo.\n---\n\nDo a harmless thing.\n",
    )
    .unwrap();

    let cache = tmp.path().join("cache");
    fs::create_dir_all(&cache).unwrap();
    let hash = hash_directory(&skill).unwrap();
    let key = sha256_hex(format!("gpt-4o-mini\0{hash}").as_bytes());
    let cached = llm_verdict("DENY", 0.95, &["cached reason"]);
    fs::write(
        cache.join(format!("{key}.json")),
        serde_json::to_string(&cached).unwrap(),
    )
    .unwrap();

    let llm = LlmAuditor::new(
        "http://127.0.0.1:9/v1/chat/completions".to_string(),
        "gpt-4o-mini".to_string(),
        None,
    );
    let verdict = llm.audit(&skill, Some(&cache)).unwrap();
    assert_eq!(verdict.risk, "deny");
    assert_eq!(verdict.reasons, vec!["cached reason".to_string()]);

    let (merged, llm_verdict) = audit_dir_with_llm(&skill, &llm, Some(&cache)).unwrap();
    assert!(llm_verdict.is_some());
    assert_eq!(merged.decision, Decision::Deny);
}
