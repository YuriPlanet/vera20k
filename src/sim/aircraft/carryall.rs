//! The Carryall: an AircraftType with `Carryall=` (`+0xDFC`, read at
//! `0x0041CC9B..0x0041CCC7`) picks up an allied vehicle, carries it and sets
//! it down. Each step, where gamemd runs it:
//! - The order: a human player's Carryall with an empty hold over an allied
//!   Unit answers Tote (0x11, `AircraftClass::What_Action_OnObject
//!   @ 0x00417CC0`, [`Simulation::carryall_tote_action`]), which its
//!   ClickedAction (`0x00417BD0`) turns into Move with the Unit as its
//!   destination (`Player_Assign_Mission(Move, NULL, unit)`).
//! - Mission_Move (vt+0x22C = `0x004166C0`) runs `Mission_Move_Carryall @
//!   0x00416D50` for a Carryall ([`move_visit`]): state 0 radios the Unit
//!   (HELLO, WANT_RIDE 0x24, HOLD_STILL 7), whose answers stop it, put it to
//!   Sleep and tether it (Unit `0x0073745C`, `0x0073750A`); states 1 and 2
//!   fly over it; state 3 lands, takes the Unit below aboard
//!   ([`carryall_board_unit`], between the world host's Limbo calls) or,
//!   loaded, sets its cargo down.
//! - While carried, the cargo follows the Carryall's turret facing and its
//!   Location every AI frame ([`carryall_carry_cargo`]).
//! - The drop, `Carryall_Unload @ 0x00416AF0` ([`Simulation::carryall_unload`]),
//!   from Mission_Move state 3, Mission_Unload state 3 (`0x004154E7`) and
//!   Mission_Enter's dock arm (`0x0041A059..0x0041A124`).
//! - Release before the pickup: the waiting Unit's setter given another
//!   destination (`0x00741B28..0x00741BC5`) clears the Carryall's
//!   destination and breaks the tether; message 8 from the cargo or the
//!   NavCom is refused while the Carryall moves to it (`0x004194C5`).
//!   After it, the cargo is a passenger: the carrier's death kills it
//!   (KillPassengers), and its own expiry leaves the hold.
//!
//! The Fly landing reads the Carryall too: the 100-lepton landing base over
//! cargo or a contact (`landing_base`), CARYLAND (`world::fly_landing`) and
//! the Unit NavCom left out of the landing claims (`aircraft_fire_location`).
//!
//! No AI or team script orders a tote: gamemd reads `+0xDFC` only in the
//! AircraftClass functions above and FlyLocomotion's landing (`0x004CEC14`).
//!
//! The client draws the cargo under its Carryall
//! ([`Simulation::carryall_drawn_cargo`], `app::presentation::instances::units`).
//!
//! Ares 3.0 gates both Tote rungs with `Carryall.Allowed`/`Carryall.SizeLimit`
//! ([`Simulation::ares_carryall_can_lift`]).

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::modifiers::set_body_rot;
use crate::sim::find_nearby_cell::techno_nearby_location;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::passenger::{
    DepartureFailure, DepartureRoute, depart_cargo_head, release_unloading_passenger,
};
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::production::production_spawn::is_weapons_factory;
use crate::sim::radio::{RadioMessage, RadioResponse};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DamageNote;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::control_projection;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::refresh_object_sight;
use crate::sim::world::refresh_object_sight_border;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{FrameEffects, PlacementEvidence, Simulation, UninitContext};

/// `FootClass+0x424` IsOnCarryall: the cargo a Carryall took aboard
/// (`0x00417297`) until its drop (`0x00416C66`) or an ordinary aircraft
/// unload (`0x00415548`) clears it; the constructor clears it (`0x006F2FF3`).
/// The aircraft unload's team gate reads it (`0x0041556A`), and the Unit and
/// Techno drawing (`0x0073C36C`, `0x00706481`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct OnCarryall(bool);

impl OnCarryall {
    /// Whether a Carryall carries the object.
    pub const fn get(self) -> bool {
        self.0
    }

    pub(crate) fn set(&mut self, carried: bool) {
        self.0 = carried;
    }
}

/// What a Carryall's What_Action makes of an allied Unit
/// ([`Simulation::carryall_tote_action`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarryallTote {
    /// Tote (0x11), which its ClickedAction (`0x00417BD0`) sends as Move with
    /// the Unit as destination.
    Tote,
    /// 0: the arrow, and a click that orders nothing.
    Nothing,
    /// Ares: the base action, without its cell rung.
    Kept,
}

/// What a `Mission_Move_Carryall @ 0x00416D50` visit reads and does, each
/// where the original does it.
pub(crate) trait CarryallMoveHost {
    /// NavCom (`+0x5A4`).
    fn nav_com(&mut self) -> Option<NavTargetRef>;
    /// The NavCom is a Unit (What_Am_I 1).
    fn nav_is_unit(&mut self, id: u64) -> bool;
    /// vt+0x484 `Enter_Idle_Mode(0, 1)`.
    fn enter_idle_mode(&mut self);
    /// State 0's tote rung (`0x00416DD3..0x00416E31`): the NavCom as a Techno
    /// (`As_Techno @ 0x0040DD70`) while the hold is empty (`+0x118`), the
    /// owner allied with it and its house allied with this Carryall
    /// (`0x004F9A90` both ways), and a Unit. Ares adds CarryallCanLift.
    fn tote_target(&mut self) -> Option<u64>;
    /// `Contact_With_Whom(0)` (`0x0065AD30`).
    fn contact(&mut self) -> Option<u64>;
    /// vt+0x274 `Transmit_Message(message)` to contact 0.
    fn transmit_to_contact(&mut self, message: RadioMessage) -> RadioResponse;
    /// vt+0x278 `Transmit_Message(message, to)`.
    fn transmit(&mut self, message: RadioMessage, to: u64) -> RadioResponse;
    /// vt+0x480 `Assign_Destination(NULL, 1)`.
    fn clear_destination(&mut self);
    /// vt+0x480 `Assign_Destination(Find_Attack_Cell(NavCom), 1)`, then the
    /// team's `Assign_Mission_Target(NavCom)` (`0x006E9050`).
    fn assign_attack_cell(&mut self);
    /// The locomotor's `Move_To` the NavCom's center (vt+0x48).
    fn move_to_nav_center(&mut self);
    /// `FootClass::IsLandZoneClear` (vt+0x550) of the NavCom.
    fn land_zone_clear(&mut self) -> bool;
    /// The locomotor's Get_Status (`+0x90`) is 1, descending.
    fn descending(&mut self) -> bool;
    /// The NavCom's Location (`+0x9C`) is in this aircraft's Location cell.
    fn nav_in_own_cell(&mut self) -> bool;
    /// `+0x6D4`.
    fn set_transition_ready(&mut self, ready: bool);
    /// The locomotor's Is_Moving (`+0x10`).
    fn is_moving(&mut self) -> bool;
    /// The hold has a first passenger (`+0x118`).
    fn loaded(&mut self) -> bool;
    /// A pending entry (`+0x500`).
    fn pending_entry(&mut self) -> bool;
    /// vt+0x124 Mark: DOWN when `down`, else UP.
    fn mark(&mut self, down: bool);
    /// `Carryall_Unload @ 0x00416AF0`.
    fn unload(&mut self);
    /// `CellClass::FindFirstUnit` of the cell at the Location, on its bridge
    /// list when the cell has a bridge (`+0x140 & 0x100`).
    fn unit_below(&mut self) -> Option<u64>;
    /// The pickup (`0x00417275..0x004172A6`).
    fn pick_up(&mut self, unit: u64);
    /// The Rate epilogue on the mission current now (`0x00416D9D`).
    fn epilogue(&mut self) -> i32;
}

/// One `Mission_Move_Carryall @ 0x00416D50` visit from `state`
/// (Mission+0xBC): the state it leaves and the frames it returns.
/// - State 0: without a NavCom, idle mode. A tote target is radioed: a
///   contact other than it is BROKEN off; a HELLO it does not answer ROGER
///   drops the destination and enters idle mode; a WANT_RIDE it does not
///   answer ROGER BREAKs it and enters idle mode; otherwise it is told
///   HOLD_STILL. Then the destination becomes Find_Attack_Cell of the NavCom,
///   the team takes it as its mission target, and the state is 1. Each arm
///   returns the Rate epilogue.
/// - State 1 (`0x00416F29`): without a NavCom idle mode; otherwise Move_To
///   the NavCom's center and state 2. Returns 1.
/// - State 2 (`0x00416F82`): an object NavCom no longer contact 0, or a Cell
///   NavCom whose landing zone is not clear, restarts at 0. Descending, a
///   Unit NavCom that left this cell restarts at 0; otherwise `+0x6D4`
///   clears. A stopped locomotor is state 3. Returns 1.
/// - State 3 (`0x004170DD`): loaded and awaiting an entry, `+0x6D4` is set;
///   loaded otherwise, Mark(UP), the drop, Mark(DOWN) and state 0. Empty, with
///   Mark(UP) held: the Unit below, contact 0 answering NEED_TO_MOVE ROGER,
///   is taken aboard (the state stays 3); otherwise state 0. Then BREAK,
///   Mark(DOWN), `+0x6D4` and idle mode. Returns 1.
/// - A state past 3 returns the epilogue.
pub(crate) fn move_visit(state: u8, host: &mut impl CarryallMoveHost) -> (u8, i32) {
    match state {
        0 => {
            if host.nav_com().is_none() {
                host.enter_idle_mode();
                return (0, host.epilogue());
            }
            if let Some(unit) = host.tote_target() {
                if host.contact() != Some(unit) {
                    host.transmit_to_contact(RadioMessage::Break);
                }
                if host.transmit(RadioMessage::Hello, unit) != RadioResponse::Roger {
                    host.clear_destination();
                    host.enter_idle_mode();
                    return (0, host.epilogue());
                }
                if host.transmit_to_contact(RadioMessage::WantRide) != RadioResponse::Roger {
                    host.transmit_to_contact(RadioMessage::Break);
                    host.enter_idle_mode();
                    return (0, host.epilogue());
                }
                host.transmit_to_contact(RadioMessage::HoldStill);
            }
            host.assign_attack_cell();
            (1, host.epilogue())
        }
        1 => {
            if host.nav_com().is_none() {
                host.enter_idle_mode();
                return (1, 1);
            }
            host.move_to_nav_center();
            (2, 1)
        }
        2 => {
            let nav = host.nav_com();
            match nav {
                Some(NavTargetRef::Object { id }) if host.contact() != Some(id) => return (0, 1),
                Some(NavTargetRef::Cell { .. }) if !host.land_zone_clear() => return (0, 1),
                _ => {}
            }
            if host.descending() {
                if let Some(NavTargetRef::Object { id }) = nav
                    && host.nav_is_unit(id)
                    && !host.nav_in_own_cell()
                {
                    return (0, 1);
                }
                host.set_transition_ready(false);
            }
            if !host.is_moving() {
                return (3, 1);
            }
            (2, 1)
        }
        3 => {
            if host.loaded() {
                if host.pending_entry() {
                    host.set_transition_ready(true);
                    return (3, 1);
                }
                host.mark(false);
                host.unload();
                host.mark(true);
                return (0, 1);
            }
            host.mark(false);
            let next = match host.unit_below() {
                Some(unit)
                    if host.contact() == Some(unit)
                        && host.transmit_to_contact(RadioMessage::NeedToMove)
                            == RadioResponse::Roger =>
                {
                    host.pick_up(unit);
                    3
                }
                _ => 0,
            };
            host.transmit_to_contact(RadioMessage::Break);
            host.mark(true);
            host.set_transition_ready(true);
            host.enter_idle_mode();
            (next, 1)
        }
        state => (state, host.epilogue()),
    }
}

/// Whether `aircraft` is a `Carryall=` AircraftType (`+0xDFC`).
pub(crate) fn is_carryall(
    entities: &EntityStore,
    interner: &StringInterner,
    aircraft: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(aircraft).is_some_and(|entity| {
        entity.category() == crate::map::entities::EntityCategory::Aircraft
            && entity_object_type(interner, entity, rules).is_some_and(|object| object.carryall)
    })
}

/// The Tote rung of `AircraftClass::What_Action_OnObject @ 0x00417CC0`
/// for `aircraft` over `target`, asked with the base action Select (7)
/// or 0 (`0x00417D06..0x00417D75`): a human player's (`0x0050B6F0`)
/// `Carryall=` type whose owner is allied with the target
/// (`0x004F9A90`) and the target's house with it, its hold empty
/// (`+0x118`), over a Unit (What_Am_I 1). `None` leaves the base action
/// to the rows after it.
///
/// Tote then becomes 0 ([`CarryallTote::Nothing`],
/// `0x00417E7D..0x00417EF3`) for a Unit whose cell (vt+0x1B8, a real
/// one) has a `WeaponsFactory=` first Building (`+0x16BD`): one still
/// leaving its factory.
///
/// Ares 3.0 AircraftClass_GetActionOnObject_CanTote (10048A60, hook
/// 0x417D75) keeps the base action when CarryallCanLift refuses
/// ([`ares_carryall_can_lift`]), past the base action's cell rung
/// (0x417DF6, [`CarryallTote::Kept`]).
pub fn carryall_tote_action(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    aircraft: u64,
    target: u64,
    rules: &RuleSet,
) -> Option<CarryallTote> {
    let carrier = entities.get(aircraft)?;
    if !control_projection(session, houses).can_order(carrier.owner())
        || !carryall_tote_ready(entities, interner, alliances, aircraft, target, rules)
    {
        return None;
    }
    let unit = entities.get(target)?;
    if rules.ares_form() && !ares_carryall_can_lift(entities, interner, aircraft, target, rules) {
        return Some(CarryallTote::Kept);
    }
    let factory = occupancy
        .first_building_on_layer(
            unit.position.rx(),
            unit.position.ry(),
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
        .is_some_and(|building| is_weapons_factory(entities, interner, building, rules));
    Some(if factory {
        CarryallTote::Nothing
    } else {
        CarryallTote::Tote
    })
}

/// Ares 3.0 `TechnoTypeExt::ExtData::CarryallCanLift @ 1003D9E0`, of
/// `aircraft`'s type for the Unit `target`: no parasite eating it
/// (`+0x694`); its type's `Carryall.Allowed` (+0x2F8) when set, else
/// neither `Organic=` (`+0xD97`) nor `NonVehicle=` (`+0xE1B`); and with
/// the Carryall's `Carryall.SizeLimit` (+0x2FC) set and not negative, the
/// target's `Size=` (`+0x380`, a double) not above it.
pub(crate) fn ares_carryall_can_lift(
    entities: &EntityStore,
    interner: &StringInterner,
    aircraft: u64,
    target: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(carrier), Some(unit)) = (entities.get(aircraft), entities.get(target)) else {
        return false;
    };
    let (Some(carrier_type), Some(unit_type)) = (
        entity_object_type(interner, carrier, rules),
        entity_object_type(interner, unit, rules),
    ) else {
        return false;
    };
    if unit.parasite().eater().is_some() {
        return false;
    }
    let liftable = unit_type
        .techno_combat()
        .carryall_allowed()
        .unwrap_or(!unit_type.organic && !unit_type.non_vehicle);
    if !liftable {
        return false;
    }
    match carrier_type.techno_combat().carryall_size_limit() {
        Some(limit) if limit >= 0 => f64::from(limit) >= unit_type.size,
        _ => true,
    }
}

/// Both `HouseClass::Is_Ally_ByObject @ 0x004F9A90` tests a tote makes:
/// `a` allied with `b` and `b` with `a`.
fn mutually_allied(
    interner: &StringInterner,
    alliances: &HouseAlliances,
    a: crate::sim::intern::InternedId,
    b: crate::sim::intern::InternedId,
) -> bool {
    let allied = |x, y| {
        crate::sim::combat::combat_weapon::is_ally_by_object(Some(alliances), interner, x, y)
    };
    allied(a, b) && allied(b, a)
}

/// The base Tote rung's conditions, shared by [`carryall_tote_action`] and the
/// Phobos pickup voice (`AircraftClass::What_Action_OnObject @ 0x00417CC0`): a
/// `Carryall=` aircraft, its hold empty (`+0x118`), and an allied Unit target.
pub(crate) fn carryall_tote_ready(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    aircraft: u64,
    target: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(carrier), Some(unit)) = (entities.get(aircraft), entities.get(target)) else {
        return false;
    };
    is_carryall(entities, interner, aircraft, rules)
        && carrier.passenger_role().passenger_count() == 0
        && unit.category() == crate::map::entities::EntityCategory::Unit
        && mutually_allied(interner, alliances, carrier.owner(), unit.owner())
}

impl Simulation {
    /// The cargo `AircraftClass::Draw_It @ 0x004144B0` draws before its own
    /// shadow and body (`0x0041461D..0x00414653`): a `Carryall=` aircraft's
    /// first passenger (`+0x118`).
    pub fn carryall_drawn_cargo(&self, aircraft: u64, rules: &RuleSet) -> Option<u64> {
        carryall_drawn_cargo(&self.substrate.entities, &self.interner, aircraft, rules)
    }
}

/// The cargo `AircraftClass::Draw_It @ 0x004144B0` draws before its own
/// shadow and body (`0x0041461D..0x00414653`): a `Carryall=` aircraft's
/// first passenger (`+0x118`).
pub fn carryall_drawn_cargo(
    entities: &EntityStore,
    interner: &StringInterner,
    aircraft: u64,
    rules: &RuleSet,
) -> Option<u64> {
    if !is_carryall(entities, interner, aircraft, rules) {
        return None;
    }
    let hold = entities.get(aircraft)?.passenger_role().cargo()?;
    hold.passengers().first().copied()
}

/// Mission_Move_Carryall's tote rung ([`CarryallMoveHost::tote_target`]).
pub(crate) fn carryall_tote_target(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    aircraft: u64,
    rules: &RuleSet,
) -> Option<u64> {
    let carrier = entities.get(aircraft)?;
    let Some(NavTargetRef::Object { id }) = carrier.navigation.nav_com() else {
        return None;
    };
    let target = crate::sim::radio::as_techno(entities, id)?;
    let unit = entities.get(target)?;
    if carrier.passenger_role().passenger_count() != 0
        || !mutually_allied(interner, alliances, carrier.owner(), unit.owner())
        || unit.category() != crate::map::entities::EntityCategory::Unit
    {
        return None;
    }
    // Ares 3.0 AircraftClass_Mi_MoveCarryall_CanTote (10048B00, hook
    // 0x416E37): a Unit it cannot lift is flown to without the radio
    // exchange (0x416EC9).
    if rules.ares_form() && !ares_carryall_can_lift(entities, interner, aircraft, target, rules) {
        return None;
    }
    Some(target)
}

/// State 3's pickup (`0x00417275..0x004172A6`) between the Unit's Limbo
/// (vt+0xD4, which BREAKs its contacts) and `CargoClass::AddPassenger @
/// 0x004733A0` into the Carryall's hold: OnBridge (`+0x8C`) cleared and
/// IsOnCarryall (`+0x424`) set. Answers the Unit's Size for AddPassenger;
/// `None`, writing nothing, for a Unit no longer in the store. The world
/// caller (the Mission_Move host's `pick_up`) makes the Limbo before this,
/// then AddPassenger's own Limbo of the Unit and [`add_cargo_members`], which
/// writes neither Transporter (`+0x11C`) nor `+0x82`.
///
/// [`add_cargo_members`]: crate::sim::passenger::add_cargo_members
#[must_use = "techno_limbo_with_context the Unit again, then add_cargo_members it"]
pub(crate) fn carryall_board_unit(
    entities: &mut EntityStore,
    interner: &StringInterner,
    unit: u64,
    rules: &RuleSet,
) -> Option<f64> {
    let (cargo, status) = entities.get_mut_with_status(unit)?;
    status.on_bridge_mut().store(false);
    cargo.seldom.on_carryall.set(true);
    let size = interner
        .object_type(cargo.type_ref(), rules)
        .map_or(1.0, |object| object.size);
    Some(size)
}

/// `AircraftClass::AI`'s Carryall block (`0x00415136..0x00415184`), after
/// the damage smoke: a `Carryall=` aircraft's first passenger takes the
/// aircraft's turret facing (SecondaryFacing `+0x3A0`, the whole
/// FacingClass, its rate included) as its body facing (`+0x388`) and its
/// turret facing, then the aircraft's Location (SetLocation vt+0x1B4).
///
/// A cargo without a turret facing in VERA ([`GameEntity::barrel_facing`])
/// takes only the body copy; nothing reads its `+0x3A0`.
///
/// [`GameEntity::barrel_facing`]: crate::sim::game_entity::GameEntity::barrel_facing
pub(crate) fn carryall_carry_cargo(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    aircraft: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    // `0x00414DAA`: an aircraft its own FootClass::AI removed never gets
    // here.
    if !is_carryall(&substrate.entities, interner, aircraft, rules) {
        return;
    }
    let Some((carrier, status)) = substrate.entities.get_with_status(aircraft) else {
        return;
    };
    if !status.is_object_alive() {
        return;
    }
    let Some(&cargo) = carrier
        .passenger_role()
        .cargo()
        .and_then(|hold| hold.passengers().first())
    else {
        return;
    };
    let facing = carrier.barrel_facing;
    let location = crate::sim::movement::ground_pose::object_location(
        carrier,
        status.on_bridge(),
        resolved_terrain.as_ref(),
    );
    if let Some(facing) = facing
        && let Some((cargo, body_facing)) = substrate.entities.get_mut_with_body_facing(cargo)
    {
        *body_facing = facing;
        if cargo.barrel_facing.is_some() {
            cargo.barrel_facing = Some(facing);
        }
    }
    foot_set_location_marked(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        cargo,
        location,
        rules,
        registry,
    );
}

impl Simulation {
    /// `AircraftClass::Carryall_Unload @ 0x00416AF0` (the database calls it
    /// Carryall_Pickup): the hold's head comes off (`CargoClass::
    /// RemoveFirstPassenger @ 0x00473430`) and is put down under the
    /// aircraft:
    /// - at the ground height under the aircraft's Location (`0x00578080`),
    ///   plus the bridge deck and OnBridge (`+0x8C`) set over a cell with a
    ///   bridge (`+0x140 & 0x100`), OnBridge cleared otherwise;
    /// - with a new locomotor of its type's `Locomotor=` (`+0x34C`,
    ///   `0x0041C250`), linked to it, in place of the old one;
    /// - through Unlimbo (vt+0xD8) facing north (0). A refused one goes back
    ///   to the hold's head (`0x00416C4E`) and nothing else happens.
    ///
    /// Once down: IsOnCarryall cleared, ReReveal and UpdateReveal (vt+0x48C,
    /// vt+0x488) and the sight border (`0x00567DA0`). Then the aircraft UNTETHERs
    /// and BREAKs a contact 0 that is the cargo, and takes NearbyLocation
    /// (`0x00703590`) of itself as its destination, or NULL when none is found.
    ///
    /// Unlike the vehicle and aircraft unloads it neither resets the gunner
    /// nor queues a mission for the cargo, and plays no sound.
    pub(crate) fn carryall_unload(
        &mut self,
        aircraft: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let terrain = self.map.resolved_terrain.as_ref();
        let Some((carrier, status)) = self.substrate.entities.get_with_status(aircraft) else {
            return;
        };
        let location = crate::sim::movement::ground_pose::object_location(
            carrier,
            status.on_bridge(),
            terrain,
        );
        let mut coord = location;
        coord.z = crate::sim::movement::ground_pose::ground_surface_z_at(
            [location.x, location.y],
            false,
            terrain,
            None,
        )
        .unwrap_or(0);
        let bridge = terrain.is_some_and(|terrain| {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let cell = cells.lookup_world(location.x, location.y);
            let bridge = cells.flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0;
            if bridge {
                coord.z = crate::sim::movement::ground_pose::deck_surface_z(&cells, cell, coord.z);
            }
            bridge
        });
        let requested = carrier.position.at_location_with_level(coord);
        let frame = self.session.binary_frame();
        let ares = rules.ares_form();
        // Ares 3.0 AircraftClass_Carryall_Unload_Facing (10048920, hook
        // 0x416C3A) Unlimbos the cargo facing the Carryall's turret (its
        // vt+0x2A8, SecondaryFacing's current value, `0x0041C1E0`) to the
        // nearest 1/256 turn, where stock gamemd passes 0.
        let facing = if ares {
            carrier
                .barrel_facing
                .map_or(0, |turret| (((turret.current(frame) >> 7) + 1) >> 1) as u8)
        } else {
            0
        };
        let mut dropped = None;
        let _ = depart_cargo_head(
            self,
            rules,
            aircraft,
            DepartureRoute::Carryall,
            |sim, cargo, effects| {
                let object = sim
                    .substrate
                    .entities
                    .get(cargo)
                    .and_then(|entity| entity_object_type(&sim.interner, entity, rules).cloned())
                    .ok_or(DepartureFailure::MissingPassenger)?;
                if let Some((entity, status)) = sim.substrate.entities.get_mut_with_status(cargo) {
                    status.on_bridge_mut().store(bridge);
                    entity.locomotor = Some(
                        crate::sim::movement::locomotor::LocomotorState::from_object_type(
                            &object, frame,
                        ),
                    );
                }
                let Some((position, placement)) = unlimbo_class_entry(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &mut sim.substrate.entities, &mut sim.substrate.slave_managers,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &sim.fog,
                    &sim.house_alliances,
                    &*sim.team_script_vm,
                    &sim.houses,
                    sim.map.path_grid.as_deref(),
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    &sim.ares_firestorm,
                    cargo,
                    requested,
                    PlacementEvidence::EvaluateMark,
                    rules,
                ) else {
                    return Err(DepartureFailure::Placement);
                };
                // Tests make this release and Reveal through `reveal_unloaded_passenger`.
                let request = release_unloading_passenger(
                    &mut sim.substrate.entities,
                    aircraft,
                    cargo,
                    position,
                    placement,
                );
                let outcome = sim.try_reveal_entity_with_context(
                    cargo,
                    request,
                    UninitContext::new(rules)
                        .with_effects(effects)
                        .with_unlimbo_facing(Some(facing)),
                );
                DepartureFailure::from_ground_reveal(outcome)?;
                // 10048920's success arm: the rates the AI copy brought from
                // the Carryall go back to the cargo type's `ROT=` and
                // `TurretROT=` (else `ROT=`), the body's through a module
                // `ROTMultiplier`.
                if ares {
                    set_body_rot(
                        &mut sim.substrate.entities,
                        &mut sim.ext_modules,
                        cargo,
                        object.turret_rot,
                    );
                    if let Some(turret) = sim
                        .substrate
                        .entities
                        .get_mut(cargo)
                        .and_then(|entity| entity.barrel_facing.as_mut())
                    {
                        turret.set_rot(object.secondary_turn_rate());
                    }
                }
                dropped = Some(cargo);
                Ok(())
            },
            effects,
        );
        let Some(cargo) = dropped else {
            // Ares 3.0 AircraftClass_Carryall_Unload_DestroyCargo (100488C0,
            // hook 0x416C4D) destroys a cargo the ground refused, and the
            // Carryall, each with `C4Warhead=` for its Health.
            if ares {
                ares_destroy_refused_carryall(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    aircraft,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            return;
        };
        if let Some(entity) = self.substrate.entities.get_mut(cargo) {
            entity.seldom.on_carryall.set(false);
        }
        refresh_object_sight(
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
            cargo,
            rules,
            0,
            effects,
        );
        // Ares 3.0 AircraftClass_Carryall_Unload_UpdateCargo (10048A10, hook
        // 0x416C94): the cargo's UpdatePosition(2) (vt+0x18C, its arrival
        // Per_Cell_Process), then a Deactivated one powers its locomotor off.
        if ares {
            if let Err(cause) = self.per_cell_process(
                cargo,
                crate::sim::movement::PerCellReason::Arrival,
                rules,
                registry,
                effects,
            ) {
                log::warn!("Carryall cargo {cargo} arrival: {cause:?}");
            }
            if let Some((entity, status)) = self.substrate.entities.get_mut_with_status(cargo)
                && status.is_offline()
                && let Some(locomotor) = entity.locomotor.as_mut()
                && locomotor.is_powered()
            {
                locomotor.power_off();
            }
        }
        refresh_object_sight_border(
            &self.substrate.entities,
            &self.session,
            &mut self.fog,
            &self.houses,
            &self.reveal_viewers,
            &self.map.resolved_terrain,
            cargo,
            UninitContext::new(rules).with_effects(effects),
        );
        let nearby = techno_nearby_location(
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
            aircraft,
            None,
            rules,
        );
        if self
            .substrate
            .entities
            .get(aircraft)
            .and_then(|entity| entity.seldom.radio_contacts.slot(0))
            == Some(cargo)
        {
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
                aircraft,
                RadioMessage::Untether,
                rules,
            );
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
                aircraft,
                RadioMessage::Break,
                rules,
            );
        }
        // Ares 3.0 AircraftClass_Carryall_Unload_Guard (100489D0, hook
        // 0x416CF4): the cargo's Transporter (`+0x11C`) cleared, Guard queued
        // to start (vt+0x1E8(5, 1)) and its team takes it again.
        if ares {
            if let Some(entity) = self.substrate.entities.get_mut(cargo) {
                entity.passenger_role_mut().clear_transporter();
            }
            let _ = self.mission_queue_exact(
                cargo,
                crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
                1,
                self.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
            if let Some(team) = self.team_script_vm.team_of(cargo) {
                let playfield_bounds = self.playfield_bounds();
                self.team_script_vm.team_add_member(
                    playfield_bounds,
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &mut self.substrate.entities,
                    &mut self.substrate.slave_managers,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.type_tech_levels,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.object_placement_scope,
                    &self.fog,
                    &self.house_alliances,
                    &self.houses,
                    &self.map,
                    &self.ares_firestorm,
                    &mut self.trigger_runtime,
                    team,
                    cargo,
                    false,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            }
        }
        let destination = nearby
            .filter(|&cell| cell != (0, 0))
            .map(|(rx, ry)| NavTargetRef::cell(rx as u16, ry as u16));
        self.assign_aircraft_destination(aircraft, destination, rules, effects);
    }
}

/// The refusal arm of Ares 3.0 `AircraftClass_Carryall_Unload_DestroyCargo
/// @ 100488C0` (hook 0x416C4D): `ReceiveDamage(Health, 0, C4Warhead=,
/// NULL, 1, 1, NULL)` on the cargo and then on the Carryall.
///
/// RESIDUAL: VERA damages the Carryall alone and lets its death kill the
/// cargo, which the departure put back in the hold (KillPassengers), so
/// the cargo dies without its own receiver: no kill credit to nobody, no
/// death animation or survivors. The damage receiver is not established
/// for a Limbo victim. Trigger: an Ares Carryall dropping its cargo where
/// the cargo cannot stand (a deep-water cell, a building).
fn ares_destroy_refused_carryall(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    aircraft: u64,
    rules: &RuleSet,
) {
    let Some(health) = entities.health(aircraft).map(crate::sim::combat::Health::current) else {
        return;
    };
    let warhead = interner.intern(&rules.bridge_warheads.c4_name);
    call_follow_ups.damage(DamageNote::Object(
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            aircraft,
            health,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        ),
    ));
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "carryall_tests.rs"]
mod tests;
