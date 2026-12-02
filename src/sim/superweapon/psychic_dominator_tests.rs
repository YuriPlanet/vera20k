//! The Psychic Dominator (`psychic_dominator`): its native comparisons
//! against `tools/superweapon_oracle.json` (`psydom_process`,
//! `psydom_start`, `update_lighting`, `ambient_step`,
//! `dominator_lighting_read`; `--check` regenerates them), and a strike on
//! retail rules through production frames.

use super::chronosphere_tests::{charge_super, retail_rules_binding, step, world_with};
use super::lightning_storm::LightningStorm;
use super::psychic_dominator::{PsychicDominatorState, fires_for_test};
use crate::map::lighting::{ParsedLightingProfiles, parse_lighting_profiles};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::intern::InternedId;
use crate::sim::light_sources::LightingEvent;
use crate::sim::light_sources::update_lighting;
use crate::sim::mission::MissionType;
use crate::sim::scenario_session::{
    ScenarioLightProfileUnits, ScenarioLightingProfile, ScenarioLightingState,
};
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;
use crate::sim::world::tick_scenario_lighting_transition;
use serde_json::Value;

const DOMINATOR: &str = "PsychicDominatorSpecial";
const TARGET: (u16, u16) = (40, 40);
/// The oracle rows' cell (`G_PSYDOM_COORDS`).
const ORACLE_CELL: (i16, i16) = (33, 44);
/// `PDFXCLD.SHP`'s and `PDFXLOC.SHP`'s frame counts.
const FIRST_ANIM_FRAMES: i32 = 60;
const SECOND_ANIM_FRAMES: i32 = 21;

fn retail_rules() -> Option<RuleSet> {
    retail_rules_binding(&[
        ("PDFXCLD", FIRST_ANIM_FRAMES),
        ("PDFXLOC", SECOND_ANIM_FRAMES),
        ("MINDANIM", 8),
        ("MINDANIMR", 8),
    ])
}

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/superweapon_oracle.json")
}

fn rows<'a>(oracle: &'a Value, section: &str) -> &'a [Value] {
    oracle[section].as_array().unwrap()
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn pair(value: &Value) -> (i32, i32) {
    (int(&value[0]), int(&value[1]))
}

fn global_lighting_events(sim: &Simulation) -> usize {
    sim.lighting_sources
        .pending()
        .iter()
        .filter(|event| matches!(event, LightingEvent::Global { .. }))
        .count()
}

/// The cell profiles of the pending relight-profile changes, in order.
fn relight_profiles(sim: &Simulation) -> Vec<ScenarioLightingProfile> {
    sim.lighting_sources
        .pending()
        .iter()
        .filter_map(|event| match event {
            LightingEvent::RelightProfile { cell_profile, .. } => Some(*cell_profile),
            _ => None,
        })
        .collect()
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, at: (u16, u16)) -> u64 {
    sim.spawn_object_at_height(kind, owner, at.0, at.1, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} stands at {at:?}"))
}

fn owner_name(sim: &Simulation, id: u64) -> &str {
    let owner = sim.substrate.entities.get(id).expect("alive").owner();
    sim.interner.resolve(owner)
}

fn anim_kind(sim: &Simulation) -> Option<&str> {
    let anim = sim.anim(sim.psychic_dominator.anim()?)?;
    Some(sim.interner.resolve(anim.type_id()))
}

/// The keys the chain reads, through the production readers on the retail
/// INIs.
#[test]
fn retail_dominator_rules() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let general = &rules.general;
    assert_eq!(
        (
            general.dominator_warhead.as_str(),
            general.dominator_first_anim.as_str(),
            general.dominator_second_anim.as_str(),
        ),
        ("DominatorWH", "PDFXCLD", "PDFXLOC")
    );
    assert_eq!(
        (
            general.dominator_fire_at_percentage,
            general.dominator_capture_range,
            general.dominator_damage,
        ),
        (20, 1, 1000)
    );
    assert_eq!(
        rules.mind_control.perma_controlled_anim.as_deref(),
        Some("MINDANIMR")
    );
    assert_eq!(
        general.psychic_dominator_activate_sound.as_deref(),
        Some("PsychicDominatorActivate")
    );
    let sw = rules.super_weapon(DOMINATOR).unwrap();
    assert_eq!(sw.kind, SuperWeaponKind::PsychicDominator);
    assert!(!sw.pre_click && !sw.post_click);
}

/// Status 2's test against the native table: for every
/// `DominatorFireAtPercentage=` the oracle sampled and every frame count
/// 1..64, the strike fires exactly from the first native stage.
#[test]
fn status_two_fires_from_the_native_stage() {
    let oracle = oracle();
    let table = &oracle["psydom_process"]["fire_stages"];
    let frame_counts: Vec<i32> = table["frames"]
        .as_array()
        .unwrap()
        .iter()
        .map(int)
        .collect();
    let rows = table["first_stage"].as_array().unwrap();
    assert_eq!(rows.len(), 106);
    for row in rows {
        let percent = int(&row[0]);
        let firsts = row[1].as_array().unwrap();
        assert_eq!(firsts.len(), frame_counts.len());
        for (&frames, first) in frame_counts.iter().zip(firsts) {
            let first = first.as_i64().map(|stage| i32::try_from(stage).unwrap());
            for stage in 0..=2 * frames {
                assert_eq!(
                    fires_for_test(stage, frames, percent),
                    first.is_some_and(|first| stage >= first),
                    "percent {percent}, frames {frames}, stage {stage}"
                );
            }
        }
    }
}

/// Process's single steps against the native rows: each status's move, the
/// strike (MindControlArea, here the real one), the end of the strike's
/// writes and UpdateLighting, and the fade back's end. Statuses 6 and -1
/// do nothing natively and VERA has no value for them. The followed anim is
/// one of the retail types bound with the row's frame count; a row with no
/// frames uses no anim, which VERA reads as finished (its stage is then its
/// frame count, 0, so the stage-5 row is replayed through the test alone).
// Stock PsyDom Start/Process (0x0053AE50, 0x0053AF40); installed Ares runs
// SW_PsychicDominator's state machine (10070BA0) and Fire hook (10037840)
// instead. Ares coverage: `ares_stock_types_tests`.
#[test]
fn retail_process_steps_match_native() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (mut rules, mut sim, americans) = world_with(rules, 64, &[]);
    let oracle = oracle();
    let rows = rows(&oracle["psydom_process"], "steps");
    let mut replayed = 0;
    for row in rows {
        let Some(status) = u8::try_from(int(&row["status"])).ok().filter(|&s| s <= 5) else {
            continue;
        };
        let (stage, frames, percent) = (
            int(&row["stage"]),
            int(&row["frames"]),
            int(&row["percent"]),
        );
        let status_after = int(&row["status_after"]);
        if status == 2 {
            assert_eq!(
                fires_for_test(stage, frames, percent),
                status_after == 3,
                "{row}"
            );
            if frames == 0 && stage != 0 {
                continue;
            }
        }
        rules.general.dominator_fire_at_percentage = percent;
        let anim = match frames {
            0 if status == 2 => None,
            SECOND_ANIM_FRAMES => Some("PDFXLOC"),
            _ => Some("PDFXCLD"),
        }
        .map(|kind| {
            let anim = super::spawn_super_anim(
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
                &mut sim.waves,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                &rules,
                kind,
                [8576, 11392, 0],
            )
            .expect("bound anim");
            sim.substrate
                .anims
                .get_mut(anim)
                .unwrap()
                .runtime_mut_for_test()
                .current_frame = stage;
            anim
        });
        *sim.psychic_dominator =
            PsychicDominatorState::for_test(status, ORACLE_CELL, Some(americans), anim);
        let (target, current) = pair(&row["ambient"]);
        sim.session
            .lighting_mut()
            .set_target_ambient_for_test(target);
        sim.session
            .lighting_mut()
            .set_current_ambient_for_test(current);
        let lighting_before = global_lighting_events(&sim);
        let relights_before = relight_profiles(&sim).len();

        super::psychic_dominator::process(
            &mut sim,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );

        let state = *sim.psychic_dominator;
        assert_eq!(i32::from(state.status_number()), status_after, "{row}");
        let (x, y) = pair(&row["coords_after"]);
        assert_eq!(state.cell(), (x as i16, y as i16), "{row}");
        let events = row["events"].as_array().unwrap();
        let struck = events.iter().any(|event| event[0] == "mind_control_area");
        let lit = events.iter().any(|event| event[0] == "update_lighting");
        if struck {
            // MindControlArea follows its second anim from here.
            assert_eq!(anim_kind(&sim), Some("PDFXLOC"), "{row}");
        } else {
            assert_eq!(state.anim(), anim.filter(|_| int(&row["anim_after"]) != 0));
        }
        assert_eq!(
            global_lighting_events(&sim) - lighting_before,
            usize::from(lit),
            "{row}"
        );
        if lit {
            assert_eq!(
                sim.session.lighting().selected_profile(),
                ScenarioLightingProfile::Normal
            );
        }
        // The fade back's end refreshes no cell; VERA's app learns that later
        // relights leave the Dominator arm.
        let relights = relight_profiles(&sim);
        let ended = usize::from(status == 5 && status_after == 0);
        assert_eq!(relights.len() - relights_before, ended, "{row}");
        if ended == 1 {
            assert_eq!(relights.last(), Some(&ScenarioLightingProfile::Normal));
        }
        replayed += 1;
    }
    assert_eq!(replayed, 17);
}

/// UpdateLighting against the native rows: the target and RecalcLighting's
/// tint for every Dominator status, with and without a raging storm and in
/// each nuke flash state, on the oracle's profiles. The chrono screen rows
/// are a residual (VERA has none), and Dominator status 6 has no VERA
/// value.
#[test]
fn update_lighting_matches_native() {
    let oracle = oracle();
    let mut sim = Simulation::with_seed(1);
    let owner = sim.interner.intern("Americans");
    let mut replayed = 0;
    for row in rows(&oracle, "update_lighting") {
        let psydom = u8::try_from(int(&row["psydom"])).unwrap();
        if int(&row["chrono"]) != 0 || psydom > 5 {
            continue;
        }
        sim.session
            .set_lighting_for_test(ScenarioLightingState::new(
                ScenarioLightProfileUnits {
                    ambient_percent: 101,
                    ..ScenarioLightProfileUnits::normal_default()
                },
                ScenarioLightProfileUnits {
                    ambient_percent: 87,
                    red_percent: 30,
                    green_percent: 40,
                    blue_percent: 75,
                    ..ScenarioLightProfileUnits::ion_default()
                },
                ScenarioLightProfileUnits {
                    ambient_percent: 150,
                    red_percent: 85,
                    green_percent: 20,
                    blue_percent: 30,
                    ..ScenarioLightProfileUnits::dominator_default()
                },
                1,
                1,
            ));
        sim.session
            .lighting_mut()
            .set_nuke_flash_for_test(int(&row["nuke"]), 0, 30);
        *sim.lightning_storm = if row["storm"].as_bool().unwrap() {
            LightningStorm::raging_for_test(owner, (10, 10))
        } else {
            LightningStorm::default()
        };
        *sim.psychic_dominator =
            PsychicDominatorState::for_test(psydom, ORACLE_CELL, Some(owner), None);
        let lighting_before = global_lighting_events(&sim);

        update_lighting(
            &mut sim.session,
            &mut sim.lighting_sources,
            &sim.lightning_storm,
            &sim.psychic_dominator,
        );

        let lighting = sim.session.lighting();
        assert_eq!(lighting.target_ambient(), int(&row["target"]), "{row}");
        let recalc = &row["events"][0];
        assert_eq!(recalc[0], "recalc");
        let rgb = [int(&recalc[1]), int(&recalc[2]), int(&recalc[3])];
        if int(&recalc[4]) == 0 {
            assert_eq!(rgb, [-1, -1, -1]);
            assert_eq!(lighting.alternate_rgb(), None, "{row}");
        } else {
            assert_eq!(lighting.alternate_rgb(), Some(rgb), "{row}");
        }
        assert_eq!(global_lighting_events(&sim) - lighting_before, 1);
        replayed += 1;
    }
    assert_eq!(replayed, 36);
}

/// The ambient fade (`LogicClass::PerTickUpdate`, `0x0055B33D..0x0055B4D7`)
/// against the native rows: its gates, the interval each state selects
/// (`NukeAmbientChangeRate=` while the nuke flash runs,
/// `DominatorAmbientChangeRate=` while the Dominator is active), the
/// target's clamp and the clamped step. The chrono screen's row is a
/// residual (VERA has none).
#[test]
fn ambient_step_matches_native() {
    let oracle = oracle();
    let mut rules = RuleSet::from_ini(&IniFile::from_str("")).expect("empty rules parse");
    let mut sim = Simulation::with_seed(1);
    let owner = sim.interner.intern("Americans");
    let mut replayed = 0;
    for row in rows(&oracle, "ambient_step") {
        if int(&row["chrono"]) != 0 {
            continue;
        }
        let (nonzero, interval, step) = crate::rules::ruleset::ambient_change_terms(
            row["rate"].as_f64().unwrap(),
            row["step"].as_f64().unwrap(),
        );
        rules.general.ambient_change_rate_nonzero = nonzero;
        rules.general.ambient_change_interval_frames = interval;
        rules.general.ambient_change_step = step;
        sim.session
            .set_binary_frame_for_test(u32::try_from(int(&row["frame"])).unwrap());
        sim.session
            .set_lighting_for_test(ScenarioLightingState::new(
                ScenarioLightProfileUnits::normal_default(),
                ScenarioLightProfileUnits::ion_default(),
                ScenarioLightProfileUnits::dominator_default(),
                int(&row["dominator_rate"]),
                int(&row["nuke_rate"]),
            ));
        let lighting = sim.session.lighting_mut();
        lighting.set_nuke_flash_for_test(int(&row["nuke"]), 0, 30);
        lighting.set_target_ambient_for_test(int(&row["target"]));
        lighting.set_current_ambient_for_test(int(&row["current"]));
        let (start, duration) = pair(&row["timer"]);
        lighting.set_transition_timer_for_test(CdTimer::from_raw(start, duration));
        let psydom = u8::try_from(int(&row["psydom"])).unwrap();
        *sim.psychic_dominator =
            PsychicDominatorState::for_test(psydom, ORACLE_CELL, Some(owner), None);
        let lighting_before = global_lighting_events(&sim);

        tick_scenario_lighting_transition(
            &mut sim.session,
            &mut sim.lighting_sources,
            &sim.lightning_storm,
            &sim.psychic_dominator,
            &mut sim.trigger_runtime,
            &rules,
        );

        let lighting = sim.session.lighting();
        assert_eq!(
            (lighting.target_ambient(), lighting.current_ambient()),
            (int(&row["target_after"]), int(&row["current_after"])),
            "{row}"
        );
        let timer = lighting.transition_timer();
        assert_eq!(
            (timer.start_frame(), timer.duration()),
            pair(&row["timer_after"]),
            "{row}"
        );
        // UpdateCellLighting and the redraw run with each step.
        let stepped = !row["events"].as_array().unwrap().is_empty();
        assert_eq!(
            global_lighting_events(&sim) - lighting_before,
            usize::from(stepped),
            "{row}"
        );
        replayed += 1;
    }
    assert_eq!(replayed, 23);
}

/// The map's `Dominator*=` keys against the native reads
/// (`ScenarioClass::Read_INI_Basic`, `0x0068AAFD..0x0068AC9A`): a missing
/// key keeps the Set_Defaults value, and each authored token converts as
/// natively.
#[test]
fn dominator_lighting_read_matches_native() {
    let oracle = oracle();
    let rows = rows(&oracle, "dominator_lighting_read");
    assert_eq!(rows.len(), 7);
    for row in rows {
        let key = row["key"].as_str().unwrap();
        let field = |profiles: &ParsedLightingProfiles| match key {
            "DominatorAmbient" => profiles.dominator.ambient_percent,
            "DominatorRed" => profiles.dominator.red_percent,
            "DominatorGreen" => profiles.dominator.green_percent,
            "DominatorBlue" => profiles.dominator.blue_percent,
            "DominatorGround" => profiles.dominator.ground_units,
            "DominatorLevel" => profiles.dominator.level_units,
            "DominatorAmbientChangeRate" => profiles.dominator_change_rate,
            other => panic!("{other}"),
        };
        assert_eq!(
            field(&ParsedLightingProfiles::default()),
            int(&row["stored_default"])
        );
        let missing = parse_lighting_profiles(&IniFile::from_str("[Lighting]\nAmbient=1\n"));
        assert_eq!(field(&missing), int(&row["default_units"]), "{key}");
        for authored in row["authored"].as_array().unwrap() {
            let token = authored[0].as_str().unwrap();
            let ini = IniFile::from_str(&format!("[Lighting]\n{key}={token}\n"));
            let profiles = parse_lighting_profiles(&ini);
            assert_eq!(field(&profiles), int(&authored[1]), "{key}={token}");
            let state = ScenarioLightingState::from_map(&profiles);
            assert_eq!(
                (state.dominator(), state.dominator_change_rate()),
                (profiles.dominator.into(), profiles.dominator_change_rate)
            );
        }
    }
}

/// A computer house's strike sends its captives hunting
/// (`0x0053B3A6..0x0053B3C4`).
#[test]
fn retail_computer_dominator_sends_its_captives_hunting() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, _) = world_with(rules, 64, &[]);
    let russians: InternedId = sim.interner.intern("Russians");
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", TARGET);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", (39, 40));
    let sw_type = charge_super(&mut sim, russians, DOMINATOR);
    // A computer House fires through its AI's Fire_SW (0x004FAE50), never an
    // event: the DoList skips computer Houses' events (0x0064C4FB..0x0064C50D).
    assert!(sim.fire_super_weapon(
        &rules,
        russians,
        sw_type,
        TARGET,
        None,
        &mut crate::sim::world::FrameEffects::default(),
        true,
    ));
    let mut frames = 0;
    while sim.psychic_dominator.status_number() != 3 {
        step(&mut sim, &rules);
        frames += 1;
        assert!(frames < 200, "no strike");
    }
    for id in [tank, gi] {
        assert_eq!(owner_name(&sim, id), "Russians");
        let mission = sim.substrate.entities.get(id).unwrap().mission.clone();
        assert!(
            [mission.current().known(), mission.queued().known()]
                .contains(&Some(MissionType::Hunt)),
            "{id}: {mission:?}"
        );
    }
}
