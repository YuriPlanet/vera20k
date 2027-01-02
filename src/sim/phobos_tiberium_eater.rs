//! Phobos `FootExt::UpdateTiberiumEater` (`Ext/Foot/Body.cpp:16-124`),
//! hooked at the `FootClass_AI` tail (`Ext/Techno/Hooks.cpp:42-47`, hook
//! `0x4DA54E`): after the temporal prologue's `UpdateWarpInDelay`, each foot
//! object consumes tib from the cells at its type's facing-relative
//! `TiberiumEater.Cell*` offsets, credits the value, emits the optional
//! floating money label and spawns the configured animations.
//!
//! The per-type configuration lives in
//! [`crate::rules::phobos_tiberium_eater`]. The countdown is
//! `FootExt::TiberiumEater_Timer` ([`crate::sim::game_entity_state::Seldom`]),
//! with Phobos' `TimerStruct` rules: an in-progress timer pauses under limbo,
//! deactivation or EMP (unless `TiberiumEater.UnderEMP` is true), and a
//! successful eat starts the `TransDelay` countdown.

use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::{AnimWorldCoord, spawn::resolved_anim_names};
use crate::sim::bounty::BountyText;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::FrameEffects;

use super::world::Simulation;

impl Simulation {
    /// Phobos `FootExt::UpdateTiberiumEater` on `id`.
    pub(crate) fn phobos_update_tiberium_eater(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if !rules.phobos() {
            return;
        }
        let Some((type_ref, owner)) = self
            .substrate
            .entities
            .get(id)
            .map(|entity| (entity.type_ref(), entity.owner()))
        else {
            return;
        };
        let Some(object) = self.interner.object_type(type_ref, rules) else {
            return;
        };
        let Some(eater) = object.phobos_tiberium_eater.as_ref() else {
            return;
        };

        let frame = self.session.binary_frame() as i32;
        let trans_delay = eater.trans_delay;
        let in_limbo = self.substrate.entities.in_limbo(id);
        let frozen = in_limbo
            || (!eater.under_emp
                && (self.substrate.entities.is_offline(id)
                    || self.substrate.entities.is_under_emp(id)));
        if frozen {
            if trans_delay != 0
                && let Some(entity) = self.substrate.entities.get(id)
                && entity.tiberium_eater_timer().in_progress(frame)
            {
                // `StartTime++` freezes the remaining countdown for this frame.
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.tiberium_eater_timer_mut().delay(1);
                }
            }
            return;
        }
        if trans_delay != 0
            && self
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.tiberium_eater_timer().in_progress(frame))
        {
            return;
        }

        let binary_frame = self.session.binary_frame();
        let Some(raw_facing) = self.substrate.entities.body_facing_dir(id, binary_frame) else {
            return;
        };
        let facing: u8 = if raw_facing >= 7 { 0 } else { raw_facing + 1 };
        let location_z = {
            let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
                return;
            };
            crate::sim::movement::ground_pose::object_world_z_leptons(
                entity,
                status.on_bridge(),
                self.map.resolved_terrain.as_ref(),
            )
        };
        let num_ore_purifiers = crate::sim::miner::miner_system::count_purifiers_for_owner(
            &self.substrate.entities,
            &self.interner,
            rules,
            owner,
        );
        let purifier_bonus = f32::from_bits(rules.general.purifier_bonus.bits());
        let cash_multiplier = eater.cash_multiplier;
        let amount_per_cell = eater.amount_per_cell;
        let mut active = false;

        for cell_offset in &eater.cells {
            let pos = {
                let Some(entity) = self.substrate.entities.get(id) else {
                    return;
                };
                let Some(hot) = self.substrate.entities.hot_of(id) else {
                    return;
                };
                let Some(object) = self.interner.object_type(entity.type_ref(), rules) else {
                    return;
                };
                let snap = crate::sim::combat::fire_coord::FireSource::of_entity(
                    entity,
                    hot.body_facing(),
                    hot.attack_target().target(),
                );
                crate::sim::combat::fire_coord::laser_trail_coordinate(
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    binary_frame,
                    rules,
                    &snap,
                    object,
                    [cell_offset[0], cell_offset[1], 0],
                    false,
                )
            };
            let Some(cell) = Self::map_coord_cell(&self.map.resolved_terrain, pos.x, pos.y) else {
                continue;
            };
            let view = {
                let Some(grid) = self.map.overlay_grid.as_ref() else {
                    continue;
                };
                match crate::sim::tiberium::tiberium_cell_view(
                    grid,
                    rules.overlay_registry(),
                    &rules.tiberium_types,
                    cell,
                ) {
                    Ok(Some(view)) => view,
                    Ok(None) | Err(_) => continue,
                }
            };
            let contained = view.nominal_value;
            if contained == 0 {
                continue;
            }
            let Some(tiberium) = rules.tiberium_types.get(view.tiberium_type) else {
                continue;
            };
            let tiberium_value = tiberium.value;
            if tiberium_value <= 0 {
                // Native divides by `TiberiumClass::Value`; malformed non-positive
                // values would fault there, so refuse the cell instead of panicking.
                continue;
            }
            let tiberium_amount = (f64::from(contained) / f64::from(tiberium_value)) as i32;
            let amount = if amount_per_cell > 0 {
                amount_per_cell.min(tiberium_amount)
            } else {
                tiberium_amount
            };
            if Self::reduce_tiberium_at_with_native_context(
                &self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &self.substrate,
                &mut self.map.resolved_terrain,
                &mut self.map.overlay_grid,
                &mut self.dirty_cells,
                cell,
                amount,
                rules,
                Some(rules.overlay_registry()),
            )
            .is_err()
            {
                continue;
            }
            let multiplier =
                cash_multiplier * (1.0_f32 + (num_ore_purifiers as f32) * purifier_bonus);
            let value = ((amount.wrapping_mul(tiberium_value) as f32) * multiplier).round() as i32;
            crate::sim::credit_income::transact_money(&mut self.houses, owner, value);
            active = true;

            // `IsClearlyVisibleTo(CurrentPlayer)` and the shroud/visual-character
            // checks are the client's share of `FlyingStrings::AddMoneyString`
            // (`app/presentation/flying_credits.rs`); the simulation emits the
            // formed label with its house filter and offset.
            if eater.display
                && value != 0
                && let Some(mut coord) =
                    cell_center_world_coords(self.map.resolved_terrain.as_ref(), cell)
            {
                coord.z = coord.z.max(location_z);
                effects.emit_bounty_text(
                    self.client_world(),
                    rules,
                    BountyText {
                        entity_id: id,
                        amount: value,
                        coord,
                        z_offset: 0,
                        display_to: Some(eater.display_to_house),
                        display_owner: Some(owner),
                        pixel_offset: eater.display_offset,
                    },
                );
            }

            let tiberium_idx = usize::from(view.tiberium_type.0);
            let anims = eater
                .anims_tiberiums
                .get(tiberium_idx)
                .and_then(|slot| slot.as_ref())
                .unwrap_or(&eater.anims);
            let resolved = resolved_anim_names(rules, anims);
            let anim_count = resolved.len();
            if anim_count == 0 {
                continue;
            }
            let picked = match anim_count {
                1 => resolved[0],
                8 => resolved[usize::from(facing)],
                _ => {
                    let pick = self
                        .scenario_rng
                        .next_range_i32_inclusive(0, anim_count as i32 - 1)
                        as usize;
                    resolved[pick]
                }
            };
            let type_id = self.interner.intern(picked);
            self.spawn_owned_anim(
                rules,
                type_id,
                AnimWorldCoord {
                    x: pos.x,
                    y: pos.y,
                    z: pos.z,
                },
                0,
                0x600,
                owner,
                eater.anim_move.then_some(id),
                None,
            );
        }

        if active
            && trans_delay != 0
            && let Some(entity) = self.substrate.entities.get_mut(id)
        {
            entity.tiberium_eater_timer_mut().start(frame, trans_delay);
        }
    }
}

/// `CellClass::GetCoords` for `cell`: the canonical cell's own centre and
/// ground Z. Off-terrain fixtures use the flat centre at Z 0.
fn cell_center_world_coords(
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> Option<ProjectileCoord> {
    match terrain {
        Some(terrain) => {
            let cells = NativeCellQuery::canonical(terrain);
            let center_x = i32::from(cell.0) * 256 + 128;
            let center_y = i32::from(cell.1) * 256 + 128;
            let identity = cells.lookup_world(center_x, center_y);
            let (x, y, z) = crate::sim::cell_kernel::native_cell_own_coords(identity, &cells)?;
            Some(ProjectileCoord::new(x as i32, y as i32, z as i32))
        }
        None => Some(ProjectileCoord::new(
            i32::from(cell.0) * 256 + 128,
            i32::from(cell.1) * 256 + 128,
            0,
        )),
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "phobos_tiberium_eater_tests.rs"]
mod tests;
