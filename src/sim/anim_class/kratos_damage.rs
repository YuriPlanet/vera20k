//! Kratos's animation damage status (`AnimStatus::OnUpdate_Damage` at the
//! `AnimClass::AI` entry hook `0x423AC0`, `AnimStatus::Explosion_Damage` at
//! the frame damage hook `0x424513` and the bounce hooks `0x423CD5` /
//! `0x423E7B`). Kratos PP v0.2.4.
//!
//! The status fields live on [`AnimObject`](super::AnimObject) as persistent
//! state (`kratos_damage_timer*`, `kratos_creator*`). `OnUpdate_Damage` runs
//! before every native AI gate once the animation's type is damaging; the
//! frame and landing hooks replace stock/Ares animation damage while
//! `[CombatDamage] AllowAnimDamageTakeOverByKratos=` is on.

use super::AnimId;
use super::AnimStore;
use super::AnimWorldCoord;
use super::ai::anim_weapon_detonation;
use super::lifecycle::anim_absolute_coord;
use super::spawn::spawn_anim_at_world;
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::combat::detonation_anim;
use crate::sim::combat::{CombatLightRequest, RAD_NO_ATTACKER};
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::{OreGrowthConfig, OreGrowthState};
use crate::sim::projectile::{ProjectileCoord, ProjectileStore};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{
    AlphaShapes, FrameChannel, FrameEffects, ObjectSubstrate, SimSoundEvent, Simulation, WorldMap,
};
use crate::util::lepton::LEPTONS_PER_LEVEL;

/// Kratos `IsDead(TechnoClass*)` (`Ext/Helper/Status.cpp`): no object,
/// zero health, not alive, crashing or sinking, or no type.
pub(crate) fn kratos_techno_dead(
    entities: &crate::sim::entity_store::EntityStore,
    id: u64,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return true;
    };
    !entities.is_alive(id)
        || !entities.is_object_alive(id)
        || entity.crash.is_crashing()
        || entity.sinking().is_active()
}

/// Kratos `AnimStatus::OnUpdate_Damage` (`AnimStatus.cpp`): start the
/// one-shot initial damage timer and keep the creator alive/dead latch.
pub(super) fn kratos_anim_damage_pre_update(
    entities: &EntityStore,
    anims: &mut AnimStore,
    session: &ScenarioSession,
    id: AnimId,
    config: &AnimTypeRuntimeConfig,
) {
    let Some(anim) = anims.get(id) else {
        return;
    };
    let frame = session.binary_frame() as i32;
    let mut timer = anim.kratos_damage_timer;
    let mut timer_started = anim.kratos_damage_timer_started;
    let mut creator = anim.kratos_creator;
    let mut creator_dead = anim.kratos_creator_dead;
    let owner_entity = anim.owner_entity;
    let owner_terrain = anim.owner_terrain;

    if !timer_started {
        timer_started = true;
        timer = CdTimer::started(frame, config.kratos_damage_init_delay);
    }
    if !creator_dead {
        if creator.is_none() {
            // Kratos: `_createrIsDeadth = !KillByCreater`; when enabled,
            // `OnUpdate_Damage` resolves the attached/owner ObjectClass
            // to a local `pCreater` that shadows the stored member. The
            // owner only decides the dead latch; it is never written into
            // the stored creator (only `SetAnimCreater` paths do that).
            creator_dead = !config.kratos_damage_kill_by_creater;
            if !creator_dead {
                // A terrain owner is not a Techno; anything else in
                // `owner_entity` is an EntityStore object.
                let resolved_creator = if owner_terrain.is_some() {
                    None
                } else {
                    owner_entity
                };
                creator_dead = resolved_creator.is_none_or(|id| kratos_techno_dead(entities, id));
            }
        } else if creator.is_some_and(|id| kratos_techno_dead(entities, id)) {
            creator_dead = true;
            creator = None;
        }
    }

    if let Some(anim) = anims.get_mut(id) {
        anim.kratos_damage_timer = timer;
        anim.kratos_damage_timer_started = timer_started;
        anim.kratos_creator = creator;
        anim.kratos_creator_dead = creator_dead;
    }
}

/// The landing chunk's owner/creator and damage state captured before the
/// `Stopped` arm destroys the anim (`0x00423976`), so the following landing
/// arm can still run Kratos' `Explosion_Damage` and owner-preserving spawns.
#[derive(Debug, Clone, Copy)]
pub(super) struct KratosAnimSnapshot {
    type_id: crate::sim::intern::InternedId,
    owner_house: Option<crate::sim::intern::InternedId>,
    creator: Option<u64>,
    timer: CdTimer,
    timer_started: bool,
    stored_coord: AnimWorldCoord,
    bounce_coord: Option<glam::IVec3>,
}

impl KratosAnimSnapshot {
    pub(super) fn capture(anims: &AnimStore, entities: &EntityStore, id: AnimId) -> Option<Self> {
        let anim = anims.get(id)?;
        // Phobos `AnimExt::GetOwnerHouse`: a missing `AnimClass::Owner` falls
        // back to the owner object's house. The owner object is gone once the
        // Stopped arm destroys the anim, so freeze the fallback here.
        let owner_house = anim.owner_house.or_else(|| {
            anim.owner_entity
                .and_then(|owner| entities.get(owner))
                .map(|entity| entity.owner())
        });
        Some(Self {
            type_id: anim.type_id,
            owner_house,
            creator: anim.kratos_creator,
            timer: anim.kratos_damage_timer,
            timer_started: anim.kratos_damage_timer_started,
            stored_coord: anim.world_coord,
            bounce_coord: anim.bounce.as_ref().map(|bounce| bounce.position_leptons()),
        })
    }

    pub(super) fn owner_house(self) -> Option<crate::sim::intern::InternedId> {
        self.owner_house
    }
}

impl Simulation {
    /// Kratos `AnimStatus::Explosion_Damage(isBounce, bright)`.
    ///
    /// Returns whether an area-damage commit changed bridge state (matching
    /// the stock frame damage return). Weapon detonation arms return `false`
    /// like the existing Ares weapon arm. `takeover` is checked by the caller
    /// (`AllowAnimDamageTakeOverByKratos`).
    pub(super) fn kratos_anim_damage(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        is_bounce: bool,
        bright: bool,
        overlay_registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.kratos_anim_damage_with_snapshot(
            id,
            config,
            rules,
            is_bounce,
            bright,
            overlay_registry,
            effects,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn kratos_anim_damage_with_snapshot(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        is_bounce: bool,
        bright: bool,
        overlay_registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        snapshot: Option<KratosAnimSnapshot>,
    ) -> bool {
        let live = self.substrate.anims.get(id).map(|anim| {
            (
                anim.type_id,
                anim.owner_house,
                anim.kratos_creator,
                anim.kratos_damage_timer,
                anim.kratos_damage_timer_started,
                anim.world_coord,
                anim.bounce.as_ref().map(|bounce| bounce.position_leptons()),
            )
        });
        let (type_id, owner_house, creator, timer, timer_started, stored_coord, bounce_coord) =
            if let Some(state) = live {
                state
            } else if let Some(snapshot) = snapshot {
                (
                    snapshot.type_id,
                    snapshot.owner_house,
                    snapshot.creator,
                    snapshot.timer,
                    snapshot.timer_started,
                    snapshot.stored_coord,
                    snapshot.bounce_coord,
                )
            } else {
                return false;
            };
        // Kratos `Explosion_Damage`: `pAnim->GetCoords()` first, then
        // `pAnim->Bounce.GetCoords()` when `isBounce` is set.
        let absolute = anim_absolute_coord(
            &self.substrate.entities,
            &self.substrate.anims,
            self.map.resolved_terrain.as_ref(),
            id,
        )
        .unwrap_or(stored_coord);
        let location = if is_bounce {
            bounce_coord.map_or(absolute, |position| AnimWorldCoord {
                x: position.x,
                y: position.y,
                z: position.z,
            })
        } else {
            absolute
        };
        if !timer_started {
            return false;
        }
        let location = ProjectileCoord::new(location.x, location.y, location.z);
        let damage = super::ai::ares_truncate(f64::from_bits(config.damage.bits()));
        let weapon_name = config.kratos_weapon.as_deref();
        if damage == 0 && !(weapon_name.is_some() && config.kratos_weapon_allow_damage) {
            return false;
        }

        let frame = self.session.binary_frame() as i32;
        if let Some(weapon_name) = weapon_name {
            // Weapon arm: lookup happens before the timer gate, matching
            // Kratos's `WeaponTypeClass::Find` outside `Expired`.
            let Some(weapon) = rules.weapon(weapon_name) else {
                log::warn!(
                    "Kratos anim [{}] weapon [{weapon_name}] was not found",
                    self.interner.resolve(type_id)
                );
                return false;
            };
            let actual_damage = if config.kratos_weapon_allow_damage {
                weapon.damage
            } else {
                damage
            };
            if actual_damage == 0 || !timer.expired(frame) {
                return false;
            }
            if weapon
                .warhead
                .as_deref()
                .and_then(|name| rules.warhead(name))
                .is_none()
            {
                log::warn!(
                    "Kratos anim [{}] weapon [{weapon_name}] has no Warhead",
                    self.interner.resolve(type_id)
                );
                return false;
            }
            let is_bright = bright || weapon.bright;
            if weapon.projectile.is_some() {
                // `BulletTypeClass::CreateBullet(nullptr, pCreater, damage,
                // pWH, Speed, isBright)` + `WeaponType = pWeapon` +
                // `SetSourceHouse(pBullet, pAnim->Owner)` + Detonate + UnInit.
                let source_id = creator.unwrap_or(RAD_NO_ATTACKER);
                anim_weapon_detonation(
                    &self.substrate.entities,
                    &self.substrate.anims,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    &self.map,
                    id,
                    weapon,
                    actual_damage,
                    Some(location),
                    source_id,
                    owner_house,
                    is_bright,
                    overlay_registry.is_some(),
                );
                self.apply_call_follow_ups(rules, effects);
            } else {
                log::warn!(
                    "Kratos anim [{}] weapon [{weapon_name}] has no Projectile",
                    self.interner.resolve(type_id)
                );
            }
            // Kratos restarts the timer after either bullet outcome.
            if let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.kratos_damage_timer
                    .start(frame, config.kratos_damage_delay);
            }
            return false;
        }

        // Warhead arm: only a resolved stock `Warhead=` acts.
        let Some(warhead_name) = config.warhead.as_deref() else {
            return false;
        };
        let Some(warhead) = rules.warhead(warhead_name) else {
            return false;
        };
        if !timer.expired(frame) {
            return false;
        }
        let warhead_ref = self.interner.intern(warhead_name);
        let bridge_state_changed = crate::sim::combat::world_receiver::apply_area_damage(
            self,
            rules,
            overlay_registry,
            location,
            damage,
            warhead,
            true,
            (creator.unwrap_or(RAD_NO_ATTACKER), owner_house, warhead_ref),
            effects,
        )
        .bridge_state_changed;
        if let Some(anim) = self.substrate.anims.get_mut(id) {
            anim.kratos_damage_timer
                .start(frame, config.kratos_damage_delay);
        }
        if bright
            && CombatLightRequest::phobos_flash_chance_passes(
                rules.phobos(),
                Some(warhead),
                &mut self.main_rng,
            )
        {
            self.combat_light_requests.emit(CombatLightRequest::Impact {
                target_id: None,
                damage,
                warhead_ref,
                coord: location,
                force_create: false,
                flags: 0,
            });
        }
        if config.kratos_warhead_play_anim {
            let object_placement_scope_depth = self.object_placement_scope_depth();
            kratos_play_warhead_anim(
                &mut self.interner,
                &self.session,
                &mut self.substrate,
                &mut self.terrain_objects,
                &mut self.scenario_rng,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.map,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &mut self.native_unique_ids,
                &mut self.projectiles,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                object_placement_scope_depth,
                &self.lightning_storm,
                rules,
                warhead,
                damage,
                location,
                Some(&self.houses),
            );
        }
        bridge_state_changed
    }

    /// Kratos `PlayWarheadAnim` for a script-driven damage event such as
    /// `DamageSelf.WarheadAnim`, at an explicit impact coordinate.
    pub(crate) fn play_kratos_warhead_anim_at(
        &mut self,
        rules: &RuleSet,
        warhead: &WarheadType,
        damage: i32,
        location: ProjectileCoord,
    ) {
        let object_placement_scope_depth = self.object_placement_scope_depth();
        kratos_play_warhead_anim(
            &mut self.interner,
            &self.session,
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.scenario_rng,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.map,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &mut self.native_unique_ids,
            &mut self.projectiles,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            object_placement_scope_depth,
            &self.lightning_storm,
            rules,
            warhead,
            damage,
            location,
            Some(&self.houses),
        );
    }
}

/// Kratos `PlayWarheadAnim` (`Ext/Helper/Status.cpp`): pick the damage
/// animation for the impact cell's land type and construct it with the
/// default `AnimClass` arguments `(delay 0, loopCount 1, drawFlags 0x600,
/// zAdjust 0, reverse false)`, without an owner or the presentation-only
/// fast path.
#[allow(clippy::too_many_arguments)]
fn kratos_play_warhead_anim(
    interner: &mut StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    scenario_rng: &mut SimRng,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    map: &mut WorldMap,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    native_unique_ids: &mut Option<NativeUniqueIdCursor>,
    projectiles: &mut ProjectileStore,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    object_placement_scope_depth: u32,
    lightning_storm: &LightningStorm,
    rules: &RuleSet,
    warhead: &WarheadType,
    damage: i32,
    location: ProjectileCoord,
    houses: Option<&crate::sim::houses::Houses>,
) {
    let land = detonation_anim::land_at(
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        location,
    );
    let Some(type_name) = detonation_anim::select(
        interner,
        scenario_rng,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        lightning_storm,
        rules,
        warhead,
        damage,
        land,
        location,
        false,
    ) else {
        return;
    };
    let (rx, ry, sub_x, sub_y, world_z) = crate::sim::combat::projectile_impact_cell(location);
    let z = detonation_anim::impact_z_byte(world_z.div_euclid(LEPTONS_PER_LEVEL as i32));
    let descriptor = AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: 0x600,
        z_adjust: 0,
        reverse: false,
        ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z)
    };
    let world_coord = super::AnimWorldCoord {
        z: world_z,
        ..super::AnimWorldCoord::from_cell_sub_z(rx, ry, sub_x, sub_y, z)
    };
    if let Err(error) = spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        scenario_rng,
        native_unique_ids,
        lifecycle_test_events,
        sound_events,
        projectiles,
        &mut map.resolved_terrain,
        &map.shared_cell_dummy,
        &mut map.overlay_grid,
        &mut map.smudge_grid,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world_coord,
        houses,
    ) {
        log::debug!(
            "Kratos warhead anim [{}] did not construct: {error}",
            interner.resolve(type_name)
        );
    }
}
