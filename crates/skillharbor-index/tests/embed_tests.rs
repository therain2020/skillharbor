mod common;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::write_skill;
use skillharbor_index::embed::{
    build_vectors, cosine_similarity, rrf_fuse, CachedEmbedder, Embedder,
};
use skillharbor_index::{build_index, IndexError};
use tempfile::tempdir;

struct MockEmbedder {
    model: String,
    calls: Arc<AtomicUsize>,
}

impl MockEmbedder {
    fn new(model: &str) -> (Self, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        (
            Self {
                model: model.to_string(),
                calls: calls.clone(),
            },
            calls,
        )
    }
}

impl Embedder for MockEmbedder {
    fn model_id(&self) -> &str {
        &self.model
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, IndexError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(texts.iter().map(|text| mock_vector(text)).collect())
    }
}

fn mock_vector(text: &str) -> Vec<f32> {
    vec![text.chars().count() as f32, 1.0, 0.5]
}

#[test]
fn cached_embedder_skips_inner_calls_on_hit() {
    let tmp = tempdir().unwrap();
    let cache_dir = tmp.path().join("cache");
    let (mock, calls) = MockEmbedder::new("mock-model");
    let cached = CachedEmbedder::new(mock, cache_dir.clone());
    assert_eq!(cached.model_id(), "mock-model");

    let texts = vec!["alpha".to_string(), "beta".to_string()];
    let first = cached.embed(&texts).unwrap();
    assert_eq!(first.len(), 2);
    assert_eq!(first[0], mock_vector("alpha"));
    assert_eq!(first[1], mock_vector("beta"));
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    let second = cached.embed(&texts).unwrap();
    assert_eq!(second, first);
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    let mut extended = texts.clone();
    extended.push("gamma".to_string());
    let third = cached.embed(&extended).unwrap();
    assert_eq!(third.len(), 3);
    assert_eq!(third[2], mock_vector("gamma"));
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    let cache_files: Vec<PathBuf> = std::fs::read_dir(&cache_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(cache_files.len(), 3);
    for file in &cache_files {
        let text = std::fs::read_to_string(file).unwrap();
        let vector: Vec<f32> = serde_json::from_str(&text).unwrap();
        assert_eq!(vector.len(), 3);
        assert_eq!(vector[1], 1.0);
    }

    let (fresh_mock, fresh_calls) = MockEmbedder::new("mock-model");
    let fresh_cached = CachedEmbedder::new(fresh_mock, cache_dir.clone());
    let reloaded = fresh_cached.embed(&["alpha".to_string()]).unwrap();
    assert_eq!(fresh_calls.load(Ordering::SeqCst), 0);
    assert_eq!(reloaded[0], mock_vector("alpha"));

    let (other_mock, other_calls) = MockEmbedder::new("other-model");
    let other_cached = CachedEmbedder::new(other_mock, cache_dir);
    let _ = other_cached.embed(&["alpha".to_string()]).unwrap();
    assert_eq!(other_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn cosine_similarity_basics() {
    assert!((cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
    assert!(cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
    assert!((cosine_similarity(&[1.0, 0.0], &[-1.0, 0.0]) + 1.0).abs() < 1e-6);
    assert!((cosine_similarity(&[1.0, 1.0], &[2.0, 2.0]) - 1.0).abs() < 1e-6);
    assert_eq!(cosine_similarity(&[], &[]), 0.0);
    assert_eq!(cosine_similarity(&[1.0], &[1.0, 2.0]), 0.0);
    assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 2.0]), 0.0);
}

#[test]
fn rrf_fuse_orders_by_reciprocal_rank() {
    let bm25: Vec<String> = ["a", "b", "c"].iter().map(ToString::to_string).collect();
    let dense: Vec<String> = ["b", "a"].iter().map(ToString::to_string).collect();
    let fused = rrf_fuse(&bm25, &dense, 60);
    assert_eq!(fused.len(), 3);
    assert_eq!(fused[0].0, "a");
    assert_eq!(fused[1].0, "b");
    assert_eq!(fused[2].0, "c");
    let expected_ab = 1.0 / 61.0 + 1.0 / 62.0;
    let expected_c = 1.0 / 63.0;
    assert!((fused[0].1 - expected_ab).abs() < 1e-6);
    assert!((fused[1].1 - expected_ab).abs() < 1e-6);
    assert!((fused[2].1 - expected_c).abs() < 1e-6);

    let only_bm25 = rrf_fuse(&bm25, &[], 60);
    let names: Vec<&str> = only_bm25.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, vec!["a", "b", "c"]);
}

#[test]
fn build_vectors_writes_store() {
    let tmp = tempdir().unwrap();
    let skills = tmp.path().join("skills");
    write_skill(
        &skills,
        "docx",
        "docx",
        "Create and edit Word documents.",
        &["word", "docx"],
        "Body for docx.",
    );
    write_skill(
        &skills,
        "chart",
        "chart",
        "Render charts and dashboards.",
        &["chart"],
        "Body for chart.",
    );
    write_skill(
        &skills,
        "notes",
        "notes",
        "Summarize meeting notes.",
        &["notes", "meeting"],
        "Body for notes.",
    );
    let index_dir = tmp.path().join("index");
    build_index(&skills, &index_dir).unwrap();

    let (mock, calls) = MockEmbedder::new("mock-model");
    let cached = CachedEmbedder::new(mock, tmp.path().join("cache"));
    let count = build_vectors(&index_dir, &cached).unwrap();
    assert_eq!(count, 3);
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    let raw = std::fs::read_to_string(index_dir.join("vectors.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(json["model"], "mock-model");
    let vectors = json["vectors"].as_object().unwrap();
    assert_eq!(vectors.len(), 3);
    let keys: HashSet<&str> = vectors.keys().map(String::as_str).collect();
    assert_eq!(keys, HashSet::from(["docx", "chart", "notes"]));
    let stored: Vec<f32> = serde_json::from_value(vectors["docx"].clone()).unwrap();
    assert_eq!(
        stored,
        mock_vector("docx\nword docx\nCreate and edit Word documents.")
    );

    let err = build_vectors(&tmp.path().join("missing-index"), &cached).unwrap_err();
    assert!(matches!(err, IndexError::NotIndexed(_)));
}

#[test]
fn api_embedder_absent_without_env() {
    assert!(skillharbor_index::embed::ApiEmbedder::from_env().is_none());
}
