use crate::sim::team_script_vm::passes::TeamRosterVm;
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules_for_map};
use crate::rules::rule_policy::RulePolicy;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::components::NavTargetRef;
use crate::sim::house_state::HouseState;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
use crate::sim::team_script_vm::reinforcements::create_team;
use crate::sim::trigger_runtime::install_team_ai_registry;
use crate::sim::world::mover_can_enter;

#[test]
fn retail_guard_slower_center_keeps_yuri_within_stray() {
    let Some(Fixture {
        sim, team, actors, ..
    }) = Fixture::new(true, false)
    else {
        return;
    };
    let state = &sim.team_script_vm.vm().teams[&team];
    assert_eq!(state.zone, Some(TeamTarget::Cell { x: 14, y: 10 }));
    assert_eq!(state.closest_member, Some(actors[0]));
    let yuri = sim.entities().get(actors[2]).unwrap();
    assert_eq!(yuri.mission.current().known(), Some(MissionType::Guard));
    assert_eq!(yuri.mission.queued(), MissionId::NONE);
    assert_eq!(yuri.navigation.nav_com(), None);
    // Regroup6EB870 queues Move with commence_now=0. The existing Guard
    // stays current until the later ordinary object visit promotes the queue.
    for index in [0, 1, 3] {
        let member = sim.entities().get(actors[index]).unwrap();
        assert_eq!(member.mission.current().known(), Some(MissionType::Guard));
        assert_eq!(member.mission.queued().known(), Some(MissionType::Move));
        assert_eq!(
            member.navigation.nav_com(),
            Some(NavTargetRef::cell(14, 10))
        );
    }
}

#[test]
fn retail_guard_slower_no_orders_yuri_to_the_unweighted_center() {
    let Some(Fixture {
        sim, team, actors, ..
    }) = Fixture::new(false, false)
    else {
        return;
    };
    assert_eq!(
        sim.team_script_vm.vm().teams[&team].zone,
        Some(TeamTarget::Cell { x: 13, y: 10 })
    );
    let yuri = sim.entities().get(actors[2]).unwrap();
    assert_eq!(yuri.mission.current().known(), Some(MissionType::Guard));
    assert_eq!(yuri.mission.queued().known(), Some(MissionType::Move));
    assert_eq!(yuri.navigation.nav_com(), Some(NavTargetRef::cell(13, 10)));
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_guard_slower_center_falls_back_when_infantry_cannot_enter_water() {
    let Some(Fixture {
        sim,
        rules,
        team,
        actors,
    }) = Fixture::new(true, true)
    else {
        return;
    };
    let state = &sim.team_script_vm.vm().teams[&team];
    assert_eq!(state.closest_member, Some(actors[0]));
    assert_eq!(state.zone, Some(TeamTarget::Object(actors[0])));
    assert_ne!(
        mover_can_enter(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities, &sim.substrate.slave_managers,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            sim.team_script_vm.vm(),
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            actors[0],
            (14, 10),
            InfantryEntryArgs::REPAIR,
            EntryQueryMode::CheckLocomotor,
            &rules,
        )
        .unwrap(),
        0
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_guard_slower_center_weights_an_unarmed_fast_member_once() {
    // YHVR has no Primary= and Speed=6 (15 leptons/frame). Foot4DBFD0's
    // NULL GetWeapon(0) test never passes, so it is counted once:
    // (2688 + 2752 + 2*4224 + 2*4288 + 5888) / 7 = 4050, cell 15. Weighting
    // it twice would give 34240 / 8 = 4280, cell 16.
    let Some(Fixture { sim, team, .. }) = Fixture::build(true, false, Some(("YHVR", 5888))) else {
        return;
    };
    assert_eq!(
        sim.team_script_vm.vm().teams[&team].zone,
        Some(TeamTarget::Cell { x: 15, y: 10 })
    );
}

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    team: u64,
    actors: Vec<u64>,
}

impl Fixture {
    fn new(guard_slower: bool, water: bool) -> Option<Self> {
        Self::build(guard_slower, water, None)
    }

    /// The stock Yuri team, plus `extra` (a type added to its TaskForce and
    /// the X it stands at) when given.
    fn build(guard_slower: bool, water: bool, extra: Option<(&str, i32)>) -> Option<Self> {
        let retail = retail_battle_rules_for_map("XMP03T4.MAP")?;
        let (_, assets) = retail_assets()?;
        let overlays =
            OverlayTypeRegistry::from_ini(&retail.processed_rules, Some(&retail.fixed_art));
        let rules = retail.rules;
        // Keep the stock Team/TaskForce; author Guard as the first script action
        // instead of the stock attack action, so ordinary AI reaches Regroup.
        let mut scenario = IniFile::from_str("[ScriptTypes]\n0=08A29DBC-G\n[08A29DBC-G]\n0=5,1\n");
        if !guard_slower {
            scenario.merge(&IniFile::from_str(
                "[TeamTypes]\n0=05FBBBEC-G\n[05FBBBEC-G]\nGuardSlower=no\n",
            ));
        }
        if let Some((kind, _)) = extra {
            scenario.merge(&IniFile::from_str(&format!(
                "[TaskForces]\n0=05FBBADC-G\n[05FBBADC-G]\n0=2,BRUTE\n1=1,YURI\n2=1,VIRUS\n3=1,{kind}\nGroup=-1\n"
            )));
        }
        let registry =
            TeamAiIniRegistry::load_retail(&assets, &scenario, RulePolicy::stock_multiplayer())
                .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4DBFD0);
        if water {
            crate::sim::arena_fixture::flood(&mut sim, &rules, 32, [(14, 10)]);
        }
        let owner = sim.interner.intern("YuriCountry");
        sim.houses
            .register(HouseState::new(owner, 0, None, false, 0, 10));
        install_team_ai_registry(
            &mut sim.interner,
            sim.team_script_vm.vm_mut(),
            &mut sim.trigger_runtime,
            &registry,
            &rules,
        );
        let team_type = sim.interner.get("05FBBBEC-G").unwrap();
        assert_eq!(
            sim.team_script_vm
                .vm()
                .definitions
                .team_type_ini(team_type)
                .unwrap()
                .guard_slower(),
            guard_slower
        );
        let mut kinds = vec!["BRUTE", "BRUTE", "YURI", "VIRUS"];
        let mut xs = vec![2688, 2752, 4224, 4288];
        if let Some((kind, x)) = extra {
            kinds.push(kind);
            xs.push(x);
        }
        let mut actors = Vec::new();
        for (index, kind) in kinds.into_iter().enumerate() {
            let id = sim
                .spawn_object(
                    kind,
                    "YuriCountry",
                    10 + index as u16 % 2,
                    10 + index as u16 / 2,
                    0,
                    &rules,
                )
                .unwrap();
            actors.push(id);
        }
        // Recruit/form while clustered, so earlier formation orders cannot hide
        // the later Regroup destination. No Team flags or script cursor are set.
        sim.session.set_binary_frame_for_test(100);
        let team = create_team(
            sim.object_placement_scope_depth(),
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            sim.team_script_vm.vm_mut(),
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.trigger_runtime,
            team_type,
            Some(owner),
            &rules,
        )
        .unwrap();
        for frame in 100..110 {
            sim.session.set_binary_frame_for_test(frame);
            sim.run_team_ai_pass(&rules, Some(&overlays), &mut FrameEffects::default());
            if sim.team_script_vm.vm().teams[&team].current_action(sim.team_script_vm.vm()) == 5 {
                break;
            }
        }
        let state = &sim.team_script_vm.vm().teams[&team];
        assert_eq!(state.current_action(sim.team_script_vm.vm()), 5);
        for (&id, x) in actors.iter().zip(xs) {
            foot_set_location_marked(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.houses,
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &sim.map.structure_navigation_cells,
                &mut sim.map.resolved_terrain,
                &mut sim.map.overlay_grid,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                DriveCoord { x, y: 2688, z: 0 },
                &rules,
                Some(&overlays),
            );
        }
        let session = &mut sim.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        sim.run_team_ai_pass(&rules, Some(&overlays), &mut FrameEffects::default());
        // Calc_Center6EAEE0 uses Foot4DBFD0's converted native speed, then asks
        // the actual closest member's CanEnter before retaining the mean cell.
        Some(Self {
            sim,
            rules,
            team,
            actors,
        })
    }
}
