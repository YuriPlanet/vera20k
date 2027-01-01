//! The history table: that it ends at the layout this build writes, that its
//! entries describe the layouts they name, and how it treats branches.

use super::*;

/// A layout as an entry writes it, `0xE752_322A`.
fn spelled(layout: u32) -> String {
    format!("0x{:04X}_{:04X}", layout >> 16, layout & 0xFFFF)
}

/// What `older` lacks and `newer` holds, as sorted `Owner.field` names.
fn added_between(older: u32, newer: u32) -> Vec<String> {
    let lacks = |layout| -> Vec<String> {
        lacking(layout).map_or_else(Vec::new, |lacking| {
            lacking
                .absent_fields
                .iter()
                .flat_map(|&(owner, fields)| {
                    fields.iter().map(move |field| format!("{owner}.{field}"))
                })
                .collect()
        })
    };
    let held = lacks(newer);
    let mut added: Vec<_> = lacks(older)
        .into_iter()
        .filter(|name| !held.contains(name))
        .collect();
    added.sort();
    added
}

/// Fails when the saved layout changes and the history does not. The message
/// is the entry to add. After a merge it follows every branch and adds nothing,
/// since the branches' own entries list what they added.
#[test]
fn the_history_ends_at_the_layout_this_build_writes() {
    let saved = snapshot_layout();
    let after: Vec<_> = ends().into_iter().map(spelled).collect();
    let (comment, adds) = if after.len() > 1 {
        ("What this merges.", "")
    } else {
        (
            "What the new state is, and what an older save reads in its place.",
            "Fields(\"Owner\", &[\"field\"])",
        )
    };
    assert!(
        saved == CURRENT,
        "the saved layout is now {saved:#010X}, and the history ends at {CURRENT:#010X}. \
         Add this entry at the end of HISTORY in src/sim/snapshot/migration/history.rs, \
         with every saved field and enum variant that no entry lists yet:\n\n    \
         // {comment}\n    \
         Writer {{\n        layout: {},\n        after: &[{}],\n        \
         adds: &[{adds}],\n    }},\n\n\
         Then write the layout's frozen save as tools/save_compatibility/fixtures/README.md \
         says.\n",
        spelled(saved),
        after.join(", "),
    );
    assert!(previous_layout(saved).is_none());
}

/// The last entry follows every other one, directly or through others. One that
/// names a single branch of a merge has its own saves read as lacking what the
/// other branch added, and that shows only once another entry follows it.
#[test]
fn the_last_entry_follows_every_branch() {
    let forgotten: Vec<_> = ends()
        .into_iter()
        .filter(|&layout| layout != CURRENT)
        .map(spelled)
        .collect();
    assert!(
        forgotten.is_empty(),
        "no later entry of HISTORY in src/sim/snapshot/migration/history.rs follows {}. The \
         last entry must, directly or through others: if it is a merge, name every branch \
         in its `after`. If the merge has no entry yet, \
         `the_history_ends_at_the_layout_this_build_writes` prints it. If a branch ended \
         unmerged, leave it out in `ends`, like the column writers' branch.",
        forgotten.join(" or "),
    );
}

/// The oldest layout whose id the history can be checked against. Its writer,
/// Phobos' custom radiation, stored the radiation sites in a wire form of their
/// own. No list of added fields says that, so today's types cannot show what an
/// older layout looked like.
const OLDEST_PROVEN: u32 = 0x914E_4CE9;

/// A layout's id is a digest of its description. Today's description without
/// what the history says a layout lacks must therefore have that layout's id:
/// an entry that names too little, too much or the wrong layout to follow
/// gives another.
#[test]
fn each_layout_is_this_one_without_what_later_writers_added() {
    let threads = std::thread::available_parallelism().map_or(1, |cores| cores.get().min(4));
    let (sent, checked) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        for thread in 0..threads {
            let sent = sent.clone();
            scope.spawn(move || {
                crate::test_fixture::on_game_stack(move || {
                    for layout in provable().skip(thread).step_by(threads) {
                        let lacking = lacking(layout).expect("a layout of the history");
                        let described =
                            save_codec::layout::describe_previous::<GameSnapshot>(&lacking)
                                .expect("the saved types without the absent fields");
                        let id = crate::sim::snapshot::layout_id(&described);
                        sent.send((layout, id)).unwrap();
                    }
                });
            });
        }
    });
    drop(sent);
    let checked: std::collections::BTreeMap<u32, u32> = checked.into_iter().collect();
    let wrong: Vec<String> = provable()
        .filter(|layout| checked[layout] != *layout)
        .map(|layout| {
            format!(
                "{} comes out as {}",
                spelled(layout),
                spelled(checked[&layout])
            )
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "the history does not describe these layouts: {}. Today's saved types without \
         what the entries after a layout add must be that layout, so an entry's `adds` \
         or `after` is wrong: most likely the last one's. If instead a saved type was \
         renamed or regrouped, older layouts cannot be checked this way: move \
         OLDEST_PROVEN to that writer's layout.",
        wrong.join(", ")
    );
    assert!(
        checked.len() >= 60,
        "only {} layouts were checked",
        checked.len()
    );
}

/// The layouts whose id the history must give. The column writers' branch kept
/// its entities in another shape, which `early_columns` reads.
fn provable() -> impl Iterator<Item = u32> {
    use crate::sim::snapshot::early_columns::LAYOUTS;

    layouts()
        .skip_while(|&layout| layout != OLDEST_PROVEN)
        .filter(|layout| *layout != CURRENT && !LAYOUTS.contains(layout))
}

/// A layout older than [`OLDEST_PROVEN`] cannot be checked against today's
/// types. What each of them lacks that the oldest proven one holds was compared
/// with the lists the history replaced, which were kept by hand, and for every
/// release among them, v0.3.8 to v0.4.7, with the types its source declares.
/// This is its digest. An entry added at the end of the history leaves it as it
/// is.
#[test]
fn what_the_layouts_before_the_proven_ones_lack_stays_as_audited() {
    const AUDITED: u64 = 0xDD79_9217_2640_253E;

    type Named = std::collections::BTreeSet<(&'static str, &'static str)>;
    let named = |previous: &save_codec::PreviousLayout| -> Named {
        previous
            .absent_fields
            .iter()
            .flat_map(|&(owner, fields)| fields.iter().map(move |&field| (owner, field)))
            .collect()
    };
    let proven = lacking(OLDEST_PROVEN).expect("an older layout");
    let proven_fields = named(&proven);
    let mut text = String::new();
    for layout in layouts().take_while(|&layout| layout != OLDEST_PROVEN) {
        let older = lacking(layout).expect("an older layout");
        let fields = named(&older);
        text += &format!("{layout:08X}\n");
        for &(owner, field) in fields.difference(&proven_fields) {
            let bytes: String = fill(&older, owner, field)
                .unwrap_or_default()
                .iter()
                .map(|byte| format!("{byte:02X}"))
                .collect();
            text += &format!("-{owner}.{field} {bytes}\n");
        }
        for (owner, field) in proven_fields.difference(&fields) {
            text += &format!("+{owner}.{field}\n");
        }
        for variant in older.absent_variants {
            if !proven.absent_variants.contains(variant) {
                text += &format!("-{}::{}\n", variant.0, variant.1);
            }
        }
        for variant in proven.absent_variants {
            if !older.absent_variants.contains(variant) {
                text += &format!("+{}::{}\n", variant.0, variant.1);
            }
        }
        if older.uses_legacy_entity_manager_caches() {
            text += "managers on each entity\n";
        }
    }
    let digest = crate::util::sha256::sha256_bytes(text.as_bytes());
    let digest = u64::from_le_bytes(std::array::from_fn(|at| digest[at]));
    assert!(
        digest == AUDITED,
        "what the layouts before {} lack has changed: the digest is now {digest:#018X}. \
         Today's saved types cannot check those entries of the history. If one of them \
         was corrected on purpose, put the new digest in AUDITED. An entry for a new \
         saved field goes at the end of the history and does not change the digest.",
        spelled(OLDEST_PROVEN),
    );
}

/// Two writers followed the mind-control one and a third merged them. Each
/// branch lacks what the other added, and the merge lacks neither.
#[test]
fn a_merge_holds_what_both_of_its_branches_added() {
    const MERGED: u32 = PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED;
    assert_eq!(
        added_between(PHOBOS_ANIM_WEAPON_ATTACH, MERGED),
        ["AnimTypeReferences.detached_report"]
    );
    assert_eq!(
        added_between(PHOBOS_ANIM_CRATER_DETACHED_REPORT, MERGED),
        [
            "AnimObject.phobos_attached_position",
            "AnimObject.phobos_firepower_mult"
        ]
    );
    assert_eq!(
        added_between(PHOBOS_MIND_CONTROL_THREAT_DELAY, MERGED),
        [
            "AnimObject.phobos_attached_position",
            "AnimObject.phobos_firepower_mult",
            "AnimTypeReferences.detached_report"
        ]
    );
    assert_eq!(
        added_between(PHOBOS_JUMPJET_OVERRIDES, PHOBOS_MIND_CONTROL_THREAT_DELAY),
        ["MindControlLink.controlled_threat_frame"]
    );
}

#[test]
fn bot_policy_and_coordinated_assault_saves_converge() {
    use crate::sim::snapshot::frozen_saves;

    const ASSAULTS: u32 = 0x8BDD_67F2;
    const BOT_POLICY: u32 = 0xA26B_8549;
    const BOTH: u32 = 0xC2A9_75C3;
    const TRAVEL: u32 = 0xAD06_FA87;
    const TRAVEL_WITH_BOTS: u32 = 0xDE37_F0BB;
    const FLANKS: u32 = 0x8C18_31BE;
    const MERGED: u32 = 0xB57C_11A3;
    assert_eq!(added_between(ASSAULTS, BOTH), ["HouseClaim.bot_policy"]);
    assert_eq!(
        added_between(BOT_POLICY, BOTH),
        ["ArmyState.front_retry", "ArmyState.fronts"]
    );
    assert_eq!(
        added_between(TRAVEL, TRAVEL_WITH_BOTS),
        ["HouseClaim.bot_policy"]
    );
    assert_eq!(
        added_between(BOTH, TRAVEL_WITH_BOTS),
        ["TeamReport.approach_time"]
    );
    assert_eq!(added_between(FLANKS, MERGED), ["HouseClaim.bot_policy"]);
    assert_eq!(
        added_between(TRAVEL_WITH_BOTS, MERGED),
        ["ArmyState.far_flank"]
    );

    // These writers froze the same authored world. Convert each through
    // the player-save migrator and compare every byte with the merged save.
    crate::test_fixture::on_game_stack(|| {
        let name = format!("{MERGED:08X}");
        let convert = |layout: u32| {
            let bytes = frozen_saves::decoded(&format!("{layout:08X}"));
            if layout == CURRENT {
                bytes
            } else {
                migrate_named(bytes, &name).expect("convert the frozen player save")
            }
        };
        let merged = convert(MERGED);
        for parent in [ASSAULTS, BOT_POLICY, BOTH, TRAVEL, TRAVEL_WITH_BOTS, FLANKS] {
            assert!(convert(parent) == merged, "conversion from {parent:08X}");
        }
    });
}

#[test]
fn phobos_team_wait_and_anim_death_fields_belong_to_their_writers() {
    assert_eq!(
        added_between(0x84A0_D500, PHOBOS_TEAM_WAIT_AND_FORCE),
        [
            "HouseState.force_only_target_house_enemy",
            "HouseState.force_only_target_house_enemy_mode",
            "TeamScriptState.phobos_attack_item",
            "TeamScriptState.phobos_last_kill_was_team_target",
            "TeamScriptState.phobos_move_close_enough",
            "TeamScriptState.phobos_move_mission_end_mode",
            "TeamScriptState.phobos_wait_no_target_attempts",
            "TeamScriptState.phobos_wait_no_target_counter",
            "TeamScriptState.phobos_wait_no_target_timer",
        ]
    );
    assert_eq!(
        added_between(
            PHOBOS_PRONE_SPEED_AND_LAND_ONLY,
            PHOBOS_DESTROY_ANIM_AND_DEATH_FACTS
        ),
        [
            "AnimObject.death_unit_facing",
            "AnimObject.death_unit_has_turret",
            "AnimObject.death_unit_turret_facing",
            "AnimObject.from_death_unit",
            "TechnoTypeReferences.destroy_anim_random",
        ]
    );
}

/// The column writers' branch left four fields out that the main line of the
/// same time stored, and each of its layouts merged the main line's orders.
#[test]
fn the_column_writers_lack_what_their_branch_left_out() {
    use crate::sim::snapshot::early_columns::LAYOUTS;

    const LEFT_OUT: [(&str, &str); 4] = [
        ("HouseState", "command_driven"),
        ("HouseState", "driver_policy"),
        ("ChronoWarp", "warped_out"),
        ("Seldom", "rearm_timer"),
    ];
    let [initial, before_pacing, before_adaptive] = LAYOUTS.map(|layout| {
        assert!(
            previous_layout(layout).is_none(),
            "a conversion does not read the column writers' saves"
        );
        lacking(layout).expect("the history knows the column writers")
    });
    let main_line = previous_layout(MOVE_TOGETHER).expect("the main line's writer");
    for (owner, field) in LEFT_OUT {
        for columns in [&initial, &before_pacing, &before_adaptive] {
            assert!(lacks(columns, owner, field), "{owner}.{field}");
        }
        assert!(!lacks(&main_line, owner, field), "{owner}.{field}");
    }
    assert!(lacks(&initial, "PathBatch", "arrivals"));
    assert!(!lacks(&before_pacing, "PathBatch", "arrivals"));
    assert!(lacks(&before_pacing, "PathBatch", "paced"));
    assert!(!lacks(&before_adaptive, "PathBatch", "paced"));
    assert!(lacks(&before_adaptive, "ArmyState", "strategy"));
    for columns in [initial, before_pacing, before_adaptive] {
        assert!(!columns.uses_legacy_entity_manager_caches());
    }
}

/// The managers moved to the envelope on one of three branches. The other two
/// still kept them on each entity, and every writer since the merge has not.
#[test]
fn only_writers_before_the_manager_stores_kept_them_on_each_entity() {
    let on_each_entity = |layout| {
        previous_layout(layout)
            .expect("an older layout")
            .uses_legacy_entity_manager_caches()
    };
    for layout in [
        V0_3_8_AND_0_3_9,
        COMMANDER_ORDERS_AND_NPATCH_SIDES,
        RA2_BASE_DEFENSE,
        DERELICT_POWER_LATCH,
    ] {
        assert!(on_each_entity(layout), "{layout:#010X}");
    }
    for layout in [
        NPATCH_MANAGER_STORES,
        DERELICT_MANAGER_STORES,
        RA2_BASE_DEFENSE_AND_MANAGER_STORES,
        PHOBOS_TIMER_BLINK_COLOR,
        PHOBOS_SHIELD_TRANSFER_STATE,
    ] {
        assert!(!on_each_entity(layout), "{layout:#010X}");
    }
}

/// A save can hold a commander's factory order or a derelict building only
/// when its writer, or one it followed, introduced that value.
#[test]
fn a_new_value_is_held_from_the_writer_that_introduced_it() {
    use NewValue::{CommanderFactoryOrder, DerelictPower};

    for layout in [V0_3_8_AND_0_3_9, PHOBOS_INPUTS, NPATCH_SIDE_FEATURES] {
        assert!(!can_hold(layout, CommanderFactoryOrder), "{layout:#010X}");
        assert!(!can_hold(layout, DerelictPower), "{layout:#010X}");
    }
    for layout in [
        COMMANDER_FACTORY_ORDERS,
        COMMANDER_ORDERS_AND_NPATCH_SIDES,
        RA2_BASE_DEFENSE,
        NPATCH_MANAGER_STORES,
    ] {
        assert!(can_hold(layout, CommanderFactoryOrder), "{layout:#010X}");
        assert!(!can_hold(layout, DerelictPower), "{layout:#010X}");
    }
    for layout in [
        DERELICT_POWER_LATCH,
        DERELICT_MANAGER_STORES,
        RA2_BASE_DEFENSE_AND_MANAGER_STORES,
        PHOBOS_TIMER_BLINK_COLOR,
    ] {
        assert!(can_hold(layout, CommanderFactoryOrder), "{layout:#010X}");
        assert!(can_hold(layout, DerelictPower), "{layout:#010X}");
    }
}

/// An absent field reads the bytes its entry names where zero would mean
/// something else, and zero bytes everywhere else.
#[test]
fn older_saves_read_named_bytes_only_where_zero_would_mislead() {
    let combined = previous_layout(PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED)
        .expect("the combined anim writer");
    assert_eq!(fill(&combined, "ShieldState", "attached"), Some(&[1][..]));
    let mind_control = previous_layout(PHOBOS_MIND_CONTROL_THREAT_DELAY)
        .expect("the mind-control threat-delay writer");
    assert_eq!(
        fill(&mind_control, "AnimObject", "phobos_firepower_mult"),
        Some(&1.0_f64.to_le_bytes()[..])
    );
    let parasite = previous_layout(PHOBOS_PARASITE).expect("the parasite writer");
    for (previous, owner, field) in [
        (&combined, "Seldom", "saved_shield"),
        (&mind_control, "AnimObject", "phobos_attached_position"),
        (&mind_control, "AnimTypeReferences", "detached_report"),
        (&parasite, "ProcessedType", "warhead_jumpjet"),
    ] {
        assert!(lacks(previous, owner, field), "{owner}.{field}");
        assert_eq!(fill(previous, owner, field), None, "{owner}.{field}");
    }
}

#[test]
fn the_classified_cameos_writer_converts_to_the_current_layout() {
    crate::test_fixture::on_game_stack(|| {
        let source =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/classified-cameos.sav")
                .to_vec();
        let converted = migrate_named(source, "converted").unwrap();
        assert_eq!(
            GameSnapshot::read_header(&converted).unwrap().layout,
            CURRENT
        );
    });
}

#[test]
fn the_considered_as_writer_converts_the_previous_layout() {
    crate::test_fixture::on_game_stack(|| {
        let mut current = crate::sim::snapshot::storage::decode(crate::test_fixture::bytes(
            "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
        ))
        .unwrap();
        migrate(&mut current).unwrap();
        assert_eq!(
            GameSnapshot::read_preamble(&current).unwrap().layout,
            CURRENT
        );
        let _: GameSnapshot = save_codec::deserialize(&current).unwrap();
        GameSnapshot::load_with_resources(&current).unwrap();
    });
}

#[test]
fn the_previous_sidebar_writer_lacks_the_collapse_flag_and_converts_expanded() {
    let previous = previous_layout(PHOBOS_ATTACH_EFFECT_AND_EXTRA_CRATES).unwrap();
    assert_eq!(
        fill(&previous, "SavedSidebarOrder", "sw_sidebar_expanded"),
        Some(&[1][..])
    );

    let order = crate::sim::snapshot::SavedSidebarOrder::new(
        crate::sim::intern::InternedId::from_index(1),
        std::array::from_fn(|_| Vec::new()),
    )
    .with_sw_sidebar_expanded(false);
    let old = save_codec::serialize_previous(&order, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (crate::sim::snapshot::SavedSidebarOrder, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert!(decoded.sw_sidebar_expanded());
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].1, &[1]);
}

/// The shields writer lacks both terrain extensions and the four later
/// terrain keys. Only the ore spawner converts with bytes of its own: the
/// codec's encoding of the Phobos constructor's values.
#[test]
fn the_shields_writer_lacks_the_later_extensions() {
    use crate::rules::terrain_object_type::{PhobosSpawnsTiberium, TerrainTypeReadState};

    let previous = previous_layout(PHOBOS_SHIELDS).unwrap();
    let constructed = save_codec::serialize(&PhobosSpawnsTiberium::ctor()).unwrap();
    assert_eq!(
        fill(&previous, "TerrainTypeReadState", "spawns_tiberium_ext"),
        Some(&constructed[..])
    );

    let state = TerrainTypeReadState::new();
    let old = save_codec::serialize_previous(&state, &previous).unwrap();
    let mut missing = Vec::new();
    let (_decoded, rest): (TerrainTypeReadState, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(
        missing.len(),
        6,
        "the two earlier extensions and the four terrain keys are absent"
    );
    assert_eq!(missing[0].1, constructed);
    assert!(
        missing[1..]
            .iter()
            .all(|(_, fill)| fill.iter().all(|&byte| byte == 0))
    );
}

#[test]
fn the_ore_spawner_writer_reads_empty_weed_storage() {
    let previous = previous_layout(PHOBOS_ORE_SPAWNERS).unwrap();

    let state = crate::sim::economy::Economy::default();
    let old = save_codec::serialize_previous(&state, &previous).unwrap();
    let mut missing = Vec::new();
    let (decoded, rest): (crate::sim::economy::Economy, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].1, EMPTY_WEED_STORAGE);
    assert_eq!(decoded.weed_storage_total(), 0);
}

/// The jumpjet-climb writer lacks only the per-factory waiting orders,
/// and a production state it wrote reads back with none.
#[test]
fn the_jumpjet_climb_writer_lacks_only_the_per_factory_waiting_orders() {
    let previous = previous_layout(PHOBOS_JUMPJET_CLIMB).unwrap();

    let state = crate::sim::production::ProductionState::default();
    let old = save_codec::serialize_previous(&state, &previous).unwrap();
    assert!(old.len() < save_codec::serialize(&state).unwrap().len());
    let mut missing = Vec::new();
    let (decoded, rest): (crate::sim::production::ProductionState, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(missing.len(), 1, "only the waiting orders are absent");
    assert!(decoded.demands().is_empty());
}

/// The falling-damage writer lacks the harvester gathering lists, and the
/// zero bytes an absent field reads are the lists' empty default.
#[test]
fn the_falling_damage_writer_reads_empty_ore_gathering_lists() {
    let previous = previous_layout(PHOBOS_FALLING_DAMAGE).unwrap();
    assert!(lacks(&previous, "ProcessedType", "ore_gathering"));
    assert_eq!(fill(&previous, "ProcessedType", "ore_gathering"), None);

    let empty = crate::rules::object_type::PhobosOreGathering::default();
    let encoded = save_codec::serialize(&empty).unwrap();
    assert!(encoded.iter().all(|&byte| byte == 0));
    let decoded: crate::rules::object_type::PhobosOreGathering =
        save_codec::deserialize(&encoded).unwrap();
    assert_eq!(decoded, empty);
}

#[test]
fn bunker_air_targets_load_from_the_writer_that_introduced_them() {
    use crate::sim::combat::combat_weapon::WeaponSlot;
    let bytes = save_codec::serialize(&WeaponSlot::BunkerAir).unwrap();
    let decode = |layout| {
        save_codec::deserialize_previous::<WeaponSlot>(
            &bytes,
            previous_layout(layout).unwrap(),
            &mut Vec::new(),
        )
    };
    assert!(decode(VERA_AI_PROFILE).is_err());
    assert_eq!(
        decode(BUNKER_AIR).unwrap(),
        (WeaponSlot::BunkerAir, &[][..])
    );
    assert_eq!(
        decode(PHOBOS_TIMER_BLINK_COLOR).unwrap(),
        (WeaponSlot::BunkerAir, &[][..])
    );
}

#[test]
fn mech_tag_is_valid_only_from_v0_4_0() {
    use crate::rules::locomotor_type::LocomotorKind;
    let bytes = save_codec::serialize(&LocomotorKind::Mech).unwrap();
    let decode = |layout| {
        save_codec::deserialize_previous::<LocomotorKind>(
            &bytes,
            previous_layout(layout).unwrap(),
            &mut Vec::new(),
        )
    };
    assert!(decode(V0_3_8_AND_0_3_9).is_err());
    assert_eq!(decode(V0_4_0).unwrap(), (LocomotorKind::Mech, &[][..]));
}

#[test]
fn current_snapshot_layout_is_never_marked_migratable() {
    assert!(
        previous_layout(snapshot_layout()).is_none(),
        "current snapshot_layout() must never appear in previous_layout()"
    );
    let current = GameSnapshot::save_validated(&Simulation::new(), 0, 0, "current", 0);
    let header = GameSnapshot::read_metadata(&current).expect("read current save header");
    assert_eq!(header.layout, snapshot_layout());
    assert!(
        !supports(&header),
        "migration::supports must return false for a current-layout save"
    );
}
