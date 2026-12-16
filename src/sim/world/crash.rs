//! A crashing object: `FootClass::Crash`, the Fly and Jumpjet impacts, and the
//! crash-only work of the object's own AI (the crash voice/sound edge and the
//! red-health smoke).
//!
//! A shot-down aircraft is not removed at the killing hit. After the Techno
//! death arm, `AircraftClass::ReceiveDamage @ 0x004165C0` announces the loss,
//! builds its `Explosion=` anim and calls Crash (vtable `+0x3DC`,
//! `0x00416694`); only a refused Crash (the object is on the ground) UnInits
//! it there (`0x004166A3`). A crashing object stays alive with Health 0 and
//! the latch `FootClass+0x425`, spins by three Scenario draws, and falls under
//! `FlyLocomotionClass::Process` until the frame its height reaches zero,
//! where it fires its death weapon, plays the impact sound and UnInits.
//!
//! A `Crashable=` Unit crashes the same way from `UnitClass::ReceiveDamage @
//! 0x00737C90` (`0x00738457..0x00738475`), after its `Death_Explosion`, its
//! passengers and its crew; a Jumpjet falls under the locomotor's State 5
//! (`movement::jumpjet_movement::jumpjet_flight`) and its impact notice finishes it
//! ([`Simulation::jumpjet_crash_impact`]). A `Crashable=` `JumpJet=`
//! infantryman crashes from `InfantryClass::ReceiveDamage` (`0x005185F1`,
//! `world::infantry_death`) and falls and lands in its AirDeath actions
//! (`movement::infantry_action`).
//!
//! While it falls a wreck keeps the AI its native IsAlive (`+0x90`) gates: the
//! Techno body with its passive scan, and a Unit's fire update, so a guarding
//! wreck can pick up a target and shoot on the way down. Its Health of 0 stops
//! only the mission handlers (`MissionClass::AI @ 0x005B30A7`) and its self-heal
//! (`world::techno_ai`).
//!
//! Native evidence: `tools/spatial_oracle/aircraft_crash.{py,json}` runs Crash,
//! the per-frame fall to the impact, the crashing RockingUpdate and the smoke
//! block on the original executable; `jumpjet_crash.{py,json}` runs the
//! Jumpjet kill and fall to its notice.

use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::movement::air_movement::current_fly_height;
use crate::sim::rocking::RockingState;
use crate::sim::world::CallFollowUp;
use crate::sim::world::FrameEffects;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53};

use super::{Simulation, UninitContext};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::destruction_effects::admit_death_anim;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::announce_detach_all;
use crate::sim::world::lifecycle::logic_objects::destroy_unfired_projectile;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::lifecycle::unmark_entity_remove;
use crate::sim::world::sim_map_services::{map_cell_in_bounds, map_size_diamond};
use crate::sim::world::sim_object_admission::construct_projectile;

/// `0x007E9280`, the spread of the sideways spin rate.
const SIDEWAYS_SPREAD: NativeF64Bits = NativeF64Bits::from_bits(0x3fc3_3333_3333_3333);
/// `0x007E3860`, 0.1: the sideways rate's floor and the forwards rate's spread.
const SPIN_TENTH: NativeF64Bits = NativeF64Bits::from_bits(0x3fb9_9999_9999_999a);

/// The spin rates Crash stores as f32 (`fstp dword`, chop): `r / 0x7FFFFFFE`
/// (`0x007E3570`) times the spread, plus the floor. Phobos
/// `CrashSpin.Multiplier` (hook `0x4DECBB`, `Ext/Techno/Hooks.Misc.cpp:980-997`)
/// scales the whole double product before this store chop, so the multiplier
/// is folded here rather than into the fixed-point result.
fn spin_rate(
    draw: i32,
    spread: NativeF64Bits,
    floor: Option<NativeF64Bits>,
    multiplier: Option<NativeF64Bits>,
) -> SimFixed {
    SimFixed::from_num(f32::from_bits(
        spin_rate_bits(draw, spread, floor, multiplier).bits(),
    ))
}

/// [`spin_rate`]'s f32 store value, exposed to its sibling test module: the
/// fixed-point conversion quantizes, so a doubled stored value is not a
/// reliable check of where the multiplier was applied.
pub(super) fn spin_rate_bits(
    draw: i32,
    spread: NativeF64Bits,
    floor: Option<NativeF64Bits>,
    multiplier: Option<NativeF64Bits>,
) -> NativeF32Bits {
    let unit = X87Chop53::mul(
        X87Chop53::load_i32(draw),
        X87Chop53::load_f64(crate::util::native_random::RANDOM_RANGED_UNIT_SCALE)
            .expect("the RandomRanged unit scale is a finite constant"),
    );
    let mut value = X87Chop53::mul(
        unit,
        X87Chop53::load_f64(spread).expect("the spin spread is a finite constant"),
    );
    if let Some(floor) = floor {
        value = X87Chop53::add(
            value,
            X87Chop53::load_f64(floor).expect("the spin floor is a finite constant"),
        );
    }
    if let Some(multiplier) = multiplier {
        value = X87Chop53::mul(
            value,
            X87Chop53::load_f64(multiplier).expect("a spin multiplier is a finite constant"),
        );
    }
    X87Chop53::store_f32(value).expect("a spin rate is a finite f32")
}

/// `FootClass+0x425`, the crash latch, and `+0x426`, the latch as the
/// previous `FootClass::AI` saw it (whose rising edge plays the crash voice
/// and sound, `0x004DACDD..0x004DADC2`). The constructor clears both
/// (`0x006F2FF9`). A crashing object is alive (Object+90) with Health 0 (a
/// dropped one keeps its Health) and falls under its locomotor until the
/// impact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CrashLatch {
    crashing: bool,
    seen: bool,
}

impl CrashLatch {
    /// `FootClass+0x425`: the object is crashing.
    pub const fn is_crashing(self) -> bool {
        self.crashing
    }

    /// `FootClass+0x426`: the latch as the previous `FootClass::AI` saw it.
    pub const fn seen(self) -> bool {
        self.seen
    }

    /// Whether [`Simulation::crash_edge_sounds`] has an unobserved transition
    /// to emit or latch this frame.
    pub(crate) const fn sound_edge_pending(self) -> bool {
        self.crashing != self.seen
    }

    /// Raise the latch: `FootClass::Crash @ 0x004DEBB0` (`0x004DEC7F`,
    /// [`Simulation::foot_crash`]) and a Magnetron dropping an airborne
    /// object (`0x0070FF25`, `sim::locomotor_lift`).
    pub(crate) fn raise(&mut self) {
        self.crashing = true;
    }

    /// Lower the latch: a Jumpjet Descend touchdown (`0x0054CA12`).
    pub(crate) fn lower(&mut self) {
        self.crashing = false;
    }

    /// Install a fixture's latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_crashing_for_test(&mut self, crashing: bool) {
        self.crashing = crashing;
    }
}

impl Simulation {
    /// `FootClass::Crash @ 0x004DEBB0`, the shared vtable `+0x3DC` body of
    /// Unit, Infantry and Aircraft. Returns false, and changes nothing, for an
    /// object on the ground (`GetHeight <= 0`, `0x004DEBB6`): its caller then
    /// UnInits it.
    ///
    /// A living object first runs the live prefix (`0x004DEBC4..0x004DEC72`):
    /// its Tag's events, `RecordKill(attacker)` (vtable `+0xE0`) and Health 0.
    /// Then, for every crash: the latch (`+0x425`), OVER_OUT to contact 0
    /// (vtable `+0x274(3)`), the Stun (vtable `+0x3A0`), KillPassengers
    /// (`0x00707CB0`), the three Scenario spin draws unless the object is
    /// Infantry, `Unsorted::IKnowWhatImDoing` (`[0x00A8E7AC]`) is raised, or
    /// a Phobos `CrashSpin.Multiplier <= 0` replaces the whole spin block,
    /// and `Detach_All(false)`'s announcement (`0x007258D0`, `dl = 0`).
    ///
    /// Original instructions `0x004DEBD3..0x004DEC5F` raise38 with an
    /// attacker, then41(NULL), then41(attacker), re-reading the attachment
    /// and ObjectAlive around synchronous actions. UnInit during a callback
    /// returns true before the remaining crash work. The shared A8E7AC
    /// placement/destruction scope suppresses spin draws as natively.
    pub(crate) fn foot_crash(
        &mut self,
        id: u64,
        attacker: Option<u64>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some((entity, core)) = self.substrate.entities.get_with_core(id) else {
            return false;
        };
        let status = core.status();
        if current_fly_height(
            entity,
            status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
        ) <= 0
        {
            return false;
        }
        if core.health().current() > 0 {
            let mut context = UninitContext::new(rules).with_effects(frame_effects);
            if attacker.is_some() {
                self.dispatch_object_tag_event(id, 38, Some(id), None, context.reborrow());
            }
            if self.substrate.entities.is_object_alive(id) {
                self.dispatch_object_tag_event(id, 41, Some(id), None, context.reborrow());
            }
            if attacker.is_some() && self.substrate.entities.is_object_alive(id) {
                self.dispatch_object_tag_event(id, 41, Some(id), attacker, context.reborrow());
            }
            if !self.substrate.entities.is_object_alive(id) {
                return true;
            }
            // `0x004DEC4C`: RecordKill(attacker) books the kill and the loss
            // for the killer's house (no attacker: the loss alone), then
            // `0x004DEC72` zeroes Health unless a Magnetron lifted the object
            // (Foot+6AD, `0x004DEC68`).
            self.record_the_kill(
                id,
                crate::sim::combat::KillSource::Techno(attacker),
                crate::sim::combat::KillCallback::Terminal,
                context,
            );
            if !self.substrate.entities.is_object_alive(id) {
                return true;
            }
            if let Some((entity, health)) = self.substrate.entities.get_mut_with_health(id)
                && !entity.lift().swap_active()
            {
                health.set(0);
            }
        }
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.crash.raise();
        }
        crate::sim::radio::transmit_object_message_to_contact(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            &mut self.lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
        self.stun(id, UninitContext::new(rules).with_effects(frame_effects));
        kill_passengers(
            &mut self.substrate.call_follow_ups,
            id,
            attacker,
            UninitContext::new(rules).with_effects(frame_effects),
        );
        self.apply_call_follow_ups(rules, frame_effects);
        // RTTI is read after the synchronous tail calls at 0x004DECA2.
        // Ares FootClass_Crash_Spin (Ares.dll 10049050, hook 0x4DECAE):
        // `CrashSpin=no` skips the spin and its draws.
        let crash_spin = if rules.ares() {
            self.substrate
                .entities
                .get(id)
                .and_then(|entity| self.object_type(entity.type_ref(), rules))
                .is_none_or(|object| object.techno_combat().movement().crash_spin())
        } else {
            true
        };
        // Phobos `CrashSpin.Multiplier` (hook 0x4DECBB,
        // `Ext/Techno/Hooks.Misc.cpp:978-999`): both rates scale by the
        // multiplier and `<= 0` replaces the whole block with SkipGameCode,
        // so the three draws do not happen either. Only a positive, finite
        // value enters; an invalid value leaves the retail answer rather than
        // panicking in the x87 store.
        let crash_spin_multiplier = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| {
                if entity
                    .locomotor
                    .as_ref()
                    .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Fly)
                {
                    self.object_type(entity.type_ref(), rules)
                        .map(|object| rules.crash_spin_multiplier_for(object))
                } else {
                    None
                }
            })
            .unwrap_or(1.0);
        let spin_multiplier = (crash_spin_multiplier.is_finite() && crash_spin_multiplier > 0.0)
            .then(|| NativeF64Bits::from_bits(f64::from(crash_spin_multiplier).to_bits()));
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category() != EntityCategory::Infantry)
            && crash_spin
            && spin_multiplier.is_some()
            && !object_placement_scope_active(self.object_placement_scope.depth())
        {
            let sideways = self.scenario_rng.next_range_i32_inclusive(0, 0x7FFF_FFFE);
            let sign = self.scenario_rng.next_range_i32_inclusive(0, 1);
            let forwards = self.scenario_rng.next_range_i32_inclusive(0, 0x7FFF_FFFE);
            let mut vel_sideways =
                spin_rate(sideways, SIDEWAYS_SPREAD, Some(SPIN_TENTH), spin_multiplier);
            if sign == 0 {
                vel_sideways = -vel_sideways;
            }
            let vel_forwards = spin_rate(forwards, SPIN_TENTH, None, spin_multiplier);
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                entity.with_rocking_slot(|rocking| {
                    RockingState::spin_for_crash(rocking, vel_sideways, vel_forwards);
                });
            }
        }
        announce_detach_all(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            id,
            None,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        true
    }
}

/// The fall block (`0x004CD67F..0x004CD7A4`) of `0x004CD600`, which
/// `FlyLocomotionClass::Process` (`0x004CCB40`) calls every frame, for a
/// dead Fly: above the ground its fall counter grows by one
/// (`advance_fall`) and it drops by the new counter, XY unchanged, when its
/// cell passes `MapClass::In_Bounds` (`0x004CD748`); otherwise only the
/// counter moves. Returns whether its height then reached zero, the
/// impact (`0x004CD7A4`); the rest of the function (the paid step and the
/// height step) runs only when it did not.
///
/// The drop leaves the display, runs Mark(UP), `FootClass::SetLocation`
/// (vt+0x1B4 = `0x004DB810`), Mark(DOWN) and re-enters the display
/// (`0x004CD751..0x004CD792`). This comes before the movement's own Mark
/// pair (`0x004CDA36`). The Mark(DOWN) marks the wreck whatever its state
/// before, and on the impact frame its height of 0 or less makes its
/// layer Ground (`0x004CFCF0`), so the wreck is in its cell's list for
/// the impact.
///
/// RESIDUAL: the same block drops an unpowered living Fly by three a frame
/// and its impact (`0x004CD8A9..0x004CD9C0`) kills it with the C4 warhead,
/// an explosion anim and area damage. Stock play never powers an
/// aircraft off, and Ares EMP crashes a flying one before it deactivates
/// (`emp.rs`), so the arm is dormant.
///
/// A falling wreck is still alive for its class AI, so one that drifts
/// past the playfield or `In_Bounds` meets `AircraftClass::AI`'s removal
/// after this Process (`aircraft::leave_map`, `0x00414F47..0x00414FD1`):
/// the map-leave predicate decides, as natively, and a shot-down combat
/// aircraft (its `+0x3D4` latch clear) keeps falling.
pub(super) fn fly_crash_fall(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    map: &mut WorldMap,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let terrain = map.resolved_terrain.as_ref();
    let Some((entity, core)) = substrate.entities.get_with_core(id) else {
        return false;
    };
    let status = core.status();
    if core.health().current() != 0 || current_fly_height(entity, status.on_bridge(), terrain) == 0
    {
        return false;
    }
    let location =
        crate::sim::movement::ground_pose::object_location(entity, status.on_bridge(), terrain);
    // `0x004CD70C..0x004CD736`: the cell of the unchanged XY, divided
    // toward zero.
    let cell = ((location.x / 256) as i16, (location.y / 256) as i16);
    let placed = map_cell_in_bounds(playfield_bounds, playfield_size_height, cell);
    let Some(runtime) = substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.fly_runtime_mut())
    else {
        return false;
    };
    let counter = runtime.advance_fall(true);
    if !placed
        && rules.lands_off_map_fly_wreck()
        && map_size_diamond(playfield_bounds, playfield_size_height).is_some()
    {
        return true;
    }
    if placed {
        let mut context = UninitContext::new(rules).with_effects(frame_effects);
        substrate.display.remove(id);
        unmark_entity_remove(
            playfield_bounds,
            substrate,
            interner,
            session,
            lifecycle_test_events,
            &mut map.zone_grid,
            &mut map.path_grid,
            &mut map.structure_navigation_cells,
            &mut map.resolved_terrain,
            map.bridge_state.as_ref(),
            &mut map.overlay_grid,
            id,
            context.reborrow(),
        );
        let dropped = crate::sim::components::DriveCoord {
            z: location.z.wrapping_sub(counter),
            ..location
        };
        crate::sim::movement::ground_pose::foot_set_location(
            &mut substrate.entities,
            id,
            dropped,
            rules,
            interner,
        );
        // Mark(DOWN) through vt+0x124, `FootClass::Mark` for a Fly wreck:
        // only a Foot owns a locomotor.
        foot_mark_put(
            playfield_bounds,
            object_placement_scope.depth(),
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            &mut map.zone_grid,
            &mut map.path_grid,
            &map.structure_navigation_cells,
            &mut map.resolved_terrain,
            &mut map.overlay_grid,
            power_states,
            triggers,
            id,
            context.rules(),
            context.registry(),
        );
        crate::sim::world::Simulation::submit_entity_display(
            interner,
            substrate,
            &map.resolved_terrain,
            id,
            rules,
            None,
        );
    }
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return false;
    };
    current_fly_height(entity, status.on_bridge(), map.resolved_terrain.as_ref()) <= 0
}

impl Simulation {
    /// The dead Fly's impact, `0x004CD7AA..0x004CD8A8` in the same function:
    /// out of the AircraftTracker (`0x004CD7B3`), `SetHeight(0)`
    /// (`0x004CD7BF`), `Fire_Death_Weapon(0)` (`0x004CD809`) with no
    /// `Explodes=` gate, the impact cue by the impact cell's LandType
    /// (`0x004CD818..0x004CD891`), then UnInit (`0x004CD89B`). The object's
    /// own AI returns right after (`FootClass::AI 0x004DA87E`).
    pub(crate) fn fly_crash_impact(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.substrate.entities.contains(id) {
            return;
        }
        self.substrate.aircraft_tracker_remove(id);
        set_object_height(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.building_upgrade_art_names,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            self.map.bridge_state.as_ref(),
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            0,
            rules,
            frame_effects,
        );
        // Kratos `TechnoClass_Fire_DeathWeapon_OverrideWeapon`
        // (`0x70D6B4`): the same hook sits inside `Fire_Death_Weapon`
        // (`0x70D690`), so the fly-crash path replaces its death weapon too.
        let weapon_override = self.kratos_override_weapon(id, -1, true, rules);
        fire_death_weapon(
            &mut self.substrate,
            &mut self.interner,
            &self.map,
            id,
            rules,
            weapon_override,
            overlay_registry.is_some(),
        );
        self.apply_call_follow_ups(rules, frame_effects);
        Self::play_crash_impact_sound(
            &self.interner,
            &self.substrate,
            &mut self.sound_events,
            &self.map.resolved_terrain,
            id,
            rules,
        );
        self.uninit_with_context(id, UninitContext::new(rules).with_effects(frame_effects));
    }

    /// A crashed Jumpjet's impact: State 5's owner work (`AircraftTracker::
    /// Remove @ 0x004135D0`, `0x0054D075`), then its `(0x117C, 0)` notice to
    /// the owner's `INoticeSink` (`0x0054D095`). For a Unit (`0x00746100`),
    /// a `Crashable=` type
    /// (`+0xD95`, `0x0074619D`) answers it (`0x007461A7..0x00746206`):
    /// `SetHeight(0)` (vtable `+0x1CC`), then `Fire_Death_Weapon(0)` for a
    /// `BalloonHover=` type (`0x007461EF`, the Kirov's bomb) or
    /// `UnitClass::Death_Explosion` once more for any other (`0x007461D1`),
    /// and UnInit (vtable `+0xF8`). The impact plays no sound; the crash
    /// sound the wreck holds plays out as it goes (`FootClass::~FootClass`,
    /// `0x004D3677`). A Magnetron-lifted Unit (`+0x6AD`) of any other type
    /// answers with its falling damage ([`Self::falling_damage`]); the rest
    /// leave the notice unanswered. After it, the drop's credit (`+0x428`,
    /// `+0x42C`) clears (`0x0054D097..0x0054D0A7`).
    ///
    /// Aircraft uses its own sink (`0x0041BC30`, constructor secondary
    /// vtable `0x007E2280` at `0x00413D94`): only a lifted aircraft answers,
    /// with two C4 impacts and UnInit. It does not use Unit's Crashable arm
    /// or the Crush warhead of Unit's first falling impact.
    ///
    /// An Infantry owner's notice (the Rocketeer's) keeps the infantryman
    /// instead: [`crate::sim::movement::infantry_action::infantry_crash_impact`].
    /// Returns whether the falling damage changed a bridge.
    pub(crate) fn jumpjet_crash_impact(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let category = entity.category();
        debug_assert!(matches!(
            category,
            EntityCategory::Unit | EntityCategory::Aircraft
        ));
        let lifted = entity.lift().swap_active();
        let (crashable, balloon_hover) = self
            .object_type(entity.type_ref(), rules)
            .map_or((false, false), |object| {
                (object.crashable, object.balloon_hover)
            });
        self.substrate.aircraft_tracker_remove(id);
        let bridge_state_changed = if category == EntityCategory::Aircraft {
            if lifted {
                self.falling_damage(
                    id,
                    &rules.bridge_warheads.c4_name,
                    rules,
                    overlay_registry,
                    frame_effects,
                )
            } else {
                false
            }
        } else if crashable {
            set_object_height(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.building_upgrade_art_names,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &mut self.map.zone_grid,
                &mut self.map.path_grid,
                &mut self.map.structure_navigation_cells,
                &mut self.map.resolved_terrain,
                self.map.bridge_state.as_ref(),
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                id,
                0,
                rules,
                frame_effects,
            );
            if balloon_hover || rules.npatch_fixes() {
                let weapon_override = self.kratos_override_weapon(id, -1, true, rules);
                fire_death_weapon(
                    &mut self.substrate,
                    &mut self.interner,
                    &self.map,
                    id,
                    rules,
                    weapon_override,
                    overlay_registry.is_some(),
                );
                self.apply_call_follow_ups(rules, frame_effects);
            } else {
                self.unit_death_explosion(
                    rules,
                    id,
                    &mut Vec::new(),
                    overlay_registry,
                    frame_effects,
                );
            }
            self.uninit_with_context(id, UninitContext::new(rules).with_effects(frame_effects));
            false
        } else if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.lift().swap_active())
        {
            self.falling_damage(
                id,
                &rules.bridge_warheads.crush_name,
                rules,
                overlay_registry,
                frame_effects,
            )
        } else {
            // The notice goes unanswered: the wreck rests in State 6.
            false
        };
        // `0x0054D097..0x0054D0A7`: after the notice, the drop's credit goes.
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.seldom.drop_credit.forget();
        }
        bridge_state_changed
    }

    /// The shared falling-damage transaction for Unit's lifted, non-Crashable
    /// notice (`0x00746209..0x00746387`) and Aircraft's lifted notice
    /// (`0x0041BC30..0x0041BDC0`). Neither body tests the notice code.
    /// The caller selects the first impact's warhead: Unit uses Crush,
    /// Aircraft uses C4 (`0x0041BCA0`); both use C4 for the second impact.
    /// Returns whether a bullet changed a bridge.
    ///
    /// The damage is the owner's Health (`CurrentStrengthDamage=`) or its
    /// type's `Strength=`, times `FallingDamageMultiplier=`, through
    /// `Math::ftol` and floored at zero (`0x0074623A..0x0074625D`,
    /// `0x0041BC72..0x0041BC89`). A bullet of `[CombatDamage] DeathWeapon=`'s
    /// projectile carries it in the selected ground warhead from the dropping
    /// Magnetron (`+0x428`), else the owner itself (`CreateBullet @ 0x0046B050`,
    /// calls `0x0074628A` / `0x0041BCBB`). It detonates at GetCoords less the
    /// owner's height. The death is booked for the drop's credit
    /// ([`Self::record_manipulated_kill`]); a second bullet detonates C4 at
    /// GetCoords (`0x00746372` / `0x0041BDA4`), then the owner is UnInit
    /// (`0x00746381` / `0x0041BDB3`).
    ///
    /// The first bullet's area usually kills the owner itself; the booking and
    /// the UnInit run all the same, as native's do, so its death is booked
    /// twice (Record_The_Kill, `0x00702D40`, has no first-credit guard). The
    /// second bullet detonates at the coordinates read before the first;
    /// native reads GetCoords again (`0x0074631A` / `0x0041BD4F`), which the first bullet
    /// leaves unchanged.
    ///
    /// Each Create (74628A/746355 or 41BCBB/41BD86) constructs a Bright1 Bullet
    /// with no installed WeaponType. It remains in Limbo, but participates
    /// in pointer expiry through its synchronous detonation and destruction.
    /// Native dereferences a missing `DeathWeapon=`; VERA then books the
    /// death and UnInits with no bullets.
    fn falling_damage(
        &mut self,
        id: u64,
        ground_warhead: &str,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        use crate::util::native_x87::{MaskedX87Chop53, NativeF32Bits};
        let Some((entity, core)) = self.substrate.entities.get_with_core(id) else {
            return false;
        };
        let status = core.status();
        let combat = &rules.combat_damage;
        let base = if combat.current_strength_damage {
            core.health().current()
        } else {
            self.object_type(entity.type_ref(), rules)
                .map_or(0, |object| object.strength)
        };
        let damage = MaskedX87Chop53::ftol_i32_low_masked(MaskedX87Chop53::mul(
            MaskedX87Chop53::load_i32(base),
            MaskedX87Chop53::load_f32(NativeF32Bits::from_bits(
                combat.falling_damage_multiplier.to_bits(),
            )),
        ))
        .max(0);
        let attacker = entity.seldom.drop_credit.manipulated_by().unwrap_or(id);
        let coords = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
        );
        let height = crate::sim::movement::air_movement::current_fly_height(
            entity,
            status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
        );
        let weapon = combat
            .death_weapon
            .as_deref()
            .and_then(|weapon| rules.weapon(weapon));
        let ground_warhead = self.interner.intern(ground_warhead);
        let c4 = self.interner.intern(&rules.bridge_warheads.c4_name);
        let mut bridge_state_changed = false;
        for (index, (warhead, z)) in [
            (ground_warhead, coords.z.wrapping_sub(height)),
            (c4, coords.z),
        ]
        .into_iter()
        .enumerate()
        {
            if index == 1 {
                self.record_manipulated_kill(
                    id,
                    id,
                    UninitContext::new(rules).with_effects(effects),
                );
            }
            if let Some(weapon) = weapon {
                let payload = crate::sim::projectile::ProjectilePayload::new(
                    damage,
                    warhead,
                    weapon
                        .projectile
                        .as_deref()
                        .map(|kind| self.interner.intern(kind)),
                    true,
                );
                // 74628A/746355 ->466380 ->410230 spends each ID here,
                // interleaved with nested first-impact construction. No Fire:
                // Object.Location stays zero and the Bullet never joins Logic.
                let bullet_id = construct_projectile(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &self.houses,
                    self.session.binary_frame(),
                    attacker,
                    crate::sim::projectile::ProjectileTarget::Entity(id),
                    payload,
                    rules,
                );
                let bullet = self
                    .projectiles
                    .get(bullet_id)
                    .expect("constructed falling Bullet");
                let detonation = crate::sim::projectile::ProjectileDetonation {
                    projectile_id: bullet_id,
                    source_id: bullet.source_id(),
                    target: bullet.target(),
                    impact: crate::sim::projectile::ProjectileCoord::new(coords.x, coords.y, z),
                    payload: bullet.payload(),
                    reason: crate::sim::projectile::ProjectileDetonationReason::DeathWeapon,
                };
                bridge_state_changed |= self.commit_logic_projectile_detonations(
                    rules,
                    registry,
                    &[detonation],
                    effects,
                );
                // Release7462E2/74637A destroys this Bullet before the next
                // constructor, including its common pointer-expiry broadcast.
                destroy_unfired_projectile(
                    &self.substrate.display,
                    &mut self.substrate.call_follow_ups,
                    &mut self.substrate.pending_delete,
                    &self.projectiles,
                    bullet_id,
                );
                self.apply_call_follow_ups(rules, effects);
            }
        }
        if self.substrate.entities.contains(id) {
            self.uninit_with_context(id, UninitContext::new(rules).with_effects(effects));
        }
        bridge_state_changed
    }
}

/// `TechnoClass::Fire_Death_Weapon @ 0x0070D690` outside a damage
/// transaction: its detonation is its last act
/// ([`CallFollowUp::LogicDetonation`]), which the caller applies right
/// after the call. `registry`: whether the caller passed the overlay
/// types.
fn fire_death_weapon(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    map: &WorldMap,
    id: u64,
    rules: &RuleSet,
    weapon_override: Option<&crate::rules::weapon_type::WeaponType>,
    registry: bool,
) {
    if let Some(detonation) = crate::sim::combat::death_weapon_detonation(
        interner,
        substrate,
        &map.resolved_terrain,
        id,
        rules,
        weapon_override,
    ) {
        substrate
            .call_follow_ups
            .push(CallFollowUp::LogicDetonation {
                detonation,
                registry,
            });
    }
}

impl Simulation {
    /// `0x004CD818..0x004CD891`: over Water (LandType 2) the type's
    /// `ImpactWaterSound=` else `[AudioVisual] ImpactWaterSound=`, elsewhere
    /// `ImpactLandSound=` likewise, played at the object's Location with no
    /// sound handle.
    fn play_crash_impact_sound(
        interner: &StringInterner,
        substrate: &ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let water = resolved_terrain
            .as_ref()
            .and_then(|terrain| terrain.cell(entity.position.rx(), entity.position.ry()))
            .is_some_and(|cell| {
                cell.land_type == crate::rules::terrain_rules::LandType::Water.as_index()
            });
        let object = interner.object_type(entity.type_ref(), rules);
        let sound = if water {
            object
                .and_then(|object| object.impact_water_sound.as_deref())
                .or(rules.general.impact_water_sound.as_deref())
        } else {
            object
                .and_then(|object| object.impact_land_sound.as_deref())
                .or(rules.general.impact_land_sound.as_deref())
        };
        if let Some(sound_id) = sound {
            let event = super::SimSoundEvent::voc_at(rules.sound_name(sound_id), &entity.position);
            sound_events.emit(event);
        }
    }

    /// `FootClass::AI`'s crash edge (`0x004DACDD..0x004DADC2`): when the latch
    /// has risen since the last visit, the object's sound handle is released
    /// (`0x004DAD01`), `VoiceCrashing=` plays for a human player's object
    /// (`0x004DAD1F CALL 0x0050B6F0`) and `CrashingSound=` plays on the
    /// handle, following the object. The previous value is then kept.
    ///
    /// The voice is an ordinary positional `PlayAt @ 0x007509E0` at Location
    /// with no handle (`0x004DAD28..0x004DAD59`); the owner gate is its only
    /// admission and no draw sits behind it. In a network game that gate is
    /// already "owned by this client's player", so no app-side owner filter
    /// is added; in campaign a `PlayerControl=` house passes it too.
    ///
    /// Nothing on the Fly path lowers the latch; besides the constructor only
    /// the Jumpjet Descend touchdown clears it (`0x0054CA12`, a Magnetron drop
    /// that lands). `sound_events` is written only for an event
    /// (`util::forked`).
    pub(crate) fn crash_edge_sounds(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        session: &ScenarioSession,
        houses: &Houses,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        if entity.crash.crashing == entity.crash.seen {
            return;
        }
        if entity.crash.crashing {
            // Foot4DAD01 releases the shared handle even if its MoveSound
            // latch was already cleared by the preceding tail.
            sound_events.emit(super::SimSoundEvent::ObjectSoundReleased { owner: id });
            let entity = substrate.entities.get(id).expect("checked above");
            let owner = entity.owner();
            let object = interner.object_type(entity.type_ref(), rules);
            let voice = object.and_then(|object| object.voice_crashing.as_deref());
            let crashing_sound = object.and_then(|object| object.crashing_sound.as_deref());
            // NPatch (NPExt item 19, #2956): a Magnetron drop is not a
            // self-powered crash; NPExt suppresses the crash voice and sound.
            let magnetron_drop = rules.lifts_magnetron_victim_unpowered()
                && entity.seldom.drop_credit.being_manipulated();
            if let Some(voice) = voice
                && Simulation::is_human_player(session, houses, owner)
                && !magnetron_drop
            {
                sound_events.emit(super::SimSoundEvent::voc_at(
                    rules.sound_name(voice),
                    &entity.position,
                ));
            }
            if let Some(sound) = crashing_sound
                && !magnetron_drop
            {
                let world = Self::movement_sound_world(entity);
                sound_events.emit(super::SimSoundEvent::AnimationStarted {
                    anim_id: id,
                    sound_id: rules.sound_name(sound),
                    world,
                });
            }
        }
        let move_sound_active = substrate
            .entities
            .move_sound(id)
            .is_some_and(super::MoveSoundState::is_active);
        if let Some(entity) = substrate.entities.get_mut(id) {
            // Falling crash edge4DADA9..4DADB7 leaves an active MoveSound's
            // shared handle alone; otherwise it releases the crash sound.
            if !entity.crash.crashing && !move_sound_active {
                sound_events.emit(super::SimSoundEvent::ObjectSoundReleased { owner: id });
            }
            entity.crash.seen = entity.crash.crashing;
        }
    }
}

/// `AircraftClass::AI`'s smoke (`0x00415085..0x0041512C`), after the
/// ready/commence and ammo steps: an airborne aircraft below
/// `ConditionRed=` (strictly, or with no Strength) takes one Scenario
/// `RandomRanged(0, 99)` and, under 10 while alive or 80 when dead,
/// builds `SGRYSMK1` at its Location (`AnimClass(type, coord, 0, 1,
/// 0x600, 0, 0)`).
pub(crate) fn aircraft_crash_smoke(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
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
    houses: &mut Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    use crate::util::native_x87::MaskedX87Ordering::{Less, Unordered};
    let terrain = resolved_terrain.as_ref();
    let Some((entity, core)) = substrate.entities.get_with_core(id) else {
        return;
    };
    let status = core.status();
    let health = core.health();
    // `0x00414DAA`: an aircraft its own FootClass::AI removed never gets here.
    if entity.category() != EntityCategory::Aircraft || !status.is_object_alive() {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    // Stock's `test ah,1` (`0x0041509A`) takes an unordered ratio (0/0)
    // as red; Ares' `fcompi`/`jbe` (`0x10047BA6..0x10047BAA`) does not.
    let red = match health.compare_ratio(object.strength, rules.general.condition_red) {
        Less => true,
        Unordered => !rules.ares(),
        _ => false,
    };
    if !red || current_fly_height(entity, status.on_bridge(), terrain) <= 0 {
        return;
    }
    // Ares AircraftClass_Update_DamageSmoke (Ares.dll 10047B60, hook
    // 0x415085) puffs the type's `Smoke.Anim` (null: no draw) under its
    // `Smoke.ChanceRed`/`Smoke.ChanceDead`.
    let (anim, threshold) = if rules.ares() {
        let Some(smoke) = object.techno_combat().damage().smoke(health.current() > 0) else {
            return;
        };
        smoke
    } else {
        (
            // `0x004150EF..0x00415102`: `AnimTypeClass::Find` of the literal.
            crate::rules::effect_asset_catalog::AIRCRAFT_SMOKE_ANIM,
            if health.current() != 0 { 10 } else { 80 },
        )
    };
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    if rng.next_range_i32_inclusive(0, 99) >= threshold {
        return;
    }
    let type_id = interner.intern(anim);
    admit_death_anim(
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
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        type_id,
        crate::sim::combat::destruction_effects::DeathAnimSpawn::at(
            crate::sim::anim_class::AnimWorldCoord {
                x: location.x,
                y: location.y,
                z: location.z,
            },
            0,
        ),
    );
}

/// `FootClass::KillPassengers @ 0x00707CB0`: until the cargo is empty, the
/// head passenger leaves its Team, is removed from the cargo, has its own
/// passengers killed (credited to itself, `0x00707CF5`), records its kill
/// by `attacker` (vtable `+0xE0`) and is UnInit. No Health store: the
/// passenger keeps its Health through RecordKill and UnInit.
///
/// Callers: `ObjectClass::UnInit` with no attacker (`0x005F660D`, every
/// Techno), `BuildingClass::DestructionEffects` (`0x00441F27`),
/// `FootClass::Crash` (`0x004DEC99`), an exploding Techno's death arm
/// (its loop inlined, `0x00702603..0x00702667`) and a dying unit too
/// high to let its passengers out (`UnitClass::ReceiveDamage`,
/// `0x00737FAB`).
///
/// The loop is the caller's last act ([`CallFollowUp::KillPassengers`]),
/// which its world caller applies right after the call.
pub(crate) fn kill_passengers(
    call_follow_ups: &mut CallFollowUps,
    transport: u64,
    attacker: Option<u64>,
    context: UninitContext<'_>,
) {
    call_follow_ups.push(CallFollowUp::KillPassengers {
        transport,
        attacker,
        by_self: true,
        facing: context.requested_facing(),
    });
}

/// Ares `TechnoExt::KillCargo @ 100455E0` (3.0) for a Foot: the
/// KillPassengers loop with `LiberateMember(-1, false)`, except that each
/// passenger's own cargo dies with the same (here no) killer. Its
/// Building arm, the occupants first, is reached only by the building
/// chronoshift VERA does not port. The loop is the caller's last act
/// ([`CallFollowUp::KillPassengers`]), which its world caller applies
/// right after the call.
pub(crate) fn ares_kill_cargo(
    call_follow_ups: &mut CallFollowUps,
    transport: u64,
    context: UninitContext<'_>,
) {
    call_follow_ups.push(CallFollowUp::KillPassengers {
        transport,
        attacker: None,
        by_self: false,
        facing: context.requested_facing(),
    });
}

impl Simulation {
    /// The shared passenger loop; `nested_by_self` credits each passenger's
    /// own cargo to that passenger (KillPassengers) instead of `attacker`.
    pub(super) fn kill_cargo_passengers(
        &mut self,
        transport: u64,
        attacker: Option<u64>,
        nested_by_self: bool,
        mut context: UninitContext<'_>,
    ) {
        loop {
            let Some(passenger) = self
                .substrate
                .entities
                .get_mut(transport)
                .and_then(|entity| entity.passenger_role_mut().cargo_mut())
                .and_then(|cargo| cargo.unload_first())
                .map(|(passenger, _size)| passenger)
            else {
                return;
            };
            // `0x00707CE0`: `TeamClass::Remove_Member` (in limbo, so no idle
            // order).
            let placement_scope_depth = self.object_placement_scope_depth();
            crate::sim::teams::leave_team(
                placement_scope_depth,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut *self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                passenger,
                false,
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
            if let Some(entity) = self.substrate.entities.get_mut(passenger)
                && entity.passenger_role().inside_transport_id() == Some(transport)
            {
                entity.passenger_role_mut().clear_carrier_relation();
            }
            let nested = if nested_by_self {
                Some(passenger)
            } else {
                attacker
            };
            self.kill_cargo_passengers(passenger, nested, nested_by_self, context.reborrow());
            self.record_kill_and_uninit(passenger, attacker, context.reborrow());
        }
    }

    /// A passenger dying with its transport: `RecordKill(attacker)` (vtable
    /// `+0xE0`) then UnInit (vtable `+0xF8`), in KillPassengers
    /// (`0x00707CFF`/`0x00707D09`), in a dying unit's refused escape
    /// (`UnitClass::ReceiveDamage 0x00738188..0x0073819B`) and for an
    /// absorbed passenger that cannot leave its building
    /// ([`Self::eject_absorbed_passengers`]).
    pub(crate) fn record_kill_and_uninit(
        &mut self,
        victim: u64,
        attacker: Option<u64>,
        mut context: UninitContext<'_>,
    ) {
        self.record_the_kill(
            victim,
            crate::sim::combat::KillSource::Techno(attacker),
            crate::sim::combat::KillCallback::Terminal,
            context.reborrow(),
        );
        self.uninit_with_context(victim, context);
    }
}
