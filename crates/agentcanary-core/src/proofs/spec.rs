//! Kani proofs for `ArgSpec::selects` and `WhenSpec::holds` against reference predicates.

use crate::spec::{ArgSpec, KwValue, WhenSpec};

const NAMES: [&str; 3] = ["a", "b", "c"];
const LITERALS: [&str; 3] = ["True", "False", "other"];

fn any_opt_bool() -> Option<bool> {
    if kani::any() { Some(kani::any()) } else { None }
}

/// `selects` by position equals the written-out predicate for every spec of
/// up to two positions (no keywords) and every query.
#[kani::proof]
#[kani::unwind(4)]
fn arg_spec_selects_by_position_matches_reference() {
    let (p0, p1): (usize, usize) = (kani::any(), kani::any());
    let n: u8 = kani::any();
    kani::assume(n <= 2);
    let pos = match n {
        0 => vec![],
        1 => vec![p0],
        _ => vec![p0, p1],
    };
    let spec = ArgSpec {
        pos,
        kw: vec![],
        head: kani::any(),
        receiver: false,
    };
    let q: usize = kani::any();
    let expected = (n >= 1 && q == p0) || (n >= 2 && q == p1);
    assert_eq!(spec.selects(Some(q), Some("a")), expected);
    assert!(!spec.selects(None, Some("a")));
    assert!(!spec.selects(None, None));
}

/// `selects` by keyword equals the written-out predicate for every spec of
/// up to two keywords from three names (no positions) and every query.
#[kani::proof]
#[kani::unwind(4)]
fn arg_spec_selects_by_keyword_matches_reference() {
    let (k0, k1): (usize, usize) = (kani::any(), kani::any());
    kani::assume(k0 < 3 && k1 < 3);
    let n: u8 = kani::any();
    kani::assume(n <= 2);
    let kw = match n {
        0 => vec![],
        1 => vec![NAMES[k0].to_owned()],
        _ => vec![NAMES[k0].to_owned(), NAMES[k1].to_owned()],
    };
    let spec = ArgSpec {
        pos: vec![],
        kw,
        head: kani::any(),
        receiver: false,
    };
    let q: usize = kani::any();
    kani::assume(q < 3);
    let expected = (n >= 1 && q == k0) || (n >= 2 && q == k1);
    assert_eq!(spec.selects(None, Some(NAMES[q])), expected);
    assert_eq!(spec.selects(Some(0), Some(NAMES[q])), expected);
    assert!(!spec.selects(Some(0), None));
}

/// `holds` equals the written-out truth table for every combination of
/// `equals`, `absent_or` and keyword value (absent, dynamic, `True`, `False`, other).
#[kani::proof]
#[kani::unwind(8)]
fn when_spec_holds_matches_reference() {
    let equals = any_opt_bool();
    let absent_or = any_opt_bool();
    let spec = WhenSpec {
        kw: "k".to_owned(),
        equals,
        absent_or,
    };
    let lit: usize = kani::any();
    kani::assume(lit < 3);
    let which: u8 = kani::any();
    kani::assume(which < 3);
    let value = match which {
        0 => KwValue::Absent,
        1 => KwValue::Dynamic,
        _ => KwValue::Literal(LITERALS[lit]),
    };
    // The literal's truth value: Some(true), Some(false) or None (not a bool).
    let literal = match (which, lit) {
        (2, 0) => Some(true),
        (2, 1) => Some(false),
        _ => None,
    };
    let expected = if let Some(want) = equals {
        match which {
            0 => false,
            1 => want,
            _ => literal.map_or(want, |got| got == want),
        }
    } else if let Some(want) = absent_or {
        match which {
            0 => true,
            1 => false,
            _ => literal == Some(want),
        }
    } else {
        true
    };
    assert_eq!(spec.holds(value), expected);
}
