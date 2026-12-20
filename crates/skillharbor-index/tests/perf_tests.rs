mod common;

use std::time::Instant;

use skillharbor_index::{build_index, index_status, route, search, RouteOptions};
use tempfile::tempdir;

#[test]
fn perf_smoke_800_skills() {
    let tmp = tempdir().unwrap();
    let skills = tmp.path().join("skills");
    for i in 0..800 {
        let name = format!("skill-{i:03}");
        let description = format!(
            "Synthetic skill number {i} handling workflow topic-{i} with validation and reporting."
        );
        let trigger = format!("topic-{i}");
        let body =
            format!("Body for {name}. Works with topic-{i} pipelines and data processing steps.");
        common::write_skill(
            &skills,
            &name,
            &name,
            &description,
            &[trigger.as_str()],
            &body,
        );
    }
    let index_dir = tmp.path().join("index");

    let start = Instant::now();
    let stats = build_index(&skills, &index_dir).unwrap();
    let build_ms = start.elapsed().as_millis();
    eprintln!("perf: build_index(800 skills) = {build_ms} ms");
    assert_eq!(stats.total, 800);
    assert_eq!(stats.indexed, 800);
    assert_eq!(index_status(&index_dir).unwrap().docs, 800);

    let start = Instant::now();
    for i in 0..20 {
        let query = format!("topic-{} workflow data", (i * 37) % 800);
        let hits = search(&index_dir, &query, 5).unwrap();
        assert!(!hits.is_empty(), "query {i} returned no hits");
    }
    let queries_ms = start.elapsed().as_millis();
    eprintln!("perf: 20 searches = {queries_ms} ms");

    assert!(build_ms < 60_000, "build took {build_ms} ms");
    assert!(queries_ms < 5_000, "20 queries took {queries_ms} ms");

    let start = Instant::now();
    let result = route(
        &index_dir,
        "topic-42 workflow data",
        &RouteOptions::default(),
    )
    .unwrap();
    let route_ms = start.elapsed().as_millis();
    eprintln!("perf: route = {route_ms} ms");
    assert!(!result.skills.is_empty());
}
