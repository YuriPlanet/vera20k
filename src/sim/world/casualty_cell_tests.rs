//! What a casualty still covers in its cell while its body or wreck stays
//! marked. The killing hit's Detach_All(1) (`0x005F57A7..0x005F57AF`) has the
//! object before it in the cell's list link past it (`0x005F5230`); a casualty
//! at the head of the list has no such object and stays in the way.

use super::Simulation;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, discover, rival_arena};
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, TargetKind};
use crate::sim::movement::locomotor::MovementLayer::Ground;
use crate::sim::occupancy::CellListInsertion;
use crate::sim::world::FrameEffects;
use crate::sim::world::techno_ai::{ObjectAiCtx, passive_acquire_step};

const CELL: (u16, u16) = (12, 10);

fn rules() -> RuleSet {
    let art = IniFile::from_str("[HUT]\nFoundation=2x1\n");
    let ini = clear_ground_ini(
        "[InfantryTypes]\n0=E1\n1=E2\n[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=HUT\n\
         [WeaponTypes]\n0=RIFLE\n[Projectiles]\n0=SHOT\n[Warheads]\n0=SA\n\
         [E1]\nStrength=100\nArmor=none\nSpeed=4\nCrushable=yes\nPrimary=RIFLE\n\
         [E2]\nStrength=100\nArmor=none\nSpeed=4\nCrushable=yes\n\
         [TANK]\nStrength=300\nArmor=heavy\nCrusher=yes\nSpeed=4\n\
         [HUT]\nStrength=100\nArmor=wood\nExplodes=yes\n\
         [RIFLE]\nDamage=10\nROF=20\nRange=6\nProjectile=SHOT\nWarhead=SA\nSpeed=100\n\
         [SHOT]\nInviso=yes\nImage=none\n\
         [SA]\nInfDeath=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap()
}

/// The production receiver kills `id` with an `InfDeath=1` warhead, which
/// leaves an infantryman's body in his cell for the Die1 sequence.
fn kill(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    let warhead = sim.interner.intern("SA");
    sim.commit_direct_damage_receiver(
        rules,
        None,
        EntityDamageEvent::direct_receiver(
            id,
            1000,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        ),
        &mut FrameEffects::default(),
    );
}

fn listed(sim: &Simulation) -> Vec<u64> {
    sim.occupancy()
        .get(CELL.0, CELL.1)
        .map_or_else(Vec::new, |cell| cell.snapshot_layer(Ground))
}

/// The target `scout`'s next passive scan holds.
fn scan(sim: &mut Simulation, rules: &RuleSet, scout: u64) -> Option<TargetKind> {
    sim.session.set_binary_frame_for_test(100);
    sim.substrate
        .entities
        .passive_scan_mut_for_test(scout)
        .unwrap()
        .timer_mut_for_test()
        .clear();
    passive_acquire_step(sim, scout, rules, &mut ObjectAiCtx::default());
    sim.substrate.entities.attack_target_of(scout)
}

/// An American in a cell with two Russians, the first of whom is shot.
/// `ahead` puts the American before the casualty in the cell's list.
fn next_target(ahead: bool) -> (Option<TargetKind>, u64, u64) {
    let rules = rules();
    let mut sim = rival_arena(&rules, 0x5F5230);
    let mut spawn = |name, house, x| sim.spawn_object(name, house, x, CELL.1, 0, &rules).unwrap();
    let scout = spawn("E1", "Americans", 9);
    let survivor = spawn("E2", "Russians", CELL.0);
    let casualty = spawn("E2", "Russians", CELL.0);
    // Walking into the cell links him at the head of its list.
    let friend = ahead.then(|| spawn("E2", "Americans", 14));
    if let Some(friend) = friend {
        let position = sim.substrate.entities.get(casualty).unwrap().position;
        sim.substrate.entities.get_mut(friend).unwrap().position = position;
        sim.occupancy_mut().remove(14, CELL.1, friend);
        let order = CellListInsertion::PrependNonBuilding;
        sim.occupancy_mut()
            .add(CELL.0, CELL.1, friend, Ground, None, order);
    }
    for id in [survivor, casualty] {
        discover(&mut sim, id);
    }
    let owner = sim.substrate.entities.get(scout).unwrap().owner();
    sim.fog.mark_visible_for_owner(owner, CELL.0, CELL.1);
    assert_eq!(
        listed(&sim),
        friend
            .into_iter()
            .chain([casualty, survivor])
            .collect::<Vec<_>>()
    );
    assert_eq!(
        scan(&mut sim, &rules, scout),
        Some(TargetKind::Entity(casualty))
    );

    kill(&mut sim, &rules, casualty);
    let (_, hot) = sim.substrate.entities.get_with_hot(casualty).unwrap();
    assert_eq!(hot.health().current(), 0);
    assert!(
        hot.status().cell_marked(),
        "the body still lies in the cell"
    );
    (scan(&mut sim, &rules, scout), casualty, survivor)
}

#[test]
fn a_body_behind_another_soldier_no_longer_shields_the_enemy_behind_it() {
    let (target, _, survivor) = next_target(true);
    assert_eq!(target, Some(TargetKind::Entity(survivor)));
}

#[test]
fn a_body_at_the_head_of_its_cell_still_shields_the_enemy_behind_it() {
    let (target, _, _) = next_target(false);
    assert_eq!(target, None);
}

#[test]
fn a_tank_crushes_the_living_and_passes_over_the_body_between_them() {
    use crate::sim::movement::PerCellReason;
    let rules = rules();
    let mut sim = rival_arena(&rules, 0x7416A0);
    let men: Vec<u64> = (0..3)
        .map(|_| {
            sim.spawn_object("E2", "Americans", CELL.0, CELL.1, 0, &rules)
                .unwrap()
        })
        .collect();
    let [last, casualty, first] = men[..] else {
        unreachable!()
    };
    kill(&mut sim, &rules, casualty);
    let tank = sim
        .spawn_object("TANK", "Russians", 9, CELL.1, 0, &rules)
        .unwrap();
    let position = sim.substrate.entities.get(casualty).unwrap().position;
    for id in [first, last, tank] {
        sim.substrate.entities.get_mut(id).unwrap().position = position;
    }
    sim.per_cell_process(
        tank,
        PerCellReason::Arrival,
        &rules,
        None,
        &mut FrameEffects::default(),
    )
    .unwrap();
    let on_map = |id| sim.substrate.entities.is_object_alive(id);
    assert!(!on_map(first) && !on_map(last), "both are crushed");
    assert!(on_map(casualty), "the body plays out its death");
}

/// An `Explodes=` building stands at Health 0 until its next update. Here
/// is the wreck of a two-cell one with a vehicle on one of its cells: only
/// that cell loses its building, for debris (`0x00439CAD`) and for the entry,
/// shell and placement queries that ask the same `0x0047C520`.
#[test]
fn debris_passes_a_wreck_only_where_something_stands_before_it() {
    use crate::sim::bounce::BounceTerrain;
    use glam::IVec3;
    let rules = rules();
    let mut sim = rival_arena(&rules, 0x439CAD);
    let hut = sim
        .spawn_object("HUT", "Russians", CELL.0, CELL.1, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("TANK", "Russians", 9, CELL.1, 0, &rules)
        .unwrap();
    sim.occupancy_mut().add(
        CELL.0,
        CELL.1,
        tank,
        Ground,
        None,
        CellListInsertion::PrependNonBuilding,
    );
    let hits_building = |sim: &Simulation, rx: u16| {
        let terrain = super::bounce_terrain::ResolvedBounceTerrain {
            occupancy: sim.occupancy(),
            entities: sim.entities(),
            interner: &sim.interner,
            terrain: sim.map.resolved_terrain.as_ref(),
            overlays: sim.map.overlay_grid.as_ref(),
            rules: &rules,
        };
        let centre = |cell: u16| i32::from(cell) * 256 + 128;
        let cell = terrain.select_cell(IVec3::new(centre(rx), centre(CELL.1), 0));
        terrain.has_bounce_surface(&cell)
    };
    assert!(hits_building(&sim, CELL.0) && hits_building(&sim, CELL.0 + 1));

    kill(&mut sim, &rules, hut);
    let status = sim.substrate.entities.status(hut).unwrap();
    assert!(status.cell_marked(), "the wreck still stands");
    assert!(!hits_building(&sim, CELL.0));
    assert!(hits_building(&sim, CELL.0 + 1));
}
