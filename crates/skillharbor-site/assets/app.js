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
  var index = null;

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

  function search(idx, query, k) {
    if (!idx || !idx.docs || !idx.docs.length || k <= 0) { return []; }
    var tokens = tokenize(query);
    if (!tokens.length) { return []; }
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
      var doc = idx.docs[ids[j]];
      hits.push({
        doc_id: ids[j],
        name: doc.name,
        description: doc.description,
        score: scores[ids[j]],
        source: doc.source,
        scenarios: doc.scenarios || []
      });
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

  function render(hits, query) {
    if (!results) { return; }
    var q = (query || '').trim();
    if (!q) {
      results.innerHTML = '<p class="muted">输入关键词搜索，或点击上方场景开始探索。</p>';
      return;
    }
    if (!hits.length) {
      results.innerHTML = '<p class="muted">没有找到匹配的 skill，可以点击下方链接提交需求。</p>';
      return;
    }
    var html = '';
    for (var i = 0; i < hits.length; i++) {
      var hit = hits[i];
      var chips = '';
      for (var j = 0; j < hit.scenarios.length; j++) {
        chips += '<span class="chip chip-scenario">' + escapeHtml(hit.scenarios[j]) + '</span>';
      }
      html += '<article class="card">' +
        '<header class="card-head">' +
        '<a class="card-title" href="skills/' + encodeURIComponent(hit.name) + '/index.html">' +
        escapeHtml(hit.name) + '</a>' +
        '<span class="badge badge-source">' + escapeHtml(hit.source) + '</span>' +
        '</header>' +
        '<p class="card-desc">' + escapeHtml(hit.description) + '</p>' +
        (chips ? '<div class="chips">' + chips + '</div>' : '') +
        '</article>';
    }
    results.innerHTML = html;
  }

  function updateGapLink(query) {
    if (!gapLink) { return; }
    var q = (query || '').trim();
    if (q) {
      gapLink.setAttribute('href', issueUrl + '&title=' + encodeURIComponent('[skill-gap] ' + q));
    } else {
      gapLink.setAttribute('href', issueUrl);
    }
  }

  function run() {
    if (!input) { return; }
    var query = input.value || '';
    updateGapLink(query);
    if (!index) { return; }
    render(search(index, query, 10), query);
  }

  if (input && results) {
    var timer = null;
    input.addEventListener('input', function () {
      if (timer) { clearTimeout(timer); }
      timer = setTimeout(run, 120);
    });

    var chips = document.querySelectorAll('[data-scenario]');
    for (var i = 0; i < chips.length; i++) {
      chips[i].addEventListener('click', function () {
        var id = this.getAttribute('data-scenario');
        var keywords = '';
        for (var s = 0; s < scenarios.length; s++) {
          if (scenarios[s].id === id) {
            keywords = (scenarios[s].keywords || []).join(' ');
            break;
          }
        }
        if (!keywords) { keywords = this.getAttribute('data-keywords') || ''; }
        for (var c = 0; c < chips.length; c++) { chips[c].classList.remove('active'); }
        this.classList.add('active');
        input.value = keywords;
        run();
        input.focus();
      });
    }

    fetch('search-index.json')
      .then(function (res) {
        if (!res.ok) { throw new Error('HTTP ' + res.status); }
        return res.json();
      })
      .then(function (data) {
        index = data;
        if ((input.value || '').trim()) { run(); }
      })
      .catch(function () {
        results.innerHTML = '<p class="muted">搜索索引加载失败，请刷新重试。</p>';
      });
  }
})();
