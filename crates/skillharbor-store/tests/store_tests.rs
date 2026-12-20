use std::sync::Arc;

use base64::Engine as _;
use serde_json::json;
use skillharbor_core::source::SourceRef;
use skillharbor_store::policy::{
    evaluate, is_approved, load_approvals, load_policy, record_approval, save_approvals,
    save_policy, trust_tier_for, ApprovalStore, PolicyConfig, PolicyDecision, PolicyInput,
    TrustConfig,
};
use skillharbor_store::sign::{
    add_trusted_key, load_trusted_keys, signing_payload, verify_base64, verify_trusted, KeyPair,
};
use skillharbor_store::{summarize, why, Event, Ledger, StoreError};

fn gh_source() -> SourceRef {
    SourceRef::GitHub {
        repo: "anthropics/skills".to_string(),
        git_ref: "main".to_string(),
        subpath: Some("docx".to_string()),
    }
}

// ---------------- ledger ----------------

#[test]
fn ledger_append_read_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = Ledger::new(dir.path().join("ledger/events.jsonl"));
    let stored = ledger
        .append(
            "install",
            "cli",
            Some("docx"),
            json!({"source": "github:anthropics/skills", "decision": "allow"}),
        )
        .unwrap();
    assert!(stored.id.contains('-'));
    assert_eq!(stored.kind, "install");
    assert_eq!(stored.actor, "cli");
    assert_eq!(stored.subject.as_deref(), Some("docx"));
    assert_eq!(stored.payload["decision"], "allow");
    assert_eq!(ledger.path(), dir.path().join("ledger/events.jsonl"));

    let all = ledger.read_all().unwrap();
    assert_eq!(all, vec![stored]);
}

#[test]
fn ledger_redacts_secrets_before_persisting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let ledger = Ledger::new(path.clone());
    let secret = "sk-abcdefghijklmnopqrstuvwxyz123456";
    let stored = ledger
        .append(
            "search",
            "agent",
            Some("leaky"),
            json!({"query": "hello", "nested": {"token": secret}, "list": [secret]}),
        )
        .unwrap();
    let stored_text = stored.payload.to_string();
    assert!(!stored_text.contains(secret));
    assert!(stored_text.contains("[REDACTED:openai-key]"));

    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(!raw.contains(secret));
    assert!(raw.contains("[REDACTED:openai-key]"));
    assert!(!raw.contains("sk-abcdef"));
}

#[test]
fn ledger_tolerates_malformed_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let ledger = Ledger::new(path.clone());
    let a = ledger
        .append("search", "cli", Some("docx"), json!({}))
        .unwrap();
    let mut raw = std::fs::read_to_string(&path).unwrap();
    raw.push_str("not json at all\n");
    raw.push('\n');
    std::fs::write(&path, raw).unwrap();
    let b = ledger
        .append("load", "mcp", Some("pdf"), json!({}))
        .unwrap();
    let all = ledger.read_all().unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].id, a.id);
    assert_eq!(all[1].id, b.id);
}

#[test]
fn ledger_for_subject_find_why_and_summarize() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = Ledger::new(dir.path().join("events.jsonl"));
    let e1 = ledger
        .append(
            "install",
            "cli",
            Some("docx"),
            json!({"source": "github:anthropics/skills", "decision": "allow"}),
        )
        .unwrap();
    let e2 = ledger
        .append(
            "audit",
            "cli",
            Some("Docx-helper"),
            json!({"verdict": "warn"}),
        )
        .unwrap();
    let e3 = ledger
        .append("search", "agent", None, json!({"query": "docx"}))
        .unwrap();

    let for_docx = ledger.for_subject("docx").unwrap();
    assert_eq!(for_docx.len(), 1);
    assert_eq!(for_docx[0].id, e1.id);

    let found = ledger.find(&e2.id).unwrap();
    assert_eq!(found.unwrap().subject.as_deref(), Some("Docx-helper"));
    assert!(ledger.find("missing").unwrap().is_none());

    let all = ledger.read_all().unwrap();
    let matched = why(&all, "DOCX");
    assert_eq!(matched.len(), 2);
    assert!(matched.iter().any(|e| e.id == e1.id));
    assert!(matched.iter().any(|e| e.id == e2.id));
    assert!(!matched.iter().any(|e| e.id == e3.id));

    let by_id = why(&all, &e3.id);
    assert_eq!(by_id.len(), 1);
    assert_eq!(by_id[0].id, e3.id);

    let summary = summarize(&e1);
    assert!(!summary.is_empty());
    assert!(summary.contains("install"));
    assert!(summary.contains("docx"));
    assert!(summary.contains("allow"));
    for e in [&e1, &e2, &e3] {
        assert!(!summarize(e).is_empty());
    }
}

#[test]
fn event_id_is_unique() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = Ledger::new(dir.path().join("events.jsonl"));
    let mut ids = std::collections::HashSet::new();
    for _ in 0..50 {
        let e = ledger.append("bench", "system", None, json!({})).unwrap();
        assert!(ids.insert(e.id));
    }
}

#[test]
fn why_sorts_by_ts_then_id() {
    let mk = |id: &str, ts: u64, subject: Option<&str>| Event {
        id: id.to_string(),
        ts,
        kind: "install".to_string(),
        actor: "cli".to_string(),
        subject: subject.map(str::to_string),
        payload: json!({}),
    };
    let events = vec![
        mk("b", 20, Some("docx")),
        mk("c", 10, Some("docx-extra")),
        mk("a", 20, Some("docx")),
        mk("z", 5, Some("other")),
    ];
    let out = why(&events, "docx");
    let ids: Vec<&str> = out.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, vec!["c", "a", "b"]);
}

// ---------------- policy ----------------

#[test]
fn policy_defaults() {
    let p = PolicyConfig::default();
    assert!(p.allowlist.is_empty());
    assert!(p.denylist.is_empty());
    assert!(p.trust.verified_publishers.is_empty());
    assert_eq!(p.trust.auto_install, vec!["verified", "private"]);
    assert!(p.require_audit);
    assert!(p.blocked_rules.is_empty());
    assert_eq!(p.approval_required, vec!["high", "medium"]);

    assert_eq!(TrustConfig::default(), p.trust);
}

#[test]
fn policy_load_save_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    assert_eq!(load_policy(&path).unwrap(), PolicyConfig::default());

    let mut p = PolicyConfig::default();
    p.denylist.push("bad-skill".to_string());
    p.trust.verified_publishers.push("anthropic".to_string());
    p.require_audit = false;
    save_policy(&path, &p).unwrap();
    assert_eq!(load_policy(&path).unwrap(), p);

    std::fs::write(&path, "   \n").unwrap();
    assert_eq!(load_policy(&path).unwrap(), PolicyConfig::default());
}

fn input(skill: &str, tier: &str) -> PolicyInput {
    PolicyInput {
        skill: skill.to_string(),
        trust_tier: tier.to_string(),
        ..Default::default()
    }
}

#[test]
fn evaluate_denylist() {
    let mut p = PolicyConfig::default();
    p.denylist.push("evil".to_string());
    let mut i = input("evil", "private");
    i.audit_decision = Some("allow".to_string());
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::Deny {
            reason: "denylist".to_string()
        }
    );
    assert_eq!(d.as_str(), "deny");
    assert_eq!(d.reason(), "denylist");
}

#[test]
fn evaluate_blocked_rule() {
    let mut p = PolicyConfig::default();
    p.blocked_rules.push("SKILL-EXFIL-001".to_string());
    let mut i = input("docx", "verified");
    i.audit_decision = Some("allow".to_string());
    i.rule_ids = vec!["SKILL-EXFIL-001".to_string()];
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::Deny {
            reason: "blocked rule SKILL-EXFIL-001".to_string()
        }
    );
}

#[test]
fn evaluate_audit_deny() {
    let p = PolicyConfig::default();
    let mut i = input("docx", "verified");
    i.audit_decision = Some("deny".to_string());
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::Deny {
            reason: "audit verdict: deny".to_string()
        }
    );
}

#[test]
fn evaluate_not_in_allowlist() {
    let mut p = PolicyConfig::default();
    p.allowlist.push("approved-skill".to_string());
    let mut i = input("docx", "community");
    i.audit_decision = Some("allow".to_string());
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::RequireApproval {
            reason: "not in allowlist".to_string()
        }
    );
    assert_eq!(d.as_str(), "require_approval");
}

#[test]
fn evaluate_audit_required() {
    let p = PolicyConfig::default();
    let i = input("docx", "verified");
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::RequireApproval {
            reason: "audit required".to_string()
        }
    );
}

#[test]
fn evaluate_auto_install_tier_allows() {
    let p = PolicyConfig::default();
    let mut i = input("docx", "verified");
    i.audit_decision = Some("allow".to_string());
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::Allow {
            reason: "trusted tier: verified".to_string()
        }
    );
    assert_eq!(d.as_str(), "allow");
    assert_eq!(d.reason(), "trusted tier: verified");
}

#[test]
fn evaluate_warn_requires_approval() {
    let p = PolicyConfig::default();
    let mut i = input("docx", "community");
    i.audit_decision = Some("warn".to_string());
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::RequireApproval {
            reason: "requires approval: warn".to_string()
        }
    );
}

#[test]
fn evaluate_high_severity_requires_approval() {
    let mut p = PolicyConfig::default();
    p.trust.auto_install = vec![];
    let mut i = input("docx", "community");
    i.audit_decision = Some("allow".to_string());
    i.finding_severities = vec!["low".to_string(), "High".to_string()];
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::RequireApproval {
            reason: "requires approval: high".to_string()
        }
    );
}

#[test]
fn evaluate_community_tier_requires_approval() {
    let p = PolicyConfig::default();
    let mut i = input("docx", "community");
    i.audit_decision = Some("allow".to_string());
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::RequireApproval {
            reason: "untrusted source: community".to_string()
        }
    );
}

#[test]
fn evaluate_private_tier_auto_allows() {
    let p = PolicyConfig::default();
    let mut i = input("internal-tool", "private");
    i.audit_decision = Some("allow".to_string());
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::Allow {
            reason: "trusted tier: private".to_string()
        }
    );
}

#[test]
fn evaluate_empty_tier_defaults_to_community() {
    let p = PolicyConfig::default();
    let mut i = input("docx", "");
    i.audit_decision = Some("allow".to_string());
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::RequireApproval {
            reason: "untrusted source: community".to_string()
        }
    );
}

#[test]
fn evaluate_allowlisted_skill_allows() {
    let mut p = PolicyConfig::default();
    p.allowlist.push("docx".to_string());
    let mut i = input("docx", "community");
    i.audit_decision = Some("allow".to_string());
    let d = evaluate(&p, &i);
    assert_eq!(
        d,
        PolicyDecision::Allow {
            reason: "trusted tier: community".to_string()
        }
    );
}

#[test]
fn trust_tier_resolution() {
    let mut p = PolicyConfig::default();
    p.trust.verified_publishers.push("anthropic".to_string());
    assert_eq!(trust_tier_for(&p, Some("anthropic"), None), "verified");
    assert_eq!(trust_tier_for(&p, Some("random"), None), "community");
    assert_eq!(trust_tier_for(&p, None, Some("private")), "private");
    assert_eq!(trust_tier_for(&p, None, Some("verified")), "verified");
    assert_eq!(
        trust_tier_for(&p, Some("anthropic"), Some("private")),
        "private"
    );
    assert_eq!(trust_tier_for(&p, None, None), "community");
}

#[test]
fn policy_decision_serde() {
    let d = PolicyDecision::RequireApproval {
        reason: "x".to_string(),
    };
    let v = serde_json::to_value(&d).unwrap();
    assert_eq!(v["decision"], "require_approval");
    assert_eq!(v["reason"], "x");
    let back: PolicyDecision = serde_json::from_value(v).unwrap();
    assert_eq!(back, d);
}

// ---------------- approvals ----------------

#[test]
fn approvals_record_and_check() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("approvals.json");

    assert!(!is_approved(&path, "docx", "hash1").unwrap());
    let approval = record_approval(&path, "docx", "hash1", "user").unwrap();
    assert_eq!(approval.skill, "docx");
    assert_eq!(approval.content_hash, "hash1");
    assert_eq!(approval.approver, "user");
    assert!(approval.approved_at > 0);

    assert!(is_approved(&path, "docx", "hash1").unwrap());
    assert!(!is_approved(&path, "docx", "hash2").unwrap());
    assert!(!is_approved(&path, "other", "hash1").unwrap());

    record_approval(&path, "other", "hash2", "user2").unwrap();
    assert!(is_approved(&path, "other", "hash2").unwrap());
    assert!(is_approved(&path, "docx", "hash1").unwrap());
}

#[test]
fn approvals_save_load_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/approvals.json");
    assert_eq!(load_approvals(&path).unwrap(), ApprovalStore::default());

    record_approval(&path, "docx", "abc", "alice").unwrap();
    let store = load_approvals(&path).unwrap();
    assert_eq!(store.approvals.len(), 1);
    save_approvals(&path, &store).unwrap();
    assert_eq!(load_approvals(&path).unwrap(), store);

    let empty = ApprovalStore::default();
    save_approvals(&path, &empty).unwrap();
    assert!(load_approvals(&path).unwrap().approvals.is_empty());
}

// ---------------- signing ----------------

#[test]
fn sign_and_verify_payload() {
    let kp = KeyPair::generate();
    let source = gh_source();
    let payload = signing_payload("docx", "hash-abc", &source);
    assert!(payload.starts_with("skillharbor-skill-v1\ndocx\nhash-abc\n"));
    assert!(payload.contains("github:anthropics/skills@main:docx"));

    let sig = kp.sign_base64(&payload);
    assert!(verify_base64(&kp.public_base64(), &payload, &sig));
}

#[test]
fn verify_fails_on_tampered_content_hash() {
    let kp = KeyPair::generate();
    let source = gh_source();
    let sig = kp.sign_base64(&signing_payload("docx", "hash-abc", &source));
    let payload = signing_payload("docx", "hash-TAMPERED", &source);
    assert!(!verify_base64(&kp.public_base64(), &payload, &sig));
}

#[test]
fn verify_fails_with_wrong_public_key() {
    let kp1 = KeyPair::generate();
    let kp2 = KeyPair::generate();
    let source = gh_source();
    let payload = signing_payload("docx", "hash-abc", &source);
    let sig = kp1.sign_base64(&payload);
    assert!(verify_base64(&kp1.public_base64(), &payload, &sig));
    assert!(!verify_base64(&kp2.public_base64(), &payload, &sig));
    assert_ne!(kp1.public_base64(), kp2.public_base64());
}

#[test]
fn verify_base64_rejects_garbage() {
    let kp = KeyPair::generate();
    let payload = signing_payload("docx", "hash-abc", &gh_source());
    let sig = kp.sign_base64(&payload);
    assert!(!verify_base64("not-base64!!", &payload, &sig));
    assert!(!verify_base64(
        &kp.public_base64(),
        &payload,
        "not-base64!!"
    ));
    assert!(!verify_base64("AAAA", &payload, &sig));
}

#[test]
fn trusted_key_add_and_verify() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trusted_keys.json");
    let kp = KeyPair::generate();
    add_trusted_key(&path, "alice", &kp.public_base64()).unwrap();

    let keys = load_trusted_keys(&path).unwrap();
    assert_eq!(keys.keys.len(), 1);
    assert_eq!(keys.keys[0].name, "alice");
    assert_eq!(keys.keys[0].public_key, kp.public_base64());
    assert!(keys.keys[0].added_at > 0);

    let source = gh_source();
    let payload = signing_payload("docx", "hash-abc", &source);
    let sig = kp.sign_base64(&payload);
    let signer = verify_trusted(&keys, "docx", "hash-abc", &source, &sig);
    assert_eq!(signer.as_deref(), Some("alice"));

    assert!(verify_trusted(&keys, "docx", "other-hash", &source, &sig).is_none());

    let other = KeyPair::generate();
    let other_sig = other.sign_base64(&payload);
    assert!(verify_trusted(&keys, "docx", "hash-abc", &source, &other_sig).is_none());
}

#[test]
fn trusted_key_rejects_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trusted_keys.json");
    let kp = KeyPair::generate();
    add_trusted_key(&path, "alice", &kp.public_base64()).unwrap();
    let err = add_trusted_key(&path, "alice-again", &kp.public_base64()).unwrap_err();
    assert!(matches!(err, StoreError::InvalidInput(_)));
    assert_eq!(load_trusted_keys(&path).unwrap().keys.len(), 1);
}

#[test]
fn trusted_key_rejects_invalid_base64() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trusted_keys.json");
    let err = add_trusted_key(&path, "bob", "!!!not base64!!!").unwrap_err();
    assert!(matches!(err, StoreError::InvalidInput(_)));

    let short = base64::engine::general_purpose::STANDARD.encode([1u8; 16]);
    let err = add_trusted_key(&path, "bob", &short).unwrap_err();
    assert!(matches!(err, StoreError::InvalidInput(_)));
    assert!(load_trusted_keys(&path).unwrap().keys.is_empty());
}

#[test]
fn keypair_secret_roundtrip() {
    let kp = KeyPair::generate();
    let restored = KeyPair::from_secret_base64(&kp.secret_base64()).unwrap();
    assert_eq!(restored.public_base64(), kp.public_base64());

    let payload = signing_payload("docx", "hash-abc", &gh_source());
    let sig = restored.sign_base64(&payload);
    assert!(verify_base64(&kp.public_base64(), &payload, &sig));

    assert!(matches!(
        KeyPair::from_secret_base64("nope!!"),
        Err(StoreError::InvalidInput(_))
    ));
}

// ---------------- concurrency ----------------

#[test]
fn ledger_concurrent_appends() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = Arc::new(Ledger::new(dir.path().join("ledger/events.jsonl")));
    let mut handles = Vec::new();
    for t in 0..8 {
        let l = Arc::clone(&ledger);
        handles.push(std::thread::spawn(move || {
            for i in 0..25 {
                l.append("bench", "agent", Some("docx"), json!({"thread": t, "i": i}))
                    .unwrap();
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let events = ledger.read_all().unwrap();
    assert_eq!(events.len(), 200);
    let unique: std::collections::HashSet<&str> = events.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(unique.len(), 200);
    assert_eq!(ledger.for_subject("docx").unwrap().len(), 200);
}
