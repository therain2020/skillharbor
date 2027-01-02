use std::fs;
use std::path::Path;

use serde_yaml_ng::Value;
use skillharbor_catalog::init_central_repo;
use tempfile::TempDir;

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn contains_cjk(s: &str) -> bool {
    s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
}

#[test]
fn init_central_repo_bundles_bootstrap_scripts_metaskill_and_compliance_example() {
    let tmp = TempDir::new().unwrap();
    let target = tmp.path().join("central");

    let created = init_central_repo(&target, false).unwrap();
    assert_eq!(created.len(), 13, "expected 13 scaffolded files");

    let new_files = [
        "scripts/bootstrap.sh",
        "scripts/bootstrap.ps1",
        "skills/skill-ops/SKILL.md",
        "scripts/pull-compliance-sources.example.sh",
    ];
    for rel in new_files {
        let path = target.join(rel);
        assert!(path.is_file(), "missing {rel}");
        assert!(created.iter().any(|c| c == rel), "not reported: {rel}");
        let bytes = fs::read(&path).unwrap();
        assert!(!bytes.is_empty(), "empty file: {rel}");
    }

    let expected_sh = fs::read_to_string(repo_root().join("../../scripts/bootstrap.sh"))
        .unwrap()
        .replace("\r\n", "\n");
    let actual_sh = fs::read(target.join("scripts/bootstrap.sh")).unwrap();
    assert!(
        !actual_sh.contains(&b'\r'),
        "bootstrap.sh must use LF line endings"
    );
    let sh_text = String::from_utf8(actual_sh).unwrap();
    assert_eq!(sh_text, expected_sh);
    for needle in [
        "GIT_TERMINAL_PROMPT=0",
        "http.extraHeader=Authorization: Bearer",
        "hosts.yml",
        "git remote get-url origin",
        "http.sslCAInfo=",
        "/releases/latest",
        "application/octet-stream",
        "compute_sha256",
        "shasum -a 256",
        "openssl dgst -sha256",
        "--include-global",
        "export PATH=",
    ] {
        assert!(sh_text.contains(needle), "bootstrap.sh missing {needle}");
    }

    let expected_ps1 = fs::read(repo_root().join("../../scripts/bootstrap.ps1")).unwrap();
    let actual_ps1 = fs::read(target.join("scripts/bootstrap.ps1")).unwrap();
    assert_eq!(actual_ps1, expected_ps1);
    assert!(
        actual_ps1.iter().all(|&b| b <= 127),
        "bootstrap.ps1 must contain pure 7-bit ASCII bytes only"
    );
    let ps1_text = String::from_utf8(actual_ps1).unwrap();
    for needle in [
        "http.sslCAInfo=",
        "http.extraHeader=Authorization: Bearer",
        "GIT_TERMINAL_PROMPT",
        "curl.exe",
        "--cacert",
        "hosts.yml",
        "git remote get-url origin",
        "Get-GitHubApiBase",
        "/releases/latest",
        "application/octet-stream",
        "-IncludeGlobal",
        "--include-global",
        "$env:PATH",
    ] {
        assert!(ps1_text.contains(needle), "bootstrap.ps1 missing {needle}");
    }

    let expected_skill = fs::read(repo_root().join("../../skills/skill-ops/SKILL.md")).unwrap();
    let actual_skill = fs::read(target.join("skills/skill-ops/SKILL.md")).unwrap();
    assert_eq!(actual_skill, expected_skill);
    let skill_text = String::from_utf8(actual_skill).unwrap();
    assert!(skill_text.contains("name: skill-ops"));

    let compliance_bytes =
        fs::read(target.join("scripts/pull-compliance-sources.example.sh")).unwrap();
    assert!(
        !compliance_bytes.contains(&b'\r'),
        "pull-compliance-sources.example.sh must use LF line endings"
    );
    let compliance_text = String::from_utf8(compliance_bytes).unwrap();
    for needle in [
        "COMPLIANCE_PLATFORM_TOKEN",
        "HTTPS_PROXY",
        "HARBOR_CA_BUNDLE",
        ".staging/corp-platform",
        "--cacert",
    ] {
        assert!(
            compliance_text.contains(needle),
            "pull-compliance-sources.example.sh missing {needle}"
        );
    }

    let gitignore = fs::read_to_string(target.join(".gitignore")).unwrap();
    assert!(gitignore.contains("/.staging/"));
}

#[test]
fn bootstrap_scripts_support_private_ghe_releases_macos_sha256_global_adopt_and_path_hints() {
    let tmp = TempDir::new().unwrap();
    let target = tmp.path().join("central");
    init_central_repo(&target, false).unwrap();

    let sh_bytes = fs::read(target.join("scripts/bootstrap.sh")).unwrap();
    assert!(
        !sh_bytes.contains(&b'\r'),
        "bundled bootstrap.sh must use LF-only line endings"
    );
    let sh = String::from_utf8(sh_bytes).unwrap();
    for needle in [
        "API_BASE=\"https://api.github.com\"",
        "API_BASE=\"https://${GITHUB_HOST}/api/v3\"",
        "${API_BASE}/repos/${CATALOG_REPO}/releases/latest",
        "Accept: application/octet-stream",
        "extract_release_asset_url",
        "compute_sha256",
        "sha256sum",
        "shasum -a 256",
        "openssl dgst -sha256",
        "--include-global",
        "\"$SCOPE\" == \"global\"",
        r#"export PATH=\"${BIN_DIR}:\$PATH\""#,
    ] {
        assert!(sh.contains(needle), "bootstrap.sh missing {needle}");
    }
    assert!(
        !sh.contains("jq ") && !sh.contains("python3"),
        "bootstrap.sh must parse Releases API JSON without requiring jq or python3"
    );

    let ps1_bytes = fs::read(target.join("scripts/bootstrap.ps1")).unwrap();
    assert!(
        ps1_bytes.iter().all(|&b| b <= 127),
        "bundled bootstrap.ps1 must contain pure 7-bit ASCII bytes only"
    );
    let ps1 = String::from_utf8(ps1_bytes).unwrap();
    for needle in [
        "function Get-GitHubApiBase",
        "function Resolve-ReleaseAssetUrl",
        "$ApiBase/repos/$TargetRepo/releases/latest",
        "Accept: application/octet-stream",
        "$Headers[\"Accept\"] = \"application/octet-stream\"",
        "harbor-windows-x64.exe",
        "[switch]$IncludeGlobal",
        "-IncludeGlobal",
        "$Scope -eq \"global\"",
        "--include-global",
        "$env:PATH",
    ] {
        assert!(ps1.contains(needle), "bootstrap.ps1 missing {needle}");
    }
}

#[test]
fn workflow_templates_use_ghe_vars_ca_proxy_and_clean_pages() {
    let tmp = TempDir::new().unwrap();
    let target = tmp.path().join("central");
    init_central_repo(&target, false).unwrap();

    for rel in [".github/workflows/sync.yml", ".github/workflows/pages.yml"] {
        let text = fs::read_to_string(target.join(rel)).unwrap();
        let parsed: Value =
            serde_yaml_ng::from_str(&text).unwrap_or_else(|e| panic!("invalid YAML in {rel}: {e}"));
        let top = parsed
            .as_mapping()
            .expect("workflow root must be a mapping");
        assert!(
            top.get(Value::String("env".to_string())).is_none(),
            "{rel} must not hardcode top-level env block"
        );
        for needle in [
            "vars.HARBOR_BIN_URL",
            "HARBOR_CA_BUNDLE",
            "HTTPS_PROXY",
            "--cacert",
            "Authorization: Bearer",
            "GH_TOKEN",
        ] {
            assert!(text.contains(needle), "{rel} missing {needle}");
        }
    }

    let pages = fs::read_to_string(target.join(".github/workflows/pages.yml")).unwrap();
    assert!(
        !pages.contains("0.0.9"),
        "pages.yml must remove obsolete 0.0.9 comment"
    );
    assert!(
        !pages.contains("portal pending"),
        "pages.yml must remove obsolete placeholder fallback"
    );
    assert!(pages.contains("harbor build-site --out site"));
}

#[test]
fn scenarios_template_preserves_english_names_and_adds_zh_bilingual_fields() {
    let tmp = TempDir::new().unwrap();
    let target = tmp.path().join("central");
    init_central_repo(&target, false).unwrap();

    let text = fs::read_to_string(target.join("scenarios.yaml")).unwrap();
    let parsed: Value = serde_yaml_ng::from_str(&text).expect("valid scenarios.yaml");
    let items = parsed["scenarios"]
        .as_sequence()
        .expect("scenarios must be a sequence");
    assert_eq!(items.len(), 5);

    let expected_names = [
        "Docs & Reports",
        "Slides & Design",
        "Data & Spreadsheets",
        "Code Review & Debug",
        "Planning & MCP",
    ];
    for (item, expected_name) in items.iter().zip(expected_names.iter()) {
        assert_eq!(item["name"].as_str(), Some(*expected_name));
        let name_zh = item["name_zh"].as_str().expect("missing name_zh");
        assert!(contains_cjk(name_zh), "name_zh lacks CJK: {name_zh}");

        let desc_zh = item["description_zh"]
            .as_str()
            .expect("missing description_zh");
        assert!(contains_cjk(desc_zh), "description_zh lacks CJK: {desc_zh}");

        let keywords = item["keywords"]
            .as_sequence()
            .expect("keywords must be a sequence");
        let has_ascii = keywords
            .iter()
            .filter_map(|v| v.as_str())
            .any(|k| k.is_ascii() && !k.is_empty());
        let has_zh = keywords.iter().filter_map(|v| v.as_str()).any(contains_cjk);
        assert!(has_ascii, "keywords missing ASCII term for {expected_name}");
        assert!(has_zh, "keywords missing CJK term for {expected_name}");
    }
}
