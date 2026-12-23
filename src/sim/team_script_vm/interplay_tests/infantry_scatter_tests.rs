//! Team-script tests moved from `sim/movement/infantry_scatter_tests.rs`.

use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionId;
use crate::sim::mission::MissionType;
use crate::sim::movement::ScatterFlags;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::Simulation;

fn infantry() -> GameEntity {
    let mut e = GameEntity::test_default(1, "E1", "Allies", 5, 5);
    e.set_category_for_test(EntityCategory::Infantry);
    e.mission_leaf =
        crate::sim::mission::leaf::MissionLeafState::for_entity_category(EntityCategory::Infantry);
    e
}

fn set_mission(sim: &mut Simulation, id: u64, mission: MissionType) {
    sim.entities_mut_for_test()
        .mission_mut_for_test(id)
        .unwrap()
        .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: MissionId::from_known(mission),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
}

fn sim_with(entity: GameEntity) -> Simulation {
    let mut sim = Simulation::new();
    sim.entities_mut_for_test().insert(entity);
    *sim.interner_mut_for_test() = crate::sim::intern::test_interner();
    sim
}

/// The gates of ReceiveDamage's two Scatter calls against their original
/// execution (tools/spatial_oracle/infantry_damage_scatter.py): the Infantry
/// receiver's `Scatter(attacker, 0, 0)` and the Techno tail's
/// `Scatter(null, 1, 0)`. The human deploy-Doing refusal, a moving Walk
/// dropping `forced`, mission, Doing table, Fraidycat and the owner/Team gate,
/// through the production fact reads.
#[test]
#[ignore = "slow; CI runs it"]
fn damage_gates_match_original_execution() {
    use crate::sim::animation::{Animation, SequenceKind};
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_damage_scatter.json",
    ))
    .unwrap();
    let mut checked = 0;
    for row in corpus.as_array().unwrap() {
        let input = &row["input"];
        let flag = |name: &str, default: bool| input[name].as_bool().unwrap_or(default);
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nFixture=1\n[InfantryTypes]\n0=E1\n[E1]\nSpeed=4\nFraidycat={}\n\
             VeteranAbilities={}\nEliteAbilities={}\n[Guard]\nScatter={}\n\
             [CombatDamage]\nPlayerScatter={}\n",
            flag("fraidycat", true),
            if flag("veteran_scatter", false) {
                "SCATTER"
            } else {
                ""
            },
            if flag("elite_scatter", false) {
                "SCATTER"
            } else {
                ""
            },
            flag("mission_scatter", true),
            flag("player_scatter", false),
        )))
        .unwrap();
        let mut victim = infantry();
        victim
            .mission_leaf
            .set_infantry_doing_verified(input["doing"].as_i64().unwrap_or(-1) as i32)
            .unwrap();
        victim
            .veterancy
            .set_rank_for_test(input["rank"].as_u64().unwrap_or(0) as u16 * 100);
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Walk);
        loco.set_walk_destination_for_test(
            flag("moving", false).then(|| DriveCoord::cell(6, 5, 0)),
        );
        victim.locomotor = Some(loco);
        if flag("nav", false) {
            victim
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(9, 9)));
        }
        let owner = victim.owner();
        let type_ref = victim.type_ref();
        let victim_id = victim.stable_id();
        let mut sim = sim_with(victim);
        // Presentation cannot admit or refuse simulation work.
        sim.entities_mut_for_test()
            .set_animation_for_test(victim_id, Some(Animation::new(SequenceKind::Die1)));
        set_mission(&mut sim, victim_id, MissionType::Guard);
        if flag("target", false) {
            sim.entities_mut_for_test()
                .attack_target_mut_for_test(victim_id)
                .unwrap()
                .set_for_test(Some(crate::sim::combat::TargetKind::Entity(9)));
        }
        crate::sim::team_script_vm::attach(&mut sim);
        let mut house = HouseState::new(owner, 0, None, flag("human", false), 0, 10);
        house.set_player_control_for_test(flag("player_control", false));
        sim.houses_mut_for_test().register(house);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(flag(
                "game_mode_nonzero",
                true,
            )),
        );
        if flag("team", false) {
            sim.team_script_vm_mut()
                .vm_mut()
                .create_team(owner, type_ref, vec![1], 0);
        }
        let admitted = sim
            .infantry_scatter_admitted_for_test(
                1,
                ScatterFlags::new(flag("forced", false), flag("no_kidding", false)),
                &rules,
            )
            .unwrap();
        assert_eq!(admitted, row["admitted"].as_bool().unwrap(), "{input}");
        checked += 1;
    }
    assert_eq!(checked, 554);
}
