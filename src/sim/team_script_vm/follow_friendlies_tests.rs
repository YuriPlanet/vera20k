//! Asset-independent regression scenes for action 10. These are not native
//! execution goldens or a retail playtest.

use super::*;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::components::NavTargetRef;
use crate::sim::team_script_vm::team_ai::team_calc_center;
use crate::sim::team_script_vm::team_ai::team_target_coord;
use crate::sim::world::{FrameEffects, Simulation};

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    member: u64,
    team: u64,
}

impl Fixture {
    fn new() -> Self {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n1=UNARMED\n\
             [InfantryTypes]\n0=SOLDIER\n[BuildingTypes]\n0=PLANT\n\
             [TANK]\nStrength=200\nSpeed=6\nROT=5\nPrimary=GUN\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [UNARMED]\nStrength=200\nSpeed=6\nROT=5\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [SOLDIER]\nStrength=100\nSpeed=4\nPrimary=GUN\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [PLANT]\nStrength=500\n\
             [GUN]\nDamage=10\nROF=20\nRange=6\nWarhead=SA\n\
             [SA]\nVerses=100%\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6EDB50);
        let member = sim
            .spawn_object("TANK", "Russians", 4, 4, 0, &rules)
            .unwrap();
        let owner = sim.interner.intern("Russians");
        let script = sim.interner.intern("FOLLOW");
        sim.team_script_vm
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::Scenario,
                actions: vec![
                    TeamScriptAction {
                        action_id: 10,
                        argument: 0,
                    },
                    TeamScriptAction {
                        action_id: 2,
                        argument: 0,
                    },
                ],
            });
        let team = sim
            .team_script_vm
            .vm_mut()
            .create_team(owner, script, vec![member], 0);
        Self {
            sim,
            rules,
            member,
            team,
        }
    }

    fn spawn(&mut self, name: &str, owner: &str, x: u16, y: u16) -> u64 {
        self.sim
            .spawn_object(name, owner, x, y, 0, &self.rules)
            .unwrap()
    }

    fn step(&mut self) {
        self.sim
            .team_step_script(self.team, &self.rules, None, &mut FrameEffects::default());
    }

    fn center(&mut self) -> Option<TeamTarget> {
        team_calc_center(
            self.sim.playfield_bounds(),
            self.sim.object_placement_scope_depth(),
            &self.sim.substrate.occupancy,
            &self.sim.substrate.raw_cell_occupation,
            &self.sim.substrate.entities, &self.sim.substrate.slave_managers,
            &self.sim.substrate.voxel_anims,
            &self.sim.interner,
            &self.sim.type_tech_levels,
            &self.sim.terrain_objects,
            &self.sim.session,
            &self.sim.debug_tools,
            &self.sim.fog,
            &self.sim.house_alliances,
            self.sim.team_script_vm.vm_mut(),
            &self.sim.houses,
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            &self.sim.ares_firestorm,
            self.team,
            &self.rules,
        );
        self.sim.team_script_vm.vm().team(self.team).unwrap().zone
    }

    fn put(&mut self, id: u64, delta: [i32; 3]) {
        let head = team_target_coord(
            &self.sim.substrate.entities,
            &self.sim.substrate.voxel_anims,
            &self.sim.terrain_objects,
            self.sim.map.resolved_terrain.as_ref(),
            TeamTarget::Object(self.member),
        )
        .unwrap();
        self.sim
            .substrate
            .entities
            .get_mut(id)
            .unwrap()
            .position
            .put_location(DriveCoord {
                x: head.x + delta[0],
                y: head.y + delta[1],
                z: head.z + delta[2],
            });
    }
}

#[test]
fn follow_friendlies_alliance_is_asked_by_candidate_not_team_owner() {
    let mut f = Fixture::new();
    let other = f.spawn("TANK", "Americans", 8, 4);
    f.sim
        .house_alliances_mut_for_test()
        .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
    assert_eq!(
        f.center(),
        None,
        "team owner's one-way declaration is not enough"
    );
    f.sim.house_alliances_mut_for_test().clear();
    f.sim
        .house_alliances_mut_for_test()
        .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
    assert_eq!(f.center(), Some(TeamTarget::Object(other)));
}

#[test]
fn follow_friendlies_full_z_distance_can_choose_farther_projected_infantry() {
    let mut f = Fixture::new();
    let high = f.spawn("TANK", "Russians", 8, 4);
    let ground = f.spawn("SOLDIER", "Russians", 12, 4);
    f.put(high, [256, 0, 2048]);
    f.put(ground, [1024, 0, 0]);
    assert_eq!(f.center(), Some(TeamTarget::Object(ground)));
}

#[test]
fn follow_friendlies_compares_truncated_length_not_exact_squared_distance() {
    let mut f = Fixture::new();
    let first = f.spawn("TANK", "Russians", 12, 4);
    let closer = f.spawn("TANK", "Russians", 13, 4);
    f.put(first, [1024, 1, 0]);
    f.put(closer, [1024, 0, 0]);
    assert_eq!(f.center(), Some(TeamTarget::Object(first)));
}

#[test]
fn follow_friendlies_arrival_uses_shared_completion_and_next_step_restores_mean_center() {
    for formed in [false, true] {
        let mut f = Fixture::new();
        let friendly = f.spawn("TANK", "Russians", 5, 4);
        f.put(friendly, [128, 0, 0]);
        f.sim
            .team_script_vm
            .vm_mut()
            .teams
            .get_mut(&f.team)
            .unwrap()
            .formed = formed;
        f.step();
        assert_eq!(
            f.sim
                .team_script_vm
                .vm()
                .team(f.team)
                .unwrap()
                .advance_pending(),
            formed
        );
        if formed {
            f.step();
            assert_eq!(f.sim.team_script_vm.vm().team(f.team).unwrap().cursor(), 1);
            assert_eq!(f.center(), Some(TeamTarget::Cell { x: 4, y: 4 }));
        }
    }
}

#[test]
fn follow_friendlies_missing_candidate_keeps_coordinate_move_mission_fallback() {
    let mut f = Fixture::new();
    let fallback = Some(TeamTarget::Cell { x: 18, y: 18 });
    let state = f
        .sim
        .team_script_vm
        .vm_mut()
        .teams
        .get_mut(&f.team)
        .unwrap();
    state.zone = Some(TeamTarget::Object(f.member));
    state.focus = state.zone;
    state.mission_target = fallback;
    f.step();
    let state = f.sim.team_script_vm.vm().team(f.team).unwrap();
    assert_eq!(state.zone, None);
    assert_eq!(state.closest_member, None);
    assert_eq!(state.focus, fallback);
    assert_eq!(
        f.sim
            .substrate
            .entities
            .get(f.member)
            .unwrap()
            .navigation
            .nav_com(),
        Some(NavTargetRef::Cell { rx: 18, ry: 18 })
    );
}

#[test]
fn follow_friendlies_snapshot_keeps_focus_and_continues_reselection_without_rng_draws() {
    use crate::sim::snapshot::GameSnapshot;
    let mut f = Fixture::new();
    let first = f.spawn("TANK", "Russians", 12, 4);
    let second = f.spawn("TANK", "Russians", 18, 4);
    let rng = [
        f.sim.scenario_rng.native_state_hex(),
        f.sim.main_rng.native_state_hex(),
        f.sim.mapgen_rng.native_state_hex(),
    ];
    f.step();
    assert_eq!(
        rng,
        [
            f.sim.scenario_rng.native_state_hex(),
            f.sim.main_rng.native_state_hex(),
            f.sim.mapgen_rng.native_state_hex()
        ]
    );
    let bytes = GameSnapshot::save(&f.sim, 0, 0, "follow-fixture", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    assert_eq!(
        restored.team_script_vm.vm().team(f.team),
        f.sim.team_script_vm.vm().team(f.team)
    );
    for sim in [&mut f.sim, &mut restored] {
        sim.substrate
            .entities
            .get_mut(first)
            .unwrap()
            .health
            .set_for_test(0);
        sim.team_step_script(f.team, &f.rules, None, &mut FrameEffects::default());
        assert_eq!(
            sim.team_script_vm.vm().team(f.team).unwrap().zone,
            Some(TeamTarget::Object(second))
        );
    }
    assert_eq!(
        restored.team_script_vm.vm().team(f.team),
        f.sim.team_script_vm.vm().team(f.team)
    );
}

#[test]
fn follow_friendlies_placement_scope_admits_limbo_without_leaking() {
    let mut f = Fixture::new();
    let friendly = f.spawn("TANK", "Russians", 12, 4);
    f.sim
        .substrate
        .entities
        .get_mut(friendly)
        .unwrap()
        .lifecycle
        .set_in_limbo_for_test(true);
    assert_eq!(f.center(), None);
    let team = f.team;
    f.sim.with_object_placement_scope(|sim| {
        team_calc_center(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities, &sim.substrate.slave_managers,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            sim.team_script_vm.vm_mut(),
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            team,
            &f.rules,
        )
    });
    assert_eq!(
        f.sim.team_script_vm.vm().team(team).unwrap().zone,
        Some(TeamTarget::Object(friendly))
    );
    assert_eq!(f.center(), None, "scope does not leak to later calls");
}
