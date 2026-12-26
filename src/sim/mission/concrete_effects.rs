//! Concrete Target/NavCom effects required by Mission wrapper transactions.
//!
//! The verified Techno/Foot wrappers archive intent around virtual setters, but
//! the complete category-specific setters are not implemented in Rust yet.
//! This sealed two-phase interface lets Mission authority prove availability
//! before its first write and then commit an infallible, ordered transaction.

use std::collections::BTreeMap;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::airstrike::airstrike_clear_target;
use crate::sim::combat::TargetKind;
use crate::sim::combat::in_range::assign_target_fire_teardown;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::ext_modules::module_target_before;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::infantry_action::infantry_target_change_action;
use crate::sim::movement::infantry_destination_inputs_available;
use crate::sim::movement::infantry_setter_receiver;
use crate::sim::movement::unit_setter_receiver;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::building_admits_target;
use crate::sim::world::entity_object_type;
use crate::sim::world::infiltrator_target_building;

#[cfg(all(test, tests_sim_h_o))]
#[path = "infantry_target_tests.rs"]
mod infantry_target_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "building_destination_tests.rs"]
mod building_destination_tests;

mod private {
    pub trait Sealed {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConcreteSetterRequest {
    Target {
        requested: Option<TargetKind>,
    },
    Destination {
        requested: Option<NavTargetRef>,
    },
    TargetAndDestination {
        requested_target: Option<TargetKind>,
        requested_destination: Option<NavTargetRef>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AuthorityUnavailable {
    #[error("exact concrete Target setter is unavailable for Mission receiver {0}")]
    TargetSetter(u64),
    #[error("exact destination setter is unavailable for Mission receiver {0}")]
    DestinationSetter(u64),
}

/// A complete concrete-effect provider.
///
/// `preflight` is read-only with respect to the simulation and validates the
/// entire requested setter chain.  Successful preflight guarantees the two
/// apply operations used by that request cannot fail.
pub(crate) trait ConcreteMissionEffects: private::Sealed {
    type Prepared;

    fn preflight(
        &mut self,
        entities: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        alliances: &HouseAlliances,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        receiver: u64,
        request: ConcreteSetterRequest,
    ) -> Result<Self::Prepared, AuthorityUnavailable>;

    fn apply_target(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<TargetKind>,
    );

    /// Returns whether the receiver's class setter ran. False leaves only the
    /// represented NavCom write, with the class setter still owed.
    fn apply_destination(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<NavTargetRef>,
    ) -> bool;
}

/// Honest production boundary until full concrete Target and destination
/// setters are implemented.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
pub(crate) struct UnavailableConcreteMissionEffects;

#[cfg(any(test, feature = "test-support"))]
impl private::Sealed for UnavailableConcreteMissionEffects {}

#[cfg(any(test, feature = "test-support"))]
impl ConcreteMissionEffects for UnavailableConcreteMissionEffects {
    type Prepared = ();

    fn preflight(
        &mut self,
        _entities: &EntityStore,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _terrain_objects: &TerrainObjectStore,
        _session: &ScenarioSession,
        _alliances: &HouseAlliances,
        _houses: &Houses,
        _terrain: Option<&ResolvedTerrainGrid>,
        _overlays: Option<&OverlayGrid>,
        receiver: u64,
        request: ConcreteSetterRequest,
    ) -> Result<Self::Prepared, AuthorityUnavailable> {
        match request {
            ConcreteSetterRequest::Target { .. }
            | ConcreteSetterRequest::TargetAndDestination { .. } => {
                Err(AuthorityUnavailable::TargetSetter(receiver))
            }
            ConcreteSetterRequest::Destination { .. } => {
                Err(AuthorityUnavailable::DestinationSetter(receiver))
            }
        }
    }

    fn apply_target(
        &mut self,
        _sim: &mut Simulation,
        _prepared: &Self::Prepared,
        _requested: Option<TargetKind>,
    ) {
        unreachable!("unavailable provider cannot produce a concrete Target token")
    }

    fn apply_destination(
        &mut self,
        _sim: &mut Simulation,
        _prepared: &Self::Prepared,
        _requested: Option<NavTargetRef>,
    ) -> bool {
        unreachable!("unavailable provider cannot produce a destination token")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RepresentedPrepared {
    receiver: u64,
}

pub(crate) struct RepresentedConcreteMissionEffects<'r> {
    /// Class setter type/contact/timer inputs; overlay data belongs to the
    /// moving Infantry receiver's current-cell admission query.
    rules: &'r crate::rules::ruleset::RuleSet,
    frame_effects: FrameEffects<'r>,
    /// vt+0x480's mode 0 (keep NavQueue) instead of 1. Only Unit741970
    /// reads it; Infantry51AA40 and Aircraft41AA80 pass it to Foot4D94B0,
    /// which never reads it.
    keep_queue: bool,
}

impl<'r> RepresentedConcreteMissionEffects<'r> {
    pub(crate) fn new(
        rules: &'r crate::rules::ruleset::RuleSet,
        frame_effects: FrameEffects<'r>,
    ) -> Self {
        Self {
            rules,
            frame_effects,
            keep_queue: false,
        }
    }

    /// The same provider calling vt+0x480 with mode 0.
    pub(crate) fn keeping_queue(self) -> Self {
        Self {
            keep_queue: true,
            ..self
        }
    }

    /// Whether the receiver's destination setter takes `destination`
    /// without failing: the read-only half of
    /// [`ConcreteMissionEffects::preflight`].
    fn destination_available(
        &self,
        entities: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        receiver: u64,
        destination: Option<NavTargetRef>,
    ) -> bool {
        if let Some(NavTargetRef::Object { id }) = destination
            && !entities.contains(id)
            && !terrain_objects.objects().contains_key(&id)
            // Building455D50 only archives the pointer; it never asks the
            // destination for a coordinate or otherwise dereferences it.
            && entities.get(receiver).is_some_and(|actor| {
                actor.category() != crate::map::entities::EntityCategory::Structure
            })
        {
            return false;
        }
        let rules = self.rules;
        let Some(destination) = destination else {
            return true;
        };
        let actor = entities.get(receiver).expect("present receiver");
        if matches!(
            actor.category(),
            crate::map::entities::EntityCategory::Unit
                | crate::map::entities::EntityCategory::Infantry
        ) && entity_object_type(interner, actor, rules).is_none()
        {
            return false;
        }
        // The Aircraft setter reads the same +4C (`0x0041AA80` ends in Foot
        // `0x004D94B0`), and its port expects the coordinate.
        if (actor.category() == crate::map::entities::EntityCategory::Unit
            && unit_setter_receiver(entities, interner, receiver, rules)
            || actor.category() == crate::map::entities::EntityCategory::Aircraft)
            && !matches!(destination, NavTargetRef::Cell { .. })
            && crate::sim::movement::nav_target_coordinate(
                destination,
                Some(receiver),
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                Some((rules, interner)),
            )
            .is_err()
        {
            // An object +4C projection is read-only: unlike Cell lookup,
            // this does not stamp the shared dummy during preflight.
            return false;
        }
        !infantry_setter_receiver(entities, interner, receiver, rules)
            || infantry_destination_inputs_available(
                entities,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                houses,
                terrain,
                overlays,
                receiver,
                destination,
                rules,
                Some(self.rules.overlay_registry()),
            )
    }

    /// Whether a class setter, not the NavCom-only fallback, takes a
    /// non-null destination for `receiver`: the arms of
    /// [`ConcreteMissionEffects::apply_destination`].
    fn class_setter_represents(
        &self,
        entities: &EntityStore,
        interner: &StringInterner,
        receiver: u64,
    ) -> bool {
        use crate::map::entities::EntityCategory;
        let Some(actor) = entities.get(receiver) else {
            return false;
        };
        match actor.category() {
            EntityCategory::Structure => true,
            EntityCategory::Unit => unit_setter_receiver(entities, interner, receiver, self.rules),
            EntityCategory::Infantry => {
                infantry_setter_receiver(entities, interner, receiver, self.rules)
            }
            EntityCategory::Aircraft => true,
        }
    }
}

impl private::Sealed for RepresentedConcreteMissionEffects<'_> {}

impl ConcreteMissionEffects for RepresentedConcreteMissionEffects<'_> {
    type Prepared = RepresentedPrepared;

    fn preflight(
        &mut self,
        entities: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        alliances: &HouseAlliances,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        receiver: u64,
        request: ConcreteSetterRequest,
    ) -> Result<Self::Prepared, AuthorityUnavailable> {
        if !entities.contains(receiver) {
            return Err(match request {
                ConcreteSetterRequest::Destination { .. } => {
                    AuthorityUnavailable::DestinationSetter(receiver)
                }
                ConcreteSetterRequest::Target { .. }
                | ConcreteSetterRequest::TargetAndDestination { .. } => {
                    AuthorityUnavailable::TargetSetter(receiver)
                }
            });
        }
        let (target, destination) = match request {
            ConcreteSetterRequest::Target { requested } => (requested, None),
            ConcreteSetterRequest::Destination { requested } => (None, requested),
            ConcreteSetterRequest::TargetAndDestination {
                requested_target,
                requested_destination,
            } => (requested_target, requested_destination),
        };
        if !self.destination_available(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            houses,
            terrain,
            overlays,
            receiver,
            destination,
        ) {
            return Err(AuthorityUnavailable::DestinationSetter(receiver));
        }
        // The Infantry Target setter's infiltration arm sets a destination of
        // its own ([`Self::apply_target`]). NavCom, which decides that arm,
        // has no writer before it, so this answers as the arm will.
        if infiltrator_target_building(entities, interner, alliances, receiver, target, self.rules)
            .is_some_and(|building| {
                !self.destination_available(
                    entities,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    houses,
                    terrain,
                    overlays,
                    receiver,
                    Some(NavTargetRef::object(building)),
                )
            })
        {
            return Err(AuthorityUnavailable::TargetSetter(receiver));
        }
        Ok(RepresentedPrepared { receiver })
    }

    fn apply_target(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<TargetKind>,
    ) {
        // A building's setter is BuildingClass::SetTarget (vt+0x3C8,
        // `0x00443B90`), which hands a target it refuses to this base setter
        // as NULL (`0x00443BA9`, `0x00443BFE`): the same-target test then
        // compares NULL, so a refused current target is cleared.
        // The TarCom before this setter, for the Wasm module `TargetChanged`.
        let before = module_target_before(
            &sim.substrate.entities,
            &sim.trigger_runtime,
            prepared.receiver,
        );
        // Wasm module `TargetChanged`, decision form (`ext_state::control`).
        let requested = match requested {
            Some(native) => {
                let answer = crate::sim::ext_modules::target_changed_ask(
                    &sim.trigger_runtime,
                    &sim.substrate.entities,
                    prepared.receiver,
                    native,
                )
                .and_then(|ask| sim.decide(self.rules, ask).answer);
                match crate::sim::ext_modules::target_changed_answer(
                    &sim.substrate.entities,
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    native,
                    answer,
                ) {
                    None => Some(native),
                    Some(None) => None,
                    Some(Some(target)) => {
                        use crate::sim::combat::fire_error::FireError;
                        let code = sim.selected_weapon_fire_error(
                            self.rules,
                            prepared.receiver,
                            target,
                            false,
                        );
                        // The infiltration arm below sends the receiver to
                        // the building: [`Self::preflight`] asked this for
                        // the native target only.
                        let unreachable = infiltrator_target_building(
                            &sim.substrate.entities,
                            &sim.interner,
                            &sim.house_alliances,
                            prepared.receiver,
                            Some(target),
                            self.rules,
                        )
                        .is_some_and(|building| {
                            !self.destination_available(
                                &sim.substrate.entities,
                                &sim.substrate.voxel_anims,
                                &sim.interner,
                                &sim.terrain_objects,
                                &sim.session,
                                &sim.houses,
                                sim.map.resolved_terrain.as_ref(),
                                sim.map.overlay_grid.as_ref(),
                                prepared.receiver,
                                Some(NavTargetRef::object(building)),
                            )
                        });
                        let refused = matches!(code, FireError::Illegal | FireError::Cant);
                        Some(if refused || unreachable {
                            native
                        } else {
                            target
                        })
                    }
                }
            }
            None => None,
        };
        let requested = requested.filter(|_| {
            building_admits_target(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.substrate.spawn_managers,
                &sim.bombs,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.power_states,
                prepared.receiver,
                requested,
                self.rules,
            )
        });
        let changes = sim.substrate.entities.attack_target_of(prepared.receiver) != requested;
        // Infantry51B20E..51B24F clears its firing latch and requests an
        // unforced idle action BEFORE Techno6FCDB0 reads/writes TarCom. The
        // current Doing must survive until Do_Action tests interruptibility.
        // What a Do_Action it ran left is applied when it returns, with
        // effects of its own as before; a receiver it refuses leaves the
        // queue to the caller's own drain. The Phobos FireOnce hook inside
        // that path is reached only after Infantry51B1FB sees a changed
        // target, so an unchanged null target leaves its flag untouched.
        if changes
            && infantry_target_change_action(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &*sim.team_script_vm,
                &sim.houses,
                &sim.map,
                &sim.ares_firestorm,
                &sim.trigger_runtime,
                prepared.receiver,
                self.rules,
                requested.is_none(),
            )
        {
            sim.apply_call_follow_ups(self.rules, &mut crate::sim::world::FrameEffects::default());
        }
        let entity = sim
            .substrate
            .entities
            .get(prepared.receiver)
            .expect("target-change action retains its receiver");
        let infantry = entity.category() == crate::map::entities::EntityCategory::Infantry;
        //51B273..51B299: even an unchanged target or a Health<=0 receiver
        // takes this gate, using Doing AFTER the requested idle action.
        if infantry
            && entity
                .mission_leaf
                .as_infantry()
                .is_some_and(|leaf| matches!(leaf.doing(), 27..=30))
            && entity_object_type(&sim.interner, entity, self.rules)
                .is_some_and(|object| !object.deploy_fire)
        {
            return;
        }
        //6FCDD2..6FCDE1: only a receiver owning its manager clears the
        //designation here; aircraft and marked buildings borrow +294.
        if changes && entity.airstrike_link() == Some(prepared.receiver) {
            airstrike_clear_target(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                &sim.map,
                prepared.receiver,
                self.rules,
            );
            sim.apply_call_follow_ups(self.rules, &mut self.frame_effects);
        }
        let stored = assign_target_stored(
            &sim.substrate.entities,
            sim.terrain_objects.objects(),
            prepared.receiver,
            requested,
            Some((self.rules, &sim.interner)),
        );
        let mission = sim
            .substrate
            .entities
            .mission(prepared.receiver)
            .expect("preflight guaranteed receiver");
        let (entity, attack_target, passive_scan) = sim
            .substrate
            .entities
            .get_mut_with_target_and_passive_scan(prepared.receiver)
            .expect("preflight guaranteed receiver");
        if infantry {
            //51B2A2: a same-target assignment still invalidates Foot+5E0.
            entity.clear_live_path_head();
        }
        if represented_assign_target_admitted(
            entity,
            mission,
            attack_target,
            passive_scan,
            requested,
            stored,
            self.rules.ares_form(),
            self.rules.keeps_interrupted_burst(),
        ) {
            // `0x006FCF38..0x006FCF4E`: a stored NULL target reaches
            // SpawnManagerClass::SetTarget (`0x006B7B90`), dropping only its
            // queued retarget. The world-owned manager applies that write.
            if sim
                .substrate
                .entities
                .attack_target_of(prepared.receiver)
                .is_none()
            {
                sim.substrate.clear_spawn_manager_target(prepared.receiver);
            }
            if sim
                .substrate
                .entities
                .get(prepared.receiver)
                .is_some_and(|e| e.seldom.phobos_delayed_fire.is_some())
            {
                let placement_depth = sim.object_placement_scope_depth();
                crate::sim::combat::delayed_fire::reset_delayed_fire_timer(
                    placement_depth,
                    &mut sim.substrate,
                    &mut sim.interner,
                    &sim.building_upgrade_art_names,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.fog,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.expiry_listeners,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &sim.power_states,
                    &mut sim.alpha_shapes,
                    prepared.receiver,
                    None,
                    self.rules,
                );
            }
            assign_target_fire_teardown(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                prepared.receiver,
                self.rules,
                Some(self.rules.overlay_registry()),
            );
            // Wasm module `TargetChanged` after the store (`0x006FCF3E`).
            if let Some(event) = ModuleEvent::target_changed(
                &sim.trigger_runtime,
                &sim.substrate.entities,
                prepared.receiver,
                before,
            ) {
                sim.raise_module_event(self.rules, &mut self.frame_effects, event);
            }
        }
        //51B2B1..51B33F: an Infiltrate= infantryman with no NavCom heads for
        // a building target it may enter (vt+0x480(target, 1)).
        if infantry
            && let Some(building) = infiltrator_target_building(
                &sim.substrate.entities,
                &sim.interner,
                &sim.house_alliances,
                prepared.receiver,
                requested,
                self.rules,
            )
        {
            self.apply_destination(sim, prepared, Some(NavTargetRef::object(building)));
        }
        if infantry {
            // Infantry51B310/51B33F: even a same-target assignment clears
            // automatic charging intent, after the infiltration tail. The
            // Doing27..30 refusal above never reaches this write.
            sim.substrate
                .entities
                .get_mut(prepared.receiver)
                .unwrap()
                .seldom
                .tesla_charger
                .clear();
        }
    }

    fn apply_destination(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<NavTargetRef>,
    ) -> bool {
        // Wasm module `DestinationSet` on a non-null destination
        // (`ext_modules::control`): a replacement this setter's admission
        // refuses keeps the native destination.
        let requested = match requested {
            Some(native) => {
                let answer = crate::sim::ext_modules::destination_set_ask(
                    &sim.trigger_runtime,
                    &sim.substrate.entities,
                    prepared.receiver,
                    native,
                )
                .and_then(|ask| sim.decide(self.rules, ask).answer);
                match crate::sim::ext_modules::destination_set_answer(
                    &sim.substrate.entities,
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    native,
                    answer,
                ) {
                    Some(Some(replacement))
                        if self.destination_available(
                            &sim.substrate.entities,
                            &sim.substrate.voxel_anims,
                            &sim.interner,
                            &sim.terrain_objects,
                            &sim.session,
                            &sim.houses,
                            sim.map.resolved_terrain.as_ref(),
                            sim.map.overlay_grid.as_ref(),
                            prepared.receiver,
                            Some(replacement),
                        ) =>
                    {
                        Some(replacement)
                    }
                    Some(None) => None,
                    _ => Some(native),
                }
            }
            None => None,
        };
        if sim
            .substrate
            .entities
            .get(prepared.receiver)
            .is_some_and(|actor| {
                actor.category() == crate::map::entities::EntityCategory::Structure
            })
        {
            Simulation::set_building_destination(
                &sim.interner,
                &mut sim.substrate,
                prepared.receiver,
                requested,
                self.rules,
            );
            return true;
        }
        if requested.is_none() {
            sim.assign_null_destination(prepared.receiver, self.rules);
            sim.apply_call_follow_ups(self.rules, &mut self.frame_effects);
            return true;
        }
        let requested = requested.expect("nonnull destination arm");
        if self.class_setter_represents(&sim.substrate.entities, &sim.interner, prepared.receiver) {
            let rules = self.rules;
            match sim
                .substrate
                .entities
                .get(prepared.receiver)
                .expect("preflight guaranteed receiver")
                .category()
            {
                // `UnitClass::Assign_Destination @ 0x00741970`, the one
                // setter that reads the mode.
                crate::map::entities::EntityCategory::Unit => {
                    let _ = sim.set_unit_destination(
                        prepared.receiver,
                        requested,
                        rules,
                        !self.keep_queue,
                        &mut self.frame_effects,
                    );
                }
                // `InfantryClass::Assign_Destination @ 0x0051AA40`.
                crate::map::entities::EntityCategory::Infantry => {
                    let _ = sim
                        .assign_infantry_destination(
                            prepared.receiver,
                            requested,
                            rules,
                            Some(self.rules.overlay_registry()),
                            &mut self.frame_effects,
                        )
                        .expect("represented Infantry destination dependencies must be available");
                }
                // `AircraftClass::Assign_Destination @ 0x0041AA80`.
                crate::map::entities::EntityCategory::Aircraft => {
                    sim.assign_aircraft_destination(
                        prepared.receiver,
                        Some(requested),
                        rules,
                        &mut self.frame_effects,
                    );
                }
                crate::map::entities::EntityCategory::Structure => {
                    unreachable!("the Building setter took the destination above")
                }
            }
            return true;
        }
        let entity = sim
            .substrate
            .entities
            .get_mut(prepared.receiver)
            .expect("preflight guaranteed receiver");
        // RESIDUAL: a receiver no class setter above represents keeps the
        // NavCom write set alone: a Unit whose type has no rules data (so no
        // constructed locomotor), a Fly or Rocket Unit, or an Infantry on
        // Drive, Ship, Hover, Fly or Rocket. Trigger: an order to such an
        // object; in retail rules only the four types without rules data
        // (DeathDummy, YDUM, VISC_LRG, VISC_SML) lack a locomotor, and no
        // other VehicleType or InfantryType falls here
        // (`every_retail_unit_and_infantry_type_reaches_its_class_setter`).
        // Effect: the order skips the setter's admission, timers and Move_To.
        // Frequency: none in retail play observed. Risk: such an object keeps
        // a NavCom no locomotor drives toward.
        represented_assign_destination(entity, Some(requested));
        false
    }
}

/// Whether vt+0x480 with `requested` would run the receiver's class
/// setter, not the dispatcher's NavCom-only fallback, with every input
/// its preflight checks available. The deferred setter's completion
/// (`complete_pending_order`) asks it before it mutates.
pub(crate) fn destination_setter_available(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    receiver: u64,
    requested: NavTargetRef,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let effects = RepresentedConcreteMissionEffects::new(rules, FrameEffects::empty());
    effects.class_setter_represents(entities, interner, receiver)
        && effects.destination_available(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            houses,
            terrain,
            overlays,
            receiver,
            Some(requested),
        )
}

impl Simulation {
    /// `BuildingClass::Assign_Destination @ 0x00455D50` (vt+0x480).
    /// Selling returns untouched. HasRallyPoint (`0x00455DA0`) or
    /// ConstructionYard archives the requested pointer through the existing
    /// `Set_ArchiveTarget @ 0x0070C610` owner; the Techno709A30 tail is a
    /// no-op. A Building therefore never writes Foot's NavCom or its timers.
    ///
    /// EMP belongs to Stop input admission44F5C0, not this setter. The mode
    /// argument is unused. Native executable controls (null/non-null,
    /// Selling/Construction, mode0/1, EMP) are in
    /// `tools/procedural_drawing_oracle/factory_destination.{py,json}`.
    pub(crate) fn set_building_destination(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        receiver: u64,
        requested: Option<NavTargetRef>,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let Some(actor) = substrate.entities.get(receiver) else {
            return;
        };
        debug_assert_eq!(
            actor.category(),
            crate::map::entities::EntityCategory::Structure
        );
        if substrate.entities.current_mission(receiver) == Some(super::MissionType::Selling) {
            return;
        }
        // Production callers carry rules. A bare-storage fixture without the
        // type cannot establish rally admission and leaves its archive alone.
        let archives = interner
            .object_type_in_category(actor.type_ref(), actor.category().into(), rules)
            .is_some_and(|kind| kind.has_rally_line() || kind.construction_yard);
        if archives {
            substrate
                .entities
                .get_mut(receiver)
                .expect("same Building destination receiver")
                .set_archive_target(requested.map(TargetKind::from));
        }
    }
}

/// Whether `TechnoClass::Assign_Target @ 0x006FCDB0` commits the requested
/// target (`0x006FCE4B..0x006FCF36`). A cell or NULL passes. An object commits
/// only while it is alive (`+0x90`) with nonzero Health (`+0x6C`), and an
/// Infantry only outside a death action (`IsInDeathSequence @ 0x00522CB0`,
/// `0x006FCF2D`), which keeps a shot-down Rocketeer falling at Health 1 off
/// every target list; otherwise the setter writes NULL, so a Restore or a
/// retaliation that names a dying object leaves its receiver without a
/// target. Techno+3CD also refuses the candidate (`0x006FCF10`); its stock
/// surface-ship producer is Unit ReceiveDamage737E51, owned by world::sinking.
/// Both borrowed stores are authoritative; the split permits synchronous wall
/// expiry to use this same admission while other World fields are borrowed.
pub fn assign_target_commits(
    entities: &EntityStore,
    terrain_objects: &BTreeMap<u64, TerrainObjectState>,
    requested: Option<TargetKind>,
) -> bool {
    match requested {
        Some(TargetKind::Entity(id)) => {
            if let Some((target, core)) = entities.get_with_core(id) {
                core.status().is_object_alive()
                    && core.health().current() != 0
                    && !target.sinking().is_active()
                    && !(target.category() == crate::map::entities::EntityCategory::Infantry
                        && target.mission_leaf.as_infantry().is_some_and(|leaf| {
                            crate::sim::movement::infantry_action::in_death_sequence(leaf.doing())
                        }))
            } else {
                // 6FCEF1..6FCF0E: Terrain has Object alive/Health, but no
                // Foot bit, sinking state or Infantry death-action gate.
                terrain_objects
                    .get(&id)
                    .is_some_and(|target| target.object_alive() && target.health() != 0)
            }
        }
        Some(TargetKind::Cell(..)) | None => true,
    }
}

/// The pointer `TechnoClass::Assign_Target @ 0x006FCDB0` stores for
/// `requested` after its same-target test (`0x006FCE4B..0x006FCF36`):
/// - an object other than a Building that is installed in a bunker
///   (Techno+0x2E4) becomes that bunker when the receiver uses a Temporal
///   (+0x274, `0x006FCE75`), its weapon 0's warhead has `IsLocomotor=`
///   (+0x15B, `0x006FCE80..0x006FCEA3`), or it owns its airstrike (+0x294
///   whose owner is the receiver, `0x006FCEA6..0x006FCEB5`);
/// - the receiver itself becomes the Cell under its Location (`0x006FCEB8`);
/// - then [`assign_target_commits`] admits the result, else NULL.
///
/// The `IsLocomotor=` arm needs the rules and interner. Residual: the wall
/// hosts' cell-target expiry Restore has neither and skips that arm.
pub(crate) fn assign_target_stored(
    entities: &EntityStore,
    terrain_objects: &BTreeMap<u64, TerrainObjectState>,
    receiver: u64,
    requested: Option<TargetKind>,
    types: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> Option<TargetKind> {
    let mut target = requested;
    if let Some(TargetKind::Entity(id)) = target
        && let Some(object) = entities.get(id)
        && object.category() != crate::map::entities::EntityCategory::Structure
        && let Some(bunker) = object.bunker.link().installed_in()
        && let Some(actor) = entities.get(receiver)
        && (actor.temporal().has_link()
            || types.is_some_and(|(rules, interner)| {
                interner
                    .object_type_in_category(actor.type_ref(), actor.category().into(), rules)
                    .and_then(|kind| {
                        crate::sim::combat::combat_weapon::get_weapon(
                            actor, kind, 0, entities, rules, interner,
                        )
                    })
                    .and_then(|weapon| rules.weapon_warhead(weapon))
                    .is_some_and(|warhead| warhead.is_locomotor)
            })
            || actor.airstrike_link() == Some(receiver))
    {
        target = Some(TargetKind::Entity(bunker));
    }
    if target == Some(TargetKind::Entity(receiver))
        && let Some(actor) = entities.get(receiver)
    {
        target = Some(TargetKind::Cell(actor.position.rx(), actor.position.ry()));
    }
    assign_target_commits(entities, terrain_objects, target)
        .then_some(target)
        .flatten()
}

/// The represented `Assign_Target` write set for a NULL or cell target.
///
/// An object target needs [`assign_target_commits`], which reads the target;
/// use [`represented_assign_target_admitted`] for those.
pub(crate) fn represented_assign_target(
    entity: &mut crate::sim::game_entity::GameEntity,
    mission: crate::sim::mission::MissionCom,
    attack_target: &mut crate::sim::combat::TarCom,
    passive_scan: &mut crate::sim::world::PassiveScan,
    requested: Option<TargetKind>,
    ares: bool,
    npatch: bool,
) {
    debug_assert!(
        !matches!(requested, Some(TargetKind::Entity(_))),
        "an object target needs assign_target_stored"
    );
    represented_assign_target_admitted(
        entity,
        mission,
        attack_target,
        passive_scan,
        requested,
        requested,
        ares,
        npatch,
    );
}

/// The represented `Assign_Target` write set, entity-local; `stored` is
/// [`assign_target_stored`] for `requested`, read before the receiver was
/// borrowed. The same-target test compares `requested`.
///
/// This is the represented Techno6FCDB0 base write set, shared by Mission
/// transactions and remaining bare-storage consumers. Infantry class action,
/// DeployFire admission and path invalidation run before it in apply_target;
/// they must not be approximated by clearing Doing here. Native Techno6FCDB0
/// also tears down linked effects. Remaining bare-storage callers do not yet dispatch the complete
/// class setter; neither this base write set nor apply_target claims those
/// larger linked-effect/C4/Ivan branches. The NULL-target SpawnManager write
/// runs through the world owner in `apply_target`.
///
/// The fire-particle teardown (`0x006FCF61..0x006FCF86`) releases a live
/// `+0x304` system when CanFireAtTarget (vt+0x3AC) rejects the stored target.
/// A NULL target is never in range, so that release happens here; for an
/// object or cell, the returned `true` (the store was reached) tells a caller
/// with the world to run [`crate::sim::world::Simulation::assign_target_fire_teardown`].
///
/// `ares` is the game's `RuleSet::ares_form`: Ares keeps the burst index on a
/// NULL target. `npatch` is `RuleSet::keeps_interrupted_burst` (NPatch's
/// fixes or VERA's Fix Original Gameplay Bugs): it keeps a MID-burst index
/// (NPatch issue #2945) and still resets a completed one; Ares's wins.
pub(crate) fn represented_assign_target_admitted(
    entity: &mut crate::sim::game_entity::GameEntity,
    mission: crate::sim::mission::MissionCom,
    attack_target: &mut crate::sim::combat::TarCom,
    passive_scan: &mut crate::sim::world::PassiveScan,
    requested: Option<TargetKind>,
    stored: Option<TargetKind>,
    ares: bool,
    npatch: bool,
) -> bool {
    // The original's target assignment clears the passive-acquire flag as
    // its first statement, ahead of any same-target short-circuit, so a
    // target assigned by an order or retaliation cannot inherit the provenance
    // of one the scanner picked. The scanner
    // re-sets the flag itself after calling this.
    passive_scan.clear_acquired();
    // The same-target early-out (`0x006FCDCC`, Infantry `0x0051B201`) compares
    // the requested pointer, before the liveness refusal.
    if attack_target.target() == requested {
        return false;
    }
    // `0x006FCDEB..0x006FCE46`, the aircraft arm: a spawned aircraft with
    // ammo, mid-run in Mission_Attack states 5..9, handed another target
    // drops it and empties its ammo, so it leaves the run. This reads the
    //TYPE's Spawned/MissileSpawn flags, also for Boris planes without a
    //SpawnOwner. A NULL request skips the arm (0x006FCDF3 jumps to the
    // store) and keeps the ammo.
    let requested = if requested.is_some()
        && entity.seldom.type_facts.spawned_non_missile_aircraft()
        && matches!(
            crate::sim::aircraft::attack_state(entity, mission),
            Some(5..=9)
        )
        && let Some(ammo) = entity.ammo_mut()
        && ammo.current() != 0
    {
        ammo.empty();
        None
    } else {
        stored
    };

    let note = entity.note_names();
    if requested.is_none() {
        // `0x006FCF53..0x006FCF5B` resets CurrentBurstIndex; Ares 3.0
        // TechnoClass_SetTarget_Burst (1005D320, hook 0x6FCF53) keeps it.
        // NPATCH (NPExt bug-fix changelog item 54, issue #2945): a mid-burst
        // reset let the next attack start a fresh burst inside the old
        // per-shot rearm, cycling Burst weapons past their full reload. The
        // interrupted burst resumes instead, so the full ROF still separates
        // bursts; a completed index still resets. VERA's Fix Original
        // Gameplay Bugs plays NPatch's form.
        if !ares && !(npatch && entity.seldom.weapon_burst.index() != 0) {
            entity.seldom.weapon_burst.reset();
        }
    }
    // The store (`0x006FCF3E`).
    attack_target.set(requested, note);
    // `0x006FCF61..0x006FCF86`: InRange refuses a NULL target (`0x006F7237`).
    if requested.is_none() {
        entity.release_fire_particle_system();
    }
    true
}

/// The represented `Assign_Destination` write set, entity-local, for either
/// mode: it never touches NavQueue. A non-null destination is the Foot
/// publication (`0x004D9510`) with its Fire link release.
pub(crate) fn represented_assign_destination(
    entity: &mut crate::sim::game_entity::GameEntity,
    requested: Option<NavTargetRef>,
) {
    match requested {
        Some(target) => crate::sim::movement::navcom::publish_nav_com(entity, target),
        None => {
            let note = entity.note_names();
            entity.navigation.publish_nav_com(None, note);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RecordingPrepared {
    receiver: u64,
    request: ConcreteSetterRequest,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConcreteEffectEvent {
    Preflight {
        receiver: u64,
        request: ConcreteSetterRequest,
    },
    Target {
        receiver: u64,
        requested: Option<TargetKind>,
        mission_current: super::MissionId,
        suspended_mission: super::MissionId,
        archived_target: Option<TargetKind>,
        archived_destination: Option<NavTargetRef>,
    },
    Destination {
        receiver: u64,
        requested: Option<NavTargetRef>,
        mission_current: super::MissionId,
        installed_target: Option<TargetKind>,
    },
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
pub(crate) struct RecordingConcreteMissionEffects {
    pub allow_target: bool,
    pub allow_destination: bool,
    pub events: Vec<ConcreteEffectEvent>,
}

#[cfg(any(test, feature = "test-support"))]
impl RecordingConcreteMissionEffects {
    pub(crate) fn available() -> Self {
        Self {
            allow_target: true,
            allow_destination: true,
            events: Vec::new(),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl private::Sealed for RecordingConcreteMissionEffects {}

#[cfg(any(test, feature = "test-support"))]
impl ConcreteMissionEffects for RecordingConcreteMissionEffects {
    type Prepared = RecordingPrepared;

    fn preflight(
        &mut self,
        _entities: &EntityStore,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _terrain_objects: &TerrainObjectStore,
        _session: &ScenarioSession,
        _alliances: &HouseAlliances,
        _houses: &Houses,
        _terrain: Option<&ResolvedTerrainGrid>,
        _overlays: Option<&OverlayGrid>,
        receiver: u64,
        request: ConcreteSetterRequest,
    ) -> Result<Self::Prepared, AuthorityUnavailable> {
        self.events
            .push(ConcreteEffectEvent::Preflight { receiver, request });
        match request {
            ConcreteSetterRequest::Target { .. } if !self.allow_target => {
                return Err(AuthorityUnavailable::TargetSetter(receiver));
            }
            ConcreteSetterRequest::TargetAndDestination { .. } => {
                if !self.allow_target {
                    return Err(AuthorityUnavailable::TargetSetter(receiver));
                }
                if !self.allow_destination {
                    return Err(AuthorityUnavailable::DestinationSetter(receiver));
                }
            }
            ConcreteSetterRequest::Destination { .. } => {
                if !self.allow_destination {
                    return Err(AuthorityUnavailable::DestinationSetter(receiver));
                }
            }
            ConcreteSetterRequest::Target { .. } => {}
        }
        Ok(RecordingPrepared { receiver, request })
    }

    fn apply_target(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<TargetKind>,
    ) {
        debug_assert!(match prepared.request {
            ConcreteSetterRequest::Target {
                requested: prepared_target,
            } => prepared_target == requested,
            ConcreteSetterRequest::TargetAndDestination {
                requested_target, ..
            } => requested_target == requested,
            ConcreteSetterRequest::Destination { .. } => false,
        });
        let (entity, mut hot) = sim
            .substrate
            .entities
            .hot_slot_mut(prepared.receiver)
            .expect("preflight guaranteed receiver");
        let mission = hot.mission();
        self.events.push(ConcreteEffectEvent::Target {
            receiver: prepared.receiver,
            requested,
            mission_current: mission.current(),
            suspended_mission: mission.suspended(),
            archived_target: entity.seldom.suspended_attack_target.target(),
            archived_destination: entity.navigation.suspended_nav_com(),
        });
        let attack_target = hot.attack_target_mut();
        if attack_target.target() != requested {
            let note = entity.note_names();
            attack_target.set(requested, note);
        }
    }

    fn apply_destination(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<NavTargetRef>,
    ) -> bool {
        debug_assert!(match prepared.request {
            ConcreteSetterRequest::Destination {
                requested: destination,
            }
            | ConcreteSetterRequest::TargetAndDestination {
                requested_destination: destination,
                ..
            } => destination == requested,
            ConcreteSetterRequest::Target { .. } => false,
        });
        let installed_target = sim.substrate.entities.attack_target_of(prepared.receiver);
        let (entity, mission) = sim
            .substrate
            .entities
            .get_mut_with_mission(prepared.receiver)
            .expect("preflight guaranteed receiver");
        self.events.push(ConcreteEffectEvent::Destination {
            receiver: prepared.receiver,
            requested,
            mission_current: mission.current(),
            installed_target,
        });
        entity.navigation.set_nav_com_aux_for_test(None);
        entity.navigation.set_nav_com_for_test(requested);
        entity
            .navigation
            .set_pending_destination_setter_for_test(false);
        false
    }
}
