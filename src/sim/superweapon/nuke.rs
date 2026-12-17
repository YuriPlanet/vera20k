//! The nuclear missile's launch: `SuperClass::Launch @ 0x006CC390` case 0
//! (`Type=MultiMissile`, `0x006CDA67`), including the one-time payload drop.
//! The silo's flight (`BuildingClass::Mission_Missile @ 0x0044C980`) and
//! the falling warhead (`NukeMaker=`, `0x0046B310`) belong to the building
//! missions and the projectile detonation.
//!
//! The warhead's impact is here too: `BulletClass::AI`'s `NUKE` block
//! ([`impact`]), whose bullet waits on the `NUKEBALL` anim before it
//! detonates (`sim::projectile`), and the screen flash it starts, which the
//! scenario's lighting runs. Evidence: `tools/superweapon_oracle.py`
//! sections `nuke_impact`, `nuke_wait`, `nuke_flash` and
//! `nuke_lighting_read`, and the NukeFlash rows of `update_lighting`,
//! `ambient_step` and `relight`.
//!
//! Scenario draws: none in the block; NUKEBALL's own (its crater) and the
//! delayed detonation's draw through their owners. Timer writes: the flash's
//! timer (30 frames, then 15) and the ambient fade timer
//! (`ScenarioClass+0x1248`, `[frame, 1]`). Detach calls: none; the anim's
//! UnInit releases the bullet (`BulletClass::PointerExpired 0x004685BE`).
//!
//! The launch ([`launch`]) is compared with native execution in
//! `tools/superweapon_oracle.py` section `nuke_launch`, replayed in
//! `nuke_tests.rs`; the app runs the local player's tail (`0x006CDE06..
//! 0x006CDE27`: the selection cleared, the queued `EVA_NuclearMissileReady`
//! dropped). Ledger: no Scenario draws or detach calls; the silo's Commence
//! (`0x005B3570`) restarts its mission clock (`+0xC0`) and update timer
//! (`+0xC8..+0xD0`) through the mission owner (`queue_and_commence`), and
//! the recharge restart is ClickFire's.
//!
//! RESIDUALS:
//! - The House dirty tail also refreshes local building construction options
//!   (vt+0x4E0) and sidebar strips (`0x006A7D20`); those presentation
//!   consumers are outside the simulation's revoke/grant migration.
//! - A `NUKEBALL` VERA cannot construct (a type without its SHP, as in lib
//!   tests) holds no anim, and the bullet detonates at its next AI; retail
//!   binds `NUKEBALL.SHP`.
//! - The head's IsAlive gate (`0x004666F7`) has no counterpart: a detonated
//!   bullet leaves VERA's store at its commit.
//! - The chrono screen (`0x00A9FAB0`) shares the flash's lighting arms. Map
//!   trigger action 127 sets it (`0x006DFABF` -> `0x0053B460`) and
//!   `0x0053B560` steps it through the shared pre-object scheduler. Its
//!   private state and presentation commands are in `chrono_screen`.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::anim_class::EffectAnims;
use crate::sim::anim_class::spawn::spawn_bullet_warning;
use crate::sim::anim_class::spawn_combat_explosion_anim;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::publish_global_lighting;
use crate::sim::mission::MissionType;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileNukeImpact;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::launch_nuke_payload_at_cell;
use crate::sim::world::lifecycle::ObjectPlacementScope;

/// The rest of a `NUKE` warhead's impact in `BulletClass::AI`
/// (`0x00467E87..0x00467F36`), the bullet on its clamped Location:
/// - `ScreenNukeFlash @ 0x0053AB70` (`ScenarioLightingState::
///   start_nuke_flash`, then the relight);
/// - a type-13 radar event at the bullet's cell (`CreateRadarEvent @
///   0x0065FA70`, `0x00467EA7`; `ObjectClass::GetMapCoords @ 0x0041BEA0`
///   truncates toward zero);
/// - when the bullet waits, the `NUKEBALL` anim at its Location, which it
///   then holds: `AnimClass::AnimClass @ 0x00421EA0` (`0x00467F2D`) with a
///   combat explosion's arguments (delay 0, one loop, draw flags `0x2600`,
///   z-adjust `0x0048ACE0`'s -15, not reversed).
pub(crate) fn impact(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    impact: ProjectileNukeImpact,
) {
    let Some(location) = projectiles
        .get(impact.projectile_id())
        .map(|bullet| bullet.position())
    else {
        return;
    };
    let frame = session.binary_frame() as i32;
    let cell = |leptons: i32| (leptons / 256) as i16 as u16;
    let radar = RadarEventRequest::new(
        RadarEventType::ImpactSilent,
        cell(location.x),
        cell(location.y),
    );
    // Ares hook 467E59 (10036960): the superweapon's radar event, then the
    // flash for its duration (the manual FadeIn and ChangeLighting), then
    // the wait on the warhead's PreImpactAnim.
    if rules.ares_form()
        && let Some(ball) = impact.ares()
    {
        if ball.radar {
            sounds.emit(SimSoundEvent::RadarEvent { radar });
        }
        if let Some(duration) = ball.flash {
            session.lighting_mut().start_nuke_flash_for(frame, duration);
            // SWTypeExt::ChangeLighting(NukeSW): the type's Light.* overrides.
            {
                let light = ball
                    .nuke_sw
                    .and_then(|sw| rules.super_weapon_metadata(interner.resolve(sw)))
                    .map(|metadata| metadata.launch().lighting());
                session.lighting_mut().select_ares(
                    crate::sim::scenario_session::ScenarioLightingProfile::Nuke,
                    light,
                );
            }
            publish_global_lighting(
                &*session,
                &mut *lighting_sources,
                lightning_storm,
                psychic_dominator,
                crate::sim::light_sources::PaletteUpdate::from_scenario(session.lighting()),
            );
        }
        let anim = projectiles
            .get(impact.projectile_id())
            .and_then(|bullet| interner.warhead_type(bullet.payload().warhead, rules))
            .and_then(|warhead| warhead.ares_rules())
            .and_then(|ares| ares.combat().pre_impact_anim())
            .map(str::to_owned);
        if let Some(anim) = anim.filter(|_| impact.waits()) {
            let anim = interner.intern(&anim);
            await_impact_anim(
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                &*session,
                rng,
                native_unique_ids_slot,
                lifecycle_test_events,
                sounds,
                projectiles,
                waves,
                houses,
                effect_anims,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                alpha_shapes,
                rules,
                impact,
                anim,
                location,
            );
        }
        return;
    }
    session.lighting_mut().start_nuke_flash(frame);
    // ScreenNukeFlash53AC39 calls RecalcLighting with alternate flag1.
    publish_global_lighting(
        &*session,
        &mut *lighting_sources,
        lightning_storm,
        psychic_dominator,
        crate::sim::light_sources::PaletteUpdate::from_scenario(session.lighting()),
    );
    sounds.emit(SimSoundEvent::RadarEvent { radar });
    if !impact.waits() {
        return;
    }
    let nuke_ball = interner.intern(crate::rules::effect_asset_catalog::NUKE_BALL_ANIM);
    await_impact_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        &*session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        impact,
        nuke_ball,
        location,
    );
}

/// The waiting bullet's anim (`0x00467EB6..0x00467F36`): constructed at its
/// Location with a combat explosion's arguments and held.
fn await_impact_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    impact: ProjectileNukeImpact,
    nuke_ball: InternedId,
    location: crate::sim::projectile::ProjectileCoord,
) {
    let fx = crate::sim::combat::detonation_anim::placed_effect(nuke_ball, location);
    let anim = spawn_combat_explosion_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        fx.shp_name,
        fx.rx,
        fx.ry,
        fx.sub_x,
        fx.sub_y,
        fx.z,
        fx.world_z,
    );
    projectiles.await_anim(impact.projectile_id(), anim);
}

/// Ares's impact hook (467E59, 10036960) for a bullet of `warhead` whose
/// BulletExt NukeSW is `nuke_sw`: see [`crate::sim::projectile::AresNukeBall`].
/// The flash's `Light.Enabled` gate is the superweapon type's.
pub(crate) fn ares_nuke_ball(
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    warhead: InternedId,
    nuke_sw: Option<InternedId>,
) -> crate::sim::projectile::AresNukeBall {
    let warhead = interner.warhead_type(warhead, rules);
    let combat = warhead
        .and_then(|warhead| warhead.ares_rules())
        .map(|ares| ares.combat());
    let nuke_maker = warhead.is_some_and(|warhead| warhead.nuke_maker);
    let metadata = nuke_sw
        .filter(|_| !nuke_maker)
        .and_then(|sw| rules.super_weapon_metadata(interner.resolve(sw)));
    let sw_bullet = metadata.is_some();
    let (allow_flash, flash_default) = match metadata {
        Some(metadata) => (metadata.launch().lighting().enabled(), 30),
        None => (true, 0),
    };
    let duration = combat
        .and_then(|combat| combat.nuke_flash_duration())
        .unwrap_or(flash_default);
    crate::sim::projectile::AresNukeBall {
        sw_bullet,
        radar: metadata.is_some_and(|metadata| metadata.launch().radar_event()),
        flash: (allow_flash && duration > 0).then_some(duration),
        pre_impact_anim: combat.is_some_and(|combat| combat.pre_impact_anim().is_some()),
        nuke_sw: nuke_sw.filter(|_| sw_bullet),
    }
}

/// `AnimTypeClass::FindIndex("NUKEBALL") @ 0x00427CB0` (`0x00467EB1`)
/// finds a type: a `NUKE` bullet then waits on its anim.
pub(crate) fn nuke_ball_type(rules: &RuleSet) -> bool {
    rules
        .anim_type_names
        .contains(crate::rules::effect_asset_catalog::NUKE_BALL_ANIM)
}

/// Launch case 0 for `owner`'s Super of type `sw` at `cell`: a charged
/// Super (`+0x6F`, `0x006CDA67`) takes the first BuildingType in
/// BuildingTypeClass::Array order with `NukeSilo=` (`+0x16BA`) whose
/// `SuperWeapon=` (`+0x16F0`) or `SuperWeapon2=` (`+0x16F4`) is the type's
/// array index (`+0x98`) as the silo type (`0x006CDCF0..0x006CDD30`); the
/// owner's first building of it ([`find_building_of_type`]) queues and
/// commences Missile, the owner's NukeTarget (`+0x5784`) becomes the cell
/// and the silo's firing type (`+0x5F8`) the type's `Type=`
/// (`0x006CDDA3..0x006CDDD7`). DigSound plays over the ground at the
/// target (6CDD62..6CDDE9). The one-time branch uses its strike coordinate
/// (6CDA88..6CDAF5), which includes a structural bridge deck. Both reach
/// the local targeting and Ready cleanup and request the House recheck.
///
/// The one-time payload's Fire is left as a note for the caller
/// (`SuperClass::Launch`'s case), which applies it right after this
/// returns. Sim-scale deviation (native fires it inside
/// `0x006CDA72..0x006CDC85`, before the cues): the cues and the House
/// recheck request (`0x006CDC98..0x006CDCDC`) read only the strike and the
/// owner, and the Fire plays no sound.
pub(super) fn launch(
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    super_weapons: &SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    trainer_bypass_silo: bool,
) -> bool {
    if !super::is_charged(super_weapons, owner, sw_type_id) {
        return false;
    }
    let one_time = super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&sw_type_id))
        .is_some_and(|instance| instance.is_active && instance.one_time);
    let mut direct_drop = one_time;
    let mut strike = if one_time {
        // 6CDA72..6CDC85 drops NukePayload at the target, bypassing the silo.
        launch_nuke_payload_at_cell(
            object_placement_scope.depth(),
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            (cell.0 as i16, cell.1 as i16),
            None,
            Some(owner),
        )
    } else {
        launch_from_silo(
            &mut *substrate,
            &*interner,
            &mut *houses,
            map.resolved_terrain.as_ref(),
            super_weapons,
            session.binary_frame(),
            rules,
            owner,
            sw_type_id,
            sw,
            cell,
        )
    };
    if strike.is_none() && !one_time && trainer_bypass_silo {
        // Offline trainer-granted Nuclear Missiles still fire when the player
        // owns no idle Nuke Silo by dropping the payload onto the target cell.
        direct_drop = true;
        strike = launch_nuke_payload_at_cell(
            object_placement_scope.depth(),
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            (cell.0 as i16, cell.1 as i16),
            None,
            Some(owner),
        );
    }
    if let Some(coordinate) = strike {
        let activation = Some(SimSoundEvent::SuperWeaponActivation {
            sw_type: sw_type_id,
            world: coordinate.into(),
        });
        let siren = rules
            .general
            .dig_sound
            .as_deref()
            .map(|sound_id| SimSoundEvent::VocAtCoord {
                sound_id: rules.sound_name(sound_id),
                coordinate,
                flags: 0,
            });
        // 6CDC98/6CDCAE: one-time EVA then DigSound. 6CDDE9/6CDE01: silo DigSound then EVA.
        let cues = if direct_drop {
            [activation, siren]
        } else {
            [siren, activation]
        };
        sounds.emit_all(cues.into_iter().flatten());
    }
    // 6CDD44 jumps here even when the last silo is already in limbo. The
    // PlayerPtr tails (6CDCB3, 6CDE06) clear targeting and remove Ready.
    if strike.is_some() || !one_time {
        sounds.emit(SimSoundEvent::NuclearLaunchFinished {
            owner,
            sw_type: sw_type_id,
        });
    }
    if let Some(coordinate) = strike {
        sounds.emit(SimSoundEvent::SuperWeaponLaunched {
            owner,
            sw_type: sw_type_id,
            world: coordinate.into(),
        });
    }
    houses.request_house_tech_tree_recheck(owner); // 6CDCDC / 6CDE2F
    strike.is_some()
}

fn launch_from_silo(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) -> Option<DriveCoord> {
    let index = rules.super_weapon_index(&sw.id)?;
    let fires = |object: &ObjectType| {
        object.nuke_silo
            && [&object.super_weapon, &object.super_weapon2]
                .into_iter()
                .any(|name| {
                    name.as_deref()
                        .and_then(|name| rules.super_weapon_index(name))
                        == Some(index)
                })
    };
    let ids = rules.type_array_ids(ObjectCategory::Building);
    let (silo_type, silo_object) = (0..ids.len())
        .find_map(|slot| {
            rules
                .building_type_at(slot as i32)
                .filter(|object| fires(object))
                .map(|object| (slot, object))
        })
        .and_then(|(slot, object)| Some((interner.get(&ids[slot])?, object)))?;
    // VERA's Superweapon Limit: each `SuperWeaponPerBuilding=` silo fires its
    // own shot, so a launch takes the silo whose charge the ready shot is and
    // gives it its own target; gamemd's first silo and NukeTarget otherwise.
    let per_building = silo_object.super_weapon_per_building;
    let silo = if per_building {
        find_charged_silo(
            &substrate.entities,
            &*houses,
            super_weapons,
            binary_frame,
            owner,
            sw_type_id,
            silo_type,
        )
        .or_else(|| find_idle_silo(&substrate.entities, &*houses, owner, silo_type))
        .or_else(|| find_building_of_type(&substrate.entities, &*houses, owner, silo_type))
    } else {
        find_building_of_type(&substrate.entities, &*houses, owner, silo_type)
    }?;
    crate::sim::world::queue_and_commence(
        substrate,
        interner,
        &*houses,
        terrain,
        binary_frame,
        silo,
        MissionType::Missile,
        rules,
    );
    if let Some(house) = houses.get_mut(&owner) {
        house.set_nuke_target(cell);
    }
    if let Some(entity) = substrate.entities.get_mut(silo) {
        entity
            .mission_leaf
            .set_building_firing_super_weapon(sw.kind.native_index());
        if per_building {
            entity.mission_leaf.set_building_own_nuke_target(cell);
        }
    }
    // `0x006CDD62..0x006CDDE9`: the cell centre at Map578080's ground height,
    // no deck. At its centre that is the cell's own GetCoords (`0x00486840`).
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    Some(crate::sim::movement::target_cell_coord(
        cell.0,
        cell.1,
        cells.as_ref(),
    ))
}

/// `HouseClass::Find_Building_Of_Type @ 0x004FD060` with no edge (`-1`):
/// when the house's owned-type counter (`+0x5500`, `0x0049FAE0`) holds the
/// type, its first building (`+0x68` order) of that type outside Limbo.
fn find_building_of_type(
    entities: &EntityStore,
    houses: &Houses,
    owner: InternedId,
    type_id: InternedId,
) -> Option<u64> {
    let house = houses.get(&owner)?;
    if house
        .tracking()
        .owned_count(EntityCategory::Structure, type_id)
        <= 0
    {
        return None;
    }
    house
        .base_projection()
        .buildings()
        .iter()
        .copied()
        .find(|&id| {
            entities
                .get_with_status(id)
                .is_some_and(|(building, status)| {
                    !status.in_limbo() && building.type_ref() == type_id
                })
        })
}

/// Superweapon Limit: the silo the House's ready shot belongs to. The Super
/// keeps one native timer, which is one building's charge
/// ([`SuperWeaponInstance::charge_owner`]) and the one whose `SuperAnim` opens;
/// the missile has to leave that building, not the first silo in building
/// order. Falls back to the most charged idle silo when the holder is gone or
/// already firing.
pub(super) fn find_charged_silo(
    entities: &EntityStore,
    houses: &Houses,
    super_weapons: &SuperWeapons,
    binary_frame: u32,
    owner: InternedId,
    sw_type: InternedId,
    type_id: InternedId,
) -> Option<u64> {
    let instance = super_weapons.get(&owner)?.get(&sw_type)?;
    let idle = |id: u64| {
        entities.get_with_hot(id).is_some_and(|(building, hot)| {
            !hot.status().in_limbo()
                && building.type_ref() == type_id
                && hot.mission().current().known() != Some(MissionType::Missile)
        })
    };
    if let Some(holder) = instance.charge_owner()
        && idle(holder)
    {
        return Some(holder);
    }
    let frame = binary_frame as i32;
    houses
        .get(&owner)?
        .base_projection()
        .buildings()
        .iter()
        .copied()
        .filter(|&id| idle(id))
        .min_by_key(|&id| {
            (
                instance
                    .building_charge_remaining(id, frame)
                    .unwrap_or(i32::MAX),
                id,
            )
        })
}

/// Superweapon Limit: the house's first silo of `type_id`, as
/// [`find_building_of_type`] orders them, whose mission is not Missile.
pub(super) fn find_idle_silo(
    entities: &EntityStore,
    houses: &Houses,
    owner: InternedId,
    type_id: InternedId,
) -> Option<u64> {
    let house = houses.get(&owner)?;
    house
        .base_projection()
        .buildings()
        .iter()
        .copied()
        .find(|&id| {
            entities.get_with_hot(id).is_some_and(|(building, hot)| {
                !hot.status().in_limbo()
                    && building.type_ref() == type_id
                    && hot.mission().current().known() != Some(MissionType::Missile)
            })
        })
}

/// SW_NuclearMissile::GetWarhead (Ares 3.0 `10073320`) and GetDamage
/// (`100732F0`) with the type's `Nuke.Payload`: the payload weapon, the
/// type's non-null `SW.Warhead` else the payload's warhead, and its
/// nonnegative `SW.Damage` else the payload's damage. `None` without a
/// payload.
pub fn ares_payload_hit<'r>(
    rules: &'r RuleSet,
    sw: &SuperWeaponType,
) -> Option<(
    &'r crate::rules::weapon_type::WeaponType,
    Option<&'r crate::rules::warhead_type::WarheadType>,
    i32,
)> {
    let launch = rules.super_weapon_metadata(&sw.id)?.launch();
    let payload = rules.weapon(launch.nuke().payload.as_deref()?)?;
    let warhead = launch
        .warhead()
        .flatten()
        .or(payload.warhead.as_deref())
        .and_then(|name| rules.warhead(name));
    let damage = launch
        .damage()
        .filter(|&damage| damage >= 0)
        .unwrap_or(payload.damage);
    Some((payload, warhead, damage))
}

/// SW_NuclearMissile::Activate (Ares 3.0 `10072FF0`, hook 6CC390) for
/// `owner`'s charged Super of `sw` at `cell`:
/// 1. unless a one-time grant (`+0x6D` and `+0x6E` both set), with
///    `Nuke.SiloLaunch`, the owner's first building in its list order that is
///    a launch site of the type (`IsLaunchSiteEligible` 1006DA20: a
///    `NukeSilo=` building that provides it, alive, out of limbo and powered,
///    within `SW.RangeMinimum`/`.RangeMaximum` of the cell) takes the type's
///    index as its firing type (`+0x5F8`), queues and commences Missile, and
///    the owner's NukeTarget becomes the cell;
/// 2. otherwise a `Nuke.Payload` with a BulletType drops at once: a bullet
///    of the payload's speed and Bright, with the type's GetDamage and
///    GetWarhead, no owner, aimed at the cell; the House's PsiWarn of
///    `Nuke.PsiWarning`; the bullet remembers the type; a `Vertical=`
///    BulletType starts 20000 leptons over the cell's deck coordinates
///    falling at (0, 0, -100), any other at them moving (0, 100, 0);
/// 3. once fired, a type-13 radar event at the cell for the clients allied
///    with the owner (with `SW.CreateRadarEvent`), `SW.ActivationSound`
///    (else `[AudioVisual] DigSound=`) at the deck coordinates, and the
///    owner's tech-tree recheck.
///
/// Returns whether it fired; Launch otherwise runs the stock case.
/// Outcome of [`begin_ares_launch`] for `superweapon::fire::launch` to drain
/// (when a payload bullet was left) and finish with [`finish_ares_launch`].
#[must_use = "drain call follow-ups if needs_drain, then call finish_ares_launch"]
pub(super) struct AresNukeLaunch {
    pub(super) target: crate::sim::components::DriveCoord,
    pub(super) radar_event: bool,
    pub(super) needs_drain: bool,
}

pub(super) fn begin_ares_launch(
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) -> Option<AresNukeLaunch> {
    if !super::is_charged(super_weapons, owner, sw_type_id) {
        return None;
    }
    let metadata = rules.super_weapon_metadata(&sw.id)?;
    let nuke = metadata.launch().nuke();
    let [x, y, z] = super::deck_coords(map.resolved_terrain.as_ref(), cell);
    let target = crate::sim::components::DriveCoord { x, y, z };
    let one_time_grant = super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&sw_type_id))
        .is_some_and(|instance| instance.is_active && instance.one_time);
    let mut fired = false;
    let mut needs_drain = false;
    if !one_time_grant && nuke.silo_launch {
        let range = metadata.targeting().range();
        let silo = super::targeting::launch_sites(
            &substrate.entities,
            interner,
            session,
            houses,
            map.resolved_terrain.as_ref(),
            power_states,
            super_weapons,
            rules,
            owner,
            sw,
        )
        .into_iter()
        .find(|(id, site)| {
            substrate
                .entities
                .get(*id)
                .and_then(|building| interner.object_type(building.type_ref(), rules))
                .is_some_and(|object| object.nuke_silo)
                && site.admits((i32::from(cell.0), i32::from(cell.1)), range)
        })
        .map(|(id, _)| id);
        if let (Some(silo), Some(index)) = (silo, rules.super_weapon_index(&sw.id)) {
            if let Some(entity) = substrate.entities.get_mut(silo) {
                entity
                    .mission_leaf
                    .set_building_firing_super_weapon(index as i32);
            }
            crate::sim::world::queue_and_commence(
                substrate,
                interner,
                houses,
                map.resolved_terrain.as_ref(),
                session.binary_frame(),
                silo,
                MissionType::Missile,
                rules,
            );
            if let Some(house) = houses.get_mut(&owner) {
                house.set_nuke_target(cell);
            }
            fired = true;
        }
    }
    if !fired && let Some((weapon, warhead, damage)) = ares_payload_hit(rules, sw) {
        fired = drop_payload(
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            object_placement_scope,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            map,
            dirty_cells,
            alpha_shapes,
            rules,
            owner,
            sw_type_id,
            weapon,
            warhead,
            damage,
            cell,
        );
        needs_drain = true;
    }
    if !fired {
        return None;
    }
    Some(AresNukeLaunch {
        target,
        radar_event: metadata.launch().radar_event(),
        needs_drain,
    })
}

pub(super) fn finish_ares_launch(
    sound_events: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    launch: AresNukeLaunch,
) {
    if launch.radar_event {
        sound_events.emit(SimSoundEvent::AresAlliedRadarEvent {
            owner,
            radar: RadarEventRequest::new(RadarEventType::ImpactSilent, cell.0, cell.1),
        });
    }
    let sound = match &sw.presentation.activation_sound {
        Some(sound) => sound.as_deref(),
        None => rules.general.dig_sound.as_deref(),
    };
    if let Some(sound_id) = sound {
        sound_events.emit(SimSoundEvent::VocAtCoord {
            sound_id: rules.sound_name(sound_id),
            coordinate: launch.target,
            flags: 0,
        });
    }
    houses.request_house_tech_tree_recheck(owner);
}

/// Step 2 of [`begin_ares_launch`]: CreateBullet (`0x0046B050`) over the
/// payload's BulletType, then SetWeaponType, PsiWarn and MoveTo. MoveTo
/// (the Fire) is its last act: it waits for the caller as a
/// [`CallFollowUp::AdmitBullet`] note.
///
/// [`CallFollowUp::AdmitBullet`]: crate::sim::world::CallFollowUp::AdmitBullet
fn drop_payload(
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    weapon: &crate::rules::weapon_type::WeaponType,
    warhead: Option<&crate::rules::warhead_type::WarheadType>,
    damage: i32,
    cell: (u16, u16),
) -> bool {
    use crate::sim::projectile::{ProjectileCoord, ProjectilePayload, ProjectileTarget};
    let Some(projectile) = weapon
        .projectile
        .as_deref()
        .and_then(|name| rules.projectile(name))
    else {
        // Ares.dll 1007315D/1007315F refuses a weapon without a projectile.
        return false;
    };
    let Some(warhead) = warhead else {
        // Native constructs the bullet with a null warhead.
        return false;
    };
    let target = ProjectileTarget::looked_up_cell(map.resolved_terrain.as_ref(), cell.0, cell.1);
    let payload = ProjectilePayload::new(
        damage,
        interner.intern(&warhead.id),
        Some(interner.intern(&projectile.id)),
        weapon.bright,
    )
    .with_installed_weapon(Some(interner.intern(&weapon.id)));
    let bullet_id = substrate.allocate_stable_id();
    let native_id = next_native_runtime_id(&mut *native_unique_ids_slot);
    if let Some(psi_warning) = rules
        .super_weapon_metadata(interner.resolve(sw_type_id))
        .and_then(|metadata| metadata.launch().nuke().psi_warning.clone())
    {
        // HouseClass::PsiWarn 43B5E0: at the target Cell's GetCoords.
        let at = crate::sim::projectile::cell_ground_coord(
            map.resolved_terrain.as_ref(),
            cell.0,
            cell.1,
        );
        spawn_bullet_warning(
            object_placement_scope.depth(),
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            &psi_warning,
            crate::sim::anim_class::AnimWorldCoord {
                x: at.x,
                y: at.y,
                z: at.z,
            },
            bullet_id,
            owner,
            None,
        );
    }
    let [x, y, z] = super::deck_coords(map.resolved_terrain.as_ref(), cell);
    let (origin, velocity) = if projectile.vertical {
        (
            ProjectileCoord::new(x, y, z.wrapping_add(20000)),
            crate::sim::projectile::ProjectileVelocity::new(0, 0, -100),
        )
    } else {
        (
            ProjectileCoord::new(x, y, z),
            crate::sim::projectile::ProjectileVelocity::new(0, 100, 0),
        )
    };
    let Some(bullet) = crate::sim::combat::FiredBullet::launched(
        &substrate.entities,
        &*interner,
        &*terrain_objects,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        rules,
        native_id,
        crate::sim::combat::RAD_NO_ATTACKER,
        target,
        payload,
        weapon.speed,
        origin,
        velocity,
    ) else {
        return false;
    };
    // The bullet carries its superweapon type (BulletExt NukeSW) into its
    // Fire, which stores it.
    let bullet = bullet.with_ares_nuke_sw(Some(sw_type_id));
    substrate
        .call_follow_ups
        .admit_bullet(&mut *interner, weapon, bullet_id, bullet);
    true
}
