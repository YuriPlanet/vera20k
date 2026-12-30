// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! A force-fire shot can fix Ivan's timed charge to a frozen cell. Terrain
//! has no carrier to run a fuse, so the bomb pass visits these in plant order.

use super::{
    EntityStore, ExplosionIce, FrameChannel, FrameEffects, IceRun, OverlayTypeRegistry,
    ProjectileCoord, ResolvedTerrainGrid, RuleSet, SimSoundEvent, Simulation, StringInterner,
    WorldMap, cell_has_bridge_head, open_ice_cell, sides,
};
use crate::sim::bomb::Bomb;
use crate::sim::combat::combat_weapon::current_weapon;
use crate::sim::intern::InternedId;
use crate::sim::projectile::cell_target_coord;
use vera20k_sim_world::sim::bomb_state::ivan_bomb_settings;

#[derive(Clone, Hash, serde::Serialize, serde::Deserialize)]
struct IceCharge {
    cell: (u16, u16),
    bomb: Bomb,
}

#[derive(Clone, Default, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(in crate::sim::world) struct IceCharges {
    armed: Vec<IceCharge>,
}

impl IceCharges {
    pub(in crate::sim::world) fn clear(&mut self) {
        self.armed.clear();
    }

    pub(in crate::sim::world) fn is_empty(&self) -> bool {
        self.armed.is_empty()
    }

    pub(super) fn dislodge(&mut self, (x, y): (i16, i16)) {
        self.armed
            .retain(|charge| charge.cell != (x as u16, y as u16));
    }

    // Any blast can remove earlier and later neighbours. Find the next
    // due charge in the surviving list, in its original planting order.
    fn take_due(&mut self, frame: u32) -> Option<IceCharge> {
        let index = self
            .armed
            .iter()
            .position(|charge| charge.bomb.expired(frame as i32))?;
        Some(self.armed.remove(index))
    }
}

pub(crate) fn supports_ice_charge(terrain: &ResolvedTerrainGrid, cell: (u16, u16)) -> bool {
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
                && supports_ice_charge(terrain, (x as u16, y as u16))
            {
                cells.push((x, y));
            }
        }
        next += 1;
    }
    cells
}

pub(crate) fn plant_ice_charge(
    map: &mut WorldMap,
    entities: &EntityStore,
    interner: &StringInterner,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    frame: u32,
    id: u64,
    cell: (u16, u16),
    weapon: Option<InternedId>,
    rules: &RuleSet,
) -> bool {
    let Some(terrain) = map.resolved_terrain.as_ref() else {
        return false;
    };
    if !supports_ice_charge(terrain, cell) {
        return false;
    }
    let Some(actor) = entities.get_if_object_alive(id) else {
        return false;
    };
    if !actor.category().is_infantry()
        || !interner
            .object_type(actor.type_ref(), rules)
            .is_some_and(|kind| kind.ivan)
    {
        return false;
    }
    if map
        .ice_charges
        .armed
        .iter()
        .any(|charge| charge.cell == cell)
    {
        return true;
    }
    let house = actor.owner();
    let now = frame as i32;
    let weapon = weapon.filter(|_| rules.ares_form());
    let settings = ivan_bomb_settings(interner, weapon, rules);
    let delay = settings
        .delay
        .unwrap_or(rules.combat_damage.ivan_timed_delay);
    let bomb = Bomb::planted(id, house, now, now.wrapping_add(delay), None, weapon, false);
    map.ice_charges.armed.push(IceCharge { cell, bomb });
    if let Some(sound) = settings
        .attach_sound
        .as_ref()
        .unwrap_or(&rules.general.bomb_attach_sound)
    {
        let (sub_x, sub_y) = crate::util::lepton::subcell_lepton_offset(None);
        sound_events.emit(SimSoundEvent::VocAt {
            sound_id: rules.sound_name(sound),
            audible_to: Some([house, house]),
            rx: cell.0,
            ry: cell.1,
            sub_x,
            sub_y,
            world_z_leptons: cell_target_coord(Some(terrain), cell.0, cell.1).z,
        });
    }
    true
}

impl Simulation {
    /// The ground attack keeps its ordinary movement, range and weapon checks.
    pub fn ivan_ice_target(&self, id: u64, cell: (u16, u16), rules: &RuleSet) -> bool {
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return false;
        };
        if !supports_ice_charge(terrain, cell) {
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
        self.map.ice_charges.armed.iter().filter(|charge| {
            self.session.is_observer_view()
                || self.session.active_player_view_house() == Some(charge.bomb.house())
        })
    }

    /// Keep another house's hidden charges out of the targeting cursor.
    pub fn sees_ice_charge(&self, cell: (u16, u16)) -> bool {
        self.visible_ice_charges().any(|charge| charge.cell == cell)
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
        while let Some(IceCharge { cell, mut bomb }) = self.map.ice_charges.take_due(frame) {
            let Some(terrain) = self
                .map
                .resolved_terrain
                .as_ref()
                .filter(|t| supports_ice_charge(t, cell))
            else {
                continue;
            };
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
            let Some(changed) = self.detonate_ice_charge(&bomb, location, rules, registry, effects)
            else {
                continue;
            };
            bridge_changed |= changed;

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

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::IceTiles;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::projectile::{
        ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload, ProjectileTarget,
    };

    const TILES: IceTiles = IceTiles {
        ice: [4096, 4160, 4224],
        water: 314,
        shore: 4288,
    };

    fn crossing(tank: bool) -> (Simulation, RuleSet, u64, Option<u64>) {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[AudioVisual]\nIceGrowthRate=1\n\
             [CombatDamage]\nIvanWarhead=Blast\nIvanDamage=400\nIvanTimedDelay=10\n\
             [InfantryTypes]\n0=IVAN\n[VehicleTypes]\n0=TANK\n\
             [IVAN]\nIvan=yes\nStrength=125\nPrimary=Charge\n\
             [TANK]\nStrength=500\n[Charge]\nDamage=400\nProjectile=Invisible\nWarhead=Fuse\n\
             [Invisible]\nInviso=yes\n[Warheads]\n0=Fuse\n1=Blast\n\
             [Fuse]\nIvanBomb=yes\n[Blast]\nCellSpread=1\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 29);
        let ivan = sim
            .spawn_object_at_height("IVAN", "Americans", 6, 12, 0, 0, &rules)
            .unwrap();
        let tank = tank.then(|| {
            sim.spawn_object_at_height("TANK", "Russians", 12, 12, 0, 0, &rules)
                .unwrap()
        });
        sim.session
            .install_current_house(sim.interner.get("Americans"));
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        terrain.test_install_bundled_ice_catalog(TILES);
        for y in 7..=17 {
            for x in 8..=26 {
                terrain.set_ice_tile((x, y), TILES.ice[0], true).unwrap();
                terrain.recalc_ice_cell((x, y)).unwrap();
            }
        }
        (sim, rules, ivan, tank)
    }

    fn plant(sim: &mut Simulation, rules: &RuleSet, ivan: u64, x: u16, frame: u32) {
        assert!(plant_ice_charge(
            &mut sim.map,
            &sim.substrate.entities,
            &sim.interner,
            &mut sim.sound_events,
            frame,
            ivan,
            (x, 12),
            None,
            rules,
        ));
        assert!(sim.sees_ice_charge((x, 12)));
    }

    fn wet(sim: &Simulation, x: i16) -> bool {
        TILES.is_edge_piece(sim.resolved_terrain().unwrap().ice_tile_at((x, 12)))
    }

    #[test]
    fn a_lost_tank_target_cannot_turn_into_a_ground_charge() {
        for lost in [true, false] {
            let (mut sim, rules, ivan, tank) = crossing(true);
            let tank = tank.unwrap();
            let payload = ProjectilePayload::new(400, sim.interner.intern("Fuse"), None, false)
                .with_installed_weapon(Some(sim.interner.intern("Charge")));
            let target = ProjectileTarget::Entity(tank);
            sim.projectiles
                .construct(1000, 1000, 0, ivan, target, payload);
            if lost {
                sim.projectiles
                    .lose_targets(tank, ProjectileTarget::Cell { rx: 12, ry: 12 });
            }
            let shot = sim.projectiles.current_detonation(ProjectileDetonation {
                projectile_id: 1000,
                source_id: ivan,
                target,
                payload,
                impact: cell_target_coord(sim.resolved_terrain(), 12, 12),
                reason: ProjectileDetonationReason::ReachedTarget,
            });
            assert_eq!(matches!(shot.target, ProjectileTarget::Cell { .. }), lost);
            sim.commit_projectile_detonations(&rules, None, &[shot], &mut FrameEffects::default());
            assert_eq!(sim.bombs.record(tank).is_some(), !lost);
            assert!(sim.map.ice_charges.is_empty());
        }
    }

    #[test]
    fn breaking_the_support_cancels_a_charge_before_next_frame_growth() {
        let (mut sim, rules, ivan, _) = crossing(false);
        plant(&mut sim, &rules, ivan, 12, 0);
        let mut run = IceRun::new(TILES, &rules);
        open_ice_cell(
            &mut sim.map,
            &mut sim.scenario_rng,
            &mut run,
            (12, 12),
            1,
            &rules,
        );
        assert!(wet(&sim, 12));
        assert!(!sim.sees_ice_charge((12, 12)));

        // Use a growable edge from the first family, regardless of the
        // randomly chosen family used to draw the opening.
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        terrain.set_ice_tile((12, 12), TILES.ice[0] + 18, true);
        terrain.cell_mut_for_test(12, 12).unwrap().legacy_ice_byte = 1;
        sim.set_playfield_bounds_for_test(None);
        sim.session.set_ice_growth(1);
        sim.tick_ice_growth_for_test(&rules);
        assert!(!wet(&sim, 12));
        sim.session.set_binary_frame_for_test(12);
        sim.tick_ice_charges(&rules, None, &mut FrameEffects::default());
        assert!(!wet(&sim, 12));
    }

    #[test]
    fn one_blast_dislodges_a_later_fuse_without_skipping_a_distant_blast() {
        let (mut sim, mut rules, ivan, _) = crossing(false);
        rules.combat_damage.ivan_timed_delay = 40;
        plant(&mut sim, &rules, ivan, 13, 0);
        rules.combat_damage.ivan_timed_delay = 10;
        plant(&mut sim, &rules, ivan, 12, 1);
        plant(&mut sim, &rules, ivan, 22, 1);
        sim.session.set_binary_frame_for_test(12);
        sim.tick_ice_charges(&rules, None, &mut FrameEffects::default());
        assert!(wet(&sim, 12) && wet(&sim, 13) && wet(&sim, 22));
        assert!(!wet(&sim, 16));
        assert!(sim.map.ice_charges.is_empty());
    }

    #[test]
    fn changing_the_viewer_hides_the_charge_without_changing_the_battle() {
        let (mut sim, rules, ivan, _) = crossing(false);
        let before = sim.state_hash();
        plant(&mut sim, &rules, ivan, 12, 0);
        let armed = sim.state_hash();
        assert_ne!(before, armed);
        assert_eq!(sim.ice_charge_clocks(&rules).count(), 1);
        sim.session
            .install_current_house(sim.interner.get("Russians"));
        assert!(!sim.sees_ice_charge((12, 12)));
        assert_eq!(sim.ice_charge_clocks(&rules).count(), 0);
        assert_eq!(sim.state_hash(), armed);
    }

    #[test]
    fn a_charge_without_a_blast_warhead_leaves_the_ice_intact() {
        let (mut sim, mut rules, ivan, _) = crossing(false);
        rules.combat_damage.ivan_warhead = None;
        plant(&mut sim, &rules, ivan, 12, 0);
        sim.session.set_binary_frame_for_test(11);
        sim.tick_ice_charges(&rules, None, &mut FrameEffects::default());
        assert!(sim.map.ice_charges.is_empty());
        assert!(!wet(&sim, 12));
    }
}
