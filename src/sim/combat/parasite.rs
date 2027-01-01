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
//! Each Foot's parasite fields are one [`FootParasite`](vera20k_sim_world::sim::combat::parasite_state::FootParasite): the owner holds its
//! `ParasiteState`, the victim the back-link to its eater.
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
//!   VERA's ports of those do not read [`FootParasite::is_paralyzed`](vera20k_sim_world::sim::combat::parasite_state::FootParasite::is_paralyzed) yet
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
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};
use crate::sim::components::{AnimClassSpawnDescriptor, DriveCoord};
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::ext_modules::module_target_before;
use crate::sim::find_nearby_cell::{
    NearbyArgs, NearbyFootprint, PassabilityArgs, nearby_passable_cell, techno_nearby_location,
};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::mega_mission::mega_mission;
use crate::sim::movement::force_track;
use crate::sim::movement::{ground_pose, target_cell_coord};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::begin_living_ship_sinking;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_is_human_player;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::register_projectile;
use crate::sim::world::techno_select;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::unlimbo_alpha_shape;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{
    FrameEffects, PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation,
    UninitContext,
};
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::direction_tables::{dir_from_facing16, round_facing16_to_8};
pub(crate) use grapple::reset_parasite_grapple;
use grapple::{
    GrappleCull, GrappleStep, attach_grapple_anim, clear_grapple, end_owner_paralysis,
    grapple_cull_admitted, grapple_holds, grapple_site, grapple_splashes, grapple_step,
    open_grapple, reset_grapple_progress, start_grapple_roll,
};

#[path = "parasite_grapple.rs"]
mod grapple;

pub use vera20k_sim_world::sim::combat::parasite_state::{
    CHRONO_WARP_SUPPRESSION_FRAMES, FORCED_RELEASE_SUPPRESSION_FRAMES, owner_uses_grapple,
};

/// `TechnoClass::Init_Managers @ 0x006F40FC..0x006F412A`: non-buildings whose
/// weapon 0 (the elite weapon when elite, through `GetWeapon(0)`) carries a
/// Parasite warhead own a ParasiteClass.
pub(crate) fn type_allocates_parasite(
    rules: &RuleSet,
    object: &ObjectType,
    category: EntityCategory,
    veterancy: u16,
) -> bool {
    !category.is_structure()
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
pub fn parasite_can_infect(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    owner: u64,
    victim: Option<u64>,
    rules: &RuleSet,
) -> bool {
    let Some(((victim_entity, victim_core), victim_object)) = victim
        .and_then(|id| entities.get_with_core(id))
        .and_then(|pair| Some((pair, interner.object_type(pair.0.type_ref(), rules)?)))
    else {
        return false;
    };
    if victim_entity
        .kratos_ae_stats()
        .immune
        .as_ref()
        .is_some_and(|immune| immune.parasite)
    {
        return false;
    }
    let naval_owner = entities
        .get(owner)
        .and_then(|o| interner.object_type(o.type_ref(), rules))
        .is_some_and(|object| object.naval);
    super::combat_weapon::ParasiteVictimFacts::of(
        victim_entity,
        victim_core.status(),
        victim_core.health(),
        victim_object,
        terrain,
        entities.parasite(victim_entity.stable_id()).eater(),
    )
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
        // AttachTo629A989..629A9D4 clears old grapple progress and its
        // dedicated animation before the damage timer and CanInfect query.
        if let Some(anim) = reset_grapple_progress(&mut self.substrate.entities, owner) {
            self.destroy_anim_with_context(anim, rules);
        }
        if !begin_attach(
            &mut self.substrate.entities,
            self.session.binary_frame(),
            owner,
        ) {
            return;
        }
        let admitted = victim.filter(|&victim| {
            parasite_can_infect(
                &self.substrate.entities,
                &self.interner,
                self.map.resolved_terrain.as_ref(),
                owner,
                Some(victim),
                rules,
            )
        });
        let Some(victim) = admitted else {
            self.parasite_release(owner, ParasiteRelease::Refused, rules, effects);
            return;
        };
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
        link_parasite(&mut self.substrate.entities, owner, victim);
    }
}

/// AttachTo's own writes before CanInfect: the rest of the grapple fields,
/// and the damage timer, whose first bite lands on the victim's next AI
/// visit (`0x0062A9D8`). `false` for an owner without a ParasiteClass.
fn begin_attach(entities: &mut EntityStore, frame: u32, owner: u64) -> bool {
    clear_grapple(entities, owner);
    let Some(state) = entities.parasite_class_mut(owner) else {
        return false;
    };
    state.arm_damage_timer(frame, 0);
    true
}

/// The two links of an attached pair: Foot+694 and Parasite.Victim.
fn link_parasite(entities: &mut EntityStore, owner: u64, victim: u64) {
    let (victim_entity, parasite) = entities.with_entity_and_parasite(victim).unwrap();
    // The eater is a holding any expiry reaches (the pointer-expiry index).
    let _ = victim_entity.note_names();
    parasite.attach_eater(owner);
    if let Some(state) = entities.parasite_class_mut(owner) {
        state.attach_victim(victim);
    }
}

/// Why a parasite's owner comes out of limbo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParasiteRelease {
    /// AttachTo refused the victim (`0x0062AA02..0x0062AAD6`): the owner
    /// returns to its launch cell. It neither reselects nor rejoins a team.
    Refused,
    /// ExitUnit `0x0062A4A0`: a forced release from the victim.
    Exit,
    /// ParasiteClass::PointerExpired `0x0062A260`, forwarded by the victim's
    /// `FootClass::PointerExpired @ 0x004D99AA..0x004D99C6` while the owner
    /// is alive: this object expired. Nothing happens unless it is the victim.
    VictimExpired(u64),
}

/// What becomes of a released owner.
enum ReleasePlan {
    /// Suppressed, it dies with its host. Its links are cut already.
    DiesWithHost,
    Unlimbo(ReleasePlace),
}

/// Where and how a released owner's Unlimbo places it.
struct ReleasePlace {
    /// `None` where no cell takes the owner, which deletes it.
    coords: Option<DriveCoord>,
    /// Unlimbo's DirType.
    facing: u8,
    /// The host died in flight: the owner appears at its air coordinate and
    /// crashes there, not standing on the ground under the kill.
    air_eject: bool,
    /// ExitUnit's victim, and the weapon ROF that paralyzes its owner.
    exit: Option<(u64, i32)>,
}

impl Simulation {
    /// The releases of a parasite's owner ([`ParasiteRelease`]): Unlimbo, the
    /// reselect and team rejoin of a successful one, and the orders all three
    /// end with. An owner that finds no place is deleted.
    pub(crate) fn parasite_release(
        &mut self,
        owner: u64,
        cause: ParasiteRelease,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        let plan = match cause {
            ParasiteRelease::Refused => {
                plan_refusal(&self.substrate.entities, &self.map, owner).map(ReleasePlan::Unlimbo)
            }
            ParasiteRelease::Exit => plan_exit(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.map,
                frame,
                owner,
                rules,
            ),
            ParasiteRelease::VictimExpired(victim) => plan_expiry(
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &mut self.scenario_rng,
                &self.map,
                frame,
                owner,
                victim,
                rules,
            ),
        };
        let place = match plan {
            None => return,
            Some(ReleasePlan::DiesWithHost) => {
                self.uninit_with_context(owner, UninitContext::new(rules).with_effects(effects));
                return;
            }
            Some(ReleasePlan::Unlimbo(place)) => place,
        };
        // 0x0062A2F8..0x0062A379: PointerExpired holds the 0xA8E7AC bracket
        // around its Unlimbo. vt+0xD8 is the class half, then the Reveal,
        // which snaps the body to the direction (`0x006F6DAA`).
        let bracket = matches!(cause, ParasiteRelease::VictimExpired(_))
            .then(|| self.object_placement_scope.open());
        let mut coords = place.coords;
        // Phobos ParasiteClass_TryInfect_MissBehaviorFix (hook 0x62AA32): a
        // refused jumper gets one more Unlimbo, at the nearest cell that takes
        // its type.
        let mut retry = cause == ParasiteRelease::Refused && rules.phobos();
        let placed = loop {
            let placed = coords
                .and_then(|coords| {
                    parasite_unlimbo_request(
                        self.playfield_bounds(),
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &mut self.substrate.entities,
                        &self.substrate.slave_managers,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &self.object_placement_scope,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &*self.team_script_vm,
                        &self.houses,
                        &self.map,
                        &self.ares_firestorm,
                        owner,
                        coords,
                        rules,
                    )
                })
                .is_some_and(|request| {
                    let context = UninitContext::new(rules)
                        .with_effects(effects)
                        .with_unlimbo_facing(Some(place.facing));
                    matches!(
                        self.try_reveal_entity_with_context(owner, request, context),
                        RevealOutcome::Revealed { .. }
                    )
                });
            if placed || !retry {
                break placed;
            }
            retry = false;
            coords = plan_missed_jump_retry(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.map,
                frame,
                owner,
                rules,
            );
        };
        if let Some(bracket) = bracket {
            self.object_placement_scope.close(bracket);
        }
        if !placed {
            if cause != ParasiteRelease::Refused {
                self.substrate.entities.health_mut(owner).unwrap().set(0);
            }
            self.uninit_with_context(owner, UninitContext::new(rules).with_effects(effects));
        } else if place.air_eject {
            self.foot_crash(owner, None, rules, effects);
        } else {
            if cause == ParasiteRelease::Refused {
                // 0x0062AA51: ReReveal(0, 0, 0, 0) takes back the sight the
                // Unlimbo just opened (`0x006F6D27`): the owner stays blind
                // until its next reveal event.
                self.release_object_sight_with_context(
                    owner,
                    UninitContext::new(rules).with_effects(effects),
                );
            } else {
                parasite_reselect(
                    &mut self.substrate.entities,
                    &self.substrate.spawn_managers,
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
                    &*self.team_script_vm,
                    owner,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            // The tail all three share: unless the owner is on an attack-move
            // (HaveMegaMission, vt+0x4AC at `0x0062A763`, `0x0062A3C6`,
            // `0x0062AA9B`), it clears its target and destination
            // (`vt+0x480(0, 1)` at `0x0062A78A`, `0x0062A3ED`, `0x0062AAB9`);
            // then Enter_Idle_Mode(0,1), whose RefreshMegaMission resumes such
            // an order. Only ExitUnit (`0x0062A771`) and PointerExpired
            // (`0x0062A3D4`) also clear the archive target; the AttachTo
            // refusal (`0x0062AA96..0x0062AAC9`) keeps it.
            if !mega_mission(&self.substrate.entities, owner).is_attack_move() {
                let (changed, assigned) = drop_target(
                    &mut self.substrate.entities,
                    &self.trigger_runtime,
                    owner,
                    cause != ParasiteRelease::Refused,
                    rules,
                );
                if assigned {
                    crate::sim::combat::gattling::apply_rate_down_target_reset(
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.sound_events,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        &self.super_weapons,
                        &self.terrain_objects,
                        owner,
                        rules,
                        effects,
                    );
                }
                if let Some(event) = changed {
                    self.raise_module_event(rules, effects, event);
                }
                self.assign_null_destination(owner, rules);
                self.apply_call_follow_ups(rules, effects);
            }
            let registry = Some(rules.overlay_registry());
            crate::sim::world::enter_idle_mode(self, owner, rules, registry, effects);
            if let Some((_, rof)) = place.exit {
                if let Some(parasite) = self.substrate.entities.parasite_mut(owner) {
                    let duration = rof.wrapping_mul(3);
                    parasite.arm_paralysis(frame, duration);
                }
                // ExitUnit62A7E0..62A84B, before clearing the victim fields.
                if let Some(anim) = reset_grapple_progress(&mut self.substrate.entities, owner) {
                    self.destroy_anim_with_context(anim, rules);
                }
                clear_grapple(&mut self.substrate.entities, owner);
            }
        }
        match (cause, place.exit) {
            (ParasiteRelease::VictimExpired(_), _) => {
                clear_parasite_victim(&mut self.substrate.entities, owner);
            }
            (_, Some((victim, _))) => {
                detach_parasite_victim(&mut self.substrate.entities, owner, victim, frame);
            }
            (_, None) => {}
        }
    }
}

/// Clear `id`'s Target, and its archive target with `archive`. Answers the
/// Wasm module `TargetChanged` (`ext_modules::control`) the caller raises and
/// whether the bare target store was admitted.
#[must_use = "raise the event and run the target-set hook"]
pub(super) fn drop_target(
    entities: &mut EntityStore,
    triggers: &TriggerRuntime,
    id: u64,
    archive: bool,
    rules: &RuleSet,
) -> (Option<ModuleEvent>, bool) {
    let before = module_target_before(entities, triggers, id);
    let mission = entities.mission(id);
    let mut assigned = false;
    if let (Some(mission), Some((entity, attack_target, passive_scan))) =
        (mission, entities.get_mut_with_target_and_passive_scan(id))
    {
        if archive {
            entity.set_archive_target(None);
        }
        assigned = crate::sim::mission::concrete_effects::represented_assign_target(
            entity,
            mission,
            attack_target,
            passive_scan,
            None,
            rules.ares_form(),
            rules.keeps_interrupted_burst(),
        );
    }
    (
        ModuleEvent::target_changed(triggers, entities, id, before),
        assigned,
    )
}

/// AttachTo refusal `0x0062AA02..0x0062AA2E`: Unlimbo at the centre of the
/// owner's last map cell (Foot+55C, its launch cell), DirType 0.
fn plan_refusal(entities: &EntityStore, map: &WorldMap, owner: u64) -> Option<ReleasePlace> {
    let cell = entities.get(owner)?.navigation.neighbor_state().cell();
    Some(ReleasePlace {
        coords: Some(cell_coords(map, (cell.0 as i16, cell.1 as i16))),
        facing: 0,
        air_eject: false,
        exit: None,
    })
}

/// Phobos' second place for an owner whose launch cell refuses it (hook
/// `0x62AA32`): `Find_Nearby_Passable_Cell` from that cell for the owner's
/// own speed type and movement zone, in any zone. The search skips occupied
/// cells, so its answer is normally free. Phobos hands Unlimbo a height of 0,
/// which it raises to the cell's ground. On raised ground that height keeps a
/// soldier from taking one of the cell's spots: he stands at its centre.
///
/// Of a cell with a deck the search tests the deck, of any other the ground,
/// whichever the owner jumped from. OnBridge follows the cell, which Phobos
/// leaves alone: kept off the deck it drops the owner at the next cell without
/// one (`0x004D8D44..0x004D8D53`). It is stored before the Unlimbo, whose Mark
/// picks the cell's list by it.
fn plan_missed_jump_retry(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
    frame: u32,
    owner: u64,
    rules: &RuleSet,
) -> Option<DriveCoord> {
    let entity = substrate.entities.get(owner)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let (x, y) = entity.navigation.neighbor_state().cell();
    let (x, y) = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        terrain_objects,
        map.zone_grid.as_ref(),
        map.path_grid.as_deref(),
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        frame,
        (i32::from(x), i32::from(y)),
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: object.speed_type,
                required_zone_id: None,
                movement_zone: object.movement_zone,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        ),
    )?;
    let cell = (x as i16, y as i16);
    let on_bridge = cell_has_bridge(map.resolved_terrain.as_ref(), cell);
    let status = substrate.entities.status_mut(owner)?;
    status.on_bridge_mut().store(on_bridge);
    Some(DriveCoord {
        z: 0,
        ..cell_coords(map, cell)
    })
}

/// The cell's GetCoords.
fn cell_coords(map: &WorldMap, cell: (i16, i16)) -> DriveCoord {
    let cells = map
        .resolved_terrain
        .as_ref()
        .map(NativeCellQuery::canonical);
    target_cell_coord(cell.0 as u16, cell.1 as u16, cells.as_ref())
}

/// ExitUnit's half before its Unlimbo: a suppressed owner that is not naval
/// dies with its host; any other leaves through the victim's cell, a naval
/// one through the cell beside it, or the nearest that takes it. `None`
/// without an attached victim.
fn plan_exit(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
    frame: u32,
    owner: u64,
    rules: &RuleSet,
) -> Option<ReleasePlan> {
    let owner_entity = substrate.entities.get(owner)?;
    let state = substrate.entities.parasite(owner).class()?;
    let victim = state.victim()?;
    let owner_object = interner.object_type(owner_entity.type_ref(), rules)?;
    let naval = owner_object.naval;
    let suppressed = state.is_suppressed(frame);
    let (speed_type, movement_zone) = (owner_object.speed_type, owner_object.movement_zone);
    let rof = weapon_zero(rules, owner_object, owner_entity.veterancy.rank()).map_or(0, |w| w.rof);
    let (victim_slot, victim_entity) = substrate.entities.get_in_hot_slot(victim)?;
    let raw = substrate
        .entities
        .body_facing_current_at(victim_slot, frame);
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
        substrate.entities.health_mut(owner).unwrap().set(0);
        detach_parasite_victim(&mut substrate.entities, owner, victim, frame);
        return Some(ReleasePlan::DiesWithHost);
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
        &substrate.raw_cell_occupation,
        map.zone_grid.as_ref(),
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        requested,
        speed_type,
        movement_zone,
    ) {
        Some(requested)
    } else {
        techno_nearby_location(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            interner,
            terrain_objects,
            map.zone_grid.as_ref(),
            map.path_grid.as_deref(),
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            frame,
            victim,
            None,
            rules,
        )
    };
    let coords = cell
        .filter(|_| {
            parasite_can_place_at_victim(
                &substrate.occupancy,
                &substrate.entities,
                interner,
                terrain_objects,
                map.resolved_terrain.as_ref(),
                map.overlay_grid.as_ref(),
                owner,
                victim,
                rules,
            )
        })
        // 0x0062A5E8..0x0062A61F: Unlimbo at the chosen cell's GetCoords.
        .map(|cell| cell_coords(map, cell));
    Some(ReleasePlan::Unlimbo(ReleasePlace {
        coords,
        facing: round_facing16_to_8(released),
        air_eject: false,
        exit: Some((victim, rof)),
    }))
}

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
        && entities
            .get_with_status(victim)
            .is_some_and(|(victim, status)| {
                crate::sim::movement::air_movement::is_high_flying(
                    victim,
                    status,
                    map.resolved_terrain.as_ref(),
                    Some((rules, interner)),
                )
            })
}

/// PointerExpired's half before its Unlimbo. A suppressed owner dies with
/// its host unless the Iron Curtain protects it; any other is released where
/// the victim died. `None` unless `expired` is the victim.
fn plan_expiry(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    map: &WorldMap,
    frame: u32,
    owner: u64,
    expired: u64,
    rules: &RuleSet,
) -> Option<ReleasePlan> {
    let state = substrate.entities.parasite(owner).class()?;
    let victim = state.victim().filter(|&victim| victim == expired)?;
    // NPatch NPExt item 26 (#2957): a parasite whose victim dies in
    // flight releases at the victim's air coordinate and crashes.
    let air_eject = npatch_air_eject(&substrate.entities, interner, map, victim, rules);
    // Owner vtable +0x160 (0x0041BF40): Iron Curtain protects it here.
    let owner_protected = crate::sim::superweapon::invulnerability::is_invulnerable(
        substrate.entities.invulnerability(owner).as_ref(),
        frame,
    );
    if state.is_suppressed(frame) && !owner_protected {
        clear_parasite_eater(&mut substrate.entities, victim);
        clear_parasite_victim(&mut substrate.entities, owner);
        return Some(ReleasePlan::DiesWithHost);
    }
    let victim_raw = substrate
        .entities
        .body_facing_current(victim, frame)
        .unwrap_or(0);
    let mut coords = parasite_release_coords(
        substrate,
        interner,
        terrain_objects,
        rng,
        &map.resolved_terrain,
        map.overlay_grid.as_ref(),
        frame,
        owner,
        victim,
        rules,
        air_eject,
    );
    if rules.ares()
        && !air_eject
        && let Some(drop) = ares_bomb_drop(
            &substrate.entities,
            interner,
            map.resolved_terrain.as_ref(),
            owner,
            victim,
            rules,
        )
    {
        if let Some(eater) = substrate.entities.get_mut(owner) {
            eater.begin_bomb_fall();
        }
        coords = Some(drop);
    }
    Some(ReleasePlan::Unlimbo(ReleasePlace {
        coords,
        facing: round_facing16_to_8(victim_raw),
        air_eject,
        exit: None,
    }))
}

/// Ares 3.0 ParasiteClass_PointerGotInvalid (1005CF20, hook 0x62A2F8): a
/// non-naval Unit or an Infantry owner whose victim is at least two levels
/// up (GetHeight 208) drops from the victim's Location as a bomb (+0x8D,
/// +0x8F).
fn ares_bomb_drop(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    owner: u64,
    victim: u64,
    rules: &RuleSet,
) -> Option<DriveCoord> {
    let eater = entities.get(owner)?;
    let falls = match eater.category() {
        EntityCategory::Unit => interner
            .object_type(eater.type_ref(), rules)
            .is_some_and(|object| !object.naval),
        EntityCategory::Infantry => true,
        _ => false,
    };
    let (victim, status) = entities.get_with_status(victim).filter(|_| falls)?;
    let height =
        crate::sim::movement::air_movement::current_fly_height(victim, status.on_bridge(), terrain);
    (height >= 2 * crate::util::lepton::LEPTONS_PER_LEVEL as i32)
        .then(|| ground_pose::object_location(victim, status.on_bridge(), terrain))
}

/// A successful ExitUnit or PointerExpired release re-adds the owner to
/// its team to rejoin (`+0x434`, `Add_Member(owner, 0)` at `0x0062A759`
/// and `0x0062A3BC`), which asks `Can_Add`; the add is left for the world
/// caller ([`CallFollowUp::TeamAdd`](crate::sim::world::CallFollowUp::TeamAdd)).
fn parasite_rejoin_team(call_follow_ups: &mut CallFollowUps, teams: &dyn TeamRoster, owner: u64) {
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
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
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
    if !entities.parasite(owner).limbo_reselect()
        || !house_is_human_player(session, houses, entity.owner())
    {
        return;
    }
    if let Some(parasite) = entities.parasite_if_stored_mut(owner) {
        parasite.clear_limbo_reselect();
    }
    techno_select(
        entities,
        spawn_managers,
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
    let (victim_slot, victim_entity) = substrate.entities.get_in_hot_slot(victim)?;
    let owner_is_unit = substrate
        .entities
        .get(owner)
        .is_some_and(|o| o.category().is_unit());
    let victim_on_bridge = substrate.entities.status_at(victim_slot).on_bridge();
    let terrain = resolved_terrain.as_ref();
    let cells = terrain.map(NativeCellQuery::canonical);
    if air_eject {
        // NPatch NPExt item 26 (#2957): keep the victim's world coordinate,
        // Z included, instead of the ground cell under it.
        let coords = ground_pose::position_world_coord(&victim_entity.position);
        substrate
            .entities
            .status_mut(owner)?
            .on_bridge_mut()
            .store(false);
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
            .status_mut(owner)?
            .on_bridge_mut()
            .store(victim_on_bridge);
        return Some(coords);
    }
    let frame = binary_frame;
    let raw = substrate
        .entities
        .body_facing_current_at(victim_slot, frame);
    let victim_cell = (
        victim_entity.position.rx() as i16,
        victim_entity.position.ry() as i16,
    );
    let (dx, dy) = DIRECTION_DELTAS[usize::from(dir_from_facing16(raw))];
    let adjacent = (
        victim_cell.0.wrapping_add(dx as i16),
        victim_cell.1.wrapping_add(dy as i16),
    );
    let owner_object = substrate
        .entities
        .get(owner)
        .and_then(|o| interner.object_type(o.type_ref(), rules));
    // Phobos' hook stops at `CanExistOnVictimCell`. The adjacent fallback
    // reads `Naval=` again at `0x62AD5A`, before the Phobos hook, so a
    // `Naval=yes` owner would still release beside the victim. VERA applies
    // the documented `no` answer here too, so `no` refuses both release paths.
    if owner_object.and_then(|object| object.parasite_allow_water_exit(rules)) == Some(false) {
        return None;
    }
    let naval_owner = owner_object.is_some_and(|o| o.naval);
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
        .status_mut(owner)?
        .on_bridge_mut()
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
    let Some((victim_entity, victim_status)) = entities.get_with_status(victim) else {
        return false;
    };
    // Victim vtable +0x54 (IsInAir, `0x0062AB52`).
    if crate::sim::movement::air_movement::is_high_flying(
        victim_entity,
        victim_status,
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
    let owner_object = owner_entity.and_then(|o| interner.object_type(o.type_ref(), rules));
    // Phobos `ParasiteClass_CanExistOnVictimCell_AllowWaterExit @ 0x0062AB69`
    // (`src/Ext/Techno/Hooks.cpp`, hook length 6): the type's key, else
    // `[General]`'s, else the native `Naval=` byte at `TechnoType+0xCCE`.
    // `no` jumps to ForceFail `0x0062AB4B`; `yes` jumps over the non-naval
    // Unit/terrain-object test at `0x0062AB77..0x0062ABA4` and the
    // Water/Beach/Rock plus bridge tests at `0x0062ABA5..0x0062AC04` straight
    // to the final `CellClass::GetBuilding 0x0047C520` test at `0x0062AC0F`,
    // which every answer keeps.
    match owner_object.and_then(|object| object.parasite_allow_water_exit(rules)) {
        Some(false) => return false,
        Some(true) => {}
        None => {
            let naval = owner_object.is_some_and(|o| o.naval);
            if !naval {
                if owner_entity.is_some_and(|o| o.category().is_unit())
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
/// or `None` when the placement finds no spot. The world caller
/// ([`Simulation::parasite_release`]) then makes the Reveal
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
    teams: &dyn TeamRoster,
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
        entities,
        slave_managers,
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
    teams: &mut dyn TeamRoster,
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
    let target_infantry = target_entity.is_some_and(|target| target.category().is_infantry());
    // 0x006FF763..0x006FF79C: ReselectIfLimboed memo for a selected firer
    // of a human player's house (IsHumanPlayer 0x0050B6F0, 0x006FF786)
    // jumping an Infantry target.
    let reselect = object.reselect_if_limboed
        && entities.is_selected(firer)
        && house_is_human_player(session, houses, entity.owner())
        && target_infantry;
    if reselect {
        entities.parasite_mut(firer).unwrap().mark_limbo_reselect();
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
        && let Some(target_id) = target_id
        && substrate.entities.get(target_id).is_some_and(|target| {
            matches!(
                target.category(),
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            )
        })
        && let Some(parasite) = substrate.entities.parasite_mut(target_id)
    {
        parasite.arm_launch_lock(frame);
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
        if substrate.withdraw_non_actor(bullet) {
            projectiles.set_owner(bullet, firer);
            Simulation::construct_bullet_scheme(
                interner,
                substrate,
                houses,
                projectiles,
                bullet,
                rules,
            );
            let registered =
                register_projectile(substrate, lifecycle_test_events, projectiles, bullet, flat);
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

/// One visit of the class AI: the attached pair and the weapon that feeds.
struct ParasiteVisit<'r> {
    owner: u64,
    victim: u64,
    weapon: &'r WeaponType,
    warhead: &'r WarheadType,
    warhead_name: &'r str,
    /// A squid's owner type, which holds its victim instead of biting it.
    grapples: bool,
}

impl<'r> ParasiteVisit<'r> {
    /// The visit the infected `host` makes for its eater.
    fn of(
        entities: &EntityStore,
        interner: &StringInterner,
        host: u64,
        rules: &'r RuleSet,
    ) -> Option<Self> {
        let owner = entities.parasite(host).eater()?;
        let owner_entity = entities.get(owner)?;
        let victim = entities.parasite(owner).class()?.victim()?;
        let object = interner.object_type(owner_entity.type_ref(), rules)?;
        let weapon = weapon_zero(rules, object, owner_entity.veterancy.rank())?;
        Some(Self {
            owner,
            victim,
            weapon,
            warhead: rules.weapon_warhead(weapon)?,
            warhead_name: weapon.warhead.as_deref()?,
            grapples: owner_uses_grapple(object),
        })
    }

    /// The bite's or the squeeze's ReceiveDamage on the victim.
    fn damage_event(
        &self,
        amount: i32,
        warhead: InternedId,
        ignore_defenses: bool,
    ) -> EntityDamageEvent {
        EntityDamageEvent::direct_receiver(
            self.victim,
            amount,
            0,
            self.owner,
            None,
            warhead,
            ReceiverCallFlags {
                ignore_defenses,
                arg6: true,
            },
        )
    }
}

/// A bite whose damage timer came due.
struct Bite {
    warhead: InternedId,
    /// The victim's Location and body facing.
    location: DriveCoord,
    facing: u16,
    /// The victim's Health, all of which a culling bite takes.
    culled: Option<i32>,
}

impl Bite {
    /// Restart the damage timer and paralyze the victim, once the timer is
    /// due and the victim is there.
    fn begin(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        visit: &ParasiteVisit<'_>,
        frame: u32,
        rules: &RuleSet,
    ) -> Option<Self> {
        // Peek-gated admission: read the damage timer immutably first,
        // waking nothing on refusal, then wake once for the write.
        if !entities
            .parasite(visit.owner)
            .class()
            .is_some_and(|state| state.damage_due(frame))
        {
            return None;
        }
        let warhead = interner.intern(visit.warhead_name);
        entities
            .parasite_class_mut(visit.owner)
            .unwrap()
            .arm_damage_timer(frame, visit.weapon.rof);
        let (victim, hot, parasite) = entities.hot_slot_with_parasite_mut(visit.victim)?;
        parasite.arm_paralysis(frame, visit.warhead.paralyzes);
        let category = victim.category();
        let strange_building = category.is_structure()
            && interner
                .type_handle(victim.type_ref(), rules)
                .is_some_and(|handle| rules.object_by_handle(handle).is_1x1_with_undeploy());
        // 0x0062A0AF: the stock infantry victim takes its own current
        // Health, ignoring defenses: one bite kills unless ReceiveDamage
        // refuses. Phobos `Parasite.CullingTarget` (0x62A0AA) widens or
        // narrows the admitted classes; the default is Infantry.
        let culling = super::crit::techno_eligible(
            category,
            strange_building,
            rules.parasite_culling_target_for(visit.warhead),
        );
        Some(Self {
            warhead,
            location: ground_pose::position_world_coord(&victim.position),
            facing: hot.body_facing().current(frame),
            culled: culling.then(|| hot.health().current()),
        })
    }

    /// The bite's animation, by the victim's facing.
    ///
    /// RESIDUAL: native reads Anim[dir8] of any non-empty list without a
    /// bound check (`0x0062A11D..0x0062A138`), so a list under eight entries
    /// reads past its end; VERA plays none there. Retail parasite weapons
    /// list eight or none.
    fn anim<'r>(&self, weapon: &'r WeaponType) -> Option<&'r str> {
        weapon
            .anim
            .get(usize::from(dir_from_facing16(self.facing)))
            .map(String::as_str)
    }
}

/// The animation a visit makes at `at`, drawn over the victim.
fn anim_at(
    interner: &mut StringInterner,
    name: &str,
    at: AnimWorldCoord,
) -> AnimClassSpawnDescriptor {
    let (rx, ry, sub_x, sub_y, z) = at.to_cell_sub_z();
    AnimClassSpawnDescriptor {
        draw_flags: 0x600,
        ..AnimClassSpawnDescriptor::new(interner.intern(name), rx, ry, sub_x, sub_y, z)
    }
}

/// The jolt of a bite that does not cull.
fn rock_bitten(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    victim: u64,
    bite: &Bite,
    rules: &RuleSet,
) {
    use crate::util::native_x87::{NativeF32Bits, X87Chop53 as X};
    let Bite {
        location, facing, ..
    } = *bite;
    //62A173..62A203: one ranged side after the real constructors,
    // then a two-lepton impact offset. The wrapping first quarter
    // turn precedes MOVSX; the shared radians owner subtracts the
    // second0x3FFF after sign extension. Truncate Y before X.
    let lateral = if rng.next_range_i32_inclusive(0, 1) == 0 {
        2
    } else {
        -2
    };
    let angle = X::load_f64(crate::util::direction_tables::radians_from_facing16(
        facing.wrapping_sub(0x3fff),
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
    let Some(handle) = entities
        .get(victim)
        .and_then(|entity| interner.type_handle(entity.type_ref(), rules))
    else {
        return;
    };
    let impulse = crate::sim::rocking::RockerImpulse {
        position: [location.x, location.y, location.z],
        origin: [x, y, location.z],
        body_facing: facing,
        force: NativeF32Bits::from_bits(0x3fc0_0000),
        weight: rules.object_by_handle(handle).weight,
        no_dampen: false,
        has_loaded_voxel: rules.object_has_loaded_voxel(handle),
    };
    entities.apply_rocker_impulse(victim, impulse);
}

impl Simulation {
    /// ParasiteClass AI `0x00629FD0`, run at the tail of the victim's
    /// `FootClass::AI` (`0x004DAEE1..0x004DAEF3`): a bite when the damage
    /// timer is due, or a squid's grapple ([`grapple`]).
    pub(crate) fn parasite_ai_for_victim(
        &mut self,
        host: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        let Some(visit) = ParasiteVisit::of(&self.substrate.entities, &self.interner, host, rules)
        else {
            return;
        };
        let ParasiteVisit { owner, victim, .. } = visit;
        if !visit.grapples {
            let Some(bite) = Bite::begin(
                &mut self.substrate.entities,
                &mut self.interner,
                &visit,
                frame,
                rules,
            ) else {
                return;
            };
            if bite.culled.is_none() {
                let at = AnimWorldCoord {
                    x: bite.location.x,
                    y: bite.location.y,
                    z: bite.location.z,
                };
                if !rules.parasite_disable_particle_system_for(visit.warhead)
                    && let Some(system) = rules
                        .parasite_particle_system_for(visit.warhead)
                        .and_then(|name| rules.ps_type_id_by_name(name))
                {
                    let coords = glam::IVec3::new(at.x, at.y, at.z);
                    self.spawn_particle_system(
                        system,
                        coords,
                        None,
                        None,
                        glam::IVec3::ZERO,
                        None,
                        rules,
                    );
                }
                if let Some(name) = bite.anim(visit.weapon) {
                    let descriptor = anim_at(&mut self.interner, name, at);
                    if let Err(error) = self.spawn_anim_at_world(rules, descriptor, at) {
                        log::debug!("parasite bite anim [{name}] did not construct: {error}");
                    }
                }
                rock_bitten(
                    &mut self.substrate.entities,
                    &self.interner,
                    &mut self.scenario_rng,
                    victim,
                    &bite,
                    rules,
                );
            }
            let amount = bite.culled.unwrap_or(visit.weapon.damage);
            let event = visit.damage_event(amount, bite.warhead, bite.culled.is_some());
            self.commit_direct_damage_receiver(rules, overlay_registry, event, effects);
            return;
        }
        let terrain = self.map.resolved_terrain.as_ref();
        let Some((origin, ashore)) = grapple_site(&self.substrate.entities, terrain, victim) else {
            return;
        };
        if ashore {
            self.parasite_release(owner, ParasiteRelease::Exit, rules, effects);
            end_owner_paralysis(&mut self.substrate.entities, owner, frame);
            return;
        }
        let step = grapple_step(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            &visit,
            origin,
            rules,
        );
        let mut rolls = matches!(step, GrappleStep::Roll);
        match step {
            GrappleStep::Hold | GrappleStep::Roll => {}
            GrappleStep::Release => {
                self.parasite_release(owner, ParasiteRelease::Exit, rules, effects);
            }
            GrappleStep::Open(descriptor) => {
                let anim =
                    descriptor.and_then(|anim| self.spawn_anim_at_world(rules, anim, origin).ok());
                open_grapple(&mut self.substrate, &self.session, owner, victim, anim);
            }
            GrappleStep::Squeeze => {
                grapple_splashes(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    victim,
                    origin,
                    rules,
                );
                let culls = visit.warhead.culling
                    && grapple_cull_admitted(
                        &self.substrate.entities,
                        &self.interner,
                        &mut self.scenario_rng,
                        &visit,
                        rules,
                    );
                if culls {
                    let Some(cull) = GrappleCull::begin(
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        &self.house_alliances,
                        owner,
                        victim,
                        rules,
                    ) else {
                        return;
                    };
                    self.parasite_release(owner, ParasiteRelease::Exit, rules, effects);
                    if cull.sinks {
                        begin_living_ship_sinking(
                            &mut self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &mut self.interner,
                            &self.session,
                            &mut self.sound_events,
                            &self.houses,
                            victim,
                            crate::sim::world::LivingSinkTrigger::ParasiteCull,
                            rules,
                        );
                        self.apply_call_follow_ups(rules, effects);
                    } else {
                        let event = cull.damage_event(&mut self.interner, owner, victim, rules);
                        let registry = Some(rules.overlay_registry());
                        self.commit_direct_damage_receiver(rules, registry, event, effects);
                    }
                } else {
                    let warhead = self.interner.intern(visit.warhead_name);
                    let event = visit.damage_event(visit.weapon.damage, warhead, false);
                    self.commit_direct_damage_receiver(rules, overlay_registry, event, effects);
                    rolls = grapple_holds(&self.substrate.entities, owner, victim);
                }
                if !rolls {
                    if let Some(anim) = reset_grapple_progress(&mut self.substrate.entities, owner)
                    {
                        self.destroy_anim_with_context(anim, rules);
                    }
                    clear_grapple(&mut self.substrate.entities, owner);
                }
                if culls {
                    end_owner_paralysis(&mut self.substrate.entities, owner, frame);
                    return;
                }
            }
        }
        if rolls {
            start_grapple_roll(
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
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                owner,
                victim,
                origin,
                rules,
            );
        }
        attach_grapple_anim(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            &mut self.lighting_sources,
            owner,
            victim,
            rules,
        );
    }
}

/// What a Foot's FootClass::PointerExpired `0x004D998C..0x004D99CD`, after
/// the Techno body, leaves for its world caller.
pub(crate) struct FootParasiteExpiry {
    /// The live eater whose ParasiteClass hears of the expiry
    /// ([`ParasiteRelease::VictimExpired`]).
    pub(crate) eater: Option<u64>,
    /// `0x004D99C9`: the victim itself expired, so after that its own link
    /// goes ([`clear_parasite_eater`]).
    pub(crate) unlinks: bool,
}

/// FootClass::PointerExpired's parasite half for one `listener`; `None`
/// without an eater. `removed` is the expiry's control: UnInit rather than a
/// cloak's Detach_All(false).
///
/// Ares FootClass_PointerGotInvalid_Parasite10048280 (hook4D99AA)
/// forwards the real control instead of stock's constant true, and
/// ParasiteClass_PointerGotInvalid_Cloak100482D0 (hook62A283) releases
/// the victim only when it was removed; the victim clears its own link
/// only then too. A victim that cloaks keeps its parasite.
pub(crate) fn foot_parasite_expiry(
    entities: &mut EntityStore,
    frame: u32,
    listener: u64,
    expired: u64,
    removed: bool,
    rules: &RuleSet,
) -> Option<FootParasiteExpiry> {
    let removed = !rules.ares() || removed;
    let eater = entities.parasite(listener).eater()?;
    let health = entities.health(eater).map_or(0, super::Health::current);
    // 0x004D998C..0x004D99A4: an expiring eater that is dead drops the
    // link (the scenario-ended arm has no represented state).
    if eater == expired && health == 0 {
        entities.expire_parasite_eater(listener, frame, rules.ends_paralysis_with_dead_squid());
    }
    Some(FootParasiteExpiry {
        // 0x004D99AA..0x004D99C6: forward to a live eater's ParasiteClass.
        eater: (health > 0 && removed).then_some(eater),
        unlinks: expired == listener && removed,
    })
}

/// How a hit on an infected Foot shakes its eater.
pub(crate) enum ParasiteHit {
    /// A Sonic hit ejects this eater (ExitUnit), then the shooter drops its
    /// Target ([`drop_target`]).
    Sonic { eater: u64 },
    /// A heal's forced release, left as a note the caller applies
    /// ([`CallFollowUp::ParasiteExit`]).
    Healed,
}

/// FootClass::ReceiveDamage `0x004D7330` prefix, ahead of the Techno
/// receiver: a Sonic hit ejects the parasite (and drops the shooter's
/// Target), a third party's raw damage above the eater type's
/// SuppressionThreshold arms `2*damage - threshold` of suppression, and a
/// heal (negative damage) arms 50 and ejects.
pub(crate) fn foot_damage_parasite_prefix(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    frame: u32,
    event: &EntityDamageEvent,
    rules: &RuleSet,
) -> Option<ParasiteHit> {
    let eater = entities.parasite(event.target_id).eater()?;
    let warhead = interner.warhead_type(event.warhead_ref, rules);
    if warhead.is_some_and(|warhead| warhead.sonic) {
        return Some(ParasiteHit::Sonic { eater });
    }
    let raw_damage = event.damage;
    let threshold = entities
        .get(eater)
        .and_then(|e| interner.object_type(e.type_ref(), rules))
        .map_or(0, |o| o.suppression_threshold);
    if event.attacker_id != eater
        && raw_damage > threshold
        && let Some(state) = entities.parasite_class_mut(eater)
    {
        state.suppress(frame, raw_damage.wrapping_mul(2).wrapping_sub(threshold));
    }
    // Phobos `FootClass_ReceiveDamage_RemoveParasite` (hook `0x4D73DE`):
    // `RemoveParasite.Get(*damage < 0)` decides whether this hit releases the
    // parasite; Allow/Disallow filter the parasite's own type name.
    let remove_parasite = warhead
        .and_then(|warhead| warhead.remove_parasite)
        .unwrap_or(raw_damage < 0);
    if !remove_parasite {
        return None;
    }
    if let Some(warhead) = warhead {
        let parasite_name = entities
            .get(eater)
            .map(|entity| interner.resolve(entity.type_ref()).to_ascii_uppercase());
        let listed = |names: &[String]| {
            parasite_name
                .as_deref()
                .is_some_and(|name| names.iter().any(|listed| listed == name))
        };
        if listed(&warhead.remove_parasite_disallow)
            || (!warhead.remove_parasite_allow.is_empty()
                && !listed(&warhead.remove_parasite_allow))
        {
            return None;
        }
    }
    parasite_force_release(
        entities,
        call_follow_ups,
        frame,
        eater,
        FORCED_RELEASE_SUPPRESSION_FRAMES,
    );
    Some(ParasiteHit::Healed)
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
    if let Some(state) = entities.parasite_class_mut(eater) {
        state.suppress(frame, suppression);
    }
    // ExitUnit is this release's last act: left for the world caller
    // ([`CallFollowUp::ParasiteExit`]), which makes it when its
    // call returns.
    call_follow_ups.push(CallFollowUp::ParasiteExit { owner: eater });
}

/// Victim-side reset of an ExitUnit: ParalysisTimer {Frame, 0},
/// Foot+694 = 0, Parasite.Victim = 0 (`0x0062A862..0x0062A88F`).
fn detach_parasite_victim(entities: &mut EntityStore, owner: u64, victim: u64, frame: u32) {
    entities.set_angle_sideways_if_stored(victim, crate::util::fixed_math::SimFixed::ZERO);
    if let Some(parasite) = entities.parasite_mut(victim) {
        parasite.end_paralysis(frame);
        if parasite.eater() == Some(owner) {
            parasite.clear_eater();
        }
    }
    clear_parasite_victim(entities, owner);
}

/// Parasite.Victim = 0.
fn clear_parasite_victim(entities: &mut EntityStore, owner: u64) {
    if let Some(state) = entities.parasite_class_mut(owner) {
        state.detach_victim();
    }
}

/// Foot+694 = 0.
pub(crate) fn clear_parasite_eater(entities: &mut EntityStore, victim: u64) {
    if let Some(parasite) = entities.parasite_if_stored_mut(victim) {
        parasite.clear_eater();
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "parasite_tests.rs"]
mod tests;
