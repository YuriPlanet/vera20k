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
use crate::sim::command::{
    ABSTRACT_OBJECT_TARGET_KIND, CELL_TARGET_KIND, Command, CommandEnvelope, CommandSender,
    MEGAMISSION_ACTION_OFFSET, MEGAMISSION_DESTINATION_KIND_OFFSET,
    MEGAMISSION_DESTINATION_VALUE_OFFSET, MEGAMISSION_OPCODE, MEGAMISSION_SECONDARY_KIND_OFFSET,
    MEGAMISSION_SECONDARY_VALUE_OFFSET, MEGAMISSION_SOURCE_KIND_OFFSET,
    MEGAMISSION_SOURCE_VALUE_OFFSET, MegaMissionRecord,
};
use crate::sim::intern::InternedId;
use crate::sim::movement::group_destination;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::pathfinding::zone_map::ZoneGrid;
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
        let Some(owner) = self.control_projection().local_command_house() else {
            return false;
        };
        let Some(house) = self.houses.get(&owner) else {
            return false;
        };
        if house.has_won() || house.has_lost() || house.is_to_die() {
            return false;
        }
        let Some(record) = self.encode_options_record(owner) else {
            return false;
        };
        self.issue_local_command(CommandEnvelope::synchronized(record, self.session.tick()))
    }

    /// Submit a freshly produced local command. Native events share the local
    /// command bound; local selection/Options use their ingress.
    /// The result describes queue admission, not whether input was handled.
    pub fn issue_local_command(&mut self, command: CommandEnvelope) -> bool {
        self.issue_local_commands([command])
    }

    /// An input batch is accepted whole or left for the UI to retry.
    /// The existing local FIFO remains its only owner; it is never spread over
    /// arbitrary execution frames merely to fit a packet or native stage.
    pub fn issue_local_commands(
        &mut self,
        commands: impl IntoIterator<Item = CommandEnvelope>,
    ) -> bool {
        if *self.replaying_recorded_commands {
            return false;
        }
        let network = self.session.execution_topology().is_lockstep();
        let mut prepared = Vec::new();
        let mut valid = true;
        for command in commands {
            valid &= self.prepare_local_command(command, &mut prepared);
        }
        let native = prepared
            .iter()
            .filter(|(entry, ingress)| {
                !*ingress
                    && crate::sim::command_queue::LocalCommandEvent::consumes_native_outlist_slot(
                        entry,
                    )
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
            let source = self.local_command_source().or_else(|| {
                prepared
                    .iter()
                    .find_map(|(entry, _)| entry.record().map(|record| record.house_id()))
            });
            source.map_or(0, |house| self.local_command_slots_for(house, control))
        } else {
            self.available_local_command_slots()
        };
        if !valid || native > limit {
            return false;
        }
        for (entry, ingress) in prepared {
            valid &= if ingress {
                self.admit_queued_command(entry, false, DoListInsertion::Back)
            } else {
                self.local_commands.try_push_bounded(
                    entry,
                    if network {
                        crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY
                    } else {
                        crate::sim::command_queue::SINGLE_PLAYER_COMMAND_CAPACITY
                    },
                )
            };
        }
        valid
    }

    fn prepare_local_command(
        &self,
        command: CommandEnvelope,
        prepared: &mut Vec<(QueuedCommand, bool)>,
    ) -> bool {
        if self.session.has_custom_control_grants()
            && let Command::PlanningRecord { record } | Command::SynchronizedRecord { record } =
                &command.payload
            && (self.local_grant_source().map(|(source, _)| source) != Some(record.house_id())
                || super::planning::planning_dispatch_record(record))
        {
            return false;
        }
        if Self::command_uses_frame_ingress(
            &command.payload,
            self.session.execution_topology().is_lockstep(),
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
                if let Some(record) = self.encode_archive_record(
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
            let Some(record) = self.encode_archive_record(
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

    /// Derived input backlog for the normal UI and capture diagnostics.
    pub fn pending_local_command_count(&self) -> usize {
        self.local_commands.native_len()
    }

    pub fn available_local_command_slots(&self) -> usize {
        self.local_command_slots(false)
    }

    fn local_command_slots(&self, include_control_reserve: bool) -> usize {
        if !self.session.execution_topology().is_lockstep() {
            return crate::sim::command_queue::SINGLE_PLAYER_COMMAND_CAPACITY
                .saturating_sub(self.local_commands.native_len())
                .saturating_sub(self.pending_commands.native_len())
                .saturating_sub(self.dispatch_reserved_slots.total);
        }
        let Some(house) = self.local_command_source() else {
            return 0;
        };
        self.local_command_slots_for(house, include_control_reserve)
    }

    fn local_command_slots_for(&self, house: i8, include_control_reserve: bool) -> usize {
        let reserved = if include_control_reserve {
            0
        } else {
            crate::sim::command_queue::NETWORK_CONTROL_RESERVE
        };
        crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY
            .saturating_sub(reserved)
            .saturating_sub(self.local_commands.native_len())
            .saturating_sub(self.pending_commands.native_house_len(house))
            .saturating_sub(self.dispatch_reserved_slots.for_house(house))
    }

    /// This process's command sender: its current House's index, or its own
    /// network source while players share Houses.
    pub(super) fn local_command_source(&self) -> Option<i8> {
        if self.session.has_custom_control_grants() {
            return self.local_grant_source().map(|(source, _)| source);
        }
        self.local_view_command_source().or_else(|| {
            self.local_commands
                .iter()
                .find_map(|entry| entry.record().map(|record| record.house_id()))
        })
    }

    pub(super) fn local_admitted_command_source(&self) -> Option<i8> {
        if self.session.watcher() {
            return None;
        }
        if self.session.shares_houses() {
            return self.session.local_shared_house_source();
        }
        self.local_view_command_source()
    }

    fn local_view_command_source(&self) -> Option<i8> {
        let view = self.session.local_view_identity();
        if let Some(source) = view.shared_house_source {
            return Some(source);
        }
        view.current_house
            .and_then(|owner| {
                self.houses
                    .order()
                    .iter()
                    .position(|candidate| *candidate == owner)
            })
            .and_then(|index| i8::try_from(index).ok())
    }

    fn queued_command_entries(&self) -> impl Iterator<Item = &QueuedCommand> + '_ {
        self.pending_commands
            .iter()
            .chain(self.local_commands.iter())
            .filter(|entry| !entry.is_processed())
    }

    fn queued_commands(&self) -> impl Iterator<Item = CommandEnvelope> + '_ {
        self.queued_command_entries()
            .map(|entry| entry.diagnostic_envelope(self))
    }

    /// Add_Event_To_DoList clears the processed bit only on fresh admission.
    /// The dispatcher reserves its moved FIFO's slots until retirement.
    pub(super) fn admit_queued_command(
        &mut self,
        mut command: QueuedCommand,
        record: bool,
        insertion: DoListInsertion,
    ) -> bool {
        command.clear_processed();
        let receipt = record.then(|| command.replay_envelope());
        let accepted = self.pending_commands.admit_bounded(
            command,
            *self.dispatch_reserved_slots,
            if self.session.execution_topology().is_lockstep() {
                crate::sim::command_queue::NETWORK_COMMAND_CAPACITY
            } else {
                // Room stays for the queued input, so its transfer is never refused.
                crate::sim::command_queue::SINGLE_PLAYER_DOLIST_CAPACITY
                    .saturating_sub(self.local_commands.native_len())
            },
            if self.session.execution_topology().is_lockstep() {
                crate::sim::command_queue::NETWORK_SOURCE_DOLIST_CAPACITY
            } else {
                usize::MAX
            },
            insertion,
        );
        if accepted && let Some(receipt) = receipt {
            self.frame_command_admissions.push(receipt);
        }
        accepted
    }

    /// Admit received bytes without decoding their actor, House or frame.
    /// Execute_DoList64C380 owns those checks at its post-Logic boundary.
    pub fn admit_native_command_record(
        &mut self,
        record: crate::sim::command::CommandRecord,
    ) -> bool {
        self.admit_queued_command(
            QueuedCommand::Native {
                record,
                diagnostic_issue_tick: self.session.tick(),
            },
            true,
            DoListInsertion::Back,
        )
    }

    /// Offline transfer retains each native frame and all FIFO positions.
    /// Physical network send selection and retiming still belong to transport.
    pub(crate) fn transfer_local_commands(&mut self) {
        let count = self.local_commands.len();
        let entries: Vec<_> = self.local_commands.take_prefix(count).collect();
        for command in entries {
            if *self.replaying_recorded_commands {
                // The recorded accepted stream owns due input. A snapshot
                // may also retain future input not present in this batch.
                let future = command.record().map_or_else(
                    || {
                        command.semantic().is_some_and(|entry| {
                            entry.execute_tick > self.session.tick().saturating_add(1)
                        })
                    },
                    |record| record.frame_stamp() > self.session.binary_frame() as i32,
                );
                if !future {
                    continue;
                }
            }
            self.admit_queued_command(command, true, DoListInsertion::Back);
        }
    }

    /// Queue one already-admitted synchronized/deferred command, or a local
    /// frame-ingress action, for future execution. Fresh local events must use
    /// [`Self::issue_local_command`] so they retain their OutList occupancy.
    ///
    /// This is an append-only ingress: it preserves the command owner, execution
    /// tick, and insertion position exactly. It does not sort, retime, normalize,
    /// intern, deduplicate, or apply the negotiated input delay. Returns true
    /// if the queue accepted the command.
    pub fn queue_command(&mut self, command: CommandEnvelope) -> bool {
        if *self.replaying_recorded_commands {
            return false;
        }
        let record = !Self::command_uses_frame_ingress(
            &command.payload,
            self.session.execution_topology().is_lockstep(),
        );
        self.admit_queued_command(
            QueuedCommand::from_envelope(command),
            record,
            DoListInsertion::Back,
        )
    }

    /// Already-ordered arrivals share one admitted FIFO, including commands
    /// whose native codec has not yet been ported.
    pub fn queue_commands(&mut self, commands: impl IntoIterator<Item = CommandEnvelope>) {
        for command in commands {
            self.queue_command(command);
        }
    }

    /// Defensive queue snapshot for sealed input diagnostics and tests.
    /// Insertion order, stamps and payloads are copied without admitting,
    /// draining or exposing writable queue state. Ordinary rendering does not
    /// call this diagnostic boundary.
    pub fn pending_command_snapshot(&self) -> Vec<CommandEnvelope> {
        self.queued_commands().collect()
    }

    /// Whether queued input may change this house's active production.
    pub(crate) fn has_pending_production_commands(&self, owner: InternedId) -> bool {
        use crate::sim::command::{PlaceRecord, ProductionRecord, TargetHouseRecord};
        self.queued_command_entries().any(|entry| {
            if let Some(record) = entry.record() {
                if let Some(targeted) = TargetHouseRecord::decode(record) {
                    return self.houses.order().get(usize::from(targeted.target_house)) == Some(&owner)
                        && (ProductionRecord::decode(&targeted.command).is_some()
                            || PlaceRecord::decode(&targeted.command).is_some());
                }
                return self.command_sender_owner(record.house_id()) == Some(owner)
                    && (ProductionRecord::decode(record).is_some() || PlaceRecord::decode(record).is_some());
            }
            entry.semantic().is_some_and(|command| {
                command.owner == owner && matches!(command.payload,
                    Command::QueueProduction { .. } | Command::SuspendProduction { .. }
                    | Command::CancelProductionByType { .. } | Command::PlaceReadyBuilding { .. })
            })
        })
    }

    /// A pending own primary event may toggle the flag before a new one.
    /// Used only by the optional assistant's output routing.
    pub(crate) fn has_pending_primary_commands(&self,owner:InternedId)->bool{
        self.queued_commands().any(|command|command.owner==owner
            &&matches!(command.payload,Command::TogglePrimaryFactory{..}))
    }

    /// Whether provisional local selection still has authoritative queued
    /// work. Derive this from the existing queue; selected-bit equality cannot
    /// distinguish an unconsumed snapshot from later lifecycle deselection.
    pub fn has_pending_selection_commands(&self) -> bool {
        self.queued_commands()
            .any(|command| matches!(command.payload, Command::Select { .. }))
    }

    // Rules-indexed records stay raw in the queues. Resolve their command
    // view through the same owner as execution before projecting paid input.
    fn queued_commands_with_rules<'a>(
        &'a self,
        rules: &'a RuleSet,
    ) -> impl Iterator<Item = CommandEnvelope> + 'a {
        self.queued_commands().map(move |mut command| {
            if let Command::SynchronizedRecord { record } = &command.payload
                && let Some((owner, payload)) = self.superweapon_command_from_record(record, rules)
            {
                command.owner = owner;
                command.payload = payload;
            }
            command
        })
    }

    /// Read-only keyboard-slot projection of each object's control group
    /// (Techno+214, or a network game's local slot) and the accepted local
    /// assignment queue. It preserves immediate assign/recall input before the
    /// next ingress without retaining a second membership list.
    /// Native731060 stores parameter-1; digit0 registers parameter10.
    pub fn projected_control_groups(&self) -> [Vec<u64>; 10] {
        self.project_control_groups(
            self.substrate
                .entities
                .iter_sorted()
                .map(|(_, entity)| entity),
        )
    }

    /// [`Self::projected_control_groups`] of the stored objects among `ids`
    /// alone, for a reader that only ever asks about those: each object's
    /// group follows from its own state and the queue, not from the others.
    pub fn projected_control_groups_of(
        &self,
        ids: impl IntoIterator<Item = u64>,
    ) -> [Vec<u64>; 10] {
        self.project_control_groups(
            ids.into_iter()
                .filter_map(|id| self.substrate.entities.get(id)),
        )
    }

    fn project_control_groups<'a>(
        &'a self,
        entities: impl Iterator<Item = &'a crate::sim::game_entity::GameEntity>,
    ) -> [Vec<u64>; 10] {
        // The queued assignments, in queue order; usually none. Each object's
        // group follows from its own stored group and these alone.
        let assignments: Vec<(i32, std::collections::HashSet<u64>)> = self
            .queued_commands()
            .filter_map(|command| match command.payload {
                Command::AssignControlGroup { group, entity_ids } => {
                    Some((group, entity_ids.into_iter().collect()))
                }
                _ => None,
            })
            .collect();
        let control = (!assignments.is_empty()).then(|| self.control_projection());
        let mut slots = std::array::from_fn(|_| Vec::new());
        for entity in entities {
            let current = entity.control_group();
            let group = control.as_ref().map_or(current, |control| {
                assignments
                    .iter()
                    .fold(current, |current, (group, selected)| {
                        Self::assigned_control_group(control, entity, current, *group, selected)
                    })
            });
            if (0..10).contains(&group) {
                slots[((group + 1) % 10) as usize].push(entity.stable_id());
            }
        }
        slots
    }

    /// Read-only input projection; accepted commands remain the sole authority.
    pub fn pending_paid_super_weapon_sequence(
        &self,
        owner: InternedId,
        source: InternedId,
        rules: &RuleSet,
    ) -> Option<u64> {
        self.queued_commands_with_rules(rules)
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

    /// Provisional input projection of the existing queue, not a second
    /// lifecycle. In particular, cancel-before-source-exec and save-before-exec
    /// need no unsaved client nonce/latch. Admission is still execution-owned.
    pub fn projected_paid_super_weapon_selection(
        &self,
        owner: InternedId,
        rules: &RuleSet,
    ) -> Option<(crate::sim::superweapon::PaidSuperWeaponSelection, bool)> {
        let mut selected = self
            .paid_super_weapon_selection(owner)
            .map(|ticket| (ticket, false));
        for command in self
            .queued_commands_with_rules(rules)
            .filter(|command| command.owner == owner)
        {
            match command.payload {
                Command::BeginPaidSuperWeapon { selection, .. } => {
                    selected = Some((selection, true))
                }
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

    /// Speed after the next ordinary frame's local Options ingress and then
    /// its admitted live-speed events, in canonical house/insertion order.
    ///
    /// This read-only projection lets fresh-map and snapshot replacement sync
    /// client UI without consuming or applying a pending authoritative command.
    pub fn projected_in_game_options_speed(&self) -> Option<u8> {
        let mut projected = u8::try_from(self.session.game_options().game_speed)
            .ok()
            .filter(|speed| crate::sim::game_options::is_selectable_game_speed(*speed));
        let execute_tick = self.session.tick().saturating_add(1);
        let queued: Vec<_> = self
            .queued_command_entries()
            .filter_map(|entry| entry.projected_envelope(self))
            .collect();
        let house_order = self.due_command_house_order(queued.iter(), execute_tick);
        // Match execution phases: all local Options ingress first, then all
        // eligible EventClass tails. Interleaving them by House can predict
        // a different speed from the one the frame actually commits.
        for at_tail in [false, true] {
            for &owner in &house_order {
                let Some(house) = self.houses.get(&owner) else {
                    continue;
                };
                if at_tail && !house.event_dispatch_eligible() {
                    continue;
                }
                for command in queued.iter().filter(|command| {
                    command.execute_tick <= execute_tick && command.owner == owner
                }) {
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
        !self.departed_senders.is_empty()
    }

    /// Drain the remote EXIT senders the executor recorded.
    pub fn take_departed_senders(&mut self) -> Vec<i8> {
        std::mem::take(&mut *self.departed_senders)
    }

    /// Only local frame-ingress actions leave the FIFO before Logic. Native
    /// and semantic tail events stay in place until the canonical DoList scan.
    pub fn take_due_commands(&mut self) -> Vec<CommandEnvelope> {
        let execute_tick = self.session.tick().saturating_add(1);
        let is_network = self.session.execution_topology().is_lockstep();
        self.pending_commands
            .take_where(|entry| {
                entry.semantic().is_some_and(|command| {
                    Self::command_uses_frame_ingress(&command.payload, is_network)
                        && command.execute_tick <= execute_tick
                })
            })
            .into_iter()
            .filter_map(|entry| match entry {
                QueuedCommand::Semantic { envelope, .. } => Some(envelope),
                _ => None,
            })
            .collect()
    }

    /// Component fixtures can drain a transferred batch instead of running
    /// unrelated world AI. Production never uses this early extraction.
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_frame_commands_for_test(&mut self) -> Vec<CommandEnvelope> {
        self.transfer_local_commands();
        let native_frame = self.session.binary_frame() as i32;
        let tick = self.session.tick().saturating_add(1);
        let entries = self.pending_commands.take_where(|entry| {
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
            .map(|entry| entry.diagnostic_envelope(self))
            .collect()
    }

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
                self.admit_queued_command(
                    QueuedCommand::from_envelope(command.clone()),
                    true,
                    DoListInsertion::Back,
                );
            }
        }
        Vec::new()
    }

    /// House-generated events use the same local/deferred owners. Playback
    /// supplies these admissions, so their regenerated writes are suppressed.
    /// Shared PlanMgr events regenerate in their own publication owner.
    pub(super) fn issue_generated_frame_commands(&mut self, generated: Vec<CommandEnvelope>) {
        let execute_tick = self.session.tick().saturating_add(1);
        for command in generated {
            if command.execute_tick <= execute_tick {
                let _ = self.issue_local_command(command);
            } else {
                self.queue_command(command);
            }
        }
    }

    pub(crate) fn take_due_replay_commands(
        &mut self,
        commands: impl IntoIterator<Item = CommandEnvelope>,
    ) -> Vec<CommandEnvelope> {
        #[cfg(feature = "debug-tools")]
        self.set_debug_session_context(crate::sim::cheats::DebugSessionContext::Replay);
        *self.replaying_recorded_commands = true;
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
                .get(entity_id)
                .map(|entity| (entity_id, entity.on_bridge())),
            _ => None,
        };
        // PLACE resolves the completed Factory head before dispatch and may
        // release it during settlement. Capture only this derived refresh
        // fact now; the production owner remains the placement authority.
        let placed_building_owner = self.successful_non_wall_placement_owner(cmd, true, rules);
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
            if self.substrate.entities.get(entity_id).is_none_or(|e| e.death.is_dying()));
        let spawned_entity = synchronous_deploy
            || placed_building_owner.is_some()
            || applied && matches!(cmd.payload, Command::PlaceProducedMobile { .. })
            || applied
                && matches!(&cmd.payload, Command::SynchronizedRecord { record }
                if self.house_command_record(record).is_some_and(|(_, record)|
                    crate::sim::command::PlaceRecord::decode(&record).is_some()))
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
                    .get(id)
                    .is_some_and(|entity| entity.on_bridge() != before)
            });
        self.raise_module_command_outcome(rules, frame_effects, cmd, outcome);
        (applied, spawned_entity)
    }

    pub(super) fn successful_non_wall_placement_owner(
        &self,
        command: &CommandEnvelope,
        applied: bool,
        rules: &RuleSet,
    ) -> Option<InternedId> {
        if let Command::SynchronizedRecord { record } = &command.payload {
            let (owner, record) = self.house_command_record(record)?;
            let event = crate::sim::command::PlaceRecord::decode(&record)?;
            let category = crate::sim::production::ProductionSelection {
                rtti: event.rtti,
                type_index: event.type_index,
                naval: event.naval != 0,
            }
            .category(rules)?;
            let held = self
                .production
                .factories()
                .view(owner, category)?
                .complete_object()?;
            return (applied
                && self.object_type(held.type_id, rules).is_some_and(|object| {
                    object.category == crate::rules::object_type::ObjectCategory::Building
                        && !object.wall
                }))
            .then_some(owner);
        }
        let Command::PlaceReadyBuilding { type_id, .. } = command.payload else {
            return None;
        };
        (applied
            && self
                .interner
                .object_type(type_id, rules)
                .is_some_and(|object| !object.wall))
        .then_some(command.owner)
    }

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

    /// What `0x0064CDA0` reads once for each member it probes, before the
    /// candidates: the target's height (`0x0064D2AA..0x0064D2DF`), and the
    /// target's zone for the member type's MovementZone (`+0x5B4`, GetZoneID
    /// `0x0056D230` with bridge resolution on, `0x0064D407..0x0064D42C`).
    fn group_member_target(
        &self,
        rules: &RuleSet,
        terrain: &ResolvedTerrainGrid,
        zones: &ZoneGrid,
        clicked_target: (i16, i16),
        entity_id: u64,
    ) -> GroupMemberTarget {
        let entity = self
            .substrate
            .entities
            .get(entity_id)
            .expect("a group member stays live while its run is staged");
        let movement_zone = self
            .interner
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
        &self,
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
            *self.playfield_bounds,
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
        let can_enter_code = self
            .mover_can_enter(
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
        &self,
        commands: &mut [impl FormationCommand],
        rules: &RuleSet,
        sender: Option<CommandDispatchHouse>,
    ) {
        let (Some(terrain), Some(zones)) =
            (self.resolved_terrain.as_ref(), self.zone_grid.as_ref())
        else {
            return;
        };
        let sender = sender
            .filter(|_| self.session.execution_topology().is_lockstep())
            .map(|house| {
                (
                    house.owner,
                    house.house_id,
                    self.resolve_command_grant_source(house.owner.into(), house.house_id),
                )
            });
        let mut run_start = 0;
        while run_start < commands.len() {
            let Some(key) = Self::formation_key(&commands[run_start]) else {
                run_start += 1;
                continue;
            };
            let mut run_end = run_start + 1;
            while run_end < commands.len() && Self::formation_key(&commands[run_end]) == Some(key) {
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
                    let Some(entity_id) = Self::formation_entity_id(command) else {
                        continue;
                    };
                    let Some(entity) = self.substrate.entities.get(entity_id) else {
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
                                    && MegaMissionRecord::decode_planned(record).is_some()
                            })
                        });
                        let capability = if granted_source.is_some() {
                            CommandCapability::Tactical
                        } else {
                            CommandCapability::PrimaryHouse
                        };
                        self.command_actor_outside_scope(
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
                    let location =
                        crate::sim::movement::ground_pose::object_location(entity, Some(terrain));
                    //64D27A reads the probe ray's origin through vt+0x4C. An
                    // error names a state native has no outcome for (a Tube
                    // member is filtered above, a Foot always has a
                    // locomotor), where the Location is the Head_To fallback.
                    let navigation = self
                        .foot_navigation_coordinate(entity_id)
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
                let mut assignments = group_destination::distribute_group_destinations(
                    clicked_target,
                    &members,
                    |member, candidate| {
                        if member_target
                            .as_ref()
                            .is_none_or(|target| target.entity_id != member.entity_id)
                        {
                            member_target = Some(self.group_member_target(
                                rules,
                                terrain,
                                zones,
                                clicked_target,
                                member.entity_id,
                            ));
                        }
                        let target = member_target.as_ref().expect("read for this member");
                        self.group_destination_candidate_facts(
                            rules, terrain, zones, target, candidate,
                        )
                    },
                );
                self.keep_jumpjets_off_promised_cells(&members, &mut assignments, rules);
                for assignment in assignments {
                    let Some(command) = commands.get_mut(run_start + assignment.command_index)
                    else {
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
        &self,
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
            let jumpjet = self.substrate.entities.get(id).is_some_and(|entity| {
                entity.locomotor.as_ref().is_some_and(|locomotor| {
                    locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Jumpjet
                })
            });
            if !jumpjet {
                continue;
            }
            let promised = |cell: (i16, i16), given: &std::collections::BTreeSet<(i16, i16)>| {
                given.contains(&cell) || self.airborne_jumpjet_bound_for(cell, id).is_some()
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
                    let clear = self
                        .mover_can_enter(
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
        &self,
        commands: impl IntoIterator<Item = &'a CommandEnvelope>,
        execute_tick: u64,
    ) -> Vec<InternedId> {
        let mut house_order = self.houses.order().to_vec();
        for command in commands.into_iter().filter(|command| {
            Self::command_uses_frame_ingress(
                &command.payload,
                self.session.execution_topology().is_lockstep(),
            ) && command.execute_tick <= execute_tick
        }) {
            if !house_order.contains(&command.owner) {
                house_order.push(command.owner);
            }
        }
        house_order
    }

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
        for owner in self.due_command_house_order(commands.iter(), execute_tick) {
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
        let mut spawned = false;
        for mut order in crate::sim::ext_modules::take_due_orders(self, rules) {
            self.adjust_staged_megamission_destinations(&mut order, rules, None);
            // One order is one `Commanded` serial.
            self.ext_modules.begin_command_group();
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

    /// How Execute_DoList scans this session's DoList.
    pub(super) fn command_dispatch_mode(&self) -> CommandDispatchMode {
        if self.session.execution_topology().command_queue_route()
            == super::CommandQueueRoute::Multiplayer
        {
            CommandDispatchMode::Network
        } else {
            CommandDispatchMode::SinglePlayer
        }
    }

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
            self.admit_queued_command(
                QueuedCommand::from_envelope(command.clone()),
                true,
                DoListInsertion::Back,
            );
        }
        let mut list = std::mem::take(&mut *self.pending_commands);
        *self.dispatch_reserved_slots = list.native_occupancy();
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
        let mode = self.command_dispatch_mode();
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
        *self.dispatch_reserved_slots = Default::default();
        let mut newly_admitted = std::mem::take(&mut *self.pending_commands);
        list.append_retained(&mut newly_admitted);
        *self.pending_commands = list;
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
        self.sim
            .adjust_staged_megamission_destinations(entries, self.rules, Some(house));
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
            let publisher = self.sim.network_timing_host_house();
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
        let command = match entry {
            QueuedCommand::Native { record, .. } => self
                .sim
                .decode_native_command_record(record, self.execute_tick),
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
