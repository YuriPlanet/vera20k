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
fn a_single_maximum_keeps_the_stock_restart() {
    // The extension's compatibility default: one `DebrisMaximums` entry means
    // the stock cycling selector still owns the block, so a stock section
    // keeps throwing its tyres.
    let kind = object("[TEST]\nDebrisTypes=TIRE\nDebrisMaximums=4\n");
    assert_eq!(kind.debris_maximums, [4]);
    assert!(!kind.debris_types_limit);
    assert!(kind.debris_minimums.is_empty());
}

#[test]
fn several_maximums_turn_the_limit_on_by_default() {
    let kind = object("[TEST]\nDebrisTypes=TIRE,PIECE\nDebrisMaximums=4,6\n");
    assert_eq!(kind.debris_maximums, [4, 6]);
    assert!(kind.debris_types_limit);
}

#[test]
fn the_limit_key_overrides_the_default_and_the_minimums_are_paired() {
    let kind = object(
        "[TEST]\nDebrisTypes=TIRE,PIECE\nDebrisMaximums=4,6\nDebrisMinimums=2,3\n\
         DebrisTypes.Limit=no\n",
    );
    assert_eq!(kind.debris_minimums, [2, 3]);
    assert!(!kind.debris_types_limit);

    let kind = object("[TEST]\nDebrisTypes=TIRE\nDebrisMaximums=1\nDebrisTypes.Limit=yes\n");
    assert!(kind.debris_types_limit);
}
