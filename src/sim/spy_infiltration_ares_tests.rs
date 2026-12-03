//! Ares' infiltration wrapper, `BuildingExt::ExtData::InfiltratedBy @
//! 10012000` (hook `0x004571E0`), and the veterancy it leaves the spy's house.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::power_system::PowerState;
use crate::sim::spy_infiltration::infiltrate_building;
use crate::sim::spy_infiltration::{AresInfiltrationArms, InfiltrationEffect};
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{SimSoundEvent, Simulation};

const FRAME: u32 = 400;

/// `H0` owns the buildings with 2000 credits; the human `H1` sends the spy.
fn fixture(ini: &str) -> (Simulation, RuleSet, InternedId, InternedId) {
    let rules = RuleSet::from_ini(&IniFile::from_str(ini)).unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    for (name, human, credits) in [("H0", false, 2000), ("H1", true, 0)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, 0, None, human, credits, 10));
    }
    let (owner, spy) = (sim.interner.intern("H0"), sim.interner.intern("H1"));
    sim.power_states
        .map_mut_for_test()
        .insert(owner, PowerState::settled_for_test());
    sim.session.set_binary_frame_for_test(FRAME);
    (sim, rules, owner, spy)
}

fn effects(sim: &mut Simulation) -> Vec<InfiltrationEffect> {
    sim.take_sound_events_for_test()
        .into_iter()
        .filter_map(|event| match event {
            SimSoundEvent::BuildingInfiltrated { effect, .. } => Some(effect),
            _ => None,
        })
        .collect()
}

/// A `SpyEffect.Custom=` power plant war factory takes the Ares arms its
/// keys name, not the original power arm (`SpyPowerBlackout=`): its own
/// outage, half the owner's money capped at the amount, a C4 fuse of
/// `C4Delay=` for the negative delay without C4AppliedBy, and the vehicle
/// (by `Factory=`) and naval veterancy.
#[test]
fn custom_infiltration_takes_the_ares_arms_instead_of_the_original() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, owner, spy) = fixture(
        "[General]\nSpyPowerBlackout=1000\nC4Delay=.03\n\
         [BuildingTypes]\n0=B\n\
         [B]\nStrength=800\nPower=100\nFactory=UnitType\nSpyEffect.Custom=yes\n\
         SpyEffect.PowerOutageDuration=300\nSpyEffect.StolenMoneyPercentage=50%\n\
         SpyEffect.StolenMoneyAmount=700\nSpyEffect.SabotageDelay=-1\n\
         SpyEffect.UnitVeterancy=yes\nSpyEffect.NavalVeterancy=yes\n",
    );
    let building = sim.spawn_object("B", "H0", 37, 52, 0, &rules).unwrap();
    sim.take_sound_events_for_test();
    for house in sim.houses.values_mut() {
        house.take_tech_recheck();
    }

    infiltrate_building(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &mut sim.super_weapons,
        &sim.trigger_runtime,
        building,
        spy,
        &rules,
    );

    let blackout = sim.power_states[&owner].blackout_timer_for_test();
    assert_eq!(
        [blackout.start_frame(), blackout.duration()],
        [FRAME as i32, 300]
    );
    assert_eq!(sim.houses[&owner].economy().credits(), 1300);
    assert_eq!(sim.houses[&spy].economy().credits(), 700);
    let fuse = sim.substrate.entities.get(building).unwrap();
    let pending = fuse
        .building
        .pending_c4_detonation
        .pending()
        .expect("armed");
    assert_eq!(
        [pending.timer().start_frame(), pending.timer().duration()],
        [FRAME as i32, rules.c4_delay_frames()]
    );
    assert_eq!(pending.source_entity_id(), None);
    let house = &sim.houses[&spy];
    assert!(house.veteran_units() && house.naval_veterancy());
    assert!(!house.veteran_infantry() && !house.aircraft_veterancy());
    assert!(house.tech_recheck_pending());
    assert_eq!(
        effects(&mut sim),
        [InfiltrationEffect::Ares(AresInfiltrationArms {
            power_outage: true,
            cash_stolen: true,
            veterancy_stolen: true,
            ..Default::default()
        })]
    );
}
