//! Engine-side exact lifecycle wiring: conversion lineage, refund timing and
//! receiver-attributed Birth. Raw `ModuleEvent`s are captured at the
//! Simulation vtable boundary while the native receiver is still running.

use std::cell::RefCell;

use vera20k_wasm_ext_abi::triggers::{
    EVENT_BIRTH, EVENT_DEPLOYED, EVENT_SALE_REFUND, EVENT_SOLD, EventDef, Repeat, TriggerDef,
};

use crate::sim::command::{CommandEnvelope, CommandRefusal, CommandSender};
use crate::sim::ext_modules::{
    DecideAsk, Decided, DueModuleOrder, ExtDriverVTable, ModuleEvent, ModuleOffer, ModuleSource,
};
use crate::sim::ext_state::ExtModules;
use crate::sim::intern::InternedId;
use crate::sim::trigger_runtime::{ModuleTrigger, TriggerRuntime, TriggerScope};
use crate::sim::world::{FrameEffects, Simulation};

#[derive(Clone, Copy, Debug)]
pub(crate) struct CapturedEvent {
    pub(crate) event: ModuleEvent,
    pub(crate) subject_alive: bool,
    pub(crate) other_alive: bool,
    pub(crate) subject_in_limbo: Option<bool>,
}

thread_local! {
    static CAPTURED: RefCell<Vec<CapturedEvent>> = const { RefCell::new(Vec::new()) };
}

fn raise_event(
    sim: &mut Simulation,
    _rules: &crate::rules::ruleset::RuleSet,
    _effects: &mut FrameEffects<'_>,
    event: ModuleEvent,
) {
    let subject_alive = event.subject != 0 && sim.entities().get(event.subject).is_some();
    let other_alive = event.other != 0 && sim.entities().get(event.other).is_some();
    let subject_in_limbo = sim.entities().status(event.subject).map(|status| status.in_limbo());
    CAPTURED.with(|captured| {
        captured.borrow_mut().push(CapturedEvent {
            event,
            subject_alive,
            other_alive,
            subject_in_limbo,
        });
    });
}

fn run_phase(
    _sim: &mut Simulation,
    _rules: &crate::rules::ruleset::RuleSet,
    _registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    _effects: &mut FrameEffects<'_>,
) {
}

fn decide(
    _sim: &mut Simulation,
    _rules: &crate::rules::ruleset::RuleSet,
    _ask: DecideAsk<'_>,
) -> Decided {
    Decided {
        answer: Some(1),
        unasked: false,
        area: Vec::new(),
    }
}

fn apply_offer(
    _sim: &mut Simulation,
    _rules: &crate::rules::ruleset::RuleSet,
    _effects: &mut FrameEffects<'_>,
    _handle: u64,
    _holder: u64,
    _offer: ModuleOffer,
) {
}

fn take_due_orders(
    _entities: &crate::sim::entity_store::EntityStore,
    _interner: &crate::sim::intern::StringInterner,
    _session: &crate::sim::scenario_session::ScenarioSession,
    _houses: &mut crate::sim::houses::Houses,
    _ext_modules: &mut ExtModules,
    _frame: u32,
    _tick: u64,
    _rules: &crate::rules::ruleset::RuleSet,
) -> Vec<DueModuleOrder> {
    Vec::new()
}

fn raise_command_outcome(
    _sim: &mut Simulation,
    _rules: &crate::rules::ruleset::RuleSet,
    _effects: &mut FrameEffects<'_>,
    _sender: CommandSender,
    _command: &CommandEnvelope,
    _outcome: Result<(), CommandRefusal>,
) {
}

fn receive_message(
    _session: &crate::sim::scenario_session::ScenarioSession,
    _houses: &crate::sim::houses::Houses,
    _ext_modules: &mut ExtModules,
    _owner: InternedId,
    _kind: u8,
    _bytes: &[u8],
) -> Result<(), CommandRefusal> {
    Ok(())
}

fn restore(
    _session: &crate::sim::scenario_session::ScenarioSession,
    _entities: &mut crate::sim::entity_store::EntityStore,
    _houses: &mut crate::sim::houses::Houses,
    _triggers: &mut TriggerRuntime,
    _ext_modules: &mut ExtModules,
) -> Result<(), String> {
    Ok(())
}

static CAPTURE_DRIVER: ExtDriverVTable = ExtDriverVTable {
    run_phase,
    decide,
    raise_event,
    apply_offer,
    take_due_orders,
    raise_command_outcome,
    receive_message,
    restore,
};

/// Attach the raw event capture vtable and a listener for exactly `kinds`.
pub(crate) fn listen_for(sim: &mut Simulation, kinds: &[i32]) {
    sim.attach_ext_driver(&CAPTURE_DRIVER);
    let def = TriggerDef {
        house: -1,
        repeat: Repeat::Repeating,
        difficulty: 0b111,
        flags: 0,
        decide_key: -1,
        events: kinds
            .iter()
            .map(|&kind| EventDef {
                kind,
                op: 0,
                id: 0,
                value: 0,
                interval: 0,
                clauses: Vec::new(),
            })
            .collect(),
        actions: Vec::new(),
    };
    let trigger = ModuleTrigger::new(
        ModuleSource::Map,
        &def,
        None,
        TriggerScope::Global,
        Vec::new(),
        0,
    );
    sim.trigger_runtime
        .module_triggers_mut()
        .create(0x4c41_0001, trigger);
}

pub(crate) fn begin_capture() {
    CAPTURED.with(|captured| captured.borrow_mut().clear());
}

pub(crate) fn captured() -> Vec<CapturedEvent> {
    CAPTURED.with(|captured| captured.borrow().clone())
}

#[cfg(all(test, tests_sim_production))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::arena_fixture;
    use crate::sim::game_entity::EntityStoreFixtures;
    use crate::sim::world::Simulation;

    fn deploy_rules() -> RuleSet {
        RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=AMCV\n[BuildingTypes]\n0=YARD\n\
                 [AMCV]\nStrength=1000\nSpeed=5\nDeploysInto=YARD\n\
                 [YARD]\nStrength=1000\nConstructionYard=yes\nDeployFacing=0\n\
                 [Unload]\nRate=0.016\n[Clear]\nBuildable=yes\n",
            ),
            &IniFile::from_str("[YARD]\nFoundation=4x3\n"),
        )
        .unwrap()
    }

    #[test]
    fn deploy_mcv_conversion_emits_exact_live_old_and_new_identities() {
        let rules = deploy_rules();
        let mut sim = Simulation::new();
        arena_fixture::flat_ground(&mut sim, &rules);
        // Same facing as DeployFacing=0: the conversion commits on this call.
        let mcv = sim.spawn_object("AMCV", "Americans", 20, 22, 0, &rules).unwrap();
        listen_for(&mut sim, &[EVENT_DEPLOYED, EVENT_BIRTH]);
        begin_capture();
        assert!(sim.deploy_mcv(mcv, &rules, None, &mut FrameEffects::default()));
        let events = captured();
        assert_eq!(events.len(), 2, "{events:?}");
        let deployed = events.iter().find(|c| c.event.kind == EVENT_DEPLOYED).expect("Deployed");
        let yard = deployed.event.other;
        assert_ne!(yard, 0);
        assert_eq!((deployed.event.subject, deployed.event.value), (mcv, 1));
        assert!(deployed.subject_alive, "source is alive at conversion publication");
        assert!(deployed.other_alive, "exact result is alive at conversion publication");
        let birth = events.iter().find(|c| c.event.kind == EVENT_BIRTH).expect("Birth");
        assert_eq!((birth.event.subject, birth.event.other), (yard, mcv));
        assert!(birth.subject_alive && birth.other_alive);
        assert_eq!(events[0].event.kind, EVENT_DEPLOYED);
        assert_eq!(events[1].event.kind, EVENT_BIRTH);
        assert!(sim
            .entities()
            .status(mcv)
            .is_none_or(|status| !status.is_object_alive()));
        assert!(sim.entities().contains(yard));
        assert_eq!(sim.interner().resolve(sim.entities().get(yard).unwrap().type_ref()), "YARD");
    }

    #[test]
    fn deploy_turn_request_does_not_publish_a_premature_conversion_fact() {
        let rules = deploy_rules();
        let mut sim = Simulation::new();
        arena_fixture::flat_ground(&mut sim, &rules);
        // Wrong facing: native requests a turn and only records the pending
        // deploy. Returning true from the first request is not a conversion.
        let mcv = sim.spawn_object("AMCV", "Americans", 20, 22, 128, &rules).unwrap();
        listen_for(&mut sim, &[EVENT_DEPLOYED, EVENT_BIRTH]);
        begin_capture();
        assert!(sim.deploy_mcv(mcv, &rules, None, &mut FrameEffects::default()));
        assert!(captured().is_empty(), "a pending turn is not a conversion result");
        assert!(sim.entities().contains(mcv));
        assert!(!sim
            .substrate
            .entities
            .values()
            .any(|entity| sim.interner.resolve(entity.type_ref()) == "YARD"));
    }

    fn undeploy_rules() -> RuleSet {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[VehicleTypes]\n0=MCV\n[BuildingTypes]\n0=YARD\n\
                 [MCV]\nStrength=100\nSpeed=5\nDeploysInto=YARD\n\
                 [YARD]\nStrength=1000\nDeployFacing=0\nUndeploysInto=MCV\n\
                 [Clear]\nBuildable=yes\n",
            ),
            &IniFile::from_str("[YARD]\nFoundation=1x1\n"),
        )
        .unwrap();
        rules.set_buildup_control_for_test("YARD", [0, 31, 1]);
        rules
    }

    #[test]
    fn pack_yard_undeploy_conversion_emits_exact_live_old_and_new_identities() {
        let rules = undeploy_rules();
        let mut sim = Simulation::with_seed(123);
        let source = sim
            .spawn_object_at_height("YARD", "Neutral", 10, 10, 0, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .finish_building_construction_for_test(source);
        listen_for(&mut sim, &[EVENT_DEPLOYED, EVENT_BIRTH]);
        begin_capture();
        assert!(sim.undeploy_building(
            source,
            false,
            &rules,
            None,
            &mut FrameEffects::default()
        ));
        let (entity, mission) = sim.substrate.entities.get_mut_with_mission(source).unwrap();
        entity.finish_pack_up_for_test(mission);
        sim.advance_tick(&[], Some(&rules), None, None, 22);
        let events = captured();
        assert_eq!(events.len(), 2, "{events:?}");
        let new_unit = sim
            .substrate
            .entities
            .values()
            .find(|entity| sim.interner.resolve(entity.type_ref()) == "MCV")
            .unwrap()
            .stable_id();
        let deployed = events.iter().find(|c| c.event.kind == EVENT_DEPLOYED).expect("Deployed");
        assert_eq!((deployed.event.subject, deployed.event.other, deployed.event.value), (source, new_unit, 0));
        assert!(deployed.subject_alive, "source building is alive at conversion publication");
        assert!(deployed.other_alive, "result unit is alive at conversion publication");
        let birth = events.iter().find(|c| c.event.kind == EVENT_BIRTH).expect("Birth");
        assert_eq!((birth.event.subject, birth.event.other), (new_unit, source));
        assert!(birth.subject_alive && birth.other_alive);
        assert_eq!(events[0].event.kind, EVENT_DEPLOYED);
        assert_eq!(events[1].event.kind, EVENT_BIRTH);
        assert!(!sim.entities().contains(source));
    }

    #[test]
    fn abandoned_pack_yard_before_completion_raises_no_conversion_fact() {
        let rules = undeploy_rules();
        let mut sim = Simulation::with_seed(321);
        let source = sim
            .spawn_object_at_height("YARD", "Neutral", 10, 10, 0, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .finish_building_construction_for_test(source);
        assert!(sim.undeploy_building(
            source,
            false,
            &rules,
            None,
            &mut FrameEffects::default()
        ));
        listen_for(&mut sim, &[EVENT_DEPLOYED, EVENT_BIRTH]);
        begin_capture();
        // A destroyed packer never becomes a unit; disappearance alone is not
        // a conversion result and must not manufacture Deployed/Birth.
        sim.uninit_with_context(
            source,
            crate::sim::world::UninitContext::new(&rules),
        );
        sim.advance_tick(&[], Some(&rules), None, None, 22);
        assert!(captured().is_empty(), "no conversion may be inferred from loss");
        assert!(!sim.entities().contains(source));
    }

    #[test]
    fn non_deployable_unit_raises_no_conversion_fact() {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=YARD\n\
                 [TANK]\nStrength=300\nSpeed=5\n[YARD]\nStrength=1000\n\
                 [Clear]\nBuildable=yes\n",
            ),
            &IniFile::from_str("[YARD]\nFoundation=4x3\n"),
        )
        .unwrap();
        let mut sim = Simulation::new();
        arena_fixture::flat_ground(&mut sim, &rules);
        let tank = sim.spawn_object("TANK", "Americans", 20, 22, 0, &rules).unwrap();
        listen_for(&mut sim, &[EVENT_DEPLOYED, EVENT_BIRTH]);
        begin_capture();
        assert!(!sim.deploy_mcv(tank, &rules, None, &mut FrameEffects::default()));
        assert!(captured().is_empty(), "a refused deploy is not a conversion");
        assert!(sim.entities().contains(tank));
    }

    #[test]
    fn building_sale_events_are_published_at_credit_before_limbo_and_uninit() {
        let mut rules = RuleSet::from_ini(&arena_fixture::clear_ground_ini(
            "[General]\nRefundPercent=50%\n[Countries]\n0=Russians\n1=Americans\n\
             [BuildingTypes]\n0=SALEHOUSE\n\
             [SALEHOUSE]\nOwner=Russians,Americans\nStrength=1000\nCost=1000\nFoundation=1x1\n",
        ))
        .expect("sale rules");
        rules.set_buildup_control_for_test("SALEHOUSE", [0, 4, 1]);
        let mut sim = arena_fixture::rival_arena(&rules, 0x15_003);
        let building = sim
            .spawn_object("SALEHOUSE", "Russians", 5, 5, 0, &rules)
            .expect("sale building");
        sim.resolve_type_handles(&rules);
        let owner = sim.houses().order()[0];
        let type_id = i32::try_from(rules.type_handle("SALEHOUSE").expect("type").0).expect("i32");
        listen_for(&mut sim, &[EVENT_SOLD, EVENT_SALE_REFUND]);
        begin_capture();
        let before = sim.houses()[&owner].economy().credits();
        assert!(super::super::sell_building_now_for_test(&mut sim, &rules, building));
        let refund = sim.houses()[&owner].economy().credits() - before;
        assert!(refund > 0, "refund={refund}");
        let events = captured();
        assert_eq!(events.len(), 2, "{events:?}");
        assert_eq!((events[0].event.kind, events[1].event.kind), (EVENT_SOLD, EVENT_SALE_REFUND));
        for event in &events {
            assert_eq!(
                (event.event.subject, event.event.house, event.event.value, event.event.value2, event.event.id),
                (building, Some(0), i64::from(refund), 0, type_id)
            );
            assert!(event.subject_alive, "sale fact is raised at the credit while the receiver lives");
            assert_eq!(event.subject_in_limbo, Some(false), "credit precedes native limbo");
        }
        assert!(sim
            .entities()
            .status(building)
            .is_none_or(|status| !status.is_object_alive()));
    }

    #[test]
    fn engineer_repair_emits_stop_toggle_then_exact_repaired_receipt() {
        use crate::sim::components::{DriveCoord, NavTargetRef};
        use crate::sim::ext_state::house_ref;
        use crate::sim::mission::{MissionId, MissionType};
        use vera20k_wasm_ext_abi::triggers::{EVENT_ENGINEER_REPAIRED, EVENT_REPAIR_TOGGLED};
        let rules = RuleSet::from_ini(&arena_fixture::clear_ground_ini(
            "[Countries]\n0=Russians\n1=Americans\n\
             [InfantryTypes]\n0=ENGINEER\n[AircraftTypes]\n[VehicleTypes]\n[BuildingTypes]\n0=DEPOT\n\
             [ENGINEER]\nStrength=100\nSpeed=5\nSpeedType=Foot\nEngineer=yes\nOwner=Russians,Americans\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [DEPOT]\nStrength=500\nFoundation=1x1\nCapturable=yes\nOwner=Russians,Americans\n",
        ))
        .expect("engineer rules");
        let mut sim = arena_fixture::rival_arena(&rules, 0x10_74);
        let building = sim
            .spawn_object("DEPOT", "Russians", 10, 10, 0, &rules)
            .expect("depot");
        let engineer = sim
            .spawn_object("ENGINEER", "Russians", 11, 10, 0, &rules)
            .expect("engineer");
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Russians").unwrap();
        let owner_index = sim.houses().index_of(owner).unwrap();
        let depot_type = i32::try_from(rules.type_handle("DEPOT").unwrap().0).unwrap();
        let engineer_type = i32::try_from(rules.type_handle("ENGINEER").unwrap().0).unwrap();
        sim.substrate
            .entities
            .health_mut_for_test(building)
            .unwrap()
            .set_for_test(200);
        assert!(sim.apply_command(
            "Russians",
            &crate::sim::command::Command::ToggleRepair { entity_id: building },
            Some(&rules)
        ));
        sim.substrate
            .mission_assign_exact(
                engineer,
                MissionId::from_known(MissionType::Capture),
                0,
            )
            .unwrap();
        sim.substrate
            .entities
            .get_mut(engineer)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Object { id: building }));
        sim.foot_set_location_marked(
            engineer,
            DriveCoord {
                x: 10 * 256 + 128,
                y: 10 * 256 + 128,
                z: 0,
            },
            &rules,
            None,
        );
        listen_for(&mut sim, &[EVENT_REPAIR_TOGGLED, EVENT_ENGINEER_REPAIRED]);
        begin_capture();
        sim.infantry_per_cell_building_entry(
            engineer,
            &rules,
            None,
            &mut FrameEffects::default(),
        )
        .unwrap();
        assert_eq!(sim.substrate.entities.health(building).unwrap().current(), 500);
        let events = captured();
        assert_eq!(events.len(), 2, "{events:?}");
        let toggle = &events[0];
        assert_eq!(toggle.event.kind, EVENT_REPAIR_TOGGLED);
        assert_eq!(
            (
                toggle.event.subject,
                toggle.event.house,
                toggle.event.value,
                toggle.event.value2,
                toggle.event.id,
                toggle.event.other,
            ),
            (building, Some(owner_index as u32), 0, 1, depot_type, 2),
            "engineer stop is the exact RepairToggled origin 2"
        );
        let repaired = &events[1];
        assert_eq!(repaired.event.kind, EVENT_ENGINEER_REPAIRED);
        assert_eq!(
            (
                repaired.event.subject,
                repaired.event.other,
                repaired.event.house,
                repaired.event.id,
                repaired.event.value,
                repaired.event.value2,
                repaired.event.cell,
            ),
            (
                engineer,
                building,
                Some(owner_index as u32),
                engineer_type,
                i64::from(depot_type),
                house_ref(owner_index),
                Some((10, 10)),
            ),
            "1074 carries exact actor/target/type/house/cell before consumption"
        );
        assert!(repaired.subject_alive && repaired.other_alive);
        assert!(sim
            .entities()
            .status(engineer)
            .is_none_or(|status| !status.is_object_alive()));
        assert!(sim.entities().contains(building));
    }

    #[test]
    fn unit_sale_receipt_uses_reason_one_at_the_live_credit_site() {
        use vera20k_wasm_ext_abi::triggers::{EVENT_SALE_REFUND, EVENT_SOLD};
        let rules = RuleSet::from_ini(&arena_fixture::clear_ground_ini(
            "[General]\nRefundPercent=50%\n[Countries]\n0=Russians\n1=Americans\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nCost=500\n",
        ))
        .expect("unit sale rules");
        let mut sim = arena_fixture::rival_arena(&rules, 0x15_005);
        let unit = sim
            .spawn_object("MTNK", "Russians", 10, 10, 0, &rules)
            .expect("unit");
        sim.resolve_type_handles(&rules);
        let owner = sim.houses().order()[0];
        let type_id = i32::try_from(rules.type_handle("MTNK").expect("type").0).expect("i32");
        let expected_refund = super::super::techno_refund(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &rules,
            unit,
        )
        .expect("refund quote");
        listen_for(&mut sim, &[EVENT_SOLD, EVENT_SALE_REFUND]);
        begin_capture();
        let before = sim.houses()[&owner].economy().credits();
        assert!(super::super::foot_on_sold(
            &mut sim,
            &rules,
            unit,
            crate::sim::world::UninitContext::new(&rules),
        ));
        let refund = sim.houses()[&owner].economy().credits() - before;
        assert_eq!(refund, expected_refund);
        let events = captured();
        assert_eq!(events.len(), 2, "{events:?}");
        assert_eq!(
            (events[0].event.kind, events[1].event.kind),
            (EVENT_SOLD, EVENT_SALE_REFUND)
        );
        for event in &events {
            assert_eq!(
                (
                    event.event.subject,
                    event.event.house,
                    event.event.value,
                    event.event.value2,
                    event.event.id,
                ),
                (unit, Some(0), i64::from(refund), 1, type_id)
            );
            assert!(event.subject_alive, "unit sale fact is raised before limbo/uninit");
            assert_eq!(event.subject_in_limbo, Some(false));
        }
    }

    fn simple_deploy_rules(convert: Option<&str>) -> RuleSet {
        let mut vehicle = String::from(
            "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n[VehicleTypes]\n0=SDEP\n",
        );
        if convert.is_some() {
            vehicle.push_str("1=SDEP2\n");
        }
        vehicle.push_str("[SDEP]\nStrength=300\nSpeed=6\nIsSimpleDeployer=yes\n");
        if let Some(target) = convert {
            vehicle.push_str(&format!("Convert.Deploy={target}\n"));
        }
        vehicle.push_str(
            "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [SDEP2]\nStrength=300\nSpeed=6\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [Unload]\nRate=0.016\n[Guard]\nRate=0.1\n[Clear]\nBuildable=yes\n",
        );
        RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&vehicle),
            &IniFile::from_str(""),
        )
        .unwrap()
    }

    /// Ares UnitClass_Mi_Unload_SimpleDeployer: the updater completes deploy,
    /// then Convert.Deploy converts in place and clears Deployed. The module
    /// fact reports the object's net deployment transition, never the erased
    /// intermediate Deployed=true; the identity is unchanged, so no Birth.
    #[test]
    fn ares_convert_deploy_does_not_publish_a_stale_deployed_fact() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = simple_deploy_rules(Some("SDEP2"));
        assert!(rules.ares_form());
        let mut sim = Simulation::with_seed(0);
        arena_fixture::flat_ground(&mut sim, &rules);
        let id = sim
            .spawn_object("SDEP", "Americans", 10, 10, 64, &rules)
            .unwrap();
        listen_for(&mut sim, &[EVENT_DEPLOYED, EVENT_BIRTH]);
        begin_capture();
        assert_eq!(
            sim.unit_simple_mission_unload(id, &rules, &mut FrameEffects::default()),
            Ok(450)
        );
        let entity = sim.entities().get(id).unwrap();
        assert_eq!(sim.interner().resolve(entity.type_ref()), "SDEP2");
        assert!(!entity.is_fully_deployed());
        assert!(
            captured().is_empty(),
            "converted deploy must not publish Deployed=true or Birth: {:?}",
            captured()
        );
    }

    #[test]
    fn plain_simple_deploy_publishes_one_deployed_true_fact() {
        let _stock = crate::rules::ares_switch::read_ares_way(false);
        let rules = simple_deploy_rules(None);
        assert!(!rules.ares_form());
        let mut sim = Simulation::with_seed(0);
        arena_fixture::flat_ground(&mut sim, &rules);
        let id = sim
            .spawn_object("SDEP", "Americans", 10, 10, 64, &rules)
            .unwrap();
        listen_for(&mut sim, &[EVENT_DEPLOYED, EVENT_BIRTH]);
        begin_capture();
        assert_eq!(
            sim.unit_simple_mission_unload(id, &rules, &mut FrameEffects::default()),
            Ok(450)
        );
        let events = captured();
        assert_eq!(events.len(), 1, "{events:?}");
        let deployed = &events[0];
        assert_eq!(deployed.event.kind, EVENT_DEPLOYED);
        assert_eq!(
            (deployed.event.subject, deployed.event.other, deployed.event.value),
            (id, 0, 1)
        );
        assert!(deployed.subject_alive);
    }
}
