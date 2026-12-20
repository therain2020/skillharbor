use std::path::Path;
use std::time::Instant;

use skillharbor_bench::{
    generate_synthetic_skills, load_tasks, percentile, run_route_bench, run_synthetic_bench,
    BenchError, BenchOptions, EvalTask,
};
use skillharbor_core::manifest::SkillManifest;
use skillharbor_index::build_index;
use tempfile::tempdir;

fn write_skill(root: &Path, name: &str, description: &str, triggers: &[&str], body: &str) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let mut content = String::new();
    content.push_str("---\n");
    content.push_str(&format!("name: {name}\n"));
    content.push_str(&format!(
        "description: \"{}\"\n",
        description.replace('"', "'")
    ));
    content.push_str("triggers:\n");
    for trigger in triggers {
        content.push_str(&format!("  - \"{trigger}\"\n"));
    }
    content.push_str("---\n\n");
    content.push_str(body);
    content.push('\n');
    std::fs::write(dir.join("SKILL.md"), content).unwrap();
}

fn build_sample_index(root: &Path) -> std::path::PathBuf {
    let skills = root.join("skills");
    write_skill(
        &skills,
        "invoice-tool",
        "Extract totals, line items and billing data from invoice PDF documents.",
        &["invoice", "billing", "pdf"],
        "Parse invoice pdf files and verify totals and billing dates.",
    );
    write_skill(
        &skills,
        "changelog-tool",
        "Draft release notes and changelog entries from git commit history.",
        &["changelog", "git", "release"],
        "Use git log to write changelog and release notes.",
    );
    write_skill(
        &skills,
        "docx-tool",
        "Create and format Word document reports with headings and tables.",
        &["word", "document", "docx"],
        "Write Word document reports with styles.",
    );
    write_skill(
        &skills,
        "sql-tool",
        "Write and review SQL schema migrations with rollback scripts.",
        &["sql", "migration", "schema"],
        "SQL migration guidance with rollback steps.",
    );
    write_skill(
        &skills,
        "k8s-tool",
        "Deploy and roll up Kubernetes workloads with manifests.",
        &["kubernetes", "deploy", "k8s"],
        "Kubernetes deploy checklist for cluster workloads.",
    );
    write_skill(
        &skills,
        "email-tool",
        "Summarize incoming email threads into a daily digest.",
        &["email", "digest", "inbox"],
        "Email digest routine for inbox threads.",
    );
    write_skill(
        &skills,
        "csv-tool",
        "Analyze CSV spreadsheets and produce summary statistics.",
        &["csv", "analysis", "statistics"],
        "CSV analysis steps and summary statistics.",
    );
    write_skill(
        &skills,
        "image-tool",
        "Resize and compress images into web-ready variants.",
        &["image", "resize", "compress"],
        "Image resize and compression pipeline.",
    );
    let index_dir = root.join("index");
    build_index(&skills, &index_dir).unwrap();
    index_dir
}

#[test]
fn load_tasks_parses_jsonl_and_rejects_malformed() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("tasks.jsonl");
    let content = concat!(
        "{\"query\": \"extract invoice totals\", \"expected\": [\"invoice-tool\"]}\n",
        "\n",
        "   \n",
        "{\"query\": \"task without expected\"}\n",
        "{\"query\": \"annotated\", \"expected\": [\"a\", \"b\"], \"notes\": \"checked\"}\n",
    );
    std::fs::write(&path, content).unwrap();
    let tasks = load_tasks(&path).unwrap();
    assert_eq!(tasks.len(), 3);
    assert_eq!(tasks[0].query, "extract invoice totals");
    assert_eq!(tasks[0].expected, vec!["invoice-tool".to_string()]);
    assert_eq!(tasks[0].notes, None);
    assert_eq!(tasks[1].query, "task without expected");
    assert!(tasks[1].expected.is_empty());
    assert_eq!(tasks[2].notes.as_deref(), Some("checked"));

    let bad = tmp.path().join("bad.jsonl");
    std::fs::write(
        &bad,
        "{\"query\": \"ok\", \"expected\": []}\n{not valid json}\n",
    )
    .unwrap();
    let err = load_tasks(&bad).unwrap_err();
    assert!(matches!(err, BenchError::Json(_)));

    let missing = load_tasks(&tmp.path().join("missing.jsonl")).unwrap_err();
    assert!(matches!(missing, BenchError::Io(_)));
}

#[test]
fn route_bench_measures_matching_tasks() {
    let tmp = tempdir().unwrap();
    let index_dir = build_sample_index(tmp.path());
    let tasks = vec![
        EvalTask {
            query: "extract invoice totals from billing pdf".into(),
            expected: vec!["invoice-tool".into()],
            notes: None,
        },
        EvalTask {
            query: "draft changelog from git commit history".into(),
            expected: vec!["changelog-tool".into()],
            notes: None,
        },
        EvalTask {
            query: "write sql schema migration".into(),
            expected: vec!["sql-tool".into()],
            notes: None,
        },
        EvalTask {
            query: "deploy kubernetes workloads manifests".into(),
            expected: vec!["k8s-tool".into()],
            notes: None,
        },
        EvalTask {
            query: "resize and compress images".into(),
            expected: vec!["image-tool".into()],
            notes: None,
        },
    ];
    let opts = BenchOptions {
        k: 3,
        token_budget: 300,
        use_dense: false,
        use_rerank: true,
    };
    let report = run_route_bench(&index_dir, &tasks, &opts).unwrap();
    assert_eq!(report.tasks, 5);
    assert_eq!(report.k, 3);
    assert_eq!(report.token_budget, 300);
    assert!(report.hit1 >= 0.8, "hit1 = {}", report.hit1);
    assert!(report.hitk >= 0.9, "hitk = {}", report.hitk);
    assert!(report.recall > 0.8, "recall = {}", report.recall);
    assert!(
        report.mean_tokens <= 300.0,
        "mean_tokens = {}",
        report.mean_tokens
    );
    assert_eq!(report.per_task.len(), 5);
    assert!(report.build_ms.is_none());
    assert!(!report.strategy.is_empty());
    assert!(report.strategy.contains("rerank"));
    for result in &report.per_task {
        assert!(
            !result.got.is_empty(),
            "no skills routed for {}",
            result.query
        );
        assert!(result.latency_ms >= 0.0);
    }
}

#[test]
fn empty_expected_never_hits() {
    let tmp = tempdir().unwrap();
    let index_dir = build_sample_index(tmp.path());
    let tasks = vec![
        EvalTask {
            query: "invoice billing pdf".into(),
            expected: vec![],
            notes: None,
        },
        EvalTask {
            query: "invoice billing pdf".into(),
            expected: vec!["missing-skill".into()],
            notes: None,
        },
    ];
    let report = run_route_bench(&index_dir, &tasks, &BenchOptions::default()).unwrap();
    let empty = &report.per_task[0];
    assert!(!empty.hit1);
    assert!(!empty.hitk);
    assert_eq!(empty.recall, 0.0);
    let missing = &report.per_task[1];
    assert!(!missing.hit1);
    assert!(!missing.hitk);
    assert_eq!(missing.recall, 0.0);
    assert!(report.hit1 == 0.0 && report.hitk == 0.0 && report.recall == 0.0);
}

#[test]
fn percentile_uses_nearest_rank() {
    let sorted = [1.0, 2.0, 3.0, 4.0, 5.0];
    assert_eq!(percentile(&sorted, 50.0), 3.0);
    assert_eq!(percentile(&sorted, 95.0), 5.0);
    assert_eq!(percentile(&[], 50.0), 0.0);
    assert_eq!(percentile(&[7.0], 95.0), 7.0);
}

#[test]
fn generate_synthetic_skills_creates_valid_manifests() {
    let tmp = tempdir().unwrap();
    let dest = tmp.path().join("library");
    let count = generate_synthetic_skills(&dest, 5).unwrap();
    assert_eq!(count, 5);
    for i in 0..5 {
        let name = format!("synth-{i:04}");
        let dir = dest.join(&name);
        let text = std::fs::read_to_string(dir.join("SKILL.md")).unwrap();
        let manifest = SkillManifest::parse_str(&text).unwrap();
        assert_eq!(manifest.name, name);
        assert!(!manifest.description.is_empty());
        assert!(manifest.triggers.len() <= 3);
        assert!(SkillManifest::from_path(&dir).is_ok());
    }
}

#[test]
fn synthetic_bench_is_accurate_and_fast() {
    let tmp = tempdir().unwrap();
    let work = tmp.path().join("work");
    let index_dir = tmp.path().join("index");
    let start = Instant::now();
    let report = run_synthetic_bench(&work, &index_dir, 60, &BenchOptions::default()).unwrap();
    let elapsed = start.elapsed();
    assert!(report.tasks > 0);
    assert_eq!(report.tasks, report.per_task.len());
    assert!(report.build_ms.is_some());
    assert!(report.hitk >= 0.8, "hitk = {}", report.hitk);
    assert!(
        elapsed.as_secs_f64() < 20.0,
        "synthetic bench took {elapsed:?}"
    );
    eprintln!(
        "synthetic n=60: tasks={} hit1={:.3} hitk={:.3} recall={:.3} p50={:.2}ms p95={:.2}ms build={:.1}ms elapsed={:?}",
        report.tasks,
        report.hit1,
        report.hitk,
        report.recall,
        report.p50_ms,
        report.p95_ms,
        report.build_ms.unwrap(),
        elapsed
    );
}
