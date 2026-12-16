//! IonBlastClass53CB10/53CBE0/53D310: one ordered vector for Dominator's
//! forceless ripples, TAction94's damaging blast and the Tiberian Sun Ion
//! Cannon superweapon's (`sim::superweapon::ion_cannon`). Native vector AA0118,
//! itemsAA011C/countAA0128, records coord/frame/skip-forces (14h bytes).
//!
//! Execute94's table entry6DD913 and IonBlastAtWP6E3380 use the tail
//! waypoint, signed cell centre and Ground578080, WITHOUT adding the deck.
//! The constructor appends at frame0. UpdateAll visits the captured indices
//! last to first, after the object loop55B64B and before crate timers55B65A.
//! Frame0 constructs splash-last/IonBlast then IonBeam at Z+5, applies the
//! optional bridge-deck area then the ground area, then Flash48A620. Every
//! unflagged frame traverses x-major ground lists in the surrounding7x7 cells.
//!
//! The actions and force kernel draw no RNG/write no timer/detach nothing.
//! Anim.Start and AreaDamage retain their existing RNG/timer/lifecycle owners.
//! Numeric evidence: tools/ion_blast_forces.json; frame retirement and ripple
//! tables: tools/superweapon_oracle.json. Other flow rests on instructions.
//!
//! The native vector lives from process startup (53CA70) to exit (53CAB0).
//! Clear_Scene (6851F0) leaves its plain Dominator ripples at their current
//! ages across player load and scenario restart. The client holds these
//! records between worlds. VERA omits visual blasts from saves and preserves
//! pending damaging blasts in saves and hashes for deterministic restore.

use super::{FrameEffects, Simulation};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::{overlay_types::OverlayTypeRegistry, ruleset::RuleSet};
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::combat::{CombatLightRequest, RAD_NO_ATTACKER, detonation_anim, world_receiver};
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::ion_blast_ripple::{RippleFrames, spiral_point};
use crate::sim::movement::{ground_pose, locomotor::MovementLayer};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rocking::ion_blast;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::trigger_camera::trigger_waypoint_ground_coord;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

const LAST_FRAME: i32 = 79;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct IonBlast {
    coord: [i32; 3],
    frame: i32,
    skip_forces: bool,
    /// Ares `WarheadTypeExt::IonExt` (saved with the Ares globals,
    /// 100523D0): the warhead whose applyRipples (10051AE0) raised the blast.
    #[serde(default)]
    ares_warhead: Option<crate::sim::intern::InternedId>,
}

/// The live IonBlastClass vector, in constructor order.
#[derive(Debug, Clone, Default)]
pub struct IonBlasts(Vec<IonBlast>);

/// Dominator ripples between installed worlds. A live world advances them
/// in Logic (55B64B); the load dialog and shell never visit that pass.
#[derive(Default)]
pub struct RetainedDominatorRipples(Vec<IonBlast>);

impl RetainedDominatorRipples {
    /// MindControlArea (53B0CB..53B0D4) creates a forceless record holding
    /// only its coordinates and age. Ares PsyDom_Fire (10037840) uses the
    /// same record. Warhead applyRipples (10051AE0) also maps a warhead.
    pub fn take_from(&mut self, world: &mut Simulation) {
        self.0.extend(world.ion_blasts.0.extract_if(.., |blast| {
            blast.skip_forces && blast.ares_warhead.is_none()
        }));
    }

    /// Older records precede incoming effects in constructor order (53CB10).
    pub fn resume_in(&mut self, world: &mut Simulation) {
        if !self.0.is_empty() {
            world.ion_blasts.0.splice(..0, self.0.drain(..));
        }
    }
}

/// The stock fields hash as the derived hash did; an Ares warhead adds its
/// own fold, so a stock game's state hash keeps its stream.
impl Hash for IonBlast {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.coord.hash(state);
        self.frame.hash(state);
        self.skip_forces.hash(state);
        if let Some(warhead) = self.ares_warhead {
            b"ares-ion-blast-warhead-v1".hash(state);
            warhead.hash(state);
        }
    }
}

pub(super) fn save<S: serde::Serializer>(
    blasts: &IonBlasts,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    blasts
        .0
        .iter()
        .filter(|blast| !blast.skip_forces)
        .collect::<Vec<_>>()
        .serialize(serializer)
}
pub(super) fn load<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<IonBlasts, D::Error> {
    // A file supplies the same pending damage that save writes. A visual
    // ripple can return only from the live world's RetainedDominatorRipples.
    let mut blasts = Vec::<IonBlast>::deserialize(deserializer)?;
    blasts.retain(|blast| !blast.skip_forces);
    Ok(IonBlasts(blasts))
}

impl Simulation {
    /// MindControlArea53B087..53B0D4 sets skip-forces after construction.
    pub(crate) fn add_dominator_ion_blast(&mut self, coord: [i32; 3]) {
        add_dominator_ion_blast(&mut self.ion_blasts, coord)
    }
}

/// MindControlArea53B087..53B0D4 sets skip-forces after construction.
pub(crate) fn add_dominator_ion_blast(ion_blasts: &mut IonBlasts, coord: [i32; 3]) {
    ion_blasts.0.push(IonBlast {
        coord,
        frame: 0,
        skip_forces: true,
        ares_warhead: None,
    });
}

impl Simulation {
    /// Execute94 ignores the scalar and all House/actor context. Missing Rust
    /// waypoint/terrain input safely refuses the original unchecked access.
    pub(crate) fn trigger_ion_blast(&mut self, waypoint: i32) -> bool {
        trigger_ion_blast(
            &self.session,
            self.map.resolved_terrain.as_ref(),
            &mut self.ion_blasts,
            waypoint,
        )
    }
}

/// Execute94 ignores the scalar and all House/actor context. Missing Rust
/// waypoint/terrain input safely refuses the original unchecked access.
pub(crate) fn trigger_ion_blast(
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    ion_blasts: &mut IonBlasts,
    waypoint: i32,
) -> bool {
    let Some(coord) = trigger_waypoint_ground_coord(session, terrain, waypoint) else {
        return false;
    };
    add_ion_cannon_blast(ion_blasts, coord);
    true
}

/// A damaging blast at `coord` (leptons): the constructor appends it at
/// frame 0 with its forces on. TAction94 and the Tiberian Sun Ion Cannon
/// (Firestorm 2.0 SuperClass::Place case 3, `new IonBlast` 0x60BEC6) build
/// one this way.
pub(crate) fn add_ion_cannon_blast(ion_blasts: &mut IonBlasts, coord: [i32; 3]) {
    ion_blasts.0.push(IonBlast {
        coord,
        frame: 0,
        skip_forces: false,
        ares_warhead: None,
    });
}

impl Simulation {
    /// Ares WarheadTypeExt::applyRipples (installed 10051AE0), first in
    /// BulletClass_Detonate (100536E0) at its effect coordinate: an
    /// `IonCannon` or positive `Ripple.Radius` warhead constructs a blast,
    /// with DisableIonBeam (+0x10, the flag that skips the beam and the
    /// ripple forces) set unless `IonCannon=yes`, and maps it to the warhead.
    pub(crate) fn ares_apply_ripples(
        &mut self,
        coord: [i32; 3],
        warhead: &crate::rules::warhead_type::WarheadType,
    ) {
        ares_apply_ripples(&mut self.interner, &mut self.ion_blasts, coord, warhead)
    }
}

/// Ares WarheadTypeExt::applyRipples (installed 10051AE0), first in
/// BulletClass_Detonate (100536E0) at its effect coordinate: an
/// `IonCannon` or positive `Ripple.Radius` warhead constructs a blast,
/// with DisableIonBeam (+0x10, the flag that skips the beam and the
/// ripple forces) set unless `IonCannon=yes`, and maps it to the warhead.
pub(crate) fn ares_apply_ripples(
    interner: &mut StringInterner,
    ion_blasts: &mut IonBlasts,
    coord: [i32; 3],
    warhead: &crate::rules::warhead_type::WarheadType,
) {
    let Some(ion) = warhead
        .ares_combat()
        .map(|combat| combat.ion_cannon())
        .filter(|ion| ion.raises_blast())
    else {
        return;
    };
    let skip_forces = !ion.enabled();
    let ares_warhead = Some(interner.intern(&warhead.id));
    ion_blasts.0.push(IonBlast {
        coord,
        frame: 0,
        skip_forces,
        ares_warhead,
    });
}

/// The Lifetime below which a blast lives (`0x0053CBF5`: 79). Ares
/// IonBlastClass_Update_Duration (hook 0x53CBF5, installed 100541B0)
/// takes a mapped warhead's `Ripple.Radius + 1` when lower.
fn ion_blast_lifetime(interner: &StringInterner, blast: &IonBlast, rules: &RuleSet) -> i32 {
    if rules.ares()
        && let Some(ion) = ares_ion_cannon(interner, blast, rules)
    {
        return ion.blast_lifetime();
    }
    LAST_FRAME
}

fn ares_ion_cannon<'r>(
    interner: &StringInterner,
    blast: &IonBlast,
    rules: &'r RuleSet,
) -> Option<&'r crate::rules::ares_warhead::IonCannonRules> {
    let warhead = interner.warhead_type(blast.ares_warhead?, rules)?;
    Some(warhead.ares_combat()?.ion_cannon())
}

pub(super) fn hash_ion_blasts(ion_blasts: &IonBlasts, hasher: &mut impl Hasher) {
    let blasts: Vec<_> = ion_blasts
        .0
        .iter()
        .filter(|blast| !blast.skip_forces)
        .collect();
    if !blasts.is_empty() {
        b"ion-blast-pending-forces-v1".hash(hasher);
        blasts.hash(hasher);
    }
}

impl Simulation {
    ///53D310 captures the initial last index; callbacks can append another
    ///blast, which is visible immediately but waits until the next update.
    pub(super) fn update_ion_blasts(
        &mut self,
        rules: &RuleSet,
        overlays: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let mut bridge_changed = false;
        for index in (0..self.ion_blasts.0.len()).rev() {
            let blast = self.ion_blasts.0[index];
            if blast.frame >= ion_blast_lifetime(&self.interner, &blast, rules) {
                self.ion_blasts.0.remove(index);
                continue;
            }
            if !blast.skip_forces {
                let mut rock = true;
                if blast.frame == 0 {
                    let (changed, rocks) = self.start_ion_blast(&blast, rules, overlays, effects);
                    bridge_changed |= changed;
                    rock = rocks;
                }
                if rock {
                    apply_ion_blast_forces(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.interner,
                        self.map.resolved_terrain.as_ref(),
                        &self.map.shared_cell_dummy,
                        self.session.binary_frame(),
                        blast,
                        rules,
                    );
                }
            }
            self.ion_blasts.0[index].frame += 1;
        }
        bridge_changed
    }

    /// Frame 0 of a blast (`0x0053CC63..0x0053CE0A`): the splash or blast
    /// anim and the beam, the area damage and the flash. Returns whether a
    /// bridge changed and whether this frame's ripple forces run. Ares
    /// IonBlastClass_Update_Beam (hook 0x53CC63, installed 10053F10) gives a
    /// mapped warhead's blast `IonCannon.Blast`/`.Beam`/`.Warhead`/`.Damage`
    /// over the Rules values (a null anim or warhead builds or damages
    /// nothing) and skips the frame's forces for `IonCannon.Rock=no`.
    fn start_ion_blast(
        &mut self,
        blast: &IonBlast,
        rules: &RuleSet,
        overlays: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (bool, bool) {
        let coord = blast.coord;
        let general = &rules.general;
        let ion_cannon_warhead = rules.bridge_warheads.ion_cannon_name.as_str();
        let ares = if rules.ares() {
            ares_ion_cannon(&self.interner, blast, rules)
        } else {
            None
        };
        let (blast_anim, beam_anim, warhead_name, damage, rock) = match ares {
            Some(ion) => (
                ion.blast(&general.ion_blast_anim),
                ion.beam(&general.ion_beam_anim),
                ion.warhead(ion_cannon_warhead),
                ion.damage(general.ion_cannon_damage),
                ion.rock(),
            ),
            None => (
                Some(general.ion_blast_anim.as_str()),
                Some(general.ion_beam_anim.as_str()),
                Some(ion_cannon_warhead),
                general.ion_cannon_damage,
                true,
            ),
        };
        let impact = ProjectileCoord::new(coord[0], coord[1], coord[2]);
        //53CC63..53CD14 selects raw cell land, not overlay/nav passability.
        let anim = if detonation_anim::land_at(
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            impact,
        ) == 2
        {
            Some(
                rules
                    .combat_damage
                    .splash_list
                    .last()
                    .map(String::as_str)
                    .unwrap_or(""),
            )
        } else {
            blast_anim
        };
        for name in [anim, beam_anim].into_iter().flatten() {
            let type_id = self.interner.intern(name);
            let point = AnimWorldCoord {
                x: coord[0],
                y: coord[1],
                z: coord[2].wrapping_add(5),
            };
            let (rx, ry, sx, sy, z) = point.to_cell_sub_z();
            let descriptor = AnimClassSpawnDescriptor {
                draw_flags: 0x600,
                ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sx, sy, z)
            };
            // Missing asset/type behavior belongs to the existing constructor.
            let _ = spawn_anim_at_world(
                self.object_placement_scope_depth(),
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
                &mut self.waves,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                descriptor,
                point,
            );
        }
        //53CD67 re-queries after both Anim.Start callbacks. Only raw100
        //adds the separate AA013C deck (416), not the broader flags500 gate.
        let deck_z = if let Some(terrain) = self.map.resolved_terrain.as_ref() {
            let query = NativeCellQuery::canonical(terrain);
            let cell = query.lookup_world(coord[0], coord[1]);
            (query.flags(cell) & 0x100 != 0)
                .then(|| crate::sim::movement::ground_pose::deck_surface_z(&query, cell, coord[2]))
        } else {
            let dummy = effective_shared_cell_dummy(
                self.map.resolved_terrain.as_ref(),
                &self.map.shared_cell_dummy,
            );
            dummy.stamp_coord(
                (coord[0] / 256) as i16 as i32,
                (coord[1] / 256) as i16 as i32,
            );
            (dummy.raw_flags() & 0x100 != 0)
                .then(|| coord[2].wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS))
        };
        let Some(warhead) = warhead_name.and_then(|name| rules.warhead(name)) else {
            return (false, rock);
        };
        let wh = self.interner.intern(&warhead.id);
        let mut bridge_changed = false;
        if let Some(deck_z) = deck_z {
            bridge_changed |= world_receiver::apply_area_damage(
                self,
                rules,
                overlays,
                ProjectileCoord::new(coord[0], coord[1], deck_z),
                damage,
                warhead,
                true,
                (RAD_NO_ATTACKER, None, wh),
                effects,
            )
            .bridge_state_changed;
        }
        bridge_changed |= world_receiver::apply_area_damage(
            self,
            rules,
            overlays,
            impact,
            damage,
            warhead,
            true,
            (RAD_NO_ATTACKER, None, wh),
            effects,
        )
        .bridge_state_changed;
        if crate::sim::combat::CombatLightRequest::phobos_flash_chance_passes(
            rules.phobos(),
            Some(warhead),
            &mut self.main_rng,
        ) {
            self.combat_light_requests.emit(CombatLightRequest::Impact {
                target_id: None,
                damage,
                warhead_ref: wh,
                coord: impact,
                force_create: false,
                flags: 0,
            });
        }
        (bridge_changed, rock)
    }
}

fn apply_ion_blast_forces(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    blast: IonBlast,
    rules: &RuleSet,
) {
    let center = (
        crate::util::lepton::lepton_to_cell_packed(blast.coord[0]),
        crate::util::lepton::lepton_to_cell_packed(blast.coord[1]),
    );
    for dx in -3..=3i16 {
        for dy in -3..=3i16 {
            let requested = (center.0.wrapping_add(dx), center.1.wrapping_add(dy));
            let cell = if let Some(terrain) = resolved_terrain {
                let query = NativeCellQuery::canonical(terrain);
                let identity = query.lookup(requested);
                if identity == NativeCellIdentity::Dummy {
                    continue;
                }
                query.coord(identity)
            } else {
                effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy)
                    .stamp_coord(i32::from(requested.0), i32::from(requested.1));
                continue;
            };
            let cell = (cell.0 as u16, cell.1 as u16);
            let mut current = occupancy
                .get(cell.0, cell.1)
                .and_then(|list| list.first_on_layer(MovementLayer::Ground));
            while let Some(id) = current {
                //53CE85/53CE91 tests WhatAmI: Infantry523340=15,
                //Unit746E20=1; Aircraft41C180=2 is excluded.
                if let Some((entity, status)) = entities.get_with_status(id)
                    && matches!(
                        entity.category(),
                        crate::map::entities::EntityCategory::Unit
                            | crate::map::entities::EntityCategory::Infantry
                    )
                {
                    let p =
                        ground_pose::object_location(entity, status.on_bridge(), resolved_terrain);
                    let position = [p.x, p.y, p.z];
                    let radius = ion_blast::projected_radius(blast.coord, position);
                    if radius < 256 {
                        let sample = RippleFrames::shared().force_sample(blast.frame, radius);
                        let facing = entities.body_facing_current(id, binary_frame).unwrap_or(0);
                        let loaded = interner
                            .type_handle(entity.type_ref(), rules)
                            .is_some_and(|handle| rules.object_has_loaded_voxel(handle));
                        //53CF56..53CF7F occurs BEFORE the loaded-VXL gate.
                        if sample > 0 {
                            entities.lift_by_ion_blast(
                                id,
                                (spiral_point(i32::from(sample)).1 as i8).wrapping_mul(2),
                            );
                        }
                        let entity = entities.get_mut(id).unwrap();
                        if sample > 0 {
                            entity
                                .foot_speed
                                .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
                        }
                        if sample >= 0 && loaded {
                            entity.with_rocking_slot(|rocking| {
                                ion_blast::apply(
                                    rocking,
                                    blast.coord,
                                    position,
                                    facing,
                                    blast.frame,
                                );
                            });
                        }
                    }
                }
                current = occupancy
                    .get(cell.0, cell.1)
                    .and_then(|list| list.next_on_layer(MovementLayer::Ground, id));
            }
        }
    }
    // RESIDUAL: the shared Dummy has no native E4 object-list storage;
    // like other area walkers, a nonempty Dummy list is outside coverage.
}

impl Simulation {
    /// Vector order; DrawAll visits last to first.
    pub fn ion_blasts(&self) -> impl DoubleEndedIterator<Item = ([i32; 3], i32)> + '_ {
        ion_blasts(&self.ion_blasts)
    }
}

/// Vector order; DrawAll visits last to first.
pub fn ion_blasts(ion_blasts: &IonBlasts) -> impl DoubleEndedIterator<Item = ([i32; 3], i32)> + '_ {
    ion_blasts.0.iter().map(|blast| (blast.coord, blast.frame))
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "ion_blast_tests.rs"]
mod tests;
