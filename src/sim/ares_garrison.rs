//! Optional Ares urban combat and raidable garrisons
//! (`rules::ares_building_type`).
//!
//! - `CanBeOccupiedBy` and `Bunker.Raidable` admit occupiers
//!   (`BuildingClass_CanBeOccupied_SpecificOccupiers @ 10017060`, hook
//!   `0x00457D58`, in `passenger::can_dock_occupier_garrison`).
//! - An occupier entering a building of another house raids it
//!   (`InfantryClass_GarrisonBuilding_OccupierEntered @ 10017240`, hook
//!   `0x0052297F`): the building is the occupier's until it is empty again
//!   (`BuildingExt::ExtData::evalRaidStatus @ 100136C0`, after
//!   SellBuilding's ejection `0x004581CD`, KillOccupants `0x00458729` and a
//!   pass-through hit), and cannot be sold meanwhile (`10017200`, hook
//!   `0x004494D2`, in `production::can_sell_building`).
//! - A shot that snaps to a garrisoned building can pass through to one of
//!   its occupants (`BulletExt::ExtData::DamageOccupants @ 10019AC0`, from
//!   `BulletClass_Detonate @ 100536E0`, hook `0x0046920B`; see
//!   `combat::world_receiver`).
//!
//! - A selected trench's occupants move into a neighbouring trench of the
//!   same `IsTrench=` kind (#666): the Enter cursor and click over it
//!   (`100171B0`, hook `0x44725F`; `10016F60`, hook `0x443414`) raise the
//!   TrenchRedirectClick event (0x60, `1006A170`), whose handler
//!   (Networking_RespondToEvent `1006A540`) moves them
//!   (`BuildingExt::ExtData::canTraverseTo @ 10011690`,
//!   `doTraverseTo @ 100130E0`).
//!
//! RESIDUAL: the occupant's TechnoExt `GarrisonedIn` (`10017240` and
//! doTraverseTo write it) is not kept; nothing in 3.0 reads it. VERA's
//! occupant carrier link (`PassengerRole::set_inside_transport`) follows
//! the occupant instead.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{AresTrenchRedirectRecord, MegaMissionTarget};
use crate::sim::control_authority::CommandCapability;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::announce_building_capture;
use crate::sim::world::control_scope_for_source;
use crate::sim::world::{CallFollowUp, FrameEffects, Simulation};

/// A building's `OwnerBeforeRaid` (BuildingExt `+0x8`): the house it
/// belonged to before an occupier of another house raided it. Only this
/// module writes it.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct RaidState {
    owner_before_raid: Option<InternedId>,
}

impl RaidState {
    /// Whether the building is raided (`OwnerBeforeRaid` set).
    pub(crate) fn raided(self) -> bool {
        self.owner_before_raid.is_some()
    }

    /// Folded only while the building is raided.
    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(owner) = self.owner_before_raid {
            std::hash::Hash::hash(b"ares-owner-before-raid-v1", hasher);
            std::hash::Hash::hash(&owner, hasher);
        }
    }
}

/// `InfantryClass_GarrisonBuilding_OccupierEntered @ 10017240` (hook
/// `0x0052297F`, after the occupier joins the list, before the threat
/// refresh): an occupier of `occupier_owner` entering a building of
/// another house that is not already raided raids it, unless it is a
/// civilian building (TechLevel -1) of a `MultiplayPassive=` house, which
/// the original garrison reconciliation takes over. The building then
/// changes to the occupier's house with the capture announcement
/// (`SetOwningHouse(owner, true)`): the announcement here, the change
/// left for the world caller ([`CallFollowUp::ChangeOwner`]).
pub(crate) fn ares_occupier_entered(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    building_id: u64,
    occupier_owner: InternedId,
    rules: &RuleSet,
) {
    let Some(building) = entities.get(building_id) else {
        return;
    };
    let owner = building.owner();
    if owner == occupier_owner || building.seldom.ares.ares_raid.raided() {
        return;
    }
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return;
    };
    let civilian = type_tech_levels.get(object) == -1
        && houses
            .get(&owner)
            .is_some_and(|house| house.multiplay_passive());
    if civilian {
        return;
    }
    if let Some(building) = entities.get_mut(building_id) {
        building.seldom.ares.ares_raid.owner_before_raid = Some(owner);
    }
    announce_building_capture(
        &*entities,
        &mut *interner,
        session,
        &mut *sounds,
        houses,
        building_id,
        occupier_owner,
        rules,
    );
    call_follow_ups.push(CallFollowUp::ChangeOwner {
        id: building_id,
        owner: occupier_owner,
    });
}

/// `BuildingExt::ExtData::evalRaidStatus @ 100136C0`: an empty raided
/// building goes back to its house without an announcement
/// (`SetOwningHouse(owner, false)`), unless that house is defeated; it
/// is no longer raided either way. The owner change and the raid's end are
/// left for the world caller, in that order ([`CallFollowUp::ChangeOwner`],
/// [`CallFollowUp::RaidOver`]).
pub(crate) fn ares_eval_raid_status(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    houses: &Houses,
    building_id: u64,
) {
    let Some(building) = entities.get(building_id) else {
        return;
    };
    let Some(owner) = building.seldom.ares.ares_raid.owner_before_raid else {
        return;
    };
    if !building.passenger_role().occupants().is_empty() {
        return;
    }
    if houses.get(&owner).is_some_and(|house| !house.is_defeated()) {
        call_follow_ups.push(CallFollowUp::ChangeOwner {
            id: building_id,
            owner,
        });
    }
    call_follow_ups.push(CallFollowUp::RaidOver {
        building: building_id,
    });
}

/// evalRaidStatus's last write (`100136C0`): `building` is no longer raided
/// (OwnerBeforeRaid cleared).
pub(crate) fn end_raid(entities: &mut EntityStore, building: u64) {
    if let Some(building) = entities.get_mut(building) {
        building.seldom.ares.ares_raid.owner_before_raid = None;
    }
}

impl Simulation {
    /// `BuildingExt::ExtData::canTraverseTo @ 10011690`: the occupants of
    /// `source_id` may move into `target_id` when it is another building
    /// whose type is `CanBeOccupied=` (`+0x157B`) with fewer occupants than
    /// `MaxNumberOccupants=` (`+0x1580`), the source holds any, both types
    /// are trenches of one kind (sameTrench), and their Locations lie at
    /// most 256 leptons apart (a straight neighbour for 1x1 pieces). Ares
    /// tests no owner.
    pub fn ares_can_traverse_to(&self, source_id: u64, target_id: u64, rules: &RuleSet) -> bool {
        ares_can_traverse_to(
            &self.substrate.entities,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            source_id,
            target_id,
            rules,
        )
    }
}

/// `BuildingExt::ExtData::canTraverseTo @ 10011690`: the occupants of
/// `source_id` may move into `target_id` when it is another building
/// whose type is `CanBeOccupied=` (`+0x157B`) with fewer occupants than
/// `MaxNumberOccupants=` (`+0x1580`), the source holds any, both types
/// are trenches of one kind (sameTrench), and their Locations lie at
/// most 256 leptons apart (a straight neighbour for 1x1 pieces). Ares
/// tests no owner.
pub fn ares_can_traverse_to(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    source_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    ares_traversing_occupants(entities, interner, terrain, source_id, target_id, rules).is_some()
}

/// The same leading occupants are offered by the cursor and moved by the
/// receiver. VERA refuses an order that would move an attached slave.
fn ares_traversing_occupants<'w>(
    entity_store: &'w EntityStore,
    interner: &'w StringInterner,
    resolved_terrain: Option<&'w ResolvedTerrainGrid>,
    source_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> Option<&'w [u64]> {
    if source_id == target_id {
        return None;
    }
    let entities = entity_store;
    let source = entities.get(source_id)?;
    let target = entities.get(target_id)?;
    let structure = crate::map::entities::EntityCategory::Structure;
    if source.category() != structure || target.category() != structure {
        return None;
    }
    let source_type = interner.object_type(source.type_ref(), rules)?;
    let target_type = interner.object_type(target.type_ref(), rules)?;
    let occupants = source.passenger_role().occupants().ids();
    let free = i64::from(target_type.max_number_occupants)
        - i64::from(target.passenger_role().occupants().count());
    if free <= 0
        || occupants.is_empty()
        || !target_type.can_be_occupied
        || !source_type
            .building_type_ext()
            .same_trench(target_type.building_type_ext())
    {
        return None;
    }
    // CoordStruct::DistanceFrom (sqrt of the squared sum) <= 256.0: the
    // integer square compares the same.
    let terrain = resolved_terrain;
    let from = crate::sim::movement::ground_pose::object_location(source, terrain);
    let to = crate::sim::movement::ground_pose::object_location(target, terrain);
    let [dx, dy, dz] = [to.x - from.x, to.y - from.y, to.z - from.z].map(i64::from);
    if dx * dx + dy * dy + dz * dz > 256 * 256 {
        return None;
    }
    let moving = &occupants[..occupants.len().min(free as usize)];
    (!moving.iter().any(|&id| {
        entities
            .get(id)
            .is_some_and(|occupant| occupant.seldom.slave.owner().is_some())
    }))
    .then_some(moving)
}

impl Simulation {
    /// `BuildingExt::ExtData::doTraverseTo @ 100130E0`, past
    /// [`Self::ares_can_traverse_to`]: `min(free slots, occupants)` heads of
    /// `source_id`'s occupants move, in order, to the end of `target_id`'s;
    /// the source's firing index restarts at 0 once it reaches the count,
    /// and an emptied raided source goes back to its house (evalRaidStatus
    /// `100136C0`, inlined). Nothing is announced or refreshed: native
    /// leaves the cell threat (`0x0070F6E0`) and the target's raid state as
    /// they were.
    fn ares_do_traverse_to(
        &mut self,
        source_id: u64,
        target_id: u64,
        moved: usize,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        for _ in 0..moved {
            if !self.substrate.transfer_garrison_head(source_id, target_id) {
                break;
            }
        }
        if let Some(source) = self.substrate.entities.get_mut(source_id) {
            source
                .passenger_role_mut()
                .occupants_mut()
                .repair_fire_index();
        }
        ares_eval_raid_status(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.houses,
            source_id,
        );
        self.apply_call_follow_ups(rules, effects);
        true
    }
}

/// The TrenchRedirectClick (0x60) arm of Networking_RespondToEvent
/// (`1006A540`): the event's Cell (`TargetClass::As_Cell`) and source
/// Building (`As_Building`), then the building on that Cell
/// (`CellClass::GetBuilding`); canTraverseTo is asked again before
/// doTraverseTo. The event's House is not consulted. Answers whether
/// the occupants moved.
fn ares_trench_redirect_transfer(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    sender: Option<i8>,
    event: &AresTrenchRedirectRecord,
    rules: &RuleSet,
) -> Option<(u64, u64, usize)> {
    let (MegaMissionTarget::Cell { x, y }, MegaMissionTarget::Object { id }) =
        (event.target, event.source)
    else {
        return None;
    };
    let source_id = u64::try_from(id).ok()?;
    let target_id = occupancy.first_building_on_layer(
        u16::try_from(x).ok()?,
        u16::try_from(y).ok()?,
        crate::sim::movement::locomotor::MovementLayer::Ground,
    )?;
    let moving =
        ares_traversing_occupants(entities, interner, terrain, source_id, target_id, rules)?;
    if session.has_custom_control_grants() {
        let sender = sender?;
        // The same head prefix is admitted and moved. A retained pointer
        // awaiting expiry has no live actor to authorize.
        if moving.iter().any(|&id| {
            entities.get(id).is_some_and(|occupant| {
                !control_scope_for_source(session, houses, sender, occupant.owner())
                    .permits(CommandCapability::Tactical)
            })
        }) {
            return None;
        }
    }
    Some((source_id, target_id, moving.len()))
}

pub(crate) fn ares_trench_redirect_admits(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    sender: Option<i8>,
    event: &AresTrenchRedirectRecord,
    rules: &RuleSet,
) -> bool {
    ares_trench_redirect_transfer(
        occupancy, entities, interner, session, houses, terrain, sender, event, rules,
    )
    .is_some()
}

impl Simulation {
    pub(crate) fn ares_respond_to_trench_redirect(
        &mut self,
        sender: Option<i8>,
        event: &AresTrenchRedirectRecord,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some((source, target, moved)) = ares_trench_redirect_transfer(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            sender,
            event,
            rules,
        ) else {
            return false;
        };
        self.ares_do_traverse_to(source, target, moved, rules, effects)
    }
}

/// `BuildingClass_CanBeOccupied_SpecificOccupiers @ 10017060` (hook
/// `0x00457D58`), past the original's type, mission, playfield and warp
/// tests: an `Occupier=` infantryman of a type the building's
/// `CanBeOccupiedBy` admits may enter when the building is not full and he
/// is eligible (not mind-controlled, and for a civilian TechLevel -1
/// building, not at red health), and the building is his house's, of a
/// `MultiplayPassive=` house (`passive`), or `Bunker.Raidable` and empty.
pub(crate) fn occupier_admitted(
    type_tech_levels: &TypeTechLevels,
    passenger: &crate::sim::game_entity::GameEntity,
    building: &crate::sim::game_entity::GameEntity,
    passenger_obj: &crate::rules::object_type::ObjectType,
    building_obj: &crate::rules::object_type::ObjectType,
    occupants: i32,
    passive: bool,
    red_health: bool,
) -> bool {
    let ext = building_obj.building_type_ext();
    if !passenger_obj.occupier || !ext.can_be_occupied_by(&passenger_obj.id) {
        return false;
    }
    let full = occupants as u32 == building_obj.max_number_occupants;
    let ineligible = (type_tech_levels.get(building_obj) == -1 && red_health)
        || passenger.seldom.mind_control.is_mind_controlled();
    if full || ineligible {
        return false;
    }
    passenger.owner() == building.owner() || passive || (ext.bunker_raidable && occupants == 0)
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_garrison_tests.rs"]
mod tests;
