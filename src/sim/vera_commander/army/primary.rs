//! Choose land exits when updating the rally. Toggling an existing primary
//! clears the flag, so only send a change to another producer.
use super::*;
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::production::{ProductionCategory, ProductionState, can_select_factory_primary};
use crate::sim::world::entity_object_type;

pub(super) struct LandFactories<'a> {
    pub entities: &'a EntityStore,
    pub interner: &'a StringInterner,
    pub production: &'a ProductionState,
    pub zones: &'a ZoneGrid,
    pub rules: &'a RuleSet,
}

impl LandFactories<'_> {
    pub(super) fn select(
        &self,
        view: &View,
        profiles: &Profiles,
        rally: (u16, u16),
        producers: &[u64],
        orders: &mut Orders<'_>,
        eligible: impl Fn(ProductionCategory, crate::sim::intern::InternedId) -> Vec<u64>,
    ) {
        for (factory, category, default_zone) in [
            (
                FactoryType::InfantryType,
                ProductionCategory::Infantry,
                MovementZone::Infantry,
            ),
            (
                FactoryType::UnitType,
                ProductionCategory::Vehicle,
                MovementZone::Normal,
            ),
        ] {
            let group = producers
                .iter()
                .filter_map(|&id| view.unit(id))
                .filter(|u| {
                    profiles
                        .get(u.type_id)
                        .is_some_and(|p| p.factory == Some(factory) && !p.naval_factory)
                });
            if group.clone().nth(1).is_none() {
                continue;
            }
            let pending = self
                .production
                .factories()
                .view(view.owner, category)
                .and_then(|queue| queue.object)
                .map(|unit| unit.type_id);
            // A captured factory can have a different roster. Keep the
            // current primary if no factory admits the product in progress.
            let allowed = pending.map(|id| eligible(category, id));
            let zone = pending
                .and_then(|id| profiles.get(id))
                .filter(|p| {
                    !p.flies
                        && !matches!(
                            p.zone,
                            MovementZone::Water
                                | MovementZone::WaterBeach
                                | MovementZone::Fly
                                | MovementZone::Invalid
                        )
                })
                .map_or(default_zone, |p| p.zone);
            // The primary outlasts the current order. An amphibious
            // product must not move subsequent land units across a channel.
            let access = |zone| {
                let map = self.zones.map_for(zone)?;
                let component = map.zone_at(rally.0, rally.1, MovementLayer::Ground);
                (component != ZONE_INVALID).then_some((map, component))
            };
            let Some((land, land_component)) = access(default_zone) else {
                continue;
            };
            let Some((map, component)) = access(zone) else {
                continue;
            };
            let primary = |id| self.production.is_primary_factory(id);
            let best = group
                .filter(|u| allowed.as_ref().is_none_or(|ids| ids.contains(&u.id)))
                .filter(|u| {
                    self.ready(u.id, primary(u.id)).is_some_and(|ty| {
                        exit_reaches(ty, u.cell, land, land_component)
                            && (zone == default_zone || exit_reaches(ty, u.cell, map, component))
                            && !view.contacts().any(|e| {
                                e.hp > 0
                                    && view.enemies.contains(&e.owner)
                                    && staging::contact_range(e, profiles, true, false).is_some_and(
                                        |r| {
                                            r > 0
                                                && distance_sq(u.cell, e.cell)
                                                    <= r.saturating_add(3).saturating_pow(2)
                                        },
                                    )
                            })
                    })
                })
                .min_by_key(|u| {
                    (
                        isqrt(distance_sq(u.cell, rally)) + if primary(u.id) { 0 } else { 3 },
                        !primary(u.id),
                        u.id,
                    )
                });
            if let Some(u) = best
                && !primary(u.id)
            {
                orders.push([Command::TogglePrimaryFactory { entity_id: u.id }]);
            }
        }
    }

    fn ready(&self, id: u64, primary: bool) -> Option<&ObjectType> {
        let (building, hot) = self.entities.get_with_hot(id)?;
        let status = hot.status();
        if !status.is_live_on_map(hot.is_alive())
            || status.is_dying()
            || status.is_offline()
            || status.is_warped_out()
            || building.temporal().is_warped()
            || building.emp_remaining() > 0
            || !building.building_online()
            || building.in_construction_bstate()
            || building.building_up(hot.mission())
            || building.building_down(hot.mission())
            || hot.mission().queued().known() == Some(MissionType::Selling)
            || (!primary
                && !can_select_factory_primary(
                    self.entities,
                    self.interner,
                    self.production,
                    self.rules,
                    id,
                ))
        {
            return None;
        }
        entity_object_type(self.interner, building, self.rules)
    }
}

// A matching zone several cells away could be across a narrow channel.
// Require reachable ground beside the actual footprint.
fn exit_reaches(ty: &ObjectType, origin: (u16, u16), map: &ZoneMap, component: ZoneId) -> bool {
    let shape = &ty.foundation;
    shape.valid()
        && shape.cell_offsets().any(|(x, y)| {
            [(0, 1), (1, 0), (0, -1), (-1, 0)]
                .into_iter()
                .any(|(dx, dy)| {
                    let (Some(a), Some(b)) = (x.checked_add(dx), y.checked_add(dy)) else {
                        return false;
                    };
                    let (Some(rx), Some(ry)) = (
                        origin.0.checked_add_signed(a),
                        origin.1.checked_add_signed(b),
                    ) else {
                        return false;
                    };
                    !shape.contains_cell_offset((a, b))
                        && map.zone_at(rx, ry, MovementLayer::Ground) == component
                })
        })
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    use crate::sim::world::FrameEffects;

    fn arena() -> (RuleSet, Simulation) {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Water]\nFloat=100%\n[BuildingTypes]\n0=B\n1=W\n2=HIDDEN\n3=POST\n\
             [POST]\nStrength=500\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=4\n\
             [InfantryTypes]\n0=RIFLE\n[RIFLE]\nStrength=100\nSpeed=4\nOccupier=yes\nPrimary=GUN\nOccupyWeapon=GUN\n\
             [B]\nStrength=500\nFactory=InfantryType\n\
             [W]\nStrength=1000\nFactory=UnitType\n\
             [HIDDEN]\nStrength=900\nFactory=UnitType\nInvisibleInGame=yes\n\
             [VehicleTypes]\n0=TANK\n1=HOVER\n\
             [HOVER]\nStrength=200\nMovementZone=Amphibious\nSpeedType=Hover\nSpeed=6\nPrimary=GUN\n[TANK]\nStrength=100\nPrimary=GUN\n\
             [GUN]\nDamage=50\nROF=20\nRange=4\nProjectile=SHOT\nWarhead=AP\n\
             [SHOT]\nAG=yes\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )).unwrap();
        let mut sim = rival_arena_with_size(&rules, 3, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        (rules, sim)
    }

    fn choices(
        sim: &Simulation,
        rules: &RuleSet,
        profiles: &Profiles,
        view: &View,
        rally: (u16, u16),
        ids: &[u64],
    ) -> Vec<Vec<crate::sim::command::CommandEnvelope>> {
        let mut orders = Orders::new(view.owner, sim.session().tick(), 0);
        LandFactories {
            entities: sim.entities(),
            interner: sim.interner(),
            production: sim.production(),
            zones: sim.zone_grid().unwrap(),
            rules,
        }
        .select(view, profiles, rally, ids, &mut orders, |cat, id| {
            crate::sim::production::factories_able_to_take(
                sim,
                rules,
                sim.interner().resolve(view.owner),
                cat.build_type(id),
            )
        });
        orders.into_groups()
    }

    #[test]
    fn independent_exits_for_infantry_and_tanks() {
        let (rules, mut sim) = arena();
        let owner = sim.interner().get("Russians").unwrap();
        let ids = [("B", 15), ("W", 19), ("B", 30), ("W", 34)]
            .map(|(ty, x)| sim.spawn_object(ty, "Russians", x, 24, 0, &rules).unwrap());
        let profiles = Profiles::new(sim.interner(), &rules);
        let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let run = |sim: &Simulation, rally, producers: &[u64]| {
            choices(sim, &rules, &profiles, &view, rally, producers)
        };
        assert!(run(&sim, (12, 24), &ids).is_empty());
        let groups = run(&sim, (40, 24), &ids);
        assert_eq!(
            groups
                .iter()
                .flatten()
                .map(|e| &e.payload)
                .collect::<Vec<_>>(),
            vec![
                &Command::TogglePrimaryFactory { entity_id: ids[2] },
                &Command::TogglePrimaryFactory { entity_id: ids[3] }
            ]
        );
        sim.apply_house_order_groups(groups, &rules, &mut FrameEffects::empty());
        assert_eq!(
            ids.map(|id| sim.production().is_primary_factory(id)),
            [false, false, true, true]
        );
        assert!(run(&sim, (40, 24), &ids).is_empty());
        assert!(run(&sim, (22, 24), &[ids[0], ids[2]]).is_empty());
        sim.entity_mut_for_test(ids[3])
            .unwrap()
            .set_building_online_for_test(false);
        let reroute = run(&sim, (40, 24), &ids);
        assert_eq!(reroute.len(), 1);
        assert_eq!(
            reroute[0][0].payload,
            Command::TogglePrimaryFactory { entity_id: ids[1] }
        );
    }

    #[test]
    fn the_pending_tank_requires_a_factory_that_can_build_it() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [BuildingTypes]\n0=HOME\n1=CAPTURED\n\
             [HOME]\nStrength=1000\nFactory=UnitType\nOwner=Russians\nTechLevel=1\n\
             [CAPTURED]\nStrength=1000\nFactory=UnitType\nOwner=Americans\nTechLevel=1\n\
             [VehicleTypes]\n0=TANK\n[TANK]\nStrength=400\nCost=800\nOwner=Russians\nTechLevel=1\nSpeed=5\nMovementZone=Normal\n"
        )).unwrap();
        let mut sim = rival_arena_with_size(&rules, 12, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Russians").unwrap();
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .set_country_for_test(Some(owner));
        let ids = [("HOME", 10), ("HOME", 28), ("CAPTURED", 38)]
            .map(|(ty, x)| sim.spawn_object(ty, "Russians", x, 24, 0, &rules).unwrap());
        let unit = sim.interner().get("TANK").unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let choose = |sim: &Simulation| {
            let view = View::read(sim, &rules, &profiles, owner, false, false).unwrap();
            let groups = choices(sim, &rules, &profiles, &view, (42, 24), &ids);
            assert_eq!(groups.len(), 1);
            groups[0][0].payload.clone()
        };
        assert_eq!(
            choose(&sim),
            Command::TogglePrimaryFactory { entity_id: ids[2] }
        );
        sim.production_mut_for_test()
            .factories_mut()
            .test_enqueue_kernel(owner, ProductionCategory::Vehicle, unit, 1, 800);
        assert_eq!(
            choose(&sim),
            Command::TogglePrimaryFactory { entity_id: ids[1] }
        );
    }

    #[test]
    fn an_amphibious_order_cannot_strand_later_tanks() {
        let (rules, mut sim) = arena();
        let owner = sim.interner().get("Russians").unwrap();
        let ids = [48, 30].map(|x| sim.spawn_object("W", "Russians", x, 24, 0, &rules).unwrap());
        let hover = sim.interner().get("HOVER").unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        assert_eq!(profiles.get(hover).unwrap().zone, MovementZone::Amphibious);
        sim.production_mut_for_test()
            .factories_mut()
            .test_enqueue_kernel(owner, ProductionCategory::Vehicle, hover, 1, 900);
        let run = |sim: &Simulation| {
            let view = View::read(sim, &rules, &profiles, owner, false, false).unwrap();
            let mut orders = Orders::new(owner, sim.session().tick(), 0);
            LandFactories {
                entities: sim.entities(),
                interner: sim.interner(),
                production: sim.production(),
                zones: sim.zone_grid().unwrap(),
                rules: &rules,
            }
            .select(&view, &profiles, (33, 24), &ids, &mut orders, |cat, id| {
                assert_eq!(cat, ProductionCategory::Vehicle);
                assert_eq!(id, hover);
                ids.to_vec()
            });
            orders.into_groups()
        };
        assert_eq!(
            run(&sim)[0][0].payload,
            Command::TogglePrimaryFactory { entity_id: ids[1] }
        );
        flood(&mut sim, &rules, 64, (0..64).map(|y| (31, y)));
        let water = sim
            .zone_grid()
            .unwrap()
            .map_for(MovementZone::Amphibious)
            .unwrap();
        let near = water.zone_at(29, 24, MovementLayer::Ground);
        assert_ne!(near, ZONE_INVALID);
        assert_eq!(near, water.zone_at(33, 24, MovementLayer::Ground));
        assert!(run(&sim).is_empty());
    }

    #[test]
    fn reject_an_exit_across_water_or_under_grouped_fire() {
        let (rules, mut sim) = arena();
        let owner = sim.interner().get("Russians").unwrap();
        let ids = [("W", 48), ("W", 30), ("HIDDEN", 34)]
            .map(|(ty, x)| sim.spawn_object(ty, "Russians", x, 24, 0, &rules).unwrap());
        let profiles = Profiles::new(sim.interner(), &rules);
        let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let run =
            |sim: &Simulation, view: &View| choices(sim, &rules, &profiles, view, (33, 24), &ids);
        let choice = run(&sim, &view);
        assert_eq!(choice.len(), 1);
        assert_eq!(
            choice[0][0].payload,
            Command::TogglePrimaryFactory { entity_id: ids[1] }
        );
        let mut post = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let enemy = sim.interner().get("Americans").unwrap();
        if !post.enemies.contains(&enemy) {
            post.enemies.push(enemy);
        }
        post.seen.push(Seen {
            id: 201,
            owner: enemy,
            type_id: sim.interner().get("POST").unwrap(),
            kind: Kind::Building,
            cell: (31, 24),
            hp: 500,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
        assert_eq!(run(&sim, &post), choice);
        post.seen
            .last_mut()
            .unwrap()
            .cargo
            .push(sim.interner().get("RIFLE").unwrap());
        assert!(run(&sim, &post).is_empty());
        let mut danger = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let tank = sim.interner().get("TANK").unwrap();
        let enemy = sim.interner().get("Americans").unwrap();
        if !danger.enemies.contains(&enemy) {
            danger.enemies.push(enemy);
        }
        danger.add_grouped_contact(Seen {
            id: 200,
            owner: enemy,
            type_id: tank,
            kind: profiles.get(tank).unwrap().kind,
            cell: (31, 24),
            hp: 100,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
        assert!(run(&sim, &danger).is_empty());
        flood(&mut sim, &rules, 64, (0..64).map(|y| (31, y)));
        assert!(run(&sim, &view).is_empty());
    }
}
