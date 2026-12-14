//! Command admission and scheduled batch execution.
//!
//! Preserves envelope insertion order, due filtering, house order and staged
//! group destinations. The world frame chooses ingress and tail call positions;
//! `world_commands` implements each individual command payload. Queue state
//! remains on Simulation for persistence and replay.

use super::Simulation;
use super::queued_command::QueuedCommand;
use crate::sim::command_queue::{
    CommandDispatchClock, CommandDispatchHouse, CommandDispatchMode, DoListEvent, DoListHost,
    DoListInsertion, DoListRetimeWindow,
};
use crate::sim::control_authority::CommandCapability;
use crate::sim::world::FrameEffects;

use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::command::MoveTogetherRecord;
use crate::sim::command::{
    ABSTRACT_OBJECT_TARGET_KIND, CELL_TARGET_KIND, Command, CommandEnvelope, CommandSender,
    MEGAMISSION_ACTION_OFFSET, MEGAMISSION_DESTINATION_KIND_OFFSET,
    MEGAMISSION_DESTINATION_VALUE_OFFSET, MEGAMISSION_OPCODE, MEGAMISSION_SECONDARY_KIND_OFFSET,
    MEGAMISSION_SECONDARY_VALUE_OFFSET, MEGAMISSION_SOURCE_KIND_OFFSET,
    MEGAMISSION_SOURCE_VALUE_OFFSET, MegaMissionRecord,
};
use crate::sim::command_queue::DoList;
use crate::sim::command_queue::LocalCommandStage;
use crate::sim::command_queue::NativeCommandOccupancy;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::group_destination;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::jumpjet_cruise::airborne_jumpjet_bound_for;
use crate::sim::world::network_commands::network_timing_host_house;
use crate::sim::world::object_entry::mover_can_enter;
use crate::sim::world::world_commands::command_actor_outside_scope;
use crate::sim::world::world_commands::decode_native_command_record;
use crate::sim::world::world_commands::encode_archive_record;
use crate::sim::world::world_commands::encode_options_record;
use crate::sim::world::world_commands::house_command_record;
use crate::sim::world::world_commands::local_grant_source;
use crate::sim::world::world_commands::resolve_command_grant_source;
use crate::sim::world::world_commands::superweapon_command_from_record;
use crate::sim::world::world_orders::control_projection;
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS;

impl Simulation {
    /// Foot's cell click constructs MoveFlash before it issues the unit order
    /// (4D7EB5..4D8065), outside EventClass. In LAN/WOL the native flash joins
    /// a local unsynced list (4D7F28..4D8062). Keep that local action off the
    /// packet FIFO while using the existing ingress and animation owners:
    /// `spawn_move_flash` makes the network flash a local anim. Offline
    /// flashes retain their established tail timing, including animation
    /// identities and any constructor RNG.
    fn command_uses_frame_ingress(command: &Command, is_network: bool) -> bool {
        command.uses_frame_ingress() || is_network && matches!(command, Command::MoveFlash { .. })
    }

    /// Queue_Options647040 checks the current House's result/death flags and
    /// appends OPTIONS. Full admission returns false without opening a menu.
    pub fn queue_options_request(&mut self) -> bool {
        queue_options_request(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.pending_commands,
            &mut self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            self.replaying_recorded_commands,
        )
    }
}

/// Queue_Options647040 checks the current House's result/death flags and
/// appends OPTIONS. Full admission returns false without opening a menu.
pub fn queue_options_request(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &mut LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    replaying_recorded_commands: bool,
) -> bool {
    let Some(owner) = control_projection(session, houses).local_command_house() else {
        return false;
    };
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    if house.has_won() || house.has_lost() || house.is_to_die() {
        return false;
    }
    let Some(record) = encode_options_record(session, houses, owner) else {
        return false;
    };
    issue_local_command(
        entities,
        session,
        houses,
        pending_commands,
        local_commands,
        dispatch_reserved_slots,
        frame_command_admissions,
        replaying_recorded_commands,
        CommandEnvelope::synchronized(record, session.tick()),
    )
}

/// Queue admission only: neither an accepted input nor a capacity wait
/// proves any gameplay effect. Keep the public bool APIs for other callers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LocalCommandAdmission {
    Accepted,
    Capacity,
    Rejected,
}

impl Simulation {
    pub(crate) fn issue_local_command_receipt(&mut self, command: CommandEnvelope)
        -> LocalCommandAdmission {
        self.issue_local_commands_receipt([command])
    }

    /// Same native preparation and capacity check as the UI batch API,
    /// but preserve the reason for a cooperative L2 client's wait.
    pub(crate) fn issue_local_commands_receipt(&mut self,
        commands:impl IntoIterator<Item=CommandEnvelope>)->LocalCommandAdmission {
        issue_local_commands_receipt(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.pending_commands,
            &mut self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            self.replaying_recorded_commands,
            commands,
        )
    }

    /// Submit a freshly produced local command. Native events share the local
    /// command bound; local selection/Options use their ingress.
    /// The result describes queue admission, not whether input was handled.
    pub fn issue_local_command(&mut self, command: CommandEnvelope) -> bool {
        issue_local_command(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.pending_commands,
            &mut self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            self.replaying_recorded_commands,
            command,
        )
    }
}

/// Submit a freshly produced local command. Native events share the local
/// command bound; local selection/Options use their ingress.
/// The result describes queue admission, not whether input was handled.
pub fn issue_local_command(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &mut LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    replaying_recorded_commands: bool,
    command: CommandEnvelope,
) -> bool {
    issue_local_commands(
        entities,
        session,
        houses,
        pending_commands,
        local_commands,
        dispatch_reserved_slots,
        frame_command_admissions,
        replaying_recorded_commands,
        [command],
    )
}

impl Simulation {
    /// An input batch is accepted whole or left for the UI to retry.
    /// The existing local FIFO remains its only owner; it is never spread over
    /// arbitrary execution frames merely to fit a packet or native stage.
    pub fn issue_local_commands(
        &mut self,
        commands: impl IntoIterator<Item = CommandEnvelope>,
    ) -> bool {
        issue_local_commands(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.pending_commands,
            &mut self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            self.replaying_recorded_commands,
            commands,
        )
    }
}

/// An input batch is accepted whole or left for the UI to retry.
/// The existing local FIFO remains its only owner; it is never spread over
/// arbitrary execution frames merely to fit a packet or native stage.
pub fn issue_local_commands(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &mut LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    replaying_recorded_commands: bool,
    commands: impl IntoIterator<Item = CommandEnvelope>,
) -> bool {
    issue_local_commands_receipt(
        entities, session, houses, pending_commands, local_commands,
        dispatch_reserved_slots, frame_command_admissions,
        replaying_recorded_commands, commands,
    ) == LocalCommandAdmission::Accepted
}

fn issue_local_commands_receipt(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &mut LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    replaying_recorded_commands: bool,
    commands: impl IntoIterator<Item = CommandEnvelope>,
) -> LocalCommandAdmission {
    if replaying_recorded_commands {
        return LocalCommandAdmission::Rejected;
    }
    let network = session.execution_topology().is_lockstep();
    let mut prepared = Vec::new();
    let mut valid = true;
    for command in commands {
        valid &= prepare_local_command(entities, session, houses, command, &mut prepared);
    }
    let native = prepared
        .iter()
        .filter(|(entry, ingress)| {
            !*ingress
                && crate::sim::command_queue::LocalCommandEvent::consumes_native_outlist_slot(entry)
        })
        .count();
    let control = prepared.iter().all(|(entry, ingress)| {
        *ingress
            || entry.record().is_some_and(|record| {
                matches!(
                    record.opcode(),
                    crate::sim::command::TIMING_OPCODE
                        | crate::sim::command::PROCESS_TIME_OPCODE
                        | crate::sim::command::EXIT_OPCODE
                        | crate::sim::command::REMOVE_PLAYER_OPCODE
                )
            })
    });
    let limit = if network {
        let source = local_command_source(session, houses, &*local_commands).or_else(|| {
            prepared
                .iter()
                .find_map(|(entry, _)| entry.record().map(|record| record.house_id()))
        });
        source.map_or(0, |house| {
            local_command_slots_for(
                &*pending_commands,
                &*local_commands,
                dispatch_reserved_slots,
                house,
                control,
            )
        })
    } else {
        available_local_command_slots(
            session,
            houses,
            &*pending_commands,
            &*local_commands,
            dispatch_reserved_slots,
        )
    };
    if !valid {
        return LocalCommandAdmission::Rejected;
    }
    if native > limit {
        return LocalCommandAdmission::Capacity;
    }
    for (entry, ingress) in prepared {
        valid &= if ingress {
            admit_queued_command(
                session,
                pending_commands,
                &*local_commands,
                dispatch_reserved_slots,
                frame_command_admissions,
                entry,
                false,
                DoListInsertion::Back,
            )
        } else {
            local_commands.try_push_bounded(
                entry,
                if network {
                    crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY
                } else {
                    crate::sim::command_queue::SINGLE_PLAYER_COMMAND_CAPACITY
                },
            )
        };
    }
    if valid { LocalCommandAdmission::Accepted }
    else { LocalCommandAdmission::Rejected }
}

fn prepare_local_command(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    command: CommandEnvelope,
    prepared: &mut Vec<(QueuedCommand, bool)>,
) -> bool {
    if session.has_custom_control_grants()
        && let Command::PlanningRecord { record } | Command::SynchronizedRecord { record } =
            &command.payload
        && (local_grant_source(session, houses).map(|(source, _)| source)
            != Some(record.house_id())
            || super::planning::planning_dispatch_record(record))
    {
        return false;
    }
    if crate::sim::world::Simulation::command_uses_frame_ingress(
        &command.payload,
        session.execution_topology().is_lockstep(),
    ) {
        prepared.push((QueuedCommand::from_envelope(command), true));
        return true;
    }
    if let Command::SetRally {
        rx,
        ry,
        producer_ids,
    } = &command.payload
    {
        let mut valid = true;
        for &producer in producer_ids {
            if let Some(record) = encode_archive_record(
                entities,
                session,
                houses,
                producer,
                crate::sim::command::MegaMissionTarget::Cell {
                    x: *rx as i16,
                    y: *ry as i16,
                },
            ) {
                prepared.push((
                    QueuedCommand::from_envelope(CommandEnvelope::synchronized(
                        record,
                        command.execute_tick,
                    )),
                    false,
                ));
            } else {
                valid = false;
            }
        }
        return valid;
    }
    if let Command::ArchiveObject {
        entity_id,
        target_id,
    } = &command.payload
    {
        let Some(target_id) = i32::try_from(*target_id).ok() else {
            return false;
        };
        let Some(record) = encode_archive_record(
            entities,
            session,
            houses,
            *entity_id,
            crate::sim::command::MegaMissionTarget::Object { id: target_id },
        ) else {
            return false;
        };
        prepared.push((
            QueuedCommand::from_envelope(CommandEnvelope::synchronized(
                record,
                command.execute_tick,
            )),
            false,
        ));
        return true;
    }
    prepared.push((QueuedCommand::from_envelope(command), false));
    true
}

impl Simulation {
    /// Derived input backlog for the normal UI and capture diagnostics.
    pub fn pending_local_command_count(&self) -> usize {
        self.local_commands.native_len()
    }

    pub fn available_local_command_slots(&self) -> usize {
        available_local_command_slots(
            &self.session,
            &self.houses,
            &self.pending_commands,
            &self.local_commands,
            &self.dispatch_reserved_slots,
        )
    }
}

pub fn available_local_command_slots(
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
) -> usize {
    local_command_slots(
        session,
        houses,
        pending_commands,
        local_commands,
        dispatch_reserved_slots,
        false,
    )
}

fn local_command_slots(
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    include_control_reserve: bool,
) -> usize {
    if !session.execution_topology().is_lockstep() {
        return crate::sim::command_queue::SINGLE_PLAYER_COMMAND_CAPACITY
            .saturating_sub(local_commands.native_len())
            .saturating_sub(pending_commands.native_len())
            .saturating_sub(dispatch_reserved_slots.total);
    }
    let Some(house) = local_command_source(session, houses, local_commands) else {
        return 0;
    };
    local_command_slots_for(
        pending_commands,
        local_commands,
        dispatch_reserved_slots,
        house,
        include_control_reserve,
    )
}

fn local_command_slots_for(
    pending_commands: &DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    house: i8,
    include_control_reserve: bool,
) -> usize {
    let reserved = if include_control_reserve {
        0
    } else {
        crate::sim::command_queue::NETWORK_CONTROL_RESERVE
    };
    crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY
        .saturating_sub(reserved)
        .saturating_sub(local_commands.native_len())
        .saturating_sub(pending_commands.native_house_len(house))
        .saturating_sub(dispatch_reserved_slots.for_house(house))
}

/// This process's command sender: its current House's index, or its own
/// network source while players share Houses.
pub(super) fn local_command_source(
    session: &ScenarioSession,
    houses: &Houses,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
) -> Option<i8> {
    if session.has_custom_control_grants() {
        return local_grant_source(session, houses).map(|(source, _)| source);
    }
    local_view_command_source(session, houses).or_else(|| {
        local_commands
            .iter()
            .find_map(|entry| entry.record().map(|record| record.house_id()))
    })
}

pub(super) fn local_admitted_command_source(
    session: &ScenarioSession,
    houses: &Houses,
) -> Option<i8> {
    if session.watcher() {
        return None;
    }
    if session.shares_houses() {
        return session.local_shared_house_source();
    }
    local_view_command_source(session, houses)
}

fn local_view_command_source(session: &ScenarioSession, houses: &Houses) -> Option<i8> {
    let view = session.local_view_identity();
    if let Some(source) = view.shared_house_source {
        return Some(source);
    }
    view.current_house
        .and_then(|owner| {
            houses
                .order()
                .iter()
                .position(|candidate| *candidate == owner)
        })
        .and_then(|index| i8::try_from(index).ok())
}

fn queued_command_entries<'w>(
    pending_commands: &'w DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &'w LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
) -> impl Iterator<Item = &'w QueuedCommand> + 'w {
    pending_commands
        .iter()
        .chain(local_commands.iter())
        .filter(|entry| !entry.is_processed())
}

fn queued_commands<'w>(
    entities: &'w EntityStore,
    session: &'w ScenarioSession,
    houses: &'w Houses,
    pending_commands: &'w DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &'w LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
) -> impl Iterator<Item = CommandEnvelope> + 'w {
    queued_command_entries(pending_commands, local_commands)
        .map(|entry| entry.diagnostic_envelope(entities, session, houses))
}

/// Add_Event_To_DoList clears the processed bit only on fresh admission.
/// The dispatcher reserves its moved FIFO's slots until retirement.
pub(super) fn admit_queued_command(
    session: &ScenarioSession,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    mut command: QueuedCommand,
    record: bool,
    insertion: DoListInsertion,
) -> bool {
    command.clear_processed();
    let receipt = record.then(|| command.replay_envelope());
    let accepted = pending_commands.admit_bounded(
        command,
        *dispatch_reserved_slots,
        if session.execution_topology().is_lockstep() {
            crate::sim::command_queue::NETWORK_COMMAND_CAPACITY
        } else {
            // Room stays for the queued input, so its transfer is never refused.
            crate::sim::command_queue::SINGLE_PLAYER_DOLIST_CAPACITY
                .saturating_sub(local_commands.native_len())
        },
        if session.execution_topology().is_lockstep() {
            crate::sim::command_queue::NETWORK_SOURCE_DOLIST_CAPACITY
        } else {
            usize::MAX
        },
        insertion,
    );
    if accepted && let Some(receipt) = receipt {
        frame_command_admissions.push(receipt);
    }
    accepted
}

impl Simulation {
    /// Admit received bytes without decoding their actor, House or frame.
    /// Execute_DoList64C380 owns those checks at its post-Logic boundary.
    pub fn admit_native_command_record(
        &mut self,
        record: crate::sim::command::CommandRecord,
    ) -> bool {
        admit_native_command_record(
            &self.session,
            &mut self.pending_commands,
            &self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            record,
        )
    }
}

/// Admit received bytes without decoding their actor, House or frame.
/// Execute_DoList64C380 owns those checks at its post-Logic boundary.
pub fn admit_native_command_record(
    session: &ScenarioSession,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    record: crate::sim::command::CommandRecord,
) -> bool {
    admit_queued_command(
        session,
        pending_commands,
        local_commands,
        dispatch_reserved_slots,
        frame_command_admissions,
        QueuedCommand::Native {
            record,
            diagnostic_issue_tick: session.tick(),
        },
        true,
        DoListInsertion::Back,
    )
}

impl Simulation {
    /// Offline transfer retains each native frame and all FIFO positions.
    /// Physical network send selection and retiming still belong to transport.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn transfer_local_commands(&mut self) {
        transfer_local_commands(
            &self.session,
            &mut self.pending_commands,
            &mut self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            self.replaying_recorded_commands,
        )
    }
}

/// Offline transfer retains each native frame and all FIFO positions.
/// Physical network send selection and retiming still belong to transport.
pub(crate) fn transfer_local_commands(
    session: &ScenarioSession,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &mut LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    replaying_recorded_commands: bool,
) {
    let count = local_commands.len();
    let entries: Vec<_> = local_commands.take_prefix(count).collect();
    for command in entries {
        if replaying_recorded_commands {
            // The recorded accepted stream owns due input. A snapshot
            // may also retain future input not present in this batch.
            let future = command.record().map_or_else(
                || {
                    command
                        .semantic()
                        .is_some_and(|entry| entry.execute_tick > session.tick().saturating_add(1))
                },
                |record| record.frame_stamp() > session.binary_frame() as i32,
            );
            if !future {
                continue;
            }
        }
        admit_queued_command(
            session,
            pending_commands,
            &*local_commands,
            dispatch_reserved_slots,
            frame_command_admissions,
            command,
            true,
            DoListInsertion::Back,
        );
    }
}

impl Simulation {
    /// Queue one already-admitted synchronized/deferred command, or a local
    /// frame-ingress action, for future execution. Fresh local events must use
    /// [`Self::issue_local_command`] so they retain their OutList occupancy.
    ///
    /// This is an append-only ingress: it preserves the command owner, execution
    /// tick, and insertion position exactly. It does not sort, retime, normalize,
    /// intern, deduplicate, or apply the negotiated input delay.
    pub fn queue_command(&mut self, command: CommandEnvelope) {
        queue_command(
            &self.session,
            &mut self.pending_commands,
            &self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            self.replaying_recorded_commands,
            command,
        )
    }
}

/// Queue one already-admitted synchronized/deferred command, or a local
/// frame-ingress action, for future execution. Fresh local events must use
/// [`Self::issue_local_command`] so they retain their OutList occupancy.
///
/// This is an append-only ingress: it preserves the command owner, execution
/// tick, and insertion position exactly. It does not sort, retime, normalize,
/// intern, deduplicate, or apply the negotiated input delay.
pub fn queue_command(
    session: &ScenarioSession,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    replaying_recorded_commands: bool,
    command: CommandEnvelope,
) {
    if replaying_recorded_commands {
        return;
    }
    let record = !crate::sim::world::Simulation::command_uses_frame_ingress(
        &command.payload,
        session.execution_topology().is_lockstep(),
    );
    admit_queued_command(
        session,
        pending_commands,
        local_commands,
        dispatch_reserved_slots,
        frame_command_admissions,
        QueuedCommand::from_envelope(command),
        record,
        DoListInsertion::Back,
    );
}

impl Simulation {
    /// Already-ordered arrivals share one admitted FIFO, including commands
    /// whose native codec has not yet been ported.
    pub fn queue_commands(&mut self, commands: impl IntoIterator<Item = CommandEnvelope>) {
        queue_commands(
            &self.session,
            &mut self.pending_commands,
            &self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            self.replaying_recorded_commands,
            commands,
        )
    }
}

/// Already-ordered arrivals share one admitted FIFO, including commands
/// whose native codec has not yet been ported.
pub fn queue_commands(
    session: &ScenarioSession,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    replaying_recorded_commands: bool,
    commands: impl IntoIterator<Item = CommandEnvelope>,
) {
    for command in commands {
        queue_command(
            session,
            pending_commands,
            local_commands,
            dispatch_reserved_slots,
            frame_command_admissions,
            replaying_recorded_commands,
            command,
        );
    }
}

impl Simulation {
    /// Defensive queue snapshot for sealed input diagnostics and tests.
    /// Insertion order, stamps and payloads are copied without admitting,
    /// draining or exposing writable queue state. Ordinary rendering does not
    /// call this diagnostic boundary.
    pub fn pending_command_snapshot(&self) -> Vec<CommandEnvelope> {
        pending_command_snapshot(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &self.pending_commands,
            &self.local_commands,
        )
    }
}

/// Defensive queue snapshot for sealed input diagnostics and tests.
/// Insertion order, stamps and payloads are copied without admitting,
/// draining or exposing writable queue state. Ordinary rendering does not
/// call this diagnostic boundary.
pub fn pending_command_snapshot(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
) -> Vec<CommandEnvelope> {
    queued_commands(entities, session, houses, pending_commands, local_commands).collect()
}

impl Simulation {
    /// Whether provisional local selection still has authoritative queued
    /// work. Derive this from the existing queue; selected-bit equality cannot
    /// distinguish an unconsumed snapshot from later lifecycle deselection.
    pub fn has_pending_selection_commands(&self) -> bool {
        has_pending_selection_commands(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &self.pending_commands,
            &self.local_commands,
        )
    }

    /// Whether queued input may change this house's active production.
    pub(crate) fn has_pending_production_commands(&self, owner: InternedId) -> bool {
        use crate::sim::command::{PlaceRecord, ProductionRecord, TargetHouseRecord};
        queued_command_entries(&self.pending_commands, &self.local_commands).any(|entry| {
            if let Some(record) = entry.record() {
                if let Some(targeted) = TargetHouseRecord::decode(record) {
                    return self.houses.order().get(usize::from(targeted.target_house)) == Some(&owner)
                        && (ProductionRecord::decode(&targeted.command).is_some()
                            || PlaceRecord::decode(&targeted.command).is_some());
                }
                return crate::sim::world::world_commands::command_sender_owner(
                    &self.session, &self.houses, record.house_id(),
                ) == Some(owner)
                    && (ProductionRecord::decode(record).is_some()
                        || PlaceRecord::decode(record).is_some());
            }
            entry.semantic().is_some_and(|command| {
                command.owner == owner && matches!(command.payload,
                    Command::QueueProduction { .. } | Command::SuspendProduction { .. }
                    | Command::CancelProductionByType { .. } | Command::PlaceReadyBuilding { .. })
            })
        })
    }

    /// A pending own primary event may toggle the flag before a new one.
    pub(crate) fn has_pending_primary_commands(&self, owner: InternedId) -> bool {
        queued_commands(
            &self.substrate.entities, &self.session, &self.houses,
            &self.pending_commands, &self.local_commands,
        )
        .any(|command| command.owner == owner
            && matches!(command.payload, Command::TogglePrimaryFactory { .. }))
    }
}

/// Whether provisional local selection still has authoritative queued
/// work. Derive this from the existing queue; selected-bit equality cannot
/// distinguish an unconsumed snapshot from later lifecycle deselection.
pub fn has_pending_selection_commands(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
) -> bool {
    queued_commands(entities, session, houses, pending_commands, local_commands)
        .any(|command| matches!(command.payload, Command::Select { .. }))
}

// Rules-indexed records stay raw in the queues. Resolve their command
// view through the same owner as execution before projecting paid input.
fn queued_commands_with_rules<'a>(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    session: &'a ScenarioSession,
    houses: &'a Houses,
    terrain: Option<&'a ResolvedTerrainGrid>,
    pending_commands: &'a DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &'a LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    rules: &'a RuleSet,
) -> impl Iterator<Item = CommandEnvelope> + 'a {
    queued_commands(entities, session, houses, pending_commands, local_commands).map(
        move |mut command| {
            if let Command::SynchronizedRecord { record } = &command.payload
                && let Some((owner, payload, _)) = superweapon_command_from_record(
                    playfield_bounds,
                    playfield_size_height,
                    interner,
                    session,
                    houses,
                    terrain,
                    record,
                    rules,
                )
            {
                command.owner = owner;
                command.payload = payload;
            }
            command
        },
    )
}

impl Simulation {
    /// Read-only keyboard-slot projection of each object's control group
    /// (Techno+214, or a network game's local slot) and the accepted local
    /// assignment queue. It preserves immediate assign/recall input before the
    /// next ingress without retaining a second membership list.
    /// Native731060 stores parameter-1; digit0 registers parameter10.
    pub fn projected_control_groups(&self) -> [Vec<u64>; 10] {
        projected_control_groups(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &self.pending_commands,
            &self.local_commands,
        )
    }
}

/// Read-only keyboard-slot projection of each object's control group
/// (Techno+214, or a network game's local slot) and the accepted local
/// assignment queue. It preserves immediate assign/recall input before the
/// next ingress without retaining a second membership list.
/// Native731060 stores parameter-1; digit0 registers parameter10.
pub fn projected_control_groups(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
) -> [Vec<u64>; 10] {
    project_control_groups(
        entities,
        session,
        houses,
        pending_commands,
        local_commands,
        entities.iter_sorted().map(|(_, entity)| entity),
    )
}

fn project_control_groups<'a>(
    entity_store: &'a EntityStore,
    session: &'a ScenarioSession,
    houses: &'a Houses,
    pending_commands: &'a DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &'a LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    entities: impl Iterator<Item = &'a crate::sim::game_entity::GameEntity>,
) -> [Vec<u64>; 10] {
    // The queued assignments, in queue order; usually none. Each object's
    // group follows from its own stored group and these alone.
    let assignments: Vec<(i32, std::collections::HashSet<u64>)> = queued_commands(
        entity_store,
        session,
        houses,
        pending_commands,
        local_commands,
    )
    .filter_map(|command| match command.payload {
        Command::AssignControlGroup { group, entity_ids } => {
            Some((group, entity_ids.into_iter().collect()))
        }
        _ => None,
    })
    .collect();
    let control = (!assignments.is_empty()).then(|| control_projection(session, houses));
    let mut slots = std::array::from_fn(|_| Vec::new());
    for entity in entities {
        let current = entity.control_group();
        let group = control.as_ref().map_or(current, |control| {
            assignments
                .iter()
                .fold(current, |current, (group, selected)| {
                    crate::sim::world::Simulation::assigned_control_group(
                        control, entity, current, *group, selected,
                    )
                })
        });
        if (0..10).contains(&group) {
            slots[((group + 1) % 10) as usize].push(entity.stable_id());
        }
    }
    slots
}

impl Simulation {
    /// Read-only input projection; accepted commands remain the sole authority.
    pub fn pending_paid_super_weapon_sequence(
        &self,
        owner: InternedId,
        source: InternedId,
        rules: &RuleSet,
    ) -> Option<u64> {
        pending_paid_super_weapon_sequence(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.pending_commands,
            &self.local_commands,
            owner,
            source,
            rules,
        )
    }
}

/// Read-only input projection; accepted commands remain the sole authority.
pub fn pending_paid_super_weapon_sequence(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    pending_commands: &DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    owner: InternedId,
    source: InternedId,
    rules: &RuleSet,
) -> Option<u64> {
    queued_commands_with_rules(
        playfield_bounds,
        playfield_size_height,
        entities,
        interner,
        session,
        houses,
        terrain,
        pending_commands,
        local_commands,
        rules,
    )
    .filter_map(|command| match &command.payload {
        Command::BeginPaidSuperWeapon { selection, .. }
            if command.owner == owner && selection.source == source =>
        {
            Some(selection.sequence)
        }
        _ => None,
    })
    .max()
}

impl Simulation {
    /// Provisional input projection of the existing queue, not a second
    /// lifecycle. In particular, cancel-before-source-exec and save-before-exec
    /// need no unsaved client nonce/latch. Admission is still execution-owned.
    pub fn projected_paid_super_weapon_selection(
        &self,
        owner: InternedId,
        rules: &RuleSet,
    ) -> Option<(crate::sim::superweapon::PaidSuperWeaponSelection, bool)> {
        projected_paid_super_weapon_selection(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.super_weapons,
            &self.pending_commands,
            &self.local_commands,
            owner,
            rules,
        )
    }
}

/// Provisional input projection of the existing queue, not a second
/// lifecycle. In particular, cancel-before-source-exec and save-before-exec
/// need no unsaved client nonce/latch. Admission is still execution-owned.
pub fn projected_paid_super_weapon_selection(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    pending_commands: &DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    owner: InternedId,
    rules: &RuleSet,
) -> Option<(crate::sim::superweapon::PaidSuperWeaponSelection, bool)> {
    let mut selected = super_weapons
        .paid_selection(owner)
        .map(|ticket| (ticket, false));
    for command in queued_commands_with_rules(
        playfield_bounds,
        playfield_size_height,
        entities,
        interner,
        session,
        houses,
        terrain,
        pending_commands,
        local_commands,
        rules,
    )
    .filter(|command| command.owner == owner)
    {
        match command.payload {
            Command::BeginPaidSuperWeapon { selection, .. } => selected = Some((selection, true)),
            Command::CancelPaidSuperWeapon { selection }
            | Command::CompletePaidSuperWeapon { selection, .. }
                if selected.is_some_and(|(ticket, _)| ticket == selection) =>
            {
                selected = None
            }
            _ => {}
        }
    }
    selected
}

impl Simulation {
    /// Speed after the next ordinary frame's local Options ingress and then
    /// its admitted live-speed events, in canonical house/insertion order.
    ///
    /// This read-only projection lets fresh-map and snapshot replacement sync
    /// client UI without consuming or applying a pending authoritative command.
    pub fn projected_in_game_options_speed(&self) -> Option<u8> {
        projected_in_game_options_speed(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &self.pending_commands,
            &self.local_commands,
        )
    }
}

/// Speed after the next ordinary frame's local Options ingress and then
/// its admitted live-speed events, in canonical house/insertion order.
///
/// This read-only projection lets fresh-map and snapshot replacement sync
/// client UI without consuming or applying a pending authoritative command.
pub fn projected_in_game_options_speed(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
) -> Option<u8> {
    let mut projected = u8::try_from(session.game_options().game_speed)
        .ok()
        .filter(|speed| crate::sim::game_options::is_selectable_game_speed(*speed));
    let execute_tick = session.tick().saturating_add(1);
    let queued: Vec<_> = queued_command_entries(pending_commands, local_commands)
        .filter_map(|entry| entry.projected_envelope(entities, session, houses))
        .collect();
    let house_order = due_command_house_order(session, houses, queued.iter(), execute_tick);
    // Match execution phases: all local Options ingress first, then all
    // eligible EventClass tails. Interleaving them by House can predict
    // a different speed from the one the frame actually commits.
    for at_tail in [false, true] {
        for &owner in &house_order {
            let Some(house) = houses.get(&owner) else {
                continue;
            };
            if at_tail && !house.event_dispatch_eligible() {
                continue;
            }
            for command in queued
                .iter()
                .filter(|command| command.execute_tick <= execute_tick && command.owner == owner)
            {
                let speed = match (at_tail, &command.payload) {
                    (false, Command::SetGameSpeed { speed })
                    | (true, Command::LiveGameSpeed { speed }) => speed,
                    _ => continue,
                };
                if crate::sim::game_options::is_selectable_game_speed(*speed) {
                    projected = Some(*speed);
                }
            }
        }
    }
    projected
}

impl Simulation {
    /// Whether an executed EXIT command's terminal edge waits to be taken.
    pub fn executed_exit_owner_pending(&self) -> bool {
        self.executed_exit_owner.is_some()
    }

    /// Consume the terminal edge raised by one executed EXIT command.
    pub fn take_executed_exit_owner(&mut self) -> Option<InternedId> {
        self.executed_exit_owner.take()
    }

    /// Whether [`Self::take_departed_senders`] would hand any over, read
    /// without taking the world for writing.
    pub fn has_departed_senders(&self) -> bool {
        has_departed_senders(&self.departed_senders)
    }
}

/// Whether [`Self::take_departed_senders`] would hand any over, read
/// without taking the world for writing.
pub fn has_departed_senders(departed_senders: &Vec<i8>) -> bool {
    !departed_senders.is_empty()
}

impl Simulation {
    /// Drain the remote EXIT senders the executor recorded.
    pub fn take_departed_senders(&mut self) -> Vec<i8> {
        take_departed_senders(&mut self.departed_senders)
    }
}

/// Drain the remote EXIT senders the executor recorded.
pub fn take_departed_senders(departed_senders: &mut Vec<i8>) -> Vec<i8> {
    std::mem::take(&mut *departed_senders)
}

impl Simulation {
    /// Only local frame-ingress actions leave the FIFO before Logic. Native
    /// and semantic tail events stay in place until the canonical DoList scan.
    pub fn take_due_commands(&mut self) -> Vec<CommandEnvelope> {
        take_due_commands(&self.session, &mut self.pending_commands)
    }
}

/// Only local frame-ingress actions leave the FIFO before Logic. Native
/// and semantic tail events stay in place until the canonical DoList scan.
pub fn take_due_commands(
    session: &ScenarioSession,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
) -> Vec<CommandEnvelope> {
    let execute_tick = session.tick().saturating_add(1);
    let is_network = session.execution_topology().is_lockstep();
    pending_commands
        .take_where(|entry| {
            entry.semantic().is_some_and(|command| {
                crate::sim::world::Simulation::command_uses_frame_ingress(
                    &command.payload,
                    is_network,
                ) && command.execute_tick <= execute_tick
            })
        })
        .into_iter()
        .filter_map(|entry| match entry {
            QueuedCommand::Semantic { envelope, .. } => Some(envelope),
            _ => None,
        })
        .collect()
}

impl Simulation {
    /// Component fixtures can drain a transferred batch instead of running
    /// unrelated world AI. Production never uses this early extraction.
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_frame_commands_for_test(&mut self) -> Vec<CommandEnvelope> {
        take_frame_commands_for_test(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.pending_commands,
            &mut self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            self.replaying_recorded_commands,
        )
    }
}

/// Component fixtures can drain a transferred batch instead of running
/// unrelated world AI. Production never uses this early extraction.
#[cfg(any(test, feature = "test-support"))]
pub fn take_frame_commands_for_test(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &mut LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    replaying_recorded_commands: bool,
) -> Vec<CommandEnvelope> {
    transfer_local_commands(
        session,
        pending_commands,
        local_commands,
        dispatch_reserved_slots,
        frame_command_admissions,
        replaying_recorded_commands,
    );
    let native_frame = session.binary_frame() as i32;
    let tick = session.tick().saturating_add(1);
    let entries = pending_commands.take_where(|entry| {
        entry.record().map_or_else(
            || {
                entry
                    .semantic()
                    .is_some_and(|command| command.execute_tick <= tick)
            },
            |record| record.frame_stamp() <= native_frame,
        )
    });
    entries
        .into_iter()
        .map(|entry| entry.diagnostic_envelope(entities, session, houses))
        .collect()
}

impl Simulation {
    /// Native replay/input imports join the same FIFO at the frame boundary.
    /// Only local frame-ingress actions have already executed before Logic.
    pub(super) fn admit_frame_commands(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Vec<CommandEnvelope> {
        crate::sim::production::publish_production_changes(self, rules, effects);
        for command in commands {
            if Self::command_uses_frame_ingress(
                &command.payload,
                self.session.execution_topology().is_lockstep(),
            ) {
                self.frame_command_admissions.push(command.clone());
            } else {
                admit_queued_command(
                    &self.session,
                    &mut self.pending_commands,
                    &self.local_commands,
                    &self.dispatch_reserved_slots,
                    &mut self.frame_command_admissions,
                    QueuedCommand::from_envelope(command.clone()),
                    true,
                    DoListInsertion::Back,
                );
            }
        }
        Vec::new()
    }
}

/// House-generated events use the same local/deferred owners. Playback
/// supplies these admissions, so their regenerated writes are suppressed.
/// Shared PlanMgr events regenerate in their own publication owner.
pub(super) fn issue_generated_frame_commands(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &mut LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    replaying_recorded_commands: bool,
    generated: Vec<CommandEnvelope>,
) {
    let execute_tick = session.tick().saturating_add(1);
    for command in generated {
        if command.execute_tick <= execute_tick {
            let _ = issue_local_command(
                entities,
                session,
                houses,
                pending_commands,
                local_commands,
                dispatch_reserved_slots,
                frame_command_admissions,
                replaying_recorded_commands,
                command,
            );
        } else {
            queue_command(
                session,
                pending_commands,
                &*local_commands,
                dispatch_reserved_slots,
                frame_command_admissions,
                replaying_recorded_commands,
                command,
            );
        }
    }
}

impl Simulation {
    pub fn take_due_replay_commands(
        &mut self,
        commands: impl IntoIterator<Item = CommandEnvelope>,
    ) -> Vec<CommandEnvelope> {
        self.set_debug_session_context(crate::sim::cheats::DebugSessionContext::Replay);
        self.replaying_recorded_commands = true;
        self.frame_command_admissions.clear();
        let commands: Vec<_> = commands.into_iter().collect();
        for recorded in &commands {
            let expected = QueuedCommand::from_envelope(recorded.clone());
            let same = |entry: &QueuedCommand| match (entry.record(), expected.record()) {
                (Some(a), Some(b)) => a == b,
                (None, None) => entry.semantic() == expected.semantic(),
                _ => false,
            };
            if self.pending_commands.remove_first(same).is_none() {
                self.local_commands.remove_first(same);
            }
        }
        commands
    }

    /// VERA-only: one command and its spawn-refresh report: a Deploy whose MCV left
    /// the store or carries the `TerminalLifetime` dying mark counts as a spawn.
    ///
    /// A Wasm module listening hears the outcome afterwards: `Commanded` on
    /// each actor of an applied command, `OrderRefused` for a refused one
    /// (`sim::ext_modules::orders`).
    fn apply_one_due_command(
        &mut self,
        sender: CommandSender,
        cmd: &CommandEnvelope,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> (bool, bool) {
        // Scatter's found-cell arm immediately runs the locomotor. Its
        // authoritative bridge flag can change before the ordinary movement
        // phase, so that phase must rebuild its derived navigation view too.
        let scatter_bridge_before = match cmd.payload {
            Command::Scatter { entity_id } => self
                .substrate
                .entities
                .status(entity_id)
                .map(|status| (entity_id, status.on_bridge())),
            _ => None,
        };
        // PLACE resolves the completed Factory head before dispatch and may
        // release it during settlement. Capture only this derived refresh
        // fact now; the production owner remains the placement authority.
        let placed_building_owner = successful_non_wall_placement_owner(
            &self.interner,
            &self.production,
            &self.session,
            &self.houses,
            cmd,
            true,
            rules,
        );
        let outcome = self.apply_command_with_overlays(
            sender,
            cmd.owner,
            &cmd.payload,
            rules,
            overlay_registry,
            frame_effects,
        );
        let applied = outcome.is_ok();
        let placed_building_owner = placed_building_owner.filter(|_| applied);
        let synchronous_deploy = applied
            && matches!(cmd.payload, Command::DeployMcv { entity_id }
            if self.substrate.entities.status(entity_id).is_none_or(|status| status.is_dying()));
        let spawned_entity = synchronous_deploy
            || placed_building_owner.is_some()
            || applied && matches!(cmd.payload, Command::PlaceProducedMobile { .. })
            || applied
                && matches!(&cmd.payload, Command::SynchronizedRecord { record }
                if house_command_record(&self.session, &self.houses, record).is_some_and(|(_, record)|
                    crate::sim::command::PlaceRecord::decode(&record).is_some()
                        || crate::sim::command::SuperBuildingPlaceRecord::decode(&record).is_some()))
            || applied
                && matches!(
                    cmd.payload,
                    Command::LaunchSuperWeapon { .. }
                        | Command::CompletePaidSuperWeapon { .. }
                        | Command::BeginPaidSuperWeapon { .. }
                )
            || scatter_bridge_before.is_some_and(|(id, before)| {
                self.substrate
                    .entities
                    .status(id)
                    .is_some_and(|status| status.on_bridge() != before)
            });
        self.raise_module_command_outcome(rules, frame_effects, cmd, outcome);
        (applied, spawned_entity)
    }
}

pub(super) fn successful_non_wall_placement_owner(
    interner: &StringInterner,
    production: &ProductionState,
    session: &ScenarioSession,
    houses: &Houses,
    command: &CommandEnvelope,
    applied: bool,
    rules: &RuleSet,
) -> Option<InternedId> {
    if let Command::SynchronizedRecord { record } = &command.payload {
        let (owner, record) = house_command_record(session, houses, record)?;
        let event = crate::sim::command::PlaceRecord::decode(&record)?;
        let category = crate::sim::production::ProductionSelection {
            rtti: event.rtti,
            type_index: event.type_index,
            naval: event.naval != 0,
        }
        .category(rules)?;
        let held = production
            .factories()
            .view(owner, category)?
            .complete_object()?;
        return (applied
            && interner
                .object_type(held.type_id, rules)
                .is_some_and(|object| {
                    object.category == crate::rules::object_type::ObjectCategory::Building
                        && !object.wall
                }))
        .then_some(owner);
    }
    let Command::PlaceReadyBuilding { type_id, .. } = command.payload else {
        return None;
    };
    (applied
        && interner
            .object_type(type_id, rules)
            .is_some_and(|object| !object.wall))
    .then_some(command.owner)
}

impl Simulation {
    /// The run key of `0x0064CDA0`'s caller: action, target and destination
    /// tokens (`0x0064CB0A..0x0064CB60`). `0x0064CDA0` returns at once unless
    /// the destination token is a Cell (`0x0064CDCA..0x0064CDDC`), so a Move
    /// onto an object, and an attack-move with a target or an object
    /// destination, have no key: each ends a run and is never spread. The
    /// click never sends an attack-move with both tokens.
    fn formation_key(command: &impl FormationCommand) -> Option<((u8, i32, u8, i32), u16, u16)> {
        if let Some(record) = command.formation_record() {
            return Self::native_formation_key(record);
        }
        let (mission, rx, ry) = match command.formation_semantic()? {
            Command::Move {
                target_rx,
                target_ry,
                ..
            } => (2, *target_rx, *target_ry),
            Command::AttackMove {
                target: None,
                destination: Some(crate::sim::combat::TargetKind::Cell(rx, ry)),
                ..
            } => (29, *rx, *ry),
            // 64CB0A..64CBDB groups all staged opcode4 records by mission,
            // target and destination tokens, including planning flags1/2.
            Command::PlanningRecord { record } => return Self::native_formation_key(record),
            _ => return None,
        };
        let (destination, _) = crate::sim::command::MegaMissionTarget::Cell {
            x: rx as i16,
            y: ry as i16,
        }
        .token()
        .ok()?;
        Some(((mission, 0, 0, destination), rx, ry))
    }

    fn native_formation_key(
        record: &crate::sim::command::CommandRecord,
    ) -> Option<((u8, i32, u8, i32), u16, u16)> {
        if let Some(order) = MoveTogetherRecord::decode(record) {
            let (x, y) = order.destination;
            let (token, _) = crate::sim::command::MegaMissionTarget::Cell {
                x: x as i16,
                y: y as i16,
            }
            .token()
            .ok()?;
            // Keep each synchronized click separate from ordinary spreads.
            return Some((
                (MoveTogetherRecord::OPCODE, order.group as i32, 0, token),
                x,
                y,
            ));
        }
        let p = record.payload();
        if record.opcode() != MEGAMISSION_OPCODE
            || p[MEGAMISSION_DESTINATION_KIND_OFFSET] != CELL_TARGET_KIND
        {
            return None;
        }
        let destination = i32::from_le_bytes(
            p[MEGAMISSION_DESTINATION_VALUE_OFFSET..MEGAMISSION_DESTINATION_KIND_OFFSET]
                .try_into()
                .ok()?,
        );
        let crate::sim::command::MegaMissionTarget::Cell { x, y } =
            crate::sim::command::MegaMissionTarget::from_token(destination, CELL_TARGET_KIND)?
        else {
            return None;
        };
        Some((
            //64CB42..64CB5C compares raw destination kind/DWORD. Different
            // tokens can project to the same WORD coordinates at6E6E20.
            (
                p[MEGAMISSION_ACTION_OFFSET],
                i32::from_le_bytes(
                    p[MEGAMISSION_SECONDARY_VALUE_OFFSET..MEGAMISSION_SECONDARY_KIND_OFFSET]
                        .try_into()
                        .ok()?,
                ),
                p[MEGAMISSION_SECONDARY_KIND_OFFSET],
                destination,
            ),
            x as u16,
            y as u16,
        ))
    }

    fn formation_entity_id(command: &impl FormationCommand) -> Option<u64> {
        let raw = command
            .formation_record()
            .or_else(|| match command.formation_semantic()? {
                Command::PlanningRecord { record } => Some(record),
                _ => None,
            });
        if let Some(record) = raw {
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
            Command::Move { entity_id, .. } | Command::AttackMove { entity_id, .. } => {
                Some(*entity_id)
            }
            _ => None,
        }
    }
}

/// What `0x0064CDA0` reads once for each member it probes, before the
/// candidates: the target's height (`0x0064D2AA..0x0064D2DF`), and the
/// target's zone for the member type's MovementZone (`+0x5B4`, GetZoneID
/// `0x0056D230` with bridge resolution on, `0x0064D407..0x0064D42C`).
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

/// One candidate's gates for one member, as `0x0064CDA0` reads them:
/// - the candidate's cell (`0x0064D4D6`) and `IsCellInPlayfield(candidate,
///   1)` (`0x0064D4E9`);
/// - its zone (`0x0056D230` with the cell's own bridge flag, `0x0064D51B`),
///   compared with the target's as the native DWORD (`0x0064D537`);
/// - the member's own `Can_Enter_Cell` (`vt+0x1AC` at `0x0064D52F`) with
///   no direction, the target's height and no source cell;
/// - the height band ([`within_spread_band`], `0x0064D53D..0x0064D592`).
///
/// A `None` zone is an inactive-deck walk that native never finishes; it
/// compares equal only to another `None`. A member whose `Can_Enter_Cell`
/// VERA cannot read (a retired receiver, a missing type or overlay registry)
/// refuses the candidate with 7 and a warning; native has no such outcome.
fn group_destination_candidate_facts(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    terrain: &ResolvedTerrainGrid,
    zones: &ZoneGrid,
    target: &GroupMemberTarget,
    candidate: (i16, i16),
) -> group_destination::CandidateFacts {
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup(candidate);
    if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        (i32::from(candidate.0), i32::from(candidate.1)),
        playfield_bounds,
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
    let can_enter_code = mover_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        resolved_terrain,
        overlays,
        ares_firestorm,
        id,
        candidate,
        args,
        crate::sim::movement::infantry_entry::EntryQueryMode::CheckLocomotor,
        rules,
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
/// The group spread `0x0064CDA0` per run (`0x0064CB0A..0x0064CB60`): each Foot
/// member's coordinates (Location) and source cell.
///
/// VERA-only: in a LAN or WOL game a member outside the sender's scope is
/// left out, and a run left with fewer than two orders keeps its clicked
/// cells, as if `sender` had not ordered that member. Retail's member loop
/// (`0x0064CE59..0x0064CEDF`) tests only Foot and tube (`+0x684`), never
/// the owner, and `Execute_DoList` spreads every run of two or more
/// (`0x0064CBA4..0x0064CBDB`). Fixtures that skip the rule pass `None`.
pub(super) fn adjust_staged_megamission_destinations(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    commands: &mut [impl FormationCommand],
    rules: &RuleSet,
    sender: Option<CommandDispatchHouse>,
) {
    let (Some(terrain), Some(zones)) = (resolved_terrain, zone_grid) else {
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
        let Some(key) = crate::sim::world::Simulation::formation_key(&commands[run_start]) else {
            run_start += 1;
            continue;
        };
        let mut run_end = run_start + 1;
        while run_end < commands.len()
            && crate::sim::world::Simulation::formation_key(&commands[run_end]) == Some(key)
        {
            run_end += 1;
        }
        let mut orders = run_end - run_start;
        if orders > 1 {
            let clicked_target = (key.1 as i16, key.2 as i16);
            //64CDE9 resolves the Cell;64CDF6 returns for the shared
            // dummy before member collection or destination rewrites.
            if NativeCellQuery::canonical(terrain).lookup(clicked_target)
                == NativeCellIdentity::Dummy
            {
                run_start = run_end;
                continue;
            }
            let mut members = Vec::new();
            for (command_index, command) in commands[run_start..run_end].iter().enumerate() {
                let Some(entity_id) = crate::sim::world::Simulation::formation_entity_id(command)
                else {
                    continue;
                };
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
                ) || entity.active_tube().is_some()
                {
                    continue;
                }
                let location = crate::sim::movement::ground_pose::object_location(
                    entity,
                    status.on_bridge(),
                    Some(terrain),
                );
                //64D27A reads the probe ray's origin through vt+0x4C. An
                // error names a state native has no outcome for (a Tube
                // member is filtered above, a Foot always has a
                // locomotor), where the Location is the Head_To fallback.
                let navigation = foot_navigation_coordinate(entities, resolved_terrain, entity_id)
                    .unwrap_or(location);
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
                run_start = run_end;
                continue;
            }
            let mut member_target: Option<GroupMemberTarget> = None;
            // Only plain vehicle moves can use spare ground slots.
            // Keep mission targets, shared infantry cells and trains intact.
            let plain_move = rules.general.astar_corridor
                && matches!(key.0.0, 2 | MoveTogetherRecord::OPCODE)
                && key.0.2 == 0;
            let mut assignments = group_destination::distribute_on_terrain(
                clicked_target,
                &members,
                Some(terrain),
                |member| {
                    use crate::rules::locomotor_type::{LocomotorKind, SpeedType};
                    plain_move
                        && entities.get(member.entity_id).is_some_and(|e| {
                            e.category() == EntityCategory::Unit
                                && e.unit_follower().is_none()
                                && e.locomotor
                                    .as_ref()
                                    .is_some_and(|l| l.active_kind() == LocomotorKind::Drive)
                                && interner.object_type(e.type_ref(), rules).is_some_and(|ty| {
                                    !ty.is_train
                                        && matches!(
                                            ty.speed_type,
                                            SpeedType::Track | SpeedType::Wheel
                                        )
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
                    group_destination_candidate_facts(
                        playfield_bounds,
                        object_placement_scope_depth,
                        occupancy,
                        raw_occupation,
                        entities,
                        slave_managers,
                        interner,
                        terrain_objects,
                        session,
                        debug_tools,
                        fog,
                        alliances,
                        teams,
                        houses,
                        resolved_terrain,
                        overlays,
                        ares_firestorm,
                        rules,
                        terrain,
                        zones,
                        target,
                        candidate,
                    )
                },
            );
            keep_jumpjets_off_promised_cells(
                playfield_bounds,
                object_placement_scope_depth,
                occupancy,
                raw_occupation,
                entities,
                slave_managers,
                interner,
                terrain_objects,
                session,
                debug_tools,
                fog,
                alliances,
                teams,
                houses,
                resolved_terrain,
                overlays,
                ares_firestorm,
                &members,
                &mut assignments,
                rules,
            );
            for assignment in assignments {
                let Some(command) = commands.get_mut(run_start + assignment.command_index) else {
                    continue;
                };
                command.set_formation_destination(assignment.destination);
            }
        }
        run_start = run_end;
    }
}

/// VERA `[JumpjetControls] LandNearby=` (off by default, no native
/// counterpart), after the spread `0x0064CDA0` has run unchanged: a
/// Jumpjet member whose cell another airborne Jumpjet is bound for, or an
/// earlier Jumpjet of this run was given, takes the nearest cell within
/// the key's range that neither holds and that it may enter outright. With
/// no such cell it keeps the spread's.
fn keep_jumpjets_off_promised_cells(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    members: &[group_destination::GroupDestinationMember],
    assignments: &mut [group_destination::GroupDestinationAssignment],
    rules: &RuleSet,
) {
    let range = rules.general.jumpjet_land_nearby;
    if range <= 0 {
        return;
    }
    let mut given = std::collections::BTreeSet::new();
    for assignment in assignments {
        let Some(id) = members
            .iter()
            .find(|member| member.command_index == assignment.command_index)
            .map(|member| member.entity_id)
        else {
            continue;
        };
        let jumpjet = entities.get(id).is_some_and(|entity| {
            entity.locomotor.as_ref().is_some_and(|locomotor| {
                locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Jumpjet
            })
        });
        if !jumpjet {
            continue;
        }
        let promised = |cell: (i16, i16), given: &std::collections::BTreeSet<(i16, i16)>| {
            given.contains(&cell) || airborne_jumpjet_bound_for(entities, cell, id).is_some()
        };
        let from = assignment.destination;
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
                let clear = mover_can_enter(
                    playfield_bounds,
                    object_placement_scope_depth,
                    occupancy,
                    raw_occupation,
                    entities,
                    slave_managers,
                    interner,
                    terrain_objects,
                    session,
                    debug_tools,
                    fog,
                    alliances,
                    teams,
                    houses,
                    terrain,
                    overlays,
                    ares_firestorm,
                    id,
                    (x, y),
                    InfantryEntryArgs::REPAIR,
                    crate::sim::movement::infantry_entry::EntryQueryMode::CheckLocomotor,
                    rules,
                )
                .is_ok_and(|code| code == 0);
                (clear && !promised((x, y), &given)).then_some((x, y))
            });
            if let Some(cell) = free {
                assignment.destination = cell;
            }
        }
        given.insert(assignment.destination);
    }
}

/// Canonical receiver order for every due command in one master frame.
/// Registered HouseClass order wins; standalone-fixture owners are appended
/// in their first issue order, matching the established tail dispatcher.
fn due_command_house_order<'a>(
    session: &ScenarioSession,
    houses: &Houses,
    commands: impl IntoIterator<Item = &'a CommandEnvelope>,
    execute_tick: u64,
) -> Vec<InternedId> {
    let mut house_order = houses.order().to_vec();
    for command in commands.into_iter().filter(|command| {
        crate::sim::world::Simulation::command_uses_frame_ingress(
            &command.payload,
            session.execution_topology().is_lockstep(),
        ) && command.execute_tick <= execute_tick
    }) {
        if !house_order.contains(&command.owner) {
            house_order.push(command.owner);
        }
    }
    house_order
}

impl Simulation {
    /// Apply session/local-input transitions before triggers and live Logic.
    /// Offline Options stores GameSpeed before the next MainTick. Native
    /// MainTick55D8AB/55D8B4 -> Command Execute5367F0 -> P732280/Select5F4520
    /// also commits local selection before Logic55DC9E, unlike EventClass's
    /// late tail. Transport its snapshot through the existing receiver here,
    /// so a same-frame Destroy/Deselect cannot be undone by delayed replay.
    /// Source/order and executed cleanup controls:
    /// tools/input_oracle/selection_navigation.{py,json,meta.json,md}.
    pub(super) fn apply_due_frame_ingress_commands(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        execute_tick: u64,
        frame_effects: &mut FrameEffects<'_>,
    ) -> usize {
        let mut executed_commands = 0usize;
        let is_network = self.session.execution_topology().is_lockstep();
        for owner in
            due_command_house_order(&self.session, &self.houses, commands.iter(), execute_tick)
        {
            for command in commands.iter().filter(|command| {
                command.execute_tick <= execute_tick
                    && command.owner == owner
                    && Self::command_uses_frame_ingress(&command.payload, is_network)
            }) {
                match &command.payload {
                    Command::SetGameSpeed { speed } => {
                        if self.houses.contains_key(&owner) {
                            let _ = self.session.apply_in_game_speed(*speed);
                        }
                    }
                    Command::Select { .. }
                    | Command::AssignControlGroup { .. }
                    | Command::MoveFlash { .. } => {
                        let _ = self.apply_one_due_command(
                            CommandSender::Player(None),
                            command,
                            rules,
                            Some(rules.overlay_registry()),
                            frame_effects,
                        );
                    }
                    _ => unreachable!("frame-ingress predicate admitted a tail command"),
                }
                // Preserve the established dispatcher convention: every due
                // envelope is consumed/counts even when validation rejects it.
                executed_commands += 1;
            }
        }
        executed_commands
    }

    /// Apply admitted tail commands in HouseClass registration
    /// order. Each eligible house preserves insertion order within the normal and
    /// staged-megamission streams. Returns
    /// `(executed_commands, spawned_entities)`. A sale or undeploy order only
    /// starts the Selling mission: the building leaves the map at its last
    /// visit (`Simulation::visit_building_down`).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn apply_due_commands(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        execute_tick: u64,
        frame_effects: &mut FrameEffects<'_>,
    ) -> (usize, bool) {
        self.dispatch_owned_commands(commands, rules, execute_tick, frame_effects)
            .expect("component command dispatch must succeed")
    }

    /// VERA improvement: a computer house's own orders (VERA AI's commander,
    /// `sim::vera_commander`), executed as the Wasm modules' house orders
    /// are: each group is the player commands its house's player would send,
    /// spread as a player's group order is and executed by the same receiver.
    /// Returns whether one spawned an object.
    pub fn apply_house_order_groups(
        &mut self,
        groups: Vec<Vec<CommandEnvelope>>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let mut spawned = false;
        for mut order in groups {
            adjust_staged_megamission_destinations(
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
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &mut order,
                rules,
                None,
            );
            self.ext_modules.begin_command_group();
            match self.house_connect_group(&order) {
                Some(Ok(widened)) => order = widened,
                Some(Err(())) => {
                    for command in &order {
                        self.raise_module_command_outcome(
                            rules,
                            frame_effects,
                            command,
                            Err(crate::sim::command::CommandRefusal::Other),
                        );
                    }
                    continue;
                }
                None => {}
            }
            for command in &order {
                spawned |= self
                    .apply_one_due_command(
                        CommandSender::HouseOrder,
                        command,
                        rules,
                        Some(rules.overlay_registry()),
                        frame_effects,
                    )
                    .1;
            }
        }
        spawned
    }

    /// Wasm modules' house orders (RFC 0001 section 6g), after the frame's
    /// player commands: each order is the player commands its house's player
    /// would send, spread as a player's group order is and executed by the
    /// same receiver. Returns whether one spawned an object.
    pub(super) fn run_ext_module_orders(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        if self.ext_modules.is_empty() {
            return false;
        }
        let groups = self.take_due_ext_module_orders(
            self.session.binary_frame(),
            self.session.tick(),
            rules,
        );
        self.apply_house_order_groups(groups, rules, frame_effects)
    }
}

/// How Execute_DoList scans this session's DoList.
pub(super) fn command_dispatch_mode(session: &ScenarioSession) -> CommandDispatchMode {
    if session.execution_topology().command_queue_route() == super::CommandQueueRoute::Multiplayer {
        CommandDispatchMode::Network
    } else {
        CommandDispatchMode::SinglePlayer
    }
}

impl Simulation {
    pub(super) fn dispatch_owned_commands(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        execute_tick: u64,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(usize, bool), (super::NetworkCommandError, usize, bool)> {
        let is_network = self.session.execution_topology().is_lockstep();
        for command in commands
            .iter()
            .filter(|command| !Self::command_uses_frame_ingress(&command.payload, is_network))
        {
            admit_queued_command(
                &self.session,
                &mut self.pending_commands,
                &self.local_commands,
                &self.dispatch_reserved_slots,
                &mut self.frame_command_admissions,
                QueuedCommand::from_envelope(command.clone()),
                true,
                DoListInsertion::Back,
            );
        }
        let mut list = std::mem::take(&mut self.pending_commands);
        self.dispatch_reserved_slots = list.native_occupancy();
        // One scan per command sender, in sender order. A sender is its
        // House's index, as in gamemd's House scan, unless players share
        // Houses (VERA): each of them then gets its own scan of that House.
        // A watcher sends nothing, so no sender is its current player.
        let local_source = self.session.local_shared_house_source();
        let watcher = self.session.watcher();
        let mut houses: Vec<_> = self
            .session
            .network_sources(self.houses.order().len())
            .filter_map(|(source, house)| {
                let owner = *self.houses.order().get(house)?;
                let current_player = !watcher
                    && match local_source {
                        Some(local) => local == source,
                        None => self.session.current_house() == Some(owner),
                    };
                Some(
                    CommandDispatchHouse::new(owner, source, true)
                        .with_current_player(current_player),
                )
            })
            .collect();
        if self.houses.is_empty() {
            for entry in list.iter() {
                if let Some(command) = entry.semantic()
                    && !houses.iter().any(|house| house.owner == command.owner)
                {
                    houses.push(CommandDispatchHouse::new(command.owner, -1, true));
                }
            }
        }
        let clock = CommandDispatchClock {
            native_frame: self.session.binary_frame() as i32,
            execute_tick,
        };
        let mode = command_dispatch_mode(&self.session);
        let mut host = WorldCommandHost {
            sim: self,
            rules,
            frame_effects: frame_effects.reborrow(),
            execute_tick,
            spawned: false,
            executed: 0,
        };
        let result = list.dispatch(clock, &houses, mode, &mut host);
        let spawned = host.spawned;
        let executed = host.executed;
        self.dispatch_reserved_slots = Default::default();
        let mut newly_admitted = std::mem::take(&mut self.pending_commands);
        list.append_retained(&mut newly_admitted);
        self.pending_commands = list;
        result
            .map(|summary| (summary.executed, spawned))
            .map_err(|cause| (cause, executed, spawned))
    }
}

/// One view of the shared formation algorithm for stored native records and
/// semantic component fixtures. It never resolves an actor to obtain a key.
pub(super) trait FormationCommand {
    fn formation_record(&self) -> Option<&crate::sim::command::CommandRecord>;
    fn admitted_formation_record(&self) -> Option<&crate::sim::command::CommandRecord> {
        None
    }
    fn formation_semantic(&self) -> Option<&Command>;
    fn set_formation_destination(&mut self, destination: (i16, i16));
}

/// The destination rewrite of the group spread `0x0064CDA0`.
fn write_formation_destination(
    record: &mut crate::sim::command::CommandRecord,
    destination: (i16, i16),
) {
    // VERA untrusted-command security deviation: the getter `0x006E6E20` can
    // project a raw token to coordinates no Cell token expresses. The record
    // keeps its own token, as a run of one does, so the order cannot end the
    // game on every machine.
    let Ok((token, _)) = crate::sim::command::MegaMissionTarget::Cell {
        x: destination.0,
        y: destination.1,
    }
    .token() else {
        return;
    };
    if record.opcode() == MoveTogetherRecord::OPCODE {
        MoveTogetherRecord::assign(record, destination);
        return;
    }
    record.payload_mut()[MEGAMISSION_DESTINATION_VALUE_OFFSET..MEGAMISSION_DESTINATION_KIND_OFFSET]
        .copy_from_slice(&token.to_le_bytes());
}

impl FormationCommand for Command {
    fn formation_record(&self) -> Option<&crate::sim::command::CommandRecord> {
        match self {
            Command::PlanningRecord { record } => Some(record),
            _ => None,
        }
    }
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
    fn formation_record(&self) -> Option<&crate::sim::command::CommandRecord> {
        self.payload.formation_record()
    }
    fn formation_semantic(&self) -> Option<&Command> {
        Some(&self.payload)
    }
    fn set_formation_destination(&mut self, destination: (i16, i16)) {
        self.payload.set_formation_destination(destination);
    }
}

impl FormationCommand for QueuedCommand {
    fn formation_record(&self) -> Option<&crate::sim::command::CommandRecord> {
        self.record()
            .or_else(|| self.semantic()?.formation_record())
    }
    fn admitted_formation_record(&self) -> Option<&crate::sim::command::CommandRecord> {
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

struct WorldCommandHost<'a, 'r, 'e> {
    sim: &'a mut Simulation,
    rules: &'r RuleSet,
    frame_effects: FrameEffects<'e>,
    execute_tick: u64,
    spawned: bool,
    executed: usize,
}

impl DoListHost<QueuedCommand> for WorldCommandHost<'_, '_, '_> {
    type Error = super::NetworkCommandError;

    fn house_is_eligible(&self, house: CommandDispatchHouse) -> bool {
        self.sim.houses.is_empty()
            || self
                .sim
                .houses
                .get(&house.owner)
                .is_some_and(|state| state.event_dispatch_eligible())
    }

    fn may_admit_ineligible(&self, house: CommandDispatchHouse) -> bool {
        !self.sim.ext_modules.is_empty()
            && self.sim.dispatch_reserved_slots.for_house(house.house_id) > 0
    }

    /// The plan dispatches (planning flag 2) of a computer House's paths,
    /// which only a Wasm module's house orders give it (RFC 0001 6g).
    /// They are generated on every machine, never received
    /// (`admit_received`), so no peer can send one for a computer House.
    fn admits_ineligible(&self, _house: CommandDispatchHouse, entry: &QueuedCommand) -> bool {
        !self.sim.ext_modules.is_empty()
            && entry
                .record()
                .is_some_and(super::planning::planning_dispatch_record)
    }

    fn late_entry(&mut self, _house: CommandDispatchHouse, _entry: &QueuedCommand) {}

    fn frame_info(
        &mut self,
        _house: CommandDispatchHouse,
        entry: &QueuedCommand,
    ) -> Result<bool, Self::Error> {
        let record = entry.record().ok_or_else(|| {
            super::NetworkCommandError::Unavailable("FRAMEINFO requires native bytes".to_owned())
        })?;
        self.frame_effects
            .compare_frame_info(record, self.sim.session.binary_frame() as i32)
    }

    fn adjust_megamissions(&mut self, house: CommandDispatchHouse, entries: &mut [QueuedCommand]) {
        adjust_staged_megamission_destinations(
            self.sim.playfield_bounds(),
            self.sim.object_placement_scope_depth(),
            &self.sim.substrate.occupancy,
            &self.sim.substrate.raw_cell_occupation,
            &self.sim.substrate.entities,
            &self.sim.substrate.slave_managers,
            &self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.session,
            &self.sim.debug_tools,
            &self.sim.fog,
            &self.sim.house_alliances,
            &*self.sim.team_script_vm,
            &self.sim.houses,
            self.sim.map.zone_grid.as_ref(),
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            &self.sim.ares_firestorm,
            entries,
            self.rules,
            Some(house),
        );
    }

    fn execute(
        &mut self,
        _house: CommandDispatchHouse,
        entry: &QueuedCommand,
        _late: bool,
        window: &mut DoListRetimeWindow,
    ) {
        self.executed += 1;
        if let Some(record) = entry.record()
            && matches!(
                record.opcode(),
                crate::sim::command::TIMING_OPCODE | crate::sim::command::PROCESS_TIME_OPCODE
            )
        {
            let publisher = network_timing_host_house(&self.sim.session, &self.sim.houses);
            let applied = self
                .sim
                .session
                .apply_network_timing_record(record, window, publisher);
            // The same borrowed post-dispatch observation covers the native
            // EventClass4C800C/4C80B1 tail, including rejected publishers.
            self.frame_effects
                .command_applied(self.sim, record, applied);
            return;
        }
        if let Some(record) = entry.record()
            && record.opcode() == crate::sim::command::planning_batch::OPCODE
        {
            // Keep a large click ahead of a same-frame commit, including the
            // last packet of a split click. Its members use the usual live
            // sender/actor checks. Generated missions still get the normal
            // formation spread together when their leg starts.
            if let Some(orders) = crate::sim::command::planning_batch::unpack(record) {
                // Unit types cannot change between members of one Connect.
                // Discard negative capability checks before the next record.
                self.sim.planning.unarmed_in_batch = Some(Default::default());
                for order in orders {
                    self.execute_order(&QueuedCommand::Native {
                        record: order,
                        diagnostic_issue_tick: self.execute_tick,
                    });
                }
                self.sim.planning.unarmed_in_batch = None;
            }
            return;
        }
        self.execute_order(entry);
    }
}

impl WorldCommandHost<'_, '_, '_> {
    fn execute_order(&mut self, entry: &QueuedCommand) {
        let command = match entry {
            QueuedCommand::Native { record, .. } => decode_native_command_record(
                &self.sim.substrate.entities,
                &self.sim.session,
                &self.sim.houses,
                record,
                self.execute_tick,
            ),
            QueuedCommand::Semantic { envelope, .. } => Some(envelope.clone()),
        };
        if let Some(command) = command {
            let (applied, spawned) = self.sim.apply_one_due_command(
                CommandSender::Player(entry.record().map(|record| record.house_id())),
                &command,
                self.rules,
                Some(self.rules.overlay_registry()),
                &mut self.frame_effects,
            );
            if let Some(record) = entry.record() {
                self.frame_effects
                    .command_applied(self.sim, record, applied);
            }
            self.spawned |= spawned;
        }
    }
}

/// The target facts `0x0064CDA0` reads once per probed member.
struct GroupMemberTarget {
    entity_id: u64,
    movement_zone: MovementZone,
    height: i32,
    zone: Option<u32>,
}

/// The spread's height of a Cell: its signed level (`+0x11B`), plus
/// `BRIDGE_DECK_HEIGHT_LEVELS` on the bridge flag (`+0x140 & 0x100`) in the
/// absence of a fixed deck. The target's is EBX (`0x0064D2AA..0x0064D2DF`),
/// which Can_Enter_Cell receives;
/// a candidate's is measured against it (`0x0064D55F..0x0064D592`).
/// Native executions: tools/spatial_oracle/group_spread_gates.{py,json,meta.json}.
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

/// A candidate more than two levels from the target's height ends the
/// member's probes (`JG` at `0x0064D575` and `0x0064D592`).
fn within_spread_band(target_height: i32, candidate_height: i32) -> bool {
    (candidate_height - target_height).abs() <= 2
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "group_spread_gate_tests.rs"]
mod group_spread_gate_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "command_admission_tests.rs"]
mod command_admission_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "move_flash_ingress_tests.rs"]
mod move_flash_ingress_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "control_group_ingress_tests.rs"]
mod control_group_ingress_tests;
