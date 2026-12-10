// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `adblock-fakes-check`, `adblock-largemedia-check`, `adblock-urlrules-check`, `adblock-rules-check`,
//! `adblock-proceed-check` and `adblock-handover-check`: the checks whose tests judge one step at a time.

use std::collections::BTreeSet;

use thoron_common::pyjson::{json, Value};

mod fakes {
    use super::*;
    use crate::fakes::*;

    fn good() -> Value {
        json!({"page": {"status": 200, "text": ""}, "worker": {"status": 200, "text": ""},
               "plain": {"status": 0, "text": ""}})
    }

    fn asked(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| p.to_string()).collect()
    }

    #[test]
    fn test_every_step_as_it_should_be() {
        assert!(step_problems(&good(), &asked(&["/page.html", "/worker.js"]))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn test_the_worker_met_the_network_s_refusal() {
        // what Google Docs met: the call failed instead of being answered
        let mut seen = good();
        seen["worker"] = json!({"status": 0, "text": ""});
        let found = step_problems(&seen, &[]).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].starts_with("worker:"));
    }

    #[test]
    fn test_an_answer_that_is_not_empty_or_a_request_that_got_out() {
        let mut seen = good();
        seen["page"] = json!({"status": 200, "text": "real"});
        assert!(step_problems(&seen, &[]).unwrap()[0].contains("page:"));
        assert!(step_problems(&good(), &asked(&["/api/plain?from=worker"])).unwrap()[0].contains("reached the server"));
    }

    #[test]
    fn test_the_rules() {
        assert!(MY_FILTERS.contains("no-xhr-if, method:POST url:/api/log"));
        assert!(MY_FILTERS.contains(&format!("||{PAGE_HOST}/api/plain^")));
        let steps: BTreeSet<&str> = WANT.iter().map(|(step, _, _)| *step).collect();
        assert_eq!(steps, BTreeSet::from(["page", "worker", "plain"]));
    }

    #[test]
    fn what_a_step_got_is_written_as_python_writes_it() {
        let mut seen = good();
        seen["plain"] = json!({"status": 200, "text": "real"});
        assert_eq!(
            step_problems(&seen, &[]).unwrap(),
            vec!["plain: got {'status': 200, 'text': 'real'}, not status 0"]
        );
    }
}

mod largemedia {
    use super::*;
    use crate::largemedia::*;

    fn log(values: &[bool]) -> Value {
        Value::List(values.iter().map(|v| json!(v)).collect())
    }

    #[test]
    fn test_blocked() {
        assert!(
            blocked_problems(&json!({"bar": true, "next": true}), &log(&[true, false]))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            blocked_problems(&json!({"bar": false}), &log(&[false])).unwrap().len(),
            2
        );
    }

    #[test]
    fn test_script() {
        assert!(
            script_problems(&json!("undefined"), &log(&[true, false]), &log(&[true, false]))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            script_problems(&json!("function"), &log(&[true]), &log(&[false, true]))
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn test_click() {
        assert!(click_problems(
            &log(&[true, false]),
            &log(&[false, true, false]),
            &json!({"bar": false})
        )
        .unwrap()
        .is_empty());
        assert_eq!(
            click_problems(&log(&[true, false]), &log(&[true, false]), &json!({"bar": true}))
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            click_problems(&log(&[true, false]), &log(&[true, false, true, false]), &json!({}))
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn test_the_video_is_over_the_size() {
        const { assert!(VIDEO_BYTES > 50 * 1024) };
        assert!(PAGE.contains("src=\"/big.mp4\""));
    }

    /// A logger or bar that answers something else, judged as Python 3.12 judged it (its words recorded).
    #[test]
    fn test_answers_of_another_shape_end_as_python_ended() {
        let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
        let bar = json!({"bar": true, "next": true});
        assert_eq!(
            line(blocked_problems(&json!([]), &log(&[true]))),
            Err("AttributeError: 'list' object has no attribute 'get'".into())
        );
        assert_eq!(
            line(blocked_problems(&bar, &json!("x"))),
            Err("TypeError: 'in <string>' requires string as left operand, not bool".into())
        );
        assert_eq!(
            line(blocked_problems(&bar, &json!(5))),
            Err("TypeError: argument of type 'int' is not iterable".into())
        );
        assert_eq!(line(blocked_problems(&bar, &json!([1]))), Ok(vec![]));
        assert_eq!(
            line(script_problems(&json!("undefined"), &log(&[]), &json!(5))),
            Err("TypeError: object of type 'int' has no len()".into())
        );
        assert_eq!(
            line(click_problems(&json!("ab"), &json!("abc"), &json!({}))),
            Err("TypeError: must be str, not bool".into())
        );
        assert_eq!(
            line(click_problems(&json!({"a": 1}), &json!({"a": 1, "b": 2}), &json!({}))),
            Err("AttributeError: 'dict' object has no attribute 'count'".into())
        );
        assert_eq!(
            line(click_problems(&log(&[true]), &json!([1, 0]), &json!({}))),
            Ok(vec![])
        );
    }

    #[test]
    fn the_logger_is_written_as_python_writes_it() {
        assert_eq!(
            blocked_problems(&json!({"bar": true, "next": true}), &log(&[false])).unwrap(),
            vec!["blocked: the logger has the video as [False], never blocked"]
        );
    }
}

mod urlrules {
    use super::*;
    use crate::urlrules::*;

    fn set(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|p| p.to_string()).collect()
    }

    #[test]
    fn test_steps() {
        assert!(step_problems("block", &set(&["/lib/keep.js"]), &set(&["/lib/keep.js"])).is_empty());
        let both = set(&["/lib/keep.js", "/extra/more.js"]);
        assert_eq!(step_problems("block", &both, &set(&["/lib/keep.js"])).len(), 1);
    }

    #[test]
    fn test_every_step_lets_one_script_through() {
        for (step, rules, want) in STEPS {
            assert!(!want.is_empty(), "{step}");
            assert!(rules.ends_with('\n'), "{step}");
        }
    }

    #[test]
    fn test_why_and_problems() {
        assert!(
            why_problems(&json!({"myRule": format!("* http://{LIB_HOST}/extra/ * block")}))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            why_problems(&json!({"myRule": format!("* {LIB_HOST} * block")}))
                .unwrap()
                .len(),
            1
        );
        let lines: Vec<&str> = BAD.lines().collect();
        assert!(bad_problems(&json!(lines)).unwrap().is_empty());
        assert_eq!(bad_problems(&json!([])).unwrap().len(), 1);
    }

    /// What the page never gives, judged as Python 3.12 judged it (its words recorded).
    #[test]
    fn test_answers_of_another_shape_end_as_python_ended() {
        let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
        let err = |text: &str| -> std::result::Result<Vec<String>, String> { Err(text.into()) };
        assert_eq!(
            line(why_problems(&json!([1]))),
            err("AttributeError: 'list' object has no attribute 'get'")
        );
        assert_eq!(
            why_problems(&json!({"myRule": 5})).unwrap(),
            ["why: the rule named is 5, not '* http://lib-host.test/extra/ * block'"]
        );
        assert_eq!(
            line(bad_problems(&json!(5))),
            err("TypeError: 'int' object is not iterable")
        );
        assert_eq!(
            line(bad_problems(&json!([1, "a"]))),
            err("TypeError: '<' not supported between instances of 'str' and 'int'")
        );
        assert_eq!(
            bad_problems(&json!({"b": 1, "a": 2})).unwrap(),
            ["problems: named {'b': 1, 'a': 2}"]
        );
        assert_eq!(bad_problems(&json!("ab")).unwrap(), ["problems: named ab"]);
    }

    #[test]
    fn test_the_page_loads_both_scripts() {
        assert!(PAGE.contains(&format!("src=\"{KEEP}\"")));
        assert!(PAGE.contains(&format!("src=\"{DROP}\"")));
    }
}

mod rules {
    use super::*;
    use crate::rules::*;

    #[test]
    fn test_the_page_and_the_rules() {
        let html = page_html("ads.example");
        assert!(html.contains("src=\"http://ads.example/ad.png\""));
        assert!(html.contains(&format!("src=\"http://{OTHER_HOST}/lib.js\"")));
        assert!(html.contains("window.inline = 'ran'"));
        let text = rules_text("ads.example", false, false);
        assert!(text.contains(&format!("{PAGE_HOST} ads.example * allow\n")));
        assert!(!text.contains("noop"));
        assert!(rules_text("ads.example", true, false).contains(&format!("{PAGE_HOST} * 3p-script noop\n")));
        assert!(!rules_text("ads.example", true, false).contains(OTHER_HOST));
        assert!(rules_text("ads.example", true, true).contains(&format!("{PAGE_HOST} {OTHER_HOST} * allow\n")));
    }

    fn seen(other: bool, ad: bool, inline: bool, own: bool) -> Value {
        json!({"other": other, "ad": ad, "inline": inline, "own": own})
    }

    #[test]
    fn test_each_step_as_wanted() {
        assert!(problems_for("none", &seen(true, false, true, true), "ads.example")
            .unwrap()
            .is_empty());
        assert!(problems_for("rules", &seen(false, true, false, true), "ads.example")
            .unwrap()
            .is_empty());
        assert!(problems_for("noop", &seen(true, true, false, true), "ads.example")
            .unwrap()
            .is_empty());
        assert!(problems_for("switch", &seen(false, true, false, true), "ads.example")
            .unwrap()
            .is_empty());
        assert!(problems_for("allow", &seen(true, true, false, true), "ads.example")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn test_what_differs_is_named() {
        let found = problems_for("rules", &seen(true, false, true, false), "ads.example").unwrap();
        assert_eq!(found.len(), 4);
        assert!(found.contains(&"rules: the page's own script ran".to_string()));
    }
}

mod proceed {
    use super::*;
    use crate::proceed::*;

    const HOST: &str = "bad.example";

    #[test]
    fn test_each_step_as_wanted() {
        let none = json!({});
        let saved = json!({HOST: ["no-strict"]});
        assert!(
            step_problems("blocked", &json!(BLOCKED_TITLE), &json!(true), &none, HOST)
                .unwrap()
                .is_empty()
        );
        assert!(step_problems("now", &json!("plain"), &json!(false), &none, HOST)
            .unwrap()
            .is_empty());
        assert!(step_problems("other", &json!(BLOCKED_TITLE), &json!(true), &none, HOST)
            .unwrap()
            .is_empty());
        assert!(step_problems("always", &json!("plain"), &json!(false), &saved, HOST)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn test_what_differs_is_named() {
        let none = json!({});
        let saved = json!({HOST: ["no-strict"]});
        assert_eq!(
            step_problems("now", &json!(BLOCKED_TITLE), &json!(true), &saved, HOST)
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            step_problems("always", &json!("plain"), &json!(false), &none, HOST)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            step_problems("blocked", &json!("plain"), &Value::Null, &none, HOST)
                .unwrap()
                .len(),
            2
        );
    }

    /// `offered is not (not want_open)`: 0 and 1 are not False and True (Python 3.12's answers).
    #[test]
    fn test_only_a_real_bool_is_an_answer() {
        assert_eq!(
            step_problems("now", &json!("x"), &json!(0), &json!({}), "h").unwrap(),
            ["now: the menu does not offer to open it"]
        );
        assert_eq!(
            step_problems("blocked", &json!(BLOCKED_TITLE), &json!(1), &json!({}), "h").unwrap(),
            ["blocked: the menu offers to open it"]
        );
    }
}

mod handover {
    use super::*;
    use crate::handover::*;

    #[test]
    fn test_default() {
        assert!(default_problems(0, false, &json!(true)).is_empty());
        assert_eq!(default_problems(2, true, &json!(false)).len(), 3);
        assert_eq!(default_problems(0, false, &Value::Null).len(), 1);
    }

    /// A menu that answers no object ends the check as Python 3.12 ended it (its words recorded).
    #[test]
    fn test_a_menu_answer_of_another_shape_ends_as_python_ended() {
        assert_eq!(
            both_problems(&json!({"shown": 1}), &json!([]), &json!({})).map_err(|e| e.line()),
            Err("AttributeError: 'list' object has no attribute 'get'".into())
        );
    }

    #[test]
    fn test_both() {
        assert!(both_problems(
            &json!({"shown": true}),
            &json!({"shown": false}),
            &json!({"shown": false})
        )
        .unwrap()
        .is_empty());
        assert_eq!(
            both_problems(
                &json!({"shown": false}),
                &json!({"shown": true}),
                &json!({"shown": true})
            )
            .unwrap()
            .len(),
            3
        );
    }

    #[test]
    fn test_installed_means_unpacked_into_the_profile() {
        let tmp = super::super::Temp::new("handover");
        let profile = tmp.path();
        assert!(!installed(profile));
        let folder = profile.join("Default").join("Extensions").join(UBO_ID);
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!installed(profile)); // an empty folder is not an extension
        std::fs::create_dir(folder.join("1.75.0_0")).unwrap();
        assert!(installed(profile));
    }

    #[test]
    fn the_browser_starts_as_a_person_starts_it() {
        let args = start_command(
            std::path::Path::new("thoron.exe"),
            std::path::Path::new("p"),
            8080,
            false,
        );
        assert!(!args.iter().any(|a| a == "--disable-default-apps"));
        assert!(args.contains(&"--disable-features=HttpsUpgrades,HttpsFirstBalancedModeAutoEnable".to_string()));
        let off = start_command(
            std::path::Path::new("thoron.exe"),
            std::path::Path::new("p"),
            8080,
            true,
        );
        assert!(off.contains(
            &"--disable-features=HttpsUpgrades,HttpsFirstBalancedModeAutoEnable,ThoronNativeAdblock".to_string()
        ));
    }
}

/// What a page never gives, judged as Python 3.12 judged it (its words recorded).
mod python_errors {
    use super::*;

    #[test]
    fn test_answers_of_another_shape_end_as_python_ended() {
        let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
        assert_eq!(
            line(crate::rules::problems_for("rules", &json!([1]), "ads.example")),
            Err("AttributeError: 'list' object has no attribute 'get'".into())
        );
        // a title that is not a text: shown with its repr, and not the blocked page's title
        assert_eq!(
            crate::proceed::step_problems("blocked", &json!(1), &json!(true), &json!({}), "bad.example").unwrap(),
            vec!["blocked: the page is open (1)"]
        );
        assert_eq!(
            line(crate::proceed::step_problems(
                "now",
                &json!("plain"),
                &json!(false),
                &json!({"bad.example": 5}),
                "bad.example"
            )),
            Err("TypeError: argument of type 'int' is not iterable".into())
        );
    }
}
