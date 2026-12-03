// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the pages served inside the Sandbox (`thoron-qa-sandbox-inside serve-pages`).

use std::net::TcpListener;

use crate::pages::*;

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[test]
fn test_the_named_pages_are_served_on_each_port() {
    let (one, two) = (free_port(), free_port());
    let argv = vec![
        one.to_string(),
        two.to_string(),
        "--seconds".to_string(),
        "4".to_string(),
    ];
    let serving = std::thread::spawn(move || serve_pages_to(&argv, &mut Vec::new()));
    for port in [one, two] {
        let url = format!("http://127.0.0.1:{port}/p/thoron-tab-one");
        let mut page = None;
        for _ in 0..40 {
            if let Ok(body) = thoron_qa::http::get(&url, 2.0) {
                page = Some(body);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(page.unwrap(), thoron_qa::session_golden::page("thoron-tab-one"));
    }
    assert_eq!(serving.join().unwrap(), 0);
}

#[test]
fn test_a_command_line_without_a_port_is_refused() {
    let mut err = Vec::new();
    assert_eq!(serve_pages_to(&[], &mut err), 2);
    assert!(String::from_utf8(err).unwrap().contains("serve-pages <port>"));
    assert_eq!(serve_pages_to(&["x".into()], &mut Vec::new()), 2);
    assert_eq!(serve_pages_to(&["1".into(), "--seconds".into()], &mut Vec::new()), 2);
    assert_eq!(INSIDE[0].0, "serve-pages");
}
