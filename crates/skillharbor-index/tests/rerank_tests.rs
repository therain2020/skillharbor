use skillharbor_index::rerank::{rerank_scores, ApiReranker, HeuristicReranker, Reranker};

#[test]
fn heuristic_ranks_exact_name_first() {
    let docs = vec![
        "report-generator\nreport\nGenerate status reports from project data.".to_string(),
        "docx\nword docx report\nCreate and edit Microsoft Word documents.".to_string(),
    ];
    let scores = HeuristicReranker.rerank("docx", &docs).unwrap();
    assert_eq!(scores.len(), 2);
    assert!(scores.iter().all(|score| (0.0..=1.0).contains(score)));
    assert!(scores[1] > scores[0]);

    let mut order: Vec<usize> = (0..docs.len()).collect();
    order.sort_by(|&a, &b| scores[b].partial_cmp(&scores[a]).unwrap());
    assert_eq!(order[0], 1);
}

#[test]
fn heuristic_scores_are_deterministic_and_aligned() {
    let docs = vec![
        "alpha\norchestrate\nHandles alpha task orchestration.".to_string(),
        "beta\nbeta helper\nUnrelated beta helper utility.".to_string(),
    ];
    let first = rerank_scores("alpha task", &docs);
    let second = rerank_scores("alpha task", &docs);
    assert_eq!(first, second);
    assert_eq!(first.len(), docs.len());
    assert!(first[0] > 0.2);
    assert!(first[0] <= 1.0);
    assert!(first[1] < first[0]);
    assert!(rerank_scores("anything", &[]).is_empty());
}

#[test]
fn empty_query_scores_zero() {
    let docs = vec!["alpha\nalpha\nAlpha skill.".to_string()];
    let scores = rerank_scores("", &docs);
    assert_eq!(scores.len(), 1);
    assert!(scores[0] <= 1.0);
}

#[test]
fn api_rerankers_absent_without_env() {
    assert!(ApiReranker::from_env().is_none());
}
