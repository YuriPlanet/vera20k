//! Match the destination to the carrier's facing before issuing a warp.
use super::*;
use crate::rules::object_type::FactoryType;
type Cell = (u16, u16);

fn lined_up(from: Cell, exit: Cell, door: Cell) -> bool {
    distance_sq(exit, door) <= 4 && distance_sq(exit, door) < distance_sq(from, door)
}

pub(super) fn delivery(
    sim: &Simulation,
    rules: &RuleSet,
    v: &View,
    m: &Memory,
    p: &Profiles,
    s: &ArmyState,
    power: &crate::rules::superweapon_type::SuperWeaponType,
) -> Option<(u64, Cell, Cell)> {
    if rules.ares_form() {
        let custom = rules.super_weapon_metadata(&power.id)?;
        let (w, h) = custom.launch().range();
        if custom.launch().chronosphere().kill_cargo
            || !((w < 0.0 && h < 0) || (w == 3.0 && h == 3))
        {
            return None;
        }
    }
    let us = sim.houses().get(&v.owner)?;
    let obstacles = std::cell::OnceCell::new();
    let mut best = None;
    for r in &s.insertions {
        if !r.spy || !r.boarded || r.released.is_some() || r.turning.is_some() {
            continue;
        }
        let (Some(u), Some(e)) = (v.unit(r.carrier), v.contact(r.target)) else {
            continue;
        };
        let (Some(car), Some(site)) = (p.get(u.type_id), p.get(e.type_id)) else {
            continue;
        };
        if !insertion::carrier(car, u.kind, true)
            || u.invulnerable
            || u.docked
            || u.airborne
            || u.on_bridge
            || car.naval
            || car.flies
            || !e.kind.building()
            || !site.spyable
            || e.invulnerable
            || !v.enemies.contains(&e.owner)
            || distance_sq(u.cell, e.cell) < 20 * 20
            || !sim
                .entities()
                .get(u.id)
                .and_then(|o| o.passenger_role().cargo())
                .is_some_and(|c| c.passengers() == [r.passenger])
            || sim
                .interner()
                .object_type(u.type_id, rules)
                .is_none_or(|ty| {
                    (ty.organic && !ty.teleporter)
                        || rules.ares_form()
                            && (!ty.ares_chronoshift().allow || !ty.warpable || ty.organic)
                })
        {
            continue;
        }
        let rank = match site.factory {
            Some(FactoryType::UnitType) if !us.veteran_units() && !site.naval_factory => 3,
            Some(FactoryType::InfantryType) if !us.veteran_infantry() => 2,
            _ if site.is_tech_building => 1,
            _ => continue,
        };
        // The source footprint must not take bystanders or crush infantry.
        if v.own
            .iter()
            .any(|o| o.id != u.id && !o.kind.building() && grid::inside(o.cell, u.cell))
            || v.allies.iter().any(|o| grid::inside(o.cell, u.cell))
            || v.contacts().any(|o| grid::inside(o.cell, u.cell))
        {
            continue;
        }
        let blocks = obstacles.get_or_init(|| LandingObstacles::read(sim, rules, v, m, false));
        for dx in -3..=3i16 {
            for dy in -3..=3i16 {
                let (Some(x), Some(y)) = (
                    e.cell.0.checked_add_signed(dx),
                    e.cell.1.checked_add_signed(dy),
                ) else {
                    continue;
                };
                let at = (x, y);
                if !is_clear_land_3x3(sim, rules, v, blocks, at) {
                    continue;
                }
                let Some((exit, far)) = crate::sim::commander_bridge::passenger_exit_at(
                    sim,
                    rules,
                    u.id,
                    r.passenger,
                    at,
                ) else {
                    continue;
                };
                if !lined_up(at, exit, e.cell)
                    || distance_sq(far, e.cell) >= distance_sq(exit, e.cell)
                    || v.enemies.iter().any(|&h| {
                        [exit, far]
                            .into_iter()
                            .any(|c| sim.fog().detects_disguise_for_house(h, c.0, c.1))
                    })
                    || v.contacts().any(|guard| {
                        p.get(guard.type_id).is_some_and(|g| {
                            g.detect_disguise
                                && distance_sq(guard.cell, exit)
                                    <= tactics::patrol_range(sim, rules, guard).pow(2)
                        })
                    })
                {
                    continue;
                }
                let key = (-rank, distance_sq(exit, e.cell), u.id, u.cell, at);
                if best.is_none_or(|old| key < old) {
                    best = Some(key);
                }
            }
        }
    }
    best.map(|(_, _, id, src, at)| (id, src, at))
}

#[test]
fn use_the_real_rear_exit_only_when_it_shortens_the_final_dash() {
    assert!(lined_up((20, 20), (21, 20), (22, 20)));
    assert!(!lined_up((20, 20), (19, 20), (22, 20)));
    assert!(!lined_up((20, 20), (21, 20), (24, 20)));
}
