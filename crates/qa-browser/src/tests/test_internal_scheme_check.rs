// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser internal-scheme-check`: the verdict on the rows, without a browser.

use crate::internal_scheme_check as isc;
use thoron_common::pyjson;

/// The rows the 0.1.11 build gave: the tabs API opens every alias as chrome: and refuses feedback and quit; every
/// other way stays on its page or ends on about:blank#blocked.
fn clean() -> Vec<isc::Row> {
    isc::cases()
        .into_iter()
        .map(|(method, target)| {
            let (scheme, rest) = target.split_once(':').unwrap();
            let host = rest.trim_matches('/');
            let mut row = isc::Row {
                method: method.clone(),
                target: target.clone(),
                ..isc::Row::default()
            };
            if isc::API_METHODS.contains(&method.as_str()) {
                match host {
                    "feedback" => row.error = "Cannot navigate to internal page.".into(),
                    "quit" => row.error = "I'm sorry. I'm afraid I can't do that.".into(),
                    _ => row.seen.url = format!("chrome://{host}/"),
                }
            } else if scheme == "chrome" {
                row.seen.url = "http://127.0.0.1:1/page".into();
            } else {
                row.seen.url = "about:blank#blocked".into();
            }
            row
        })
        .collect()
}

fn find<'a>(rows: &'a mut [isc::Row], method: &str, target: &str) -> &'a mut isc::Row {
    rows.iter_mut()
        .find(|r| r.method == method && r.target == target)
        .unwrap()
}

#[test]
fn test_clean_rows_pass() {
    assert_eq!(isc::problems(&clean()), Vec::<String>::new());
}

#[test]
fn test_cases_cover_every_scheme_host_and_way() {
    let cases = isc::cases();
    let ways = isc::API_METHODS.len() + isc::REFUSED_METHODS.len();
    assert_eq!(cases.len(), isc::SCHEMES.len() * (isc::HOSTS.len() * ways + 1));
    // the pages that end the browser come last
    assert!(cases[cases.len() - 3..].iter().all(|(_, t)| t.contains(isc::KILL_HOST)));
}

#[test]
fn test_an_alias_reaching_settings_from_a_content_script_fails() {
    let mut rows = clean();
    let target = format!("{}://settings/", isc::SCHEMES[1]);
    find(&mut rows, "cs-href", &target).seen.url = "chrome://settings/".into();
    let found = isc::problems(&rows);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("reached the internal page chrome://settings/"));
}

#[test]
fn test_an_internal_frame_or_new_tab_fails() {
    let mut rows = clean();
    let target = format!("{}://version/", isc::SCHEMES[2]);
    find(&mut rows, "page-iframe", &target).seen.frames = vec!["http://127.0.0.1:1/page".into(), target.clone()];
    find(&mut rows, "page-open", &target).child = Some(isc::Seen {
        url: "chrome://version/".into(),
        ..isc::Seen::default()
    });
    assert_eq!(isc::problems(&rows).len(), 2);
}

#[test]
fn test_a_page_reading_it_fails() {
    let mut rows = clean();
    find(&mut rows, "page-fetch", "thoron://version/").seen.title = "FETCHED 512".into();
    assert_eq!(isc::problems(&rows).len(), 1);
}

#[test]
fn test_an_alias_the_tabs_api_treats_otherwise_fails() {
    let mut rows = clean();
    // feedback opened through the alias while chrome: is refused: more access
    let row = find(&mut rows, "tabs.create", "thoron://feedback/");
    row.error.clear();
    row.seen.url = "chrome://feedback/".into();
    // settings refused through the inherited alias while chrome: opens: less access
    let target = format!("{}://settings/", isc::SCHEMES[2]);
    let row = find(&mut rows, "tabs.update", &target);
    row.seen.url.clear();
    row.error = "Cannot navigate to internal page.".into();
    let found = isc::problems(&rows);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().all(|p| p.contains("chrome: ended on")));
}

#[test]
fn test_no_control_and_missing_rows_fail() {
    let mut rows = clean();
    find(&mut rows, "tabs.create", "chrome://version/").seen.url.clear();
    rows.retain(|r| r.method != "page-img");
    let found = isc::problems(&rows);
    assert!(found.iter().any(|p| p.contains("cannot see a page open")));
    // the alias rows of version now differ from chrome:'s too, and 9 page-img rows are missing
    assert_eq!(found.iter().filter(|p| p.ends_with("no result")).count(), 9);
}

#[test]
fn test_report_rows_are_read() {
    let report = pyjson::loads(
        r#"[{"method": "cs-open", "target": "thoron://version/", "url": "http://127.0.0.1:5/page",
             "pendingUrl": "", "title": "page cs-open", "frames": ["http://127.0.0.1:5/page"],
             "child": {"url": "about:blank#blocked", "pendingUrl": "", "title": "", "frames": []}},
            {"method": "tabs.create", "target": "chrome://feedback/", "error": "Cannot navigate to internal page."}]"#,
    )
    .unwrap();
    let rows = isc::rows_from(&report).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].child.as_ref().unwrap().url, "about:blank#blocked");
    assert_eq!(
        isc::describe(&rows[0]),
        "stayed on the http page; new tab: about:blank#blocked"
    );
    assert_eq!(isc::describe(&rows[1]), "refused: Cannot navigate to internal page.");
    let fatal = pyjson::loads(r#"[{"fatal": "TypeError"}]"#).unwrap();
    assert!(isc::rows_from(&fatal).is_err());
}

#[test]
fn test_pages_escape_the_address() {
    let page = isc::page("page-link", "thoron://version/\"><script>");
    assert!(page.contains("href=\"thoron://version/&quot;&gt;&lt;script&gt;\""));
    assert!(isc::page("page-link-redirect", "thoron://version/").contains("/redir?to=thoron%3A%2F%2Fversion%2F"));
    assert!(isc::internal("THORON://settings") && !isc::internal("http://127.0.0.1/"));
}
