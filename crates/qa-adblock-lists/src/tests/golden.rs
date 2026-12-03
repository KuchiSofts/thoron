// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the Python checks gave for fixed inputs, before they were removed: the Rust ones must give the same.

pub const PROOF_PAGE_NEWS: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>news</title><script>window.__okl = []; window.__erl = []; window.__real = [];window.__ok = (i) => __okl.push(i); window.__er = (i) => __erl.push(i);</script><link rel="stylesheet" href="/static/site.css?r=run7"><script src="http://ajax.googleapis.com/ajax/libs/jquery/3.7.1/jquery.min.js?r=run7" onload="__ok('jquery')" onerror="__er('jquery')"></script><link rel="stylesheet" href="http://fonts.googleapis.com/css?family=Roboto&r=run7"><script src="http://cdn.jsdelivr.net/npm/lib@1/lib.min.js?r=run7" onload="__ok('jsdelivr')" onerror="__er('jsdelivr')"></script><script src="http://cdn.taboola.com/libtrc/site/loader.js?r=run7" onload="__ok('taboola')" onerror="__er('taboola')"></script><script src="http://sb.scorecardresearch.com/beacon.js?r=run7" onload="__ok('scorecard')" onerror="__er('scorecard')"></script><script src="/static/app.js?r=run7"></script></head><body><h1>news</h1><p>Paragraph 0 of the news page, with enough words to lay out as text.</p><img src="/static/photo0.gif?r=run7" alt="" width="320" height="180"><p>Paragraph 1 of the news page, with enough words to lay out as text.</p><img src="/static/photo1.gif?r=run7" alt="" width="320" height="180"><p>Paragraph 2 of the news page, with enough words to lay out as text.</p><img src="/static/photo2.gif?r=run7" alt="" width="320" height="180"><p>Paragraph 3 of the news page, with enough words to lay out as text.</p><img src="/static/photo3.gif?r=run7" alt="" width="320" height="180"><p>Paragraph 4 of the news page, with enough words to lay out as text.</p><img src="/static/photo4.gif?r=run7" alt="" width="320" height="180"><p>Paragraph 5 of the news page, with enough words to lay out as text.</p><img src="/static/photo5.gif?r=run7" alt="" width="320" height="180"><img src="http://i.ytimg.com/vi/abc/hqdefault.jpg?r=run7" alt="" width="1" height="1"><script src="http://securepubads.g.doubleclick.net/tag/js/gpt.js?r=run7" async onload="__ok('gpt')" onerror="__er('gpt')"></script><script src="http://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js?r=run7" async onload="__ok('adsbygoogle')" onerror="__er('adsbygoogle')"></script><script src="http://c.amazon-adsystem.com/aax2/apstag.js?r=run7" async onload="__ok('apstag')" onerror="__er('apstag')"></script><script src="http://static.criteo.net/js/ld/publishertag.js?r=run7" async onload="__ok('criteo')" onerror="__er('criteo')"></script><script src="http://widgets.outbrain.com/outbrain.js?r=run7" async onload="__ok('outbrain')" onerror="__er('outbrain')"></script><iframe src="http://ib.adnxs.com/ttj?id=1&r=run7" width="300" height="250"></iframe><script src="http://www.googletagmanager.com/gtm.js?id=GTM-X&r=run7" async onload="__ok('gtm')" onerror="__er('gtm')"></script><script src="http://snap.licdn.com/li.lms-analytics/insight.min.js?r=run7" async onload="__ok('linkedin')" onerror="__er('linkedin')"></script><script src="http://static.chartbeat.com/js/chartbeat.js?r=run7" async onload="__ok('chartbeat')" onerror="__er('chartbeat')"></script><script src="http://www.clarity.ms/tag/abc?r=run7" async onload="__ok('clarity')" onerror="__er('clarity')"></script><script>fetch("http://sp.analytics.yahoo.com/spp.pl?a=1&r=run7", {mode: 'no-cors'}).catch(() => {});</script><script>addEventListener('load', () => setTimeout(() => {const n = performance.getEntriesByType('navigation')[0];fetch('/result', {method: 'POST', keepalive: true, body: JSON.stringify({run: "run7", load: n.loadEventStart, dcl: n.domContentLoadedEventStart, ok: window.__okl, er: window.__erl, real: window.__real})});}, 0));</script></body></html>"#;

pub const PROOF_PAGE_RECIPE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>recipe</title><script>window.__okl = []; window.__erl = []; window.__real = [];window.__ok = (i) => __okl.push(i); window.__er = (i) => __erl.push(i);</script><link rel="stylesheet" href="/static/site.css?r=native-ubo-recipe-0"><script src="http://ajax.googleapis.com/ajax/libs/jquery/3.7.1/jquery.min.js?r=native-ubo-recipe-0" onload="__ok('jquery')" onerror="__er('jquery')"></script><link rel="stylesheet" href="http://fonts.googleapis.com/css?family=Roboto&r=native-ubo-recipe-0"><script src="http://cdn.taboola.com/libtrc/site/loader.js?r=native-ubo-recipe-0" onload="__ok('taboola')" onerror="__er('taboola')"></script><script src="/static/app.js?r=native-ubo-recipe-0"></script></head><body><h1>recipe</h1><p>Paragraph 0 of the recipe page, with enough words to lay out as text.</p><img src="/static/photo0.gif?r=native-ubo-recipe-0" alt="" width="320" height="180"><p>Paragraph 1 of the recipe page, with enough words to lay out as text.</p><img src="/static/photo1.gif?r=native-ubo-recipe-0" alt="" width="320" height="180"><p>Paragraph 2 of the recipe page, with enough words to lay out as text.</p><img src="/static/photo2.gif?r=native-ubo-recipe-0" alt="" width="320" height="180"><p>Paragraph 3 of the recipe page, with enough words to lay out as text.</p><img src="/static/photo3.gif?r=native-ubo-recipe-0" alt="" width="320" height="180"><p>Paragraph 4 of the recipe page, with enough words to lay out as text.</p><img src="/static/photo4.gif?r=native-ubo-recipe-0" alt="" width="320" height="180"><p>Paragraph 5 of the recipe page, with enough words to lay out as text.</p><img src="/static/photo5.gif?r=native-ubo-recipe-0" alt="" width="320" height="180"><script src="http://code.jquery.com/ui/1.13.2/jquery-ui.min.js?r=native-ubo-recipe-0" async onload="__ok('jqueryui')" onerror="__er('jqueryui')"></script><img src="http://i.ytimg.com/vi/abc/hqdefault.jpg?r=native-ubo-recipe-0" alt="" width="1" height="1"><script src="http://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js?r=native-ubo-recipe-0" async onload="__ok('adsbygoogle')" onerror="__er('adsbygoogle')"></script><script src="http://securepubads.g.doubleclick.net/tag/js/gpt.js?r=native-ubo-recipe-0" async onload="__ok('gpt')" onerror="__er('gpt')"></script><script src="http://static.criteo.net/js/ld/publishertag.js?r=native-ubo-recipe-0" async onload="__ok('criteo')" onerror="__er('criteo')"></script><script src="http://www.googletagmanager.com/gtm.js?id=GTM-X&r=native-ubo-recipe-0" async onload="__ok('gtm')" onerror="__er('gtm')"></script><script src="http://snap.licdn.com/li.lms-analytics/insight.min.js?r=native-ubo-recipe-0" async onload="__ok('linkedin')" onerror="__er('linkedin')"></script><script src="http://static.hotjar.com/c/hotjar-1.js?r=native-ubo-recipe-0" async onload="__ok('hotjar')" onerror="__er('hotjar')"></script><script src="http://analytics.tiktok.com/i18n/pixel/events.js?r=native-ubo-recipe-0" async onload="__ok('tiktok')" onerror="__er('tiktok')"></script><script src="http://cdn.segment.com/analytics.js/v1/x/analytics.min.js?r=native-ubo-recipe-0" async onload="__ok('segment')" onerror="__er('segment')"></script><script>addEventListener('load', () => setTimeout(() => {const n = performance.getEntriesByType('navigation')[0];fetch('/result', {method: 'POST', keepalive: true, body: JSON.stringify({run: "native-ubo-recipe-0", load: n.loadEventStart, dcl: n.domContentLoadedEventStart, ok: window.__okl, er: window.__erl, real: window.__real})});}, 0));</script></body></html>"#;

pub const PROOF_PAGE_BLOG: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>blog</title><script>window.__okl = []; window.__erl = []; window.__real = [];window.__ok = (i) => __okl.push(i); window.__er = (i) => __erl.push(i);</script><link rel="stylesheet" href="/static/site.css?r=xé"><link rel="stylesheet" href="http://fonts.googleapis.com/css?family=Roboto&r=xé"><script src="http://cdn.jsdelivr.net/npm/lib@1/lib.min.js?r=xé" onload="__ok('jsdelivr')" onerror="__er('jsdelivr')"></script><script src="/static/app.js?r=xé"></script></head><body><h1>blog</h1><p>Paragraph 0 of the blog page, with enough words to lay out as text.</p><img src="/static/photo0.gif?r=xé" alt="" width="320" height="180"><p>Paragraph 1 of the blog page, with enough words to lay out as text.</p><img src="/static/photo1.gif?r=xé" alt="" width="320" height="180"><p>Paragraph 2 of the blog page, with enough words to lay out as text.</p><img src="/static/photo2.gif?r=xé" alt="" width="320" height="180"><p>Paragraph 3 of the blog page, with enough words to lay out as text.</p><img src="/static/photo3.gif?r=xé" alt="" width="320" height="180"><p>Paragraph 4 of the blog page, with enough words to lay out as text.</p><img src="/static/photo4.gif?r=xé" alt="" width="320" height="180"><p>Paragraph 5 of the blog page, with enough words to lay out as text.</p><img src="/static/photo5.gif?r=xé" alt="" width="320" height="180"><script src="http://stackpath.bootstrapcdn.com/bootstrap/4.5.2/js/bootstrap.min.js?r=xé" async onload="__ok('bootstrap')" onerror="__er('bootstrap')"></script><script src="http://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js?r=xé" async onload="__ok('adsbygoogle')" onerror="__er('adsbygoogle')"></script><script src="http://www.googletagmanager.com/gtm.js?id=GTM-X&r=xé" async onload="__ok('gtm')" onerror="__er('gtm')"></script><script src="http://snap.licdn.com/li.lms-analytics/insight.min.js?r=xé" async onload="__ok('linkedin')" onerror="__er('linkedin')"></script><script src="http://cdn.segment.com/analytics.js/v1/x/analytics.min.js?r=xé" async onload="__ok('segment')" onerror="__er('segment')"></script><script src="http://static.hotjar.com/c/hotjar-1.js?r=xé" async onload="__ok('hotjar')" onerror="__er('hotjar')"></script><script>addEventListener('load', () => setTimeout(() => {const n = performance.getEntriesByType('navigation')[0];fetch('/result', {method: 'POST', keepalive: true, body: JSON.stringify({run: "x\u00e9", load: n.loadEventStart, dcl: n.domContentLoadedEventStart, ok: window.__okl, er: window.__erl, real: window.__real})});}, 0));</script></body></html>"#;

pub const PROOF_RULES: &str = r#"MAP ad.doubleclick.net 127.0.0.1:4321, MAP ajax.googleapis.com 127.0.0.1:4321, MAP analytics.tiktok.com 127.0.0.1:4321, MAP bidder.criteo.com 127.0.0.1:4321, MAP c.amazon-adsystem.com 127.0.0.1:4321, MAP cdn.jsdelivr.net 127.0.0.1:4321, MAP cdn.segment.com 127.0.0.1:4321, MAP cdn.taboola.com 127.0.0.1:4321, MAP code.jquery.com 127.0.0.1:4321, MAP fonts.googleapis.com 127.0.0.1:4321, MAP googleads.g.doubleclick.net 127.0.0.1:4321, MAP i.ytimg.com 127.0.0.1:4321, MAP ib.adnxs.com 127.0.0.1:4321, MAP pagead2.googlesyndication.com 127.0.0.1:4321, MAP pixel.quantserve.com 127.0.0.1:4321, MAP px.ads.linkedin.com 127.0.0.1:4321, MAP sb.scorecardresearch.com 127.0.0.1:4321, MAP secure.quantserve.com 127.0.0.1:4321, MAP securepubads.g.doubleclick.net 127.0.0.1:4321, MAP snap.licdn.com 127.0.0.1:4321, MAP sp.analytics.yahoo.com 127.0.0.1:4321, MAP stackpath.bootstrapcdn.com 127.0.0.1:4321, MAP static.chartbeat.com 127.0.0.1:4321, MAP static.criteo.net 127.0.0.1:4321, MAP static.hotjar.com 127.0.0.1:4321, MAP tpc.googlesyndication.com 127.0.0.1:4321, MAP widgets.outbrain.com 127.0.0.1:4321, MAP www.clarity.ms 127.0.0.1:4321, MAP www.googletagmanager.com 127.0.0.1:4321, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"#;

pub const PROOF_EXPECTED: &str = r#"{'news': ['jquery', 'fonts', 'jsdelivr', 'ytimg', 'taboola', 'scorecard', 'gpt', 'adsbygoogle', 'apstag', 'criteo', 'outbrain', 'adnxs', 'gtm', 'linkedin', 'chartbeat', 'clarity', 'yahoo', 'dc-pixel', 'dc-frame', 'gads-frame', 'simgad', 'criteo-bid', 'quant', 'quant-pixel', 'li-collect'], 'recipe': ['jquery', 'fonts', 'jqueryui', 'ytimg', 'adsbygoogle', 'gpt', 'criteo', 'taboola', 'gtm', 'linkedin', 'hotjar', 'tiktok', 'segment', 'gads-frame', 'simgad', 'dc-pixel', 'dc-frame', 'criteo-bid', 'quant', 'quant-pixel', 'li-collect'], 'blog': ['fonts', 'bootstrap', 'jsdelivr', 'adsbygoogle', 'gtm', 'linkedin', 'segment', 'hotjar', 'gads-frame', 'simgad', 'quant', 'quant-pixel', 'li-collect']}"#;

pub const PROOF_URLS: &str = r#"['http://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js?r=r1', 'http://securepubads.g.doubleclick.net/tag/js/gpt.js?r=r1', 'http://c.amazon-adsystem.com/aax2/apstag.js?r=r1', 'http://static.criteo.net/js/ld/publishertag.js?r=r1', 'http://cdn.taboola.com/libtrc/site/loader.js?r=r1', 'http://widgets.outbrain.com/outbrain.js?r=r1', 'http://ib.adnxs.com/ttj?id=1&r=r1', 'http://googleads.g.doubleclick.net/pagead/ads?client=ca-pub-1&r=r1', 'http://ad.doubleclick.net/ddm/adi/x?r=r1', 'http://ad.doubleclick.net/ddm/ad/x.gif?r=r1', 'http://tpc.googlesyndication.com/simgad/123?r=r1', 'http://bidder.criteo.com/cdb?ptv=1&r=r1', 'http://www.googletagmanager.com/gtm.js?id=GTM-X&r=r1', 'http://secure.quantserve.com/quant.js?r=r1', 'http://pixel.quantserve.com/pixel?r=r1', 'http://snap.licdn.com/li.lms-analytics/insight.min.js?r=r1', 'http://px.ads.linkedin.com/collect?pid=1&r=r1', 'http://sb.scorecardresearch.com/beacon.js?r=r1', 'http://static.chartbeat.com/js/chartbeat.js?r=r1', 'http://static.hotjar.com/c/hotjar-1.js?r=r1', 'http://www.clarity.ms/tag/abc?r=r1', 'http://analytics.tiktok.com/i18n/pixel/events.js?r=r1', 'http://cdn.segment.com/analytics.js/v1/x/analytics.min.js?r=r1', 'http://sp.analytics.yahoo.com/spp.pl?a=1&r=r1', 'http://cdn.jsdelivr.net/npm/lib@1/lib.min.js?r=r1', 'http://code.jquery.com/ui/1.13.2/jquery-ui.min.js?r=r1', 'http://ajax.googleapis.com/ajax/libs/jquery/3.7.1/jquery.min.js?r=r1', 'http://fonts.googleapis.com/css?family=Roboto&r=r1', 'http://i.ytimg.com/vi/abc/hqdefault.jpg?r=r1', 'http://stackpath.bootstrapcdn.com/bootstrap/4.5.2/js/bootstrap.min.js?r=r1']"#;

pub const PROOF_MD_TURNS: &str = r#"# Native ad blocking: proof measurements (158.0.0.0)

Generated by `thoron-qa-adblock-lists adblock-proof`: three ad-heavy local test pages, fully offline, throwaway
profiles. Load time is the median of 15 loads per page, summed over the pages; every
answer from a mapped host is held back 40 ms to stand in for the network.
The configurations were measured in 3 turns, one after the other in each turn, so a machine that
gets busier or calmer during the run touches all of them alike.

| Configuration | Ads and trackers through | Needed resources blocked | Stand-ins served | Load, ms (worst spread) | CPU, s per load | Memory 1 tab, MB | Memory 20 tabs, MB |
|---|---|---|---|---|---|---|---|
| control | invalid: the control run is invalid | | | | | | |
| ubo | 2 of 40 | 0 | 12 | 80.0 (4.0 %) | 0.2 | 300.0 | 900.0 |
| native | 2 of 40 | 0 | 12 | 70.5 (4.0 %) | 0.2 | 300.0 | 900.0 |

## native against uBlock Origin alone

| Target | Rule | Value | uBlock Origin | Met |
|---|---|---|---|---|
| blocking | no more ad and tracker requests get through | 2 | 2 | yes |
| load time | at least 10 % faster | 70.5 | 80.0 | yes |
| cpu | lower | 0.2 | 0.2 | no |
| memory, 1 tab | not more | 300.0 | 300.0 | yes |
| memory, 20 tabs | not more | 900.0 | 900.0 | yes |
| breakage (test pages) | no needed resource newly blocked | 0 | 0 | yes |
| stand-ins | no fewer blocked scripts answered with a harmless stand-in | 12 | 12 | yes |
"#;

pub const PROOF_MD_PLAIN: &str = r#"# Native ad blocking: proof measurements ()

Generated by `thoron-qa-adblock-lists adblock-proof`: three ad-heavy local test pages, fully offline, throwaway
profiles. Load time is the median of 5 loads per page, summed over the pages; every
answer from a mapped host is held back 0 ms to stand in for the network.

| Configuration | Ads and trackers through | Needed resources blocked | Stand-ins served | Load, ms (worst spread) | CPU, s per load | Memory 1 tab, MB | Memory 20 tabs, MB |
|---|---|---|---|---|---|---|---|
| ubo | invalid: no result | | | | | | |
"#;

pub const PROOF_VERDICT: &str = r#"[{"target": "blocking", "rule": "no more ad and tracker requests get through", "value": 2, "ubo": 2, "met": true}, {"target": "load time", "rule": "at least 10 % faster", "value": 70.5, "ubo": 80.0, "met": true}, {"target": "cpu", "rule": "lower", "value": 0.2, "ubo": 0.2, "met": false}, {"target": "memory, 1 tab", "rule": "not more", "value": 300.0, "ubo": 300.0, "met": true}, {"target": "memory, 20 tabs", "rule": "not more", "value": 900.0, "ubo": 900.0, "met": true}, {"target": "breakage (test pages)", "rule": "no needed resource newly blocked", "value": 0, "ubo": 0, "met": true}, {"target": "stand-ins", "rule": "no fewer blocked scripts answered with a harmless stand-in", "value": 12, "ubo": 12, "met": true}]"#;

pub const PROOF_COUNT: &str =
    r#"{"possible": 21, "reached": 2, "reached_ids": ["dc-pixel", "gpt"], "needed_missing": ["jsdelivr", "ytimg"]}"#;

pub const PROOF_RESULT_CONTROL: &str = r#"{
  "valid": false,
  "pages": {
    "news": {
      "possible": 21,
      "reached": 1,
      "reached_ids": [
        "gpt"
      ],
      "needed_missing": [
        "jsdelivr",
        "ytimg"
      ],
      "stand_ins": [
        "chartbeat"
      ],
      "load_ms": {
        "median": 100.0,
        "spread_pct": 30.2,
        "range": 30.25,
        "runs": 3,
        "repeatable": false,
        "values": [
          100.0,
          120.5,
          90.2
        ]
      }
    },
    "recipe": {
      "possible": 17,
      "reached": 1,
      "reached_ids": [
        "taboola"
      ],
      "needed_missing": [
        "fonts",
        "jquery",
        "jqueryui",
        "ytimg"
      ],
      "stand_ins": [],
      "load_ms": {
        "median": 80.0,
        "spread_pct": 1.2,
        "range": 1.0,
        "runs": 3,
        "repeatable": true,
        "values": [
          80.0,
          80.0,
          81.0
        ]
      }
    },
    "blog": {
      "possible": 10,
      "reached": 1,
      "reached_ids": [
        "gtm"
      ],
      "needed_missing": [
        "bootstrap",
        "jsdelivr"
      ],
      "stand_ins": [
        "segment"
      ],
      "load_ms": {
        "median": 55.5,
        "spread_pct": 18.0,
        "range": 10.0,
        "runs": 3,
        "repeatable": false,
        "values": [
          50.0,
          60.0,
          55.5
        ]
      }
    }
  },
  "possible": 48,
  "reached": 3,
  "needed_missing": 8,
  "stand_ins": 2,
  "load_ms": 235.5,
  "load_spread_pct": 30.2,
  "cpu_s_per_load": 1.372,
  "memory_mb_1": 305.6,
  "memory_mb_20": 925.0,
  "memory_values": {
    "1": [
      300.1,
      310.0,
      305.6
    ],
    "20": [
      900.0,
      950.2,
      925.0
    ]
  },
  "error": "without a blocker these requests did not arrive: adnxs, adsbygoogle, adsbygoogle, adsbygoogle, apstag, bootstrap, chartbeat, clarity, criteo, criteo, criteo-bid, criteo-bid, dc-frame, dc-frame, dc-pixel, dc-pixel, fonts, fonts, gads-frame, gads-frame, gads-frame, gpt, gtm, gtm, gtm, hotjar, hotjar, jquery, jqueryui, jsdelivr, jsdelivr, li-collect, li-collect, li-collect, linkedin, linkedin, linkedin, outbrain, quant, quant, quant, quant-pixel, quant-pixel, quant-pixel, scorecard, segment, segment, simgad, simgad, simgad, taboola, taboola, tiktok, yahoo, ytimg, ytimg"
}"#;

pub const PROOF_RESULT_NATIVE: &str = r#"{"valid": true, "pages": {"news": {"possible": 21, "reached": 0, "reached_ids": [], "needed_missing": ["fonts", "jquery", "jsdelivr", "ytimg"], "stand_ins": [], "load_ms": {"median": 100.0, "spread_pct": 30.2, "range": 30.25, "runs": 3, "repeatable": false, "values": [100.0, 120.5, 90.2]}}, "recipe": {"possible": 17, "reached": 0, "reached_ids": [], "needed_missing": ["fonts", "jquery", "jqueryui", "ytimg"], "stand_ins": [], "load_ms": {"median": 80.0, "spread_pct": 1.2, "range": 1.0, "runs": 3, "repeatable": true, "values": [80.0, 80.0, 81.0]}}, "blog": {"possible": 10, "reached": 0, "reached_ids": [], "needed_missing": ["bootstrap", "fonts", "jsdelivr"], "stand_ins": [], "load_ms": {"median": 55.5, "spread_pct": 18.0, "range": 10.0, "runs": 3, "repeatable": false, "values": [50.0, 60.0, 55.5]}}}, "possible": 48, "reached": 0, "needed_missing": 11, "stand_ins": 0, "load_ms": 235.5, "load_spread_pct": 30.2, "cpu_s_per_load": 0.111, "memory_mb_1": 305.6, "memory_mb_20": 925.0, "memory_values": {"1": [300.1, 310.0, 305.6], "20": [900.0, 950.2, 925.0]}}"#;

pub const BREAKAGE_SITE_LIST: &str = r#"# The first 2 domains of the Tranco list Y895G (2026-11-10, https://tranco-list.eu/list/Y895G)
# whose home page is a real page on the same site (HTML, at least 20 KB, with a title),
# leaving out: astrumu.io (its page names no product or company; ranked by traffic from software, not visits).
# 2 more left out on request (--exclude), not named here.
# Tranco: Le Pochat et al., NDSS 2019.
# Picked by thoron-qa-adblock-lists adblock-breakage list.
a.com
b.org
"#;

pub const BREAKAGE_INNER_LIST: &str = r#"# One page beyond the home page of each site of top.txt: the most article-like link of the home
# page that stays on the site, found with no blocker; the address without its query.
# Picked by thoron-qa-adblock-lists adblock-breakage inner.
# No such link on: b.example, c.example.
https://a.example/x/one-story
"#;

pub const BREAKAGE_TIMING_SUMMARY: &str = r#"[{"round": 1, "pages": 2, "ubo_ms": 1500.0, "native_ms": 1350.0, "ratio": 0.9, "native_faster": 2}, {"round": 2, "pages": 2, "ubo_ms": 600.0, "native_ms": 600.0, "ratio": 0.9874999999999999, "native_faster": 1}, {"round": 3, "pages": 0, "ubo_ms": null, "native_ms": null, "ratio": null, "native_faster": 0}]"#;

pub const BREAKAGE_TIMING_MD: &str = r#"# Native ad blocking: load times on the real network (unknown version)

Generated by `thoron-qa-adblock-lists adblock-breakage time` on the 3 pages of top.txt: uBlock Origin alone and the native
engine alone, each in its own throwaway profile, both open at once and taking turns page by page
(which goes first changes every page and every round). The time is from the start of the
navigation to the end of the load event; round 1 starts with empty caches. A ratio below 1 means
the native engine was faster.

| Round | Pages | uBlock Origin, median ms | Native, median ms | Median ratio | Native faster on |
|---|---|---|---|---|---|
| 1 | 2 | 1500.0 | 1350.0 | 0.900 | 2 of 2 |
| 2 | 2 | 600.0 | 600.0 | 0.987 | 1 of 2 |
| 3 | 0 | None | None | - | 0 of 0 |
"#;

pub const BREAKAGE_MD: &str = r#"# Native ad blocking: breakage on popular sites (158)

Generated by `thoron-qa-adblock-lists adblock-breakage` on the 3 sites of Tranco list Y895G, each loaded
in a new tab of a throwaway profile per configuration. A site is flagged when a configuration does worse
than uBlock Origin alone, and only when a second load repeats it. Flags are leads to check by hand.

## native against uBlock Origin alone

2 of 3 sites flagged (sites where uBlock Origin itself failed to load are not judged).

| Site | Flags | Blocked (uBlock Origin / this) |
|---|---|---|
| b.com | more script errors (5 vs 1) | 4 / 6 |
| a.com (a page beyond the home page) | first-party requests blocked: a.com, www.a.com; less text (300 vs 900) | 1 / 2 |

## native+ubo against uBlock Origin alone

0 of 2 sites flagged (sites where uBlock Origin itself failed to load are not judged).

## Requests blocked in all

| Configuration | Blocked |
|---|---|
| ubo | 5 |
| native | 8 |
| native+ubo | 10 |
"#;

pub const BREAKAGE_SUMMARY: &str = r#"{"loaded": false, "blocked": 3, "first_party_blocked": ["static.a.com/ads/s*/b.js", "www.a.com/app.js"], "exceptions": 0, "text": 7, "error": null}"#;

pub const BREAKAGE_TITLES: &str = r#"["", "a & b AA\ufffd\u20ac\u00acit; &x", "\ufffd caf\u00e9", "\ufffd\ufffd<"]"#;

pub const BACKUP_DEFAULT_PROBLEMS: &str = r#"['reset: the setting block-csp-reports is on', 'reset: the setting default-fonts is on', 'reset: the largest media size is 300 kB, not 50', "reset: the theme is 'dark', not 'auto'", "reset: the accent colour is '#fff'", "reset: toolbar-position is 'menu', not 'extensions'", 'reset: the setting auto-update is off', "reset: own rules are left: '||mine-backup.test^\\n'", "reset: sites are still allowed: ['[*.]allowed-backup.test']", "reset: switches are left: {'switch-backup.test': ['-fonts', 'popups']}", "reset: lists are still off: ['easyprivacy']"]"#;

pub const BACKUP_CHANGED_PROBLEMS: &str = r#"['x: the setting block-csp-reports is not on', 'x: the setting default-fonts is not on', 'x: the badge setting is not on', 'x: own rules are None', 'x: allowed-backup.test is not allowed', 'x: the switches of switch-backup.test are None', 'x: the list easyprivacy is not off']"#;

pub const BACKUP_UBO_FILE: &str = r#"{
  "timeStamp": 1790000000000,
  "version": "1.60.0",
  "userSettings": {
    "prefetchingDisabled": true,
    "noRemoteFonts": true,
    "showIconBadge": false,
    "largeMediaSize": 80,
    "uiTheme": "dark"
  },
  "selectedFilterLists": [
    "user-filters",
    "ublock-filters",
    "ublock-badware",
    "ublock-privacy",
    "ublock-unbreak",
    "ublock-quick-fixes",
    "easylist",
    "urlhaus-1",
    "XYZ-0"
  ],
  "hiddenSettings": {
    "suspendUntilListsAreLoaded": false
  },
  "whitelist": [
    "chrome-extension-scheme",
    "moz-extension-scheme",
    "trusted-ubo.test"
  ],
  "dynamicFilteringString": "behind-the-scene * * noop\n",
  "urlFilteringString": "",
  "hostnameSwitchesString": "no-large-media: behind-the-scene false\nno-popups: popups-ubo.test true\n",
  "userFilters": "||mine-ubo.test^\nexample.com##.ubo-banner\n"
}"#;

pub const BACKUP_UBLOCK_PROBLEMS: &str = r#"['ublock: the setting prefetch is None, not True', 'ublock: the setting default-fonts is None, not True', "ublock: the setting theme is None, not 'dark'", 'ublock: own filters are None', "ublock: the lists off are ['x'], not only easyprivacy (and never Thoron's phishing list)", 'ublock: trusted-ubo.test is not trusted', "ublock: uBlock Origin's own entries came over: ['moz-extension-scheme']", 'ublock: the switches of popups-ubo.test are None', "ublock: the page said 'nothing'"]"#;

pub const LIVE_UPDATE_PROBLEMS: &str = r#"['update: "Update now" answered None', "update: easylist was not taken in: 'kept: download failed'", 'update: x was not taken in: None', 'update: y was not taken in: None']"#;

pub const LIVE_RULES_PROBLEMS: &str = r#"['rules: easylist holds only 12 rules', 'rules: x holds only True rules', 'rules: y holds only 50.5 rules', 'rules: the lists hold 13 rules together']"#;

pub const LIVE_SWITCH_PROBLEMS: &str = r#"['switch: the menu says None', 'switch: switched off in the menu, EasyPrivacy is 0 for the blocker', 'switch: switched on again, EasyPrivacy is None for the blocker']"#;

pub const LIVE_ADD_PROBLEMS: &str = r#"["add: the menu says 'x'", "add: the menu shows [{'name': 'a', 'remove': False}] as the new list", 'add: the list is still there after it was removed']"#;

pub const MENULISTS_SHOWN: &str = r#"['shown: the menu lists 1 lists', 'shown: a built-in list has no switch', 'shown: a list has no rule count', 'shown: the section says None about how many are on']"#;

pub const RESOURCES_SHIPPED: &str = r#"[{"name": "noop.js", "aliases": [], "kind": {"mime": "application/javascript"}, "content": "KGZ1bmN0aW9uKCkge30pKCk7", "x": 1.5e+20}]"#;

pub const RESOURCES_WITH_MARK: &str = r#"[{"name": "noop.js", "aliases": [], "kind": {"mime": "application/javascript"}, "content": "KGZ1bmN0aW9uKCkge30pKCk7", "x": 1.5e+20}, {"name": "thoron-resources-mark.js", "aliases": [], "kind": {"mime": "application/javascript"}, "content": "ZnVuY3Rpb24gdGhvcm9uUmVzb3VyY2VzTWFyaygpIHsgZG9jdW1lbnQuZG9jdW1lbnRFbGVtZW50LnNldEF0dHJpYnV0ZSgnZGF0YS10aG9yb24tcmVzb3VyY2VzJywgJ0EnKTsgfQ=="}]"#;

pub const RESOURCES_STEP: &str = r#"["s: the page is marked None, not 'A'", "s: the stored update is None, not '1'"]"#;

pub const TRUST_STEP: &str = r#"['off: the plain scriptlet did not set its item (None)', "off: the trusted scriptlet set its item ('yes') with the setting off"]"#;

pub const I18N_LANG: &str = r#"["es: menu: the page is lang 'EN', dir None", "es: menu: not translated: 'Save 0'", "es: menu: not translated: 'Save 1'", "es: menu: not translated: 'Save 2'", "es: menu: not translated: 'Save 3'", "es: menu: not translated: 'Save 4'", "es: menu: not translated: 'Save 5'", "es: menu: not translated: 'Save 6'", "es: menu: not translated: 'Save 7'", "es: menu: not translated: 'Save 8'", "es: menu: not translated: 'Save 9'", "es: menu: not translated: 'Save 10'", "es: menu: not translated: 'Save 11'", "es: menu: not translated: 'Save 12'", "es: menu: not translated: 'Save 13'", "es: menu: not translated: 'Save 14'", 'es: menu: and 3 more']"#;

pub const I18N_ENGLISH: &str =
    r#"["english: menu: the page is lang 'es', dir None", 'english: menu: only 0 texts were read']"#;

pub const ICON_POSITIONS: &str = r#"[[], ["position: 'next to the menu', but the shield is not right before it (['Thoron adblock: 0 bloc', 'Thoron Labs - pinned', 'Sign in to Thoron?', 'Thoron'])"], [], ["position: 'at the far end', but the shield is icon 1 of 3 (['Thoron adblock: 0 bloc', 'Share', 'Bookmark this tab'])"], [], []]"#;

pub const ICON_MENU: &str = r#"['again: the menu was closed and did not open on click(s) [2, 3, 4, 5, 6] of 6', 'again: the browser did not answer after some clicks ([True, False])']"#;

pub const ICON_SLOW: &str = r#"['fast: the menu took [1400, 1001] ms to open (more than 1000 ms)']"#;

pub const ICON_PLACE: &str = r#"["place: with 'toolbar', the address bar still has a shield", "place: with 'toolbar', the toolbar has no shield"]"#;

pub const ICON_SET_PLACE: &str = r#"(() => { const s = document.getElementById('shield-place'); s.value = 'toolbar'; s.dispatchEvent(new Event('change')); return s.value; })()"#;

pub const ICON_SET_CHOICE: &str = r#"(() => { const s = document.getElementById('toolbar-position'); s.value = 'menu'; s.dispatchEvent(new Event('change')); return s.value; })()"#;

pub const ICON_AD_IMAGE: &str = r#"(() => { const i = new Image(); i.src = 'http://ads.example/ad.png?' + Date.now(); document.body.append(i); return 1; })()"#;

pub const CONTEXT_PROBLEMS: &str = r#"[["subscribe: 'Subscribe to filter list' is not in the menu of the link (['Back'])"], ["subscribe: the page does not ask about the list ({'shown': True, 'url': 'x'})"], ["frame: no rule for the frame's element in My filters ('a')"], ['large media: the bars of stopped media were None then 0, not 1 then 0', 'large media: the video was not let through ([True] then [True])'], ["off: 'Block element' is still in the menu with its setting off"], ['off: the context menu did not open'], ["no rule for the clicked element in My filters ('x')", 'the clicked element is None after a reload']]"#;

pub const CONTEXT_INVOKE_FRAME: &str = r#"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$mine = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ProcessIdProperty, [int]$env:THORON_PID)
$items = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::MenuItem)
$cond = New-Object System.Windows.Automation.AndCondition($mine, $items)
$item = $null
for ($i = 0; $i -lt 24 -and -not $item; $i++) {
  $item = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond) |
      Where-Object { $_.Current.Name.StartsWith('Block element in frame') } | Select-Object -First 1
  if (-not $item) { Start-Sleep -Milliseconds 250 }
}
if (-not $item) { 'no item'; exit 1 }
$item.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
'chosen'
"#;

pub const WINSEC: &str = r#"["front: the stand-in Windows Security window stayed behind the browser's window", "others: an ordinary window was brought in front of the browser's window too"]"#;

pub const UNESCAPE: &str = r#"["&&&x\u00acit;\u2209A\ufffd\ufffd\ufffd\r\u20acAx&#;&#x;&", "<<>\"'\u00a0\t\n\u2009\u200c&unknownname;&a\ufffd", "\u00e2\u00e2\u223e\u0333\u2267\u0338"]"#;
