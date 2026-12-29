//! Pointer-expiry broadcast (`0x007258D0`): expiry-listener index and
//! roster, targeting sweeps, per-entity and anim expiry forwards, and
//! projectile target loss.

use std::ops::ControlFlow;

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::parasite::{ParasiteRelease, clear_parasite_eater, foot_parasite_expiry};
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::projectile::ProjectileTarget;
use crate::sim::world::CallFollowUp;
use crate::sim::world::expiry_listeners::{ExpiryListeners, ListenerStores};
use crate::sim::world::substrate::ObjectKind;
use crate::sim::world::{FrameEffects, Simulation};

#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::{
    LifecycleOutput, NULL_TARGET_CELL_SENTINEL, PointerExpiryControl, TargetingSweepReceipt,
    UninitContext, object_get_coords_cell,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::airstrike::airstrike_detach_preserves_target;
use crate::sim::airstrike::airstrike_pointer_expired;
use crate::sim::anim_class::AnimStore;
use crate::sim::intern::StringInterner;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::spawn_manager::{SpawnExpiryTail, SpawnManagerStore};
use crate::sim::temporal::temporal_pointer_expired;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::alpha_shape::AlphaShapes;
use crate::sim::world::disk_laser::detach_disk_lasers;
use crate::sim::world::lifecycle::object_placement_scope_active;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test;
use crate::sim::world::spotlight::SpotlightStore;
use crate::sim::world::spotlight::spotlight_alive;
use crate::sim::world::spotlight::spotlight_object_coord;
use crate::sim::world::techno_ai::release_batched_scan_pick;

/// Context fixed by the expiring object's current receiver boundary.
#[derive(Clone,Copy)]
struct ExpiryFacts{
    expired_id:u64,
    expired_get_coords_cell:Option<(u16,u16)>,
    expired_object_alive:bool,
    expired_health:i32,
    expired_is_selling:bool,
    control:PointerExpiryControl,
    placement_active:bool,
}

#[derive(Clone,Copy)]
struct ExpiryHead{drops_contact:bool,drops_passenger:bool,drops_spawn_owner:bool}
impl ExpiryHead{
    fn plan(listener:&GameEntity,expired_id:u64,control:PointerExpiryControl)->Self{
        let drops_contact =
            control == PointerExpiryControl::Uninit && listener.has_live_contact_with(expired_id);
        // `0x007077D8..0x007077E9`: CargoClass::Remove runs only when the
        // `removed` argument is set, so a cloaking rider stays aboard.
        let drops_passenger = control == PointerExpiryControl::Uninit
            && listener
                .passenger_role()
                .cargo()
                .is_some_and(|cargo| cargo.passengers().contains(&expired_id));
        // `0x007077EE..0x007077FD`, after the radio and cargo, whatever the
        // control: a child whose SpawnOwner (`+0x2D4`) expires forgets it.
        let drops_spawn_owner = listener.seldom.spawn_owner_id.owner() == Some(expired_id);
        Self{drops_contact,drops_passenger,drops_spawn_owner}
    }
    fn writes(self)->bool{self.drops_contact||self.drops_passenger||self.drops_spawn_owner}
    fn apply(self,listener:&mut GameEntity,expired_id:u64){
        let Self{drops_contact,drops_passenger,drops_spawn_owner}=self;
            // `RadioClass::PointerExpired @ 0x0065AAC0` nulls matching sparse
            // slots in place, but ONLY on a nonzero control:
            //
            // ```
            // 0065aac1 MOV EBX,[ESP+0xc]      ; EBX = the control argument
            // 0065aae6 MOV EDX,[EAX + ECX*4]  ; slot
            // 0065aaec CMP EDX,EDI            ; slot == expired ?
            // 0065aaee JNZ 0065aafa
            // 0065aaf0 TEST BL,BL             ; control
            // 0065aaf2 JZ   0065aafa          ; control 0 skips the clear
            // 0065aaf4 MOV dword ptr [EAX],0x0
            // ```
            //
            // So `Detach_All(false)` — the dive — leaves radio contacts intact,
            // and only UnInit breaks them. A diving submarine therefore keeps
            // its naval-yard repair link and its transport link.
            if drops_contact {
                listener.clear_live_contact_with(expired_id);
            }

            // TechnoClass removes an expiring passenger from its CargoClass before
            // clearing its target/archive/manager reference family.
            if drops_passenger && let Some(cargo) = listener.passenger_role_mut().cargo_mut() {
                let _ = cargo.disembark(expired_id);
            }
            if drops_spawn_owner {
                listener.seldom.spawn_owner_id.forget();
            }
    }
}

#[derive(Clone,Copy)]
struct ExpiryTail{
    clear_suspended_target:bool,
    clear_fire_system:bool,
    clear_spark_system:bool,
    clear_railgun_system:bool,
    clear_natural_system:bool,
    clear_destroy_smoke:bool,
    clear_damage_smoke:bool,
    clear_archive_target:bool,
    clear_suspended_nav_com:bool,
    clear_nav_com:bool,
    prune_nav_list:bool,
    prune_nav_queue:bool,
    clear_dock:bool,
    clear_airfield:bool,
    clear_transporter:bool,
    clear_passenger_role:bool,
    clear_c4_source:bool,
    expire_mega_pointer:bool,
    clear_tesla_charger:bool,
    clear_spotlight:bool,
    clear_occupant:bool,
 }
impl ExpiryTail{
    fn plan(listener:&GameEntity,listener_hot:crate::sim::entity_store::HotRow,
        facts:ExpiryFacts,allow_clear:bool)->Self{
        let ExpiryFacts{expired_id,expired_object_alive,expired_health,expired_is_selling,
            control,placement_active,..}=facts;
        let clear_suspended_target = allow_clear
            && matches!(
                listener.seldom.suspended_attack_target.target(),
                Some(TargetKind::Entity(id)) if id == expired_id
            );
        // Techno707AC2..707AD7 clears eight retained effect pointers on an
        // exact match, including damage-Smoke+310. It precedes the control
        // gate707AE7 and is independent of the target's sensor/owner guards.
        let clear_damage_smoke =
            listener.seldom.damage_smoke_system_id.system() == Some(expired_id);
        let clear_fire_system = listener.seldom.fire_particle_system.system() == Some(expired_id);
        let clear_spark_system = listener.seldom.spark_particle_system.system() == Some(expired_id);
        let clear_railgun_system =
            listener.seldom.railgun_particle_system.system() == Some(expired_id);
        // A Building's natural `+0x30C` and destroy-smoke `+0x320` links are
        // two more of those eight.
        let clear_natural_system =
            listener.building.natural_particle_system.system() == Some(expired_id);
        let clear_destroy_smoke =
            listener.building.destroy_smoke_particle_system.system() == Some(expired_id);
        // Techno707AE7..707B03 clears ArchiveTarget+218 on control1. The
        // later Foot4D99F1..4D99FC clears a still-matching archive on both
        // controls, independent of sensors and same-owner target exemptions.
        // Only Unit/Infantry/Aircraft inherit that additional Foot clear.
        // Native execution: spatial_oracle/foot_archive_expiry.{json,md}.
        let foot_receiver = listener.category().is_foot();
        let clear_archive_target = (control == PointerExpiryControl::Uninit || foot_receiver)
            && listener.archive_target() == Some(TargetKind::Entity(expired_id));

        // FootClass clears SuspendedNavCom first, then its current/aux target,
        // and removes every matching queue entry. Cell targets are unaffected.
        //
        // `FootClass::PointerExpired @ 0x004D9960` carries its OWN copy of the
        // `allowClear` Boolean, computed by a SECOND `SensorCountForHouse`
        // call — `0x004D9A57 CALL 0x004870D0`, at the expiring object's
        // `GetCoords` cell (`0x004D9A3D` vslot `+0x48`) for the RECEIVER's house
        // (`param_1[0x87] + 0x30`) — under the same control-0 / nonnull /
        // `+0x14` bit-0 guard as the Techno body. It gates the `+0x5A0`/`+0x5A4`
        // PAIR clear below; the `+0x5A8` clear above it is unguarded. The two
        // Booleans are equal in value because both read the receiver's house at
        // the same cell, so the single `allow_clear` local models both.
        let expired_nav = NavTargetRef::object(expired_id);
        let clear_suspended_nav_com = listener.navigation.suspended_nav_com() == Some(expired_nav);
        let current_nav_matches = listener.navigation.nav_com() == Some(expired_nav);
        let retain_capture_nav = current_nav_matches
            && listener.category().is_infantry()
            && listener.seldom.removal_facts.occupier()
            && listener_hot.mission().current().known()
                == Some(crate::sim::mission::MissionType::Capture)
            && expired_object_alive
            && expired_health > 0
            && !expired_is_selling;
        //4D9A0F gates the pair on current NavCom identity;4D9ABD then
        //clears both fields, irrespective of the auxiliary pointer's value.
        let clear_nav_com = current_nav_matches && !retain_capture_nav && allow_clear;
        let prune_nav_queue = listener.navigation.nav_queue().contains(&expired_nav);
        // `0x004D9B43..0x004D9B95`: every navigation list entry naming the
        // expiring object goes, before the NavQueue's.
        let prune_nav_list = listener.navigation.nav_list().contains(&expired_nav);

        // Techno707AE7..707AF5 clears private pending+500 only on control1.
        // Non-destructive DetachAll(false) retains this independent entry;
        // radio contact expiry owns the admitted visit.
        let clear_dock =
            control == PointerExpiryControl::Uninit && listener.pending_entry() == Some(expired_id);
        // Aircraft PointerExpired clears its dock (`+0x6CC`) for either
        // control (`0x0041B673..0x0041B67F`).
        let clear_airfield = listener
            .ammo()
            .is_some_and(|ammo| ammo.dock() == Some(expired_id));

        // Steam gamemd, TechnoPointerExpired7078B2..7078DB:
        // Transporter+11C survives a live hull's ordinary Limbo announcement,
        // for either control. Clear only on Object+90==0, exact Health==0 or
        // ScenarioInit(A8E7AC)!=0 (`0x007078D5`). Negative live HP is not
        // this zero test. VERA's carrier relation follows the same test.
        let hull_gone = !expired_object_alive
            || expired_health == 0
            || placement_active;
        let clear_transporter =
            hull_gone && listener.passenger_role().transporter() == Some(expired_id);
        let clear_passenger_role =
            hull_gone && listener.passenger_role().inside_transport_id() == Some(expired_id);
        let clear_c4_source = listener
            .building
            .pending_c4_detonation
            .pending()
            .as_ref()
            .is_some_and(|pending| pending.source_entity_id() == Some(expired_id));
        // `0x004D9AC9..0x004D9B43`, on either control: an attack-move's
        // MegaTarget becomes a MegaDestination at its GetCoords cell, and its
        // MegaDestination is dropped.
        let expire_mega_pointer = listener.seldom.mega_mission.references(expired_id);
        // Building44EA77 removes a charger for either control, irrespective
        // of the base target exemptions. Only later AI changes the weapon latch.
        let clear_tesla_charger = listener
            .building
            .tesla_charge
            .chargers()
            .contains(&expired_id);
        // BuildingPointerExpired44EAB8..44EB02 removes a matching Occupant
        // only inside ScenarioInit(A8E7AC), after inherited Techno cleanup.
        // It neither depends on removed/control nor rewrites the fire cursor.
        let clear_occupant = listener.category().is_structure()
            && placement_active
            && listener
                .passenger_role()
                .occupants()
                .ids()
                .contains(&expired_id);
        // BuildingPointerExpired44E932..44E93A clears its owned child for
        // either control, before that storage is physically removed.
        let clear_spotlight = listener.category().is_structure()
            && listener.building.building_light.light() == Some(expired_id);

        Self{clear_suspended_target,clear_fire_system,clear_spark_system,clear_railgun_system,clear_natural_system,clear_destroy_smoke,clear_damage_smoke,clear_archive_target,clear_suspended_nav_com,clear_nav_com,prune_nav_list,prune_nav_queue,clear_dock,clear_airfield,clear_transporter,clear_passenger_role,clear_c4_source,expire_mega_pointer,clear_tesla_charger,clear_spotlight,clear_occupant}
    }
    fn writes(self)->bool{
        let Self{clear_suspended_target,clear_fire_system,clear_spark_system,clear_railgun_system,clear_natural_system,clear_destroy_smoke,clear_damage_smoke,clear_archive_target,clear_suspended_nav_com,clear_nav_com,prune_nav_list,prune_nav_queue,clear_dock,clear_airfield,clear_transporter,clear_passenger_role,clear_c4_source,expire_mega_pointer,clear_tesla_charger,clear_spotlight,clear_occupant}=self;
        clear_suspended_target
            || clear_fire_system
            || clear_spark_system
            || clear_railgun_system
            || clear_natural_system
            || clear_destroy_smoke
            || clear_damage_smoke
            || clear_archive_target
            || clear_suspended_nav_com
            || clear_nav_com
            || prune_nav_list
            || prune_nav_queue
            || clear_dock
            || clear_airfield
            || clear_transporter
            || clear_passenger_role
            || clear_c4_source
            || expire_mega_pointer
            || clear_tesla_charger
            || clear_spotlight
            || clear_occupant
    }
    fn apply(self,listener:&mut GameEntity,expired_id:u64,expired_get_coords_cell:Option<(u16,u16)>){
        let Self{clear_suspended_target,clear_fire_system,clear_spark_system,clear_railgun_system,clear_natural_system,clear_destroy_smoke,clear_damage_smoke,clear_archive_target,clear_suspended_nav_com,clear_nav_com,prune_nav_list,prune_nav_queue,clear_dock,clear_airfield,clear_transporter,clear_passenger_role,clear_c4_source,expire_mega_pointer,clear_tesla_charger,clear_spotlight,clear_occupant}=self;
        let expired_nav=NavTargetRef::object(expired_id);
        if clear_suspended_target {
            listener.seldom.suspended_attack_target.clear();
        }
        if clear_damage_smoke {
            listener.seldom.damage_smoke_system_id.forget();
        }
        if clear_fire_system {
            listener.release_fire_particle_system();
        }
        if clear_spark_system {
            listener.forget_spark_particle_system();
        }
        if clear_railgun_system {
            listener.forget_railgun_particle_system();
        }
        if clear_natural_system {
            listener.building.natural_particle_system.forget();
        }
        if clear_destroy_smoke {
            listener.building.destroy_smoke_particle_system.forget();
        }
        if clear_archive_target {
            listener.set_archive_target(None);
        }
        if clear_suspended_nav_com {
            listener.navigation.clear_suspended_nav_com();
        }
        if clear_nav_com {
            listener.navigation.expire_nav_com();
        }
        if prune_nav_list {
            listener
                .navigation
                .retain_nav_list(|target| *target != expired_nav);
        }
        if prune_nav_queue {
            listener
                .navigation
                .retain_nav_queue(|target| *target != expired_nav);
        }
        if clear_dock {
            // `0x00707AF5`.
            listener.expire_pending_entry(expired_id);
        }
        if clear_airfield {
            let note = listener.note_names();
            if let Some(ammo) = listener.ammo_mut() {
                ammo.set_dock(None, note);
            }
        }
        if clear_transporter {
            listener.passenger_role_mut().clear_transporter();
        }
        if clear_passenger_role {
            listener.passenger_role_mut().clear_carrier_relation();
        }
        if clear_c4_source {
            listener.building.pending_c4_detonation.forget_source();
        }
        if expire_mega_pointer {
            listener
                .seldom
                .mega_mission
                .pointer_expired(expired_id, expired_get_coords_cell);
        }
        if clear_tesla_charger {
            listener.building.tesla_charge.pointer_expired(expired_id);
        }
        if clear_spotlight {
            listener.building.building_light.take();
        }
        if clear_occupant {
            listener
                .passenger_role_mut()
                .occupants_mut()
                .remove_expired(expired_id);
        }
    }
}

/// All applicable local callbacks, in the same order as a native visit.
/// No mutable world inputs, RNG, manager calls, or cross-actor references
/// enter a worker; only the receiver row is borrowed.
#[derive(Clone,Copy)]
struct LocalExpiryPlan{
    facts:ExpiryFacts,
    canopy:bool,head:ExpiryHead,tail:ExpiryTail,
    capture:bool,drop_credit:bool,distributed_fire:bool,follower:bool,
}
impl LocalExpiryPlan{
    fn handouts(self)->u8{
        u8::from(self.canopy)+u8::from(self.head.writes())+u8::from(self.tail.writes())
            +u8::from(self.capture)+u8::from(self.drop_credit)
            +u8::from(self.distributed_fire)+u8::from(self.follower)
    }
    fn apply(self,entity:&mut GameEntity){
        let expired=self.facts.expired_id;
        if self.canopy{entity.parachute_animation_expired(expired);}
        if self.head.writes(){self.head.apply(entity,expired);}
        if self.tail.writes(){self.tail.apply(entity,expired,self.facts.expired_get_coords_cell);}
        if self.capture{entity.capture_manager_mut().expect("admitted capture manager").pointer_expired(expired);}
        if self.drop_credit{entity.seldom.drop_credit.forget_manipulator();}
        if self.distributed_fire{entity.distributed_fire_pointer_expired(expired);}
        if self.follower{entity.set_unit_follower(None);}
    }
}

impl Simulation {
    /// Only the no-world-effect subset of the generic callback. A current
    /// target can re-arm RNG, assign target or restore a mission; managers,
    /// temporal, airstrike, locomotor and parasite forwards can recursively
    /// mutate other objects. They are hard barriers, even when a specific
    /// visit might prove harmless. No pending native note may be drained by
    /// a skipped forward.
    fn admit_local_expiry(&self,id:u64,facts:ExpiryFacts,
        pending:&[(crate::sim::entity_store::RegionalAddress,u8,LocalExpiryPlan)])
        ->Option<(crate::sim::entity_store::RegionalAddress,u8,LocalExpiryPlan)>{
        let entities=&self.substrate.entities;
        let expired=facts.expired_id;
        if id==expired||!self.substrate.call_follow_ups.is_empty()
            ||!entities.regional_storage_enabled(){return None;}
        let address=entities.regional_address(id)?;
        if !entities.regional_address_current(address)
            ||pending.iter().any(|(other,_,_)|other.actor()==id||other.actor()==address.actor()){
            return None;
        }
        let(listener,hot)=entities.get_with_hot(id)?;
        if hot.attack_target().target()==Some(TargetKind::Entity(expired))
            || self.substrate.spawn_managers.get(id).is_some()
            || listener.temporal().link().is_some()
            || listener.seldom.airstrike.manager().is_some()
            || listener.parasite().eater().is_some()
            || listener.lift().target()==Some(expired)
            || listener.lift().source()==Some(expired){
            return None;
        }
        let allow_clear=facts.control==PointerExpiryControl::Uninit
            || !entities.contains(expired)
            || !facts.expired_get_coords_cell.is_some_and(|(x,y)|
                self.fog.has_sensor_for_house(listener.owner(),x,y));
        let plan=LocalExpiryPlan{
            facts,
            canopy:listener.parachute_animation()==Some(expired),
            head:ExpiryHead::plan(listener,expired,facts.control),
            tail:ExpiryTail::plan(listener,hot,facts,allow_clear),
            capture:facts.control==PointerExpiryControl::Uninit
                &&listener.capture_manager().is_some_and(|manager|manager.victims().any(|victim|victim==expired)),
            drop_credit:listener.seldom.drop_credit.manipulated_by()==Some(expired),
            distributed_fire:listener.distributed_fire_references().any(|other|other==expired),
            follower:listener.category().is_unit()&&listener.unit_follower()==Some(expired),
        };
        let count=plan.handouts();
        (count>0).then_some((address,count,plan))
    }

    /// Current roster presence and whether an entity listener holds anything
    /// this expiry can change. Re-read after any ordered fallback mutation.
    fn expiry_listener_present(&self, listener_id: u64, kind: ObjectKind, expired_id: u64) -> (bool, bool) {
        let mut entity_acts = false;
                let present = match kind {
            ObjectKind::Entity => {
                self.substrate
                    .entities
                    .get_in_hot_slot(listener_id)
                    .is_some_and(|(slot, listener)| {
                        entity_acts = Self::entity_expiry_listener_acts(
                            listener,
                            self.substrate.entities.attack_target_at(slot),
                            listener_id,
                            expired_id,
                            &self.substrate.spawn_managers,
                        );
                        true
                    })
            }
            ObjectKind::Anim => self.substrate.anims.contains_key(listener_id),
            ObjectKind::ParticleSystem => {
                self.substrate.particle_systems.contains_key(listener_id)
            }
            ObjectKind::Projectile => self.projectiles.get(listener_id).is_some(),
            ObjectKind::Wave => self.waves.get(listener_id).is_some(),
            ObjectKind::Terrain => self.terrain_objects.get(listener_id).is_some(),
            ObjectKind::Smudge => self
                .map
                .smudge_grid
                .as_ref()
                .and_then(|grid| grid.object(listener_id))
                .is_some(),
            // Not on the roster ([`ObjectKind`]'s pointer-expiry column).
            ObjectKind::VoxelAnim | ObjectKind::Particle | ObjectKind::Spotlight => false,
        };
        (present, entity_acts)
    }

    /// One ordered entity receiver visit shared by the main broadcast loop and by
    /// the pre-write refusal fallback of a queued LocalPure prefix.
    #[allow(clippy::too_many_arguments)]
    fn visit_ordered_entity_expiry(
        &mut self,
        listener_id: u64,
        expired_id: u64,
        expired_target_cell: Option<(u16,u16)>,
        expired_object_alive: bool,
        expired_health: i32,
        expired_is_selling: bool,
        expired_owner: Option<InternedId>,
        control: PointerExpiryControl,
        context: &mut UninitContext<'_>,
    ) {
        self.notify_entity_pointer_expired(
            listener_id,
            expired_id,
            expired_target_cell,
            expired_object_alive,
            expired_health,
            expired_is_selling,
            expired_owner,
            control,
            context.rules(),
            context.effects(),
        );
        // `TechnoClass::PointerExpired` forwards to the listener's
        // SpawnManager: `0x00707B24 CALL 0x006B7C60`, gated only on
        // `+0x2D0 != 0`. This is the only mechanism that drops a
        // destroyed wing target, so without it a Carrier keeps sending
        // its Hornets at a corpse. The forward sits OUTSIDE the control
        // test, so it runs on a cloak dive as well as on UnInit. Ares
        // 3.0 TechnoClass_PointerGotInvalid_SpawnCloakOwner (1004A910,
        // hook 0x707B19) skips it for the manager's own owner unless
        // it is removed, so a cloaking carrier keeps its spawns. The
        // PointerExpired arm's tail runs here.
        if !(context.rules.ares()
            && control == PointerExpiryControl::DetachAll
            && expired_id == listener_id)
            && let Some(tail) = crate::sim::spawn_manager::notify_pointer_expired(
                &mut self.substrate,
                &self.kamikaze,
                self.session.binary_frame(),
                listener_id,
                expired_id,
            )
        {
            if tail == SpawnExpiryTail::KillAllSpawns {
                crate::sim::spawn_manager::kill_all_spawns_with_context(
                    self,
                    listener_id,
                    UninitContext::new(context.rules()).with_effects(context.effects()),
                );
            }
            crate::sim::spawn_manager::clear_all_spawn_targets(
                self,
                listener_id,
                context.rules(),
                context.effects(),
            );
        }
        // The CaptureManager forward — `0x00707B14 CALL 0x00471F90` —
        // sits inside the `if (control != 0)` block opened at
        // `0x00707AE7`, so a dive leaves mind-control links alone while
        // a death drops them. It changes nothing unless a node names
        // the expiring object, so only then is the listener handed out.
        if control == PointerExpiryControl::Uninit
            && self
                .substrate
                .entities
                .capture_manager(listener_id)
                .is_some_and(|manager| manager.victims().any(|victim| victim == expired_id))
        {
            self.substrate
                .entities
                .update_capture_manager(listener_id, |manager| {
                    manager.pointer_expired(expired_id);
                });
        }
        // The TemporalClass forward (`0x00707B34` -> `0x0071AB60`)
        // follows, outside the control test like the SpawnManager's.
        temporal_pointer_expired(
            &mut self.substrate,
            &mut self.houses,
            &mut self.power_states,
            listener_id,
            expired_id,
            context.rules(),
        );
        self.apply_call_follow_ups(context.rules(), context.effects());
        airstrike_pointer_expired(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            &self.map,
            &self.super_weapons,
            listener_id,
            expired_id,
            context.rules(),
            context.effects(),
        );
        self.apply_call_follow_ups(context.rules(), context.effects());
        // Then the Magnetron links (`0x00707B64..0x00707BAC`), also
        // outside the control test.
        self.locomotor_link_pointer_expired(
            listener_id,
            expired_id,
            context.rules(),
            context.registry(),
            context.effects(),
        );
        // Techno707BCE..707CA4 first-removes one candidate/paired
        // score and one history occurrence, outside control/allowClear.
        // This must precede the subclass Foot parasite forward.
        if let Some(entity) = self.substrate.entities.get_mut_if(listener_id, |entity| {
            entity
                .distributed_fire_references()
                .any(|id| id == expired_id)
        }) {
            entity.distributed_fire_pointer_expired(expired_id);
        }
        // FootClass::PointerExpired 0x004D998C..0x004D99CD follows the
        // Techno body: the parasite link and its forward.
        if let Some(expiry) = foot_parasite_expiry(
            &mut self.substrate.entities,
            self.session.binary_frame(),
            listener_id,
            expired_id,
            control == PointerExpiryControl::Uninit,
            context.rules(),
        ) {
            if let Some(eater) = expiry.eater {
                self.parasite_release(
                    eater,
                    ParasiteRelease::VictimExpired(expired_id),
                    context.rules(),
                    context.effects(),
                );
            }
            if expiry.unlinks {
                clear_parasite_eater(&mut self.substrate.entities, listener_id);
            }
        }
        // UnitClass::PointerExpired7446E0 runs the full Foot forward
        // first, then clears matching +6C8 at7446FF for either control
        // value. It leaves the independent +6D0 byte alone (gamemd).
        if let Some(entity) = self.substrate.entities.get_mut_if(listener_id, |entity| {
            entity.category().is_unit()
                && entity.unit_follower() == Some(expired_id)
        }) {
            entity.set_unit_follower(None);
        }
    }

    /// Publish a queued LocalPure prefix. None means published (or empty).
    /// Some(batch) is a pre-write refusal: nothing was written, ownership of the
    /// prefix is returned so the caller can replay those listeners in native
    /// ordered order. A panic after a write has started unwinds without replay.
    fn flush_local_expiry(&mut self,pending:&mut Vec<(crate::sim::entity_store::RegionalAddress,u8,LocalExpiryPlan)>)
        ->Option<Vec<(crate::sim::entity_store::RegionalAddress,u8,LocalExpiryPlan)>>{
        if pending.is_empty(){return None;}
        // Re-check the entire batch before any write. Every queued recipient
        // must be distinct, current and hand out at least one reference.
        let mut seen=std::collections::BTreeSet::new();
        let preflight=pending.iter().all(|(address,count,_)|{
            *count>0&&self.substrate.entities.regional_address_current(*address)
                &&seen.insert(address.actor())
        });
        if !preflight{
            log::warn!("local expiry ordered fallback: preflight refused {} queued listeners before write",pending.len());
            return Some(std::mem::take(pending));
        }
        match self.substrate.entities.publish_regional_reference_expiry(pending,
            |entity,plan|plan.apply(entity)){
            Some(_)=>{pending.clear();None}
            None=>{
                // publish_regional_reference_expiry validates the whole batch
                // before prepare_actor_edit or any row write; replay as ordered.
                log::warn!("local expiry ordered fallback: publisher refused {} queued listeners before write",pending.len());
                Some(std::mem::take(pending))
            }
        }
    }

    /// Replay a pre-write-refused prefix in the original listener order using
    /// the single native ordered receiver body. Presence and entity_acts are
    /// re-read after every receiver because an ordered callback may remove or
    /// alter a later listener (the caller also re-reads the current barrier).
    fn fallback_local_expiry(
        &mut self,
        failed: Vec<(crate::sim::entity_store::RegionalAddress,u8,LocalExpiryPlan)>,
        expired_owner: Option<InternedId>,
        context: &mut UninitContext<'_>,
    ) {
        let mut seen=std::collections::BTreeSet::new();
        for (address,_handouts,plan) in failed {
            let listener_id=address.actor();
            if !seen.insert(listener_id) {continue;}
            let facts=plan.facts;
            let (present,entity_acts)=self.expiry_listener_present(listener_id,ObjectKind::Entity,facts.expired_id);
            if !present {continue;}
            if !entity_acts && !cfg!(any(test, feature = "test-support")) {continue;}
            self.visit_ordered_entity_expiry(
                listener_id,
                facts.expired_id,
                facts.expired_get_coords_cell,
                facts.expired_object_alive,
                facts.expired_health,
                facts.expired_is_selling,
                expired_owner,
                facts.control,
                context,
            );
        }
    }
}

impl Simulation {
    /// What `listener` holds that its pointer-expiry forwards can change:
    /// `name` gets each id a field [`Self::notify_entity_pointer_expired`] or
    /// a forward compares (repeats possible), and the result says whether it
    /// holds an object a forward reaches whatever expires (an airstrike
    /// manager, its parasite). A superset of each forward's own test, so
    /// passing over a listener that is not the expiring object, names nothing
    /// expiring and returns false matches visiting it. A field or forward
    /// added to the broadcast must be added here too, and its writers must
    /// take the entity's `NameNote`.
    /// VERA-only: feeds the expiry-listener index (`ExpiryListeners`) so the
    /// `0x007258D0` broadcast skips entities; the listener's fields are the truth.
    pub(in crate::sim::world) fn entity_expiry_holds(
        listener: &GameEntity,
        attack_target: crate::sim::combat::TarCom,
        listener_id: u64,
        spawn_managers: &SpawnManagerStore,
        mut name: impl FnMut(u64),
    ) -> bool {
        let _ = Self::entity_expiry_names(listener, attack_target, listener_id, spawn_managers, |id| {
            name(id);
            ControlFlow::Continue(())
        });
        Self::entity_expiry_reaches_all(listener)
    }

    /// The ids [`Self::entity_expiry_holds`] names, to `name` until it breaks.
    fn entity_expiry_names(
        listener: &GameEntity,
        attack_target: crate::sim::combat::TarCom,
        listener_id: u64,
        spawn_managers: &SpawnManagerStore,
        mut name: impl FnMut(u64) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        listener.held_anims().try_for_each(&mut name)?;
        for target in [
            attack_target.target(),
            listener.seldom.suspended_attack_target.target(),
            listener.archive_target(),
        ] {
            if let Some(TargetKind::Entity(id)) = target {
                name(id)?;
            }
        }
        listener
            .seldom
            .radio_contacts
            .iter_live()
            .try_for_each(&mut name)?;
        listener
            .building
            .tesla_charge
            .chargers()
            .iter()
            .copied()
            .try_for_each(&mut name)?;
        if let Some(cargo) = listener.passenger_role().cargo() {
            cargo.passengers().iter().copied().try_for_each(&mut name)?;
        }
        listener
            .passenger_role()
            .occupants()
            .ids()
            .iter()
            .copied()
            .try_for_each(&mut name)?;
        let navigation = &listener.navigation;
        navigation
            .suspended_nav_com()
            .iter()
            .chain(navigation.nav_com().iter())
            .chain(navigation.nav_queue().iter())
            .chain(navigation.nav_list().iter())
            .filter_map(|target| target.object_id())
            .try_for_each(&mut name)?;
        [
            listener.unit_follower(),
            listener.passenger_role().inside_transport_id(),
            listener.passenger_role().transporter(),
            listener.pending_entry(),
            listener.seldom.spawn_owner_id.owner(),
            listener.seldom.fire_particle_system.system(),
            listener.seldom.spark_particle_system.system(),
            listener.seldom.railgun_particle_system.system(),
            listener.seldom.damage_smoke_system_id.system(),
            listener.ammo().and_then(|ammo| ammo.dock()),
            listener
                .building
                .pending_c4_detonation
                .pending()
                .and_then(|pending| pending.source_entity_id()),
            listener.lift().target(),
            listener.lift().source(),
            listener.seldom.drop_credit.manipulated_by(),
            listener.building.building_light.light(),
            listener.building.natural_particle_system.system(),
            listener.building.destroy_smoke_particle_system.system(),
        ]
        .into_iter()
        .flatten()
        .try_for_each(&mut name)?;
        listener
            .seldom
            .mega_mission
            .referenced_ids()
            .try_for_each(&mut name)?;
        listener
            .distributed_fire_references()
            .try_for_each(&mut name)?;
        // The SpawnManager, CaptureManager and TemporalClass forwards act on
        // the listener's own expiry and on the ids they hold.
        if spawn_managers.records().len() != 0
            && let Some(manager) = spawn_managers.get(listener_id)
        {
            manager.expiry_names().try_for_each(&mut name)?;
        }
        if let Some(manager) = listener.capture_manager() {
            manager.victims().try_for_each(&mut name)?;
        }
        listener
            .temporal()
            .warp_target()
            .into_iter()
            .try_for_each(name)
    }

    /// Whether `listener` holds an object a forward reaches whatever expires:
    /// an airstrike manager, its parasite.
    fn entity_expiry_reaches_all(listener: &GameEntity) -> bool {
        listener.seldom.airstrike.owns_manager() || listener.parasite().eater().is_some()
    }

    /// Whether the pointer-expiry forwards an entity listener receives can
    /// change anything for `expired_id`: the listener is the expiring object,
    /// or [`Self::entity_expiry_holds`] names `expired_id` or says it acts on
    /// every expiry. The walk stops at the first match.
    pub(in crate::sim::world) fn entity_expiry_listener_acts(
        listener: &GameEntity,
        attack_target: crate::sim::combat::TarCom,
        listener_id: u64,
        expired_id: u64,
        spawn_managers: &SpawnManagerStore,
    ) -> bool {
        listener_id == expired_id
            || Self::entity_expiry_reaches_all(listener)
            || Self::entity_expiry_names(listener, attack_target, listener_id, spawn_managers, |id| {
                if id == expired_id {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
            .is_break()
    }
}

/// Each RNG stream's cursor, which every draw moves.
#[cfg(any(test, feature = "test-support"))]
fn rng_cursors(rng: &SimRng, main_rng: &SimRng, mapgen_rng: &SimRng) -> [(u8, i32, i32); 3] {
    [
        rng.logical_state(),
        main_rng.logical_state(),
        mapgen_rng.logical_state(),
    ]
    .map(|view| (view.disabled, view.index_a, view.index_b))
}

/// Represented entries in global ObjectClass construction order, each
/// with the store it lives in. Stable IDs are monotonic and never reused,
/// so merging the separate Rust stores by ID reproduces the native
/// registration order without walking holes left by already-finalized
/// objects, and an ID's store never changes.
///
/// gamemd-derived: active YR `ObjectClass` construction/destruction at
/// `0x005F3900` / `0x005F3B80` maintains the listener roster in object
/// construction order. Of the entities, it lists `entities` (ascending).
/// Test builds visit this roster; production builds visit the listeners
/// the expiry index finds, in the same order.
#[cfg(any(test, feature = "test-support"))]
fn removal_listener_order(
    anims: &AnimStore,
    particle_systems: &ParticleSystemStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    smudge_grid_slot: &Option<SmudgeGrid>,
    entities: Vec<u64>,
) -> Vec<(u64, ObjectKind)> {
    let mut listeners = Vec::new();
    for kind in ObjectKind::ALL {
        match kind {
            ObjectKind::Entity => listeners.extend(entities.iter().map(|&id| (id, kind))),
            ObjectKind::Anim => {
                listeners.extend(anims.iter().map(|(&id, _)| (id, kind)));
            }
            ObjectKind::ParticleSystem => {
                listeners.extend(particle_systems.iter().map(|(&id, _)| (id, kind)))
            }
            ObjectKind::Projectile => {
                listeners.extend(projectiles.iter().map(|(&id, _)| (id, kind)));
            }
            ObjectKind::Wave => {
                listeners.extend(waves.iter().map(|(&id, _)| (id, kind)));
            }
            ObjectKind::Terrain => {
                listeners.extend(terrain_objects.objects().keys().map(|&id| (id, kind)));
            }
            ObjectKind::Smudge => {
                if let Some(grid) = smudge_grid_slot {
                    listeners.extend(grid.objects().map(|(id, _)| (id, kind)));
                }
            }
            // ObjectClass's PointerExpired (`0x005F5230`), which these
            // inherit, clears nothing these stores hold. A Spotlight's
            // (`0x00436A00`) runs apart, for every expiry.
            ObjectKind::VoxelAnim | ObjectKind::Particle | ObjectKind::Spotlight => {}
        }
    }
    // Each store yields its IDs in order: the run-adaptive stable sort
    // merges those runs instead of sorting from scratch.
    listeners.sort_by_key(|&(stable_id, _)| stable_id);
    debug_assert!(
        listeners.windows(2).all(|pair| pair[0].0 != pair[1].0),
        "object stable ID exists in more than one represented store"
    );
    listeners
}

impl Simulation {
    /// The detach-time targeting sweep (`0x0070D4A0`): release every object
    /// currently shooting at `target`, an object leaving play *while still
    /// alive* (`TargetKind::Entity`) or a cell (`TargetKind::Cell`, the
    /// CellClass pointer the area-damage, cliff, bridge, foundation and
    /// wall-sale callers pass).
    ///
    /// This is not the pointer-expiry broadcast. The detaching object survives —
    /// it is being sold, changing owner, teleporting, or being detached by area
    /// damage — so nothing else nulls the references pointed at it, and this is
    /// the only route by which a live-but-detached target releases its
    /// attackers. In an ordinary skirmish it fires tens of times per match:
    /// every building sale, every engineer capture, every mind-control or
    /// Psychic Beacon owner change, every Chrono Legionnaire or Chronosphere
    /// teleport.
    ///
    /// Three clauses are NOT copies of the pointer-expiry sweep and are
    /// reproduced verbatim because each is observable:
    ///
    /// 1. **Descending stable-ID iteration.** The native walk runs the global
    ///    techno vector from its last entry down to its first. When two objects
    ///    share the detaching target, the higher ID's class target/destination
    ///    setters run first. Restore does not itself dispatch mission AI.
    /// 2. **Restore runs first, with no suspended-mission pre-check.** The
    ///    expiry sweep asks whether a mission is suspended and clears the target
    ///    before restoring; this one restores unconditionally and clears after.
    /// 3. **The target clear is conditional on the Restore not having replaced
    ///    the target.** A successful Restore re-installs the archived target, and
    ///    the null-out then does not run.
    ///
    /// The native sweep has callers in area damage, building sale, owner change,
    /// building placement and teleportation. The represented area-damage,
    /// cliff, owner-change, bridge, wall-sale and teleport (`0x007193C7`)
    /// callers share this owner.
    ///
    /// After the Restore an aircraft now on Patrol restarts it
    /// (`0x0070D513..0x0070D532`, [`crate::sim::aircraft::restart_patrol_after_restore`]).
    ///
    /// The receipt holds only the test log of a cell's detaches.
    pub(crate) fn stop_all_targeting_target(
        &mut self,
        target: TargetKind,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> TargetingSweepReceipt {
        // VERA-only: the sweep releases a batched target scan's pick as it
        // does a TarCom (`techno_ai::scan_batch`).
        if let TargetKind::Entity(target_id) = target {
            release_batched_scan_pick(&mut self.scan_batch, target_id);
        }
        #[cfg(any(test, feature = "test-support"))]
        let mut cell_detaches = Vec::new();
        let mut listeners = EntityStore::descending_ids(|_| true);
        while let Some(listener_id) = listeners.next(&self.substrate.entities) {
            if let TargetKind::Entity(target_id) = target
                && airstrike_detach_preserves_target(&self.substrate, listener_id, target_id)
            {
                continue;
            }
            if !listener_targets(
                &self.substrate.entities,
                self.map.resolved_terrain.as_ref(),
                listener_id,
                target,
            ) {
                continue;
            }

            // Native Restore cannot fail. VERA's preflight can refuse it
            // (see the expiry receiver's Restore below); the sweep carries on.
            let restored = self
                .mission_restore_represented(listener_id, rules, effects)
                .unwrap_or_else(|error| {
                    log::error!("detach sweep: listener {listener_id} kept its override: {error}");
                    false
                });
            // `0x0070D513..0x0070D532`, whatever the Restore did.
            if let Some((listener, mission)) =
                self.substrate.entities.get_mut_with_mission(listener_id)
            {
                crate::sim::aircraft::restart_patrol_after_restore(listener, mission);
            }

            let target_cleared = listener_targets(
                &self.substrate.entities,
                self.map.resolved_terrain.as_ref(),
                listener_id,
                target,
            );
            if target_cleared {
                self.assign_target_represented(listener_id, None, rules, effects)
                    .expect("detach sweep listener remains present for the target clear");
            }

            let _ = restored;
            #[cfg(any(test, feature = "test-support"))]
            if matches!(target, TargetKind::Cell(..)) {
                cell_detaches.push(crate::sim::combat::combat_aoe::CellTargetDetach {
                    listener_id,
                    restored,
                    cleared: target_cleared,
                });
            }
            #[cfg(any(test, feature = "test-support"))]
            if let TargetKind::Entity(detach_id) = target {
                trace_lifecycle_for_test(
                    &mut self.lifecycle_test_events,
                    LifecycleTestEvent::DetachTargetingSweepVisited {
                        detach_id,
                        listener_id,
                        restored,
                        target_cleared,
                    },
                );
            }
        }
        self.team_script_vm
            .detach_target(target, self.map.resolved_terrain.as_ref());
        TargetingSweepReceipt {
            #[cfg(any(test, feature = "test-support"))]
            cell_detaches,
        }
    }

    /// The sweep ([`Self::stop_all_targeting_target`]) for the object
    /// `detach_id`, its receipt dropped, as the owner-change, teleport and
    /// Chronosphere callers make it.
    #[cfg(test)]
    pub(crate) fn stop_all_targeting_on_detach(
        &mut self,
        detach_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        self.stop_all_targeting_target(TargetKind::Entity(detach_id), rules, effects);
    }

    /// The sweep ([`Self::stop_all_targeting_target`]) for the cell
    /// `(rx, ry)`, as the area-damage, cliff, bridge, foundation and
    /// wall-sale callers make it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn stop_all_targeting_cell(
        &mut self,
        rx: u16,
        ry: u16,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> TargetingSweepReceipt {
        self.stop_all_targeting_target(TargetKind::Cell(rx, ry), rules, effects)
    }
}

/// Match the retained target identity, preserving Cell/Techno distinction.
/// The detach sweep `0x0070D4A0`'s TarCom test `CMP [ESI+0x2B4]` (`0x0070D539`).
fn listener_targets(
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    listener_id: u64,
    target: TargetKind,
) -> bool {
    entities
        .attack_target_of(listener_id)
        .is_some_and(|held| {
            //70D539 compares pointers, including fixed512 aliases and
            //the one shared Dummy. Reading an already held Cell never
            //restamps that Dummy's current coordinate.
            if let (TargetKind::Cell(..), TargetKind::Cell(..), Some(terrain)) =
                (held, target, resolved_terrain)
            {
                held.cell_identity(terrain) == target.cell_identity(terrain)
            } else {
                held == target
            }
        })
}

impl Simulation {
    /// Infantry PerCell repair519D17..519D36 calls each registered Infantry
    /// +28(hut,false) in descending construction order. The hut survives;
    /// this is not the global ObjectClass removal broadcast. Actual Infantry
    /// +28 is51AA10 -> Foot4D9960 -> Techno7077C0. Its extra +6C0 clear
    /// compares an InfantryType pointer with the hut and cannot match.
    pub(crate) fn expire_infantry_bridge_hut_targets(
        &mut self,
        hut_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        // Infantry ctor517B34 appends to its type registry. Represented
        // PointerExpired receivers do not construct/delete registry entries;
        // stable construction IDs therefore preserve its descending cursor.
        let mut listeners =
            EntityStore::descending_ids(|category| category.is_infantry());
        while let Some(listener_id) = listeners.next(&self.substrate.entities) {
            let Some((hut, hut_hot)) = self.substrate.entities.get_with_hot(hut_id) else {
                return;
            };
            let facts = (
                object_get_coords_cell(hut),
                hut_hot.status().is_object_alive(),
                hut_hot.health().current(),
                hut_hot.mission().current().known() == Some(crate::sim::mission::MissionType::Selling),
                hut.owner(),
            );
            self.notify_entity_pointer_expired(
                listener_id,
                hut_id,
                facts.0,
                facts.1,
                facts.2,
                facts.3,
                Some(facts.4),
                PointerExpiryControl::DetachAll,
                rules,
                effects,
            );
            // Techno707B24 forwards this manager independently of control;
            // its PointerExpired arm's tail runs here.
            if let Some(tail) = crate::sim::spawn_manager::notify_pointer_expired(
                &mut self.substrate,
                &self.kamikaze,
                self.session.binary_frame(),
                listener_id,
                hut_id,
            ) {
                if tail == SpawnExpiryTail::KillAllSpawns {
                    crate::sim::spawn_manager::kill_all_spawns_with_context(
                        self,
                        listener_id,
                        UninitContext::new(rules).with_effects(effects),
                    );
                }
                crate::sim::spawn_manager::clear_all_spawn_targets(
                    self,
                    listener_id,
                    rules,
                    effects,
                );
            }
        }
    }

    /// Techno70F770 and the identical PointerExpired7079D1..7A28 arm
    /// shorten the passive targeting timer (+180/+188), never weapon rearm.
    /// The native priority bracket A8E7AC suppresses both the draw and write.
    /// Original controls: infantry_deploy_action.json's reload rows.
    pub(crate) fn shorten_passive_scan_timer(&mut self, id: u64) -> bool {
        shorten_passive_scan_timer(
            &mut self.substrate.entities,
            self.object_placement_scope.depth(),
            &mut self.scenario_rng,
            self.session.binary_frame(),
            id,
        )
    }
}

/// Techno70F770 and the identical PointerExpired7079D1..7A28 arm
/// shorten the passive targeting timer (+180/+188), never weapon rearm.
/// The native priority bracket A8E7AC suppresses both the draw and write.
/// Original controls: infantry_deploy_action.json's reload rows.
pub(crate) fn shorten_passive_scan_timer(
    entities: &mut EntityStore,
    object_placement_scope_depth: u32,
    rng: &mut SimRng,
    binary_frame: u32,
    id: u64,
) -> bool {
    let now = binary_frame;
    if object_placement_scope_active(object_placement_scope_depth)
        || entities
            .passive_scan(id)
            .is_none_or(|scan| scan.timer().remaining(now) <= 10)
    {
        return false;
    }
    let delay = rng.next_range_u32_inclusive(4, 8);
    entities
        .passive_scan_mut(id)
        .expect("queried passive timer owner remains present")
        .arm_timer(now, delay);
    true
}

impl Simulation {
    /// The broadcast passes over listeners that
    /// [`Self::entity_expiry_listener_acts`] rejects, so a field compared here
    /// must be named or flagged by [`Self::entity_expiry_holds`] too, and its
    /// writers must take the entity's `NameNote`. That enumeration may read
    /// only the listener: the expiry index re-reads an entity only once a
    /// writer noted it, it was stored or removed, or the store's log cannot
    /// say which changed (`EntityStore::take_unread_names`).
    pub(in crate::sim::world) fn notify_entity_pointer_expired(
        &mut self,
        listener_id: u64,
        expired_id: u64,
        // The expiring object's `ObjectClass::GetCoords` cell, which
        // `TechnoClass::PointerExpired` hands to `SensorCountForHouse` when it
        // computes `allowClear` on the `Detach_All` control.
        expired_get_coords_cell: Option<(u16, u16)>,
        expired_object_alive: bool,
        expired_health: i32,
        expired_is_selling: bool,
        expired_owner: Option<InternedId>,
        control: PointerExpiryControl,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        // ObjectClass::PointerExpired5F5268 clears +88 regardless of control.
        if self
            .substrate
            .entities
            .get(listener_id)
            .is_some_and(|listener| listener.parachute_animation() == Some(expired_id))
        {
            self.substrate
                .entities
                .get_mut(listener_id)
                .unwrap()
                .parachute_animation_expired(expired_id);
        }
        let Some((listener, listener_hot)) = self.substrate.entities.get_with_hot(listener_id) else {
            return;
        };
        let current_target_matches = listener_hot
            .attack_target()
            .target()
            .is_some_and(|target| matches!(target, TargetKind::Entity(id) if id == expired_id));
        let listener_owner = listener.owner();
        let listener_mission = listener_hot.mission();
        let mission_is_suspended =
            listener_mission.suspended() != crate::sim::mission::MissionId::NONE;
        // What the radio and cargo clears below would change. A listener is
        // handed out mutably only when something changes: every hand-out
        // enters the store's touch logs, and most listeners hold no
        // reference to the expiring object.
        let head=ExpiryHead::plan(listener,expired_id,control);

        // `TechnoClass::PointerExpired @ 0x007077C0`, the `allowClear` local
        // (`[ESP+0x24]`): it starts true and is cancelled only on the
        // `Detach_All` control, when the expiring object is a Techno and the
        // RECEIVER's own house already holds a sensor count on that object's
        // cell — `0x00707994 CALL 0x004870D0`. The Techno half of that guard is
        // `AbstractFlags +0x14` bit 0, ORed in for every object by
        // `TechnoClass__Constructor @ 0x006F3228` and therefore true of every
        // `GameEntity`. Terrain retains the Object flags without that bit,
        // so its expiry never asks the sensor guard. `allowClear` gates both the
        // Target (`+0x2B4`) clear at `0x007079AD` and the `+0x2B8` clear at
        // `0x00707A7A`.
        let allow_clear = match control {
            PointerExpiryControl::Uninit => true,
            PointerExpiryControl::DetachAll => {
                !self.substrate.entities.contains(expired_id)
                    || !expired_get_coords_cell.is_some_and(|(rx, ry)| {
                        self.fog.has_sensor_for_house(listener_owner, rx, ry)
                    })
            }
        };
        // `0x007079B7..0x007079CB`: on the same control the Target clear is
        // additionally skipped when the expiring object's `GetOwner` (vslot
        // `+0x3C`) equals the receiver's `+0x21C`, so a diving submarine never
        // drops its own house's shooters.
        let same_owner_exempt =
            control == PointerExpiryControl::DetachAll && expired_owner == Some(listener_owner);
        let clears_current_target = current_target_matches && allow_clear && !same_owner_exempt;

        // `0x007079D1..0x00707A0D`: the re-arm sits INSIDE the guarded arm,
        // ahead of `Assign_Target(NULL)`, so a receiver that keeps its target
        // spends no Scenario draw. An already-expired timer (`elapsed >=
        // duration`) skips the block entirely, which `remaining()`'s clamp to 0
        // reproduces.
        if clears_current_target {
            shorten_passive_scan_timer(
                &mut self.substrate.entities,
                self.object_placement_scope.depth(),
                &mut self.scenario_rng,
                self.session.binary_frame(),
                listener_id,
            );
        }
        if head.writes()&&let Some(listener)=self.substrate.entities.get_mut(listener_id){
            head.apply(listener,expired_id);
        }

        if clears_current_target {
            self.assign_target_represented(listener_id, None, rules, effects)
                .expect("expiry listener remains present");
            if mission_is_suspended {
                // Native Restore (`0x00707A51`) cannot fail. VERA's is one
                // transaction whose preflight refuses when a class setter's
                // inputs are missing: an archived NavCom naming no object, no
                // overlay table for a Teleport destination. Residual: the
                // listener then keeps its override mission with the target
                // cleared, until its next mission change. Rare; the broadcast
                // carries on instead of stopping the game.
                if let Err(error) = self.mission_restore_represented(listener_id, rules, effects) {
                    log::error!("expiry: listener {listener_id} kept its override: {error}");
                }
                // `0x00707A51..0x00707A6C`.
                if let Some((listener, mission)) =
                    self.substrate.entities.get_mut_with_mission(listener_id)
                {
                    crate::sim::aircraft::restart_patrol_after_restore(listener, mission);
                }
            }
        }

        // Decide every clear from a read, then hand the listener out mutably
        // only when one applies (see `drops_contact`). Re-read the hot row so
        // `mission` reflects any `mission_restore_represented` commit above.
        let Some((listener, listener_hot)) = self.substrate.entities.get_with_hot(listener_id) else {
            return;
        };
        // `+0x2B8` is cleared on an exact match under `allowClear` alone — the
        // same-owner exemption applies only to `+0x2B4`.
        let tail=ExpiryTail::plan(listener,listener_hot,ExpiryFacts{
            expired_id,expired_get_coords_cell,expired_object_alive,expired_health,expired_is_selling,
            control,placement_active:object_placement_scope_active(self.object_placement_scope.depth()),
        },allow_clear);
        if tail.writes(){
            let listener=self.substrate.entities.get_mut(listener_id).expect("expiry listener read above");
            tail.apply(listener,expired_id,expired_get_coords_cell);
        }
    }

    /// ObjectClass::Detach_From_All_Lists represented listener broadcast.
    ///
    /// The callback pass runs before removing the target from its store.
    /// A never-Fired Bullet is still in Limbo; ordinary Object UnInit reaches
    /// this boundary while its target is alive and marked. Listener UnInit may
    /// queue deletion, but final erasure waits for the common drain, retaining
    /// the construction-order cursor through nested callbacks.
    ///
    /// gamemd-derived: active YR `DispatchPointerExpiredCleanup @ 0x007258D0`
    /// is called directly by `ObjectClass__UnInit @ 0x005F65F0` and by
    /// `ObjectClass::Detach_All @ 0x005F5280` (the killing hit's Destroy, the
    /// virtual Conceal path and the Stun).
    /// Every listener uses the live MapClass authority, including when a receiver
    /// has temporarily lent that grid through UninitContext. The remaining arms
    /// read the object's liveness, health and mission from the same world.
    pub(crate) fn notify_pointer_expired(&mut self, expired_id: u64, context: UninitContext<'_>) {
        // A VoxelAnim (WhatAmI 0x29, `0x0074AB20`) takes the generic arm at
        // `0x00725925` too, which reaches every particle system, so an
        // AttachedSystem's owner hears of the anim's death.
        if !self.substrate.spotlights.contains_key(expired_id)
            && !self.substrate.entities.contains(expired_id)
            && !self.substrate.voxel_anims.contains_key(expired_id)
            && !self.substrate.particle_systems.contains_key(expired_id)
            && self
                .substrate
                .particle_systems
                .detached_particle(expired_id)
                .is_none()
            && !self.terrain_objects.objects().contains_key(&expired_id)
            && self.projectiles.get(expired_id).is_none()
            && self
                .map
                .smudge_grid
                .as_ref()
                .and_then(|grid| grid.object(expired_id))
                .is_none()
        {
            return;
        }

        #[cfg(any(test, feature = "test-support"))]
        if let Some(tree) = self.terrain_objects.objects().get(&expired_id) {
            self.trace_lifecycle_for_test(LifecycleTestEvent::TerrainExpiryBoundary {
                stable_id: expired_id,
                cell: tree.cell(),
                indexed: self.terrain_objects.cell_index().get(&tree.cell()) == Some(&expired_id),
                in_logic: self.in_logic_vector(expired_id),
                live: tree.is_live(),
            });
        }

        // gamemd-derived: the House pointer-expiry handler reached by this
        // synchronous broadcast stable-removes a BuildConst Building while it
        // is still alive, marked, and resolvable. Keeping the House mutation
        // at this callback boundary also covers direct UnInit/destruction;
        // Conceal's already-limbo return never reaches it.
        Self::remove_build_const_from_owner(&self.substrate, &mut self.houses, expired_id);
        Self::remove_house_base_membership(&self.substrate, &mut self.houses, expired_id);
        self.broadcast_pointer_expired(expired_id, PointerExpiryControl::Uninit, context);
    }

    /// For a test: the control-0 announcement ([`announce_detach_all`]) as
    /// `FootClass::Crash` makes it, applied right after.
    #[cfg(any(test, feature = "test-support"))]
    pub fn detach_all_pointer_expired(
        &mut self,
        expired_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        announce_detach_all(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            expired_id,
            None,
        );
        self.apply_call_follow_ups(rules, effects);
    }
}

/// `DispatchPointerExpiredCleanup @ 0x007258D0` with control **0**, as
/// `FootClass::Crash` calls it directly (`0x004DED4F`), for a stored
/// object. `Detach_All(false)` ([`Simulation::detach_all`]) ends with the same
/// announcement. It runs the same `TechnoClass::PointerExpired` body as
/// the UnInit path over the same registered-object roster. The detaching
/// object survives, so no House-side BuildConst removal happens here. The
/// broadcast is the caller's last act ([`CallFollowUp::DetachAllExpired`]),
/// which its world caller applies right after the call.
///
/// **The non-Techno listeners on that roster are control-INSENSITIVE**, read
/// this session and no longer a residual:
///
/// * `WaveClass::PointerExpired @ 0x0075F610` (vtable `0x007F6BF4 + 0x28`)
///   and `ParticleSystemClass::PointerExpired @ 0x0062FE90` branch on the
///   control only inside the inherited `ObjectClass` call.
/// * `AnimClass`'s `+0x28` override is `0x00425150` (vtable
///   `0x007E3354 + 0x28`; its only xref is that slot). It too forwards the
///   control to `ObjectClass::PointerExpired` and takes no further branch on
///   it.
/// * `BulletClass::PointerExpired @ 0x004684E0` branches on the control only
///   for its trailing global-vector erase; the `+0x10C` target repair that
///   substitutes `Get_CellClass` at the expired object's last cell — the arm
///   `ProjectileStore::pointer_expired` receives — is unguarded.
/// * `ObjectClass::PointerExpired @ 0x005F5230` gates the `+0x30`
///   successor relink on a nonzero control. Terrain's retained cell
///   subsequence follows that gate through the same listener index.
///
/// So a torpedo already in flight at a diving submarine falling to the sub's
/// last cell instead of tracking it is native behavior, not an approximation.
///
/// The victim's FootClass parasite forward is control-insensitive too, so a
/// cloaking host releases its parasite; the rules place the released owner.
/// `facing`: the reveal direction the caller's lifecycle context carries.
pub(in crate::sim::world) fn announce_detach_all(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    expired_id: u64,
    facing: Option<u8>,
) {
    if entities.contains(expired_id) {
        call_follow_ups.push(CallFollowUp::DetachAllExpired {
            id: expired_id,
            facing,
        });
    }
}

/// Teleport Process7193CC..7193F4 calls Bullet::LoseTarget468430 on every
/// matching Bullet in reverse construction order, including non-Logic
/// bullets. Stable IDs retain that construction order in the store.
pub(crate) fn lose_projectile_targets(
    entities: &EntityStore,
    spotlights: &SpotlightStore,
    particle_systems: &ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    object_placement_scope_depth: u32,
    projectiles: &mut ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    target_id: u64,
    rules: &RuleSet,
) {
    if !projectiles
        .iter()
        .any(|(_, bullet)| bullet.target().object_id() == Some(target_id))
    {
        return;
    }
    // Every matching Bullet queries the same unchanged object. Resolve
    // once: no RNG/timer writes occur, and repeated dummy stamps agree.
    let replacement = projectile_lost_target(
        entities,
        spotlights,
        particle_systems,
        interner,
        terrain_objects,
        object_placement_scope_depth,
        terrain,
        smudge_grid,
        target_id,
        UninitContext::new(rules),
    );
    projectiles.lose_targets(target_id, replacement);
}

/// Shared target repair in LoseTarget468430 and PointerExpired468517.
/// Both read +48, pack signed cells, then test A8E7AC, IsInAir, and the
/// empty-cell sentinel before Map5657A0. The map owns aliasing and Dummy.
fn projectile_lost_target(
    entities: &EntityStore,
    spotlights: &SpotlightStore,
    particle_systems: &ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    object_placement_scope_depth: u32,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    target_id: u64,
    context: UninitContext<'_>,
) -> ProjectileTarget {
    let entity_with_status = entities.get_with_status(target_id);
    // NPATCH (NPExt bug-fix changelog item 99, issue #2951): a dying or
    // docking aircraft is low, so native's repair substitutes the pad's
    // ground cell and the missile flew into the airbase. The repair
    // loses the target instead — the pad takes no stray damage. The dock
    // test is the home pad (Aircraft+0x6CC), which the factory exit sets
    // (`0x0044404D`) and only Find_Docking_Bay or PointerExpired clears,
    // so it covers any padded aircraft not in the air, parked or taking
    // off too; an aircraft in the air already loses the target below.
    if context.rules().drops_expired_low_aircraft_target()
        && let Some((entity, status)) = entity_with_status
        && entity.category().is_aircraft()
        && (status.is_dying() || entity.ammo().is_some_and(|ammo| ammo.dock().is_some()))
    {
        return ProjectileTarget::None;
    }
    let entity = entity_with_status.map(|(entity, _)| entity);
    let xy = entity
        .map(crate::sim::movement::ground_pose::object_center_xy)
        .or_else(|| {
            particle_systems
                .get(target_id)
                .map(|system| [system.coords().x, system.coords().y])
        })
        .or_else(|| {
            terrain_objects.objects().get(&target_id).map(|tree| {
                let coord = tree.world_coord();
                [coord.x, coord.y]
            })
        })
        .or_else(|| {
            smudge_grid?
                .object(target_id)
                .map(|smudge| [smudge.location().x, smudge.location().y])
        })
        .or_else(|| spotlight_object_coord(spotlights, target_id).map(|[x, y, _]| [x, y]));
    let Some([x, y]) = xy else {
        return ProjectileTarget::None;
    };
    let (rx, ry) = (
        crate::util::lepton::lepton_to_cell_packed(x),
        crate::util::lepton::lepton_to_cell_packed(y),
    );
    if object_placement_scope_active(object_placement_scope_depth)
        || entity_with_status.is_some_and(|(entity, status)| {
            crate::sim::movement::air_movement::is_high_flying(
                entity,
                status,
                resolved_terrain,
                Some((context.rules(), interner)),
            )
        })
        || terrain_objects
            .objects()
            .get(&target_id)
            .is_some_and(|tree| tree.is_in_air(resolved_terrain))
        || (rx, ry) == NULL_TARGET_CELL_SENTINEL
    {
        return ProjectileTarget::None;
    }
    // Real worlds query MapClass and retain its returned identity.
    ProjectileTarget::looked_up_cell(resolved_terrain, rx as u16, ry as u16)
}

impl Simulation {
    /// Anim4's dedicated holder announcement725A16..725A4C, before Anim
    /// conceal/removal (UnInit42561F, destructor422906). It does not enter
    /// the generic Object/bomb/factory/team broadcast. This dispatches the
    /// Bullet, Parasite and Ares EMP-holder subsets; Building receivers stay at their existing boundaries,
    /// including their distinct ordinary-UnInit versus scalar slot handling.
    #[cfg(test)]
    pub(crate) fn notify_anim_pointer_expired(&mut self, expired_id: u64) {
        notify_anim_pointer_expired(
            &mut self.substrate,
            &mut self.projectiles,
            &mut self.expiry_listeners,
            &mut self.alpha_shapes,
            expired_id,
        )
    }
}

/// Anim4's dedicated holder announcement725A16..725A4C, before Anim
/// conceal/removal (UnInit42561F, destructor422906). It does not enter
/// the generic Object/bomb/factory/team broadcast. This dispatches the
/// Bullet, Parasite and Ares EMP-holder subsets; Building receivers stay at their existing boundaries,
/// including their distinct ordinary-UnInit versus scalar slot handling.
pub(crate) fn notify_anim_pointer_expired(
    substrate: &mut ObjectSubstrate,
    projectiles: &mut ProjectileStore,
    expiry_listeners: &mut ExpiryListeners,
    alpha_shapes: &mut AlphaShapes,
    expired_id: u64,
) {
    if !substrate.anims.contains_key(expired_id) {
        return;
    }
    // Only an Ares Anim shape joins these listeners
    // (`AlphaShapeClass_CTOR_Anims`); it touches no other listener's state.
    alpha_shapes.anim_pointer_expired(expired_id);
    // VERA-only: each callback below clears only its own entity's fields
    // that name the Anim (`GameEntity::held_anims`) and draws nothing, so
    // visiting just the entities the anim-holder index finds, ascending,
    // changes exactly what visiting every entity would.
    let holders = substrate.entities.take_anim_holders(expired_id);
    // The holder set is complete for this dedicated callback. A refused
    // physical batch performs no hand-outs; execute the original ordered
    // receivers in that case. The index removal above is shared by both.
    let published = holders.len() > 1 && substrate.entities.regional_storage_enabled()
        && holders.iter().map(|&id| substrate.entities.regional_address(id))
            .collect::<Option<Vec<_>>>()
            .is_some_and(|addresses| substrate.entities
                .publish_regional_anim_expiry(&addresses, expired_id).is_some());
    if !published {
        for owner in holders {
            substrate.entities.expire_held_anim_for(owner, expired_id);
        }
    }
    let acting = expiry_listeners.projectiles_reached_by(&mut *projectiles, expired_id);
    if crate::sim::live_read_check_enabled() {
        let expected: Vec<u64> = projectiles
            .iter()
            .filter(|(_, bullet)| bullet.expiry_names().contains(&Some(expired_id)))
            .map(|(&id, _)| id)
            .collect();
        assert_eq!(
            acting, expected,
            "Anim expiry listeners diverged from a live read"
        );
    }
    for id in acting {
        // A held Anim cannot be a Techno/terrain target or firer. The
        // expired RTTI is Anim4, so the Scalable Bullet arm stays off.
        projectiles
            .pointer_expired(id, expired_id, ProjectileTarget::None, false)
            .expect("indexed Bullet remains stored during Anim expiry");
    }
}

/// The pointer-expiry listener index, with the stores it reads.
fn expiry_listener_index<'w>(
    entities: &'w mut EntityStore,
    anims: &'w mut AnimStore,
    particle_systems: &'w mut ParticleSystemStore,
    terrain_objects: &'w mut TerrainObjectStore,
    projectiles: &'w mut ProjectileStore,
    waves: &'w mut WaveStore,
    spawn_managers: &'w SpawnManagerStore,
    expiry_listeners: &'w mut ExpiryListeners,
) -> (&'w mut ExpiryListeners, ListenerStores<'w>) {
    (
        &mut *expiry_listeners,
        ListenerStores {
            entities: &mut *entities,
            anims: &mut *anims,
            particle_systems: &mut *particle_systems,
            projectiles: &mut *projectiles,
            waves: &mut *waves,
            terrain: &mut *terrain_objects,
            spawn_managers: &*spawn_managers,
        },
    )
}

impl Simulation {
    pub(in crate::sim::world) fn broadcast_pointer_expired(
        &mut self,
        expired_id: u64,
        control: PointerExpiryControl,
        mut context: UninitContext<'_>,
    ) {
        // Both halves of an active drain link drop whenever either side detaches
        // (including cloaking/limbo) or expires permanently.
        self.clear_drain_links_on_expiry(expired_id, context.rules);
        // VERA-only: a batched target scan holds its pick across the turns
        // before its scanner's as a TarCom does (`techno_ai::scan_batch`).
        release_batched_scan_pick(&mut self.scan_batch, expired_id);
        // `AlphaShapeClass::PointerExpired @ 0x00420E70` listens whatever the
        // control and touches no other listener's state, so its place among
        // the listeners changes nothing.
        self.alpha_shapes.pointer_expired(expired_id);
        // `0x0072590E..0x0072591F`: whatever the control, an expiring
        // ParticleSystem that is the gas cloud clears that global first.
        self.substrate
            .particle_systems
            .expire_gas_cloud_system(expired_id);
        // A muzzle flash on a LimboLaunch firer ends before its
        // projectile reaches the victim, including the squid's grab.
        self.substrate.anims.presented_pointer_expired(expired_id);
        // VERA-only: the presentation particle systems that name the object,
        // which the listener index leaves out, run the same callback a shared
        // one's entry does. Nothing in the simulation reads them.
        self.substrate
            .particle_systems
            .presented_pointer_expired(expired_id);
        // `DispatchPointerExpiredCleanup @ 0x007258D0` calls
        // `BombListClass::PointerGotInvalid @ 0x00439150` after its listener
        // loop (0x00725961) whatever the control, so a cloaking planter loses
        // its bombs' credit as a removed one does. No listener reads a planter,
        // so running it first changes nothing. Ares
        // AnnounceInvalidPointer_BombCloak (10056750, hook 0x725961) skips it
        // unless the object is removed: a cloaking planter keeps its credit.
        let announce_to_bombs = !context.rules.ares() || control == PointerExpiryControl::Uninit;
        if announce_to_bombs {
            Self::bomb_planter_expired(&mut self.bombs, expired_id);
        }
        // The three listener families below compare the expired object with
        // what they hold and write only on a match. A team holds Technos and
        // the Terrain object that blocks its path, a factory its product and
        // a house the building it lost, so the end of any other object (a
        // Bullet, a Particle, a Smudge) matches nothing in them: its
        // broadcast skips their walks (VERA-only, results unchanged). A debug
        // build under the live-read check still walks, and asserts that.
        // RESIDUAL: restore checks no team target and no House+54E0, so a
        // save edited by hand can make one name such an object. Its end then
        // leaves the name where the walk cleared it, and a checked debug
        // build asserts. The game's own saves never hold one; such a team
        // would wait on an object that no longer exists.
        let expired_category = self.substrate.entities.category_of(expired_id);
        let techno = expired_category.is_some();
        let is_structure = expired_category.is_some_and(|c| c.is_structure());
        let team_object = techno || self.terrain_objects.objects().contains_key(&expired_id);
        let checked = crate::sim::live_read_check_enabled();
        // `TeamClass::PointerExpired @ 0x006EAE60`, each team a listener.
        if team_object || checked {
            let named = self
                .team_script_vm
                .pointer_expired(expired_id, control == PointerExpiryControl::Uninit);
            debug_assert!(
                team_object || !named,
                "a team named {expired_id}, which is neither a Techno nor a Terrain object"
            );
        }
        if techno || checked {
            // FactoryClass::PointerExpired4CA580 is a control-insensitive
            // listener in Dispatch7258D0. Its only mutation clears a matching
            // held product; no entity listener consumes that factory pointer.
            let mut named = self.production.factory_product_expired(expired_id);
            // `HouseClass::PointerExpired @ 0x004FB9B0`, each house a listener
            // (`0x004F5FFB`), forgets House+54E0 whatever the control. Phobos'
            // and Ares' `AnnounceInvalidPointer` hooks at this dispatcher's
            // entry (`0x7258D0`, resuming there) send a removed building to
            // every house's `HouseExt::OnDetach` / `InvalidatePointer` (Ares
            // `100052B0`), which clear the AI factory slots naming it; no
            // other listener reads them.
            // Only structures can appear in a house's lost-building or parallel
            // AI factory slots; non-structure expiry skips the per-house walk.
            if is_structure || checked {
                let slot_detach = (context.rules.phobos() || context.rules.ares())
                    && control == PointerExpiryControl::Uninit;
                for house in self.houses.values_mut() {
                    named |= house.forget_lost_building(expired_id);
                    if slot_detach {
                        named |= house
                            .ai_production_mut()
                            .forget_parallel_factory(expired_id);
                    }
                }
            }
            debug_assert!(
                techno || !named,
                "a factory or a house named {expired_id}, which is no Techno"
            );
        }
        let Some((
            expired_target_cell,
            expired_object_alive,
            expired_health,
            expired_is_selling,
            expired_owner,
        )) = self
            .substrate
            .entities
            .get_with_hot(expired_id)
            .map(|(expired, hot)| {
                (
                    object_get_coords_cell(expired),
                    hot.status().is_object_alive(),
                    hot.health().current(),
                    hot.mission().current().known()
                        == Some(crate::sim::mission::MissionType::Selling),
                    Some(expired.owner()),
                )
            })
            .or_else(|| {
                let [x, y, _] = spotlight_object_coord(&self.substrate.spotlights, expired_id)?;
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(x))
                    .ok()
                    .zip(u16::try_from(crate::util::lepton::lepton_to_cell(y)).ok());
                // ObjectCtor5F390B supplies255; the class has no Techno owner.
                Some((
                    cell,
                    spotlight_alive(&self.substrate.spotlights, expired_id)?,
                    255,
                    false,
                    None,
                ))
            })
            .or_else(|| {
                let piece = self.substrate.voxel_anims.get(expired_id)?;
                let location = piece.world_coord();
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(location.x))
                    .ok()
                    .zip(u16::try_from(crate::util::lepton::lepton_to_cell(location.y)).ok());
                // Voxel749A11 / inherited ObjectUnInit5F65F0 announce
                // this retained Object body; OwnerHouse is no Techno flag.
                Some((cell, piece.lifecycle().object_alive(), 255, false, None))
            })
            .or_else(|| {
                let system = self.substrate.particle_systems.get(expired_id)?;
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(system.coords().x))
                    .ok()
                    .zip(
                        u16::try_from(crate::util::lepton::lepton_to_cell(system.coords().y)).ok(),
                    );
                // ObjectCtor5F390B..5F3919 supplies Health=255. A System
                // has no Techno flags, selling mission or Techno owner;
                // its retained coordinates and liveness are still readable
                // during ObjectLimbo's synchronous expiry announcement.
                Some((cell, system.alive(), 255, false, None))
            })
            .or_else(|| {
                let (particle, alive) = self
                    .substrate
                    .particle_systems
                    .detached_particle(expired_id)?;
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(particle.coords().x))
                    .ok()
                    .zip(
                        u16::try_from(crate::util::lepton::lepton_to_cell(particle.coords().y))
                            .ok(),
                    );
                Some((cell, alive, 255, false, None))
            })
            .or_else(|| {
                let bullet = self.projectiles.get(expired_id)?;
                let point = bullet.position();
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(point.x))
                    .ok()
                    .zip(u16::try_from(crate::util::lepton::lepton_to_cell(point.y)).ok());
                Some((cell, true, bullet.payload().base_damage, false, None))
            })
            .or_else(|| {
                let tree = self.terrain_objects.objects().get(&expired_id)?;
                let coord = tree.world_coord();
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(coord.x))
                    .ok()
                    .zip(u16::try_from(crate::util::lepton::lepton_to_cell(coord.y)).ok());
                Some((cell, tree.object_alive(), tree.health(), false, None))
            })
            .or_else(|| {
                let smudge = self.map.smudge_grid.as_ref()?.object(expired_id)?;
                let location = smudge.location();
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(location.x))
                    .ok()
                    .zip(u16::try_from(crate::util::lepton::lepton_to_cell(location.y)).ok());
                Some((cell, smudge.object_alive(), smudge.health(), false, None))
            })
        else {
            return;
        };

        // BuildingLight436A00; Ares1004EBC0 preserves a cloaking parent's
        // link on control0, while the target clear remains unconditional.
        self.substrate.spotlights_pointer_expired(
            expired_id,
            control == PointerExpiryControl::Uninit,
            context.rules.ares(),
        );

        #[cfg(any(test, feature = "test-support"))]
        if let Some(smudge) = self
            .map
            .smudge_grid
            .as_ref()
            .and_then(|grid| grid.object(expired_id))
        {
            let location = smudge.location();
            self.trace_lifecycle_for_test(LifecycleTestEvent::SmudgeExpiryBoundary {
                stable_id: expired_id,
                native_id: smudge.native_unique_id(),
                native_cursor: self.native_unique_ids.as_ref().unwrap().current_raw(),
                object_alive: smudge.object_alive(),
                in_limbo: smudge.in_limbo(),
                health: smudge.health(),
                location: [location.x, location.y, location.z],
                pending: self.substrate.pending_delete.object_ids(),
                generic_objects: removal_listener_order(
                    &self.substrate.anims,
                    &self.substrate.particle_systems,
                    &self.terrain_objects,
                    &self.projectiles,
                    &self.waves,
                    &self.map.smudge_grid,
                    self.substrate.entities.keys_sorted(),
                )
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
                rng: [
                    self.scenario_rng.native_state_hex(),
                    self.main_rng.native_state_hex(),
                    self.mapgen_rng.native_state_hex(),
                ],
            });
        }

        // `BulletClass::PointerExpired @ 0x004684E0` performs the packed
        // `MapClass::Get_CellClass @ 0x005657A0` lookup only for a matching
        // target. Its result pointer is stored at Bullet+0x10C: an allocated
        // slot therefore remains a stable Cell target, while a miss stores the
        // one shared dummy at `0x00ABDC50`. Later `BulletClass::AI @ 0x004666E0`
        // dispatches that live pointer and observes its most recent coord stamp.

        // Most listeners hold nothing this expiry changes, and the game
        // passes over them (below). The ones that do are found up front in
        // the expiry index. Production builds list only those. Test builds
        // list every listener, each with whether the index found it, and
        // check at each one's turn that a listener it left out changes
        // nothing.
        let mut acting = self.expiry_listeners.take_reached_scratch();
        let (index, stores) = expiry_listener_index(
            &mut self.substrate.entities,
            &mut self.substrate.anims,
            &mut self.substrate.particle_systems,
            &mut self.terrain_objects,
            &mut self.projectiles,
            &mut self.waves,
            &self.substrate.spawn_managers,
            &mut self.expiry_listeners,
        );
        index.reached_by_into(stores, expired_id, &mut acting);
        if crate::sim::live_read_check_enabled() {
            let (_, stores) = expiry_listener_index(
                &mut self.substrate.entities,
                &mut self.substrate.anims,
                &mut self.substrate.particle_systems,
                &mut self.terrain_objects,
                &mut self.projectiles,
                &mut self.waves,
                &self.substrate.spawn_managers,
                &mut self.expiry_listeners,
            );
            assert_eq!(
                acting,
                ExpiryListeners::asked_of_every(&stores, expired_id),
                "the expiry listeners of {expired_id} diverged from a live read"
            );
        }
        // Original4685CC gates the Bullet callback's scalable-list arm on
        // control!=0, expired RTTI8 and its current retained type. Read once,
        // before any listener runs: RuleSet/type remain immutable through this
        // broadcast, the expiring Bullet stays stored until dtor466581 (its
        // own registered subscriber is one of the Bullets), and Unit741439
        // only enrolls a fresh returned Bullet, never this old expired
        // identity. With the arm on and the Bullet enrolled, every present
        // Bullet subscriber removes one enrolled duplicate, so production
        // builds then visit every Bullet, not only those the index finds.
        // Then retain the proven lack of further matches.
        let mut scalable_expiry_pending = control == PointerExpiryControl::Uninit
            && self
                .projectiles
                .get(expired_id)
                .and_then(|bullet| bullet.payload().projectile_type())
                .and_then(|type_id| self.interner.projectile_type(type_id, context.rules()))
                .is_some_and(|kind| kind.scalable)
            && self.projectiles.scalable_enrolled(expired_id);
        #[cfg(any(test, feature = "test-support"))]
        let listeners: Vec<(u64, ObjectKind, bool)> = {
            let found: std::collections::BTreeSet<u64> = acting.iter().map(|&(id, _)| id).collect();
            self.expiry_listeners.restore_reached_scratch(acting);
            removal_listener_order(
                &self.substrate.anims,
                &self.substrate.particle_systems,
                &self.terrain_objects,
                &self.projectiles,
                &self.waves,
                &self.map.smudge_grid,
                self.substrate.entities.keys_sorted(),
            )
            .into_iter()
            .map(|(id, kind)| (id, kind, found.contains(&id)))
            .collect()
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let merged_listeners: Option<Vec<(u64, ObjectKind, bool)>> = if scalable_expiry_pending {
            let mut listeners: Vec<(u64, ObjectKind, bool)> = acting
                .iter()
                .map(|&(id, kind)| (id, kind, true))
                .collect();
            listeners.extend(
                self.projectiles
                    .iter()
                    .map(|(&id, _)| (id, ObjectKind::Projectile, false)),
            );
            // Stable: a Bullet the index found keeps its first entry.
            listeners.sort_by_key(|&(id, ..)| id);
            listeners.dedup_by_key(|&mut (id, ..)| id);
            Some(listeners)
        } else {
            None
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let listener_count = merged_listeners.as_ref().map_or(acting.len(), Vec::len);
        #[cfg(any(test, feature = "test-support"))]
        let listener_count = listeners.len();
        let mut local_run=Vec::new();
        for listener_idx in 0..listener_count {
            #[cfg(any(test, feature = "test-support"))]
            let (listener_id, kind, found) = listeners[listener_idx];
            #[cfg(not(any(test, feature = "test-support")))]
            let (listener_id, kind, found) = match &merged_listeners {
                Some(merged) => merged[listener_idx],
                None => {
                    let (id, kind) = acting[listener_idx];
                    (id, kind, true)
                }
            };
            // A callback may have removed a later listener; an ID never
            // moves to another store. An entity listener is read once, for
            // its presence and for whether it holds anything this expiry
            // changes.
            let (mut present, mut entity_acts) = self.expiry_listener_present(listener_id, kind, expired_id);
            if !present {
                continue;
            }
            #[cfg(any(test, feature = "test-support"))]
            assert!(
                !entity_acts || found,
                "listener {listener_id} came to hold {expired_id} during its expiry broadcast; \
                 production builds leave it out"
            );

            // Queue only consecutive admitted entity visits. A different
            // object kind, recursive receiver, RNG/target clear, or even a
            // test-only pass-over visit ends the run BEFORE its callback.
            let local=if kind==ObjectKind::Entity&&found&&entity_acts{
                self.admit_local_expiry(listener_id,ExpiryFacts{
                    expired_id,expired_get_coords_cell:expired_target_cell,expired_object_alive,
                    expired_health,expired_is_selling,control,
                    placement_active:object_placement_scope_active(self.object_placement_scope.depth()),
                },&local_run)
            }else{None};
            if local.is_none() {
                if let Some(failed)=self.flush_local_expiry(&mut local_run) {
                    self.fallback_local_expiry(failed,expired_owner,&mut context);
                    let (fresh_present,fresh_acts)=self.expiry_listener_present(listener_id,kind,expired_id);
                    present=fresh_present;
                    entity_acts=fresh_acts;
                    if !present {continue;}
                }
            }

            #[cfg(any(test, feature = "test-support"))]
            if control == PointerExpiryControl::Uninit {
                let (target_alive, target_in_limbo) = self
                    .substrate
                    .entities
                    .status(expired_id)
                    .map(|status| (status.is_object_alive(), status.in_limbo()))
                    .or_else(|| {
                        self.substrate
                            .particle_systems
                            .get(expired_id)
                            .map(|system| (system.alive(), system.in_limbo()))
                    })
                    .or_else(|| {
                        self.substrate
                            .particle_systems
                            .detached_particle(expired_id)
                            .map(|(_, alive)| (alive, !alive))
                    })
                    .or_else(|| {
                        self.terrain_objects
                            .objects()
                            .get(&expired_id)
                            .map(|tree| (tree.object_alive(), !tree.is_live()))
                    })
                    .or_else(|| {
                        self.map
                            .smudge_grid
                            .as_ref()?
                            .object(expired_id)
                            .map(|object| (object.object_alive(), object.in_limbo()))
                    })
                    .or_else(|| {
                        self.projectiles
                            .get(expired_id)
                            .map(|_| (true, !self.in_logic_vector(expired_id)))
                    })
                    .or_else(|| {
                        spotlight_alive(&self.substrate.spotlights, expired_id)
                            .map(|alive| (alive, !alive))
                    })
                    .unwrap_or((false, true));
                trace_lifecycle_for_test(
                    &mut self.lifecycle_test_events,
                    LifecycleTestEvent::UninitRemovalListenerVisited {
                        expired_id,
                        listener_id,
                        target_alive,
                        target_in_limbo,
                    },
                );
            }

            if let Some(local)=local{
                // This listener cannot change the expired object's traced
                // liveness or any later recipient. Its exact native local
                // edits and hand-outs are published together at the barrier.
                local_run.push(local);
                continue;
            }
            if kind == ObjectKind::Entity {
                // Most entity listeners hold nothing this expiry changes, and
                // the game passes over them. Test builds visit them as well,
                // and check below that their forwards handed out no entity and
                // drew no random number.
                if !entity_acts && !cfg!(any(test, feature = "test-support")) {
                    continue;
                }
                #[cfg(any(test, feature = "test-support"))]
                let passed_over = (!entity_acts).then(|| {
                    (
                        self.substrate.entities.hand_outs(),
                        rng_cursors(&self.scenario_rng, &self.main_rng, &self.mapgen_rng),
                    )
                });
                self.visit_ordered_entity_expiry(
                    listener_id,
                    expired_id,
                    expired_target_cell,
                    expired_object_alive,
                    expired_health,
                    expired_is_selling,
                    expired_owner,
                    control,
                    &mut context,
                );
                #[cfg(any(test, feature = "test-support"))]
                if let Some(before) = passed_over {
                    assert_eq!(
                        before,
                        (
                            self.substrate.entities.hand_outs(),
                            rng_cursors(&self.scenario_rng, &self.main_rng, &self.mapgen_rng)
                        ),
                        "the expiry of {expired_id} changed listener {listener_id}, which \
                         entity_expiry_listener_acts passes over"
                    );
                }
            } else if kind == ObjectKind::Anim {
                let changed = self.anim_pointer_expired(listener_id, expired_id, context.rules());
                debug_assert!(
                    found || !changed,
                    "the expiry of {expired_id} changed anim {listener_id}, which the expiry \
                     index passes over"
                );
            } else if kind == ObjectKind::ParticleSystem {
                let changed = self
                    .substrate
                    .particle_systems
                    .pointer_expired(listener_id, expired_id);
                debug_assert!(
                    found || !changed,
                    "the expiry of {expired_id} changed particle system {listener_id}, which the \
                     expiry index passes over"
                );
            } else if kind == ObjectKind::Projectile {
                let target_matches = self
                    .projectiles
                    .get(listener_id)
                    .is_some_and(|projectile| projectile.target().object_id() == Some(expired_id));
                let projectile_replacement_target = if target_matches {
                    projectile_lost_target(
                        &self.substrate.entities,
                        &self.substrate.spotlights,
                        &self.substrate.particle_systems,
                        &self.interner,
                        &self.terrain_objects,
                        self.object_placement_scope.depth(),
                        self.map.resolved_terrain.as_ref(),
                        self.map.smudge_grid.as_ref(),
                        expired_id,
                        context.reborrow(),
                    )
                } else {
                    ProjectileTarget::None
                };
                let (changed, remaining) = self
                    .projectiles
                    .pointer_expired(
                        listener_id,
                        expired_id,
                        projectile_replacement_target,
                        scalable_expiry_pending,
                    )
                    .expect("present Bullet subscriber");
                scalable_expiry_pending = remaining;
                debug_assert!(
                    found || !changed,
                    "the expiry of {expired_id} changed bullet {listener_id}, which the expiry \
                     index passes over"
                );
                #[cfg(any(test, feature = "test-support"))]
                if let Some((source_id, target)) = self
                    .projectiles
                    .get(listener_id)
                    .map(|projectile| (projectile.source_id(), projectile.target()))
                {
                    self.trace_lifecycle_for_test(
                        LifecycleTestEvent::ProjectilePointerExpiredVisited {
                            expired_id,
                            projectile_id: listener_id,
                            expired_resolvable: self
                                .substrate
                                .object_stores(
                                    &self.terrain_objects,
                                    &self.projectiles,
                                    &self.waves,
                                    self.map.smudge_grid.as_ref(),
                                )
                                .get(expired_id)
                                .is_some(),
                            projectile_resolvable: true,
                            source_id,
                            target,
                        },
                    );
                }
            } else if kind == ObjectKind::Terrain {
                // Both Terrain constructors call ObjectCtor5F3900, whose
                // 5F3A76..8B registers this listener and5F3B34 sets flag2;
                // Dispatch725938..95F reaches TerrainPointerExpired71CFD0.
                let changed = self.terrain_objects.pointer_expired(
                    listener_id,
                    expired_id,
                    control == PointerExpiryControl::Uninit,
                );
                debug_assert!(
                    found || !changed,
                    "Terrain expiry index missed listener {listener_id}"
                );
            } else if kind == ObjectKind::Wave {
                let (owner_cleared, target_cleared) = self
                    .waves
                    .pointer_expired(listener_id, expired_id)
                    .expect("Wave listener disappeared during expiry callback");
                debug_assert!(
                    found || !(owner_cleared || target_cleared),
                    "the expiry of {expired_id} changed wave {listener_id}, which the expiry \
                     index passes over"
                );
                if owner_cleared {
                    // TechnoClass keeps the Wave link through the dying/deferred
                    // interval. Once the exact owner pointer expires, retaining
                    // this Rust projection would serialize a link whose Wave
                    // owner is now null.
                    self.active_wave_links.unlink(expired_id, listener_id);
                }
            } else {
                // The one roster kind with no callback: a smudge's
                // PointerExpired clears nothing it holds.
                debug_assert_eq!(
                    kind,
                    ObjectKind::Smudge,
                    "{listener_id} has no expiry callback"
                );
            }
        }
        if let Some(failed)=self.flush_local_expiry(&mut local_run) {
            self.fallback_local_expiry(failed,expired_owner,&mut context);
        }
        #[cfg(not(any(test, feature = "test-support")))]
        self.expiry_listeners.restore_reached_scratch(acting);
        // The kamikaze tracker's Remove (`0x00725972`) follows the listeners
        // and the BombList; a SpawnManager's slot guard reads the membership
        // before it.
        self.kamikaze.remove(expired_id);
        //725977..725993: DiskLaser4A7900 sees every expired pointer after
        // Kamikaze and before the Techno navigation handoff. It queues a shot
        // without clearing its retained pointers or deleting copied beams.
        detach_disk_lasers(
            &mut self.substrate.pending_delete,
            &mut self.disk_lasers,
            expired_id,
        );
        // Dispatch7258D0's Techno-bit gate reaches733160 at7259B1 after
        // Kamikaze Remove. Executed controls: input_oracle/selection_navigation.
        // All typed GameEntity classes carry Abstract+14's Techno bit. Smudge
        // does not, so it must not produce this handoff. It precedes native
        // Tactical/Logic expiry and eventual DisplayRemove/Alive writes.
        if expired_owner.is_some() {
            self.lifecycle_outputs
                .emit(LifecycleOutput::ObjectPointerExpired {
                    stable_id: expired_id,
                });
        }
    }
}


#[cfg(all(test, tests_sim_world_c_o))]
mod local_expiry_fallback_tests {
    use super::*;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::arena_fixture::rival_arena;
    use crate::sim::game_entity_state::GameEntity;

    fn rules() -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(
            "[General]\n[Sides]\nGDI=Americans\nNod=Russians\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n\
             [Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=100\nArmor=heavy\nSpeed=7\nSight=8\nPrimary=105mm\n\
             [105mm]\nDamage=100\nROF=20\nRange=6\nProjectile=InvisibleLow\nSpeed=40\nWarhead=AP\n\
             [InvisibleLow]\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        )).expect("preflight rules")
    }

    #[test]
    fn spatial_upgrade_expiry_flush_stale_batch_falls_back_ordered_without_write() {
        let rules = rules();
        let mut sim = rival_arena(&rules, 0xF2_0007);
        let expired = sim.spawn_object("MTNK", "Americans", 10, 10, 0, &rules).unwrap();
        let listener = sim.spawn_object("MTNK", "Russians", 12, 10, 0, &rules).unwrap();
        let _ = sim.reveal(expired);
        let _ = sim.reveal(listener);
        let owner = sim.substrate.entities.get(expired).unwrap().owner();
        {
            let actor = sim.substrate.entities.get_mut(listener).unwrap();
            actor.mark_live_contact_with(expired);
            actor.set_archive_target(Some(TargetKind::Entity(expired)));
            actor.set_unit_follower(Some(expired));
        }
        assert!(sim.substrate.entities.enable_regional_storage(11, false));
        let facts = ExpiryFacts {
            expired_id: expired,
            expired_get_coords_cell: None,
            expired_object_alive: true,
            expired_health: 100,
            expired_is_selling: false,
            control: PointerExpiryControl::Uninit,
            placement_active: false,
        };
        let entry = sim.admit_local_expiry(listener, facts, &[]).expect("admitted local expiry");
        let mut pending = vec![entry];
        // Invalidate the admitted address before flush: the publisher/preflight
        // must refuse before any write and return the batch for ordered replay.
        sim.substrate.entities.insert(GameEntity::test_default(9001, "MTNK", "Russians", 20, 20));
        let before = crate::util::save_codec::serialize(&sim.substrate.entities).unwrap();
        let notes = sim.substrate.entities.hand_outs();
        let failed = sim.flush_local_expiry(&mut pending).expect("pre-write refusal returns batch");
        assert!(pending.is_empty());
        assert_eq!(failed.len(), 1);
        assert_eq!(sim.substrate.entities.hand_outs(), notes);
        assert_eq!(crate::util::save_codec::serialize(&sim.substrate.entities).unwrap(), before);
        assert_eq!(sim.substrate.entities.regional_reference_expiry_evidence().writes, 0);
        // Replaying the refused listener through the native ordered receiver
        // body clears the same fields without a regional local publish.
        let mut context = UninitContext::new(&rules);
        sim.fallback_local_expiry(failed, Some(owner), &mut context);
        let actor = sim.substrate.entities.get(listener).unwrap();
        assert_eq!(actor.archive_target(), None);
        assert_eq!(actor.unit_follower(), None);
        assert_eq!(sim.substrate.entities.regional_reference_expiry_evidence().writes, 0);
    }
}
