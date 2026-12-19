//! The native viewer has one UI per process. Worker threads share its language.
//! This switch only affects display strings, never mesh data or file names.
use std::collections::HashMap;
use std::sync::{
    LazyLock,
    atomic::{AtomicBool, Ordering},
};

static EN: AtomicBool = AtomicBool::new(true);
static MESSAGES: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    let mut table: HashMap<_, _> =
        serde_json::from_str(include_str!("../../translations/common.en.json"))
            .expect("common translations");
    let desktop: HashMap<&str, &str> =
        serde_json::from_str(include_str!("../../translations/desktop.en.json"))
            .expect("desktop translations");
    table.extend(desktop);
    let routes: HashMap<&str, &str> =
        serde_json::from_str(include_str!("../../translations/routes.en.json")).expect("routes");
    table.extend(routes);
    table
});

pub(super) fn initialize() {
    EN.store(!crate::cli::spanish_locale(), Ordering::Relaxed);
}
pub(super) fn english() -> bool {
    EN.load(Ordering::Relaxed)
}
pub(super) fn toggle() {
    EN.fetch_xor(true, Ordering::Relaxed);
}
pub(super) fn tr_ui(text: &str) -> &str {
    if english() {
        MESSAGES.get(text).copied().unwrap_or(text)
    } else {
        text
    }
}

static ROUTES: LazyLock<Vec<(&'static str, &'static str)>> = LazyLock::new(|| {
    let table: HashMap<_, _> =
        serde_json::from_str(include_str!("../../translations/routes.en.json"))
            .expect("route translations");
    let mut keys: Vec<(&str, &str)> = table.into_iter().collect();
    keys.sort_by_key(|(es, _)| std::cmp::Reverse(es.len()));
    keys
});

pub(super) fn route_text(text: &str) -> String {
    if !english() {
        return text.to_owned();
    }
    ROUTES
        .iter()
        .fold(text.to_owned(), |message, (es, en)| message.replace(es, en))
}

#[cfg(test)]
#[test]
fn every_method_has_an_english_label_and_description() {
    for m in crate::reconstruct::Method::ALL {
        for s in [m.label(), m.description()] {
            assert!(MESSAGES.contains_key(s), "{s}");
        }
    }
    for s in crate::samples::Sample::ALL {
        assert!(MESSAGES.contains_key(s.label()));
    }
}
