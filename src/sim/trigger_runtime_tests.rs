use super::*;
use std::collections::HashMap;

pub(super) use super::ingress_fixture::{
    event_ingress_fixture, event_ingress_fixture_with_rules, install_event_ingress_map,
    spawn_event_ingress_unit, trigger_fixture_map,
};
use super::ingress_fixture::{install_map_triggers, trigger_type_index};
use crate::map::entities::EntityCategory;
use crate::map::waypoints::Waypoint;
use crate::sim::game_entity::GameEntity;
use crate::sim::projectile::{
    ProjectileCollisionPolicy, ProjectileCoord, ProjectilePayload, ProjectileSpawn,
    ProjectileTarget, TargetExpiryPolicy,
};
use crate::sim::replay::{ReplayHeader, ReplayLog, ReplayRunner};
use crate::sim::snapshot::GameSnapshot;
use crate::sim::trigger_runtime::dispatch::trigger_action_context;
use crate::sim::trigger_runtime::events::has_occurred;
use crate::sim::trigger_runtime::lifecycle::construct_trigger_tag;
use crate::sim::trigger_runtime::lifecycle::shared_trigger_tag;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::rebuild_zone_grid;
use crate::sim::world::rng_state;
use crate::sim::world::{FrameEffects, Simulation, TickLane};

#[test]
fn local_reload_matches_original_reader_histories() {
    let native = crate::test_fixture::json("tools/input_oracle/campaign_start.json");
    for history in native["local_variable_controls"].as_array().unwrap() {
        let mut outgoing = Simulation::with_seed(31);
        outgoing.trigger_runtime.locals_set = history["initial_set"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap() as u32)
            .collect();
        for pass in history["passes"].as_array().unwrap() {
            let mut source = READER_MAP_PREFIX.to_owned();
            for section in pass["ordered_sections"].as_array().unwrap() {
                source.push_str(&format!("[{}]\n", section["name"].as_str().unwrap()));
                for pair in section["entries"].as_array().unwrap() {
                    source.push_str(&format!(
                        "{}={}\n",
                        pair[0].as_str().unwrap(),
                        pair[1].as_str().unwrap()
                    ));
                }
            }
            let map = crate::map::map_file::MapFile::from_bytes(source.as_bytes()).unwrap();
            let mut incoming = Simulation::with_seed(31);
            let rng = rng_state(
                &incoming.scenario_rng,
                &incoming.main_rng,
                &incoming.mapgen_rng,
            );
            inherit_local_variables_for_fresh_load(
                &mut incoming.trigger_runtime,
                retain_local_variables_for_fresh_load(&outgoing.trigger_runtime),
            );
            install_map_triggers(&mut incoming, &map);
            let expected: BTreeSet<u32> = pass["set_slots"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_u64().unwrap() as u32)
                .collect();
            assert_eq!(incoming.trigger_runtime.locals_set, expected, "{history}");
            let names: std::collections::BTreeMap<_, _> = map
                .local_variables
                .values()
                .map(|variable| (variable.index.to_string(), variable.name.clone()))
                .collect();
            assert_eq!(serde_json::to_value(names).unwrap(), pass["names"]);
            assert_eq!(incoming.trigger_runtime.dirty, [false; 4]);
            assert_eq!(
                rng_state(
                    &incoming.scenario_rng,
                    &incoming.main_rng,
                    &incoming.mapgen_rng
                ),
                rng
            );
            outgoing = incoming;
        }
    }
}

#[test]
fn local_retention_reaches_incoming_trigger_and_saved_world() {
    let mut outgoing = Simulation::new();
    install_map_triggers(
        &mut outgoing,
        &trigger_fixture_map("[VariableNames]\n7=MissionFlag,1\n"),
    );
    let mut incoming = Simulation::new();
    inherit_local_variables_for_fresh_load(
        &mut incoming.trigger_runtime,
        retain_local_variables_for_fresh_load(&outgoing.trigger_runtime),
    );
    install_map_triggers(
        &mut incoming,
        &trigger_fixture_map(
            "[VariableNames]\n7=Renamed\n\
             [Triggers]\nT=<none>,<none>,Retained,0,1,1,1,0\n\
             [Events]\nT=2,13,0,0,36,0,7\n\
             [Actions]\nT=1,28,0,12,0,0,0,0,A\n\
             [Tags]\nTAG=0,Retained,T\n",
        ),
    );
    classify_map_triggers(
        &incoming.interner,
        &incoming.session,
        &mut incoming.scenario_rng,
        &mut incoming.houses,
        &mut incoming.trigger_runtime,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    ordinary_master_frame(&mut incoming, None, None, true);
    assert!(
        global_variables(&incoming.trigger_runtime)[12],
        "retained local admits the incoming trigger"
    );
    let bytes = GameSnapshot::save_validated(&incoming, 0, 0, "local retention", 0);
    let saved = GameSnapshot::load(&bytes).unwrap();
    assert!(trigger_local_is_set_for_test(&saved.sim.trigger_runtime, 7));
    assert!(global_variables(&saved.sim.trigger_runtime)[12]);
}

#[path = "trigger_runtime_mind_control_callback_tests.rs"]
mod mind_control_callbacks;
#[path = "trigger_runtime_mind_control_native_tests.rs"]
mod mind_control_native;
#[path = "trigger_runtime_visible_map_area_tests.rs"]
mod visible_map_area;
#[path = "trigger_runtime_waypoint_action_tests.rs"]
mod waypoint_actions;

#[test]
fn all_change_house_dispatch_matches_original_selector_controls() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_all_change_house.json",
    ))
    .unwrap();
    for row in corpus["rows"].as_array().unwrap() {
        let input = &row["input"];
        let actors = input["actors"].as_array().unwrap();
        // These execute real ChangeOwner. Reentrant supplied native sinks and
        // powered-class dispatch are covered separately, not simulated here.
        if actors.len() != 1
            || actors[0]["class"] != 1
            || actors[0].get("callback_effect").is_some()
        {
            continue;
        }
        let (mut sim, rules, overlays, houses) = event_ingress_fixture();
        let order = input
            .get("house_order")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([1, 2, 0]));
        sim.houses.reorder_for_test(
            &order
                .as_array()
                .unwrap()
                .iter()
                .map(|index| houses[index.as_u64().unwrap() as usize])
                .collect::<Vec<_>>(),
        );
        for (slot, house_index) in [(0, 1), (1, 0)] {
            sim.session
                .start_slot_houses_mut_for_test()
                .insert(slot, sim.houses.order()[house_index]);
        }
        let actor = spawn_event_ingress_unit(&mut sim, &rules, houses[0], (15, 15));
        install_event_ingress_map(
            &mut sim,
            &rules,
            &format!(
                "[Triggers]\nSHIFT=Country0,<none>,Shift,0,1,1,1,0\n\
             [Tags]\nTAG=2,Shift,SHIFT\n[Events]\nSHIFT=1,8,0,0\n\
             [Actions]\nSHIFT=1,{}\n",
                row["read"]["raw"].as_str().unwrap(),
            ),
        );
        let tag_type = sim.trigger_runtime.tag_type_for_test("TAG").unwrap();
        let tag = shared_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            tag_type,
        );
        let live = sim.trigger_runtime.tag(tag).unwrap().triggers[0];
        sim.trigger_runtime.triggers[live]
            .as_mut()
            .unwrap()
            .retained_house = input.get("trigger_owner").map_or(Some(houses[2]), |index| {
            index.as_u64().map(|index| houses[index as usize])
        });
        let typ = sim.trigger_runtime.trigger(live).unwrap().type_index;
        let action = sim.trigger_runtime.tables().trigger_types[typ].actions[0].clone();
        let result = sim.apply_live_trigger_action(
            &action,
            TriggerActionContext {
                live_index: (input["null_trigger"] != true).then_some(live),
                incoming_house: Some(houses[input["source_owner"].as_u64().unwrap_or(0) as usize]),
                input: TagEventInput::default(),
            },
            &mut Vec::new(),
            &rules,
            Some(&overlays),
            &mut FrameEffects::default(),
        );
        assert_eq!(result, row["result"] == 1, "{}", input["name"]);
        assert_eq!(
            sim.substrate.entities.get(actor).unwrap().owner(),
            houses[row["owners"][0].as_u64().unwrap() as usize],
            "{}",
            input["name"]
        );
    }
}

#[test]
fn action128_retail_foots_use_reverse_shared_sweep_and_finish_the_warp() {
    use crate::sim::superweapon::chronosphere_tests::{retail_world, step, world_with};
    use crate::sim::superweapon::invulnerability::{InvulnKind, apply_invulnerability};
    let Some((rules, _, _)) = retail_world() else {
        return;
    };
    let (rules, mut sim, owner) = world_with(rules, 128, &[]);
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_chrono_house.json",
    ))
    .unwrap();
    let offsets: Vec<(i16, i16)> =
        serde_json::from_value(native["native_offset_pairs"].clone()).unwrap();
    assert_eq!(&crate::sim::combat::cell_spread::sweep(11)[..=350], offsets);
    let mixed = native["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "reverse_mixed_classes")
        .unwrap();
    // Declared flat production arena: map reader/dispatch and real movement
    // consumers are tested here, not SOV01 terrain or whole-scene parity.
    let first = sim
        .spawn_object_at_height("MTNK", "Americans", 20, 20, 0, 0, &rules)
        .unwrap();
    let infantry = sim
        .spawn_object_at_height("E1", "Americans", 22, 20, 0, 0, &rules)
        .unwrap();
    let last = sim
        .spawn_object_at_height("MTNK", "Americans", 24, 20, 0, 0, &rules)
        .unwrap();
    let immune = sim
        .spawn_object_at_height("MTNK", "Americans", 26, 20, 0, 0, &rules)
        .unwrap();
    let other = sim
        .spawn_object_at_height("HTNK", "Russians", 10, 10, 0, 0, &rules)
        .unwrap();
    apply_invulnerability(
        sim.substrate.entities.get_mut(immune).unwrap(),
        0,
        900,
        InvulnKind::IronCurtain,
    );
    let map = install_event_ingress_map(
        &mut sim,
        &rules,
        "[Waypoints]\n15=50075\n[Triggers]\nSHIFT=Americans,<none>,Shift,0,1,1,1,0\n\
         [Events]\nSHIFT=1,8,0,0\n[Actions]\nSHIFT=1,128,0,478,0,0,0,0,P\n",
    );
    sim.session.install_waypoints(&map.waypoints);
    let source = trigger_type_index(&sim, "SHIFT");
    let action = sim.trigger_runtime.tables().trigger_types[source].actions[0].clone();
    assert_eq!(action.entry.waypoint_index, Some(15));
    let (other_entity, other_status) = sim.substrate.entities.get_with_status(other).unwrap();
    let before_other = crate::sim::movement::ground_pose::object_get_coords(
        other_entity,
        other_status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    assert!(sim.apply_live_trigger_action(
        &action,
        TriggerActionContext {
            live_index: None,
            input: TagEventInput::default(),
            incoming_house: Some(owner)
        },
        &mut Vec::new(),
        &rules,
        None,
        &mut FrameEffects::default(),
    ));
    for id in [immune, other] {
        assert!(!sim.substrate.entities.get(id).unwrap().chrono_warp_latch());
    }
    let destination = |id| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .chrono_warp()
            .unwrap()
            .destination()
    };
    for (id, row) in [(last, &mixed["warp"][0]), (first, &mixed["warp"][2])] {
        let coord = destination(id);
        assert_eq!(serde_json::json!([coord.x, coord.y, coord.z]), row["coord"]);
    }
    assert!(
        sim.substrate
            .entities
            .get(infantry)
            .unwrap()
            .chrono_warp_latch(),
        "Action128 warps ordinary infantry; Super Organic-kill admission does not apply"
    );
    for _ in 0..180 {
        step(&mut sim, &rules);
    }
    for id in [first, infantry, last] {
        let (entity, status) = sim
            .substrate
            .entities
            .get_with_status(id)
            .expect("survives ordinary ground warp");
        assert!(
            !entity.chrono_warp_latch() && !status.is_warped_out() && !entity.is_warping_in(),
            "warp finishes for {id}"
        );
        assert!(entity.position.rx().abs_diff(75) <= 2 && entity.position.ry().abs_diff(50) <= 2);
    }
    let (other_entity, other_status) = sim.substrate.entities.get_with_status(other).unwrap();
    assert_eq!(
        crate::sim::movement::ground_pose::object_get_coords(
            other_entity,
            other_status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        ),
        before_other
    );
}

/// House50D6D0 skips a Foot only for its Transporter (`+0x11C`, 0x50D783 and
/// 0x50D895). A garrison occupant (AddGarrisonOccupant 0x522910) and a Full
/// reinforcement's cargo (CargoClass::AddPassenger 0x4733A0) have none, so
/// they are warped in Limbo; a rider who boarded a vehicle (0x51A463) is not.
#[test]
fn action128_skips_only_passengers_with_a_transporter() {
    use crate::sim::passenger::{BoardingArm, add_garrison_occupant, board_passenger};
    use crate::sim::superweapon::chronosphere_tests::{retail_world, step, world_with};
    let Some((rules, _, _)) = retail_world() else {
        return;
    };
    let (rules, mut sim, owner) = world_with(rules, 128, &[]);
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_chrono_house.json",
    ))
    .unwrap();
    // The native coordinate of offset 2 (a unit's cell centre).
    let third_offset = native["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "reverse_mixed_classes")
        .unwrap()["warp"][2]
        .clone();
    assert_eq!(third_offset["offset"], 2);
    let mut spawn = |name, x| {
        sim.spawn_object_at_height(name, "Americans", x, 20, 0, 0, &rules)
            .unwrap()
    };
    // First in the Foot array, so the offsets below stay the fixture's.
    let reinforcement = spawn("E1", 22);
    let tank = spawn("MTNK", 20);
    let transport = spawn("HTK", 24);
    let rider = spawn("E1", 26);
    let bunker = spawn("NABNKR", 30);
    let occupant = spawn("E1", 28);
    assert!(board_passenger(
        &mut sim,
        &rules,
        rider,
        transport,
        BoardingArm::InfantryTransport,
        None,
        &mut FrameEffects::default()
    ));
    assert!(
        add_garrison_occupant(
            &mut sim,
            &rules,
            occupant,
            bunker,
            None,
            &mut FrameEffects::default()
        )
        .unwrap()
    );
    // Full reinforcements load through CargoClass::AddPassenger 0x4733A0,
    // which leaves +0x11C NULL.
    let _ =
        sim.techno_limbo_with_context(reinforcement, crate::sim::world::UninitContext::new(&rules));
    assert!(crate::sim::passenger::add_cargo_passenger_chain(
        &mut sim.substrate.entities,
        transport,
        &[(reinforcement, 1.0)],
    ));
    sim.substrate
        .entities
        .get_mut(reinforcement)
        .unwrap()
        .passenger_role_mut_for_test()
        .set_inside_transport(transport, false);
    let map = install_event_ingress_map(
        &mut sim,
        &rules,
        "[Waypoints]\n15=50075\n[Triggers]\nSHIFT=Americans,<none>,Shift,0,1,1,1,0\n\
         [Events]\nSHIFT=1,8,0,0\n[Actions]\nSHIFT=1,128,0,478,0,0,0,0,P\n",
    );
    sim.session.install_waypoints(&map.waypoints);
    let source = trigger_type_index(&sim, "SHIFT");
    let action = sim.trigger_runtime.tables().trigger_types[source].actions[0].clone();
    assert!(sim.apply_live_trigger_action(
        &action,
        TriggerActionContext {
            live_index: None,
            input: TagEventInput::default(),
            incoming_house: Some(owner)
        },
        &mut Vec::new(),
        &rules,
        None,
        &mut FrameEffects::default(),
    ));
    let entity = |sim: &Simulation, id| sim.substrate.entities.get(id).unwrap().clone();
    assert!(entity(&sim, occupant).chrono_warp_latch());
    assert!(sim.substrate.entities.in_limbo(occupant));
    assert!(entity(&sim, reinforcement).chrono_warp_latch());
    assert!(!entity(&sim, rider).chrono_warp_latch());
    // Reverse order: the occupant takes offset 0, the transport 1, the tank 2.
    let coord = entity(&sim, tank).chrono_warp().unwrap().destination();
    assert_eq!(
        serde_json::json!([coord.x, coord.y, coord.z]),
        third_offset["coord"]
    );
    // The warp outlasts his stay: Foot Unlimbo 0x4D7170 calls only the
    // locomotor's Unlimbo slot (LocomotionClass's empty 0x55AC20), and his
    // Teleport runs it once Foot AI reaches him again.
    assert_eq!(
        crate::sim::passenger::garrison_eject::sell_building_occupants(
            &mut sim,
            &rules,
            bunker,
            crate::sim::passenger::garrison_eject::GarrisonEjectMode::Release,
            &mut FrameEffects::default(),
        ),
        1
    );
    for _ in 0..180 {
        step(&mut sim, &rules);
    }
    let soldier = entity(&sim, occupant);
    assert!(
        !soldier.chrono_warp_latch()
            && !sim.substrate.entities.is_warped_out(occupant)
            && !soldier.is_warping_in()
    );
    assert!(soldier.position.rx().abs_diff(75) <= 2 && soldier.position.ry().abs_diff(50) <= 2);
}

/// Native line controls supply a sparse 4x4 cell table and an actor at 3,4.
/// Construct a real active Unit first, then set its declared coordinate through
/// the shared Foot owner before restricting the native cell-array rectangle.
/// Retain the loaded terrain and its matching overlay/path/bridge caches; the
/// compared marker and scan slices visit only the declared 4x4 cells.
/// A bare test constructor
/// remains in limbo, so Unit PerCell correctly refuses it before the Foot tail.
/// Cell 3,4 lies off the playfield, so the actor retreats: IsAllowedToLeaveMap
/// (`0x004DA1D0`) then admits its own Cell (`0x0073F364..0x0073F388`) and the
/// Unit's own-cell arm (`0x0073AE1B`) lets the call reach the Foot line slice.
pub(super) fn sparse_line_ingress_fixture() -> (
    Simulation,
    crate::rules::ruleset::RuleSet,
    [crate::sim::intern::InternedId; 3],
    u64,
) {
    let (mut sim, rules, _, houses) = event_ingress_fixture();
    let actor = spawn_event_ingress_unit(&mut sim, &rules, houses[0], (15, 15));
    sim.foot_set_location_marked(
        actor,
        crate::sim::components::DriveCoord {
            x: 3 * 256,
            y: 4 * 256,
            z: 0,
        },
        &rules,
        None,
    );
    sim.session.set_map_width_for_test(5);
    sim.session.set_map_height_for_test(5);
    sim.substrate
        .entities
        .mission_mut_for_test(actor)
        .unwrap()
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Retreat),
            0,
        );
    (sim, rules, houses, actor)
}

pub(super) fn event_ingress_damage(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    overlays: &crate::rules::overlay_types::OverlayTypeRegistry,
    victim: u64,
    source: u64,
    damage: i32,
    effects: &mut FrameEffects<'_>,
) {
    let warhead = sim.interner.intern("SA");
    sim.commit_direct_damage_receiver(
        rules,
        Some(overlays),
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            victim,
            damage,
            0,
            source,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
        effects,
    );
}

const MIND_CONTROL_TAG_RULES: &str = "\
[InfantryTypes]
2=TAGYURI
[TAGYURI]
Strength=100
Speed=4
SpeedType=Foot
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=TagMindControl
ImmuneToPsionics=yes
[TagMindControl]
Damage=1
ROF=200
Range=7
Speed=100
Projectile=TagPsychicControl
Warhead=TagController
[TagPsychicControl]
Inviso=yes
[Warheads]
2=TagController
[TagController]
MindControl=yes
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

const MIND_CONTROL_TAG_MAP: &str = "\
[Triggers]
ATTACKED=Country0,SOURCE,Attacked,0,1,1,1,0
SOURCE=Country0,<none>,Source,0,1,1,1,0
[Tags]
TAG=2,Attacked,ATTACKED
[Events]
ATTACKED=1,6,0,0
SOURCE=1,44,0,0
[Actions]
ATTACKED=1,28,0,6,0,0,0,0,A
SOURCE=1,28,0,44,0,0,0,0,A
";

fn mind_control_tag_projectile(
    sim: &mut Simulation,
    source: u64,
    target: u64,
) -> crate::sim::projectile::ProjectileDetonation {
    let projectile_id = sim.substrate.allocate_stable_id();
    let payload = ProjectilePayload::new(
        1,
        sim.interner.intern("TagController"),
        Some(sim.interner.intern("TagPsychicControl")),
        false,
    );
    let impact = ProjectileCoord::new(15 * 256 + 128, 15 * 256 + 128, 0);
    sim.admit_projectile(
        projectile_id,
        ProjectileSpawn {
            native_unique_id: 0,
            line_trail: None,
            flat: false,
            source_id: source,
            origin: ProjectileCoord::new(17 * 256 + 128, 15 * 256 + 128, 0),
            target: ProjectileTarget::Entity(target),
            initial_target_position: impact,
            payload,
            speed_leptons_per_frame: 100,
            velocity: crate::sim::projectile::ProjectileVelocity::new(0, 0, 0),
            trajectory: crate::sim::projectile::ProjectileTrajectory::Straight,
            guidance: None,
            visual: crate::sim::projectile::ProjectileVisualState::new(0, 0, 0),
            arm_frames: 0,
            fuse_frames: None,
            ranged_fuse: false,
            tracks_target: false,
            target_expiry: TargetExpiryPolicy::Expire,
            collision: ProjectileCollisionPolicy::NONE,
        },
    );
    crate::sim::projectile::ProjectileDetonation {
        projectile_id,
        source_id: source,
        target: ProjectileTarget::Entity(target),
        impact,
        payload,
        reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
    }
}

#[test]
fn object_damage_tags_spring_before_techno_and_reread_the_source_house_index() {
    let (mut sim, rules, overlays, houses) = event_ingress_fixture();
    let victim = spawn_event_ingress_unit(&mut sim, &rules, houses[0], (15, 15));
    let source = spawn_event_ingress_unit(&mut sim, &rules, houses[0], (17, 15));
    sim.substrate
        .entities
        .health_mut_for_test(victim)
        .unwrap()
        .set_for_test(80);
    install_event_ingress_map(
        &mut sim,
        &rules,
        "[Triggers]\nDAMAGE=Country0,SOURCE,Damage,0,1,1,1,0\nSOURCE=Country0,<none>,Source,0,1,1,1,0\n\
         [Tags]\nTAG=2,Damage,DAMAGE\n\
         [Events]\nDAMAGE=1,6,0,0\nSOURCE=1,44,0,1\n\
         [Actions]\nDAMAGE=2,14,0,7,0,0,0,0,A,28,0,6,0,0,0,0,A\nSOURCE=1,28,0,44,0,0,0,0,A\n",
    );
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        victim,
        Some("TAG"),
    );
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        source,
        Some("TAG"),
    );
    let tag = sim.trigger_runtime.attachments[&TagAttachment::Object(victim)];
    event_ingress_damage(
        &mut sim,
        &rules,
        &overlays,
        victim,
        source,
        1,
        &mut FrameEffects::default(),
    );
    assert_eq!(sim.substrate.entities.health(victim).unwrap().current(), 79);
    assert_eq!(
        sim.substrate.entities.get(victim).unwrap().owner(),
        houses[1]
    );
    assert_eq!(
        sim.substrate.entities.get(source).unwrap().owner(),
        houses[1]
    );
    // Event6's Action14 changes both owners. Each Unit E0(null-killer)
    // reaches original744720's48/29 prefix before the later damage44. Ares
    // (hook 0x5F57B5) then raises 84 and 83 on the surviving object.
    let mut expected = vec![
        (tag, 6),
        (tag, 48),
        (tag, 29),
        (tag, 48),
        (tag, 29),
        (tag, 44),
    ];
    if rules.ares() {
        expected.extend([(tag, 84), (tag, 83)]);
    }
    assert_eq!(sim.trigger_runtime.dispatch_trace, expected);
    assert_eq!(sim.trigger_runtime.globals_set, BTreeSet::from([6, 44]));
    assert!(
        !sim.substrate
            .entities
            .get(victim)
            .unwrap()
            .seldom
            .ai_sell_repair
            .was_attacked_by_enemy(),
        "the Techno continuation must consume the changed, now-allied owners"
    );
}

/// Drive the production dispatch owner at a chosen native frame without
/// advancing unrelated simulation phases in focused action tests.
fn advance_trigger_frame(
    sim: &mut Simulation,
    current_frame: u32,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    waypoints: &HashMap<u32, Waypoint>,
) -> Vec<TriggerEffect> {
    sim.session.set_binary_frame_for_test(current_frame);
    sim.session.install_waypoints(waypoints);
    if sim.map.resolved_terrain.is_none()
        && sim
            .trigger_runtime
            .tables()
            .trigger_types
            .iter()
            .any(|typ| {
                typ.actions
                    .iter()
                    .any(|action| matches!(action.entry.kind, 48 | 112))
            })
    {
        // Supply native Cell storage for camera actions. Unset valid waypoints
        // retain the original(0,0) cell; no diagnostic waypoint shadow is used.
        sim.map.resolved_terrain = Some(flat_trigger_playfield_terrain(32, 32));
    }
    sim.advance_triggers(
        rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
        None,
        &mut FrameEffects::default(),
    )
}

fn flat_trigger_playfield_terrain(
    width: u16,
    height: u16,
) -> crate::map::resolved_terrain::ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(
        width,
        height,
        crate::map::resolved_terrain::test_clear_cell,
    )
}

/// One ordinary production master frame: no commands, the 67 ms tick and
/// default frame effects. With `poll_triggers` the frame polls the installed
/// triggers with the same `rules`.
fn ordinary_master_frame(
    sim: &mut Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    overlays: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    poll_triggers: bool,
) -> crate::sim::world::TickResult {
    sim.advance_master_frame(
        &[],
        rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
        overlays,
        67,
        TickLane::Ordinary,
        poll_triggers,
        &mut FrameEffects::default(),
    )
    .expect("the ordinary fixture frame completes")
    .into_tick()
}

/// A waypoint table holding only `index` at `(rx, ry)`.
fn waypoint_map(index: u32, (rx, ry): (u16, u16)) -> HashMap<u32, Waypoint> {
    HashMap::from([(index, Waypoint { index, rx, ry })])
}

fn spawn_type(sim: &mut Simulation, type_id: &str) -> u64 {
    let sid = sim.substrate.allocate_stable_id();
    let owner_id = sim.interner.intern("Neutral");
    let type_id_interned = sim.interner.intern(type_id);
    let pair = GameEntity::new_at_frame_zero_for_test(
        sid,
        0,
        0,
        0,
        0,
        owner_id,
        crate::sim::combat::Health::new(100),
        type_id_interned,
        EntityCategory::Unit,
        0,
        5,
        false,
    );
    sim.substrate.entities.insert_pair(pair);
    sid
}

#[test]
fn destroyed_house_predicates_match_original_independent_signed_counters() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::house_state::HouseState;

    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_destroyed_house_events.json",
    ))
    .unwrap();
    let mut country_ini = String::from("[Countries]\n");
    for index in 0..8 {
        country_ini.push_str(&format!("{index}=Country{index}\n"));
    }
    for index in 0..8 {
        country_ini.push_str(&format!("[Country{index}]\n"));
    }
    let rules = RuleSet::from_ini(&IniFile::from_str(&country_ini)).unwrap();
    for case in corpus["predicate_controls"].as_array().unwrap() {
        let mut sim = Simulation::new();
        let houses: Vec<_> = (0..3)
            .map(|index| {
                let owner = sim.interner.intern(&format!("House{index}"));
                let country = sim
                    .interner
                    .intern(if index == 1 { "Country7" } else { "Country0" });
                sim.houses.register(HouseState::new(
                    owner,
                    index as i32,
                    Some(country),
                    false,
                    0,
                    10,
                ));
                let totals = &case["inputs"]["destruction_counts"][index as usize];
                sim.houses
                    .get_mut(&owner)
                    .unwrap()
                    .tracking_mut_for_test()
                    .set_for_test(
                        totals[0].as_i64().unwrap() as i32,
                        &[],
                        (
                            totals[1].as_i64().unwrap() as i32,
                            totals[2].as_i64().unwrap() as i32,
                            totals[3].as_i64().unwrap() as i32,
                        ),
                        &[],
                    );
                owner
            })
            .collect();
        sim.houses.reorder_for_test(
            &case["inputs"]["house_order"]
                .as_array()
                .unwrap()
                .iter()
                .map(|index| houses[index.as_u64().unwrap() as usize])
                .collect::<Vec<_>>(),
        );
        let map = trigger_fixture_map(&format!(
            "[Triggers]\nDESTRUCTION=Neutral,<none>,Destruction,0,1,1,1,0\n\
             [Events]\nDESTRUCTION={}\n\
             [Tags]\nDESTRUCTION_TAG=0,Destruction,DESTRUCTION\n",
            case["raw"].as_str().unwrap()
        ));
        install_map_triggers(&mut sim, &map);
        classify_map_triggers(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &mut sim.trigger_runtime,
            &rules,
        );
        let live = sim.trigger_runtime.trigger_order[0];
        let type_index = sim.trigger_runtime.trigger(live).unwrap().type_index;
        sim.trigger_runtime
            .definitions
            .retain_house(type_index, 0, Some(houses[1]));
        let timer_before = sim.trigger_runtime.trigger(live).unwrap().timer;
        let mut persistence = false;
        sim.session.set_binary_frame_for_test(123);
        let mut evaluate = |sim: &mut Simulation| {
            has_occurred(
                sim.buildup_bypass_active(),
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.power_states,
                &mut sim.trigger_runtime,
                0,
                TagEventInput {
                    kind: case["inputs"]["raised"].as_i64().unwrap() as i32,
                    ..Default::default()
                },
                case["inputs"]["incoming_house"]
                    .as_u64()
                    .map(|index| houses[index as usize]),
                &mut persistence,
                &rules,
                live,
            )
        };
        let result = if case["inputs"]["scenario_init"].as_bool().unwrap() {
            sim.with_buildup_bypass(evaluate)
        } else {
            evaluate(&mut sim)
        };
        assert_eq!(result, case["result"].as_u64().unwrap() != 0, "{case}");
        assert_eq!(
            persistence,
            case["persistence"].as_u64().unwrap() != 0,
            "{case}"
        );
        assert_eq!(
            sim.trigger_runtime.trigger(live).unwrap().timer,
            timer_before
        );
        assert_eq!(
            sim.trigger_runtime.tables().trigger_types[type_index].events[0].retained_house,
            Some(houses[1]),
            "9/11 do not replace Event+54: {case}"
        );
    }
}

#[test]
fn parsed_event_records_match_native_list_and_production_predicates() {
    #[derive(serde::Deserialize)]
    struct NativeCondition {
        kind: i32,
        value: i32,
        name: String,
        results: Vec<u8>,
    }
    #[derive(serde::Deserialize)]
    struct NativeRow {
        raw: String,
        conditions: Vec<NativeCondition>,
        frames: Vec<u32>,
    }
    let rows: Vec<NativeRow> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_event_records.json",
    ))
    .unwrap();
    for row in rows {
        let map = trigger_fixture_map(&format!(
            "[Triggers]\nEVENT=Neutral,<none>,Event,0,1,1,1,0\n\
             [Events]\nEVENT={}\n[Actions]\nEVENT=1,112,0,0,0,0,0,0,A\n\
             [Tags]\nEVENT_TAG=0,Event,EVENT\n",
            row.raw
        ));
        let conditions = map.events["EVENT"].conditions();
        assert_eq!(conditions.len(), row.conditions.len(), "{}", row.raw);
        for (rust, native) in conditions.iter().zip(&row.conditions) {
            assert_eq!(
                (
                    rust.kind,
                    rust.value,
                    rust.type_name.as_deref().unwrap_or("")
                ),
                (native.kind, native.value, native.name.as_str()),
                "{}",
                row.raw
            );
        }
        // Timer events need the live Trigger instance port. Type-count reader
        // coverage here does not certify the existing registry/count query.
        if conditions.is_empty()
            || !row.conditions.iter().all(|c| {
                matches!(c.kind, 27 | 28 | 36 | 37 | 47) && c.results.len() == row.frames.len()
            })
        {
            continue;
        }
        for (n, frame) in row.frames.iter().enumerate() {
            let mut sim = Simulation::new();
            sim.session.set_binary_frame_for_test(*frame);
            install_map_triggers(&mut sim, &map);
            classify_map_triggers(
                &sim.interner,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.houses,
                &mut sim.trigger_runtime,
                crate::rules::ruleset::RuleSet::empty_for_test(),
            );
            sim.map.resolved_terrain = Some(flat_trigger_playfield_terrain(32, 32));
            sim.trigger_runtime.globals_set.insert(7);
            sim.trigger_runtime.locals_set.insert(9);
            let result = sim
                .advance_app_frame(
                    &[],
                    crate::rules::ruleset::RuleSet::empty_for_test(),
                    67,
                    TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            assert!(result.tick.frame_committed);
            assert_eq!(
                !result.trigger_effects.is_empty(),
                row.conditions.iter().all(|c| c.results[n] != 0),
                "{} at frame {frame}",
                row.raw
            );
        }
    }
}

#[test]
fn parsed_variable_actions_match_native_reader_dispatch_and_restore() {
    #[derive(serde::Deserialize)]
    struct NativeRow {
        raw: String,
        kind: i32,
        value: i32,
        waypoint: i32,
        initial_globals: BTreeSet<u32>,
        initial_locals: BTreeSet<u32>,
        globals: BTreeSet<u32>,
        locals: BTreeSet<u32>,
    }
    let corpus: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_action_values.json",
    ))
    .unwrap();
    // The same native reader producer also owns reference/EVA/input controls.
    // Select the legacy numeric family before deserializing its required fields.
    let rows: Vec<NativeRow> = corpus
        .into_iter()
        .filter(|row| row.get("case_kind").is_none())
        .map(|row| serde_json::from_value(row).unwrap())
        .collect();
    assert_eq!(rows.len(), 61);
    for row in rows {
        let map = trigger_fixture_map(&format!(
            "[Triggers]\nVARIABLE=Neutral,<none>,Variable,0,1,1,1,0\n\
             [Events]\nVARIABLE=1,47,0,0\n[Actions]\nVARIABLE=1,{}\n\
             [Tags]\nVARIABLE_TAG=0,Variable,VARIABLE\n",
            row.raw
        ));
        let entry = &map.actions["VARIABLE"].entries()[0];
        assert_eq!(entry.kind, row.kind, "{}", row.raw);
        assert_eq!(entry.literal_value(), Some(row.value), "{}", row.raw);
        assert_eq!(
            entry.waypoint_index.map_or(-1, |value| value as i32),
            row.waypoint,
            "{}",
            row.raw
        );
        let mut original = Simulation::new();
        install_map_triggers(&mut original, &map);
        classify_map_triggers(
            &original.interner,
            &original.session,
            &mut original.scenario_rng,
            &mut original.houses,
            &mut original.trigger_runtime,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );
        original.trigger_runtime.globals_set = row.initial_globals;
        original.trigger_runtime.locals_set = row.initial_locals;
        let bytes = GameSnapshot::save(&original, 0, 0, "trigger_values", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        for sim in [&mut original, &mut restored] {
            let before_rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
            let frame = ordinary_master_frame(sim, None, None, true);
            assert!(frame.frame_committed);
            assert_eq!(sim.trigger_runtime.globals_set, row.globals, "{}", row.raw);
            assert_eq!(sim.trigger_runtime.locals_set, row.locals, "{}", row.raw);
            assert_eq!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                before_rng,
                "the poll and the variable action draw no RNG"
            );
        }
        assert_eq!(
            original.trigger_runtime, restored.trigger_runtime,
            "{}",
            row.raw
        );
    }
}

#[test]
fn parsed_map_trigger_flags_gate_production_frames_and_survive_restore() {
    // Use actual map text, not hand-built MapTrigger booleans. The enabled
    // and difficulty expectations are established by trigger_type_flags.json.
    let map = trigger_fixture_map(
        "[Triggers]\n\
         ACTIVE=Neutral,<none>,Active,0,1,1,1,0\n\
         DISABLED=Neutral,<none>,Disabled,1,1,1,1,0\n\
         NO_MEDIUM=Neutral,<none>,Other difficulty,0,1,0,1,0\n\
         MISSING=Neutral,<none>,Missing flags\n\
         SHIFTED=Neutral,<none>,Empty token,,0,0,-2,0,0\n\
         [Events]\n\
         ACTIVE=1,47,0,0\nDISABLED=1,47,0,0\nNO_MEDIUM=1,47,0,0\n\
         MISSING=1,47,0,0\nSHIFTED=1,47,0,0\n\
         [Actions]\n\
         ACTIVE=1,112,0,0,0,0,0,0,A\n\
         DISABLED=1,112,0,0,0,0,0,0,B\n\
         NO_MEDIUM=1,112,0,0,0,0,0,0,C\n\
         MISSING=1,112,0,0,0,0,0,0,D\n\
         SHIFTED=1,112,0,0,0,0,0,0,E\n\
         [Tags]\n\
         ACTIVE_TAG=0,Active,ACTIVE\nDISABLED_TAG=0,Disabled,DISABLED\n\
         NO_MEDIUM_TAG=0,Other difficulty,NO_MEDIUM\n\
         MISSING_TAG=0,Missing flags,MISSING\nSHIFTED_TAG=0,Empty token,SHIFTED\n",
    );
    let mut original = Simulation::new();
    install_map_triggers(&mut original, &map);
    original.map.resolved_terrain = Some(flat_trigger_playfield_terrain(32, 32));
    // Classify before saving.
    classify_map_triggers(
        &original.interner,
        &original.session,
        &mut original.scenario_rng,
        &mut original.houses,
        &mut original.trigger_runtime,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    // TriggerTypes are allocated in [Triggers] key order.
    assert!(
        original
            .trigger_runtime
            .tables()
            .trigger_types
            .iter()
            .filter(|t| !t.enabled || !t.admits_difficulty(1))
            .map(|t| t.id.as_str())
            .eq(["DISABLED", "NO_MEDIUM", "MISSING"])
    );
    let bytes = GameSnapshot::save(&original, 0, 0, "trigger_flags", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    for sim in [&mut original, &mut restored] {
        // Terrain is a resource-derived authority restored separately from
        // GameSnapshot. Supply the same canonical fixture to both candidates.
        sim.map.resolved_terrain = Some(flat_trigger_playfield_terrain(32, 32));
        let frame = sim
            .advance_app_frame(
                &[],
                crate::rules::ruleset::RuleSet::empty_for_test(),
                67,
                TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("production frame completes");
        assert!(frame.tick.frame_committed);
        assert_eq!(
            frame.trigger_effects,
            vec![
                TriggerEffect::CameraAtCoord {
                    coord: [128, 128, 0],
                    velocity: None
                },
                TriggerEffect::CameraAtCoord {
                    coord: [128, 128, 0],
                    velocity: None
                },
            ]
        );
    }
    assert_eq!(original.trigger_runtime, restored.trigger_runtime);
}

const ACTION40_GROWN: [i32; 4] = [2, 2, 76, 48];

#[test]
fn master_frame_save_load_continues_trigger_projectile_and_delete_state() {
    let map = trigger_fixture_map(
        "[Triggers]\nTRIG_A=Neutral,<none>,Set Global,0,1,1,1,0\n\
         [Events]\nTRIG_A=1,47,0,0\n[Actions]\nTRIG_A=1,28,0,13,0,0,0,0,A\n\
         [Tags]\nTRIG_A_TAG=0,Set Global,TRIG_A\n",
    );
    let mut original = Simulation::new();
    original.hash_state_every(std::num::NonZeroU64::MIN);
    install_map_triggers(&mut original, &map);
    classify_map_triggers(
        &original.interner,
        &original.session,
        &mut original.scenario_rng,
        &mut original.houses,
        &mut original.trigger_runtime,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    ordinary_master_frame(&mut original, None, None, true);
    assert!(original.trigger_runtime.globals_set.contains(&13));

    let projectile_id = original.substrate.allocate_stable_id();
    original.admit_projectile(
        projectile_id,
        ProjectileSpawn {
            native_unique_id: 0,
            line_trail: None,
            flat: false,
            source_id: crate::sim::combat::RAD_NO_ATTACKER,
            origin: ProjectileCoord::new(0, 0, 0),
            target: ProjectileTarget::Cell { rx: 4, ry: 0 },
            initial_target_position: ProjectileCoord::new(1024, 0, 0),
            payload: ProjectilePayload::new(
                40,
                crate::sim::intern::InternedId::from_index(0),
                None,
                false,
            ),
            speed_leptons_per_frame: 64,
            velocity: crate::sim::projectile::ProjectileVelocity::new(64, 0, 0),
            trajectory: crate::sim::projectile::ProjectileTrajectory::Straight,
            guidance: None,
            visual: crate::sim::projectile::ProjectileVisualState::new(0, 0, 0),
            arm_frames: 0,
            fuse_frames: None,
            ranged_fuse: false,
            tracks_target: false,
            target_expiry: TargetExpiryPolicy::Expire,
            collision: ProjectileCollisionPolicy::NONE,
        },
    );
    let deleted_id = spawn_type(&mut original, "GAPOWR");
    original.uninit(deleted_id);
    assert_eq!(original.projectiles.len(), 1);
    assert!(
        original
            .substrate
            .pending_delete
            .contains_object(&deleted_id)
    );

    // Native in-scenario load restarts Scenario RNG from Seed0. Continue both
    // branches from that cursor while testing unrelated trigger/lifecycle state.
    original.scenario_rng = crate::sim::rng::SimRng::new(0);
    let hash_before_save = original.state_hash();
    let bytes = GameSnapshot::save(&original, 0, 0, "test_map", 0);
    let mut restored = GameSnapshot::load(&bytes).expect("snapshot loads").sim;
    restored
        .restore_after_snapshot_load()
        .expect("snapshot references and Logic membership restore");
    assert_eq!(restored.state_hash(), hash_before_save);
    assert!(restored.trigger_runtime.globals_set.contains(&13));
    assert_eq!(restored.projectiles.len(), 1);
    assert!(
        restored
            .substrate
            .pending_delete
            .contains_object(&deleted_id)
    );

    let original_tick = ordinary_master_frame(&mut original, None, None, true);
    let mut replay_log = ReplayLog::new(ReplayHeader {
        pixel_conversion_bounds: Default::default(),
        version: 1,
        tick_hz: 15,
        seed: original.session.seed(),
        map_name: original.session.map_name().to_owned(),
        rules_hash: 0,
    });
    replay_log.record_tick(original_tick.tick, Vec::new(), original_tick.state_hash);
    let restored_tick = ordinary_master_frame(&mut restored, None, None, true);

    assert!(original_tick.frame_committed);
    assert!(restored_tick.frame_committed);
    assert_eq!(original.state_hash(), restored.state_hash());
    assert_eq!(original.projectiles.len(), 1);
    assert!(original.substrate.pending_delete.is_empty());

    let mut replayed = GameSnapshot::load(&bytes).expect("snapshot reloads").sim;
    replayed
        .restore_after_snapshot_load()
        .expect("replay snapshot references and Logic membership restore");
    assert_eq!(
        ReplayRunner::run_fixture_master_frame(
            &mut replayed,
            &replay_log,
            None,
            None,
            None,
            67,
            true,
        ),
        vec![original_tick.state_hash],
    );
}

#[test]
fn trigger_runtime_latches_participate_in_state_hash() {
    let mut sim = Simulation::new();
    let before = sim.state_hash();

    sim.trigger_runtime.globals_set.insert(13);

    assert_ne!(sim.state_hash(), before);
}

/// Exercise the existing action dispatcher with the production TAction reader.
/// The original Read6DD5B0 puts a type2 token3 reference at +50; token2 is
/// metadata, even when a TriggerType named "2" happens to exist.
fn dispatch_typed_trigger_reference(kind: i32, target_enabled: bool) -> Simulation {
    let disabled = u8::from(!target_enabled);
    let map = trigger_fixture_map(&format!(
        "[Triggers]\nSOURCE=Neutral,<none>,Source,0,1,1,1,0\n\
         0DD8E18C=Neutral,<none>,Intro,{disabled},1,1,1,0\n\
         2=Neutral,<none>,Metadata decoy,{disabled},1,1,1,0\n\
         [Actions]\nSOURCE=1,{kind},2,0DD8E18C,0,0,0,0,A\n\
         0DD8E18C=1,28,0,7,0,0,0,0,A\n2=1,28,0,8,0,0,0,0,A\n\
         [Tags]\nSOURCE_TAG=0,Source,SOURCE\n0DD8E18C_TAG=0,Intro,0DD8E18C\n\
         2_TAG=0,Metadata decoy,2\n"
    ));
    let mut sim = Simulation::new();
    install_map_triggers(&mut sim, &map);
    for tag in 0..sim.trigger_runtime.tables().tag_types.len() {
        construct_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            tag,
        );
    }
    let source = trigger_type_index(&sim, "SOURCE");
    let action = sim.trigger_runtime.tables().trigger_types[source].actions[0].clone();
    sim.apply_live_trigger_action(
        &action,
        trigger_action_context(
            &sim.interner,
            &sim.houses,
            &sim.trigger_runtime,
            source,
            None,
            TagEventInput::default(),
            crate::rules::ruleset::RuleSet::empty_for_test(),
        ),
        &mut Vec::new(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
        &mut FrameEffects::default(),
    );
    sim
}

#[test]
fn typed_trigger_reference_force_uses_operand_instead_of_metadata() {
    let sim = dispatch_typed_trigger_reference(22, true);
    assert_eq!(sim.trigger_runtime.globals_set, [7].into_iter().collect());
}

/// HouseClass::Update's Tag raise against the original block executed in
/// `tools/spatial_oracle/house_tag_raise.json`: every eighth signed frame,
/// event 8 with no object, the zero Cell, no force and no source, last Tag
/// first.
#[test]
fn house_tag_raise_matches_original_cadence_and_order() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/house_tag_raise.json",
    ))
    .unwrap();
    assert_eq!(cases.len(), 19);
    for case in cases {
        let frame = case["input"]["frame"].as_i64().unwrap() as i32;
        let count = case["input"]["tags"].as_i64().unwrap().max(0) as usize;
        let mut sim = Simulation::new();
        let house = sim.interner.intern("Americans");
        sim.trigger_runtime
            .house_tags
            .insert(house, (0..count).collect());
        sim.session.set_binary_frame_for_test(frame as u32);
        sim.raise_house_tags(
            house,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None,
            &mut FrameEffects::default(),
        );
        let expected: Vec<(usize, i32)> = case["raises"]
            .as_array()
            .unwrap()
            .iter()
            .map(|raise| {
                assert_eq!(
                    (
                        &raise["object"],
                        &raise["cell"],
                        &raise["force"],
                        &raise["source"]
                    ),
                    (
                        &serde_json::json!(0),
                        &serde_json::json!([0, 0]),
                        &serde_json::json!(0),
                        &serde_json::json!(0)
                    ),
                    "{case}"
                );
                (
                    raise["tag"].as_u64().unwrap() as usize,
                    raise["event"].as_i64().unwrap() as i32,
                )
            })
            .collect();
        assert_eq!(sim.trigger_runtime.dispatch_trace, expected, "{case}");
    }
}

const READER_MAP_PREFIX: &str = "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
    [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n";

// ALL02S puts its Chapel failure (57) and French capture (32) on House tags.
// Neither may hear event 23 when the just-consumed Engineer's empty Team dissolves.
// Their state predicates otherwise accept *any* raised kind once the owner has changed.
#[test]
fn all02_empty_team_only_notifies_logic_tags() {
    for order in [TeamTagOrder::Forward, TeamTagOrder::Reverse] {
        let (mut sim, rules, overlay, houses) = event_ingress_fixture_with_rules(
            "[BuildingTypes]\n1=CACOLO01\n[CACOLO01]\nStrength=500\nCapturable=yes\n",
        );
        let neutral = sim.interner.intern("Country2");
        sim.houses
            .get_mut(&houses[2])
            .unwrap()
            .set_country_for_test(Some(neutral));
        let building = sim
            .spawn_object("CACOLO01", "House2", 16, 16, 0, &rules)
            .unwrap();
        let b = rules
            .building_ids
            .iter()
            .position(|s| s == "CACOLO01")
            .unwrap();
        let body = format!(
            "[Triggers]\nCAP=Country7,<none>,Chapel Captured,0,1,1,1,0\nLOSE=Country2,<none>,Chapel Destroyed,0,1,1,1,0\nAM=Country0,CAP,American Captures 1st,0,1,1,1,0\nLOGIC=Country0,<none>,Any event control,0,1,1,1,0\n[Events]\nCAP=1,32,0,{b}\nLOSE=1,57,0,{b}\nAM=1,1,0,0\nLOGIC=1,8,0,0\n[Actions]\nCAP=2,12,2,LOSE,0,0,0,0,A,28,0,7,0,0,0,0,A\nLOSE=1,28,0,8,0,0,0,0,A\nAM=1,12,2,LOSE,0,0,0,0,A\nLOGIC=1,28,0,9,0,0,0,0,A\n[Tags]\nCAPTAG=0,Capture,AM\nLOSETAG=0,Destroyed,LOSE\nLOGICTAG=0,Control,LOGIC\n"
        );
        install_event_ingress_map(&mut sim, &rules, &body);
        attach_object_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            building,
            Some("CAPTAG"),
        );
        sim.change_owner_with_rules(
            building,
            houses[1],
            &rules,
            Some(&overlay),
            &mut FrameEffects::default(),
        );
        assert!(sim.raise_team_left_map_tags(
            order,
            &rules,
            Some(&overlay),
            &mut FrameEffects::default(),
        ));
        assert!(!sim.raise_team_left_map_tags(
            order,
            &rules,
            Some(&overlay),
            &mut FrameEffects::default(),
        ));
        assert!(
            global_variables(&sim.trigger_runtime)[9],
            "the registered Logic Tag must receive the broadcast"
        );
        assert!(
            !global_variables(&sim.trigger_runtime)[8],
            "event 23 wrongly reached the Chapel's House-only lose Tag"
        );
        assert!(
            !global_variables(&sim.trigger_runtime)[7],
            "event 23 wrongly reached the House/object capture Tag"
        );
        sim.session.set_binary_frame_for_test(8);
        for house in houses {
            sim.raise_house_tags(house, &rules, Some(&overlay), &mut FrameEffects::default());
        }
        assert!(
            global_variables(&sim.trigger_runtime)[7],
            "French capture guard must delete lose on the real House poll"
        );
        assert!(
            !global_variables(&sim.trigger_runtime)[8],
            "capturing the living Chapel must not lose"
        );
    }
}

#[test]
fn fullscreen_mission_movies_hold_the_spring_and_its_callers_in_the_same_frame() {
    use crate::sim::runtime::SimRuntime;

    let map = trigger_fixture_map(
        "[VariableNames]\n9=Ready,1\n\
         [Triggers]\nOUTER=Neutral,<none>,Outer,0,1,1,1,0\n\
         MOVIES=Neutral,<none>,Movies,0,1,1,1,0\n\
         FOLLOW=Neutral,<none>,Follow,1,1,1,1,0\n\
         BLOCK=Neutral,<none>,Block,0,1,1,1,0\n\
         [Tags]\nTOP=0,Outer,OUTER\nCLIPS=0,Movies,MOVIES\n\
         AFTER=0,Follow,FOLLOW\nSTOP=0,Block,BLOCK\n\
         [Events]\nOUTER=1,36,0,9\nMOVIES=1,47,0,9999\nFOLLOW=1,36,0,9\nBLOCK=1,36,0,9\n\
         [Actions]\nOUTER=3,28,0,1,0,0,0,0,A,22,2,MOVIES,0,0,0,0,A,28,0,4,0,0,0,0,A\n\
         MOVIES=6,10,0,5,0,0,0,0,A,53,2,FOLLOW,0,0,0,0,A,54,2,BLOCK,0,0,0,0,A,\
         28,0,2,0,0,0,0,A,10,0,9,0,0,0,0,A,28,0,3,0,0,0,0,A\n\
         FOLLOW=1,28,0,5,0,0,0,0,A\nBLOCK=1,28,0,6,0,0,0,0,A\n",
    );
    let mut sim = Simulation::new();
    install_map_triggers(&mut sim, &map);
    sim.classify_map_triggers(crate::rules::ruleset::RuleSet::empty_for_test());
    let mut headless = SimRuntime::from_simulation(sim.clone());
    let mut client = SimRuntime::from_simulation(sim);
    let mut effects = FrameEffects::default().with_trigger_movie_hold(true);
    let before = client.simulation.session().binary_frame();

    let prefix = client
        .advance_frame(&[], 67, TickLane::Ordinary, &mut effects)
        .unwrap();
    assert!(prefix.trigger_movie_waiting);
    // The display can disappear with this movie still on screen. Recovery
    // finishes even the second clip's suffix before writing a normal save.
    let mut recovery = SimRuntime::from_simulation(client.simulation.clone());
    recovery.finish_trigger_movie_for_recovery().unwrap();
    recovery.finish_trigger_movie_for_recovery().unwrap();
    let bytes = GameSnapshot::save_validated(&recovery.simulation, 0, 0, "Movie recovery", 0);
    let saved = GameSnapshot::load(&bytes).unwrap();
    assert_eq!(saved.sim.session().binary_frame(), before.wrapping_add(1));
    assert_eq!(
        saved.sim.trigger_runtime.globals_set,
        BTreeSet::from([1, 2, 3, 4, 5])
    );
    assert_eq!(
        prefix.trigger_effects,
        [TriggerEffect::FullscreenMovie { index: 5 }]
    );
    assert_eq!(
        client.simulation.trigger_runtime.globals_set,
        BTreeSet::from([1])
    );
    assert_eq!(client.simulation.session().binary_frame(), before);
    assert!(!prefix.tick.frame_committed);
    assert!(
        client
            .advance_frame(&[], 67, TickLane::Ordinary, &mut effects)
            .is_err()
    );

    let second = client.resume_after_trigger_movie(&mut effects).unwrap();
    assert!(second.trigger_movie_waiting);
    assert_eq!(
        second.trigger_effects,
        [TriggerEffect::FullscreenMovie { index: 9 }]
    );
    assert_eq!(
        client.simulation.trigger_runtime.globals_set,
        BTreeSet::from([1, 2])
    );
    assert_eq!(client.simulation.session().binary_frame(), before);

    let suffix = client.resume_after_trigger_movie(&mut effects).unwrap();
    assert!(!suffix.trigger_movie_waiting);
    assert!(suffix.tick.frame_committed);
    assert_eq!(
        client.simulation.session().binary_frame(),
        before.wrapping_add(1)
    );
    assert_eq!(
        client.simulation.trigger_runtime.globals_set,
        BTreeSet::from([1, 2, 3, 4, 5])
    );
    assert!(client.resume_after_trigger_movie(&mut effects).is_err());
    headless
        .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
        .unwrap();
    assert_eq!(
        client.simulation.state_hash(),
        headless.simulation.state_hash()
    );
}

#[test]
fn fullscreen_mission_movies_resume_superweapon_orders_and_pending_deletion() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::runtime::{SimResources, SimRuntime};
    use crate::sim::world::LifecycleTestEvent;

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, _, houses) = event_ingress_fixture_with_rules(
        "[SuperWeaponTypes]\n0=Power\n[Power]\nType=Battery\nIsPowered=no\nRechargeTime=10\n\
         [BuildingTypes]\n1=SUPPLIER\n[SUPPLIER]\nStrength=100\nSight=0\nSuperWeapon=Power\n",
    );
    let owner = houses[1];
    sim.session.set_current_house_for_test(Some(owner));
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_player_control_for_test(true);
    crate::sim::superweapon::construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        sim.session.binary_frame(),
        &rules,
        owner,
        false,
    );
    let provider = sim
        .spawn_object("SUPPLIER", "House1", 15, 15, 0, &rules)
        .unwrap();
    let enemy = sim
        .spawn_object("TAGUNIT", "House0", 17, 15, 0, &rules)
        .unwrap();
    let map = install_event_ingress_map(
        &mut sim,
        &rules,
        "[Waypoints]\n0=15017\n\
         [Triggers]\nON=Country7,<none>,Activate,0,1,1,1,0\nOFF=Country7,<none>,Deactivate,0,1,1,1,0\nSEEN=Country0,<none>,Discovered,0,1,1,1,0\n\
         [Tags]\nON_TAG=0,On,ON\nOFF_TAG=0,Off,OFF\nSEEN_TAG=0,Seen,SEEN\n\
         [Events]\nON=1,75,0,0\nOFF=1,76,0,0\nSEEN=1,4,0,0\n\
         [Actions]\nON=2,10,0,5,0,0,0,0,A,17,0,0,0,0,0,0,A\n\
         OFF=2,10,0,9,0,0,0,0,A,28,0,2,0,0,0,0,A\n\
         SEEN=1,28,0,1,0,0,0,0,A\n",
    );
    sim.install_waypoints(&map.waypoints);
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        enemy,
        Some("SEEN_TAG"),
    );
    let battery = sim.interner.get("Power").unwrap();
    let power = sim.super_weapons.instance_mut(&owner, &battery).unwrap();
    power.set_is_active_for_test(true);
    power.set_is_ready_for_test(true);
    power.set_charge_drain_state_for_test(1);
    let order = CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::LaunchSuperWeapon {
            sw_type_id: battery,
            target_rx: 15,
            target_ry: 15,
        },
    );
    let mut runtime = SimRuntime {
        simulation: sim,
        resources: std::sync::Arc::new(SimResources::new(rules)),
    };
    let mut effects = FrameEffects::empty().with_trigger_movie_hold(true);
    let before = runtime.simulation.session().binary_frame();
    let activation = runtime
        .advance_frame(&[order], 67, TickLane::Ordinary, &mut effects)
        .unwrap();
    assert!(
        activation.trigger_movie_waiting,
        "the player's order opens the activation movie"
    );
    assert_eq!(runtime.simulation.session().binary_frame(), before);
    assert!(!runtime.simulation.global_variables()[1]);
    let activated = runtime.resume_after_trigger_movie(&mut effects).unwrap();
    assert!(activated.tick.frame_committed);
    assert!(
        runtime.simulation.global_variables()[1],
        "reveal delivers the enemy's discovery tag before commit"
    );

    runtime
        .simulation
        .uninit_with_rules(provider, &runtime.resources.rules);
    // Isolate the destructor's own grant recheck from the earlier House
    // update. Its battery is still draining when the delete ticket is taken.
    runtime
        .simulation
        .houses
        .get_mut(&owner)
        .unwrap()
        .take_tech_recheck();
    let power = runtime
        .simulation
        .super_weapons
        .instance_mut(&owner, &battery)
        .unwrap();
    assert_eq!(power.charge_drain_state(), 2);
    power.set_charge_duration_for_test(900);
    runtime.simulation.clear_lifecycle_test_events_for_test();
    let before = runtime.simulation.session().binary_frame();
    let tick = runtime.simulation.session().tick();
    let loss = runtime
        .advance_frame(&[], 67, TickLane::Ordinary, &mut effects)
        .unwrap();
    assert!(
        loss.trigger_movie_waiting,
        "the supplier destructor opens the deactivation movie"
    );
    assert_eq!(
        runtime.simulation.session().binary_frame(),
        before.wrapping_add(1)
    );
    assert_eq!(runtime.simulation.session().tick(), tick);
    assert!(!runtime.simulation.global_variables()[2]);
    let deleted = runtime.resume_after_trigger_movie(&mut effects).unwrap();
    assert!(deleted.tick.frame_committed);
    assert!(runtime.simulation.global_variables()[2]);
    assert_eq!(
        runtime.simulation.session().binary_frame(),
        before.wrapping_add(1)
    );
    assert_eq!(runtime.simulation.session().tick(), tick + 1);
    assert_eq!(
        runtime
            .simulation
            .lifecycle_test_events_for_test()
            .iter()
            .filter(|e| matches!(e, LifecycleTestEvent::PendingDeleteDrainStarted))
            .count(),
        1
    );
}

#[test]
fn poll_skips_unexpired_timer_logic_tags_and_dispatches_expired_once() {
    let (mut sim, rules, overlay, _) = event_ingress_fixture();
    sim.session.set_binary_frame_for_test(0);
    install_event_ingress_map(
        &mut sim,
        &rules,
        "[Triggers]\nTIMER=Country0,<none>,Timer,0,1,1,1,0\n\
         [Events]\nTIMER=1,13,0,8\n\
         [Actions]\nTIMER=1,28,0,42,0,0,0,0,A\n\
         [Tags]\nTIMER_TAG=0,Timer,TIMER\n",
    );
    assert_eq!(sim.trigger_runtime.logic_tags.len(), 1);
    let due = 8 * LOGICAL_FRAMES_PER_SECOND as u32;
    sim.session.set_binary_frame_for_test(due - 1);
    sim.trigger_runtime.clear_poll_dispatch_calls_for_test();
    sim.advance_triggers(&rules, Some(&overlay), &mut FrameEffects::default());
    assert_eq!(sim.trigger_runtime.poll_dispatch_calls_for_test(), 0);
    assert!(!global_variables(&sim.trigger_runtime)[42]);

    sim.session.set_binary_frame_for_test(due);
    sim.trigger_runtime.clear_poll_dispatch_calls_for_test();
    sim.advance_triggers(&rules, Some(&overlay), &mut FrameEffects::default());
    assert_eq!(sim.trigger_runtime.poll_dispatch_calls_for_test(), 1);
    assert!(global_variables(&sim.trigger_runtime)[42]);
}

#[test]
fn poll_dispatches_a_non_timer_logic_tag_only_once() {
    let (mut sim, rules, overlay, _) = event_ingress_fixture();
    install_event_ingress_map(
        &mut sim,
        &rules,
        "[Triggers]\nGATED=Country0,<none>,Gated,0,1,1,1,0\n\
         [Events]\nGATED=1,23,0,0\n\
         [Actions]\nGATED=1,28,0,41,0,0,0,0,A\n\
         [Tags]\nGATED_TAG=0,Gated,GATED\n",
    );
    assert_eq!(sim.trigger_runtime.logic_tags.len(), 1);
    sim.trigger_runtime.clear_poll_dispatch_calls_for_test();
    sim.advance_triggers(&rules, Some(&overlay), &mut FrameEffects::default());
    assert_eq!(sim.trigger_runtime.poll_dispatch_calls_for_test(), 1);
    assert!(!global_variables(&sim.trigger_runtime)[41]);
}

#[test]
fn poll_rechecks_a_condition_when_a_later_event_shares_its_completion_bit() {
    // The short linked trigger is visited first. In the long one the reader
    // prepends conditions. The first check fails, then the crate event at
    // index 32 latches bit zero. The next poll can fire this frame.
    let map = format!(
        "[Triggers]\nLONG=Country0,SHORT,Long,0,1,1,1,0\n\
         SHORT=Country0,<none>,Short,0,1,1,1,0\n\
         [Events]\nSHORT=1,23,0,0\nLONG=33,50,0,0,{}23,0,0\n\
         [Actions]\nLONG=1,28,0,42,0,0,0,0,A\n\
         [Tags]\nTAG=2,Long,LONG\n",
        "13,0,0,".repeat(31)
    );
    for traced in [true, false] {
        let (mut sim, rules, overlay, _) = event_ingress_fixture();
        sim.session.set_binary_frame_for_test(0);
        install_event_ingress_map(&mut sim, &rules, &map);
        sim.record_trigger_springs(traced);
        sim.trigger_runtime.mark_crate_pickup_event();
        sim.advance_triggers(&rules, Some(&overlay), &mut FrameEffects::default());
        assert!(
            global_variables(&sim.trigger_runtime)[42],
            "traced={traced}"
        );
    }
}

#[test]
fn poll_forwards_the_last_matching_house_after_a_crate_pickup() {
    for traced in [true, false] {
        let (mut sim, rules, overlay, houses) = event_ingress_fixture();
        install_event_ingress_map(
            &mut sim,
            &rules,
            "[Triggers]\nT=Country0,<none>,Crate,0,1,1,1,0\n\
             [Events]\nT=3,23,0,0,50,0,0,8,0,0\n\
             [Tags]\nTAG=0,Crate,T\n",
        );
        // Restored events can carry houses even on conditions that never
        // set one during play. Only the first poll matches the crate.
        let typ = trigger_type_index(&sim, "T");
        let live = sim.trigger_runtime.trigger_order[0];
        for (ordinal, house) in [houses[0], houses[1]].into_iter().enumerate() {
            sim.trigger_runtime
                .set_event_retained_house_for_test(typ, ordinal, Some(house));
        }
        sim.record_trigger_springs(traced);
        sim.trigger_runtime.mark_crate_pickup_event();
        sim.advance_triggers(&rules, Some(&overlay), &mut FrameEffects::default());
        assert_eq!(
            sim.trigger_runtime.trigger(live).unwrap().retained_house,
            Some(houses[0]),
            "traced={traced}"
        );
    }
}

#[test]
fn poll_preserves_random_timer_resets_without_a_spring() {
    for traced in [true, false] {
        let (mut sim, rules, overlay, _) =
            event_ingress_fixture_with_rules("[BuildingTypes]\n0=POWR\n[POWR]\nStrength=1000\n");
        sim.session.set_binary_frame_for_test(0);
        // No power plant makes event 57 persist. Each reset draws for 51,
        // then 13 leaves the shared timer due. With no attachments this
        // repeat-on-all tag never fires, so both polls must reset the timer.
        install_event_ingress_map(
            &mut sim,
            &rules,
            "[Triggers]\nT=Country0,<none>,Timer,0,1,1,1,0\n\
             [Events]\nT=3,13,0,0,51,0,2,57,0,0\n\
             [Actions]\nT=1,28,0,42,0,0,0,0,A\n\
             [Tags]\nTAG=1,Timer,T\n",
        );
        sim.record_trigger_springs(traced);
        let mut expected = sim.scenario_rng.clone();
        for _ in 0..2 {
            expected.next_range_i32_inclusive(0, 2);
        }
        sim.advance_triggers(&rules, Some(&overlay), &mut FrameEffects::default());
        assert!(!global_variables(&sim.trigger_runtime)[42]);
        assert!(
            sim.scenario_rng.logical_state() == expected.logical_state(),
            "traced={traced}"
        );
    }
}

#[test]
fn trigger_trace_names_repeated_houses_by_stored_name() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::house_state::HouseState;
    use crate::sim::trigger_runtime::trace::TriggerTraceEvent;

    let mut sim = Simulation::with_seed(3);
    let duplicate = sim.interner.intern("\0HOUSE:1:GDI");
    let mut house = HouseState::new(duplicate, 0, None, false, 1000, 10);
    house.initialize_scenario_name("GDI");
    sim.houses.register(house);
    sim.trigger_runtime.house_tags.insert(duplicate, Vec::new());
    sim.record_trigger_springs(true);
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    sim.raise_house_tags(duplicate, &rules, None, &mut FrameEffects::default());
    let (_, events) = sim.take_trigger_trace();
    let init_houses = events
        .iter()
        .find_map(|event| match event {
            TriggerTraceEvent::Init { houses, .. } => Some(houses),
            _ => None,
        })
        .unwrap();
    assert_eq!(init_houses, &vec![("GDI".to_owned(), Vec::new())]);
    let raised: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            TriggerTraceEvent::HouseRaise { house, .. } => Some(house.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(raised, ["GDI", "GDI"]);
    let encoded = serde_json::to_string(&events).unwrap();
    assert!(!encoded.contains("HOUSE:") && !encoded.contains("\\u0000"));
}
