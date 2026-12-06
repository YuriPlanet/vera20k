//! ParasiteClass: attack dogs and Terror Drones (`Parasite=` warheads).
//!
//! Native owner: one `ParasiteClass` (vtable `0x007EF890`, size `0x58`) per
//! non-building Techno whose weapon-0 warhead is a Parasite, allocated by
//! `TechnoClass::Init_Managers @ 0x006F40FC..0x006F414E` into Foot+69C. The
//! firer's `LimboLaunch=` shot limbos it inside the bullet
//! (`TechnoClass::Fire @ 0x006FF749..0x006FF872`); the Parasite detonation arm
//! (`BulletClass::DetonateAtCoord @ 0x004693D3`) calls AttachTo `0x0062A980`.
//! While attached the victim holds the owner in Foot+694 and runs the class AI
//! `0x00629FD0` at the tail of its own `FootClass::AI` (`0x004DAEE1`).
//! Release: ExitUnit `0x0062A4A0` (forced) or PointerExpired `0x0062A260`
//! (the victim expired). A victim's death releases its eater inside the
//! killing hit: ObjectClass::ReceiveDamage's exact-zero Destroy (`0x005F57AF`)
//! runs Detach_All(1), whose announce visits the victim itself; its
//! FootClass::PointerExpired forwards from Foot+694 to the eater's
//! ParasiteClass (`0x004D99AA..0x004D99C6`, `Simulation::detach_all`).
//! Ghidra plates on those addresses carry the evidence; retail data:
//! `[ParasiteDog]`, `[Parasite]`, `[BadTeeth]`, `[DroneJump]`.
//!
//! Each Foot's parasite fields are one [`FootParasite`]: the owner holds its
//! [`ParasiteState`], the victim the back-link to its eater.
//!
//! Forced releases ported: Sonic hits, third-party damage suppression and
//! heals (FootClass::ReceiveDamage `0x004D7330`), repair-depot steps (Radio
//! 0x1C `0x006F4D70`), Iron Curtain (FootClass::IronCurtain `0x004DEAE0`) and
//! the Teleport warp step (`0x007195BF`), and Grinder entry (`0x0073A13E`).
//! Victim restrictions ported: transport
//! loading, tank bunkers, DeploysInto, retaliation against the eater.
//!
//! Every release unlimbos the owner through the class Unlimbo
//! (`Simulation::unlimbo_class_entry`). The AttachTo refusal and ExitUnit
//! raise no `0x00A8E7AC`, so the owner's class `Can_Enter_Cell`
//! (`0x005F4F1B..0x005F4F44`) decides, and an owner it refuses is deleted;
//! an owner still holding its victim is admitted at the victim's cell
//! (`0x0073F530`, `0x0051C259`). PointerExpired raises it around its Unlimbo
//! (`0x0062A2F8..0x0062A311`, cleared at `0x0062A372..0x0062A379` and
//! `0x0062A45C..0x0062A462`), which skips that query.
//!
//! A placed owner's sight: its Unlimbo reveals it (`0x006F6D27`), and the
//! AttachTo refusal then takes it back (ReReveal `0x0062AA51`). The
//! UpdateReveal that follows ExitUnit's (`0x0062A7A8`) and PointerExpired's
//! (`0x0062A40B`) Unlimbo finds the latch that Unlimbo set and adds nothing.
//!
//! RESIDUALS (each needs a mechanism VERA does not have yet):
//! - The fog border that follows the AttachTo refusal (`0x0062AA91`: from
//!   the cached radius - 3 out to + 2) is not refreshed. Trigger: a jump
//!   whose host is lost in flight. Effect: the shroud-edge frames of that
//!   ring around the drone wait for its next reveal event. Frequency: each
//!   such refusal. Risk: edge frames only. PointerExpired's border
//!   (`0x0062A44B`: - 3 out to + 3) is not refreshed either, but it changes
//!   nothing: the drone's Unlimbo border (`0x006F6D61`, from its cell out
//!   to the radius + 3) has just refreshed that disc, and the UpdateReveal
//!   between (`0x0062A40B`) reveals nothing new.
//! - Paralysis in some movers: Fly `0x004CCD00`/`0x004CF96E`, Mech Move_To
//!   `0x005B0099` and Tunnel Move_To `0x00728B10` refuse a paralyzed Foot;
//!   VERA's ports of those do not read [`FootParasite::is_paralyzed`] yet
//!   (Drive/Ship Move_To and fresh Process_Movement, Hover, Teleport and the
//!   player-control virtual +0xA0 `0x00700C90` do). Trigger: a successful
//!   release paralyzes the owner for 3x ROF (a drone knocked off a Chrono
//!   Miner's warp: 180 frames). Effect: such a released owner can be given a
//!   new destination at once. Frequency: rare. Risk: movement timing only.
//!   Owner: those locomotors' ports.
//! - Sonic weapons may target an allied infected Foot (What_Action_OnObject
//!   `0x00700377`); the Sonic hit already ejects any eater (`0x004D7345`), but
//!   the order needs the cursor/command legality VERA does not port yet.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::ext_modules::module_target_before;
use crate::sim::find_nearby_cell::techno_nearby_location;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::mega_mission::mega_mission;
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::force_track;
use crate::sim::movement::{ground_pose, target_cell_coord};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_is_human_player;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::register_projectile;
use crate::sim::world::release_object_sight_with_context;
use crate::sim::world::techno_select;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::unlimbo_alpha_shape;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::unregister_non_entity_object;
use crate::sim::world::{
    FrameEffects, PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation,
    UninitContext,
};
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::direction_tables::{dir_from_facing16, round_facing16_to_8};
pub(crate) use grapple::reset_parasite_grapple;

#[path = "parasite_grapple.rs"]
mod grapple;

/// Foot+698 launch lock: `TechnoClass::Fire @ 0x006FF81F` stores
/// `Frame + 0x14`; GetFireError `0x006FCAE1` refuses parasite shots before it.
pub(crate) const LAUNCH_LOCK_FRAMES: u32 = 0x14;

/// Forced releases (repair `Receive_Radio 0x1C`, heal, Iron Curtain, grinder)
/// arm the suppression timer with 50 frames before ExitUnit.
pub(crate) const FORCED_RELEASE_SUPPRESSION_FRAMES: i32 = 50;

/// The Chrono Warp's release of a Naval eater (`SuperClass::Launch` case 4,
/// `0x006CC78F..0x006CC7B7`): suppression 500, then ExitUnit.
pub(crate) const CHRONO_WARP_SUPPRESSION_FRAMES: i32 = 500;

/// Retained ParasiteClass instance fields. The owner (`+0x24`) is the entity
/// storing this value.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct ParasiteState {
    /// `+0x28` Victim (FootClass).
    victim: Option<u64>,
    /// `+0x2C` suppression timer. Armed by third-party damage and forced
    /// releases; a release while it runs deletes the owner with its host.
    suppression: CdTimer,
    /// `+0x38` damage-delivery timer (bite cadence).
    damage: CdTimer,
    /// Parasite+44..54: retained animation and manager-controlled progress.
    /// Load6295B0 preserves these while restarting only the two timers.
    grapple: grapple::GrappleState,
}

impl std::hash::Hash for ParasiteState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.victim.hash(state);
        self.suppression.hash(state);
        self.damage.hash(state);
        // Preserve the established non-grapple hash while including every
        // nondefault field named by native ComputeCRC6294D0.
        if self.grapple != Default::default() {
            b"parasite-grapple-v371".hash(state);
            self.grapple.hash(state);
        }
    }
}

impl ParasiteState {
    /// `ParasiteClass(owner) @ 0x006292B0`: both timers start at the current
    /// frame with zero duration (already expired); no victim.
    fn constructed(frame: u32) -> Self {
        Self {
            victim: None,
            suppression: CdTimer::started(frame as i32, 0),
            damage: CdTimer::started(frame as i32, 0),
            grapple: Default::default(),
        }
    }

    /// `+0x28` Victim, which the owner's own `Can_Enter_Cell` also reads
    /// (Unit `0x0073F530`, Infantry `0x0051C259`).
    pub(crate) fn victim(&self) -> Option<u64> {
        self.victim
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_victim_for_test(&mut self, victim: Option<u64>) {
        self.victim = victim;
    }

    pub(crate) fn grapple_anim(&self) -> Option<u64> {
        self.grapple.anim()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn suppression(&self) -> &CdTimer {
        &self.suppression
    }

    fn suppress(&mut self, frame: u32, duration: i32) {
        self.suppression = CdTimer::started(frame as i32, duration);
    }

    /// ParasiteClass::Load `0x006295DB..0x006295F3`: both timers restart at
    /// the load frame with zero duration.
    fn restart_timers_after_load(&mut self, frame: u32) {
        self.suppression = CdTimer::started(frame as i32, 0);
        self.damage = CdTimer::started(frame as i32, 0);
    }
}

/// A Foot's parasite fields: the ParasiteClass it owns as a parasite, the
/// eater attached to it as a victim, the launch lock, its paralysis and the
/// reselect memo.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct FootParasite {
    /// Foot+69C `ParasiteImUsing`: this owner's ParasiteClass, allocated by
    /// `TechnoClass::Init_Managers @ 0x006F4145` for a weapon-0 Parasite
    /// warhead (attack dog, Terror Drone). Hashed and persisted (v193).
    class: Option<Box<ParasiteState>>,
    /// Foot+694 `ParasiteEatingMe`: the owner whose parasite is attached to
    /// this victim (AttachTo `0x0062AB2B`). Hashed and persisted (v193).
    eater: Option<u64>,
    /// Foot+698: frame before which parasite shots at this Foot are refused
    /// (`TechnoClass::Fire @ 0x006FF81F`, GetFireError `0x006FCAE1`).
    launch_lock: u32,
    /// Foot+6A0 ParalysisTimer. FootClass ctor `0x004D33FC` starts it at the
    /// construction frame with zero duration; ParasiteClass arms it (bites,
    /// release) and clears it, as does FootClass::IronCurtain `0x004DEAE0`.
    /// The Squid grapple refreshes the host timer and clears the released
    /// owner's timer (`0x0062987A`, `0x0062989E`, `0x00629CFF`).
    paralysis: CdTimer,
    /// Techno+432 ReselectIfLimboed memo (`TechnoClass::Fire @ 0x006FF79C`),
    /// consumed by a successful parasite release. Process-local like
    /// `selected`: written only for the local player's selection, so it is
    /// saved but never folded into the peer hash.
    limbo_reselect: bool,
}

impl FootParasite {
    /// The FootClass constructor's fields: paralysis started at
    /// `construction_frame` with zero duration (`0x004D33FC`).
    pub(crate) fn new(construction_frame: u32) -> Self {
        Self {
            paralysis: CdTimer::started(construction_frame as i32, 0),
            ..Self::default()
        }
    }

    /// This owner's ParasiteClass, when it has one.
    pub(crate) fn class(&self) -> Option<&ParasiteState> {
        self.class.as_deref()
    }

    /// The owner whose parasite is attached to this victim.
    pub(crate) fn eater(&self) -> Option<u64> {
        self.eater
    }

    /// Foot+694's infestation test in What_Action700370..70038B. Queries
    /// never expose or mutate the retained parasite-owner identity.
    pub fn is_infested(&self) -> bool {
        self.eater.is_some()
    }

    /// The frame before which parasite shots at this Foot are refused.
    pub(crate) fn launch_lock(&self) -> u32 {
        self.launch_lock
    }

    /// ParasiteClass `SuppressionTimer` (`+0x2C`) for a holder outside this
    /// module: Phobos `PassengerDeletion` suppresses it for 50 frames before
    /// `ExitUnit`.
    pub(crate) fn suppress_parasite(&mut self, frame: u32, duration: i32) {
        if let Some(class) = self.class_mut() {
            class.suppress(frame, duration);
        }
    }

    /// The ParalysisTimer.
    pub(crate) fn paralysis(&self) -> CdTimer {
        self.paralysis
    }

    /// `FootClass::IsParalyzed @ 0x004DE770` (vtable +0x380): the Foot+6A0
    /// ParalysisTimer    /// has time left. Readers: GetFireError `0x006FC623`/`0x006FCCD5`,
    /// CloakingTick `0x006FB775`, ShouldUncloak `0x006FBCC0`, and the
    /// locomotor movement setters.
    pub(crate) fn is_paralyzed(&self, frame: u32) -> bool {
        self.paralysis.remaining(frame as i32) != 0
    }

    /// `TechnoClass::Init_Managers @ 0x006F4145`: allocate this owner's
    /// ParasiteClass ([`type_allocates_parasite`]).
    pub(crate) fn allocate_class(&mut self, frame: u32) {
        self.class = Some(Box::new(ParasiteState::constructed(frame)));
    }

    fn class_mut(&mut self) -> Option<&mut ParasiteState> {
        self.class.as_deref_mut()
    }

    /// ParalysisTimer = {Frame, 0}: a release's victim reset
    /// (`0x0062A862`) and FootClass::IronCurtain `0x004DEAE0`.
    pub(crate) fn end_paralysis(&mut self, frame: u32) {
        self.paralysis = CdTimer::started(frame as i32, 0);
    }

    /// ParasiteClass::Load `0x006295DB..0x006295F3` for this owner's class.
    pub(crate) fn restart_timers_after_load(&mut self, frame: u32) {
        if let Some(class) = self.class_mut() {
            class.restart_timers_after_load(frame);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl FootParasite {
    pub(crate) fn set_eater_for_test(&mut self, eater: Option<u64>) {
        crate::sim::game_entity::NameNote::fixture();
        self.eater = eater;
    }

    pub fn set_paralysis_for_test(&mut self, paralysis: CdTimer) {
        self.paralysis = paralysis;
    }
}

/// Naval+Organic owners (retail `[SQD]`) run the grapple machine `0x006297F0`
/// from the class AI (`0x00629FE4..0x0062A00C`).
///
/// This predicate selects the separate grapple progression; launch,
/// relationship, admission and release remain the same shared owners.
pub(crate) fn owner_uses_grapple(object: &ObjectType) -> bool {
    object.naval && object.organic
}

/// `TechnoClass::Init_Managers @ 0x006F40FC..0x006F412A`: non-buildings whose
/// weapon 0 (the elite weapon when elite, through `GetWeapon(0)`) carries a
/// Parasite warhead own a ParasiteClass.
pub(crate) fn type_allocates_parasite(
    rules: &RuleSet,
    object: &ObjectType,
    category: EntityCategory,
    veterancy: u16,
) -> bool {
    category != EntityCategory::Structure
        && weapon_zero(rules, object, veterancy)
            .and_then(|weapon| rules.weapon_warhead(weapon))
            .is_some_and(|warhead| warhead.parasite)
}

fn weapon_zero<'r>(
    rules: &'r RuleSet,
    object: &ObjectType,
    veterancy: u16,
) -> Option<&'r crate::rules::weapon_type::WeaponType> {
    super::combat_weapon::weapon_for_index(object, veterancy, 0)?.weapon(rules)
}

/// `CanInfect @ 0x0062A8E0` for AttachTo, through the same
/// [`ParasiteVictimFacts`](super::combat_weapon::ParasiteVictimFacts)
/// GetFireError reads.
pub(crate) fn parasite_can_infect(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    owner: u64,
    victim: Option<u64>,
    rules: &RuleSet,
) -> bool {
    let Some((victim_entity, victim_object)) = victim
        .and_then(|id| entities.get(id))
        .and_then(|entity| Some((entity, interner.object_type(entity.type_ref(), rules)?)))
    else {
        return false;
    };
    let naval_owner = entities
        .get(owner)
        .and_then(|o| interner.object_type(o.type_ref(), rules))
        .is_some_and(|object| object.naval);
    super::combat_weapon::ParasiteVictimFacts::of(victim_entity, victim_object, terrain)
        .admits(naval_owner)
}

impl Simulation {
    /// `AttachTo @ 0x0062A980`, reached only from the Parasite detonation arm
    /// with the bullet Target filtered to FootClass (`0x00469406`).
    pub(crate) fn parasite_attach(
        &mut self,
        owner: u64,
        victim: Option<u64>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        // AttachTo629A989..629A9D4 clears old grapple progress and its
        // dedicated animation before the damage timer and CanInfect query.
        reset_parasite_grapple(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            owner,
            rules,
        );
        let Some(state) = self
            .substrate
            .entities
            .get_mut(owner)
            .and_then(|o| o.parasite.class_mut())
        else {
            return;
        };
        // 0x0062A9D8: the first bite lands on the victim's next AI visit.
        state.damage = CdTimer::started(frame as i32, 0);
        if !parasite_can_infect(
            &self.substrate.entities,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            owner,
            victim,
            rules,
        ) {
            self.parasite_return_to_launch_cell(owner, rules, effects);
            return;
        }
        let victim = victim.expect("CanInfect admitted a victim");
        // 0x0062AAD9..0x0062AB24: the OWNER's locomotor Force_Track(-1, victim
        // XYZ). Drive and Ship reset their track (and return with the owner in
        // limbo); Walk binds the base no-op 0x0055AC10. SQD uses this same
        // attachment; its victim AI selects the separate grapple progression.
        let victim_coord = ground_pose::position_world_coord(
            &self.substrate.entities.get(victim).unwrap().position,
        );
        force_track(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            owner,
            -1,
            victim_coord,
            rules,
            Some(rules.overlay_registry()),
        );
        self.apply_call_follow_ups(rules, effects);
        let victim_entity = self.substrate.entities.get_mut(victim).unwrap();
        // The eater is a holding any expiry reaches (the pointer-expiry index).
        let _ = victim_entity.note_names();
        victim_entity.parasite.eater = Some(owner);
        if let Some(state) = self
            .substrate
            .entities
            .get_mut(owner)
            .and_then(|o| o.parasite.class_mut())
        {
            state.victim = Some(victim);
        }
    }

    /// AttachTo refusal `0x0062AA02..0x0062AAD6`: Unlimbo at the centre of the
    /// owner's last map cell (Foot+55C, its launch cell), facing 0; failure
    /// deletes it. This path neither reselects nor rejoins a team.
    fn parasite_return_to_launch_cell(
        &mut self,
        owner: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(cell) = self
            .substrate
            .entities
            .get(owner)
            .map(|o| o.navigation.neighbor_state().cell())
        else {
            return;
        };
        // 0x0062AA02..0x0062AA2E: Unlimbo at the cell's GetCoords, DirType 0.
        let coords = target_cell_coord(
            cell.0 as u16,
            cell.1 as u16,
            self.map
                .resolved_terrain
                .as_ref()
                .map(NativeCellQuery::canonical)
                .as_ref(),
        );
        let mut context = UninitContext::new(rules).with_effects(effects);
        // vt+0xD8: the class half, then the Reveal, which snaps the body to
        // DirType 0 (`0x006F6DAA`).
        let placed = parasite_unlimbo_request(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities, &mut self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            owner,
            coords,
            rules,
        )
        .is_some_and(|request| {
            matches!(
                self.try_reveal_entity_with_context(
                    owner,
                    request,
                    UninitContext::new(rules)
                        .with_effects(context.effects())
                        .with_unlimbo_facing(Some(0)),
                ),
                RevealOutcome::Revealed { .. }
            )
        });
        if !placed {
            self.uninit_with_context(owner, context);
            return;
        }
        // 0x0062AA51: ReReveal(0, 0, 0, 0) takes back the sight the Unlimbo
        // just opened (`0x006F6D27`): the owner stays blind until its next
        // reveal event.
        release_object_sight_with_context(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            self.map.resolved_terrain.as_ref(),
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner,
            context,
        );
        self.parasite_released_owner_orders(owner, false, rules, effects);
    }

    /// Release tail shared by AttachTo refusal, ExitUnit and PointerExpired:
    /// unless the owner is on an attack-move (HaveMegaMission, vt+0x4AC at
    /// `0x0062A763`, `0x0062A3C6`, `0x0062AA9B`), it clears its target and
    /// destination (`vt+0x480(0, 1)` at `0x0062A78A`, `0x0062A3ED`,
    /// `0x0062AAB9`); then Enter_Idle_Mode(0,1), whose RefreshMegaMission
    /// resumes such an order. Only ExitUnit (`0x0062A771`) and PointerExpired
    /// (`0x0062A3D4`) also clear the archive target; the AttachTo refusal
    /// (`0x0062AA96..0x0062AAC9`) keeps it.
    fn parasite_released_owner_orders(
        &mut self,
        owner: u64,
        clear_archive: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if !mega_mission(&self.substrate.entities, owner).is_attack_move() {
            let before =
                module_target_before(&self.substrate.entities, &self.trigger_runtime, owner);
            if let Some((entity, passive_scan)) =
                self.substrate.entities.get_mut_with_passive_scan(owner)
            {
                if clear_archive {
                    entity.set_archive_target(None);
                }
                crate::sim::mission::concrete_effects::represented_assign_target(
                    entity,
                    passive_scan,
                    None,
                    rules.ares_form(),
                    rules.keeps_interrupted_burst(),
                );
            }
            // Wasm module `TargetChanged` (`ext_modules::control`).
            if let Some(event) = ModuleEvent::target_changed(
                &self.trigger_runtime,
                &self.substrate.entities,
                owner,
                before,
            ) {
                self.raise_module_event(rules, effects, event);
            }
            assign_null_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                owner,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        crate::sim::world::enter_idle_mode(
            self,
            owner,
            rules,
            Some(rules.overlay_registry()),
            effects,
        );
    }
}

/// A successful ExitUnit or PointerExpired release re-adds the owner to
/// its team to rejoin (`+0x434`, `Add_Member(owner, 0)` at `0x0062A759`
/// and `0x0062A3BC`), which asks `Can_Add`; the add is left for the world
/// caller ([`CallFollowUp::TeamAdd`](crate::sim::world::CallFollowUp::TeamAdd)).
fn parasite_rejoin_team(call_follow_ups: &mut CallFollowUps, teams: &TeamScriptVm, owner: u64) {
    if let Some(team) = teams.team_to_rejoin(owner) {
        call_follow_ups.push(crate::sim::world::CallFollowUp::TeamAdd { team, id: owner });
    }
}

/// `+0x432` reselect memo, consumed only by successful releases
/// (`0x0062A71C`, `0x0062A37F`) for a human player's house
/// (`HouseClass::IsHumanPlayer @ 0x0050B6F0`), then Select (vt+0x14C,
/// `0x0062A744`/`0x0062A3A7`) with the current voice latch, whose Tag
/// event and tail the caller applies when its call returns.
fn parasite_reselect(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    owner: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = entities.get(owner) else {
        return;
    };
    if !entity.parasite.limbo_reselect || !house_is_human_player(session, houses, entity.owner()) {
        return;
    }
    if let Some(entity) = entities.get_mut(owner) {
        entity.parasite.limbo_reselect = false;
    }
    techno_select(
        entities,
        call_follow_ups,
        interner,
        session,
        fog,
        alliances,
        lifecycle_outputs,
        houses,
        owner,
        UninitContext::new(rules).with_effects(effects),
    );
}

impl Simulation {
    /// ParasiteClass AI `0x00629FD0`, run at the tail of the victim's
    /// `FootClass::AI` (`0x004DAEE1..0x004DAEF3`).
    pub(crate) fn parasite_ai_for_victim(
        &mut self,
        victim: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        let Some(owner) = self
            .substrate
            .entities
            .get(victim)
            .and_then(|v| v.parasite.eater)
        else {
            return;
        };
        let Some(owner_entity) = self.substrate.entities.get(owner) else {
            return;
        };
        let Some(state) = owner_entity.parasite.class() else {
            return;
        };
        let Some(victim) = state.victim else {
            return;
        };
        let Some(owner_object) = self.object_type(owner_entity.type_ref(), rules) else {
            return;
        };
        if owner_uses_grapple(owner_object) {
            self.parasite_grapple(owner, victim, rules, overlay_registry, effects);
            return;
        }
        let Some(weapon) = weapon_zero(rules, owner_object, owner_entity.veterancy.rank()) else {
            return;
        };
        let Some(warhead_name) = weapon.warhead.as_deref() else {
            return;
        };
        let Some(warhead) = rules.weapon_warhead(weapon) else {
            return;
        };
        if !state.damage.expired(frame as i32) {
            return;
        }
        let (rof, damage, paralyzes) = (weapon.rof, weapon.damage, warhead.paralyzes);
        let anims = &weapon.anim;
        let warhead_id = self.interner.intern(warhead_name);
        self.substrate
            .entities
            .get_mut(owner)
            .unwrap()
            .parasite
            .class_mut()
            .unwrap()
            .damage = CdTimer::started(frame as i32, rof);
        let Some(victim_entity) = self.substrate.entities.get_mut(victim) else {
            return;
        };
        victim_entity.parasite.paralysis = CdTimer::started(frame as i32, paralyzes);
        let infantry = victim_entity.category() == EntityCategory::Infantry;
        let location = ground_pose::position_world_coord(&victim_entity.position);
        let raw = victim_entity.body_facing_current(frame);
        let (amount, ignore_defenses) = if infantry {
            // 0x0062A0AF: an Infantry victim takes its own current Health,
            // ignoring defenses: one bite kills unless ReceiveDamage refuses.
            (victim_entity.health.current(), true)
        } else {
            if let Some(system) = rules
                .combat_damage
                .default_spark_system
                .as_deref()
                .and_then(|name| rules.ps_type_id_by_name(name))
            {
                spawn_particle_system(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    self.map.resolved_terrain.as_ref(),
                    self.map.smudge_grid.as_ref(),
                    &mut self.alpha_shapes,
                    system,
                    glam::IVec3::new(location.x, location.y, location.z),
                    None,
                    None,
                    glam::IVec3::ZERO,
                    None,
                    rules,
                );
            }
            // RESIDUAL: native reads Anim[dir8] of any non-empty list
            // without a bound check (`0x0062A11D..0x0062A138`), so a list
            // under eight entries reads past its end; VERA plays none there.
            // Retail parasite weapons list eight or none.
            if let Some(name) = anims
                .get(usize::from(dir_from_facing16(raw)))
                .filter(|_| !anims.is_empty())
            {
                let world = crate::sim::anim_class::AnimWorldCoord {
                    x: location.x,
                    y: location.y,
                    z: location.z,
                };
                let (rx, ry, sx, sy, z) = world.to_cell_sub_z();
                let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
                    loop_count: 1,
                    draw_flags: 0x600,
                    ..crate::sim::components::AnimClassSpawnDescriptor::new(
                        self.interner.intern(name),
                        rx,
                        ry,
                        sx,
                        sy,
                        z,
                    )
                };
                if let Err(error) = spawn_anim_at_world(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    descriptor,
                    world,
                ) {
                    log::debug!("parasite bite anim [{name}] did not construct: {error}");
                }
            }
            //62A173..62A203: one ranged side after the real constructors,
            // then a two-lepton impact offset. The wrapping first quarter
            // turn precedes MOVSX; the shared radians owner subtracts the
            // second0x3FFF after sign extension. Truncate Y before X.
            use crate::util::native_x87::{NativeF32Bits, X87Chop53 as X};
            let lateral = if self.scenario_rng.next_range_i32_inclusive(0, 1) == 0 {
                2
            } else {
                -2
            };
            let angle = X::load_f64(crate::util::direction_tables::radians_from_facing16(
                raw.wrapping_sub(0x3fff),
            ))
            .expect("finite parasite bite facing");
            let trig = crate::util::retail_trig::TrigTable::embedded();
            let y = X::ftol_i32_low_masked(X::sub(
                X::load_i32(location.y),
                X::mul(trig.sin_from_table(angle), X::load_i32(lateral)),
            ));
            let x = X::ftol_i32_low_masked(X::add(
                X::mul(trig.cos_from_table(angle), X::load_i32(lateral)),
                X::load_i32(location.x),
            ));
            //62A21C: the victim's actual ApplyRocker70B280. Its single
            // owner retains loaded-model admission, Weight and rate stores.
            let request = self.substrate.entities.get(victim).and_then(|entity| {
                let handle = self.interner.type_handle(entity.type_ref(), rules)?;
                let object = rules.object_by_handle(handle);
                Some(crate::sim::rocking::RockerImpulse {
                    position: [location.x, location.y, location.z],
                    origin: [x, y, location.z],
                    body_facing: raw,
                    force: NativeF32Bits::from_bits(0x3fc0_0000),
                    weight: object.weight,
                    no_dampen: false,
                    has_loaded_voxel: rules.object_has_loaded_voxel(handle),
                })
            });
            if let Some(request) = request {
                crate::sim::rocking::apply_rocker_impulse(
                    &mut self.substrate.entities.get_mut(victim).unwrap().rocking,
                    request,
                );
            }
            (damage, false)
        };
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            victim,
            amount,
            0,
            owner,
            None,
            warhead_id,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses,
                arg6: true,
            },
        );
        self.commit_direct_damage_receiver(rules, overlay_registry, event, effects);
    }

    /// ExitUnit `0x0062A4A0`: forced release from the victim.
    pub(crate) fn parasite_exit_unit(
        &mut self,
        owner: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        let Some(owner_entity) = self.substrate.entities.get(owner) else {
            return;
        };
        let Some(victim) = owner_entity.parasite.class().and_then(|s| s.victim) else {
            return;
        };
        let Some(owner_object) = self.object_type(owner_entity.type_ref(), rules) else {
            return;
        };
        let naval = owner_object.naval;
        let suppressed = owner_entity
            .parasite
            .class()
            .is_some_and(|s| s.suppression.remaining(frame as i32) != 0);
        let (speed_type, movement_zone) = (owner_object.speed_type, owner_object.movement_zone);
        let rof =
            weapon_zero(rules, owner_object, owner_entity.veterancy.rank()).map_or(0, |w| w.rof);
        let Some(victim_entity) = self.substrate.entities.get(victim) else {
            return;
        };
        let raw = victim_entity.body_facing_current(frame);
        let released = if dir_from_facing16(raw) <= 2 {
            raw.wrapping_add(0x3FFF)
        } else {
            raw.wrapping_sub(0x3FFF)
        };
        let victim_cell = (
            victim_entity.position.rx() as i16,
            victim_entity.position.ry() as i16,
        );
        if !naval && suppressed {
            // 0x0062A89B: the owner dies with its host.
            self.substrate
                .entities
                .get_mut(owner)
                .unwrap()
                .health
                .set(0);
            self.substrate.detach_parasite_victim(owner, victim, frame);
            self.uninit_with_context(owner, UninitContext::new(rules).with_effects(effects));
            return;
        }
        let requested = if naval {
            let (dx, dy) = DIRECTION_DELTAS[usize::from(dir_from_facing16(released))];
            (
                victim_cell.0.wrapping_add(dx as i16),
                victim_cell.1.wrapping_add(dy as i16),
            )
        } else {
            victim_cell
        };
        let cell = if cell_clear_for(
            &self.substrate.raw_cell_occupation,
            self.map.zone_grid.as_ref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            requested,
            speed_type,
            movement_zone,
        ) {
            Some(requested)
        } else {
            techno_nearby_location(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                self.map.zone_grid.as_ref(),
                self.map.path_grid.as_deref(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                self.session.binary_frame(),
                victim,
                None,
                rules,
            )
        };
        // 0x0062A5E8..0x0062A61F: Unlimbo at the chosen cell's GetCoords.
        // vt+0xD8: the class half, then the Reveal, which snaps the body to
        // the direction (`0x006F6DAA`).
        let placed = cell.is_some_and(|cell| {
            let coords = target_cell_coord(
                cell.0 as u16,
                cell.1 as u16,
                self.map
                    .resolved_terrain
                    .as_ref()
                    .map(NativeCellQuery::canonical)
                    .as_ref(),
            );
            parasite_can_place_at_victim(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                owner,
                victim,
                rules,
            ) && parasite_unlimbo_request(
                self.playfield_bounds(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &mut self.substrate.entities, &mut self.substrate.slave_managers,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &self.team_script_vm,
                &self.houses,
                &self.map,
                &self.ares_firestorm,
                owner,
                coords,
                rules,
            )
            .is_some_and(|request| {
                matches!(
                    self.try_reveal_entity_with_context(
                        owner,
                        request,
                        UninitContext::new(rules)
                            .with_effects(effects)
                            .with_unlimbo_facing(Some(round_facing16_to_8(released))),
                    ),
                    RevealOutcome::Revealed { .. }
                )
            })
        });
        if placed {
            parasite_reselect(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_outputs,
                &self.houses,
                owner,
                rules,
                effects,
            );
            self.apply_call_follow_ups(rules, effects);
            parasite_rejoin_team(
                &mut self.substrate.call_follow_ups,
                &self.team_script_vm,
                owner,
            );
            self.apply_call_follow_ups(rules, effects);
            self.parasite_released_owner_orders(owner, true, rules, effects);
            if let Some(entity) = self.substrate.entities.get_mut(owner) {
                entity.parasite.paralysis = CdTimer::started(frame as i32, rof.wrapping_mul(3));
            }
            // ExitUnit62A7E0..62A84B, before clearing the victim fields.
            reset_parasite_grapple(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                owner,
                rules,
            );
        } else {
            self.substrate
                .entities
                .get_mut(owner)
                .unwrap()
                .health
                .set(0);
            self.uninit_with_context(owner, UninitContext::new(rules).with_effects(effects));
        }
        self.substrate.detach_parasite_victim(owner, victim, frame);
    }
}

/// ParasiteClass::PointerExpired `0x0062A260`, forwarded by the victim's
/// `FootClass::PointerExpired @ 0x004D99AA..0x004D99C6` while the owner
/// is alive. Returns without effect unless `expired` is the victim.
/// NPatch NPExt item 26 (#2957): whether the victim died high enough in
/// flight that the eject keeps its air coordinate and crashes. Native's
/// `CanPlaceAtVictim 0x0062AB52` refuses such a victim and
/// `GetReleaseCoords 0x0062AC30` then snaps to the ground cell under it.
fn npatch_air_eject(
    entities: &EntityStore,
    interner: &StringInterner,
    map: &WorldMap,
    victim: u64,
    rules: &RuleSet,
) -> bool {
    rules.keeps_air_parasite_eject_aloft()
        && entities.get(victim).is_some_and(|victim| {
            crate::sim::movement::air_movement::is_high_flying(
                victim,
                map.resolved_terrain.as_ref(),
                Some((rules, interner)),
            )
        })
}

impl Simulation {
    pub(crate) fn parasite_pointer_expired(
        &mut self,
        owner: u64,
        expired: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        let Some(state) = self
            .substrate
            .entities
            .get(owner)
            .and_then(|o| o.parasite.class())
        else {
            return;
        };
        if state.victim != Some(expired) {
            return;
        }
        let victim = expired;
        // NPatch NPExt item 26 (#2957): a parasite whose victim dies in
        // flight releases at the victim's air coordinate and crashes.
        let air_eject = npatch_air_eject(
            &self.substrate.entities,
            &self.interner,
            &self.map,
            victim,
            rules,
        );
        let suppressed = state.suppression.remaining(frame as i32) != 0;
        // Owner vtable +0x160 (0x0041BF40): Iron Curtain protects it here.
        let owner_protected = self.substrate.entities.get(owner).is_some_and(|o| {
            crate::sim::superweapon::invulnerability::is_invulnerable(
                o.invulnerability.as_ref(),
                frame,
            )
        });
        if suppressed && !owner_protected {
            if let Some(entity) = self.substrate.entities.get_mut(victim) {
                entity.parasite.eater = None;
            }
            self.substrate.clear_parasite_victim(owner);
            self.uninit_with_context(owner, UninitContext::new(rules).with_effects(effects));
            return;
        }
        let victim_raw = self
            .substrate
            .entities
            .get(victim)
            .map_or(0, |v| v.body_facing_current(frame));
        let coords = parasite_release_coords(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &mut self.scenario_rng,
            &self.map.resolved_terrain,
            self.map.overlay_grid.as_ref(),
            self.session.binary_frame(),
            owner,
            victim,
            rules,
            air_eject,
        );
        // Ares 3.0 ParasiteClass_PointerGotInvalid (1005CF20, hook
        // 0x62A2F8): a non-naval Unit or an Infantry owner whose victim is
        // at least two levels up (GetHeight 208) drops from the victim's
        // Location as a bomb (+0x8D, +0x8F).
        let coords = if rules.ares() && !air_eject {
            let terrain = self.map.resolved_terrain.as_ref();
            let falls =
                self.substrate
                    .entities
                    .get(owner)
                    .is_some_and(|eater| match eater.category() {
                        EntityCategory::Unit => self
                            .object_type(eater.type_ref(), rules)
                            .is_some_and(|object| !object.naval),
                        EntityCategory::Infantry => true,
                        _ => false,
                    });
            let drop = self
                .substrate
                .entities
                .get(victim)
                .filter(|victim| {
                    falls
                        && crate::sim::movement::air_movement::current_fly_height(victim, terrain)
                            >= 2 * crate::util::lepton::LEPTONS_PER_LEVEL as i32
                })
                .map(|victim| ground_pose::object_location(victim, terrain));
            if drop.is_some()
                && let Some(eater) = self.substrate.entities.get_mut(owner)
            {
                eater.begin_bomb_fall();
            }
            drop.or(coords)
        } else {
            coords
        };
        // 0x0062A2F8..0x0062A379: the 0xA8E7AC bracket around Unlimbo
        // (vt+0xD8): the class half, then the Reveal, which snaps the body
        // to the direction (`0x006F6DAA`).
        let placed = coords.is_some_and(|coords| {
            let bracket = self.object_placement_scope.open();
            let result = parasite_unlimbo_request(
                self.playfield_bounds(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &mut self.substrate.entities, &mut self.substrate.slave_managers,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &self.team_script_vm,
                &self.houses,
                &self.map,
                &self.ares_firestorm,
                owner,
                coords,
                rules,
            )
            .is_some_and(|request| {
                matches!(
                    self.try_reveal_entity_with_context(
                        owner,
                        request,
                        UninitContext::new(rules)
                            .with_effects(effects)
                            .with_unlimbo_facing(Some(round_facing16_to_8(victim_raw))),
                    ),
                    RevealOutcome::Revealed { .. }
                )
            });
            self.object_placement_scope.close(bracket);
            result
        });
        if placed {
            if air_eject {
                // The eject appears at the air position and crashes there,
                // not standing on the ground under the kill.
                self.foot_crash(owner, None, rules, effects);
            } else {
                parasite_reselect(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.session,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &self.houses,
                    owner,
                    rules,
                    effects,
                );
                self.apply_call_follow_ups(rules, effects);
                parasite_rejoin_team(
                    &mut self.substrate.call_follow_ups,
                    &self.team_script_vm,
                    owner,
                );
                self.apply_call_follow_ups(rules, effects);
                self.parasite_released_owner_orders(owner, true, rules, effects);
            }
        } else {
            self.substrate
                .entities
                .get_mut(owner)
                .unwrap()
                .health
                .set(0);
            self.uninit_with_context(owner, UninitContext::new(rules).with_effects(effects));
        }
        self.substrate.clear_parasite_victim(owner);
    }
}

/// GetReleaseCoords `0x0062AC30`.
fn parasite_release_coords(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    owner: u64,
    victim: u64,
    rules: &RuleSet,
    air_eject: bool,
) -> Option<DriveCoord> {
    let victim_entity = substrate.entities.get(victim)?;
    let owner_is_unit = substrate
        .entities
        .get(owner)
        .is_some_and(|o| o.category() == EntityCategory::Unit);
    let victim_on_bridge = victim_entity.on_bridge();
    let terrain = resolved_terrain.as_ref();
    let cells = terrain.map(NativeCellQuery::canonical);
    if air_eject {
        // NPatch NPExt item 26 (#2957): keep the victim's world coordinate,
        // Z included, instead of the ground cell under it.
        let coords = ground_pose::position_world_coord(&victim_entity.position);
        substrate.entities.get_mut(owner)?.on_bridge.store(false);
        return Some(coords);
    }
    let fixed_deck_at = |(x, y)| {
        let terrain = terrain?;
        let index = terrain.native_fixed_cell_index(x, y)?;
        ground_pose::corrected_deck_z(
            terrain,
            crate::map::cell_index::NativeCellIdentity::Real(index),
        )
    };
    if parasite_can_place_at_victim(
        &substrate.occupancy,
        &substrate.entities,
        interner,
        terrain_objects,
        resolved_terrain.as_ref(),
        overlays,
        owner,
        victim,
        rules,
    ) {
        let victim_entity = substrate.entities.get(victim)?;
        let mut coords = ground_pose::position_world_coord(&victim_entity.position);
        if owner_is_unit {
            let cell = ((coords.x / 256) as i16, (coords.y / 256) as i16);
            coords = target_cell_coord(cell.0 as u16, cell.1 as u16, cells.as_ref());
            if victim_on_bridge {
                coords.z = fixed_deck_at(cell)
                    .unwrap_or_else(|| ground_pose::z_at_height(coords.z, 0, true));
            }
        }
        substrate
            .entities
            .get_mut(owner)?
            .on_bridge
            .store(victim_on_bridge);
        return Some(coords);
    }
    let frame = binary_frame;
    let raw = victim_entity.body_facing_current(frame);
    let victim_cell = (
        victim_entity.position.rx() as i16,
        victim_entity.position.ry() as i16,
    );
    let (dx, dy) = DIRECTION_DELTAS[usize::from(dir_from_facing16(raw))];
    let adjacent = (
        victim_cell.0.wrapping_add(dx as i16),
        victim_cell.1.wrapping_add(dy as i16),
    );
    let naval_owner = substrate
        .entities
        .get(owner)
        .and_then(|o| interner.object_type(o.type_ref(), rules))
        .is_some_and(|o| o.naval);
    if !naval_owner
        && land_blocks_release(resolved_terrain.as_ref(), overlays, adjacent, victim_cell)
    {
        return None;
    }
    // ParasiteClass::GetReleaseCoords 0x62ADCF..0x62AE42. A failed
    // PlaceInfantryInCell supplies the zero coordinate. A Unit converts
    // even that point to its cell center before the final sentinel check.
    let center = target_cell_coord(adjacent.0 as u16, adjacent.1 as u16, cells.as_ref());
    let empty = DriveCoord { x: 0, y: 0, z: 0 };
    let mut coords = Simulation::place_infantry_in_ground_cell(
        interner,
        &mut *rng,
        &*substrate,
        resolved_terrain,
        rules,
        center,
    )
    .map_or(empty, |spot| {
        crate::sim::movement::walk_head::selected_head(center, spot, center.z, false)
    });
    if owner_is_unit {
        coords = crate::sim::cell_rect::get_cellclass_fallback_leptons(terrain, coords.x, coords.y)
            .get_coords();
    }
    // 0x62AEA0..0x62AED0 compares the candidate's ground Z to the host
    // cell's Z. The deck height is applied only after choosing its layer.
    let release_cell = ((coords.x / 256) as i16, (coords.y / 256) as i16);
    let on_bridge = cell_has_bridge(resolved_terrain.as_ref(), release_cell)
        && (victim_on_bridge
            || coords.z
                < target_cell_coord(victim_cell.0 as u16, victim_cell.1 as u16, cells.as_ref()).z);
    if on_bridge {
        coords.z = fixed_deck_at(release_cell)
            .unwrap_or_else(|| ground_pose::z_at_height(coords.z, 0, true));
    }
    substrate
        .entities
        .get_mut(owner)?
        .on_bridge
        .store(on_bridge);
    (coords != empty).then_some(coords)
}

/// CanPlaceAtVictim `0x0062AB40`.
fn parasite_can_place_at_victim(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    owner: u64,
    victim: u64,
    rules: &RuleSet,
) -> bool {
    let Some(victim_entity) = entities.get(victim) else {
        return false;
    };
    // Victim vtable +0x54 (IsInAir, `0x0062AB52`).
    if crate::sim::movement::air_movement::is_high_flying(
        victim_entity,
        terrain,
        Some((rules, interner)),
    ) {
        return false;
    }
    let cell = (
        victim_entity.position.rx() as i16,
        victim_entity.position.ry() as i16,
    );
    let owner_entity = entities.get(owner);
    let naval = owner_entity
        .and_then(|o| interner.object_type(o.type_ref(), rules))
        .is_some_and(|o| o.naval);
    if !naval {
        if owner_entity.is_some_and(|o| o.category() == EntityCategory::Unit)
            && terrain_objects
                .cell_index()
                .contains_key(&(cell.0 as u16, cell.1 as u16))
        {
            return false;
        }
        if land_blocks_release(terrain, overlays, cell, cell) {
            return false;
        }
    }
    occupancy
        .first_building_on_layer(
            cell.0 as u16,
            cell.1 as u16,
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
        .is_none()
}

/// Water/Beach/Rock land refuses a release unless the reference cell has a
/// bridge flag or a bridge overlay (`0x0062ABB9..0x0062AC04`). Native reads
/// the bridge tests from the victim's own cell even for the adjacent path.
fn land_blocks_release(
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    cell: (i16, i16),
    bridge_reference: (i16, i16),
) -> bool {
    use crate::rules::terrain_rules::LandType;
    let land = terrain
        .and_then(|t| t.cell(cell.0 as u16, cell.1 as u16))
        .map(|c| c.land_type);
    let restricted = land.is_some_and(|land| {
        land == LandType::Water.as_index()
            || land == LandType::Beach.as_index()
            || land == LandType::Rock.as_index()
    });
    if !restricted {
        return false;
    }
    let overlay = overlays.and_then(|grid| {
        grid.cell(bridge_reference.0 as u16, bridge_reference.1 as u16)
            .overlay_id
    });
    let overlay_bridge = overlay.is_some_and(|id| {
        use crate::sim::bridge_state::{ordinary, ramp_repair::Family};
        ordinary::standing(i32::from(id), Family::Low)
            || ordinary::standing(i32::from(id), Family::High)
    });
    !(cell_has_bridge(terrain, bridge_reference) || overlay_bridge)
}

fn cell_has_bridge(resolved_terrain: Option<&ResolvedTerrainGrid>, cell: (i16, i16)) -> bool {
    resolved_terrain.is_some_and(|terrain| {
        terrain.native_cell_flags(terrain.native_cell_identity(cell)) & 0x100 != 0
    })
}

/// [`check_cell_passability`](crate::sim::cell_rect::check_cell_passability)
/// (`0x0062A61F`) with (SpeedType, 0, 0, zone, MovementZone, -1, 1),
/// where zone is `GetZoneID(cell, MovementZone, 0)` (`0x0062A5CF..0x0062A61E`).
fn cell_clear_for(
    raw_occupation: &RawCellOccupationGrid,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    cell: (i16, i16),
    speed_type: crate::rules::locomotor_type::SpeedType,
    movement_zone: crate::rules::locomotor_type::MovementZone,
) -> bool {
    use crate::sim::cell_rect::{CellPassabilityArgs, CellRef, check_cell_passability};
    let (Some(terrain), Some(zones)) = (resolved_terrain, zone_grid) else {
        return false;
    };
    let target = (cell.0 as u16, cell.1 as u16);
    let Some(terrain_cell) = terrain.cell(target.0, target.1) else {
        return false;
    };
    check_cell_passability(
        &CellRef::Real(terrain_cell),
        CellPassabilityArgs {
            speed_type,
            ignore_infantry: false,
            ignore_vehicles: false,
            zone: zones.get_zone_id_native(terrain, target, movement_zone, false),
            movement_zone,
            level: None,
            is_bridge: true,
        },
        &cell_passability_map(raw_occupation, zone_grid, resolved_terrain, overlays),
    )
    .admits()
}

/// What the LimboLaunch block of `TechnoClass::Fire` read before the firer's
/// Limbo (`0x006FF7F3`), for [`finish_limbo_launch`] after it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LimboLaunch {
    /// The current frame, from which a target's launch lock counts
    /// (`0x006FF809..0x006FF81F`).
    frame: u32,
    /// The shot's object target; `None` for a cell.
    target_id: Option<u64>,
}

/// The class half of Unlimbo(coord, dir) (vt+0xD8) for a released or
/// returning owner ([`unlimbo_class_entry`]: InfantryClass::Unlimbo
/// `0x0051DFF0`'s PlaceInfantryInCell `0x00481180` for an infantryman,
/// then Object's class `Can_Enter_Cell` `0x005F4F1B..0x005F4F49` unless
/// the caller raised `0x00A8E7AC`). Answers the owner's Reveal request,
/// or `None` when the placement finds no spot. The world callers
/// (`parasite_return_to_launch_cell`, `parasite_exit_unit`,
/// `parasite_pointer_expired`) then make the Reveal
/// (`try_reveal_entity_with_context`) with Unlimbo's direction, which
/// snaps the body (`0x006F6DAA`).
#[must_use = "try_reveal_entity_with_context the owner with it and Unlimbo's direction"]
fn parasite_unlimbo_request(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    owner: u64,
    coord: DriveCoord,
    rules: &RuleSet,
) -> Option<RevealRequest> {
    let rx = (coord.x / 256) as u16;
    let ry = (coord.y / 256) as u16;
    // The stored level beside the coordinate: a deck release from
    // GetReleaseCoords (`0x0062AC60..0x0062ACF6`) uses the selected deck
    // with the owner's OnBridge; a cell's GetCoords is its ground.
    let ground_level = terrain_cell_level(map.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
    let coord_level =
        u8::try_from(coord.z.max(0) / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
            .unwrap_or(u8::MAX);
    let requested = RevealPosition::new(
        rx,
        ry,
        ground_level.max(coord_level),
        Some(coord.z),
        crate::util::fixed_math::SimFixed::from_num(coord.x.rem_euclid(256)),
        crate::util::fixed_math::SimFixed::from_num(coord.y.rem_euclid(256)),
    );
    let (position, placement) = unlimbo_class_entry(
        playfield_bounds,
        object_placement_scope.depth(),
        occupancy,
        raw_occupation,
        entities, slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        rng,
        fog,
        alliances,
        teams,
        houses,
        map.path_grid.as_deref(),
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        ares_firestorm,
        owner,
        requested,
        PlacementEvidence::EvaluateMark,
        rules,
    )?;
    Some(RevealRequest {
        position,
        placement,
        logic_eligible: true,
    })
}

/// `TechnoClass::Fire @ 0x006FF749..0x006FF7E9`, the LimboLaunch block
/// up to the firer's Limbo (`0x006FF7F3`), after the shot's bullet was
/// launched: the ReselectIfLimboed memo and the team to rejoin. Answers
/// what [`finish_limbo_launch`] needs; `None`, writing nothing, for
/// a firer that is gone or has no type. The world caller (`fireat_tail`)
/// then Limbos the firer (`techno_limbo_with_context`) and finishes.
#[must_use = "techno_limbo_with_context the firer, then finish_limbo_launch"]
pub(crate) fn prepare_limbo_launch(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    firer: u64,
    target: super::TargetKind,
    rules: &RuleSet,
) -> Option<LimboLaunch> {
    let frame = session.binary_frame();
    let entity = entities.get(firer)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let target_id = match target {
        super::TargetKind::Entity(id) => Some(id),
        super::TargetKind::Cell(..) => None,
    };
    let target_entity = target_id.and_then(|id| entities.get(id));
    let target_infantry =
        target_entity.is_some_and(|target| target.category() == EntityCategory::Infantry);
    // 0x006FF763..0x006FF79C: ReselectIfLimboed memo for a selected firer
    // of a human player's house (IsHumanPlayer 0x0050B6F0, 0x006FF786)
    // jumping an Infantry target.
    let reselect = object.reselect_if_limboed
        && entity.seldom.selection.is_selected()
        && house_is_human_player(session, houses, entity.owner())
        && target_infantry;
    if reselect {
        entities.get_mut(firer).unwrap().parasite.limbo_reselect = true;
    }
    // 0x006FF7A3..0x006FF7E9: a RejoinTeamIfLimboed= Foot jumping an
    // Infantry target remembers its team (+0x434) before the firer's
    // Limbo takes it off the team (0x004D9744); its release re-adds it
    // (`parasite_rejoin_team`).
    if object.rejoin_team_if_limboed && target_infantry {
        teams.remember_team_to_rejoin(firer);
    }
    Some(LimboLaunch { frame, target_id })
}

/// `TechnoClass::Fire @ 0x006FF749..0x006FF872`, the LimboLaunch block
/// after the firer's Limbo (`0x006FF7F3`), which the world caller
/// (`fireat_tail`) makes between [`prepare_limbo_launch`] and this:
/// a `Parasite=` warhead's target lock and the re-fire of the shot's
/// `bullet` with the firer as its Owner.
pub(crate) fn finish_limbo_launch(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &WorldMap,
    alpha_shapes: &mut AlphaShapes,
    firer: u64,
    launch: LimboLaunch,
    weapon: &crate::rules::weapon_type::WeaponType,
    bullet: Option<u64>,
    rules: &RuleSet,
) {
    let LimboLaunch { frame, target_id } = launch;
    let parasite = rules
        .weapon_warhead(weapon)
        .is_some_and(|warhead| warhead.parasite);
    // 0x006FF809..0x006FF81F: lock a Foot target for 20 frames.
    if parasite
        && let Some(target) = target_id.and_then(|id| substrate.entities.get_mut(id))
        && matches!(
            target.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        )
    {
        target.parasite.launch_lock = frame.wrapping_add(LAUNCH_LOCK_FRAMES);
    }
    // 0x006FF825..0x006FF86C: the firer's Limbo detached the bullet's
    // Owner, so the bullet is Limboed, re-Constructed (`0x004664C0`) with
    // the firer, the same target, damage, warhead, speed and bright, and
    // re-fired (vtable `+0x1F0`) from the same launch coordinate and
    // velocity. The state it rebuilds is the launch's own, except the
    // Owner and the Logic slot, which moves to the tail. An Inviso one
    // (`[SQDJUMP]`) is re-placed on its target and keeps the OnBridge
    // flag FireAt copied (`0x006FF0B0`): Limbo `0x005F4D30`, Fire and
    // Unlimbo's own body never write `+0x8C`.
    if parasite && let Some(bullet) = bullet {
        let flat = substrate.display.layer_of(bullet)
            == Some(crate::sim::world::display_layers::DisplayLayer::SURFACE);
        if unregister_non_entity_object(
            substrate,
            terrain_objects,
            projectiles,
            waves,
            map.smudge_grid.as_ref(),
            bullet,
        ) {
            projectiles.set_owner(bullet, firer);
            Simulation::construct_bullet_scheme(
                interner,
                substrate,
                houses,
                projectiles,
                bullet,
                rules,
            );
            let registered = register_projectile(
                substrate,
                terrain_objects,
                lifecycle_test_events,
                projectiles,
                waves,
                map.smudge_grid.as_ref(),
                bullet,
                flat,
            );
            debug_assert!(registered);
            unlimbo_alpha_shape(
                &substrate.entities,
                &substrate.anims,
                &substrate.voxel_anims,
                &substrate.particle_systems,
                interner,
                terrain_objects,
                projectiles,
                map.resolved_terrain.as_ref(),
                alpha_shapes,
                bullet,
                crate::sim::world::ObjectKind::Projectile,
                rules,
            );
        }
    }
}

impl Simulation {
    /// FootClass::PointerExpired `0x004D998C..0x004D99CD`, after the Techno
    /// body, for one listener. `removed` is the expiry's control: UnInit
    /// rather than a cloak's Detach_All(false).
    ///
    /// Ares FootClass_PointerGotInvalid_Parasite10048280 (hook4D99AA)
    /// forwards the real control instead of stock's constant true, and
    /// ParasiteClass_PointerGotInvalid_Cloak100482D0 (hook62A283) releases
    /// the victim only when it was removed; the victim clears its own link
    /// only then too. A victim that cloaks keeps its parasite.
    pub(crate) fn foot_parasite_pointer_expired(
        &mut self,
        listener: u64,
        expired: u64,
        removed: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let removed = !rules.ares() || removed;
        let Some(eater) = self
            .substrate
            .entities
            .get(listener)
            .and_then(|l| l.parasite.eater)
        else {
            return;
        };
        let eater_health = |sim: &Simulation, eater: u64| {
            sim.substrate
                .entities
                .get(eater)
                .map_or(0, |e| e.health.current())
        };
        // 0x004D998C..0x004D99A4: an expiring eater that is dead drops the
        // link (the scenario-ended arm has no represented state).
        if eater == expired && eater_health(self, eater) == 0 {
            let frame = self.session.binary_frame();
            let entity = self.substrate.entities.get_mut(listener).unwrap();
            entity.parasite.eater = None;
            if rules.ends_paralysis_with_dead_squid() {
                entity.parasite.end_paralysis(frame);
            }
        }
        // 0x004D99AA..0x004D99C6: forward to a live eater's ParasiteClass.
        if let Some(eater) = self
            .substrate
            .entities
            .get(listener)
            .and_then(|l| l.parasite.eater)
            && eater_health(self, eater) > 0
            && removed
        {
            self.parasite_pointer_expired(eater, expired, rules, effects);
        }
        // 0x004D99C9: the victim itself expiring clears its own link.
        if expired == listener
            && removed
            && let Some(entity) = self.substrate.entities.get_mut(listener)
        {
            entity.parasite.eater = None;
        }
    }

    /// FootClass::ReceiveDamage `0x004D7330` prefix, ahead of the Techno
    /// receiver: a Sonic hit ejects the parasite (and drops the shooter's
    /// Target), a third party's raw damage above the eater type's
    /// SuppressionThreshold arms `2*damage - threshold` of suppression, and a
    /// heal (negative damage) arms 50 and ejects.
    pub(crate) fn foot_receive_damage_parasite_prefix(
        &mut self,
        victim: u64,
        source: Option<u64>,
        raw_damage: i32,
        warhead: crate::sim::intern::InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        let Some(eater) = self
            .substrate
            .entities
            .get(victim)
            .and_then(|v| v.parasite.eater)
        else {
            return;
        };
        let sonic = self
            .interner
            .warhead_type(warhead, rules)
            .is_some_and(|w| w.sonic);
        if sonic {
            self.parasite_exit_unit(eater, rules, effects);
            let before = source.and_then(|id| {
                module_target_before(&self.substrate.entities, &self.trigger_runtime, id)
            });
            if let Some((source, passive_scan)) =
                source.and_then(|id| self.substrate.entities.get_mut_with_passive_scan(id))
            {
                crate::sim::mission::concrete_effects::represented_assign_target(
                    source,
                    passive_scan,
                    None,
                    rules.ares_form(),
                    rules.keeps_interrupted_burst(),
                );
            }
            // Wasm module `TargetChanged` (`ext_modules::control`).
            if let Some(source) = source
                && let Some(event) = ModuleEvent::target_changed(
                    &self.trigger_runtime,
                    &self.substrate.entities,
                    source,
                    before,
                )
            {
                self.raise_module_event(rules, effects, event);
            }
            return;
        }
        let threshold = self
            .substrate
            .entities
            .get(eater)
            .and_then(|e| self.object_type(e.type_ref(), rules))
            .map_or(0, |o| o.suppression_threshold);
        if source != Some(eater)
            && raw_damage > threshold
            && let Some(state) = self
                .substrate
                .entities
                .get_mut(eater)
                .and_then(|e| e.parasite.class_mut())
        {
            state.suppress(frame, raw_damage.wrapping_mul(2).wrapping_sub(threshold));
        }
        if raw_damage < 0 {
            parasite_force_release(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                self.session.binary_frame(),
                eater,
                FORCED_RELEASE_SUPPRESSION_FRAMES,
            );
            self.apply_call_follow_ups(rules, effects);
        }
    }
}

/// The forced-release idiom of the repair, heal, Iron Curtain and grinder
/// sites: arm the suppression timer, then ExitUnit.
pub(crate) fn parasite_force_release(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    binary_frame: u32,
    eater: u64,
    suppression: i32,
) {
    let frame = binary_frame;
    if let Some(state) = entities.get_mut(eater).and_then(|e| e.parasite.class_mut()) {
        state.suppress(frame, suppression);
    }
    // ExitUnit is this release's last act: left for the world caller
    // ([`CallFollowUp::ParasiteExit`]), which makes it when its
    // call returns.
    call_follow_ups.push(CallFollowUp::ParasiteExit { owner: eater });
}

impl crate::sim::world::ObjectSubstrate {
    /// Victim-side reset shared by every release: ParalysisTimer {Frame, 0},
    /// Foot+694 = 0, Parasite.Victim = 0 (`0x0062A862..0x0062A88F`).
    fn detach_parasite_victim(&mut self, owner: u64, victim: u64, frame: u32) {
        if let Some(entity) = self.entities.get_mut(victim) {
            if let Some(rocking) = entity.rocking.as_mut() {
                rocking.set_angle_sideways(crate::util::fixed_math::SimFixed::ZERO);
            }
            entity.parasite.end_paralysis(frame);
            if entity.parasite.eater == Some(owner) {
                entity.parasite.eater = None;
            }
        }
        if let Some(state) = self
            .entities
            .get_mut(owner)
            .and_then(|o| o.parasite.class_mut())
        {
            state.victim = None;
        }
    }
    fn clear_parasite_victim(&mut self, owner: u64) {
        if let Some(state) = self
            .entities
            .get_mut(owner)
            .and_then(|o| o.parasite.class_mut())
        {
            state.victim = None;
        }
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "parasite_tests.rs"]
mod tests;
