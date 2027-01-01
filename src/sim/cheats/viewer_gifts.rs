//! One-shot effects for explicitly started, local skirmish interactions.
//! The inputs are resolved preset values. No chat text enters the simulation.
use super::{MAX_MONEY_TARGET, Simulation};
use crate::map::cell_index::square_ring_cells;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::pathfinding::zone_map::{ZONE_INVALID, ZoneMap};
use crate::sim::skirmish_cheats::{CheatEffect, skirmish_spawn_type};
use crate::sim::superweapon::invulnerability::{
    InvulnKind, ares_curtain_duration, is_invulnerable,
};
use crate::sim::world::FrameEffects;

type Cell = (u16, u16);
const SHIELD_RADIUS: u16 = 8;
const SHIELD_FRAMES: i32 = 150;

#[derive(Clone, Copy, Debug)]
pub enum ViewerReward<'a> {
    Reinforcements {
        unit: &'a str,
        count: u16,
        /// In Audience War, both teams use the same pair of seats.
        rival: Option<&'a str>,
    },
    Credits(u16),
    IronCurtain,
    Nuke,
    Storm,
}

struct Plan {
    local: InternedId,
    recipient: InternedId,
    anchor: Cell,
    attack: Option<Cell>,
    shield: Vec<u64>,
}

/// Ground troops on an island cannot march to the other base. Use a
/// landing on the opposing island, facing home and outside the target
/// base. Only Audience War uses this. The usual placement checks still
/// decide which cells can actually accept a unit.
fn landing(zones: &ZoneMap, home: Cell, enemy: Cell) -> Cell {
    let ring = |center: Cell, radius| {
        square_ring_cells((i32::from(center.0), i32::from(center.1)), radius)
            .filter_map(|(x, y)| Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?)))
    };
    let zone = |(x, y)| zones.zone_at(x, y, MovementLayer::Ground);
    let nearby = |center| {
        (0..=5)
            .flat_map(|r| ring(center, r))
            .map(zone)
            .find(|&id| id != ZONE_INVALID)
    };
    let (Some(from), Some(to)) = (nearby(home), nearby(enemy)) else {
        return home;
    };
    if from == to {
        return home;
    }
    for radius in (8..=18).rev() {
        if let Some(point) = ring(enemy, radius)
            .filter(|&point| zone(point) == to)
            .min_by_key(|&(x, y)| {
                u64::from(x.abs_diff(home.0)).pow(2) + u64::from(y.abs_diff(home.1)).pow(2)
            })
        {
            return point;
        }
    }
    home
}

impl Simulation {
    /// Validate the *live* houses, map and rules before ending recording.
    pub fn can_apply_viewer_reward(
        &self,
        reward: ViewerReward<'_>,
        target: Option<&str>,
        at: Option<Cell>,
        rules: &RuleSet,
    ) -> Result<(), &'static str> {
        self.viewer_plan(reward, target, at, rules).map(drop)
    }

    fn viewer_plan(
        &self,
        reward: ViewerReward<'_>,
        target: Option<&str>,
        at: Option<Cell>,
        rules: &RuleSet,
    ) -> Result<Plan, &'static str> {
        if !self.session.is_offline_skirmish() {
            return Err("VERA:CheatUnavailable");
        }
        let (local, recipient) = self.resolve_trainer_spawn_houses(target)?;
        let mut plan = Plan {
            local,
            recipient,
            anchor: (0, 0),
            attack: None,
            shield: Vec::new(),
        };
        if let ViewerReward::Credits(amount) = reward {
            let money = crate::sim::credit_income::available_money(&self.houses, recipient);
            if at.is_some()
                || !(1..=5000).contains(&amount)
                || money > MAX_MONEY_TARGET - i32::from(amount)
            {
                return Err("VERA:StreamBadCredits");
            }
            return Ok(plan);
        }
        let anchor = self.skirmish_anchor(recipient, at)?;
        plan.anchor = anchor;
        match reward {
            ViewerReward::Reinforcements { unit, count, rival } => {
                if !(1..=50).contains(&count) {
                    return Err("VERA:StreamBadCount");
                }
                let ty = skirmish_spawn_type(rules, unit, count)?;
                if let Some(name) = rival {
                    let (_, other) = self.resolve_trainer_spawn_houses(Some(name))?;
                    if other == local
                        || (recipient != local && recipient != other)
                        || self.house_alliances.is_allied(&self.interner, local, other)
                        || self.house_alliances.is_allied(&self.interner, other, local)
                    {
                        return Err("VERA:StreamTwoSides");
                    }
                    let enemy = if recipient == local { other } else { local };
                    let destination = self.skirmish_anchor(enemy, None)?;
                    if !ty.can_attack_move() {
                        return Err("VERA:CheatUnit");
                    }
                    if at.is_none()
                        && ty.movement_zone != MovementZone::Fly
                        && let Some(zones) = self
                            .zone_grid()
                            .and_then(|grid| grid.map_for(ty.movement_zone))
                    {
                        plan.anchor = landing(zones, anchor, destination);
                    }
                    plan.attack = Some(destination);
                }
            }
            ViewerReward::IronCurtain => {
                let frame = self.session.binary_frame();
                // A defensive gift never kills infantry or organic vehicles,
                // removes an ally's shield, or resets an existing timer.
                for slot in self.entities().live_slots() {
                    if slot.owner() != recipient
                        || !slot.status().is_live_on_map(slot.hot().is_alive())
                    {
                        continue;
                    }
                    let Some(entity) = slot.entity() else {
                        continue;
                    };
                    if entity.position.rx().abs_diff(anchor.0) > SHIELD_RADIUS
                        || entity.position.ry().abs_diff(anchor.1) > SHIELD_RADIUS
                        || is_invulnerable(slot.invulnerability().as_ref(), frame)
                    {
                        continue;
                    }
                    let Some(ty) = self.interner.object_type(entity.type_ref(), rules) else {
                        continue;
                    };
                    if ty.organic
                        || ty.category == ObjectCategory::Infantry
                        || ares_curtain_duration(
                            Some(ty),
                            SHIELD_FRAMES,
                            InvulnKind::IronCurtain,
                            rules.ares(),
                        ) <= 0
                    {
                        continue;
                    }
                    plan.shield.push(slot.id());
                }
                if plan.shield.is_empty() {
                    return Err("VERA:StreamNoShield");
                }
            }
            ViewerReward::Storm => {
                if self.lightning_storm.count_occupied() != 0 {
                    return Err("VERA:StreamStormActive");
                }
                if rules.general.lightning_storm_duration <= 0 {
                    return Err("VERA:CheatUnavailable");
                }
            }
            ViewerReward::Nuke => {
                if rules
                    .weapon(crate::sim::combat::world_receiver::NUKE_PAYLOAD_WEAPON)
                    .and_then(|weapon| rules.weapon_warhead(weapon))
                    .is_none()
                {
                    return Err("VERA:CheatUnavailable");
                }
            }
            ViewerReward::Credits(_) => unreachable!(),
        }
        Ok(plan)
    }

    /// Execute directly, preserving the players' silo ownership, sidebar and
    /// superweapon charge. The result is the actual unit or credit count,
    /// or one for a successful single effect.
    pub fn apply_viewer_reward(
        &mut self,
        reward: ViewerReward<'_>,
        target: Option<&str>,
        at: Option<Cell>,
        rules: &RuleSet,
    ) -> Result<u16, &'static str> {
        let _canonical = self.effective_shared_cell_dummy().attach_canonical();
        let Plan {
            local,
            recipient,
            anchor,
            attack,
            shield,
        } = self.viewer_plan(reward, target, at, rules)?;
        self.debug_tools.owner = Some(local);
        self.debug_tools.modified = true;
        let cell = (anchor.0 as i16, anchor.1 as i16);
        match reward {
            ViewerReward::Reinforcements { unit, count, .. } => {
                let object = skirmish_spawn_type(rules, unit, count)?;
                let tick = self.session.tick();
                let mut group = Vec::new();
                let placed = self.spawn_skirmish_units(
                    recipient,
                    object,
                    count,
                    anchor,
                    rules,
                    |entity_id| {
                        if let Some((x, y)) = attack {
                            group.push(CommandEnvelope::new(
                                recipient,
                                tick,
                                Command::AttackMove {
                                    entity_id,
                                    target: None,
                                    destination: Some(TargetKind::Cell(x, y)),
                                },
                            ));
                        }
                    },
                )?;
                if !group.is_empty() {
                    self.apply_house_order_groups(vec![group], rules, &mut FrameEffects::empty());
                }
                return match placed {
                    CheatEffect::Spawned { placed, .. } => Ok(placed),
                    _ => Err("VERA:CheatUnavailable"),
                };
            }
            ViewerReward::Credits(count) => self.add_credits(recipient, i32::from(count)),
            ViewerReward::IronCurtain => {
                let frame = self.session.binary_frame();
                for id in shield {
                    if let Some(entity) = self.substrate.entities.get(id) {
                        let ty = self.interner.object_type(entity.type_ref(), rules);
                        self.substrate.entities.techno_iron_curtain(
                            id,
                            ty,
                            frame,
                            SHIELD_FRAMES,
                            InvulnKind::IronCurtain,
                            rules.ares(),
                        );
                    }
                }
            }
            ViewerReward::Storm => self.lightning_storm_start(
                rules,
                rules.general.lightning_storm_duration,
                rules.general.lightning_deferment.max(0),
                cell,
                None,
            ),
            ViewerReward::Nuke => {
                let before = self.projectiles.len();
                crate::sim::world::launch_nuke_payload_at_cell(
                    self.object_placement_scope.depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    cell,
                    None,
                    Some(local),
                )
                .ok_or("VERA:CheatUnavailable")?;
                // The payload schedules admission of its projectile. Finish
                // the call before reporting a successful strike.
                self.apply_call_follow_ups(rules, &mut FrameEffects::empty());
                if self.projectiles.len() <= before {
                    return Err("VERA:CheatUnavailable");
                }
            }
        }
        self.note_revision();
        Ok(match reward {
            ViewerReward::Credits(amount) => amount,
            _ => 1,
        })
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn viewer_gifts_use_a_landing_only_across_separate_ground_zones() {
        let home = (10, 20);
        let enemy = (60, 20);
        let grass = ZoneMap::new(vec![1; 80 * 40], None, 80, 40);
        assert_eq!(landing(&grass, home, enemy), home);
        let cells = (0..80 * 40)
            .map(|i| match i % 80 {
                0..=29 => 1,
                40.. => 2,
                _ => ZONE_INVALID,
            })
            .collect();
        let islands = ZoneMap::new(cells, None, 80, 40);
        assert_eq!(landing(&islands, home, enemy), (42, 20));
        assert_eq!(landing(&islands, enemy, home), (28, 20));
        // Missing navigation information never teleports a squad.
        let empty = ZoneMap::new(vec![ZONE_INVALID; 80 * 40], None, 80, 40);
        assert_eq!(landing(&empty, home, enemy), home);
    }
}
