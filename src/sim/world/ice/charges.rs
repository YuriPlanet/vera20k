// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! A force-fire shot can fix Ivan's timed charge to a frozen cell. Terrain
//! has no carrier to run a fuse, so the bomb pass visits these in plant order.

use super::{
    ExplosionIce, FrameEffects, IceRun, OverlayTypeRegistry, ProjectileCoord, ResolvedTerrainGrid,
    RuleSet, SimSoundEvent, Simulation, cell_has_bridge_head, open_ice_cell, sides,
};
use crate::sim::bomb::Bomb;
use crate::sim::combat::combat_weapon::current_weapon;
use crate::sim::intern::InternedId;
use crate::sim::projectile::cell_target_coord;
use vera20k_sim_world::sim::bomb_state::ivan_bomb_settings;

#[derive(Clone, Hash, serde::Serialize, serde::Deserialize)]
pub(in crate::sim::world) struct IceCharge {
    cell: (u16, u16),
    bomb: Bomb,
}

fn frozen(terrain: &ResolvedTerrainGrid, cell: (u16, u16)) -> bool {
    terrain.uses_bundled_ice()
        && terrain
            .cell(cell.0, cell.1)
            .is_some_and(|c| !c.has_bridge_deck)
        && !cell_has_bridge_head(Some(terrain), cell)
        && terrain.ice_tiles().is_some_and(|tiles| {
            tiles.is_smoothed_family(terrain.ice_tile_at((cell.0 as i16, cell.1 as i16)))
        })
}

/// Gather the connected sheet before the ordinary explosion or any of the
/// neighbour updates can change it. A bank or open channel stops the fracture.
fn footprint(terrain: &ResolvedTerrainGrid, cell: (u16, u16)) -> Vec<(i16, i16)> {
    const RADIUS: i16 = 3;
    let centre = (cell.0 as i16, cell.1 as i16);
    let mut cells = vec![centre];
    let mut next = 0;
    while next < cells.len() {
        for (x, y) in sides(cells[next]) {
            if x >= 0
                && y >= 0
                && (x - centre.0).pow(2) + (y - centre.1).pow(2) <= RADIUS * RADIUS
                && !cells.contains(&(x, y))
                && frozen(terrain, (x as u16, y as u16))
            {
                cells.push((x, y));
            }
        }
        next += 1;
    }
    cells
}

impl Simulation {
    /// The ground attack keeps its ordinary movement, range and weapon checks.
    pub fn ivan_ice_target(&self, id: u64, cell: (u16, u16), rules: &RuleSet) -> bool {
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return false;
        };
        if !frozen(terrain, cell) {
            return false;
        }
        let Some(actor) = self.substrate.entities.get_if_object_alive(id) else {
            return false;
        };
        let Some(kind) = self.interner.object_type(actor.type_ref(), rules) else {
            return false;
        };
        kind.ivan
            && actor.category().is_infantry()
            && current_weapon(actor, kind, &self.substrate.entities, rules, &self.interner)
                .and_then(|weapon| rules.warhead(weapon.warhead.as_deref()?))
                .is_some_and(|warhead| warhead.ivan_bomb)
    }

    fn visible_ice_charges(&self) -> impl Iterator<Item = &IceCharge> {
        self.map.ice_charges.iter().filter(|charge| {
            self.session.is_observer_view()
                || self.session.current_house() == Some(charge.bomb.house())
        })
    }

    /// Keep another house's hidden charges out of the targeting cursor.
    pub fn sees_ice_charge(&self, cell: (u16, u16)) -> bool {
        self.visible_ice_charges().any(|charge| charge.cell == cell)
    }

    pub(crate) fn plant_ice_charge(
        &mut self,
        id: u64,
        cell: (u16, u16),
        weapon: Option<InternedId>,
        rules: &RuleSet,
    ) -> bool {
        if !self.ivan_ice_target(id, cell, rules) {
            return false;
        }
        if self
            .map
            .ice_charges
            .iter()
            .any(|charge| charge.cell == cell)
        {
            return true;
        }
        let Some(actor) = self.substrate.entities.get(id) else {
            return false;
        };
        let house = actor.owner();
        let now = self.session.binary_frame() as i32;
        let weapon = weapon.filter(|_| rules.ares_form());
        let settings = ivan_bomb_settings(&self.interner, weapon, rules);
        let delay = settings
            .delay
            .unwrap_or(rules.combat_damage.ivan_timed_delay);
        let bomb = Bomb::planted(id, house, now, now.wrapping_add(delay), None, weapon, false);
        self.map.ice_charges.push(IceCharge { cell, bomb });
        if let Some(sound) = settings
            .attach_sound
            .as_ref()
            .unwrap_or(&rules.general.bomb_attach_sound)
        {
            let (sub_x, sub_y) = crate::util::lepton::subcell_lepton_offset(None);
            self.sound_events.emit(SimSoundEvent::VocAt {
                sound_id: rules.sound_name(sound),
                audible_to: Some([house, house]),
                rx: cell.0,
                ry: cell.1,
                sub_x,
                sub_y,
                world_z_leptons: cell_target_coord(
                    self.map.resolved_terrain.as_ref(),
                    cell.0,
                    cell.1,
                )
                .z,
            });
        }
        true
    }

    /// Reuse the normal bomb clock and only show the planter's charges.
    pub fn ice_charge_clocks(
        &self,
        rules: &RuleSet,
    ) -> impl Iterator<Item = (ProjectileCoord, usize)> + '_ {
        let frame = self.session.binary_frame() as i32;
        let rate = rules.combat_damage.ivan_icon_flicker_rate;
        self.visible_ice_charges().map(move |charge| {
            let bomb = &charge.bomb;
            let (x, y) = charge.cell;
            let delay = bomb.end_frame().wrapping_sub(bomb.start_frame());
            let index = bomb.clock_frame(frame, delay, rate).unwrap_or(0).max(0) as usize;
            (
                cell_target_coord(self.map.resolved_terrain.as_ref(), x, y),
                index,
            )
        })
    }

    pub(in crate::sim::world) fn tick_ice_charges(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let frame = self.session.binary_frame();
        let mut bridge_changed = false;
        let mut index = 0;
        while index < self.map.ice_charges.len() {
            let charge = &self.map.ice_charges[index];
            let cell = charge.cell;
            let Some(terrain) = self
                .map
                .resolved_terrain
                .as_ref()
                .filter(|t| frozen(t, cell))
            else {
                // A ship or an earlier blast took the ice out from under it.
                self.map.ice_charges.remove(index);
                continue;
            };
            if !charge.bomb.expired(frame as i32) {
                index += 1;
                continue;
            }
            let mut bomb = self.map.ice_charges.remove(index).bomb;
            if bomb
                .planter()
                .is_some_and(|id| !self.substrate.entities.is_object_alive(id))
            {
                bomb.forget_planter();
            }
            let Some(tiles) = terrain.ice_tiles() else {
                continue;
            };
            let cells = footprint(terrain, cell);
            let location = cell_target_coord(Some(terrain), cell.0, cell.1);
            bridge_changed |= self.detonate_ice_charge(&bomb, location, rules, registry, effects);

            // Keep Ivan's normal unit damage. Only ice gets the wider radius.
            let mut run = IceRun::new(tiles, rules);
            for coord in cells {
                if !tiles
                    .is_smoothed_family(super::ice_tile(self.map.resolved_terrain.as_ref(), coord))
                {
                    continue;
                }
                open_ice_cell(
                    &mut self.map,
                    &mut self.scenario_rng,
                    &mut run,
                    coord,
                    frame,
                    rules,
                );
                self.substrate
                    .call_follow_ups
                    .push(crate::sim::world::CallFollowUp::SinkIce { cell: coord });
            }
            self.apply_call_follow_ups(rules, effects);
            self.finish_explosion_ice(ExplosionIce { run, broke: true }, rules, registry);
        }
        bridge_changed
    }
}
