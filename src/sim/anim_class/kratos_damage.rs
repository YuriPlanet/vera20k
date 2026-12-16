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

use super::ai::anim_weapon_detonation;
use super::lifecycle::anim_absolute_coord;
use super::spawn::spawn_combat_explosion_anim_with_z_adjust;
use super::{AnimId, COMBAT_EXPLOSION_Z_ADJUST};
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::combat::detonation_anim;
use crate::sim::combat::{CombatLightRequest, RAD_NO_ATTACKER};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::timer::CdTimer;
use crate::sim::world::{FrameEffects, Simulation};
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

impl Simulation {
    /// Kratos `AnimStatus::OnUpdate_Damage` (`AnimStatus.cpp`): start the
    /// one-shot initial damage timer and keep the creator alive/dead latch.
    pub(super) fn kratos_anim_damage_pre_update(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
    ) {
        let Some(anim) = self.substrate.anims.get(id) else {
            return;
        };
        let frame = self.session.binary_frame() as i32;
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
                // resolve the attached/owner ObjectClass (Techno or Bullet)
                // to its Techno creator and test `IsDead`.
                creator_dead = !config.kratos_damage_kill_by_creater;
                if !creator_dead {
                    // A terrain owner is not a Techno; anything else in
                    // `owner_entity` is an EntityStore object.
                    creator = if owner_terrain.is_some() {
                        None
                    } else {
                        owner_entity
                    };
                    creator_dead =
                        creator.is_none_or(|id| kratos_techno_dead(&self.substrate.entities, id));
                    if creator_dead {
                        creator = None;
                    }
                }
            } else if creator.is_some_and(|id| kratos_techno_dead(&self.substrate.entities, id)) {
                creator_dead = true;
                creator = None;
            }
        }

        if let Some(anim) = self.substrate.anims.get_mut(id) {
            anim.kratos_damage_timer = timer;
            anim.kratos_damage_timer_started = timer_started;
            anim.kratos_creator = creator;
            anim.kratos_creator_dead = creator_dead;
        }
    }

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
        let Some(anim) = self.substrate.anims.get(id) else {
            return false;
        };
        let owner_house = anim.owner_house;
        let creator = anim.kratos_creator;
        let timer = anim.kratos_damage_timer;
        let timer_started = anim.kratos_damage_timer_started;
        let stored_coord = anim.world_coord;
        let bounce_coord = anim
            .bounce
            .as_ref()
            .and_then(|bounce| Some(bounce.position_leptons()));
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
            bounce_coord.map_or(absolute, |position| super::AnimWorldCoord {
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
                    self.interner.resolve(anim.type_id)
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
                    self.interner.resolve(anim.type_id)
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
                    self.interner.resolve(anim.type_id)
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
            self.kratos_play_warhead_anim(rules, warhead, damage, location);
        }
        bridge_state_changed
    }

    /// Kratos `PlayWarheadAnim` (`Ext/Helper/Status.cpp`): pick the damage
    /// animation for the impact cell's land type and construct it with the
    /// default `AnimClass` arguments `(delay 0, loopCount 1, drawFlags 0x2600,
    /// zAdjust -15, reverse false)`, without an owner.
    fn kratos_play_warhead_anim(
        &mut self,
        rules: &RuleSet,
        warhead: &WarheadType,
        damage: i32,
        location: ProjectileCoord,
    ) {
        let land = detonation_anim::land_at(
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            location,
        );
        let Some(type_name) = detonation_anim::select(
            &mut self.interner,
            &mut self.scenario_rng,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            &self.lightning_storm,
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
        spawn_combat_explosion_anim_with_z_adjust(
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
            &self.houses,
            &self.effect_anims,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            type_name,
            rx,
            ry,
            sub_x,
            sub_y,
            z,
            world_z,
            COMBAT_EXPLOSION_Z_ADJUST,
            None,
            false,
        );
    }
}
