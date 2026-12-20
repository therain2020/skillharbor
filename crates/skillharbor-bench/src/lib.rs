//! Benchmark harness for skillharbor routing: Hit@k, recall, latency, token budget.

use std::collections::HashSet;
use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use skillharbor_index::{build_index, route, RouteOptions};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvalTask {
    pub query: String,
    #[serde(default)]
    pub expected: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BenchOptions {
    pub k: usize,
    pub token_budget: usize,
    pub use_dense: bool,
    pub use_rerank: bool,
}

impl Default for BenchOptions {
    fn default() -> Self {
        Self {
            k: 3,
            token_budget: 300,
            use_dense: false,
            use_rerank: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TaskResult {
    pub query: String,
    pub expected: Vec<String>,
    pub got: Vec<String>,
    pub hit1: bool,
    pub hitk: bool,
    pub recall: f64,
    pub tokens: usize,
    pub latency_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct BenchReport {
    pub tasks: usize,
    pub k: usize,
    pub token_budget: usize,
    pub strategy: String,
    pub hit1: f64,
    pub hitk: f64,
    pub recall: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub mean_tokens: f64,
    #[serde(default)]
    pub build_ms: Option<f64>,
    pub per_task: Vec<TaskResult>,
}

#[derive(Debug, thiserror::Error)]
pub enum BenchError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("index error: {0}")]
    Index(String),

    #[error("{0}")]
    Empty(String),
}

pub fn load_tasks(path: &Path) -> Result<Vec<EvalTask>, BenchError> {
    let text = std::fs::read_to_string(path)?;
    let mut tasks = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        tasks.push(serde_json::from_str::<EvalTask>(line)?);
    }
    Ok(tasks)
}

/// Nearest-rank percentile over an ascending slice; returns 0.0 when empty.
pub fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p / 100.0 * sorted.len() as f64).ceil();
    let idx = if rank < 1.0 {
        0
    } else {
        (rank as usize).min(sorted.len()) - 1
    };
    sorted[idx]
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

pub fn run_route_bench(
    index_dir: &Path,
    tasks: &[EvalTask],
    opts: &BenchOptions,
) -> Result<BenchReport, BenchError> {
    let route_opts = RouteOptions {
        k: opts.k,
        token_budget: opts.token_budget,
        use_dense: opts.use_dense,
        use_rerank: opts.use_rerank,
    };
    let mut per_task = Vec::with_capacity(tasks.len());
    let mut strategy = String::new();
    for task in tasks {
        let start = Instant::now();
        let result = route(index_dir, &task.query, &route_opts)
            .map_err(|e| BenchError::Index(e.to_string()))?;
        let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
        let got: Vec<String> = result.skills.iter().map(|s| s.name.clone()).collect();
        let expected_set: HashSet<&str> = task.expected.iter().map(String::as_str).collect();
        let got_set: HashSet<&str> = got.iter().map(String::as_str).collect();
        let hit1 = got
            .first()
            .is_some_and(|name| expected_set.contains(name.as_str()));
        let hitk = expected_set.iter().any(|e| got_set.contains(e));
        let recall = if expected_set.is_empty() {
            0.0
        } else {
            let hits = expected_set.iter().filter(|e| got_set.contains(*e)).count();
            hits as f64 / expected_set.len() as f64
        };
        strategy = result.strategy;
        per_task.push(TaskResult {
            query: task.query.clone(),
            expected: task.expected.clone(),
            got,
            hit1,
            hitk,
            recall,
            tokens: result.estimated_tokens,
            latency_ms,
        });
    }

    let hit1 = mean(
        &per_task
            .iter()
            .map(|t| if t.hit1 { 1.0 } else { 0.0 })
            .collect::<Vec<_>>(),
    );
    let hitk = mean(
        &per_task
            .iter()
            .map(|t| if t.hitk { 1.0 } else { 0.0 })
            .collect::<Vec<_>>(),
    );
    let recall = mean(&per_task.iter().map(|t| t.recall).collect::<Vec<_>>());
    let mean_tokens = mean(&per_task.iter().map(|t| t.tokens as f64).collect::<Vec<_>>());
    let mut latencies: Vec<f64> = per_task.iter().map(|t| t.latency_ms).collect();
    latencies.sort_by(f64::total_cmp);

    Ok(BenchReport {
        tasks: per_task.len(),
        k: opts.k,
        token_budget: opts.token_budget,
        strategy,
        hit1,
        hitk,
        recall,
        p50_ms: percentile(&latencies, 50.0),
        p95_ms: percentile(&latencies, 95.0),
        mean_tokens,
        build_ms: None,
        per_task,
    })
}

struct SyntheticTopic {
    phrase: &'static str,
    description: &'static str,
    triggers: [&'static str; 2],
}

const SYNTHETIC_TOPICS: [SyntheticTopic; 8] = [
    SyntheticTopic {
        phrase: "invoice pdf",
        description: "Extract totals, line items and vendor details from invoice PDF files.",
        triggers: ["invoice", "pdf"],
    },
    SyntheticTopic {
        phrase: "git changelog",
        description: "Draft release notes and changelog entries from git commit history.",
        triggers: ["changelog", "git"],
    },
    SyntheticTopic {
        phrase: "word document",
        description: "Create and format Word document reports with headings and tables.",
        triggers: ["word", "document"],
    },
    SyntheticTopic {
        phrase: "sql migration",
        description: "Write and review SQL schema migrations with rollback scripts.",
        triggers: ["sql", "migration"],
    },
    SyntheticTopic {
        phrase: "kubernetes deploy",
        description: "Deploy and roll up Kubernetes workloads with manifests and health checks.",
        triggers: ["kubernetes", "deploy"],
    },
    SyntheticTopic {
        phrase: "email digest",
        description: "Summarize incoming email threads into a daily digest.",
        triggers: ["email", "digest"],
    },
    SyntheticTopic {
        phrase: "csv analysis",
        description: "Analyze CSV spreadsheets and produce summary statistics.",
        triggers: ["csv", "analysis"],
    },
    SyntheticTopic {
        phrase: "image resize",
        description: "Resize and compress images into web-ready variants.",
        triggers: ["image", "resize"],
    },
];

fn synthetic_name(index: usize) -> String {
    format!("synth-{index:04}")
}

pub fn generate_synthetic_skills(dest_root: &Path, n: usize) -> Result<usize, BenchError> {
    std::fs::create_dir_all(dest_root)?;
    for i in 0..n {
        let name = synthetic_name(i);
        let topic = &SYNTHETIC_TOPICS[i % SYNTHETIC_TOPICS.len()];
        let dir = dest_root.join(&name);
        std::fs::create_dir_all(&dir)?;
        let description = format!(
            "{} Variant v{i} for {} workflows with batch b{i}.",
            topic.description, topic.phrase
        );
        let content = format!(
            "---\nname: {name}\ndescription: \"{description}\"\nversion: \"0.1.0\"\nlicense: \"MIT\"\ntriggers:\n  - \"{}\"\n  - \"{}\"\n  - \"v{i}\"\npermissions:\n  network: false\n  exec: []\n  fs: []\n---\n\n# {name}\n\nSynthetic skill for {} (variant v{i}).\n",
            topic.triggers[0], topic.triggers[1], topic.phrase
        );
        std::fs::write(dir.join("SKILL.md"), content)?;
    }
    Ok(n)
}

fn synthetic_tasks(n: usize) -> Vec<EvalTask> {
    (0..n.min(40))
        .map(|i| {
            let topic = &SYNTHETIC_TOPICS[i % SYNTHETIC_TOPICS.len()];
            EvalTask {
                query: format!("help me with {} v{i}", topic.phrase),
                expected: vec![synthetic_name(i)],
                notes: None,
            }
        })
        .collect()
}

pub fn run_synthetic_bench(
    work_dir: &Path,
    index_dir: &Path,
    n: usize,
    opts: &BenchOptions,
) -> Result<BenchReport, BenchError> {
    if n == 0 {
        return Err(BenchError::Empty("synthetic bench requires n > 0".into()));
    }
    let library = work_dir.join("library");
    generate_synthetic_skills(&library, n)?;
    let start = Instant::now();
    build_index(&library, index_dir).map_err(|e| BenchError::Index(e.to_string()))?;
    let build_ms = start.elapsed().as_secs_f64() * 1000.0;
    let tasks = synthetic_tasks(n);
    let mut report = run_route_bench(index_dir, &tasks, opts)?;
    report.build_ms = Some(build_ms);
    Ok(report)
}
