//! UnitReadINI743270/743664 links FOLLOWS by the Unit array; Unit7463A0
//! changes the linked peer's House before its own inherited owner callback.

use super::{FrameEffects, Simulation, TickLane, UninitContext};
use crate::map::map_file::MapFile;
use crate::rules::ini_parser::IniFile;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::NavTargetRef;
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionType;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::object_has_trigger_tag;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_house_ownership::house_by_trigger_selector;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;

fn arena(rules: &RuleSet) -> Simulation {
    let tank = rules.object("MTNK").unwrap();
    assert!(
        !tank.is_train && !tank.accelerates,
        "selected stock MTNK route"
    );
    let mut sim = Simulation::with_seed(0x7463_A0);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    // Clear ground, Houses and non-short-game policy are scene priors. Units,
    // FOLLOWS, object Tag and Event13/Action14 all use production readers.
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    sim.session.game_options_mut_for_test().short_game = false;
    for (index, name) in ["Americans", "Russians"].into_iter().enumerate() {
        let house = sim.interner.intern(name);
        sim.houses.register(HouseState::new(
            house,
            index as u8,
            Some(house),
            index == 0,
            0,
            10,
        ));
    }
    let current = sim.interner.get("Americans").unwrap();
    sim.session.set_current_house_for_test(Some(current));
    sim
}

fn map(body: &str) -> MapFile {
    let text = format!(
        "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
         [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
         [Basic]\nNewINIFormat=4\n{body}"
    );
    MapFile::from_bytes(text.as_bytes()).unwrap()
}

fn at_x(sim: &Simulation, x: u16) -> u64 {
    sim.entities()
        .values()
        .find(|entity| entity.position.rx() == x)
        .unwrap()
        .stable_id()
}

fn restore(sim: &Simulation, rules: &RuleSet) -> Simulation {
    let terrain = sim.resolved_terrain().unwrap().clone();
    let terrain_speed = sim.terrain_speed_config().clone();
    let bytes = GameSnapshot::save(sim, 0, rules.simulation_config_hash(), "Unit FOLLOWS", 0);
    let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
    loaded.restore_after_snapshot_load().unwrap();
    rebuild_caches_after_load(
        &mut loaded.interner,
        &loaded.terrain_objects,
        &mut loaded.map.resolved_terrain,
        &loaded.map.shared_cell_dummy,
        &mut loaded.bridge_explosions,
        &mut loaded.metallic_debris,
        &mut loaded.terrain_speed_config,
        terrain,
        terrain_speed,
        rules,
    );
    loaded
        .restore_map_authority_after_snapshot_load(rules, rules.overlay_registry(), None)
        .unwrap();
    resolve_type_handles(&mut loaded.interner, &mut loaded.rule_handles, rules);
    loaded
}

#[test]
fn authored_follows_peer_changes_house_with_only_head_tagged() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let original = sim.interner.get("Russians").unwrap();
    let target = sim.interner.get("Americans").unwrap();
    let country = rules.country_index("Americans").unwrap().0;
    assert_eq!(
        house_by_trigger_selector(
            &sim.interner,
            &sim.session,
            &sim.houses,
            i32::from(country),
            rules
        ),
        Some(target)
    );
    let map = map(&format!(
        "[Units]\n\
         0=Russians,MTNK,256,8,8,0,Sleep,TRANSFER_TAG,0,-1,0,1,1,1\n\
         1=Russians,MTNK,256,10,8,0,Sleep,None,0,-1,0,-1,1,1\n\
         2=Russians,MTNK,256,28,28,0,Sleep,None,0,-1,0,-1,1,1\n\
         [Triggers]\nTRANSFER=Americans,<none>,Transfer linked units,0,1,1,1,0\n\
         [Events]\nTRANSFER=1,13,0,0\n\
         [Actions]\nTRANSFER=1,14,0,{country},0,0,0,0,A\n\
         [Tags]\nTRANSFER_TAG=0,Transfer linked units,TRANSFER\n"
    ));
    let teams = TeamAiIniRegistry::from_sources(
        &IniFile::empty(),
        &map.ini,
        RulePolicy::stock_multiplayer(),
    );
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &teams,
        None,
        None,
        None,
    );
    assert_eq!(sim.spawn_from_map(&map.entities, Some(rules)), 3);
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        rules,
    );
    let [head, peer, control] = [8, 10, 28].map(|x| at_x(&sim, x));
    assert!(object_has_trigger_tag(&sim.trigger_runtime, head));
    assert!(!object_has_trigger_tag(&sim.trigger_runtime, peer));
    for id in [head, peer] {
        assert_eq!(sim.entities().get(id).unwrap().owner(), original);
    }
    let mut sim = restore(&sim, rules);

    // TAction14's native6E0AA0 scans attached objects, while the Unit's
    // shared7463A0 callback reaches its untagged peer synchronously.
    sim.advance_triggers(
        rules,
        Some(rules.overlay_registry()),
        &mut FrameEffects::default(),
    );
    assert_eq!(sim.entities().get(head).unwrap().owner(), target);
    assert_eq!(
        sim.entities().get(peer).unwrap().owner(),
        target,
        "FOLLOWS peer transfers through the tagged head's Unit callback"
    );
    assert!(!object_has_trigger_tag(&sim.trigger_runtime, peer));
    assert_eq!(sim.entities().get(control).unwrap().owner(), original);

    // Find_Path4D3ECD has no IsTrain gate: an ordinary order must publish
    // the peer's trailing destination and queue Move through shared owners.
    // Transfer to the real current human House. A base-less computer's
    // ordinary House AI immediately queues Hunt, replacing a manual order.
    let command = CommandEnvelope::new(
        target,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: head,
            target_rx: 20,
            target_ry: 8,
        },
    );
    let mut followed = false;
    for frame in 0..90 {
        let commands = if frame == 0 {
            std::slice::from_ref(&command)
        } else {
            &[]
        };
        let output = sim
            .advance_app_frame(
                commands,
                rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        assert!(output.tick.frame_committed);
        let (follower, follower_hot) = sim.entities().get_with_hot(peer).unwrap();
        if follower.navigation.nav_com() == Some(NavTargetRef::cell(19, 8)) {
            assert_eq!(
                sim.entities().get(head).unwrap().navigation.nav_com(),
                Some(NavTargetRef::cell(20, 8))
            );
            assert!(
                follower
                    .navigation
                    .path_replay()
                    .directions()
                    .iter()
                    .any(|&d| d != u8::MAX)
            );
            // A later peer visit in this same frame may already Commence it.
            assert!(
                follower_hot.mission().queued().known() == Some(MissionType::Move)
                    || follower_hot.mission().current().known() == Some(MissionType::Move)
            );
            followed = true;
            break;
        }
    }
    assert!(
        followed,
        "ordinary Move must reach the linked peer's path continuation"
    );
}

#[test]
fn uninit_clears_incoming_unit_link_but_preserves_orphan_follower_byte_after_restore() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let map = map("[Units]\n\
         0=Americans,MTNK,256,8,8,0,Sleep,None,0,-1,0,1,1,1\n\
         1=Americans,MTNK,256,10,8,0,Sleep,None,0,-1,0,2,1,1\n\
         2=Americans,MTNK,256,12,8,0,Sleep,None,0,-1,0,-1,1,1\n\
         3=Russians,MTNK,256,28,28,0,Sleep,None,0,-1,0,-1,1,1\n");
    assert_eq!(sim.spawn_from_map(&map.entities, Some(rules)), 4);
    let [head, middle, tail] = [8, 10, 12].map(|x| at_x(&sim, x));
    assert_eq!(
        sim.entities().get(head).unwrap().unit_follower(),
        Some(middle)
    );
    assert_eq!(
        sim.entities().get(middle).unwrap().unit_follower(),
        Some(tail)
    );
    assert!(sim.entities().get(tail).unwrap().is_unit_follower());

    // UnitPointerExpired7446E0 clears its pointer after inherited forwards;
    // neither it nor the deleting destructor resets the surviving tail byte.
    sim.uninit_with_context(middle, UninitContext::new(rules));
    assert_eq!(sim.entities().get(head).unwrap().unit_follower(), None);
    assert!(sim.entities().get(tail).unwrap().is_unit_follower());
    sim.advance_app_frame(
        &[],
        rules,
        67,
        TickLane::Ordinary,
        &mut FrameEffects::default(),
    )
    .unwrap();
    assert!(
        sim.entities().get(middle).is_none(),
        "ordinary pending-delete drain"
    );

    let sim = restore(&sim, rules);
    assert_eq!(sim.entities().get(head).unwrap().unit_follower(), None);
    assert_eq!(sim.entities().get(tail).unwrap().unit_follower(), None);
    assert!(
        sim.entities().get(tail).unwrap().is_unit_follower(),
        "semantic restore must retain the byte rather than derive incoming links"
    );
}

/// A `[Units]` FOLLOWS cycle behind the ordered head: gamemd's loop at
/// 0x004D3ECD never ends; VERA routes the head alone and the frame goes on.
#[test]
fn a_follower_cycle_does_not_stop_the_frame() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let owner = sim.interner.get("Americans").unwrap();
    let map = map("[Units]\n\
         0=Americans,MTNK,256,8,8,0,Sleep,None,0,-1,0,1,1,1\n\
         1=Americans,MTNK,256,10,8,0,Sleep,None,0,-1,0,2,1,1\n\
         2=Americans,MTNK,256,12,8,0,Sleep,None,0,-1,0,1,1,1\n");
    assert_eq!(sim.spawn_from_map(&map.entities, Some(rules)), 3);
    let head = at_x(&sim, 8);
    let command = CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: head,
            target_rx: 20,
            target_ry: 8,
        },
    );
    let mut routed = false;
    for frame in 0..30 {
        let commands = if frame == 0 {
            std::slice::from_ref(&command)
        } else {
            &[]
        };
        sim.advance_app_frame(
            commands,
            rules,
            67,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
        routed |= sim.entities().get(head).unwrap().navigation.nav_com()
            == Some(NavTargetRef::cell(20, 8));
    }
    assert!(routed, "the head still takes its order");
}

#[test]
fn mind_control_requires_the_follower_chain_to_transfer() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};

    for ra2 in [false, true] {
        let mut rules = RuleSet::from_ini(&clear_ground_ini(
            "[InfantryTypes]\n0=CTRL\n[VehicleTypes]\n0=CAR\n[Warheads]\n0=Capture\n\
             [CTRL]\nStrength=120\nSpeed=4\nPrimary=Psi\nImmuneToPsionics=yes\n\
             [Psi]\nDamage=1\nRange=7\nROF=60\nProjectile=Shot\nWarhead=Capture\n\
             [Shot]\nInviso=yes\n[Capture]\nMindControl=yes\n\
             [CAR]\nStrength=300\nSpeed=5\n",
        ))
        .unwrap();
        rules.set_ra2_for_test(ra2);
        for (cycle, peer_house) in [(false, "Russians"), (true, "Russians"), (true, "Americans")] {
            let mut sim = rival_arena(&rules, 53);
            let back = if cycle { 0 } else { -1 };
            let map = map(&format!(
                "[Units]\n\
                 0=Russians,CAR,256,8,8,0,Sleep,None,0,-1,0,1,1,1\n\
                 1={peer_house},CAR,256,10,8,0,Sleep,None,0,-1,0,{back},1,1\n"
            ));
            assert_eq!(sim.spawn_from_map(&map.entities, Some(&rules)), 2);
            let head = at_x(&sim, 8);
            let peer = at_x(&sim, 10);
            let controller = sim
                .spawn_object("CTRL", "Americans", 6, 8, 0, &rules)
                .unwrap();
            let original = sim.interner.get("Russians").unwrap();
            let captor = sim.interner.get("Americans").unwrap();
            let accepted =
                sim.capture_unit(controller, head, &rules, None, &mut FrameEffects::default());
            assert_eq!(
                accepted, !cycle,
                "ra2={ra2}, cycle={cycle}, peer={peer_house}"
            );
            let manager = sim
                .entities()
                .get(controller)
                .unwrap()
                .capture_manager()
                .unwrap();
            assert_eq!(
                manager.victims().collect::<Vec<_>>(),
                if cycle { vec![] } else { vec![head] }
            );
            let target = sim.entities().get(head).unwrap();
            let follower = sim.entities().get(peer).unwrap();
            assert_eq!(
                target.seldom.mind_control.controller(),
                (!cycle).then_some(controller)
            );
            assert_eq!(target.owner(), if cycle { original } else { captor });
            let peer_owner = sim.interner.get(peer_house).unwrap();
            assert_eq!(follower.owner(), if cycle { peer_owner } else { captor });
            assert_eq!(target.unit_follower(), Some(peer));
            assert_eq!(follower.unit_follower(), cycle.then_some(head));
            assert_eq!(target.is_unit_follower(), cycle);
            assert!(follower.is_unit_follower());
            if cycle {
                sim.perma_capture(head, captor, &rules, None, &mut FrameEffects::default());
                let target = sim.entities().get(head).unwrap();
                assert!(!target.seldom.mind_control.permanent());
                assert_eq!(target.owner(), original);
            } else {
                assert!(sim.free_unit(
                    controller,
                    head,
                    &rules,
                    None,
                    &mut FrameEffects::default()
                ));
                assert_eq!(sim.entities().get(head).unwrap().owner(), original);
                assert_eq!(sim.entities().get(peer).unwrap().owner(), original);
            }
        }
    }
}
