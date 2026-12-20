# End-to-end demo (0.0.13)

Run on Windows 11, 2026-12-20, debug binary `harbor 0.0.13` (190 workspace tests green).

```sh
# 1. scaffold a central repo (one GitHub repo is the whole backend)
harbor init D:\harbor-e2e
# -> 9 files: sources.yaml, catalog/_index/.gitkeep, overrides.yaml, scenarios.yaml,
#    .github/workflows/{sync,pages}.yml, .github/ISSUE_TEMPLATE/skill-gap.yml, README.md, .gitignore

# 2. wire two sources: a local team directory and a real GitHub repo
harbor source add localdir dir <repo>/evals/library --repo D:\harbor-e2e
harbor source add gh github anthropics/skills --subpath skills/docx --branch main \
    --team external --repo D:\harbor-e2e

# 3. aggregate (live GitHub tarball fetch + normalize + dedupe/conflict detection)
harbor sync --repo D:\harbor-e2e --apply --pr-body D:\harbor-e2e\pr-body.md
# -> applied: +3 ~0 renamed 0 -0 conflicts 1 (manifest 4 entries)
#    conflicts.json: docx provided by localdir AND gh (different hashes) -> winner = first source

# 4. static search artifacts + Pages portal
harbor static-index --repo D:\harbor-e2e
harbor build-site  --repo D:\harbor-e2e --out D:\harbor-e2e\site
# -> built site: 5 pages, 4 docs, 7381 bytes search-index
#    site/: index.html app.js style.css search-index.json skills/<name>/index.html

# 5. agent path over MCP stdio (5 tools only)
harbor serve --repo D:\harbor-e2e --root <project> --home <harbor-home>
```

MCP calls (JSON-RPC over stdio):

| Call | Observed |
|---|---|
| `skill_search {"query":"word document","k":3}` | top hit `docx`, `tokens_estimate` 28, source `localdir`, `restricted:false` |
| `skill_load {"name":"docx"}` | metadata + SKILL.md content on demand |
| `skill_install {"name":"docx"}` | installed to `<project>/.claude/skills/docx` and `.agents/skills/docx`, lockfile updated |
| `skill_list {}` | lockfile skills (empty when called before install completed) |
| `skill_report_gap {"query":"convert markdown to slides","reason":"no match"}` | gap id `gap-…`, `issue_title: "[skill-gap] convert markdown to slides"` written to `gaps.jsonl` |

`harbor timeline` afterwards:

```
1797777203 search  search matching "word document"
1797777203 load    docx   load docx
1797777203 gap     gap matching "convert markdown to slides" - no match
1797777203 install docx   install docx from catalog
```

Eval on the 4-skill catalog (`evals/tasks.jsonl`, 12 tasks): Hit@1 0.917, Hit@k 1.000, recall 1.000, p50 7.27 ms, mean 135.9 tokens (budget 300).
