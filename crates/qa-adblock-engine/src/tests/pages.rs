// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `adblock-urlskip-check`, `adblock-strict-check` and `adblock-hosts-check`: the checks that judge
//! whole pages and what the server was asked.

use thoron_common::pyjson::{json, Value};

mod urlskip {
    use super::*;
    use crate::urlskip::*;

    const LISTS: &str = "! thoron-list: ublock-privacy
! ||commented.example^$urlskip=?url
||far.example/*^u=http$doc,urlskip=?u
/^https?:\\/\\/x\\.example\\//$doc,urlskip=?u
||plain.example^$urlskip=?url
||second.example^$urlskip=?to
||coded.example/out/go?link=$urlskip=?link -base64
||other.example/r?t=$doc,urlskip=?x -base64
";

    fn seen(requests: &[(&str, &str, &str)]) -> Vec<Seen> {
        requests
            .iter()
            .map(|(h, p, m)| (h.to_string(), p.to_string(), m.to_string()))
            .collect()
    }

    fn skipped() -> Vec<Seen> {
        seen(&[("dest.test", "/landed.html?case=param", "GET")])
    }

    fn visited() -> Vec<Seen> {
        seen(&[(
            "plain.example",
            "/?url=http%3A%2F%2Fdest.test%2Flanded.html%3Fcase%3Dparam",
            "GET",
        )])
    }

    #[test]
    fn test_the_first_simple_rule_of_each_kind_is_taken() {
        let found = cases(LISTS);
        assert_eq!(
            found["param"],
            json!({"host": "plain.example", "path": "/", "name": "url", "base64": false})
        );
        assert_eq!(
            found["base64"],
            json!({"host": "coded.example", "path": "/out/go", "name": "link", "base64": true})
        );
    }

    #[test]
    fn test_lists_without_such_rules_give_no_case() {
        assert!(cases("||ads.example^\n||x.example^$doc\n").is_empty());
    }

    #[test]
    fn test_the_redirector_address_carries_the_destination() {
        use base64::Engine;
        let found = cases(LISTS);
        let url = redirector_url(&found["param"], "http://dest.test/landed.html?case=param");
        assert_eq!(
            url,
            "http://plain.example/?url=http%3A%2F%2Fdest.test%2Flanded.html%3Fcase%3Dparam"
        );
        let url = redirector_url(&found["base64"], "http://dest.test/landed.html?case=base64");
        let rest = url.strip_prefix("http://").unwrap();
        let (netloc, rest) = rest.split_once('/').unwrap();
        let (path, query) = rest.split_once('?').unwrap();
        assert_eq!((netloc, format!("/{path}").as_str()), ("coded.example", "/out/go"));
        let value = crate::common::query_value(query, "link").unwrap();
        let decoded = base64::engine::general_purpose::STANDARD.decode(value).unwrap();
        assert_eq!(
            String::from_utf8(decoded).unwrap(),
            "http://dest.test/landed.html?case=base64"
        );
    }

    #[test]
    fn test_the_hosts_to_send_to_the_local_server() {
        assert_eq!(
            hosts(&cases(LISTS)),
            vec!["coded.example", "dest.test", "plain.example"]
        );
    }

    #[test]
    fn test_a_skip_that_happened() {
        assert!(problems("param", true, "plain.example", &skipped(), "GET").is_empty());
    }

    #[test]
    fn test_a_skip_that_did_not_happen() {
        let found = problems("param", true, "plain.example", &visited(), "GET");
        assert_eq!(found.len(), 2);
        assert!(found[0].contains("redirector was asked"));
        assert!(found[1].contains("not reached"));
    }

    #[test]
    fn test_a_navigation_that_must_stay() {
        assert!(problems("param", false, "plain.example", &visited(), "GET").is_empty());
        let found = problems("param", false, "plain.example", &skipped(), "GET");
        assert_eq!(found.len(), 2);
        assert!(found[0].contains("was not asked"));
        assert!(found[1].contains("sent on"));
    }

    #[test]
    fn test_only_this_cases_own_landing_counts() {
        let other = seen(&[("dest.test", "/landed.html?case=base64", "GET")]);
        assert_eq!(problems("param", true, "plain.example", &other, "GET").len(), 1);
    }

    #[test]
    fn test_a_post_is_told_from_a_get() {
        let posted = seen(&[("plain.example", "/?url=x", "POST")]);
        assert!(problems("post", false, "plain.example", &posted, "POST").is_empty());
        assert_eq!(problems("post", false, "plain.example", &visited(), "POST").len(), 1);
    }

    #[test]
    fn test_the_scenarios() {
        let names: Vec<&str> = SCENARIOS.iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["param", "base64", "post", "frame"]);
        let skipped: Vec<bool> = SCENARIOS.iter().map(|s| s.skipped).collect();
        assert_eq!(skipped, vec![true, true, false, false]);
    }
}

mod strict {
    use super::*;
    use crate::strict::*;

    const LISTS: &str = "! thoron-list: easylist
||early.example^$doc
! thoron-list: ublock-badware
||bad.example^$script
||malware.example^$doc
||second.example^$document
||harm.example^$all
";

    fn hosts() -> Vec<(String, String)> {
        [
            ("host", "ads.example"),
            ("doc", "malware.example"),
            ("all", "harm.example"),
        ]
        .iter()
        .map(|(k, h)| (k.to_string(), h.to_string()))
        .collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(k, h)| (k.to_string(), h.to_string())).collect()
    }

    #[test]
    fn test_the_first_doc_and_all_rules_of_the_badware_list() {
        assert_eq!(
            page_hosts(LISTS),
            pairs(&[("doc", "malware.example"), ("all", "harm.example")])
        );
        assert!(page_hosts("! thoron-list: easylist\n||x.example^$doc\n").is_empty());
    }

    #[test]
    fn test_the_addresses() {
        let urls = cases(&hosts());
        let url = |kind: &str| urls.iter().find(|(k, _)| *k == kind).unwrap().1.clone();
        assert_eq!(url("doc"), "http://malware.example/page");
        assert_eq!(url("redirect"), format!("http://{PLAIN_HOST}/go"));
        assert_eq!(
            url("onward"),
            format!("http://ads.example/click?url=http%3A%2F%2F{PLAIN_HOST}%2Flanding")
        );
    }

    fn good() -> Value {
        let blocked = json!({"title": BLOCKED_TITLE, "text": "the sites ads.example malware.example harm.example",
                             "links": []});
        let mut onward = blocked.clone();
        onward["links"] = json!([format!("http://{PLAIN_HOST}/landing")]);
        json!({"host": blocked, "doc": blocked, "all": blocked, "plain": {"title": "plain"},
               "redirect": blocked, "onward": onward,
               "asked": [[PLAIN_HOST, "/page"], [PLAIN_HOST, "/go"], [PLAIN_HOST, "/landing"]]})
    }

    #[test]
    fn test_everything_as_it_should_be() {
        assert!(native_problems(&good(), &hosts()).unwrap().is_empty());
    }

    #[test]
    fn test_an_opened_page_and_an_asked_host() {
        let mut seen = good();
        seen["doc"] = json!({"title": "plain"});
        seen["asked"]
            .as_array_mut()
            .unwrap()
            .push(json!(["harm.example", "/page"]));
        assert_eq!(
            native_problems(&seen, &hosts()).unwrap(),
            vec!["the doc page was opened (title 'plain')", "the all host was asked"]
        );
    }

    #[test]
    fn test_the_blocked_page_must_name_the_site() {
        let mut seen = good();
        seen["host"]["text"] = json!("something else");
        assert_eq!(
            native_problems(&seen, &hosts()).unwrap(),
            vec!["the blocked host page does not name its site ads.example"]
        );
    }

    #[test]
    fn test_redirects_and_the_onward_link() {
        let mut seen = good();
        seen["redirect"] = json!({"title": "plain"});
        seen["onward"]["links"] = json!([]);
        let found = native_problems(&seen, &hosts()).unwrap();
        assert!(found.contains(&"a redirect to a blocked host was followed".to_string()));
        assert!(found.contains(&"the blocked redirector's page does not offer where it sends on to".to_string()));
        let mut seen = good();
        seen["asked"] = json!([[PLAIN_HOST, "/page"]]);
        assert_eq!(
            native_problems(&seen, &hosts()).unwrap(),
            vec!["the link to where the redirector sends on to did not open it"]
        );
    }

    #[test]
    fn test_with_blocking_off_every_page_opens() {
        let kinds = ["host", "doc", "all", "plain"];
        let mut seen = json!({"host": {"title": "plain"}, "doc": {"title": "plain"}, "all": {"title": "plain"},
                              "plain": {"title": "plain"}});
        assert!(opened_problems(&seen, &kinds).unwrap().is_empty());
        seen["all"] = json!({"title": BLOCKED_TITLE});
        assert_eq!(opened_problems(&seen, &kinds).unwrap().len(), 1);
    }

    #[test]
    fn the_hosts_are_written_as_python_writes_the_dict() {
        assert_eq!(
            hosts_repr(&hosts()),
            "{'host': 'ads.example', 'doc': 'malware.example', 'all': 'harm.example'}"
        );
    }
}

mod hosts {
    use super::*;
    use crate::hosts::*;

    fn open() -> Value {
        json!({"title": "a page", "text": "a page"})
    }

    fn blocked(host: &str) -> Value {
        json!({"title": BLOCKED_TITLE, "text": format!("Thoron blocked this page\n{host}")})
    }

    fn after() -> Value {
        json!({"plain": blocked(PLAIN), "plain-www": blocked(PLAIN), "hosts-file": blocked(HOSTS_FILE),
               "mention": open(), "other": open()})
    }

    fn all_open() -> Value {
        let mut seen = json!({});
        for (name, _, _) in PAGES {
            seen[name] = open();
        }
        seen
    }

    #[test]
    fn test_the_lines_and_the_pages() {
        let lines: Vec<&str> = LINES.lines().collect();
        assert_eq!(lines[0], PLAIN);
        assert!(lines[1].ends_with(&format!(" {HOSTS_FILE}")));
        let mut stopped: Vec<&str> = PAGES.iter().filter(|(_, _, s)| *s).map(|(n, _, _)| *n).collect();
        stopped.sort();
        assert_eq!(stopped, vec!["hosts-file", "plain", "plain-www"]);
        assert!(PAGES
            .iter()
            .find(|(n, _, _)| *n == "mention")
            .unwrap()
            .1
            .contains(PLAIN));
        for (_, address, _) in PAGES {
            assert!(address.split('/').nth(2).unwrap().ends_with(".test"), "{address}");
        }
    }

    /// Pages that answer something else, judged as Python 3.12 judged them (its words recorded).
    #[test]
    fn test_answers_of_another_shape_end_as_python_ended() {
        let seen = |name: &str, page: Value| {
            let mut all = json!({});
            for (n, _, _) in PAGES {
                all[n] = json!({"title": "a page"});
            }
            all[name] = page;
            all
        };
        assert_eq!(
            before_problems(&seen("plain", json!([1]))).map_err(|e| e.line()),
            Err("AttributeError: 'list' object has no attribute 'get'".into())
        );
        assert_eq!(
            others_problems(&seen("other", json!("x"))).map_err(|e| e.line()),
            Err("AttributeError: 'str' object has no attribute 'get'".into())
        );
        let mut blocked = json!({});
        for (n, _, _) in PAGES {
            blocked[n] = json!({"title": BLOCKED_TITLE, "text": 5});
        }
        assert_eq!(
            stopped_problems(&blocked, &[]).map_err(|e| e.line()),
            Err("TypeError: argument of type 'int' is not iterable".into())
        );
    }

    #[test]
    fn test_before() {
        assert!(before_problems(&all_open()).unwrap().is_empty());
        assert_eq!(before_problems(&after()).unwrap().len(), 3);
    }

    #[test]
    fn test_stopped() {
        assert!(stopped_problems(&after(), &[OTHER.to_string()]).unwrap().is_empty());
        assert_eq!(stopped_problems(&all_open(), &[]).unwrap().len(), 3);
        assert_eq!(stopped_problems(&after(), &[PLAIN.to_string()]).unwrap().len(), 1);
        let mut unnamed = after();
        unnamed["plain"] = json!({"title": BLOCKED_TITLE, "text": "Thoron blocked this page"});
        assert_eq!(stopped_problems(&unnamed, &[]).unwrap().len(), 1);
    }

    #[test]
    fn test_others() {
        assert!(others_problems(&after()).unwrap().is_empty());
        let mut seen = after();
        seen["mention"] = blocked(OTHER);
        assert_eq!(others_problems(&seen).unwrap().len(), 1);
        let mut seen = after();
        seen["other"] = json!({"title": "", "text": ""});
        assert_eq!(others_problems(&seen).unwrap().len(), 1);
    }
}
