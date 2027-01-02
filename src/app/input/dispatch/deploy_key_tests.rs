//! Tests for the Deploy key's per-object command choice.

use super::{deploy_key_command, deploy_key_commands, deploy_key_commands_filtered};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::passenger::{PassengerCargo, PassengerRole};
use crate::sim::world::Simulation;

/// A battle whose player is `Americans`, so the issue walk's control
/// and activity tests can admit the fixture's objects.
fn player_sim() -> Simulation {
    let mut sim = Simulation::new();
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let house = Some(sim.intern("Americans"));
    sim.session_mut_for_test().set_current_house_for_test(house);
    sim
}

#[test]
fn ground_transport_deploy_key_matches_native_producer_and_keeps_self_click_separate() {
    use crate::app::input::context_order::{self_answers_no_deploy, self_click_command};
    use crate::app::input::entity_pick::HoverTargetKindWithId;
    use crate::app::types::HoverTargetKind;

    let native = crate::test_fixture::json("tools/spatial_oracle/ground_transport_deploy.json");
    let capacity = native["fixture"]["passengers"]
        .as_u64()
        .expect("native transport capacity") as u32;
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=TRANSPORT\n[TRANSPORT]\nStrength=200\nPassengers={capacity}\n"
    )))
    .expect("transport D input rules");
    let producers = native["deploy_key"].as_array().expect("native D producers");
    assert_eq!(producers.len(), 2, "empty and loaded native D controls");
    for row in producers {
        let count = row["cargo"].as_u64().expect("native cargo count") as usize;
        let mut sim = player_sim();
        let transport = sim
            .spawn_object_limbo_at_height("TRANSPORT", "Americans", 10, 10, 0, 0, &rules)
            .expect("transport input fixture builds");
        let mut cargo = PassengerCargo::new(capacity, 0.0);
        let head: Vec<_> = (0..count).map(|index| (999 + index as u64, 1.0)).collect();
        cargo.board_forced_chain(&head);
        sim.entity_mut_for_test(transport)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::transport(cargo));
        let owner = sim
            .session()
            .current_house()
            .expect("local transport owner");
        // Opcode9 is the native event, not a Mission number. Both native
        // cargo rows send it; the shared receiver owns Mission Unload16.
        let event = match row["event_opcode"].as_u64().expect("native event opcode") {
            9 => Command::DeployMcv {
                entity_id: transport,
            },
            opcode => panic!("unexpected native transport D event {opcode}"),
        };
        assert_eq!(
            deploy_key_commands(&sim, Some(&rules), &[transport], Some(owner)),
            [event],
            "native cargo count {count} still sends the D event"
        );
        let hover = HoverTargetKindWithId {
            kind: HoverTargetKind::FriendlyUnit,
            stable_id: transport,
        };
        let clicked =
            self_click_command(&sim, &rules, None, owner, &[transport], Some(&hover), false);
        if count == 0 {
            assert_eq!(clicked, None, "empty self-click does not send the D event");
            assert!(self_answers_no_deploy(
                &sim,
                &rules,
                None,
                owner,
                &[transport],
                &hover,
                false
            ));
        } else {
            assert_eq!(
                clicked,
                Some(Command::UnloadPassengers {
                    transport_id: transport
                }),
                "loaded self-click retains its separate mission command"
            );
        }
    }
}

/// A unit in a tank bunker passes CanDeploySlashUnload and deploys out of
/// it, a loaded transport too: its Unload's bunker arm (`0x0073D63B`)
/// precedes the transport arm. Outside a bunker a plain tank is refused.
/// Both are armed: vt+0xA0 refuses a bunker link, so the walk admits them
/// through IsActive (vt+0x9C), which asks for a weapon.
#[test]
fn the_deploy_key_deploys_a_unit_out_of_its_tank_bunker() {
    use crate::sim::docking::bunker_link::BunkerLink;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n1=TRANSPORT\n\
         [TANK]\nStrength=300\nPrimary=GUN\n\
         [TRANSPORT]\nPassengers=2\nPrimary=GUN\n\
         [WeaponTypes]\n0=GUN\n[GUN]\nDamage=10\nRange=5\nWarhead=AP\n\
         [Warheads]\n0=AP\n[AP]\n",
    ))
    .expect("bunker deploy rules");
    let mut sim = player_sim();
    let mut spawn = |type_id| {
        sim.spawn_object_limbo_at_height(type_id, "Americans", 10, 10, 0, 0, &rules)
            .expect("the deploy key fixture builds")
    };
    let tank = spawn("TANK");
    let transport = spawn("TRANSPORT");
    let mut cargo = PassengerCargo::new(2, 0.0);
    cargo.board_forced_chain(&[(999, 1.0)]);
    sim.entity_mut_for_test(transport)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::transport(cargo));
    let owner = sim.session().current_house();
    assert!(deploy_key_commands(&sim, Some(&rules), &[tank], owner).is_empty());
    assert_eq!(
        deploy_key_command(&sim, Some(&rules), transport, owner),
        Some(Command::DeployMcv {
            entity_id: transport
        })
    );
    for id in [tank, transport] {
        sim.entity_mut_for_test(id)
            .unwrap()
            .bunker
            .set_bunker_link_for_test(BunkerLink::Installed(99));
    }
    assert_eq!(
        deploy_key_commands(&sim, Some(&rules), &[tank, transport], owner),
        [
            Command::DeployMcv { entity_id: tank },
            Command::DeployMcv {
                entity_id: transport
            }
        ]
    );
}

/// A building never passes CanDeploySlashUnload (`0x00465D30`), so the
/// deploy key does not undeploy a construction yard.
#[test]
fn the_deploy_key_does_not_undeploy_a_construction_yard() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MCV\n[BuildingTypes]\n0=YARD\n\
         [MCV]\nDeploysInto=YARD\n\
         [YARD]\nStrength=1000\nConstructionYard=yes\nUndeploysInto=MCV\n",
    ))
    .expect("construction yard rules");
    let mut sim = player_sim();
    let yard = sim
        .spawn_object("YARD", "Americans", 10, 10, 0, &rules)
        .expect("the yard builds");
    assert!(
        deploy_key_commands(&sim, Some(&rules), &[yard], sim.session().current_house()).is_empty()
    );
}

#[test]
// Selection730AF0/730B28 reads Occupants, not the absorber's Cargo.
// Building CanDeploySlashUnload465D30 refuses the ordinary D walk.
fn the_deploy_key_does_nothing_for_a_loaded_bio_reactor() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=YAPOWR\n[YAPOWR]\nStrength=1000\n\
         InfantryAbsorb=yes\nPassengers=5\n",
    ))
    .expect("Bio Reactor deploy-key rules");
    let mut sim = player_sim();
    let reactor = sim
        .spawn_object("YAPOWR", "Americans", 10, 10, 0, &rules)
        .expect("Bio Reactor builds");
    let mut cargo = PassengerCargo::new(5, 0.0);
    cargo.board_forced_chain(&[(99, 1.0)]);
    sim.entity_mut_for_test(reactor)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::transport(cargo));

    assert!(
        deploy_key_commands(
            &sim,
            Some(&rules),
            &[reactor],
            sim.session().current_house()
        )
        .is_empty()
    );
}

/// `Selection::IssueDeployCommand`'s issue walk skips a berserk object
/// (`0x00730C82`).
#[test]
fn the_deploy_key_skips_a_berserk_object() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=HELI\n[HELI]\nIsSimpleDeployer=yes\n",
    ))
    .expect("deploy key rules");
    let mut sim = player_sim();
    let heli = sim
        .spawn_object_limbo_at_height("HELI", "Americans", 10, 10, 0, 0, &rules)
        .expect("the deploy key fixture builds");
    assert_eq!(
        deploy_key_commands(&sim, Some(&rules), &[heli], sim.session().current_house()),
        [Command::DeployMcv { entity_id: heli }]
    );
    sim.entities_mut_for_test()
        .set_berserk_for_test(heli, crate::sim::combat::BerserkState::for_test(true, 0));
    assert!(
        deploy_key_commands(&sim, Some(&rules), &[heli], sim.session().current_house()).is_empty()
    );
}

/// The issue walk admits an object the player may control (vt+0xA0) or
/// that is active (vt+0x9C, `0x00730C38`, `0x00730C46`): an offline one
/// is neither, and nor is another house's.
#[test]
fn the_deploy_key_skips_an_object_neither_controllable_nor_active() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=HELI\n[HELI]\nIsSimpleDeployer=yes\n",
    ))
    .expect("deploy key rules");
    let mut sim = player_sim();
    let mut spawn = |owner| {
        sim.spawn_object_limbo_at_height("HELI", owner, 10, 10, 0, 0, &rules)
            .expect("the deploy key fixture builds")
    };
    let (heli, theirs) = (spawn("Americans"), spawn("Russians"));
    assert_eq!(
        deploy_key_commands(
            &sim,
            Some(&rules),
            &[heli, theirs],
            sim.session().current_house()
        ),
        [Command::DeployMcv { entity_id: heli }]
    );
    sim.entities_mut_for_test()
        .status_mut_for_test(heli)
        .unwrap()
        .deactivated_mut_for_test()
        .set_for_test(true);
    assert!(
        deploy_key_commands(&sim, Some(&rules), &[heli], sim.session().current_house()).is_empty()
    );
}

/// The first walk (`0x00730B8C..0x00730C0E`) counts deployed and
/// undeployed `Deployer=` infantry, berserk ones included; a mixed
/// selection deploys only its undeployed members.
/// Phobos `LowDeployPriority=` behind `[Phobos] PriorityDeployFiltering=`
/// (hook `0x730D0F`): a low-priority techno is dropped from a multi-object
/// deploy when the selection also holds one that is not low priority; turning
/// the client switch off orders both.
#[test]
fn the_deploy_key_drops_a_low_priority_techno_beside_a_higher_one() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=LOWPRI\n1=HIGHPRI\n2=PLAIN\n\
         [LOWPRI]\nIsSimpleDeployer=yes\nLowDeployPriority=yes\n\
         [HIGHPRI]\nIsSimpleDeployer=yes\nHighDeployPriority=yes\n\
         [PLAIN]\nStrength=100\n",
    ))
    .expect("deploy key rules");
    let mut sim = player_sim();
    let mut spawn = |type_id: &str, rx: u16| {
        sim.spawn_object_limbo_at_height(type_id, "Americans", rx, 10, 0, 0, &rules)
            .expect("the deploy key fixture builds")
    };
    let (low, high, other_low, plain) = (
        spawn("LOWPRI", 10),
        spawn("HIGHPRI", 11),
        spawn("LOWPRI", 12),
        spawn("PLAIN", 13),
    );
    let owner = sim.session().current_house();
    let filtered = |selection: &[u64], on: bool| {
        deploy_key_commands_filtered(&sim, Some(&rules), selection, owner, on)
    };
    assert_eq!(
        filtered(&[low, high], true),
        [Command::DeployMcv { entity_id: high }]
    );
    assert_eq!(
        filtered(&[low, high], false),
        [
            Command::DeployMcv { entity_id: low },
            Command::DeployMcv { entity_id: high },
        ]
    );
    // A selection of low-priority objects alone is not filtered.
    assert_eq!(
        filtered(&[low, other_low], true),
        [
            Command::DeployMcv { entity_id: low },
            Command::DeployMcv {
                entity_id: other_low
            },
        ]
    );
    // The raw selected object counts even when the deploy walk refuses it:
    // PLAIN neither deploys nor sets LowDeployPriority, so LOWPRI is dropped
    // and PLAIN emits no command.
    assert!(filtered(&[low, plain], true).is_empty());
}

/// `ProcessDeployCommand_DeployFilter` (`Ext/Techno/Hooks.Misc.cpp:941-993`):
/// `HighDeployPriority=yes` on any selected type drops non-high deployers while
/// the client switch is on; `DeployForbidTypes=` drops its owner regardless of
/// the switch.
#[test]
fn the_deploy_key_filters_high_priority_and_forbidden_types() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=HIGH\n1=NORMAL\n2=LOW\n3=FORBID\n4=SELF\n\
         [HIGH]\nIsSimpleDeployer=yes\nHighDeployPriority=yes\n\
         [NORMAL]\nIsSimpleDeployer=yes\n\
         [LOW]\nIsSimpleDeployer=yes\nLowDeployPriority=yes\n\
         [FORBID]\nIsSimpleDeployer=yes\nDeployForbidTypes=NORMAL\n\
         [SELF]\nIsSimpleDeployer=yes\nDeployForbidTypes=SELF\n",
    ))
    .expect("deploy key rules");
    let mut sim = player_sim();
    let mut spawn = |type_id: &str, rx: u16| {
        sim.spawn_object_limbo_at_height(type_id, "Americans", rx, 10, 0, 0, &rules)
            .expect("the deploy key fixture builds")
    };
    let (high, normal, low, forbid, self_forbid, self_forbid_other) = (
        spawn("HIGH", 10),
        spawn("NORMAL", 11),
        spawn("LOW", 12),
        spawn("FORBID", 13),
        spawn("SELF", 14),
        spawn("SELF", 15),
    );
    let owner = sim.session().current_house();
    let filtered = |selection: &[u64], on: bool| {
        deploy_key_commands_filtered(&sim, Some(&rules), selection, owner, on)
    };
    assert_eq!(
        filtered(&[normal, high], true),
        [Command::DeployMcv { entity_id: high }],
        "only high-priority types deploy in a high-rank selection"
    );
    assert_eq!(
        filtered(&[normal, high], false),
        [
            Command::DeployMcv { entity_id: normal },
            Command::DeployMcv { entity_id: high },
        ],
        "the switch disables priority filtering"
    );
    assert_eq!(
        filtered(&[low, normal], true),
        [Command::DeployMcv { entity_id: normal }],
        "a normal type sets rank 0 and drops low priority"
    );
    assert_eq!(
        filtered(&[forbid, normal], false),
        [Command::DeployMcv { entity_id: normal }],
        "DeployForbidTypes applies even with priority filtering off"
    );
    assert_eq!(
        filtered(&[forbid, low], false),
        [
            Command::DeployMcv { entity_id: forbid },
            Command::DeployMcv { entity_id: low },
        ],
        "the forbid list only names its listed selected type"
    );
    assert_eq!(
        filtered(&[forbid], false),
        [Command::DeployMcv { entity_id: forbid }],
        "a single-object selection is never filtered"
    );
    assert_eq!(
        filtered(&[self_forbid, self_forbid_other], false),
        [],
        "a type whose DeployForbidTypes names itself is forbidden by its own selected type"
    );
    assert_eq!(
        filtered(&[self_forbid, normal], false),
        [Command::DeployMcv { entity_id: normal }],
        "the self-forbidden type is skipped without filtering the other selected type"
    );
}

#[test]
fn a_mixed_selection_deploys_only_its_undeployed_deployers() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=GI\n[GI]\nDeployer=yes\nDeployFire=yes\n",
    ))
    .expect("deploy key rules");
    let mut sim = player_sim();
    let mut spawn = |rx: u16| {
        sim.spawn_object("GI", "Americans", rx, 5, 0, &rules)
            .expect("the deploy key fixture builds")
    };
    let (standing, deployed, gassed) = (spawn(3), spawn(4), spawn(5));
    sim.entity_mut_for_test(deployed)
        .unwrap()
        .mission_leaf
        .set_infantry_doing_verified(28)
        .unwrap();
    sim.entities_mut_for_test()
        .set_berserk_for_test(gassed, crate::sim::combat::BerserkState::for_test(true, 0));
    let toggle = |entity_id| Command::ToggleInfantryDeploy { entity_id };
    let commands = |selection: &[u64]| {
        deploy_key_commands(&sim, Some(&rules), selection, sim.session().current_house())
    };
    assert_eq!(commands(&[deployed]), [toggle(deployed)]);
    assert_eq!(commands(&[deployed, standing]), [toggle(standing)]);
    // The gassed man counts as undeployed but is not ordered.
    assert!(commands(&[gassed, deployed]).is_empty());
}
