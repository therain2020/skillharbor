use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::embed::{dense_ranked_names, rrf_fuse};
use crate::index::{open_index, DocRecord, Fields};
use crate::rerank::{rerank_scores, tokenize};
use crate::search::{bm25_ranked, doc_by_name, rerank_text, DENSE_TOP, RRF_K};
use crate::IndexError;

const CANDIDATE_LIMIT: usize = 50;
const MMR_LAMBDA: f32 = 0.7;
const DUPLICATE_THRESHOLD: f32 = 0.90;
const EXPANSION_MIN_SCORE: f32 = 0.2;
const EXPANSION_SCORE_DECAY: f32 = 0.5;

#[derive(Debug, Clone)]
pub struct RouteOptions {
    pub k: usize,
    pub token_budget: usize,
    pub use_dense: bool,
    pub use_rerank: bool,
}

impl Default for RouteOptions {
    fn default() -> Self {
        Self {
            k: 3,
            token_budget: 300,
            use_dense: true,
            use_rerank: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RoutedSkill {
    pub name: String,
    pub description: String,
    pub score: f32,
    pub path: String,
    pub reason: String,
    pub estimated_tokens: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RouteResult {
    pub query: String,
    pub skills: Vec<RoutedSkill>,
    pub estimated_tokens: usize,
    pub strategy: String,
}

pub fn estimate_tokens(s: &str) -> usize {
    s.chars().count().div_ceil(4).max(1)
}

struct Candidate {
    doc: DocRecord,
    score: f32,
}

struct Selection {
    doc: DocRecord,
    score: f32,
    reason: String,
}

struct TokenProfile {
    all: HashSet<String>,
    desc: HashSet<String>,
}

impl TokenProfile {
    fn new(doc: &DocRecord) -> Self {
        let all: HashSet<String> = tokenize(&format!(
            "{} {} {}",
            doc.name, doc.description, doc.triggers
        ))
        .into_iter()
        .collect();
        let desc: HashSet<String> = tokenize(&doc.description).into_iter().collect();
        Self { all, desc }
    }

    fn similarity(&self, other: &Self) -> f32 {
        jaccard(&self.all, &other.all).max(jaccard(&self.desc, &other.desc))
    }
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let intersection = a.intersection(b).count() as f32;
    let union = (a.len() + b.len()) as f32 - intersection;
    if union <= 0.0 {
        0.0
    } else {
        intersection / union
    }
}

pub fn route(
    index_dir: &Path,
    query: &str,
    opts: &RouteOptions,
) -> Result<RouteResult, IndexError> {
    let index = open_index(index_dir)?;
    let fields = Fields::from_schema(&index.schema())?;
    let reader = index.reader()?;
    let searcher = reader.searcher();

    let bm25 = bm25_ranked(&index, query, CANDIDATE_LIMIT)?;
    let dense = if opts.use_dense {
        dense_ranked_names(index_dir, query, DENSE_TOP)
    } else {
        None
    };
    let hybrid = dense.is_some();

    let mut bm25_map: HashMap<String, DocRecord> = bm25
        .iter()
        .map(|(_, doc)| (doc.name.clone(), doc.clone()))
        .collect();
    let ordered: Vec<(String, f32)> = if let Some(dense_names) = &dense {
        let bm25_names: Vec<String> = bm25.iter().map(|(_, doc)| doc.name.clone()).collect();
        rrf_fuse(&bm25_names, dense_names, RRF_K)
    } else {
        bm25.into_iter()
            .map(|(score, doc)| (doc.name, score))
            .collect()
    };

    let mut candidates: Vec<Candidate> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (name, score) in ordered {
        if !seen.insert(name.clone()) {
            continue;
        }
        let record = match bm25_map.remove(&name) {
            Some(doc) => Some(doc),
            None => doc_by_name(&searcher, &fields, &name)?,
        };
        if let Some(doc) = record {
            candidates.push(Candidate { doc, score });
        }
    }

    let mut reranked = false;
    if opts.use_rerank && !candidates.is_empty() {
        let texts: Vec<String> = candidates
            .iter()
            .map(|candidate| rerank_text(&candidate.doc))
            .collect();
        let scores = rerank_scores(query, &texts);
        if scores.len() == candidates.len() {
            for (candidate, score) in candidates.iter_mut().zip(scores) {
                candidate.score = score;
            }
            reranked = true;
        }
    }
    candidates.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(Ordering::Equal));

    let profiles: Vec<TokenProfile> = candidates
        .iter()
        .map(|candidate| TokenProfile::new(&candidate.doc))
        .collect();
    let max_score = candidates
        .iter()
        .map(|candidate| candidate.score)
        .fold(0.0f32, f32::max);
    let normalize = |score: f32| {
        if max_score > 0.0 {
            score / max_score
        } else {
            0.0
        }
    };

    let mut selected: Vec<usize> = Vec::new();
    let mut excluded = vec![false; candidates.len()];
    while selected.len() < opts.k {
        for (i, skipped) in excluded.iter_mut().enumerate() {
            if *skipped || selected.contains(&i) {
                continue;
            }
            if selected
                .iter()
                .any(|&j| profiles[i].similarity(&profiles[j]) >= DUPLICATE_THRESHOLD)
            {
                *skipped = true;
            }
        }
        let mut best: Option<(usize, f32)> = None;
        for (i, candidate) in candidates.iter().enumerate() {
            if excluded[i] || selected.contains(&i) {
                continue;
            }
            let max_similarity = selected
                .iter()
                .map(|&j| profiles[i].similarity(&profiles[j]))
                .fold(0.0f32, f32::max);
            let mmr = MMR_LAMBDA * normalize(candidate.score)
                + (1.0 - MMR_LAMBDA) * (1.0 - max_similarity);
            if best.is_none_or(|(_, value)| mmr > value) {
                best = Some((i, mmr));
            }
        }
        match best {
            Some((i, _)) => selected.push(i),
            None => break,
        }
    }

    let mut selections: Vec<Selection> = selected
        .iter()
        .map(|&i| Selection {
            doc: candidates[i].doc.clone(),
            score: candidates[i].score,
            reason: "direct".to_string(),
        })
        .collect();
    let mut chosen: HashSet<String> = selections
        .iter()
        .map(|selection| selection.doc.name.clone())
        .collect();
    let direct: Vec<(String, f32, Vec<String>)> = selections
        .iter()
        .map(|selection| {
            (
                selection.doc.name.clone(),
                selection.score,
                selection
                    .doc
                    .related
                    .split_whitespace()
                    .map(ToString::to_string)
                    .collect(),
            )
        })
        .collect();
    for (parent, parent_score, related) in direct {
        if parent_score < EXPANSION_MIN_SCORE {
            continue;
        }
        for target in related {
            if chosen.contains(&target) {
                continue;
            }
            if let Some(doc) = doc_by_name(&searcher, &fields, &target)? {
                if chosen.insert(doc.name.clone()) {
                    selections.push(Selection {
                        doc,
                        score: parent_score * EXPANSION_SCORE_DECAY,
                        reason: format!("related:{parent}"),
                    });
                }
            }
        }
    }
    selections.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(Ordering::Equal));

    let mut skills: Vec<RoutedSkill> = Vec::new();
    let mut used = 0usize;
    for selection in selections {
        let remaining = opts.token_budget.saturating_sub(used);
        if !skills.is_empty() && remaining == 0 {
            break;
        }
        let first = skills.is_empty();
        let name_chars = selection.doc.name.chars().count();
        let path_chars = selection.doc.path.chars().count();
        let full_description = selection.doc.description.as_str();
        let full_chars = full_description.chars().count();
        let fixed = name_chars + path_chars + 2;
        let budget_tokens = if first { remaining.max(1) } else { remaining };
        let budget_chars = budget_tokens * 4;
        if !first && fixed > budget_chars {
            break;
        }
        let desc_chars = budget_chars.saturating_sub(fixed).min(full_chars);
        let description: String = full_description.chars().take(desc_chars).collect();
        let estimated = estimate_tokens(&format!(
            "{} {} {}",
            selection.doc.name, description, selection.doc.path
        ));
        if !first && estimated > remaining {
            break;
        }
        skills.push(RoutedSkill {
            name: selection.doc.name,
            description,
            score: selection.score,
            path: selection.doc.path,
            reason: selection.reason,
            estimated_tokens: estimated,
        });
        used += estimated;
    }

    let mut strategy = if hybrid {
        "hybrid".to_string()
    } else {
        "bm25".to_string()
    };
    if reranked {
        strategy.push_str("+rerank");
    }
    strategy.push_str("+diversity+budget");

    Ok(RouteResult {
        query: query.to_string(),
        skills,
        estimated_tokens: used,
        strategy,
    })
}
