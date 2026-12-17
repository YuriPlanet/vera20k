//! The world's side of GetFireError: [`FireFacts`] read from live objects and
//! a [`FireQuery`] answered by each question's owner.
//!
//! RESIDUAL questions VERA cannot answer natively, each fixed to the value its
//! missing producer would leave (trigger, effect and frequency are on the
//! owning row in `fire_error.rs`):
//! - `deploy_cell_ok` answers true: `CellClass 0x00487C10` is not ported, and
//!   only U4's dormant DeployToFire reads it.
//! - `locomotor_can_fire` answers OK: only the Tunnel locomotor, unused in
//!   retail, refuses.

use super::fire_error::{
    CellFacts, FireError, FireFacts, FireQuery, FireTargetKind, FirerCell, FirerClass, FirerFacts,
    FirerTypeFacts, Link, ProjectileFacts, RadioLink, SpawnCounts, TargetFacts, TargetTypeFacts,
    Transporter, WarheadFacts, WeaponFacts,
};
use super::{TargetKind, combat_weapon, in_range, line_of_fire};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;
use crate::sim::attach_effect::weapon_attach_effects_allow;
use crate::sim::bomb::{BombList, bomb_detachable};
use crate::sim::capture_manager::can_capture;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::{
    object_center_xy, position_world_xy, query_object_cell,
};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::touch_log::live_read_check_enabled;
use crate::sim::vision::FireFog;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::ares_prism_breaks_support;
use crate::sim::world::building_operational_state;
use crate::sim::world::shared_owned_by_current_house;

/// One firer, target and weapon slot, as GetFireError sees them.
pub struct FireSubject<'a> {
    pub occupancy: &'a OccupancyGrid,
    pub entities: &'a EntityStore,
    pub bombs: &'a BombList,
    pub voxel_anims: &'a VoxelAnimStore,
    pub interner: &'a StringInterner,
    pub terrain_objects: &'a TerrainObjectStore,
    pub session: &'a ScenarioSession,
    pub alliances: &'a HouseAlliances,
    pub active_wave_links: &'a ActiveWaveLinks,
    pub houses: &'a Houses,
    pub terrain: Option<&'a ResolvedTerrainGrid>,
    pub overlays: Option<&'a OverlayGrid>,
    pub power_states: &'a PowerStates,
    pub rules: &'a RuleSet,
    pub fog: Option<FireFog<'a>>,
    pub firer: &'a GameEntity,
    pub obj: &'a ObjectType,
    pub target: Option<TargetKind>,
    pub weapon_index: i32,
}

/// Per-scanner cache of target-independent weapon slot facts (slots `0` and
/// `1`), shared across candidates during a threat scan so `WorldQuery` avoids
/// repeatedly resolving `weapon_at`, `weapon_projectile`, `weapon_warhead`,
/// and rebuilding `WeaponFacts` for the same scanner.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ProbeWeaponCache {
    slots: [Option<Option<CachedWeaponSlot>>; 2],
    firer_wave_live: Option<bool>,
}

#[derive(Debug, Clone, Copy)]
struct CachedWeaponSlot {
    /// Target-independent `WeaponFacts` with `armor_rejects_fire = false`.
    base_facts: WeaponFacts,
    /// Pre-resolved warhead handle for direct per-candidate armor checks.
    warhead_handle: Option<crate::rules::ruleset::WarheadHandle>,
    damage_value: i32,
    ammo_cost: i32,
    has_attach_effect_gates: bool,
}

/// The firer's half of [`FireFacts`] ([`FireSubject::firer_part`]): what
/// GetFireError reads of the firer and its type, with the ids of the links
/// it compares with the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FirerPart {
    ares: bool,
    refuses_crashing: bool,
    refuses_shore_trees: bool,
    refuses_naval_targeting_cells: bool,
    kratos: bool,
    phobos: bool,
    class: FirerClass,
    frame: i32,
    /// Every link to the target unset: [`Self::facts`] sets them.
    firer: FirerFacts,
    firer_type: FirerTypeFacts,
    firer_status: crate::sim::entity_store::HotStatus,
    /// The transport the firer rides, when it resolves.
    transport: Option<u64>,
    drain_target: Option<u64>,
    locomotor_target: Option<u64>,
    /// The warp target, when a temporal link is held.
    temporal_target: Option<Option<u64>>,
}

impl FirerPart {
    /// The facts against `target`, with the target's half.
    #[inline]
    fn facts(
        &self,
        target: Option<TargetKind>,
        weapon_index: i32,
        target_facts: TargetFacts,
        target_type: TargetTypeFacts,
    ) -> FireFacts {
        let target_id = match target {
            Some(TargetKind::Entity(id)) => Some(id),
            _ => None,
        };
        let link = |to: Option<u64>| match to {
            None => Link::None,
            Some(id) if Some(id) == target_id => Link::Target,
            Some(_) => Link::Other,
        };
        let mut firer = self.firer;
        if self.transport.is_some() && self.transport == target_id {
            firer.transporter = Transporter::Target;
        }
        firer.drain_target = link(self.drain_target);
        firer.locomotor_target = link(self.locomotor_target);
        firer.temporal = self.temporal_target.map(link);
        FireFacts {
            ares: self.ares,
            refuses_shore_trees: self.refuses_shore_trees,
            refuses_naval_targeting_cells: self.refuses_naval_targeting_cells,
            refuses_crashing: self.refuses_crashing,
            kratos: self.kratos,
            phobos: self.phobos,
            class: self.class,
            frame: self.frame,
            weapon_index,
            firer,
            firer_type: self.firer_type,
            target: target_facts,
            target_type,
        }
    }
}

/// A subject's target object and its type ([`FireSubject::resolve_target`]).
#[derive(Clone, Copy)]
struct ResolvedTarget<'a> {
    entity: Option<&'a GameEntity>,
    status: crate::sim::entity_store::HotStatus,
    health: super::Health,
    mission: crate::sim::mission::MissionCom,
    obj: Option<&'a ObjectType>,
    terrain: Option<&'a TerrainObjectState>,
}

impl<'a> FireSubject<'a> {
    /// GetFireError for this subject.
    pub fn fire_error(&self, check_range: bool) -> FireError {
        self.fire_error_with(&self.firer_part(), check_range)
    }

    /// GetFireError when the caller already holds the firer's [`EntitySlot`],
    /// pre-resolved entity target, and/or preselected weapon `(index, weapon,
    /// warhead)` from `select_weapon_against`, avoiding repeat id/type lookups.
    #[inline]
    pub(crate) fn fire_error_with_resolved_hints(
        &self,
        firer_slot: Option<crate::sim::entity_store::EntitySlot>,
        target_entity: Option<(
            &'a GameEntity,
            crate::sim::entity_store::HotCore,
            crate::sim::mission::MissionCom,
            Option<&'a ObjectType>,
        )>,
        preselected: Option<(i32, &'a WeaponType, Option<&'a WarheadType>)>,
        check_range: bool,
    ) -> FireError {
        let resolved = target_entity.map(|(entity, core, mission, obj)| {
            debug_assert_eq!(
                self.target,
                Some(TargetKind::Entity(entity.stable_id())),
                "resolved entity target disagrees with FireSubject::target"
            );
            ResolvedTarget {
                entity: Some(entity),
                status: core.status(),
                health: core.health(),
                mission,
                terrain: None,
                obj,
            }
        });
        let firer = self.firer_part_with_slot(firer_slot);
        let mut query = WorldQuery::new_with_hints(
            self,
            Some(firer.firer_status),
            Some(crate::sim::mission::MissionId::from_raw(
                firer.firer.effective_mission,
            )),
            resolved,
            preselected,
            None,
        );
        let facts = self.facts(&firer, query.target);
        super::fire_error::get_fire_error(&facts, &mut query, check_range)
    }

    /// [`Self::fire_error_with`] when the caller already resolved the entity
    /// target reference (avoiding a hash lookup in `entities.get`) and
    /// optionally preselected the weapon `(index, weapon, warhead)` and/or
    /// reusable per-scanner [`ProbeWeaponCache`].
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub(crate) fn fire_error_with_entity_target(
        &self,
        firer: &FirerPart,
        target_entity: &'a GameEntity,
        target_core: crate::sim::entity_store::HotCore,
        target_mission: crate::sim::mission::MissionCom,
        target_obj: Option<&'a ObjectType>,
        preselected: Option<(i32, &'a WeaponType, Option<&'a WarheadType>)>,
        probe_weapons: Option<&mut ProbeWeaponCache>,
        check_range: bool,
    ) -> FireError {
        debug_assert!(
            !live_read_check_enabled() || *firer == self.firer_part(),
            "the firer part of {} went stale",
            self.firer.stable_id()
        );
        debug_assert_eq!(
            self.target,
            Some(TargetKind::Entity(target_entity.stable_id())),
            "resolved entity target disagrees with FireSubject::target"
        );
        debug_assert!(
            target_obj.map(std::ptr::from_ref)
                == self
                    .interner
                    .object_type(target_entity.type_ref(), self.rules)
                    .map(std::ptr::from_ref),
            "resolved target ObjectType disagrees with target entity type_ref"
        );
        let resolved = ResolvedTarget {
            entity: Some(target_entity),
            status: target_core.status(),
            health: target_core.health(),
            mission: target_mission,
            terrain: None,
            obj: target_obj,
        };
        let mut query = WorldQuery::new_with_hints(
            self,
            Some(firer.firer_status),
            Some(crate::sim::mission::MissionId::from_raw(
                firer.firer.effective_mission,
            )),
            Some(resolved),
            preselected,
            probe_weapons,
        );
        let facts = self.facts(firer, query.target);
        super::fire_error::get_fire_error(&facts, &mut query, check_range)
    }

    /// [`Self::fire_error`] with the firer's half of the facts already read
    /// ([`Self::firer_part`]): a target scan reads it once for all its
    /// candidates, since nothing a scan does changes the firer.
    pub(crate) fn fire_error_with(&self, firer: &FirerPart, check_range: bool) -> FireError {
        debug_assert!(
            !live_read_check_enabled() || *firer == self.firer_part(),
            "the firer part of {} went stale",
            self.firer.stable_id()
        );
        let mut query = WorldQuery::new_with_hints(
            self,
            Some(firer.firer_status),
            Some(crate::sim::mission::MissionId::from_raw(
                firer.firer.effective_mission,
            )),
            None,
            None,
            None,
        );
        let facts = self.facts(firer, query.target);
        super::fire_error::get_fire_error(&facts, &mut query, check_range)
    }

    /// `CanFireAt @ 0x006F77B0`: InRange (vt+0x3A8) with the subject's weapon.
    pub(crate) fn in_range(&self) -> bool {
        WorldQuery::new(self).in_range()
    }

    /// `GetWeaponDamageValue(-1) @ 0x006F3970` through this subject's
    /// GetWeapon, so an occupied building reads its occupant's weapon; the
    /// firer's half of the facts read already, as for
    /// [`Self::fire_error_with`].
    pub(crate) fn weapon_damage_value_with(&self, firer: &FirerPart) -> i32 {
        debug_assert!(
            !live_read_check_enabled() || *firer == self.firer_part(),
            "the firer part of {} went stale",
            self.firer.stable_id()
        );
        let mut query = WorldQuery::new_with_hints(
            self,
            Some(firer.firer_status),
            Some(crate::sim::mission::MissionId::from_raw(
                firer.firer.effective_mission,
            )),
            None,
            None,
            None,
        );
        let facts = self.facts(firer, query.target);
        super::fire_error::weapon_value(&facts, &mut query)
    }

    /// The target object and its type, resolved once per question.
    fn resolve_target(&self) -> ResolvedTarget<'a> {
        let (entity, status, health, mission) = match self.target {
            Some(TargetKind::Entity(id)) => match self.entities.get_in_hot_slot(id) {
                Some((slot, entity)) => {
                    let core = self.entities.core_at(slot);
                    (
                        Some(entity),
                        core.status(),
                        core.health(),
                        self.entities.mission_at(slot),
                    )
                }
                None => (
                    None,
                    crate::sim::entity_store::HotStatus::default(),
                    super::Health::default(),
                    crate::sim::mission::MissionCom::default(),
                ),
            },
            _ => (
                None,
                crate::sim::entity_store::HotStatus::default(),
                super::Health::default(),
                crate::sim::mission::MissionCom::default(),
            ),
        };
        let terrain = match self.target {
            Some(TargetKind::Entity(id)) if entity.is_none() => {
                self.terrain_objects.objects().get(&id)
            }
            _ => None,
        };
        ResolvedTarget {
            entity,
            status,
            health,
            mission,
            terrain,
            obj: entity.and_then(|target| self.interner.object_type(target.type_ref(), self.rules)),
        }
    }

    fn terrain(&self) -> Option<&ResolvedTerrainGrid> {
        self.terrain
    }

    fn frame(&self) -> u32 {
        self.session.binary_frame()
    }

    fn speed_rules(&self) -> crate::sim::movement::SpeedRules<'_> {
        crate::sim::movement::SpeedRules::new(self.rules, self.interner, self.houses)
    }

    /// GetWeapon (vt+0x3F8) at an index ([`combat_weapon::get_weapon`]): an
    /// occupied building's firing occupant's weapon for every slot, else the
    /// rank-selected slot.
    pub(crate) fn weapon_at(&self, index: i32) -> Option<&'a WeaponType> {
        combat_weapon::get_weapon_against(
            self.firer,
            self.obj,
            index,
            self.entities,
            self.rules,
            self.interner,
            self.target,
        )
    }

    /// Target-independent portion of [`WeaponFacts`] (with `armor_rejects_fire`
    /// left `false`), used to populate [`ProbeWeaponCache`] once per scanner.
    #[inline]
    fn weapon_facts_base(
        &self,
        weapon: &WeaponType,
        preselected_warhead: Option<&WarheadType>,
    ) -> WeaponFacts {
        #[cfg(debug_assertions)]
        if let Some(wh) = preselected_warhead {
            debug_assert!(
                !live_read_check_enabled()
                    || self
                        .rules
                        .weapon_warhead(weapon)
                        .is_some_and(|w| std::ptr::eq(w, wh)),
                "preselected warhead disagrees with RuleSet::weapon_warhead"
            );
        }
        let warhead = preselected_warhead.or_else(|| self.rules.weapon_warhead(weapon));
        let projectile = self.rules.weapon_projectile(weapon);
        // Kratos `NoMoneyNoTalkState` supplies the weapon's `NoMoneyNoTalk`
        // when the weapon itself leaves the key at 0 (`CanFireCheck.cpp:15..18`).
        let ae_no_money = if self.rules.kratos() {
            self.firer.kratos_ae_stats().no_money_no_talk
        } else {
            0
        };
        let no_money_no_talk = if weapon.no_money_no_talk != 0 {
            weapon.no_money_no_talk
        } else {
            ae_no_money
        };
        WeaponFacts {
            damage: weapon.damage,
            ambient_damage: weapon.ambient_damage,
            burst: weapon.burst,
            range: weapon.range_leptons,
            use_fire_particles: weapon.use_fire_particles,
            use_spark_particles: weapon.use_spark_particles,
            omni_fire: weapon.omni_fire,
            is_railgun: weapon.is_railgun,
            is_sonic: weapon.is_sonic,
            spawner: weapon.spawner,
            decloak_to_fire: weapon.decloak_to_fire,
            fire_while_moving: weapon.fire_while_moving,
            drain_weapon: weapon.drain_weapon,
            fire_in_transport: weapon.fire_in_transport,
            area_fire: weapon.area_fire,
            is_mag_beam: weapon.is_mag_beam,
            no_money_no_talk,
            dont_need_money: weapon.dont_need_money,
            warhead: warhead.map(|warhead| WarheadFacts {
                mind_control: warhead.mind_control,
                ivan_bomb: warhead.ivan_bomb,
                parasite: warhead.parasite,
                temporal: warhead.temporal,
                is_locomotor: warhead.is_locomotor,
                psychedelic: warhead.psychedelic,
                bomb_disarm: warhead.bomb_disarm,
                airstrike: warhead.airstrike,
                airstrike_targets: warhead.airstrike_targets,
                armor_rejects_fire: false,
            }),
            // A weapon naming no projectile section reads the reader's
            // defaults (AA=no, AG=yes), as weapon selection does; retail
            // weapons always name one.
            projectile: projectile.map_or(
                ProjectileFacts {
                    aa: false,
                    ag: true,
                    rot: 0,
                    aa_only: false,
                },
                |projectile| ProjectileFacts {
                    aa: projectile.aa,
                    ag: projectile.ag,
                    rot: projectile.rot,
                    aa_only: projectile.aa_only,
                },
            ),
        }
    }

    #[inline]
    fn weapon_facts(
        &self,
        weapon: &WeaponType,
        preselected_warhead: Option<&WarheadType>,
        target_obj: Option<&ObjectType>,
    ) -> WeaponFacts {
        let mut facts = self.weapon_facts_base(weapon, preselected_warhead);
        if let (Some(wh_facts), Some(target_obj)) = (&mut facts.warhead, target_obj)
            && let Some(warhead) = preselected_warhead.or_else(|| self.rules.weapon_warhead(weapon))
        {
            wh_facts.armor_rejects_fire = !warhead.interaction(target_obj.armor_id()).can_fire();
        }
        facts
    }

    /// The firer's half of the facts, which reads nothing of the target: the
    /// links GetFireError compares with the target keep their ids.
    pub(crate) fn firer_part(&self) -> FirerPart {
        self.firer_part_with_slot(None)
    }

    pub(crate) fn firer_part_with_slot(
        &self,
        firer_slot_hint: Option<crate::sim::entity_store::EntitySlot>,
    ) -> FirerPart {
        let firer = self.firer;
        let obj = self.obj;
        let frame = self.frame();
        let class = match firer.category() {
            EntityCategory::Unit => FirerClass::Unit,
            EntityCategory::Infantry => FirerClass::Infantry,
            EntityCategory::Aircraft => FirerClass::Aircraft,
            EntityCategory::Structure => FirerClass::Building,
        };
        let has_attachments = firer.has_attachments();
        let transport = if has_attachments {
            firer
                .passenger_role()
                .transporter()
                .and_then(|id| self.entities.get(id))
        } else {
            None
        };
        // Only the Phobos and Ares transport checks below read the
        // transport's type: look it up once for both.
        let transport_type = transport
            .filter(|_| self.rules.phobos() || self.rules.ares())
            .and_then(|transport| self.interner.object_type(transport.type_ref(), self.rules));
        // Fast path: ordinary entities carry default values in every
        // `Box<Seldom>` fire-error field, avoiding heap-pointer dereferences.
        let (
            tethered,
            radio_link,
            enslaved,
            weapons_disabled,
            module_weapons_disabled,
            live_particles,
            ammo,
            current_weapon,
        ) = if firer.seldom_fire_fields_all_default() {
            (
                false,
                None,
                false,
                false,
                false,
                super::rof::LiveParticles {
                    spark: false,
                    fire: false,
                    railgun: false,
                },
                -1,
                0,
            )
        } else {
            let tethered = firer.is_tethered();
            let radio_link = if tethered {
                firer
                    .seldom
                    .radio_contacts
                    .slot(0)
                    .and_then(|id| self.entities.get(id))
            } else {
                None
            };
            (
                tethered,
                radio_link,
                firer.is_enslaved(),
                self.rules.ares() && firer.ares_weapons_disabled(frame as i32),
                firer.module_weapons_disabled() || firer.phobos_disable_weapons(),
                firer.live_particles(),
                firer.ammo_current(),
                firer.current_weapon_number(),
            )
        };
        let firer_slot = self
            .entities
            .resolve_slot(firer_slot_hint, firer.stable_id())
            .expect("firer is stored");
        let firer_core = self.entities.core_at(firer_slot);
        let firer_aux = self.entities.aux_at(firer_slot);
        let firer_mission = self.entities.mission_at(firer_slot);
        let body_facing_now = firer_core.body_facing().current(frame);
        let firer_status = firer_core.status();
        let (
            emp_remaining,
            berserk,
            falling,
            sinking,
            in_open_transport,
            transporter,
            transporter_weapons_disabled,
            transporter_gunner_open_topped,
            transporter_cloaked,
            cloak_state,
            paralyzed,
            spawns,
            magnetron_lifted,
            locomotor_target,
            temporal_target,
        ) = if has_attachments {
            let lift = firer.lift();
            let temporal = firer.temporal();
            (
                firer.emp_remaining(),
                firer.berserk().is_active(),
                firer.is_falling_down(),
                firer.sinking().is_active(),
                firer.passenger_role().in_open_transport(),
                match transport {
                    None => Transporter::None,
                    Some(transport) if self.entities.is_warped_out(transport.stable_id()) => {
                        Transporter::WarpedOut
                    }
                    Some(transport) if transport.passenger_role().transporter().is_some() => {
                        Transporter::Nested
                    }
                    Some(_) => Transporter::Plain,
                },
                self.rules.phobos()
                    && transport.is_some_and(|transport| {
                        let check = transport_type
                            .and_then(|object| object.open_topped_check_transport_disable_weapons())
                            .unwrap_or_else(|| {
                                self.rules
                                    .attach_effect_globals()
                                    .open_topped_check_transport_disable_weapons
                            });
                        check
                            && (transport.module_weapons_disabled()
                                || transport.phobos_disable_weapons()
                                || (self.rules.ares()
                                    && transport.ares_weapons_disabled(frame as i32)))
                    }),
                self.rules.ares()
                    && transport_type.is_some_and(|object| object.gunner && object.open_topped),
                self.rules.ares()
                    && transport.is_some_and(|transport| {
                        transport.cloak().is_some_and(|cloak| cloak.state() != 0)
                    }),
                firer.cloak().map_or(0, |cloak| cloak.state()),
                firer.parasite().is_paralyzed(frame),
                firer.spawn_manager().map(|manager| SpawnCounts {
                    not_regenerating: manager.count_alive_spawns() as i32,
                    launched_missiles: manager.count_launched_missiles(
                        self.entities,
                        self.rules,
                        self.interner,
                    ) as i32,
                }),
                lift.swap_active(),
                lift.target(),
                temporal.has_link().then(|| temporal.warp_target()),
            )
        } else {
            (
                0,
                false,
                false,
                false,
                false,
                Transporter::None,
                false,
                false,
                false,
                0,
                false,
                None,
                false,
                None,
                None,
            )
        };
        let (draining_me, drain_target) = if firer.drain.is_stored() {
            (firer.drain.draining_me().is_some(), firer.drain.target())
        } else {
            (false, None)
        };
        let warping_in = firer.locomotor.as_ref().is_some_and(|loco| {
            loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Teleport
                || loco.is_overridden()
        }) && firer.is_warping_in();
        let deploying = class == FirerClass::Unit
            && firer
                .mission_leaf
                .as_unit()
                .is_some_and(|leaf| leaf.deploy_begin_active() != 0 || leaf.deploy_reverse_active() != 0);
        let delayed_fire_counter = if firer.building.is_stored() {
            firer.building.pending_building_fire.remaining_ticks()
        } else {
            0
        };
        let firer_facts = FirerFacts {
            enslaved,
            warped_out: firer_status.is_warped_out(),
            warping_in,
            robot_offline: firer_status.is_offline(),
            weapons_disabled,
            module_weapons_disabled,
            transporter_weapons_disabled,
            emp_remaining,
            death_frame_counter: firer_aux.unit_death_counter().get(),
            webbed: firer.infantry.is_some() && firer.is_webbed(frame as i32),
            on_bridge: firer_status.on_bridge(),
            // Computed lazily by `WorldQuery::bridge_parasite_z_gap` only when
            // `on_bridge != target.on_bridge && warhead.parasite`.
            z: 0,
            berserk,
            falling,
            crashing: firer.crash.is_crashing(),
            sinking,
            in_open_transport,
            // The transport being the target is filled by `FirerPart::facts`.
            transporter,
            transporter_gunner_open_topped,
            transporter_cloaked,
            // Computed lazily by `WorldQuery::firer_wave_live`.
            wave_live: false,
            fire_particles_live: live_particles.fire,
            spark_particles_live: live_particles.spark,
            railgun_particles_live: live_particles.railgun,
            rearming: firer_core.rearm_timer().remaining(frame as i32) != 0,
            ammo,
            firing_frame: firer_aux.unit_firing_counter().get(),
            cloak_state,
            current_weapon,
            draining_me,
            // `FirerPart::facts` links these to the target.
            drain_target: Link::None,
            locomotor_target: Link::None,
            temporal: None,
            // Computed lazily by `WorldQuery::firer_temporal_gunner_weapon`.
            temporal_gunner_weapon: false,
            // Computed lazily by `WorldQuery::firer_owner_is_human`.
            owner_is_human: false,
            paralyzed,
            spawns,
            primary_facing: body_facing_now,
            secondary_facing: firer
                .barrel_facing
                .map_or(body_facing_now, |facing| facing.current(frame)),
            magnetron_lifted,
            navcom: firer.navigation.nav_com().is_some(),
            moving_faster_than_tenth: firer.foot_speed.above_tenth(),
            deploying,
            tethered,
            radio_link: match radio_link {
                None => RadioLink::None,
                Some(contact) if contact.category() == EntityCategory::Structure => {
                    RadioLink::Building
                }
                Some(_) => RadioLink::Other,
            },
            turret_rotation_latch: firer_core.turret_rotation_latch().is_set(),
            sequence: firer
                .mission_leaf
                .as_infantry()
                .map_or(-1, |leaf| leaf.doing()),
            effective_mission: firer_mission.effective().raw(),
            delayed_fire_counter,
            building_has_turret: class == FirerClass::Building
                && firer
                    .building_upgrades()
                    .has_turret(obj, self.rules, self.interner),
            // Computed lazily by `WorldQuery::firer_prism_breaks_support`.
            prism_breaks_support: false,
            ..FirerFacts::default()
        };
        let firer_type = FirerTypeFacts {
            natural: obj.natural,
            pushy: obj.pushy,
            naval_targeting: obj.naval_targeting,
            land_targeting: obj.land_targeting,
            mobile_fire: obj.mobile_fire,
            turret_count: obj.turret_count,
            turret: obj.has_turret,
            is_gattling: obj.is_gattling,
            hunter_seeker: obj.hunter_seeker,
            balloon_hover: obj.balloon_hover,
            jumpjet: obj.jumpjet,
            organic: obj.organic,
            jumpjet_turn: obj.jumpjet_turn,
            no_turret_track_target: self.rules.no_turret_track_target_for(obj),
            fixed_vehicle: self.rules.fixed_vehicle_for(obj),
            can_be_occupied: obj.can_be_occupied,
            can_occupy_fire: obj.occupants_fire(),
            emp_pulse_cannon: obj.emp_pulse_cannon,
            turret_anim_is_voxel: obj.turret_anim_is_voxel,
            ..FirerTypeFacts::default()
        };
        FirerPart {
            ares: self.rules.ares(),
            refuses_shore_trees: self.rules.refuses_shore_trees_to_submerged(),
            refuses_naval_targeting_cells: self.rules.refuses_naval_targeting_on_water(),
            refuses_crashing: self.rules.refuses_crashing_techno(),
            kratos: self.rules.kratos(),
            phobos: self.rules.phobos(),
            class,
            frame: frame as i32,
            firer: firer_facts,
            firer_type,
            firer_status,
            transport: transport.map(GameEntity::stable_id),
            drain_target,
            locomotor_target,
            temporal_target,
        }
    }

    /// This subject's facts, both halves read now.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn whole_facts(&self) -> FireFacts {
        self.facts(&self.firer_part(), self.resolve_target())
    }

    /// GetFireError's facts: the firer's half and the resolved target's.
    #[inline]
    fn facts(&self, firer: &FirerPart, resolved: ResolvedTarget<'_>) -> FireFacts {
        let frame = self.frame();
        let (target, target_type) = match self.target {
            None => (TargetFacts::default(), TargetTypeFacts::default()),
            Some(TargetKind::Cell(..)) => (
                TargetFacts {
                    kind: FireTargetKind::Cell,
                    land_type: self
                        .terrain()
                        .zip(self.cell_target_identity())
                        .map_or(0, |(terrain, cell)| {
                            NativeCellQuery::canonical(terrain).land_type(cell)
                        }),
                    ..TargetFacts::default()
                },
                TargetTypeFacts::default(),
            ),
            Some(TargetKind::Entity(_)) => match (resolved.entity, resolved.obj) {
                (Some(entity), Some(target_obj)) => {
                    let target_status = resolved.status;
                    let category = entity.category();
                    let (sinking, iron_curtained, parasite_lock_until) = if entity.has_attachments()
                    {
                        (
                            entity.sinking().is_active(),
                            crate::sim::superweapon::invulnerability::is_invulnerable(
                                entity.invulnerability(),
                                frame,
                            ),
                            entity.parasite().launch_lock() as i32,
                        )
                    } else {
                        (false, false, 0)
                    };
                    let chrono_warp_latch = entity.locomotor.as_ref().is_some_and(|loco| {
                        loco.active_kind()
                            == crate::rules::locomotor_type::LocomotorKind::Teleport
                            || loco.is_overridden()
                    }) && entity.chrono_warp_latch();
                    let deploying = category == EntityCategory::Unit
                        && entity.mission_leaf.as_unit().is_some_and(|leaf| {
                            leaf.deploy_begin_active() != 0 || leaf.deploy_reverse_active() != 0
                        });
                    (
                        TargetFacts {
                            kind: match category {
                                EntityCategory::Unit => FireTargetKind::Unit,
                                EntityCategory::Infantry => FireTargetKind::Infantry,
                                EntityCategory::Aircraft => FireTargetKind::Aircraft,
                                EntityCategory::Structure => FireTargetKind::Building,
                            },
                            // Computed lazily by `WorldQuery::target_bomb` and
                            // `WorldQuery::target_bomb_fixed` (only for IvanBomb /
                            // BombDisarm warheads).
                            bomb: false,
                            bomb_fixed: false,
                            in_limbo: target_status.in_limbo(),
                            crashing: entity.crash.is_crashing(),
                            sinking,
                            on_bridge: target_status.on_bridge(),
                            // Computed lazily by `WorldQuery::bridge_parasite_z_gap`.
                            z: 0,
                            mission: resolved.mission.current().raw(),
                            iron_curtained,
                            draining_me: entity.drain.is_stored()
                                && entity.drain.draining_me().is_some(),
                            warped_out: target_status.is_warped_out(),
                            chrono_warp_latch,
                            bunkered: entity.bunker.is_stored()
                                && entity.bunker.link().installed_in().is_some(),
                            // Computed lazily by `WorldQuery::target_tethered`
                            // (only for `balloon_hover` targets).
                            tethered: false,
                            health: resolved.health,
                            parasite_lock_until,
                            deploying,
                            ..TargetFacts::default()
                        },
                        TargetTypeFacts {
                            strength: target_obj.strength,
                            drainable: target_obj.drainable,
                            berserk_friendly: target_obj.berserk_friendly,
                            unnatural: target_obj.unnatural,
                            // Computed lazily by `WorldQuery::target_immune_to_psionics`
                            // (only for `Psychedelic=` warheads).
                            immune_to_psionics: false,
                            spawned: target_obj.spawned,
                            balloon_hover: target_obj.balloon_hover,
                            jumpjet: target_obj.jumpjet,
                            organic: target_obj.organic,
                            is_simple_deployer: target_obj.is_simple_deployer,
                            non_vehicle: target_obj.non_vehicle,
                            is_1x1_with_undeploy: category == EntityCategory::Structure
                                && target_obj.is_1x1_with_undeploy(),
                            allow_airstrike: target_obj.allow_airstrike,
                            can_c4: target_obj.can_c4,
                        },
                    )
                }
                // GetFireError6FC177 preserves the original Object receiver
                // but derives EBP only from Techno bit0. Terrain enters the
                // common coordinate/range path and skips Techno-only facts.
                _ if resolved.terrain.is_some() => {
                    let terrain = resolved.terrain.unwrap();
                    (
                        TargetFacts {
                            kind: FireTargetKind::Object,
                            in_limbo: !terrain.is_live(),
                            z: terrain.world_coord().z,
                            health: super::Health::new(terrain.health()),
                            ..TargetFacts::default()
                        },
                        TargetTypeFacts::default(),
                    )
                }
                _ => (TargetFacts::default(), TargetTypeFacts::default()),
            },
        };
        firer.facts(self.target, self.weapon_index, target, target_type)
    }

    /// Native receives an already resolved Cell pointer. TargetKind stores the
    /// coordinate used to resolve it; recover allocation identity without an
    /// extra lookup before GetFireError's first native map query at 0x006FC197.
    fn cell_target_identity(&self) -> Option<NativeCellIdentity> {
        self.target?.cell_identity(self.terrain()?)
    }
}

/// A slot index, its GetWeapon and that weapon's facts, as [`WorldQuery::slot`]
/// keeps them.
type WeaponSlot<'a> = (i32, Option<&'a WeaponType>, Option<WeaponFacts>);

/// The owners' answers, asked by [`super::fire_error::get_fire_error`].
///
/// A question asks some answers more than once, and nothing it does changes
/// them, so it keeps them (VERA-only cost): each weapon slot's, and the
/// flight heights and cells of the firer and the target that read only real
/// cells. A lookup that met the shared Dummy is made again each time, so its
/// stamps keep their order.
struct WorldQuery<'s, 'a> {
    subject: &'s FireSubject<'a>,
    firer_status: crate::sim::entity_store::HotStatus,
    firer_effective_mission: crate::sim::mission::MissionId,
    cells: Option<NativeCellQuery<'s>>,
    /// EDI at 0x006FC19C, retained until the sensor call at 0x006FC26F. A later
    /// lookup may stamp this same Dummy; never resolve the target again.
    target_center_cell: Option<NativeCellIdentity>,
    /// The subject's target, resolved once for all the questions.
    target: ResolvedTarget<'a>,
    /// The flight heights, and what InRange reads of the firer and target.
    range: in_range::RangeMemo,
    /// Pre-selected weapon `(slot, WeaponType, Option<WarheadType>)` hint from
    /// the caller, resolved into `WeaponFacts` lazily only when `GetFireError`
    /// queries that slot.
    preselected: Option<(i32, &'a WeaponType, Option<&'a WarheadType>)>,
    /// Reusable per-scanner weapon-slot cache supplied by `greatest_threat`.
    probe_weapons: Option<&'s mut ProbeWeaponCache>,
    /// Per-target cached `WeaponFacts` when probing through `probe_weapons`,
    /// avoiding a repeat warhead armor lookup on the class suffix's second
    /// `query.weapon(facts.weapon_index)` call.
    probe_weapon_facts: Option<(i32, Option<WeaponFacts>)>,
    /// GetWeapon of each slot asked, with its facts ([`Self::slot`]).
    weapons: [Option<WeaponSlot<'a>>; 2],
    /// [`FireQuery::target_cell`] and [`FireQuery::firer_cell`], when kept.
    target_cell: Option<Option<CellFacts>>,
    firer_cell: Option<FirerCell>,
}

impl<'s, 'a> WorldQuery<'s, 'a> {
    fn new(subject: &'s FireSubject<'a>) -> Self {
        Self::new_with_hints(subject, None, None, None, None, None)
    }

    fn new_with_hints(
        subject: &'s FireSubject<'a>,
        firer_status: Option<crate::sim::entity_store::HotStatus>,
        firer_effective_mission: Option<crate::sim::mission::MissionId>,
        resolved_target: Option<ResolvedTarget<'a>>,
        preselected: Option<(i32, &'a WeaponType, Option<&'a WarheadType>)>,
        probe_weapons: Option<&'s mut ProbeWeaponCache>,
    ) -> Self {
        let target = resolved_target.unwrap_or_else(|| subject.resolve_target());
        #[cfg(debug_assertions)]
        if let Some((index, weapon, _)) = preselected {
            debug_assert!(
                !live_read_check_enabled()
                    || subject
                        .weapon_at(index)
                        .is_some_and(|w| std::ptr::eq(w, weapon)),
                "preselected weapon disagrees with FireSubject::weapon_at({index})"
            );
        }
        let (firer_status, firer_effective_mission) = match (firer_status, firer_effective_mission)
        {
            (Some(status), Some(mission)) => (status, mission),
            (status, mission) => {
                let slot = subject.entities.slot_of(subject.firer.stable_id());
                (
                    status.unwrap_or_else(|| {
                        slot.map_or_else(Default::default, |s| subject.entities.status_at(s))
                    }),
                    mission.unwrap_or_else(|| {
                        slot.map_or(crate::sim::mission::MissionId::NONE, |s| {
                            subject.entities.mission_at(s).effective()
                        })
                    }),
                )
            }
        };
        Self {
            subject,
            firer_status,
            firer_effective_mission,
            cells: subject.terrain().map(NativeCellQuery::canonical),
            target_center_cell: None,
            target,
            range: in_range::RangeMemo::default(),
            preselected,
            probe_weapons,
            probe_weapon_facts: None,
            weapons: [None; 2],
            target_cell: None,
            firer_cell: None,
        }
    }

    /// Resolve and cache target-independent facts for slot `0` or `1` in
    /// `probe_weapons` when a per-scanner cache is attached. Returns a borrowed
    /// reference to avoid copying the cached slot struct on each query.
    #[inline]
    fn cached_probe_slot(&mut self, index: i32) -> Option<Option<&CachedWeaponSlot>> {
        let slot_idx = usize::try_from(index).ok().filter(|&i| i < 2)?;
        let cache = self.probe_weapons.as_deref_mut()?;
        if cache.slots[slot_idx].is_none() {
            let subject = self.subject;
            let (weapon, warhead) = match self.preselected {
                Some((hint_index, hint_weapon, hint_warhead)) if hint_index == index => {
                    (Some(hint_weapon), hint_warhead)
                }
                _ => (subject.weapon_at(index), None),
            };
            let entry = weapon.map(|weapon| CachedWeaponSlot {
                base_facts: subject.weapon_facts_base(weapon, warhead),
                warhead_handle: subject.rules.weapon_warhead_handle(weapon),
                damage_value: weapon.damage.wrapping_add(weapon.ambient_damage),
                ammo_cost: weapon.ammo_cost(),
                has_attach_effect_gates: weapon.has_attach_effect_gates(),
            });
            cache.slots[slot_idx] = Some(entry);
        }
        Some(cache.slots[slot_idx].as_ref().unwrap().as_ref())
    }

    /// GetWeapon of `index` ([`FireSubject::weapon_at`]) and its facts
    /// against the target, read once per question.
    #[inline]
    fn slot(&mut self, index: i32) -> (Option<&'a WeaponType>, Option<WeaponFacts>) {
        if let Some((slot, weapon, facts)) = self.weapons[0]
            && slot == index
        {
            return (weapon, facts);
        }
        if let Some((slot, weapon, facts)) = self.weapons[1]
            && slot == index
        {
            return (weapon, facts);
        }
        let subject = self.subject;
        let (weapon, warhead) = match self.preselected {
            Some((hint_index, hint_weapon, hint_warhead)) if hint_index == index => {
                (Some(hint_weapon), hint_warhead)
            }
            _ => (subject.weapon_at(index), None),
        };
        let facts = weapon.map(|weapon| subject.weapon_facts(weapon, warhead, self.target.obj));
        if self.weapons[0].is_none() {
            self.weapons[0] = Some((index, weapon, facts));
        } else if self.weapons[1].is_none() {
            self.weapons[1] = Some((index, weapon, facts));
        }
        (weapon, facts)
    }

    #[inline]
    fn slot_weapon_only(&mut self, index: i32) -> Option<&'a WeaponType> {
        if let Some((hint_index, hint_weapon, _)) = self.preselected
            && hint_index == index
        {
            return Some(hint_weapon);
        }
        if let Some((slot, weapon, _)) = self.weapons[0]
            && slot == index
        {
            return weapon;
        }
        if let Some((slot, weapon, _)) = self.weapons[1]
            && slot == index
        {
            return weapon;
        }
        self.subject.weapon_at(index)
    }

    /// The target's coordinates in leptons (a building's foundation center),
    /// from the target resolved once ([`super::resolve_target_coords`]).
    fn target_point(
        &self,
    ) -> Option<(
        u16,
        u16,
        crate::util::fixed_math::SimFixed,
        crate::util::fixed_math::SimFixed,
    )> {
        super::resolved_target_coords(
            self.subject.target?,
            self.target.entity,
            self.target.terrain,
            self.subject.terrain,
        )
    }
}

impl FireQuery for WorldQuery<'_, '_> {
    #[inline]
    fn retain_target_center_cell(&mut self) {
        let Some(cells) = self.cells.as_ref() else {
            return;
        };
        let xy = match self.subject.target {
            Some(TargetKind::Entity(_)) => {
                if let Some(target) = self.target.entity {
                    let [x, y] = object_center_xy(target);
                    (x, y)
                } else if let Some(target) = self.target.terrain {
                    let point = target.world_coord();
                    (point.x, point.y)
                } else {
                    return;
                }
            }
            Some(TargetKind::Cell(..)) => {
                let Some(cell) = self.subject.cell_target_identity() else {
                    return;
                };
                // Cell 0x00486840 reads the receiver's *current* packed coordinate;
                // a retained Dummy is not the originally requested coordinate.
                let [x, y] = crate::sim::cell_kernel::native_cell_own_xy(cell, cells);
                (x, y)
            }
            None => return,
        };
        self.target_center_cell = Some(cells.lookup_world(xy.0, xy.1));
    }

    #[inline]
    fn weapon_ammo_cost(&mut self, index: i32) -> i32 {
        if let Some(entry) = self.cached_probe_slot(index) {
            return entry.map_or(1, |cached| cached.ammo_cost);
        }
        self.slot_weapon_only(index)
            .map_or(1, WeaponType::ammo_cost)
    }

    #[inline]
    fn weapon(&mut self, index: i32) -> Option<WeaponFacts> {
        if let Some((cached_index, cached_facts)) = self.probe_weapon_facts
            && cached_index == index
        {
            return cached_facts;
        }
        if let Some(entry) = self.cached_probe_slot(index) {
            let Some(cached) = entry else {
                self.probe_weapon_facts = Some((index, None));
                return None;
            };
            let mut facts = cached.base_facts;
            let warhead_handle = cached.warhead_handle;
            if let (Some(wh_facts), Some(target_obj)) = (&mut facts.warhead, self.target.obj) {
                let warhead = match warhead_handle {
                    Some(handle) => Some(self.subject.rules.warhead_by_handle(handle)),
                    None => match self.preselected {
                        Some((hi, _, Some(wh))) if hi == index => Some(wh),
                        _ => self
                            .slot_weapon_only(index)
                            .and_then(|w| self.subject.rules.weapon_warhead(w)),
                    },
                };
                wh_facts.armor_rejects_fire =
                    warhead.is_some_and(|w| !w.interaction(target_obj.armor_id()).can_fire());
            }
            debug_assert!(
                !live_read_check_enabled()
                    || Some(facts)
                        == self
                            .subject
                            .weapon_at(index)
                            .map(|w| self.subject.weapon_facts(w, None, self.target.obj)),
                "ProbeWeaponCache disagreed with live weapon_facts for slot {index}"
            );
            self.probe_weapon_facts = Some((index, Some(facts)));
            return Some(facts);
        }
        self.slot(index).1
    }

    /// Phobos `TechnoClass_CanFire` (`0x6FC339`): the cell arm gates the firer
    /// with `AttachEffect.CheckOnFirer`, and the techno arm asks the target's
    /// (or, with the same key, the firer's) effects.
    #[inline]
    fn attach_effect_gate(&mut self, weapon_index: i32) -> bool {
        if let Some(entry) = self.cached_probe_slot(weapon_index)
            && entry.is_none_or(|cached| !cached.has_attach_effect_gates)
        {
            return true;
        }
        let Some(weapon) = self.slot_weapon_only(weapon_index) else {
            return true;
        };
        let subject = self.subject;
        if !weapon.has_attach_effect_gates() {
            return true;
        }
        let firer = Some(subject.firer);
        if weapon.attach_effect_check_on_firer
            && !weapon_attach_effects_allow(
                subject.interner,
                subject.alliances,
                subject.houses,
                weapon,
                Some(subject.firer),
                firer,
                subject.rules,
            )
        {
            return false;
        }
        if let Some(target) = self.target.entity
            && !weapon_attach_effects_allow(
                subject.interner,
                subject.alliances,
                subject.houses,
                weapon,
                Some(target),
                firer,
                subject.rules,
            )
        {
            return false;
        }
        true
    }

    #[inline]
    fn kratos_target_refuses_fire(&mut self, weapon_index: i32) -> bool {
        let Some(target) = self.target.entity else {
            return false;
        };
        let Some(immune) = target.kratos_ae_stats().immune.as_ref() else {
            return false;
        };
        if !immune.enabled() {
            return false;
        }
        let Some(weapon) = self.slot_weapon_only(weapon_index) else {
            return false;
        };
        let warhead = self
            .preselected
            .and_then(|(index, _, warhead)| (index == weapon_index).then_some(warhead).flatten())
            .or_else(|| self.subject.rules.weapon_warhead(weapon));
        let Some(warhead) = warhead else {
            return false;
        };
        immune.blocks_fire(&warhead.id, warhead.temporal, warhead.is_locomotor)
    }

    fn in_range(&mut self) -> bool {
        let subject = self.subject;
        let Some(target) = subject.target else {
            return false;
        };
        let Some(weapon) = self.slot_weapon_only(subject.weapon_index) else {
            return false;
        };
        if self.target_point().is_none() {
            return false;
        }
        let firer = subject.firer;
        match subject.terrain() {
            // GetFireError6FCCEE calls InRange with its original target. A Cell
            // retains its Cell+48/+50 geometry through the existing range
            // owner; it must not acquire Techno low-flying source semantics.
            Some(terrain) if matches!(target, TargetKind::Cell(..)) => {
                let Some(cell) = subject.cell_target_identity() else {
                    return false;
                };
                in_range::cell_target_in_range(
                    firer,
                    cell,
                    weapon,
                    subject.rules,
                    subject.interner,
                    terrain,
                    &line_of_fire::LineOfFireInputs {
                        overlay_grid: subject.overlays,
                        overlay_registry: Some(subject.rules.overlay_registry()),
                        alliances: subject.fog.map(|fog| fog.alliances),
                        buildings: Some(line_of_fire::CellBuildings::of(
                            subject.occupancy,
                            subject.entities,
                        )),
                    },
                    Some(subject.entities),
                )
                .unwrap_or(false)
            }
            // `fire_source_coords` and `compute_in_range` with the target
            // resolved once.
            Some(_) => {
                let Some(cells) = self.cells.as_ref() else {
                    return false;
                };
                let target = match (self.target.entity, self.target.terrain) {
                    (Some(entity), _) => in_range::RangeTarget::Techno(entity, self.target.status),
                    (None, Some(terrain)) => in_range::RangeTarget::Terrain(terrain),
                    (None, None) => in_range::RangeTarget::Missing,
                };
                let range = &mut self.range;
                in_range::fire_source_for_target(
                    firer,
                    self.firer_status,
                    target,
                    weapon,
                    cells,
                    (subject.rules, subject.interner),
                    range,
                )
                .is_some_and(|source| {
                    in_range::compute_range_target(
                        firer,
                        self.firer_status,
                        source,
                        target,
                        weapon,
                        subject.rules,
                        subject.interner,
                        cells,
                        &line_of_fire::LineOfFireInputs {
                            overlay_grid: subject.overlays,
                            overlay_registry: Some(subject.rules.overlay_registry()),
                            alliances: subject.fog.map(|fog| fog.alliances),
                            buildings: Some(line_of_fire::CellBuildings::of(
                                subject.occupancy,
                                subject.entities,
                            )),
                        },
                        Some(subject.entities),
                        range,
                    )
                })
            }
            None => {
                let target = match self.target.entity {
                    Some(entity) => in_range::MaplessTarget::Techno(entity),
                    None => match crate::sim::movement::ground_pose::target_get_coords(
                        target,
                        subject.entities,
                        subject.voxel_anims,
                        subject.terrain_objects,
                        None,
                    ) {
                        Some(point) => in_range::MaplessTarget::Point(point),
                        None => return false,
                    },
                };
                in_range::mapless_in_range(
                    firer,
                    target,
                    weapon,
                    subject.rules,
                    subject.interner,
                    Some(subject.entities),
                )
            }
        }
    }

    fn naval_selector(&mut self) -> i32 {
        let subject = self.subject;
        let facts = self
            .target
            .entity
            .zip(self.target.obj)
            .map(|(entity, obj)| {
                combat_weapon::techno_target_facts(
                    entity,
                    self.target.status,
                    obj,
                    subject.terrain(),
                    self.house_allied(subject.firer.owner(), entity.owner()),
                    subject.session.binary_frame() as i32,
                    subject.rules,
                    subject.interner,
                )
            })
            .or_else(|| {
                self.target
                    .terrain
                    .map(|_| combat_weapon::TargetFacts::Terrain)
            });
        combat_weapon::select_naval_targeting_weapon(subject.obj, facts.as_ref())
    }

    /// T17 calls the shared703860 owner with `(1, firerHouse)` at6FC25B.
    /// This explicit sensor query deliberately has no alliance/owned shortcut.
    #[inline]
    fn visual_state(&mut self) -> i32 {
        let subject = self.subject;
        let (Some(target), Some(obj)) = (self.target.entity, self.target.obj) else {
            return 0;
        };
        let invisible = obj.invisible
            || target.category() == EntityCategory::Structure && obj.invisible_in_game;
        // Fast path: an ordinary visible, non-cloaking, non-tunnel target always
        // reports VisualType 0 without querying fog sensors or reading Box<Seldom>.
        if !invisible
            && (!target.has_attachments()
                || target
                    .cloak()
                    .is_none_or(|c| c.state() == 0 && c.building_stage() == 0))
            && target.locomotor.as_ref().is_none_or(|loco| {
                loco.active_kind() != crate::rules::locomotor_type::LocomotorKind::Tunnel
            })
        {
            debug_assert!(
                !live_read_check_enabled()
                    || target.visual_character(
                        obj.cloaking_stages(subject.rules.general.cloaking_stages),
                        invisible,
                        shared_owned_by_current_house(subject.session, target),
                        crate::sim::cloak_disguise::VisualCharacterQuery::sensor(
                            true,
                            subject.fog.is_some_and(|fog| {
                                fog.has_sensor_for_house(
                                    subject.firer.owner(),
                                    target.position.rx(),
                                    target.position.ry(),
                                )
                            }),
                            false,
                        ),
                    ) == 0,
                "visual_state fast path disagreed with visual_character"
            );
            return 0;
        }
        let sensed = subject.fog.is_some_and(|fog| {
            fog.has_sensor_for_house(
                subject.firer.owner(),
                target.position.rx(),
                target.position.ry(),
            )
        });
        i32::from(target.visual_character(
            obj.cloaking_stages(subject.rules.general.cloaking_stages),
            invisible,
            shared_owned_by_current_house(subject.session, target),
            crate::sim::cloak_disguise::VisualCharacterQuery::sensor(true, sensed, false),
        ))
    }

    #[inline]
    fn high_flying(&mut self) -> bool {
        // CellClass vt+0x54 (`0x00410530`) is constant false.
        if let Some(target) = self.target.entity {
            self.range.target_flies(
                target,
                self.target.status,
                self.cells.as_ref(),
                (self.subject.rules, self.subject.interner),
                true,
            )
        } else {
            self.target
                .terrain
                .is_some_and(|target| target.is_high_flying_in_query(self.cells.as_ref()))
        }
    }

    #[inline]
    fn low_flying(&mut self) -> bool {
        if let Some(target) = self.target.entity {
            self.range.target_flies(
                target,
                self.target.status,
                self.cells.as_ref(),
                (self.subject.rules, self.subject.interner),
                false,
            )
        } else {
            self.target
                .terrain
                .is_some_and(|target| target.is_low_flying_in_query(self.cells.as_ref()))
        }
    }

    #[inline]
    fn firer_high_flying(&mut self) -> bool {
        self.range.attacker_flies(
            self.subject.firer,
            self.firer_status,
            self.cells.as_ref(),
            (self.subject.rules, self.subject.interner),
            true,
        )
    }

    /// T39 asks only a Foot target: its vt+0x78 ([`entity_layer`]).
    ///
    /// [`entity_layer`]: crate::sim::world::entity_layer
    #[inline]
    fn target_layer(&mut self) -> i32 {
        let Some(target) = self.target.entity else {
            return i32::from(crate::sim::world::display_layers::DisplayLayer::GROUND.index());
        };
        if target.category() != EntityCategory::Structure
            && target.locomotor.as_ref().is_none_or(|loco| {
                !matches!(
                    loco.active_kind(),
                    crate::rules::locomotor_type::LocomotorKind::Rocket
                        | crate::rules::locomotor_type::LocomotorKind::Tunnel
                        | crate::rules::locomotor_type::LocomotorKind::Fly
                        | crate::rules::locomotor_type::LocomotorKind::Jumpjet
                )
            })
        {
            return i32::from(crate::sim::world::display_layers::DisplayLayer::GROUND.index());
        }
        i32::from(
            crate::sim::world::entity_layer(
                target,
                self.target.status,
                self.subject.terrain(),
                Some((self.subject.rules, self.subject.interner)),
            )
            .index(),
        )
    }

    /// Kept when the cell is real: both lookups found it, stamping nothing.
    #[inline]
    fn target_cell(&mut self) -> Option<CellFacts> {
        if let Some(facts) = self.target_cell {
            return facts;
        }
        let cells = self.cells.as_ref()?;
        let cell = if let Some(target) = self.target.entity {
            // Non-buildings share one XY for center and physical location, so
            // an already-resolved real `target_center_cell` skips both world
            // coordinate conversion and redundant cell lookups without changing
            // fallback-cell stamps.
            if target.category() != EntityCategory::Structure
                && let Some(cell @ NativeCellIdentity::Real(_)) = self.target_center_cell
            {
                cell
            } else {
                let [x, y] = position_world_xy(&target.position);
                if let Some(real) = cells.find_world(x, y) {
                    NativeCellIdentity::Real(real)
                } else {
                    query_object_cell(cells, crate::sim::components::DriveCoord { x, y, z: 0 })
                }
            }
        } else {
            let point = self.target.terrain?.world_coord();
            if let Some(real) = cells.find_world(point.x, point.y) {
                NativeCellIdentity::Real(real)
            } else {
                query_object_cell(
                    cells,
                    crate::sim::components::DriveCoord {
                        x: point.x,
                        y: point.y,
                        z: point.z,
                    },
                )
            }
        };
        let facts = Some(CellFacts {
            land_type: cells.land_type(cell),
            flags: cells.flags(cell),
        });
        if matches!(cell, NativeCellIdentity::Real(_)) {
            self.target_cell = Some(facts);
        }
        facts
    }

    /// Kept when the firer's cell is real, as [`Self::target_cell`].
    #[inline]
    fn firer_cell(&mut self) -> FirerCell {
        if let Some(answer) = self.firer_cell {
            return answer;
        }
        let Some(cells) = self.cells.as_ref() else {
            return FirerCell::None;
        };
        let [x, y] = position_world_xy(&self.subject.firer.position);
        let own = if let Some(real) = cells.find_world(x, y) {
            NativeCellIdentity::Real(real)
        } else {
            query_object_cell(cells, crate::sim::components::DriveCoord { x, y, z: 0 })
        };
        let answer = if self
            .subject
            .cell_target_identity()
            .is_some_and(|target| own == target)
        {
            FirerCell::Target
        } else {
            FirerCell::Cell(CellFacts {
                land_type: cells.land_type(own),
                flags: cells.flags(own),
            })
        };
        if matches!(own, NativeCellIdentity::Real(_)) {
            self.firer_cell = Some(answer);
        }
        answer
    }

    fn sensor(&mut self) -> bool {
        let subject = self.subject;
        let Some(fog) = subject.fog else {
            return false;
        };
        let (rx, ry) = match (subject.terrain(), self.target_center_cell) {
            (Some(terrain), Some(cell @ NativeCellIdentity::Real(_))) => {
                let (x, y) = terrain.native_cell_coord(cell);
                (x as u16, y as u16)
            }
            // Dummy sensor counters have no represented producer. Do not ask
            // a real cell merely because a later lookup stamped its coordinate.
            (Some(_), _) => return false,
            // Legacy headless fixtures have no native map allocation domain.
            (None, _) => {
                let Some((rx, ry, _, _)) = self.target_point() else {
                    return false;
                };
                (rx, ry)
            }
        };
        fog.has_sensor_for_house(subject.firer.owner(), rx, ry)
    }

    #[inline]
    fn allied(&mut self) -> bool {
        // T17 `0x006FC289..0x006FC296`: the target's house asks.
        let subject = self.subject;
        self.target
            .entity
            .is_some_and(|target| self.house_allied(target.owner(), subject.firer.owner()))
    }

    #[inline]
    fn bridge_for_firing(&mut self) -> bool {
        self.subject.terrain().is_some_and(|terrain| {
            in_range::is_on_bridge_for_firing(
                self.subject.firer,
                self.firer_status.on_bridge(),
                terrain,
            )
        })
    }

    fn available_money(&mut self) -> i32 {
        crate::sim::credit_income::available_money(self.subject.houses, self.subject.firer.owner())
    }

    fn can_infect(&mut self) -> bool {
        let subject = self.subject;
        // CanInfect(NULL) refuses a target that is not a Foot.
        self.target
            .entity
            .zip(self.target.obj)
            .is_some_and(|(target, target_obj)| {
                combat_weapon::ParasiteVictimFacts::of(
                    target,
                    self.target.status,
                    self.target.health,
                    target_obj,
                    subject.terrain(),
                )
                .admits(subject.obj.naval)
            })
    }

    fn can_capture(&mut self) -> bool {
        let subject = self.subject;
        match subject.target {
            Some(TargetKind::Entity(id)) => can_capture(
                subject.entities,
                subject.interner,
                subject.session.binary_frame(),
                subject.firer.stable_id(),
                id,
                subject.rules,
            ),
            _ => false,
        }
    }

    #[inline]
    fn deploy_cell_ok(&mut self) -> bool {
        if self.firer_cell.is_none()
            && let Some(cells) = self.cells.as_ref()
        {
            let [x, y] = position_world_xy(&self.subject.firer.position);
            cells.lookup_world(x, y);
        }
        true
    }

    fn locomotor_moving(&mut self) -> bool {
        crate::sim::movement::motion_query::is_moving_now(
            self.subject.firer,
            self.subject
                .entities
                .body_facing(self.subject.firer.stable_id())
                .unwrap_or_default(),
            self.subject.speed_rules(),
            self.subject.frame(),
        )
    }

    fn target_locomotor_moving(&mut self) -> bool {
        self.target.entity.is_some_and(|target| {
            crate::sim::movement::motion_query::is_moving_now(
                target,
                self.subject
                    .entities
                    .body_facing(target.stable_id())
                    .unwrap_or_default(),
                self.subject.speed_rules(),
                self.subject.frame(),
            )
        })
    }

    /// Every retail locomotor answers Ok; Tunnel's (`0x0072A1C0`) answers
    /// FIRE_MOVING while its State is set.
    #[inline]
    fn locomotor_can_fire(&mut self) -> FireError {
        let digging = self
            .subject
            .firer
            .locomotor
            .as_ref()
            .filter(|loco| {
                loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Tunnel
            })
            .and_then(|locomotor| locomotor.tunnel_runtime())
            .is_some_and(crate::sim::movement::tunnel_movement::TunnelRuntime::blocks_fire);
        if digging {
            FireError::Moving
        } else {
            FireError::Ok
        }
    }

    fn jumpjet_locomotor(&mut self) -> bool {
        self.subject
            .firer
            .locomotor
            .as_ref()
            .is_some_and(|locomotor| {
                locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Jumpjet
            })
    }

    fn fighter(&mut self) -> bool {
        self.subject.obj.fighter
    }

    fn direction_to_target(&mut self) -> u16 {
        self.direction()
    }

    fn turret_direction(&mut self) -> u16 {
        self.direction()
    }

    /// Building vt+0x408 (`0x004581F0`), the occupant count that
    /// `BuildingClass::GetFireError` (`0x00447F10`) reads.
    fn occupants(&mut self) -> i32 {
        self.subject.firer.passenger_role().occupants().count()
    }

    fn operational(&mut self) -> bool {
        building_operational_state(
            self.subject.entities,
            self.subject.interner,
            self.subject.power_states,
            self.subject.session.binary_frame(),
            self.subject.firer.stable_id(),
            self.subject.rules,
        )
        .unwrap_or(true)
    }

    fn firer_owner_is_human(&mut self, _fallback: bool) -> bool {
        self.subject.houses.any_human()
            && crate::sim::house_state::house_state_for_owner_id(
                self.subject.houses,
                self.subject.firer.owner(),
            )
            .is_some_and(|house| house.is_human())
    }

    #[inline]
    fn firer_wave_live(&mut self, _fallback: bool) -> bool {
        if let Some(cache) = self.probe_weapons.as_deref_mut() {
            return *cache.firer_wave_live.get_or_insert_with(|| {
                !self.subject.active_wave_links.is_empty()
                    && self
                        .subject
                        .active_wave_links
                        .wave_of(self.subject.firer.stable_id())
                        .is_some()
            });
        }
        !self.subject.active_wave_links.is_empty()
            && self
                .subject
                .active_wave_links
                .wave_of(self.subject.firer.stable_id())
                .is_some()
    }

    fn firer_prism_breaks_support(&mut self, _fallback: bool) -> bool {
        self.subject.rules.ares()
            && ares_prism_breaks_support(
                self.subject.entities,
                self.subject.interner,
                self.subject.firer.stable_id(),
                self.subject.rules,
            )
    }

    fn firer_temporal_gunner_weapon(&mut self, _fallback: bool) -> bool {
        let subject = self.subject;
        let obj = subject.obj;
        let firer = subject.firer;
        subject.rules.ares() && obj.turret_count > 0 && !obj.is_gattling && {
            let entities = subject.entities;
            let interner = subject.interner;
            let slot = combat_weapon::what_weapon_should_i_use(
                subject.rules,
                obj,
                &combat_weapon::attacker_facts_with_effective_mission(
                    firer,
                    self.firer_effective_mission,
                    obj,
                ),
                None,
                |slot| {
                    combat_weapon::get_weapon(firer, obj, slot, entities, subject.rules, interner)
                },
            );
            combat_weapon::get_weapon(firer, obj, slot, entities, subject.rules, interner)
                .and_then(|weapon| subject.rules.weapon_warhead(weapon))
                .is_some_and(|warhead| warhead.temporal)
        }
    }

    #[inline]
    fn weapon_damage(&mut self, index: i32) -> Option<i32> {
        if let Some(entry) = self.cached_probe_slot(index) {
            return entry.map(|cached| cached.damage_value);
        }
        self.slot_weapon_only(index)
            .map(|weapon| weapon.damage.wrapping_add(weapon.ambient_damage))
    }

    #[inline]
    fn other_weapon_effect_live(&mut self, index: i32, firer: &FirerFacts) -> bool {
        let any_particles = firer.fire_particles_live
            || firer.railgun_particles_live
            || firer.spark_particles_live;
        let wave_live = self.firer_wave_live(firer.wave_live);
        if !any_particles && !wave_live {
            return false;
        }
        let Some(other) = self.slot_weapon_only(index) else {
            return false;
        };
        (other.use_fire_particles && firer.fire_particles_live)
            || (other.is_railgun && firer.railgun_particles_live)
            || (other.use_spark_particles && firer.spark_particles_live)
            || (other.is_sonic && wave_live)
    }

    fn bridge_parasite_z_gap(&mut self, _firer_z: i32, _target_z: i32) -> i32 {
        let Some(terrain) = self.subject.terrain() else {
            return 0;
        };
        let firer_z = crate::sim::movement::ground_pose::object_world_z_leptons(
            self.subject.firer,
            self.firer_status.on_bridge(),
            Some(terrain),
        );
        let target_z = self.target.entity.map_or(0, |entity| {
            crate::sim::movement::ground_pose::object_world_z_leptons(
                entity,
                self.target.status.on_bridge(),
                Some(terrain),
            )
        });
        firer_z.wrapping_sub(target_z).wrapping_abs()
    }

    #[inline]
    fn target_tethered(&mut self, _fallback: bool) -> bool {
        self.target.entity.is_some_and(GameEntity::is_tethered)
    }

    fn target_immune_to_psionics(&mut self, _fallback: bool) -> bool {
        self.target
            .entity
            .zip(self.target.obj)
            .is_some_and(|(entity, target_obj)| {
                // Ares TechnoClass_CanFire_PsionicsImmune (10049EF0, hook
                // 0x6FC417): the rank's PSIONICSIMMUNE joins the type flag and
                // `ImmuneToBerserk` overrides both. A module's `ImmunityFlags`
                // bit 6 (berserk) replaces it.
                entity.module_immune(
                    crate::sim::ext_modules::modifiers::Immunity::Berserk,
                    if self.subject.rules.ares() {
                        target_obj.techno_combat().combat().immune_to_berserk(
                            target_obj.immune_to_psionics
                                || target_obj.promotion_abilities().is_some_and(|abilities| {
                                    abilities.psionics_immune(entity.veterancy.raw())
                                }),
                        )
                    } else {
                        target_obj.immune_to_psionics
                    },
                )
            })
    }

    fn target_bomb(&mut self, _fallback: bool) -> bool {
        self.target
            .entity
            .is_some_and(|entity| self.subject.bombs.has_bomb(entity.stable_id()))
    }

    fn target_bomb_fixed(&mut self, _fallback: bool) -> bool {
        let subject = self.subject;
        subject.rules.ares()
            && self.target.entity.is_some_and(|entity| {
                subject.bombs.has_bomb(entity.stable_id())
                    && !bomb_detachable(
                        subject.bombs,
                        subject.interner,
                        entity.stable_id(),
                        subject.rules,
                    )
            })
    }
}

impl WorldQuery<'_, '_> {
    /// `HouseClass::IsAlliedWith @ 0x004F9A50`: `asker`'s own ally bits.
    fn house_allied(
        &self,
        asker: crate::sim::intern::InternedId,
        other: crate::sim::intern::InternedId,
    ) -> bool {
        combat_weapon::is_ally_by_object(
            self.subject.fog.map(|fog| fog.alliances),
            self.subject.interner,
            asker,
            other,
        )
    }

    /// DirectionToTarget from the firer's position to the target's point; a
    /// building's is vt+0x4E8 ([`super::fire_coord::building_direction_to`]).
    /// The base is `ObjectClass::DirectionToTarget` (`0x005F3DB0`).
    fn direction(&self) -> u16 {
        let subject = self.subject;
        let firer = subject.firer;
        if firer.category() == EntityCategory::Structure {
            return subject.target.map_or(0, |target| {
                super::fire_coord::building_direction_to(
                    subject.entities,
                    subject.interner,
                    subject.terrain_objects,
                    subject.terrain,
                    subject.rules,
                    firer,
                    target,
                )
                .unwrap_or(0)
            });
        }
        self.target_point().map_or(0, |(rx, ry, sub_x, sub_y)| {
            crate::sim::movement::turret::facing_toward_lepton(
                firer.position.rx(),
                firer.position.ry(),
                firer.position.sub_x(),
                firer.position.sub_y(),
                rx,
                ry,
                sub_x,
                sub_y,
            )
        })
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "fire_error_world_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_combat_d_z))]
mod terrain_target_tests {
    use super::*;

    #[test]
    fn retail_tree_uses_object_weapon_and_fire_range_without_techno_facts() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut world = crate::sim::arena_fixture::rival_arena(rules, 31);
        let firer_id = world
            .spawn_object("MTNK", "Americans", 8, 10, 0, rules)
            .expect("retail MTNK");
        assert_eq!(
            crate::sim::terrain_spawn::construct_terrain_objects(
                &mut world,
                &[crate::map::overlay::TerrainObject {
                    rx: 10,
                    ry: 10,
                    name: "TREE01".into()
                }],
                rules,
                false,
            ),
            1
        );
        let tree_id = world.terrain_objects.cell_index()[&(10, 10)];
        let tree = &world.terrain_objects.objects()[&tree_id];
        let target = TargetKind::Entity(tree_id);
        let firer = world.substrate.entities.get(firer_id).unwrap();
        let obj = world.interner.object_type(firer.type_ref(), rules).unwrap();
        let before_rng =
            crate::sim::world::rng_state(&world.scenario_rng, &world.main_rng, &world.mapgen_rng);
        let (index, weapon) = combat_weapon::select_weapon_against(
            rules,
            firer,
            obj,
            &combat_weapon::attacker_facts(
                firer,
                world
                    .substrate
                    .entities
                    .mission(firer_id)
                    .unwrap_or_default(),
                obj,
            ),
            Some(&target),
            &world.substrate.entities,
            &world.terrain_objects,
            world.map.overlay_grid.as_ref(),
            world.session.binary_frame(),
            &world.interner,
            world.map.resolved_terrain.as_ref(),
            Some(&world.house_alliances),
        )
        .expect("a live Terrain Object is a selection target");
        assert_eq!(weapon.unwrap().weapon_id, "105mm");
        let subject = FireSubject {
            occupancy: &world.substrate.occupancy,
            entities: &world.substrate.entities,
            bombs: &world.bombs,
            voxel_anims: &world.substrate.voxel_anims,
            interner: &world.interner,
            terrain_objects: &world.terrain_objects,
            session: &world.session,
            alliances: &world.house_alliances,
            active_wave_links: &world.active_wave_links,
            houses: &world.houses,
            terrain: world.map.resolved_terrain.as_ref(),
            overlays: world.map.overlay_grid.as_ref(),
            power_states: &world.power_states,
            rules,
            fog: None,
            firer,
            obj,
            target: Some(target),
            weapon_index: index,
        };
        let facts = subject.whole_facts();
        assert_eq!(facts.target.kind, FireTargetKind::Object);
        assert_eq!(facts.target.health.current(), tree.health());
        assert_eq!(
            WorldQuery::new(&subject).target_point(),
            super::super::resolve_target_coords(
                &target,
                &world.substrate.entities,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref()
            )
        );
        assert!(
            subject.in_range(),
            "the original Object coordinate reaches the shared cannon range gate"
        );
        assert_ne!(subject.fire_error(false), FireError::Illegal);
        assert_eq!(
            crate::sim::world::rng_state(&world.scenario_rng, &world.main_rng, &world.mapgen_rng),
            before_rng
        );
    }
}
