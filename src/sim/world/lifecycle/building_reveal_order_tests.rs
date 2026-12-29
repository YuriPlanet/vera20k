//! When a building that joins the map enters the Display and Logic lists: in a
//! match played from a CnCNet recording right after it is marked on its cells,
//! as in the original (`ObjectClass::Unlimbo @ 0x005F4EC0`), in any other at
//! the end of its Unlimbo.

use crate::map::entities::{EntityCategory, MapEntity};
use crate::map::map_file::MapFile;
use crate::rules::art_data::ArtRegistry;
use crate::rules::cncnet_client::CncnetClient::{self, V9_5_3, V9_5_4};
use crate::rules::ini_parser::IniFile;
use crate::rules::recording_rules::RecordingRules;
use crate::rules::ruleset::RuleSet;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::trigger_runtime::{attach_object_trigger_tag, initialize_trigger_definitions};
use crate::sim::vision::FogState;
use crate::sim::world::lifecycle::LifecycleTestEvent;
use crate::sim::world::{FrameEffects, PlacementEvidence, Simulation};

const MATCHES: [Option<CncnetClient>; 3] = [None, Some(V9_5_3), Some(V9_5_4)];
const ANIMS: [&str; 4] = ["N1", "N2", "D1", "D2"];

fn rules(client: Option<CncnetClient>) -> RuleSet {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nRepairStep=8\nRepairPercent=15%\nRepairRate=.016\n\
         [AudioVisual]\nConditionYellow=50%\n\
         [BuildingTypes]\n0=B\n1=PLAIN\n\
         [B]\nStrength=100\nCost=100\nPowered=no\nSight=6\n\
         [PLAIN]\nStrength=100\nCost=100\nPowered=no\nSight=6\n\
         [CombatDamage]\nC4Warhead=C4\n[Warheads]\n0=C4\n\
         [C4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nSpeed=6\n\
         [Animations]\n0=N1\n1=N2\n2=D1\n3=D2\n",
    );
    let art = IniFile::from_str(
        "[B]\nActiveAnim=N1\nActiveAnimDamaged=D1\nActiveAnimTwo=N2\nActiveAnimTwoDamaged=D2\n\
         [N1]\nLoopCount=-1\n[N2]\nLoopCount=-1\n[D1]\nLoopCount=-1\n[D2]\nLoopCount=-1\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut registry = ArtRegistry::from_ini(&art);
    for name in ANIMS {
        registry.bind_anim_frame_count_for_test(name, 4);
    }
    rules.install_art_data(registry);
    rules.set_recording_for_test(client.map(RecordingRules::new));
    rules
}

fn building(owner: &str, type_id: &str, cell: u16) -> MapEntity {
    MapEntity {
        owner: owner.into(),
        type_id: type_id.into(),
        health: 100,
        cell_x: cell,
        cell_y: cell,
        facing: 0,
        category: EntityCategory::Structure,
        sub_cell: 0,
        veterancy: None,
        high: false,
        mission: None,
        recruitable_a: true,
        recruitable_b: true,
        group: -1,
        follows: None,
        structure_columns: Default::default(),
        structure_ai_sellable: false,
        structure_ai_repairable: false,
        structure_online: true,
        trigger_tag: None,
    }
}

/// The map's buildings (owner and type), all below half health.
fn placed(rules: &RuleSet, buildings: &[(&str, &str)]) -> (Simulation, Vec<u64>) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 17);
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    let player = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(player));
    sim.fog = FogState::new(32, 32);
    sim.fog.ensure_viewer(player);
    for owner in ["Americans", "Russians"] {
        let owner = sim.interner.intern(owner);
        let house = sim.houses.get_mut(&owner).unwrap();
        house.economy_mut().set_credits_for_test(5_000);
    }
    let map: Vec<_> = (buildings.iter().zip([10, 16, 22]))
        .map(|(&(owner, type_id), cell)| building(owner, type_id, cell))
        .collect();
    assert_eq!(sim.spawn_from_map(&map, Some(rules)), map.len() as u32);
    let ids = sim.entities().keys_sorted().to_vec();
    (sim, ids)
}

/// The Building tail (`0x00440E76`) opens a computer's building, after
/// `ObjectClass::Unlimbo` has put it in the Logic list. A human's opens while
/// it is marked on its cells (`0x005F4FB4`), before the list (`0x005F5040`).
/// In an ordinary match every one of them comes behind its animations.
#[test]
fn a_recorded_map_building_takes_its_turn_before_the_animations_its_tail_makes() {
    let map = [("Russians", "B"), ("Americans", "B"), ("Russians", "B")];
    for client in MATCHES {
        let rules = rules(client);
        let (sim, ids) = placed(&rules, &map);
        let turns = |id: u64, behind_its_anims: bool| {
            let slots = sim.entities().get(id).unwrap().building_art.anim_slots();
            let mut order: Vec<u64> = slots.iter().flatten().copied().collect();
            assert_eq!(order.len(), 2);
            order.insert(if behind_its_anims { 2 } else { 0 }, id);
            order
        };
        let ordinary = client.is_none();
        let expected = [
            turns(ids[0], ordinary),
            turns(ids[1], true),
            turns(ids[2], ordinary),
        ];
        assert_eq!(sim.logic_order(), expected.concat(), "{client:?}");
        // The display takes them in the same sequence.
        let mut shown = sim.logic_order().to_vec();
        shown.sort_by_key(|&id| sim.substrate.display.submission_order(id));
        assert_eq!(sim.logic_order(), shown, "{client:?}");
    }
}

/// The body turns to its first direction in the Techno part of Unlimbo
/// (`0x006F6DAA`), after `ObjectClass::Unlimbo` has entered the lists. Only a
/// recorded match's buildings enter before it; vehicles enter at the end.
#[test]
fn only_a_recorded_building_enters_logic_before_its_unlimbo_tail() {
    for client in MATCHES {
        let rules = rules(client);
        for (type_id, building) in [("PLAIN", true), ("TANK", false)] {
            let (mut sim, _) = placed(&rules, &[]);
            sim.clear_lifecycle_test_events_for_test();
            sim.spawn_object(type_id, "Russians", 10, 10, 0, &rules)
                .unwrap();
            let at = |event: LifecycleTestEvent| {
                let events = sim.lifecycle_test_events_for_test();
                let mut found = (0..events.len()).filter(|&at| events[at] == event);
                let first = found.next().unwrap();
                assert_eq!(found.next(), None, "{client:?} {type_id}");
                first
            };
            assert_eq!(
                at(LifecycleTestEvent::LogicAppended)
                    < at(LifecycleTestEvent::UnlimboBodyFacingSnapped),
                building && client.is_some(),
                "{client:?} {type_id}"
            );
        }
    }
}

/// Three damaged buildings under repair pass half health in the same frame.
/// The first makes its two animations again in its own turn. With them in
/// front of it in the list, as in an ordinary match, the two plain buildings
/// behind it move up past the walk and get their step of 8 a frame later.
#[test]
fn a_recorded_repair_past_half_health_leaves_the_next_buildings_their_step() {
    let map = [
        ("Russians", "B"),
        ("Russians", "PLAIN"),
        ("Russians", "PLAIN"),
    ];
    for client in MATCHES {
        let rules = rules(client);
        let (mut sim, ids) = placed(&rules, &map);
        for &id in &ids {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity.building.repairing.set_for_test(true);
        }
        let health =
            |sim: &Simulation, id: u64| (sim.substrate.entities.health(id).unwrap()).current();
        let start = health(&sim, ids[0]);
        assert!(start < 50, "the map damages them: {start}");
        let mut missed = Vec::new();
        for _ in 0..80 {
            sim.advance_tick(&[], Some(&rules), None, None, 33);
            let now = [0, 1, 2].map(|at| health(&sim, ids[at]));
            if now != [now[0]; 3] && missed.last() != Some(&now) {
                missed.push(now);
            }
        }
        assert!(health(&sim, ids[0]) > 50, "they passed half health");
        assert_eq!(missed.is_empty(), client.is_some(), "{client:?} {missed:?}");
    }
}

/// A trigger destroys the building as soon as the player sees it: while it is
/// marked on its cells, before the lists (`0x005F4FCA` asks whether it still
/// lives), or in a campaign on shrouded ground by the Building tail
/// (`0x00440D61`), after them. It is in neither list afterwards.
#[test]
fn a_building_destroyed_while_it_joins_the_map_stays_out_of_both_lists() {
    let map = MapFile::from_bytes(
        b"[Map]\nTheater=TEMPERATE\nSize=0,0,16,16\nLocalSize=0,0,16,16\n\
          [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n[Basic]\nNewINIFormat=4\n\
          [Triggers]\nDIE=Americans,<none>,Die,0,1,1,1,0\n[Events]\nDIE=1,4,0,0\n\
          [Actions]\nDIE=1,32,0,0,0,0,0,0,A\n[Tags]\nTAG=0,Die,DIE\n",
    )
    .unwrap();
    for client in MATCHES {
        for (in_tail, tag) in [(false, None), (false, Some("TAG")), (true, Some("TAG"))] {
            let case = format!("{client:?} {in_tail} {tag:?}");
            let rules = rules(client);
            let (mut sim, _) = placed(&rules, &[]);
            let player = sim.session.current_house().unwrap();
            if in_tail {
                sim.session.set_game_mode(ScenarioGameMode::Campaign);
                // Seen but not mapped, so that marking the cell passes it over.
                sim.fog.set_ground_bits_for_test(player, 10, 10, 0x10);
            }
            initialize_trigger_definitions(
                &sim.session,
                &mut sim.trigger_runtime,
                &map,
                &Default::default(),
                None,
                None,
                None,
            );
            let id = sim
                .spawn_object_limbo_at_height("PLAIN", "Russians", 10, 10, 0, 0, &rules)
                .unwrap();
            attach_object_trigger_tag(
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.trigger_runtime,
                id,
                tag,
            );
            sim.reveal_constructed_object_at_height(
                id,
                10,
                10,
                0,
                0,
                PlacementEvidence::MarkSucceeded,
                &rules,
                &mut FrameEffects::default(),
            );
            let alive = sim.entities().is_object_alive(id);
            assert_eq!(alive, tag.is_none(), "{case}");
            assert_eq!(sim.logic_order().contains(&id), alive, "{case}");
            assert_eq!(
                sim.substrate.display.layer_of(id).is_some(),
                alive,
                "{case}"
            );
        }
    }
}
