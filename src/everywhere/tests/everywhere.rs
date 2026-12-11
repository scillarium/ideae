use super::*;

fn hit(name: &str, what: &str) -> Hit {
    Hit { path: format!("src/{name}.rs"), line: 1, col: 0, text: format!("{name}{DETAIL}{what}"), ranges: Vec::new() }
}

/// Shift tapped twice, nothing between and soon: asked for; a key between, the taps too far apart, a press of
/// the pointer between, or a tap of another modifier: not. Settings' keys tell which modifier's taps.
#[core::prelude::v1::test]
fn shift_tapped_twice_alone_and_soon_is_asked_for() {
    let tap = |key: &str| Keystroke { key: key.into(), key_char: None, modifiers: Modifiers::default() };
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut taps = Taps::default();
    assert!(!taps.keystroke(&tap("shift"), "shift", at(0)), "one tap");
    assert!(taps.keystroke(&tap("shift"), "shift", at(250)), "the second, soon after");
    assert!(!taps.keystroke(&tap("shift"), "shift", at(400)), "a third begins again");
    assert!(!taps.keystroke(&tap("shift"), "shift", at(1000)), "too far apart");
    let shift_tab = Keystroke { key: "tab".into(), key_char: None, modifiers: Modifiers { shift: true, ..Default::default() } };
    assert!(!taps.keystroke(&shift_tab, "shift", at(1100)) && !taps.keystroke(&tap("shift"), "shift", at(1200)), "a key between");
    taps.forget();
    assert!(!taps.keystroke(&tap("shift"), "shift", at(1300)), "a press of the pointer between");
    assert!(!taps.keystroke(&tap("control"), "shift", at(1350)) && !taps.keystroke(&tap("shift"), "shift", at(1400)), "another modifier");
    assert!(taps.keystroke(&tap("shift"), "shift", at(1500)));
    assert_eq!(tapped_modifier("shift shift"), Some("shift"));
    assert_eq!(tapped_modifier("ctrl ctrl"), Some("control"));
    assert_eq!(tapped_modifier("cmd-shift-o"), None);
    assert_eq!(tapped_modifier("shift ctrl"), None);
    assert_eq!(tapped_modifier("shift"), None);
}

#[core::prelude::v1::test]
fn classes_come_apart_and_best_first() {
    let found = vec![
        hit("refusal", "method in PaymentFactory"),
        hit("OldPaymentFactoryAdapter", "class"),
        hit("PaymentFactoryTest", "class"),
        hit("PaymentFactory", "class"),
        hit("payment", "function"),
        hit("PaymentKind", "enum"),
        hit("P", "type parameter"),
    ];
    let (classes, rest) = split_symbols(found, "PaymentF");
    let names = |hits: &[Hit]| hits.iter().map(|h| h.text.split(DETAIL).next().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(names(&classes)[..3], ["PaymentFactory", "PaymentFactoryTest", "OldPaymentFactoryAdapter"], "the one typed out first, a longer one after, one where it starts later last");
    assert!(names(&classes).contains(&"PaymentKind".to_string()), "an enum is a class here");
    assert!(!names(&classes).contains(&"P".to_string()), "a type parameter is none");
    assert!(names(&rest).iter().all(|n| n == "refusal" || n == "payment" || n == "P"), "methods and functions apart: {:?}", names(&rest));
    assert_eq!(Tab::All.next(false), Tab::Classes);
    assert_eq!(Tab::All.next(true), Tab::Text, "back round");
}
