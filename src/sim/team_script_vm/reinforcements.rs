//! Action4/7 Team creation, with the existing VM, Techno constructor, class
//! Unlimbo, admission and destructor owners. Original YR1.001:
//! CreateTeam6F09C0, SpawnReinforcements65D8E0, CreateMembers65DD30 and
//! PlaceMembers65E010. Executable controls: tools/spatial_oracle/team_creation.
//!
//! Normal TaskForce and Full hover-transport chains share construction,
//! membership, cargo, placement and scalar cleanup owners. Droppod uses the
//! existing paradrop carrier/flight/departure owners. Full mineral storage uses
//! the existing miner hold; other four-slot float storage refuses explicitly. Team
//! retention of an off-map Dummy Cell identity remains a TeamTarget residual.

use crate::sim::team_script_vm::passes::TeamRosterVm;
use super::{TeamTarget, TeamTypeHouse};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::ruleset::general::DropshipDeliveryMode;
use crate::rules::tiberium_type::TiberiumTypeId;
use crate::sim::components::DriveCoord;
use crate::sim::dropship_loadout::{DropshipDelivery, LoadoutType};
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::miner::CargoBale;
use crate::sim::mission::MissionType;
use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
use crate::sim::movement::tunnel_movement::TUNNEL_DEPTH_Z;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::actions::canonical_team_cell;
use crate::sim::team_script_vm::actions::team_air_transports;
use crate::sim::team_script_vm::team_ai::team_target_coord;
use crate::sim::tiberium::resource_type_for_tiberium_slot;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::attach_team_trigger_tag;
use crate::sim::world::ObjectPlacementScope;
use crate::sim::world::WorldMap;
use crate::sim::world::house_by_country_index;
use crate::sim::world::house_by_trigger_selector;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::map_cell_in_bounds;
use crate::sim::world::{FrameEffects, PlacementEvidence, Simulation, UninitContext};

/// VERA's bound on the members one TaskForce entry gives a reinforcement.
/// CreateMembers (`0x0065DD30`) constructs the entry's count (`N,TYPE`,
/// `sscanf("%d")` with no upper bound, from AIMD.INI or the map), so a count
/// near `i32::MAX` constructs until the tick hangs. The bound applies only to
/// this loop; recruitment and full strength still compare the raw count.
/// Retail TaskForces ask for far fewer.
const REINFORCEMENT_ENTRY_LIMIT: i32 = 1024;

/// GetHouse6F2070: fixed Country attachment, otherwise the native
/// Scenario1180 start-slot mapping used by Player@A..H510ED0 (VERA
/// extends this to A..AD). Country
/// resolution uses House array order502D30, never sorted owner names.
fn team_type_house(
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    houses: &Houses,
    team_type: InternedId,
    rules: &RuleSet,
) -> Option<InternedId> {
    match teams.definitions.team_type_ini(team_type)?.house()? {
        TeamTypeHouse::Country(country) => house_by_country_index(interner, houses, country, rules),
        TeamTypeHouse::PlayerAt(slot) => house_by_trigger_selector(
            interner,
            session,
            houses,
            crate::rules::native_processing::HOUSE_TYPE_PLAYER_AT_SELECTORS.start + i32::from(slot),
            rules,
        ),
    }
}

/// Tiberian Sun's dropship test in `Do_Reinforcements`: the TaskForce's one
/// class is a dropship ([`is_dropship_type`]).
///
/// [`is_dropship_type`]: crate::sim::dropship_loadout::is_dropship_type
pub(super) fn is_loadout_dropship(
    entry: crate::sim::team_script_vm::TeamTaskForceEntry,
    interner: &StringInterner,
    rules: &RuleSet,
) -> bool {
    entry.member_type.category == crate::rules::object_type::ObjectCategory::Aircraft
        && crate::sim::dropship_loadout::is_dropship_type(
            interner.resolve(entry.member_type.id),
            rules,
        )
}

/// Ares 3.0 TeamTypeClass_ValidateHouse (1005D170, hooks 0x65D8FB and
/// 0x65EC4A), at the entry of both reinforcement owners: the TeamType's
/// House (GetHouse) must exist, and unless the TeamType names a Country
/// (`+0xC4`) or this is a campaign, must not be defeated.
fn ares_reinforcement_house_valid(
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    houses: &Houses,
    team_type: InternedId,
    rules: &RuleSet,
) -> bool {
    let Some(house) = team_type_house(interner, session, teams, houses, team_type, rules) else {
        return false;
    };
    let country = teams
        .definitions
        .team_type_ini(team_type)
        .is_some_and(|metadata| matches!(metadata.house(), Some(TeamTypeHouse::Country(_))));
    country
        || !session.rule_policy().uses_house_team_rules()
        || !houses.get(&house).is_some_and(|state| state.is_defeated())
}

fn team_initial_zone(
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    team_type: InternedId,
) -> Option<TeamTarget> {
    let waypoint = teams.definitions.team_type_ini(team_type)?.waypoint();
    session
        .waypoint_cell(waypoint)
        .filter(|&cell| cell != (0, 0))
        .map(|cell| canonical_team_cell(terrain, cell))
}

/// Original CreateTeam6F09C0 owner. The VM performs its shared Max gate
/// and sole6E8A90 constructor; the Simulation resolves House and the
/// Scenario-owned initial waypoint. Trigger4 calls with no explicit House,
/// while House AI supplies itself, as4F8AAD does.
pub fn create_team(
    object_placement_scope_depth: u32,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    triggers: &mut TriggerRuntime,
    team_type: InternedId,
    explicit_owner: Option<InternedId>,
    rules: &RuleSet,
) -> Option<u64> {
    let owner = explicit_owner
        .or_else(|| team_type_house(interner, session, &*teams, houses, team_type, rules))?;
    let zone = team_initial_zone(session, &*teams, terrain, team_type);
    let placement_scope_active = object_placement_scope_active(object_placement_scope_depth);
    let id = teams.construct_team(
        team_type,
        owner,
        session.rule_policy().team_creation_limit_scope(),
        session.binary_frame() as i32,
        placement_scope_active,
        zone,
    )?;
    // The trigger definition owner retains the actual6F1341-resolved
    // TagType ordinal; never re-find it through a copied raw name.
    attach_team_trigger_tag(interner, session, &mut *rng, &mut *triggers, id, team_type);
    Some(id)
}

/// `TeamClass::TeamClass @ 0x006E8A90` called directly, with no `Max=`
/// gate: Reinforcement65DD30 and team script action 18 (`0x006E96E4`).
/// The constructor takes the TeamType's initial waypoint and its own Tag.
pub(crate) fn construct_team_unlimited(
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    teams: &mut TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    triggers: &mut TriggerRuntime,
    team_type: InternedId,
    owner: InternedId,
) -> Option<u64> {
    let zone = team_initial_zone(session, &*teams, terrain, team_type);
    let team =
        teams.construct_team_instance(team_type, owner, session.binary_frame() as i32, zone)?;
    attach_team_trigger_tag(interner, session, rng, triggers, team, team_type);
    Some(team)
}

/// Trigger4 original6DEB6B brackets CreateTeam with A8E7AC. Recruiting
/// remains in TeamAI's normal same-frame visit, using real class arrays.
pub(crate) fn trigger_create_team(
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &mut ObjectPlacementScope,
    rng: &mut SimRng,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    map: &WorldMap,
    triggers: &mut TriggerRuntime,
    team_type: InternedId,
    rules: &RuleSet,
) -> Option<u64> {
    object_placement_scope.bracket(|depth| {
        create_team(
            depth,
            interner,
            session,
            &mut *rng,
            &mut *teams,
            houses,
            map.resolved_terrain(),
            &mut *triggers,
            team_type,
            None,
            rules,
        )
    })
}

/// Team reinforcements over the world.
pub(crate) trait SimTeamReinforcements {
    fn spawn_team_reinforcements(
        &mut self,
        team_type: InternedId,
        waypoint_override: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (bool, Option<(i16, i16)>);

    fn spawn_dropship_loadout_transport(
        &mut self,
        team_type: InternedId,
        ship: i32,
        persistent: bool,
        owner_override: Option<i32>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool;

    fn spawn_team_reinforcements_with(
        &mut self,
        team_type: InternedId,
        waypoint_override: i32,
        forced_cargo: Option<(Vec<LoadoutType>, Option<InternedId>, Option<String>)>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (bool, Option<(i16, i16)>);

    fn spawn_chrono_team_reinforcements(
        &mut self,
        team_type: InternedId,
        waypoint_override: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (bool, Option<(i16, i16)>);

    fn warp_in_members(
        &mut self,
        members: Vec<u64>,
        origin: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool;

    fn warp_in_loadout(
        &mut self,
        owner: InternedId,
        units: &[LoadoutType],
        cell: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool;

    fn place_paradrop_reinforcement_members(
        &mut self,
        team_type: InternedId,
        members: &[u64],
        target: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool;

    fn create_reinforcement_members(
        &mut self,
        team_type: InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Option<Vec<u64>>;

    fn create_reinforcement_members_carried(
        &mut self,
        team_type: InternedId,
        dropship_cargo: &[LoadoutType],
        carrier_owner: Option<InternedId>,
        carrier: Option<&str>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Option<Vec<u64>>;

    fn place_reinforcement_members(
        &mut self,
        members: &[u64],
        owner: InternedId,
        cell: (i16, i16),
        nearby: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool;

    fn place_tunnel_reinforcement(
        &mut self,
        member: u64,
        cell: (i16, i16),
        target: TeamTarget,
        coord: DriveCoord,
        facing: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool;
}

impl SimTeamReinforcements for Simulation {
    /// Normal SpawnReinforcements65D8E0. The action's native override is -1;
    /// a valid explicit override inside the playfield asks shared FNPC first.
    /// All members are constructed before any placement, preserving concrete
    /// constructor RNG→Create_ID order. Team/Script themselves spend no ID.
    fn spawn_team_reinforcements(
        &mut self,
        team_type: InternedId,
        waypoint_override: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (bool, Option<(i16, i16)>) {
        self.spawn_team_reinforcements_with(
            team_type,
            waypoint_override,
            None,
            rules,
            registry,
            effects,
        )
    }

    /// Phobos PR 2270 action 901, Create Dropship Loadout Transport
    /// (`TActionExt::CreateDropshipLoadoutTransport`, through Phobos's
    /// `TActionClass_Execute` hook at `0x006DD8B0`): the TeamType's team at
    /// its own waypoint, carrying the team House's loadout of dropship
    /// `ship`, which stays for another call when `persistent`. Campaign and
    /// skirmish only, while Phobos plays. VERA carries the cargo in the
    /// TeamType's lone dropship class, as the Tiberian Sun delivery does;
    /// Phobos's `DropshipLoadout.Carriers` and veteran promotion of the
    /// cargo are not ported yet.
    fn spawn_dropship_loadout_transport(
        &mut self,
        team_type: InternedId,
        ship: i32,
        persistent: bool,
        owner_override: Option<i32>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        // VERA `DropshipDelivery=Trigger` plays the action in every game;
        // Phobos keeps it to its own, offline. The engine's own dropship
        // comes when the map has none.
        let default_dropship =
            crate::map::default_dropship::is_team_type(self.interner().resolve(team_type));
        if default_dropship && !self.uses_default_dropship(rules) {
            return true;
        }
        let by_trigger = rules.general.dropship_delivery == DropshipDeliveryMode::Trigger;
        if !by_trigger
            && !default_dropship
            && (!rules.phobos() || self.session().execution_topology().is_lockstep())
        {
            return true;
        }
        let Ok(ship) = usize::try_from(ship) else {
            return true;
        };
        let definitions = &self.team_script_vm().vm().definitions;
        let lone_dropship = definitions
            .team_type(team_type)
            .and_then(|definition| definitions.task_force(definition.task_force_id))
            .is_some_and(|task_force| match task_force.entries.as_slice() {
                [entry] => is_loadout_dropship(*entry, self.interner(), rules),
                _ => false,
            });
        if !lone_dropship {
            return true;
        }
        let Some(owner) = team_type_house(
            self.interner(),
            self.session(),
            self.team_script_vm().vm(),
            self.houses(),
            team_type,
            rules,
        ) else {
            return true;
        };
        // `OverwriteOwner=1`: `OwnerIndex` names the carrier's House, by
        // multiplayer slot or country index (`HouseClass::Index_IsMP`); the
        // cargo stays the team House's.
        let carrier_owner = match owner_override {
            Some(selector) => {
                let Some(house) = house_by_trigger_selector(
                    self.interner(),
                    self.session(),
                    self.houses(),
                    selector,
                    rules,
                ) else {
                    return true;
                };
                Some(house)
            }
            None => None,
        };
        let Some(cargo) = self.take_dropship_ship(owner, ship, persistent) else {
            return true;
        };
        // The screen held this dropship to its `DropshipCarriers` aircraft.
        let carrier = default_dropship
            .then(|| self.session().dropship_loadouts().carrier(owner, ship))
            .flatten()
            .map(str::to_owned);
        let kept = default_dropship.then(|| cargo.clone());
        let (arrived, _) = self.spawn_team_reinforcements_with(
            team_type,
            -1,
            Some((cargo, carrier_owner, carrier)),
            rules,
            registry,
            effects,
        );
        // The engine's own dropship found no way in: its units come by plane
        // (`bring_default_dropships`).
        if !arrived && let Some(cargo) = kept {
            self.return_dropship_ship(owner, ship, cargo);
        }
        true
    }

    fn spawn_team_reinforcements_with(
        &mut self,
        team_type: InternedId,
        waypoint_override: i32,
        forced_cargo: Option<(Vec<LoadoutType>, Option<InternedId>, Option<String>)>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (bool, Option<(i16, i16)>) {
        if rules.ares_form()
            && !ares_reinforcement_house_valid(
                self.interner(),
                self.session(),
                self.team_script_vm().vm(),
                self.houses(),
                team_type,
                rules,
            )
        {
            return (false, None);
        }
        let Some(definition) = self
            .team_script_vm()
            .vm()
            .definitions
            .team_type(team_type)
            .copied()
        else {
            return (false, None);
        };
        let Some(task_force) = self
            .team_script_vm()
            .vm()
            .definitions
            .task_force(definition.task_force_id)
        else {
            return (false, None);
        };
        if task_force.entries.is_empty() {
            return (false, None);
        }
        let lone_entry = match task_force.entries.as_slice() {
            [entry] => Some(*entry),
            _ => None,
        };
        // Tiberian Sun Do_Reinforcements (OpenTS code/reinf.cpp): a TaskForce
        // of one class that is the dropship (`DSHP`, or for VERA any
        // `IsDropship=yes` aircraft) takes its House's next loadout. YR's
        // 65D8E0 has no such branch: it runs only while the map's
        // StartingDropships turns the loadout on.
        let mut dropship_cargo = Vec::new();
        let mut carrier_owner = None;
        // VERA `DropshipCarriers`: the aircraft that brings this dropship.
        let mut carrier: Option<String> = None;
        if let Some((cargo, owner, aircraft)) = forced_cargo {
            dropship_cargo = cargo;
            carrier_owner = owner;
            carrier = aircraft;
        } else if self.session().dropship_loadouts().enabled()
            && let Some(entry) = lone_entry
            && is_loadout_dropship(entry, self.interner(), rules)
        {
            // The loadout comes another way, so its dropship stays away
            // rather than fly in empty.
            if rules.general.dropship_delivery != DropshipDeliveryMode::Default {
                return (false, None);
            }
            let Some(owner) = team_type_house(
                self.interner(),
                self.session(),
                self.team_script_vm().vm(),
                self.houses(),
                team_type,
                rules,
            ) else {
                return (false, None);
            };
            match self.take_dropship_delivery(owner) {
                DropshipDelivery::Ordinary => {}
                DropshipDelivery::Empty => return (false, None),
                DropshipDelivery::Cargo(cargo) => {
                    dropship_cargo = cargo;
                    let loadouts = self.session().dropship_loadouts();
                    carrier = loadouts
                        .last_taken(owner)
                        .and_then(|ship| loadouts.carrier(owner, ship))
                        .map(str::to_owned);
                }
            }
        }
        let metadata = self
            .team_script_vm()
            .vm()
            .definitions
            .team_type_ini(team_type)
            .copied()
            .unwrap_or_default();
        //65D90F..65D970: an empty referenced program gains Guard(0), in
        //that same ScriptType owner. No duplicate fallback Script instance.
        if !self
            .team_script_vm_mut()
            .vm_mut()
            .definitions
            .guard_empty_script(definition.script_id)
        {
            return (false, None);
        }
        let Some(members) = self.create_reinforcement_members_carried(
            team_type,
            &dropship_cargo,
            carrier_owner,
            carrier.as_deref(),
            rules,
            effects,
        ) else {
            return (false, None);
        };
        let Some(owner) = carrier_owner.or_else(|| {
            team_type_house(
                self.interner(),
                self.session(),
                self.team_script_vm().vm(),
                self.houses(),
                team_type,
                rules,
            )
        }) else {
            return (false, None);
        };
        let waypoint = if waypoint_override == -1 {
            metadata.waypoint()
        } else {
            waypoint_override
        };
        // The engine's own dropship has no waypoint: it comes from its
        // House's edge, as the paradrop planes do.
        let from_edge =
            crate::map::default_dropship::is_team_type(self.interner().resolve(team_type));
        let origin = if from_edge {
            let (authored, waypoint) = self.houses().get(&owner).map_or((-1, 0), |house| {
                (house.authored_edge(), house.waypoint_edge())
            });
            let edge = crate::sim::world::edge_cell::Edge::authored_or_waypoint(authored, waypoint);
            self.aircraft_edge_cell(edge)
                .map_or((0, 0), |(x, y)| (x as i16, y as i16))
        } else {
            self.session().waypoint_cell(waypoint).unwrap_or((0, 0))
        };
        //65D9E6..65DB20: before ordinary placement, an all-Infantry chain
        //with a nonzero origin can leave through a nearby building. This is
        //the live-game47C520 query; keep its ground-list and last-match order.
        let receiver = if !metadata.droppod()
            && origin != (0, 0)
            && members.iter().all(|&id| {
                self.entities()
                    .get(id)
                    .is_some_and(|member| member.category() == EntityCategory::Infantry)
            }) {
            self.resolved_terrain().and_then(|terrain| {
                use crate::map::resolved_terrain::NativeCellQuery;
                use crate::sim::movement::locomotor::MovementLayer;

                let cells = NativeCellQuery::canonical(terrain);
                let origin_cell = cells.lookup(origin);
                let mut receiver = None;
                for direction in std::iter::once(None).chain((0..8).map(Some)) {
                    let cell = if let Some(direction) = direction {
                        //Adjacent_Cell rereads the retained origin CellClass;
                        //a miss may have restamped its shared-dummy coordinate.
                        let base = cells.coord(origin_cell);
                        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
                        cells.lookup((
                            base.0.wrapping_add(dx as i16),
                            base.1.wrapping_add(dy as i16),
                        ))
                    } else {
                        origin_cell
                    };
                    let at = cells.coord(cell);
                    let Some(building) = self.occupancy().first_building_on_layer(
                        at.0 as u16,
                        at.1 as u16,
                        MovementLayer::Ground,
                    ) else {
                        continue;
                    };
                    if self.entities().is_alive(building)
                        && self.building_has_clear_foundation_exit(building, rules)
                    {
                        receiver = Some(building);
                    }
                }
                receiver
            })
        } else {
            None
        };
        if let Some(receiver) = receiver {
            let mut placed_any = false;
            for member in members {
                if crate::sim::production::exit_produced_object(
                    self, rules, receiver, member, origin, registry, effects,
                ) == crate::sim::production::BuildingExit::Placed
                {
                    let _ = self.transmit_object_message_to_contact(
                        receiver,
                        crate::sim::radio::RadioMessage::Break,
                        rules,
                    );
                    // Wasm module `Birth` (RFC 0001 appendix 4.3), the
                    // building it left as producer.
                    let birth = ModuleEvent::birth(member, Some(receiver));
                    self.raise_module_event(rules, effects, birth);
                    placed_any = true;
                } else {
                    //65DB07 invokes the scalar destructor, not UnInit or
                    //ReceiveDamage: no loss bookkeeping for a refused member.
                    self.discard_constructed_limbo(member, rules, effects);
                }
            }
            //This early return bypasses both65E010 and the review-cell ring.
            return (placed_any, None);
        }
        let nearby = waypoint_override != -1
            && crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(origin.0), i32::from(origin.1)),
                self.playfield_bounds(),
                self.resolved_terrain(),
            );
        let placed = if metadata.droppod() {
            self.place_paradrop_reinforcement_members(
                team_type, &members, origin, rules, registry, effects,
            )
        } else {
            self.place_reinforcement_members(
                &members, owner, origin, nearby, rules, registry, effects,
            )
        };
        //65DB6B..65DB97: only successful placement for an allied current
        //House records the REQUESTED origin in the existing review-cell ring.
        //The trigger dispatcher publishes this transient result in action order.
        let review_cell = self
            .session()
            .current_house()
            .filter(|&current| {
                placed
                    && self
                        .house_alliances()
                        .is_allied(self.interner(), owner, current)
            })
            .map(|_| origin);
        // The engine's own dropship found no cell on the edge to enter by.
        if from_edge && !placed {
            return (false, None);
        }
        //65DB9C returns true regardless of PlaceMembers' result. Ordinary
        //refusals use scalar cleanup; a failed Droppod carrier retains the
        //already constructed Team/member chain, as65DBF0/65DD08 do.
        (true, review_cell)
    }

    /// Chrono reinforcement65EC30, called by Action107. Original active-YR
    /// Steam gamemd; executable controls are maintained by
    /// tools.spatial_oracle.trigger_action_values --chrono-reinforcement.
    /// This shares65DD30's
    /// member constructor and the existing placement, ammo, COM/piggyback and
    /// Teleport Process owners. The temporary native +30 lists are local Vecs;
    /// the Team's authoritative membership remains unchanged throughout.
    /// RNG: the shared concrete constructors consume Scenario in construction
    /// order. Infantry's Cell481180 subcell selection retains its conditional
    /// Scenario draw; Unit/Aircraft placement and arming add none. Later Process
    /// TimerCheck retains its passive-scan draw. Timers: fresh Teleport(frame,0),
    /// Techno+284=ChronoReinfDelay, then Process state3's ChronoDelay and
    /// state5's countdown. No success-path detach; a refused Unlimbo uses the
    /// existing scalar-cleanup owner after the placement scope ends.
    fn spawn_chrono_team_reinforcements(
        &mut self,
        team_type: InternedId,
        waypoint_override: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (bool, Option<(i16, i16)>) {
        if rules.ares_form()
            && !ares_reinforcement_house_valid(
                self.interner(),
                self.session(),
                self.team_script_vm().vm(),
                self.houses(),
                team_type,
                rules,
            )
        {
            return (false, None);
        }
        let Some(definition) = self
            .team_script_vm()
            .vm()
            .definitions
            .team_type(team_type)
            .copied()
        else {
            return (false, None);
        };
        if self
            .team_script_vm()
            .vm()
            .definitions
            .task_force(definition.task_force_id)
            .is_none_or(|task_force| task_force.entries.is_empty())
        {
            return (false, None);
        }
        let metadata = self
            .team_script_vm()
            .vm()
            .definitions
            .team_type_ini(team_type)
            .copied()
            .unwrap_or_default();
        if !self
            .team_script_vm_mut()
            .vm_mut()
            .definitions
            .guard_empty_script(definition.script_id)
        {
            // A missing ScriptType allocation is outside the installed VM's
            // definition closure. Do not manufacture a second script owner.
            log::warn!("Chrono reinforcement requires a resolved ScriptType");
            return (false, None);
        }
        let Some(members) = self.create_reinforcement_members(team_type, rules, effects) else {
            //65ECD2 dereferences an empty returned chain before its null test.
            // This explicit diagnostic is a bounded safe refusal, not AL parity.
            log::warn!("Chrono reinforcement has no constructed members (native invalid state)");
            return (false, None);
        };
        //65ECD2 clears Team.OwnsType. Rust's registry already owns definitions;
        //destroy_team never deletes the borrowed TeamType or ScriptType.
        let waypoint = if waypoint_override == -1 {
            metadata.waypoint()
        } else {
            waypoint_override
        };
        let origin = self.session().waypoint_cell(waypoint).unwrap_or((0, 0));
        if !self.warp_in_members(members, origin, rules, registry, effects) {
            return (false, None);
        }
        let review = team_type_house(
            self.interner(),
            self.session(),
            self.team_script_vm().vm(),
            self.houses(),
            team_type,
            rules,
        )
        .and_then(|owner| {
            self.session()
                .current_house()
                .filter(|&current| {
                    self.house_alliances()
                        .is_allied(self.interner(), owner, current)
                })
                .map(|_| origin)
        });
        (true, review)
    }

    /// 65EC30's placement of its constructed members around `origin`, each
    /// warping in. Whether any was placed.
    fn warp_in_members(
        &mut self,
        members: Vec<u64>,
        origin: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let frame = self.session().binary_frame();
        let mut successes = Vec::with_capacity(members.len());
        for member in members {
            let actor = self.entities().get(member).expect("constructed member");
            let category = actor.category();
            // Original WhatAmI slots: Unit746E20=1, Aircraft41C180=2,
            // Infantry523340=15. The two65ED39/65ED4C flags are Unit/Aircraft.
            let unit = category == EntityCategory::Unit;
            let aircraft = category == EntityCategory::Aircraft;
            let object = self
                .object_type(actor.type_ref(), rules)
                .expect("resolved member type");
            let speed = if aircraft {
                crate::rules::locomotor_type::SpeedType::Track
            } else {
                object.speed_type
            };
            let harvester = object.harvester;
            let ammo = actor
                .ammo()
                .expect("concrete Foot constructor retains Ammo")
                .current();
            let target = canonical_team_cell(self.resolved_terrain(), origin);
            let mut initial = team_target_coord(
                self.entities(),
                self.voxel_anims(),
                self.terrain_objects(),
                self.resolved_terrain(),
                target,
            )
            .expect("native requested Cell coordinates");
            if !unit && !aircraft {
                initial.x = initial
                    .x
                    .wrapping_add((ammo & 3).wrapping_sub(2).wrapping_mul(256));
                initial.y = initial
                    .y
                    .wrapping_add((ammo & 12).wrapping_sub(4).wrapping_mul(64));
            }
            if !aircraft {
                self.chrono_reinforcement_spend_ammo(member);
            }
            let mut cell = (initial.x / 256, initial.y / 256);
            let mut landing = None;
            //65EDF6..65EFF1: retry at most255 times. Each returned FNPC Cell
            //becomes the next attempt's seed, even after a refused subcell.
            for _ in 0..255 {
                let nearby = nearby_passable_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.occupancy(),
                    self.raw_cell_occupation(),
                    self.entities(),
                    self.terrain_objects(),
                    self.zone_grid(),
                    self.path_grid(),
                    self.resolved_terrain(),
                    self.overlay_grid(),
                    self.session().binary_frame(),
                    cell,
                    NearbyArgs::plain(
                        PassabilityArgs {
                            speed_type: speed,
                            required_zone_id: None,
                            movement_zone: MovementZone::Normal,
                            bridge_aware_zone: false,
                        },
                        NearbyFootprint::SINGLE,
                    ),
                )
                .unwrap_or((0, 0));
                let identity = self
                    .resolved_terrain()
                    .expect("chrono reinforcement requires map cells")
                    .native_cell_identity((nearby.0 as i16, nearby.1 as i16));
                let center = team_target_coord(
                    self.entities(),
                    self.voxel_anims(),
                    self.terrain_objects(),
                    self.resolved_terrain(),
                    canonical_team_cell(
                        self.resolved_terrain(),
                        (nearby.0 as i16, nearby.1 as i16),
                    ),
                )
                .expect("native FNPC Cell coordinates");
                cell = (center.x / 256, center.y / 256);
                landing = if !unit && !aircraft {
                    self.place_infantry_spot_in_cell(rules, identity, center)
                    .unwrap_or_else(|error| {
                        log::warn!("Chrono reinforcement subcell: {error}");
                        None
                    })
                } else {
                    Some(center)
                };
                if landing.is_some_and(|coord| coord != (DriveCoord { x: 0, y: 0, z: 0 })) {
                    break;
                }
                landing = None;
            }
            let coord = landing.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
            let bracket = self.open_object_placement_scope();
            let placed = self
                .reveal_constructed_object_at_coord_with_overlay_context(
                    member,
                    coord,
                    0,
                    PlacementEvidence::FootEntryAdmitted,
                    rules,
                    registry,
                    effects,
                )
                .is_some();
            self.close_object_placement_scope(bracket);
            if !placed {
                //65F016 decrements A8E7AC before the scalar deleting destructor.
                log::warn!("Chrono reinforcement: no room for a unit near {origin:?}");
                self.discard_constructed_limbo(member, rules, effects);
                continue;
            }
            //65EC30 calls the same Move_To718100 owner before raising271.
            let moved =
                self.chrono_reinforcement_move_to(member, coord, rules, harvester, registry);
            self.apply_call_follow_ups(rules, effects);
            if let Err(error) = moved {
                log::warn!("Chrono reinforcement Move_To: {error}");
            }
            self.chrono_reinforcement_arm(member, coord, rules);
            successes.push(member);
        }
        if successes.is_empty() {
            //65F281 similarly dereferences a null success head before its test.
            log::warn!("Chrono reinforcement placed no members (native invalid state)");
            return false;
        }
        for member in successes.into_iter().rev() {
            //65F29F publishes pending3 after Mark0 and before Commence5B3570.
            //The same warp payload carries that pending value until state7.
            self.chrono_reinforcement_commence(member, frame, rules, registry);
            // Wasm module `Birth` (RFC 0001 appendix 4.3), once the member
            // has commenced its warp in.
            self.raise_module_event(rules, effects, ModuleEvent::birth(member, None));
        }
        true
    }

    /// VERA `DropshipDelivery=Chrono`: `units` of `owner` warp in around
    /// `cell` as a Chrono reinforcement's members do, outside any Team, so
    /// they wait for their player's orders. Whether any arrived.
    fn warp_in_loadout(
        &mut self,
        owner: InternedId,
        units: &[LoadoutType],
        cell: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let mut members = Vec::with_capacity(units.len());
        for object in units.iter().filter_map(|unit| unit.object(rules)) {
            let bracket = self.open_object_placement_scope();
            members.extend(self.construct_resolved_object_limbo_at_height(
                object, owner, 0, 0, 0, 0, rules, effects,
            ));
            self.close_object_placement_scope(bracket);
        }
        !members.is_empty() && self.warp_in_members(members, cell, rules, registry, effects)
    }

    /// SpawnReinforcements65DBA6..65DD08: Droppod is an ordinary PDPLANE
    /// carrying the already constructed Team's entire Foot chain. It does
    /// not replace their locomotors or manufacture another set of infantry.
    /// Constructor then edge pick then mission/target then scoped Unlimbo
    /// then whole cargo attach and direct Commence preserve the native order.
    /// Steam gamemd, original literals/slots/reader packet in the
    /// ALL01 handoff; aircraft/paradrop owners carry the subsequent lifecycle.
    fn place_paradrop_reinforcement_members(
        &mut self,
        team_type: InternedId,
        members: &[u64],
        target: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        use crate::rules::object_type::ObjectCategory;
        use crate::sim::components::DriveCoord;
        use crate::sim::world::edge_cell::Edge;

        let Some(&head) = members.first() else {
            return false;
        };
        //65DBD0 reads the returned head's live owner, not a copied TeamType
        // Country or current player. The carrier itself never joins the Team.
        let Some(owner) = self.entities().get(head).map(|entity| entity.owner()) else {
            return false;
        };
        // Ares 3.0 TeamTypeClass_CreateInstance_Plane (1003A340, hook
        // 0x65DBB3): that owner's GetParadropPlane replaces the PDPLANE
        // literal.
        let plane_type = self.house_paradrop_plane(rules, owner);
        if rules
            .object_in_category(ObjectCategory::Aircraft, plane_type)
            .is_none()
        {
            // Native FindIndex(-1) would dereference before the Aircraft
            // array. A missing literal type is outside a valid retail rules
            // closure; retain explicit diagnostics instead of a fake plane.
            log::warn!("Droppod reinforcement requires native aircraft type {plane_type}");
            return false;
        }
        let bracket = self.open_object_placement_scope();
        let plane =
            self.construct_object_limbo_at_height(plane_type, owner, 0, 0, 0, 0, rules, effects);
        self.close_object_placement_scope(bracket);
        let Some(plane) = plane else {
            return false;
        };
        self.mark_reinforcement_carrier(plane);
        let metadata = self
            .team_script_vm()
            .vm()
            .definitions
            .team_type_ini(team_type)
            .copied()
            .unwrap_or_default();
        let spawn_cell = if metadata.use_transport_origin() {
            // GetTransportWaypoint6F18E0: -1 produces the shared zero cell;
            // other inputs read the Scenario waypoint owner68BCC0.
            self.session()
                .waypoint_cell(metadata.transport_waypoint())
                .unwrap_or((0, 0))
        } else {
            //65DC11 rereads head+21C after the carrier constructor. The
            // existing House edge/GetEdge and Map4AA440 owners spend the
            // original stream's draws; no random synthetic starting offset.
            let Some(owner) = self.entities().get(head).map(|entity| entity.owner()) else {
                self.discard_constructed_limbo(plane, rules, effects);
                return false;
            };
            let (authored, waypoint) = self.houses().get(&owner).map_or((-1, 0), |house| {
                (house.authored_edge(), house.waypoint_edge())
            });
            let Some(cell) =
                self.aircraft_edge_cell(Edge::authored_or_waypoint(authored, waypoint))
            else {
                self.discard_constructed_limbo(plane, rules, effects);
                return false;
            };
            (cell.0 as i16, cell.1 as i16)
        };
        self.team_member_queue_mission(plane, MissionType::ParadropApproach, rules);
        self.team_member_set_destination(plane, None, rules);
        self.apply_call_follow_ups(rules, effects);
        let canonical_target = canonical_team_cell(self.resolved_terrain(), target);
        self.team_member_assign_target(plane, canonical_target, rules);
        self.apply_call_follow_ups(rules, effects);
        //65DC9B..65DCC6 builds CoordStruct from the literal signed start
        //cell center with Z0 (not Cell's ground GetCoords), inside A8E7AC.
        let coord = DriveCoord {
            x: i32::from(spawn_cell.0).wrapping_shl(8).wrapping_add(128),
            y: i32::from(spawn_cell.1).wrapping_shl(8).wrapping_add(128),
            z: 0,
        };
        let bracket = self.open_object_placement_scope();
        let placed = self
            .reveal_constructed_object_at_coord_with_overlay_context(
                plane,
                coord,
                0,
                PlacementEvidence::MarkSucceeded,
                rules,
                registry,
                effects,
            )
            .is_some();
        self.close_object_placement_scope(bracket);
        if !placed {
            //65DD08 deletes only the carrier. The already constructed Team
            //members remain held; no additional UnInit/kill is invented.
            self.discard_constructed_limbo(plane, rules, effects);
            return false;
        }
        let cargo_members: Vec<_> = members
            .iter()
            .map(|&member| {
                let entity = self
                    .entities()
                    .get(member)
                    .expect("constructed Team member");
                let size = self
                    .object_type(entity.type_ref(), rules)
                    .expect("resolved member type")
                    .size;
                (member, size)
            })
            .collect();
        // Every Foot carries CargoClass even when Type.Passengers is0. The
        // shared Cargo owner supplies its empty capability when first used.
        // Native +6C9 payload latch is the existing paradrop residual: the
        // unselectable retail PDPLANE's missions26/27 never use its fire gate.
        // CargoClass::AddPassenger4733A0 Limbos the chain's head first.
        if let Some(&(head, _)) = cargo_members.first() {
            let _ = self
                .techno_limbo_with_context(head, UninitContext::new(rules).with_effects(effects));
        }
        let loaded = self.add_cargo_members(plane, &cargo_members);
        assert!(
            loaded,
            "constructed paradrop carrier retains its CargoClass"
        );
        //65DCF9 invokes Aircraft Commence41B870 directly, with no Ready
        //query, after the entire payload attaches. Use the sole mission owner.
        let _ = self.mission_commence_exact(plane, self.session().binary_frame());
        true
    }

    /// Original CreateMembers65DD30: concrete constructor/AddMember order,
    /// separate reverse-construction chains and the one Full cargo attach.
    /// The normal, Full and Droppod placement callers share this owner.
    ///
    /// `dropship_cargo` is the house's next Tiberian Sun dropship loadout.
    /// Its members ride in the team's sole dropship as a Full team's do.
    fn create_reinforcement_members(
        &mut self,
        team_type: InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Option<Vec<u64>> {
        self.create_reinforcement_members_carried(team_type, &[], None, None, rules, effects)
    }

    /// [`Self::create_reinforcement_members`] whose dropship is `carrier`
    /// (an aircraft ID, VERA `DropshipCarriers`) instead of the TaskForce's.
    fn create_reinforcement_members_carried(
        &mut self,
        team_type: InternedId,
        dropship_cargo: &[LoadoutType],
        carrier_owner: Option<InternedId>,
        carrier: Option<&str>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Option<Vec<u64>> {
        let definition = *self
            .team_script_vm()
            .vm()
            .definitions
            .team_type(team_type)?;
        let metadata = self
            .team_script_vm()
            .vm()
            .definitions
            .team_type_ini(team_type)
            .copied()
            .unwrap_or_default();
        let task_force_id = definition.task_force_id;
        let entries = &self
            .team_script_vm()
            .vm()
            .definitions
            .task_force(task_force_id)?
            .entries;
        let full_cargo = metadata
            .full()
            .then(|| {
                let slot = TiberiumTypeId(0);
                let ty = rules.tiberium_types.get(slot)?;
                CargoBale::of_type(slot, resource_type_for_tiberium_slot(ty.id), rules)
            })
            .flatten();
        // CreateMembers65DE53..65DE80 fills literal Storage slot0 of every
        // member whose Type.Storage > 0 (miners, SLAV, WEEDGUY) before
        // veterancy/AddMember. The whole-bale hold has no room for a capacity
        // beyond u16 and no bale without a slot0 descriptor; these refusals
        // are representation boundaries, not native admission rules.
        if metadata.full()
            && entries.iter().any(|entry| {
                entry.count > 0
                    && rules
                        .object_in_category(
                            entry.member_type.category,
                            self.interner().resolve(entry.member_type.id),
                        )
                        .is_some_and(|object| {
                            object.storage > 0
                                && (u16::try_from(object.storage).is_err() || full_cargo.is_none())
                        })
            })
        {
            log::warn!(
                "TeamType {} Full StorageClass fill exceeds the represented hold",
                self.interner().resolve(team_type)
            );
            return None;
        }
        // Phobos action 901's `OverwriteOwner` gives the team and its carrier
        // another House; the loadout's cargo stays the team House's.
        let cargo_owner = team_type_house(
            self.interner(),
            self.session(),
            self.team_script_vm().vm(),
            self.houses(),
            team_type,
            rules,
        )?;
        let owner = carrier_owner.unwrap_or(cargo_owner);
        let team = self.construct_team_unlimited(team_type, owner)?;
        let state = self
            .team_script_vm_mut()
            .vm_mut()
            .teams
            .get_mut(&team)
            .expect("constructed Team");
        state.forced_active = true;
        state.under_strength = false;
        //65DDAB/65DDD1: scan all TaskForce entries, regardless of amount,
        // using the existing aircraft-transport decision6EF470. When any
        // type is Naval, only naval transports enter the carrier chain.
        let air_transports =
            team_air_transports(self.interner(), self.team_script_vm().vm(), team, rules);
        let entries = self
            .team_script_vm()
            .vm()
            .task_force_entries_of(task_force_id);
        let any_naval = entries.iter().any(|entry| {
            rules
                .object_in_category(
                    entry.member_type.category,
                    self.interner().resolve(entry.member_type.id),
                )
                .is_some_and(|object| object.naval)
        });
        let has_unload_script = self
            .team_script_vm()
            .vm()
            .definitions
            .script(definition.script_id)
            .is_some_and(|script| script.actions.iter().any(|action| action.action_id == 8));
        // The TaskForce's resolved types and counts, collected first: the
        // constructors and AddMember below take the whole simulation, and
        // nothing they run writes TaskForce definitions (only the registry
        // install does). A dropship team's clone counts its one dropship
        // once and adds each loadout entry once.
        let dropship = !dropship_cargo.is_empty();
        let plan: Vec<_> = entries
            .iter()
            .filter_map(|entry| {
                let object = rules.object_in_category(
                    entry.member_type.category,
                    self.interner().resolve(entry.member_type.id),
                )?;
                let substitute = carrier
                    .filter(|_| dropship)
                    .and_then(|id| rules.object(id))
                    .filter(|replacement| replacement.id != object.id);
                Some((
                    substitute.unwrap_or(object),
                    if dropship { 1 } else { entry.count },
                    owner,
                    substitute.is_some(),
                ))
            })
            .chain(
                dropship_cargo
                    .iter()
                    .filter_map(|cargo| Some((cargo.object(rules)?, 1, cargo_owner, false))),
            )
            .collect();
        let load_cargo = metadata.full() || dropship;
        let mut members = Vec::new();
        let mut transports = Vec::new();
        for (object, count, member_owner, substitute) in plan {
            let full_storage = if metadata.full() {
                object.storage.max(0)
            } else {
                0
            };
            for _ in 0..count.min(REINFORCEMENT_ENTRY_LIMIT) {
                // CreateMembers65DE36 calls the retained TaskForce Type's
                // CreateObject virtual, shared with the existing typed ctor.
                let bracket = self.open_object_placement_scope();
                let member = self.construct_resolved_object_limbo_at_height(
                    object,
                    member_owner,
                    0,
                    0,
                    0,
                    0,
                    rules,
                    effects,
                );
                self.close_object_placement_scope(bracket);
                let Some(member) = member else {
                    continue;
                };
                // The constructor and the post-construction hooks below all
                // address this member by id; focus it once.
                self.focus_entity(member);
                // CreateMembers65DE7B calls StorageClass::AddAmount6C9690
                // after the concrete ctor zeroes storage, before veterancy.
                // Positive u16 capacities are exact in the native f32 slot.
                if full_storage > 0 {
                    self.fill_reinforcement_storage(
                        member,
                        full_cargo.expect("Full storage preflight resolved slot0"),
                        u16::try_from(full_storage)
                            .expect("Full storage preflight bounded capacity"),
                    );
                }
                self.set_reinforcement_veteran_level(member, metadata.veteran_level());
                let bracket = self.open_object_placement_scope();
                // A replacement carrier must fly the team script even if
                // its type is missing from the task force. Keep normal slot
                // accounting for types accepted by TeamMember.ConsideredAs.
                let unmatched = substitute
                    && self.entities().get(member).is_some_and(|entity| {
                        let vm = self.team_script_vm().vm();
                        let entries = vm.task_force_entries_of(task_force_id);
                        vm.definitions()
                            .entry_slot(entries, super::member_type_identity(entity))
                            .is_none()
                    });
                self.team_add_member(team, member, unmatched, rules);
                self.apply_call_follow_ups(rules, effects);

                self.close_object_placement_scope(bracket);
                //65DEE4 explicitly initiates each new member, even when it
                //was not the first one AddMember prepended.
                if let Some(link) = self
                    .team_script_vm_mut()
                    .vm_mut()
                    .teams
                    .get_mut(&team)
                    .and_then(|team| team.members.iter_mut().find(|link| link.id == member))
                {
                    link.initiated = true;
                }
                let is_transport =
                    load_cargo
                        && self.entities().get(member).is_some_and(|entity| {
                            entity.category()
                                == if air_transports {
                                    EntityCategory::Aircraft
                                } else {
                                    EntityCategory::Unit
                                }
                                && self.object_type(entity.type_ref(), rules).is_some_and(
                                    |object| object.passengers > 0 && (object.naval || !any_naval),
                                )
                        });
                if is_transport {
                    transports.push(member);
                } else {
                    members.push(member);
                }
            }
        }
        if members.is_empty() && transports.is_empty() {
            self.destroy_team(team, rules);
            self.apply_call_follow_ups(rules, effects);
            return None;
        }
        //65DF63..65E004: both +30 temporary chains prepend on construction.
        // Only the transport-chain HEAD receives the entire member chain,
        // in one4733A0 call, without capacity/size or per-member radio gates.
        members.reverse();
        if let Some(&transport) = transports.last() {
            if !members.is_empty() {
                let cargo_members: Vec<_> = members
                    .iter()
                    .map(|&member| {
                        let entity = self
                            .entities()
                            .get(member)
                            .expect("constructed Team member");
                        let size = self
                            .object_type(entity.type_ref(), rules)
                            .expect("resolved member type")
                            .size;
                        (member, size)
                    })
                    .collect();
                // Native4733A0 Limbos the chain's head, then writes only its
                // +30 chain/+114 count/head, not a rider's +11C or
                // OpenTopped; the hold's owner keeps VERA's inverse
                // membership with it.
                if let Some(&(head, _)) = cargo_members.first() {
                    let _ = self.techno_limbo_with_context(
                        head,
                        UninitContext::new(rules).with_effects(effects),
                    );
                }
                let loaded = self.add_cargo_members(transport, &cargo_members);
                assert!(
                    loaded,
                    "Full reinforcement cargo must remain constructor-complete"
                );
                if air_transports && has_unload_script {
                    self.mark_reinforcement_carrier(transport);
                }
            }
            transports.reverse();
            members = transports;
        }
        Some(members)
    }

    /// Normal and Tunnel65E010 without Droppod. A team whose every member's
    /// type names the Tunnel CLSID (`0x007E9A50`) in `Locomotor=` (Type+0x34C,
    /// 65E039..65E064) takes the nearby-cell search and heading zero, as a
    /// nearby team does, and each member arrives underground
    /// ([`Self::place_tunnel_reinforcement`]). A successful member leaves the
    /// candidate unchanged for the next member; never invent formation
    /// offsets. Failure tests native eight directions and the inverted Size
    /// gate65E554: only OUTSIDE Size candidates reach class admission. Original
    /// execution on an already placed Unit pins all8 XY candidates and scalar
    /// cleanup; that control is not a fresh-reinforcement refusal claim.
    fn place_reinforcement_members(
        &mut self,
        members: &[u64],
        owner: InternedId,
        mut cell: (i16, i16),
        nearby: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let edge = self
            .houses()
            .get(&owner)
            .map_or(0, |house| house.authored_edge());
        let edge = if edge == -1 { 0 } else { edge };
        let all_tunnel = !members.is_empty()
            && members.iter().all(|&member| {
                self.entities()
                    .get(member)
                    .and_then(|member| self.object_type(member.type_ref(), rules))
                    .is_some_and(|object| object.locomotor == LocomotorKind::Tunnel)
            });
        let nearby = nearby || all_tunnel;
        if nearby {
            let speed = self
                .entities()
                .get(members[0])
                .and_then(|member| self.object_type(member.type_ref(), rules))
                .expect("reinforcement has its resolved TechnoType")
                .speed_type;
            cell = nearby_passable_cell(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.occupancy(),
                self.raw_cell_occupation(),
                self.entities(),
                self.terrain_objects(),
                self.zone_grid(),
                self.path_grid(),
                self.resolved_terrain(),
                self.overlay_grid(),
                self.session().binary_frame(),
                (i32::from(cell.0), i32::from(cell.1)),
                NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type: speed,
                        required_zone_id: None,
                        movement_zone: MovementZone::Normal,
                        bridge_aware_zone: false,
                    },
                    NearbyFootprint::SINGLE,
                ),
            )
            .map_or((0, 0), |(x, y)| (x as i16, y as i16));
        }
        let mut placed_any = false;
        for &member in members {
            // Placement, the mission queue/commence and the Birth event all
            // address the same member; keep its slot focused across them.
            self.focus_entity(member);
            if cell == (0, 0) {
                // Residual: a member that fails all eight directions, or whose
                // search returns Cell (0,0) (65E5DC..65E5F4), is deleted at
                //65E5A4; 65E5AE..65E5D7 moves on to the next member and the
                //65E611 cleanup deletes only those after it, so native leaves
                // that next member constructed in limbo and in the Team. VERA
                // discards it too, and keeps the (0,0) member in limbo. Fresh
                // members never get there: with A8E7AC raised, Unlimbo
                // (Object5F4EC0, Foot Mark4D3780 ->5F5850, Infantry51E027
                // priority spot) cannot refuse a cell-centre coordinate.
                self.trace_placement_refused(cell);
                self.discard_constructed_limbo(member, rules, effects);
                continue;
            }
            let aircraft = self
                .entities()
                .get(member)
                .is_some_and(|member| member.category() == EntityCategory::Aircraft);
            let heading = if nearby {
                0
            } else {
                edge.wrapping_mul(2).wrapping_shl(13) as u16
            };
            let heading = if aircraft {
                heading.wrapping_sub(0x8000)
            } else {
                heading
            };
            let facing = crate::util::direction_tables::round_facing16_to_8(heading);
            loop {
                let target = canonical_team_cell(self.resolved_terrain(), cell);
                let coord = team_target_coord(
                    self.entities(),
                    self.voxel_anims(),
                    self.terrain_objects(),
                    self.resolved_terrain(),
                    target,
                )
                .expect("native Cell center coordinate");
                //65E1C2..65E1CF increments A8E7AC for the complete attempt. Guard,
                //CanEnter and the final refusal's scalarF8 still observe it;
                //a retry decrements before restarting. Unit's destructor
                //uses this same byte to retain cargo on that refusal path.
                let bracket = self.open_object_placement_scope();
                let (placed, next) = 'placement: {
                    let placed = if all_tunnel {
                        self.place_tunnel_reinforcement(
                            member, cell, target, coord, facing, rules, registry, effects,
                        )
                    } else {
                        self.reveal_constructed_object_at_coord_with_overlay_context(
                            member,
                            coord,
                            facing,
                            PlacementEvidence::FootEntryAdmitted,
                            rules,
                            registry,
                            effects,
                        )
                        .is_some()
                    };
                    if placed {
                        if !aircraft {
                            self.team_member_queue_mission(member, MissionType::Guard, rules);
                            // TeamTypeClass::Place_Reinforcement_Members at 0x0065E46B
                            // commences Guard immediately, even at a War Factory exit.
                            let _ =
                                self.mission_commence_exact(member, self.session().binary_frame());
                        }
                        break 'placement (true, None);
                    }
                    let next = crate::util::direction::DIRECTION_DELTAS
                        .iter()
                        .enumerate()
                        .find_map(|(direction, &(dx, dy))| {
                            let candidate = (
                                cell.0.wrapping_add(dx as i16),
                                cell.1.wrapping_add(dy as i16),
                            );
                            if map_cell_in_bounds(
                                self.playfield_bounds(),
                                self.playfield_size_height(),
                                candidate,
                            ) {
                                return None;
                            }
                            (self
                                .entry_reads(rules)
                                .mover_can_enter(
                                    member,
                                    candidate,
                                    InfantryEntryArgs {
                                        direction: direction as i32,
                                        height: -1,
                                        previous_cell: None,
                                    },
                                    EntryQueryMode::CheckLocomotor,
                                )
                                .expect("reinforcement uses its shared class admission receiver")
                                == 0)
                                .then_some(candidate)
                        });
                    if next.is_none() {
                        self.trace_placement_refused(cell);
                        self.discard_constructed_limbo(member, rules, effects);
                    }
                    (false, next)
                };
                self.close_object_placement_scope(bracket);
                if placed {
                    // Wasm module `Birth` (RFC 0001 appendix 4.3), after
                    // 65E010 placed the member (outside the A8E7AC scope).
                    self.raise_module_event(rules, effects, ModuleEvent::birth(member, None));
                    placed_any = true;
                    break;
                }
                cell = next.unwrap_or((0, 0));
                if cell == (0, 0) {
                    break;
                }
            }
        }
        placed_any
    }

    /// 65E010's Tunnel arm (65E2D3..65E404). The member Unlimbos 400 leptons
    /// under the cell's coordinate (vt+0xD8; UnitType's clamp `0x00747EB0`
    /// puts it on the floor), then goes to [`TUNNEL_DEPTH_Z`] (SetLocation,
    /// vt+0x1B4), takes Set_Destination(cell, 1) (vt+0x480) and full speed
    /// (vt+0x544), and its locomotor's Move_To (ILocomotion+0x44) heads for
    /// the raw cell's centre at Z 0. The Tunnel, idle under the ground, leaves
    /// the cell (Mark(UP)) and digs out there. A refused Unlimbo takes the
    /// Normal arm's retry (65E506).
    fn place_tunnel_reinforcement(
        &mut self,
        member: u64,
        cell: (i16, i16),
        target: TeamTarget,
        coord: DriveCoord,
        facing: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let below = DriveCoord {
            z: coord.z.wrapping_sub(0x190),
            ..coord
        };
        if self
            .reveal_constructed_object_at_coord_with_overlay_context(
                member,
                below,
                facing,
                PlacementEvidence::FootEntryAdmitted,
                rules,
                registry,
                effects,
            )
            .is_none()
        {
            return false;
        }
        let Some(location) =
            self.entities()
                .get_with_status(member)
                .map(|(entity, status)| {
                    crate::sim::movement::ground_pose::object_location(
                        entity,
                        status.on_bridge(),
                        self.resolved_terrain(),
                    )
                })
        else {
            return true;
        };
        self.foot_set_location_marked(
            member,
            DriveCoord {
                z: TUNNEL_DEPTH_Z,
                ..location
            },
            rules,
            registry,
        );
        self.team_member_set_destination(member, Some(target), rules);
        self.apply_call_follow_ups(rules, effects);
        self.team_member_set_full_speed(member);
        self.tunnel_move_to(
            member,
            DriveCoord::cell(cell.0 as u16, cell.1 as u16, 0),
            rules,
            registry,
        );
        true
    }
}
