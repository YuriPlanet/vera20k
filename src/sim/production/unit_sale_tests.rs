//! Ares unit sale on a depot: FootClass::CanBeSold (0x004D9E70) with
//! FootClass_CanBeSold_SellUnit (10048FD0, hook 0x4D9EBD) and
//! FootClass_CanBeSold_Dock (1005CA30, hook 0x4D9EE1), and the SELL event's
//! unit arm (0x004C6F5A..0x004C6F96) into On_Sold (0x004D9F70).

use super::{foot_can_be_sold, foot_on_sold};
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::world::{SimSoundEvent, Simulation, UninitContext};

/// A 1x1 depot at (14, 10) and a tank in radio contact with it, standing
/// `dx` leptons east of the depot's dock coordinate for it.
fn scene(depot: &str, tank: &str, general: &str, dx: i32) -> (Simulation, RuleSet, u64) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nRefundPercent=50%\n{general}\
         [VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=DEPOT\n\
         [TANK]\nStrength=300\nCost=600\nSpeed=6\nSpeedType=Track\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n{tank}\n\
         [DEPOT]\nStrength=800\n{depot}\n"
    ));
    let art = IniFile::from_str("[DEPOT]\nFoundation=1x1\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let depot = sim
        .spawn_object_at_height("DEPOT", "Americans", 14, 10, 0, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object_at_height("TANK", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .mark_live_contact_with(depot);
    let mut at = crate::sim::movement::building_dock_coordinate(
        &sim.substrate.entities,
        depot,
        Some(tank),
        sim.map.resolved_terrain.as_ref(),
        &rules,
        &sim.interner,
    )
    .unwrap();
    at.x += dx;
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .position
        .put_location(at);
    (sim, rules, tank)
}

/// The distance is measured to the dock coordinate and must stay below 0x80.
#[test]
fn a_unit_on_a_depot_can_be_sold_within_0x80_leptons_of_its_dock() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for (dx, sellable) in [(0x7F, true), (0x80, false)] {
        let (sim, rules, tank) = scene("UnitRepair=yes", "", "", dx);
        assert_eq!(
            foot_can_be_sold(
                &sim.substrate.entities,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                &rules,
                tank
            ),
            sellable,
            "dx {dx}"
        );
    }
}

fn eva_sold_scene(unit_keys: &str, owner: &str) -> (Simulation, RuleSet, u64, InternedId) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=SOLD_UNIT\n\
         [SOLD_UNIT]\nStrength=100\nCost=100\n{unit_keys}\n"
    ));
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let id = sim
        .spawn_object("SOLD_UNIT", owner, 10, 10, 0, &rules)
        .expect("SOLD_UNIT spawns");
    sim.sound_events.take_for_test();
    let owner = sim.intern(owner);
    (sim, rules, id, owner)
}

/// Phobos `FootClass_Sell` hook 0x4D9F7B
/// (`Ext/Building/Hooks.Selling.cpp:18-21`): the unit type's `EVA.Sold`
/// replaces the stock `EVA_UnitSold` line for the owner's player.
#[test]
fn a_sold_unit_uses_its_types_eva_sold_line() {
    let (mut sim, rules, id, owner) = eva_sold_scene("EVA.Sold=EVA_CustomSold", "Americans");
    assert!(foot_on_sold(
        &mut sim,
        &rules,
        id,
        UninitContext::new(&rules)
    ));
    let events = sim.sound_events.take_for_test();
    assert!(
        events.iter().any(|event| matches!(
            event,
            SimSoundEvent::HouseEvaNamed { owner: actual, event }
                if *actual == owner && event == "EVA_CustomSold"
        )),
        "the replacement cue is emitted for the local owner: {events:?}"
    );
    assert!(!events.iter().any(|event| matches!(
        event,
        SimSoundEvent::HouseEva { event, .. } if *event == "EVA_UnitSold"
    )));
}

/// An absent `EVA.Sold` keeps the stock `EVA_UnitSold` line.
#[test]
fn a_sold_unit_without_eva_sold_keeps_the_stock_line() {
    let (mut sim, rules, id, owner) = eva_sold_scene("", "Americans");
    assert!(foot_on_sold(
        &mut sim,
        &rules,
        id,
        UninitContext::new(&rules)
    ));
    let events = sim.sound_events.take_for_test();
    assert!(
        events.iter().any(|event| matches!(
            event,
            SimSoundEvent::HouseEva { owner: actual, event }
                if *actual == owner && *event == "EVA_UnitSold"
        )),
        "the stock line is emitted: {events:?}"
    );
}

/// A unit sale scene for the Phobos `SellSound` hook: `audio` goes into
/// `[General]`/`[AudioVisual]` and `unit_keys` into the sold unit's section.
fn unit_sale_audio_scene(
    phobos: bool,
    audio: &str,
    unit_keys: &str,
) -> (Simulation, RuleSet, u64, InternedId) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPhobos={}\n{audio}\n[VehicleTypes]\n0=SOLD_UNIT\n\
         [SOLD_UNIT]\nStrength=100\nCost=100\n{unit_keys}\n",
        if phobos { "yes" } else { "no" }
    ));
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let id = sim
        .spawn_object("SOLD_UNIT", "Americans", 10, 10, 0, &rules)
        .expect("SOLD_UNIT spawns");
    sim.sound_events.take_for_test();
    let owner = sim.intern("Americans");
    (sim, rules, id, owner)
}

/// Phobos `FootClass_Sell` hook 0x4D9F7B
/// (`Ext/Building/Hooks.Selling.cpp:18-21`): the type's `SellSound` plays
/// with `PlayAt` at the sold unit's location, not the stock `PlayGlobal`.
#[test]
fn a_sold_unit_plays_its_types_sell_sound_at_its_location() {
    let (mut sim, rules, id, owner) = unit_sale_audio_scene(
        true,
        "[AudioVisual]\nSellSound=GlobalSell\n",
        "SellSound=TypeSell",
    );
    let position = sim.substrate.entities.get(id).unwrap().position;
    assert!(foot_on_sold(
        &mut sim,
        &rules,
        id,
        UninitContext::new(&rules)
    ));
    let events = sim.sound_events.take_for_test();
    assert!(
        events.iter().any(|event| matches!(
            event,
            SimSoundEvent::VocAt {
                sound_id,
                audible_to: Some([first, second]),
                rx,
                ry,
                sub_x,
                sub_y,
                ..
            } if sound_id.name_in(&rules) == "TypeSell"
                && *first == owner
                && *second == owner
                && *rx == position.rx()
                && *ry == position.ry()
                && *sub_x == position.sub_x()
                && *sub_y == position.sub_y()
        )),
        "the type cue is positional: {events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, SimSoundEvent::WallSold { .. }))
    );
}

/// Unset `SellSound` falls back to `[AudioVisual] SellSound=`; an explicit
/// `none` stores native `-1` and silences both cues.
#[test]
fn a_sold_unit_sell_sound_falls_back_to_global_and_none_silences() {
    let (mut sim, rules, id, owner) =
        unit_sale_audio_scene(true, "[AudioVisual]\nSellSound=GlobalSell\n", "");
    assert!(foot_on_sold(
        &mut sim,
        &rules,
        id,
        UninitContext::new(&rules)
    ));
    let events = sim.sound_events.take_for_test();
    assert!(events.iter().any(|event| matches!(
        event,
        SimSoundEvent::VocAt { sound_id, audible_to: Some([first, second]), .. }
            if sound_id.name_in(&rules) == "GlobalSell"
                && *first == owner
                && *second == owner
    )));

    let (mut sim, rules, id, _owner) = unit_sale_audio_scene(
        true,
        "[AudioVisual]\nSellSound=GlobalSell\n",
        "SellSound=none",
    );
    assert!(foot_on_sold(
        &mut sim,
        &rules,
        id,
        UninitContext::new(&rules)
    ));
    let events = sim.sound_events.take_for_test();
    assert!(!events.iter().any(|event| matches!(
        event,
        SimSoundEvent::VocAt { .. } | SimSoundEvent::WallSold { .. }
    )));
}

/// With Phobos off, the type key is cleared and the stock `PlayGlobal` path
/// still runs.
#[test]
fn phobos_off_keeps_the_stock_global_unit_sell_sound() {
    let (mut sim, rules, id, owner) = unit_sale_audio_scene(
        false,
        "[AudioVisual]\nSellSound=GlobalSell\n",
        "SellSound=TypeSell",
    );
    assert!(foot_on_sold(
        &mut sim,
        &rules,
        id,
        UninitContext::new(&rules)
    ));
    let events = sim.sound_events.take_for_test();
    assert!(events.iter().any(|event| matches!(
        event,
        SimSoundEvent::WallSold { receiver } if *receiver == owner
    )));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, SimSoundEvent::VocAt { .. }))
    );
}

/// A computer-owned unit's sale emits no EVA line even when its type sets
/// `EVA.Sold`.
#[test]
fn another_houses_sold_unit_stays_silent() {
    let (mut sim, rules, id, _owner) = eva_sold_scene("EVA.Sold=EVA_CustomSold", "Russians");
    assert!(foot_on_sold(
        &mut sim,
        &rules,
        id,
        UninitContext::new(&rules)
    ));
    let events = sim.sound_events.take_for_test();
    assert!(
        !events.iter().any(|event| matches!(
            event,
            SimSoundEvent::HouseEvaNamed { .. } | SimSoundEvent::HouseEva { .. }
        )),
        "a non-player owner hears no sale line: {events:?}"
    );
}
