// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-strings-check`: Thoron adblock's words in Settings, translated: the
//! offline check (ROADMAP P5.16).

use std::collections::HashSet;

use crate::adblock_strings_check as sc;

#[test]
fn test_the_languages() {
    let langs: HashSet<&str> = sc::WANT.iter().map(|(lang, _)| *lang).collect();
    assert_eq!(langs, HashSet::from(["es", "fr", "de", "pt-BR", "pt-PT", "ru"]));
}

#[test]
fn test_a_translated_page_passes() {
    let text = "Ajustes\nAnuncios y rastreadores\nLos anuncios y muchos rastreadores se bloquean antes de cargarse";
    assert_eq!(sc::language_problems("es", text), Vec::<String>::new());
}

#[test]
fn test_english_or_missing_text_fails() {
    let english = "Ads and trackers\nAds and many trackers are blocked before they load";
    assert_eq!(sc::language_problems("es", english).len(), 4);
    assert_eq!(sc::language_problems("ru", "Реклама и трекеры").len(), 1);
    assert_eq!(
        sc::language_problems("ru", "Реклама и трекеры"),
        ["ru: 'Реклама и многие трекеры блокируются' is not on the page"]
    );
}
