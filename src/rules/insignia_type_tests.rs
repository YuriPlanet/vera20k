use super::{InsigniaTypeCatalog, PhobosDrawGlobals, PhobosInsignia};
use crate::rules::building_select_bracket::BuildingSelectBracketPosition;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::phobos_shields::AffectedHouse;

fn catalog(text: &str) -> InsigniaTypeCatalog {
    let mut catalog = InsigniaTypeCatalog::default();
    catalog.apply_pass(&IniFile::from_str(text));
    catalog
}

fn section(text: &str) -> IniSection {
    IniFile::from_str(text).section("TEST").unwrap().clone()
}

fn apply(
    insignia: &mut PhobosInsignia,
    section: &IniSection,
    catalog: Option<&InsigniaTypeCatalog>,
    weapon_count: i32,
    gunner: bool,
) {
    insignia.apply_pass(section, catalog, weapon_count, gunner);
}

#[test]
fn catalog_keeps_every_applied_image_so_a_failed_load_falls_back() {
    let mut catalog = catalog("[InsigniaTypes]\n0=TYPE\n[TYPE]\nInsignia=loaded\n");
    catalog.apply_pass(&IniFile::from_str("[TYPE]\nInsignia=missing\n"));
    assert_eq!(
        catalog.entry("TYPE").unwrap().images[0],
        ["loaded.shp", "missing.shp"],
        "the SHP reader assigns only on a successful load"
    );
    catalog.apply_pass(&IniFile::from_str("[TYPE]\nInsignia.Elite=lost\n"));
    let entry = catalog.entry("TYPE").unwrap();
    assert_eq!(entry.images[2], ["loaded.shp", "missing.shp", "lost.shp"]);
    assert_eq!(
        entry.images[1],
        ["loaded.shp", "missing.shp"],
        "rank keys only append their own history"
    );
}

#[test]
fn insignia_type_resolves_per_pass_and_falls_back_to_direct_keys() {
    let catalog = catalog("[InsigniaTypes]\n0=SOME\n[SOME]\nInsignia=typed\nInsigniaFrame=6\n");
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section(
            "[TEST]\nInsigniaType=SOME\nInsignia=direct\nInsigniaFrames=1,2,3\n\
             WeaponCount=1\nInsignia.Weapon1=directgun\nInsigniaType.Weapon1=SOMEGUN\n",
        ),
        Some(&catalog),
        1,
        true,
    );
    assert_eq!(
        insignia.base.images[0],
        ["typed.shp"],
        "a resolved InsigniaType overrides the direct keys"
    );
    assert_eq!(insignia.base.frames, [6, 6, 6]);
    assert_eq!(
        insignia.base.frame_lists,
        [-1, -1, -1],
        "InsigniaType holds no frame vector and clears the direct one"
    );
    assert_eq!(
        insignia.weapons[0].images[0],
        ["directgun.shp"],
        "an unknown InsigniaType.Weapon1 falls back to the direct keys"
    );

    // Phobos keeps the `InsigniaTypeClass*` pointer across passes: a later
    // layer without the key reads the direct keys into their own slots, but
    // the retained type still wins until a blank `InsigniaType=` clears it.
    apply(
        &mut insignia,
        &section("[TEST]\nInsignia=later\n"),
        Some(&catalog),
        1,
        true,
    );
    assert_eq!(insignia.base.images[0], ["typed.shp"]);
    assert_eq!(insignia.base.frames, [6, 6, 6]);
    assert_eq!(
        insignia.base.direct_images[0],
        ["direct.shp", "later.shp"],
        "direct keys keep accumulating behind the active type"
    );

    // An unknown type name is not a resolution: the retained pointer stays.
    apply(
        &mut insignia,
        &section("[TEST]\nInsigniaType=UNKNOWN\nInsignia=direct2\nInsigniaFrame=9\n"),
        Some(&catalog),
        1,
        true,
    );
    assert_eq!(insignia.base.images[0], ["typed.shp"]);
    assert_eq!(insignia.base.frames, [6, 6, 6]);
    assert_eq!(
        insignia.base.direct_images[0],
        ["direct.shp", "later.shp", "direct2.shp"]
    );
}

#[test]
fn a_blank_insignia_type_clears_the_pointer_and_restores_direct_keys() {
    let catalog = catalog("[InsigniaTypes]\n0=TYPE\n[TYPE]\nInsignia=typed\nInsigniaFrame=6\n");
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section("[TEST]\nInsigniaType=TYPE\nInsignia=direct\nInsigniaFrames=1,2,3\n"),
        Some(&catalog),
        1,
        true,
    );
    assert_eq!(insignia.base.images[0], ["typed.shp"]);
    assert_eq!(insignia.base.frames, [6, 6, 6]);

    let mut blank = IniSection::new("TEST".to_string());
    blank.set("InsigniaType", "");
    blank.set("Insignia", "later");
    blank.set("InsigniaFrame", "9");
    apply(&mut insignia, &blank, Some(&catalog), 1, true);
    assert_eq!(
        insignia.base.images[0],
        ["direct.shp", "later.shp"],
        "the direct keys read while the type was active are retained"
    );
    assert_eq!(insignia.base.frames, [9, 9, 9]);
    assert_eq!(insignia.base.active_type, None);
}

#[test]
fn a_retained_type_reads_catalog_updates_without_the_type_key() {
    let mut catalog = catalog("[InsigniaTypes]\n0=TYPE\n[TYPE]\nInsignia=loaded\n");
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section("[TEST]\nInsigniaType=TYPE\n"),
        Some(&catalog),
        0,
        false,
    );
    assert_eq!(insignia.base.images[0], ["loaded.shp"]);

    catalog.apply_pass(&IniFile::from_str("[TYPE]\nInsignia=later\n"));
    apply(
        &mut insignia,
        &section("[TEST]\nInsignia=direct\n"),
        Some(&catalog),
        0,
        false,
    );
    assert_eq!(
        insignia.base.images[0],
        ["loaded.shp", "later.shp"],
        "the retained type pointer sees the catalog's updated entry"
    );
    assert_eq!(insignia.base.direct_images[0], ["direct.shp"]);
}

#[test]
fn an_entry_named_none_resolves_like_any_other_name() {
    let catalog = catalog("[InsigniaTypes]\n0=none\n[none]\nInsignia=x\n");
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section("[TEST]\nInsigniaType=none\nInsignia=direct\n"),
        Some(&catalog),
        0,
        false,
    );
    assert_eq!(
        insignia.base.images[0],
        ["x.shp"],
        "Enumerable::Find has no none literal"
    );
}

#[test]
fn a_resolved_type_copies_the_entrys_load_history() {
    let mut catalog = catalog("[InsigniaTypes]\n0=TYPE\n[TYPE]\nInsignia=loaded\n");
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section("[TEST]\nInsigniaType=TYPE\n"),
        Some(&catalog),
        0,
        false,
    );
    assert_eq!(insignia.base.images[0], ["loaded.shp"]);

    catalog.apply_pass(&IniFile::from_str("[TYPE]\nInsignia=missing\n"));
    apply(
        &mut insignia,
        &section("[TEST]\nInsigniaType=TYPE\n"),
        Some(&catalog),
        0,
        false,
    );
    assert_eq!(
        insignia.base.images[0],
        ["loaded.shp", "missing.shp"],
        "the type assignment copies the entry's retained pointers"
    );
}

#[test]
fn a_missing_none_token_clears_an_active_type_and_restores_direct_keys() {
    let catalog = catalog("[InsigniaTypes]\n0=TYPE\n[TYPE]\nInsignia=typed\nInsigniaFrame=6\n");
    for reset in ["none", "<none>"] {
        let mut insignia = PhobosInsignia::default();
        apply(
            &mut insignia,
            &section("[TEST]\nInsigniaType=TYPE\nInsignia=direct\nInsigniaFrame=3\n"),
            Some(&catalog),
            0,
            false,
        );
        assert_eq!(insignia.base.images[0], ["typed.shp"]);
        assert_eq!(insignia.base.frames, [6, 6, 6]);

        let later = format!("[TEST]\nInsigniaType={reset}\nInsignia=later\nInsigniaFrame=9\n");
        apply(&mut insignia, &section(&later), Some(&catalog), 0, false);
        assert_eq!(
            insignia.base.images[0],
            ["direct.shp", "later.shp"],
            "a missing `{reset}` entry clears the pointer and restores direct keys"
        );
        assert_eq!(insignia.base.frames, [9, 9, 9]);
        assert_eq!(insignia.base.active_type, None);
    }
}

#[test]
fn phobos_show_enemy_clears_on_the_nullable_none_tokens() {
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section("[TEST]\nInsignia.ShowEnemy=yes\n"),
        None,
        0,
        false,
    );
    assert_eq!(insignia.show_enemy, Some(true));
    apply(
        &mut insignia,
        &section("[TEST]\nUnrelated=1\n"),
        None,
        0,
        false,
    );
    assert_eq!(
        insignia.show_enemy,
        Some(true),
        "an absent key keeps the nullable value"
    );
    apply(
        &mut insignia,
        &section("[TEST]\nInsignia.ShowEnemy=none\n"),
        None,
        0,
        false,
    );
    assert_eq!(insignia.show_enemy, None);
    apply(
        &mut insignia,
        &section("[TEST]\nInsignia.ShowEnemy=no\n"),
        None,
        0,
        false,
    );
    assert_eq!(insignia.show_enemy, Some(false));
    apply(
        &mut insignia,
        &section("[TEST]\nInsignia.ShowEnemy=<none>\n"),
        None,
        0,
        false,
    );
    assert_eq!(insignia.show_enemy, None);
    apply(
        &mut insignia,
        &section("[TEST]\nInsignia.ShowEnemy=yes\n"),
        None,
        0,
        false,
    );
    apply(
        &mut insignia,
        &section("[TEST]\nInsignia.ShowEnemy=<default>\n"),
        None,
        0,
        false,
    );
    assert_eq!(insignia.show_enemy, None);
}

#[test]
fn passenger_type_keys_start_at_zero() {
    let catalog = catalog("[InsigniaTypes]\n0=TYPE\n[TYPE]\nInsignia=typed\n");
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section(
            "[TEST]\nPassengers=1\nInsigniaType.Passengers0=TYPE\n\
             Insignia.Passengers0=direct\n",
        ),
        Some(&catalog),
        0,
        false,
    );
    assert_eq!(insignia.passengers[0].images[0], ["typed.shp"]);
    assert_eq!(
        insignia.passengers[0].active_type.as_deref(),
        Some("TYPE"),
        "PassengersN uses the zero-based carried count"
    );
}

#[test]
fn country_disguise_visibility_reads_house_type_override() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    fn processed(text: &str) -> RuleSet {
        RuleSet::from_processed_rules(
            &RulesLayerStack::new(IniFile::from_str(text))
                .process()
                .unwrap(),
        )
        .unwrap()
    }

    let rules = processed(
        "[Countries]\n0=Americans\n[Americans]\n\
         DisguiseBlinkingVisibility=neutral\n",
    );
    assert_eq!(
        rules.country_disguise_blinking_visibility("Americans"),
        Some(AffectedHouse::NEUTRAL)
    );
    assert_eq!(
        rules.country_disguise_blinking_visibility("Russians"),
        None,
        "an unregistered country has no override"
    );

    let explicit_none =
        processed("[Countries]\n0=Americans\n[Americans]\nDisguiseBlinkingVisibility=none\n");
    assert_eq!(
        explicit_none.country_disguise_blinking_visibility("Americans"),
        Some(AffectedHouse::NONE)
    );

    let mut stack = RulesLayerStack::new(IniFile::from_str(
        "[Countries]\n0=Americans\n[Americans]\nDisguiseBlinkingVisibility=neutral\n",
    ));
    stack.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[Americans]\nDisguiseBlinkingVisibility=<default>\n"),
    );
    let cleared = RuleSet::from_processed_rules(&stack.process().unwrap()).unwrap();
    assert_eq!(
        cleared.country_disguise_blinking_visibility("Americans"),
        None,
        "HouseType's `<default>` clears the override"
    );
}

#[test]
fn weapon_variants_exist_only_for_gunner_types() {
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section("[TEST]\nWeaponCount=2\nInsignia.Weapon1=gun\n"),
        None,
        2,
        false,
    );
    assert!(insignia.weapons.is_empty(), "Gunner=no skips the block");
    apply(
        &mut insignia,
        &section("[TEST]\nWeaponCount=2\nInsignia.Weapon1=gun\n"),
        None,
        2,
        true,
    );
    assert_eq!(insignia.weapons.len(), 2);
    assert_eq!(insignia.weapons[0].images[0], ["gun.shp"]);
}

#[test]
fn weapon_type_keys_match_phobos_one_based_direct_keys() {
    let catalog = catalog("[InsigniaTypes]\n0=TYPE\n[TYPE]\nInsignia=typed\n");
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section(
            "[TEST]\nWeaponCount=2\nInsigniaType.Weapon1=TYPE\n\
             Insignia.Weapon1=direct\nInsignia.Weapon2=second\n",
        ),
        Some(&catalog),
        2,
        true,
    );
    assert_eq!(insignia.weapons[0].images[0], ["typed.shp"]);
    assert_eq!(
        insignia.weapons[1].images[0],
        ["second.shp"],
        "the second direct slot keeps the 1-based weapon number"
    );
}

#[test]
fn selection_merges_passengers_then_weapons() {
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section(
            "[TEST]\nInsignia=base\nInsigniaFrame=1\nInsigniaFrames=1,2,3\n\
             WeaponCount=1\nPassengers=1\n\
             Insignia.Weapon1=gun\nInsigniaFrame.Weapon1=7\n\
             Insignia.Passengers1=carry\nInsigniaFrames.Passengers1=4,4,4\n\
             InsigniaFrame.Passengers1=2\n",
        ),
        None,
        1,
        true,
    );
    let base = insignia.select(None, None);
    assert_eq!(base.layers.len(), 1);
    assert_eq!(base.layers[0][0], ["base.shp"]);
    assert_eq!(base.frames, [1, 1, 1]);
    assert_eq!(base.frame_lists, [1, 2, 3]);

    let carried = insignia.select(None, Some(1));
    assert_eq!(carried.layers.len(), 2);
    assert_eq!(carried.layers[1][0], ["carry.shp"]);
    assert_eq!(carried.frames, [2, 2, 2]);
    assert_eq!(carried.frame_lists, [4, 4, 4]);

    let gunned = insignia.select(Some(0), Some(1));
    assert_eq!(gunned.layers[0][0], ["base.shp"]);
    assert_eq!(gunned.layers[1][0], ["carry.shp"]);
    assert_eq!(
        gunned.layers[2][0],
        ["gun.shp"],
        "layers apply base, passenger, then weapon"
    );
    assert_eq!(gunned.frames, [7, 7, 7]);
    assert_eq!(
        gunned.frame_lists,
        [4, 4, 4],
        "a variant without InsigniaFrames keeps the merged vector"
    );
}

#[test]
fn frame_precedence_matches_draw_insignia() {
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section("[TEST]\nInsigniaFrames=3,4,5\nInsigniaFrame.Veteran=8\n"),
        None,
        0,
        false,
    );
    let selection = insignia.select(None, None);
    assert_eq!(
        selection.frame(0, true),
        Some(3),
        "custom rookie uses InsigniaFrames.X"
    );
    assert_eq!(
        selection.frame(1, true),
        Some(8),
        "the single Veteran frame wins over the vector"
    );
    assert_eq!(selection.frame(2, true), Some(5), "Elite falls back to Z");
    assert_eq!(
        selection.frame(2, false),
        Some(5),
        "the vector wins over the stock default"
    );

    let bare = PhobosInsignia::default().select(None, None);
    assert_eq!(bare.frame(0, true), Some(0), "custom default frame 0");
    assert_eq!(bare.frame(0, false), None, "stock rookie draws nothing");
    assert_eq!(bare.frame(1, false), Some(14), "stock Veteran frame 14");
    assert_eq!(bare.frame(2, false), Some(15), "stock Elite frame 15");
}

/// The production rules owner, not the section reader alone: Phobos reads the
/// insignia keys on every reached TechnoType pass, so `RuleSet` carries the
/// accumulated slots.
mod layered_rules {
    use crate::rules::ini_parser::{IniFile, IniSection};
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    fn layered(root: &str, layer: &str) -> RuleSet {
        let mut stack = RulesLayerStack::new(IniFile::from_str(root));
        stack.push(RulesLayerKind::Scenario, IniFile::from_str(layer));
        RuleSet::from_processed_rules(&stack.process().unwrap()).unwrap()
    }

    #[test]
    fn direct_keys_accumulate_across_layers() {
        let rules = layered(
            "[InfantryTypes]\n0=GUY\n[GUY]\nStrength=100\nInsignia=one\nInsigniaFrame=3\n",
            "[GUY]\nInsignia=two\n",
        );
        let insignia = &rules.object("GUY").unwrap().phobos_insignia;
        assert_eq!(insignia.base.images[0], ["one.shp", "two.shp"]);
        assert_eq!(insignia.base.frames, [3, 3, 3]);
    }

    #[test]
    fn a_scenario_insignia_type_resolves_before_its_type_read() {
        let rules = layered(
            "[InfantryTypes]\n0=GUY\n[GUY]\nStrength=100\nInsignia=one\n",
            "[InsigniaTypes]\n0=MAPTYPE\n[MAPTYPE]\nInsignia=typed\nInsigniaFrame=6\n\
             [GUY]\nInsigniaType=MAPTYPE\n",
        );
        let insignia = &rules.object("GUY").unwrap().phobos_insignia;
        assert_eq!(
            insignia.base.images[0],
            ["typed.shp"],
            "the type replaces the earlier direct name"
        );
        assert_eq!(insignia.base.frames, [6, 6, 6]);
        assert!(rules.insignia_types().entry("MAPTYPE").is_some());
    }

    #[test]
    fn a_later_layer_without_the_type_keeps_the_type_and_ignores_direct_keys() {
        let rules = layered(
            "[InfantryTypes]\n0=GUY\n[GUY]\nStrength=100\nInsigniaType=TYPE\n\
             [InsigniaTypes]\n0=TYPE\n[TYPE]\nInsignia=typed\nInsigniaFrame=6\n",
            "[GUY]\nInsignia=later\n",
        );
        let insignia = &rules.object("GUY").unwrap().phobos_insignia;
        assert_eq!(
            insignia.base.images[0],
            ["typed.shp"],
            "Phobos' retained type pointer keeps winning over later direct keys"
        );
        assert_eq!(insignia.base.frames, [6, 6, 6]);
        assert_eq!(insignia.base.direct_images[0], ["later.shp"]);
    }

    #[test]
    fn a_blank_type_in_a_later_layer_restores_the_direct_keys() {
        let mut stack = RulesLayerStack::new(IniFile::from_str(
            "[InfantryTypes]\n0=GUY\n[GUY]\nStrength=100\nInsigniaType=TYPE\nInsignia=one\n\
             [InsigniaTypes]\n0=TYPE\n[TYPE]\nInsignia=typed\n",
        ));
        // The fresh parser drops an empty value, so a blank key that reaches a
        // reader is an in-memory/synthetic entry; exercise the pointer reset.
        let mut blank = IniSection::new("GUY".to_string());
        blank.set("InsigniaType", "");
        blank.set("Insignia", "two");
        stack.push(RulesLayerKind::Scenario, IniFile::from_sections([blank]));
        let rules = RuleSet::from_processed_rules(&stack.process().unwrap()).unwrap();
        let insignia = &rules.object("GUY").unwrap().phobos_insignia;
        assert_eq!(insignia.base.images[0], ["one.shp", "two.shp"]);
        assert_eq!(insignia.base.active_type, None);
    }
}

#[test]
fn draw_globals_start_at_the_phobos_defaults_and_read_their_adjustments() {
    let defaults = PhobosDrawGlobals::default();
    assert!(defaults.enemy_insignia);
    assert!(!defaults.only_on_selected);
    assert!(!defaults.use_pixel_selection_bracket_delta);
    assert_eq!(defaults.adjust_infantry, [5, 2]);
    assert_eq!(defaults.adjust_units, [10, 6]);
    assert_eq!(defaults.adjust_buildings, [10, 6]);
    assert_eq!(defaults.buildings_anchor, None);

    let globals = PhobosDrawGlobals::from_ini(&IniFile::from_str(
        "[General]\nEnemyInsignia=no\n\
         [AudioVisual]\nDrawInsignia.OnlyOnSelected=yes\n\
         DrawInsignia.UsePixelSelectionBracketDelta=yes\n\
         DrawInsignia.AdjustPos.Infantry=1,2\n\
         DrawInsignia.AdjustPos.Units=3,4\n\
         DrawInsignia.AdjustPos.Buildings=5,6\n\
         DrawInsignia.AdjustPos.BuildingsAnchor=leftbottom\n",
    ));
    assert!(!globals.enemy_insignia);
    assert!(globals.only_on_selected);
    assert!(globals.use_pixel_selection_bracket_delta);
    assert_eq!(globals.adjust_infantry, [1, 2]);
    assert_eq!(globals.adjust_units, [3, 4]);
    assert_eq!(globals.adjust_buildings, [5, 6]);
    assert_eq!(
        globals.buildings_anchor,
        Some(BuildingSelectBracketPosition::LeftBottom)
    );
}

#[test]
fn passenger_variants_clamp_at_the_insignia_limit() {
    let mut insignia = PhobosInsignia::default();
    apply(
        &mut insignia,
        &section("[TEST]\nPassengers=1000000\n"),
        None,
        0,
        false,
    );
    assert_eq!(insignia.passengers_capacity, 1_000_000);
    assert_eq!(
        insignia.passengers.len(),
        super::PASSENGER_INSIGNIA_LIMIT as usize + 1
    );
}
