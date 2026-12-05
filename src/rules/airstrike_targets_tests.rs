use super::{AirstrikeKind, AirstrikeTargets};

#[test]
fn the_default_designates_buildings_only() {
    let targets = AirstrikeTargets::DEFAULT;
    assert!(targets.allows(AirstrikeKind::Building));
    assert!(!targets.allows(AirstrikeKind::Infantry));
    assert!(!targets.allows(AirstrikeKind::Unit));
    assert!(!targets.allows(AirstrikeKind::Aircraft));
}

#[test]
fn units_select_aircraft_as_phobos_reads_it() {
    let targets = AirstrikeTargets::parse("units").unwrap();
    assert!(targets.allows(AirstrikeKind::Unit));
    assert!(targets.allows(AirstrikeKind::Aircraft));
    assert!(!targets.allows(AirstrikeKind::Infantry));
}

#[test]
fn aircraft_alone_selects_no_techno_kind() {
    let targets = AirstrikeTargets::parse("aircraft").unwrap();
    for kind in [
        AirstrikeKind::Infantry,
        AirstrikeKind::Unit,
        AirstrikeKind::Aircraft,
        AirstrikeKind::Building,
    ] {
        assert!(!targets.allows(kind), "aircraft alone allows {kind:?}");
    }
    // The token is inert for a list that names a techno kind, and `units`
    // remains the token that admits aircraft.
    let targets = AirstrikeTargets::parse("aircraft,units").unwrap();
    assert!(targets.allows(AirstrikeKind::Unit));
    assert!(targets.allows(AirstrikeKind::Aircraft));
    let targets = AirstrikeTargets::parse("aircraft,infantry").unwrap();
    assert!(targets.allows(AirstrikeKind::Infantry));
    assert!(!targets.allows(AirstrikeKind::Unit));
}

#[test]
fn land_and_water_alone_admit_every_techno_kind() {
    for token in ["land", "water", "land,none"] {
        let targets = AirstrikeTargets::parse(token).unwrap();
        for kind in [
            AirstrikeKind::Infantry,
            AirstrikeKind::Unit,
            AirstrikeKind::Aircraft,
            AirstrikeKind::Building,
        ] {
            assert!(targets.allows(kind), "{token} refuses {kind:?}");
        }
    }
}

#[test]
fn empty_alone_selects_no_techno_kind() {
    let targets = AirstrikeTargets::parse("empty").unwrap();
    for kind in [
        AirstrikeKind::Infantry,
        AirstrikeKind::Unit,
        AirstrikeKind::Aircraft,
        AirstrikeKind::Building,
    ] {
        assert!(!targets.allows(kind), "empty alone allows {kind:?}");
    }
}

#[test]
fn a_contents_bit_makes_a_land_list_read_the_target_kinds() {
    let targets = AirstrikeTargets::parse("land,infantry").unwrap();
    assert!(targets.allows(AirstrikeKind::Infantry));
    assert!(!targets.allows(AirstrikeKind::Unit));
    assert!(!targets.allows(AirstrikeKind::Aircraft));
    assert!(!targets.allows(AirstrikeKind::Building));

    let targets = AirstrikeTargets::parse("empty,units").unwrap();
    assert!(!targets.allows(AirstrikeKind::Infantry));
    assert!(targets.allows(AirstrikeKind::Unit));
    assert!(targets.allows(AirstrikeKind::Aircraft));
    assert!(!targets.allows(AirstrikeKind::Building));

    let targets = AirstrikeTargets::parse("land,aircraft").unwrap();
    for kind in [
        AirstrikeKind::Infantry,
        AirstrikeKind::Unit,
        AirstrikeKind::Aircraft,
        AirstrikeKind::Building,
    ] {
        assert!(
            !targets.allows(kind),
            "land,aircraft selects no techno kind but allows {kind:?}"
        );
    }
}

#[test]
fn a_strange_building_reads_the_units_bit() {
    assert_eq!(
        AirstrikeKind::for_building(true),
        AirstrikeKind::Unit,
        "a 1x1 UndeploysInto building is Phobos' IsStrange building"
    );
    assert_eq!(AirstrikeKind::for_building(false), AirstrikeKind::Building);
}

#[test]
fn names_accumulate_across_one_comma_list() {
    let targets = AirstrikeTargets::parse(" Infantry , BUILDINGS ").unwrap();
    assert!(targets.allows(AirstrikeKind::Infantry));
    assert!(targets.allows(AirstrikeKind::Building));
    assert!(!targets.allows(AirstrikeKind::Unit));
}

#[test]
fn none_designates_nothing_and_all_designates_every_kind() {
    let none = AirstrikeTargets::parse("none").unwrap();
    for kind in [
        AirstrikeKind::Infantry,
        AirstrikeKind::Unit,
        AirstrikeKind::Aircraft,
        AirstrikeKind::Building,
    ] {
        assert!(!none.allows(kind), "none allows {kind:?}");
    }
    let all = AirstrikeTargets::parse("all").unwrap();
    for kind in [
        AirstrikeKind::Infantry,
        AirstrikeKind::Unit,
        AirstrikeKind::Aircraft,
        AirstrikeKind::Building,
    ] {
        assert!(all.allows(kind), "all refuses {kind:?}");
    }
}

#[test]
fn an_unreadable_list_leaves_the_default_in_place() {
    assert_eq!(AirstrikeTargets::parse("units, tanks"), None);
    assert_eq!(AirstrikeTargets::parse(""), None);
}
