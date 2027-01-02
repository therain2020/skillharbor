(function () {
  'use strict';

  var cfg = window.__HARBOR_CFG__ || {};
  var issueUrl = cfg.issue_url || 'issues/new?template=skill-gap.yml';
  var scenarios = cfg.scenarios || [];
  var CJK_RE = /[\u3400-\u4DBF\u4E00-\u9FFF\uF900-\uFAFF\u3040-\u30FF\uAC00-\uD7AF]/;
  var ALNUM_RE = /[A-Za-z0-9]/;
  var LANG_KEY = 'skillharbor_lang';
  var SCORE_TIE_EPSILON = 1e-9;

  var I18N = {
    en: {
      page_title: 'skillharbor · Enterprise Agent Skill Registry',
      brand_subtitle: 'Enterprise Agent Skill Registry',
      code_pill: 'Code: skillharbor',
      request_skill: 'Request a Skill',
      hero_title: 'Discover vetted Agent Skills across your enterprise',
      hero_tagline: 'Zero new infrastructure. One GitHub repository aggregates audited skills across compliance tiers and routes them to VS Code Copilot and OpenCode within a hard 300-token metadata budget.',
      search_placeholder: 'What do you want your coding agent to do? (e.g., PPT, PDF, React, TDD)',
      search_aria: 'Search skills',
      tier_all: 'All Tiers',
      tier_corp: '[Corp-Audited] Enterprise Baseline',
      tier_dept: '[Dept-Audited] Domain Platform',
      tier_team: '[Team-Local] Practical Workflow',
      tier_hint: 'Governance guidance: higher tiers provide universal company-wide compliance; team tiers tailor directly to project workflows.',
      loading_catalog: 'Loading skill catalog...',
      fetch_error: 'Failed to load search-index.json. Please refresh the page.',
      copy_prompt: 'Copy Prompt',
      copy_cmd: 'Copy',
      copy_cli_cmd: 'Copy CLI Command',
      copied: 'Copied',
      zero_doc_sub: 'Paste this single sentence into VS Code Copilot or OpenCode. Your agent will auto-discover the central repository, configure MCP non-destructively, slim resident skill bloat, and introduce itself:',
      quickstart_title: 'Enterprise Client Rollout',
      quickstart_sub: 'One-line remote bootstrap · No git clone needed · Non-destructive MCP config merge',
      guide1_title: '1. VS Code Copilot (Windows / macOS)',
      guide2_title: '2. Google Cloud (GCP) OpenCode',
      guide3_title: '3. Proxy-Whitelist Linux OpenCode',
      gap_prompt: "Can't find the capability your workflow needs? Submit a request to the central catalog backlog.",
      gap_cta: 'Submit a Skill Gap Issue',
      footer_principles: 'SkillHarbor Design Principles · Reuse Before Rebuild · Load Only What You Need',
      empty_title: 'No matching skills found',
      empty_sub: 'Try broadening your search terms, switching governance tiers, or submitting a capability request below.',
      budget_label: 'Metadata budget: \u2264 300 tokens',
      gap_preview_title: 'Local Offline Preview (No Remote GitHub Repo Bound Yet)',
      gap_default_query: 'describe missing capability',
      lang_toggle_label: 'Switch language to Chinese'
    },
    zh: {
      page_title: 'skillharbor · 企业 Agent 技能中心',
      brand_subtitle: '企业 Agent 技能中心',
      code_pill: '代号: skillharbor',
      request_skill: '提报技能缺口',
      hero_title: '发现企业内已过审的 Agent 技能',
      hero_tagline: '零新增基础设施。仅依托一个 GitHub 仓库聚合多级合规已审核技能，在 300 Tokens 硬预算内按需路由至 VS Code Copilot 与 OpenCode。',
      search_placeholder: '想让编程助手帮你做什么？（如：写周报、做 PPT、PDF 表单、React、TDD）',
      search_aria: '搜索技能',
      tier_all: '全部级别',
      tier_corp: '[Corp-Audited] 公司级合规基线',
      tier_dept: '[Dept-Audited] 部门级领域平台',
      tier_team: '[Team-Local] 团队级实战工作流',
      tier_hint: '治理建议：越高级别覆盖全公司通用合规规范；团队级别更贴近具体项目研发流程。',
      loading_catalog: '正在加载技能目录...',
      fetch_error: '加载 search-index.json 失败，请刷新页面重试。',
      copy_prompt: '复制口令',
      copy_cmd: '复制命令',
      copy_cli_cmd: '复制 CLI 命令',
      copied: '已复制',
      zero_doc_sub: '将这一句话直接粘贴给 VS Code Copilot 或 OpenCode，Agent 会自动检索中心仓库、无损配置 MCP、收编瘦身本地冗余技能并主动自我介绍：',
      quickstart_title: '三大终端环境一行远程接入',
      quickstart_sub: '无需预先 git clone · 一行远程自举 · 无损合并 MCP 配置',
      guide1_title: '1. VS Code Copilot（Windows / macOS）',
      guide2_title: '2. Google Cloud (GCP) OpenCode',
      guide3_title: '3. 无网卡白名单代理 Linux OpenCode',
      gap_prompt: '没找到流程所需的能力？向中心技能目录提交缺口需求。',
      gap_cta: '提交技能缺口 Issue',
      footer_principles: 'SkillHarbor 设计原则 · 复用优先于重建 · 仅按需加载',
      empty_title: '未找到匹配的技能',
      empty_sub: '请尝试放宽关键词、切换治理级别，或在下方提交技能缺口申请。',
      budget_label: '元数据预算：\u2264 300 tokens',
      gap_preview_title: '本地离线预览（尚未绑定远程 GitHub 仓库）',
      gap_default_query: '请描述缺失的能力',
      lang_toggle_label: '切换为英文'
    }
  };

  var I18N_HTML = {
    en: {
      zero_doc_title: 'Zero-Doc Bootstrap · Remember only one code name: <code>skillharbor</code>',
      guide1_desc: 'Fetches <code>bootstrap.ps1</code> directly without cloning, installs the single <code>.github/skills/skill-ops</code> router, and merges <code>skillharbor</code> into <code>.vscode/mcp.json</code>:',
      guide1_foot: '<strong>Zero context bloat:</strong> Prompt-only skills execute directly in memory without cluttering <code>.github/skills</code>.',
      guide2_desc: 'Streams <code>bootstrap.sh</code> directly without cloning, installs <code>.opencode/skills/skill-ops</code>, and merges <code>opencode.json</code>:',
      guide2_foot: '<strong>Compliance lock:</strong> Ask <code>"Use only [Corp-Audited] skills to review this PR"</code> to enforce <code>tier="corp"</code>.',
      guide3_desc: 'For NIC-isolated Linux VMs reaching intranet GHE via host proxy whitelist and custom enterprise root CA (<code>HARBOR_CA_BUNDLE</code>) without cloning:',
      guide3_foot: '<strong>Deterministic guard:</strong> Blocks skills requiring public internet or missing local runtimes before execution.'
    },
    zh: {
      zero_doc_title: '免看文档自举 · 只需记住一个代号：<code>skillharbor</code>',
      guide1_desc: '无需克隆仓库，直接拉取 <code>bootstrap.ps1</code>，安装唯一的 <code>.github/skills/skill-ops</code> 路由元技能并无损合并 <code>.vscode/mcp.json</code>：',
      guide1_foot: '<strong>零上下文膨胀：</strong>纯 Prompt 技能默认在内存中直接执行，不污染 <code>.github/skills</code> 目录。',
      guide2_desc: '无需克隆仓库，直接流式执行 <code>bootstrap.sh</code>，安装 <code>.opencode/skills/skill-ops</code> 并无损合并 <code>opencode.json</code>：',
      guide2_foot: '<strong>合规锁定：</strong>输入 <code>"仅使用 [Corp-Audited] 技能评审此 PR"</code> 即可强制限定 <code>tier="corp"</code>。',
      guide3_desc: '面向无网卡 Linux 虚拟机，通过宿主机白名单代理与企业自签根证书（<code>HARBOR_CA_BUNDLE</code>）直连内网 GHE（无需克隆）：',
      guide3_foot: '<strong>确定性预检：</strong>在执行前拦截需要公网访问或缺失本地运行时的技能。'
    }
  };

  var currentLang = 'en';
  var input = document.getElementById('search');
  var results = document.getElementById('results');
  var gapLink = document.getElementById('gap-link');
  var gapLinkTop = document.getElementById('gap-link-top');
  var index = cfg.inline_index || null;
  var activeTier = '';

  function t(key) {
    var dict = I18N[currentLang] || I18N.en;
    return Object.prototype.hasOwnProperty.call(dict, key) ? dict[key] : (I18N.en[key] || '');
  }

  function detectInitialLang() {
    try {
      var saved = window.localStorage.getItem(LANG_KEY);
      if (saved === 'zh' || saved === 'en') { return saved; }
    } catch (e) {}
    var nav = (navigator.language || '').toLowerCase();
    return nav.indexOf('zh') === 0 ? 'zh' : 'en';
  }

  function saveLang(lang) {
    try {
      window.localStorage.setItem(LANG_KEY, lang);
    } catch (e) {}
  }

  function formatStats(skills, sources) {
    if (currentLang === 'zh') {
      return skills + ' 个技能 · ' + sources + ' 个来源';
    }
    return skills + ' skills · ' + sources + ' sources';
  }

  function formatFooterStats(skills, sources) {
    if (currentLang === 'zh') {
      return skills + ' 个技能 · ' + sources + ' 个来源 · 由 skillharbor 驱动';
    }
    return skills + ' skills · ' + sources + ' sources · powered by skillharbor';
  }

  function tokenize(text) {
    var out = [];
    var ascii = '';
    var cjk = [];
    function flushAscii() {
      if (ascii.length >= 2) { out.push(ascii); }
      ascii = '';
    }
    function flushCjk() {
      var i;
      for (i = 0; i < cjk.length; i++) { out.push(cjk[i]); }
      for (i = 0; i + 1 < cjk.length; i++) { out.push(cjk[i] + cjk[i + 1]); }
      cjk = [];
    }
    for (var i = 0; i < text.length; i++) {
      var ch = text.charAt(i);
      if (ALNUM_RE.test(ch)) {
        flushCjk();
        ascii += ch.toLowerCase();
      } else if (CJK_RE.test(ch)) {
        flushAscii();
        cjk.push(ch);
      } else {
        flushAscii();
        flushCjk();
      }
    }
    flushAscii();
    flushCjk();
    return out;
  }

  function docToHit(doc, idx, score) {
    return {
      doc_id: idx,
      name: doc.name,
      description: doc.description,
      score: score,
      source: doc.source,
      tier: doc.tier || '',
      badge: doc.badge || '',
      environment: doc.environment || null,
      scenarios: doc.scenarios || []
    };
  }

  function matchesTier(docTier, filterTier) {
    if (!filterTier) { return true; }
    return String(docTier || '').toLowerCase() === String(filterTier).toLowerCase();
  }

  function isVariantDoc(doc) {
    return !!(doc && doc.name && String(doc.name).indexOf('--') >= 0);
  }

  function tierRank(tier) {
    var tVal = String(tier || '').trim().toLowerCase();
    if (tVal === 'corp' || tVal === 'company' || tVal === 'enterprise' || tVal === 'org') { return 0; }
    if (tVal === 'dept' || tVal === 'department' || tVal === 'bu' || tVal === 'division') { return 1; }
    if (tVal === 'team') { return 2; }
    if (tVal === 'local' || tVal === 'adopted') { return 3; }
    return 4;
  }

  function compareTiedDocs(da, db, idA, idB) {
    var va = isVariantDoc(da) ? 1 : 0;
    var vb = isVariantDoc(db) ? 1 : 0;
    if (va !== vb) { return va - vb; }
    var ra = tierRank(da.tier);
    var rb = tierRank(db.tier);
    if (ra !== rb) { return ra - rb; }
    var nameCmp = String(da.name || '').localeCompare(String(db.name || ''));
    if (nameCmp !== 0) { return nameCmp; }
    return idA - idB;
  }

  function browseCatalog(idx, limit, tierFilter) {
    if (!idx || !idx.docs || !idx.docs.length) { return []; }
    var list = [];
    for (var d = 0; d < idx.docs.length; d++) {
      if (matchesTier(idx.docs[d].tier, tierFilter)) {
        list.push(docToHit(idx.docs[d], d, 1.0));
      }
    }
    list.sort(function (a, b) {
      return compareTiedDocs(a, b, a.doc_id, b.doc_id);
    });
    return list.slice(0, limit);
  }

  function search(idx, query, k, tierFilter) {
    if (!idx || !idx.docs || !idx.docs.length || k <= 0) { return []; }
    var q = (query || '').trim();
    if (!q) {
      return browseCatalog(idx, k, tierFilter);
    }
    var tokens = tokenize(q);
    if (!tokens.length) { return browseCatalog(idx, k, tierFilter); }
    var seen = {};
    var unique = [];
    for (var i = 0; i < tokens.length; i++) {
      if (!Object.prototype.hasOwnProperty.call(seen, tokens[i])) {
        seen[tokens[i]] = true;
        unique.push(tokens[i]);
      }
    }
    unique.sort();
    var n = idx.docs.length;
    var k1 = idx.k1;
    var b = idx.b;
    var avgDl = idx.avg_dl;
    var scores = {};
    var ids = [];
    for (var tIdx = 0; tIdx < unique.length; tIdx++) {
      var token = unique[tIdx];
      if (!Object.prototype.hasOwnProperty.call(idx.terms, token)) { continue; }
      var postings = idx.terms[token];
      if (!postings || !postings.length) { continue; }
      var df = postings.length;
      var idf = Math.log(1 + (n - df + 0.5) / (df + 0.5));
      for (var p = 0; p < postings.length; p++) {
        var docId = postings[p][0];
        var tf = postings[p][1];
        if (docId >= n || docId >= idx.doc_len.length) { continue; }
        if (!matchesTier(idx.docs[docId].tier, tierFilter)) { continue; }
        var dl = idx.doc_len[docId];
        var ratio = avgDl > 0 ? dl / avgDl : 0;
        var denom = tf + k1 * (1 - b + b * ratio);
        if (denom <= 0) { continue; }
        if (!Object.prototype.hasOwnProperty.call(scores, docId)) {
          scores[docId] = 0;
          ids.push(docId);
        }
        scores[docId] += idf * tf * (k1 + 1) / denom;
      }
    }
    ids = ids.filter(function (id) { return scores[id] > 0; });
    ids.sort(function (a, c) {
      if (scores[c] !== scores[a]) { return scores[c] - scores[a]; }
      return a - c;
    });
    var start = 0;
    while (start < ids.length) {
      var baseScore = scores[ids[start]];
      var end = start + 1;
      while (end < ids.length && Math.abs(baseScore - scores[ids[end]]) < SCORE_TIE_EPSILON) {
        end++;
      }
      if (end - start > 1) {
        var bucket = ids.slice(start, end);
        bucket.sort(function (a, c) {
          return compareTiedDocs(idx.docs[a], idx.docs[c], a, c);
        });
        for (var bi = 0; bi < bucket.length; bi++) {
          ids[start + bi] = bucket[bi];
        }
      }
      start = end;
    }
    var hits = [];
    for (var j = 0; j < ids.length && j < k; j++) {
      hits.push(docToHit(idx.docs[ids[j]], ids[j], scores[ids[j]]));
    }
    return hits;
  }

  function findScenarioFallbackQuery(query) {
    if (!scenarios || !scenarios.length) { return ''; }
    var qTokens = tokenize(query || '');
    if (!qTokens.length) { return ''; }
    var qMulti = {};
    var qSingle = {};
    for (var i = 0; i < qTokens.length; i++) {
      if (qTokens[i].length >= 2) {
        qMulti[qTokens[i]] = true;
      } else {
        qSingle[qTokens[i]] = true;
      }
    }
    var combined = [];
    var seenKw = {};
    for (var s = 0; s < scenarios.length; s++) {
      var kws = scenarios[s] && scenarios[s].keywords ? scenarios[s].keywords : [];
      var matched = false;
      for (var k = 0; k < kws.length && !matched; k++) {
        var kwTokens = tokenize(String(kws[k] || ''));
        if (kwTokens.length === 1 && kwTokens[0].length === 1) {
          if (Object.prototype.hasOwnProperty.call(qSingle, kwTokens[0])) {
            matched = true;
          }
        } else {
          for (var tIdx = 0; tIdx < kwTokens.length; tIdx++) {
            if (kwTokens[tIdx].length >= 2 && Object.prototype.hasOwnProperty.call(qMulti, kwTokens[tIdx])) {
              matched = true;
              break;
            }
          }
        }
      }
      if (matched) {
        for (var m = 0; m < kws.length; m++) {
          var kw = String(kws[m] || '').trim();
          if (kw && !Object.prototype.hasOwnProperty.call(seenKw, kw)) {
            seenKw[kw] = true;
            combined.push(kw);
          }
        }
      }
    }
    return combined.join(' ');
  }

  function escapeHtml(value) {
    return String(value == null ? '' : value)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  function render(hits, query, tierFilter) {
    if (!results) { return; }
    var q = (query || '').trim();
    if (!hits.length) {
      results.innerHTML =
        '<div class="empty-state">' +
        '<strong>' + escapeHtml(t('empty_title')) + '</strong>' +
        '<p class="muted" style="margin:6px 0 0;">' + escapeHtml(t('empty_sub')) + '</p>' +
        '</div>';
      return;
    }

    var summaryLabel;
    if (q) {
      summaryLabel = currentLang === 'zh'
        ? ('为 "' + escapeHtml(q) + '" 找到前 ' + hits.length + ' 条 BM25 匹配')
        : ('Top ' + hits.length + ' BM25 matches for "' + escapeHtml(q) + '"');
    } else if (tierFilter) {
      summaryLabel = currentLang === 'zh'
        ? ('当前显示 [' + escapeHtml(tierFilter.toUpperCase()) + '] 级别下的 ' + hits.length + ' 个已审核技能')
        : ('Showing ' + hits.length + ' vetted skills in tier [' + escapeHtml(tierFilter.toUpperCase()) + ']');
    } else {
      summaryLabel = currentLang === 'zh'
        ? ('当前显示全部合规级别下的 ' + hits.length + ' 个已审核技能')
        : ('Showing ' + hits.length + ' vetted skills across all compliance tiers');
    }

    var cards = '';
    for (var i = 0; i < hits.length; i++) {
      var hit = hits[i];
      var tierBadge = hit.badge
        ? '<span class="badge badge-tier" data-tier="' + escapeHtml(hit.tier) + '">' + escapeHtml(hit.badge) + '</span>'
        : '';

      var footLeft = '<span class="badge badge-source">' + escapeHtml(hit.source) + '</span>';
      if (hit.environment) {
        if (hit.environment.runtime) {
          footLeft += '<span class="badge badge-env">' + escapeHtml(hit.environment.runtime) + '</span>';
        }
        if (hit.environment.network) {
          footLeft += '<span class="badge badge-env">net:' + escapeHtml(hit.environment.network) + '</span>';
        }
      }

      var footRight = '';
      for (var j = 0; j < hit.scenarios.length && j < 2; j++) {
        footRight += '<span class="chip chip-scenario">' + escapeHtml(hit.scenarios[j]) + '</span>';
      }

      cards +=
        '<article class="card card-interactive">' +
        '<div>' +
        '<header class="card-head">' +
        '<a class="card-title" href="skills/' + encodeURIComponent(hit.name) + '/index.html">' +
        escapeHtml(hit.name) + '</a>' +
        tierBadge +
        '</header>' +
        '<p class="card-desc">' + escapeHtml(hit.description) + '</p>' +
        '</div>' +
        '<div class="card-foot">' +
        '<div class="card-badges">' + footLeft + '</div>' +
        (footRight ? '<div class="chips">' + footRight + '</div>' : '') +
        '</div>' +
        '</article>';
    }

    results.innerHTML =
      '<div class="results-header"><span>' + summaryLabel + '</span><span>' + escapeHtml(t('budget_label')) + '</span></div>' +
      '<div class="results-grid">' + cards + '</div>';
  }

  function buildGapHref(query) {
    var q = (query || '').trim();
    if (q) {
      return issueUrl + (issueUrl.indexOf('?') >= 0 ? '&' : '?') + 'title=' + encodeURIComponent('[skill-gap] ' + q);
    }
    return issueUrl;
  }

  function updateGapLinks(query) {
    var href = buildGapHref(query);
    if (gapLink) { gapLink.setAttribute('href', href); }
    if (gapLinkTop) { gapLinkTop.setAttribute('href', href); }
  }

  function run() {
    if (!results) { return; }
    var query = (input && input.value) ? input.value : '';
    updateGapLinks(query);
    if (!index) { return; }
    var limit = query.trim() ? 18 : 60;
    var hits = search(index, query, limit, activeTier);
    if (!hits.length && query.trim()) {
      var fallbackQuery = findScenarioFallbackQuery(query);
      if (fallbackQuery) {
        hits = search(index, fallbackQuery, limit, activeTier);
      }
    }
    render(hits, query, activeTier);
  }

  function copyFallback(text) {
    try {
      var ta = document.createElement('textarea');
      ta.value = text;
      ta.setAttribute('readonly', '');
      ta.style.position = 'fixed';
      ta.style.left = '-9999px';
      document.body.appendChild(ta);
      ta.select();
      var ok = document.execCommand && document.execCommand('copy');
      document.body.removeChild(ta);
      return !!ok;
    } catch (e) {
      return false;
    }
  }

  function showCopiedFeedback(btn) {
    if (btn._harborCopyTimer) { clearTimeout(btn._harborCopyTimer); }
    btn.textContent = t('copied');
    btn._harborCopyTimer = setTimeout(function () {
      btn._harborCopyTimer = null;
      btn.textContent = t(btn.getAttribute('data-i18n') || 'copy_cmd');
    }, 1400);
  }

  function attachCopyHandler(btn) {
    btn.addEventListener('click', function () {
      var targetId = this.getAttribute('data-copy-target');
      var el = targetId ? document.getElementById(targetId) : null;
      if (!el) { return; }
      var text = el.textContent || '';
      var self = this;
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).then(function () {
          showCopiedFeedback(self);
        }).catch(function () {
          if (copyFallback(text)) { showCopiedFeedback(self); }
        });
      } else if (copyFallback(text)) {
        showCopiedFeedback(self);
      }
    });
  }

  var copyBtns = document.querySelectorAll('[data-copy-target]');
  for (var b = 0; b < copyBtns.length; b++) {
    attachCopyHandler(copyBtns[b]);
  }

  function renderLocalGapPreview(shouldScroll) {
    var gapSection = document.querySelector('.gap');
    if (!gapSection) { return; }
    var q = ((input && input.value) ? input.value : '').trim() || t('gap_default_query');
    var issueTitle = '[skill-gap] ' + q;
    var cliCmd = 'harbor gap add "' + q.replace(/"/g, '\\"') + '" --reason "Requested from local static portal"';
    var box = document.getElementById('local-gap-preview');
    if (!box) {
      box = document.createElement('div');
      box.id = 'local-gap-preview';
      box.style.marginTop = '12px';
      box.style.paddingTop = '12px';
      box.style.borderTop = '1px solid #e8eaed';
      gapSection.appendChild(box);
    }
    var descHtml = currentLang === 'zh'
      ? ('部署到 GitHub Pages（或配置 <code>site.json</code> / <code>git remote origin</code>）后，此按钮将打开预填 <code>' + escapeHtml(issueTitle) + '</code> 的 GitHub Issue 提单页。当前本地可通过 CLI 或 MCP 记录缺口：')
      : ('Once deployed to GitHub Pages (or configured with <code>site.json</code> / <code>git remote origin</code>), this button opens your repository\'s GitHub Issue form pre-filled with <code>' + escapeHtml(issueTitle) + '</code>. Locally, record the gap via CLI or MCP:');
    box.innerHTML =
      '<div class="banner-head"><strong>' + escapeHtml(t('gap_preview_title')) + '</strong>' +
      '<button type="button" class="copy-btn" data-copy-target="local-gap-cmd" data-i18n="copy_cli_cmd">' + escapeHtml(t('copy_cli_cmd')) + '</button></div>' +
      '<p class="banner-sub">' + descHtml + '</p>' +
      '<pre id="local-gap-cmd" class="cmd-code">' + escapeHtml(cliCmd) + '</pre>';
    if (shouldScroll && box.scrollIntoView) {
      box.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
    }
    var dynBtn = box.querySelector('[data-copy-target="local-gap-cmd"]');
    if (dynBtn) { attachCopyHandler(dynBtn); }
  }

  function handleGapClick(e) {
    var anchor = e.currentTarget;
    var href = anchor ? (anchor.getAttribute('href') || '') : '';
    if (window.location.protocol === 'file:' && !/^https?:\/\//i.test(href)) {
      e.preventDefault();
      renderLocalGapPreview(true);
    }
  }

  function applyLang(lang) {
    currentLang = lang === 'zh' ? 'zh' : 'en';
    document.documentElement.lang = currentLang === 'zh' ? 'zh-CN' : 'en';
    document.title = t('page_title');

    var textNodes = document.querySelectorAll('[data-i18n]');
    for (var i = 0; i < textNodes.length; i++) {
      var key = textNodes[i].getAttribute('data-i18n');
      if (key && Object.prototype.hasOwnProperty.call(I18N[currentLang], key)) {
        textNodes[i].textContent = I18N[currentLang][key];
      }
    }

    var htmlNodes = document.querySelectorAll('[data-i18n-html]');
    for (var h = 0; h < htmlNodes.length; h++) {
      var hKey = htmlNodes[h].getAttribute('data-i18n-html');
      if (hKey && Object.prototype.hasOwnProperty.call(I18N_HTML[currentLang], hKey)) {
        htmlNodes[h].innerHTML = I18N_HTML[currentLang][hKey];
      }
    }

    var phNodes = document.querySelectorAll('[data-i18n-placeholder]');
    for (var p = 0; p < phNodes.length; p++) {
      var pKey = phNodes[p].getAttribute('data-i18n-placeholder');
      if (pKey && Object.prototype.hasOwnProperty.call(I18N[currentLang], pKey)) {
        phNodes[p].setAttribute('placeholder', I18N[currentLang][pKey]);
      }
    }

    var ariaNodes = document.querySelectorAll('[data-i18n-aria-label]');
    for (var a = 0; a < ariaNodes.length; a++) {
      var aKey = ariaNodes[a].getAttribute('data-i18n-aria-label');
      if (aKey && Object.prototype.hasOwnProperty.call(I18N[currentLang], aKey)) {
        ariaNodes[a].setAttribute('aria-label', I18N[currentLang][aKey]);
      }
    }

    var statPill = document.getElementById('stat-pill');
    if (statPill) {
      var sCount = statPill.getAttribute('data-skills') || (cfg.stats ? cfg.stats.skills : 0);
      var srcCount = statPill.getAttribute('data-sources') || (cfg.stats ? cfg.stats.sources : 0);
      statPill.textContent = formatStats(sCount, srcCount);
    }

    var footerStats = document.getElementById('footer-stats');
    if (footerStats) {
      var fsCount = footerStats.getAttribute('data-skills') || (cfg.stats ? cfg.stats.skills : 0);
      var fSrcCount = footerStats.getAttribute('data-sources') || (cfg.stats ? cfg.stats.sources : 0);
      footerStats.textContent = formatFooterStats(fsCount, fSrcCount);
    }

    var promptBox = document.getElementById('zero-doc-prompt');
    if (promptBox) {
      var promptAttr = currentLang === 'zh' ? 'data-prompt-zh' : 'data-prompt-en';
      var promptText = promptBox.getAttribute(promptAttr) || promptBox.getAttribute('data-prompt-en') || '';
      promptBox.textContent = promptText;
    }

    var scenarioBtns = document.querySelectorAll('[data-scenario]');
    for (var s = 0; s < scenarioBtns.length; s++) {
      var btn = scenarioBtns[s];
      var nameVal = btn.getAttribute(currentLang === 'zh' ? 'data-name-zh' : 'data-name-en') || btn.getAttribute('data-name-en') || '';
      var descVal = btn.getAttribute(currentLang === 'zh' ? 'data-desc-zh' : 'data-desc-en') || btn.getAttribute('data-desc-en') || '';
      if (nameVal) { btn.textContent = nameVal; }
      if (descVal) { btn.setAttribute('title', descVal); }
    }

    var allCopyBtns = document.querySelectorAll('[data-copy-target]');
    for (var cb = 0; cb < allCopyBtns.length; cb++) {
      if (allCopyBtns[cb]._harborCopyTimer) {
        clearTimeout(allCopyBtns[cb]._harborCopyTimer);
        allCopyBtns[cb]._harborCopyTimer = null;
      }
      var cbKey = allCopyBtns[cb].getAttribute('data-i18n');
      if (cbKey) { allCopyBtns[cb].textContent = t(cbKey); }
    }

    var langToggle = document.getElementById('lang-toggle');
    if (langToggle) {
      langToggle.setAttribute('aria-label', t('lang_toggle_label'));
      langToggle.setAttribute('title', t('lang_toggle_label'));
      var opts = langToggle.querySelectorAll('[data-lang-opt]');
      for (var o = 0; o < opts.length; o++) {
        opts[o].classList.toggle('active', opts[o].getAttribute('data-lang-opt') === currentLang);
      }
    }

    if (document.getElementById('local-gap-preview')) {
      renderLocalGapPreview(false);
    }

    if (index) {
      run();
    }
  }

  var langToggleBtn = document.getElementById('lang-toggle');
  if (langToggleBtn) {
    langToggleBtn.addEventListener('click', function () {
      var nextLang = currentLang === 'zh' ? 'en' : 'zh';
      saveLang(nextLang);
      applyLang(nextLang);
    });
  }

  if (gapLink) { gapLink.addEventListener('click', handleGapClick); }
  if (gapLinkTop) { gapLinkTop.addEventListener('click', handleGapClick); }

  // Press '/' anywhere outside an input to focus the Google search bar
  document.addEventListener('keydown', function (e) {
    if (e.key === '/' && input && document.activeElement !== input) {
      var tag = document.activeElement ? document.activeElement.tagName : '';
      if (tag !== 'INPUT' && tag !== 'TEXTAREA') {
        e.preventDefault();
        input.focus();
      }
    }
  });

  var tierBtns = document.querySelectorAll('[data-tier-filter]');
  for (var tb = 0; tb < tierBtns.length; tb++) {
    tierBtns[tb].addEventListener('click', function () {
      activeTier = this.getAttribute('data-tier-filter') || '';
      for (var k = 0; k < tierBtns.length; k++) { tierBtns[k].classList.remove('active'); }
      this.classList.add('active');
      run();
    });
  }

  if (input && results) {
    var timer = null;
    var chips = document.querySelectorAll('[data-scenario]');
    input.addEventListener('input', function () {
      for (var c = 0; c < chips.length; c++) { chips[c].classList.remove('active'); }
      if (timer) { clearTimeout(timer); }
      timer = setTimeout(run, 90);
    });

    for (var i = 0; i < chips.length; i++) {
      chips[i].addEventListener('click', function () {
        var wasActive = this.classList.contains('active');
        for (var c = 0; c < chips.length; c++) { chips[c].classList.remove('active'); }
        if (wasActive) {
          input.value = '';
          run();
          return;
        }
        var id = this.getAttribute('data-scenario');
        var keywords = '';
        for (var sIdx = 0; sIdx < scenarios.length; sIdx++) {
          if (scenarios[sIdx].id === id) {
            keywords = (scenarios[sIdx].keywords || []).join(' ');
            break;
          }
        }
        if (!keywords) { keywords = this.getAttribute('data-keywords') || ''; }
        this.classList.add('active');
        input.value = keywords;
        run();
      });
    }

    applyLang(detectInitialLang());

    if (!index) {
      fetch('search-index.json')
        .then(function (res) {
          if (!res.ok) { throw new Error('HTTP ' + res.status); }
          return res.json();
        })
        .then(function (data) {
          index = data;
          run();
        })
        .catch(function () {
          results.innerHTML = '<div class="empty-state">' + escapeHtml(t('fetch_error')) + '</div>';
        });
    }
  } else {
    applyLang(detectInitialLang());
  }
})();
