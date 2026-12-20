use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use skillharbor_core::hash::sha256_hex;
use skillharbor_core::paths;

use crate::index::{open_index, read_all_records};
use crate::IndexError;

const VECTORS_FILE: &str = "vectors.json";
const DEFAULT_EMBED_MODEL: &str = "text-embedding-3-small";

pub trait Embedder: Send + Sync {
    fn model_id(&self) -> &str;
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, IndexError>;
}

pub(crate) fn env_value(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// API-backed embedder speaking the OpenAI-compatible `/embeddings` protocol.
pub struct ApiEmbedder {
    url: String,
    model: String,
    api_key: Option<String>,
    client: reqwest::blocking::Client,
}

impl ApiEmbedder {
    pub fn from_env() -> Option<Self> {
        let url = env_value("HARBOR_EMBED_API_URL")?;
        let model =
            env_value("HARBOR_EMBED_API_MODEL").unwrap_or_else(|| DEFAULT_EMBED_MODEL.to_string());
        let api_key = env_value("HARBOR_EMBED_API_KEY");
        Some(Self::new(url, model, api_key))
    }

    pub fn new(url: String, model: String, api_key: Option<String>) -> Self {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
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
struct EmbedResponse {
    data: Vec<EmbedItem>,
}

#[derive(Debug, Deserialize)]
struct EmbedItem {
    embedding: Vec<f32>,
    #[serde(default)]
    index: Option<usize>,
}

impl Embedder for ApiEmbedder {
    fn model_id(&self) -> &str {
        &self.model
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, IndexError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let body = serde_json::json!({ "model": self.model, "input": texts });
        let mut request = self.client.post(&self.url).json(&body);
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key);
        }
        let response = request
            .send()
            .map_err(|e| IndexError::Http(e.to_string()))?;
        if !response.status().is_success() {
            return Err(IndexError::Http(format!(
                "embedding API returned status {}",
                response.status()
            )));
        }
        let parsed: EmbedResponse = response
            .json()
            .map_err(|e| IndexError::Http(e.to_string()))?;
        let mut items: Vec<(usize, Vec<f32>)> = parsed
            .data
            .into_iter()
            .enumerate()
            .map(|(i, item)| (item.index.unwrap_or(i), item.embedding))
            .collect();
        items.sort_by_key(|(idx, _)| *idx);
        let vectors: Vec<Vec<f32>> = items.into_iter().map(|(_, v)| v).collect();
        if vectors.len() != texts.len() {
            return Err(IndexError::Http(format!(
                "embedding API returned {} vectors for {} inputs",
                vectors.len(),
                texts.len()
            )));
        }
        Ok(vectors)
    }
}

/// File-backed cache wrapping another embedder; keys include the model id.
pub struct CachedEmbedder<E: Embedder> {
    inner: E,
    cache_dir: PathBuf,
}

impl<E: Embedder> CachedEmbedder<E> {
    pub fn new(inner: E, cache_dir: PathBuf) -> Self {
        Self { inner, cache_dir }
    }
}

impl<E: Embedder> Embedder for CachedEmbedder<E> {
    fn model_id(&self) -> &str {
        self.inner.model_id()
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, IndexError> {
        let mut out = Vec::with_capacity(texts.len());
        for text in texts {
            let key = sha256_hex(format!("{}\0{}", self.inner.model_id(), text).as_bytes());
            let file = self.cache_dir.join(format!("{key}.json"));
            if let Some(cached) = read_cached_vector(&file) {
                out.push(cached);
                continue;
            }
            let mut embedded = self.inner.embed(std::slice::from_ref(text))?;
            if embedded.len() != 1 {
                return Err(IndexError::Other(format!(
                    "embedder returned {} vectors for one text",
                    embedded.len()
                )));
            }
            let vector = embedded.swap_remove(0);
            let bytes = serde_json::to_vec(&vector)?;
            let _ = std::fs::create_dir_all(&self.cache_dir);
            let _ = std::fs::write(&file, bytes);
            out.push(vector);
        }
        Ok(out)
    }
}

fn read_cached_vector(file: &Path) -> Option<Vec<f32>> {
    let bytes = std::fs::read(file).ok()?;
    serde_json::from_slice::<Vec<f32>>(&bytes).ok()
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut norm_a = 0.0f32;
    let mut norm_b = 0.0f32;
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    if denom == 0.0 || !denom.is_finite() {
        0.0
    } else {
        dot / denom
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct VectorStore {
    pub model: String,
    pub vectors: BTreeMap<String, Vec<f32>>,
}

pub(crate) fn vectors_file(index_dir: &Path) -> PathBuf {
    index_dir.join(VECTORS_FILE)
}

pub(crate) fn load_vectors(index_dir: &Path) -> Result<Option<VectorStore>, IndexError> {
    let path = vectors_file(index_dir);
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)?;
    Ok(Some(serde_json::from_str(&text)?))
}

pub fn build_vectors(index_dir: &Path, embedder: &dyn Embedder) -> Result<usize, IndexError> {
    let index = open_index(index_dir)?;
    let records = read_all_records(&index)?;
    let mut vectors: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    if !records.is_empty() {
        let texts: Vec<String> = records
            .iter()
            .map(|r| format!("{}\n{}\n{}", r.name, r.triggers, r.description))
            .collect();
        let embeddings = embedder.embed(&texts)?;
        if embeddings.len() != texts.len() {
            return Err(IndexError::Other(format!(
                "embedder returned {} vectors for {} skills",
                embeddings.len(),
                texts.len()
            )));
        }
        for (record, vector) in records.iter().zip(embeddings) {
            vectors.insert(record.name.clone(), vector);
        }
    }
    let count = vectors.len();
    let store = VectorStore {
        model: embedder.model_id().to_string(),
        vectors,
    };
    let json = serde_json::to_string_pretty(&store)?;
    std::fs::write(vectors_file(index_dir), json)?;
    Ok(count)
}

pub fn rrf_fuse(bm25: &[String], dense: &[String], k: usize) -> Vec<(String, f32)> {
    let mut scores: HashMap<String, f32> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    add_rrf_list(bm25, k, &mut scores, &mut order);
    add_rrf_list(dense, k, &mut scores, &mut order);
    let mut fused: Vec<(String, f32)> = order
        .into_iter()
        .map(|name| {
            let score = scores.get(&name).copied().unwrap_or(0.0);
            (name, score)
        })
        .collect();
    fused.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal));
    fused
}

fn add_rrf_list(
    names: &[String],
    k: usize,
    scores: &mut HashMap<String, f32>,
    order: &mut Vec<String>,
) {
    let kf = k as f32;
    let mut seen: HashSet<&str> = HashSet::new();
    let mut rank = 0usize;
    for name in names {
        if !seen.insert(name.as_str()) {
            continue;
        }
        rank += 1;
        if !scores.contains_key(name) {
            order.push(name.clone());
        }
        let contribution = 1.0 / (kf + rank as f32);
        *scores.entry(name.clone()).or_insert(0.0) += contribution;
    }
}

/// Dense ranking over stored vectors, or `None` when unavailable or the query embedding fails.
pub(crate) fn dense_ranked_names(index_dir: &Path, query: &str, top: usize) -> Option<Vec<String>> {
    let store = load_vectors(index_dir).ok().flatten()?;
    let embedder = ApiEmbedder::from_env()?;
    if store.model != embedder.model_id() {
        return None;
    }
    let cached = CachedEmbedder::new(embedder, paths::embed_cache_dir());
    let mut query_vectors = cached.embed(&[query.to_string()]).ok()?;
    let query_vector = query_vectors.pop()?;
    if query_vector.is_empty() {
        return None;
    }
    let mut scored: Vec<(String, f32)> = store
        .vectors
        .iter()
        .filter(|(_, vector)| vector.len() == query_vector.len())
        .map(|(name, vector)| (name.clone(), cosine_similarity(&query_vector, vector)))
        .filter(|(_, score)| score.is_finite())
        .collect();
    scored.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    scored.truncate(top);
    Some(scored.into_iter().map(|(name, _)| name).collect())
}
