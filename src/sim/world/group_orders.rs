//! Apply one group click to the live members of a consecutive command run.
//! The queue owns the commands. All probes here share a read of the same world.

use super::{EntryReadContext, queued_command::QueuedCommand};
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{
    ABSTRACT_OBJECT_TARGET_KIND, Command, CommandEnvelope, CommandRecord,
    MEGAMISSION_ACTION_OFFSET, MEGAMISSION_DESTINATION_KIND_OFFSET,
    MEGAMISSION_DESTINATION_VALUE_OFFSET, MEGAMISSION_OPCODE, MEGAMISSION_SECONDARY_KIND_OFFSET,
    MEGAMISSION_SECONDARY_VALUE_OFFSET, MEGAMISSION_SOURCE_KIND_OFFSET,
    MEGAMISSION_SOURCE_VALUE_OFFSET, MegaMissionRecord, MegaMissionTarget, MoveTogetherRecord,
};
use crate::sim::command_queue::CommandDispatchHouse;
use crate::sim::control_authority::CommandCapability;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::group_destination;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::world::jumpjet_cruise::airborne_jumpjet_bound_for;
use crate::sim::world::world_commands::command_actor_outside_scope;
use crate::sim::world::world_commands::resolve_command_grant_source;
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS;

/// Two distinct raw tokens can resolve to the same cell. The action and
/// both tokens must match for consecutive orders to share a destination.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FormationKey {
    action: u8,
    target: i32,
    target_kind: u8,
    destination: i32,
    cell: (i16, i16),
}

fn cell_key(action: u8, target: i32, (rx, ry): (u16, u16)) -> Option<FormationKey> {
    let (x, y) = (rx as i16, ry as i16);
    let (destination, _) = MegaMissionTarget::Cell { x, y }.order_token().ok()?;
    Some(FormationKey {
        action,
        target,
        target_kind: 0,
        destination,
        cell: (x, y),
    })
}

/// Find the run before resolving any actor. Object destinations, including
/// attack orders with a target, end the preceding run.
fn formation_key(command: &impl FormationCommand) -> Option<FormationKey> {
    if let Some(record) = command.formation_record() {
        return record_key(record);
    }
    match command.formation_semantic()? {
        Command::Move {
            target_rx,
            target_ry,
            ..
        } => cell_key(2, 0, (*target_rx, *target_ry)),
        Command::AttackMove {
            target: None,
            destination: Some(crate::sim::combat::TargetKind::Cell(rx, ry)),
            ..
        } => cell_key(29, 0, (*rx, *ry)),
        _ => None,
    }
}

fn record_key(record: &CommandRecord) -> Option<FormationKey> {
    if let Some(order) = MoveTogetherRecord::decode(record) {
        return cell_key(
            MoveTogetherRecord::OPCODE,
            order.group as i32,
            order.destination,
        );
    }
    let p = record.payload();
    // XY formation spreading can put a deck goal beyond a rail or on a
    // different span. Keep it exact, as for the semantic MoveToDeck.
    if record.opcode() != MEGAMISSION_OPCODE
        || p[MEGAMISSION_SECONDARY_KIND_OFFSET] == crate::sim::command::DECK_LEVEL_KIND_V1
    {
        return None;
    }
    let destination = i32::from_le_bytes(
        p[MEGAMISSION_DESTINATION_VALUE_OFFSET..MEGAMISSION_DESTINATION_KIND_OFFSET]
            .try_into()
            .ok()?,
    );
    let MegaMissionTarget::Cell { x, y } =
        MegaMissionTarget::from_order_token(destination, p[MEGAMISSION_DESTINATION_KIND_OFFSET])?
    else {
        return None;
    };
    Some(FormationKey {
        action: p[MEGAMISSION_ACTION_OFFSET],
        target: i32::from_le_bytes(
            p[MEGAMISSION_SECONDARY_VALUE_OFFSET..MEGAMISSION_SECONDARY_KIND_OFFSET]
                .try_into()
                .ok()?,
        ),
        target_kind: p[MEGAMISSION_SECONDARY_KIND_OFFSET],
        destination,
        cell: (x, y),
    })
}

fn formation_entity_id(command: &impl FormationCommand) -> Option<u64> {
    if let Some(record) = command.formation_record() {
        if let Some(order) = MoveTogetherRecord::decode(record) {
            return Some(u64::from(order.actor));
        }
        let p = record.payload();
        if record.opcode() != MEGAMISSION_OPCODE
            || p[MEGAMISSION_SOURCE_KIND_OFFSET] != ABSTRACT_OBJECT_TARGET_KIND
        {
            return None;
        }
        return u64::try_from(i32::from_le_bytes(
            p[MEGAMISSION_SOURCE_VALUE_OFFSET..MEGAMISSION_SOURCE_KIND_OFFSET]
                .try_into()
                .ok()?,
        ))
        .ok();
    }
    match command.formation_semantic()? {
        Command::Move { entity_id, .. } | Command::AttackMove { entity_id, .. } => Some(*entity_id),
        _ => None,
    }
}

/// One view of the shared formation algorithm for stored native records and
/// semantic component fixtures. It never resolves an actor to obtain a key.
pub(super) trait FormationCommand {
    fn formation_record(&self) -> Option<&CommandRecord> {
        self.admitted_formation_record()
            .or_else(|| match self.formation_semantic()? {
                Command::PlanningRecord { record } => Some(record),
                _ => None,
            })
    }
    fn admitted_formation_record(&self) -> Option<&CommandRecord> {
        None
    }
    fn formation_semantic(&self) -> Option<&Command>;
    fn set_formation_destination(&mut self, destination: (i16, i16));
}

fn write_formation_destination(record: &mut CommandRecord, destination: (i16, i16)) {
    // A raw token can decode to coordinates we cannot encode. Keep
    // the original order in that case, just as a single order would.
    let Ok((token, kind)) = MegaMissionTarget::Cell {
        x: destination.0,
        y: destination.1,
    }
    .order_token() else {
        return;
    };
    if record.opcode() == MoveTogetherRecord::OPCODE {
        MoveTogetherRecord::assign(record, destination);
        return;
    }
    record.payload_mut()[MEGAMISSION_DESTINATION_VALUE_OFFSET..MEGAMISSION_DESTINATION_KIND_OFFSET]
        .copy_from_slice(&token.to_le_bytes());
    // A formation can straddle the boundary in either direction.
    record.payload_mut()[MEGAMISSION_DESTINATION_KIND_OFFSET] = kind;
}

impl FormationCommand for Command {
    fn formation_semantic(&self) -> Option<&Command> {
        Some(self)
    }
    fn set_formation_destination(&mut self, destination: (i16, i16)) {
        match self {
            Command::Move {
                target_rx,
                target_ry,
                ..
            }
            | Command::AttackMove {
                destination: Some(crate::sim::combat::TargetKind::Cell(target_rx, target_ry)),
                ..
            } => {
                *target_rx = destination.0 as u16;
                *target_ry = destination.1 as u16;
            }
            Command::PlanningRecord { record } => write_formation_destination(record, destination),
            _ => {}
        }
    }
}

impl FormationCommand for CommandEnvelope {
    fn formation_semantic(&self) -> Option<&Command> {
        Some(&self.payload)
    }
    fn set_formation_destination(&mut self, destination: (i16, i16)) {
        self.payload.set_formation_destination(destination);
    }
}

impl FormationCommand for QueuedCommand {
    fn admitted_formation_record(&self) -> Option<&CommandRecord> {
        self.record()
    }
    fn formation_semantic(&self) -> Option<&Command> {
        self.semantic().map(|entry| &entry.payload)
    }
    fn set_formation_destination(&mut self, destination: (i16, i16)) {
        match self {
            QueuedCommand::Native { record, .. } => {
                write_formation_destination(record, destination)
            }
            QueuedCommand::Semantic { envelope, .. } => {
                envelope.set_formation_destination(destination)
            }
        }
    }
}

/// Read the clicked height and the member's movement zone once per probe ray.
fn group_member_target(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    terrain: &ResolvedTerrainGrid,
    zones: &ZoneGrid,
    clicked_target: (i16, i16),
    entity_id: u64,
) -> GroupMemberTarget {
    let entity = entities
        .get(entity_id)
        .expect("a group member stays live while its run is staged");
    let movement_zone = interner
        .object_type(entity.type_ref(), rules)
        .map_or_else(Default::default, |object| object.movement_zone);
    let cells = NativeCellQuery::canonical(terrain);
    GroupMemberTarget {
        entity_id,
        movement_zone,
        height: spread_height(terrain, cells.lookup(clicked_target)),
        zone: zones.get_zone_id_native(
            terrain,
            (clicked_target.0 as u16, clicked_target.1 as u16),
            movement_zone,
            true,
        ),
    }
}

/// Probe entry before the spread considers reservations and the height band.
/// Unsupported entry states refuse that candidate.
fn group_destination_candidate_facts(
    entry: &EntryReadContext<'_>,
    terrain: &ResolvedTerrainGrid,
    zones: &ZoneGrid,
    target: &GroupMemberTarget,
    candidate: (i16, i16),
) -> group_destination::CandidateFacts {
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup(candidate);
    if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        (i32::from(candidate.0), i32::from(candidate.1)),
        entry.playfield_bounds,
        Some(terrain),
    ) {
        return group_destination::CandidateFacts::outside_playfield();
    }
    let id = target.entity_id;
    let bridge = terrain.native_cell_flags(cell) & BRIDGE_FLAG_STRUCTURAL != 0;
    let zone = zones.get_zone_id_native(
        terrain,
        (candidate.0 as u16, candidate.1 as u16),
        target.movement_zone,
        bridge,
    );
    let args = InfantryEntryArgs {
        direction: -1,
        height: target.height,
        previous_cell: None,
    };
    let can_enter_code = entry
        .mover_can_enter(
            id,
            candidate,
            args,
            crate::sim::movement::infantry_entry::EntryQueryMode::CheckLocomotor,
        )
        .unwrap_or_else(|error| {
            log::warn!("group destination entry for {id}: {error}");
            7
        });
    group_destination::CandidateFacts {
        in_playfield: true,
        same_zone: zone == target.zone,
        height_band_ok: within_spread_band(target.height, spread_height(terrain, cell)),
        can_enter_code,
    }
}

/// Adjust consecutive same-target movement runs after their house's
/// non-megamission scan, immediately before staged command execution.
/// Keep the position of missing or refused actors in the command stream.
pub(super) fn adjust_staged_megamission_destinations(
    entry: EntryReadContext<'_>,
    zone_grid: Option<&ZoneGrid>,
    commands: &mut [impl FormationCommand],
    sender: Option<CommandDispatchHouse>,
) {
    let EntryReadContext {
        entities,
        session,
        interner,
        houses,
        rules,
        ..
    } = entry;
    let (Some(terrain), Some(zones)) = (entry.terrain, zone_grid) else {
        return;
    };
    let sender = sender
        .filter(|_| session.execution_topology().is_lockstep())
        .map(|house| {
            (
                house.owner,
                house.house_id,
                resolve_command_grant_source(
                    interner,
                    session,
                    houses,
                    house.owner.into(),
                    house.house_id,
                ),
            )
        });
    let mut run_start = 0;
    while run_start < commands.len() {
        let Some(key) = formation_key(&commands[run_start]) else {
            run_start += 1;
            continue;
        };
        let mut run_end = run_start + 1;
        while run_end < commands.len() && formation_key(&commands[run_end]) == Some(key) {
            run_end += 1;
        }
        let run = &mut commands[run_start..run_end];
        run_start = run_end;
        let mut orders = run.len();
        if orders < 2 {
            continue;
        }
        let clicked_target = key.cell;
        // A group click outside the map keeps the original commands.
        if NativeCellQuery::canonical(terrain).lookup(clicked_target) == NativeCellIdentity::Dummy {
            continue;
        }
        let mut members = Vec::with_capacity(run.len());
        for (command_index, command) in run.iter().enumerate() {
            let Some(entity_id) = formation_entity_id(command) else {
                continue;
            };
            let in_tube = entities.active_tube(entity_id).is_some();
            let Some((entity, status)) = entities.get_with_status(entity_id) else {
                continue;
            };
            // The receiver refuses an attached slave in every game mode.
            if entity.seldom.slave.owner().is_some() {
                orders -= 1;
                continue;
            }
            if sender.is_some_and(|(owner, source, granted_source)| {
                // A semantic PlanningRecord can have native payload
                // bytes without coming from the native queue.
                let granted_source = granted_source.filter(|_| {
                    command.admitted_formation_record().is_some_and(|record| {
                        record.house_id() == source
                            && (MegaMissionRecord::decode_planned(record).is_some()
                                || MoveTogetherRecord::decode(record).is_some())
                    })
                });
                let capability = if granted_source.is_some() {
                    CommandCapability::Tactical
                } else {
                    CommandCapability::PrimaryHouse
                };
                command_actor_outside_scope(
                    entities,
                    interner,
                    session,
                    houses,
                    owner.into(),
                    granted_source,
                    entity_id,
                    capability,
                )
            }) {
                orders -= 1;
                continue;
            }
            if !matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            ) || in_tube
            {
                continue;
            }
            let location = crate::sim::movement::ground_pose::object_location(
                entity,
                status.on_bridge(),
                Some(terrain),
            );
            // Moving members probe from their current navigation head.
            let navigation =
                foot_navigation_coordinate(entities, Some(terrain), entity_id).unwrap_or(location);
            members.push(group_destination::GroupDestinationMember {
                command_index,
                entity_id,
                coord: [location.x, location.y, location.z],
                source_cell: (entity.position.rx() as i16, entity.position.ry() as i16),
                navigation_cell: (
                    crate::util::lepton::lepton_to_cell(navigation.x),
                    crate::util::lepton::lepton_to_cell(navigation.y),
                ),
            });
        }
        if orders < 2 {
            continue;
        }
        let mut member_target: Option<GroupMemberTarget> = None;
        // Only plain vehicle moves can use spare ground slots.
        // Keep mission targets, shared infantry cells and trains intact.
        let plain_move = rules.general.astar_corridor
            && matches!(key.action, 2 | MoveTogetherRecord::OPCODE)
            && key.target_kind == 0;
        let mut destinations = group_destination::distribute(
            clicked_target,
            &members,
            |origin, destinations| {
                crate::sim::pathfinding::Passage::landing_slots(
                    terrain,
                    (origin.0 as u16, origin.1 as u16),
                    (clicked_target.0 as u16, clicked_target.1 as u16),
                    members.iter().map(|m| m.source_cell),
                    destinations,
                )
            },
            |member| {
                use crate::rules::locomotor_type::{LocomotorKind, SpeedType};
                plain_move
                    && entities.get(member.entity_id).is_some_and(|e| {
                        e.category().is_unit()
                            && e.unit_follower().is_none()
                            && e.locomotor
                                .as_ref()
                                .is_some_and(|l| l.active_kind() == LocomotorKind::Drive)
                            && interner.object_type(e.type_ref(), rules).is_some_and(|ty| {
                                !ty.is_train
                                    && matches!(ty.speed_type, SpeedType::Track | SpeedType::Wheel)
                            })
                    })
            },
            |member, candidate| {
                if member_target
                    .as_ref()
                    .is_none_or(|target| target.entity_id != member.entity_id)
                {
                    member_target = Some(group_member_target(
                        entities,
                        interner,
                        rules,
                        terrain,
                        zones,
                        clicked_target,
                        member.entity_id,
                    ));
                }
                let target = member_target.as_ref().expect("read for this member");
                group_destination_candidate_facts(&entry, terrain, zones, target, candidate)
            },
        );
        keep_jumpjets_off_promised_cells(&entry, &members, &mut destinations);
        // Both writebacks (`0x0064D6E0`, `0x0064D816`) search from the start of
        // the run and stop at the actor's first order. When two clicks on one
        // cell share a frame, the later order keeps the clicked cell.
        let mut assigned = std::collections::BTreeSet::new();
        for (member, destination) in members.iter().zip(destinations) {
            let first = assigned.insert(member.entity_id);
            // LandNearby promises each jumpjet its own cell on every order.
            if first
                || (rules.general.jumpjet_land_nearby > 0 && is_jumpjet(entities, member.entity_id))
            {
                run[member.command_index].set_formation_destination(destination);
            }
        }
    }
}

fn is_jumpjet(entities: &EntityStore, id: u64) -> bool {
    entities.get(id).is_some_and(|entity| {
        entity.locomotor.as_ref().is_some_and(|locomotor| {
            locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Jumpjet
        })
    })
}

/// With LandNearby enabled, reserve jumpjet landings in order. If another
/// jumpjet is bound for the same cell, try the nearest unclaimed legal one.
fn keep_jumpjets_off_promised_cells(
    entry: &EntryReadContext<'_>,
    members: &[group_destination::GroupDestinationMember],
    destinations: &mut [(i16, i16)],
) {
    let entities = entry.entities;
    let range = entry.rules.general.jumpjet_land_nearby;
    if range <= 0 {
        return;
    }
    let mut given = std::collections::BTreeSet::new();
    for (member, destination) in members.iter().zip(destinations) {
        let id = member.entity_id;
        if !is_jumpjet(entities, id) {
            continue;
        }
        let promised = |cell: (i16, i16), given: &std::collections::BTreeSet<(i16, i16)>| {
            given.contains(&cell) || airborne_jumpjet_bound_for(entities, cell, id).is_some()
        };
        let from = *destination;
        if promised(from, &given) {
            let mut cells: Vec<(i32, i32, i32)> = Vec::new();
            for dy in -range..=range {
                for dx in -range..=range {
                    let distance = dx * dx + dy * dy;
                    if distance != 0 && distance <= range * range {
                        cells.push((distance, dy, dx));
                    }
                }
            }
            cells.sort_unstable();
            let free = cells.into_iter().find_map(|(_, dy, dx)| {
                let x = i16::try_from(i32::from(from.0) + dx)
                    .ok()
                    .filter(|x| *x >= 0)?;
                let y = i16::try_from(i32::from(from.1) + dy)
                    .ok()
                    .filter(|y| *y >= 0)?;
                let clear = entry
                    .mover_can_enter(
                        id,
                        (x, y),
                        InfantryEntryArgs::REPAIR,
                        crate::sim::movement::infantry_entry::EntryQueryMode::CheckLocomotor,
                    )
                    .is_ok_and(|code| code == 0);
                (clear && !promised((x, y), &given)).then_some((x, y))
            });
            if let Some(cell) = free {
                *destination = cell;
            }
        }
        given.insert(*destination);
    }
}

struct GroupMemberTarget {
    entity_id: u64,
    movement_zone: MovementZone,
    height: i32,
    zone: Option<u32>,
}

/// A bridge with no fixed deck uses the standard height above ground.
fn spread_height(terrain: &ResolvedTerrainGrid, cell: NativeCellIdentity) -> i32 {
    let level = i32::from(terrain.native_cell_ground_fields(cell).0 as i8);
    if terrain.native_cell_flags(cell) & BRIDGE_FLAG_STRUCTURAL != 0 {
        terrain
            .corrected_high_bridge_deck_at(cell)
            .map_or(level + BRIDGE_DECK_HEIGHT_LEVELS, i32::from)
    } else {
        level
    }
}

fn within_spread_band(target_height: i32, candidate_height: i32) -> bool {
    (candidate_height - target_height).abs() <= 2
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "group_spread_gate_tests.rs"]
mod group_spread_gate_tests;
