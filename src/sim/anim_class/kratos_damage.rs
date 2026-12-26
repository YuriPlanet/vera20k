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
use super::AnimObject;
use super::AnimStore;
use super::AnimWorldCoord;
use super::ai::anim_weapon_detonation;
use super::lifecycle::anim_absolute_coord;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;
use crate::sim::combat::detonation_anim;
use crate::sim::combat::{CombatLightRequest, RAD_NO_ATTACKER};
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::timer::CdTimer;
use crate::sim::world::{FrameEffects, Simulation, WorldMap};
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
            owner_house,
            ..Self::of(anim)
        })
    }

    /// The anim's state as stored, its house only its own `Owner`.
    fn of(anim: &AnimObject) -> Self {
        Self {
            type_id: anim.type_id,
            owner_house: anim.owner_house,
            creator: anim.kratos_creator,
            timer: anim.kratos_damage_timer,
            timer_started: anim.kratos_damage_timer_started,
            stored_coord: anim.world_coord,
            bounce_coord: anim.bounce.as_ref().map(|bounce| bounce.position_leptons()),
        }
    }

    pub(super) fn owner_house(self) -> Option<crate::sim::intern::InternedId> {
        self.owner_house
    }
}

/// What a due `Explosion_Damage` sets off.
enum KratosBlast<'r> {
    /// The anim's Kratos `Weapon=`.
    Weapon {
        weapon: &'r WeaponType,
        bright: bool,
    },
    /// The anim's stock `Warhead=`.
    Warhead {
        name: &'r str,
        warhead: &'r WarheadType,
    },
}

struct KratosExplosion<'r> {
    blast: KratosBlast<'r>,
    damage: i32,
    location: ProjectileCoord,
    creator: Option<u64>,
    owner_house: Option<crate::sim::intern::InternedId>,
}

impl<'r> KratosExplosion<'r> {
    /// The explosion `id` owes on `frame`, or `None` when its type, damage or
    /// timer hold it back. `snapshot` stands in for an anim already gone.
    fn due(
        entities: &EntityStore,
        anims: &AnimStore,
        terrain: Option<&ResolvedTerrainGrid>,
        interner: &StringInterner,
        frame: i32,
        id: AnimId,
        config: &'r AnimTypeRuntimeConfig,
        rules: &'r RuleSet,
        is_bounce: bool,
        bright: bool,
        snapshot: Option<KratosAnimSnapshot>,
    ) -> Option<Self> {
        let state = anims.get(id).map(KratosAnimSnapshot::of).or(snapshot)?;
        // Kratos `Explosion_Damage`: `pAnim->GetCoords()` first, then
        // `pAnim->Bounce.GetCoords()` when `isBounce` is set.
        let absolute =
            anim_absolute_coord(entities, anims, terrain, id).unwrap_or(state.stored_coord);
        let location = match state.bounce_coord.filter(|_| is_bounce) {
            Some(position) => ProjectileCoord::new(position.x, position.y, position.z),
            None => ProjectileCoord::new(absolute.x, absolute.y, absolute.z),
        };
        if !state.timer_started {
            return None;
        }
        let damage = super::ai::ares_truncate(f64::from_bits(config.damage.bits()));
        let weapon_name = config.kratos_weapon.as_deref();
        if damage == 0 && !(weapon_name.is_some() && config.kratos_weapon_allow_damage) {
            return None;
        }
        let (blast, damage) = if let Some(name) = weapon_name {
            // Weapon arm: lookup happens before the timer gate, matching
            // Kratos's `WeaponTypeClass::Find` outside `Expired`.
            let Some(weapon) = rules.weapon(name) else {
                log::warn!(
                    "Kratos anim [{}] weapon [{name}] was not found",
                    interner.resolve(state.type_id)
                );
                return None;
            };
            let damage = if config.kratos_weapon_allow_damage {
                weapon.damage
            } else {
                damage
            };
            if damage == 0 || !state.timer.expired(frame) {
                return None;
            }
            if weapon
                .warhead
                .as_deref()
                .and_then(|name| rules.warhead(name))
                .is_none()
            {
                log::warn!(
                    "Kratos anim [{}] weapon [{name}] has no Warhead",
                    interner.resolve(state.type_id)
                );
                return None;
            }
            if weapon.projectile.is_none() {
                log::warn!(
                    "Kratos anim [{}] weapon [{name}] has no Projectile",
                    interner.resolve(state.type_id)
                );
            }
            let bright = bright || weapon.bright;
            (KratosBlast::Weapon { weapon, bright }, damage)
        } else {
            // Warhead arm: only a resolved stock `Warhead=` acts.
            let name = config.warhead.as_deref()?;
            let warhead = rules.warhead(name)?;
            if !state.timer.expired(frame) {
                return None;
            }
            (KratosBlast::Warhead { name, warhead }, damage)
        };
        Some(Self {
            blast,
            damage,
            location,
            creator: state.creator,
            owner_house: state.owner_house,
        })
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
        snapshot: Option<KratosAnimSnapshot>,
    ) -> bool {
        let frame = self.session.binary_frame() as i32;
        let Some(explosion) = KratosExplosion::due(
            &self.substrate.entities,
            &self.substrate.anims,
            self.map.resolved_terrain.as_ref(),
            &self.interner,
            frame,
            id,
            config,
            rules,
            is_bounce,
            bright,
            snapshot,
        ) else {
            return false;
        };
        let (damage, location) = (explosion.damage, explosion.location);
        let source_id = explosion.creator.unwrap_or(RAD_NO_ATTACKER);
        // Kratos restarts the timer after either bullet outcome, and after
        // the area damage.
        let (name, warhead) = match explosion.blast {
            KratosBlast::Weapon { weapon, bright } => {
                if weapon.projectile.is_some() {
                    // `BulletTypeClass::CreateBullet(nullptr, pCreater, damage,
                    // pWH, Speed, isBright)` + `WeaponType = pWeapon` +
                    // `SetSourceHouse(pBullet, pAnim->Owner)` + Detonate + UnInit.
                    anim_weapon_detonation(
                        &self.substrate.entities,
                        &self.substrate.anims,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        &self.map,
                        id,
                        weapon,
                        damage,
                        Some(location),
                        source_id,
                        explosion.owner_house,
                        bright,
                        overlay_registry.is_some(),
                    );
                    self.apply_call_follow_ups(rules, effects);
                }
                restart_kratos_timer(&mut self.substrate.anims, id, config, frame);
                return false;
            }
            KratosBlast::Warhead { name, warhead } => (name, warhead),
        };
        let warhead_ref = self.interner.intern(name);
        let bridge_state_changed = crate::sim::combat::world_receiver::apply_area_damage(
            self,
            rules,
            overlay_registry,
            location,
            damage,
            warhead,
            true,
            (source_id, explosion.owner_house, warhead_ref),
            effects,
        )
        .bridge_state_changed;
        restart_kratos_timer(&mut self.substrate.anims, id, config, frame);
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
        if config.kratos_warhead_play_anim
            && let Some((descriptor, coord)) = kratos_warhead_anim(
                &mut self.interner,
                &mut self.scenario_rng,
                &self.map,
                &self.lightning_storm,
                rules,
                warhead,
                damage,
                location,
            )
        {
            let type_name = descriptor.type_name;
            if let Err(error) = self.spawn_anim_at_world(rules, descriptor, coord) {
                log::debug!(
                    "Kratos warhead anim [{}] did not construct: {error}",
                    self.interner.resolve(type_name)
                );
            }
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
        if let Some((descriptor, coord)) = kratos_warhead_anim(
            &mut self.interner,
            &mut self.scenario_rng,
            &self.map,
            &self.lightning_storm,
            rules,
            warhead,
            damage,
            location,
        ) {
            let type_name = descriptor.type_name;
            if let Err(error) = self.spawn_anim_at_world(rules, descriptor, coord) {
                log::debug!(
                    "Kratos warhead anim [{}] did not construct: {error}",
                    self.interner.resolve(type_name)
                );
            }
        }
    }
}

fn restart_kratos_timer(
    anims: &mut AnimStore,
    id: AnimId,
    config: &AnimTypeRuntimeConfig,
    frame: i32,
) {
    if let Some(anim) = anims.get_mut(id) {
        anim.kratos_damage_timer
            .start(frame, config.kratos_damage_delay);
    }
}

/// Kratos `PlayWarheadAnim` (`Ext/Helper/Status.cpp`): the damage
/// animation for the impact cell's land type, constructed with the
/// default `AnimClass` arguments `(delay 0, loopCount 1, drawFlags 0x600,
/// zAdjust 0, reverse false)`, without an owner or the presentation-only
/// fast path.
fn kratos_warhead_anim(
    interner: &mut StringInterner,
    scenario_rng: &mut SimRng,
    map: &WorldMap,
    lightning_storm: &LightningStorm,
    rules: &RuleSet,
    warhead: &WarheadType,
    damage: i32,
    location: ProjectileCoord,
) -> Option<(AnimClassSpawnDescriptor, AnimWorldCoord)> {
    let terrain = map.resolved_terrain.as_ref();
    let land = detonation_anim::land_at(terrain, &map.shared_cell_dummy, location);
    let type_name = detonation_anim::select(
        interner,
        scenario_rng,
        terrain,
        &map.shared_cell_dummy,
        lightning_storm,
        rules,
        warhead,
        damage,
        land,
        location,
        false,
    )?;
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
    let world_coord = AnimWorldCoord {
        z: world_z,
        ..AnimWorldCoord::from_cell_sub_z(rx, ry, sub_x, sub_y, z)
    };
    Some((descriptor, world_coord))
}
