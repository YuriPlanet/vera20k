//! Phobos extended Gattling rate-down behavior through production paths.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::gattling::{GattlingState, gattling_sound_owner};
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};

fn rules_with(phobos_general: bool, extra: &str) -> RuleSet {
    let general = if phobos_general {
        "Phobos=yes\n"
    } else {
        "Phobos=no\n"
    };
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n{general}\
         [VehicleTypes]\n0=GTNK\n\
         [InfantryTypes]\n[BuildingTypes]\n[AircraftTypes]\n\
         [GTNK]\nStrength=300\nArmor=light\nTurret=yes\n\
         IsGattling=yes\nWeaponStages=3\n\
         Stage1=20\nStage2=40\nStage3=60\n\
         RateUp=1\nRateDown=5\nAmmo=3\n{extra}\n"
    )))
    .expect("gattling rate-down rules")
}

fn gattling_state(sim: &Simulation, id: u64) -> GattlingState {
    *sim.substrate.entities.gattling(id)
}

fn set_gattling_state(sim: &mut Simulation, id: u64, state: GattlingState) {
    sim.substrate.entities.set_gattling(id, state);
}

#[test]
fn phobos_update_honors_delay_cover_value_and_zero_ticks() {
    let rules = rules_with(
        true,
        "RateDown.Delay=2\nRateDown.Cover.Value=2\nRateDown.Cover.AmmoBelow=1\n",
    );
    assert!(rules.phobos());
    let mut sim = Simulation::new();
    let id = sim
        .spawn_object("GTNK", "Americans", 10, 10, 0, &rules)
        .expect("spawn GTNK");
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .ammo_mut()
        .unwrap()
        .set_current_for_test(1);
    set_gattling_state(&mut sim, id, GattlingState::from_fields(2, 100, false));
    let mut effects = FrameEffects::default();

    // A one-tick call is inside the delay, so the value and accumulator do
    // not subtract yet.
    sim.gattling_update(id, &rules, 1, &mut effects);
    assert_eq!(
        (
            gattling_state(&sim, id).value(),
            gattling_state(&sim, id).stage()
        ),
        (100, 2)
    );
    assert_eq!(
        gattling_state(&sim, id).rate_down_state_for_test(),
        (1, false, u32::MAX)
    );

    // Two ticks cross the two-tick delay; one tick remain is multiplied by
    // the low-ammo cover value (2), not the stock RateDown (5).
    sim.gattling_update(id, &rules, 2, &mut effects);
    assert_eq!(gattling_state(&sim, id).value(), 98);
    assert_eq!(
        gattling_state(&sim, id).rate_down_state_for_test(),
        (0, true, u32::MAX)
    );
    sim.gattling_update(id, &rules, 1, &mut effects);
    assert_eq!(gattling_state(&sim, id).value(), 96);

    // `GattlingRateDown(0)` zeroes the value even before the delay, and the
    // native stage test still runs afterwards.
    set_gattling_state(&mut sim, id, GattlingState::from_fields(2, 100, true));
    sim.sound_events.clear_for_test();
    sim.gattling_update(id, &rules, 0, &mut effects);
    let state = gattling_state(&sim, id);
    assert_eq!((state.value(), state.stage()), (0, 1));
    assert_eq!(state.rate_down_state_for_test(), (0, true, u32::MAX));
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::GattlingLoopRelease { owner } if *owner == gattling_sound_owner(id)
    )));

    // The same rules with Phobos off keep the stock subtraction and neither
    // read nor write the Phobos accumulator.
    let stock = rules_with(
        false,
        "RateDown.Delay=2\nRateDown.Cover.Value=2\nRateDown.Cover.AmmoBelow=1\n",
    );
    assert!(!stock.phobos());
    let stock_id = sim
        .spawn_object("GTNK", "Americans", 12, 10, 0, &stock)
        .expect("spawn stock GTNK");
    sim.substrate
        .entities
        .get_mut(stock_id)
        .unwrap()
        .ammo_mut()
        .unwrap()
        .set_current_for_test(1);
    set_gattling_state(
        &mut sim,
        stock_id,
        GattlingState::from_fields(2, 100, false),
    );
    sim.gattling_update(stock_id, &stock, 1, &mut effects);
    assert_eq!(gattling_state(&sim, stock_id).value(), 95);
    assert_eq!(
        gattling_state(&sim, stock_id).rate_down_state_for_test(),
        (0, false, u32::MAX)
    );
}

#[test]
fn phobos_rate_down_negative_delay_skips_value_write_and_keeps_stage_test() {
    let rules = rules_with(true, "RateDown.Delay=-1\n");
    assert!(rules.phobos());
    let mut sim = Simulation::new();
    let id = sim
        .spawn_object("GTNK", "Americans", 10, 10, 0, &rules)
        .expect("spawn GTNK");
    set_gattling_state(&mut sim, id, GattlingState::from_fields(2, 100, false));
    let mut effects = FrameEffects::default();

    sim.gattling_update(id, &rules, 1, &mut effects);
    assert_eq!(
        (
            gattling_state(&sim, id).value(),
            gattling_state(&sim, id).stage()
        ),
        (100, 2)
    );
    assert_eq!(
        gattling_state(&sim, id).rate_down_state_for_test(),
        (0, false, u32::MAX)
    );

    set_gattling_state(&mut sim, id, GattlingState::from_fields(2, 10, false));
    sim.gattling_update(id, &rules, 1, &mut effects);
    let state = gattling_state(&sim, id);
    assert_eq!(
        state.value(),
        10,
        "the negative delay leaves value untouched"
    );
    assert_eq!(state.stage(), 1, "the native stage test still steps down");
}

#[test]
fn phobos_rate_down_reset_on_target_change_same_target_loss_and_gate() {
    let rules = rules_with(true, "RateDown.Reset=yes\n");
    assert!(rules.phobos());
    let mut sim = Simulation::new();
    let attacker = sim
        .spawn_object("GTNK", "Americans", 10, 10, 0, &rules)
        .expect("spawn attacker");
    let target = sim
        .spawn_object("GTNK", "Russians", 12, 10, 0, &rules)
        .expect("spawn target");
    let target_unique = sim
        .substrate
        .entities
        .get(target)
        .unwrap()
        .native_unique_id() as u32;
    let mut effects = FrameEffects::default();

    set_gattling_state(&mut sim, attacker, GattlingState::from_fields(2, 100, true));
    sim.sound_events.clear_for_test();
    sim.assign_target_represented(
        attacker,
        Some(TargetKind::Entity(target)),
        &rules,
        &mut effects,
    )
    .expect("assign target");
    let state = gattling_state(&sim, attacker);
    assert_eq!(
        (state.stage(), state.value()),
        (0, 0),
        "a first/change target resets stage and value"
    );
    assert_eq!(state.rate_down_state_for_test(), (0, true, target_unique));
    assert!(
        sim.sound_events.iter().any(|event| matches!(
            event,
            SimSoundEvent::GattlingLoopRelease { owner } if *owner == gattling_sound_owner(attacker)
        )),
        "a non-zero old stage runs GattlingRateDown(0) and releases its loop"
    );

    let mut same_target = GattlingState::from_fields(2, 100, false);
    same_target.set_rate_down_state_for_test(4, true, target_unique);
    set_gattling_state(&mut sim, attacker, same_target);
    sim.sound_events.clear_for_test();
    sim.assign_target_represented(
        attacker,
        Some(TargetKind::Entity(target)),
        &rules,
        &mut effects,
    )
    .expect("reassign same target");
    let state = gattling_state(&sim, attacker);
    assert_eq!(
        (state.stage(), state.value()),
        (2, 100),
        "assigning the same target does not reset"
    );
    assert_eq!(state.rate_down_state_for_test(), (4, true, target_unique));
    assert!(
        !sim.sound_events
            .iter()
            .any(|event| matches!(event, SimSoundEvent::GattlingLoopRelease { .. }))
    );

    set_gattling_state(&mut sim, attacker, GattlingState::from_fields(2, 100, true));
    sim.sound_events.clear_for_test();
    sim.assign_target_represented(attacker, None, &rules, &mut effects)
        .expect("clear target");
    let state = gattling_state(&sim, attacker);
    assert_eq!((state.stage(), state.value()), (0, 0));
    assert_eq!(state.rate_down_state_for_test(), (0, true, u32::MAX));
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::GattlingLoopRelease { owner } if *owner == gattling_sound_owner(attacker)
    )));

    // With the extension switch off the same authored keys do nothing.
    let off = rules_with(false, "RateDown.Reset=yes\n");
    assert!(!off.phobos());
    let off_attacker = sim
        .spawn_object("GTNK", "Americans", 14, 10, 0, &off)
        .expect("spawn off attacker");
    set_gattling_state(
        &mut sim,
        off_attacker,
        GattlingState::from_fields(2, 100, false),
    );
    sim.assign_target_represented(
        off_attacker,
        Some(TargetKind::Entity(target)),
        &off,
        &mut effects,
    )
    .expect("assign target with Phobos off");
    let state = gattling_state(&sim, off_attacker);
    assert_eq!((state.stage(), state.value()), (2, 100));
    assert_eq!(state.rate_down_state_for_test(), (0, false, u32::MAX));
}

#[test]
fn phobos_rate_down_reset_tracks_ground_cell_targets() {
    let rules = rules_with(true, "RateDown.Reset=yes\n");
    let mut sim = Simulation::new();
    let attacker = sim
        .spawn_object("GTNK", "Americans", 10, 10, 0, &rules)
        .expect("spawn attacker");
    let mut effects = FrameEffects::default();
    let cell = TargetKind::Cell(12, 10);
    let other_cell = TargetKind::Cell(13, 10);

    set_gattling_state(&mut sim, attacker, GattlingState::from_fields(2, 100, true));
    sim.sound_events.clear_for_test();
    sim.assign_target_represented(attacker, Some(cell), &rules, &mut effects)
        .expect("assign cell target");
    let state = gattling_state(&sim, attacker);
    assert_eq!((state.stage(), state.value()), (0, 0));
    let (accumulated, should_update, cell_key) = state.rate_down_state_for_test();
    assert_eq!((accumulated, should_update), (0, true));
    assert_ne!(cell_key, u32::MAX);
    assert_ne!(
        cell_key & 0x8000_0000,
        0,
        "a cell target uses the cell key tag"
    );
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::GattlingLoopRelease { owner } if *owner == gattling_sound_owner(attacker)
    )));

    let mut same_cell = GattlingState::from_fields(2, 100, false);
    same_cell.set_rate_down_state_for_test(4, true, cell_key);
    set_gattling_state(&mut sim, attacker, same_cell);
    sim.sound_events.clear_for_test();
    sim.assign_target_represented(attacker, Some(cell), &rules, &mut effects)
        .expect("reassign cell target");
    let state = gattling_state(&sim, attacker);
    assert_eq!(
        (state.stage(), state.value()),
        (2, 100),
        "assigning the same cell again does not reset"
    );
    assert_eq!(state.rate_down_state_for_test(), (4, true, cell_key));

    let mut changes_cell = GattlingState::from_fields(2, 100, true);
    changes_cell.set_rate_down_state_for_test(4, true, cell_key);
    set_gattling_state(&mut sim, attacker, changes_cell);
    sim.sound_events.clear_for_test();
    sim.assign_target_represented(attacker, Some(other_cell), &rules, &mut effects)
        .expect("change cell target");
    let state = gattling_state(&sim, attacker);
    assert_eq!((state.stage(), state.value()), (0, 0));
    let (accumulated, should_update, other_key) = state.rate_down_state_for_test();
    assert_eq!((accumulated, should_update), (0, true));
    assert_ne!(other_key, cell_key, "a different cell gets a different key");
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::GattlingLoopRelease { owner } if *owner == gattling_sound_owner(attacker)
    )));

    let mut loses_target = GattlingState::from_fields(2, 100, true);
    loses_target.set_rate_down_state_for_test(4, true, other_key);
    set_gattling_state(&mut sim, attacker, loses_target);
    sim.sound_events.clear_for_test();
    sim.assign_target_represented(attacker, None, &rules, &mut effects)
        .expect("clear cell target");
    let state = gattling_state(&sim, attacker);
    assert_eq!((state.stage(), state.value()), (0, 0));
    assert_eq!(state.rate_down_state_for_test(), (0, true, u32::MAX));
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::GattlingLoopRelease { owner } if *owner == gattling_sound_owner(attacker)
    )));
}

#[test]
fn phobos_rate_down_reset_follows_resolved_cells_and_the_shared_dummy() {
    use crate::sim::combat::TargetKind::Cell;

    let rules = rules_with(true, "RateDown.Reset=yes\n");
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 1, 32);
    let attacker = sim
        .spawn_object("GTNK", "Americans", 10, 10, 0, &rules)
        .expect("spawn attacker");
    let mut effects = FrameEffects::default();

    // Distinct requests reach the target write even when they resolve to
    // the same cell. A row spans 512 slots on a retail-sized map.
    for (target, resets) in [
        (Some(Cell(12, 10)), true),
        (Some(Cell(524, 9)), false), // Alias for (12, 10).
        (Some(Cell(13, 10)), true),
        (Some(Cell(50, 50)), true), // Outside the loaded grid.
        (Some(Cell(51, 50)), false),
        (None, true),
    ] {
        let (_, _, previous) = gattling_state(&sim, attacker).rate_down_state_for_test();
        let mut charged = GattlingState::from_fields(2, 100, true);
        charged.set_rate_down_state_for_test(4, true, previous);
        set_gattling_state(&mut sim, attacker, charged);
        sim.sound_events.clear_for_test();
        sim.assign_target_represented(attacker, target, &rules, &mut effects)
            .expect("assign ground target");
        assert_eq!(sim.substrate.entities.attack_target_of(attacker), target);
        let state = gattling_state(&sim, attacker);
        let (delay, _, key) = state.rate_down_state_for_test();
        assert_eq!(key != previous, resets, "{target:?}");
        assert_eq!(key == u32::MAX, target.is_none(), "{target:?}");
        let expected = if resets { (0, 0, 0) } else { (2, 100, 4) };
        assert_eq!(
            (state.stage(), state.value(), delay),
            expected,
            "{target:?}"
        );
        let released = sim.sound_events.iter().any(|event| matches!(
            event,
            SimSoundEvent::GattlingLoopRelease { owner } if *owner == gattling_sound_owner(attacker)
        ));
        assert_eq!(released, resets, "{target:?}");
    }
}

#[test]
fn phobos_rate_down_increase_clears_the_delay_accumulator() {
    let rules = rules_with(true, "RateDown.Delay=2\nRateDown.Reset=yes\n");
    let object = rules.object("GTNK").unwrap();
    let mut state = GattlingState::from_fields(0, 0, false);
    state.set_rate_down_state_for_test(7, true, 42);
    state.increase(
        &object.gattling_stages,
        false,
        1,
        true,
        None,
        |_| None,
        || {},
        || 0,
    );
    let (accumulated, should_update, last_target) = state.rate_down_state_for_test();
    assert_eq!(accumulated, 0);
    assert!(!should_update);
    assert_eq!(last_target, 42, "charge does not forget the last target id");

    let mut stock = GattlingState::from_fields(0, 0, false);
    stock.set_rate_down_state_for_test(7, true, 42);
    stock.increase(
        &object.gattling_stages,
        false,
        1,
        false,
        None,
        |_| None,
        || {},
        || 0,
    );
    assert_eq!(
        stock.rate_down_state_for_test(),
        (7, true, 42),
        "with Phobos off the charge hook leaves its hidden state untouched"
    );
}
