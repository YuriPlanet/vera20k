//! Phobos `AnimCraterDestroyTiberium` / `Crater.DestroyTiberium` and
//! `AnimTypeExt::DetachedReport` rules and runtime behavior.
use super::*;
use crate::map::resolved_terrain::{test_grid, test_tiberium_cell};
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::ai::{anim_start, switch_anim_type};
use crate::sim::anim_class::lifecycle::anim_absolute_coord;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::world::SimSoundEvent;

fn rules_with_general(
    general_extra: &str,
    art_text: &str,
    frame_counts: &[(&str, i32)],
    sounds: &[&str],
) -> RuleSet {
    let art_ini = IniFile::from_str(art_text);
    let animations: String = art_ini
        .section_names()
        .iter()
        .enumerate()
        .map(|(index, name)| format!("{index}={name}\n"))
        .collect();
    let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(&format!(
            "[General]\nDamageFireTypes=\n{general_extra}\n\
             [AudioVisual]\nConditionYellow=50%\nConditionRed=25%\n\
             [Animations]\n{animations}"
        )),
        &art_ini,
        sounds,
    )
    .unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    for &(name, frames) in frame_counts {
        art.bind_anim_frame_count_for_test(name, frames);
    }
    rules.install_art_fixture(art);
    rules
}

fn crater_rules(general_extra: &str, anim_extra: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [General]\n{general_extra}\n\
         [OverlayTypes]\n0=ORE\n[SmudgeTypes]\n0=CR1\n[Tiberiums]\n0=Riparius\n\
         [ORE]\nTiberium=yes\nChainReaction=yes\n\
         [Riparius]\nImage=1\nValue=25\n\
         [CR1]\nCrater=yes\nWidth=1\nHeight=1\n\
         [Animations]\n0=CRATERANIM\n"
    ));
    let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
    let mut rules = RuleSet::from_ini(&ini).expect("crater fixture rules");
    let art_ini = IniFile::from_str(&format!(
        "[CRATERANIM]\nCrater=yes\nScorch=no\nStart=0\n\
         FrameWidth=100\nFrameHeight=100\n{anim_extra}\n"
    ));
    let mut art = ArtRegistry::from_ini(&art_ini);
    // One raw frame has no middle frame, so Start runs Middle at construction.
    art.bind_anim_frame_count_for_test("CRATERANIM", 1);
    rules.replace_art_registry_for_test(art);
    rules
}

fn crater_sim(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::with_seed(1);
    let terrain = test_grid(10, 10, |rx, ry| {
        let mut cell = test_tiberium_cell(rx, ry);
        cell.filled_clear = true;
        cell
    });
    sim.map.resolved_terrain = Some(terrain);
    let mut overlay = OverlayGrid::new(10, 10);
    let ore = rules.overlay_registry().id_for_name("ORE").unwrap();
    overlay.place_overlay(4, 5, ore, 9);
    sim.map.overlay_grid = Some(overlay);
    sim.map.smudge_grid = Some(SmudgeGrid::new(10, 10));
    sim.ore_growth_state = OreGrowthState::new(10, 10);
    sim
}

fn ore_data(sim: &Simulation) -> Option<u8> {
    sim.map
        .overlay_grid
        .as_ref()
        .unwrap()
        .cell(4, 5)
        .overlay_id
        .map(|_| {
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(4, 5)
                .overlay_data
        })
}

#[test]
fn phobos_crater_and_detached_report_keys_parse_and_hash() {
    let base_art = "[CRATER]\nCrater=yes\nScorch=no\nStart=0\nRate=1\n";
    let plain = rules_with_general("Phobos=yes", base_art, &[("CRATER", 2)], &["DetachedCue"]);
    assert!(plain.general.anim_crater_destroy_tiberium);
    let plain_config = plain.art().anim_runtime_config("CRATER").unwrap();
    assert_eq!(plain_config.phobos_crater_destroy_tiberium, None);
    assert_eq!(plain_config.phobos_detached_report, None);

    let global_off = rules_with_general(
        "Phobos=yes\nAnimCraterDestroyTiberium=no",
        base_art,
        &[("CRATER", 2)],
        &[],
    );
    assert!(!global_off.general.anim_crater_destroy_tiberium);
    assert_ne!(
        plain.simulation_config_hash(),
        global_off.simulation_config_hash(),
        "the global crater ore flag changes the simulation digest"
    );

    let override_off = rules_with_general(
        "Phobos=yes",
        "[CRATER]\nCrater=yes\nScorch=no\nStart=0\nRate=1\nCrater.DestroyTiberium=no\n",
        &[("CRATER", 2)],
        &[],
    );
    assert_eq!(
        override_off
            .art()
            .anim_runtime_config("CRATER")
            .unwrap()
            .phobos_crater_destroy_tiberium,
        Some(false)
    );
    assert_ne!(
        plain.simulation_config_hash(),
        override_off.simulation_config_hash(),
        "an anim's crater ore override changes the simulation digest"
    );

    let detached_a = rules_with_general(
        "Phobos=yes",
        "[CUE]\nStart=0\nRate=1\nDetachedReport=detachedcue\n",
        &[("CUE", 2)],
        &["DetachedCue", "OtherCue"],
    );
    assert_eq!(
        detached_a
            .art()
            .anim_runtime_config("CUE")
            .unwrap()
            .phobos_detached_report
            .as_deref(),
        Some("DETACHEDCUE"),
        "ValueableIdx resolves the sound catalog case-insensitively"
    );
    let detached_b = rules_with_general(
        "Phobos=yes",
        "[CUE]\nStart=0\nRate=1\nDetachedReport=OtherCue\n",
        &[("CUE", 2)],
        &["DetachedCue", "OtherCue"],
    );
    assert_eq!(
        detached_a.simulation_config_hash(),
        detached_b.simulation_config_hash(),
        "DetachedReport changes only audio and stays out of the simulation digest"
    );

    let mut off_plain =
        rules_with_general("Phobos=no", base_art, &[("CRATER", 2)], &["DetachedCue"]);
    assert!(!off_plain.phobos());
    let mut off_configured = rules_with_general(
        "Phobos=no\nAnimCraterDestroyTiberium=no",
        "[CRATER]\nCrater=yes\nScorch=no\nStart=0\nRate=1\nCrater.DestroyTiberium=no\n\
         DetachedReport=detachedcue\n",
        &[("CRATER", 2)],
        &["DetachedCue"],
    );
    assert!(!off_configured.phobos());
    // The source INI text itself enters the digest apart from extension domains.
    off_plain.source_ini_hash = 0;
    off_configured.source_ini_hash = 0;
    assert_eq!(
        off_plain.simulation_config_hash(),
        off_configured.simulation_config_hash(),
        "with Phobos off neither crater key nor DetachedReport adds digest bytes"
    );
}

fn event_sounds(sim: &Simulation, rules: &RuleSet) -> Vec<(&'static str, String)> {
    sim.sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::VocAt { sound_id, .. } => {
                Some(("detached", sound_id.name_in(rules).to_ascii_uppercase()))
            }
            SimSoundEvent::AnimationStarted { sound_id, .. } => {
                Some(("attached", sound_id.name_in(rules).to_ascii_uppercase()))
            }
            SimSoundEvent::AnimationStopped { .. } => Some(("stopped", String::new())),
            _ => None,
        })
        .collect()
}

#[test]
fn phobos_detached_report_plays_before_start_sound_and_under_no_effects() {
    let art_text = "\
        [A]\nStart=0\nRate=1\nReport=ATTACHED\nDetachedReport=DETACHED\nNext=B\n\
        [B]\nStart=0\nRate=1\nStartSound=SECOND\nDetachedReport=SECOND_DETACHED\n";
    let rules = rules_with_general(
        "Phobos=yes",
        art_text,
        &[("A", 2), ("B", 2)],
        &["ATTACHED", "DETACHED", "SECOND", "SECOND_DETACHED"],
    );
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("A");
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 0),
    )
    .unwrap();
    assert_eq!(
        event_sounds(&sim, &rules),
        [
            ("detached", "DETACHED".to_owned()),
            ("attached", "ATTACHED".to_owned())
        ],
        "0x424CF1 runs before the attached StartSound at 0x424CF7"
    );
    let world = anim_absolute_coord(
        &sim.substrate.entities,
        &sim.substrate.anims,
        sim.map.resolved_terrain.as_ref(),
        id,
    )
    .unwrap();
    assert!(matches!(
        sim.sound_events.as_slice(),
        [SimSoundEvent::VocAt { rx: 0, ry: 0, world_z_leptons: 0, .. }, SimSoundEvent::AnimationStarted { anim_id, world: at, .. }]
            if *anim_id == id && *at == world
    ));

    sim.sound_events.clear_for_test();
    switch_anim_type(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        "B",
        &rules,
        Some(rules.overlay_registry()),
        Some(&sim.houses),
    );
    assert_eq!(
        event_sounds(&sim, &rules),
        [
            ("detached", "SECOND_DETACHED".to_owned()),
            ("attached", "SECOND".to_owned())
        ],
        "Next restarts play the new type's DetachedReport before its StartSound"
    );

    sim.sound_events.clear_for_test();
    sim.substrate.set_anim_no_effects(id, true);
    let type_id = sim.anim(id).unwrap().type_id();
    let config = sim.interner.anim_type_config(type_id, &rules).unwrap();
    anim_start(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        sim.session.binary_frame(),
        id,
        config,
        &rules,
        Some(rules.overlay_registry()),
        Some(&sim.houses),
    );
    assert_eq!(
        event_sounds(&sim, &rules),
        [
            ("detached", "SECOND_DETACHED".to_owned()),
            ("stopped", String::new())
        ],
        "DetachedReport still plays before the NoEffects release branch"
    );
}

#[test]
fn crater_destroy_tiberium_follows_global_and_anim_overrides_with_phobos_on() {
    let spawn_at = |sim: &mut Simulation, rules: &RuleSet, rx: u16, ry: u16| {
        let type_id = sim.interner.intern("CRATERANIM");
        sim.spawn_anim_at_world(
            rules,
            runtime_descriptor(type_id, 0),
            AnimWorldCoord {
                x: i32::from(rx) * 256 + 128,
                y: i32::from(ry) * 256 + 128,
                z: 0,
            },
        )
        .unwrap()
    };

    let global_on = crater_rules("Phobos=yes", "");
    let mut sim = crater_sim(&global_on);
    spawn_at(&mut sim, &global_on, 4, 5);
    assert_eq!(
        ore_data(&sim),
        Some(3),
        "stock Reduce_Tiberium(6) lowers 9 to 3"
    );

    let global_off = crater_rules("Phobos=yes\nAnimCraterDestroyTiberium=no", "");
    let mut sim = crater_sim(&global_off);
    spawn_at(&mut sim, &global_off, 4, 5);
    assert_eq!(
        ore_data(&sim),
        Some(9),
        "the global false skips Reduce_Tiberium"
    );
    spawn_at(&mut sim, &global_off, 6, 5);
    assert!(
        sim.map
            .smudge_grid
            .as_ref()
            .unwrap()
            .cell(6, 5)
            .type_id
            .is_some(),
        "skipping ore reduction still places the crater"
    );

    let anim_on = crater_rules(
        "Phobos=yes\nAnimCraterDestroyTiberium=no",
        "Crater.DestroyTiberium=yes",
    );
    let mut sim = crater_sim(&anim_on);
    spawn_at(&mut sim, &anim_on, 4, 5);
    assert_eq!(
        ore_data(&sim),
        Some(3),
        "the anim override wins over the global false"
    );

    let phobos_off = crater_rules("Phobos=no\nAnimCraterDestroyTiberium=no", "");
    assert!(!phobos_off.phobos());
    let mut sim = crater_sim(&phobos_off);
    spawn_at(&mut sim, &phobos_off, 4, 5);
    assert_eq!(
        ore_data(&sim),
        Some(3),
        "Phobos off keeps the stock ore reduction"
    );

    let anim_off = crater_rules("Phobos=yes", "Crater.DestroyTiberium=no");
    let mut sim = crater_sim(&anim_off);
    spawn_at(&mut sim, &anim_off, 4, 5);
    assert_eq!(
        ore_data(&sim),
        Some(9),
        "the anim override wins over the default global true"
    );
}

#[test]
fn phobos_off_ignores_detached_report() {
    let rules = rules_with_general(
        "Phobos=no",
        "[A]\nStart=0\nRate=1\nDetachedReport=DETACHED\n",
        &[("A", 2)],
        &["DETACHED"],
    );
    assert!(!rules.phobos());
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("A");
    spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 0),
    )
    .unwrap();
    assert!(
        event_sounds(&sim, &rules).is_empty(),
        "0x424CF1 only runs under the Phobos switch"
    );
}
