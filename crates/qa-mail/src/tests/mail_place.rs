// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail mail-place-check`: Thoron M-Notifier's envelope, where it is and what it says (ROADMAP
//! P5.76). Windows only, as the check.

use thoron_qa::win::Button;

use crate::mail_place_check::*;

fn button(name: &str, x: i64, y: i64, w: i64, h: i64) -> Button {
    Button {
        name: name.into(),
        x,
        y,
        w,
        h,
    }
}

fn tall(name: &str, x: i64) -> Button {
    button(name, x, 10, 34, 34)
}

fn address() -> Button {
    button("Thoron M-Notifier: 3 unread", 500, 14, 24, 24)
}

fn toolbar() -> Button {
    tall("Thoron M-Notifier: 3 unread", 700)
}

#[test]
fn test_envelopes_are_told_apart_by_height() {
    assert_eq!(
        envelopes(&[address(), toolbar(), tall("Back", 10)]),
        (Some(address()), Some(toolbar()))
    );
    assert_eq!(envelopes(&[tall("Thoron adblock: on", 600)]), (None, None));
}

#[test]
fn test_place() {
    assert!(place_problems("toolbar", None, Some(&toolbar())).is_empty());
    assert!(place_problems("address", Some(&address()), None).is_empty());
    assert!(place_problems("both", Some(&address()), Some(&toolbar())).is_empty());
    assert_eq!(
        place_problems("toolbar", Some(&address()), Some(&toolbar())),
        ["place: 'toolbar', but there is an envelope in the address bar: True, in the toolbar: True"]
    );
    assert!(!place_problems("both", None, Some(&toolbar())).is_empty());
}

#[test]
fn test_says() {
    assert!(says_problems("x", "Thoron M-Notifier: 3 unread", "Thoron M-Notifier: 3 unread").is_empty());
    assert!(!says_problems("x", "Thoron M-Notifier: 1 new, 3 unread", "Thoron M-Notifier: 3 unread").is_empty());
}

#[test]
fn test_toolbar_position() {
    let menu = tall("Thoron", 820);
    let ext = tall("Extensions", 740);
    let after_address = [
        address(),
        tall("Thoron M-Notifier: 3 unread", 660),
        ext.clone(),
        menu.clone(),
    ];
    assert!(position_problems("toolbar-position", "address", &after_address)
        .unwrap()
        .is_empty());
    assert!(!position_problems("toolbar-position", "menu", &after_address)
        .unwrap()
        .is_empty());
    let next_to_menu = [
        address(),
        ext.clone(),
        tall("Thoron M-Notifier: 3 unread", 780),
        menu.clone(),
    ];
    assert!(position_problems("toolbar-position", "menu", &next_to_menu)
        .unwrap()
        .is_empty());
    assert!(position_problems("toolbar-position", "extensions", &next_to_menu)
        .unwrap()
        .is_empty());
    let last = [address(), ext, menu, tall("Thoron M-Notifier: 3 unread", 900)];
    assert_eq!(
        position_problems("toolbar-position", "extensions", &last).unwrap(),
        ["position: 'after the extensions', but the envelope is last (['Extensions', 'Thoron', 'Thoron M-Notifier: 3 u'])"]
    );
    assert!(!position_problems("toolbar-position", "address", &[address()])
        .unwrap()
        .is_empty());
}

#[test]
fn test_address_position() {
    let star = button("Bookmark this tab", 540, 14, 24, 24);
    let at_end = [
        star.clone(),
        button("Thoron M-Notifier: 3 unread", 570, 14, 24, 24),
        toolbar(),
    ];
    assert!(position_problems("address-position", "end", &at_end)
        .unwrap()
        .is_empty());
    assert!(!position_problems("address-position", "start", &at_end)
        .unwrap()
        .is_empty());
    assert!(!position_problems("address-position", "icons", &at_end)
        .unwrap()
        .is_empty());
    let first = [address(), star, toolbar()];
    assert!(position_problems("address-position", "start", &first)
        .unwrap()
        .is_empty());
    assert!(position_problems("address-position", "icons", &first)
        .unwrap()
        .is_empty());
    assert!(!position_problems("address-position", "end", &[toolbar()])
        .unwrap()
        .is_empty());
}

#[test]
fn test_drag() {
    let shield = tall("Thoron adblock: nothing to block on this page", 740);
    let left = [tall("Thoron M-Notifier: 3 unread", 700), shield.clone()];
    assert!(drag_problems("x", "mail", &left, false).is_empty());
    assert!(!drag_problems("x", "adblock", &left, false).is_empty());
    assert!(!drag_problems("x", "mail", &left, true).is_empty());
    let right = [shield.clone(), tall("Thoron M-Notifier: 3 unread", 780)];
    assert!(drag_problems("x", "adblock", &right, false).is_empty());
    assert_eq!(
        drag_problems("x", "mail", std::slice::from_ref(&shield), false),
        ["drag: x: the toolbar has an envelope: False, a shield: True"]
    );
    assert_eq!(middle(&shield), (757, 27));
}

#[test]
fn test_the_buttons_right_of_the_address_bar() {
    let row = [
        tall("Back", -3990),
        tall("Reload", -3950),
        tall("Thoron M-Notifier: 3 unread", -3300),
        tall("Thoron", -3260),
    ];
    let names: Vec<String> = right_of_bar(&row, &row[2]).into_iter().map(|b| b.name).collect();
    assert_eq!(names, ["Thoron M-Notifier: 3 unread", "Thoron"]);
    assert_eq!(right_of_bar(&row[..1], &row[0]), row[..1]);
}

#[test]
fn test_the_security_chip_is_not_one_of_the_icons() {
    let chip = button("View site information", 120, 14, 24, 24);
    let star = button("Bookmark this tab", 530, 14, 24, 24);
    assert_eq!(
        trailing_icons(&[chip.clone(), address(), star.clone()], &address()),
        [address(), star.clone()]
    );
    assert!(
        position_problems("address-position", "start", &[chip, address(), star, toolbar()])
            .unwrap()
            .is_empty()
    );
}
