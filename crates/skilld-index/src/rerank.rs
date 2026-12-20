use std::collections::HashSet;
use std::time::Duration;

use serde::Deserialize;

use crate::embed::env_value;
use crate::IndexError;

const DEFAULT_RERANK_MODEL: &str = "bge-reranker-v2-m3";

pub trait Reranker: Send + Sync {
    fn rerank(&self, query: &str, docs: &[String]) -> Result<Vec<f32>, IndexError>;
}

/// API-backed reranker speaking the Cohere/Jina `/rerank` protocol.
pub struct ApiReranker {
    url: String,
    model: String,
    api_key: Option<String>,
    client: reqwest::blocking::Client,
}

impl ApiReranker {
    pub fn from_env() -> Option<Self> {
        let url = env_value("SKILLD_RERANK_API_URL")?;
        let model = env_value("SKILLD_RERANK_API_MODEL")
            .unwrap_or_else(|| DEFAULT_RERANK_MODEL.to_string());
        let api_key = env_value("SKILLD_RERANK_API_KEY");
        Some(Self::new(url, model, api_key))
    }

    pub fn new(url: String, model: String, api_key: Option<String>) -> Self {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        Self {
            url,
            model,
            api_key,
            client,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RerankResponse {
    results: Vec<RerankItem>,
}

#[derive(Debug, Deserialize)]
struct RerankItem {
    index: usize,
    relevance_score: f32,
}

impl Reranker for ApiReranker {
    fn rerank(&self, query: &str, docs: &[String]) -> Result<Vec<f32>, IndexError> {
        if docs.is_empty() {
            return Ok(Vec::new());
        }
        let body = serde_json::json!({
            "model": self.model,
            "query": query,
            "documents": docs,
        });
        let mut request = self.client.post(&self.url).json(&body);
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key);
        }
        let response = request
            .send()
            .map_err(|e| IndexError::Http(e.to_string()))?;
        if !response.status().is_success() {
            return Err(IndexError::Http(format!(
                "rerank API returned status {}",
                response.status()
            )));
        }
        let parsed: RerankResponse = response
            .json()
            .map_err(|e| IndexError::Http(e.to_string()))?;
        let mut scores = vec![0.0f32; docs.len()];
        for item in parsed.results {
            if item.index < scores.len() {
                scores[item.index] = item.relevance_score;
            }
        }
        Ok(scores)
    }
}

/// Deterministic offline reranker: weighted token overlap plus a small trigram tie-break.
pub struct HeuristicReranker;

impl Reranker for HeuristicReranker {
    fn rerank(&self, query: &str, docs: &[String]) -> Result<Vec<f32>, IndexError> {
        let query_tokens: HashSet<String> = tokenize(query).into_iter().collect();
        let query_trigrams = trigrams(&query.to_lowercase());
        let mut scores = Vec::with_capacity(docs.len());
        for doc in docs {
            let (name_part, body_part) =
                doc.split_once('\n').unwrap_or((doc.as_str(), doc.as_str()));
            let trimmed_name = name_part.trim();
            if !trimmed_name.is_empty() && trimmed_name.eq_ignore_ascii_case(query.trim()) {
                scores.push(1.0);
                continue;
            }
            let name_tokens: HashSet<String> = tokenize(name_part).into_iter().collect();
            let body_tokens: HashSet<String> = tokenize(body_part).into_iter().collect();
            let mut weighted = 0.0f32;
            if !query_tokens.is_empty() {
                let mut matched = 0.0f32;
                for token in &query_tokens {
                    if name_tokens.contains(token) {
                        matched += 2.0;
                    } else if body_tokens.contains(token) {
                        matched += 1.0;
                    }
                }
                weighted = matched / (2.0 * query_tokens.len() as f32);
            }
            let overlap = trigram_overlap(&query_trigrams, &doc.to_lowercase());
            scores.push((0.95 * weighted + 0.05 * overlap).clamp(0.0, 1.0));
        }
        Ok(scores)
    }
}

/// Uses the API reranker when configured, silently falling back to the heuristic reranker.
pub fn rerank_scores(query: &str, docs: &[String]) -> Vec<f32> {
    if docs.is_empty() {
        return Vec::new();
    }
    if let Some(api) = ApiReranker::from_env() {
        if let Ok(scores) = api.rerank(query, docs) {
            if scores.len() == docs.len() {
                return scores;
            }
        }
    }
    HeuristicReranker
        .rerank(query, docs)
        .unwrap_or_else(|_| vec![0.0; docs.len()])
}

pub(crate) fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn trigrams(lower: &str) -> HashSet<[char; 3]> {
    let chars: Vec<char> = lower.chars().collect();
    chars.windows(3).map(|w| [w[0], w[1], w[2]]).collect()
}

fn trigram_overlap(query_trigrams: &HashSet<[char; 3]>, doc_lower: &str) -> f32 {
    if query_trigrams.is_empty() {
        return 0.0;
    }
    let doc_trigrams = trigrams(doc_lower);
    let hits = query_trigrams
        .iter()
        .filter(|tri| doc_trigrams.contains(*tri))
        .count();
    hits as f32 / query_trigrams.len() as f32
}
