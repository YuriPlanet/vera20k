//! Robot Tanks and their Robot Control Center: while a house has an
//! operational `PowersUnit=` building, its vehicles of that type work; when
//! it has none, its `PoweredUnit=` vehicles go offline (Techno `+0x1C8`,
//! [`Deactivation`]).
//!
//! gamemd-derived (instruction reading; YR 1.001):
//! - the house's count of powered centers (House `+0x2D8`) and each
//!   building's share in it (`+0x662`): the `PowersUnit=` arms of
//!   BuildingClass's operational-edge dispatcher (`0x004549B0`: on at
//!   `0x004549D1..0x004549F3`, off at `0x00454B16..0x00454B38`, both ahead of
//!   its other work), and Removed_From_Game's copy of LostPoweredCenter
//!   (`0x0050263B..0x00502776`). Added_To_Game never counts, so a center
//!   taken over while working counts for its new house only after its next
//!   off and on edge;
//! - `HouseClass::RobotTanksBackOnline @ 0x0050E010` and `LostPoweredCenter
//!   @ 0x0050E0E0`: the count's first and last center walk the TechnoClass
//!   array from its last entry and Reactivate or Deactivate each object the
//!   house owns whose type is the building's `PowersUnit=` and that is not in
//!   limbo. Any match speaks `EVA_RobotTanksBackOnline` /
//!   `EVA_RobotTanksOffline` for the player;
//! - `TechnoClass::Deactivate @ 0x0070FC90` and `Reactivate @ 0x0070FBE0`;
//! - the Unit's cell arrival (`UnitClass::Per_Cell_Process`
//!   `0x00739F21..0x00739F59`): a `PoweredUnit=` vehicle whose house has no
//!   powered center (`HouseClass @ 0x0050E1B0`) goes offline when no building
//!   stands in its cell. Hover runs it at each step before it leaves the
//!   cell (`TryAdvancePathStep`, `0x00515A1C`) and then claims the next
//!   cell; Stop_Moving (`0x00516320`) keeps the head, and its height keeps
//!   it powered (`0x00516C70`) as it settles, so it drifts toward that head
//!   until it touches down (from a standing start, inside its own cell).
//!   Arrival never brings one back;
//! - the sparks an offline Unit throws (`UnitClass::AI`
//!   `0x007360C9..0x007361A4`).
//!
//! Readers of the latch: control (`TechnoClass::IsControllable`,
//! `0x00700CBC`), the band, type and N/M selection prefix
//! (`CanBeSelectedNow`, `0x006FC041`; a click still selects it), the fire
//! error (`0x006FC117`, ILLEGAL), the select voice (`0x00708EFD`) and the
//! voxel draw (`0x0073C143`, half intensity). Deactivate's Power_Off spins a
//! Hover down (`movement::hover`) and a moving Fly (`world::fly_orders`),
//! and a warp ends the hover of a
//! `PoweredUnit=` type whose house has no powered center (`0x00718864`,
//! `movement::teleport_chrono`).
//!
//! Ledger: Deactivate draws twice from the Scenario stream through Hover's
//! Power_Off when its Is_Powered holds (`0x00516C70`: the powered byte,
//! which a working tank keeps, or any height) and it is neither sleeping
//! nor entering, and twice through Fly's (`0x004CFD20`) for a moving Fly,
//! whose second Stop_Moving may draw again (Find_Attack_Cell) and writes a
//! new destination; an offline Unit draws twice on each of its spark frames. Timers: the
//! mission and destination timers ResetOrdersToGuard writes. Detaches: none.
//! `tools/robot_offline_oracle.py` executes Hover's Power_Off and the spark
//! arm (`powered_unit_tests`).
//!
//! RESIDUALS:
//! - TechnoClass::Array order stands on stable-id order (construction order),
//!   as in `world::house_defeat`.
//! - The EVA gate's campaign arm (GameMode 0: `IsHumanPlayer` or
//!   `PlayerControl`, `0x0050E098..0x0050E0AC`) is the app's local-player
//!   test, which is the multiplayer arm (`0x0050E0B0`). Trigger: a campaign
//!   house the player controls loses its center. Effect: no line.
//! - The three EVA sites also require the game to be active (`0x00A8E9A0`)
//!   and no scenario initialization under way (`0x00A8E7AC`,
//!   `0x0050E088..0x0050E0C4`); the walks push the line without them.
//!   Retail `evamd.ini` has both lines, but no retail campaign gives such a
//!   house a center (`app::match_runtime::sound_dispatch`).

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_power::ares_update_factory_queues;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::{DescendingIds, EntityStore};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::retask::reset_orders_to_guard;
use crate::sim::movement::ground_pose::object_location;
use crate::sim::movement::locomotion::power::locomotor_power_off;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::powered_by::ares_is_powered;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vehicle_theft::ares_is_operated;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::construct_spotlight;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::object_deselect;
use crate::sim::world::techno_select;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};

/// String `0x00824E4C`.
pub(crate) const EVA_ROBOT_TANKS_OFFLINE: &str = "EVA_RobotTanksOffline";
/// String `0x00824FE4`.
pub(crate) const EVA_ROBOT_TANKS_BACK_ONLINE: &str = "EVA_RobotTanksBackOnline";

/// A `PowersUnit=` building's share in its house's powered centers,
/// `BuildingClass+0x662`: the operational edge counts it on and off
/// (`0x004549D1..0x004549F3`, `0x00454B16..0x00454B38`) and
/// Removed_From_Game stops it counting (`0x0050269F`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct PoweredCenter {
    counted: bool,
}

impl PoweredCenter {
    /// The building counts among its house's powered centers.
    pub const fn is_counted(self) -> bool {
        self.counted
    }

    /// Install a fixture's share.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, counted: bool) {
        self.counted = counted;
    }
}

/// `TechnoClass+0x1C8`: offline for want of a powering building (a Robot
/// Tank). `TechnoClass::Deactivate @ 0x0070FC90` raises it and `Reactivate @
/// 0x0070FBE0` clears it; selection, orders, fire, the select voice and the
/// voxel draw read it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Deactivation {
    offline: bool,
}

impl Deactivation {
    /// The object is offline.
    pub const fn is_offline(self) -> bool {
        self.offline
    }

    /// Install a fixture's state.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, offline: bool) {
        self.offline = offline;
    }
}

/// The `PowersUnit=` arms of the operational-edge dispatcher
/// (`0x004549B0`), which run before the rest of it: coming online, an
/// uncounted building counts and calls RobotTanksBackOnline
/// (`0x004549D1..0x004549F3`); going offline, a counted one stops
/// counting and calls LostPoweredCenter (`0x00454B16..0x00454B38`).
/// Leaves the follow-ups (and EVA line behind them) for the caller.
pub(crate) fn powered_center_edge(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    operational: bool,
    rules: &RuleSet,
) {
    let Some(building) = substrate.entities.get(id) else {
        return;
    };
    let Some(powers_unit) = interner
        .object_type(building.type_ref(), rules)
        .and_then(|object| object.powers_unit.as_deref())
    else {
        return;
    };
    if building.building.building_powered_center.is_counted() == operational {
        return;
    }
    let owner = building.owner();
    substrate
        .entities
        .get_mut(id)
        .expect("same building")
        .building
        .building_powered_center
        .counted = operational;
    if operational {
        let reactivated = house_gained_powered_center(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            object_placement_scope,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            map,
            ares_firestorm,
            ares_tunnels,
            triggers,
            owner,
            powers_unit,
            rules,
        );
        // RobotTanksBackOnline's line, behind the last Reactivate.
        if reactivated {
            substrate.call_follow_ups.push(CallFollowUp::HouseEva {
                owner,
                event: EVA_ROBOT_TANKS_BACK_ONLINE,
            });
        }
    } else {
        house_lost_powered_center(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            interner,
            houses,
            owner,
            Some(powers_unit),
        );
    }
}

/// Removed_From_Game's arm (`0x0050263B..0x00502776`): a counted
/// `PowersUnit=` Building stops counting (`0x0050269F`), then
/// LostPoweredCenter's body runs inline, its notes left for the caller.
pub(super) fn powered_center_removed(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &mut Houses,
    id: u64,
    rules: &RuleSet,
) {
    let Some(building) = entities.get(id) else {
        return;
    };
    if building.category() != EntityCategory::Structure
        || !building.building.building_powered_center.is_counted()
    {
        return;
    }
    let owner = building.owner();
    let unit_type = interner
        .object_type(building.type_ref(), rules)
        .and_then(|object| object.powers_unit.as_deref());
    entities
        .get_mut(id)
        .expect("same building")
        .building
        .building_powered_center
        .counted = false;
    house_lost_powered_center(
        &*entities,
        call_follow_ups,
        interner,
        houses,
        owner,
        unit_type,
    );
}

/// `HouseClass::RobotTanksBackOnline @ 0x0050E010`: the first powered
/// center Reactivates the house's `unit_type` objects. Whether one matched,
/// for its caller to play the EVA line once their notes have applied.
///
/// Sim-scale deviation (notes wait for the world caller): every object's
/// vetoes and ResetOrdersToGuard run before the first object's notes and
/// its [`CallFollowUp::ReactivateTail`] apply; the vetoes read the
/// object, its passengers, its PoweredBy scan and the house's centers, and
/// each object's notes act on that object, so the next Reactivate reads
/// only its own. The EVA line still follows them all.
fn house_gained_powered_center(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    owner: InternedId,
    unit_type: &str,
    rules: &RuleSet,
) -> bool {
    let Some(house) = houses.get_mut(&owner) else {
        return false;
    };
    if house.gain_powered_center() != 1 {
        return false;
    }
    let mut units = PoweredUnits::new(owner, unit_type);
    let mut matched = false;
    while let Some(id) = units.next(&substrate.entities, &*interner) {
        techno_reactivate(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            object_placement_scope,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            &*houses,
            map,
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        matched = true;
    }
    matched
}

/// `HouseClass::LostPoweredCenter @ 0x0050E0E0`: losing the last
/// powered center Deactivates the house's `unit_type` objects, then
/// plays RobotTanksOffline when one matched. The Deactivates and the
/// line are its last acts: they wait for the caller, in that order
/// ([`CallFollowUp::Deactivate`], [`CallFollowUp::HouseEva`]).
///
/// Sim-scale deviation (notes wait for the world caller): the walk reads
/// every later object before the first Deactivate applies. It reads
/// their existence, owner, type and Limbo, which a Deactivate leaves
/// alone: it acts on its own object (orders, selection, locomotor, latch,
/// Ares's light and factory queues), and one that dies of it is skipped
/// by the dead rule as the walk would. The Deactivates and their draws
/// keep their order.
fn house_lost_powered_center(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &mut Houses,
    owner: InternedId,
    unit_type: Option<&str>,
) {
    let Some(house) = houses.get_mut(&owner) else {
        return;
    };
    if house.lose_powered_center() != 0 {
        return;
    }
    let Some(unit_type) = unit_type else {
        return;
    };
    let mut units = PoweredUnits::new(owner, unit_type);
    let mut matched = false;
    while let Some(id) = units.next(entities, interner) {
        call_follow_ups.push(CallFollowUp::Deactivate { id });
        matched = true;
    }
    if matched {
        call_follow_ups.push(CallFollowUp::HouseEva {
            owner,
            event: EVA_ROBOT_TANKS_OFFLINE,
        });
    }
}

impl Simulation {
    /// `HouseClass @ 0x0050E1B0`: the house counts a powered center.
    #[cfg(test)]
    pub(crate) fn has_powered_center(&self, owner: InternedId) -> bool {
        has_powered_center(&self.houses, owner)
    }
}

/// The walk both edges share (`0x0050E039..0x0050E081`,
/// `0x0050E104..0x0050E14C`): the TechnoClass array from its last entry,
/// its count read once, giving each object `owner` owns whose type is the
/// UnitType `unit_type` names (`FindOrAllocate` matches names without case)
/// and that is not in limbo. The callers play their line only when it gave
/// one. Each step reads the store again, as each visit may change it.
struct PoweredUnits<'t> {
    units: DescendingIds,
    owner: InternedId,
    unit_type: &'t str,
}

impl<'t> PoweredUnits<'t> {
    fn new(owner: InternedId, unit_type: &'t str) -> Self {
        Self {
            units: EntityStore::descending_ids(|category| category == EntityCategory::Unit),
            owner,
            unit_type,
        }
    }

    fn next(&mut self, entities: &EntityStore, interner: &StringInterner) -> Option<u64> {
        while let Some(id) = self.units.next(entities) {
            let Some((entity, status)) = entities.get_with_status(id) else {
                continue;
            };
            if entity.owner() == self.owner
                && interner
                    .resolve(entity.type_ref())
                    .eq_ignore_ascii_case(self.unit_type)
                && !status.in_limbo()
            {
                return Some(id);
            }
        }
        None
    }
}

/// `HouseClass @ 0x0050E1B0`: the house counts a powered center.
pub fn has_powered_center(houses: &Houses, owner: InternedId) -> bool {
    houses
        .get(&owner)
        .is_some_and(|house| house.has_powered_center())
}

impl Simulation {
    /// `TechnoClass::Deactivate @ 0x0070FC90`. A tethered object (`+0x418`)
    /// whose radio contact is the building in its cell stays as it is
    /// (`0x0070FC97..0x0070FCCA`). Otherwise: ResetOrdersToGuard (vt+0x3D0),
    /// Deselect (vt+0x150), a Foot's ILocomotion Power_Off, its type's
    /// `DeactivateSound=` where it stands unless it was already offline
    /// (`0x0070FD0E..0x0070FD5D`), and the latch (`0x0070FD62`).
    ///
    /// Ares replaces the body (`1004CDC0`, hook `0x70FC90`, resuming at the
    /// return `0x70FD6E`): the same steps, but no sound while the
    /// IKnowWhatImDoing mutex (`0xA8E7AC`, the object placement scope) is
    /// raised, and on the transition the light goes and a Building refreshes
    /// its factory queues (`10013250`).
    pub(crate) fn techno_deactivate(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let ares = rules.ares_form();
        let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
            return;
        };
        if entity.seldom.tether.partner().is_some()
            && let Some(contact) = entity.seldom.radio_contacts.slot(0)
            && self.substrate.occupancy.first_building_on_layer(
                entity.position.rx(),
                entity.position.ry(),
                MovementLayer::Ground,
            ) == Some(contact)
        {
            return;
        }
        let foot = entity.category().is_foot();
        let was_offline = status.is_offline();
        reset_orders_to_guard(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        object_deselect(
            &mut self.substrate.entities,
            &mut self.lifecycle_outputs,
            id,
        );
        if foot {
            locomotor_power_off(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &mut self.scenario_rng,
                &mut self.lifecycle_test_events,
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                self.map.path_grid.as_deref(),
                &self.map.resolved_terrain,
                self.map.overlay_grid.as_ref(),
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        let quiet = ares_activation_sound_mutex(self.object_placement_scope_depth(), rules);
        Self::latch_deactivated(
            &self.interner,
            &mut self.substrate,
            &mut self.sound_events,
            id,
            true,
            quiet,
            rules,
        );
        if ares && !was_offline {
            // Ares Deactivate1004CE21..1004CE72 removes the owned light
            // only on the transition. The parent and its cargo survive.
            self.destroy_spotlight_for_parent(
                id,
                crate::sim::world::UninitContext::new(rules).with_effects(effects),
            );
            // Then a Building's factory queues (`10013250`): an offline
            // factory no longer serves its production.
            ares_update_factory_queues(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
    }

    /// Both Ares power loss (EnableEMPEffect2 10062980, Select at 10062A92) and the
    /// first EMP hit (enableEMPEffect 10062B40, Select at 10062C46) save a Building's
    /// Focus across Deactivate. A previously selected victim receives a full
    /// TechnoClass::Select with the voice latch off before Focus is restored.
    pub(crate) fn ares_deactivate_with_reselection(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let selected = entity.seldom.selection.is_selected();
        let focus =
            (entity.category() == EntityCategory::Structure).then(|| entity.archive_target());
        self.techno_deactivate(id, rules, effects);
        if selected {
            let mut silent = effects.without_selection_voice();
            let context = crate::sim::world::UninitContext::new(rules).with_effects(&mut silent);
            techno_select(
                &mut self.substrate.entities,
                &self.substrate.spawn_managers,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_outputs,
                &self.houses,
                id,
                context,
            );
            self.apply_call_follow_ups(rules, &mut silent);
        }
        if let Some(focus) = focus
            && let Some(entity) = self.substrate.entities.get_mut(id)
        {
            entity.set_archive_target(focus);
        }
    }
}

/// Ares Activate `1004CCB0` and Deactivate `1004CDC0` play the type's
/// sound only while IKnowWhatImDoing (`0xA8E7AC`) is clear; stock
/// `0x0070FBE0`/`0x0070FC90` have no such test.
fn ares_activation_sound_mutex(object_placement_scope_depth: u32, rules: &RuleSet) -> bool {
    rules.ares() && object_placement_scope_active(object_placement_scope_depth)
}

/// Ares TechnoUpdate1004B439..1004B526, ordinary Foot branch. Operator
/// membership is derived by its existing owner; transitions use the same
/// Deactivate/Reactivate owners as power and EMP recovery.
pub(crate) fn update_ares_operator_operability(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let (offline, powered, operated) = {
        let Some((actor, status)) = entities.get_with_status(id) else {
            return;
        };
        if !actor.category().is_foot()
            || entity_object_type(interner, actor, rules).is_none_or(|kind| {
                matches!(
                    kind.driver_rules().operator(),
                    crate::rules::ares_driver::OperatorRequirement::None
                )
            })
        {
            return;
        }
        let Some(terrain) = resolved_terrain else {
            return;
        };
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let cell = crate::sim::movement::ground_pose::query_object_cell(
            &cells,
            crate::sim::movement::ground_pose::object_location(
                actor,
                status.on_bridge(),
                Some(terrain),
            ),
        );
        let (rx, ry) = cells.coord(cell);
        //1004B459/468: a Foot inside a building skips this update.
        if u16::try_from(rx)
            .ok()
            .zip(u16::try_from(ry).ok())
            .is_some_and(|(rx, ry)| {
                occupancy
                    .first_building_on_layer(rx, ry, MovementLayer::Ground)
                    .is_some()
            })
        {
            return;
        }
        let Some(powered) = crate::sim::movement::motion_query::is_powered(
            actor,
            status.on_bridge(),
            Some(&cells),
        ) else {
            return;
        };
        (
            status.is_offline(),
            powered,
            ares_is_operated(entities, interner, id, rules),
        )
    };
    // Deactivate and Reactivate are this update's last acts: left for
    // the world caller ([`CallFollowUp::Deactivate`],
    // [`CallFollowUp::Reactivate`]), which makes them when its
    // call returns.
    if !operated {
        if !offline {
            call_follow_ups.push(CallFollowUp::Deactivate { id });
        }
    } else if powered == offline || offline {
        //1004B4ED..1004B526 also repairs a mismatched locomotor power bit.
        // Reactivate itself owns the EMP, power-source and Operator vetoes.
        call_follow_ups.push(CallFollowUp::Reactivate { id });
    }
}

/// Ares TechnoClass_Update1004B320's Deactivated Unit block, after the
/// operator update: a Unit with a NavCom, held by no Magnetron (+2B0),
/// whose locomotor still moves (ILocomotion+10) drops the destination
/// (vt+0x480(0, 1)) and stops its driver (vt+0x500), both left as notes
/// in that order.
pub(crate) fn stop_ares_deactivated_unit_driving(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    id: u64,
    rules: &RuleSet,
) {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return;
    };
    if !status.is_offline()
        || entity.category() != EntityCategory::Unit
        || entity.navigation.nav_com().is_none()
        || entity.lift().source().is_some()
        || crate::sim::movement::motion_query::is_moving(entity) != Some(true)
    {
        return;
    }
    if let Err(cause) = crate::sim::mission::authority::leave_destination_represented(
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        None,
        rules,
        false,
    ) {
        log::warn!("Deactivated unit {id} destination: {cause}");
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::StopDriver { id });
}

/// `TechnoClass::Reactivate @ 0x0070FBE0`: ResetOrdersToGuard
/// (vt+0x3D0), a Foot's ILocomotion Power_On (the base `0x0055A8F0` in
/// every family), its type's `ActivateSound=` where it stands if it was
/// offline (`0x0070FC18..0x0070FC68`), and the latch cleared
/// (`0x0070FC6D`, `0x0070FC7A`).
///
/// Ares replaces the body (`1004CCB0`, hook `0x70FBE0`, resuming at the
/// return `0x70FC85`): its vetoes below, then the same steps, no sound
/// under the IKnowWhatImDoing mutex, and on the transition the light
/// and a Building's factory queue refresh (`10013250`).
///
/// This runs the vetoes and ResetOrdersToGuard, and leaves the rest
/// (`0x0070FC00..0x0070FC7A`, Ares's light and queues) as a
/// [`CallFollowUp::ReactivateTail`] behind the notes ResetOrdersToGuard
/// leaves (the null destination setter's, then the Target clear), so they
/// apply first, as gamemd makes them before Power_On: Fly's Move_To
/// refuses the re-target while its owner is unpowered (`0x004CCD35`).
pub(crate) fn techno_reactivate(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) {
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return;
    };
    // Installed Ares Activate1004CCB0 replaces70FBE0 and vetoes before
    // ResetOrders/Power_On/sound. Keep this admission in the shared owner:
    // House50E010's power-center recovery also calls this function.
    if rules.ares_form() {
        // vt+0x37C: Techno70EFD0 tests signed +504 > 0, Unit746C90 also
        // a running DeathFrames= counter.
        if entity.is_under_emp(
            substrate
                .entities
                .unit_death_counter(id)
                .unwrap_or_default(),
        ) {
            return;
        }
        //100454F0: a PoweredUnit= center or the PoweredBy source.
        if !ares_is_powered(&substrate.entities, &*interner, houses, id, rules) {
            return;
        }
        // Activate1004CCE2..1004CCF4 applies this after power admission.
        if !ares_is_operated(&substrate.entities, &*interner, id, rules) {
            return;
        }
    }
    let was_offline = status.is_offline();
    reset_orders_to_guard(
        playfield_bounds,
        playfield_size_height,
        &mut *substrate,
        &mut *interner,
        terrain_objects,
        session,
        debug_tools,
        object_placement_scope,
        &mut *rng,
        fog,
        alliances,
        &mut *lifecycle_test_events,
        &mut *sounds,
        teams,
        houses,
        map,
        ares_firestorm,
        ares_tunnels,
        triggers,
        id,
        rules,
    );
    // The mutex as it stands for this call, which the tail reads.
    substrate
        .call_follow_ups
        .push(CallFollowUp::ReactivateTail {
            id,
            was_offline,
            placement_depth: object_placement_scope.depth(),
        });
}

/// The rest of [`techno_reactivate`] after ResetOrdersToGuard
/// ([`CallFollowUp::ReactivateTail`]): a Foot's Power_On, the
/// `ActivateSound=` and the latch (`0x0070FC00..0x0070FC7A`), then, with
/// Ares on the transition, the light and the factory queues. The
/// IKnowWhatImDoing mutex is `placement_depth`, read when Reactivate began.
pub(crate) fn techno_reactivate_tail(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    map: &WorldMap,
    id: u64,
    was_offline: bool,
    placement_depth: u32,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get_mut(id) else {
        return;
    };
    if entity.category().is_foot()
        && let Some(locomotor) = entity.locomotor.as_mut()
    {
        locomotor.power_on();
    }
    let quiet = ares_activation_sound_mutex(placement_depth, rules);
    Simulation::latch_deactivated(
        interner,
        &mut *substrate,
        &mut *sounds,
        id,
        false,
        quiet,
        rules,
    );
    if rules.ares_form() && was_offline {
        // Ares Activate1004CD1E..1004CD85 recreates the light after
        // clearing Deactivated, through the same construction owner.
        construct_spotlight(
            &mut *substrate,
            interner,
            terrain_objects,
            placement_depth,
            native_unique_ids_slot,
            lifecycle_test_events,
            projectiles,
            waves,
            map.resolved_terrain.as_ref(),
            &map.shared_cell_dummy,
            map.smudge_grid.as_ref(),
            session.binary_frame(),
            id,
            rules,
        );
        // Then a Building's factory queues (`10013250`): a factory back
        // online resumes a system hold.
        ares_update_factory_queues(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            interner,
            id,
            rules,
        );
    }
}

impl Simulation {
    /// The two bodies' tails: the type's sound for a change of state, at the
    /// object's Location, unless `quiet` (the Ares mutex), then the latch.
    /// `TechnoClass::Deactivate @ 0x0070FC90` (`0x0070FD0E..0x0070FD62`) and
    /// `TechnoClass::Reactivate @ 0x0070FBE0` (`0x0070FC18..0x0070FC7A`).
    fn latch_deactivated(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        id: u64,
        deactivated: bool,
        quiet: bool,
        rules: &RuleSet,
    ) {
        let Some((entity, status)) = substrate.entities.get_with_status(id) else {
            return;
        };
        if status.is_offline() != deactivated
            && !quiet
            && let Some(object) = interner.object_type(entity.type_ref(), rules)
            && let Some(sound) = if deactivated {
                object.deactivate_sound.as_deref()
            } else {
                object.activate_sound.as_deref()
            }
        {
            sound_events.emit(SimSoundEvent::voc_at(
                rules.sound_name(sound),
                &entity.position,
            ));
        }
        substrate
            .entities
            .status_mut(id)
            .expect("same object")
            .deactivated_mut()
            .offline = deactivated;
    }
}

/// `UnitClass::Per_Cell_Process`'s arm for a cell arrival
/// (`0x00739F21..0x00739F59`): a `PoweredUnit=` type whose house has no
/// powered center Deactivates when no building stands in its cell
/// (`Look_up_building_in_cell @ 0x0047C520` on its cell's ground list).
pub(crate) fn powered_unit_arrival(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if !interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.powered_unit)
        || has_powered_center(houses, entity.owner())
        || occupancy
            .first_building_on_layer(
                entity.position.rx(),
                entity.position.ry(),
                MovementLayer::Ground,
            )
            .is_some()
    {
        return;
    }
    // Left for the world caller ([`CallFollowUp::Deactivate`]), which
    // makes it when its call returns.
    call_follow_ups.push(CallFollowUp::Deactivate { id });
}

/// `UnitClass::AI @ 0x007360C9..0x007361A4`, its first block: an offline
/// Unit throws a `DefaultSparkSystem=` system on the frames where
/// `x / 10 + (y / 10 << 16) + Frame + its ID` (Location, signed
/// divisions, wrapping sums; `Fetch_ID` through `+4`, vt+0x10) is a
/// multiple of 30. Two Scenario draws in `[-100, 100]` offset it, the
/// first in Y and the second in X, at the Location's Z.
pub(crate) fn deactivated_unit_sparks(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return;
    };
    if !status.is_offline() {
        return;
    }
    let location = object_location(entity, status.on_bridge(), terrain);
    let phase = (location.x / 10)
        .wrapping_add((location.y / 10) << 16)
        .wrapping_add(binary_frame as i32)
        .wrapping_add(entity.native_unique_id());
    if phase % 30 != 0 {
        return;
    }
    // Ares UnitClass_Update_Deactivated1004CFD0 (hook736135) skips the
    // draws and the sparks while IsPowered100454F0 holds: EMP and
    // Operator victims do not sparkle.
    if rules.ares_form() && ares_is_powered(&substrate.entities, interner, houses, id, rules) {
        return;
    }
    let dy = rng.next_range_i32_inclusive(-100, 100);
    let dx = rng.next_range_i32_inclusive(-100, 100);
    let Some(system) = rules
        .combat_damage
        .default_spark_system
        .as_deref()
        .and_then(|name| rules.ps_type_id_by_name(name))
    else {
        return;
    };
    spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        terrain,
        smudge_grid,
        alpha_shapes,
        system,
        glam::IVec3::new(
            location.x.wrapping_add(dx),
            location.y.wrapping_add(dy),
            location.z,
        ),
        None,
        None,
        glam::IVec3::ZERO,
        None,
        rules,
    );
}

impl Simulation {
    /// The applier's call of [`techno_reactivate`]
    /// ([`CallFollowUp::Reactivate`](crate::sim::world::CallFollowUp::Reactivate)),
    /// out of line: its owners would widen the applier's frame, which the
    /// 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn techno_reactivate(&mut self, id: u64, rules: &RuleSet) {
        techno_reactivate(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            rules,
        );
    }

    /// The applier's call of [`techno_reactivate_tail`]
    /// ([`CallFollowUp::ReactivateTail`]), out of line for the same frame.
    #[inline(never)]
    pub(crate) fn techno_reactivate_tail(
        &mut self,
        id: u64,
        was_offline: bool,
        placement_depth: u32,
        rules: &RuleSet,
    ) {
        techno_reactivate_tail(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &self.session,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &self.map,
            id,
            was_offline,
            placement_depth,
            rules,
        );
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "powered_unit_tests.rs"]
mod tests;

#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    /// [`Self::techno_deactivate`] outside the frame that would call it.
    pub fn techno_deactivate_for_test(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        self.techno_deactivate(id, rules, effects);
    }

    /// [`Self::techno_reactivate`] outside the frame that would call it.
    pub fn techno_reactivate_for_test(&mut self, id: u64, rules: &RuleSet) {
        self.techno_reactivate(id, rules)
    }
}
