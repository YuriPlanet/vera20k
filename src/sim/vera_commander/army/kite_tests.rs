//! Anti-aircraft units stepping back from slow fliers (`KiteAir=`).

use super::{KITE_MARGIN, step_back};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::{AiProfile, BrainTuning};
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::command::Command;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::vera_commander::model::{Profiles, distance_sq};
use crate::sim::vera_commander::{CommanderState, Dice, think};

/// A Flak Track (anti-aircraft only, reach 8), a slow one (reach 8, slower
/// than the Kirov), a short one (reach 4, inside the Kirov's danger), a
/// Kirov (bombs, reach 1) and a fast bomber, after the retail rules.
fn rules() -> RuleSet {
    RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [VehicleTypes]\n0=HTK\n1=SLOWAA\n2=SHORTAA\n\
         [AircraftTypes]\n0=ZEP\n1=FASTBOMB\n\
         [BuildingTypes]\n0=NAHAND\n\
         [NAHAND]\nStrength=500\nCost=500\nFactory=InfantryType\nOwner=Russians\nTechLevel=1\n\
         [Warheads]\n0=FlakWH\n1=BlimpHE\n\
         [HTK]\nStrength=180\nArmor=heavy\nCost=500\nSpeed=8\nSight=8\nPrimary=FlakTrackAAGun\n\
         [SLOWAA]\nStrength=180\nArmor=heavy\nCost=500\nSpeed=1\nSight=8\nPrimary=FlakTrackAAGun\n\
         [SHORTAA]\nStrength=180\nArmor=heavy\nCost=500\nSpeed=8\nSight=8\nPrimary=ShortAAGun\n\
         [ZEP]\nStrength=2000\nArmor=heavy\nCost=2000\nSpeed=2\nPrimary=BlimpBomb\n\
         [FASTBOMB]\nStrength=200\nArmor=light\nCost=1000\nSpeed=14\nPrimary=BlimpBomb\n\
         [FlakTrackAAGun]\nDamage=50\nROF=20\nRange=8\nProjectile=FlakProj\nWarhead=FlakWH\n\
         [ShortAAGun]\nDamage=50\nROF=20\nRange=4\nProjectile=FlakProj\nWarhead=FlakWH\n\
         [BlimpBomb]\nDamage=150\nROF=60\nRange=1.5\nProjectile=BombProj\nWarhead=BlimpHE\n\
         [FlakProj]\nAA=yes\nAG=no\n[BombProj]\n\
         [FlakWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [BlimpHE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap()
}

/// Where a unit of `unit` at `cell` steps back to from `fliers`.
fn step(
    profiles: &Profiles,
    interner: &crate::sim::intern::StringInterner,
    unit: &str,
    cell: (u16, u16),
    fliers: &[((u16, u16), &str)],
) -> Option<(u16, u16)> {
    let own = profiles.get(interner.get(unit).unwrap()).unwrap();
    let fliers: Vec<_> = fliers
        .iter()
        .map(|&(at, name)| (at, profiles.get(interner.get(name).unwrap()).unwrap()))
        .collect();
    step_back(own, cell, &fliers)
}

#[test]
fn a_unit_steps_out_of_the_danger_of_a_slow_flier_it_outranges() {
    let rules = rules();
    let mut sim = rival_arena_with_size(&rules, 11, 64);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let interner = sim.interner();
    let zep = profiles.get(interner.get("ZEP").unwrap()).unwrap();
    let danger = zep.ground_range + KITE_MARGIN;
    // A Kirov a cell away: back along the line from it, out of its danger
    // and within its own reach of 8.
    let to = step(&profiles, interner, "HTK", (20, 20), &[((21, 20), "ZEP")]).unwrap();
    assert!(to.0 < 20 && to.1 == 20, "{to:?}");
    let away = distance_sq(to, (21, 20));
    assert!(away > danger * danger && away < 8 * 8, "{to:?}");
    // Right under it: any way out, still in reach.
    let under = step(&profiles, interner, "HTK", (20, 20), &[((20, 20), "ZEP")]).unwrap();
    let away = distance_sq(under, (20, 20));
    assert!(away > danger * danger && away < 8 * 8, "{under:?}");
    // Between two Kirovs it steps away from both, sideways.
    let both = step(
        &profiles,
        interner,
        "HTK",
        (20, 20),
        &[((19, 20), "ZEP"), ((21, 20), "ZEP")],
    );
    assert!(both.is_some_and(|to| to.1 != 20), "{both:?}");
    // Out of its danger: it stands and fires.
    assert_eq!(
        step(&profiles, interner, "HTK", (20, 20), &[((26, 20), "ZEP")]),
        None
    );
    // Too slow to get away, outranged, or a flier faster than it: it stands.
    assert_eq!(
        step(
            &profiles,
            interner,
            "SLOWAA",
            (20, 20),
            &[((21, 20), "ZEP")]
        ),
        None
    );
    assert_eq!(
        step(
            &profiles,
            interner,
            "SHORTAA",
            (20, 20),
            &[((21, 20), "ZEP")]
        ),
        None
    );
    assert_eq!(
        step(
            &profiles,
            interner,
            "HTK",
            (20, 20),
            &[((21, 20), "FASTBOMB")]
        ),
        None
    );
}

/// A Flak Track the Kirov is about to bomb, in a whole think: with
/// `KiteAir=` it steps back out from under it, and no other order of that
/// think (here the army's attack move) sends it back; without, the army's
/// other orders leave it there.
#[test]
fn kite_air_pulls_a_flak_track_out_from_under_a_kirov() {
    let rules = rules();
    let mut sim = rival_arena_with_size(&rules, 41, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.set_input_delay_ticks(0);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    }
    sim.spawn_object("NAHAND", "Russians", 8, 8, 0, &rules)
        .unwrap();
    let flak = sim
        .spawn_object("HTK", "Russians", 30, 30, 0, &rules)
        .unwrap();
    let kirov = (29, 29);
    sim.spawn_object("ZEP", "Americans", kirov.0, kirov.1, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let step_back_order = |kite_air: bool| {
        let tuning = BrainTuning {
            kite_air,
            ..BrainTuning::default()
        };
        let mut state = CommanderState::default();
        think(
            &sim,
            &rules,
            &profiles,
            &tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        )
        .into_iter()
        .flatten()
        .find_map(|envelope| match envelope.payload {
            Command::Move {
                entity_id,
                target_rx,
                target_ry,
            } if entity_id == flak => Some((target_rx, target_ry)),
            _ => None,
        })
        .filter(|&to| {
            let away = distance_sq(to, kirov);
            away > distance_sq((30, 30), kirov) && away < 8 * 8
        })
    };
    let to = step_back_order(true);
    assert!(
        to.is_some_and(|to| to.0 > 30 && to.1 > 30),
        "it steps back away from the Kirov: {to:?}"
    );
    assert_eq!(step_back_order(false), None);
    // The step back is held: no later order of the same think sends it back.
    let tuning = BrainTuning {
        kite_air: true,
        ..BrainTuning::default()
    };
    let mut state = CommanderState::default();
    let orders: Vec<Command> = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    )
    .into_iter()
    .flatten()
    .map(|envelope| envelope.payload)
    .filter(|command| {
        let text = format!("{command:?}");
        text.contains(&format!("entity_id: {flak},"))
            || text.contains(&format!("attacker_id: {flak},"))
    })
    .collect();
    assert_eq!(orders.len(), 1, "only the step back: {orders:?}");
}

/// A Flak Track under a Kirov whose only way back is water: with
/// `KiteAir=` it is not sent into the water; it stands and fires.
#[test]
fn kite_air_sends_no_unit_into_water() {
    let rules = rules();
    let mut sim = rival_arena_with_size(&rules, 41, 48);
    // Everything beyond the Flak Track, away from the Kirov, is water.
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        48,
        (31..48).flat_map(|y| (31..48).map(move |x| (x, y))),
    );
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.set_input_delay_ticks(0);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    }
    sim.spawn_object("NAHAND", "Russians", 8, 8, 0, &rules)
        .unwrap();
    let flak = sim
        .spawn_object("HTK", "Russians", 30, 30, 0, &rules)
        .unwrap();
    sim.spawn_object("ZEP", "Americans", 29, 29, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning {
        kite_air: true,
        ..BrainTuning::default()
    };
    let mut state = CommanderState::default();
    let moves: Vec<(u16, u16)> = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    )
    .into_iter()
    .flatten()
    .filter_map(|envelope| match envelope.payload {
        Command::Move {
            entity_id,
            target_rx,
            target_ry,
        } if entity_id == flak => Some((target_rx, target_ry)),
        _ => None,
    })
    .collect();
    assert!(
        moves.iter().all(|&(x, y)| x < 31 || y < 31),
        "no order into the water: {moves:?}"
    );
}
