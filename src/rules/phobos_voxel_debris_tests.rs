//! Phobos `DebrisMinimums=` and `DebrisTypes.Limit=` on a TechnoType, next to
//! the stock `DebrisMaximums=` reader they pair with.

use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::{ObjectCategory, ObjectType};

fn object(body: &str) -> ObjectType {
    let ini = IniFile::from_str(body);
    ObjectType::from_ini_section(
        "TEST",
        ini.section("TEST").unwrap(),
        ObjectCategory::Vehicle,
    )
}

#[test]
fn an_unset_limit_stays_pending_for_the_debris_block() {
    // `TechnoTypeExt::DebrisTypes_Limit` is a `Nullable<bool>`; the
    // `min(DebrisTypes.Count, DebrisMaximums.Count) > 1` default is the
    // extension's, evaluated where the block runs because the two lists are
    // read separately.
    let kind = object("[TEST]\nDebrisTypes=TIRE\nDebrisMaximums=4\n");
    assert_eq!(kind.debris_maximums, [4]);
    assert_eq!(kind.debris_types_limit, None);
    assert!(kind.debris_minimums.is_empty());

    let kind = object("[TEST]\nDebrisTypes=TIRE,PIECE\nDebrisMaximums=4,6\n");
    assert_eq!(kind.debris_types_limit, None);
}

#[test]
fn the_limit_key_overrides_the_default_and_the_minimums_are_paired() {
    let kind = object(
        "[TEST]\nDebrisTypes=TIRE,PIECE\nDebrisMaximums=4,6\nDebrisMinimums=2,3\n\
         DebrisTypes.Limit=no\n",
    );
    assert_eq!(kind.debris_minimums, [2, 3]);
    assert_eq!(kind.debris_types_limit, Some(false));

    let kind = object("[TEST]\nDebrisTypes=TIRE\nDebrisMaximums=1\nDebrisTypes.Limit=yes\n");
    assert_eq!(kind.debris_types_limit, Some(true));
}

#[test]
fn debris_minimums_skip_invalid_tokens_and_accept_hexadecimal_values() {
    let kind = object("[TEST]\nDebrisMinimums=2,invalid,0Ah\n");
    assert_eq!(kind.debris_minimums, [2, 10]);
}
