//! Pick a launch coast for the current ship, or the first planned ship when idle.
use super::*;
use crate::rules::object_type::FactoryType;
use crate::sim::ai_unit_choice::UnitChoiceKind;

/// Enemies tried per yard and think for one its ships could fire on.
const MOST_TARGETS: usize = 32;

pub(in super::super) fn is_yard(p: &Profile) -> bool {
    p.naval_factory && p.factory == Some(FactoryType::UnitType)
}

#[derive(Debug, PartialEq, Eq)]
pub(in super::super) enum Interest {
    SharedCoast,
    EnemyNavy,
}

/// Classify the proposed yard's water. Match shore_yard_site for land
/// facilities, but require a navigable route to a ship or shipyard.
pub(in super::super) fn interest(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    water: (u16, u16),
) -> Option<Interest> {
    let sea = reach_at(sim, MovementZone::Water, water)?;
    let valuable = |p: &Profile| !p.naval && (p.refinery || p.construction_yard || p.factory.is_some());
    let mut targets = 0;
    for e in view.contacts() {
        let Some(p) = profiles.get(e.type_id) else { continue };
        if is_yard(p) || (p.kind == Kind::Naval && (p.hits_ground() || p.hits_air())) {
            let center = if is_yard(p) {
                (e.cell.0.saturating_add(p.foundation.0 / 2), e.cell.1.saturating_add(p.foundation.1 / 2))
            } else {
                e.cell
            };
            if reaches(sim, sea, center, 0) {
                return Some(Interest::EnemyNavy);
            }
        } else if targets < 2 && e.kind.building() && valuable(p) && reaches(sim, sea, e.cell, 14) {
            targets += 1;
        }
    }
    // Either several enemy facilities or a shore important to both economies.
    let shared = targets >= 2 || (targets == 1 && view.own.iter().any(|u| {
        profiles.get(u.type_id).is_some_and(valuable) && reaches(sim, sea, u.cell, 14)
    }));
    shared.then_some(Interest::SharedCoast)
}

pub(in super::super) fn bombardment(p: &Profile) -> bool {
    p.kind == Kind::Naval && p.hits_land && p.speed > 0
        && p.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE
        && p.rate_vs_buildings() > 0
}

pub(in super::super) fn line_ship(p: &Profile) -> bool {
    p.kind == Kind::Naval && p.hits_ships && p.hits_ground() && !p.only_submerged
        && p.speed > 0 && p.ground_range > 0 && !p.parasite && !bombardment(p)
}

/// Count only ready surface combatants in this sea. A ship protecting
/// a disconnected port cannot cover a new launch here.
pub(in super::super) fn needs_patrol(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    water: (u16, u16),
    wanted: usize,
) -> bool {
    let ready = view.army().filter(|u| {
        u.kind == Kind::Naval && !u.docked
            && profiles.get(u.type_id).is_some_and(|p| line_ship(p) && u.hp > p.hp / 3)
            && counterbattery::same_sea(sim, water, u.cell)
    }).take(wanted).count();
    ready < wanted && interest(sim, view, profiles, water).is_some()
}

pub(in super::super) fn select_primary_yard(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    current: Option<InternedId>,
    planned: Option<i32>,
    orders: &mut Orders<'_>,
) {
    let Some(ship) = current.and_then(|id| profiles.get(id)).or_else(|| {
        let index = usize::try_from(planned?).ok()?;
        profiles
            .production_candidates(UnitChoiceKind::NavalUnit)
            .iter()
            .find(|entry| entry.0 == index)
            .map(|entry| profiles.profile_at(entry.2))
    }) else {
        return;
    };
    // Amphibious transports have their own pickup and landing routes.
    if ship.kind != Kind::Naval {
        return;
    }
    let primary = |id| sim.production().is_primary_factory(id);
    let best = view
        .own
        .iter()
        .filter_map(|yard| {
            let p = profiles.get(yard.type_id)?;
            if !is_yard(p) {
                return None;
            }
            let e = sim.entities().get(yard.id)?;
            if !e.building_online() || e.in_construction_bstate() {
                return None;
            }
            let from = zone_cell(sim, MovementZone::Water, yard.cell)?;
            let sea = reach_at(sim, MovementZone::Water, from)?;
            let mut exposed = false;
            let mut near = Vec::new();
            for target in &view.seen {
                let Some(t) = profiles.get(target.type_id) else {
                    continue;
                };
                let dist = isqrt(distance_sq(yard.cell, target.cell));
                exposed |= t.hits_ships && t.ground_range > 0 && dist <= t.ground_range + 2;
                let range = if target.kind == Kind::Air && ship.air_range > 0 {
                    ship.air_range
                } else if t.naval
                    && (if t.underwater {
                        ship.hits_submerged
                    } else {
                        ship.hits_ships
                    })
                {
                    ship.ground_range
                } else if !t.naval
                    && target.kind.building()
                    && ship.hits_land
                    && !t.is_wall
                    && !t.is_insignificant
                {
                    ship.ground_range.max(ship.siege_range)
                } else {
                    continue;
                };
                if !target.invulnerable {
                    near.push((dist, target.cell, range.clamp(2, 32)));
                }
            }
            // Each miss searches the whole range round the target, so try
            // only the nearest ones.
            near.sort_unstable();
            let nearest = near
                .into_iter()
                .take(MOST_TARGETS)
                .find(|&(_, cell, range)| reaches(sim, sea, cell, range))
                .map(|(dist, _, _)| dist);
            // Launch the opening patrol in the sea that requested it.
            let patrol = line_ship(ship) && needs_patrol(sim, view, profiles, from, 2);
            let distance = nearest.or_else(|| patrol.then_some(i32::MAX / 2))?;
            Some((
                exposed,
                !patrol,
                distance + if primary(yard.id) { 0 } else { 4 },
                !primary(yard.id),
                yard.id,
            ))
        })
        .min();
    if let Some((_, _, _, true, entity_id)) = best {
        orders.push([Command::TogglePrimaryFactory { entity_id }]);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn switch_only_to_the_sea_with_a_reachable_ship() {
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Water]\nFloat=100%\n[BuildingTypes]\n0=YARD\n[YARD]\nFactory=UnitType\nNaval=yes\nStrength=500\n[VehicleTypes]\n0=BOAT\n[BOAT]\nStrength=400\nSpeed=6\nMovementZone=Water\nSpeedType=Float\nNaval=yes\nPrimary=Gun\n[Gun]\nDamage=40\nROF=20\nRange=5\nProjectile=Shell\nWarhead=AP\n[Shell]\nAG=yes\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    flood(
        &mut sim,
        &rules,
        64,
        (0..64).flat_map(|y| (12..39).chain(40..54).map(move |x| (x, y))),
    );
    for x in [18, 19] {
        sim.spawn_object("BOAT", "Russians", x, 22, 0, &rules).unwrap();
    }
    let owner = sim.interner().get("Russians").unwrap();
    let ids = [16, 44].map(|x| {
        sim.spawn_object("YARD", "Russians", x, 24, 0, &rules)
            .unwrap()
    });

    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let boat = sim.interner().get("BOAT");
    view.seen.push(Seen {
        id: 99,
        owner: sim.interner().get("Americans").unwrap(),
        type_id: boat.unwrap(),
        kind: Kind::Naval,
        cell: (40, 40),
        hp: 400,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    assert_eq!(interest(&sim, &view, &profiles, (16, 24)), None);
    assert_eq!(interest(&sim, &view, &profiles, (44, 24)), Some(Interest::EnemyNavy));
    // Only one column of land separates the enemy from the first sea.
    // Two ships in the first sea cannot patrol the second one.
    assert!(needs_patrol(&sim, &view, &profiles, (44, 24), 2));
    let mut nearby = view.seen[0].clone();
    nearby.id = 100;
    nearby.cell = (26, 24);
    view.seen.push(nearby);
    assert!(!needs_patrol(&sim, &view, &profiles, (16, 24), 2));
    let run = |s: &Simulation, current| {
        let mut orders = Orders::new(owner, 1, 0);
        select_primary_yard(s, &view, &profiles, current, Some(0), &mut orders);
        orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|e| e.payload)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        run(&sim, boat),
        vec![Command::TogglePrimaryFactory { entity_id: ids[1] }]
    );
    assert_eq!(run(&sim, None), run(&sim, boat));
    sim.production_mut_for_test().clear_primary_factory(ids[0]);
    sim.production_mut_for_test().mark_primary_factory(ids[1]);
    assert!(run(&sim, boat).is_empty());
}
