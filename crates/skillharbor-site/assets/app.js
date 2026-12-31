(function () {
  'use strict';

  var cfg = window.__HARBOR_CFG__ || {};
  var issueUrl = cfg.issue_url || 'issues/new?template=skill-gap.yml';
  var scenarios = cfg.scenarios || [];
  var CJK_RE = /[\u3400-\u4DBF\u4E00-\u9FFF\uF900-\uFAFF\u3040-\u30FF\uAC00-\uD7AF]/;
  var ALNUM_RE = /[A-Za-z0-9]/;

  var input = document.getElementById('search');
  var results = document.getElementById('results');
  var gapLink = document.getElementById('gap-link');
  var gapLinkTop = document.getElementById('gap-link-top');
  var index = cfg.inline_index || null;
  var activeTier = '';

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

  function tierRank(tier) {
    var t = String(tier || '').toLowerCase();
    if (t === 'corp') { return 0; }
    if (t === 'dept') { return 1; }
    if (t === 'team') { return 2; }
    return 3;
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
      var ra = tierRank(a.tier);
      var rb = tierRank(b.tier);
      if (ra !== rb) { return ra - rb; }
      return a.name.localeCompare(b.name);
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
    for (var t = 0; t < unique.length; t++) {
      var token = unique[t];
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
    var hits = [];
    for (var j = 0; j < ids.length && j < k; j++) {
      hits.push(docToHit(idx.docs[ids[j]], ids[j], scores[ids[j]]));
    }
    return hits;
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
        '<strong>No matching skills found</strong>' +
        '<p class="muted" style="margin:6px 0 0;">Try broadening your search terms, switching governance tiers, or submitting a capability request below.</p>' +
        '</div>';
      return;
    }

    var summaryLabel = q
      ? ('Top ' + hits.length + ' BM25 matches for "' + escapeHtml(q) + '"')
      : ('Showing ' + hits.length + ' vetted skills' + (tierFilter ? (' in tier [' + escapeHtml(tierFilter.toUpperCase()) + ']') : ' across all compliance tiers'));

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
      '<div class="results-header"><span>' + summaryLabel + '</span><span>Metadata budget: &le; 300 tokens</span></div>' +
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
    render(search(index, query, limit, activeTier), query, activeTier);
  }

  function attachCopyHandler(btn) {
    btn.addEventListener('click', function () {
      var targetId = this.getAttribute('data-copy-target');
      var el = targetId ? document.getElementById(targetId) : null;
      if (!el || !navigator.clipboard) { return; }
      var self = this;
      var orig = self.textContent;
      navigator.clipboard.writeText(el.textContent || '').then(function () {
        self.textContent = 'Copied';
        setTimeout(function () { self.textContent = orig; }, 1400);
      });
    });
  }

  var copyBtns = document.querySelectorAll('[data-copy-target]');
  for (var b = 0; b < copyBtns.length; b++) {
    attachCopyHandler(copyBtns[b]);
  }

  function handleGapClick(e) {
    var anchor = e.currentTarget;
    var href = anchor ? (anchor.getAttribute('href') || '') : '';
    if (window.location.protocol === 'file:' && !/^https?:\/\//i.test(href)) {
      e.preventDefault();
      var q = ((input && input.value) ? input.value : '').trim() || 'describe missing capability';
      var issueTitle = '[skill-gap] ' + q;
      var cliCmd = 'harbor gap add "' + q.replace(/"/g, '\\"') + '" --reason "Requested from local static portal"';
      var gapSection = document.querySelector('.gap');
      if (!gapSection) { return; }
      var box = document.getElementById('local-gap-preview');
      if (!box) {
        box = document.createElement('div');
        box.id = 'local-gap-preview';
        box.style.marginTop = '12px';
        box.style.paddingTop = '12px';
        box.style.borderTop = '1px solid #e8eaed';
        gapSection.appendChild(box);
      }
      box.innerHTML =
        '<div class="banner-head"><strong>Local Offline Preview (No Remote GitHub Repo Bound Yet)</strong>' +
        '<button type="button" class="copy-btn" data-copy-target="local-gap-cmd">Copy CLI Command</button></div>' +
        '<p class="banner-sub">Once deployed to GitHub Pages (or configured with <code>site.json</code> / <code>git remote origin</code>), this button opens your repository\'s GitHub Issue form pre-filled with <code>' + escapeHtml(issueTitle) + '</code>. Locally, record the gap via CLI or MCP:</p>' +
        '<pre id="local-gap-cmd" class="cmd-code">' + escapeHtml(cliCmd) + '</pre>';
      box.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
      var dynBtn = box.querySelector('[data-copy-target="local-gap-cmd"]');
      if (dynBtn) { attachCopyHandler(dynBtn); }
    }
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
    input.addEventListener('input', function () {
      if (timer) { clearTimeout(timer); }
      timer = setTimeout(run, 90);
    });

    var chips = document.querySelectorAll('[data-scenario]');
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
        for (var s = 0; s < scenarios.length; s++) {
          if (scenarios[s].id === id) {
            keywords = (scenarios[s].keywords || []).join(' ');
            break;
          }
        }
        if (!keywords) { keywords = this.getAttribute('data-keywords') || ''; }
        this.classList.add('active');
        input.value = keywords;
        run();
      });
    }

    if (index) {
      run();
    } else {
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
          results.innerHTML = '<div class="empty-state">Failed to load search-index.json. Please refresh the page.</div>';
        });
    }
  }
})();
