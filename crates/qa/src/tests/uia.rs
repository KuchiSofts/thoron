// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of UI Automation, over a made-up desktop only (never the real one): the control types' names, the
//! words of a failed call, the parameters of the guide's commands, and the searches the checks and the demo ran as
//! PowerShell scripts, with what each printed.

use thoron_common::pyjson::{json, Value};

use crate::uia::fake::{Node, World};
use crate::uia::*;

const PID: u32 = 4242;
const OTHER: u32 = 77;
const TEXT: i32 = 50020;

/// The test browser's window with `children`, and another program's window beside it.
fn browser(children: Vec<Node>) -> World {
    World::new(vec![
        Node::new("window")
            .named("Thoron")
            .kind(50032)
            .pid(PID)
            .at(0.0, 0.0, 800.0, 600.0)
            .with(children),
        Node::new("other").named("Other").kind(50032).pid(OTHER).with(vec![
            Node::new("o1")
                .named("Save")
                .pid(OTHER)
                .at(1.0, 1.0, 20.0, 20.0)
                .invokable(),
            Node::new("o2")
                .named("Thoron adblock: 9")
                .pid(OTHER)
                .at(1.0, 1.0, 20.0, 20.0),
            Node::new("o3")
                .named("Block element...")
                .kind(MENU_ITEM)
                .pid(OTHER)
                .invokable(),
        ]),
    ])
}

/// The values as `ConvertTo-Json -Compress` wrote them (with their keys in PowerShell's order).
fn printed(values: &[Value]) -> String {
    crate::py::compact(&Value::List(values.to_vec()))
}

#[test]
fn test_powershell_int_rounds_to_even_and_refuses_what_is_no_int32() {
    assert_eq!(int(2.5), Some(2));
    assert_eq!(int(3.5), Some(4));
    assert_eq!(int(-2.5), Some(-2));
    assert_eq!(int(12.49), Some(12));
    assert_eq!(int(2147483647.4), Some(2147483647));
    assert_eq!(int(2147483647.5), None);
    assert_eq!(int(-2147483648.5), Some(-2147483648));
    assert_eq!(int(f64::NAN), None);
    assert_eq!(int(f64::INFINITY), None);
    // Rect.Empty's middle: +inf plus -inf / 2
    assert_eq!(int(Rect::EMPTY.x + Rect::EMPTY.width / 2.0), None);
    assert!(Rect::new(0.0, 0.0, -1.0, 1.0).is_err());
    assert_eq!(programmatic_name(MENU_ITEM), Some("ControlType.MenuItem"));
    assert_eq!(programmatic_name(50040), None);
}

#[test]
fn test_small_buttons_are_the_process_buttons_under_50_px_as_uia_buttons_printed_them() {
    let world = browser(vec![Node::new("toolbar").kind(50021).pid(PID).with(vec![
        Node::new("b").named("Back").pid(PID).at(10.4, 20.5, 30.0, 28.0),
        Node::new("big").named("Big").pid(PID).at(0.0, 0.0, 30.0, 50.0),
        Node::new("thin").named("Thin").pid(PID).at(5.0, 5.0, 0.0, 20.0),
        Node::new("none").named("No rectangle").pid(PID),
        Node::new("text")
            .named("Text")
            .kind(TEXT)
            .pid(PID)
            .at(1.0, 1.0, 9.0, 9.0),
        Node::new("gone")
            .named("Gone")
            .pid(PID)
            .at(1.0, 1.0, 9.0, 9.0)
            .vanished(),
        Node::new("half")
            .named("Half \"quoted\"")
            .pid(PID)
            .at(2.5, 3.5, 10.5, 11.5),
    ])]);
    let found = small_buttons(&world, PID);
    assert_eq!(
        printed(&found),
        r#"[{"y":20,"w":30,"name":"Back","h":28,"x":10},{"y":4,"w":10,"name":"Half \"quoted\"","h":12,"x":2}]"#
    );
    assert!(world.slept().is_empty());
    // a search that fails printed nothing: no buttons
    assert!(small_buttons(&browser(Vec::new()).without_root(), PID).is_empty());
    let empty = World::new(Vec::new());
    assert!(small_buttons(&empty, PID).is_empty());
}

#[test]
fn test_the_app_menu_button_is_found_by_its_class_whatever_it_says() {
    let button =
        |name: &str, class: &str, x: f64| Node::new("b").named(name).class(class).pid(PID).at(x, 40.0, 30.0, 28.0);
    let toolbar = |menu: Node| {
        browser(vec![Node::new("toolbar").kind(50021).pid(PID).with(vec![
            button("Thoron", "LocationIconView", 100.0),
            button("You", "AvatarToolbarButton", 700.0),
            menu,
        ])])
    };
    for name in ["Thoron", "Update", "Updates not verified", "Action required"] {
        let world = toolbar(button(name, "BrowserAppMenuButton", 740.0));
        let found = app_menu_button(&world, PID).unwrap();
        assert_eq!(found["name"], json!(name));
        assert_eq!(found["x"], json!(740));
        assert!(app_menu_button(&world, OTHER).is_none());
    }
    // gone while it was read, not there, no desktop
    assert!(app_menu_button(
        &toolbar(button("Thoron", "BrowserAppMenuButton", 740.0).vanished()),
        PID
    )
    .is_none());
    assert!(app_menu_button(&browser(Vec::new()), PID).is_none());
    assert!(app_menu_button(&browser(Vec::new()).without_root(), PID).is_none());
}

#[test]
fn test_menu_items_are_waited_for_and_read_as_the_lines_of_uia_menu_items() {
    let item = |name: &str| Node::new("item").named(name).kind(MENU_ITEM).pid(PID).from(1.0);
    let world = browser(vec![Node::new("menu").kind(50009).pid(PID).with(vec![
        item("  Back"),
        item(""),
        item("Reload  "),
        item("Line\nbreak"),
        Node::new("button").named("Not an item").pid(PID),
        item("Cast\u{2026}"),
    ])]);
    assert_eq!(
        menu_items(&world, PID),
        ["Back", "Reload  ", "Line", "break", "Cast\u{2026}"]
    );
    // the menu shows at 1 s: asked every 250 ms until then
    assert_eq!(world.slept(), [0.25; 4]);
    // no menu: 24 times, 6 s in all
    let none = browser(Vec::new());
    assert!(menu_items(&none, PID).is_empty());
    assert_eq!(none.slept(), [0.25; 24]);
    assert_eq!(none.searches(), 24);
}

#[test]
fn test_press_invokes_the_button_by_its_name_in_any_case_as_uia_press() {
    let world = browser(vec![
        Node::new("m").named("Save").kind(MENU_ITEM).pid(PID).invokable(),
        Node::new("s").named("Save").pid(PID).invokable().from(1.0),
    ]);
    assert!(press(&world, PID, "save", 30));
    assert_eq!(world.log(), ["invoke Save"]);
    assert_eq!(world.slept(), [0.5, 0.5]);
    // a press that fails was still "pressed"
    let failing = browser(vec![Node::new("s").named("Save").pid(PID).invoke_fails()]);
    assert!(press(&failing, PID, "Save", 1));
    assert_eq!(failing.log(), ["invoke Save"]);
    // not there: `tries` times 0.5 s apart, then "absent"; another program's button is never pressed
    let absent = browser(Vec::new());
    assert!(!press(&absent, PID, "Save", 3));
    assert_eq!(absent.slept(), [0.5; 3]);
    assert!(absent.log().is_empty());
    assert!(!press(&absent, PID, "Save", 0));
}

#[test]
fn test_shields_are_left_to_right_with_their_middles_as_the_icon_check_printed_them() {
    let shield = |x: f64| {
        Node::new("shield")
            .named(&format!("Thoron adblock: {x}"))
            .pid(PID)
            .at(x, 10.0, 25.0, 25.0)
    };
    let world = browser(vec![
        Node::new("toolbar")
            .pid(PID)
            .kind(50021)
            .with(vec![shield(500.0).from(0.5), shield(100.0).from(0.5)]),
        Node::new("other")
            .named("Thoron adblockX")
            .pid(PID)
            .at(1.0, 1.0, 9.0, 9.0),
        Node::new("empty").named("Thoron adblock: hidden").pid(PID).from(0.5),
    ]);
    let found = shields(&world, PID, 24);
    // 100 + 25 / 2 = 112.5 is 112, as PowerShell's [int] rounds; the one without a rectangle sorts last and is
    // left out (its middle is no number)
    assert_eq!(
        printed(&found),
        r#"[{"y":22,"w":25,"name":"Thoron adblock: 100","x":112},{"y":22,"w":25,"name":"Thoron adblock: 500","x":512}]"#
    );
    assert_eq!(world.slept(), [0.25, 0.25]);
    let none = browser(Vec::new());
    assert!(shields(&none, PID, 4).is_empty());
    assert_eq!(none.slept(), [0.25; 4]);
}

#[test]
fn test_window_shields_are_only_those_of_that_window() {
    let shield = |x: f64| {
        Node::new("shield")
            .named(&format!("Thoron adblock: {x}"))
            .pid(PID)
            .at(x, 10.0, 25.0, 25.0)
    };
    // two windows at the same place on the screen: the first one's shield is not the second's
    let world = browser(vec![
        Node::new("main")
            .pid(PID)
            .handle(11)
            .at(0.0, 0.0, 800.0, 600.0)
            .with(vec![shield(100.0)]),
        Node::new("app")
            .pid(PID)
            .handle(22)
            .at(0.0, 0.0, 800.0, 600.0)
            .with(vec![]),
    ]);
    assert_eq!(window_shields(&world, 11, PID, 1).len(), 1);
    assert!(window_shields(&world, 22, PID, 2).is_empty());
    assert_eq!(shields(&world, PID, 1).len(), 1);
    // a window that is gone has none
    assert!(window_shields(&world, 33, PID, 1).is_empty());
}

#[test]
fn test_a_menu_item_is_chosen_by_the_start_of_its_name_as_invoke_chose_it() {
    let item = |name: &str| Node::new("item").named(name).kind(MENU_ITEM).pid(PID).invokable();
    let world = browser(vec![Node::new("menu")
        .pid(PID)
        .kind(50009)
        .with(vec![item("Block element..."), item("Block element in frame...")])]);
    assert_eq!(choose_menu_item(&world, PID, "Block element in frame"), "chosen");
    assert_eq!(choose_menu_item(&world, PID, "Block element"), "chosen");
    assert_eq!(
        world.log(),
        ["invoke Block element in frame...", "invoke Block element..."]
    );
    assert!(world.slept().is_empty());
    let none = browser(Vec::new());
    assert_eq!(choose_menu_item(&none, PID, "Block element"), "no item");
    assert_eq!(none.slept(), [0.25; 24]);
    let failing = browser(vec![Node::new("i")
        .named("Block element...")
        .kind(MENU_ITEM)
        .pid(PID)
        .invoke_fails()]);
    assert_eq!(choose_menu_item(&failing, PID, "Block element"), "chosen");
}

#[test]
fn test_named_elements_are_those_with_a_name_and_a_width_as_the_demo_printed_them() {
    let world = browser(vec![
        Node::new("b").named("Back").pid(PID).at(10.0, 20.0, 30.0, 40.0),
        Node::new("unnamed").named("").pid(PID).at(10.0, 20.0, 30.0, 40.0),
        Node::new("flat").named("Flat").pid(PID).at(10.0, 20.0, 0.0, 40.0),
        Node::new("new")
            .named("New kind")
            .kind(50040)
            .pid(PID)
            .at(1.0, 2.0, 3.0, 4.0),
    ]);
    assert_eq!(
        printed(&named_elements(&world, PID)),
        r#"[{"h":600,"name":"Thoron","y":0,"kind":"ControlType.Window","x":0,"w":800},{"h":40,"name":"Back","y":20,"kind":"ControlType.Button","x":10,"w":30},{"h":4,"name":"New kind","y":2,"kind":null,"x":1,"w":3}]"#
    );
    let found = named_elements(&world, PID);
    assert_eq!(found[1]["name"], json!("Back"));
}

#[test]
fn test_control_types_are_named_as_system_windows_automation_names_them() {
    assert_eq!(control_type_name(50000), "ControlType.Button");
    assert_eq!(control_type_name(50004), "ControlType.Edit");
    assert_eq!(control_type_name(50005), "ControlType.Hyperlink");
    assert_eq!(control_type_name(50020), "ControlType.Text");
    assert_eq!(control_type_name(50032), "ControlType.Window");
    assert_eq!(control_type_name(50038), "ControlType.Separator");
    // the ones it does not know (SemanticZoom, AppBar and later) and what is no control type
    assert_eq!(control_type_name(50039), "");
    assert_eq!(control_type_name(50040), "");
    assert_eq!(control_type_name(49999), "");
    assert_eq!(control_type_name(0), "");
}

#[test]
fn test_a_failed_call_is_said_as_powershell_says_it() {
    assert_eq!(
        Failure::new("SetValue", 1, "Operation is not valid.").to_string(),
        "Exception calling \"SetValue\" with \"1\" argument(s): \"Operation is not valid.\""
    );
    assert_eq!(
        Failure::new("SetFocus", 0, CANNOT_FOCUS).message,
        "Target element cannot receive focus."
    );
}

#[test]
fn test_parameters_bind_as_powershell_binds_them() {
    let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    let names = ["Process", "Password"];
    // a start that fits two names is refused
    assert_eq!(
        bind(&args(&["-P", "x"]), &names),
        Err(
            "Parameter cannot be processed because the parameter name 'P' is ambiguous. Possible matches include: \
             -Process -Password."
                .into()
        )
    );
    assert_eq!(
        bind(&args(&["-Pa", "x", "y"]), &names),
        Ok(vec![Some("y".into()), Some("x".into())])
    );
    // a lone dash is a value
    assert_eq!(bind(&args(&["-"]), &names), Ok(vec![Some("-".into()), None]));
    assert_eq!(int_param("Seconds", " 90 "), Ok(90));
    assert!(int_param("Seconds", "").is_err());
}

#[test]
fn test_a_search_by_process_is_taken_apart_for_a_desktop_that_names_no_process() {
    let (mine, items) = (Condition::ProcessId(PID), Condition::ControlType(MENU_ITEM));
    assert_eq!(mine.of_process(), Some((PID, Condition::True)));
    assert_eq!(Condition::And(&mine, &items).of_process(), Some((PID, items)));
    assert_eq!(items.of_process(), None);
    assert_eq!(Condition::True.of_process(), None);
}

#[test]
fn test_only_the_unnamed_windows_of_the_process_are_searched() {
    // (what it is, UI Automation's process, Windows' process)
    let windows = vec![
        ("mine", 0, Some(PID)),
        ("another program's", 0, Some(PID + 1)),
        ("one that is named", PID, Some(PID)),
        ("no window", 0, None),
        ("mine, closing", 0, Some(PID)),
        ("my menu", 0, Some(PID)),
    ];
    let found = in_unnamed_windows(
        windows,
        PID,
        |w| (w.1, w.2),
        |w| match w.0 {
            "mine, closing" => Err(Failure::new("FindAll", 2, "gone")),
            _ => Ok(vec![*w]),
        },
    );
    assert_eq!(found.iter().map(|w| w.0).collect::<Vec<_>>(), ["mine", "my menu"]);
}
