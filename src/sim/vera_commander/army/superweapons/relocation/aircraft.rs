//! A displaced aircraft may survive. Count only an actual sinking or
//! the aircraft under the incoming footprints, never both airfields.
use super::*;
use std::collections::BTreeMap;

pub(in super::super) fn attack(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
) -> Option<Removal> {
    // The alternate warp uses its own eligibility and collision rules.
    if rules.ares() {
        return None;
    }
    let query = crate::map::resolved_terrain::NativeCellQuery::isolated(sim.resolved_terrain()?);
    let mut planes = BTreeMap::new();
    let mut blocked = BTreeSet::new();
    let mut extra = BTreeSet::new();
    let mut floating = BTreeSet::new();
    for e in view.contacts().filter(|e| !e.kind.building()) {
        let Some(profile) = profiles.get(e.type_id) else {
            blocked.insert(e.cell);
            continue;
        };
        // A previous click may already have claimed a victim. Until
        // impact, it still looks like an available parked aircraft.
        if let Some(warp) = sim.entities().get(e.id).and_then(|u| u.chrono_warp())
            && warp.latched()
        {
            let dst = warp.destination();
            let cell = vera20k_util::util::lepton::LEPTONS_PER_CELL_I32;
            if let (Ok(x), Ok(y)) = (u16::try_from(dst.x / cell), u16::try_from(dst.y / cell)) {
                blocked.insert((x, y));
            }
        }
        let parked = profile.airport_bound
            && profile.cost > 0
            && !profile.naval
            && !profile.organic
            && sim
                .interner()
                .object_type(e.type_id, rules)
                .is_some_and(|ty| ty.speed_type == crate::rules::locomotor_type::SpeedType::Winged)
            && e.hp > 0
            && !e.invulnerable
            && !e.on_bridge
            && sim
                .entities()
                .get_with_status(e.id)
                .is_some_and(|(unit, status)| {
                    unit.category().is_aircraft()
                        && status.cell_marked()
                        && !status.is_warped_out()
                        && !unit.chrono_warp_latch()
                        && !unit.is_warping_in()
                        && unit.navigation.nav_com().is_none()
                        && crate::sim::movement::air_movement::queried_flight_height(
                            unit,
                            false,
                            Some(&query),
                        ) == 0
                });
        if !parked || planes.insert(e.cell, i64::from(profile.cost)).is_some() {
            extra.insert(e.cell);
        } else if rules.chrono_floats_amphibious()
            && matches!(
                profile.zone,
                MovementZone::Amphibious
                    | MovementZone::AmphibiousCrusher
                    | MovementZone::AmphibiousDestroyer
                    | MovementZone::WaterBeach
            )
        {
            floating.insert(e.cell);
        }
    }
    // An adjacent enemy pedestrian cannot prevent a collision on a
    // different tile. Avoid moving bystanders or scoring a stacked cell.
    planes.retain(|cell, _| !extra.contains(cell));
    if planes.len() < 2 {
        return None;
    }
    blocked.extend(
        view.own
            .iter()
            .filter(|u| !u.kind.building())
            .map(|u| u.cell),
    );
    blocked.extend(
        view.allies
            .iter()
            .filter(|a| !a.category.is_structure())
            .map(|a| a.cell),
    );
    let clear = |c| grid::square(c).all(|p| !blocked.contains(&p));
    let terrain = sim.resolved_terrain()?;
    let sea = find_square(view, |c| {
        pure_terrain(sim, c, true)
            && clear(c)
            && grid::square(c).all(|p| {
                !planes.contains_key(&p)
                    && terrain.cell(p.0, p.1).is_some_and(|cell| {
                        cell.land_type == crate::rules::terrain_rules::LandType::Water.as_index()
                    })
            })
    });
    choose(&planes, &extra, &floating, clear, sea)
}

fn choose(
    planes: &BTreeMap<Square, i64>,
    extra: &BTreeSet<Square>,
    floating: &BTreeSet<Square>,
    clear: impl Fn(Square) -> bool,
    sea: Option<Square>,
) -> Option<Removal> {
    planes
        .keys()
        .copied()
        .filter(|&src| clear(src) && grid::square(src).all(|at| !extra.contains(&at)))
        .filter_map(|src| {
            let mut offsets = Vec::new();
            let mut value = 0;
            for (x, y) in grid::square(src) {
                if let Some(cost) = planes.get(&(x, y)) {
                    value += cost;
                    offsets.push((
                        (i32::from(x) - i32::from(src.0)) as i16,
                        (i32::from(y) - i32::from(src.1)) as i16,
                    ));
                }
            }
            if offsets.len() < 2 {
                return None;
            }
            let (dest, gain, action) = if let Some(water) = sea
                && !grid::square(src).any(|c| floating.contains(&c))
            {
                (water, value, "sinks")
            } else {
                let (dst, worth) = best_impact(&offsets, planes, |c| {
                    (c.0.abs_diff(src.0) > 2 || c.1.abs_diff(src.1) > 2) && clear(c)
                })?;
                (dst, worth, "collides")
            };
            (gain >= MIN_CLUSTER_VALUE).then_some(((src, gain, offsets.len()), dest, action))
        })
        .max_by_key(|&((_, gain, _), _, _)| gain)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn parked_aircraft_are_worth_only_the_losses_the_warp_can_cause() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    use crate::sim::superweapon::SuperWeaponInstance;
    use crate::sim::vera_commander::army::tests::{engineer_at, huts_view};
    let mut rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Water]\nFloat=100%\nTrack=0%\n[AircraftTypes]\n0=Wing\n1=Second\n2=Free\n\
         [Wing]\nLocomotor={0}\nAirportBound=yes\nAmmo=2\nSpeed=14\nStrength=250\nCost=1200\n\
         [Second]\nLocomotor={0}\nMovementZone=Amphibious\nAirportBound=yes\nAmmo=1\nSpeed=12\nStrength=300\nCost=1200\n\
         [Free]\nLocomotor={0}\nAirportBound=no\nAmmo=1\nSpeed=12\nStrength=300\nCost=1200\n\
         [SuperWeaponTypes]\n0=A\n1=B\n2=C\n3=Sphere\n4=Warp\n\
         [A]\nType=NoEffect\n[B]\nType=NoEffect\n[C]\nType=NoEffect\n\
         [Sphere]\nType=ChronoSphere\nRechargeTime=1\nPreClick=yes\n\
         [Warp]\nType=ChronoWarp\nRechargeTime=1\nPostClick=yes\nPreDependent=ChronoSphere\n",
        LocomotorKind::Fly.clsid()
    )))
    .unwrap();
    for sea in [false, true] {
        let mut sim = rival_arena_with_size(&rules, 7, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        if sea {
            flood(
                &mut sim,
                &rules,
                64,
                (36..50).flat_map(|x| (16..40).map(move |y| (x, y))),
            );
        }
        let owner = sim.interner().get("Americans").unwrap();
        let enemy = sim.interner().get("Russians").unwrap();
        let mut v = huts_view(0, vec![], vec![]);
        v.owner = owner;
        v.map_size = (64, 64);
        for x in if sea {
            vec![16, 17]
        } else {
            vec![16, 17, 30, 31]
        } {
            let name = if x % 2 == 0 { "Wing" } else { "Second" };
            let id = sim
                .spawn_object(name, "Russians", x, 24, 0, &rules)
                .unwrap();
            v.seen.push(Seen {
                id,
                owner: enemy,
                kind: Kind::Air,
                type_id: sim.interner().get(name).unwrap(),
                hp: 200,
                cell: (x, 24),
                on_bridge: false,
                cargo: vec![],
                invulnerable: false,
            });
        }
        let profiles = Profiles::new(sim.interner(), &rules);
        let id = v.seen[0].id;
        let initial = v.seen[0].type_id;
        v.seen[0].type_id = sim.interner().get("Free").unwrap();
        assert!(attack(&sim, &rules, &v, &profiles).is_none());
        v.seen[0].type_id = initial;
        sim.entities_mut_for_test()
            .get_mut(id)
            .unwrap()
            .position
            .put_z(500);
        assert!(attack(&sim, &rules, &v, &profiles).is_none());
        sim.entities_mut_for_test()
            .get_mut(id)
            .unwrap()
            .position
            .put_z(0);
        v.own.push(engineer_at(100, (16, 24)));
        assert!(attack(&sim, &rules, &v, &profiles).is_none());
        v.own.clear();
        rules.general.fix_original_bugs = true;
        if sea {
            assert!(
                attack(&sim, &rules, &v, &profiles).is_none(),
                "a floating aircraft survives"
            );
        }
        rules.general.fix_original_bugs = false;
        let ((src, gain, _), dst, _) = attack(&sim, &rules, &v, &profiles).expect("parked pair");
        assert_eq!(gain, 2400);
        let mut orders = Orders::new(owner, 0, 0);
        for (name, at) in [("Sphere", src), ("Warp", dst)] {
            let sw = sim.interner().get(name).unwrap();
            let mut inst = SuperWeaponInstance::new(sw, owner, 0);
            inst.set_is_active_for_test(true);
            inst.set_is_ready_for_test(true);
            crate::sim::commander_bridge::fixtures::insert_super_weapon(&mut sim, owner, sw, inst);
            orders.launch_super_weapon(sw, at);
        }
        let mut launches = orders.into_groups();
        let mut claims = vec![];
        allied::claim_removal(&sim, &rules, owner, &mut launches, &mut claims);
        assert_eq!(launches.len(), 2);
        let mut other = launches.clone();
        sim.house_alliances_mut_for_test()
            .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
        allied::claim_removal(&sim, &rules, enemy, &mut other, &mut claims);
        assert!(
            other.is_empty(),
            "keep the second charge when both choose this source"
        );
        sim.house_alliances_mut_for_test().clear();
        sim.apply_house_order_groups(
            launches,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        for _ in 0..240 {
            sim.advance_tick(&[], Some(&rules), None, None, 33);
        }
        for plane in &v.seen {
            assert_eq!(
                sim.entities().is_alive(plane.id),
                !sea && grid::inside(plane.cell, src),
                "sea={sea} plane={:?}",
                plane.cell
            );
        }
    }
}
