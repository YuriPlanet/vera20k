//! Copied EBolt construction inputs. Original6FD570/6FD460/4C2A60; the
//! app owns the non-Abstract tactical registry and its draw-count lifetime.
//!
//! A Unit's own bolt follows its firer: SpawnElectricBoltEffect
//! (`0x006FD5E2..0x006FD606`) names the live Unit as the bolt's owner
//! ([`ElectricBoltOwner`]) when its `+0x6DC` holds no bolt yet, and each
//! tactical pass (`EBoltMgr::UpdateAndDrawAll @ 0x004C2830`) moves the bolt's
//! source to the owner's current FLH ([`owner_source`]).

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::EffectAnims;
use crate::sim::bomb::BombList;
use crate::sim::combat::phobos_multiweapon::{
    WeaponSelectionWorld, select_weapon_against_with_world,
};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_effect_particle_system;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElectricBoltBirth {
    pub frame: i32,
    pub from: ProjectileCoord,
    pub to: ProjectileCoord,
    pub z_adjust: i32,
    pub phase: i32,
    pub alternate_color: bool,
    /// Ares `Bolt.Color1..3` of the weapon that made the bolt
    /// (EBolt_Draw_Colors, Ares.dll 100561F0, hook 0x4C1F33): each set colour
    /// replaces the palette colour of the first outer, second outer and
    /// centre strand. Also carried under Phobos (`Ext/EBolt/Body.cpp:7-32`),
    /// which reads the same keys through its own WeaponTypeExt.
    pub colors: [Option<[u8; 3]>; 3],
    /// Phobos `Bolt.Disable1..3=` (`Ext/EBolt/Hooks.cpp:67-95`): a set entry
    /// skips drawing that strand while subdivision and RNG stay unchanged.
    pub disable: [bool; 3],
    /// Phobos `Bolt.Arcs=` (`Ext/EBolt/Hooks.cpp:57-65`, hook `0x4C20BC`):
    /// subdivision depth compared like native's hard-coded 8. Negative values
    /// draw the straight line; values above the native stack's 8 entries are
    /// clamped to 8 to keep the pending stack in bounds.
    pub arcs: i32,
    /// `EBolt::Lifetime` (`0x4C1E21` in the `4C1E10` constructor sets `0x10000`;
    /// Phobos `Ext/EBolt/Body.cpp:30` sets `1 << (clamp(Duration, 1, 31) - 1)`):
    /// the app registry shifts this once per tactical composite.
    pub lifetime: i32,
    /// Stock SpawnElectricBoltEffect links only into the Unit's single
    /// `+0x6DC` slot (`0x006FD5F2..0x006FD606`); Phobos's `_SetOwner` hook
    /// (`0x6FD5D6`, `Ext/EBolt/Hooks.cpp:106-145`) tracks a list on TechnoExt
    /// instead, so several live bolts of one Techno stay owned.
    pub one_owner_per_techno: bool,
    /// The firer [`fired`] names for `EBolt::SetOwner @ 0x004C2BD0`
    /// (bolt `+0x20`/`+0x24`); under stock the app keeps it only while the
    /// Unit holds no other bolt (`+0x6DC`).
    pub owner: Option<ElectricBoltOwner>,
}

/// A bolt's owner Techno and the weapon index its FLH is read for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElectricBoltOwner {
    pub unit: u64,
    pub weapon_index: i32,
    /// `CurrentBurstIndex` when the bolt was created (Phobos hook `0x6FD494`),
    /// restored around the tactical pass's GetFLH (`0x4C285D`) so a following
    /// bolt keeps the burst index it fired with.
    pub burst_index: i32,
}

/// The source a bolt fired by `source`'s weapon `index` starts at: GetFLH
/// (vt+0xB0) with no base coordinate, as SpawnElectricBoltEffect asks it
/// (`0x006FD5A3`) and the tactical pass re-asks it for an owned bolt.
fn bolt_source(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    index: i32,
    burst_index: i32,
) -> ProjectileCoord {
    let source_hot = entities.core_of(source.stable_id());
    super::fire_coord::fire_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        &super::fire_coord::FireSource::of_entity(
            source,
            source_hot.map_or_default(crate::sim::entity_store::HotCore::body_facing),
            source_hot.and_then(|hot| hot.attack_target().target()),
        ),
        object,
        index,
        burst_index,
        Default::default(),
    )
    .coord
}

/// `EBoltMgr::UpdateAndDrawAll @ 0x004C2830`'s owner arm: the owner's
/// current FLH for the bolt's weapon. `None` once the Unit is gone, which
/// the Unit destructor's ClearOwner (`0x00735789`) answers by detaching.
pub fn owner_source(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    owner: ElectricBoltOwner,
) -> Option<ProjectileCoord> {
    let source = entities.get(owner.unit)?;
    let object = interner.object_type(source.type_ref(), rules)?;
    // Phobos `EBolt_DrawAll_BurstIndex` (`0x4C285D`,
    // `Ext/EBolt/Hooks.cpp:150-163`) restores the burst index saved at bolt
    // creation around GetFLH; stock reads the current index.
    let burst_index = if rules.phobos() {
        owner.burst_index
    } else {
        source.seldom.weapon_burst.index()
    };
    Some(bolt_source(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        source,
        object,
        owner.weapon_index,
        burst_index,
    ))
}

/// FireAt6FF57D is subordinate to its IsLaser arm6FF4CC. Spawn6FD570 then
/// asks SelectWeapon and GetWeapon again after occupant/burst advancement;
/// that weapon supplies alternate color and the index passed to GetFLH.
pub(crate) fn fired(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    main_rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    effect_anims: &EffectAnims,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source_id: u64,
    target: super::TargetKind,
    fired_weapon: &crate::rules::weapon_type::WeaponType,
) {
    if super::world_fire::fire_at_effect(fired_weapon)
        != super::world_fire::FireAtEffect::ElectricBolt
    {
        return;
    }
    let Some((slot, source)) = substrate.entities.get_in_hot_slot(source_id) else {
        return;
    };
    let Some(object) = interner.object_type(source.type_ref(), rules) else {
        return;
    };
    let Some((index, Some(selected))) = (|| {
        let world = WeaponSelectionWorld {
            houses,
            bombs,
            occupancy: Some(&substrate.occupancy),
        };
        select_weapon_against_with_world(
            rules,
            source,
            object,
            &super::combat_weapon::attacker_facts_with_gattling_stage(
                source,
                substrate.entities.mission_at(slot),
                object,
                substrate.entities.gattling_at(slot).stage(),
            ),
            Some(&target),
            &substrate.entities,
            &*terrain_objects,
            overlays,
            binary_frame,
            interner,
            terrain,
            Some(alliances),
            Some(&world),
        )
    })() else {
        return;
    };
    let burst_index = source.seldom.weapon_burst.index();
    let from = bolt_source(
        &substrate.entities,
        interner,
        &*terrain_objects,
        terrain,
        binary_frame,
        rules,
        source,
        object,
        index,
        burst_index,
    );
    let source_status = substrate.entities.status(source_id).unwrap_or_default();
    let owner = if rules.phobos() {
        // Phobos `Ext/EBolt/Hooks.cpp:106-145`: `_SetOwner` (called for every
        // Techno by hook 0x6FD5D6) admits a live Techno with Health > 0 that
        // is not sinking, then honors `Bolt.FollowFLH` (default: Unit true,
        // other units false). It replaces the stock `+0x6DC` single-bolt slot,
        // so a Techno may own several bolts at once.
        let follow = selected
            .weapon
            .phobos_bolt_follow_flh
            .unwrap_or(source.category().is_unit());
        (follow
            && source_status.is_object_alive()
            && substrate
                .entities
                .health(source_id)
                .is_some_and(|health| health.current() > 0)
            && !source.sinking().is_active())
        .then_some(ElectricBoltOwner {
            unit: source_id,
            weapon_index: index,
            burst_index,
        })
    } else {
        // Stock `0x006FD5E2..0x006FD606`: only a live Unit is named (its
        // `+0x6DC` slot is the app registry's); SetOwner (`0x004C2BF2`) then
        // refuses one in Limbo. RESIDUAL: native has already stored the bolt
        // in `+0x6DC` by then (`0x006FD600`), so a Limbo Unit's slot stays
        // taken by an unowned bolt and its later bolts never follow; here the
        // slot stays free. Trigger: a Limbo Unit firing an IsElectricBolt
        // weapon; no retail case is known.
        (source.category().is_unit()
            && source_status.is_object_alive()
            && !source_status.in_limbo())
        .then_some(ElectricBoltOwner {
            unit: source_id,
            weapon_index: index,
            burst_index,
        })
    };
    create(
        substrate,
        interner,
        terrain_objects,
        main_rng,
        native_unique_ids_slot,
        lifecycle_outputs,
        lifecycle_test_events,
        projectiles,
        effect_anims,
        terrain,
        shared_cell_dummy,
        alpha_shapes,
        binary_frame,
        rules,
        source_id,
        crate::sim::combat::target_projectile_target(target, &*terrain_objects, terrain),
        selected.weapon,
        from,
        owner,
    );
}

/// TechnoClass::CreateElectricBolt6FD460 shared by FireAt's reselecting
/// wrapper and direct SpawnShrapnel46A8CC/46ADB9 calls. The caller owns
/// IsElectricBolt/IsLaser gating; this body uses its explicit weapon/source.
pub(crate) fn create(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    main_rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    effect_anims: &EffectAnims,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source_id: u64,
    target: crate::sim::projectile::ProjectileTarget,
    weapon: &crate::rules::weapon_type::WeaponType,
    from: ProjectileCoord,
    owner: Option<ElectricBoltOwner>,
) {
    let Some((source, source_status)) = substrate.entities.get_with_status(source_id) else {
        return;
    };
    // Phobos `Ext/EBolt/Hooks.cpp:189-218`: hooks 0x6FD4E4/0x6FD4ED make the
    // building initial-depth clamp conditional and add the weapon's (or
    // `[AudioVisual]`) EBoltZAdjust after it. Stock always clamps and adds 0.
    let (clamp_positive, ebolt_z_adjust) = if rules.phobos() {
        (
            weapon
                .phobos_ebolt_z_adjust_clamp_initial_depth_for_building
                .unwrap_or(
                    rules
                        .phobos_visuals
                        .ebolt_z_adjust_clamp_initial_depth_for_building,
                ),
            weapon
                .phobos_ebolt_z_adjust
                .unwrap_or(rules.phobos_visuals.ebolt_z_adjust),
        )
    } else {
        (true, 0)
    };
    let z_adjust = super::fire_coord::effect_z_adjust(
        terrain,
        source,
        source_status.on_bridge(),
        from,
        super::fire_coord::EffectDepthProjection::ClampedBuilding,
        clamp_positive,
    )
    .wrapping_add(ebolt_z_adjust);
    let Some(to) = super::fire_coord::effect_target_coordinate(
        &substrate.entities,
        interner,
        &*terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        target,
    ) else {
        return;
    };
    // Ares TechnoClass_FireEBolt (Ares.dll 10056350, hook 0x6FD469) creates
    // this body's bolt through CreateBolt, which registers the weapon's
    // WeaponTypeExt for the bolt hooks.
    emit(
        substrate,
        interner,
        terrain_objects,
        main_rng,
        native_unique_ids_slot,
        lifecycle_outputs,
        lifecycle_test_events,
        projectiles,
        effect_anims,
        terrain,
        shared_cell_dummy,
        alpha_shapes,
        binary_frame,
        rules,
        from,
        to,
        z_adjust,
        weapon,
        owner,
        rules.ares(),
    );
}

/// Phobos `BulletExt::SimulatedFiringElectricBolt`: explicit endpoints and no
/// live source Techno, so an airburst/split child still draws after its firer
/// expired.
pub(crate) fn create_effect(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    main_rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    effect_anims: &EffectAnims,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    from: ProjectileCoord,
    to: ProjectileCoord,
    weapon: &crate::rules::weapon_type::WeaponType,
    owner: Option<ElectricBoltOwner>,
    owner_is_building: bool,
) {
    // Phobos `Ext/Bullet/Body.cpp:257-280`: the simulated bolt carries the
    // weapon's (or global) EBoltZAdjust; a Building bullet owner clamps that
    // value itself to zero when the clamp switch is on.
    let z_adjust = if rules.phobos() {
        let z_adjust = weapon
            .phobos_ebolt_z_adjust
            .unwrap_or(rules.phobos_visuals.ebolt_z_adjust);
        let clamp = weapon
            .phobos_ebolt_z_adjust_clamp_initial_depth_for_building
            .unwrap_or(
                rules
                    .phobos_visuals
                    .ebolt_z_adjust_clamp_initial_depth_for_building,
            );
        if owner_is_building && clamp && z_adjust > 0 {
            0
        } else {
            z_adjust
        }
    } else {
        0
    };
    emit(
        substrate,
        interner,
        terrain_objects,
        main_rng,
        native_unique_ids_slot,
        lifecycle_outputs,
        lifecycle_test_events,
        projectiles,
        effect_anims,
        terrain,
        shared_cell_dummy,
        alpha_shapes,
        binary_frame,
        rules,
        from,
        to,
        z_adjust,
        weapon,
        owner,
        false,
    );
}

/// Ares `BuildingClass_FireLaser` (`Ares.dll 10016490`, hook `0x44ABD0`):
/// an `IsElectricBolt=` support weapon creates its bolt with `CreateBolt`
/// (which gives it the weapon's Ares extension) and fires it from the
/// supplied endpoints with `z_adjust = 0` (`EBolt::Fire(source, target, 0)`).
/// It has no owner and keeps the `WeaponSlot` only for Ares's own bookkeeping.
pub(crate) fn support_bolt(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    main_rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    effect_anims: &EffectAnims,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    from: ProjectileCoord,
    to: ProjectileCoord,
    weapon: &crate::rules::weapon_type::WeaponType,
) {
    emit(
        substrate,
        interner,
        terrain_objects,
        main_rng,
        native_unique_ids_slot,
        lifecycle_outputs,
        lifecycle_test_events,
        projectiles,
        effect_anims,
        terrain,
        shared_cell_dummy,
        alpha_shapes,
        binary_frame,
        rules,
        from,
        to,
        0,
        weapon,
        None,
        true,
    );
}

/// `ares_ext` is whether the bolt carries the weapon's Ares WeaponTypeExt.
fn emit(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    main_rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    effect_anims: &EffectAnims,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    from: ProjectileCoord,
    to: ProjectileCoord,
    z_adjust: i32,
    weapon: &crate::rules::weapon_type::WeaponType,
    owner: Option<ElectricBoltOwner>,
    ares_ext: bool,
) {
    // Phobos `EBoltExt::CreateEBolt` (`Ext/EBolt/Body.cpp:7-32`) reads the
    // weapon's Bolt.Color (shared Ares keys), Disable, Arcs and Duration for
    // every bolt it creates, including airburst children; stock uses the
    // palette colours, draws all strands, depth 8 and lifetime 0x10000.
    let phobos = rules.phobos();
    let alternate_color = weapon.is_alternate_color;
    let visuals = (ares_ext || phobos).then_some(&weapon.ares_visuals);
    let colors = visuals.map_or([None; 3], |visuals| visuals.bolt_colors);
    let disable = if phobos {
        weapon.phobos_bolt_disable
    } else {
        [false; 3]
    };
    let arcs = if phobos { weapon.phobos_bolt_arcs } else { 8 };
    let lifetime = if phobos {
        1_i32 << (weapon.phobos_bolt_duration.clamp(1, 31) - 1)
    } else {
        0x10000
    };
    // Init4C2AA3 draws from process Main, before constructing SparkSys. The
    // shared RNG owns every rejection retry. EBolt itself allocates no ID.
    let phase = main_rng.next_range_i32_inclusive(0, 256);
    lifecycle_outputs.emit(crate::sim::world::LifecycleOutput::ElectricBoltCreated(
        ElectricBoltBirth {
            frame: binary_frame as i32,
            from,
            to,
            z_adjust,
            phase,
            alternate_color,
            colors,
            disable,
            arcs,
            lifetime,
            one_owner_per_techno: !phobos,
            owner,
        },
    ));
    // Init4C2B30 supplies the copied TARGET, no owner/attachment and static
    // zero aim8A0E50; SetOwner follows only for FireAt's Unit bolt. The
    // constructor alone owns ID allocation and live Logic tail
    // registration. A preceding Inviso Bullet can remove itself
    // and compact this entry behind the advancing cursor, deferring its AI
    // to the next pass (electric_bolt.json's live scheduling controls).
    // Init discards the handle, so in a match a picture-only system is a
    // presentation one, run after the Logic pass instead
    // (`spawn_effect_particle_system`).
    let default_system = || rules.combat_damage.default_spark_system.as_deref();
    // Ares EBolt_Fire_Particles (Ares.dll 100562C0, hook 0x4C2AFF): a bolt
    // with WeaponTypeExt spawns Bolt.ParticleSystem instead, with the same
    // arguments; an explicit `none` spawns nothing.
    let system = match visuals.and_then(|visuals| visuals.bolt_particle_system.as_ref()) {
        Some(system) => system.as_deref(),
        None => default_system(),
    };
    if let Some(system_type) = system.and_then(|name| rules.ps_type_id_by_name(name)) {
        spawn_effect_particle_system(
            substrate,
            interner,
            terrain_objects,
            native_unique_ids_slot,
            lifecycle_test_events,
            projectiles,
            effect_anims,
            terrain,
            shared_cell_dummy,
            alpha_shapes,
            system_type,
            glam::IVec3::new(to.x, to.y, to.z),
            None,
            None,
            glam::IVec3::ZERO,
            None,
            rules,
        );
    }
}
