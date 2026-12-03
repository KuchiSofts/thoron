// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `guide-setpw` (tools/qa/sandbox_chrome_passwords/setpw.ps1): its command line and what it does
//! on a made-up desktop.

use crate::guide_setpw::*;
use thoron_qa::uia::fake::{Node, World};

/// setpw() on the world: its exit status, its stdout and its stderr.
fn answer(world: &World, password: &str) -> (u8, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = setpw(world, password, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

/// Windows' password question as the Sandbox showed it: a XAML host window with the box and the buttons.
fn question(field: Node, ok: Option<Node>) -> Node {
    let mut parts = vec![
        Node::new("Header").kind(50020),
        Node::new("Username").kind(50004).with_value().focusable(),
        Node::new("").kind(50026).with(vec![field]),
    ];
    parts.extend(ok);
    parts.push(Node::new("CancelButton").invokable());
    Node::new("").class(DIALOG).with(parts)
}

fn password_box() -> Node {
    Node::new("PasswordField_1")
        .named("box")
        .kind(50004)
        .password()
        .with_value()
        .focusable()
}

fn ok_button() -> Node {
    Node::new("OkButton").invokable()
}

#[test]
fn test_the_command_line_is_read_as_the_scripts_param() {
    let parse = |list: &[&str]| parse(&list.iter().map(|a| a.to_string()).collect::<Vec<_>>());
    assert_eq!(
        parse(&["-Password", "thoron0123456789ab"]),
        Ok("thoron0123456789ab".into())
    );
    assert_eq!(parse(&["-password:pw"]), Ok("pw".into()));
    assert_eq!(parse(&["pw"]), Ok("pw".into()));
    assert_eq!(parse(&[]), Ok(String::new()));
    assert!(parse(&["-Pass", "a", "b"]).is_err());
}

#[test]
fn test_the_password_is_set_and_ok_invoked() {
    // a password box in another window that comes first is not the question's
    let world = World::new(vec![
        Node::new("")
            .class("Chrome_WidgetWin_1")
            .with(vec![Node::new("other").password().with_value()]),
        question(password_box(), Some(ok_button())),
    ]);
    assert_eq!(
        answer(&world, "thoron0123456789ab"),
        (0, "password set, OK invoked\n".into(), String::new())
    );
    assert_eq!(
        world.log(),
        ["focus box", "value box=thoron0123456789ab", "invoke OkButton"]
    );
    assert_eq!(world.slept(), [0.7]);
}

#[test]
fn test_no_dialog_ends_with_1() {
    let world = World::new(vec![Node::new("")
        .class("Chrome_WidgetWin_1")
        .with(vec![password_box()])]);
    assert_eq!(answer(&world, "pw"), (1, "no dialog\n".into(), String::new()));
    assert!(world.log().is_empty());
}

#[test]
fn test_no_password_box_ends_with_2() {
    let world = World::new(vec![question(Node::new("PinField").with_value(), Some(ok_button()))]);
    assert_eq!(answer(&world, "pw"), (2, "no password box\n".into(), String::new()));
    assert!(world.log().is_empty());
}

#[test]
fn test_no_ok_button_ends_with_3_after_the_password_is_set() {
    let world = World::new(vec![question(password_box(), None)]);
    assert_eq!(answer(&world, "pw"), (3, "no OkButton\n".into(), String::new()));
    assert_eq!(world.log(), ["focus box", "value box=pw"]);
}

#[test]
fn test_a_value_that_cannot_be_set_is_said_and_ok_is_still_pressed() {
    // the box cannot take the focus or the value: PowerShell said so and went on
    let field = Node::new("PasswordField_1").named("box").password();
    let world = World::new(vec![question(field, Some(ok_button()))]);
    assert_eq!(
        answer(&world, "pw"),
        (
            0,
            "password set, OK invoked\n".into(),
            "Exception calling \"GetCurrentPattern\" with \"1\" argument(s): \"Unsupported Pattern.\"\n".into()
        )
    );
    assert_eq!(world.log(), ["invoke OkButton"]);
}

#[test]
fn test_the_ok_button_is_found_by_its_id_in_any_case() {
    let ok = Node::new("okbutton").named("ok").invokable();
    let world = World::new(vec![question(password_box(), Some(ok))]);
    assert_eq!(answer(&world, "pw").0, 0);
    assert_eq!(world.log().last().unwrap(), "invoke ok");
    // a button that cannot be invoked is said, as PowerShell said it
    let world = World::new(vec![question(password_box(), Some(Node::new("OkButton")))]);
    let (code, out, err) = answer(&world, "pw");
    assert_eq!((code, out.as_str()), (0, "password set, OK invoked\n"));
    assert!(err.contains("\"Unsupported Pattern.\""), "{err}");
}

#[test]
fn test_the_command_is_guide_setpw() {
    let names: Vec<&str> = INSIDE.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["guide-setpw"]);
}
