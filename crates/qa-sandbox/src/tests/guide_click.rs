// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `guide-click` (tools/qa/sandbox_chrome_passwords/click.ps1): its command line and its search
//! over a made-up desktop.

use crate::guide_click::*;
use thoron_qa::uia::fake::{Node, World};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| a.to_string()).collect()
}

fn wanted(process: &str, id: &str, seconds: i32) -> Args {
    Args {
        process: process.into(),
        id: id.into(),
        seconds,
    }
}

/// click() on the world: its exit status and what it said.
fn press(world: &World, process: &str, id: &str, seconds: i32) -> (u8, String) {
    let mut out = Vec::new();
    let code = click(world, &wanted(process, id, seconds), &mut out);
    (code, String::from_utf8(out).unwrap())
}

#[test]
fn test_the_command_line_is_read_as_the_scripts_params() {
    let parse = |list: &[&str]| parse(&args(list));
    let chrome = wanted("chrome", "exportPasswordsButton", 90);
    assert_eq!(
        parse(&["-Process", "chrome", "-Id", "exportPasswordsButton", "-Seconds", "90"]),
        Ok(chrome.clone())
    );
    // the names in any case or shortened, with a colon, or the values in order
    assert_eq!(
        parse(&["-process", "chrome", "-ID", "exportPasswordsButton", "-s", "90"]),
        Ok(chrome.clone())
    );
    assert_eq!(
        parse(&["-Seconds:90", "-Id:exportPasswordsButton", "-P:chrome"]),
        Ok(chrome.clone())
    );
    assert_eq!(parse(&["chrome", "exportPasswordsButton", "90"]), Ok(chrome.clone()));
    assert_eq!(parse(&["-Id", "exportPasswordsButton", "chrome", "90"]), Ok(chrome));
    // [int]$Seconds = 60, rounded as PowerShell rounds
    assert_eq!(
        parse(&["-Process", "thoron", "-Id", "x"]),
        Ok(wanted("thoron", "x", 60))
    );
    assert_eq!(parse(&["-Seconds", "2.5"]).unwrap().seconds, 2);
    assert_eq!(parse(&["-Seconds", "3.5"]).unwrap().seconds, 4);
    assert_eq!(parse(&[]), Ok(wanted("", "", 60)));
    // what PowerShell refuses
    assert_eq!(
        parse(&["-Seconds", "soon"]),
        Err(
            "Cannot process argument transformation on parameter 'Seconds'. Cannot convert value \"soon\" to type \
             \"System.Int32\". Error: \"Input string was not in a correct format.\""
                .into()
        )
    );
    assert_eq!(
        parse(&["-Window", "x"]),
        Err("A parameter cannot be found that matches parameter name 'Window'.".into())
    );
    assert!(parse(&["-Id"])
        .unwrap_err()
        .starts_with("Missing an argument for parameter 'Id'."));
    assert_eq!(
        parse(&["a", "b", "1", "c"]),
        Err("A positional parameter cannot be found that accepts argument 'c'.".into())
    );
}

#[test]
fn test_the_control_is_invoked_in_a_window_of_the_program() {
    let world = World::new(vec![
        // another program's window with the same ID comes first and is left alone
        Node::new("").pid(20).with(vec![Node::new("exportPasswordsButton")
            .named("other")
            .pid(20)
            .invokable()]),
        Node::new("")
            .pid(10)
            .with(vec![Node::new("main").pid(10).with(vec![Node::new(
                "exportPasswordsButton",
            )
            .named("chrome's")
            .pid(10)
            .invokable()])]),
    ])
    .process("chrome", &[10]);
    assert_eq!(
        press(&world, "chrome", "exportPasswordsButton", 90),
        (
            0,
            "invoked exportPasswordsButton (ControlType.Button) after 1 tries\n".into()
        )
    );
    assert_eq!(world.log(), ["invoke chrome's"]);
    assert!(world.slept().is_empty());
}

#[test]
fn test_the_first_control_in_the_trees_order_is_pressed() {
    let world = World::new(vec![Node::new("").pid(10).with(vec![
        Node::new("group").with(vec![Node::new("x").named("deep").invokable()]),
        Node::new("x").named("later").invokable(),
    ])])
    .process("thoron", &[10]);
    assert_eq!(press(&world, "thoron", "x", 5).0, 0);
    assert_eq!(world.log(), ["invoke deep"]);
}

#[test]
fn test_a_control_without_invoke_is_focused_and_given_enter() {
    let world = World::new(vec![Node::new("").pid(7).with(vec![Node::new(
        "selectFileButtonLinkRow",
    )
    .kind(50005)
    .focusable()])])
    .process("thoron", &[7]);
    assert_eq!(
        press(&world, "thoron", "selectFileButtonLinkRow", 90),
        (
            0,
            "focused selectFileButtonLinkRow (ControlType.Hyperlink), Enter, after 1 tries\n".into()
        )
    );
    assert_eq!(world.log(), ["focus selectFileButtonLinkRow", "enter"]);
    assert_eq!(world.slept(), [0.3]);
}

#[test]
fn test_a_control_that_cannot_be_pressed_ends_with_2() {
    let world =
        World::new(vec![Node::new("").pid(7).with(vec![Node::new("label").kind(50020)])]).process("chrome", &[7]);
    assert_eq!(
        press(&world, "chrome", "label", 90),
        (
            2,
            "found label (ControlType.Text) but could not press it: Target element cannot receive focus.\n".into()
        )
    );
    assert!(world.log().is_empty());
    // a control type System.Windows.Automation does not know has no name
    let world = World::new(vec![Node::new("").pid(7).with(vec![Node::new("bar").kind(50040)])]).process("chrome", &[7]);
    assert_eq!(
        press(&world, "chrome", "bar", 90).1,
        "found bar () but could not press it: Target element cannot receive focus.\n"
    );
}

#[test]
fn test_the_control_is_looked_for_every_2_seconds_until_it_shows() {
    let world = World::new(vec![Node::new("").pid(3).with(vec![
        Node::new("main").with(vec![Node::new("exportPasswordsButton").invokable().from(5.0)])
    ])])
    .process("chrome", &[3]);
    assert_eq!(
        press(&world, "chrome", "exportPasswordsButton", 90),
        (
            0,
            "invoked exportPasswordsButton (ControlType.Button) after 4 tries\n".into()
        )
    );
    assert_eq!(world.slept(), [2.0, 2.0, 2.0]);
}

#[test]
fn test_a_control_not_found_names_what_each_window_has() {
    // the first 25 IDs that are not empty, of each window of the program; a window whose search fails is left out
    let many: Vec<Node> = (0..30)
        .flat_map(|i| [Node::new(&format!("a{i}")), Node::new("")])
        .collect();
    let world = World::new(vec![
        Node::new("").pid(1).with(many),
        Node::new("")
            .pid(2)
            .with(vec![Node::new(""), Node::new("b").with(vec![Node::new("c")])]),
        Node::new("").pid(3).broken().with(vec![Node::new("d")]),
        Node::new("").pid(9).with(vec![Node::new("e")]),
    ])
    .process("chrome", &[1, 2, 3]);
    let first: Vec<String> = (0..25).map(|i| format!("a{i}")).collect();
    assert_eq!(
        press(&world, "chrome", "exportPasswordsButton", 10),
        (
            1,
            format!(
                "not found: exportPasswordsButton after 5 tries; windows: [{}] [b,c]\n",
                first.join(",")
            )
        )
    );
    assert_eq!(world.slept(), [2.0; 5]);
    assert!(world.log().is_empty());
}

#[test]
fn test_a_program_without_windows_is_looked_at_until_the_time_is_up() {
    let world = World::new(vec![Node::new("").pid(5).with(vec![Node::new("x").invokable()])]);
    assert_eq!(
        press(&world, "chrome", "x", 2),
        (1, "not found: x after 1 tries; windows: \n".into())
    );
    assert_eq!(
        press(&world, "chrome", "x", 0),
        (1, "not found: x after 0 tries; windows: \n".into())
    );
    assert!(world.log().is_empty());
}

#[test]
fn test_the_command_is_guide_click() {
    let names: Vec<&str> = INSIDE.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["guide-click"]);
}
