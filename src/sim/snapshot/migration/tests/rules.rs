//! Saved processed rules and crate rules from older writers.

use super::*;

#[test]
fn overlay_walls_byte_lists_convert_before_the_writer_that_widened_them() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;
    use crate::util::npatch_launch::NpatchSetting;

    let processed = RulesLayerStack::new(IniFile::from_str(
        "[General]\nNPatch=yes\nOverlayWalls=2,26,243,250,6\n",
    ))
    .with_npatch_setting(NpatchSetting::On)
    .process()
    .unwrap();
    let walls = |processed: &ProcessedRulesLayers| {
        RuleSet::from_processed_rules(processed)
            .unwrap()
            .general
            .building_types
            .overlay_walls
    };
    let expected = vec![2, 26, 243, 250, 6];
    assert_eq!(walls(&processed), expected);
    let current = save_codec::serialize(&processed).unwrap();
    let wide = [
        5u64.to_le_bytes().as_slice(),
        &[2, 0, 26, 0, 243, 0, 250, 0, 6, 0],
    ]
    .concat();
    assert!(current.windows(wide.len()).any(|window| window == wide));
    let narrow = [5u64.to_le_bytes().as_slice(), &[2, 26, 243, 250, 6]].concat();

    for layout in [PHOBOS_ORE_SPAWNERS, V0_5_0, PHOBOS_FACTORY_RESTRICTIONS] {
        let previous = previous_layout(layout).unwrap();
        let old = save_codec::serialize_previous(&processed, &previous).unwrap();
        assert!(
            old.windows(narrow.len()).any(|window| window == narrow),
            "{layout:#010X} writes byte elements"
        );
        let (restored, rest): (ProcessedRulesLayers, _) =
            save_codec::deserialize_previous(&old, previous, &mut Vec::new()).unwrap();
        assert!(rest.is_empty());
        assert_eq!(walls(&restored), expected, "{layout:#010X}");
    }

    let previous = previous_layout(OVERLAY_IDS_ABOVE_A_BYTE).unwrap();
    assert!(previous.widened_fields.is_empty());
    let old = save_codec::serialize_previous(&processed, &previous).unwrap();
    assert!(old.windows(wide.len()).any(|window| window == wide));
    let (restored, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_previous(&old, previous, &mut Vec::new()).unwrap();
    assert!(rest.is_empty());
    assert_eq!(walls(&restored), expected);
}

#[test]
fn saved_selection_priority_round_trips_and_older_games_keep_their_order() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=First\n1=Last\n[First]\nPrimary=Gun\n[Last]\nPrimary=Cannon\n\
         [Gun]\nDamage=10\n[Cannon]\nDamage=12\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[First]\nStrength=100\n[Gun]\nDamage=0\n"),
    );
    let processed = layers.process().unwrap();
    let priorities = |processed: &ProcessedRulesLayers| {
        let rules = RuleSet::from_processed_rules(processed).unwrap();
        ["First", "Last"].map(|name| rules.object(name).unwrap().select_at_front)
    };
    let bytes = save_codec::serialize(&processed).unwrap();
    assert_eq!(
        priorities(&save_codec::deserialize(&bytes).unwrap()),
        [true, false]
    );

    // The old writer stored the weapons alone and always used final damage.
    let previous = previous_layout(0xE752_322A).unwrap();
    let old = save_codec::serialize_previous(&processed, &previous).unwrap();
    let (restored, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_previous(&old, previous, &mut Vec::new()).unwrap();
    assert!(rest.is_empty());
    assert_eq!(priorities(&restored), [false, true]);
    let resaved = save_codec::serialize(&restored).unwrap();
    assert_eq!(
        priorities(&save_codec::deserialize(&resaved).unwrap()),
        [false, true]
    );
}

#[test]
fn anim_crater_detached_report_converts_zero_for_older_writers() {
    use crate::rules::native_processing::processed_type::AnimTypeReferences;

    let previous =
        previous_layout(PHOBOS_MIND_CONTROL_THREAT_DELAY).expect("the threat-delay writer");
    let references = AnimTypeReferences::default();
    let old = save_codec::serialize_previous(&references, &previous).unwrap();
    let current = save_codec::serialize(&references).unwrap();
    assert_eq!(current.len(), old.len() + 1);
    let mut missing = Vec::new();
    let (restored, rest): (AnimTypeReferences, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].1, &[0]);
    assert_eq!(restored, AnimTypeReferences::default());

    crate::test_fixture::on_game_stack(|| {
        let mut bytes = crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/phobos-mind-control-threat-delay.sav",
        )
        .to_vec();
        migrate(&mut bytes).unwrap();
        assert_eq!(GameSnapshot::read_header(&bytes).unwrap().layout, CURRENT);
        GameSnapshot::load_with_resources(&bytes).unwrap();
    });
}

#[test]
fn kratos_writer_converts_with_default_parasite_state_and_current_round_trip_keeps_it() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
    use crate::rules::phobos_crit::AffectedTarget;
    use crate::rules::ruleset::RuleSet;

    let previous = previous_layout(KRATOS_ANIM_DAMAGE).expect("the kratos writer");
    assert_eq!(
        fill(&previous, "ProcessedType", "warhead_parasite"),
        Some(PARASITE_DEFAULT_READ)
    );
    let processed = RulesLayerStack::new(IniFile::from_str("[Warheads]\n0=WH\n[WH]\n"))
        .process_with_fixed_art(&IniFile::from_str(""))
        .unwrap();
    let old = save_codec::serialize_previous(&processed, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert!(
        missing
            .iter()
            .any(|&(_, bytes)| bytes == PARASITE_DEFAULT_READ),
        "the absent parasite read state inserts its constructor fill"
    );
    let rules = RuleSet::from_processed_rules(&decoded).unwrap();
    assert!(!rules.combat_damage.parasite_disable_particle_system);
    assert_eq!(rules.general.parasite_grapple_anim, None);
    let warhead = rules.warhead("WH").unwrap();
    assert_eq!(warhead.parasite_culling_target(), AffectedTarget::INFANTRY);
    assert_eq!(
        rules.parasite_culling_target_for(warhead),
        AffectedTarget::INFANTRY
    );

    let configured = RulesLayerStack::new(IniFile::from_str(
        "[Warheads]\n0=WH\n[WH]\nParasite.CullingTarget=units\n",
    ))
    .process_with_fixed_art(&IniFile::from_str(""))
    .unwrap();
    let current = save_codec::serialize(&configured).unwrap();
    let (restored, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_with_remainder(&current).unwrap();
    assert!(rest.is_empty());
    let restored = RuleSet::from_processed_rules(&restored).unwrap();
    assert_eq!(
        restored.warhead("WH").unwrap().parasite_culling_target(),
        AffectedTarget::UNIT,
        "the current writer round-trips the retained parasite state"
    );
}

#[test]
fn jumpjet_overrides_round_trip_through_current_processed_rules() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let configured = RulesLayerStack::new(IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [Warheads]\n0=WH\n[WH]\nIsLocomotor=yes\nLocomotor=Jumpjet\n\
         JumpjetTurnRate=9\nJumpjetSpeed=33\nJumpjetClimb=7.5\n\
         JumpjetCrash=11\nJumpjetHeight=900\nJumpjetAccel=3.5\n\
         JumpjetWobbles=.5\nJumpjetNoWobbles=yes\nJumpjetDeviation=77\n",
    ))
    .process_with_fixed_art(&IniFile::from_str(""))
    .unwrap();
    let current = save_codec::serialize(&configured).unwrap();
    let (restored, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_with_remainder(&current).unwrap();
    assert!(rest.is_empty());
    let rules = RuleSet::from_processed_rules(&restored).unwrap();
    let override_ = rules.warhead("WH").unwrap().jumpjet_override;
    let values = (
        override_.turn_rate,
        override_.speed,
        override_.climb,
        override_.crash,
        override_.height,
        override_.accel,
        override_.wobbles,
        override_.no_wobbles,
        override_.deviation,
    );
    assert_eq!(
        values,
        (
            Some(9),
            Some(33),
            Some(7.5),
            Some(11.0),
            Some(900),
            Some(3.5),
            Some(0.5),
            Some(true),
            Some(77),
        ),
        "the current writer round-trips all nine retained Jumpjet override fields"
    );
}

#[test]
fn the_considered_as_writer_converts_the_timer_scheme_to_five() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};

    let previous = previous_layout(PHOBOS_TEAM_CONSIDERED_AS).expect("the considered-as writer");
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[AudioVisual]\nTimerBlinkColorScheme=7\n\
         [VehicleTypes]\n0=T\n[T]\nImage=A\n",
    ))
    .process_with_fixed_art(&IniFile::from_str("[A]\n"))
    .unwrap();
    let old = save_codec::serialize_previous(&processed, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert!(
        missing
            .iter()
            .any(|&(_, bytes)| bytes == TIMER_BLINK_COLOR_FIVE),
        "the timer field is absent"
    );
    assert_eq!(decoded.timer_blink_color_scheme(), 5);
}

/// An old world leaves the optional answer unset, so the General answer
/// keeps deciding.
#[test]
fn the_prone_speed_writer_converts_destroy_anim_random_to_none() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let previous =
        previous_layout(PHOBOS_PRONE_SPEED_AND_LAND_ONLY).expect("the prone-speed writer");
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[General]\nDestroyAnim.Random=no\n\
         [VehicleTypes]\n0=T\n[T]\nImage=A\n",
    ))
    .process_with_fixed_art(&IniFile::from_str("[A]\n"))
    .unwrap();
    let old = save_codec::serialize_previous(&processed, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    let rules = RuleSet::from_processed_rules(&decoded).unwrap();
    assert_eq!(
        rules.object("T").unwrap().phobos_destroy_anim_random,
        None,
        "an absent per-type answer follows [General]"
    );
    assert!(
        !rules.phobos_globals.destroy_anim_random,
        "the saved General answer still decides"
    );
}

/// The timer-blink writer lacks the ART image answer for the land-only
/// secondary sequences and the keep-target latch. Its infantry convert
/// with none, so the `[General]` answer those matches played keeps deciding,
/// while the saved rules text keeps the prone multiplier; its units
/// convert with the latch clear.
#[test]
fn the_timer_writer_lacks_the_land_only_image_answer() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let previous = previous_layout(PHOBOS_TIMER_BLINK_COLOR).expect("the timer writer");
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[General]\nProneSpeed.Crawls=0.5\n\
         [InfantryTypes]\n0=E1\n[E1]\nImage=A\nProneSpeed=0.75\n",
    ))
    .process_with_fixed_art(&IniFile::from_str(
        "[A]\nCrawls=no\nSecondaryFireSequenceLandOnly=no\n",
    ))
    .unwrap();
    let before = RuleSet::from_processed_rules(&processed).unwrap();
    let ty = before.object("E1").unwrap();
    assert_eq!(before.prone_speed_for(ty), Some(f64::from(0.75_f32)));
    assert!(!before.secondary_fire_sequence_land_only_for(ty));
    let old = save_codec::serialize_previous(&processed, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert!(
        !missing.is_empty(),
        "each infantry image gains the answer absent"
    );
    let weapon_selection_default =
        save_codec::serialize(&crate::rules::object_type::PhobosWeaponSelection::default())
            .unwrap();
    assert!(
        missing.iter().all(|&(_, bytes)| {
            bytes == NONE_OPTION
                || bytes == EMPTY_MAP
                || bytes == [1]
                || bytes == [0; 12]
                || bytes == PARASITE_DEFAULT_READ
                || bytes == JUMPJET_DEFAULT_READ
                || bytes == weapon_selection_default.as_slice()
                || bytes == PHOBOS_INITIAL_STRENGTH_DEFAULT_READ
                || bytes == KRATOS_AE_CATALOG_DEFAULT
                || bytes == PHOBOS_SUPER_WEAPON_METADATA_DEFAULT
        }),
        "the image answer and the keep-target latch convert as all-zero bytes; \
         the deployment list converts empty, the two deployment answers that \
         default to yes convert as one, the absent DropPod overrides convert \
         as twelve unset Option tags, the parasite state converts with \
         its infantry culling default, the jumpjet override state converts \
         with all nine overrides unset, the Phobos InitialStrength pass state \
         converts unreached, the Kratos AE catalog converts \
         with its empty constructor value, ForceWeapon selection \
         converts with its default values, and the Phobos superweapon \
         metadata converts with its constructor defaults"
    );
    let rules = RuleSet::from_processed_rules(&decoded).unwrap();
    let ty = rules.object("E1").unwrap();
    assert_eq!(ty.secondary_fire_sequence_land_only(), None);
    assert_eq!(
        rules.prone_speed_for(ty),
        Some(f64::from(0.75_f32)),
        "the saved rules text keeps the prone multiplier"
    );
    assert!(
        rules.secondary_fire_sequence_land_only_for(ty),
        "the converted image defers to the General answer, which defaults true"
    );
}

/// The merged crate/heal writer has no `MissingCameo` field. A save it
/// wrote converts to the stock `XXICON.SHP` through the migration fill,
/// because a zero-length string would otherwise clear the name.
#[test]
fn the_merged_writer_converts_missing_cameo_to_the_stock_name() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
    use crate::rules::ruleset::{DEFAULT_MISSING_CAMEO, RuleSet};

    let previous = previous_layout(PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE).unwrap();
    assert_eq!(
        save_codec::serialize(&DEFAULT_MISSING_CAMEO.to_owned()).unwrap(),
        MISSING_CAMEO_DEFAULT
    );

    let processed = RulesLayerStack::new(IniFile::from_str(
        "[AudioVisual]\nMissingCameo=OLD.SHP\n\
         [VehicleTypes]\n0=T\n[T]\nImage=A\n",
    ))
    .process_with_fixed_art(&IniFile::from_str("[A]\n"))
    .unwrap();
    assert_eq!(
        RuleSet::from_processed_rules(&processed)
            .unwrap()
            .missing_cameo(),
        "OLD.SHP"
    );
    let old = save_codec::serialize_previous(&processed, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert!(!missing.is_empty(), "the field is absent from this writer");
    assert_eq!(
        RuleSet::from_processed_rules(&decoded)
            .unwrap()
            .missing_cameo(),
        DEFAULT_MISSING_CAMEO
    );
}

/// The harvester-gathering writer lacks Phobos' alternate FLH list.
/// Its processed rules decode without it, and a Phobos game answers as
/// that writer did: the stock five, then `AlternateFLH5`, then nothing.
/// With Phobos off the sixth port is the stock zero one.
#[test]
fn the_ore_gathering_writer_lacks_phobos_alternate_flhs() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let previous = previous_layout(PHOBOS_ORE_GATHERING).unwrap();

    let processed = RulesLayerStack::new(IniFile::from_str("[VehicleTypes]\n0=T\n[T]\nImage=A\n"))
        .process_with_fixed_art(&IniFile::from_str(
            "[A]\nAlternateFLH0=10,0,0\nAlternateFLH5=60,0,0\nAlternateFLH6=70,0,0\n",
        ))
        .unwrap();
    let old = save_codec::serialize_previous(&processed, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert!(!missing.is_empty(), "every type's Phobos list is absent");

    let port = |layers: &ProcessedRulesLayers, port: usize, phobos: bool| {
        let flh = RuleSet::from_processed_rules(layers)
            .unwrap()
            .object("T")
            .unwrap()
            .alternate_fire_flh(port, phobos);
        [flh.forward, flh.lateral, flh.height]
    };
    assert_eq!(port(&processed, 6, true), [70, 0, 0]);
    assert_eq!(port(&decoded, 0, true), [10, 0, 0]);
    assert_eq!(port(&decoded, 5, true), [60, 0, 0]);
    assert_eq!(
        port(&decoded, 6, true),
        [0; 3],
        "the converted world has no seventh port"
    );
    assert_eq!(port(&decoded, 0, false), [10, 0, 0]);
    assert_eq!(port(&decoded, 5, false), [0; 3]);
}

/// The ore-gathering writer also lacks the five Phobos crate-rule values,
/// and converts them with the constructor defaults: absent, off, 50,
/// absent and 1500.
#[test]
fn the_ore_gathering_writer_lacks_the_crate_rules_improvements() {
    let previous = previous_layout(PHOBOS_ORE_GATHERING).unwrap();

    // The fills are the codec's encoding of the values, not hand bytes.
    assert_eq!(save_codec::serialize(&50i32).unwrap(), VEHICLE_CAP_FIFTY);
    assert_eq!(
        save_codec::serialize(&1500i32).unwrap(),
        CREDITS_THRESHOLD_1500
    );
    assert_eq!(
        save_codec::serialize(&Option::<bool>::None).unwrap(),
        HEAL_BASE_NO_SCATTER_ABSENT
    );

    let mut current = crate::rules::crate_rules::CrateRules::default();
    current.free_mcv_present = true;
    current.crate_only_on_land = true;
    current.unit_crate_vehicle_cap = 7;
    current.heal_base_no_scatter = Some(true);
    current.free_mcv_credits_threshold = 9;
    let older = save_codec::serialize_previous(&current, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (crate::rules::crate_rules::CrateRules, _) =
        save_codec::deserialize_previous(&older, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(
        missing.len(),
        5,
        "only the five crate-rule values are absent"
    );
    assert!(!decoded.free_mcv_present);
    assert!(!decoded.crate_only_on_land);
    assert_eq!(decoded.unit_crate_vehicle_cap, 50);
    assert_eq!(decoded.heal_base_no_scatter, None);
    assert_eq!(decoded.free_mcv_credits_threshold, 1500);
}

/// The alternate-FLH writer predates the crate values: its world gains
/// all five with the Phobos constructor defaults.
#[test]
fn the_alternate_flh_writer_lacks_only_the_crate_rules() {
    let previous = previous_layout(PHOBOS_ALTERNATE_FLH_PORTS).unwrap();

    let mut current = crate::rules::crate_rules::CrateRules::default();
    current.free_mcv_present = true;
    current.crate_only_on_land = true;
    current.unit_crate_vehicle_cap = 7;
    current.heal_base_no_scatter = Some(true);
    current.free_mcv_credits_threshold = 9;
    let old = save_codec::serialize_previous(&current, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (crate::rules::crate_rules::CrateRules, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(missing.len(), 5);
    assert!(!decoded.free_mcv_present);
    assert!(!decoded.crate_only_on_land);
    assert_eq!(decoded.unit_crate_vehicle_cap, 50);
    assert_eq!(decoded.heal_base_no_scatter, None);
    assert_eq!(decoded.free_mcv_credits_threshold, 1500);
}

/// The crate writer predates Phobos' `AlternateFLHs`: its world gains an
/// empty list and answers its ports as it played.
#[test]
fn the_heal_base_writer_lacks_only_phobos_alternate_flhs() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let previous = previous_layout(PHOBOS_HEAL_BASE_NO_SCATTER).unwrap();

    let processed = RulesLayerStack::new(IniFile::from_str("[VehicleTypes]\n0=T\n[T]\nImage=A\n"))
        .process_with_fixed_art(&IniFile::from_str(
            "[A]\nAlternateFLH0=10,0,0\nAlternateFLH5=60,0,0\nAlternateFLH6=70,0,0\n",
        ))
        .unwrap();
    let old = save_codec::serialize_previous(&processed, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert!(!missing.is_empty());
    let object = RuleSet::from_processed_rules(&decoded).unwrap();
    let object = object.object("T").unwrap();
    let sixth = object.alternate_fire_flh(6, true);
    assert_eq!([sixth.forward, sixth.lateral, sixth.height], [0; 3]);
    let fifth = object.alternate_fire_flh(5, true);
    assert_eq!([fifth.forward, fifth.lateral, fifth.height], [60, 0, 0]);
}

#[test]
fn inline_building_facts_saves_read_the_nested_facts_from_the_same_bytes() {
    use crate::map::entities::EntityCategory;
    use crate::sim::world::TypeFacts;

    let previous = previous_layout(NO_HARVESTER_AUTO_ATTACK).expect("the last inline-facts writer");
    // A Building stamps all six facts; nesting them one struct deeper
    // writes the same positional bytes.
    let facts = TypeFacts::new(EntityCategory::Structure);
    let current = save_codec::serialize(&facts).unwrap();
    assert_eq!(
        save_codec::serialize_previous(&facts, &previous).unwrap(),
        current
    );
    let mut missing = Vec::new();
    let (restored, rest) =
        save_codec::deserialize_previous::<TypeFacts>(&current, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert!(missing.is_empty());
    assert_eq!(save_codec::serialize(&restored).unwrap(), current);
}
