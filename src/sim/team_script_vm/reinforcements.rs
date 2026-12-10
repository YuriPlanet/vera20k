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

use super::{TeamScriptAction, TeamTarget, TeamTypeHouse};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::tiberium_type::TiberiumTypeId;
use crate::sim::components::DriveCoord;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::miner::CargoBale;
use crate::sim::mission::MissionType;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
use crate::sim::movement::teleport_movement::ChronoWarp;
use crate::sim::movement::teleport_movement::teleport_move_to;
use crate::sim::movement::tunnel_move_to;
use crate::sim::movement::tunnel_movement::TUNNEL_DEPTH_Z;
use crate::sim::passenger::add_cargo_members;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::actions::canonical_team_cell;
use crate::sim::team_script_vm::actions::team_air_transports;
use crate::sim::team_script_vm::membership::destroy_team;
use crate::sim::team_script_vm::membership::team_add_member;
use crate::sim::team_script_vm::orders::team_member_assign_target;
use crate::sim::team_script_vm::orders::team_member_queue_mission;
use crate::sim::team_script_vm::orders::team_member_set_destination;
use crate::sim::team_script_vm::team_ai::team_target_coord;
use crate::sim::tiberium::resource_type_for_tiberium_slot;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::attach_team_trigger_tag;
#[cfg(any(test, feature = "dev-overlays"))]
use crate::sim::trigger_runtime::trace_placement_refused;
use crate::sim::world::ObjectPlacementScope;
use crate::sim::world::WorldMap;
use crate::sim::world::aircraft_edge_cell;
use crate::sim::world::house_by_country_index;
use crate::sim::world::house_by_trigger_selector;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::map_cell_in_bounds;
use crate::sim::world::mover_can_enter;
use crate::sim::world::{FrameEffects, PlacementEvidence, Simulation, UninitContext};
use crate::util::native_x87::NativeF64Bits;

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
    match teams.team_type_ini.get(&team_type)?.house? {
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
        .team_type_ini
        .get(&team_type)
        .is_some_and(|metadata| matches!(metadata.house, Some(TeamTypeHouse::Country(_))));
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
    let waypoint = teams.team_type_ini.get(&team_type)?.waypoint;
    session
        .waypoint_cell(waypoint)
        .filter(|&cell| cell != (0, 0))
        .map(|cell| canonical_team_cell(terrain, cell))
}

impl Simulation {
    /// Original CreateTeam6F09C0 owner. The VM performs its shared Max gate
    /// and sole6E8A90 constructor; the Simulation resolves House and the
    /// Scenario-owned initial waypoint. Trigger4 calls with no explicit House,
    /// while House AI supplies itself, as4F8AAD does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn create_team(
        &mut self,
        team_type: InternedId,
        explicit_owner: Option<InternedId>,
        rules: &RuleSet,
    ) -> Option<u64> {
        create_team(
            self.object_placement_scope_depth(),
            &self.interner,
            &self.session,
            &mut self.scenario_rng,
            self.team_script_vm.vm_mut(),
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &mut self.trigger_runtime,
            team_type,
            explicit_owner,
            rules,
        )
    }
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
    let bracket = object_placement_scope.open();
    let result = create_team(
        object_placement_scope.depth(),
        interner,
        session,
        &mut *rng,
        &mut *teams,
        houses,
        map.resolved_terrain.as_ref(),
        &mut *triggers,
        team_type,
        None,
        rules,
    );
    object_placement_scope.close(bracket);
    result
}

impl Simulation {
    /// Normal SpawnReinforcements65D8E0. The action's native override is -1;
    /// a valid explicit override inside the playfield asks shared FNPC first.
    /// All members are constructed before any placement, preserving concrete
    /// constructor RNG→Create_ID order. Team/Script themselves spend no ID.
    pub(crate) fn spawn_team_reinforcements(
        &mut self,
        team_type: InternedId,
        waypoint_override: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (bool, Option<(i16, i16)>) {
        if rules.ares_form()
            && !ares_reinforcement_house_valid(
                &self.interner,
                &self.session,
                self.team_script_vm.vm(),
                &self.houses,
                team_type,
                rules,
            )
        {
            return (false, None);
        }
        let Some(definition) = self.team_script_vm.vm().team_types.get(&team_type).copied() else {
            return (false, None);
        };
        let Some(task_force) = self
            .team_script_vm
            .vm()
            .task_forces
            .get(&definition.task_force_id)
        else {
            return (false, None);
        };
        if task_force.entries.is_empty() {
            return (false, None);
        }
        let metadata = self
            .team_script_vm
            .vm()
            .team_type_ini
            .get(&team_type)
            .copied()
            .unwrap_or_default();
        //65D90F..65D970: an empty referenced program gains Guard(0), in
        //that same ScriptType owner. No duplicate fallback Script instance.
        let Some(script) = self
            .team_script_vm
            .vm_mut()
            .scripts
            .get_mut(&definition.script_id)
        else {
            return (false, None);
        };
        if script.actions.is_empty() {
            script.actions.push(TeamScriptAction {
                action_id: 5,
                argument: 0,
            });
        }
        let Some(members) = self.create_reinforcement_members(team_type, rules, effects) else {
            return (false, None);
        };
        let Some(owner) = team_type_house(
            &self.interner,
            &self.session,
            self.team_script_vm.vm(),
            &self.houses,
            team_type,
            rules,
        ) else {
            return (false, None);
        };
        let waypoint = if waypoint_override == -1 {
            metadata.waypoint
        } else {
            waypoint_override
        };
        let origin = self.session.waypoint_cell(waypoint).unwrap_or((0, 0));
        //65D9E6..65DB20: before ordinary placement, an all-Infantry chain
        //with a nonzero origin can leave through a nearby building. This is
        //the live-game47C520 query; keep its ground-list and last-match order.
        let receiver = if !metadata.droppod
            && origin != (0, 0)
            && members.iter().all(|&id| {
                self.substrate
                    .entities
                    .get(id)
                    .is_some_and(|member| member.category() == EntityCategory::Infantry)
            }) {
            self.map.resolved_terrain.as_ref().and_then(|terrain| {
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
                    let Some(building) = self.substrate.occupancy.first_building_on_layer(
                        at.0 as u16,
                        at.1 as u16,
                        MovementLayer::Ground,
                    ) else {
                        continue;
                    };
                    if self
                        .substrate
                        .entities
                        .get(building)
                        .is_some_and(|building| building.health.current() > 0)
                        && crate::sim::docking::building_dock::building_has_clear_foundation_exit(
                            self.playfield_bounds(),
                            self.playfield_size_height(),
                            &self.substrate.occupancy,
                            &self.substrate.raw_cell_occupation,
                            &self.substrate.entities,
                            &self.interner,
                            &self.terrain_objects,
                            self.map.zone_grid.as_ref(),
                            self.map.resolved_terrain.as_ref(),
                            self.map.overlay_grid.as_ref(),
                            building,
                            rules,
                        )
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
                ) == crate::sim::ai_base_building::BuildingExit::Placed
                {
                    let _ = crate::sim::radio::transmit_object_message_to_contact(
                        &mut self.substrate,
                        &self.interner,
                        &self.house_alliances,
                        &self.houses,
                        &self.ares_tunnels,
                        &self.terrain_objects,
                        self.map.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        &mut self.lifecycle_test_events,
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
                self.map.resolved_terrain.as_ref(),
            );
        let placed = if metadata.droppod {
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
            .session
            .current_house()
            .filter(|&current| {
                placed
                    && self
                        .house_alliances
                        .is_allied(&self.interner, owner, current)
            })
            .map(|_| origin);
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
    pub(crate) fn spawn_chrono_team_reinforcements(
        &mut self,
        team_type: InternedId,
        waypoint_override: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (bool, Option<(i16, i16)>) {
        if rules.ares_form()
            && !ares_reinforcement_house_valid(
                &self.interner,
                &self.session,
                self.team_script_vm.vm(),
                &self.houses,
                team_type,
                rules,
            )
        {
            return (false, None);
        }
        let Some(definition) = self.team_script_vm.vm().team_types.get(&team_type).copied() else {
            return (false, None);
        };
        if self
            .team_script_vm
            .vm()
            .task_forces
            .get(&definition.task_force_id)
            .is_none_or(|task_force| task_force.entries.is_empty())
        {
            return (false, None);
        }
        let metadata = self
            .team_script_vm
            .vm()
            .team_type_ini
            .get(&team_type)
            .copied()
            .unwrap_or_default();
        let Some(script) = self
            .team_script_vm
            .vm_mut()
            .scripts
            .get_mut(&definition.script_id)
        else {
            // A missing ScriptType allocation is outside the installed VM's
            // definition closure. Do not manufacture a second script owner.
            log::warn!("Chrono reinforcement requires a resolved ScriptType");
            return (false, None);
        };
        if script.actions.is_empty() {
            script.actions.push(TeamScriptAction {
                action_id: 5,
                argument: 0,
            });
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
            metadata.waypoint
        } else {
            waypoint_override
        };
        let origin = self.session.waypoint_cell(waypoint).unwrap_or((0, 0));
        let frame = self.session.binary_frame();
        let mut successes = Vec::with_capacity(members.len());
        for member in members {
            let actor = self
                .substrate
                .entities
                .get(member)
                .expect("constructed member");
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
            let target = canonical_team_cell(self.map.resolved_terrain.as_ref(), origin);
            let mut initial = team_target_coord(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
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
                self.substrate
                    .entities
                    .get_mut(member)
                    .expect("constructed member")
                    .ammo_mut()
                    .expect("concrete Foot constructor retains Ammo")
                    .add(-1);
            }
            let mut cell = (initial.x / 256, initial.y / 256);
            let mut landing = None;
            //65EDF6..65EFF1: retry at most255 times. Each returned FNPC Cell
            //becomes the next attempt's seed, even after a refused subcell.
            for _ in 0..255 {
                let nearby = nearby_passable_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.map.zone_grid.as_ref(),
                    self.map.path_grid.as_deref(),
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    self.session.binary_frame(),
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
                    .map
                    .resolved_terrain
                    .as_ref()
                    .expect("chrono reinforcement requires map cells")
                    .native_cell_identity((nearby.0 as i16, nearby.1 as i16));
                let center = team_target_coord(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    canonical_team_cell(
                        self.map.resolved_terrain.as_ref(),
                        (nearby.0 as i16, nearby.1 as i16),
                    ),
                )
                .expect("native FNPC Cell coordinates");
                cell = (center.x / 256, center.y / 256);
                landing = if !unit && !aircraft {
                    Self::place_infantry_spot_in_cell(
                        &self.interner,
                        &mut self.scenario_rng,
                        &self.substrate,
                        &self.map.resolved_terrain,
                        rules,
                        identity,
                        center,
                    )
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
            let bracket = self.object_placement_scope.open();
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
            self.object_placement_scope.close(bracket);
            if !placed {
                //65F016 decrements A8E7AC before the scalar deleting destructor.
                self.discard_constructed_limbo(member, rules, effects);
                continue;
            }
            let locomotor = self
                .substrate
                .entities
                .get_mut(member)
                .expect("placed reinforcement member")
                .locomotor
                .as_mut()
                .expect("a placed Foot has its constructed locomotor");
            locomotor.begin_piggyback(crate::rules::locomotor_type::LocomotorKind::Teleport, frame);
            //65EC30 calls the same Move_To718100 owner before raising271.
            let moved = teleport_move_to(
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
                self.team_script_vm.vm(),
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                member,
                coord,
                rules,
                harvester,
                registry,
            );
            self.apply_call_follow_ups(rules, effects);
            if let Err(error) = moved {
                log::warn!("Chrono reinforcement Move_To: {error}");
            }
            let entity = self
                .substrate
                .entities
                .get_mut(member)
                .expect("placed reinforcement member");
            entity
                .locomotor
                .as_mut()
                .expect("a placed Foot has its constructed locomotor")
                .teleport_runtime_mut()
                .expect("begin_piggyback installed the Teleport locomotor")
                .arm_chrono(ChronoWarp::reinforcement(coord, frame));
            entity
                .seldom
                .chrono_warp_delay
                .store(rules.general.chrono_reinf_delay);
            successes.push(member);
        }
        if successes.is_empty() {
            //65F281 similarly dereferences a null success head before its test.
            log::warn!("Chrono reinforcement placed no members (native invalid state)");
            return (false, None);
        }
        for member in successes.into_iter().rev() {
            foot_mark_remove(
                self.playfield_bounds(),
                &mut self.substrate,
                &self.interner,
                &mut self.lifecycle_test_events,
                &mut self.map.zone_grid,
                &mut self.map.path_grid,
                &self.map.structure_navigation_cells,
                &mut self.map.resolved_terrain,
                &mut self.map.overlay_grid,
                member,
                rules,
                registry,
            );
            //65F29F publishes pending3 after Mark0 and before Commence5B3570.
            //The same warp payload carries that pending value until state7.
            self.substrate
                .entities
                .get_mut(member)
                .expect("placed reinforcement member")
                .locomotor
                .as_mut()
                .expect("a placed Foot has its constructed locomotor")
                .teleport_runtime_mut()
                .expect("begin_piggyback installed the Teleport locomotor")
                .chrono_mut()
                .expect("arm_chrono armed the reinforcement warp")
                .set_pending_state(3);
            let _ = self.substrate.mission_commence_exact(member, frame);
            // Wasm module `Birth` (RFC 0001 appendix 4.3), once the member
            // has commenced its warp in.
            self.raise_module_event(rules, effects, ModuleEvent::birth(member, None));
        }
        let review = team_type_house(
            &self.interner,
            &self.session,
            self.team_script_vm.vm(),
            &self.houses,
            team_type,
            rules,
        )
        .and_then(|owner| {
            self.session
                .current_house()
                .filter(|&current| {
                    self.house_alliances
                        .is_allied(&self.interner, owner, current)
                })
                .map(|_| origin)
        });
        (true, review)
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
        let Some(owner) = self
            .substrate
            .entities
            .get(head)
            .map(|entity| entity.owner())
        else {
            return false;
        };
        // Ares 3.0 TeamTypeClass_CreateInstance_Plane (1003A340, hook
        // 0x65DBB3): that owner's GetParadropPlane replaces the PDPLANE
        // literal.
        let plane_type = crate::sim::superweapon::paradrop::house_paradrop_plane(
            &self.interner,
            &self.houses,
            rules,
            owner,
        );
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
        let bracket = self.object_placement_scope.open();
        let plane =
            self.construct_object_limbo_at_height(plane_type, owner, 0, 0, 0, 0, rules, effects);
        self.object_placement_scope.close(bracket);
        let Some(plane) = plane else {
            return false;
        };
        self.substrate
            .entities
            .get_mut(plane)
            .expect("constructed carrier plane")
            .seldom
            .mission_only
            .mark();
        let metadata = self
            .team_script_vm
            .vm()
            .team_type_ini
            .get(&team_type)
            .copied()
            .unwrap_or_default();
        let spawn_cell = if metadata.use_transport_origin {
            // GetTransportWaypoint6F18E0: -1 produces the shared zero cell;
            // other inputs read the Scenario waypoint owner68BCC0.
            self.session
                .waypoint_cell(metadata.transport_waypoint)
                .unwrap_or((0, 0))
        } else {
            //65DC11 rereads head+21C after the carrier constructor. The
            // existing House edge/GetEdge and Map4AA440 owners spend the
            // original stream's draws; no random synthetic starting offset.
            let Some(owner) = self
                .substrate
                .entities
                .get(head)
                .map(|entity| entity.owner())
            else {
                self.discard_constructed_limbo(plane, rules, effects);
                return false;
            };
            let (authored, waypoint) = self.houses.get(&owner).map_or((-1, 0), |house| {
                (house.authored_edge(), house.waypoint_edge())
            });
            let Some(cell) = aircraft_edge_cell(
                self.playfield_bounds(),
                &mut self.scenario_rng,
                self.map.resolved_terrain.as_ref(),
                Edge::authored_or_waypoint(authored, waypoint),
            ) else {
                self.discard_constructed_limbo(plane, rules, effects);
                return false;
            };
            (cell.0 as i16, cell.1 as i16)
        };
        team_member_queue_mission(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            plane,
            MissionType::ParadropApproach,
            rules,
        );
        team_member_set_destination(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            plane,
            None,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        let canonical_target = canonical_team_cell(self.map.resolved_terrain.as_ref(), target);
        team_member_assign_target(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            plane,
            canonical_target,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        //65DC9B..65DCC6 builds CoordStruct from the literal signed start
        //cell center with Z0 (not Cell's ground GetCoords), inside A8E7AC.
        let coord = DriveCoord {
            x: i32::from(spawn_cell.0).wrapping_shl(8).wrapping_add(128),
            y: i32::from(spawn_cell.1).wrapping_shl(8).wrapping_add(128),
            z: 0,
        };
        let bracket = self.object_placement_scope.open();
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
        self.object_placement_scope.close(bracket);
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
                    .substrate
                    .entities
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
        let loaded = add_cargo_members(&mut self.substrate.entities, plane, &cargo_members);
        assert!(
            loaded,
            "constructed paradrop carrier retains its CargoClass"
        );
        //65DCF9 invokes Aircraft Commence41B870 directly, with no Ready
        //query, after the entire payload attaches. Use the sole mission owner.
        let _ = self
            .substrate
            .mission_commence_exact(plane, self.session.binary_frame());
        true
    }

    /// Original CreateMembers65DD30: concrete constructor/AddMember order,
    /// separate reverse-construction chains and the one Full cargo attach.
    /// The normal, Full and Droppod placement callers share this owner.
    pub(super) fn create_reinforcement_members(
        &mut self,
        team_type: InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Option<Vec<u64>> {
        let definition = *self.team_script_vm.vm().team_types.get(&team_type)?;
        let metadata = self
            .team_script_vm
            .vm()
            .team_type_ini
            .get(&team_type)
            .copied()
            .unwrap_or_default();
        let task_force_id = definition.task_force_id;
        let entries = &self
            .team_script_vm
            .vm()
            .task_forces
            .get(&task_force_id)?
            .entries;
        let full_cargo = metadata
            .full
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
        if metadata.full
            && entries.iter().any(|entry| {
                entry.count > 0
                    && rules
                        .object_in_category(
                            entry.member_type.category,
                            self.interner.resolve(entry.member_type.id),
                        )
                        .is_some_and(|object| {
                            object.storage > 0
                                && (u16::try_from(object.storage).is_err() || full_cargo.is_none())
                        })
            })
        {
            log::warn!(
                "TeamType {} Full StorageClass fill exceeds the represented hold",
                self.interner.resolve(team_type)
            );
            return None;
        }
        let owner = team_type_house(
            &self.interner,
            &self.session,
            self.team_script_vm.vm(),
            &self.houses,
            team_type,
            rules,
        )?;
        let team = construct_team_unlimited(
            &self.interner,
            &self.session,
            &mut self.scenario_rng,
            self.team_script_vm.vm_mut(),
            self.map.resolved_terrain.as_ref(),
            &mut self.trigger_runtime,
            team_type,
            owner,
        )?;
        let state = self
            .team_script_vm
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
            team_air_transports(&self.interner, self.team_script_vm.vm(), team, rules);
        let entries = self
            .team_script_vm
            .vm()
            .task_force_entries_of(task_force_id);
        let any_naval = entries.iter().any(|entry| {
            rules
                .object_in_category(
                    entry.member_type.category,
                    self.interner.resolve(entry.member_type.id),
                )
                .is_some_and(|object| object.naval)
        });
        let has_unload_script = self
            .team_script_vm
            .vm()
            .scripts
            .get(&definition.script_id)
            .is_some_and(|script| script.actions.iter().any(|action| action.action_id == 8));
        let mut members = Vec::new();
        let mut transports = Vec::new();
        // Walked by index: the constructors and AddMember below take the
        // whole simulation, and nothing they run writes TaskForce
        // definitions (only the registry install does).
        for index in 0..entries.len() {
            let Some(entry) = self
                .team_script_vm
                .vm()
                .task_force_entry(task_force_id, index)
            else {
                break;
            };
            let Some(object) = rules.object_in_category(
                entry.member_type.category,
                self.interner.resolve(entry.member_type.id),
            ) else {
                continue;
            };
            let full_storage = if metadata.full {
                object.storage.max(0)
            } else {
                0
            };
            for _ in 0..entry.count.min(REINFORCEMENT_ENTRY_LIMIT) {
                // CreateMembers65DE36 calls the retained TaskForce Type's
                // CreateObject virtual, shared with the existing typed ctor.
                let placement_bracket = self.object_placement_scope.open();
                let member = self.construct_resolved_object_limbo_at_height(
                    object, owner, 0, 0, 0, 0, rules, effects,
                );
                self.object_placement_scope.close(placement_bracket);
                let Some(member) = member else {
                    continue;
                };
                // CreateMembers65DE7B calls StorageClass::AddAmount6C9690
                // after the concrete ctor zeroes storage, before veterancy.
                // Positive u16 capacities are exact in the native f32 slot.
                if full_storage > 0 {
                    self.substrate.add_storage_bales(
                        member,
                        full_cargo.expect("Full storage preflight resolved slot0"),
                        u16::try_from(full_storage)
                            .expect("Full storage preflight bounded capacity"),
                    );
                }
                let entity = self
                    .substrate
                    .entities
                    .get_mut(member)
                    .expect("constructed member");
                match metadata.veteran_level {
                    0 => entity.veterancy.set_rookie(),
                    2 => entity.veterancy.set_veteran(),
                    3 => entity.veterancy.set_elite(),
                    _ => {}
                }
                let bracket = self.object_placement_scope.open();
                team_add_member(
                    self.playfield_bounds(),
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
                    self.team_script_vm.vm_mut(),
                    &self.houses,
                    &self.map,
                    &self.ares_firestorm,
                    &mut self.trigger_runtime,
                    team,
                    member,
                    false,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                self.object_placement_scope.close(bracket);
                //65DEE4 explicitly initiates each new member, even when it
                //was not the first one AddMember prepended.
                if let Some(link) = self
                    .team_script_vm
                    .vm_mut()
                    .teams
                    .get_mut(&team)
                    .and_then(|team| team.members.iter_mut().find(|link| link.id == member))
                {
                    link.initiated = true;
                }
                let is_transport =
                    metadata.full
                        && self.substrate.entities.get(member).is_some_and(|entity| {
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
            destroy_team(
                &mut self.substrate,
                &self.session,
                &self.object_placement_scope,
                self.team_script_vm.vm_mut(),
                &self.houses,
                &mut self.trigger_runtime,
                team,
                rules,
            );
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
                            .substrate
                            .entities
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
                let loaded =
                    add_cargo_members(&mut self.substrate.entities, transport, &cargo_members);
                assert!(
                    loaded,
                    "Full reinforcement cargo must remain constructor-complete"
                );
                if air_transports && has_unload_script {
                    self.substrate
                        .entities
                        .get_mut(transport)
                        .expect("constructed transport")
                        .seldom
                        .mission_only
                        .mark();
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
    pub(super) fn place_reinforcement_members(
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
            .houses
            .get(&owner)
            .map_or(0, |house| house.authored_edge());
        let edge = if edge == -1 { 0 } else { edge };
        let all_tunnel = !members.is_empty()
            && members.iter().all(|&member| {
                self.substrate
                    .entities
                    .get(member)
                    .and_then(|member| self.object_type(member.type_ref(), rules))
                    .is_some_and(|object| object.locomotor == LocomotorKind::Tunnel)
            });
        let nearby = nearby || all_tunnel;
        if nearby {
            let speed = self
                .substrate
                .entities
                .get(members[0])
                .and_then(|member| self.object_type(member.type_ref(), rules))
                .expect("reinforcement has its resolved TechnoType")
                .speed_type;
            cell = nearby_passable_cell(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.zone_grid.as_ref(),
                self.map.path_grid.as_deref(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                self.session.binary_frame(),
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
                #[cfg(any(test, feature = "dev-overlays"))]
                trace_placement_refused(
                    &mut self.trigger_runtime,
                    self.session.binary_frame(),
                    cell,
                );
                self.discard_constructed_limbo(member, rules, effects);
                continue;
            }
            let aircraft = self
                .substrate
                .entities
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
                let target = canonical_team_cell(self.map.resolved_terrain.as_ref(), cell);
                let coord = team_target_coord(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    target,
                )
                .expect("native Cell center coordinate");
                //65E1C2..65E1CF increments A8E7AC for the complete attempt. Guard,
                //CanEnter and the final refusal's scalarF8 still observe it;
                //a retry decrements before restarting. Unit's destructor
                //uses this same byte to retain cargo on that refusal path.
                let bracket = self.object_placement_scope.open();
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
                            team_member_queue_mission(
                                &self.substrate.occupancy,
                                &mut self.substrate.entities,
                                &self.substrate.miners,
                                &self.interner,
                                &self.houses,
                                self.map.resolved_terrain.as_ref(),
                                self.session.binary_frame(),
                                member,
                                MissionType::Guard,
                                rules,
                            );
                            // TeamTypeClass::Place_Reinforcement_Members at 0x0065E46B
                            // commences Guard immediately, even at a War Factory exit.
                            let _ = self
                                .substrate
                                .mission_commence_exact(member, self.session.binary_frame());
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
                            (mover_can_enter(
                                self.playfield_bounds(),
                                self.object_placement_scope_depth(),
                                &self.substrate.occupancy,
                                &self.substrate.raw_cell_occupation,
                                &self.substrate.entities,
                                &self.substrate.slave_managers,
                                &self.interner,
                                &self.terrain_objects,
                                &self.session,
                                &self.debug_tools,
                                &self.fog,
                                &self.house_alliances,
                                self.team_script_vm.vm(),
                                &self.houses,
                                self.map.resolved_terrain.as_ref(),
                                self.map.overlay_grid.as_ref(),
                                &self.ares_firestorm,
                                member,
                                candidate,
                                InfantryEntryArgs {
                                    direction: direction as i32,
                                    height: -1,
                                    previous_cell: None,
                                },
                                EntryQueryMode::CheckLocomotor,
                                rules,
                            )
                            .expect("reinforcement uses its shared class admission receiver")
                                == 0)
                                .then_some(candidate)
                        });
                    if next.is_none() {
                        #[cfg(any(test, feature = "dev-overlays"))]
                        trace_placement_refused(
                            &mut self.trigger_runtime,
                            self.session.binary_frame(),
                            cell,
                        );
                        self.discard_constructed_limbo(member, rules, effects);
                    }
                    (false, next)
                };
                self.object_placement_scope.close(bracket);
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
        let Some(location) = self.substrate.entities.get(member).map(|entity| {
            crate::sim::movement::ground_pose::object_location(
                entity,
                self.map.resolved_terrain.as_ref(),
            )
        }) else {
            return true;
        };
        foot_set_location_marked(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            member,
            DriveCoord {
                z: TUNNEL_DEPTH_Z,
                ..location
            },
            rules,
            registry,
        );
        team_member_set_destination(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            member,
            Some(target),
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Some(entity) = self.substrate.entities.get_mut(member) {
            entity
                .foot_speed
                .set_speed_fraction_native_bits(NativeF64Bits::ONE.bits());
        }
        tunnel_move_to(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            self.session.binary_frame(),
            member,
            DriveCoord::cell(cell.0 as u16, cell.1 as u16, 0),
            rules,
            registry,
        );
        true
    }
}
