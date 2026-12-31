//! DisplayClass lifecycle queries. The vectors belong to ObjectSubstrate;
//! queries borrow the object stores without copying coordinates. Every layer is
//! an unordered set in the simulation (`DisplayLayers::submit`); the picture
//! and entity picking order Ground by GetYSort through
//! [`Simulation::ground_draw_order`] and every other layer by submission order.
//! Upper-layer GPU interleaving and remaining locomotor resubmission writers
//! are still open.
//! Native query/membership comparisons: tools/spatial_oracle/display_non_entity.json.

use super::Simulation;
use super::display_layers::{DisplayLayer, DrawSlot};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::{building_render_order_parts, position_world_coord};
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
    if !entity.category().is_structure() {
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
    let (coord, adjust) = if entity.category().is_structure() {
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
            (max_y_sort, _) = crate::rules::art_data::building_anim_sort_and_z_extremes(
                rules.art(),
                type_name,
                object,
            );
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
///
/// Most Air layers contain no Stand; a single scan returns without allocating.
/// With Stands present, one descriptor per Stand is matched to its master by
/// sorting on the master id, then a linked list of order labels moves each
/// Stand relative to its master without rescanning slots. The slice is
/// permuted in place once.
fn order_air_layer_stands(
    slots: &mut [DrawSlot],
    entities: &crate::sim::entity_store::EntityStore,
) {
    const NONE: usize = usize::MAX;
    const LABEL_STEP: u128 = 1u128 << 64;

    #[derive(Clone, Copy)]
    struct StandMove {
        slot: usize,
        master_id: u64,
        master_slot: usize,
        below: bool,
    }

    struct OrderNode {
        prev: usize,
        next: usize,
        label: u128,
    }

    fn relabel(head: usize, nodes: &mut [OrderNode]) {
        let step = u128::MAX / (nodes.len() as u128 + 1);
        let mut cursor = head;
        let mut rank = 0u128;
        while cursor != NONE {
            let next = nodes[cursor].next;
            rank += step;
            nodes[cursor].label = rank;
            cursor = next;
        }
    }

    fn unlink(slot: usize, nodes: &mut [OrderNode], head: &mut usize) {
        let before = nodes[slot].prev;
        let after = nodes[slot].next;
        if before == NONE {
            *head = after;
        } else {
            nodes[before].next = after;
        }
        if after != NONE {
            nodes[after].prev = before;
        }
    }

    let len = slots.len();
    if len < 2 {
        return;
    }
    let mut stands: Vec<StandMove> = Vec::new();
    for (index, slot) in slots.iter().enumerate() {
        let Some(entity) = entities.get(slot.id) else {
            continue;
        };
        let Some(link) = entity.kratos_attach_effects().stand_link.as_ref() else {
            continue;
        };
        if !link.data.is_train {
            stands.push(StandMove {
                slot: index,
                master_id: link.master,
                master_slot: NONE,
                below: link.data.z_offset < 0,
            });
        }
    }
    if stands.is_empty() {
        return;
    }

    // Match every Stand's master to its drawn slot without a hash map: sort
    // the Stand descriptors by master id, then scan the slots once and assign
    // each matching group. Descriptors return to slot order for the moves.
    stands.sort_unstable_by_key(|stand| stand.master_id);
    let mut found_master = false;
    for (position, slot) in slots.iter().enumerate() {
        let start = stands.partition_point(|stand| stand.master_id < slot.id);
        let mut end = start;
        while end < stands.len() && stands[end].master_id == slot.id {
            stands[end].master_slot = position;
            end += 1;
        }
        found_master |= start != end;
    }
    if !found_master {
        return;
    }
    stands.sort_unstable_by_key(|stand| stand.slot);

    let mut nodes: Vec<OrderNode> = (0..len)
        .map(|index| OrderNode {
            prev: if index == 0 { NONE } else { index - 1 },
            next: if index + 1 == len { NONE } else { index + 1 },
            label: (index as u128 + 1) * LABEL_STEP,
        })
        .collect();
    let mut head = 0usize;
    let mut moved = false;

    for stand in &stands {
        if !stand.below
            || stand.master_slot == NONE
            || nodes[stand.slot].label <= nodes[stand.master_slot].label
        {
            continue;
        }
        let master = stand.master_slot;
        unlink(stand.slot, &mut nodes, &mut head);
        let before = nodes[master].prev;
        let mut low = if before == NONE {
            0
        } else {
            nodes[before].label
        };
        let mut high = nodes[master].label;
        if high - low <= 1 {
            relabel(head, &mut nodes);
            low = if before == NONE {
                0
            } else {
                nodes[before].label
            };
            high = nodes[master].label;
        }
        nodes[stand.slot].label = low + (high - low) / 2;
        nodes[stand.slot].prev = before;
        nodes[stand.slot].next = master;
        if before == NONE {
            head = stand.slot;
        } else {
            nodes[before].next = stand.slot;
        }
        nodes[master].prev = stand.slot;
        moved = true;
    }
    for stand in stands.iter().rev() {
        if stand.below
            || stand.master_slot == NONE
            || nodes[stand.slot].label >= nodes[stand.master_slot].label
        {
            continue;
        }
        let master = stand.master_slot;
        unlink(stand.slot, &mut nodes, &mut head);
        let after = nodes[master].next;
        let mut low = nodes[master].label;
        let mut high = if after == NONE {
            u128::MAX
        } else {
            nodes[after].label
        };
        if high - low <= 1 {
            relabel(head, &mut nodes);
            low = nodes[master].label;
            high = if after == NONE {
                u128::MAX
            } else {
                nodes[after].label
            };
        }
        nodes[stand.slot].label = low + (high - low) / 2;
        nodes[stand.slot].prev = master;
        nodes[stand.slot].next = after;
        nodes[master].next = stand.slot;
        if after != NONE {
            nodes[after].prev = stand.slot;
        }
        moved = true;
    }
    if !moved {
        return;
    }

    // Reuse `prev` for the final order and `next` for the inverse permutation.
    let mut ordered_len = 0usize;
    let mut cursor = head;
    while cursor != NONE {
        let next = nodes[cursor].next;
        nodes[ordered_len].prev = cursor;
        ordered_len += 1;
        cursor = next;
    }
    debug_assert_eq!(ordered_len, len);
    if nodes
        .iter()
        .enumerate()
        .all(|(index, node)| index == node.prev)
    {
        return;
    }
    for new_position in 0..len {
        let old_position = nodes[new_position].prev;
        nodes[old_position].next = new_position;
    }
    for index in 0..len {
        while nodes[index].next != index {
            let target = nodes[index].next;
            slots.swap(index, target);
            nodes.swap(index, target);
        }
    }
}

/// [`DrawView::tiebreak_y`] of an entity. A building uses the render
/// coordinate its sort key reads, which its slot anims are placed from.
fn entity_tiebreak_y(entity: &GameEntity) -> i32 {
    let raw = position_world_coord(&entity.position);
    if entity.category().is_structure() {
        building_render_order_parts(raw, false, false).0.y
    } else {
        raw.y
    }
}

/// Draw sorting has a read-only view of the registered and local objects.
struct DrawView<'a> {
    display: &'a DisplayLayers,
    entities: &'a crate::sim::entity_store::EntityStore,
    anims: &'a crate::sim::anim_class::AnimStore,
    particles: &'a crate::sim::particles::ParticleSystemStore,
    terrain: &'a std::collections::BTreeMap<u64, crate::sim::terrain_object::TerrainObjectState>,
    interner: &'a crate::sim::intern::StringInterner,
    rules: Option<&'a RuleSet>,
}

impl DrawView<'_> {
    /// GetYSort of Ground member `id`.
    fn key(&self, id: u64) -> Option<i32> {
        if let Some(entity) = self.entities.get(id) {
            if let Some(key) = stand_sort_key(entity, self.entities, self.interner, self.rules) {
                return Some(key);
            }
            // Only BuildingClass GetYSort reads type terms.
            let object = (entity.category().is_structure())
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

    /// FixOriginalBugs' order for Ground members with equal keys, which share
    /// a screen row: the smaller Y is farther right and draws first. A
    /// building's shadow falls to the right, so it then darkens its
    /// neighbour's pad instead of rejecting it. A building's slot anims and
    /// damage fires share its place in the row, in submission order; those of
    /// an occupied Tank Bunker go by their own key ([`Self::bunker_group`]).
    fn tiebreak_y(&self, id: u64) -> Option<i32> {
        if let Some(entity) = self.entities.get(id) {
            return Some(entity_tiebreak_y(entity));
        }
        if let Some(system) = self.particles.get(id) {
            return Some(system.coords().y);
        }
        if let Some(anim) = self.anims.get(id) {
            let building = anim
                .building_slot()
                .or_else(|| anim.damage_fire_slot())
                .and_then(|(building, _)| self.entities.get(building));
            return Some(building.map_or_else(
                || crate::sim::anim_class::anim_world_coords(anim, self.entities, None).y,
                entity_tiebreak_y,
            ));
        }
        self.terrain.get(&id).map(|object| object.world_coord().y)
    }

    /// The occupied Tank Bunker that `id` belongs to: a slot animation or
    /// damage fire of it, or the vehicle installed in it. Its front wall sorts
    /// 750 ahead of it, past a neighbour that stands in front of the bunker
    /// (#6771), so these members sort where the bunker stands, and their own
    /// GetYSort orders them among themselves. The walls start to rise before
    /// the vehicle is installed and fall after it is released: then each keeps
    /// its own key, and the wall stays in front. Other buildings' slot
    /// animations always keep theirs: it draws a crane or a tower over a
    /// vehicle standing behind the building, which nothing else does, since
    /// these animations write no depth.
    fn bunker_group(&self, id: u64) -> Option<u64> {
        let building = match self.entities.get(id) {
            Some(_) => self.entities.bunker(id).link().installed_in()?,
            None => {
                let anim = self.anims.get(id)?;
                anim.building_slot().or_else(|| anim.damage_fire_slot())?.0
            }
        };
        self.entities.bunker(building).occupant()?;
        Some(building)
    }

    /// Ground tuple for `DrawSlot`: the key it sorts at, the depth tiebreak
    /// and its own GetYSort, which only a bunker's members differ in.
    fn ground_sort_parts(&self, id: u64, fix_original_bugs: bool) -> (i32, i32, i32) {
        let own_key = self.key(id).unwrap_or(i32::MIN);
        if !fix_original_bugs {
            return (own_key, 0, 0);
        }
        let own_y = self.tiebreak_y(id).unwrap_or(i32::MIN);
        let Some(building) = self.bunker_group(id) else {
            return (own_key, own_y, own_key);
        };
        let Some(key) = self.key(building) else {
            return (own_key, own_y, own_key);
        };
        (key, self.tiebreak_y(building).unwrap_or(own_y), own_key)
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

    fn draw_view<'a>(&'a self, rules: Option<&'a RuleSet>) -> DrawView<'a> {
        DrawView {
            display: &self.substrate.display,
            entities: &self.substrate.entities,
            anims: &self.substrate.anims,
            particles: &self.substrate.particle_systems,
            interner: &self.interner,
            terrain: self.terrain_objects.objects(),
            rules,
        }
    }

    /// Ground members sorted by their current coordinates. Equal keys
    /// retain submission order, including local command feedback.
    /// Missing objects sort first. Buildings use their type adjustment
    /// when rules are available. Moving objects change place immediately.
    pub fn ground_draw_order(&self, rules: Option<&RuleSet>) -> Vec<u64> {
        let mut order = Vec::new();
        self.draw_view(rules)
            .append_layer(&mut order, DisplayLayer::GROUND, &[]);
        order.into_iter().map(|slot| slot.id).collect()
    }

    /// A standalone pick walks registered members in layer order.
    pub fn display_draw_order(&self, rules: Option<&RuleSet>) -> Vec<(DisplayLayer, u64)> {
        let mut order = Vec::new();
        self.draw_view(rules).fill(&mut order, false);
        order
            .into_iter()
            .map(|slot| (slot.layer, slot.id))
            .collect()
    }

    /// A picture also reserves positions for local effects. Its owner
    /// can reuse the same storage on the next capture.
    pub fn fill_picture_draw_order(&self, rules: Option<&RuleSet>, order: &mut Vec<DrawSlot>) {
        self.draw_view(rules).fill(order, true);
    }
}

impl DrawView<'_> {
    fn fill(&self, order: &mut Vec<DrawSlot>, presentation: bool) {
        order.clear();
        let mut unshared: [Vec<(u64, u64)>; 5] = Default::default();
        if presentation {
            for (&id, anim) in self.anims.presentation_iter() {
                if let Some(layer) = anim.presentation_layer()
                    && !self.anims.local_delete_queued(id)
                {
                    unshared[usize::from(layer.index())].push((anim.presentation_order(), id));
                }
            }
            // A presentation particle system draws where Ground would hold
            // it (ParticleSystem VT7EFB9C+78 ->62FE80), and each of its
            // particles where Air would (GetLayer62D770).
            for (id, system) in self.particles.presented_systems() {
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
            self.append_layer(order, layer, unshared);
        }
    }

    fn append_layer(
        &self,
        order: &mut Vec<DrawSlot>,
        layer: DisplayLayer,
        unshared: &[(u64, u64)],
    ) {
        let (registered, submission) = self.display.submissions(layer);
        let start = order.len();
        let fix_original_bugs = self.rules.is_some_and(|rules| rules.fixes_original_bugs());

        crate::sim::parallel::extend_sorted(order, registered + unshared.len(), |i| {
            let (place, id) = if i < registered {
                submission(i)
            } else {
                unshared[i - registered]
            };
            let (key, tiebreak, internal) = if layer == DisplayLayer::GROUND {
                self.ground_sort_parts(id, fix_original_bugs)
            } else {
                (0, 0, 0)
            };
            DrawSlot {
                layer,
                ground_key: key,
                ground_tiebreak: tiebreak,
                ground_internal: internal,
                submission: place,
                id,
                registered: i < registered,
            }
        });
        if layer == DisplayLayer::AIR {
            order_air_layer_stands(&mut order[start..], self.entities);
        }
    }
}

impl Simulation {
    pub(crate) fn submit_entity_display(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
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
                    resolved_terrain.as_ref(),
                    Some((rules, interner)),
                )
            }
        };
        Self::submit_entity_display_layer(substrate, id, layer);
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
        );
    }
    /// Submit an entity's already-resolved display layer.
    pub(crate) fn submit_entity_display_layer(
        substrate: &mut ObjectSubstrate,
        id: u64,
        layer: DisplayLayer,
    ) {
        Self::submit_object_display(substrate, id, layer);
    }

    /// Phobos's Jumpjet/Fly `DisplayClass::Submit` wrappers call
    /// `TechnoExt::UpdateAttachedAnimLayers` after the native submit, and that
    /// owner returns immediately unless `HasParachute` (Object+84) is set.
    /// Resubmit attached anims only at those two call sites, never from an
    /// ordinary entity display submission.
    pub(crate) fn submit_entity_display_with_attached_anim_layers(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) {
        Self::submit_entity_display(interner, substrate, resolved_terrain, id, rules);
        if !rules.phobos() {
            return;
        }
        let Some((entity, _)) = substrate.entities.get_with_status(id) else {
            return;
        };
        if !entity.is_parachuted() {
            return;
        }
        let attached = substrate.anims.attached_anim_ids(id);
        for anim_id in attached {
            crate::sim::anim_class::submit_anim_display(
                substrate,
                interner,
                resolved_terrain.as_ref(),
                anim_id,
                rules,
            );
        }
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
    );
}

impl Simulation {
    /// Test entry to the Jumpjet `DisplayClass::Submit` wrapper callsite.
    #[cfg(any(test, feature = "test-support"))]
    pub fn complete_jumpjet_display_process_for_test(
        &mut self,
        id: u64,
        before: DisplayLayer,
        rules: &RuleSet,
    ) {
        Self::complete_jumpjet_display_process(
            &self.interner,
            &mut self.substrate,
            &self.map.resolved_terrain,
            id,
            before,
            rules,
        );
    }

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
            Self::submit_entity_display_with_attached_anim_layers(
                interner,
                substrate,
                resolved_terrain,
                id,
                rules,
            );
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
        assert_eq!(sim.ground_draw_order(Some(&rules)), [3, 1, 4, 2]);
    }

    /// #6392: Tank Bunker bib (z=-3) drawn after a tied neighbour's shadow
    /// (z=-4) loses its covered corner in the native FIFO order. Under
    /// FixOriginalBugs, equal GetYSort values use the render Y so the building
    /// on the right draws first and its left neighbour's shadow darkens the pad.
    #[test]
    fn fix_original_bugs_orders_tied_buildings_by_render_y() {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=GRINDER\n1=BUNKER\n\
             [GRINDER]\nStrength=100\n[BUNKER]\nStrength=100\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        // Grinder (9,22) and Bunker (11,20): both GetYSort 7936.
        for (id, name, rx, ry) in [(1, "GRINDER", 9, 22), (2, "BUNKER", 11, 20)] {
            let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
                id,
                rx,
                ry,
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
            sim.substrate.entities.insert_pair((entity, hot));
            Simulation::submit_object_display(&mut sim.substrate, id, DisplayLayer::GROUND);
        }
        assert_eq!(sim.ground_draw_order(Some(&rules)), [1, 2]);
        rules.general.fix_original_bugs = true;
        assert_eq!(sim.ground_draw_order(Some(&rules)), [2, 1]);
    }

    /// A slot anim that ties with its building keeps its place beside it, also
    /// when its art offset (`offset`) moves it along the row.
    #[test]
    fn fix_original_bugs_keeps_slot_anims_with_their_building() {
        use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=POWER\n[POWER]\nStrength=100\n",
        ))
        .unwrap();
        rules.general.fix_original_bugs = true;
        for offset in [0, 64] {
            let mut sim = Simulation::new();
            let owner = sim.interner.intern("Americans");
            let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
                1,
                10,
                20,
                13,
                0,
                owner,
                crate::sim::combat::Health::new(100),
                sim.interner.intern("POWER"),
                EntityCategory::Structure,
                0,
                5,
                false,
            );
            entity.position.set_sub_x_for_test(SimFixed::from_num(128));
            entity.position.set_sub_y_for_test(SimFixed::from_num(128));
            sim.substrate.entities.insert_pair((entity, hot));
            let type_id = sim.interner.intern("POWER_A");
            let mut anim = AnimObject::new_unattached_for_test(
                2,
                2,
                type_id,
                AnimWorldCoord {
                    x: 2_560 + offset,
                    y: 5_120 - offset,
                    z: 0,
                },
                AnimRuntime {
                    current_frame: 0,
                    frame_step: 1,
                    delay_remaining: 0,
                    rate_reload: 1,
                    frame_timer: crate::sim::timer::CdTimer::started(0, 1),
                    loop_remaining: 0,
                    first_ai_guard: false,
                    constructor_reverse: false,
                    inactive: false,
                    paused: false,
                    is_veins: false,
                    temporal_paused: false,
                },
            );
            anim.set_building_slot_for_test(Some((1, 0)));
            assert!(sim.substrate.anims.insert_for_test(anim).is_none());
            for id in [1, 2] {
                Simulation::submit_object_display(&mut sim.substrate, id, DisplayLayer::GROUND);
            }
            let view = sim.draw_view(Some(&rules));
            assert_eq!(view.key(1), view.key(2), "the anim ties with its building");
            assert_eq!(
                sim.ground_draw_order(Some(&rules)),
                [1, 2],
                "offset {offset}"
            );
        }
    }

    /// #6771: the occupied Tank Bunker front wall (`SpecialAnimYSort=750`)
    /// drew over an adjacent 1x1 Psychic Tower. The wall and the installed tank
    /// sort at the bunker's key, while the wall's own key keeps it in front of
    /// the tank. A bunker whose tank has just been released keeps the original
    /// order, so its falling wall still hides the tank driving out.
    #[test]
    fn fix_original_bugs_keeps_bunker_wall_and_occupant_at_the_bunkers_ground_key() {
        use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};
        use crate::sim::docking::bunker_link::BunkerLink;
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=NATBNK\n1=YAPSYT\n\
             [NATBNK]\nStrength=100\n[YAPSYT]\nStrength=100\n\
             [UnitTypes]\n0=TANK\n[TANK]\nStrength=100\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        // Bunker (10,20) key 7680; tower (9,22) key 7936 = 7680 + 256.
        for (id, name, rx, ry) in [(1, "NATBNK", 10, 20), (2, "YAPSYT", 9, 22)] {
            let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
                id,
                rx,
                ry,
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
            let occupant = (id == 1).then_some(3);
            sim.substrate.entities.insert_pair((entity, hot));
            if let Some(occupant) = occupant {
                sim.substrate
                    .entities
                    .bunker_mut_for_test(id)
                    .unwrap()
                    .set_bunker_occupant_for_test(Some(occupant));
            }
        }
        // Installed tank key 8192 = 7680 + 512, between the bunker and wall.
        let (mut tank, hot) = GameEntity::new_at_frame_zero_for_test(
            3,
            11,
            20,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(100),
            sim.interner.intern("TANK"),
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        tank.position.set_sub_x_for_test(SimFixed::from_num(128));
        tank.position.set_sub_y_for_test(SimFixed::from_num(128));
        sim.substrate.entities.insert_pair((tank, hot));
        sim.substrate
            .entities
            .bunker_mut_for_test(3)
            .unwrap()
            .set_bunker_link_for_test(BunkerLink::Installed(1));
        let mut wall = AnimObject::new_unattached_for_test(
            4,
            4,
            sim.interner.intern("NATBNK_A"),
            AnimWorldCoord {
                x: 2_560,
                y: 5_120,
                z: 0,
            },
            AnimRuntime {
                current_frame: 0,
                frame_step: 1,
                delay_remaining: 0,
                rate_reload: 1,
                frame_timer: crate::sim::timer::CdTimer::started(0, 1),
                loop_remaining: 0,
                first_ai_guard: false,
                constructor_reverse: false,
                inactive: false,
                paused: false,
                is_veins: false,
                temporal_paused: false,
            },
        );
        wall.set_building_slot_for_test(Some((1, 10)));
        wall.mark_building_anim(750);
        assert!(sim.substrate.anims.insert_for_test(wall).is_none());
        for id in [1, 2, 3, 4] {
            Simulation::submit_object_display(&mut sim.substrate, id, DisplayLayer::GROUND);
        }
        assert_eq!(sim.ground_draw_order(Some(&rules)), [1, 2, 3, 4]);
        rules.general.fix_original_bugs = true;
        assert_eq!(
            sim.ground_draw_order(Some(&rules)),
            [1, 3, 4, 2],
            "bunker, tank, wall, then the tower in front"
        );
        let entities = &mut sim.substrate.entities;
        entities
            .bunker_mut_for_test(1)
            .unwrap()
            .set_bunker_occupant_for_test(None);
        entities.bunker_mut_for_test(3).unwrap().leave_bunker();
        assert_eq!(
            sim.ground_draw_order(Some(&rules)),
            [1, 2, 3, 4],
            "the falling wall stays in front of the tank driving out"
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
        assert_eq!(sim.ground_draw_order(None), [2, 3]);
    }

    #[test]
    fn large_ground_ties_keep_submissions_and_presentation_effects_in_order() {
        let mut sim = Simulation::new();
        for id in (1..=5_000).rev() {
            Simulation::submit_object_display(&mut sim.substrate, id, DisplayLayer::GROUND);
        }
        sim.substrate.display.remove(4_999);
        let mut rows = Vec::new();
        sim.draw_view(None).append_layer(
            &mut rows,
            DisplayLayer::GROUND,
            &[(2, 5_002), (2, 5_001)],
        );
        let seen: Vec<_> = rows
            .iter()
            .map(|slot| {
                assert_eq!(slot.ground_key, i32::MIN);
                assert_eq!(
                    slot.registered,
                    sim.substrate.display.layer_of(slot.id).is_some()
                );
                slot.id
            })
            .collect();
        assert_eq!(&seen[..3], &[5_000, 5_001, 5_002]);
        assert!(seen[3..].iter().copied().eq((1..=4_998).rev()));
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
