//! DisplayClass lifecycle queries. The vectors belong to ObjectSubstrate;
//! queries borrow the object stores without copying coordinates. Every layer is
//! an unordered set in the simulation (`DisplayLayers::submit`); the picture
//! and entity picking order Ground by GetYSort through
//! [`Simulation::ground_draw_order`] and every other layer by submission order.
//! Upper-layer GPU interleaving and remaining locomotor resubmission writers
//! are still open.
//! Native query/membership comparisons: tools/spatial_oracle/display_non_entity.json.

use super::Simulation;
use super::display_layers::DisplayLayer;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::{building_render_order_parts, position_world_coord};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::display_layers::DisplayLayers;

/// Foot4DB7E0 / Aircraft41ADC0 dispatch to the active locomotor. Tunnel72A1A0
/// answers from its State, Fly4CFCF0 reads physical GetHeight, Jumpjet54B8D0 additionally reads structural
/// bridge, falling, its owner's virtual +54 (IsHighFlying,
/// [`is_high_flying`]) and its linked +2C height. Ground movers do not query
/// height. No terrain is a headless compatibility case, not native proof.
///
/// [`is_high_flying`]: crate::sim::movement::air_movement::is_high_flying
pub(crate) fn entity_layer(
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: Option<(&RuleSet, &crate::sim::intern::StringInterner)>,
) -> DisplayLayer {
    let kind = entity.locomotor.as_ref().map(|l| l.active_kind());
    if entity.category() != EntityCategory::Structure {
        // Rocket In_Which_Layer (`0x00663460`) answers the Air layer.
        if kind == Some(LocomotorKind::Rocket) {
            return DisplayLayer::AIR;
        }
        // Tunnel In_Which_Layer (`0x0072A1A0`): underground in State 4.
        if entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.tunnel_runtime())
            .is_some_and(crate::sim::movement::tunnel_movement::TunnelRuntime::underground)
        {
            return DisplayLayer::UNDERGROUND;
        }
        if !matches!(kind, Some(LocomotorKind::Fly | LocomotorKind::Jumpjet)) {
            return DisplayLayer::GROUND;
        }
        if kind == Some(LocomotorKind::Fly) {
            return if crate::sim::movement::air_movement::current_fly_height(
                entity,
                status.on_bridge(),
                terrain,
            ) > 0
            {
                DisplayLayer::TOP
            } else {
                DisplayLayer::GROUND
            };
        }
    }
    let raw = position_world_coord(&entity.position);
    let height =
        crate::sim::movement::air_movement::current_fly_height(entity, status.on_bridge(), terrain);
    let mut adjusted_height = height;
    if kind == Some(LocomotorKind::Jumpjet) && !status.on_bridge() {
        // This map lookup precedes the high-flying gate even when +74 is false.
        if let Some(terrain) = terrain {
            let cell = terrain.native_cell_identity(((raw.x / 256) as i16, (raw.y / 256) as i16));
            if terrain.native_cell_flags(cell) & 0x100 != 0 && !entity.is_falling_down() {
                let above_deck = crate::sim::movement::ground_pose::corrected_deck_z(terrain, cell)
                    .map_or_else(
                        || height.wrapping_sub(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS),
                        |deck| raw.z.wrapping_sub(deck),
                    );
                if above_deck >= 0 {
                    adjusted_height = above_deck;
                }
            }
        }
    }
    // The owner's +54 (Foot4DE620 -> Object5F6B90, Aircraft41B920).
    if !crate::sim::movement::air_movement::is_high_flying(entity, status, terrain, rules)
        || adjusted_height == 0
    {
        return DisplayLayer::GROUND;
    }
    if kind == Some(LocomotorKind::Jumpjet)
        && rules.is_some_and(|(rules, _)| rules.phobos())
        && entity
            .locomotor
            .as_ref()
            .and_then(|l| l.jumpjet_runtime())
            .is_some_and(|runtime| !runtime.params().allow_layer_deviation())
    {
        // Phobos `In_Which_Layer` hook: cruise height becomes INT32_MAX, so
        // every airborne height stays in Air.
        return DisplayLayer::AIR;
    }
    let cruise_height = if kind == Some(LocomotorKind::Jumpjet) {
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.jumpjet_runtime())
            .expect("active Jumpjet owns its runtime")
            .params()
            .height()
    } else {
        // Object5F4260 uses Rules+420, not FlightLevel or a type's height.
        rules.map_or(400, |(rules, _)| rules.general.display_cruise_height)
    };
    DisplayLayer::for_object(true, || adjusted_height, cruise_height)
}

fn entity_sort_key(
    entity: &GameEntity,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> i32 {
    let raw = position_world_coord(&entity.position);
    let (coord, adjust) = if entity.category() == EntityCategory::Structure {
        building_render_order_parts(
            raw,
            object.is_some_and(|object| object.turret_anim_is_voxel),
            object.is_some_and(|object| object.gate),
        )
    } else {
        (raw, 0)
    };
    coord.x.wrapping_add(coord.y).wrapping_add(adjust)
}

/// Whether a Stand's display layer follows its master's current layer
/// (`StandLayer::GetLayer` hooks on the Drive/Walk/Mech/Hover/Ship
/// locomotors). Buildings, `IsTrain` and other locomotors keep their own layer.
pub(crate) fn stand_follows_master_layer(entity: &GameEntity) -> Option<u64> {
    if entity.category() == EntityCategory::Structure {
        return None;
    }
    let link = entity.kratos_attach_effects().stand_link.as_ref()?;
    if link.data.is_train {
        return None;
    }
    let kind = entity
        .locomotor
        .as_ref()
        .map(|locomotor| locomotor.active_kind());
    matches!(
        kind,
        Some(
            LocomotorKind::Drive
                | LocomotorKind::Hover
                | LocomotorKind::Walk
                | LocomotorKind::Ship
                | LocomotorKind::Mech
        )
    )
    .then_some(link.master)
}

/// Kratos `ObjectClass_GetYSort` hook (`0x5F6BF7`): a non-train Stand's
/// sort key is its master's render coords plus `Stand.ZOffset` on both axes
/// (`+2 * ZOffset`), plus the master building's max `BuildingAnim[0..0x15].YSort
/// + 16` when the offset is non-negative. The hook replaces the normal key
/// rather than adding to it.
fn stand_sort_key(
    entity: &GameEntity,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    rules: Option<&RuleSet>,
) -> Option<i32> {
    let link = entity.kratos_attach_effects().stand_link.as_ref()?;
    if link.data.is_train {
        return None;
    }
    let master = entities.get(link.master)?;
    let mut coord = position_world_coord(&master.position);
    let master_is_structure = master.category() == EntityCategory::Structure;
    if master_is_structure {
        (coord, _) = building_render_order_parts(coord, false, false);
    }
    let mut offset = link.data.z_offset;
    if offset >= 0 && master_is_structure {
        let mut max_y_sort = 0i32;
        if let Some(rules) = rules
            && let Some(object) =
                interner.object_type_in_category(master.type_ref(), master.category().into(), rules)
        {
            let type_name = interner.resolve(master.type_ref());
            let image_id = rules
                .art()
                .resolve_effective_image_id(type_name, &object.image);
            if let Some(entry) = rules.art().get(&image_id.to_ascii_uppercase()) {
                for anim in &entry.building_anims {
                    max_y_sort = max_y_sort.max(anim.y_sort);
                }
            }
            max_y_sort =
                max_y_sort.max(crate::rules::art_data::building_turret_anim_config(object).y_sort);
        }
        offset = offset.wrapping_add(max_y_sort).wrapping_add(16);
    }
    Some(
        coord
            .x
            .wrapping_add(coord.y)
            .wrapping_add(offset)
            .wrapping_add(offset),
    )
}

/// Kratos `DisplayClass_Submit_KeepStandAboveMaster` (`0x4A9768`) for the
/// Air layer: a non-train Stand with `ZOffset < 0` draws before its master and
/// one with `ZOffset >= 0` draws after it. VERA orders upper layers by
/// submission instead of a shared vector, so the same relative placement is
/// applied when the picture visits the Air members.
fn order_air_layer_stands(
    ids: Vec<u64>,
    entities: &crate::sim::entity_store::EntityStore,
) -> Vec<u64> {
    let mut below = Vec::new();
    let mut upper = Vec::new();
    for &id in &ids {
        let Some(entity) = entities.get(id) else {
            continue;
        };
        let Some(link) = entity.kratos_attach_effects().stand_link.as_ref() else {
            continue;
        };
        if link.data.is_train {
            continue;
        }
        if !ids.contains(&link.master) {
            continue;
        }
        if link.data.z_offset < 0 {
            below.push((id, link.master));
        } else {
            upper.push((id, link.master));
        }
    }
    let mut ordered = ids;
    for (id, master) in below {
        let Some(pos) = ordered.iter().position(|&member| member == id) else {
            continue;
        };
        let Some(master_pos) = ordered.iter().position(|&member| member == master) else {
            continue;
        };
        if pos > master_pos {
            ordered.remove(pos);
            let insert_at = ordered
                .iter()
                .position(|&member| member == master)
                .unwrap_or(ordered.len());
            ordered.insert(insert_at, id);
        }
    }
    for (id, master) in upper.into_iter().rev() {
        let Some(pos) = ordered.iter().position(|&member| member == id) else {
            continue;
        };
        let Some(master_pos) = ordered.iter().position(|&member| member == master) else {
            continue;
        };
        if pos < master_pos {
            ordered.remove(pos);
            let insert_at = ordered
                .iter()
                .position(|&member| member == master)
                .map_or(ordered.len(), |index| index + 1);
            ordered.insert(insert_at, id);
        }
    }
    ordered
}

/// What GetYSort (5F6220's comparison read) reads of a Ground member,
/// independently of Logic membership.
struct GroundSortView<'a> {
    entities: &'a crate::sim::entity_store::EntityStore,
    anims: &'a crate::sim::anim_class::AnimStore,
    particles: &'a crate::sim::particles::ParticleSystemStore,
    terrain: &'a std::collections::BTreeMap<u64, crate::sim::terrain_object::TerrainObjectState>,
    interner: &'a crate::sim::intern::StringInterner,
    rules: Option<&'a RuleSet>,
}

impl GroundSortView<'_> {
    /// GetYSort of Ground member `id`.
    fn key(&self, id: u64) -> Option<i32> {
        if let Some(entity) = self.entities.get(id) {
            if let Some(key) = stand_sort_key(entity, self.entities, self.interner, self.rules) {
                return Some(key);
            }
            // Only BuildingClass GetYSort reads type terms.
            let object = (entity.category() == EntityCategory::Structure)
                .then_some(self.rules)
                .flatten()
                .and_then(|rules| {
                    self.interner.object_type_in_category(
                        entity.type_ref(),
                        entity.category().into(),
                        rules,
                    )
                });
            return Some(entity_sort_key(entity, object));
        }
        if let Some(system) = self.particles.get(id) {
            // ParticleSystem VT7EFB9C: +AC ->41BE00 ->+48 ->5F65A0,
            // +B8 ->5F6BD0.
            return Some(system.coords().x.wrapping_add(system.coords().y));
        }
        if let Some(anim) = self.anims.get(id) {
            // Anim422BC0 -> Object5F6BD0 -> GetCoords422BE0, then retained
            // instance+104. Type changes do not recopy this constructor field.
            return Some(crate::sim::anim_class::anim_display_sort_key(
                anim,
                self.entities,
            ));
        }
        // Terrain VT7F522C inherits Object GetYSort5F6BD0: retained
        // GetCoords XY, independent of presentation lift.
        let coord = self.terrain.get(&id)?.world_coord();
        Some(coord.x.wrapping_add(coord.y))
    }
}

impl Simulation {
    /// Display4A9720 for `id` into `layer` (`DisplayLayers::submit`).
    pub(crate) fn submit_object_display(
        substrate: &mut ObjectSubstrate,
        id: u64,
        layer: DisplayLayer,
    ) {
        substrate.display.submit(id, Some(layer));
    }

    /// The Ground members in draw order, by GetYSort key: what
    /// the native ordered insert (Ground551A90) and per-frame adjacent pass
    /// (Layer551A30) keep the Ground vector close to. The simulation keeps
    /// Ground unordered (`DisplayLayers::submit`), so the picture and entity
    /// picking sort it here, off the simulation's frame. A member no store
    /// holds sorts first. Equal keys keep submission order
    /// (`DisplayLayers::submission_order`), the local anims (a LAN or online
    /// MoveFlash) among them. Sim-scale deviation: a member that moved is
    /// placed at once rather than one neighbour per frame. Without `rules` a
    /// Building's key leaves out its type terms (`entity_sort_key`).
    pub fn ground_draw_order(&self, rules: Option<&RuleSet>) -> Vec<u64> {
        ground_draw_order(
            &self.substrate.display,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.particle_systems,
            &self.interner,
            &self.terrain_objects,
            rules,
        )
    }
}

/// The Ground members in draw order, by GetYSort key: what
/// the native ordered insert (Ground551A90) and per-frame adjacent pass
/// (Layer551A30) keep the Ground vector close to. The simulation keeps
/// Ground unordered (`DisplayLayers::submit`), so the picture and entity
/// picking sort it here, off the simulation's frame. A member no store
/// holds sorts first. Equal keys keep submission order
/// (`DisplayLayers::submission_order`), the local anims (a LAN or online
/// MoveFlash) among them. Sim-scale deviation: a member that moved is
/// placed at once rather than one neighbour per frame. Without `rules` a
/// Building's key leaves out its type terms (`entity_sort_key`).
pub fn ground_draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
) -> Vec<u64> {
    let mut order = Vec::with_capacity(display.members(DisplayLayer::GROUND).len());
    visit_layer_draws(
        display,
        entities,
        anims,
        particle_systems,
        interner,
        terrain_objects,
        DisplayLayer::GROUND,
        rules,
        &[],
        |id, _| order.push(id),
    );
    order
}

impl Simulation {
    /// Every Display member in draw order: the five layers in index order,
    /// Ground as [`Self::ground_draw_order`] sorts it, the other layers by
    /// [`DisplayLayers::submission_order`]. What the native walks of the
    /// retained vectors (Tactical6D8F19, TacticalPick6DA380) read.
    pub fn display_draw_order(&self, rules: Option<&RuleSet>) -> Vec<(DisplayLayer, u64)> {
        display_draw_order(
            &self.substrate.display,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.particle_systems,
            &self.interner,
            &self.terrain_objects,
            rules,
        )
    }
}

/// Every Display member in draw order: the five layers in index order,
/// Ground as [`Self::ground_draw_order`] sorts it, the other layers by
/// [`DisplayLayers::submission_order`]. What the native walks of the retained
/// vectors (Tactical6D8F19, TacticalPick6DA380) read.
pub fn display_draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
) -> Vec<(DisplayLayer, u64)> {
    draw_order(
        display,
        entities,
        anims,
        particle_systems,
        interner,
        terrain_objects,
        rules,
        false,
    )
}

/// [`Self::display_draw_order`] with each revealed presentation anim
/// (`Simulation::presentation_anims`) where gamemd's Display would hold
/// it as an ordinary anim: at the place in submission order it took when
/// it was placed (`AnimObject::presentation_order`), Ground by its
/// GetYSort key first (Anim422BC0). The presentation particle systems
/// and their particles take their places the same way
/// (`ParticleSystemStore::presented_systems`). What the picture draws.
#[cfg(test)]
pub fn picture_draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
) -> Vec<(DisplayLayer, u64)> {
    draw_order(
        display,
        entities,
        anims,
        particle_systems,
        interner,
        terrain_objects,
        rules,
        true,
    )
}

impl Simulation {
    /// Visit the same picture in draw order, carrying the already computed
    /// Ground GetYSort key. The client can retain it in the frame before the
    /// simulation lends its entity store. Other layers sort by submission.
    pub fn visit_picture_draw_order(
        &self,
        rules: Option<&RuleSet>,
        visit: impl FnMut(DisplayLayer, u64, i32),
    ) {
        visit_picture_draw_order(
            &self.substrate.display,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.particle_systems,
            &self.interner,
            &self.terrain_objects,
            rules,
            visit,
        )
    }
}

/// Visit the same picture in draw order, carrying the already computed
/// Ground GetYSort key. The client can retain it in the frame before the
/// simulation lends its entity store. Other layers sort by submission.
pub fn visit_picture_draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
    visit: impl FnMut(DisplayLayer, u64, i32),
) {
    visit_draw_order(
        display,
        entities,
        anims,
        particle_systems,
        interner,
        terrain_objects,
        rules,
        true,
        visit,
    );
}

fn draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
    presentation: bool,
) -> Vec<(DisplayLayer, u64)> {
    let mut order = Vec::with_capacity(display.members(DisplayLayer::GROUND).len());
    visit_draw_order(
        display,
        entities,
        anims,
        particle_systems,
        interner,
        terrain_objects,
        rules,
        presentation,
        |layer, id, _| order.push((layer, id)),
    );
    order
}

fn visit_draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
    presentation: bool,
    mut visit: impl FnMut(DisplayLayer, u64, i32),
) {
    let mut unshared: [Vec<(u64, u64)>; 5] = Default::default();
    if presentation {
        for (&id, anim) in anims.presentation_iter() {
            if let Some(layer) = anim.presentation_layer()
                && !anims.local_delete_queued(id)
            {
                unshared[usize::from(layer.index())].push((anim.presentation_order(), id));
            }
        }
        // A presentation particle system draws where Ground would hold
        // it (ParticleSystem VT7EFB9C+78 ->62FE80), and each of its
        // particles where Air would (GetLayer62D770).
        for (id, system) in particle_systems.presented_systems() {
            unshared[usize::from(DisplayLayer::GROUND.index())]
                .push((system.presentation_order(), id));
            unshared[usize::from(DisplayLayer::AIR.index())].extend(
                system
                    .particles()
                    .iter()
                    .map(|particle| (particle.presentation_order(), particle.stable_id())),
            );
        }
    }
    for (index, unshared) in unshared.iter().enumerate() {
        let layer = DisplayLayer::from_index(index as u8).expect("native Display layer index");
        visit_layer_draws(
            display,
            entities,
            anims,
            particle_systems,
            interner,
            terrain_objects,
            layer,
            rules,
            unshared,
            |id, key| visit(layer, id, key),
        );
    }
}

/// `layer`'s members and `unshared` draws (`(place, id)`) in draw order:
/// by submission order, Ground by GetYSort key first.
fn visit_layer_draws(
    display_layers: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    layer: DisplayLayer,
    rules: Option<&RuleSet>,
    unshared: &[(u64, u64)],
    mut visit: impl FnMut(u64, i32),
) {
    let display = display_layers;
    let members = display.members(layer);
    let local = display.local_members(layer);
    if layer != DisplayLayer::GROUND {
        let total = members.len() + local.len() + unshared.len();
        if total == 0 {
            return;
        }
        if total == 1 {
            let id = members
                .first()
                .or_else(|| local.first())
                .copied()
                .unwrap_or_else(|| unshared[0].1);
            visit(id, 0);
            return;
        }
        let mut keyed: Vec<(u64, u64)> = Vec::with_capacity(total);
        keyed.extend(
            members
                .iter()
                .chain(local)
                .map(|&id| (display.submission_order(id).unwrap_or(0), id)),
        );
        keyed.extend(unshared.iter().copied());
        // Each id appears once, so the order is total.
        keyed.sort_unstable();
        if layer == DisplayLayer::AIR {
            let ids =
                order_air_layer_stands(keyed.into_iter().map(|(_, id)| id).collect(), entities);
            for id in ids {
                visit(id, 0);
            }
            return;
        }
        for (_, id) in keyed {
            visit(id, 0);
        }
        return;
    }
    let view = GroundSortView {
        entities,
        anims,
        particles: particle_systems,
        terrain: terrain_objects.objects(),
        interner,
        rules,
    };
    let mut keyed: Vec<(i32, u64, u64)> =
        Vec::with_capacity(members.len() + local.len() + unshared.len());
    keyed.extend(members.iter().chain(local).map(|&id| {
        (
            view.key(id).unwrap_or(i32::MIN),
            display.submission_order(id).unwrap_or(0),
            id,
        )
    }));
    keyed.extend(
        unshared
            .iter()
            .map(|&(place, id)| (view.key(id).unwrap_or(i32::MIN), place, id)),
    );
    // Each id appears once, so the order is total.
    keyed.sort_unstable();
    for (key, _, id) in keyed {
        visit(id, key);
    }
}

impl Simulation {
    pub(crate) fn submit_entity_display(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
        terrain: Option<&ResolvedTerrainGrid>,
    ) {
        let follow_layer = substrate
            .entities
            .get(id)
            .and_then(stand_follows_master_layer)
            .and_then(|master| substrate.display.layer_of(master));
        let layer = match follow_layer {
            Some(layer) => layer,
            None => {
                let Some((entity, status)) = substrate.entities.get_with_status(id) else {
                    return;
                };
                entity_layer(
                    entity,
                    status,
                    terrain.or(resolved_terrain.as_ref()),
                    Some((rules, interner)),
                )
            }
        };
        Self::submit_object_display(substrate, id, layer);
    }

    /// Keep a non-train Stand on the master's current layer when the master
    /// changes layers (`StandLayer::GetLayer`).
    pub(crate) fn sync_kratos_stand_display_layer(
        &mut self,
        stand_id: u64,
        master: u64,
        rules: &RuleSet,
    ) {
        if !self
            .substrate
            .entities
            .get(stand_id)
            .is_some_and(|entity| stand_follows_master_layer(entity).is_some())
        {
            return;
        }
        let Some(master_layer) = self.substrate.display.layer_of(master) else {
            return;
        };
        if self.substrate.display.layer_of(stand_id) == Some(master_layer) {
            return;
        }
        Self::submit_entity_display(
            &self.interner,
            &mut self.substrate,
            &self.map.resolved_terrain,
            stand_id,
            rules,
            None,
        );
    }
}

/// The display layer object `id` draws on, as the display registry files
/// it; `None` for no such object.
pub fn entity_display_layer(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<DisplayLayer> {
    entities
        .get_with_status(id)
        .map(|(entity, status)| entity_layer(entity, status, terrain, Some((rules, interner))))
}

impl Simulation {
    /// Resubmit `id`'s display from its current state, as a native
    /// resubmission site does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn resubmit_entity_display_for_test(&mut self, id: u64) {
        resubmit_entity_display_for_test(
            &mut self.substrate,
            &self.interner,
            &self.map.resolved_terrain,
            id,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn resubmit_entity_display_with_rules_for_test(&mut self, id: u64, rules: &RuleSet) {
        Self::submit_entity_display(
            &self.interner,
            &mut self.substrate,
            &self.map.resolved_terrain,
            id,
            rules,
            None,
        );
    }
}

/// Resubmit `id`'s display from its current state, as a native
/// resubmission site does.
#[cfg(any(test, feature = "test-support"))]
pub fn resubmit_entity_display_for_test(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
) {
    crate::sim::world::Simulation::submit_entity_display(
        interner,
        &mut *substrate,
        resolved_terrain,
        id,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
    );
}

impl Simulation {
    /// Jumpjet54AECB/54AED1 captures the live query before Process.54B16F
    /// checks alive, then54B17F compares the new answer with that capture,
    /// not Object+94. Fly has different explicit resubmission sites and must
    /// not be normalized here by a generic per-frame layer/cache comparison.
    pub(super) fn complete_jumpjet_display_process(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        before: DisplayLayer,
        rules: &RuleSet,
    ) {
        let Some((entity, status)) = substrate.entities.get_with_status(id) else {
            return;
        };
        if status.is_object_alive()
            && entity_layer(
                entity,
                status,
                resolved_terrain.as_ref(),
                Some((rules, interner)),
            ) != before
        {
            Self::submit_entity_display(interner, substrate, resolved_terrain, id, rules, None);
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::util::fixed_math::SimFixed;

    #[test]
    fn building_rules_key_terms_feed_the_ground_draw_order() {
        // Building459EF0 subtracts128 from X/Y; GetYSort449410 independently
        // adds32 for TurretAnimIsVoxel and subtracts16 for Gate. Keep these
        // regressions at the authority, not in the presentation planner.
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=NORMAL\n1=TURRET\n2=GATE\n3=BOTH\n\
             [NORMAL]\nStrength=100\n[TURRET]\nStrength=100\nTurretAnimIsVoxel=yes\n\
             [GATE]\nStrength=100\nGate=yes\n\
             [BOTH]\nStrength=100\nTurretAnimIsVoxel=yes\nGate=yes\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        for (index, (name, expected)) in [
            ("NORMAL", 7680),
            ("TURRET", 7712),
            ("GATE", 7664),
            ("BOTH", 7696),
        ]
        .into_iter()
        .enumerate()
        {
            let id = index as u64 + 1;
            let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
                id,
                10,
                20,
                13,
                0,
                owner,
                crate::sim::combat::Health::new(100),
                sim.interner.intern(name),
                EntityCategory::Structure,
                0,
                5,
                false,
            );
            entity.position.set_sub_x_for_test(SimFixed::from_num(128));
            entity.position.set_sub_y_for_test(SimFixed::from_num(128));
            assert_eq!(
                entity_sort_key(&entity, rules.object(name)),
                expected,
                "{name}"
            );
            sim.substrate.entities.insert_pair((entity, hot));
            Simulation::submit_object_display(&mut sim.substrate, id, DisplayLayer::GROUND);
        }
        assert_eq!(
            ground_draw_order(
                &sim.substrate.display,
                &sim.substrate.entities,
                &sim.substrate.anims,
                &sim.substrate.particle_systems,
                &sim.interner,
                &sim.terrain_objects,
                Some(&rules)
            ),
            [3, 1, 4, 2]
        );
    }

    /// Ground551A90 inserts after equal keys and Display4A9770 removes in
    /// order, so equal keys draw in submission order; VERA's swap-removal
    /// must not hand the last submit an earlier member's place.
    #[test]
    fn equal_ground_keys_keep_submission_order_after_a_swap_removal() {
        let mut sim = Simulation::new();
        for id in [1, 2, 3] {
            Simulation::submit_object_display(&mut sim.substrate, id, DisplayLayer::GROUND);
        }
        sim.substrate.display.remove(1);
        assert_eq!(sim.substrate.display.members(DisplayLayer::GROUND), [3, 2]);
        // No store holds them, so every key is equal (i32::MIN).
        assert_eq!(
            ground_draw_order(
                &sim.substrate.display,
                &sim.substrate.entities,
                &sim.substrate.anims,
                &sim.substrate.particle_systems,
                &sim.interner,
                &sim.terrain_objects,
                None
            ),
            [2, 3]
        );
    }

    /// Non-Ground layers swap-remove in simulation too; presentation still
    /// draws them in submission order.
    #[test]
    fn non_ground_layers_keep_submission_order_after_a_swap_removal() {
        let mut sim = Simulation::new();
        for layer in [
            DisplayLayer::UNDERGROUND,
            DisplayLayer::SURFACE,
            DisplayLayer::AIR,
            DisplayLayer::TOP,
        ] {
            let base = u64::from(layer.index()) * 10 + 1;
            for offset in 0..4 {
                Simulation::submit_object_display(&mut sim.substrate, base + offset, layer);
            }
            sim.substrate.display.remove(base);
            assert_eq!(
                sim.substrate.display.members(layer),
                [base + 3, base + 1, base + 2]
            );
        }
        let ordered = sim.display_draw_order(None);
        for layer in [
            DisplayLayer::UNDERGROUND,
            DisplayLayer::SURFACE,
            DisplayLayer::AIR,
            DisplayLayer::TOP,
        ] {
            let base = u64::from(layer.index()) * 10 + 1;
            let layer_ids: Vec<u64> = ordered
                .iter()
                .filter_map(|&(l, id)| (l == layer).then_some(id))
                .collect();
            assert_eq!(layer_ids, [base + 1, base + 2, base + 3]);
        }
    }

    #[test]
    fn entity_layer_matches_original_queries() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/display_entity_layer.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 88);
        for row in rows {
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let mut sim = Simulation::new();
            let kind = input["kind"].as_str().unwrap();
            super::super::lifecycle_tests::insert_entity(
                &mut sim,
                1,
                if kind == "building" {
                    EntityCategory::Structure
                } else {
                    EntityCategory::Unit
                },
            );
            let (entity, status) = sim
                .substrate
                .entities
                .get_mut_with_status_for_test(1)
                .unwrap();
            entity.position.set_rx_for_test(10);
            entity.position.set_ry_for_test(10);
            entity.position.set_sub_x_for_test(SimFixed::from_num(128));
            entity.position.set_sub_y_for_test(SimFixed::from_num(128));
            entity
                .position
                .set_exact_z_leptons_for_test(Some(input["z"].as_i64().unwrap() as i32));
            status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(input["marked"].as_bool().unwrap_or(true));
            status.set_on_bridge_for_test(input["on_bridge"].as_bool().unwrap_or(false));
            entity.set_falling_down_for_test(input["falling"].as_bool().unwrap_or(false));
            let loco_kind = match kind {
                "walk" => Some(LocomotorKind::Walk),
                "drive" => Some(LocomotorKind::Drive),
                "fly" => Some(LocomotorKind::Fly),
                "jumpjet" => Some(LocomotorKind::Jumpjet),
                "building" => None,
                _ => panic!("unexpected {kind}"),
            };
            entity.locomotor = loco_kind.map(LocomotorState::for_test_kind);
            if let Some(runtime) = entity
                .locomotor
                .as_mut()
                .and_then(|l| l.jumpjet_runtime_mut())
            {
                let mut params = runtime.params();
                params.set_height_for_test(input["linked_height"].as_i64().unwrap_or(500) as i32);
                *runtime = runtime.clone().with_params_for_test(params);
            }
            let mut cell = super::super::common_raw_test_terrain_cell(
                10,
                10,
                input["level"].as_u64().unwrap_or(0) as u8,
                input["bridge"].as_bool().unwrap_or(false),
            );
            cell.slope_type = input["slope"].as_u64().unwrap_or(0) as u8;
            // from_cells uses dense row-major slots, not the cell's coordinates
            // to index a sparse vector. The native fixture asserts real10,10.
            let mut cells = (0..16)
                .flat_map(|y| {
                    (0..16).map(move |x| super::super::common_raw_test_terrain_cell(x, y, 0, false))
                })
                .collect::<Vec<_>>();
            cells[10 * 16 + 10] = cell;
            let terrain = ResolvedTerrainGrid::from_cells(16, 16, cells);
            // Exercise the independent section reader, including no General.
            let ini = format!(
                "[JumpjetControls]\nCruiseHeight={}\n",
                input["global_cruise_height"].as_i64().unwrap_or(400)
            );
            let rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
            assert_eq!(
                entity_layer(
                    entity,
                    *status,
                    Some(&terrain),
                    Some((&rules, &sim.interner))
                ),
                DisplayLayer::from_index(row["layer"].as_u64().unwrap() as u8).unwrap(),
                "{name}"
            );
            // Place_Down and Pick_Up ask this query: a list exactly when the
            // native answer is Ground, then the OnBridge one.
            assert_eq!(
                crate::sim::occupancy::cell_list_layer_for_entity(entity, *status, Some(&terrain)),
                (row["layer"] == 2).then_some(if status.on_bridge() {
                    crate::sim::movement::locomotor::MovementLayer::Bridge
                } else {
                    crate::sim::movement::locomotor::MovementLayer::Ground
                }),
                "{name}: cell list"
            );
        }
    }
}
