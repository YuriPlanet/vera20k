//! Keep a controller behind its victim and give stolen-tech teleporters
//! their own approach. Normal orders remain responsible for legal movement,
//! weapon selection, warp delay and detonation.
use super::*;
use crate::sim::commander_bridge::{aimed_blast, can_link, has_charge, lab_infantry, warp_frames};

type Tile = (u16, u16);
// Several weapons can fire from the same vehicle. Freezing the
// vehicle disables the platform, including all passengers.
#[derive(Clone, Copy, Default)]
pub(super) struct Threat {
    source: u64,
    at: Tile,
    reach: i32,
    pub(super) fixed: bool,
    armor: bool,
    pub(super) rate: i64,
    pursuit_speed: i32,
}

// Distinguish our own live raid from a move issued by a passenger,
// recovery, crate or other task. Only a raid gets a faster follow-up.
const RAID_MOVE: u8 = 46;
const RAID_ATTACK: u8 = 47;
const LINK_STEP: u8 = 48;
const RAID_WAIT: u8 = 49;

fn step_to(orders: &mut Orders<'_>, state: &mut ArmyState, u: &Own, cell: Tile, raid: bool) {
    if raid {
        orders.issue(state, &[u], RAID_MOVE, cell_key(cell), None, |entity_id| {
            Command::Move {
                entity_id,
                target_rx: cell.0,
                target_ry: cell.1,
            }
        });
    } else {
        orders.issue(state, &[u], LINK_STEP, cell_key(cell), None, |entity_id| {
            Command::Move {
                entity_id,
                target_rx: cell.0,
                target_ry: cell.1,
            }
        });
    }
}

/// Revisit only active teleport raids between army decisions. Keep the same
/// order history, normal network cadence and engine checks as a regular turn.
pub(in crate::sim::vera_commander) fn between(
    sim: &mut Simulation,
    rules: &RuleSet,
    effects: &mut crate::sim::world::FrameEffects<'_>,
    due: &[InternedId],
) -> bool {
    use super::super::ProfilesCache;
    let frame = sim.session().battle_frame();
    if sim.session().network_command_timing().is_none() && !frame.is_multiple_of(3) {
        return false;
    }
    let owners: Vec<_> = sim
        .houses()
        .iter()
        .filter_map(|(&owner, h)| {
            let state = h.vera_commander()?;
            if due.contains(&owner)
                || h.is_defeated()
                || !h.plays_commander()
                || !h
                    .ai_rules(rules)
                    .vera_brain_tuning()
                    .is_some_and(|t| t.next_gen && !t.turtle)
                || !state.army.orders.iter().any(|(&id, o)| {
                    matches!(o.kind, RAID_MOVE | RAID_ATTACK | RAID_WAIT)
                        && sim
                            .entities()
                            .get(id)
                            .is_some_and(|e| e.owner() == owner && !e.is_warping_in())
                })
                || module_claims(
                    sim.houses(),
                    sim.ext_modules(),
                    owner,
                    vera20k_wasm_ext_abi::DOMAIN_FORCES,
                )
            {
                return None;
            }
            Some(owner)
        })
        .collect();
    if owners.is_empty() {
        return false;
    }
    let mut cache = std::mem::take(
        sim.commander_profiles_mut()
            .get_or_insert_with(ProfilesCache::default),
    );
    let kept = cache.take(sim.interner(), rules);
    let profiles = &kept.table;
    let mut groups = Vec::new();
    for owner in owners {
        let Some(view) = View::read(sim, rules, profiles, owner, true, true) else {
            continue;
        };
        let Some(saved) = sim.vera_commander_mut(owner) else {
            continue;
        };
        let mut state = std::mem::take(&mut saved.army);
        let mut orders = Orders::new(owner, sim.session().tick(), frame)
            .with_structure_avoidance(StructureAvoidance::new(sim, rules, &view, profiles));
        let mut reserved = view
            .army()
            .filter(|u| {
                u.kind == Kind::Infantry
                    && (!sim
                        .interner()
                        .object_type(u.type_id, rules)
                        .is_some_and(|ty| lab_infantry(rules, ty)
                            || super::super::model::raid_weapon(ty,rules)
                                .and_then(|w| rules.weapon_warhead(w)).is_some_and(|wh|wh.temporal))
                        || !profiles.get(u.type_id).is_some_and(|p| p.teleport_move)
                        || !state
                            .orders
                            .get(&u.id)
                            .is_some_and(|o| matches!(o.kind, RAID_MOVE | RAID_ATTACK | RAID_WAIT))
                        || state.boarding.contains_key(&u.id)
                        || !matches!(
                            u.mission,
                            None | Some(
                                MissionType::Attack
                                    | MissionType::Move
                                    | MissionType::Guard
                                    | MissionType::AreaGuard
                                    | MissionType::Stop
                            )
                        ))
            })
            .map(|u| u.id)
            .collect();
        act(
            sim,
            rules,
            &view,
            profiles,
            &mut state,
            &mut orders,
            &mut reserved,
        );
        groups.extend(orders.into_groups());
        if let Some(saved) = sim.vera_commander_mut(owner) {
            saved.army = state;
        }
    }
    cache.keep(kept);
    *sim.commander_profiles_mut()
        .get_or_insert_with(ProfilesCache::default) = cache;
    !groups.is_empty() && sim.apply_house_order_groups(groups, rules, effects)
}

#[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Risk {
    fixed: bool,
    armor: bool,
    shooters: i32,
    incoming: i64,
}

/// A walking infantryman does not project the range of his deployed
/// weapon. Use the actual rank and posture on this decision.
pub(super) fn threats(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    us: &Profile,
) -> Vec<Threat> {
    use crate::sim::combat::combat_weapon::weapon_for_index;
    let mut fire = Vec::new();
    for e in view.contacts() {
        // A frozen victim cannot retaliate against the beam holding it.
        if sim.entities().get(e.id).is_some_and(|a| a.temporal().is_warped()) {
            continue;
        }
        let Some(hull) = profiles.get(e.type_id) else {
            continue;
        };
        let primary = e
            .cargo
            .first()
            .filter(|_| hull.gunner)
            .and_then(|&id| profiles.part(Part::Gunner(e.type_id, id)))
            .unwrap_or(hull);
        let riders = e
            .cargo
            .iter()
            .filter(|_| hull.occupy_fire || hull.open_topped)
            .filter_map(|&id| profiles.part(Part::Rider(e.type_id, id)));
        for gun in std::iter::once(primary).chain(riders) {
            let rate = gun.rate_vs(us);
            if rate <= 0 {
                continue;
            }
            let mut range = gun.ground_range;
            if e.kind == Kind::Infantry
                && gun.deploys
                && let Some(live) = sim.entities().get(e.id)
                && let Some(ty) = sim.interner().object_type(e.type_id, rules)
                && let Some(weapon) = weapon_for_index(
                    ty,
                    live.veterancy.rank(),
                    i32::from(live.infantry_deploy_doing()),
                )
                && let Some(w) = weapon.weapon_id.and_then(|id| rules.weapon(id))
            {
                range = w.range_leptons.saturating_add(255) / 256;
            }
            if range > 0 {
                // Leave a tile for foundation and infantry subcell offsets.
                let radius = range.min(64) + i32::from(e.kind.building());
                fire.push(Threat {
                    source: e.id,
                    at: e.cell,
                    reach: radius,
                    fixed: e.kind.building(),
                    armor: e.kind != Kind::Infantry,
                    rate: rate.min(100000),
                    pursuit_speed: 0,
                });
            }
        }
    }
    fire
}

fn closes_during_jump(d2: i32, range: i32, speed: i32, frames: u32) -> bool {
    let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed);
    let travel = i64::from(step) * i64::from(frames.saturating_add(3));
    let cells = ((travel + 255) / 256).clamp(1, 26) as i32;
    d2 <= (range + cells).pow(2)
}

fn risk(threats: &[Threat], cell: Tile) -> Risk {
    let mut r = Risk::default();
    for gun in threats {
        if distance_sq(cell, gun.at) > gun.reach.pow(2) {
            continue;
        }
        r.shooters += 1;
        r.incoming += gun.rate;
        r.fixed |= gun.fixed;
        r.armor |= gun.armor;
    }
    r
}

fn disk(center: Tile, radius: i32) -> impl Iterator<Item = Tile> {
    (-radius..=radius)
        .flat_map(move |x| (-radius..=radius).map(move |y| (x, y)))
        .filter(move |&(x, y)| (1..=radius * radius).contains(&(x * x + y * y)))
        .filter_map(move |(x, y)| {
            Some((
                center.0.checked_add_signed(x as i16)?,
                center.1.checked_add_signed(y as i16)?,
            ))
        })
}

/// Cells an armored gun covers. A raider asks about every firing tile around
/// every enemy soldier, so mark them once instead of asking every gun.
struct ArmorCover {
    size: Tile,
    cells: Vec<bool>,
}

impl ArmorCover {
    fn new(threats: &[Threat], size: Tile) -> Self {
        let mut cells = vec![false; usize::from(size.0) * usize::from(size.1)];
        if cells.is_empty() {
            return Self { size, cells };
        }
        for gun in threats {
            if !gun.armor {
                continue;
            }
            for (x, y) in disk(gun.at, gun.reach).chain([gun.at]) {
                if x < size.0 && y < size.1 {
                    cells[usize::from(y) * usize::from(size.0) + usize::from(x)] = true;
                }
            }
        }
        Self { size, cells }
    }

    fn covers(&self, threats: &[Threat], (x, y): Tile) -> bool {
        if x < self.size.0 && y < self.size.1 {
            self.cells[usize::from(y) * usize::from(self.size.0) + usize::from(x)]
        } else {
            risk(threats, (x, y)).armor
        }
    }
}

fn ring(center: Tile, radius: i16) -> impl Iterator<Item = Tile> {
    [-1i16, 0, 1].into_iter().flat_map(move |x| {
        [-1i16, 0, 1].into_iter().filter_map(move |y| {
            if x == 0 && y == 0 {
                return None;
            }
            Some((
                center.0.checked_add_signed(x * radius)?,
                center.1.checked_add_signed(y * radius)?,
            ))
        })
    })
}

// A temporal weapon must stay on the same building through the entire
// erasure. Allow for a mobile patrol moving into range after landing.
fn quiet(fire: &[Threat], c: Tile) -> bool {
    !fire.iter().any(|gun| {
        distance_sq(c, gun.at) <= (gun.reach + if gun.fixed { 1 } else { 3 }).pow(2)
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "shared production and targeting checks"
)]
fn exposed(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    p: &Profile,
    e: &Seen,
    t: &Profile,
    fire: &[Threat],
    valid: impl Fn(Tile) -> bool,
) -> bool {
    if !e.kind.building()
        || e.invulnerable
        || e.hp <= 0
        || t.hits_ground()
        || t.bridge_hut
        || t.is_wall
        || t.is_insignificant
        || t.naval
        || !view.enemies.contains(&e.owner)
        || !(t.cost > 0 || t.factory.is_some() || t.is_power_plant)
        || !crate::sim::temporal::can_warp_target(
            sim.occupancy(),
            sim.entities(),
            sim.interner(),
            sim.chrono_warps(),
            sim.session().binary_frame(),
            e.id,
            rules,
        )
        || p.rate_vs(t) <= 0
    {
        return false;
    }
    disk(e.cell, (p.ground_range - 1).clamp(1, 10)).any(|c| valid(c) && quiet(fire, c))
}

pub(in super::super) fn temporal_opening(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    p: &Profile,
) -> bool {
    let fire = threats(sim, rules, view, profiles, p);
    view.contacts().any(|e| {
        profiles.get(e.type_id).is_some_and(|t| {
            (t.cost >= p.cost / 2 || t.factory.is_some() || t.is_power_plant)
                && exposed(sim, rules, view, p, e, t, &fire, |c| {
                    reach_at(sim, p.zone, c).is_some()
                        && sim
                            .occupancy()
                            .first_building_on_layer(c.0, c.1, MovementLayer::Ground)
                            .is_none()
                })
        })
    })
}

#[path = "temporal_defense.rs"]
mod temporal_defense;
use temporal_defense::{Defense, defend_beam};

pub(super) fn act(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    reserved: &mut BTreeSet<u64>,
) {
    let mut taken = BTreeSet::new();
    let mut fronts = Vec::new();
    // The guns that can hurt a type, and the cells armor covers against it.
    let mut known = std::collections::BTreeMap::<InternedId, (Vec<Threat>, ArmorCover)>::new();
    // Use stable order when short raid updates alternate with full thinks.
    let mut specialists: Vec<_> = view.army()
        .filter(|u| u.kind == Kind::Infantry && !u.docked && !u.airborne)
        .collect();
    specialists.sort_unstable_by_key(|u| u.id);
    for u in specialists {
        if reserved.contains(&u.id)
            || orders.held(u.id)
            || insertion::reserved(state, u.id)
            || state.boarding.contains_key(&u.id)
        {
            continue;
        }
        let Some(ty) = sim.interner().object_type(u.type_id, rules) else {
            continue;
        };
        let Some(p) = profiles.get(u.type_id) else {
            continue;
        };
        let Some(w) = super::super::model::raid_weapon(ty, rules) else {
            continue;
        };
        let Some(wh) = rules.weapon_warhead(w) else {
            continue;
        };
        if !p.hits_land || p.speed <= 0 {
            continue;
        }
        let erase = wh.temporal && p.teleport_move && !p.only_submerged;
        // Hold a live beam through target changes. Only an escape can
        // interrupt it. The last attacker to let go loses all progress.
        let beam = sim.entities().get(u.id)
            .and_then(|e| e.temporal().warp_target())
            .filter(|&id| erase && sim.entities().get(id).is_some_and(|e| e.temporal().is_warped()));
        if let Some(victim) = beam {
            taken.insert(victim);
        }
        let raider = erase
            || (crate::sim::commander_bridge::teleport_raider(rules, ty) && !p.only_submerged);
        let controller = wh.mind_control;
        if !controller && !raider {
            continue;
        }
        let recovering = raider && sim.entities().get(u.id).is_some_and(|e| e.is_warping_in());
        let range = (w.range_leptons / 256).clamp(1, 64);
        // The longest hop within the shortest practical recovery window.
        let short = if raider {
            let delay = warp_frames(ty, rules, 1);
            (1..=4)
                .rev()
                .find(|&i| warp_frames(ty, rules, i) <= delay)
                .unwrap_or(1)
        } else {
            3
        };
        let manager = sim.entities().get(u.id).and_then(|e| e.capture_manager());
        let busy = controller && manager.is_some_and(|m| m.has_any());
        // Replacing a single link releases its old victim. Do not give
        // back an armed threat beside its controller, interrupt a sale
        // or recycle a link that is already being cleared locally.
        let replace = manager.filter(|m| controller && !m.infinite() && m.max_control() == 1)
            .and_then(|m| m.victims().next()).and_then(|id| view.unit(id))
            .filter(|c| !c.kind.building() && !orders.held(c.id) && !reserved.contains(&c.id)
                && !c.invulnerable && !c.docked && c.passengers == 0
                && !matches!(c.mission, Some(MissionType::Enter | MissionType::Eaten))
                && !view.own.iter().any(|a| sim.entities().attack_target_of(a.id)
                    == Some(crate::sim::combat::TargetKind::Cell(c.cell.0, c.cell.1))))
            .and_then(|c| {
                let old = profiles.get(c.type_id)?;
                let safe = old.rate_vs(p) <= 0
                    || distance_sq(c.cell, u.cell) > (old.ground_range.clamp(1,64) + 2).pow(2);
                (safe && !old.construction_yard && !old.spy && !old.c4 && !old.can_c4)
                    .then_some(old.cost.max(1))
            });
        // Stay beside a captive that fights here. An idle or distant captive
        // does not take its controller out of the army.
        let mut fights_beside = false;
        if busy {
            for id in manager.into_iter().flat_map(|m| m.victims()) {
                let Some(c) = view.army().find(|c| c.id == id && !c.docked && !c.airborne) else {
                    continue;
                };
                if reserved.contains(&c.id) || orders.held(id) || insertion::reserved(state, id) {
                    continue;
                }
                let Some(gun) = fighting_profile(profiles, c) else {
                    continue;
                };
                if gun.speed <= 0
                    || gun.naval
                    || gun.flies
                    || !gun.hits_ground()
                    || gun.repairs()
                    || matches!(c.mission, Some(MissionType::Enter))
                    || state.boarding.contains_key(&id)
                    || state.boarding.values().any(|&(to, _)| to == id)
                    || (gun.open_topped && (c.passengers as i32) < gun.passengers)
                {
                    continue;
                }
                // Use the newly acquired weapon against its own line. Never
                // order another player's troops or redirect a recycler.
                if let Some(e) = view
                    .contacts()
                    .filter(|e| {
                        !e.invulnerable
                            && e.hp > 0
                            && distance_sq(c.cell, e.cell) <= 16 * 16
                            && profiles
                                .get(e.type_id)
                                .is_some_and(|their| gun.rate_vs(their) > 0)
                            && unit_reaches(sim, profiles, c, e.cell, 3)
                    })
                    .min_by_key(|e| (distance_sq(c.cell, e.cell), e.id))
                {
                    orders.attack(state, &[c], e);
                    orders.hold(id);
                    reserved.insert(id);
                    fights_beside |= distance_sq(c.cell, u.cell) <= 16 * 16;
                }
            }
        }
        let (fire, armor) = &*known.entry(u.type_id).or_insert_with(|| {
            let mut fire = threats(sim, rules, view, profiles, p);
            // A moving gun can close the last two cells between decisions.
            // Use the same margin on approach and withdrawal. A legal shot
            // from here still takes precedence over stepping out of its arc.
            if controller {
                for gun in &mut fire {
                    if gun.armor && !gun.fixed {
                        gun.reach += 2;
                    }
                }
            }
            let size = if raider { view.map_size } else { (0, 0) };
            let armor = ArmorCover::new(&fire, size);
            (fire, armor)
        });
        let armored = |cell| armor.covers(fire, cell);
        // Local steps end within 26 cells. A jump over the defensive
        // line checks the full map separately. Only nearby guns
        // that reach that far matter. (a + b)^2 <= 2 * (a^2 + b^2).
        let mut near: Vec<_> = fire
            .iter()
            .filter(|gun| distance_sq(u.cell, gun.at) <= 2 * (gun.reach.pow(2) + 26 * 26))
            .copied()
            .collect();
        // A mobile gun outside its current range can reach the landing
        // cell during recovery. Check the duration of this particular jump.
        let moving: Vec<_> = if raider {
            view.contacts().filter_map(|e| {
                let foe = profiles.get(e.type_id)?;
                if e.kind == Kind::Infantry || e.kind.building() || foe.speed <= 0 {return None;}
                let range = near.iter().filter(|g| {
                    g.source == e.id && !g.fixed && g.armor
                }).map(|g| g.reach).max()?;
                Some((e.cell, range, foe.speed))
            }).collect()
        } else {Vec::new()};
        // A distant pursuit still leaves time to disable the target.
        // Allow four short raid checks to clear the cell. A new landing
        // also has to stay safe while the teleporter recovers.
        const ESCAPE_FRAMES: u32 = 12;
        if erase {
            for gun in &mut near {
                if gun.fixed || distance_sq(u.cell, gun.at) > 26 * 26
                    || sim.entities().attack_target_of(gun.source).and_then(|t| t.object_id()) != Some(u.id)
                {
                    continue;
                }
                if let Some(hull) = view.contact(gun.source).and_then(|e| profiles.get(e.type_id))
                    && !hull.flies && hull.speed > 0
                    && reach_at(sim, hull.zone, gun.at).is_some_and(|zone| reaches(sim, zone, u.cell, 1))
                {
                    gun.pursuit_speed = hull.speed;
                }
            }
        }
        let pursuers: Vec<_> = near.iter().filter(|g| g.pursuit_speed > 0).collect();
        // Do not jump back towards a guarded building while a longer
        // ranged attacker can close before we could fire again.
        let outgunned = pursuers.iter().any(|g| {
            g.reach >= range && closes_during_jump(
                distance_sq(u.cell, g.at), g.reach, g.pursuit_speed, w.rof.max(1) as u32,
            )
        });
        let danger = |cell| {
            debug_assert!(
                distance_sq(u.cell, cell) <= 26 * 26,
                "a step beyond the listed guns"
            );
            let mut r = risk(&near, cell);
            let recovery = if cell == u.cell || (moving.is_empty() && pursuers.is_empty()) {
                0
            } else {
                warp_frames(ty, rules, isqrt(distance_sq(u.cell, cell)) + 1)
            };
            for gun in &pursuers {
                let d = distance_sq(cell, gun.at);
                // A shot already in reach is included in the ordinary risk.
                if d > gun.reach.pow(2)
                    && closes_during_jump(d, gun.reach, gun.pursuit_speed, recovery.saturating_add(ESCAPE_FRAMES))
                {
                    r.shooters += 1;
                    r.incoming += gun.rate;
                }
            }
            if !moving.is_empty() && !r.armor {
                for &(at, radius, speed) in &moving {
                    if closes_during_jump(distance_sq(cell, at), radius, speed, recovery) {
                        r.armor = true;
                        r.shooters += 1;
                        r.incoming += 1;
                    }
                }
            }
            r
        };
        let here = danger(u.cell);
        let blast = if raider { aimed_blast(sim, rules, u.id, u.cell) } else { 0 };
        let mut counter = None;
        if erase && !recovering && blast == 0 && (here.incoming > 0 || !pursuers.is_empty()) {
            match defend_beam(sim, rules, view, profiles, u, p, beam, &near, w) {
                Defense::Freeze(foe) => counter = Some(foe),
                Defense::Finish => {
                    orders.hold(u.id);
                    reserved.insert(u.id);
                    continue;
                }
                Defense::Wait if here.incoming == 0 => {
                    // Bound the pause if the pursuer is blocked. A stop on
                    // every scan would prevent the infantry from firing.
                    let waiting = state.orders.get(&u.id).filter(|o| o.kind == RAID_WAIT);
                    if waiting.is_none_or(|o| view.frame.saturating_sub(o.frame) < w.rof.max(1) as u32) {
                        if waiting.is_none() {
                            orders.issue(state, &[u], RAID_WAIT, 0, None, |entity_id| {
                                Command::Stop { entity_id }
                            });
                        }
                        orders.hold(u.id);
                        reserved.insert(u.id);
                        continue;
                    }
                }
                _ => {}
            }
        }
        if (beam.is_some() || outgunned) && counter.is_none() && here.incoming == 0 && blast == 0 {
            orders.hold(u.id);
            reserved.insert(u.id);
            continue;
        }
        let valid = |cell: Tile| {
            reach_at(sim, p.zone, cell).is_some()
                && !orders.blocks_ground_cell(cell, true)
                && (raider || unit_reaches(sim, profiles, u, cell, 0))
                // Ordinary attacks can enter an enemy footprint. A teleport
                // move needs a free landing, including on the far side of
                // a multi-cell target. Check the actual occupied cells.
                && !(raider && sim.occupancy().get(cell.0, cell.1).is_some_and(|tile| {
                    use crate::sim::movement::locomotor::MovementLayer;
                    tile.iter_layer(MovementLayer::Ground).any(|occ|
                        view.contact(occ.entity_id).is_some_and(|e| e.kind.building()))
                }))
        };
        // A wounded raider can still complete a safe erase or disable a
        // lone pursuer. Otherwise leave the firing line before the next
        // salvo. Check the landing through the actual recovery interval.
        let wounded = erase && u.hp.saturating_mul(3) <= p.hp;
        if wounded && !recovering && counter.is_none()
            && (here.incoming > 0 || blast > 0 || beam.is_none() && !quiet(&near, u.cell))
        {
            let home = view.base_center;
            let retreat = [6, 12, 18].into_iter().flat_map(|r| ring(u.cell, r))
                .filter(|&c| distance_sq(c, u.cell) > blast * blast
                    && (here.incoming > 0 || blast > 0 || distance_sq(c, home) < distance_sq(u.cell, home))
                    && valid(c) && quiet(&near, c) && danger(c).incoming == 0
                    && (blast == 0 || aimed_blast(sim, rules, u.id, c) == 0))
                .min_by_key(|&c| (distance_sq(c, home), distance_sq(u.cell, c), c));
            if let Some(cell) = retreat {
                step_to(orders, state, u, cell, true);
                orders.hold(u.id);
                reserved.insert(u.id);
                continue;
            }
        }
        // A fast target can leave and re-enter the acquisition radius in
        // one scan. Finish our local move instead of reversing towards the
        // army objective. Only our own step grants this short grace period.
        let finishing = controller && state.orders.get(&u.id).is_some_and(|last| {
            last.kind == LINK_STEP && view.frame.saturating_sub(last.frame) < 150
        });
        let target = view
            .contacts()
            .take_while(|_| beam.is_none() && counter.is_none())
            .filter(|e| {
                if (busy && replace.is_none()) || taken.contains(&e.id) || e.invulnerable || e.hp <= 0 {
                    return false;
                }
                let Some(t) = profiles.get(e.type_id) else {
                    return false;
                };
                if t.flies || t.naval || t.underwater || t.is_wall || t.is_insignificant {
                    return false;
                }
                if controller {
                    if distance_sq(u.cell, e.cell) > (range + 4).pow(2) {
                        return false;
                    }
                    if let Some(old) = replace {
                        // Confirm a materially better legal shot now.
                        // The old unit can immediately fight for its owner.
                        let value = if e.kind.building() { t.cost / 2 } else { t.cost };
                        if value < old.saturating_mul(2) || value <= old.saturating_add(250)
                            || !tactics::can_fire_now(sim, rules, u.id, e.id)
                        {
                            return false;
                        }
                    }
                    // Only a controller whose own weapon works on the
                    // structure's armor can claim it. The regular sale
                    // pass will revalidate the actual change of owner.
                    let valuable = e.kind.building()
                        && !t.capturable_tech
                        && !t.bridge_hut
                        && t.tech_site.is_none()
                        && !risk(fire, e.cell).fixed
                        && view.enemies.contains(&e.owner)
                        && (t.factory.is_some()
                            || t.construction_yard
                            || t.refinery
                            || t.is_tech_building
                            || t.cost >= 500)
                        && wh.verses_f64[t.armor] > 0.0
                        && sim
                            .entities()
                            .get(e.id)
                            .is_some_and(|b| view.enemies.contains(&b.initial_owner()))
                        && sim.can_sell_building(rules, e.id);
                    return (valuable
                        || (!e.kind.building() && t.kind.fights() && p.rate_vs(t) > 0))
                        && can_link(sim, rules, u.id, e.id);
                }
                if erase {
                    // Keep local opportunities, but do not immediately
                    // start another long raid after an emergency jump.
                    if wounded && distance_sq(u.cell, e.cell) > (range + short).pow(2) {
                        return false;
                    }
                    return exposed(sim, rules, view, p, e, t, fire, valid);
                }
                if p.rate_vs(t) <= 0
                    || (wh.ivan_bomb && (!e.kind.building() || has_charge(sim, e.id)))
                {
                    return false;
                }
                // A tank or post covering every firing tile must not
                // shield an unrelated exposed objective from selection.
                match e.kind {
                    Kind::Infantry => {
                        !armored(e.cell)
                            || disk(e.cell, range.min(12)).any(|c| !armored(c) && valid(c))
                    }
                    kind => kind.building() && !t.hits_ground() && !armored(e.cell),
                }
            })
            .min_by_key(|e| {
                let d = distance_sq(u.cell, e.cell);
                let cost = profiles.get(e.type_id).map_or(0, |q| q.cost.max(0));
                // A sale releases the slot immediately. A unit already
                // in weapon range of either line can be spent locally.
                let slow_release = controller && !e.kind.building()
                    && profiles.get(e.type_id).is_some_and(|victim| {
                        !view.own.iter().any(|a| a.id != u.id && !a.docked
                            && profiles.get(a.type_id).is_some_and(|gun|
                                gun.rate_vs(victim) > 0 && distance_sq(a.cell, e.cell)
                                    <= gun.ground_range.clamp(0,64).pow(2)))
                            && !view.contacts().any(|a| a.id != e.id
                                && profiles.get(a.type_id).is_some_and(|gun|
                                    gun.rate_vs(victim) > 0 && distance_sq(a.cell, e.cell)
                                        <= gun.ground_range.clamp(0,64).pow(2)))
                    });
                (
                    raider && !e.kind.building(),
                    raider && fronts.iter().any(|&cell| distance_sq(cell, e.cell) <= 12 * 12),
                    if controller || e.kind.building() {
                        d > range * range || !tactics::can_fire_now(sim, rules, u.id, e.id)
                    } else {
                        d > range * range
                    },
                    controller != e.kind.building(),
                    slow_release,
                    if controller || wh.ivan_bomb || erase { -cost } else { 0 },
                    d,
                    e.id,
                )
            })
            .or(counter);
        // Claim the objective on approach, including the recovery frames.
        // A second raider gets a different target and prefers another flank.
        if raider && let Some(e) = target {
            taken.insert(e.id);
            fronts.push(e.cell);
        }
        if erase && !recovering && target.is_none() && here.incoming == 0 && blast == 0 {
            // No opportunity. Leave the infantry available to the army.
            continue;
        }
        if recovering {
            orders.hold(u.id);
            reserved.insert(u.id);
            continue;
        }
        let planted = wh.ivan_bomb
            && state
                .orders
                .get(&u.id)
                .is_some_and(|o| o.kind == RAID_ATTACK && has_charge(sim, o.target));
        let can_trade = |r: Risk| !r.armor && !r.fixed && r.incoming * 20 < i64::from(u.hp) * 1000;
        let air_risk = raider
            && view.contacts().any(|e| {
                profiles
                    .get(e.type_id)
                    .is_some_and(|q| q.flies && q.rate_vs(p) > 0)
            });
        let mut acted = false;
        // The tile at nominal maximum range can leave the actual infantry
        // subcell just outside it. Shift sideways, preserving a shot and
        // reducing return fire, instead of falling back and trying it again.
        let ready = target.is_some_and(|e| tactics::can_fire_now(sim, rules, u.id, e.id));
        let flank = target
            .filter(|e| {
                raider
                    && !erase
                    && !controller
                    && e.kind == Kind::Infantry
                    && (here.shooters > 1 || (!ready && here.shooters == 1))
                    && blast == 0
            })
            .and_then(|e| {
                disk(u.cell, short)
                    .filter(|&c| distance_sq(c, e.cell) < range * range && valid(c))
                    .map(|c| (danger(c), distance_sq(c, u.cell), c))
                    .filter(|&(r, _, _)| (r < here || (!ready && r == here)) && can_trade(r))
                    .min()
            });
        if let Some((_, _, cell)) = flank {
            step_to(orders, state, u, cell, raider);
            orders.hold(u.id);
            reserved.insert(u.id);
            continue;
        }
        // Never chase an infantry target through armor or a tower. Take a
        // legal shot from the current tile before changing position.
        use crate::sim::combat::{TargetKind, fire_error::FireError};
        if let Some(e) = target
            && blast == 0
            && !planted
            && (here.incoming == 0
                || counter.is_some()
                || (!controller && e.kind == Kind::Infantry && can_trade(here))
                || (controller
                    && matches!(
                        sim.selected_weapon_fire_error(rules, u.id, TargetKind::Entity(e.id), true),
                        FireError::Ok | FireError::Facing | FireError::Rotating
                    )))
            && ready
        {
            if raider {
                orders.issue(state, &[u], RAID_ATTACK, e.id, None, |attacker_id| {
                    Command::Attack {
                        attacker_id,
                        target_id: e.id,
                    }
                });
            } else {
                orders.attack(state, &[u], e);
            }
            taken.insert(e.id);
            acted = true;
        } else if blast > 0 || here.incoming > 0 || planted {
            let step = if planted {
                6
            } else if blast > 0 {
                short.max(blast + 1)
            } else if controller && here.armor {
                6
            } else if raider && !can_trade(here) {
                12
            } else {
                short
            };
            let retreat = ring(u.cell, step as i16)
                .chain(ring(u.cell, short as i16))
                .chain(ring(u.cell, if raider { 6 } else { step as i16 }))
                .chain([toward(u.cell, view.base_center, step)])
                .filter(|&c| {
                    valid(c)
                        && distance_sq(c, u.cell) > blast.pow(2)
                        && (blast == 0 || aimed_blast(sim, rules, u.id, c) == 0)
                })
                .map(|c| {
                    (
                        danger(c),
                        distance_sq(c, if outgunned { view.base_center } else { u.cell }),
                        distance_sq(c, if outgunned { u.cell } else { view.base_center }),
                        c,
                    )
                })
                .filter(|&(r, _, _, _)| r < here || (blast > 0 || planted) && r <= here)
                .min();
            if let Some((_, _, _, cell)) = retreat {
                step_to(orders, state, u, cell, raider);
                acted = true;
            }
        } else if let Some(e) = target
            && state.mode != Mode::Retreat
        {
            let goal = e.cell;
            let step = if controller || distance_sq(u.cell, goal) <= (range + 4).pow(2) {
                short
            } else if erase {
                // Finish with a short jump. Keep the longest recovery away
                // from the base, where a patrol might otherwise catch us.
                let remaining = isqrt(distance_sq(u.cell, goal));
                let last = (remaining - range - short).max(short);
                (short..=last.min(20)).rev()
                    .find(|&n|warp_frames(ty, rules, n) <= warp_frames(ty, rules, 1).saturating_add(45))
                    .unwrap_or(short)
            } else if air_risk || !moving.is_empty() {
                6
            } else {
                20
            };
            // A building may use a different, much shorter-ranged weapon.
            // End a long jump outside the enemy's reach. Use short, lateral
            // steps to cut the number of rifles that can return fire.
            let stand = toward(
                goal,
                u.cell,
                if !controller && e.kind.building() {
                    if erase { (range-1).max(1) } else if step > short { short + 1 } else { 1 }
                } else if controller {
                    (range - 1).max(1)
                } else {
                    range
                },
            );
            // Teleport over a guarded approach when a quiet firing tile
            // exists on the other side. The local threat list ends at the
            // short hop horizon and cannot validate a distant landing.
            if erase && e.kind.building() && !recovering && here.incoming == 0
                && blast == 0 && distance_sq(u.cell,goal) > (range+short).pow(2)
                && fire.iter().any(|g|distance_to_way_sq(g.at,u.cell,stand)<=(g.reach+1).pow(2))
            {
                let radius=(range-1).clamp(1,10);
                let rear=disk(goal,radius).filter(|&c| valid(c) && quiet(fire,c))
                    .filter_map(|c|{
                        let travel=isqrt(distance_sq(u.cell,c))+1;
                        let delay=warp_frames(ty,rules,travel).saturating_add(ESCAPE_FRAMES);
                        // Count defenders near the destination, including a
                        // gunner in a moving carrier. Do not cap travel at
                        // the radius of the nearby threat list.
                        for gun in fire.iter().filter(|g|!g.fixed) {
                            let hull=profiles.get(view.contact(gun.source)?.type_id)?;
                            let speed=vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(hull.speed.max(0));
                            let reach=i64::from(gun.reach)+1+
                                (i64::from(speed)*i64::from(delay)+255)/256;
                            if i64::from(distance_sq(c,gun.at))<=reach.saturating_mul(reach) {
                                return None;
                            }
                        }
                        Some((delay,travel,distance_sq(c,stand),c))
                    }).min();
                if let Some((_,_,_,cell))=rear {
                    step_to(orders,state,u,cell,true);
                    orders.hold(u.id);
                    reserved.insert(u.id);
                    continue;
                }
            }
            let aim = toward(u.cell, stand, step);
            let next = std::iter::once(aim)
                .chain(ring(aim, 1))
                .chain(ring(aim, 2))
                .chain(ring(aim, short as i16))
                .chain(disk(u.cell, if step == short { short } else { 0 }))
                .filter(|&c| {
                    c != u.cell
                        && distance_sq(c, goal) < distance_sq(u.cell, goal)
                        && distance_sq(c, u.cell) <= step * step
                        && valid(c)
                })
                .filter_map(|c| {
                    let r = danger(c);
                    let reach = if controller { (range - 1).max(1) } else { range };
                    let fires = distance_sq(c, goal) <= reach * reach;
                    let trades = distance_sq(c, goal) < range * range
                        && e.kind == Kind::Infantry
                        && step == short
                        && fires
                        && r.shooters == 1
                        && can_trade(r);
                    if erase && !quiet(fire, c) { return None; }
                    if r.incoming > 0 && !trades {
                        return None;
                    }
                    // Rank fire positions first on the last step. For an
                    // approach, keep the most dangerous sectors clear.
                    let margin = fires && step == short && distance_sq(c, goal) == range * range;
                    // At equal reach, stage for a side shot that isolates
                    // one defender. Do not step back onto the same approach.
                    let side = !fires
                        && step == short
                        && e.kind == Kind::Infantry
                        && distance_sq(c, goal) <= (range + 1).pow(2)
                        && disk(c, short).any(|q| {
                            if distance_sq(q, goal) >= range * range {
                                return false;
                            }
                            let r = danger(q);
                            r.shooters == 1 && can_trade(r) && valid(q)
                        });
                    Some((
                        !fires && step == short,
                        r,
                        margin || !side && !fires,
                        distance_sq(c, stand),
                        c,
                    ))
                })
                .min()
                .map(|(_, _, _, _, c)| c);
            // Water and cliffs can remove every landing on the preferred
            // short hop. Try the nearest safe crossing before giving up.
            // Check the full recovery time, including a mobile gun closing
            // from the far bank. Never jump straight into a firefight.
            let next = next.or_else(|| {
                if !raider || step == short || step >= 20 {
                    return None;
                }
                let remaining = distance_sq(u.cell, goal);
                disk(u.cell, 20)
                    .filter(|&c| distance_sq(c, goal) < remaining)
                    .filter(|&c| (!erase || quiet(fire, c)) && !armored(c) && danger(c).incoming == 0 && valid(c))
                    .min_by_key(|&c| {
                        let jump = distance_sq(c, u.cell);
                        (isqrt(jump), distance_sq(c, stand), jump, c)
                    })
            });
            if let Some(cell) = next {
                step_to(orders, state, u, cell, raider);
                acted = true;
            }
        }
        if acted
            || (fights_beside && state.mode != Mode::Retreat)
            || (controller && (target.is_some() || finishing || here.incoming > 0)
                && state.mode != Mode::Retreat)
            || raider
        {
            orders.hold(u.id);
            reserved.insert(u.id);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "specialist_tests.rs"]
mod tests;
