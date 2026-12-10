//! FreeSlaves6B0AE0 through generated retail slaves, Team recruitment and
//! a synchronous event48/DestroyAttached32 callback. The sole Rules override
//! in the positive controls is authored [Harvest] Recruitable=yes. These are
//! Rust composition regressions, not a joined original-executable replay.

use crate::sim::team_script_vm::passes::TeamRosterVm;
use super::{SimSoundEvent, Simulation};
use crate::map::map_file::MapFile;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::team_script_vm::trigger_create_team;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::install_team_ai_registry;
use crate::sim::trigger_runtime::object_has_trigger_tag;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::tag_dispatch_trace_for_test;
use crate::sim::vision::FogState;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::house_base::cost_of;
use crate::sim::world::sim_map_services::set_input_delay_ticks;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;

struct Scene {
    sim: Simulation,
    rules: RuleSet,
    overlays: OverlayTypeRegistry,
    master: u64,
    slaves: [u64; 5],
    old_house: InternedId,
    new_house: InternedId,
    team_type: InternedId,
}

fn scene(recruitable: bool, tagged: bool) -> Option<Scene> {
    let patch = IniFile::from_str(if recruitable {
        "[Harvest]\nRecruitable=yes\n"
    } else {
        ""
    });
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)?;
    let aimd = crate::rules::retail_ini_fixture::retail_ini("aimd.ini")?;
    let rules = retail.rules;
    let master_type = rules.object("YAREFN").unwrap();
    assert_eq!(master_type.enslaves.as_deref(), Some("SLAV"));
    assert_eq!(master_type.slaves_number, 5);
    let slave_type = rules.object("SLAV").unwrap();
    assert!(slave_type.slaved && slave_type.dont_score);
    assert_eq!((slave_type.strength, slave_type.harvest_rate), (125, 150));
    assert_eq!(rules.bridge_warheads.c4_name, "Super");
    assert_eq!(rules.warhead("Super").unwrap().inf_death, 2);
    assert!(rules.object("TANY").unwrap().c4);
    assert_eq!(
        crate::sim::mission::control::mission_recruitable(
            &rules,
            MissionId::from_known(MissionType::Harvest),
        ),
        recruitable,
    );
    let tag = if tagged { "Tag=FREE_SLAVES_TAG\n" } else { "" };
    let map = MapFile::from_bytes(
        format!(
            "[Map]\nTheater=TEMPERATE\nSize=0,0,32,32\nLocalSize=0,0,32,32\n\
             [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
             [Basic]\nNewINIFormat=4\n\
             [TeamTypes]\n0=FREE_SLAVES_TEAM\n\
             [FREE_SLAVES_TEAM]\nHouse=YuriCountry\nScript=SLAVE_HOLD\nTaskForce=SLAVE_FORCE\n\
             Max=1\nRecruiter=yes\nAutocreate=no\nOnTransOnly=no\n{tag}\
             [ScriptTypes]\n0=SLAVE_HOLD\n[SLAVE_HOLD]\n0=5,10000\n\
             [TaskForces]\n0=SLAVE_FORCE\n[SLAVE_FORCE]\n0=5,SLAV\n\
             [Triggers]\nFREE_SLAVES=YuriCountry,<none>,Freed,0,1,1,1,0\n\
             [Events]\nFREE_SLAVES=1,48,0,0\n\
             [Actions]\nFREE_SLAVES=1,32,0,0,0,0,0,0,A\n\
             [Tags]\nFREE_SLAVES_TAG=0,Freed,FREE_SLAVES\n"
        )
        .as_bytes(),
    )
    .unwrap();
    let teams = TeamAiIniRegistry::from_sources(&aimd, &map.ini, RulePolicy::stock_multiplayer());
    assert!(teams.fixed_source_is_complete());
    // Only terrain, ore, initial Houses and finished refinery placement are
    // arena priors. No slave, node, mission, Tag or callback is installed.
    let overlays = OverlayTypeRegistry::from_ini(&retail.processed_rules, Some(&retail.fixed_art));
    let mut sim =
        super::refinery_dock_oracle_tests::world_with(&rules, &retail.processed_rules, |_| {});
    crate::sim::team_script_vm::attach(&mut sim);
    sim.fog = FogState::new(33, 33);
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    sim.session.game_options_mut_for_test().short_game = false;
    sim.session.publish_started();
    set_input_delay_ticks(&mut sim.input_delay_ticks, 0);
    for (name, side) in [("YuriCountry", 2), ("Americans", 0)] {
        let id = sim.interner.intern(name);
        let mut house = HouseState::new(id, side, Some(id), true, 10_000, 10);
        house.project_country_mults(&rules, &sim.interner);
        sim.houses.register(house);
    }
    let old_house = sim.interner.get("YuriCountry").unwrap();
    let new_house = sim.interner.get("Americans").unwrap();
    sim.session.set_current_house_for_test(Some(new_house));
    // Keep each House in play after the refinery and tagged children die.
    for (typ, owner, cell) in [
        ("YAPOWR", "YuriCountry", (24, 23)),
        ("GAPOWR", "Americans", (27, 23)),
    ] {
        sim.spawn_object(typ, owner, cell.0, cell.1, 0, &rules)
            .expect("House anchor");
    }
    let ore = overlays.id_for_name("TIB01").expect("retail ore overlay");
    for y in 10..=16 {
        for x in 17..=21 {
            let grid = sim.map.overlay_grid.as_mut().unwrap();
            grid.place_overlay(x, y, ore, 11);
            grid.recalculate_runtime_cell(
                sim.map.resolved_terrain.as_mut().unwrap(),
                &overlays,
                (x, y),
            );
        }
    }
    install_team_ai_registry(
        &mut sim.interner,
        &mut *sim.team_script_vm,
        &mut sim.trigger_runtime,
        &teams,
        &rules,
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
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        &rules,
    );
    let team_type = sim.interner.get("FREE_SLAVES_TEAM").unwrap();
    let master = sim
        .spawn_object("YAREFN", "YuriCountry", 12, 12, 0, &rules)
        .expect("retail refinery Unlimbos on the declared flat foundation");
    let slaves: [u64; 5] = sim
        .substrate.slave_managers.get(master)
        .unwrap()
        .nodes()
        .iter()
        .map(|node| node.slave().expect("constructor generated a slave"))
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    for id in slaves {
        let slave = sim.entities().get(id).unwrap();
        assert!(slave.lifecycle.in_limbo());
        assert_eq!(slave.seldom.slave.owner(), Some(master));
        assert_eq!(sim.interner.resolve(slave.type_ref()), "SLAV");
    }
    Some(Scene {
        sim,
        rules,
        overlays,
        master,
        slaves,
        old_house,
        new_house,
        team_type,
    })
}

impl Scene {
    fn frame(&mut self) {
        let commands = take_due_commands(&self.sim.session, &mut self.sim.pending_commands);
        let grid = path_grid_snapshot(&self.sim.map.path_grid);
        self.sim.advance_tick(
            &commands,
            Some(&self.rules),
            grid.as_deref(),
            Some(&self.overlays),
            67,
        );
    }

    fn wait_for_harvest(&mut self) {
        for _ in 0..1500 {
            self.frame();
            if self.slaves.iter().all(|&id| {
                let slave = self.sim.entities().get(id).unwrap();
                slave.health.current() > 0
                    && !slave.lifecycle.in_limbo()
                    && slave.mission.effective().known() == Some(MissionType::Harvest)
            }) {
                return;
            }
        }
        panic!("generated slaves did not naturally reach Harvest");
    }

    fn create_team(&mut self) -> u64 {
        // Enter the existing Action4 creator once all five are harvesting;
        // early Guard/Move recruitment would evade the Harvest admission.
        trigger_create_team(
            &self.sim.interner,
            &self.sim.session,
            &mut self.sim.object_placement_scope,
            &mut self.sim.scenario_rng,
            self.sim.team_script_vm.vm_mut(),
            &self.sim.houses,
            &self.sim.map,
            &mut self.sim.trigger_runtime,
            self.team_type,
            &self.rules,
        )
        .expect("authored TeamType and Country resolve")
    }

    fn recruit(&mut self, tagged: bool) {
        let team = self.create_team();
        for _ in 0..120 {
            self.frame();
            if self
                .sim
                .team_script_vm
                .vm()
                .team(team)
                .is_some_and(|team| team.formed())
            {
                let mut members: Vec<_> = self
                    .sim
                    .team_script_vm
                    .vm()
                    .team(team)
                    .unwrap()
                    .members()
                    .collect();
                members.sort_unstable();
                let mut slaves = self.slaves;
                slaves.sort_unstable();
                assert_eq!(members, slaves);
                for id in self.slaves {
                    assert_eq!(
                        object_has_trigger_tag(&self.sim.trigger_runtime, id),
                        tagged
                    );
                    assert_eq!(
                        self.sim.entities().get(id).unwrap().seldom.slave.owner(),
                        Some(self.master)
                    );
                }
                return;
            }
        }
        panic!("ordinary TeamAI did not recruit all five generated slaves");
    }

    fn destroy_master(&mut self) {
        let tanya = self
            .sim
            .spawn_object("TANY", "Americans", 13, 16, 0, &self.rules)
            .unwrap();
        self.sim.queue_command(CommandEnvelope::new(
            self.new_house,
            self.sim.session.tick() + 1,
            Command::Attack {
                attacker_id: tanya,
                target_id: self.master,
            },
        ));
        let mut planted = false;
        for _ in 0..512 {
            self.frame();
            let master = self.sim.entities().get(self.master);
            if let Some(charge) =
                master.and_then(|master| master.building.pending_c4_detonation.pending())
            {
                assert_eq!(charge.source_entity_id(), Some(tanya));
                planted = true;
            }
            if master.is_none_or(|master| master.health.current() == 0) {
                assert!(
                    planted,
                    "Attack must reach Tanya's real arrival and C4 fuse"
                );
                assert!(
                    self.sim
                        .entities()
                        .get(tanya)
                        .is_some_and(|tanya| tanya.is_alive())
                );
                return;
            }
            assert!(
                self.slaves.iter().all(|&id| self
                    .sim
                    .entities()
                    .get(id)
                    .is_some_and(|slave| slave.is_alive())),
                "the Tag must first fire during FreeSlaves, not an earlier slave death"
            );
        }
        panic!("Tanya Attack did not destroy the refinery through ordinary frames");
    }

    fn score(&self) -> i32 {
        self.sim.houses[&self.new_house].economy().score()
    }

    fn price(&self, typ: &str) -> i32 {
        cost_of(
            &self.sim.interner,
            &self.sim.houses,
            self.old_house,
            self.rules.object(typ).unwrap(),
            &self.rules,
        )
    }

    fn assert_released(&self) {
        assert!(
            self.sim.entities().get(self.master).is_none()
                || self
                    .sim
                    .substrate
                    .slave_managers
                    .get(self.master)
                    .is_none()
        );
        for id in self.slaves {
            assert_eq!(
                self.sim.entities().get(id).unwrap().seldom.slave.owner(),
                None
            );
        }
        assert_eq!(self.sim.sound_events.iter().filter(|event| matches!(event,
            SimSoundEvent::VocAt { sound_id, .. }
                if Some(sound_id.name_in(&self.rules)) == self.rules.general.slaves_free_sound.as_deref()
        )).count(), 1, "the first freed slave owns the liberation sound");
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn authored_harvest_team_tag_does_not_capture_later_dead_slaves() {
    let Some(mut s) = scene(true, true) else {
        return;
    };
    s.wait_for_harvest();
    s.recruit(true);
    let score = s.score();
    s.destroy_master();
    s.assert_released();
    // Original6B0B4C rereads nodes cleared by fatal Infantry51808E ->
    // RemoveSlave6B0A20 during the first ChangeOwner's event48/Action32.
    // The current child still finishes its owner change; later corpses do not.
    for (index, id) in s.slaves.into_iter().enumerate() {
        let slave = s.sim.entities().get(id).expect("Die2 retains the corpse");
        assert_eq!(slave.health.current(), 0);
        assert!(slave.lifecycle.object_alive() && !slave.lifecycle.in_limbo());
        assert_eq!(s.sim.entities().infantry_sprite_pose(id).unwrap().0, 12);
        assert_eq!(
            slave.owner(),
            if index == 4 { s.new_house } else { s.old_house }
        );
    }
    assert!(
        tag_dispatch_trace_for_test(&s.sim.trigger_runtime)
            .iter()
            .any(|&(_, kind)| kind == 48)
    );
    assert_eq!(
        s.score() - score,
        s.price("YAREFN") + s.price("SLAV"),
        "later DontScore corpses must not add capture cost"
    );
    for _ in 0..120 {
        s.frame();
    }
    assert!(
        s.slaves
            .iter()
            .all(|&id| s.sim.entities().get(id).is_none()),
        "ordinary Die2 sequencing and deletion drain the corpses"
    );
    assert!(s.sim.entities().get(s.master).is_none());
    assert_eq!(s.score() - score, s.price("YAREFN") + s.price("SLAV"));
}

#[test]
#[ignore = "slow; CI runs it"]
fn generated_slaves_without_a_team_tag_all_pass_to_the_killer() {
    let Some(mut s) = scene(true, false) else {
        return;
    };
    s.wait_for_harvest();
    s.recruit(false);
    let score = s.score();
    s.destroy_master();
    s.assert_released();
    for id in s.slaves {
        let slave = s.sim.entities().get(id).unwrap();
        assert!(slave.is_alive() && !slave.lifecycle.in_limbo());
        assert_eq!(slave.owner(), s.new_house);
        assert_eq!(s.sim.entities().infantry_sprite_pose(id).unwrap().0, 32);
    }
    assert_eq!(s.score() - score, s.price("YAREFN") + 5 * s.price("SLAV"));
    for _ in 0..120 {
        s.frame();
    }
    assert!(s.sim.entities().get(s.master).is_none());
    assert!(s.slaves.iter().all(|&id| {
        s.sim
            .entities()
            .get(id)
            .is_some_and(|slave| slave.is_alive())
    }));
    assert_eq!(
        s.score() - score,
        s.price("YAREFN") + 5 * s.price("SLAV"),
        "destruction cannot free the same children twice"
    );
}

#[test]
fn retail_harvest_mission_refuses_the_slave_team_recruitment() {
    let Some(mut s) = scene(false, true) else {
        return;
    };
    s.wait_for_harvest();
    let team = s.create_team();
    // TeamAI scans before the object turns. Every candidate enters this
    // visit on Harvest; a later natural return on Move has another gate.
    s.frame();
    assert_eq!(
        s.sim.team_script_vm.vm().team(team).unwrap().member_count(),
        0
    );
    for id in s.slaves {
        let slave = s.sim.entities().get(id).unwrap();
        assert_eq!(slave.seldom.slave.owner(), Some(s.master));
        assert!(!object_has_trigger_tag(&s.sim.trigger_runtime, id));
    }
}
