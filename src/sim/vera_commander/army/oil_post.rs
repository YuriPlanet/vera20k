//! Protect a captured income site with a few local infantry. Use the same
//! survey as placement, including when the original building changes hands.
use super::*;
use crate::rules::object_type::{FactoryType, ObjectCategory};
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::commander_bridge::{IncomePosts, PlayerBuildRoster, income_site};
use crate::sim::commander_state::Plan;
use crate::sim::production::{ProductionCategory, factories_able_to_take};

type Cell = (u16, u16);

fn barracks(profiles: &Profiles, u: &Own) -> bool {
    profiles
        .get(u.type_id)
        .is_some_and(|p| p.factory == Some(FactoryType::InfantryType) && !p.naval_factory)
}

fn guard(profiles: &Profiles, id: InternedId) -> bool {
    profiles.get(id).is_some_and(|p| {
        p.kind == Kind::Infantry
            && !p.flies
            && !p.c4
            && !p.spy
            && !p.detect_disguise
            && !p.charges_buildings
            && p.speed > 0
            && (1..=400).contains(&p.cost)
            && p.hits_land
            && !p.only_submerged
            && p.hits_ground()
    })
}

fn unassigned(view: &View, state: &ArmyState, unit: &Own) -> bool {
    !unit.in_team
        && !unit.deploy_transitioning
        && !out_with_attack(state, unit.id)
        && !insertion::reserved(state, unit.id)
        && !tech_rides::committed_to_trip(view, state, unit)
        && !state.boarding.contains_key(&unit.id)
        && !state.boarding.values().any(|&(car, _)| car == unit.id)
        && !state.raiders.contains_key(&unit.id)
        && !state.guard.contains(&unit.id)
        && !state.pickets.iter().any(|&(id, _)| id == unit.id)
        && state.scout != Some(unit.id)
        && !state.hut_trips.contains_key(&unit.id)
        && !state
            .hunt
            .iter()
            .chain(&state.far_flank)
            .any(|h| h.units.contains(&unit.id))
}

pub(super) fn available(view: &View, state: &ArmyState, unit: &Own) -> bool {
    !unit.docked && unassigned(view, state, unit)
}

fn post_reach(sim: &Simulation, site: Cell) -> Option<Reach> {
    let zone = MovementZone::Infantry;
    let map = sim.zone_grid()?.map_for(zone)?;
    Some(Reach::new(
        zone,
        crate::sim::commander_bridge::income_post_access(map, site)?,
    ))
}

fn defenders<'a>(
    sim: &'a Simulation,
    view: &'a View,
    profiles: &'a Profiles,
    state: &'a ArmyState,
    reach: Reach,
    site: Cell,
) -> impl Iterator<Item = &'a Own> {
    view.army().filter(move |u| {
        u.kind == Kind::Infantry
            && distance_sq(u.cell, site) <= 12 * 12
            && (!u.deployed || distance_sq(u.cell, site) <= 25)
            && guard(profiles, u.type_id)
            && unassigned(view, state, u)
            && super::super::supply::for_demand(sim, view, profiles, u)
            && reaches(sim, reach, u.cell, 0)
    })
}

pub(in super::super) fn emergency(view: &View, state: &ArmyState) -> bool {
    state.mode == Mode::Retreat
        || state.strategy.approach == Approach::Defend
        || crate::sim::ai_tower_caps::recent_raid(state.raid, state.raid_frame, view.frame) > 0
        || view.contacts().any(|e| {
            e.kind.fights() && e.hp > 0 && distance_sq(e.cell, view.base_center) <= 25 * 25
        })
}

/// A lone outpost must not suppress a home rebuild. After a lost
/// derrick, use the surviving producer's actual access to the home base.
pub(in super::super) fn cannot_supply_home(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    home: Option<Reach>,
) -> bool {
    let Some(b) = view.own.iter().find(|b| barracks(profiles, b)) else {
        return false;
    };
    if sim
        .houses()
        .get(&view.owner)
        .and_then(|h| IncomePosts::read(sim.entities(), sim.interner(), rules, h))
        .is_some_and(|posts| local(&posts, profiles, b))
    {
        return true;
    }
    if distance_sq(b.cell, view.base_center) <= 12 * 12 {
        return false;
    }
    let Some(reach) = home else {
        return false;
    };
    let Some(map) = sim.zone_grid().and_then(|grid| grid.map_for(reach.zone())) else {
        return false;
    };
    sim.interner()
        .object_type_in_category(b.type_id, ObjectCategory::Building, rules)
        .is_some_and(|ty| {
            ty.foundation.valid()
                && !crate::sim::commander_bridge::factory_exit_reaches(
                    ty,
                    b.cell,
                    map,
                    reach.component(),
                )
        })
}

pub(super) fn has_home(view: &View, profiles: &Profiles, posts: &IncomePosts) -> bool {
    view.own
        .iter()
        .any(|b| barracks(profiles, b) && distance_sq(b.cell, posts.home) <= 12 * 12)
}

pub(super) fn local(posts: &IncomePosts, profiles: &Profiles, b: &Own) -> bool {
    barracks(profiles, b) && posts.site_near(b.cell).is_some()
}

#[allow(
    clippy::too_many_arguments,
    reason = "the commander, current assignments and sites"
)]
pub(super) fn defend(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    posts: &IncomePosts,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    reserved: &mut BTreeSet<u64>,
) {
    if emergency(view, state) {
        return;
    }
    for &site in &posts.sites {
        let Some(reach) = post_reach(sim, site) else {
            continue;
        };
        let mut soldiers: Vec<_> = defenders(sim, view, profiles, state, reach, site)
            .filter(|u| {
                available(view, state, u) && !reserved.contains(&u.id) && !orders.held(u.id)
            })
            .map(|u| u.id)
            .collect();
        soldiers.sort_by_key(|&id| (view.unit(id).map(|u| distance_sq(u.cell, site)), id));
        for id in soldiers.into_iter().take(3) {
            let Some(soldier) = view.unit(id) else {
                continue;
            };
            if soldier.mission != Some(MissionType::Attack) && !soldier.deployed {
                if distance_sq(soldier.cell, site) > 25 {
                    let at = toward(site, soldier.cell, 3);
                    let Some(cell) = reach_cell(sim, reach, at, 2) else {
                        continue;
                    };
                    orders.move_to_exact(state, soldier, cell);
                } else if soldier.mission != Some(MissionType::AreaGuard) {
                    orders.guard_area(state, soldier, site);
                }
            }
            orders.hold(id);
            reserved.insert(id);
        }
    }
}

/// Intercept a capture even before a remote barracks is ready. Only use a
/// local free defender. An out-of-range responder goes to the site, so a
/// retreating engineer cannot draw it away from the post.
pub(super) fn intercept(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    reserved: &mut BTreeSet<u64>,
) {
    for enemy in view
        .contacts()
        .filter(|e| e.kind == Kind::Engineer && !e.invulnerable && view.enemies.contains(&e.owner))
    {
        let Some(target) = profiles.get(enemy.type_id) else {
            continue;
        };
        let Some(site) = view
            .own
            .iter()
            .filter(|b| {
                b.kind.building()
                    && distance_sq(b.cell, enemy.cell) <= 10 * 10
                    && profiles
                        .get(b.type_id)
                        .is_some_and(|p| p.tech_site.is_some())
            })
            .min_by_key(|b| (distance_sq(b.cell, enemy.cell), b.id))
        else {
            continue;
        };
        let responder = view
            .army()
            .filter_map(|u| {
                if !matches!(u.kind, Kind::Vehicle | Kind::Infantry)
                    || distance_sq(u.cell, site.cell) > 12 * 12
                    || reserved.contains(&u.id)
                    || orders.held(u.id)
                    || !available(view, state, u)
                {
                    return None;
                }
                let gun = fighting_profile(profiles, u)?;
                if gun.repairs()
                    || gun.flies
                    || !gun.hits_land
                    || gun.only_submerged
                    || gun.ground_range <= 0
                    || gun.rate_vs(target) <= 0
                {
                    return None;
                }
                let d = distance_sq(u.cell, enemy.cell);
                let in_range = objective::damage_in_reach(sim, u, gun, enemy, target, d) > 0;
                if !in_range
                    && (u.deployed
                        || u.mission == Some(MissionType::Attack)
                        || !unit_reaches(sim, profiles, u, site.cell, 3))
                {
                    return None;
                }
                Some(((!in_range, d, u.id), u))
            })
            .min_by_key(|&(key, _)| key);
        if let Some(((move_first, _, _), u)) = responder {
            if move_first {
                let Some(reach) = reach_of(sim, profiles, u) else {
                    continue;
                };
                let Some(cell) = reach_cell(sim, reach, toward(site.cell, enemy.cell, 2), 2) else {
                    continue;
                };
                orders.move_to_exact(state, u, cell);
            } else {
                orders.attack(state, &[u], enemy);
            }
            orders.hold(u.id);
            reserved.insert(u.id);
        }
    }
}

fn needs_engineer(
    sim: &Simulation,
    profiles: &Profiles,
    rules: &RuleSet,
    view: &View,
    state: &ArmyState,
    reach: Reach,
    at: Cell,
) -> bool {
    // A reachable cell on this bank says nothing about the target on
    // the opposite bank. The engineer must reach the site itself.
    let nearby = |cell| distance_sq(cell, at) <= 20 * 20 && post_reach(sim, cell) == Some(reach);
    !view.own.iter().any(|u| {
        u.kind == Kind::Engineer
            && unassigned(view, state, u)
            && super::super::supply::for_demand(sim, view, profiles, u)
            && distance_sq(u.cell, at) <= 20 * 20
            && reaches(sim, reach, u.cell, 0)
    }) && view.tech.iter().any(|&(id, c)| {
        nearby(c)
            && sim
                .entities()
                .get(id)
                .and_then(|e| {
                    sim.interner().object_type_in_category(
                        e.type_ref(),
                        ObjectCategory::Building,
                        rules,
                    )
                })
                .is_some_and(|ty| income_site(ty, rules))
            && !hut_given_up(state, id, view.frame)
            && !state.hut_trips.values().any(|t| t.hut == id)
            && state.tech_ride.is_none_or(|ride| ride.target != id)
            && super::super::safe_for_engineer(view, true, c)
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "choose one producer for the existing infantry plan"
)]
pub(in super::super) fn train(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    roster: &PlayerBuildRoster<'_>,
    state: &ArmyState,
    plan: &mut Plan,
    allow: bool,
    orders: &mut Orders<'_>,
) {
    if sim.uses_per_factory_commands(rules, view.owner) {
        return;
    }
    let Some(zones) = sim.zone_grid() else {
        return;
    };
    let Some(house) = sim.houses().get(&view.owner) else {
        return;
    };
    let land = primary::LandFactories {
        entities: sim.entities(),
        interner: sim.interner(),
        production: sim.production(),
        zones,
        rules,
    };
    let posts = IncomePosts::read(sim.entities(), sim.interner(), rules, house);
    let center = posts.as_ref().map_or(view.base_center, |p| p.home);
    let primary = |b: &Own| sim.production().is_primary_factory(b.id);
    let infantry = view.own.iter().filter(|u| barracks(profiles, u));
    let online = infantry
        .clone()
        .filter_map(|b| Some((b, land.ready(b.id, primary(b))?)));
    let Some((home, _)) = online
        .clone()
        .filter(|(b, _)| distance_sq(b.cell, center) <= 12 * 12)
        .min_by_key(|(b, _)| (distance_sq(b.cell, center), b.id))
    else {
        return;
    };
    let cash = crate::sim::credit_income::available_money(sim.houses(), view.owner);
    let category = ProductionCategory::Infantry;
    let queue = sim.production().factories().view(view.owner, category);
    if queue
        .as_ref()
        .is_some_and(|q| q.on_hold || !q.queue.is_empty())
    {
        return;
    }
    let pending = queue.and_then(|q| q.object).map(|o| o.type_id);
    let eligible = |b: &Own, id| {
        factories_able_to_take(
            sim,
            rules,
            sim.interner().resolve(view.owner),
            category.build_type(id),
        )
        .contains(&b.id)
    };
    if let Some(posts) = &posts
        && allow
        && !emergency(view, state)
        && cash >= 1500
    {
        for (b, ty) in online {
            let Some(site) = posts.site_near(b.cell) else {
                continue;
            };
            let Some(reach) = post_reach(sim, site) else {
                continue;
            };
            let Some(map) = zones.map_for(reach.zone()) else {
                continue;
            };
            if !crate::sim::commander_bridge::factory_exit_reaches(
                ty,
                b.cell,
                map,
                reach.component(),
            ) {
                continue;
            }
            let engineer = needs_engineer(sim, profiles, rules, view, state, reach, b.cell);
            if !engineer
                && defenders(sim, view, profiles, state, reach, site)
                    .take(3)
                    .count()
                    >= 3
            {
                continue;
            }
            let wanted = |id| {
                if engineer {
                    profiles
                        .get(id)
                        .is_some_and(|p| p.kind == Kind::Engineer && !p.flies)
                } else {
                    guard(profiles, id)
                }
            };
            if let Some(id) = pending {
                // Do not move a build in progress to a different exit.
                if primary(b) && wanted(id) && eligible(b, id) {
                    return;
                }
                continue;
            }
            let Some((index, _)) = profiles
                .production_candidates(UnitChoiceKind::Infantry)
                .iter()
                .find_map(|&(index, id, _)| {
                    if !wanted(id)
                        || (plan.lead[2] > 0 && plan.infantry.first() != Some(&(index as i32)))
                    {
                        return None;
                    }
                    let object = rules.type_array_at(ObjectCategory::Infantry, index as i32)?;
                    (roster.can_build(sim, rules, object)
                        && cash
                            >= plan
                                .reserve
                                .saturating_add(sim.cost_of(view.owner, object, rules).max(0))
                        && eligible(b, id))
                    .then_some((index as i32, id))
                })
            else {
                continue;
            };
            let Some(at) = reach_cell(sim, reach, toward(site, b.cell, 3), 3) else {
                continue;
            };
            let rally = orders.snap_rally_cell(at, Some(reach));
            if !reaches(sim, reach, rally, 0) || distance_sq(site, rally) > 8 * 8 {
                continue;
            }
            if plan.lead[2] == 0 {
                plan.infantry.retain(|&i| i != index);
                plan.infantry.insert(0, index);
                plan.lead[2] = 1;
                plan.near[2] = 0;
            }
            if !primary(b) {
                orders.push([Command::TogglePrimaryFactory { entity_id: b.id }]);
            }
            if sim.entities().get(b.id).and_then(|e| e.rally_cell()) != Some(rally) {
                orders.rally(vec![b.id], rally);
            }
            return;
        }
    }
    // A staffed or lost post gives the queue back. Keep an unrelated
    // land factory chosen for the army's normal rally.
    if primary(home) || pending.is_some_and(|id| !eligible(home, id)) {
        return;
    }
    if infantry.filter(|b| primary(b)).any(|b| {
        if posts.as_ref().is_some_and(|p| local(p, profiles, b)) {
            return true;
        }
        // A vanished derrick leaves the local rally in place until the next
        // shared rally update. Do not undo an ordinary switch to another base.
        distance_sq(center, b.cell) > 12 * 12
            && sim
                .entities()
                .get(b.id)
                .and_then(|e| e.rally_cell())
                .is_some_and(|at| at != state.factories_rally && distance_sq(at, b.cell) <= 8 * 8)
    }) {
        orders.push([Command::TogglePrimaryFactory { entity_id: home.id }]);
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "use the current production survey, budget and army"
)]
pub(in super::super) fn building(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    roster: &PlayerBuildRoster<'_>,
    state: &crate::sim::commander_state::CommanderState,
    barracks: i32,
    cash: i32,
    army_value: i64,
) -> Option<i32> {
    let owner = view.owner;
    let house = sim.houses().get(&owner)?;
    let posts = IncomePosts::read(sim.entities(), sim.interner(), rules, house)?;
    let threatened = posts.sites.iter().any(|&site| {
        view.contacts().any(|e| {
            e.kind == Kind::Engineer
                && view.enemies.contains(&e.owner)
                && distance_sq(site, e.cell) <= 12 * 12
        })
    });
    if !threatened && (cash < 4000 || army_value < 4000) {
        return None;
    }
    let train_locally = barracks == 1 && !threatened;
    if crate::sim::commander_bridge::building_order_pending(
        house,
        sim.production(),
        sim.interner(),
        rules,
        owner,
        |ty| {
            if train_locally {
                ty.factory_type() == Some(FactoryType::InfantryType)
            } else {
                ty.is_base_defense && (ty.anti_armor_value > 0 || ty.anti_infantry_value > 0)
            }
        },
    ) {
        return None;
    }
    let allowed = |ty: &crate::rules::object_type::ObjectType| {
        !super::super::site_failed(house, ty.base_plan_type_index)
            && roster.can_build(sim, rules, ty)
            && (ty.power >= 0
                || sim.power_states().get(&owner).is_some_and(|grid| {
                    let (out, used) = grid.effective_totals();
                    !grid.has_drained_power_source()
                        && grid.blackout_remaining(sim.session().binary_frame()) <= 0
                        && i64::from(out) + i64::from(ty.power) >= i64::from(used)
                }))
            && sim
                .income_post_site(rules, owner, ty, &state.memory, &posts)
                .is_some()
    };
    let price = |ty: &crate::rules::object_type::ObjectType| sim.cost_of(owner, ty, rules).max(0);
    if train_locally {
        let choice = super::super::wanted_from_roster(
            sim,
            rules,
            view,
            Some(roster),
            &rules.build_barracks_types,
        )?;
        let ty = rules.building_type_at(choice)?;
        return (ty.factory_type() == Some(FactoryType::InfantryType)
            && price(ty) <= cash / 2
            && allowed(ty))
        .then_some(choice);
    }

    let mut caps = crate::sim::ai_tower_caps::Towers::with_commander(
        sim.entities(),
        sim.interner(),
        sim.houses(),
        rules,
        owner,
        view.frame,
        Some(state),
    );
    if let Some(power) = sim.power_states().get(&owner) {
        caps.limit_to_grid(power, sim.session().binary_frame());
    }
    rules
        .type_array_ids(ObjectCategory::Building)
        .iter()
        .filter_map(|id| rules.building_type_at(rules.building_type_index(id)?))
        .filter(|ty| {
            ty.is_base_defense
                && ty.cost <= 800
                && ty.power >= -50
                && price(ty) <= cash / 2
                && caps.allows(rules, ty)
        })
        .filter(|ty| {
            sim.interner()
                .get(&ty.id)
                .and_then(|id| profiles.get(id))
                .is_some_and(|p| {
                    p.hits_ground() && p.hits_land && !p.only_submerged && p.ground_range > 0
                })
        })
        .filter(|ty| allowed(ty))
        .min_by_key(|ty| (price(ty), ty.base_plan_type_index))
        .map(|ty| ty.base_plan_type_index)
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    use crate::sim::command::CommandEnvelope;
    use crate::sim::world::FrameEffects;

    struct Post {
        sim: Simulation,
        rules: RuleSet,
        owner: InternedId,
        home: u64,
        remote: u64,
        derrick: u64,
        goal: u64,
    }

    impl Post {
        fn new() -> Self {
            let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Water]\nFloat=100%\n[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
            [AI]\nBuildConst=YARD\nBuildBarracks=HALL\nBuildRefinery=DEPOT\nBuildWeapons=ARMORY\n[BuildingTypes]\n0=HALL\n1=PUMP\n2=GUNPOST\n3=YARD\n4=DEPOT\n5=ARMORY\n[DEPOT]\nStrength=1000\nRefinery=yes\n[ARMORY]\nStrength=600\nFactory=UnitType\n\
            [HALL]\nStrength=500\nFactory=InfantryType\nGDIBarracks=yes\nTechLevel=1\nCost=500\nOwner=Americans,Russians\n\
            [YARD]\nStrength=1000\nFactory=BuildingType\nConstructionYard=yes\nTechLevel=1\nOwner=Americans,Russians\n\
            [GUNPOST]\nStrength=500\nIsBaseDefense=yes\nAntiInfantryValue=10\nPrimary=Rifle\nTechLevel=1\nCost=450\nOwner=Russians\n\
            [PUMP]\nCapturable=yes\nProduceCashAmount=20\nProduceCashDelay=30\nStrength=1000\nNeedsEngineer=yes\nBaseNormal=yes\n\
            [InfantryTypes]\n0=SOLDIER\n1=TECH\n[SOLDIER]\nPrimary=Rifle\nSpeedType=Foot\nMovementZone=Infantry\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\nStrength=125\nTechLevel=1\nOwner=Americans,Russians\nSpeed=4\nPrerequisite=HALL\nCost=100\n\
            [TECH]\nStrength=75\nSpeed=4\nPrerequisite=HALL\nEngineer=yes\nTechLevel=1\nOwner=Americans,Russians\nCost=500\n\
            [Rifle]\nDamage=20\nROF=15\nRange=4\nProjectile=Shot\nWarhead=AP\n[Shot]\nAG=yes\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            )).unwrap();
            let mut sim = rival_arena_with_size(&rules, 3, 64);
            // The terrain is 64 cells wide, but the arena's default map
            // diamond excludes the distant barracks and every exit around it.
            let bounds = crate::sim::cell_rect::PlayfieldBounds::from_normalized_local_size(
                28, 0, 0, 28, 36,
            );
            sim.set_playfield_bounds_for_test(Some(bounds));
            sim.set_playfield_size_height_for_test(Some(36));
            assert!(sim.map_cell_in_bounds((11, 26)));
            assert!(sim.map_cell_in_bounds((49, 26)));
            sim.intern_rule_type_ids(&rules);
            sim.resolve_type_handles(&rules);
            let owner = sim.interner().get("Russians").unwrap();
            let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
            house.set_country_for_test(Some(owner));
            house.economy_mut().add_credits(4000);
            house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
            house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
            assert!(house.plays_commander());
            crate::sim::commander_bridge::fixtures::anchor_base_plan(house, (10, 24));
            crate::sim::commander_bridge::fixtures::set_base_center(house, (10, 24));
            sim.spawn_object("YARD", "Russians", 8, 22, 0, &rules)
                .unwrap();
            let home = sim
                .spawn_object("HALL", "Russians", 10, 24, 0, &rules)
                .unwrap();
            let remote = sim
                .spawn_object("HALL", "Russians", 48, 24, 0, &rules)
                .unwrap();
            let derrick = sim
                .spawn_object("PUMP", "Russians", 46, 25, 0, &rules)
                .unwrap();
            let goal = sim
                .spawn_object("PUMP", "Americans", 51, 25, 0, &rules)
                .unwrap();
            Self {
                sim,
                rules,
                owner,
                home,
                remote,
                derrick,
                goal,
            }
        }
        fn survey(&self) -> (Profiles, View) {
            let profiles = Profiles::new(self.sim.interner(), &self.rules);
            let mut v =
                View::read(&self.sim, &self.rules, &profiles, self.owner, false, false).unwrap();
            v.base_center = (10, 24);
            v.tech.clear();
            (profiles, v)
        }
        fn plan(
            &self,
            view: &View,
            profiles: &Profiles,
            state: &ArmyState,
            plan: &mut Plan,
            allow: bool,
        ) -> Vec<Vec<CommandEnvelope>> {
            let roster = PlayerBuildRoster::of(&self.sim, &self.rules, self.owner);
            let mut orders = Orders::new(self.owner, self.sim.session().tick(), view.frame);
            train(
                &self.sim,
                &self.rules,
                view,
                profiles,
                &roster,
                state,
                plan,
                allow,
                &mut orders,
            );
            orders.into_groups()
        }
        fn apply(&mut self, groups: Vec<Vec<CommandEnvelope>>, primary: u64) {
            let toggles = groups
                .iter()
                .flatten()
                .filter_map(|o| {
                    if let Command::TogglePrimaryFactory { entity_id } = o.payload {
                        Some(entity_id)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            assert_eq!(toggles, vec![primary]);
            self.sim
                .apply_house_order_groups(groups, &self.rules, &mut FrameEffects::empty());
            assert!(self.sim.production().is_primary_factory(primary));
        }
    }

    #[test]
    fn oil_purchases_check_the_job_survey_and_an_order_already_at_the_yard() {
        use crate::sim::commander_state::{CommanderState, Remembered};
        let mut post = Post::new();
        let mut brain = CommanderState::default();
        let request = |post: &Post, brain: &CommanderState, count| {
            let (profiles, view) = post.survey();
            let roster = PlayerBuildRoster::of(&post.sim, &post.rules, post.owner);
            building(
                &post.sim,
                &post.rules,
                &view,
                &profiles,
                &roster,
                brain,
                count,
                5000,
                5000,
            )
        };
        assert_eq!(request(&post, &brain, 2), None);
        brain.memory.objects.insert(
            post.goal,
            Remembered {
                owner: post.sim.interner().get("Americans").unwrap(),
                type_id: post.sim.interner().get("PUMP").unwrap(),
                cell: (51, 25),
                hp: 1000,
                seen: 0,
                building: true,
                lost: false,
                cargo: vec![],
            },
        );
        let posts = IncomePosts::read(
            post.sim.entities(),
            post.sim.interner(),
            &post.rules,
            &post.sim.houses()[&post.owner],
        )
        .unwrap();
        let gun = post.rules.object("GUNPOST").unwrap();
        assert!(
            PlayerBuildRoster::of(&post.sim, &post.rules, post.owner).can_build(
                &post.sim,
                &post.rules,
                gun
            )
        );
        assert!(
            post.sim
                .income_post_site(&post.rules, post.owner, gun, &brain.memory, &posts)
                .is_some()
        );
        assert_eq!(request(&post, &brain, 2), Some(gun.base_plan_type_index));
        post.sim.despawn_entity_for_test(post.remote);
        assert_eq!(
            request(&post, &brain, 1),
            post.rules.building_type_index("HALL")
        );
        // Do not wait for a second barracks when a capture is imminent.
        let engineer = post
            .sim
            .spawn_object("TECH", "Americans", 50, 25, 0, &post.rules)
            .unwrap();
        brain.memory.objects.insert(
            engineer,
            Remembered {
                owner: post.sim.interner().get("Americans").unwrap(),
                type_id: post.sim.interner().get("TECH").unwrap(),
                cell: (50, 25),
                hp: 75,
                seen: 0,
                building: false,
                lost: false,
                cargo: vec![],
            },
        );
        assert_eq!(request(&post, &brain, 1), Some(gun.base_plan_type_index));
        post.sim.despawn_entity_for_test(engineer);
        brain.memory.objects.remove(&engineer);
        let hall = post.sim.interner().get("HALL").unwrap();
        assert!(
            post.sim
                .production_mut_for_test()
                .factories_mut()
                .test_enqueue_kernel(post.owner, ProductionCategory::Building, hall, 1, 500)
        );
        assert_eq!(request(&post, &brain, 1), None);
    }

    #[test]
    fn the_surviving_oil_post_does_not_prevent_rebuilding_at_home() {
        // A surviving outpost cannot supply a replacement home guard over water.
        let mut post = Post::new();
        post.sim.despawn_entity_for_test(post.home);
        flood(&mut post.sim, &post.rules, 64, (0..64).map(|y| (30, y)));
        for (kind, x, y) in [("DEPOT", 13, 23), ("DEPOT", 13, 26), ("ARMORY", 8, 29)] {
            post.sim
                .spawn_object(kind, "Russians", x, y, 0, &post.rules)
                .unwrap();
        }
        let wanted = |post: &Post| {
            let (profiles, _) = post.survey();
            let tuning = BrainTuning {
                next_gen: true,
                rebuild_barracks: true,
                ..Default::default()
            };
            let mut brain = crate::sim::commander_state::CommanderState::default();
            super::super::super::think(
                &post.sim,
                &post.rules,
                &profiles,
                &tuning,
                post.owner,
                &mut brain,
                Dice::new(7),
                true,
            );
            brain.wanted_building
        };
        let hall = Some(post.rules.building_type_index("HALL").unwrap());
        assert_eq!(wanted(&post), hall);
        post.sim.despawn_entity_for_test(post.derrick);
        assert_eq!(wanted(&post), hall);
        flood(&mut post.sim, &post.rules, 64, std::iter::empty());
        assert_ne!(wanted(&post), hall);
        flood(&mut post.sim, &post.rules, 64, (0..64).map(|y| (30, y)));
        post.sim
            .spawn_object("HALL", "Russians", 10, 24, 0, &post.rules)
            .unwrap();
        assert_ne!(wanted(&post), hall);
    }

    #[test]
    fn an_oil_target_across_a_thin_channel_does_not_justify_an_engineer() {
        let mut post = Post::new();
        flood(&mut post.sim, &post.rules, 64, (0..64).map(|y| (50, y)));
        let (profiles, mut view) = post.survey();
        view.tech = vec![(post.goal, (51, 25))];
        let mut plan = Plan::default();
        let groups = post.plan(&view, &profiles, &ArmyState::default(), &mut plan, true);
        assert_eq!(
            plan.infantry.first(),
            Some(&0),
            "train a guard on the near shore"
        );
        post.apply(groups, post.remote);
    }

    #[test]
    fn the_paid_guard_leaves_the_remote_barracks_with_either_player_queue_setting() {
        use crate::sim::world::TickLane;
        for independent in [false, true] {
            let mut post = Post::new();
            post.rules.general.per_factory_queues = independent;
            post.sim.despawn_entity_for_test(post.goal);
            post.sim
                .spawn_object("YARD", "Americans", 54, 45, 0, &post.rules)
                .unwrap();
            post.sim.attach_drivers(crate::sim::drivers::SimDrivers {
                commander: Some(crate::sim::vera_commander::driver()),
                ext: None,
                teams: None,
            });
            post.sim.install_session_admission(
                crate::sim::scenario_session::ScenarioGameMode::Skirmish,
                post.sim.session().multiplayer_mode_class(),
                post.sim
                    .session()
                    .rule_policy()
                    .with_vera_commander_player_rules(true),
            );
            assert!(!post.sim.uses_per_factory_commands(&post.rules, post.owner));
            let (profiles, view) = post.survey();
            let mut plan = Plan::default();
            let groups = post.plan(&view, &profiles, &ArmyState::default(), &mut plan, true);
            post.apply(groups, post.remote);
            let index = plan.infantry[0];
            let product = post
                .rules
                .type_array_at(ObjectCategory::Infantry, index)
                .unwrap();
            assert_eq!(product.id, "SOLDIER");
            let cost = post.sim.cost_of(post.owner, product, &post.rules);
            let spent = |sim: &Simulation| sim.houses()[&post.owner].economy().spent_credits();
            let before = spent(&post.sim);
            // Hand the retained choice to the factory that the commander
            // selected. With player rules it starts a house order, so the
            // building itself must not own a separate product.
            let separate = crate::sim::production::start_one_stock_ai_mobile_for_test(
                &mut post.sim,
                &post.rules,
                post.remote,
                ProductionCategory::Infantry,
                index,
                &mut FrameEffects::default(),
            );
            assert_eq!(separate, None);
            let pending = post
                .sim
                .production()
                .factories()
                .view(post.owner, ProductionCategory::Infantry)
                .and_then(|f| f.object)
                .expect("the selected factory started a house order");
            assert!(pending.commander_order);
            assert_eq!(post.sim.interner().resolve(pending.type_id), "SOLDIER");
            let unit = pending.entity_id.unwrap();
            let mut exit = None;
            for _ in 0..900 {
                post.sim
                    .advance_app_frame(
                        &[],
                        &post.rules,
                        67,
                        TickLane::Ordinary,
                        &mut FrameEffects::default(),
                    )
                    .unwrap();
                if let Some((e, h)) = post.sim.entities().get_with_hot(unit)
                    && h.status().is_live_on_map(h.is_alive())
                {
                    exit = Some((e.position.rx(), e.position.ry()));
                    break;
                }
            }
            let cell = exit.expect("the paid guard left the barracks");
            assert!(distance_sq(cell, (48, 24)) <= 25, "{cell:?}");
            assert!(cost > 0 && spent(&post.sim) - before >= cost);
        }
    }

    #[test]
    fn a_guard_leaving_the_barracks_counts_before_it_can_be_dispatched() {
        let mut post = Post::new();
        let mut last = 0;
        for x in [43, 44, 45] {
            last = post
                .sim
                .spawn_object("SOLDIER", "Russians", x, 25, 0, &post.rules)
                .unwrap();
        }
        post.sim
            .entity_mut_for_test(last)
            .unwrap()
            .set_tether_for_test(Some(post.remote));
        let (profiles, view) = post.survey();
        let mut state = ArmyState::default();
        let mut plan = Plan::default();
        post.plan(&view, &profiles, &state, &mut plan, true);
        assert!(plan.infantry.is_empty());
        let posts = IncomePosts::read(
            post.sim.entities(),
            post.sim.interner(),
            &post.rules,
            &post.sim.houses()[&post.owner],
        )
        .unwrap();
        let mut orders = Orders::new(post.owner, 1, view.frame);
        let mut held = BTreeSet::new();
        defend(
            &post.sim,
            &view,
            &profiles,
            &posts,
            &mut state,
            &mut orders,
            &mut held,
        );
        assert_eq!(held.len(), 2);
        assert!(!held.contains(&last));
        post.sim
            .entity_mut_for_test(last)
            .unwrap()
            .set_tether_for_test(None);
        let (_, ready) = post.survey();
        let mut next = Orders::new(post.owner, 2, view.frame + 1);
        defend(
            &post.sim, &ready, &profiles, &posts, &mut state, &mut next, &mut held,
        );
        assert!(held.contains(&last));
    }

    #[test]
    fn remote_barracks_trains_an_engineer_then_a_guard() {
        let mut post = Post::new();
        let (profiles, mut view) = post.survey();
        view.tech = vec![(post.goal, (51, 25))];
        let state = ArmyState::default();
        let mut plan = Plan::default();
        let groups = post.plan(&view, &profiles, &state, &mut plan, true);
        assert_eq!(plan.infantry.first(), Some(&1));
        post.apply(groups, post.remote);
        assert!(
            post.sim
                .entities()
                .get(post.remote)
                .unwrap()
                .rally_cell()
                .is_some()
        );
        view.tech.clear();
        let mut plan = Plan::default();
        let groups = post.plan(&view, &profiles, &state, &mut plan, true);
        assert_eq!(plan.infantry.first(), Some(&0));
        assert_eq!(plan.lead[2], 1);
        assert!(groups.is_empty());
        for x in [42, 43, 44] {
            post.sim
                .spawn_object("SOLDIER", "Russians", x, 25, 0, &post.rules)
                .unwrap();
        }
        let (profiles, view) = post.survey();
        let mut plan = Plan::default();
        let groups = post.plan(&view, &profiles, &state, &mut plan, true);
        assert!(plan.infantry.is_empty());
        post.apply(groups, post.home);
    }

    #[test]
    fn a_lost_post_or_home_alarm_returns_infantry_to_the_main_base() {
        for lost in [true, false] {
            let mut post = Post::new();
            let (profiles, view) = post.survey();
            let mut state = ArmyState::default();
            let groups = post.plan(&view, &profiles, &state, &mut Plan::default(), true);
            post.apply(groups, post.remote);
            if lost {
                post.sim.despawn_entity_for_test(post.derrick);
            } else {
                state.raid = 800;
                state.raid_frame = view.frame;
            }
            let (profiles, view) = post.survey();
            let mut plan = Plan::default();
            let groups = post.plan(&view, &profiles, &state, &mut plan, true);
            assert!(plan.infantry.is_empty());
            post.apply(groups, post.home);
        }
    }

    #[test]
    fn guard_recruitment_respects_reserves_orders_and_unreachable_exits() {
        let mut post = Post::new();
        let run = |post: &Post, mut plan: Plan| {
            let (profiles, view) = post.survey();
            let before = plan.clone();
            assert!(
                post.plan(&view, &profiles, &ArmyState::default(), &mut plan, true)
                    .is_empty()
            );
            assert_eq!(plan, before);
        };
        run(
            &post,
            Plan {
                reserve: 100_000,
                ..Default::default()
            },
        );
        run(
            &post,
            Plan {
                infantry: vec![1],
                lead: [0, 0, 1, 0],
                ..Default::default()
            },
        );
        let tech = post.sim.interner().get("TECH").unwrap();
        assert!(
            post.sim
                .production_mut_for_test()
                .factories_mut()
                .test_enqueue_kernel(post.owner, ProductionCategory::Infantry, tech, 1, 500)
        );
        run(&post, Plan::default());
        let mut post = Post::new();
        post.sim
            .entity_mut_for_test(post.remote)
            .unwrap()
            .set_building_online_for_test(false);
        run(&post, Plan::default());
        let mut post = Post::new();
        flood(&mut post.sim, &post.rules, 64, (0..64).map(|y| (47, y)));
        run(&post, Plan::default());
    }

    #[test]
    fn support_posts_follow_the_current_benefit_and_build_radius() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[BuildingTypes]\n0=FORMER\n1=DEPOT\n2=CLINIC\n3=OUTSIDE\n\
             [FORMER]\nNeedsEngineer=yes\nCapturable=yes\nBaseNormal=yes\nUnitsGainSelfHeal=0\n\
             [DEPOT]\nNeedsEngineer=yes\nCapturable=yes\nBaseNormal=yes\nUnitsGainSelfHeal=1\n\
             [CLINIC]\nNeedsEngineer=yes\nCapturable=yes\nBaseNormal=yes\nInfantryGainSelfHeal=1\n\
             [OUTSIDE]\nNeedsEngineer=yes\nCapturable=yes\nBaseNormal=no\nInfantryGainSelfHeal=1\n",
        ))
        .unwrap();
        let eligible = |name| income_site(rules.object(name).unwrap(), &rules);
        assert!(eligible("DEPOT") && eligible("CLINIC"));
        assert!(!eligible("FORMER") && !eligible("OUTSIDE"));
    }

    #[test]
    fn a_local_defender_intercepts_an_engineer_without_taking_a_boarding_unit() {
        let mut post = Post::new();
        let guard = post
            .sim
            .spawn_object("SOLDIER", "Russians", 44, 24, 0, &post.rules)
            .unwrap();
        let busy = post
            .sim
            .spawn_object("SOLDIER", "Russians", 45, 24, 0, &post.rules)
            .unwrap();
        let intruder = post
            .sim
            .spawn_object("TECH", "Americans", 46, 24, 0, &post.rules)
            .unwrap();
        let (profiles, mut view) = post.survey();
        let mut state = ArmyState::default();
        state.boarding.insert(post.home, (busy, view.frame));
        let mut orders = Orders::new(post.owner, 1, view.frame);
        let mut held = BTreeSet::new();
        intercept(
            &post.sim,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &mut held,
        );
        assert_eq!(held, BTreeSet::from([guard]));
        assert_eq!(state.orders[&guard].target, intruder);
        view.own.retain(|u| u.id != post.derrick);
        let mut orders = Orders::new(post.owner, 2, view.frame + 1);
        held.clear();
        intercept(
            &post.sim,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &mut held,
        );
        assert!(held.is_empty());
    }

    #[test]
    fn oil_guards_leave_trips_raids_and_other_shores_alone() {
        let mut post = Post::new();
        let ids = [(43, 26), (42, 25), (41, 26), (46, 18), (49, 25), (45, 23)].map(|(x, y)| {
            post.sim
                .spawn_object("SOLDIER", "Russians", x, y, 0, &post.rules)
                .unwrap()
        });
        flood(&mut post.sim, &post.rules, 64, (0..64).map(|y| (47, y)));
        let (profiles, view) = post.survey();
        let mut state = ArmyState::default();
        state.boarding.insert(ids[0], (post.home, view.frame));
        state.raiders.insert(ids[1], post.goal);
        let posts = IncomePosts::read(
            post.sim.entities(),
            post.sim.interner(),
            &post.rules,
            &post.sim.houses()[&post.owner],
        )
        .unwrap();
        let mut orders = Orders::new(post.owner, 1, view.frame);
        orders.hold(ids[5]);
        let mut reserved = BTreeSet::new();
        defend(
            &post.sim,
            &view,
            &profiles,
            &posts,
            &mut state,
            &mut orders,
            &mut reserved,
        );
        assert_eq!(reserved, BTreeSet::from([ids[2], ids[3]]));
        assert!(orders.held(ids[2]) && orders.held(ids[3]));
        assert!(!orders.groups().is_empty());
    }
}
