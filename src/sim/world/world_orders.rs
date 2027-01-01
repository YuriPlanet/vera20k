//! Order helpers for the Simulation: click-order receivers and actions, the
//! engineer and infiltrator building entries and pending building detonation.
//!
//! Dependency rules: same as sim/ (depends on rules/, map/; never render/ui/audio/net).

use crate::sim::world::FrameEffects;

use super::{SimSoundEvent, Simulation};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::carryall::carryall_tote_action;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::ares_tunnel::is_ares_tunnel;
use crate::sim::bomb::BombList;
use crate::sim::building_power::set_building_online;
use crate::sim::c4_plant::infantry_per_cell_sabotage;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat;
use crate::sim::control_authority::{CommandCapability, ControlScope};
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ErrandEffectMeta;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::scenario_session::{NativePlayerIdentity, ScenarioSession};
use crate::sim::spy_infiltration::infiltrate_building;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::sim_construction::rule_handles;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::world_commands::local_grant_source;
use crate::sim::world::world_spawn::construction_yard_redeploy_core_gate;
use crate::sim::world::world_spawn::entity_object_type;

/// Read-only control queries over the current session and House slots.
/// The admitted seat authorizes orders. Native represented-viewer queries
/// continue to use the original House flags and PlayerPtr. The borrowed
/// world holds its House roster fixed while this projection reads it.
#[derive(Clone)]
pub struct ControlProjection<'a> {
    session: &'a ScenarioSession,
    houses: &'a Houses,
    source: Option<(i8, InternedId)>,
    // A host-authenticated module seat. Never use a local player's grants
    // or PlayerPtr when asking the native query for this house.
    module_house: Option<InternedId>,
}

impl<'a> ControlProjection<'a> {
    /// Use the native viewer queries with this session's own House storage.
    pub fn for_native_view(session: &'a ScenarioSession, houses: &'a Houses) -> Self {
        Self {
            session,
            houses,
            source: None,
            module_house: None,
        }
    }

    fn for_module_house(
        session: &'a ScenarioSession,
        houses: &'a Houses,
        owner: InternedId,
    ) -> Self {
        Self {
            session,
            houses,
            source: None,
            module_house: Some(owner),
        }
    }

    pub fn native_player_on(&self, owner: InternedId, viewer: Option<InternedId>) -> bool {
        match self.session.native_player_identity() {
            NativePlayerIdentity::PlayerPointer => viewer == Some(owner),
            NativePlayerIdentity::HouseFlags => self
                .houses
                .get(&owner)
                .is_some_and(|house| house.is_human() || house.player_control()),
        }
    }

    /// Whether `viewer` is a defeated house (including seated observers after
    /// frame 1), whose entire map is revealed without FogOfWar hiding live
    /// buildings.
    pub fn viewer_is_defeated(&self, viewer: Option<InternedId>) -> bool {
        crate::sim::world::viewer_is_defeated(self.houses, viewer)
    }

    /// Mobile radar contacts obey the same map-wide reveals as the tactical view.
    pub fn requires_local_sight(&self, viewer: InternedId) -> bool {
        self.houses.requires_local_sight(viewer, true)
    }

    pub(super) fn uses_player_pointer(&self) -> bool {
        self.session.native_player_identity() == NativePlayerIdentity::PlayerPointer
    }

    pub fn local_command_house(&self) -> Option<InternedId> {
        if let Some(owner) = self.module_house {
            return Some(owner);
        }
        if self.session.has_custom_control_grants() {
            self.source.map(|(_, house)| house)
        } else {
            self.native_player_pointer()
        }
    }

    fn native_player_pointer(&self) -> Option<InternedId> {
        // HouseClass::IsHumanPlayer reads the saved A83D4C PlayerPtr at 50B716.
        self.session.current_house()
    }

    pub fn native_current_player(&self, owner: InternedId) -> bool {
        if let Some(module_house) = self.module_house {
            return owner == module_house;
        }
        self.native_player_on(owner, self.native_player_pointer())
    }

    pub(super) const fn source(&self) -> Option<(i8, InternedId)> {
        self.source
    }

    fn granted_scope(&self, owner: InternedId) -> Option<ControlScope> {
        if let Some(module_house) = self.module_house {
            return Some(if owner == module_house {
                ControlScope::OwnFull
            } else {
                ControlScope::None
            });
        }
        self.session
            .has_custom_control_grants()
            .then(|| match self.source {
                Some((_, primary)) if primary == owner => ControlScope::OwnFull,
                Some((source, _)) => {
                    self.session
                        .delegated_control_scope(self.houses, source, owner)
                }
                None => ControlScope::None,
            })
    }

    pub(super) fn has_delegated_full_control(&self, owner: InternedId) -> bool {
        self.granted_scope(owner) == Some(ControlScope::FullControl)
    }

    pub(super) fn permits(&self, owner: InternedId, capability: CommandCapability) -> Option<bool> {
        self.granted_scope(owner)
            .map(|scope| scope.permits(capability))
    }

    /// Native object-order queries used IsHumanPlayer in the stock case.
    pub fn can_order(&self, owner: InternedId) -> bool {
        self.permits(owner, CommandCapability::Tactical)
            .unwrap_or_else(|| self.native_current_player(owner))
    }

    /// Orders whose stock producer compares the acting object's exact owner.
    pub fn can_order_from(&self, owner: InternedId, player: InternedId) -> bool {
        self.permits(owner, CommandCapability::Tactical)
            .unwrap_or(owner == player)
    }

    /// Authority for an input feature scoped to the sender's own production queue.
    pub fn can_manage_primary_house(&self, owner: InternedId, player: InternedId) -> bool {
        self.permits(owner, CommandCapability::PrimaryHouse)
            .unwrap_or(owner == player)
    }

    /// Management whose stock producer compares the acting object's exact owner.
    pub fn can_manage_from(&self, owner: InternedId, player: InternedId) -> bool {
        self.permits(owner, CommandCapability::FullControl)
            .unwrap_or(owner == player)
    }

    /// Same native House predicate as the stock SellWall input query.
    pub fn can_manage(&self, owner: InternedId) -> bool {
        self.permits(owner, CommandCapability::FullControl)
            .unwrap_or_else(|| self.native_current_player(owner))
    }

    /// TeamAssign731060, TeamRecall7311C0, TypeSelect 732580/732770 and
    /// Unselect_If_Not_Owned 6DA770 read PlayerControl in mode 0. Other
    /// modes use HouseClass::IsHumanPlayer. Delegated actors use Tactical.
    pub fn can_select(&self, owner: InternedId) -> bool {
        self.permits(owner, CommandCapability::Tactical)
            .unwrap_or_else(|| match self.session.native_player_identity() {
                NativePlayerIdentity::PlayerPointer => self.native_current_player(owner),
                NativePlayerIdentity::HouseFlags => self
                    .houses
                    .get(&owner)
                    .is_some_and(|house| house.player_control()),
            })
    }

    fn can_order_as_native_owner(&self, owner: InternedId, player: InternedId) -> bool {
        self.permits(owner, CommandCapability::Tactical)
            .unwrap_or_else(|| owner == player && self.native_current_player(owner))
    }
}

/// Native capture's consumed-actor result plus synchronous geometry changes
/// that Rust's caller must carry to its derived map refresh.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct VehicleCaptureOutcome {
    pub(crate) consumed: bool,
    pub(crate) bridge_state_changed: bool,
}

/// Interior PerCell519948..519B58 result, before Engineer/hut type checks.
/// The one-cell Undeploy target enters a separate conversion receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InfantryPerCellBuildingAdmission {
    MissionNotAdmitted,
    NoMatchingGroundBuilding,
    UndeployBuilding,
    GroundBuilding(u64),
}

/// The native Engineer object-action arm. Input and cursor consumers share
/// this result rather than independently guessing from relation or health.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineerBuildingAction {
    Capture,
    Damage,
    Repair(bool),
    EnterHospital,
    EnterGrinder,
    /// Ares only: a hostile building above `EngineerCaptureLevel` while
    /// `EngineerDamage` is 0 (`10025220`'s NoEnter, 0x1F).
    NoEnter,
}

/// Unit73FD7C..73FE43's healing-weapon post-processing of an object action.
/// Move is native action2: the barred move cursor still reaches the ordinary
/// object-coordinate Move receiver when the unit can move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitRepairAction {
    Repair,
    Select,
    Move,
}

/// What DetermineAction holds besides the target when it asks a healer's
/// object action: the ForceMove binding (`InputManagerClass::IsKeyPressed`
/// on `0x00A8EBF8`/`0x00A8EBFC`), which only Ares' heal arms read (Ares.dll
/// `1004E5A0`, `1004E2E0`), and the base action's GuardArea (0x1A, Ctrl+Alt)
/// or Move (1, Alt), which the arms' tails keep.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HealArmKeys {
    pub force_move: bool,
    pub guard_area: bool,
    pub moves: bool,
}

/// `InfantryClass::What_Action_OnObject`'s healer arm over another object
/// ([`Simulation::infantry_heal_action`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfantryHealAction {
    /// AttackSupport (0x3B, `0x0051E797`) over an object of a house the
    /// healer is not allied with. Infantry ClickedAction (`0x0051F190`) hands
    /// it to Foot's case 0x3B (`0x004D74E0`), which guards the healer itself;
    /// SetCursorFromAction (`0x004AAE90`) has no case for it, so the cursor is
    /// the arrow.
    AttackSupport,
    /// Heal (0x1B), which Infantry ClickedAction turns into Attack. With Ares
    /// the cursor is InfantryHeal (0x5A) over an Organic or Infantry target
    /// (`organic`), else UnitRepair (0x5B).
    Heal { organic: bool },
    /// Select (7, `0x0051E78B`).
    Select,
}

/// What a class's `What_Action_OnObject` entry rows make of an object the
/// actor might enter: a building or a passenger carrier
/// ([`Simulation::entry_click_action`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryClickAction {
    /// Available ground stops beside the refinery, nearest first.
    FuelDock {
        preferred: (u16, u16),
        alternate: Option<(u16, u16)>,
    },
    /// Action 3.
    Enter,
    /// Action 0xB, at a `Grinding=` building (`+0x16AD`).
    Grind,
    /// Action 0x1F.
    NoEnter,
    /// Action 0x11, a Carryall over a Unit it may lift
    /// (`aircraft::carryall`).
    Tote,
    /// Action 0, which orders nothing: a Carryall's Tote over a Unit still
    /// in its war factory (`0x00417E7D..0x00417EF3`).
    Nothing,
}

/// The base action (`TechnoClass::What_Action_OnObject`) the entry rows
/// test. The input layer decides it; Attack (5), GuardArea (0x1A),
/// ToggleSelect (8) and a Unit's GRepair (0x1D) skip every entry row, and
/// their callers do not ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryBaseAction {
    /// Select: the building rows and the passenger rows.
    Select,
    /// Any other non-attack base action, such as Alt Move.
    Other,
    /// Attack (including force-fire on an armed actor).
    Attack,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct BuildingEntryResult {
    pub(crate) bridge_state_changed: bool,
    pub(crate) return_before_foot: bool,
}

impl Simulation {
    /// InfantryClass::TryThiefVehicleCapture5202F0..5206AA, reached at
    /// InfantryAI51BEC0 (retail gamemd.exe). EC5 Thief, not EC6
    /// VehicleThief, admits this original receiver. There is no mission,
    /// health or target-owner-side gate beyond the caller's live Infantry
    /// and the actor's directional alliance check.
    pub(crate) fn infantry_try_thief_capture(
        &mut self,
        actor_id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<VehicleCaptureOutcome, String> {
        use crate::sim::components::NavTargetRef;
        use crate::sim::movement::ground_pose::object_get_coords;
        use crate::util::native_x87::distance_3d_leptons;
        let Some((actor, actor_status)) = self
            .substrate
            .entities
            .get_with_status(actor_id)
            .filter(|_| self.substrate.entities.is_object_alive(actor_id))
        else {
            return Ok(VehicleCaptureOutcome::default());
        };
        if !actor.category().is_infantry() {
            return Ok(VehicleCaptureOutcome::default());
        }
        // The NavCom is read before the type only to spare an infantryman
        // that is not walking to an object the type lookup; neither test
        // writes (VERA-only order).
        let Some(nav @ NavTargetRef::Object { id: target_id }) = actor.navigation.nav_com() else {
            return Ok(VehicleCaptureOutcome::default());
        };
        if !entity_object_type(&self.interner, actor, rules).is_some_and(|ty| {
            if rules.ares() {
                // Ares 3.0 InfantryClass_UpdateVehicleThief_Check (10049970,
                // hook 0x5202F9): VehicleThief (+EC6) or CanDrive.
                ty.vehicle_thief || ty.driver_rules().can_drive()
            } else {
                ty.thief
            }
        }) {
            return Ok(VehicleCaptureOutcome::default());
        }
        let Some((target, target_status)) = self
            .substrate
            .entities
            .get_with_status(target_id)
            .filter(|_| self.substrate.entities.is_object_alive(target_id))
        else {
            return Ok(VehicleCaptureOutcome::default());
        };
        if !target.category().is_unit()
            || crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(&self.house_alliances),
                &self.interner,
                actor.owner(),
                target.owner(),
            )
        {
            return Ok(VehicleCaptureOutcome::default());
        }
        //520343..52038D: +4C supplies only the target's approach height.
        // A8F240 is the standard 104-lepton height (startup517910..517940).
        let approach = navigation_target_coordinate(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            nav,
            Some(actor_id),
            rules,
        )?;
        let from = object_get_coords(
            actor,
            actor_status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
        );
        let to = object_get_coords(
            target,
            target_status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
        );
        let xyz = |point: crate::sim::components::DriveCoord| [point.x, point.y, point.z];
        let distance = distance_3d_leptons(xyz(from), xyz(to));
        if approach.z.wrapping_sub(from.z).wrapping_abs()
            < crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
            && distance < 128
        {
            if rules.ares() {
                //5203F7 ->100499A0: the shared Ares receiver returns whether
                //this caller must consume the actor (Drive can board it).
                let outcome =
                    self.ares_capture_vehicle(actor_id, target_id, rules, registry, effects)?;
                if outcome.consumed {
                    self.uninit_with_context(
                        actor_id,
                        super::UninitContext::new(rules).with_effects(effects),
                    );
                }
                return Ok(outcome);
            } else {
                //5203F7..52046D: each callback finishes before the next live
                // read. Radio+274 addresses slot zero, not the broadcast walk.
                let mut context = super::UninitContext::new(rules).with_effects(effects);
                self.dispatch_object_tag_event(
                    target_id,
                    1,
                    Some(actor_id),
                    None,
                    context.reborrow(),
                );
                self.transmit_object_message_to_contact(
                    target_id,
                    crate::sim::radio::RadioMessage::Break,
                    rules,
                );
                self.detach_all(target_id, false, context.reborrow());
                self.trigger_runtime
                    .transfer_object_tag(actor_id, target_id);
                if let Some(owner) = self
                    .substrate
                    .entities
                    .get(actor_id)
                    .map(|actor| actor.owner())
                {
                    self.change_owner_with_rules(
                        target_id,
                        owner,
                        rules,
                        registry,
                        context.effects(),
                    );
                }
                let captor_type = self
                    .substrate
                    .entities
                    .get(actor_id)
                    .and_then(|actor| entity_object_type(&self.interner, actor, rules))
                    .and_then(|ty| {
                        rules.type_array_index(
                            crate::rules::object_type::ObjectCategory::Infantry,
                            &ty.id,
                        )
                    });
                if let Some(index) = captor_type
                    && let Some(target) = self.substrate.entities.get_mut_if_object_alive(target_id)
                {
                    target.seldom.capture_infantry_type_index.record(index);
                }
                // Wasm module `ThievedBy` (stock 3) on the stolen vehicle,
                // the thief as `other`, before the thief leaves.
                if let Some(event) = ModuleEvent::infiltration(3, target_id, actor_id) {
                    self.raise_module_event(rules, context.effects(), event);
                }
                self.uninit_with_context(actor_id, context);
                return Ok(VehicleCaptureOutcome {
                    consumed: true,
                    bridge_state_changed: false,
                });
            }
        }

        //52047D..52069B: compare the locomotor's FINAL destination, not
        // its paid step/head. Near targets retain it within 128 leptons;
        // distant ones retain it in the target's approach cell.
        let destination = crate::sim::movement::motion_query::destination(actor)
            .ok_or_else(|| format!("Thief {actor_id} has no active locomotor destination"))?;
        let null = crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 };
        let reissue = if destination == null {
            true
        } else if distance < 512 {
            distance_3d_leptons(xyz(to), xyz(destination)) > 128
        } else {
            let cell = |coord: crate::sim::components::DriveCoord| {
                (
                    crate::util::lepton::lepton_to_cell_packed(coord.x),
                    crate::util::lepton::lepton_to_cell_packed(coord.y),
                )
            };
            cell(destination) != cell(approach)
        };
        if reissue {
            self.assign_destination_represented(actor_id, Some(nav), rules, effects)
                .map_err(|error| format!("Thief {actor_id} destination: {error}"))?;
        }
        Ok(VehicleCaptureOutcome::default())
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "bridge_engineer_admission_tests.rs"]
mod bridge_engineer_admission_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "building_control_tests.rs"]
mod building_control_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "multi_engineer_tests.rs"]
mod multi_engineer_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "passenger_entry_tests.rs"]
mod passenger_entry_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "transport_passengers_tests.rs"]
mod transport_passengers_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "self_deploy_site_tests.rs"]
mod self_deploy_site_tests;

/// The infiltration arms' type test (`0x0051EE4E..0x0051EEE7`,
/// `0x0051B2BD..0x0051B330`): an `Infiltrate=` infantryman (`+0xEBE`) may
/// enter a `Spyable=` building (`+0x1576`) if it is an `Agent=` one
/// (`+0xEC4`), else a `Capturable=` one (`+0x1572`). Ares replaces it with
/// `Simulation::infiltrate_action`.
fn infiltrator_admits(
    infantry: &crate::rules::object_type::ObjectType,
    building: &crate::rules::object_type::ObjectType,
) -> bool {
    infantry.infiltrate
        && if infantry.agent {
            building.spyable
        } else {
            building.capturable
        }
}

/// What an infantryman does entering a building with Ares
/// (`InfantryExt::GetInfiltrateAction @ 100252D0`'s answers 0..4; names
/// inferred). [`Simulation::infiltrate_action`] decides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfiltrateAction {
    None,
    Spy,
    Sabotage,
    Capture,
    C4,
}

/// The damage an Engineer deals entering a hostile building with the
/// MultiEngineer option (`0x00519DB6..0x00519E7D`), or `None` when the
/// building is at or below `ConditionRed=` and is captured instead.
///
/// With Strength `S`, Health `H` and ConditionRed `R`, all in PC53/chop x87:
/// `a = ftol(S * R * 0.5)`, `c = S * ((1 - R * 0.5) * 0.5)` and the damage is
/// `ftol(c)` when `c` compares below `H - a` (or unordered), else `H - a`.
/// It never takes the building below `S * R * 0.5`.
fn multi_engineer_damage(health: combat::Health, strength: i32, condition_red: f64) -> Option<i32> {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
    //519DB8..519DCE: HealthRatio5F5C60 above Rules+1708; TEST AH,41.
    if health.compare_ratio(strength, condition_red) != MaskedX87Ordering::Greater {
        return None;
    }
    let constant = |value: f64| X87::load_f64(NativeF64Bits::from_bits(value.to_bits()));
    // 0x007E1738 and 0x007E1718.
    let (half, one) = (constant(0.5), constant(1.0));
    let red = constant(condition_red);
    let strength = X87::load_i32(strength);
    //519DDE..519E0C: Health less the red line's half, stored as a double.
    let floor = X87::ftol_i32_low_masked(X87::mul(X87::mul(strength, red), half));
    let remaining = health.current().wrapping_sub(floor);
    //519E1C..519E3A and again 519E57..519E75.
    let share = X87::mul(strength, X87::mul(X87::sub(one, X87::mul(red, half)), half));
    Some(match X87::compare(share, X87::load_i32(remaining)) {
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered => X87::ftol_i32_low_masked(share),
        MaskedX87Ordering::Equal | MaskedX87Ordering::Greater => remaining,
    })
}

impl Simulation {
    /// The selected objects whose ClickedAction can still send a click
    /// order, in selection order. `ClickedAction_Object` and `_Cell` refuse a
    /// berserk object (`+0x298`) before anything else: Foot
    /// `0x004D74EC`/`0x004D7D58`, Infantry `0x0051F1D8`/`0x0051F28F` and Unit
    /// `0x007388EB`/`0x0073893D`. Aircraft's own arms
    /// (`0x00417BD0`: actions 3, 4 and 17) never see one, because a berserk
    /// aircraft's What_Action answers 0 (`0x00417CC0` -> `0x006FFEC9`, cell
    /// `0x00417F80`). Producer-side, like `unit_repair_action`: an event sent
    /// before the object went berserk still executes.
    ///
    /// An object being warped out (vt+0x1D4) is not refused here: neither
    /// the selection loop (`0x004AE829..0x004AE844`), Unit `0x00738890`,
    /// Foot `0x004D74E0`, ClickedMission (`0x006FFBE0`) nor the MEGAMISSION
    /// arm of Event::Execute (`0x004C71F6..0x004C74BA`) reads it. Its own
    /// What_Action decides what it sends (Techno's warp arm, `0x006FFF03`,
    /// though Unit's healer arm `0x0073FD7C` still answers Repair). The event
    /// queues the mission and sets the target, which the next frozen AI frame
    /// drops (`Simulation::temporal_ai_prologue`); the queued mission waits.
    ///
    /// With `ares` a Deactivated (`+0x1C8`) object is refused as well: Foot
    /// ClickedAction_Object and _Cell (hooks `0x004D74EC`, `0x004D7D58`;
    /// Ares.dll `1004CBC0`, `1004CBA0`), Building Active_Click_With_Cell
    /// (`0x004436F7`, `1004CB30`) and Building ClickedAction_Object's
    /// Deactivated arm (`0x00443414`, `10016F60`), which consumes the click.
    /// The one action they let through, Detonate, is sent by the self-click
    /// producer, which reads the whole selection.
    /// `ares` is [`RuleSet::ares`](crate::rules::ruleset::RuleSet::ares).
    pub fn click_order_receivers(&self, selection: &[u64], ares: bool) -> Vec<u64> {
        click_order_receivers(&self.substrate.entities, selection, ares)
    }
}

/// The selected objects whose ClickedAction can still send a click
/// order, in selection order. `ClickedAction_Object` and `_Cell` refuse a
/// berserk object (`+0x298`) before anything else: Foot
/// `0x004D74EC`/`0x004D7D58`, Infantry `0x0051F1D8`/`0x0051F28F` and Unit
/// `0x007388EB`/`0x0073893D`. Aircraft's own arms
/// (`0x00417BD0`: actions 3, 4 and 17) never see one, because a berserk
/// aircraft's What_Action answers 0 (`0x00417CC0` -> `0x006FFEC9`, cell
/// `0x00417F80`). Producer-side, like `unit_repair_action`: an event sent
/// before the object went berserk still executes.
///
/// An object being warped out (vt+0x1D4) is not refused here: neither
/// the selection loop (`0x004AE829..0x004AE844`), Unit `0x00738890`,
/// Foot `0x004D74E0`, ClickedMission (`0x006FFBE0`) nor the MEGAMISSION
/// arm of Event::Execute (`0x004C71F6..0x004C74BA`) reads it. Its own
/// What_Action decides what it sends (Techno's warp arm, `0x006FFF03`,
/// though Unit's healer arm `0x0073FD7C` still answers Repair). The event
/// queues the mission and sets the target, which the next frozen AI frame
/// drops (`Simulation::temporal_ai_prologue`); the queued mission waits.
///
/// With `ares` a Deactivated (`+0x1C8`) object is refused as well: Foot
/// ClickedAction_Object and _Cell (hooks `0x004D74EC`, `0x004D7D58`;
/// Ares.dll `1004CBC0`, `1004CBA0`), Building Active_Click_With_Cell
/// (`0x004436F7`, `1004CB30`) and Building ClickedAction_Object's
/// Deactivated arm (`0x00443414`, `10016F60`), which consumes the click.
/// The one action they let through, Detonate, is sent by the self-click
/// producer, which reads the whole selection.
/// `ares` is [`RuleSet::ares`](crate::rules::ruleset::RuleSet::ares).
pub fn click_order_receivers(entities: &EntityStore, selection: &[u64], ares: bool) -> Vec<u64> {
    selection
        .iter()
        .copied()
        .filter(|&id| {
            !entities.get_with_status(id).is_some_and(|(_, status)| {
                entities.berserk_is_active(id) || (ares && status.is_offline())
            })
        })
        .collect()
}

impl Simulation {
    /// UnitClass::What_Action_OnObject73FD7C..73FE43, after the base self/
    /// Shift action. Reproducible original control/weapon/health/display
    /// and ClickedAction witnesses: spatial_oracle/bunker_attack_action.json
    /// repair_rows (Steam gamemd). This is producer-side admission;
    /// a delivered Attack event must not repeat it after cargo/health changes.
    ///
    /// With `ares`, hook `0x0073FDBD` (UnitClass_GetActionOnObject_Heal,
    /// Ares.dll `1004E5A0`) replaces the arm from its vehicle test to
    /// `0x0073FE43` ([`Self::ares_unit_heal_arm`]).
    pub fn unit_repair_action(
        &self,
        actor_id: u64,
        target_id: u64,
        issuing_house: InternedId,
        keys: HealArmKeys,
        rules: &RuleSet,
    ) -> Option<UnitRepairAction> {
        unit_repair_action(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.bombs,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            actor_id,
            target_id,
            issuing_house,
            keys,
            rules,
        )
    }
}

/// UnitClass::What_Action_OnObject73FD7C..73FE43, after the base self/
/// Shift action. Reproducible original control/weapon/health/display
/// and ClickedAction witnesses: spatial_oracle/bunker_attack_action.json
/// repair_rows (Steam gamemd). This is producer-side admission;
/// a delivered Attack event must not repeat it after cargo/health changes.
///
/// With `ares`, hook `0x0073FDBD` (UnitClass_GetActionOnObject_Heal,
/// Ares.dll `1004E5A0`) replaces the arm from its vehicle test to
/// `0x0073FE43` ([`Self::ares_unit_heal_arm`]).
pub fn unit_repair_action(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    actor_id: u64,
    target_id: u64,
    issuing_house: InternedId,
    keys: HealArmKeys,
    rules: &RuleSet,
) -> Option<UnitRepairAction> {
    unit_repair_action_with(
        occupancy,
        entities,
        interner,
        terrain_objects,
        alliances,
        houses,
        bombs,
        terrain,
        overlays,
        session.binary_frame(),
        &control_projection(session, houses),
        actor_id,
        target_id,
        issuing_house,
        keys,
        rules,
    )
}

impl Simulation {
    pub fn unit_repair_action_with(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        issuing_house: InternedId,
        keys: HealArmKeys,
        rules: &RuleSet,
    ) -> Option<UnitRepairAction> {
        unit_repair_action_with(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            &self.houses,
            &self.bombs,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            self.session.binary_frame(),
            control,
            actor_id,
            target_id,
            issuing_house,
            keys,
            rules,
        )
    }
}

pub fn unit_repair_action_with(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    issuing_house: InternedId,
    keys: HealArmKeys,
    rules: &RuleSet,
) -> Option<UnitRepairAction> {
    let actor = entities.get_if_object_alive(actor_id)?;
    let actor_type = interner.object_type(actor.type_ref(), rules)?;
    if !actor.category().is_unit()
        || !control.can_order_as_native_owner(actor.owner(), issuing_house)
        || combat::combat_weapon::weapon_damage_value(actor, actor_type, entities, rules, interner)
            >= 0
    {
        return None;
    }
    let (target, target_core) = entities.get_with_core(target_id)?;
    let target_type = interner.object_type(target.type_ref(), rules)?;
    if !alliances.is_allied(interner, actor.owner(), target.owner()) {
        return Some(UnitRepairAction::Move);
    }
    let cells = terrain.map(NativeCellQuery::isolated);
    let heal_warhead = heal_warhead_against(
        entities,
        interner,
        terrain_objects,
        alliances,
        houses,
        bombs,
        cells.as_ref(),
        overlays,
        binary_frame,
        actor_id,
        target_id,
        rules,
    );
    let damaged = !target_core.health().is_full(target_type.strength)
        || crate::sim::shield::shield_blocks_healing_target(rules, target, heal_warhead);
    if rules.ares() {
        return ares_unit_heal_arm(
            occupancy,
            entities,
            interner,
            terrain,
            actor_id,
            target_id,
            keys,
            rules,
            damaged,
            heal_warhead,
        );
    }
    vanilla_unit_heal_arm(
        occupancy,
        interner,
        cells.as_ref(),
        actor_id,
        target_id,
        target,
        target_core,
        target_type,
        rules,
        damaged,
    )
}

/// The stock arm from the target's vehicle test (`0x0073FDBD..0x0073FE43`).
fn vanilla_unit_heal_arm(
    occupancy: &OccupancyGrid,
    interner: &StringInterner,
    cells: Option<&NativeCellQuery<'_>>,
    actor_id: u64,
    target_id: u64,
    target: &crate::sim::game_entity::GameEntity,
    target_core: crate::sim::entity_store::HotCore,
    target_type: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
    damaged: bool,
) -> Option<UnitRepairAction> {
    let target_status = target_core.status();
    // The target's vt+80 (`0x0073FDBD`); every GameEntity is a Techno
    // (vt+7C).
    let vehicle = crate::sim::combat::vehicle_like(
        target.category(),
        target_type.non_vehicle,
        target_type.is_1x1_with_undeploy(),
        || {
            if let Some(cells) = cells {
                crate::sim::movement::air_movement::is_low_flying_in_query(
                    target,
                    target_status,
                    cells,
                    Some((rules, interner)),
                )
            } else {
                crate::sim::movement::air_movement::is_low_flying(
                    target,
                    target_status,
                    None,
                    Some((rules, interner)),
                )
            }
        },
    );
    // A sinking vehicle can remain selectable after the repair cutoff.
    if !vehicle
        || target_id == actor_id
        || !crate::sim::movement::air_movement::above_manual_target_cutoff(
            target,
            target_status.on_bridge(),
            cells,
        )
    {
        //73FE2F..73FE43 preserves the base action for a Building.
        return (!target.category().is_structure()).then_some(UnitRepairAction::Select);
    }
    //73FDE1..73FE06: a grounded aircraft on a building is excluded.
    if aircraft_rests_on_building(occupancy, cells.map(NativeCellQuery::terrain), target) {
        return None;
    }
    // Rules+16F8 is the fixed 1.0 threshold, not an INI condition key.
    damaged.then_some(UnitRepairAction::Repair)
}

/// `0x0073FDE1..0x0073FE06`: an Aircraft (WhatAmI 2) whose GetCoords
/// cell holds a building.
fn aircraft_rests_on_building(
    occupancy: &OccupancyGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: &crate::sim::game_entity::GameEntity,
) -> bool {
    if !target.category().is_aircraft() {
        return false;
    }
    let coord = crate::sim::movement::ground_pose::position_world_coord(&target.position);
    let cell = resolved_terrain.and_then(|terrain| {
        let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
        match cells.lookup_world(coord.x, coord.y) {
            crate::map::cell_index::NativeCellIdentity::Real(index) => {
                let cell = &terrain.cells()[index];
                Some((cell.rx, cell.ry))
            }
            crate::map::cell_index::NativeCellIdentity::Dummy => None,
        }
    });
    cell.is_some_and(|(rx, ry)| {
        occupancy
            .first_building_on_layer(rx, ry, MovementLayer::Ground)
            .is_some()
    })
}

/// The warhead of the weapon the healer would pick against `target_id`
/// (SelectWeapon, GetWeapon), used by both the Phobos shield-target heal
/// checks and Ares' heal arms (`1004E5A0`, `1004E2E0`), whose Verses for the
/// target's armor must be above 0.
fn heal_warhead_against<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    cells: Option<&NativeCellQuery<'_>>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    actor_id: u64,
    target_id: u64,
    rules: &'a RuleSet,
) -> Option<&'a crate::rules::warhead_type::WarheadType> {
    let (Some((actor_slot, actor)), Some(target)) = (
        entities
            .get_in_hot_slot(actor_id)
            .filter(|_| entities.is_object_alive(actor_id)),
        entities.get_if_object_alive(target_id),
    ) else {
        return None;
    };
    let (Some(actor_type), Some(_target_type)) = (
        interner.object_type(actor.type_ref(), rules),
        interner.object_type(target.type_ref(), rules),
    ) else {
        return None;
    };
    let world = combat::phobos_multiweapon::WeaponSelectionWorld {
        houses,
        bombs,
        occupancy: None,
    };
    combat::phobos_multiweapon::select_weapon_index_against_in_query_with_world(
        rules,
        actor,
        actor_type,
        &combat::combat_weapon::attacker_facts_with_gattling_stage(
            actor,
            entities.mission_at(actor_slot),
            actor_type,
            entities.gattling_at(actor_slot).stage(),
        ),
        Some(&combat::TargetKind::Entity(target_id)),
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells,
        Some(alliances),
        Some(&world),
    )
    .and_then(|index| {
        combat::combat_weapon::get_weapon(actor, actor_type, index, entities, rules, interner)
    })
    .and_then(|weapon| rules.weapon_warhead(weapon))
}

/// Ares' heal arms require the selected warhead's Verses against the target's
/// armor to be above 0.
fn heal_verses_positive(
    target_type: &crate::rules::object_type::ObjectType,
    warhead: Option<&crate::rules::warhead_type::WarheadType>,
) -> bool {
    warhead.is_some_and(|warhead| {
        f64::from_bits(
            warhead
                .interaction(target_type.armor_id())
                .multiplier()
                .bits(),
        ) > 0.0
    })
}

/// Ares `UnitClass_GetActionOnObject_Heal @ 1004E5A0` (hook
/// `0x0073FDBD`, after the stock ally test), resuming at `0x0073FE48`,
/// `0x0073FE3B` (Select) or `0x0073FE08` (GRepair 0x1D with the
/// UnitRepair or InfantryHeal cursor, which the cursor owner sets). A
/// GuardArea base action keeps its own path; the unit itself, a held
/// ForceMove key, a target at full health (`GetHealthPercentage` against
/// Rules+16F8, 1.0), a grounded aircraft on a building and a warhead
/// whose Verses for the target's armor is not above 0 answer Select. Any
/// other damaged ally is repaired, building or not.
fn ares_unit_heal_arm(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    actor_id: u64,
    target_id: u64,
    keys: HealArmKeys,
    rules: &RuleSet,
    damaged: bool,
    heal_warhead: Option<&crate::rules::warhead_type::WarheadType>,
) -> Option<UnitRepairAction> {
    if keys.guard_area {
        return None;
    }
    let select = Some(UnitRepairAction::Select);
    if target_id == actor_id || keys.force_move {
        return select;
    }
    let (target, _target_core) = entities.get_with_core(target_id)?;
    let target_type = interner.object_type(target.type_ref(), rules)?;
    if !damaged
        || aircraft_rests_on_building(occupancy, terrain, target)
        || !heal_verses_positive(target_type, heal_warhead)
    {
        return select;
    }
    Some(UnitRepairAction::Repair)
}

impl Simulation {
    /// `InfantryClass::What_Action_OnObject`'s healer arm
    /// (`0x0051E6D8..0x0051E78B`) for a human player's Infantryman whose
    /// `GetWeaponDamageValue(-1)` (`0x006F3970`) is negative, over an object
    /// other than itself, a Techno or a Terrain object. The class's earlier
    /// rows answer first (`context_order::healer_object_action`).
    ///
    /// An object of a house it is not allied with (`0x004F9A90`, which
    /// refuses a Terrain object's null House) answers AttackSupport
    /// (`0x0051E797`). Over an ally the stock arm heals a damaged
    /// Infantryman (`GetHealthPercentage` below Rules+16F8, the fixed 1.0;
    /// `0x0051E710..0x0051E73C`); with Ares, `1004E2E0` (hook `0x0051E710`)
    /// heals any damaged Techno, unless a ForceMove key is held, whose
    /// selected weapon's Verses is above 0 for its armor (`0x0051E739`), and
    /// sends a `Grinding=` building to the later rows (`0x0051E7A6`). The
    /// tail (`0x0051E757..0x0051E78B`) sends a Techno whose type has
    /// `Passengers=` to the later rows too, keeps a GuardArea or Move base
    /// action (`0x0051F17E`) and answers Select otherwise. None is the later
    /// rows or the kept base action. The infantryman itself takes the self
    /// arm at `0x0051E748` ([`Self::infantry_healer_guards_itself`]).
    pub fn infantry_heal_action(
        &self,
        actor_id: u64,
        target_id: u64,
        issuing_house: InternedId,
        keys: HealArmKeys,
        rules: &RuleSet,
    ) -> Option<InfantryHealAction> {
        infantry_heal_action(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.bombs,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            actor_id,
            target_id,
            issuing_house,
            keys,
            rules,
        )
    }
}

/// `InfantryClass::What_Action_OnObject`'s healer arm
/// (`0x0051E6D8..0x0051E78B`) for a human player's Infantryman whose
/// `GetWeaponDamageValue(-1)` (`0x006F3970`) is negative, over an object
/// other than itself, a Techno or a Terrain object. The class's earlier
/// rows answer first (`context_order::healer_object_action`).
///
/// An object of a house it is not allied with (`0x004F9A90`, which
/// refuses a Terrain object's null House) answers AttackSupport
/// (`0x0051E797`). Over an ally the stock arm heals a damaged
/// Infantryman (`GetHealthPercentage` below Rules+16F8, the fixed 1.0;
/// `0x0051E710..0x0051E73C`); with Ares, `1004E2E0` (hook `0x0051E710`)
/// heals any damaged Techno, unless a ForceMove key is held, whose
/// selected weapon's Verses is above 0 for its armor (`0x0051E739`), and
/// sends a `Grinding=` building to the later rows (`0x0051E7A6`). The
/// tail (`0x0051E757..0x0051E78B`) sends a Techno whose type has
/// `Passengers=` to the later rows too, keeps a GuardArea or Move base
/// action (`0x0051F17E`) and answers Select otherwise. None is the later
/// rows or the kept base action. The infantryman itself takes the self
/// arm at `0x0051E748` ([`Self::infantry_healer_guards_itself`]).
pub fn infantry_heal_action(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    actor_id: u64,
    target_id: u64,
    issuing_house: InternedId,
    keys: HealArmKeys,
    rules: &RuleSet,
) -> Option<InfantryHealAction> {
    infantry_heal_action_with(
        entities,
        interner,
        terrain_objects,
        alliances,
        houses,
        bombs,
        terrain,
        overlays,
        session.binary_frame(),
        &control_projection(session, houses),
        actor_id,
        target_id,
        issuing_house,
        keys,
        rules,
    )
}

impl Simulation {
    pub fn infantry_heal_action_with(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        issuing_house: InternedId,
        keys: HealArmKeys,
        rules: &RuleSet,
    ) -> Option<InfantryHealAction> {
        infantry_heal_action_with(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            &self.houses,
            &self.bombs,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            self.session.binary_frame(),
            control,
            actor_id,
            target_id,
            issuing_house,
            keys,
            rules,
        )
    }
}

pub fn infantry_heal_action_with(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    issuing_house: InternedId,
    keys: HealArmKeys,
    rules: &RuleSet,
) -> Option<InfantryHealAction> {
    let actor = entities.get_if_object_alive(actor_id)?;
    let actor_type = interner.object_type(actor.type_ref(), rules)?;
    if !actor.category().is_infantry()
        || target_id == actor_id
        || !control.can_order_as_native_owner(actor.owner(), issuing_house)
        || combat::combat_weapon::weapon_damage_value(actor, actor_type, entities, rules, interner)
            >= 0
    {
        return None;
    }
    let Some((target, target_core)) = entities.get_with_core(target_id) else {
        return terrain_objects
            .get(target_id)
            .map(|_| InfantryHealAction::AttackSupport);
    };
    let target_type = interner.object_type(target.type_ref(), rules)?;
    if !alliances.is_allied(interner, actor.owner(), target.owner()) {
        return Some(InfantryHealAction::AttackSupport);
    }
    let cells = terrain.map(NativeCellQuery::isolated);
    let heal_warhead = heal_warhead_against(
        entities,
        interner,
        terrain_objects,
        alliances,
        houses,
        bombs,
        cells.as_ref(),
        overlays,
        binary_frame,
        actor_id,
        target_id,
        rules,
    );
    let damaged = !target_core.health().is_full(target_type.strength)
        || crate::sim::shield::shield_blocks_healing_target(rules, target, heal_warhead);
    let infantry = target.category().is_infantry();
    if rules.ares() {
        if damaged && !keys.force_move && heal_verses_positive(target_type, heal_warhead) {
            return Some(InfantryHealAction::Heal {
                organic: target_type.organic || infantry,
            });
        }
        if target.category().is_structure() && target_type.grinding {
            return None;
        }
    } else if infantry && damaged {
        return Some(InfantryHealAction::Heal { organic: true });
    }
    if target_type.passengers != 0 || keys.guard_area || keys.moves {
        return None;
    }
    Some(InfantryHealAction::Select)
}

impl Simulation {
    /// `InfantryClass::What_Action_OnObject`'s healer self arm: a human
    /// player's Infantryman whose `GetWeaponDamageValue(-1)` is negative
    /// (`0x0051E6D8..0x0051E6F6`) answers GuardArea (0x1A, `0x0051E748`) over
    /// itself, which its own house's ally test (`0x004F9A90`) admits. Foot's
    /// What_Action has answered before it, so the arm replaces a self,
    /// Detonate or key answer; only Shift's ToggleSelect (`0x0051E453`) and
    /// the Engineer prefixes return first. Ares' heal hook
    /// (`0x0051E710`, Ares.dll `1004E2E0`) jumps to the same return for the
    /// infantryman itself, and `NoSelfGuardArea=yes` (hook `0x0051E748`,
    /// `10049710`) skips it to the rows after the heal arm (`0x0051E7A6`).
    /// No retail infantryman heals, so only a mod's healers reach it.
    pub fn infantry_healer_guards_itself(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        rules: &RuleSet,
    ) -> bool {
        infantry_healer_guards_itself(
            &self.substrate.entities,
            &self.interner,
            control,
            actor_id,
            rules,
        )
    }
}

/// `InfantryClass::What_Action_OnObject`'s healer self arm: a human
/// player's Infantryman whose `GetWeaponDamageValue(-1)` is negative
/// (`0x0051E6D8..0x0051E6F6`) answers GuardArea (0x1A, `0x0051E748`) over
/// itself, which its own house's ally test (`0x004F9A90`) admits. Foot's
/// What_Action has answered before it, so the arm replaces a self,
/// Detonate or key answer; only Shift's ToggleSelect (`0x0051E453`) and
/// the Engineer prefixes return first. Ares' heal hook
/// (`0x0051E710`, Ares.dll `1004E2E0`) jumps to the same return for the
/// infantryman itself, and `NoSelfGuardArea=yes` (hook `0x0051E748`,
/// `10049710`) skips it to the rows after the heal arm (`0x0051E7A6`).
/// No retail infantryman heals, so only a mod's healers reach it.
pub fn infantry_healer_guards_itself(
    entities: &EntityStore,
    interner: &StringInterner,
    control: &ControlProjection<'_>,
    actor_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(actor) = entities.get_if_object_alive(actor_id) else {
        return false;
    };
    let Some(actor_type) = interner.object_type(actor.type_ref(), rules) else {
        return false;
    };
    actor.category().is_infantry()
        && control.can_order(actor.owner())
        && combat::combat_weapon::weapon_damage_value(actor, actor_type, entities, rules, interner)
            < 0
        && !(rules.ares() && actor_type.techno_combat().no_self_guard_area())
}

impl Simulation {
    /// `UnitClass::What_Action_OnObject`'s building arm
    /// (`0x00740122..0x007401BC`), with the base action Select: a human
    /// player's Unit (House `0x0050B6F0`) over a Building of a house allied
    /// with it (`0x004F9A90`), not being warped out (vt+0x1D4), sends CAN_LOAD
    /// (`0x0074017E`, [`can_load_query`]). Any answer but ROGER leaves Select
    /// (`None`), as a busy, unpowered or selling refinery gives a miner.
    /// Producer-side, like [`Self::unit_repair_action`]. RA2's arm (game.exe
    /// `0x00703E7B..0x00703EC5`) asks the same over any base action, and the
    /// entry click chain runs it so in RA2 mode.
    ///
    /// [`can_load_query`]: crate::sim::radio::receive::can_load_query
    pub fn unit_building_click_action(
        &self,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> Option<EntryClickAction> {
        unit_building_click_action(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            actor_id,
            target_id,
            rules,
        )
    }
}

/// `UnitClass::What_Action_OnObject`'s building arm
/// (`0x00740122..0x007401BC`), with the base action Select: a human
/// player's Unit (House `0x0050B6F0`) over a Building of a house allied
/// with it (`0x004F9A90`), not being warped out (vt+0x1D4), sends CAN_LOAD
/// (`0x0074017E`, [`can_load_query`]). Any answer but ROGER leaves Select
/// (`None`), as a busy, unpowered or selling refinery gives a miner.
/// Producer-side, like [`Self::unit_repair_action`]. RA2's arm (game.exe
/// `0x00703E7B..0x00703EC5`) asks the same over any base action, and the
/// entry click chain runs it so in RA2 mode.
///
/// [`can_load_query`]: crate::sim::radio::receive::can_load_query
pub fn unit_building_click_action(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    unit_building_click_action_with(
        occupancy,
        entities,
        interner,
        alliances,
        ares_tunnels,
        &control_projection(session, houses),
        actor_id,
        target_id,
        rules,
    )
}

fn unit_building_click_action_with(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    ares_tunnels: &AresTunnels,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    let actor = entities.get_if_object_alive(actor_id)?;
    if !entities.is_object_alive(target_id) {
        return None;
    }
    let (target, target_status) = entities.get_with_status(target_id)?;
    if !actor.category().is_unit()
        || !control.can_order(actor.owner())
        || !combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            target.owner(),
            actor.owner(),
        )
        || target_status.is_warped_out()
        || !target.category().is_structure()
    {
        return None;
    }
    let target_obj = interner.object_type(target.type_ref(), rules)?;
    if crate::sim::radio::receive::can_load_query(
        occupancy,
        entities,
        interner,
        alliances,
        ares_tunnels,
        target_id,
        actor_id,
        rules,
    ) != crate::sim::radio::RadioResponse::Roger
    {
        // UnitClass::What_Action hook 0x740134: a `Grinding` target that the
        // receiver refuses answers NoEnter; any other target leaves the base
        // action. Phobos-off keeps the stock Select action instead.
        return (rules.phobos() && target_obj.grinding).then_some(EntryClickAction::NoEnter);
    }
    if interner.object_type(actor.type_ref(), rules)?.movement_zone
        == crate::rules::locomotor_type::MovementZone::Fly
    {
        return Some(EntryClickAction::NoEnter);
    }
    {
        if target_obj.grinding && rules.phobos() {
            let admitted = crate::sim::building_entry::can_grind_techno(
                entities, interner, alliances, target_id, actor_id, rules,
            );
            return Some(if admitted {
                EntryClickAction::Grind
            } else {
                EntryClickAction::NoEnter
            });
        }
        Some(
            if target_obj.grinding || (rules.ra2() && target_obj.cloning) {
                EntryClickAction::Grind
            } else {
                EntryClickAction::Enter
            },
        )
    }
}

/// What a human player's object's class row makes of `target_id`, an
/// object it might enter: Enter (3), Grind (0xB) or NoEnter (0x1F),
/// shown as the Enter and NoEnter cursors (`SetCursorFromAction
/// 0x004AB555`, `0x004AB382`). `None` leaves the base action.
/// - A Unit's building arm (`0x00740122..0x007401BC`,
///   [`Self::unit_building_click_action`]) runs for base action Select
///   and asks CAN_LOAD of any building: a refinery, Service Depot, Tank
///   Bunker or Grinder that admits it. Its NoEnter skips the passenger
///   rung (`0x00740296`); otherwise the rung's answer replaces it. RA2's
///   arm (game.exe `0x00703E7B..0x00703EC5`) has no base-action test, so in
///   RA2 mode it runs for every base action that reaches it: an armed
///   tank, whose base action over an ally's building is 0, enters that
///   ally's Service Depot.
/// - An Infantryman's grinder row (`0x0051F0AF..0x0051F111`) runs before the
///   passenger row for Select: stock answers Grind when the target owner is
///   PlayerPtr (`0x00A83D4C`) and IsStrange (`0x00457620`) is clear, and
///   NoEnter for another owner; a 1x1-with-undeploy target falls through to
///   its passenger row. Phobos' `0x51F0AF` hook instead requires an allied
///   target, no warp and (`Grinding.AllowAllies` or Select), allows the 1x1
///   target, and answers Grind/NoEnter from `CanGrindTechno`. An Engineer's
///   own arm answers before both ([`Self::engineer_building_action`]); its
///   other building rows have their own owners.
/// - The passenger rows: [`Self::passenger_click_action`].
/// - A Carryall's Tote rung ([`Self::carryall_tote_action`]) runs for base
///   action Select over an allied Unit; Aircraft ClickedAction
///   (`0x00417BD0`) sends Tote as Move with the Unit as destination.
///   RESIDUAL: the rung also runs for base action 0, which
///   [`EntryBaseAction`] does not tell apart from the others; an
///   Aircraft over an allied Unit answers Select.
/// - An Aircraft's depot row (`0x00417DF6..0x00417E78`) runs for a human
///   player's (House `0x0050B6F0`) base action Select over a `UnitRepair=`
///   building (`+0x16A9`) and answers NoEnter; Aircraft ClickedAction
///   (`0x00417BD0`) orders nothing for it. Its other rows have their own
///   owners.
///
/// Foot ClickedAction (`0x004D74E0`) turns Enter into mission Enter and
/// Grind into mission Eaten, each with the object as Destination, for a
/// receiver the player may order (vt+0xA0); NoEnter orders nothing.
///
/// RESIDUAL: the Unit's UnitRepair and Bunker rows between the building
/// arm and the rung (`0x007401C1..0x0074027A`) are not represented. With
/// the base action still Select they answer Move for such a building
/// whose CAN_LOAD admits the Unit when it is not in radio contact. They
/// matter only where the building arm's own gates refused. An unallied
/// building or a computer's Unit fails CAN_LOAD's own alliance test
/// (`0x0043C2D0` case 0xF). A warped-out building is offline
/// (`TemporalGoOffline` `0x004521C0` clears +0x660), and CAN_LOAD answers
/// 10 for an offline building before its Bunker and UnitRepair arms; only
/// trigger action 62 (`0x006DE02E`, no warp test) puts it back online
/// mid-warp, and no stock map uses actions 60..62 (production-reader
/// census). DORMANT.
///
/// RESIDUAL (RA2 mode): game.exe's arm answers Enter for every ROGER
/// (`0x00703EC5`). It has no warp test (YR `0x00740160..0x0074016D`) and no
/// Fly NoEnter or Grind answer (YR `0x0074018D..0x007401BC`). A Unit's Grind
/// does not arise with RA2's data, which has no `Grinding=` building, and a
/// `Cloning=` building admits only infantry in RA2 mode. A
/// `MovementZone=Fly` vehicle the building admits (SHAD; HIND is not
/// buildable, and ZEP's `BalloonHover=` fails CAN_LOAD) still answers
/// NoEnter for base action Select. For any other base action that NoEnter
/// is dropped and the base action stands. Base actions Attack (Ctrl) and
/// GuardArea (Ctrl+Alt) reach this building arm in RA2 mode (skipping the
/// passenger row below) so a Unit over a friendly depot, refinery or naval
/// yard that admits it enters instead of firing or guarding.
///
/// RESIDUAL: the depot row first scans the Aircraft type's `Dock=` list
/// (`+0x3E8`) for the building's type; one listed asks for a free radio
/// contact (`0x0065ADF0`), an empty building `+0x118` and CAN_LOAD (0xF)
/// and answers Enter on ROGER. Retail lists only GAAIRC and AMRADR, which
/// are not `UnitRepair=`, so every retail aircraft answers NoEnter here,
/// as this row does for a listed type too. When Ares plays, the whole
/// row takes its own form (hook `0x417E16`, below).
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn entry_click_action(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    actor_id: u64,
    target_id: u64,
    base: EntryBaseAction,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    entry_click_action_with(
        occupancy,
        entities,
        spawn_managers,
        interner,
        session,
        alliances,
        teams,
        houses,
        ares_tunnels,
        &control_projection(session, houses),
        actor_id,
        target_id,
        base,
        rules,
    )
}

impl Simulation {
    /// First standard-module context slice: the ordinary Select entry row for
    /// a live own actor and a live own mobile carrier. None is deliberately
    /// indistinguishable for non-owned, missing or otherwise absent handles.
    /// This is a read-only preview, not a promise of eventual entry.
    pub fn module_entry_context(
        &self,
        owner: InternedId,
        actor: u64,
        target: u64,
        rules: &RuleSet,
    ) -> Option<bool> {
        let house = self.houses.get(&owner)?;
        if house.is_human() || house.player_control() || house.is_defeated() {
            return None;
        }
        let active_owned = |id| {
            self.entities()
                .get_with_status(id)
                .filter(|(entity, status)| entity.owner() == owner && status.is_active())
        };
        active_owned(actor)?;
        active_owned(target)?;
        Some(self.module_mobile_entry_admitted(owner, actor, target, rules))
    }

    /// Revalidate ordinary standard mobile Enter at dispatch. Query is
    /// own-only; execution also admits an actually visible allied carrier
    /// exactly when the same native entry row allows it. This preserves the
    /// ordinary command and save layout rather than creating a new order.
    pub fn module_mobile_entry_admitted(
        &self,
        owner: InternedId,
        actor: u64,
        target: u64,
        rules: &RuleSet,
    ) -> bool {
        let Some(house) = self.houses.get(&owner) else {
            return false;
        };
        if house.is_human() || house.player_control() || house.is_defeated() {
            return false;
        }
        let Some((actor_entity, actor_status)) = self.entities().get_with_status(actor) else {
            return false;
        };
        let Some((target_entity, target_status)) = self.entities().get_with_status(target) else {
            return false;
        };
        if actor == target
            || actor_entity.owner() != owner
            || !actor_status.is_active()
            || !target_status.is_active()
            || !matches!(
                actor_entity.category(),
                EntityCategory::Infantry | EntityCategory::Unit
            )
            || !matches!(
                target_entity.category(),
                EntityCategory::Unit | EntityCategory::Aircraft
            )
            || !self
                .interner
                .object_type(target_entity.type_ref(), rules)
                .is_some_and(|object| object.passengers > 0)
        {
            return false;
        }
        if target_entity.owner() != owner
            && !crate::sim::world::object_seen_by(
                self.interner(),
                self.session(),
                self.houses(),
                self.fog().simulation_sight(owner),
                self.house_alliances(),
                self.resolved_terrain(),
                rules,
                target_entity,
                target_status,
            )
        {
            return false;
        }
        let control = ControlProjection::for_module_house(&self.session, &self.houses, owner);
        self.local_techno_controllable_with(&control, actor, rules)
            && self.entry_click_action_with(&control, actor, target, EntryBaseAction::Select, rules)
                == Some(EntryClickAction::Enter)
    }

    /// Module-authenticated entry click projection for one non-human seat:
    /// same non-human/non-player-control/non-defeated gate and module-house
    /// ControlProjection as `module_mobile_entry_admitted`. Read-only preview;
    /// execution receivers still decide. Used by StandardPlayer own grinder
    /// admission and other own-seat entry queries.
    /// The external adapter must authenticate the seat and apply its
    /// legal observation/authority gate before returning this preview.
    pub fn module_seat_entry_action(
        &self,
        owner: InternedId,
        actor: u64,
        target: u64,
        base: EntryBaseAction,
        rules: &RuleSet,
    ) -> Option<EntryClickAction> {
        let house = self.houses.get(&owner)?;
        if house.is_human() || house.player_control() || house.is_defeated() {
            return None;
        }
        let control = ControlProjection::for_module_house(&self.session, &self.houses, owner);
        self.entry_click_action_with(&control, actor, target, base, rules)
    }

    /// Module-authenticated engineer building action for one non-human seat
    /// (same gate and module-house ControlProjection as module_seat_entry_action).
    /// Read-only admission preview; does not issue Capture or consume an actor.
    /// The external adapter must authenticate the seat and apply its
    /// legal observation/authority gate before returning this preview.
    pub fn module_seat_engineer_building_action(
        &self,
        owner: InternedId,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> Option<EngineerBuildingAction> {
        let house = self.houses.get(&owner)?;
        if house.is_human() || house.player_control() || house.is_defeated() {
            return None;
        }
        let control = ControlProjection::for_module_house(&self.session, &self.houses, owner);
        self.engineer_building_action_with(&control, actor_id, target_id, rules)
    }

    /// Module-authenticated infiltrator building action for one non-human seat.
    /// Read-only admission preview; still requires the real Capture order.
    /// The external adapter must authenticate the seat and apply its
    /// legal observation/authority gate before returning this preview.
    pub fn module_seat_infiltrator_building_action(
        &self,
        owner: InternedId,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> bool {
        let Some(house) = self.houses.get(&owner) else {
            return false;
        };
        if house.is_human() || house.player_control() || house.is_defeated() {
            return false;
        }
        let control = ControlProjection::for_module_house(&self.session, &self.houses, owner);
        self.infiltrator_building_action_with(&control, actor_id, target_id, rules)
    }

    pub fn entry_click_action_with(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        base: EntryBaseAction,
        rules: &RuleSet,
    ) -> Option<EntryClickAction> {
        self.entry_click_action_with_modifiers(
            control,
            actor_id,
            target_id,
            base,
            base == EntryBaseAction::Attack,
            false,
            rules,
        )
    }

    pub fn entry_click_action_with_modifiers(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        base: EntryBaseAction,
        force_fire: bool,
        suppress_mobile_entry: bool,
        rules: &RuleSet,
    ) -> Option<EntryClickAction> {
        if base == EntryBaseAction::Select
            && !force_fire
            && let Some(action) = self.fuel_dock_action(control, actor_id, target_id, rules)
        {
            return Some(action);
        }
        entry_click_action_with_modifiers(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.interner,
            &self.session,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            &self.ares_tunnels,
            control,
            actor_id,
            target_id,
            base,
            force_fire,
            suppress_mobile_entry,
            rules,
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub fn entry_click_action_with(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    base: EntryBaseAction,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    entry_click_action_with_modifiers(
        occupancy,
        entities,
        spawn_managers,
        interner,
        session,
        alliances,
        teams,
        houses,
        ares_tunnels,
        control,
        actor_id,
        target_id,
        base,
        base == EntryBaseAction::Attack,
        false,
        rules,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn entry_click_action_with_modifiers(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    base: EntryBaseAction,
    force_fire: bool,
    suppress_mobile_entry: bool,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    if !entities.is_object_alive(target_id) {
        return None;
    }
    let actor = entities.get_if_object_alive(actor_id)?;
    let (target, target_status) = entities.get_with_status(target_id)?;
    let select = base == EntryBaseAction::Select;
    match actor.category() {
        EntityCategory::Unit => {
            if base == EntryBaseAction::Attack && !rules.ra2() {
                return None;
            }
            // RA2's arm (game.exe `0x00703E7B..0x00703EC5`) has no base-action
            // test: it asks CAN_LOAD over every base action that reaches it
            // (including Attack/Ctrl and GuardArea/Ctrl+Alt), so a Unit over a
            // friendly depot, refinery or naval yard that admits it answers
            // Enter. It never answers NoEnter; YR's Fly NoEnter
            // (`0x0074018D..0x0074019C`) stays on the Select base it had, and
            // any other base action stands.
            let building = if select || rules.ra2() {
                unit_building_click_action_with(
                    occupancy,
                    entities,
                    interner,
                    alliances,
                    ares_tunnels,
                    control,
                    actor_id,
                    target_id,
                    rules,
                )
            } else {
                None
            }
            .filter(|&action| select || action != EntryClickAction::NoEnter);
            if building == Some(EntryClickAction::NoEnter)
                || building == Some(EntryClickAction::Grind)
            {
                // A Grinding target answers Grind (`UnitClass::What_Action_OnObject`
                // hook 0x740134); the passenger row below would otherwise turn a
                // grinder with free passenger capacity into Enter.
                return building;
            }
            if base == EntryBaseAction::Attack {
                // In RA2 mode only the building arm runs for Attack / GuardArea;
                // the passenger row below still skips Attack / GuardArea.
                return building;
            }
            passenger_click_action(
                occupancy,
                entities,
                spawn_managers,
                interner,
                session,
                alliances,
                teams,
                houses,
                ares_tunnels,
                control,
                actor_id,
                target_id,
                rules,
            )
            .or(building)
        }
        EntityCategory::Infantry => {
            let service_action = infantry_hospital_or_armory_action(
                occupancy,
                entities,
                interner,
                alliances,
                ares_tunnels,
                control,
                actor_id,
                target_id,
                force_fire,
                rules,
            );
            // Deployed Deployer infantry evaluates Hospital and Armory checks
            // before the force-move block turns Move into NoMove, so full-HP
            // Hospital and elite Armory still answer NoEnter under Alt while
            // other entry rows fall through to NoMove.
            if suppress_mobile_entry {
                return service_action;
            }
            if service_action.is_some() {
                return service_action;
            }
            if base == EntryBaseAction::Attack {
                return None;
            }
            let target_obj = interner.object_type(target.type_ref(), rules)?;
            let mut action = None;
            if rules.phobos()
                && target.category().is_structure()
                && target_obj.grinding
                && control.can_order(actor.owner())
            {
                if target_status.is_warped_out() {
                    action = Some(EntryClickAction::NoEnter);
                } else if alliances.is_allied(interner, actor.owner(), target.owner())
                    && (target_obj.grinding_allow_allies || select)
                {
                    action = Some(
                        if crate::sim::building_entry::can_grind_techno(
                            entities, interner, alliances, target_id, actor_id, rules,
                        ) {
                            EntryClickAction::Grind
                        } else {
                            EntryClickAction::NoEnter
                        },
                    );
                }
            }
            if action.is_none() {
                action = passenger_click_action(
                    occupancy,
                    entities,
                    spawn_managers,
                    interner,
                    session,
                    alliances,
                    teams,
                    houses,
                    ares_tunnels,
                    control,
                    actor_id,
                    target_id,
                    rules,
                );
            }
            if action.is_none()
                && select
                && target.category().is_structure()
                && !target_status.is_warped_out()
                && (target_obj.grinding || (rules.ra2() && target_obj.cloning))
                && control.can_order(actor.owner())
                && !target_obj.is_1x1_with_undeploy()
            {
                action = Some(if rules.phobos() && target_obj.grinding {
                    if alliances.is_allied(interner, actor.owner(), target.owner())
                        && crate::sim::building_entry::can_grind_techno(
                            entities, interner, alliances, target_id, actor_id, rules,
                        )
                    {
                        EntryClickAction::Grind
                    } else {
                        EntryClickAction::NoEnter
                    }
                } else if actor.owner() == target.owner()
                    && control
                        .local_command_house()
                        .is_some_and(|player| control.can_order_from(target.owner(), player))
                {
                    EntryClickAction::Grind
                } else {
                    EntryClickAction::NoEnter
                });
            }
            action
        }
        EntityCategory::Aircraft => {
            // The Tote rung (`0x00417D06..0x00417D75`) for base Select.
            if select
                && let Some(tote) = carryall_tote_action(
                    occupancy, entities, interner, session, alliances, houses, actor_id, target_id,
                    rules,
                )
            {
                use crate::sim::aircraft::carryall::CarryallTote;
                return match tote {
                    CarryallTote::Tote => Some(EntryClickAction::Tote),
                    CarryallTote::Nothing => Some(EntryClickAction::Nothing),
                    CarryallTote::Kept => None,
                };
            }
            let target_obj = interner.object_type(target.type_ref(), rules)?;
            if !select || !control.can_order(actor.owner()) || !target.category().is_structure() {
                return None;
            }
            // Ares 3.0 AircraftClass_GetActionOnObject_Dock 1004C8B0
            // (hook 0x417E16) drops the `UnitRepair=` gate: a building
            // whose type the aircraft's `Dock=` lists (Type+0x3EC) takes
            // the row's dock arm at 0x417E4B, any other keeps Select
            // (0x417E7D). The arm answers Enter when the building has a
            // free or own contact slot (0x0065ADF0), no first passenger
            // (+0x118, TechnoClass Passengers.FirstPassenger, which
            // BuildingClass::Receive_Radio 0x0043C2D0 also tests) and its
            // CAN_LOAD (vt+0x278(0xF)) is ROGER, else NoEnter.
            let docks = interner
                .object_type(actor.type_ref(), rules)
                .is_some_and(|actor_obj| {
                    actor_obj
                        .dock
                        .iter()
                        .any(|dock| dock.eq_ignore_ascii_case(&target_obj.id))
                });
            let can_dock_now = || {
                if docks
                    && target.seldom.radio_contacts.has_free_or(actor_id)
                    && target.passenger_role().passenger_count() == 0
                    && crate::sim::radio::receive::can_load_query(
                        occupancy,
                        entities,
                        interner,
                        alliances,
                        ares_tunnels,
                        target_id,
                        actor_id,
                        rules,
                    ) == crate::sim::radio::RadioResponse::Roger
                {
                    EntryClickAction::Enter
                } else {
                    EntryClickAction::NoEnter
                }
            };
            if rules.ares()
                || interner
                    .object_type(actor.type_ref(), rules)
                    .is_some_and(|ty| ty.flight_weapons.is_some())
            {
                docks.then(can_dock_now)
            } else {
                target_obj.unit_repair.then(can_dock_now)
            }
        }
        _ => None,
    }
}

/// The passenger rows of `What_Action_OnObject`, an Infantryman's
/// (`0x0051ED10..0x0051EE36`) and a Unit's (`0x0074029F..0x00740378`),
/// for any base action they are asked under ([`EntryBaseAction`]). The
/// target is a Techno whose type has `Passengers=` (`+0x5E0`) above 0, of
/// a house the actor's house is allied with (`0x004F9A90`), neither
/// warped out (vt+0x1D4) nor warping in (vt+0x1D8); the actor is a human
/// player's (`0x0050B6F0`), and for a Unit not the target itself. Then:
/// - an Infantryman must be one the player may order (vt+0xA0). A
///   `BalloonHover=` type (`+0xD6A`) answers NoEnter, as does a Foot
///   target in a team whose TeamType is not `Loadable=` (`+0x5D4`,
///   `+0x24`, `+0xA4`);
/// - a Foot target whose locomotor is moving (Is_Moving, vt+0x10)
///   answers NoEnter;
/// - otherwise the target's CAN_LOAD decides (`vt+0x278(0x0F)`,
///   [`can_load_query`]): ROGER is Enter, NEGATORY NoEnter, any other
///   answer leaves the base action (`None`). On ROGER, a Phobos
///   `NoQueueUpToEnter` building overrides Enter with Grind (Repair).
///
/// Ares refuses a `NoManualEnter` target with the Passengers test. Its
/// Infantry and Unit hooks also admit Ares tunnels; the NoQueueUpToEnter
/// override never applies to Ares tunnels.
///
/// [`can_load_query`]: crate::sim::radio::receive::can_load_query
fn passenger_click_action(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    let actor = entities.get_if_object_alive(actor_id)?;
    if !entities.is_object_alive(target_id) {
        return None;
    }
    let (target, target_status) = entities.get_with_status(target_id)?;
    let infantry = match actor.category() {
        EntityCategory::Infantry => true,
        EntityCategory::Unit => false,
        _ => return None,
    };
    // Ares 3.0 Infantry 100176E0 (hook 0x51ED8E) also lets him enter a
    // `Tunnel=` building, whatever its Passengers= (`sim::ares_tunnel`).
    let ares_tunnel = is_ares_tunnel(entities, interner, target_id, rules);
    let tunnel = infantry && ares_tunnel;
    let target_obj = interner.object_type(target.type_ref(), rules)?;
    if !combat::combat_weapon::is_ally_by_object(
        Some(alliances),
        interner,
        actor.owner(),
        target.owner(),
    ) || !control.can_order(actor.owner())
        || target_status.is_warped_out()
        || target.is_warping_in()
        || (!infantry && actor_id == target_id)
        || (target_obj.passengers <= 0 && !tunnel)
    {
        return None;
    }
    // Ares 3.0 Unit 1004BEA0 (hook 0x74031A) and Infantry 100176E0
    // (hook 0x51ED8E) refuse a `NoManualEnter` transport at the same
    // Passengers test (0x74037A, 0x51EE3B).
    if rules.ares()
        && !tunnel
        && interner
            .object_type(target.type_ref(), rules)?
            .techno_combat()
            .movement()
            .no_manual_enter()
    {
        return None;
    }
    if infantry {
        if !local_techno_controllable_with(
            entities,
            spawn_managers,
            interner,
            session,
            houses,
            control,
            actor_id,
            rules,
        ) {
            return None;
        }
        if interner.object_type(actor.type_ref(), rules)?.balloon_hover {
            return Some(EntryClickAction::NoEnter);
        }
    }
    if !target.category().is_structure()
        && ((infantry && teams.member_team_loadable(target_id) == Some(false))
            || crate::sim::movement::motion_query::is_moving(target) == Some(true))
    {
        return Some(EntryClickAction::NoEnter);
    }
    let response = crate::sim::radio::receive::can_load_query(
        occupancy,
        entities,
        interner,
        alliances,
        ares_tunnels,
        target_id,
        actor_id,
        rules,
    );
    match response {
        crate::sim::radio::RadioResponse::Roger => {
            if rules.phobos()
                && target.category() == EntityCategory::Structure
                && target_obj.passengers > 0
                && target_obj.phobos_no_queue_up_to_enter(rules)
                && !ares_tunnel
            {
                // Phobos hooks 0x51EE36 / 0x740375 run only inside the
                // CAN_LOAD ROGER branch of the native mouse-over handler:
                // a NoQueueUpToEnter building answers Repair there instead
                // of Enter. NEGATORY / no answer keep NoEnter / the stock
                // base action.
                Some(EntryClickAction::Grind)
            } else {
                Some(EntryClickAction::Enter)
            }
        }
        crate::sim::radio::RadioResponse::Negatory => Some(EntryClickAction::NoEnter),
        _ => None,
    }
}

/// Hospital (`Hospital=yes`) and Armory (`Armory=yes`) service-entry cursor
/// checks for infantry targeting an allied structure.
///
/// - Hospital applies when force-fire (Ctrl) is not held: full-health infantry
///   receives `NoEnter`; damaged non-deployed infantry queries radio load
///   admission (`Enter` / `NoEnter`), while a deployed `Deployer=yes` soldier
///   leaves the base action intact.
/// - Armory applies even under force-fire (Ctrl): already-elite infantry
///   receives `NoEnter`; non-elite non-deployed infantry queries radio load
///   admission (`Enter` / `NoEnter`), while a deployed `Deployer=yes` soldier
///   leaves the base action intact.
#[allow(clippy::too_many_arguments)]
fn infantry_hospital_or_armory_action(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    ares_tunnels: &AresTunnels,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    force_fire: bool,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    let (actor, actor_core) = entities.get_with_core(actor_id)?;
    let (target, target_status) = entities.get_with_status(target_id)?;
    if !actor.category().is_infantry()
        || !target.category().is_structure()
        || !control.can_order(actor.owner())
        || target_status.is_warped_out()
        || target.is_warping_in()
        || !combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            actor.owner(),
            target.owner(),
        )
    {
        return None;
    }
    let actor_obj = interner.object_type(actor.type_ref(), rules)?;
    let target_obj = interner.object_type(target.type_ref(), rules)?;
    let deployed_deployer = actor_obj.deployer && actor.infantry_deploy_doing();
    let mut result = None;

    if target_obj.hospital && !force_fire {
        if actor_core.health().current() < actor_obj.strength {
            if !deployed_deployer {
                match crate::sim::radio::receive::can_load_query(
                    occupancy,
                    entities,
                    interner,
                    alliances,
                    ares_tunnels,
                    target_id,
                    actor_id,
                    rules,
                ) {
                    crate::sim::radio::RadioResponse::Roger => {
                        result = Some(EntryClickAction::Enter);
                    }
                    crate::sim::radio::RadioResponse::Negatory => {
                        result = Some(EntryClickAction::NoEnter);
                    }
                    _ => {}
                }
            }
        } else {
            result = Some(EntryClickAction::NoEnter);
        }
    }

    if target_obj.armory() {
        if actor.veterancy.rank() < crate::sim::combat::veterancy::RANK_ELITE_U16 {
            if !deployed_deployer {
                match crate::sim::radio::receive::can_load_query(
                    occupancy,
                    entities,
                    interner,
                    alliances,
                    ares_tunnels,
                    target_id,
                    actor_id,
                    rules,
                ) {
                    crate::sim::radio::RadioResponse::Roger => {
                        result = Some(EntryClickAction::Enter);
                    }
                    crate::sim::radio::RadioResponse::Negatory => {
                        result = Some(EntryClickAction::NoEnter);
                    }
                    _ => {}
                }
            }
        } else {
            result = Some(EntryClickAction::NoEnter);
        }
    }

    result
}

impl Simulation {
    /// The site tests of `UnitClass::What_Action_OnObject`'s self arm
    /// (`0x0073FE95..0x00740115`) that answer NoDeploy (0x1E) for a Unit's
    /// own Self (4) ahead of CanDeploySlashUnload (`0x0073FFEA`):
    /// - A `DeploysInto=` unit: that type's CanPlaceAt (vt+0xA8, no house) at
    ///   the unit's cell, one cell north-west for a foundation wider or deeper
    ///   than 2 (`0x0073FEAD..0x0073FF52`), with the unit lifted for the test
    ///   (Mark(UP) and Mark_All_Occupation_Bits(0), `0x0073FF5C..0x0073FF81`;
    ///   [`crate::sim::build_site::LiftedUnit`]).
    /// - A loaded transport (`Passengers=` above 0) off a bridge (`+0x8C`) and
    ///   in no tank bunker (`+0x2E4`): its first passenger's SpeedType on its
    ///   cell's land below 1% (the float table `0x0089EA40` against 0.01 at
    ///   `0x007E3808`), except on Water (`0x00740078..0x007400BE`), or, for
    ///   a transport whose own SpeedType is not Hover, any height above the
    ///   ground (GetHeight vt+0x1C8, `0x007400C6..0x007400EB`).
    ///
    /// An empty transport answers NoDeploy before these tests (`0x0074003F`);
    /// a simple deployer goes straight to CanDeploySlashUnload (`0x00740013`),
    /// as does a bunkered unit (`0x00740023`, `0x00740107`). The arm's
    /// planning test (`0x0073FEA0`) belongs to the caller, which holds
    /// Planning Mode.
    pub fn unit_self_deploy_site_refused(
        &self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> bool {
        unit_self_deploy_site_refused(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.houses,
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            rules,
            registry,
        )
    }
}

/// The site tests of `UnitClass::What_Action_OnObject`'s self arm
/// (`0x0073FE95..0x00740115`) that answer NoDeploy (0x1E) for a Unit's
/// own Self (4) ahead of CanDeploySlashUnload (`0x0073FFEA`):
/// - A `DeploysInto=` unit: that type's CanPlaceAt (vt+0xA8, no house) at
///   the unit's cell, one cell north-west for a foundation wider or deeper
///   than 2 (`0x0073FEAD..0x0073FF52`), with the unit lifted for the test
///   (Mark(UP) and Mark_All_Occupation_Bits(0), `0x0073FF5C..0x0073FF81`;
///   [`crate::sim::build_site::LiftedUnit`]).
/// - A loaded transport (`Passengers=` above 0) off a bridge (`+0x8C`) and
///   in no tank bunker (`+0x2E4`): its first passenger's SpeedType on its
///   cell's land below 1% (the float table `0x0089EA40` against 0.01 at
///   `0x007E3808`), except on Water (`0x00740078..0x007400BE`), or, for
///   a transport whose own SpeedType is not Hover, any height above the
///   ground (GetHeight vt+0x1C8, `0x007400C6..0x007400EB`).
///
/// An empty transport answers NoDeploy before these tests (`0x0074003F`);
/// a simple deployer goes straight to CanDeploySlashUnload (`0x00740013`),
/// as does a bunkered unit (`0x00740023`, `0x00740107`). The arm's
/// planning test (`0x0073FEA0`) belongs to the caller, which holds
/// Planning Mode.
pub fn unit_self_deploy_site_refused(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> bool {
    use crate::rules::locomotor_type::SpeedType;
    let Some((entity, status)) = substrate
        .entities
        .get_with_status(id)
        .filter(|(entity, _)| {
            entity.category().is_unit() && substrate.entities.is_object_alive(id)
        })
    else {
        return false;
    };
    let cells = resolved_terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    if let Some(yard) = crate::sim::mcv_deploy::deploys_into(interner, entity, rules) {
        let origin = super::world_spawn::deploy_origin_from_unit_cell(
            entity.position.rx(),
            entity.position.ry(),
            &yard.foundation,
        );
        return !crate::sim::build_site::can_place_building_at(
            playfield_bounds,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            houses,
            resolved_terrain,
            overlays,
            rules,
            registry,
            yard,
            origin,
            None,
            cells.as_ref(),
            Some(&crate::sim::build_site::LiftedUnit::read(
                substrate,
                path_grid,
                resolved_terrain,
                id,
            )),
        );
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if object.is_simple_deployer
        || object.passengers <= 0
        || entity.bunker.link().installed_in().is_some()
        || status.on_bridge()
    {
        return false;
    }
    let Some(first) = entity
        .passenger_role()
        .cargo()
        .and_then(|cargo| cargo.passengers().first())
        .and_then(|&first| substrate.entities.get_if_object_alive(first))
    else {
        return false;
    };
    let stranded = cells
        .as_ref()
        .zip(interner.object_type(first.type_ref(), rules))
        .is_some_and(|(cells, passenger)| {
            let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            let land = cells.land_type(cells.lookup_world(coord.x, coord.y));
            land != i32::from(crate::rules::terrain_rules::LandType::Water.as_index())
                && u8::try_from(land)
                    .ok()
                    .and_then(|land| rules.terrain_rules.semantics_for_land_type(land))
                    .is_some_and(|row| {
                        // UnitWhatAction7400A1..7400BE: first passenger,
                        // strictly below the native double1% threshold.
                        row.cost_for_speed_type(passenger.speed_type)
                            .is_some_and(|cost| {
                                matches!(
                                    crate::rules::terrain_rules::compare_speed_to_one_percent(cost),
                                    crate::util::native_x87::MaskedX87Ordering::Less
                                        | crate::util::native_x87::MaskedX87Ordering::Unordered
                                )
                            })
                    })
        });
    stranded
        || (object.speed_type != SpeedType::Hover
            && crate::sim::movement::air_movement::queried_flight_height(
                entity,
                status.on_bridge(),
                cells.as_ref(),
            ) != 0)
}

impl Simulation {
    pub fn control_projection(&self) -> ControlProjection<'_> {
        control_projection(&self.session, &self.houses)
    }
}

pub fn control_projection<'w>(
    session: &'w ScenarioSession,
    houses: &'w Houses,
) -> ControlProjection<'w> {
    let source = session
        .has_custom_control_grants()
        .then(|| local_grant_source(session, houses))
        .flatten();
    ControlProjection {
        session,
        houses,
        source,
        module_house: None,
    }
}

impl Simulation {
    pub fn house_is_human_player(&self, owner: InternedId) -> bool {
        house_is_human_player(&self.session, &self.houses, owner)
    }
}

pub fn house_is_human_player(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
) -> bool {
    crate::sim::world::Simulation::is_human_player(session, houses, owner)
}

impl Simulation {
    /// HouseClass::IsHumanPlayer @ 0x0050B6F0 over the saved native inputs,
    /// for callers that hold the object store mutably.
    pub(crate) fn is_human_player(
        session: &ScenarioSession,
        houses: &Houses,
        owner: InternedId,
    ) -> bool {
        ControlProjection::for_native_view(session, houses).native_current_player(owner)
    }
}

impl Simulation {
    /// gamemd.exe TeamAssign731060/TeamClear7310D0: owner admission precedes
    /// both stores. Selected eligible objects take the requested raw group;
    /// other eligible objects in that group return to -1. No life/limbo gate.
    /// Shared by the committed command and its pending input projection.
    pub(super) fn assigned_control_group(
        control: &ControlProjection<'_>,
        entity: &crate::sim::game_entity::GameEntity,
        current: i32,
        group: i32,
        selected: &std::collections::HashSet<u64>,
    ) -> i32 {
        if !(0..10).contains(&group) || !control.can_select(entity.owner()) {
            current
        } else if selected.contains(&entity.stable_id()) {
            group
        } else if current == group {
            -1
        } else {
            current
        }
    }
}

pub(super) fn assign_control_group(
    entities: &mut EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    group: i32,
    selected: &[u64],
) -> bool {
    if !(0..10).contains(&group) {
        return false;
    }
    let selected = selected.iter().copied().collect();
    let control = control_projection(session, houses);
    // VERA network adaptation: the key's store is local to one client, so
    // a network game keeps it in the local player's slot, off +214, without
    // waking sleeping/steady/quiet entities or polluting touch logs on one peer.
    // So does a House the computer plays: its teams leave out what +214 groups.
    let lockstep = session.execution_topology().is_lockstep();
    let changes: Vec<_> = entities
        .iter_sorted()
        .filter_map(|(id, entity)| {
            let current = entity.control_group();
            let next = crate::sim::world::Simulation::assigned_control_group(
                &control, entity, current, group, &selected,
            );
            let local = lockstep
                || houses
                    .get(&entity.owner())
                    .is_some_and(|house| house.stand_in().is_some());
            (next != current).then_some((id, next, local))
        })
        .collect();
    for (id, group, local) in changes {
        if local {
            entities.assign_local_control_group_without_waking(id, group);
        } else {
            entities.get_mut(id).unwrap().assign_object_group(group);
        }
    }
    true
}

impl Simulation {
    /// The Construction Yard repack checks in the ground-click arm
    /// (`0x0044374F`), the rally search miss (`0x00443A8B`), and the
    /// non-rally controllability arm (`0x0044F5F3`).
    pub fn can_redeploy_construction_yard_from_input(
        &self,
        yard: &GameEntity,
        control: Option<&ControlProjection<'_>>,
        rules: &RuleSet,
    ) -> bool {
        can_redeploy_construction_yard_from_input(&self.session, &self.houses, yard, control, rules)
    }
}

/// The Construction Yard repack checks in the ground-click arm
/// (`0x0044374F`), the rally search miss (`0x00443A8B`), and the
/// non-rally controllability arm (`0x0044F5F3`).
pub fn can_redeploy_construction_yard_from_input(
    session: &ScenarioSession,
    houses: &Houses,
    yard: &GameEntity,
    control: Option<&ControlProjection<'_>>,
    rules: &RuleSet,
) -> bool {
    session.rule_policy().allows_construction_yard_redeploy()
        && construction_yard_redeploy_core_gate(
            session,
            yard,
            owner_is_human(session, houses, yard.owner())
                || control.is_some_and(|view| view.has_delegated_full_control(yard.owner())),
            rules,
        )
}

impl Simulation {
    /// Virtual+A0: Building44F5C0 or Unit/Infantry/Aircraft Techno700C40.
    /// This is producer-side control admission; Event/lifecycle admission is separate.
    /// House50B6F0, bunker link, Spawned, paralysis, warp, slave ownership and
    /// launched-missile count remain with their existing authoritative owners.
    ///
    /// Ordinary Infantry +504 EMP starts zero in the native constructor.
    /// EMPulseApply4C575E admits RTTI1/2, not Infantry15. The deactivated
    /// latch +1C8 (700CBC) has its owner in `sim::powered_unit`.
    /// vt+0x37C (700C58) is `GameEntity::is_under_emp`: EMP, which only Ares
    /// currently supplies, or a Unit's running `DeathFrames=` counter.
    /// Arbitrary authored native raw-save bytes are outside this producer.
    /// See engineer_bridge_cursor_caller.md for executed gate controls/bounds.
    pub fn techno_player_controllable(&self, id: u64, rules: &RuleSet) -> bool {
        techno_player_controllable(
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.interner,
            &self.session,
            &self.houses,
            id,
            rules,
        )
    }
}

/// Virtual+A0: Building44F5C0 or Unit/Infantry/Aircraft Techno700C40.
/// This is producer-side control admission; Event/lifecycle admission is separate.
/// House50B6F0, bunker link, Spawned, paralysis, warp, slave ownership and
/// launched-missile count remain with their existing authoritative owners.
///
/// Ordinary Infantry +504 EMP starts zero in the native constructor.
/// EMPulseApply4C575E admits RTTI1/2, not Infantry15. The deactivated
/// latch +1C8 (700CBC) has its owner in `sim::powered_unit`.
/// vt+0x37C (700C58) is `GameEntity::is_under_emp`: EMP, which only Ares
/// currently supplies, or a Unit's running `DeathFrames=` counter.
/// Arbitrary authored native raw-save bytes are outside this producer.
/// See engineer_bridge_cursor_caller.md for executed gate controls/bounds.
pub fn techno_player_controllable(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    techno_controllable_for(
        entities,
        spawn_managers,
        interner,
        session,
        houses,
        id,
        rules,
        None,
        |owner| house_is_human_player(session, houses, owner),
    )
}

pub fn local_techno_controllable(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    local_techno_controllable_with(
        entities,
        spawn_managers,
        interner,
        session,
        houses,
        &control_projection(session, houses),
        id,
        rules,
    )
}

impl Simulation {
    pub fn local_techno_controllable_with(
        &self,
        control: &ControlProjection<'_>,
        id: u64,
        rules: &RuleSet,
    ) -> bool {
        local_techno_controllable_with(
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.interner,
            &self.session,
            &self.houses,
            control,
            id,
            rules,
        )
    }
}

pub fn local_techno_controllable_with(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    control: &ControlProjection<'_>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    if !session.has_custom_control_grants() && control.module_house.is_none() {
        return techno_player_controllable(
            entities,
            spawn_managers,
            interner,
            session,
            houses,
            id,
            rules,
        );
    }
    entities
        .get(id)
        .is_some_and(|actor| control.can_order(actor.owner()))
        && techno_controllable_for(
            entities,
            spawn_managers,
            interner,
            session,
            houses,
            id,
            rules,
            Some(control),
            |_| true,
        )
}

fn techno_controllable_for(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
    control: Option<&ControlProjection<'_>>,
    player_actor: impl FnOnce(InternedId) -> bool,
) -> bool {
    let Some((slot, actor)) = entities.get_in_hot_slot(id) else {
        return false;
    };
    let Some(object) = interner.object_type(actor.type_ref(), rules) else {
        return false;
    };
    // VERA: a Wasm module's `IgnoreOrders` (`ext_state::modifiers`).
    if actor.module_ignores_orders() {
        return false;
    }
    if actor.category().is_structure() {
        // Steam gamemd: Building44F5C0, complete original control
        // vectors in procedural_drawing_oracle/factory_destination.py --control.
        // Buildings are outside the current Ares ground-victim producer;
        // their EMP-specific control arm remains the constructor-zero subset.
        // HasRallyPoint455DA0 bypasses the ConYard and House50B730 tests.
        if object.has_rally_line() {
            return true;
        }
        if object.construction_yard
            && !can_redeploy_construction_yard_from_input(session, houses, actor, control, rules)
        {
            return false;
        }
        return crate::sim::production::undeploy_target(rules, &object.id).is_some();
    }
    if !player_actor(actor.owner()) || actor.bunker.link().installed_in().is_some() {
        return false;
    }
    let status = entities.status_at(slot);
    if object.spawned
        || entities.parasite_at(slot).is_paralyzed(session.binary_frame())
        || status.is_warped_out()
        || actor.is_warping_in()
        || actor.seldom.slave.owner().is_some()
        || status.is_offline()
        // Firestorm 2.0 `Can_Player_Move` 0x00631E40 asks Is_Immobilized,
        // which also holds a webbed infantryman (`0x004D5B10`).
        || actor.is_immobilized(
            session.binary_frame() as i32,
            entities.unit_death_counter_at(slot),
        )
    {
        return false;
    }
    if let Some(manager) = spawn_managers.get(id) {
        let count =
            crate::sim::spawn_manager::count_launched_missiles(manager, entities, rules, interner)
                as i32;
        if count > 0 && count < object.spawns_number {
            return false;
        }
    }
    true
}

/// `TechnoClass::IsActive @ 0x007010D0` (vt+0x9C, no override): not
/// deactivated (`+0x1C8`), owned by the player's house (`0x0050B6F0`),
/// its current weapon (vt+0x3F4) typed and not vt+0x37C
/// (`GameEntity::is_under_emp`). `is_armed` stands in for the weapon test.
#[cfg(test)]
pub fn techno_is_active(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    techno_active_for(
        entities,
        interner,
        session.binary_frame(),
        id,
        rules,
        |owner| house_is_human_player(session, houses, owner),
    )
}

impl Simulation {
    pub fn local_techno_is_active(&self, id: u64, rules: &RuleSet) -> bool {
        local_techno_is_active(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            id,
            rules,
        )
    }
}

pub fn local_techno_is_active(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    local_techno_is_active_with(
        entities,
        interner,
        session.binary_frame(),
        &control_projection(session, houses),
        id,
        rules,
    )
}

impl Simulation {
    pub fn local_techno_is_active_with(
        &self,
        control: &ControlProjection<'_>,
        id: u64,
        rules: &RuleSet,
    ) -> bool {
        local_techno_is_active_with(
            &self.substrate.entities,
            &self.interner,
            self.session.binary_frame(),
            control,
            id,
            rules,
        )
    }
}

pub fn local_techno_is_active_with(
    entities: &EntityStore,
    interner: &StringInterner,
    binary_frame: u32,
    control: &ControlProjection<'_>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    techno_active_for(entities, interner, binary_frame, id, rules, |owner| {
        control.can_order(owner)
    })
}

fn techno_active_for(
    entities: &EntityStore,
    interner: &StringInterner,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    player_actor: impl FnOnce(InternedId) -> bool,
) -> bool {
    let Some((slot, actor)) = entities.get_in_hot_slot(id) else {
        return false;
    };
    // Firestorm 2.0 `Can_Player_Fire` 0x00632160 asks Is_Immobilized,
    // which also refuses a webbed infantryman (`0x004D5B10`).
    !entities.status_at(slot).is_offline()
        && !actor.is_immobilized(binary_frame as i32, entities.unit_death_counter_at(slot))
        && player_actor(actor.owner())
        && interner
            .object_type(actor.type_ref(), rules)
            .is_some_and(|object| {
                combat::combat_weapon::is_armed(actor, object, entities, rules, interner)
            })
}

/// Native ordinary entry's repair-vs-capture relation predicate.
/// No health, mission, visibility, warp, policy or route decision.
pub fn engineer_entry_repairs_house(
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    actor_owner: InternedId,
    building_owner: InternedId,
    occupiable: bool,
) -> bool {
    alliances.is_allied(interner, actor_owner, building_owner)
        || (occupiable
            && houses
                .get(&building_owner)
                .is_some_and(|house| house.multiplay_passive()))
}

/// Ares `InfantryExt::GetEngineerEnterEnemyBuildingAction @ 10025220`:
/// outside a campaign, and in skirmish only with MultiEngineer, a
/// hostile building above `EngineerCaptureLevel` (Health over Strength in
/// float precision) is damaged, or barred while `EngineerDamage` is 0,
/// unless `EngineerAlwaysCaptureTech` holds for a building whose
/// initial owner (`+0x14C`) is `MultiplayPassive=`. Otherwise it is
/// captured.
pub(crate) fn ares_engineer_enemy_building_action(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    building_id: u64,
    rules: &RuleSet,
) -> EngineerBuildingAction {
    let allow_damage = !session.uses_campaign_world()
        && (session.execution_topology().is_lockstep() || session.game_options().multi_engineer);
    let Some((building, building_core)) = entities.get_with_core(building_id) else {
        return EngineerBuildingAction::Capture;
    };
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return EngineerBuildingAction::Capture;
    };
    let globals = rules.ares_building_globals();
    let tech = houses
        .get(&building.initial_owner())
        .is_some_and(|house| house.multiplay_passive());
    let ratio = building_core.health().current() as f32 / object.strength as f32;
    if allow_damage
        && (!tech || !globals.engineer_always_capture_tech)
        && f32::from_bits(rules.general.engineer_capture_level.bits()) < ratio
    {
        return if f64::from_bits(globals.engineer_damage.bits()) > 0.0 {
            EngineerBuildingAction::Damage
        } else {
            EngineerBuildingAction::NoEnter
        };
    }
    EngineerBuildingAction::Capture
}

impl Simulation {
    /// Ares 3.0 `InfantryClass_GetActionOnObject_EngineerOverFriendlyBuilding
    /// @ 10025420` (hook `0x51E635`): an Engineer over a `Rubble.Intact` or
    /// `Rubble.Intact.Remove` building whose house is allied with it (the
    /// building's owner asks) repairs it at any health.
    pub fn ares_engineer_repairs_rubble(
        &self,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> bool {
        ares_engineer_repairs_rubble(
            &self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            actor_id,
            target_id,
            rules,
        )
    }
}

/// Ares 3.0 `InfantryClass_GetActionOnObject_EngineerOverFriendlyBuilding
/// @ 10025420` (hook `0x51E635`): an Engineer over a `Rubble.Intact` or
/// `Rubble.Intact.Remove` building whose house is allied with it (the
/// building's owner asks) repairs it at any health.
pub fn ares_engineer_repairs_rubble(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(actor), Some(target)) = (
        entities.get_if_object_alive(actor_id),
        entities.get_if_object_alive(target_id),
    ) else {
        return false;
    };
    interner
        .object_type(target.type_ref(), rules)
        .is_some_and(|object| object.building_type_ext().rubble_intact.applies())
        && alliances.is_allied(interner, target.owner(), actor.owner())
}

impl Simulation {
    /// Object-route Engineer action in Infantry51E49E..51E637. Ordinary
    /// action/threshold vectors: engineer_repair_joined; hut caller/display
    /// vectors: engineer_bridge_cursor_caller; shared geometric query:
    /// bridge_repair_query. Repair(false) is terminal action32.
    /// Admission belongs to the input producer, before a delayed mission event.
    pub fn engineer_building_action(
        &self,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> Option<EngineerBuildingAction> {
        self.engineer_building_action_with(
            &control_projection(&self.session, &self.houses),
            actor_id,
            target_id,
            rules,
        )
    }

    pub fn engineer_building_action_with(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> Option<EngineerBuildingAction> {
        let (actor, actor_core) = self.substrate.entities.get_with_core(actor_id)?;
        if !actor.category().is_infantry()
            || !self.object_type(actor.type_ref(), rules)?.engineer
            || !control.can_order(actor.owner())
        {
            return None;
        }
        let (target, target_core) = self.substrate.entities.get_with_core(target_id)?;
        let target_status = target_core.status();
        if !target.category().is_structure() {
            return None;
        }
        let object = self.object_type(target.type_ref(), rules)?;
        // Ares 3.0 10014850 (hook 0x51E4ED): `EngineerRepairable`, default
        // `Repairable=`.
        if object.is_1x1_with_undeploy() || !object.is_engineer_repairable(rules.ares()) {
            return None;
        }
        if !object.bridge_repair_hut {
            let allied =
                self.house_alliances
                    .is_allied(&self.interner, actor.owner(), target.owner());
            let passive_occupation = self
                .houses
                .get(&target.owner())
                .is_some_and(|house| house.multiplay_passive())
                && object.can_be_occupied
                && !target_status.is_warped_out();
            if !allied && !passive_occupation {
                if !object.capturable {
                    return None;
                }
                // Ares 3.0 10025540/10025550 (hooks 0x51E5BB, 0x51E5E1): the
                // action is GetEngineerEnterEnemyBuildingAction's.
                if rules.ares() {
                    return Some(ares_engineer_enemy_building_action(
                        &self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &self.houses,
                        target_id,
                        rules,
                    ));
                } else {
                    //51E5C6 compares threshold < health ratio (C0), not the
                    //opposite. Equality returns Capture; masked NaN keeps C0=1.
                    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering};
                    return Some(
                        if matches!(
                            X87::compare(
                                X87::load_f32(rules.general.engineer_capture_level),
                                target_core.health().ratio(object.strength),
                            ),
                            MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
                        ) {
                            EngineerBuildingAction::Damage
                        } else {
                            EngineerBuildingAction::Capture
                        },
                    );
                }
            }
            //ConditionGreen is the native forced1.0, not an authored key.
            if object.hospital
                && !actor_core
                    .health()
                    .is_full(self.object_type(actor.type_ref(), rules)?.strength)
            {
                return Some(EngineerBuildingAction::EnterHospital);
            }
            // Ares 3.0 10025420 (hook 0x51E635): over a rubble its house is
            // allied with, the repair action at any health; the cursor shows
            // RepairTrench (`app::input::ares_cursor`).
            if rules.ares()
                && ares_engineer_repairs_rubble(
                    &self.substrate.entities,
                    &self.interner,
                    &self.house_alliances,
                    actor_id,
                    target_id,
                    rules,
                )
            {
                return Some(EngineerBuildingAction::Repair(true));
            }
            let full = matches!(
                target_core.health().compare_ratio(object.strength, 1.0),
                crate::util::native_x87::MaskedX87Ordering::Equal
                    | crate::util::native_x87::MaskedX87Ordering::Unordered
            );
            return Some(if !full {
                EngineerBuildingAction::Repair(true)
            } else if object.grinding || (rules.ra2() && object.cloning) {
                if rules.phobos()
                    && object.grinding
                    && !self.can_grind_techno(target_id, actor_id, rules)
                {
                    // Phobos 0x51E63A: an inadmissible grinder answers
                    // NoGRepair, which VERA's no-order action represents.
                    EngineerBuildingAction::NoEnter
                } else {
                    EngineerBuildingAction::EnterGrinder
                }
            } else {
                EngineerBuildingAction::Repair(false)
            });
        }
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            target,
            target_status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
        );
        //51E52F..51E547: signed truncation by256 then packed-word narrowing.
        Some(EngineerBuildingAction::Repair(
            crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(
                self,
                ((coord.x / 256) as u16, (coord.y / 256) as u16),
            ),
        ))
    }

    /// `InfantryClass::What_Action_OnObject`'s infiltration arm
    /// (`0x0051EE3B..0x0051EEEF`): the local player's (`0x0050B6F0`)
    /// `Infiltrate=` infantryman over a building its own house is not allied
    /// to (`0x004F9A90`, one-way) that takes it — `Spyable=` for an `Agent=`
    /// one, `Capturable=` for any other — turns its Attack action (5) into
    /// Capture (9). Its base action is Attack there because
    /// `TechnoClass::What_Action_OnObject` keeps Attack despite an ILLEGAL
    /// fire error for exactly those flags (`0x007004A0..0x00700531`,
    /// `0x00700548`); that function's other gates are the input producer's
    /// hover classification and modifiers. The
    /// foundation-zone search that follows (`0x0051EEFA..0x0051F04B`) only
    /// leaves its loop: the action stays 9.
    pub fn infiltrator_building_action(
        &self,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> bool {
        infiltrator_building_action(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.house_alliances,
            &self.houses,
            actor_id,
            target_id,
            rules,
        )
    }
}

/// `InfantryClass::What_Action_OnObject`'s infiltration arm
/// (`0x0051EE3B..0x0051EEEF`): the local player's (`0x0050B6F0`)
/// `Infiltrate=` infantryman over a building its own house is not allied
/// to (`0x004F9A90`, one-way) that takes it — `Spyable=` for an `Agent=`
/// one, `Capturable=` for any other — turns its Attack action (5) into
/// Capture (9). Its base action is Attack there because
/// `TechnoClass::What_Action_OnObject` keeps Attack despite an ILLEGAL
/// fire error for exactly those flags (`0x007004A0..0x00700531`,
/// `0x00700548`); that function's other gates are the input producer's
/// hover classification and modifiers. The
/// foundation-zone search that follows (`0x0051EEFA..0x0051F04B`) only
/// leaves its loop: the action stays 9.
pub fn infiltrator_building_action(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    infiltrator_building_action_with(
        entities,
        interner,
        alliances,
        &control_projection(session, houses),
        actor_id,
        target_id,
        rules,
    )
}

impl Simulation {
    pub fn infiltrator_building_action_with(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> bool {
        infiltrator_building_action_with(
            &self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            control,
            actor_id,
            target_id,
            rules,
        )
    }
}

pub fn infiltrator_building_action_with(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(actor), Some(target)) = (
        entities.get_if_object_alive(actor_id),
        entities.get_if_object_alive(target_id),
    ) else {
        return false;
    };
    if !actor.category().is_infantry()
        || !target.category().is_structure()
        || !control.can_order(actor.owner())
    {
        return false;
    }
    let (Some(infantry), Some(building)) = (
        interner.object_type(actor.type_ref(), rules),
        interner.object_type(target.type_ref(), rules),
    ) else {
        return false;
    };
    let allied = alliances.is_allied(interner, actor.owner(), target.owner());
    // Ares 3.0 10025FC0 (hook 0x0051EE6B) asks the shared Ares
    // classification instead of the type flags.
    if rules.ares() {
        infantry.infiltrate
            && !allied
            && infiltrate_action(entities, interner, alliances, actor_id, target_id, rules)
                != InfiltrateAction::None
    } else {
        infiltrator_admits(infantry, building) && !allied
    }
}

impl Simulation {
    /// `InfantryExt::GetInfiltrateAction @ 100252D0`, in its order:
    /// - C4: the type's `C4=` (`+0xEC2`) or a rank holding the C4 ability
    ///   ([`combat::veterancy::holds_c4`]), over a `CanC4=` building
    ///   (`+0x1577`).
    /// - Spy: an `Agent=` one (`+0xEC4`) over a `Spyable=` building
    ///   (`+0x1576`) of a house its own is not allied to (`IsAlliedWith`).
    /// - Sabotage: a `Saboteur=` one over a building it may blow up
    ///   (`BuildingTypeExt::IsSabotagable @ 1000D790`).
    /// - Capture: one that is neither over a `Capturable=` building
    ///   (`+0x1572`).
    ///
    /// None for anything else, or when either object is missing or the
    /// target is not a building. It asks neither `Infiltrate=` nor the
    /// owner's control; its callers do.
    pub fn infiltrate_action(
        &self,
        infantry_id: u64,
        building_id: u64,
        rules: &RuleSet,
    ) -> InfiltrateAction {
        infiltrate_action(
            &self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            infantry_id,
            building_id,
            rules,
        )
    }

    /// Whether `actor_id` may legally capture or infiltrate non-allied
    /// `target_id` through `Command::CaptureBuilding` (matching the native
    /// engineer-capture and infiltrator gates without the local player-control
    /// check, so computer houses and engine-side micro routines share the same
    /// eligibility rule).
    pub fn can_capture_or_infiltrate_building(
        &self,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> bool {
        let Some((actor, actor_status)) = self.substrate.entities.get_with_status(actor_id) else {
            return false;
        };
        let Some((target, target_status)) = self.substrate.entities.get_with_status(target_id)
        else {
            return false;
        };
        if !actor_status.is_object_alive()
            || actor_status.in_limbo()
            || !target_status.is_object_alive()
            || target_status.in_limbo()
            || !actor.category().is_infantry()
            || !target.category().is_structure()
        {
            return false;
        }
        if actor.owner() == target.owner()
            || self
                .house_alliances
                .is_allied(&self.interner, actor.owner(), target.owner())
        {
            return false;
        }
        let (Some(infantry), Some(building)) = (
            self.object_type(actor.type_ref(), rules),
            self.object_type(target.type_ref(), rules),
        ) else {
            return false;
        };
        let can_infiltrate = if rules.ares() {
            infantry.infiltrate
                && self.infiltrate_action(actor_id, target_id, rules) != InfiltrateAction::None
        } else {
            infiltrator_admits(infantry, building)
        };
        if can_infiltrate {
            return true;
        }
        if infantry.engineer {
            let repairable = building.is_engineer_repairable(rules.ares());
            let passive_occupation = self
                .houses
                .get(&target.owner())
                .is_some_and(|house| house.multiplay_passive())
                && building.can_be_occupied
                && !target_status.is_warped_out();
            let selling = self
                .substrate
                .entities
                .mission(target_id)
                .and_then(|mission| mission.current().known())
                == Some(MissionType::Selling);
            return !building.is_1x1_with_undeploy()
                && repairable
                && !building.bridge_repair_hut
                && !passive_occupation
                && building.capturable
                && !target_status.is_warped_out()
                && !selling;
        }
        false
    }
}

/// `InfantryExt::GetInfiltrateAction @ 100252D0`, in its order:
/// - C4: the type's `C4=` (`+0xEC2`) or a rank holding the C4 ability
///   ([`combat::veterancy::holds_c4`]), over a `CanC4=` building
///   (`+0x1577`).
/// - Spy: an `Agent=` one (`+0xEC4`) over a `Spyable=` building
///   (`+0x1576`) of a house its own is not allied to (`IsAlliedWith`).
/// - Sabotage: a `Saboteur=` one over a building it may blow up
///   (`BuildingTypeExt::IsSabotagable @ 1000D790`).
/// - Capture: one that is neither over a `Capturable=` building
///   (`+0x1572`).
///
/// None for anything else, or when either object is missing or the
/// target is not a building. It asks neither `Infiltrate=` nor the
/// owner's control; its callers do.
pub fn infiltrate_action(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    infantry_id: u64,
    building_id: u64,
    rules: &RuleSet,
) -> InfiltrateAction {
    let (Some(infantry), Some(building)) = (
        entities.get_if_object_alive(infantry_id),
        entities.get_if_object_alive(building_id),
    ) else {
        return InfiltrateAction::None;
    };
    if !building.category().is_structure() {
        return InfiltrateAction::None;
    }
    let (Some(kind), Some(target)) = (
        interner.object_type(infantry.type_ref(), rules),
        interner.object_type(building.type_ref(), rules),
    ) else {
        return InfiltrateAction::None;
    };
    if combat::veterancy::holds_c4(infantry.veterancy.rank_kind(), kind) && target.can_c4 {
        return InfiltrateAction::C4;
    }
    if kind.agent
        && target.spyable
        && !alliances.is_allied(interner, infantry.owner(), building.owner())
    {
        return InfiltrateAction::Spy;
    }
    let saboteur = kind.saboteur();
    if saboteur && target.infiltration_rules().sabotagable(target) {
        return InfiltrateAction::Sabotage;
    }
    if !kind.agent && !saboteur && target.capturable {
        return InfiltrateAction::Capture;
    }
    InfiltrateAction::None
}

/// `InfantryClass::Assign_Target`'s infiltration arm
/// (`0x0051B2B1..0x0051B33F`), after the Techno base write: the building
/// an `Infiltrate=` infantryman with no NavCom (`+0x5A4`) heads for when
/// handed `target` (vt+0x480(target, 1)), if `infiltrator_admits` it.
/// Unlike the click's arm ([`Self::infiltrator_building_action`]), it asks
/// neither the owner's control nor alliance. Every path through the
/// setter's tail then clears the automatic Tesla charging latch `+0x68E`.
pub(crate) fn infiltrator_target_building(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    actor_id: u64,
    target: Option<crate::sim::combat::TargetKind>,
    rules: &RuleSet,
) -> Option<u64> {
    let Some(crate::sim::combat::TargetKind::Entity(building_id)) = target else {
        return None;
    };
    let actor = entities.get_if_object_alive(actor_id)?;
    let building = entities.get_if_object_alive(building_id)?;
    if !actor.category().is_infantry()
        || actor.navigation.nav_com().is_some()
        || !building.category().is_structure()
    {
        return None;
    }
    // Ares 3.0 10026080 (hook 0x0051B2CB): after the `Infiltrate=`
    // test, every action but C4 heads for the building.
    if rules.ares() {
        (interner.object_type(actor.type_ref(), rules)?.infiltrate
            && matches!(
                infiltrate_action(entities, interner, alliances, actor_id, building_id, rules),
                InfiltrateAction::Spy | InfiltrateAction::Sabotage | InfiltrateAction::Capture
            ))
        .then_some(building_id)
    } else {
        infiltrator_admits(
            interner.object_type(actor.type_ref(), rules)?,
            interner.object_type(building.type_ref(), rules)?,
        )
        .then_some(building_id)
    }
}

fn announce_bridge_repair(
    session: &ScenarioSession,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    owner: InternedId,
    cell: (u16, u16),
    hut_location: crate::sim::anim_class::AnimWorldCoord,
) {
    let radar = house_is_human_player(session, houses, owner).then(|| {
        crate::sim::radar::RadarEventRequest::new(
            crate::sim::radar::RadarEventType::BridgeRepaired,
            cell.0,
            cell.1,
        )
    });
    sounds.emit(SimSoundEvent::BridgeRepaired {
        world: hut_location,
        radar,
    });
}

/// `BuildingClass::ChangeOwner @ 0x00448260` announce block
/// (`0x004483C0..0x0044848F`), run before the owner swap because native
/// reads `this->Owner` (the OLD owner) there. The engineer capture site
/// (`InfantryClass::PerCellProcess 0x00519F79 PUSH 1`) passes
/// announce=true, and so do mind control's two (`CaptureManagerClass::
/// CaptureUnit 0x00471DAE`, `FreeUnit 0x004720D5`) and the unported
/// infantry takeover of a 1x1 `UndeploysInto=` building (`0x00519A27`,
/// see `infantry_per_cell_process`). The remaining callers that can reach
/// a building pass 0 (abandon `0x004582E6`/`0x00458316`, house transfer
/// `0x0050D2A3`/`0x0050D2F0`, trigger actions `0x006E0B33`/`0x006E0C03`/
/// `0x006E0C6A`). Native gates: the old or the new owner is the local
/// player (`0x004483C6`/`0x004483D1 CALL 0x0050B6F0`) and the new
/// owner's type is not `MultiplayPassive` (`0x004483E1 HouseType+0x1A6`).
/// The sim has no local player, so it pre-filters on a human-controlled
/// house on either side and the app applies the local test (equal in the
/// single-human skirmish; VERA-internal, gamemd equivalent UNCHECKED for
/// two-human matches, where the radar event would also be local).
/// `NeedsEngineer=` types skip the radar event (`0x00448407`); the rest
/// go through `CreateRadarEvent(10, cell)` (`0x00448472 MOV ECX,0xA`)
/// whose accept result gates `EVA_BuildingCaptured` — type table row 10
/// (`0x007F0A38`: dedup 8, blink 100, unique 0) has no uniqueness
/// dedupe, so on stock data the radar accepts every capture. The type's
/// `CaptureEvaEvent=` (`Type+0x1554`, `0x00448443..0x00448459`) rides
/// along for the app's local-new-owner branch. Phobos' ChangeOwner wrapper
/// clears the whole announce block when the type's `IsVehicle`/`IsStrange`
/// answer holds, so a considered vehicle publishes neither the radar request
/// nor the capture EVA event.
pub(crate) fn announce_building_capture(
    entities: &EntityStore,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    building_id: u64,
    new_owner: InternedId,
    rules: &RuleSet,
) {
    let Some((old_owner, type_ref, rx, ry)) = entities
        .get(building_id)
        .map(|e| (e.owner(), e.type_ref(), e.position.rx(), e.position.ry()))
    else {
        return;
    };
    if old_owner == new_owner {
        return;
    }
    if !(owner_is_human(session, houses, old_owner) || owner_is_human(session, houses, new_owner)) {
        return;
    }
    if houses
        .get(&new_owner)
        .is_some_and(|h| h.multiplay_passive())
    {
        return;
    }
    let (tech_building, capture_eva_event, considered_vehicle) = interner
        .object_type(type_ref, rules)
        .map(|obj| {
            (
                obj.needs_engineer,
                obj.capture_eva_event.clone(),
                obj.is_1x1_with_undeploy(),
            )
        })
        .unwrap_or((false, None, false));
    // Phobos `BuildingClass_SetOwningHouse_Wrapper` (VTABLE 0x7E4290) clears
    // ChangeOwner's announce argument when `IsStrange` (the same
    // BuildingClass +0x80 -> 0x465D40 answer) holds. The wrapper's capture
    // EVA fix therefore suppresses the whole announce block for a considered
    // vehicle; `BuildingTypeExt::ConsideredVehicle` can make that true even
    // without a 1x1 foundation or `UndeploysInto`.
    if rules.phobos() && considered_vehicle {
        return;
    }
    let capture_eva_event = capture_eva_event.map(|name| interner.intern(&name));
    // Ares 3.0 10013E40 (hook 0x0044840B): the tech block's LostEvaEvent
    // and Message.Lost/Message.Capture labels.
    let ares_tech = if rules.ares() {
        let (lost_eva, labels) = interner
            .object_type(type_ref, rules)
            .map(|obj| {
                let ext = obj.building_type_ext();
                (
                    obj.lost_eva().map(str::to_owned),
                    [ext.message_lost.clone(), ext.message_capture.clone()],
                )
            })
            .unwrap_or_default();
        let [lost, capture] =
            labels.map(|label| (!label.is_empty()).then(|| interner.intern(&label)));
        crate::sim::world::AresTechCaptureLines {
            lost_eva_event: lost_eva.map(|name| interner.intern(&name)),
            message_lost: lost,
            message_capture: capture,
        }
    } else {
        crate::sim::world::AresTechCaptureLines::default()
    };
    let radar = (!tech_building).then(|| {
        crate::sim::radar::RadarEventRequest::new(
            crate::sim::radar::RadarEventType::BuildingCaptured,
            rx,
            ry,
        )
    });
    sounds.emit(SimSoundEvent::BuildingCaptured {
        old_owner,
        new_owner,
        tech_building,
        radar,
        capture_eva_event,
        ares_tech,
    });
}

/// Original519948 uses Mission+184 (5B3040), then Building+80, then the
/// first GROUND Building47C520, then NavCom/attack identity. This is the
/// ordinary active-frame prefix; native A8E9A0=false loading/termination
/// queries are not represented by OccupancyGrid. Native cases and bounds:
/// tools/spatial_oracle/engineer_repair_admission.{py,json,meta.json}.
fn infantry_per_cell_building_admission(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    infantry: &crate::sim::game_entity::GameEntity,
    rules: &RuleSet,
) -> InfantryPerCellBuildingAdmission {
    use crate::sim::components::NavTargetRef;
    let Some(slot) = entities.slot_of(infantry.stable_id()) else {
        return InfantryPerCellBuildingAdmission::MissionNotAdmitted;
    };
    if !matches!(
        entities.mission_at(slot).effective().known(),
        Some(MissionType::Capture | MissionType::AreaGuard | MissionType::Patrol)
    ) {
        return InfantryPerCellBuildingAdmission::MissionNotAdmitted;
    }
    let nav_object = infantry
        .navigation
        .nav_com()
        .and_then(NavTargetRef::object_id);
    //519987 tests Techno RTTI bit1, not cell_marked. Building+80 is
    //457620 ->465D40;5199B8 also requires Building RTTI6 before the
    //separate5199A6 conversion/destination continuation can proceed,
    //which must not be treated as ordinary bridge repair. Stock CABHUT
    //has no UndeploysInto. One-cell building conversion remains a separate mechanism; ordinary
    //Engineer entry below shares this admitted ground-building identity.
    if let Some(target) = nav_object.and_then(|id| entities.get_if_object_alive(id))
        && target.category().is_structure()
        && interner
            .object_type(target.type_ref(), rules)
            .is_some_and(|object| object.is_1x1_with_undeploy())
    {
        return InfantryPerCellBuildingAdmission::UndeployBuilding;
    }
    let cell = (infantry.position.rx(), infantry.position.ry());
    let Some(building_id) =
        occupancy.first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
    else {
        return InfantryPerCellBuildingAdmission::NoMatchingGroundBuilding;
    };
    if nav_object == Some(building_id)
        || entities.attack_target_at(slot).target().is_some_and(|attack| {
            matches!(attack, crate::sim::combat::TargetKind::Entity(id) if id == building_id)
        })
    {
        InfantryPerCellBuildingAdmission::GroundBuilding(building_id)
    } else {
        InfantryPerCellBuildingAdmission::NoMatchingGroundBuilding
    }
}

impl Simulation {
    /// `0x0051A071..0x0051A0CE`, where the building receiver finds no
    /// building of his (none in his cell, or one that is neither his NavCom
    /// nor his Target): on Capture, Area Guard or Patrol (Get_Mission) with
    /// no NavCom, he enters idle mode (`Enter_Idle_Mode(0, 1)`, `0x0051A08C`,
    /// [`Self::infantry_enter_idle_mode`]) unless his current mission
    /// (`+0xAC`) is Area Guard; then, standing in a building's cell (the
    /// first Building `0x0047C520` of Map[Location]), he takes
    /// `Scatter(null, 1, 0)` (`0x0051A0CE`). The visit carries on to the
    /// Enter arm. An Engineer whose hut target a repair cancelled reaches
    /// this in the hut.
    fn infantry_per_cell_no_destination(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<BuildingEntryResult, super::FrameAdvanceError> {
        let Some((slot, infantry)) = self.substrate.entities.get_in_hot_slot(id) else {
            return Ok(BuildingEntryResult::default());
        };
        if infantry.navigation.nav_com().is_some() {
            return Ok(BuildingEntryResult::default());
        }
        if self.substrate.entities.mission_at(slot).current().known()
            != Some(MissionType::AreaGuard)
        {
            self.infantry_enter_idle_mode(id, rules, registry, frame_effects);
        }
        let Some(infantry) = self.substrate.entities.get_if_object_alive(id) else {
            return Ok(BuildingEntryResult::default());
        };
        let at = crate::sim::movement::ground_pose::position_world_coord(&infantry.position);
        let cell = ((at.x / 256) as i16 as u16, (at.y / 256) as i16 as u16);
        if self
            .substrate
            .occupancy
            .first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
            .is_none()
        {
            return Ok(BuildingEntryResult::default());
        }
        let bridge_state_changed = self
            .scatter(
                id,
                None,
                crate::sim::movement::ScatterFlags::new(true, false),
                rules,
                registry,
                frame_effects,
            )
            .map_err(|cause| super::FrameAdvanceError {
                tick: self.session.tick(),
                binary_frame: self.session.binary_frame(),
                entity_id: id,
                cause,
            })?;
        Ok(BuildingEntryResult {
            bridge_state_changed,
            return_before_foot: false,
        })
    }

    /// Ordinary Infantry PerCell2 building receiver (`0x00519B17..0x0051A06E`):
    /// an Engineer's capture, repair or bridge repair, or
    /// [`Self::infantry_per_cell_infiltrator_entry`]. The active object cursor
    /// owns removal/next-object cadence; there is no second sorted repair pass.
    /// Finding no building of his, he falls through to
    /// [`Self::infantry_per_cell_no_destination`].
    pub(crate) fn infantry_per_cell_building_entry(
        &mut self,
        engineer_id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<BuildingEntryResult, super::FrameAdvanceError> {
        let Some(engineer) = self.substrate.entities.get_if_object_alive(engineer_id) else {
            return Ok(BuildingEntryResult::default());
        };
        if !engineer.category().is_infantry() {
            return Ok(BuildingEntryResult::default());
        }
        let building_id = match infantry_per_cell_building_admission(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            engineer,
            rules,
        ) {
            InfantryPerCellBuildingAdmission::GroundBuilding(building_id) => building_id,
            InfantryPerCellBuildingAdmission::NoMatchingGroundBuilding => {
                return self.infantry_per_cell_no_destination(
                    engineer_id,
                    rules,
                    registry,
                    frame_effects,
                );
            }
            InfantryPerCellBuildingAdmission::MissionNotAdmitted
            | InfantryPerCellBuildingAdmission::UndeployBuilding => {
                return Ok(BuildingEntryResult::default());
            }
        };
        //519B3E..519B53 raises the BUILDING attachment with this Infantry
        //as actor, before the Engineer type gate. Synchronous actions may
        //change either object; reload the Infantry after returning.
        let mut context = super::UninitContext::new(rules).with_effects(frame_effects);
        self.dispatch_object_tag_event(building_id, 1, Some(engineer_id), None, context.reborrow());
        let Some(engineer) = self.substrate.entities.get_if_object_alive(engineer_id) else {
            return Ok(BuildingEntryResult::default());
        };
        let Some(infantry_type) = self.object_type(engineer.type_ref(), rules) else {
            return Ok(BuildingEntryResult::default());
        };
        if !infantry_type.engineer {
            return self.infantry_per_cell_infiltrator_entry(
                engineer_id,
                building_id,
                infantry_type.agent,
                rules,
                registry,
                frame_effects,
            );
        }
        let cell = (engineer.position.rx(), engineer.position.ry());
        let owner = engineer.owner();
        let Some((building, building_hot)) = self.substrate.entities.get_with_hot(building_id)
        else {
            return Ok(BuildingEntryResult::default());
        };
        let building_status = building_hot.status();
        let building_type_ref = building.type_ref();
        let building_owner = building.owner();
        let Some(object) = self.object_type(building_type_ref, rules) else {
            return Ok(BuildingEntryResult::default());
        };
        if !object.bridge_repair_hut {
            //519D6E's passive-occupation repair branch has no warp gate.
            let repair = engineer_entry_repairs_house(
                &self.interner,
                &self.house_alliances,
                &self.houses,
                owner,
                building_owner,
                object.can_be_occupied,
            );
            let full = building_hot.health().current() == object.strength;
            let refused_capture = building_hot.mission().current().known()
                == Some(MissionType::Selling)
                || building_status.is_warped_out();
            let capturable = object.capturable;
            let native_type_index = self
                .interner
                .type_array_index(
                    engineer.type_ref(),
                    crate::rules::object_type::ObjectCategory::Infantry,
                    rules,
                )
                .unwrap_or(-1);
            let multi_engineer = if rules.ares() {
                // Ares 3.0 InfantryClass_UpdatePosition_MultiEngineer (hook
                // 0x519D9C): the Damage action destroys
                // ceil(Strength * EngineerDamage) and spends him (0x51A010);
                // anything else goes on to the capture (0x519EAA).
                (!repair
                    && ares_engineer_enemy_building_action(
                        &self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &self.houses,
                        building_id,
                        rules,
                    ) == EngineerBuildingAction::Damage)
                    .then(|| {
                        let share =
                            f64::from_bits(rules.ares_building_globals().engineer_damage.bits());
                        (f64::from(object.strength) * share).ceil() as i32
                    })
            } else {
                //519D82..519EA5: with MultiEngineer on, a hostile building above
                //ConditionRed takes damage and consumes the Engineer before the
                //Capturable, Selling and warp tests.
                (!repair
                    && self.session.game_mode_nonzero()
                    && self.session.game_options().multi_engineer)
                    .then(|| {
                        multi_engineer_damage(
                            building_hot.health(),
                            object.strength,
                            rules.general.condition_red,
                        )
                    })
                    .flatten()
            };
            if let Some(damage) = multi_engineer {
                let warhead = self.interner.intern(&rules.bridge_warheads.c4_name);
                let receipt = self.commit_direct_damage_receiver(
                    rules,
                    registry,
                    combat::EntityDamageEvent::direct_receiver(
                        building_id,
                        damage,
                        0,
                        engineer_id,
                        None,
                        warhead,
                        combat::ReceiverCallFlags {
                            ignore_defenses: true,
                            arg6: false,
                        },
                    ),
                    context.effects(),
                );
                //519EA5 joins the consumption at51A010.
                self.dispatch_object_tag_event(engineer_id, 48, Some(engineer_id), None, context);
                self.uninit_with_context(
                    engineer_id,
                    super::UninitContext::new(rules).with_effects(frame_effects),
                );
                return Ok(BuildingEntryResult {
                    bridge_state_changed: receipt.bridge_state_changed,
                    return_before_foot: true,
                });
            }
            // Ares 3.0 100257A0 (hook 0x519FAF), in the repair arm ahead of
            // its full-health test: a rubble is rebuilt (sim::ares_rubble),
            // and only an `EngineerRepairable` (default `Repairable=`)
            // building is repaired; any other turns him away (0x519FB9).
            if rules.ares() && repair {
                let ext = object.building_type_ext();
                let turned_away = if ext.rubble_intact.applies() {
                    Some(!self.ares_engineer_rebuilds_rubble(
                        engineer_id,
                        building_id,
                        &ext.rubble_intact,
                        rules,
                        registry,
                        context.effects(),
                    ))
                } else {
                    (!object.is_engineer_repairable(rules.ares())).then_some(true)
                };
                if let Some(turned_away) = turned_away {
                    if turned_away {
                        self.turn_away_from_building(
                            engineer_id,
                            building_id,
                            rules,
                            registry,
                            frame_effects,
                        )?;
                    }
                    return Ok(BuildingEntryResult {
                        return_before_foot: true,
                        ..Default::default()
                    });
                }
            }
            if (repair && full) || (!repair && capturable && refused_capture) {
                //519FB9/519EBB/519EFC, then an immediate return before
                //FootPerCell.
                self.turn_away_from_building(
                    engineer_id,
                    building_id,
                    rules,
                    registry,
                    frame_effects,
                )?;
                return Ok(BuildingEntryResult {
                    return_before_foot: true,
                    ..Default::default()
                });
            }
            let mut changed = false;
            if repair {
                // Snapshot the authenticated actor and legally observable receiver
                // immediately before the native health write. A pre-entry order,
                // hidden receiver, full health or alternate rubble path never
                // manufactures a repair event.
                let previous_health = building_hot.health().current();
                let effect = (self
                    .trigger_runtime()
                    .module_listens(vera20k_wasm_ext_abi::triggers::EVENT_ENGINEER_REPAIRED)
                    && previous_health > 0
                    && previous_health < object.strength)
                    .then(|| {
                        let meta = ErrandEffectMeta::capture(
                            &self.substrate.entities,
                            &self.interner,
                            &self.session,
                            &self.houses,
                            &self.house_alliances,
                            &self.fog,
                            self.map.resolved_terrain.as_ref(),
                            rules,
                            engineer_id,
                            building_id,
                        )?;
                        let target_type =
                            i64::from(self.interner.type_handle(building_type_ref, rules)?.0);
                        let target_house =
                            crate::sim::ext_state::house_ref(self.houses.index_of(building_owner)?);
                        Some((meta, target_type, target_house, previous_health))
                    })
                    .flatten();
                let repaired = crate::sim::production::engineer_repair(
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
                    &self.houses,
                    &mut self.expiry_listeners,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &self.power_states,
                    &mut self.alpha_shapes,
                    rules,
                    building_id,
                    engineer_id,
                );
                // Engineer repair stops paid repair through `toggle_repair`;
                // raise its exact `RepairToggled` transition immediately.
                self.drain_repair_toggles(rules, context.effects());
                if repaired
                    && let Some((meta, target_type, target_house, previous_health)) = effect
                    && self
                        .substrate
                        .entities
                        .hot_of(building_id)
                        .is_some_and(|hot| hot.health().current() > previous_health)
                {
                    self.raise_module_event(
                        rules,
                        context.effects(),
                        ModuleEvent {
                            house: Some(meta.house_index),
                            other: building_id,
                            cell: Some(meta.cell),
                            id: meta.type_id,
                            value: target_type,
                            value2: target_house,
                            ..ModuleEvent::new(
                                vera20k_wasm_ext_abi::triggers::EVENT_ENGINEER_REPAIRED,
                                engineer_id,
                            )
                        },
                    );
                }
            } else if capturable {
                //519F44 re-reads the Building Tag and raises Entered again;
                //do not deduplicate the earlier519B53 call.519F4F then reads
                //the current owner, followed by optional519F6C Tag transfer.
                self.dispatch_object_tag_event(
                    building_id,
                    1,
                    Some(engineer_id),
                    None,
                    context.reborrow(),
                );
                // VERA's skirmish derelicts start offline. A building an
                // Engineer takes from a passive house comes back online,
                // whatever it is: production takes the Primary slot, a Battle
                // Lab stops being a free source of tech, and a mod's derelict
                // defense or power plant works and draws its power (#5619).
                let mut restore_derelict_power = false;
                if let Some(building) = self.substrate.entities.get_if_object_alive(building_id)
                    && let Some(old_house) = self.houses.get_mut(&building.owner())
                {
                    old_house.notify_building_capture();
                    restore_derelict_power = self
                        .session
                        .rule_policy()
                        .bootstrap()
                        .uses_multiplayer_rules()
                        && old_house.multiplay_passive()
                        && building.building.building_online.is_derelict();
                }
                self.trigger_runtime
                    .transfer_object_tag(engineer_id, building_id);
                //519F71 loads the entrant's live owner after the second
                //Entered callback and Tag transfer. Action36 can change it
                //again without restarting this admitted PerCell continuation.
                if let Some(capture_owner) = self
                    .substrate
                    .entities
                    .get(engineer_id)
                    .map(|engineer| engineer.owner())
                {
                    // The callbacks above can change either house. Check the
                    // live owners now, and confirm the handoff before recording it.
                    let hostile = self
                        .substrate
                        .entities
                        .get_if_object_alive(building_id)
                        .is_some_and(|b| {
                            b.initial_owner() != capture_owner
                                && !b.seldom.mind_control.is_mind_controlled()
                                && self
                                    .houses
                                    .get(&b.owner())
                                    .is_some_and(|h| !h.multiplay_passive())
                                && !self.house_alliances.is_allied(
                                    &self.interner,
                                    capture_owner,
                                    b.owner(),
                                )
                        });
                    announce_building_capture(
                        &self.substrate.entities,
                        &mut self.interner,
                        &self.session,
                        &mut self.sound_events,
                        &self.houses,
                        building_id,
                        capture_owner,
                        rules,
                    );
                    self.change_owner_with_rules(
                        building_id,
                        capture_owner,
                        rules,
                        registry,
                        context.effects(),
                    );
                    if hostile
                        && self
                            .substrate
                            .entities
                            .get_if_object_alive(building_id)
                            .is_some_and(|b| b.owner() == capture_owner)
                        && !crate::sim::ext_modules::module_claims(
                            &self.houses,
                            &self.ext_modules,
                            capture_owner,
                            vera20k_wasm_ext_abi::DOMAIN_FORCES
                                | vera20k_wasm_ext_abi::DOMAIN_PRODUCTION
                                | vera20k_wasm_ext_abi::DOMAIN_ABILITIES,
                        )
                        && let Some(house) = self.houses.get_mut(&capture_owner)
                        && house
                            .ai_rules(rules)
                            .vera_brain_tuning()
                            .is_some_and(|t| t.next_gen)
                        && let Some(commander) = house.vera_commander_mut()
                    {
                        commander.army.note_engineer_capture(
                            building_id,
                            engineer_id,
                            native_type_index,
                            self.session.battle_frame(),
                        );
                    }
                    if restore_derelict_power
                        && self
                            .houses
                            .get(&capture_owner)
                            .is_some_and(|house| !house.multiplay_passive())
                        && self
                            .substrate
                            .entities
                            .get(building_id)
                            .is_some_and(|building| building.owner() == capture_owner)
                        && set_building_online(
                            &mut self.substrate,
                            &self.interner,
                            &self.session,
                            &mut self.fog,
                            &self.house_alliances,
                            &mut self.lifecycle_outputs,
                            &mut self.lighting_sources,
                            &mut self.houses,
                            &self.map,
                            &mut self.power_states,
                            building_id,
                            rules,
                        )
                    {
                        self.apply_call_follow_ups(rules, context.effects());
                    }
                }
                if let Some(building) = self.substrate.entities.get_mut_if_object_alive(building_id)
                {
                    // Techno+0x338 (`0x00519F94`).
                    building
                        .seldom
                        .capture_infantry_type_index
                        .record(native_type_index);
                }
                changed = self.scatter_building_infantry(
                    building_id,
                    rules,
                    registry,
                    context.effects(),
                )?;
            }
            //519EAACapturable=false consumes too.519FF0 repair and519F9A
            //capture join Tag event48 then virtualUnInit, with no Foot tail.
            self.dispatch_object_tag_event(engineer_id, 48, Some(engineer_id), None, context);
            self.uninit_with_context(
                engineer_id,
                super::UninitContext::new(rules).with_effects(frame_effects),
            );
            return Ok(BuildingEntryResult {
                bridge_state_changed: changed,
                return_before_foot: true,
            });
        }
        //519BB6 supplies the ENGINEER cell;519BCE..519C02 the hut building's
        //Location (Look_up_building_in_cell47C520 at519B20), before the repair.
        //519B90/50B6F0 gates insertion itself, including radar dedup state.
        let Some(building) = self.substrate.entities.get(building_id) else {
            return Ok(BuildingEntryResult::default());
        };
        let hut_location = crate::sim::movement::ground_pose::object_location(
            building,
            building_status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
        )
        .into();
        announce_bridge_repair(
            &self.session,
            &mut self.sound_events,
            &self.houses,
            owner,
            cell,
            hut_location,
        );
        let mut changed = crate::sim::world::bridge_orchestrator::repair_from_engineer(
            self,
            rules,
            engineer_id,
            context.effects(),
        )
        .map_err(|cause| {
            super::FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                engineer_id,
                cause,
            )
        })?;
        //519D17..519D36 descends Infantry's registry with +28(hut,false).
        //Clearing NavCom does not stop a retained Walk head/destination.
        self.expire_infantry_bridge_hut_targets(building_id, rules, context.effects());
        changed |=
            self.scatter_building_infantry(building_id, rules, registry, context.effects())?;
        //51A025 consumption raises own Tag48 before virtual UnInit.
        self.dispatch_object_tag_event(engineer_id, 48, Some(engineer_id), None, context);
        self.uninit_with_context(
            engineer_id,
            super::UninitContext::new(rules).with_effects(frame_effects),
        );
        Ok(BuildingEntryResult {
            bridge_state_changed: changed,
            return_before_foot: true,
        })
    }

    /// The PerCell2 building receiver's arm for an infantryman that is not
    /// an Engineer (`0x00519B66` → `0x00519FF8..0x0051A06E`); both ends
    /// return before the Foot body.
    ///
    /// An `Agent=` one runs `BuildingClass::Infiltrate` with its house
    /// (`0x0051A002..0x0051A00B`, [`crate::sim::spy_infiltration`]) and
    /// leaves the game as an engineer does: the attached Tag's event 0x30,
    /// then vt+0xF8 UnInit (`0x0051A010..0x0051A02E`). Any other drops its
    /// destination (vt+0x480(NULL, 1)) and scatters from the building's
    /// GetCoords (vt+0x174(coord, 1, 1); `0x0051A03E..0x0051A061`).
    ///
    /// With Ares the arm follows [`Self::infiltrate_action`] (`100260D0`,
    /// hook `0x00519FF8`): Spy takes the `Agent=` arm, Sabotage plants
    /// through [`Self::infantry_per_cell_sabotage`] and is consumed once
    /// planted, and anything else is turned away.
    ///
    /// The common caller raises the Building's Entered1 before this gate.
    /// Consumption raises the spy's own48 synchronously before UnInit.
    fn infantry_per_cell_infiltrator_entry(
        &mut self,
        infantry_id: u64,
        building_id: u64,
        agent: bool,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<BuildingEntryResult, super::FrameAdvanceError> {
        let entered = BuildingEntryResult {
            return_before_foot: true,
            ..Default::default()
        };
        // Ares 3.0 100260D0 (hook 0x00519FF8): the shared classification
        // picks the arm; a Saboteur plants its charge.
        let action = rules.ares().then(|| {
            infiltrate_action(
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                infantry_id,
                building_id,
                rules,
            )
        });
        let agent = action.map_or(agent, |action| action == InfiltrateAction::Spy);
        let consumed = if agent {
            if let Some(owner) = self
                .substrate
                .entities
                .get(infantry_id)
                .map(|infantry| infantry.owner())
            {
                infiltrate_building(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &mut self.houses,
                    &self.reveal_viewers,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &mut self.map.native_allocated_cell_cursor,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &mut self.super_weapons,
                    &self.trigger_runtime,
                    building_id,
                    owner,
                    rules,
                );
                if rules.phobos() {
                    let launch = self
                        .substrate
                        .entities
                        .get(building_id)
                        .and_then(|building| {
                            let object = self.interner.object_type(building.type_ref(), rules)?;
                            if !object.phobos_spy_effect_custom() {
                                return None;
                            }
                            let victim_owner = building.owner();
                            let (width, height) = object.foundation.dimensions();
                            Some((
                                victim_owner,
                                (
                                    building.position.rx().saturating_add(width / 2),
                                    building.position.ry().saturating_add(height / 2),
                                ),
                                object.spy_effect_victim_super_weapon().map(str::to_owned),
                                object
                                    .spy_effect_infiltrator_super_weapon()
                                    .map(str::to_owned),
                            ))
                        });
                    if let Some((victim_owner, cell, victim_sw, infiltrator_sw)) = launch
                        && victim_owner != owner
                        && !self
                            .house_alliances
                            .is_allied(&self.interner, victim_owner, owner)
                    {
                        if let Some(name) = victim_sw {
                            crate::sim::superweapon::launch_named_from_trigger(
                                self,
                                rules,
                                victim_owner,
                                &name,
                                cell,
                                registry,
                                frame_effects,
                            );
                        }
                        if let Some(name) = infiltrator_sw {
                            crate::sim::superweapon::launch_named_from_trigger(
                                self,
                                rules,
                                owner,
                                &name,
                                cell,
                                registry,
                                frame_effects,
                            );
                        }
                    }
                }
                // Wasm module `SpiedBy` (stock 2) on the building, the spy
                // as `other`, before the spy leaves (`ext_modules::events`).
                if let Some(event) = ModuleEvent::infiltration(2, building_id, infantry_id) {
                    self.raise_module_event(rules, frame_effects, event);
                }
            }
            true
        } else {
            let planted = action == Some(InfiltrateAction::Sabotage)
                && infantry_per_cell_sabotage(
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.scenario_rng,
                    &self.receiver_fixture,
                    &mut self.sound_events,
                    &self.houses,
                    infantry_id,
                    building_id,
                    rules,
                );
            // The building's event 1 the plant left.
            self.apply_call_follow_ups(rules, frame_effects);
            if planted
                && let Some(meta) = ErrandEffectMeta::capture(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.house_alliances,
                    &self.fog,
                    self.map.resolved_terrain.as_ref(),
                    rules,
                    infantry_id,
                    building_id,
                )
            {
                self.raise_errand_effect_event(
                    rules,
                    frame_effects,
                    vera20k_wasm_ext_abi::triggers::EVENT_C4_PLANTED,
                    infantry_id,
                    building_id,
                    meta,
                );
            }
            planted
        };
        if consumed {
            self.dispatch_object_tag_event(
                infantry_id,
                48,
                Some(infantry_id),
                None,
                super::UninitContext::new(rules).with_effects(frame_effects),
            );
            self.uninit_with_context(
                infantry_id,
                super::UninitContext::new(rules).with_effects(frame_effects),
            );
            return Ok(entered);
        }
        self.turn_away_from_building(infantry_id, building_id, rules, registry, frame_effects)?;
        Ok(entered)
    }

    /// How PerCell2 turns an infantryman away from a building: the occupier
    /// arm (`0x005196DD..0x00519700`) and the building receiver
    /// (`0x00519EBB`, `0x00519EFC`, `0x00519FB9`, `0x0051A03E..0x0051A061`).
    /// SetDestination(NULL, 1) (vt+0x480), then
    /// [`Self::scatter_from_building`].
    pub(crate) fn turn_away_from_building(
        &mut self,
        infantry_id: u64,
        building_id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), super::FrameAdvanceError> {
        self.assign_null_destination(infantry_id, rules);
        self.apply_call_follow_ups(rules, frame_effects);
        self.scatter_from_building(infantry_id, building_id, rules, registry, frame_effects)
    }

    /// PerCell2's Scatter from a building's real GetCoords (vt+0x174(coord,
    /// 1, 1)), which does not Process. Its heading away from the building
    /// draws one Scenario `RandomRanged(0, 4)` (`0x0051D258..0x0051D2D4`).
    pub(crate) fn scatter_from_building(
        &mut self,
        infantry_id: u64,
        building_id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), super::FrameAdvanceError> {
        let Some(coord) =
            self.substrate
                .entities
                .get_with_status(building_id)
                .map(|(building, status)| {
                    crate::sim::movement::ground_pose::object_get_coords(
                        building,
                        status.on_bridge(),
                        self.map.resolved_terrain.as_ref(),
                    )
                })
        else {
            return Ok(());
        };
        self.infantry_scatter_from(
            infantry_id,
            (coord.x, coord.y),
            crate::sim::movement::ScatterFlags::new(true, true),
            rules,
            registry,
            frame_effects,
        )
        .map_err(|cause| {
            super::FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                infantry_id,
                cause,
            )
        })
    }

    /// BuildingClass::Update's shared C4/PostMortem expiry tail
    /// (`0x004401D2..0x00440358`). Called from the current Structure
    /// LogicVector visit, so the forced receiver and any nested DeathWeapon
    /// complete before the next live object is visited. Once the C4Timer
    /// runs out:
    /// - A bridge repair hut (`0x00440213..0x00440331`) collapses its bridge
    ///   (`0x00574000`, or the wooden `0x00574C20`; `bridge_orchestrator`,
    ///   which tells the frame's end) and lets its charge go (`+0x6DF`,
    ///   C4AppliedBy `+0x540`). The hut takes no damage.
    /// - Any other building takes its own health as `C4Warhead=` damage
    ///   from C4AppliedBy, ignoring defenses (`0x00440333..0x00440358`), and
    ///   keeps the charge.
    pub(crate) fn tick_pending_building_detonation(
        &mut self,
        building_id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some((pending, health, bridge_hut, cell)) = self
            .substrate
            .entities
            .get_with_core(building_id)
            .and_then(|(building, core)| {
                let pending = building.building.pending_c4_detonation.pending()?;
                let object = self.interner.object_type(building.type_ref(), rules)?;
                Some((
                    pending,
                    core.health().current(),
                    object.bridge_repair_hut,
                    (building.position.rx(), building.position.ry()),
                ))
            })
        else {
            return;
        };
        if !pending.timer().expired(self.session.binary_frame() as i32) || health <= 0 {
            return;
        }
        let c4_event = pending.source_entity_id().and_then(|planter| {
            ErrandEffectMeta::capture(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                &self.house_alliances,
                &self.fog,
                self.map.resolved_terrain.as_ref(),
                rules,
                planter,
                building_id,
            )
            .map(|meta| (planter, meta))
        });

        if bridge_hut {
            crate::sim::world::bridge_orchestrator::dispatch_bridge_collapse_from_hut_with_overlay_registry(
                self,
                rules,
                cell,
                frame_effects,
            );
            if let Some(hut) = self.substrate.entities.get_mut_if_object_alive(building_id) {
                hut.building.pending_c4_detonation.cancel();
            }
            if let Some((planter, meta)) = c4_event {
                self.raise_errand_effect_event(
                    rules,
                    frame_effects,
                    vera20k_wasm_ext_abi::triggers::EVENT_C4_EXPLODED,
                    planter,
                    building_id,
                    meta,
                );
            }
            return;
        }

        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            building_id,
            health,
            0,
            pending
                .source_entity_id()
                .unwrap_or(crate::sim::combat::RAD_NO_ATTACKER),
            None,
            rule_handles(&self.rule_handles).c4,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        );
        self.commit_noncombat_aoe_receivers(
            rules,
            overlay_registry,
            &[crate::sim::combat::combat_aoe::AreaDamageReceiver::Entity(
                event,
            )],
            frame_effects,
        );
        if let Some((planter, meta)) = c4_event {
            self.raise_errand_effect_event(
                rules,
                frame_effects,
                vera20k_wasm_ext_abi::triggers::EVENT_C4_EXPLODED,
                planter,
                building_id,
                meta,
            );
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn tick_pending_building_detonation_for_test(
        &mut self,
        building_id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        self.tick_pending_building_detonation(building_id, rules, overlay_registry, frame_effects);
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
mod repair_notification_tests {
    use super::*;

    #[test]
    fn native_current_house_gates_repair_on_headless_restore() {
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        let other = sim.interner.intern("Russians");
        for id in [owner, other] {
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    id, 0, None, true, 0, 1,
                ));
        }
        sim.session.set_current_house_for_test(Some(owner));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "notification", 0);
        let restore = || {
            crate::sim::snapshot::GameSnapshot::load(&bytes)
                .unwrap()
                .sim
        };
        let hut = crate::sim::components::DriveCoord::cell(8, 8, 0).into();
        let mut restored = restore();
        assert_eq!(restored.session.current_house(), Some(owner));
        announce_bridge_repair(
            &restored.session,
            &mut restored.sound_events,
            &restored.houses,
            owner,
            (7, 8),
            hut,
        );
        assert!(
            matches!(
                restored.sound_events.last(),
                Some(SimSoundEvent::BridgeRepaired {
                    radar: Some(crate::sim::radar::RadarEventRequest {
                        event_type: crate::sim::radar::RadarEventType::BridgeRepaired,
                        rx: 7,
                        ry: 8,
                    }),
                    ..
                })
            ),
            "headless restore needs no app viewer bind"
        );

        let mut other_current = restore();
        other_current
            .session
            .set_current_house_for_test(Some(other));
        announce_bridge_repair(
            &other_current.session,
            &mut other_current.sound_events,
            &other_current.houses,
            owner,
            (7, 8),
            hut,
        );
        assert!(
            matches!(
                other_current.sound_events.last(),
                Some(SimSoundEvent::BridgeRepaired { radar: None, .. })
            ),
            "the spatial repair sound remains even when the native radar/EVA gate refuses"
        );
        assert_eq!(restored.state_hash(), other_current.state_hash());
        assert_eq!(
            crate::sim::world::sim_state_access::rng_state(
                &restored.scenario_rng,
                &restored.main_rng,
                &restored.mapgen_rng
            ),
            crate::sim::world::sim_state_access::rng_state(
                &other_current.scenario_rng,
                &other_current.main_rng,
                &other_current.mapgen_rng
            )
        );
    }

    #[test]
    fn offline_ai_does_not_take_the_human_repair_radar_dedup_slot() {
        let mut sim = Simulation::new();
        let ai = sim.interner.intern("Russians");
        let player = sim.interner.intern("Americans");
        for owner in [ai, player] {
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    owner, 0, None, false, 0, 0,
                ));
        }
        sim.houses
            .get_mut(&player)
            .unwrap()
            .set_player_control_for_test(true);
        let hut = crate::sim::components::DriveCoord::cell(8, 8, 0).into();
        announce_bridge_repair(
            &sim.session,
            &mut sim.sound_events,
            &sim.houses,
            ai,
            (7, 8),
            hut,
        );
        assert!(
            matches!(
                sim.sound_events.last(),
                Some(SimSoundEvent::BridgeRepaired { radar: None, .. })
            ),
            "an AI repair never reaches CreateRadarEvent, so it cannot dedupe the human's"
        );
        announce_bridge_repair(
            &sim.session,
            &mut sim.sound_events,
            &sim.houses,
            player,
            (7, 8),
            hut,
        );
        assert!(matches!(
            sim.sound_events.last(),
            Some(SimSoundEvent::BridgeRepaired { radar: Some(_), .. })
        ));
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    /// [`entry_click_action`] read from this world.
    pub fn entry_click_action_for_test(
        &self,
        actor_id: u64,
        target_id: u64,
        base: EntryBaseAction,
        rules: &RuleSet,
    ) -> Option<EntryClickAction> {
        entry_click_action(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.interner,
            &self.session,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            &self.ares_tunnels,
            actor_id,
            target_id,
            base,
            rules,
        )
    }
}
