//! VERA's one-shot commands for the local player in an offline skirmish.

use crate::map::cell_index::square_ring_cells;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::cell_rect::{CellPassabilityArgs, CellRef, check_cell_passability};
use crate::sim::find_nearby_cell::RADIUS_HARD_CAP;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::Simulation;

pub const MAX_SPAWN_COUNT: u16 = 2_000;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkirmishCheat {
    Money(i32),
    SpySat,
    /// Saved before cursor placement. This form always uses the original base position.
    Spawn {
        type_id: String,
        count: u16,
    },
    /// Store the selected map cell so playback is independent of the camera and pointer.
    SpawnAt {
        type_id: String,
        count: u16,
        cell: (u16, u16),
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheatEffect {
    Money(i32),
    SpySat,
    Spawned {
        placed: u16,
        requested: u16,
        type_id: String,
    },
}

/// Chat validates the order before choosing a location. Placement and replay
/// resolve it against the same match rules when executing it.
pub fn skirmish_spawn_type<'a>(
    rules: &'a RuleSet,
    type_id: &str,
    count: u16,
) -> Result<&'a crate::rules::object_type::ObjectType, &'static str> {
    if !(1..=MAX_SPAWN_COUNT).contains(&count) {
        return Err("VERA:CheatUsage");
    }
    // A vehicle keeps its ID even if a mod also registers infantry under
    // that name. Existing commands and replays resolved vehicles first.
    rules
        .object_in_category(ObjectCategory::Vehicle, type_id)
        .or_else(|| rules.task_force_member_object(type_id))
        .ok_or("VERA:CheatUnit")
}

impl Simulation {
    pub fn apply_skirmish_cheat(
        &mut self,
        cheat: &SkirmishCheat,
        rules: &RuleSet,
    ) -> Result<CheatEffect, &'static str> {
        // Offline Skirmish only: no lockstep peers, and multiplayer rules
        // rather than a campaign's.
        if self.session.execution_topology().is_lockstep()
            || !self
                .session
                .rule_policy()
                .bootstrap()
                .uses_multiplayer_rules()
        {
            return Err("VERA:CheatUnavailable");
        }
        let owner = self
            .session
            .current_house()
            .ok_or("VERA:CheatUnavailable")?;
        let house = self.houses.get(&owner).ok_or("VERA:CheatUnavailable")?;
        if self.session.is_observer_house(owner)
            || house.is_defeated()
            || !house.is_controlled_by_human(self.session.rule_policy())
        {
            return Err("VERA:CheatUnavailable");
        }
        let _canonical = self.effective_shared_cell_dummy().attach_canonical();
        match cheat {
            SkirmishCheat::Money(amount) => {
                if *amount <= 0 {
                    return Err("VERA:CheatUsage");
                }
                let wallet = house.economy();
                if wallet
                    .credits()
                    .max(wallet.available_money())
                    .checked_add(*amount)
                    .is_none()
                {
                    return Err("VERA:CheatFunds");
                }
                self.note_revision();
                crate::sim::credit_income::add_credits(&mut self.houses, owner, *amount);
                Ok(CheatEffect::Money(*amount))
            }
            SkirmishCheat::SpySat => {
                self.note_revision();
                // The Reveal crate and the Spy Satellite use MapClass::Reveal @ 0x00577D90.
                self.house_maps().set_explored(owner, true, rules);
                Ok(CheatEffect::SpySat)
            }
            SkirmishCheat::Spawn { type_id, count } => {
                self.spawn_skirmish_units(owner, type_id, *count, None, rules)
            }
            SkirmishCheat::SpawnAt {
                type_id,
                count,
                cell,
            } => self.spawn_skirmish_units(owner, type_id, *count, Some(*cell), rules),
        }
    }

    pub(crate) fn validate_skirmish_spawn_plan<'a>(
        &self,
        owner: InternedId,
        type_id: &str,
        count: u16,
        at: Option<(u16, u16)>,
        rules: &'a RuleSet,
    ) -> Result<(&'a crate::rules::object_type::ObjectType, (u16, u16)), &'static str> {
        let object = skirmish_spawn_type(rules, type_id, count)?;
        let bounds = self.playfield_bounds().ok_or(if at.is_some() {
            "VERA:CheatPointAtMap"
        } else {
            "VERA:CheatNoBase"
        })?;
        let in_playfield = |cell: &crate::map::resolved_terrain::ResolvedTerrainCell| {
            bounds.contains_height_aware_packed(
                i32::from(cell.rx),
                i32::from(cell.ry),
                cell.level as i8,
                cell.slope_type,
            )
        };
        let anchor = match at {
            Some((x, y)) => {
                if !self
                    .resolved_terrain()
                    .and_then(|grid| grid.cell(x, y))
                    .is_some_and(in_playfield)
                {
                    return Err("VERA:CheatPointAtMap");
                }
                (x, y)
            }
            None => self
                .houses
                .get(&owner)
                .and_then(|house| house.base_center())
                .or_else(|| {
                    self.entities()
                        .iter_with_core()
                        .find(|(_, e, core)| {
                            e.owner() == owner && core.status().is_live_on_map(core.is_alive())
                        })
                        .map(|(_, e, _)| (e.position.rx(), e.position.ry()))
                })
                .ok_or("VERA:CheatNoBase")?,
        };
        Ok((object, anchor))
    }

    pub(crate) fn spawn_skirmish_units(
        &mut self,
        owner: InternedId,
        type_id: &str,
        count: u16,
        at: Option<(u16, u16)>,
        rules: &RuleSet,
    ) -> Result<CheatEffect, &'static str> {
        let (object, (cx, cy)) =
            self.validate_skirmish_spawn_plan(owner, type_id, count, at, rules)?;
        let bounds = self.playfield_bounds().ok_or(if at.is_some() {
            "VERA:CheatPointAtMap"
        } else {
            "VERA:CheatNoBase"
        })?;
        let in_playfield = |cell: &crate::map::resolved_terrain::ResolvedTerrainCell| {
            bounds.contains_height_aware_packed(
                i32::from(cell.rx),
                i32::from(cell.ry),
                cell.level as i8,
                cell.slope_type,
            )
        };
        let center = (i32::from(cx), i32::from(cy));
        let passability = CellPassabilityArgs {
            speed_type: object.speed_type,
            ignore_infantry: false,
            ignore_vehicles: false,
            zone: None,
            movement_zone: object.movement_zone,
            level: None,
            is_bridge: false,
        };
        self.note_revision();
        let mut placed = 0;
        let max_radius = if count > 1_000 {
            i32::from(RADIUS_HARD_CAP).max(64)
        } else {
            i32::from(RADIUS_HARD_CAP)
        };
        let rings = (1..=max_radius).flat_map(|r| square_ring_cells(center, r));
        for (x, y) in std::iter::once(center).chain(rings) {
            let (Ok(rx), Ok(ry)) = (u16::try_from(x), u16::try_from(y)) else {
                continue;
            };
            let Some(cell) = self
                .map
                .resolved_terrain
                .as_ref()
                .and_then(|t| t.cell(rx, ry))
            else {
                continue;
            };
            if !in_playfield(cell)
                || cell.bridge_facts.has_structural_bridge()
                || !self
                    .occupancy()
                    .is_empty_on_layer(rx, ry, MovementLayer::Ground)
                || self.terrain_objects.cell_index().contains_key(&(rx, ry))
                || self
                    .map
                    .overlay_grid
                    .as_ref()
                    .and_then(|grid| grid.cell(rx, ry).overlay_id)
                    .is_some_and(|id| {
                        rules
                            .overlay_registry()
                            .flags(id)
                            .is_none_or(|flags| !flags.tiberium)
                    })
                || !check_cell_passability(
                    &CellRef::Real(cell),
                    passability,
                    &cell_passability_map(
                        &self.substrate.raw_cell_occupation,
                        self.map.zone_grid.as_ref(),
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                    ),
                )
                .admits()
            {
                continue;
            }
            let type_id = self.interner.intern(&object.id);
            if self
                .spawn_resolved_object_at_height(
                    object,
                    type_id,
                    owner,
                    rx,
                    ry,
                    0,
                    cell.level,
                    rules,
                    Some(rules.overlay_registry()),
                )
                .is_some_and(|id| self.entities().is_live_on_map(id))
            {
                placed += 1;
                if placed == count {
                    break;
                }
            }
        }
        // Even a refused Unlimbo can have consumed a constructor RNG draw and an ID.
        // Keep the attempt in the replay when the command placed fewer than requested.
        Ok(CheatEffect::Spawned {
            placed,
            requested: count,
            type_id: object.id.clone(),
        })
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::sim::scenario_session::ScenarioGameMode;

    #[test]
    fn money_requires_a_living_local_skirmish_player_and_room_in_the_wallet() {
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Player");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 500, 10,
            ));
        sim.session.set_current_house_for_test(Some(owner));
        let rules = RuleSet::empty_for_test();
        for mode in [
            ScenarioGameMode::Lan,
            ScenarioGameMode::Wol,
            ScenarioGameMode::Campaign,
        ] {
            crate::sim::world::install_session_mode(&mut sim.session, &mut sim.mapgen_rng, mode);
            assert_eq!(
                sim.apply_skirmish_cheat(&SkirmishCheat::Money(10000), rules),
                Err("VERA:CheatUnavailable")
            );
        }
        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            ScenarioGameMode::Skirmish,
        );
        assert_eq!(
            sim.apply_skirmish_cheat(&SkirmishCheat::Money(i32::MAX), rules),
            Err("VERA:CheatFunds")
        );
        assert_eq!(sim.houses[&owner].economy().credits(), 500);
        sim.houses.get_mut(&owner).unwrap().mark_defeated();
        assert_eq!(
            sim.apply_skirmish_cheat(&SkirmishCheat::Money(10000), rules),
            Err("VERA:CheatUnavailable")
        );
    }

}
