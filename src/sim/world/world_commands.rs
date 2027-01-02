//! Individual command payload behavior for the Simulation.
//!
//! Contains `apply_command()` and its helper methods: production, superweapon
//! and archive records, order-event tokens and the MEGAMISSION event arm.
//! `command_schedule` owns queue admission and scheduled batch order.
//!
//! Parts: `records` (native record encode/decode), `wall_sale` (selling a wall
//! at a cell), `selection` (rally points and selection), `admission` (ownership
//! checks and command subjects), `stand_orders` (the companions a key also
//! orders), `stop` (Phobos's Stop).
//!
//! Dependency rules: same as sim/ (depends on rules/, map/; never render/ui/audio/net).

use crate::sim::world::FrameEffects;

use super::Simulation;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_move_flash;
use crate::sim::ares_garrison::ares_respond_to_trench_redirect;
use crate::sim::ares_tunnel::ares_tunnel_offers_unload;
use crate::sim::building_power::set_building_offline;
use crate::sim::building_power::set_building_online;
use crate::sim::combat;
#[cfg(test)]
use crate::sim::command::COMMAND_RECORD_LEN;
#[cfg(test)]
use crate::sim::command::CommandEnvelope;
#[cfg(test)]
use crate::sim::command::DeployRecord;
#[cfg(test)]
use crate::sim::command::StopRecord;
use crate::sim::command::{
    ArchiveRecord, AresTrenchRedirectRecord, Command, CommandRecord, CommandRefusal, CommandSender,
    CycleProducerRecord, MEGAMISSION_AUXILIARY_KIND_OFFSET, MEGAMISSION_PLANNING_OFFSET,
    MegaMissionRecord, MegaMissionTarget, PlaceRecord, ProductionEvent, ProductionRecord,
};
use crate::sim::control_authority::CommandCapability;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_diplomacy::make_ally;
use crate::sim::house_diplomacy::make_enemy;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternKey, InternedId, StringInterner};
use crate::sim::mission::MissionType;
use crate::sim::mission::retask::commit_stop_miner_guard;
use crate::sim::mission::retask::queue_megamission;
use crate::sim::passenger::open_topped_passengers_take_target;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::PathGrid;
use crate::sim::production;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::reset_slave_manager;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::house_defeat::flag_house_to_die;
use crate::sim::world::house_defeat::other_undefeated_humans;
use crate::sim::world::planning::PlanningState;
use crate::sim::world::planning::apply_planning_record;
use crate::sim::world::planning::planning_acknowledge;
use crate::sim::world::planning::planning_acknowledge_generated;
use crate::sim::world::planning::planning_detach_actor;
use crate::sim::world::world_commands::admission::command_delegates_yard_redeploy;
use crate::sim::world::world_commands::admission::command_entity_allowed;
use crate::sim::world::world_commands::admission::command_house_allowed;
use crate::sim::world::world_commands::admission::command_subject_can_receive_order;
use crate::sim::world::world_commands::admission::network_command_actor_foreign;
use crate::sim::world::world_commands::records::executing_sender;
use crate::sim::world::world_commands::records::house_keeps_other_sender;
use crate::sim::world::world_orders::assign_control_group;
use crate::sim::world::world_orders::control_projection;
#[cfg(test)]
pub(crate) use admission::can_issue_local_command;
pub(in crate::sim::world) use admission::command_actor_outside_scope;
pub(in crate::sim::world) use admission::local_grant_source;
pub(in crate::sim::world) use admission::planning_command_actor_allowed;
pub(in crate::sim::world) use admission::resolve_command_grant_source;
#[cfg(test)]
pub(crate) use records::area_guard_key_command;
pub(crate) use records::command_sender;
pub(crate) use records::command_sender_owner;
pub(crate) use records::decode_native_command_record;
pub(in crate::sim::world) use records::encode_archive_record;
#[cfg(test)]
pub(crate) use records::encode_ares_trench_redirect_record;
#[cfg(test)]
pub(crate) use records::encode_cheer_record;
#[cfg(test)]
pub(crate) use records::encode_destruct_record;
#[cfg(test)]
pub(crate) use records::encode_detonate_record;
pub use records::encode_megamission_record;
#[cfg(any(test, feature = "test-support"))]
pub use records::encode_module_message_record;
pub(crate) use records::encode_options_record;
#[cfg(test)]
pub(crate) use records::encode_place_building_record;
pub(crate) use records::encode_place_mobile_record;
#[cfg(test)]
pub(crate) use records::encode_place_record;
#[cfg(test)]
pub(crate) use records::encode_production_record;
#[cfg(any(test, feature = "test-support"))]
pub use records::encode_scatter_record;
pub(crate) use records::encode_selected_production_record;
#[cfg(test)]
pub(crate) use records::encode_sell_wall_at_cell_record;
#[cfg(any(test, feature = "test-support"))]
pub use records::encode_stop_record;
pub(crate) use records::house_cheer;
pub(in crate::sim::world) use records::house_command_record;
pub(crate) use records::house_record_command;
pub(in crate::sim::world) use records::superweapon_command_from_record;
#[cfg(test)]
pub(crate) use selection::can_select_object;
pub(crate) use selection::local_takes_rally_point_with;
pub(crate) use selection::object_deselect;
#[cfg(test)]
pub(crate) use selection::takes_rally_point;
pub(crate) use selection::techno_select;
pub(crate) use selection::techno_select_admits;
pub(crate) use selection::techno_select_voice;
#[cfg(test)]
pub(crate) use selection::try_select_object;
pub(crate) use wall_sale::begin_wall_sale;

mod admission;
mod records;
mod selection;
mod stand_orders;
mod stop;
mod wall_sale;

/// Decoded sender, grant, and planning metadata carried from
/// [`Simulation::admit_and_decode_command`] to the command-family dispatchers.
#[derive(Clone, Copy)]
struct CommandExecContext<'k> {
    command_owner: InternKey<'k>,
    sender: Option<i8>,
    house_order: bool,
    module_order: bool,
    has_grants: bool,
    granted_source: Option<(i8, InternedId)>,
    planned: bool,
    auxiliary: MegaMissionTarget,
}

/// Output of [`Simulation::admit_and_decode_command`]: the admitted command
/// (possibly decoded from a native record or narrowed by Wasm admission) plus
/// its execution context and path-batch metadata.
struct AdmittedCommand<'a, 'k> {
    cmd: std::borrow::Cow<'a, Command>,
    ctx: CommandExecContext<'k>,
    together: Option<crate::sim::command::MoveTogetherRecord>,
    ordinary_actor: Option<u64>,
}

/// A command's acting subject. Markers and destinations do not confer control.
enum CommandSubject<'a> {
    Refused,
    Local,
    Primary(CommandCapability),
    House(InternedId, CommandCapability),
    TargetHouse(Option<InternedId>),
    Actor(u64, CommandCapability),
    Actors(&'a [u64], CommandCapability),
    Bunker(u64),
    Trench(u64, AresTrenchRedirectRecord),
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WallSellZoneRepairTestStep {
    pub(crate) repair_cell: (u16, u16),
    pub(crate) walkable_cross: [bool; 5],
    pub(crate) movement_class_cross: [u8; 5],
}

#[cfg(any(test, feature = "test-support"))]
std::thread_local! {
    static WALL_SELL_ZONE_REPAIR_TEST_TRACE:
        std::cell::RefCell<Vec<WallSellZoneRepairTestStep>> = const {
            std::cell::RefCell::new(Vec::new())
        };
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn clear_wall_sell_zone_repair_test_trace() {
    WALL_SELL_ZONE_REPAIR_TEST_TRACE.with(|trace| trace.borrow_mut().clear());
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn take_wall_sell_zone_repair_test_trace() -> Vec<WallSellZoneRepairTestStep> {
    WALL_SELL_ZONE_REPAIR_TEST_TRACE.with(|trace| std::mem::take(&mut *trace.borrow_mut()))
}

#[cfg(any(test, feature = "test-support"))]
fn trace_wall_sell_zone_repair_step(
    zone_grid: &crate::sim::pathfinding::zone::ZoneGrid,
    tail_grid: &PathGrid,
    sold_cell: (u16, u16),
    repair_cell: (u16, u16),
) {
    const CROSS: [(i32, i32); 5] = [(0, -1), (1, 0), (0, 1), (-1, 0), (0, 0)];
    let mut walkable_cross = [false; 5];
    let mut movement_class_cross = [crate::map::resolved_terrain::zone_class::OUTSIDE; 5];
    for (index, (dx, dy)) in CROSS.into_iter().enumerate() {
        let x = i32::from(sold_cell.0) + dx;
        let y = i32::from(sold_cell.1) + dy;
        if x < 0 || y < 0 {
            continue;
        }
        let (x, y) = (x as u16, y as u16);
        walkable_cross[index] = tail_grid.is_walkable(x, y);
        movement_class_cross[index] = zone_grid
            .base_movement_class_at(x, y)
            .unwrap_or(crate::map::resolved_terrain::zone_class::OUTSIDE);
    }
    WALL_SELL_ZONE_REPAIR_TEST_TRACE.with(|trace| {
        trace.borrow_mut().push(WallSellZoneRepairTestStep {
            repair_cell,
            walkable_cross,
            movement_class_cross,
        });
    });
}

/// What [`Simulation::apply_megamission_command`] did with an order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MegaMissionExecution {
    /// The actor failed the admission gate: nothing changed.
    ActorRefused,
    /// An object token failed the admission gate: nothing changed, and the
    /// actor keeps its previous order.
    TokenRefused,
    /// A repeated Enter onto the building the actor is already linked to,
    /// consumed before any write (`0x004C729F..0x004C72E2`).
    RepeatedEnter,
    /// The arm ran through its setters.
    Executed,
}

impl MegaMissionExecution {
    /// `Ok` when the event ran, a repeated Enter included; a refused actor
    /// is `Gone`, a refused token `IllegalTarget`.
    fn result(self) -> Result<(), CommandRefusal> {
        match self {
            Self::ActorRefused => Err(CommandRefusal::Gone),
            Self::TokenRefused => Err(CommandRefusal::IllegalTarget),
            Self::RepeatedEnter | Self::Executed => Ok(()),
        }
    }
}

impl Simulation {
    fn boarding_in_transport_cell(&self, id: u64, rules: &RuleSet) -> bool {
        use crate::map::entities::EntityCategory;
        use crate::sim::mission::MissionType;

        let entities = &self.substrate.entities;
        let Some((actor, hot)) = entities.get_with_hot(id) else {
            return false;
        };
        if !matches!(
            actor.category(),
            EntityCategory::Infantry | EntityCategory::Unit
        ) || hot.mission().effective().known() != Some(MissionType::Enter)
        {
            return false;
        }
        let Some((carrier, state)) = actor
            .seldom
            .radio_contacts
            .slot(0)
            .and_then(|contact| entities.get_with_hot(contact))
        else {
            return false;
        };
        carrier.category().is_unit()
            && state.status().is_active()
            && !state.status().in_limbo()
            && state.status().on_bridge() == hot.status().on_bridge()
            && carrier.position.rx() == actor.position.rx()
            && carrier.position.ry() == actor.position.ry()
            && self
                .interner
                .object_type(carrier.type_ref(), rules)
                .is_some_and(|kind| kind.passengers > 0)
    }

    /// VERA `PerFactoryQueues=yes` plays for the houses people control: a
    /// computer house's order (a Wasm module's, a bot seat's) keeps stock
    /// production.
    /// The actual command receiver's queue routing, not merely the rules
    /// flag. WASM diagnostics must not advertise independent queues when
    /// this house still takes the shared production path.
    pub fn uses_per_factory_commands(&self, rules: &RuleSet, owner: InternedId) -> bool {
        self.plays_per_factory(rules, owner)
    }

    fn plays_per_factory<'k>(&self, rules: &RuleSet, owner: impl Into<InternKey<'k>>) -> bool {
        rules.general.per_factory_queues
            && self
                .interner
                .key_id(owner.into())
                .is_some_and(|owner| {
                    super::owner_is_human(&self.session, &self.houses, owner)
                        && self.houses.get(&owner).is_some_and(|house| !house.bot_seat())
                })
    }

    fn cameo_at_factory<'k>(
        &mut self,
        rules: &RuleSet,
        owner: impl Into<crate::sim::intern::InternKey<'k>>,
        object: &crate::rules::object_type::ObjectType,
        event: ProductionEvent,
        scope: &[u64],
        repeat: bool,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), CommandRefusal> {
        match event {
            ProductionEvent::Produce => {
                production::queue_object_demand(self, rules, owner, object, scope, repeat, effects)
            }
            ProductionEvent::Suspend => {
                CommandRefusal::Other.unless(production::suspend_at_factory(
                    self,
                    owner,
                    production::category_for_object(object),
                    scope,
                    None,
                ))
            }
            ProductionEvent::Abandon | ProductionEvent::AbandonAll => {
                CommandRefusal::Other.unless(production::cancel_object_demand(
                    self,
                    rules,
                    owner,
                    object,
                    scope,
                    event == ProductionEvent::AbandonAll,
                    effects,
                ))
            }
        }
    }

    /// Execute4C70E1..4C718A hands the packet selector to the existing House
    /// production owners. Keep it intact until this call; neither the issuing
    /// client's type interner nor its then-current Factory head is authority.
    fn apply_production_record(
        &mut self,
        record: &CommandRecord,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), CommandRefusal> {
        let Some((owner, record)) = house_command_record(&self.session, &self.houses, record)
        else {
            return Err(CommandRefusal::Other);
        };
        let record = record.as_ref();
        if let Some(event) = CycleProducerRecord::decode(record) {
            return CommandRefusal::Other.unless(
                production::cycle_active_producer_for_owner_category(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.production,
                    &self.session,
                    &mut self.sound_events,
                    &mut self.houses,
                    rules,
                    owner,
                    event.category,
                ),
            );
        }
        if let Some(event) = ProductionRecord::decode(record) {
            let selection = production::ProductionSelection {
                rtti: event.rtti,
                type_index: event.type_index,
                naval: event.naval != 0,
            };
            // VERA `PerFactoryQueues=yes`: a native production event names
            // its type for any of the house's factories (ALL), as a
            // per-factory order with nothing selected does.
            if self.plays_per_factory(rules, owner)
                && let Some(object) = selection.object_type(rules)
            {
                return self.cameo_at_factory(
                    rules,
                    owner,
                    object,
                    event.event,
                    &[],
                    false,
                    effects,
                );
            }
            return match event.event {
                ProductionEvent::Produce => {
                    production::enqueue_selected(self, rules, owner, selection, effects, false)
                }
                ProductionEvent::Suspend => {
                    let Some(category) = selection.category(rules) else {
                        return Err(CommandRefusal::Other);
                    };
                    CommandRefusal::Other.unless(production::suspend_production(
                        &self.interner,
                        &mut self.production,
                        &self.session,
                        owner,
                        category,
                    ))
                }
                ProductionEvent::Abandon | ProductionEvent::AbandonAll => {
                    let cancelled = production::cancel_production_notes(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        &mut self.production,
                        &self.session,
                        &mut self.lifecycle_outputs,
                        &mut self.houses,
                        rules,
                        owner,
                        production::ProductionCancellation::Selected(selection),
                        event.event == ProductionEvent::AbandonAll,
                    );
                    if cancelled {
                        self.apply_call_follow_ups(rules, effects);
                    }
                    CommandRefusal::Other.unless(cancelled)
                }
            };
        }
        if let Some(event) = PlaceRecord::decode(record) {
            return production::place_production_with_overlays(
                self,
                rules,
                owner,
                production::ProductionPlacement::Selected {
                    selection: production::ProductionSelection {
                        rtti: event.rtti,
                        type_index: event.type_index,
                        naval: event.naval != 0,
                    },
                    cell: (event.x as u16, event.y as u16),
                },
                overlay_registry,
                effects,
            );
        }
        Err(CommandRefusal::Other)
    }

    /// Dispatch a single command, returning true if it was successfully applied.
    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_command<'k>(
        &mut self,
        command_owner: impl Into<InternKey<'k>>,
        cmd: &Command,
        rules: Option<&RuleSet>,
    ) -> bool {
        self.apply_command_with_overlays(
            CommandSender::Player(None),
            command_owner,
            cmd,
            rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .is_ok()
    }

    /// The command receiver, `EventClass::Execute @ 0x004C6CB0`, for one
    /// command of `command_owner` (the id the command carries, or a fixture's
    /// or tool's house name): applies it, or says why it refused it
    /// ([`CommandRefusal`], VERA-only: the reason a Wasm module's
    /// `OrderRefused` carries; a refusal changes nothing a refusal changed
    /// before the reason existed).
    pub fn apply_command_with_overlays<'k>(
        &mut self,
        sender: CommandSender,
        command_owner: impl Into<InternKey<'k>>,
        cmd: &Command,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), CommandRefusal> {
        let admitted = self.admit_and_decode_command(sender, command_owner.into(), cmd, rules)?;
        let cmd = admitted.cmd.as_ref();
        let ctx = &admitted.ctx;
        let mut skip_postlude = false;
        let result = match cmd {
            Command::OpenOptions
            | Command::SetLatencyFudge { .. }
            | Command::MegaMission { .. }
            | Command::PlanningRecord { .. }
            | Command::SynchronizedRecord { .. }
            | Command::AssignControlGroup { .. }
            | Command::Select { .. }
            | Command::SelectGesture { .. } => self.apply_record_and_selection_command(
                ctx,
                cmd,
                rules,
                overlay_registry,
                frame_effects,
            ),
            Command::Scatter { .. }
            | Command::Move { .. }
            | Command::MoveToDeck { .. }
            | Command::MoveToObject { .. }
            | Command::Stop { .. }
            | Command::Attack { .. }
            | Command::ForceAttackCell { .. }
            | Command::AttackMove { .. }
            | Command::Guard { .. } => self.apply_unit_movement_and_combat_command(
                ctx,
                cmd,
                rules,
                overlay_registry,
                frame_effects,
                &mut skip_postlude,
            ),
            Command::DeployMcv { .. }
            | Command::UndeployBuilding { .. }
            | Command::ToggleInfantryDeploy { .. }
            | Command::SetRally { .. }
            | Command::ArchiveObject { .. } => self.apply_deploy_and_rally_command(
                ctx,
                cmd,
                rules,
                overlay_registry,
                frame_effects,
                &mut skip_postlude,
            ),
            Command::CameoAtFactory { .. }
            | Command::QueueProduction { .. }
            | Command::QueueProductionAtFactory { .. }
            | Command::SuspendProduction { .. }
            | Command::SuspendProductionAtFactory { .. }
            | Command::TogglePrimaryFactory { .. }
            | Command::CycleProducerFocus { .. }
            | Command::PlaceReadyBuilding { .. }
            | Command::PlaceProducedMobile { .. }
            | Command::CancelProductionByType { .. }
            | Command::CancelProductionAtFactory { .. }
            | Command::SellBuilding { .. }
            | Command::SellWallAtCell { .. }
            | Command::SetBuildingOnLine { .. } => self.apply_production_and_building_command(
                ctx,
                cmd,
                rules,
                overlay_registry,
                frame_effects,
                &mut skip_postlude,
            ),
            Command::SetGameSpeed { .. }
            | Command::LiveGameSpeed { .. }
            | Command::Cheer
            | Command::ModuleMessage { .. }
            | Command::DropshipLoadout { .. }
            | Command::DropshipDraft { .. }
            | Command::Destruct
            | Command::ExitMatch
            | Command::MoveFlash { .. }
            | Command::Ally { .. }
            | Command::HandOver { .. }
            | Command::Presence { .. }
            | Command::RemovePlayer { .. } => self.apply_session_and_diplomacy_command(
                ctx,
                cmd,
                rules,
                overlay_registry,
                frame_effects,
            ),
            Command::ToggleRepair { .. }
            | Command::UnloadPassengers { .. }
            | Command::PlantC4 { .. }
            | Command::CaptureBuilding { .. }
            | Command::LaunchSuperWeapon { .. }
            | Command::CompletePaidSuperWeapon { .. }
            | Command::CancelPaidSuperWeapon { .. }
            | Command::BeginPaidSuperWeapon { .. }
            | Command::EjectBunker { .. } => self.apply_tactical_special_command(
                ctx,
                cmd,
                rules,
                overlay_registry,
                frame_effects,
            ),
        };
        if result.is_ok() && !skip_postlude {
            self.finish_path_batch_for_command(
                cmd,
                ctx,
                admitted.together,
                admitted.ordinary_actor,
                rules,
            );
        }
        result
    }

    /// Prelude of [`Self::apply_command_with_overlays`]: decodes native
    /// `MoveTogetherRecord` / `MegaMissionRecord` payloads, verifies sender
    /// grants, foreign-actor / subject-eligibility gates, Wasm `IgnoreOrders`
    /// and `CommandAllowed` admission, and detaches ordinary actors from
    /// planning mode.
    fn admit_and_decode_command<'a, 'k>(
        &mut self,
        sender: CommandSender,
        command_owner: InternKey<'k>,
        cmd: &'a Command,
        rules: &RuleSet,
    ) -> Result<AdmittedCommand<'a, 'k>, CommandRefusal> {
        let module_order = sender == CommandSender::ModuleOrder;
        let (sender, house_order) = match sender {
            CommandSender::Player(source) => (source, false),
            CommandSender::HouseOrder | CommandSender::ModuleOrder => (None, true),
        };
        // A semantic envelope cannot promote an embedded record into an
        // authenticated source. DoList supplies this byte from its raw entry.
        let has_grants = self.session.has_custom_control_grants();
        if has_grants
            && let Command::SynchronizedRecord { record } | Command::PlanningRecord { record } = cmd
            && sender != Some(record.house_id())
        {
            return Err(CommandRefusal::Other);
        }
        // Event command receivers clear Plan tokens before applying ordinary
        // orders. Flag2 acknowledges its path without detaching it; use the
        // same payload dispatcher while keeping state installed for callbacks.
        let mut auxiliary = MegaMissionTarget::Null;
        let planned = matches!(cmd, Command::PlanningRecord { record }
            if super::planning::planning_dispatch_record(record));
        let native_mission = match cmd {
            Command::PlanningRecord { record } if planned => Some(record),
            Command::SynchronizedRecord { record }
                if MegaMissionRecord::planning_flag(record) == Some(0) =>
            {
                Some(record)
            }
            _ => None,
        };
        let together = match cmd {
            Command::SynchronizedRecord { record } => {
                crate::sim::command::MoveTogetherRecord::decode(record)
            }
            _ => None,
        };
        let cmd: std::borrow::Cow<'a, Command> = if let Some(order) = together {
            // Use the ordinary Move receiver for ownership, eligibility,
            // planning cancellation and the destination itself.
            std::borrow::Cow::Owned(Command::Move {
                entity_id: u64::from(order.actor),
                target_rx: order.destination.0,
                target_ry: order.destination.1,
            })
        } else if let Some(record) = native_mission {
            let Some((typed, _)) = MegaMissionRecord::decode_planned(record) else {
                return Err(CommandRefusal::Other);
            };
            auxiliary = typed.auxiliary;
            // Only the temporary semantic projection omits the planning flag
            // and NavComAux. The queue, plan graph and saved/replayed bytes
            // keep the full record.
            let mut ordinary = record.clone();
            ordinary.payload_mut()[MEGAMISSION_PLANNING_OFFSET] = 0;
            ordinary.payload_mut()[MEGAMISSION_AUXILIARY_KIND_OFFSET] = 0;
            let Some(envelope) = decode_native_command_record(
                &self.substrate.entities,
                &self.session,
                &self.houses,
                &ordinary,
                self.session.tick(),
            ) else {
                return Err(CommandRefusal::Other);
            };
            if planned {
                let actor = u64::try_from(typed.source_id).map_err(|_| CommandRefusal::Other)?;
                // A jet can be recalled between publication and execution. Its
                // detached route must not override the new airfield destination.
                let flight =
                    !self.ext_modules.is_empty() && self.flight_panel(actor, rules).is_some();
                if has_grants || flight {
                    // The generated record retires its own in-flight latch
                    // even when its source exited before this execution.
                    // The live-source gate below still refuses its effects.
                    let issuing_house =
                        command_sender_owner(&self.session, &self.houses, record.house_id());
                    if issuing_house != self.interner.key_id(command_owner)
                        || !planning_acknowledge_generated(&mut self.planning, actor, record)
                    {
                        return Err(CommandRefusal::Other);
                    }
                } else {
                    planning_acknowledge(&mut self.planning, actor);
                }
            }
            std::borrow::Cow::Owned(envelope.payload)
        } else {
            std::borrow::Cow::Borrowed(cmd)
        };
        let granted_source = sender.and_then(|source| {
            resolve_command_grant_source(
                &self.interner,
                &self.session,
                &self.houses,
                command_owner,
                source,
            )
        });
        if (has_grants && sender.is_some() && granted_source.is_none())
            || network_command_actor_foreign(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.entities,
                &self.bombs,
                &self.interner,
                &self.session,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                command_owner,
                granted_source,
                cmd.as_ref(),
                rules,
                None,
                house_order,
            )
            || !command_subject_can_receive_order(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.bombs,
                &self.interner,
                &self.session,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                cmd.as_ref(),
                rules,
                sender,
            )
        {
            return Err(CommandRefusal::Other);
        }
        // VERA extension, a Wasm module's `IgnoreOrders` modifier
        // (`ext_state::modifiers`): the actors that hold it drop out of the
        // order, a player's or a module's. The legs of a path it already
        // follows are no new order.
        let admission = if planned {
            crate::sim::ext_modules::CommandAdmission::Allowed
        } else {
            crate::sim::ext_modules::obeying_actors(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.interner,
                &self.session,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                &self.substrate.entities,
                self.ext_modules.modifiers(),
                rules,
                cmd.as_ref(),
            )
        };
        let cmd = match admission {
            crate::sim::ext_modules::CommandAdmission::Allowed => cmd,
            crate::sim::ext_modules::CommandAdmission::Refused => {
                return Err(CommandRefusal::IgnoresOrders);
            }
            crate::sim::ext_modules::CommandAdmission::Narrowed(command) => {
                std::borrow::Cow::Owned(command)
            }
        };
        // VERA extension, Wasm module `CommandAllowed` (RFC 0001 appendix
        // 4.5, `sim::ext_modules::decide`): EventClass::Execute @ 0x004C6CB0
        // has no such check. A module may refuse the command for a bound
        // actor here, once the house may order the actor and before
        // planning detach and the per-type dispatch; a refusal returns as
        // the receiver's own refusals do. Without a decider nothing is
        // built and the command runs as stock.
        let asks = crate::sim::ext_modules::command_allowed_asks(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.interner,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.trigger_runtime,
            rules,
            cmd.as_ref(),
        );
        let asked = asks.len();
        let allowed: Vec<u64> = asks
            .into_iter()
            .filter_map(|(actor, ask)| (!self.decide(rules, ask).refuses()).then_some(actor))
            .collect();
        let cmd = match crate::sim::ext_modules::command_admission(cmd.as_ref(), asked, allowed) {
            crate::sim::ext_modules::CommandAdmission::Allowed => cmd,
            crate::sim::ext_modules::CommandAdmission::Refused => {
                return Err(CommandRefusal::Vetoed);
            }
            crate::sim::ext_modules::CommandAdmission::Narrowed(command) => {
                std::borrow::Cow::Owned(command)
            }
        };
        let ordinary_actor = match cmd.as_ref() {
            // The bunker-eject record is a deploy order on the bunker's
            // occupant, so detach that unit from planning mode.
            Command::EjectBunker { bunker_id } => self
                .substrate
                .entities
                .get(*bunker_id)
                .and_then(|bunker| bunker.bunker.occupant()),
            _ => cmd.ordered_object(),
        };
        if !planned && let Some(actor) = ordinary_actor {
            planning_detach_actor(
                &self.substrate.entities,
                &self.session,
                &self.houses,
                &mut self.planning,
                actor,
            );
        }
        Ok(AdmittedCommand {
            cmd,
            ctx: CommandExecContext {
                command_owner,
                sender,
                house_order,
                module_order,
                has_grants,
                granted_source,
                planned,
                auxiliary,
            },
            together,
            ordinary_actor,
        })
    }

    fn apply_record_and_selection_command(
        &mut self,
        ctx: &CommandExecContext<'_>,
        cmd: &Command,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), CommandRefusal> {
        let CommandExecContext {
            command_owner,
            sender,
            house_order,
            module_order: _,
            has_grants,
            granted_source,
            planned: _,
            auxiliary,
        } = *ctx;
        match cmd {
            Command::OpenOptions => {
                // Execute_DoList64C8D8..64C911 dispatches OPTIONS only for
                // the current House. Event4C7929 suppresses playback, then
                // writes GameState1 at4C7939. Source: original instructions.
                let for_this_client = if has_grants {
                    local_grant_source(&self.session, &self.houses)
                        .is_some_and(|(source, _)| sender == Some(source))
                } else {
                    self.interner.key_id(command_owner)
                        == control_projection(&self.session, &self.houses).local_command_house()
                };
                if !for_this_client {
                    return Err(CommandRefusal::Other);
                }
                if self.replaying_recorded_commands {
                    return Err(CommandRefusal::Other);
                }
                self.lifecycle_outputs
                    .emit(super::LifecycleOutput::OptionsRequested);
                Ok(())
            }
            Command::SetLatencyFudge { value } => {
                // Event LATENCYFUDGE4C7F4F stores the unmodified dword; its
                // network-session owner receives the write after MainTick.
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                self.lifecycle_outputs
                    .emit(super::LifecycleOutput::LatencyFudgeChanged {
                        owner,
                        value: *value,
                    });
                Ok(())
            }
            Command::MegaMission {
                entity_id,
                mission,
                target,
                destination,
            } => self
                .apply_megamission_command(
                    *entity_id,
                    *mission,
                    *target,
                    *destination,
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::PlanningRecord { record } => {
                let edit = apply_planning_record(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.substrate.miners,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &mut self.lifecycle_outputs,
                    &mut self.sound_events,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    &mut self.planning,
                    sender,
                    command_owner,
                    record,
                    rules,
                )
                .ok_or(CommandRefusal::Other)?;
                if !house_order {
                    self.apply_planning_selection(edit, record.house_id(), rules, frame_effects);
                }
                Ok(())
            }
            Command::SynchronizedRecord { record } => {
                if let Some((owner, command, preferred_building)) = superweapon_command_from_record(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.interner,
                    &self.session,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    record,
                    rules,
                ) {
                    return self.apply_superweapon_command_for_house(
                        owner,
                        &command,
                        preferred_building,
                        rules,
                        overlay_registry,
                        frame_effects,
                    );
                }
                if let Some(event) = ArchiveRecord::decode(record) {
                    let Ok(entity_id) = u64::try_from(event.entity_id) else {
                        return Err(CommandRefusal::Other);
                    };
                    let target = match event.target {
                        MegaMissionTarget::Null => None,
                        MegaMissionTarget::Cell { x, y } => {
                            Some(combat::TargetKind::Cell(x as u16, y as u16))
                        }
                        MegaMissionTarget::Object { id } => {
                            u64::try_from(id).ok().map(combat::TargetKind::Entity)
                        }
                    };
                    return CommandRefusal::Other.unless(execute_archive_event(
                        &mut self.substrate.entities,
                        &self.terrain_objects,
                        &self.session,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        &mut self.planning,
                        entity_id,
                        target,
                        rules.refuses_selling_archive(),
                    ));
                }
                if let Some(event) = crate::sim::command::DetonateRecord::decode(record) {
                    let Ok(carrier) = u64::try_from(event.entity_id) else {
                        return Err(CommandRefusal::Other);
                    };
                    let armed = prepare_detonate_event(
                        &self.substrate.entities,
                        &self.bombs,
                        &self.session,
                        &self.houses,
                        &mut self.planning,
                        carrier,
                    );
                    if armed {
                        self.bomb_detonate(carrier, rules, overlay_registry, frame_effects);
                    }
                    return CommandRefusal::Other.unless(armed);
                }
                if rules.ares()
                    && let Some(event) =
                        crate::sim::command::AresTrenchRedirectRecord::decode(record)
                {
                    let moved = ares_respond_to_trench_redirect(
                        &mut self.substrate,
                        &self.interner,
                        &self.session,
                        &self.houses,
                        &self.map,
                        granted_source.map(|(source, _)| source),
                        &event,
                        rules,
                    );
                    // An emptied raided source's return to its house, which
                    // the move leaves for its world caller (evalRaidStatus).
                    self.apply_call_follow_ups(rules, frame_effects);
                    return CommandRefusal::Other.unless(moved);
                }
                self.apply_production_record(record, rules, overlay_registry, frame_effects)
            }
            Command::AssignControlGroup { group, entity_ids } => {
                CommandRefusal::Other.unless(assign_control_group(
                    &mut self.substrate.entities,
                    &self.session,
                    &self.houses,
                    *group,
                    entity_ids,
                ))
            }
            Command::Select { entity_ids, .. } => {
                selection::deselect_omitted_snapshot_members(
                    &mut self.substrate.entities,
                    entity_ids,
                );
                // Iterate the original payload, not a set: source order is
                // authoritative even though this sim layer stores only selected bits.
                let mut context = super::UninitContext::new(rules).with_effects(frame_effects);
                for &stable_id in entity_ids {
                    selection::try_select_object(
                        &mut self.substrate.entities,
                        &self.substrate.spawn_managers,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.session,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_outputs,
                        &self.houses,
                        stable_id,
                        context.reborrow(),
                    );
                    self.apply_call_follow_ups(context.rules(), context.effects());
                }
                Ok(())
            }
            Command::SelectGesture { mutation, planning } => {
                self.apply_selection_gesture(mutation, *planning, rules, frame_effects);
                Ok(())
            }
            _ => unreachable!("dispatched by apply_command_with_overlays"),
        }
    }

    fn apply_unit_movement_and_combat_command(
        &mut self,
        ctx: &CommandExecContext<'_>,
        cmd: &Command,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        skip_postlude: &mut bool,
    ) -> Result<(), CommandRefusal> {
        let CommandExecContext {
            command_owner: _,
            sender: _,
            house_order: _,
            module_order: _,
            has_grants: _,
            granted_source: _,
            planned: _,
            auxiliary,
        } = *ctx;
        match cmd {
            Command::Scatter { entity_id } => {
                // Event7 4C7859..4C78D5: clear planning tokens, then Foot,
                // alive, on-map and untethered. There is no HP/owner/mission
                // gate. Planning associations were cleared above.
                let admitted = self
                    .substrate
                    .entities
                    .get_with_status(*entity_id)
                    .is_some_and(|(actor, status)| {
                        actor.category().is_foot()
                            && status.is_object_alive()
                            && !status.in_limbo()
                            && actor.seldom.tether.partner().is_none()
                    });
                if !admitted {
                    return Err(CommandRefusal::Other);
                }
                // Native also writes +6B2. Its observed consumers are class
                // CRC4DBD60 and raw native Save/Load41035E/4103CD, not active
                // peer checksum64DAB0. No unread Rust bookkeeping shadow is
                // retained; class CRC/raw-native-image equivalence is absent.
                //
                // The record may come from another player and name any Foot,
                // so a Scatter body error (a class state or map input VERA's
                // receiver needs and this actor lacks) refuses the order
                // instead of stopping the game, as the damage, idle and
                // cell callers do. The error is a function of the shared
                // simulation state, so every peer refuses the same record
                // after the same effects (an RNG draw or queued Move the body
                // made before it failed).
                if let Err(cause) = self.scatter(
                    *entity_id,
                    None,
                    crate::sim::movement::ScatterFlags::new(true, false),
                    rules,
                    overlay_registry,
                    frame_effects,
                ) {
                    log::warn!("Scatter order for {entity_id} refused: {cause}");
                    return Err(CommandRefusal::Other);
                }
                Ok(())
            }
            Command::Move {
                entity_id,
                target_rx,
                target_ry,
            } => self
                .apply_megamission_command(
                    *entity_id,
                    MissionType::Move,
                    None,
                    Some(combat::TargetKind::Cell(*target_rx, *target_ry)),
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::MoveToDeck {
                entity_id,
                target_rx,
                target_ry,
                level,
            } => {
                if !self.accepts_deck_move(*entity_id, (*target_rx, *target_ry), *level) {
                    return Err(CommandRefusal::Other);
                }
                self.apply_megamission_with_deck(
                    *entity_id,
                    MissionType::Move,
                    None,
                    Some(combat::TargetKind::Cell(*target_rx, *target_ry)),
                    auxiliary,
                    Some(*level),
                    rules,
                    frame_effects,
                )
                .result()
            }
            Command::MoveToObject {
                entity_id,
                target_id,
            } => self
                .apply_megamission_command(
                    *entity_id,
                    MissionType::Move,
                    None,
                    Some(combat::TargetKind::Entity(*target_id)),
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::Stop { entity_id } => {
                // Event IDLE 0x004C74CB..0x004C76BB replaces the Event
                // receiver with its decoded actor at 0x004C74D3. It never
                // compares the sender's House with the actor's owner; sender
                // eligibility belongs to Execute_DoList's House scan.
                // Source: original gamemd.exe instructions.
                // `0x004C74DE..0x004C74FE`: IDLE admits an actor that exists,
                // is alive (`+0x90`) and is out of limbo (`+0x81`). Unlike the
                // MEGAMISSION gate (`order_actor_admits`) it reads no
                // strength, so an object at 0 strength still stops. VERA's
                // dying mark stands for the UnInit that clears `+0x90`.
                if !self
                    .substrate
                    .entities
                    .status(*entity_id)
                    .is_some_and(|status| status.is_active() && !status.in_limbo())
                {
                    return Err(CommandRefusal::Other);
                }
                // The IDLE arm returns at `0x004C7504..0x004C750C` when the
                // object's tether byte (`+0x418`) is set: a miner that has
                // entered its dock ignores Stop and finishes unloading, and so
                // does a vehicle still leaving its war factory (the tether's
                // other writer). Current missions 0x12/0x13
                // also return before radio, destination and target writes.
                if self
                    .substrate
                    .entities
                    .get_in_hot_slot(*entity_id)
                    .is_some_and(|(slot, entity)| {
                        entity.seldom.tether.partner().is_some()
                            || matches!(
                                self.substrate.entities.mission_at(slot).current().raw(),
                                0x12 | 0x13
                            )
                    })
                {
                    *skip_postlude = true;
                    return Ok(());
                }
                // `0x004C752A..0x004C7577`: off a bridge, an actor on a flat
                // cell whose screen projection lands in another cell (low
                // ground drawn behind a cliff) ends the event here, before any
                // write, as DEPLOY's arm does. A harvesting miner there keeps
                // its mission and NavCom.
                let phobos_stop = rules.phobos_stop();
                if phobos_stop {
                    self.phobos_stop_deploy_fire(*entity_id, rules);
                }
                let hidden = crate::sim::movement::ground_pose::event_hidden_flat_cell(
                    &self.substrate.entities,
                    self.map.resolved_terrain.as_ref(),
                    *entity_id,
                );
                if hidden && !phobos_stop {
                    *skip_postlude = true;
                    return Ok(());
                }
                // BREAK here would strand the passenger under the transport.
                // Let Per_Cell_Process finish boarding once they share a cell.
                if rules.general.fix_original_bugs
                    && self.boarding_in_transport_cell(*entity_id, rules)
                {
                    *skip_postlude = true;
                    return Ok(());
                }
                self.fuel_player_order(*entity_id, super::fuel::DispatchOrder::Hold, rules);
                // Event6 IDLE4C74CB..4C76BB retains the committed/queued
                // mission and its dispatch timer. Only the ore-miner exception
                // below writes Guard. Ordinary Move/Attack handlers see the
                // cleared NavCom/TarCom on their next dispatch and own the idle
                // transition, including Temporal LetGo at that later boundary.
                // `0x004C757D..0x004C759C`: a Foot's navigation list is
                // emptied (twice: inline, then `0x004DA1C0`). The writes that
                // follow (`0x004C75BD..0x004C75D4`: `+0x520` = -1, `+0x524`,
                // `+0x528`, `+0x686`) reset the legacy waypoint path, whose
                // index YR never sets (`aircraft::move_mission`); VERA keeps no
                // state for it.
                if let Some(entity) = self.substrate.entities.get_mut_if_object_alive(*entity_id)
                    && !entity.category().is_structure()
                {
                    entity.navigation.clear_nav_list();
                }
                // Event6 sends BREAK to every sparse contact (vt28065ACE0
                // at4C75E0), before NULL destination4C75ED/target4C75F8.
                // Unlike MEGAMISSION it never clears Foot pending-entry+500.
                // Fix Original Gameplay Bugs: an aircraft on its pad keeps it,
                // or another lands on top of it (Phobos 0x4C75DA). One still
                // coming down loses it anyway to the Fly Stop below and lands
                // as natively, unless Phobos plays (`phobos_stop`).
                let keeps_pad = rules.stop_keeps_aircraft_pad()
                    && self
                        .substrate
                        .entities
                        .get_with_hot(*entity_id)
                        .is_some_and(|(entity, hot)| aircraft_holds_its_pad(entity, hot.mission()));
                if !keeps_pad {
                    crate::sim::radio::broadcast_object_message(
                        &mut self.substrate,
                        &self.interner,
                        &self.house_alliances,
                        &self.houses,
                        &self.ares_tunnels,
                        &self.terrain_objects,
                        self.map.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        &mut self.lifecycle_test_events,
                        *entity_id,
                        crate::sim::radio::RadioMessage::Break,
                        rules,
                    );
                }
                // `0x004C75ED`: the class setter's null destination, which
                // reaches the active locomotor's Stop_Moving (a Teleport's
                // drops only an armed warp, a moving Jumpjet's re-targets the
                // cell under it). A Unit's returns before any write without a
                // NavCom unless its `+0x1F8` override is up (`0x00741A80`); a
                // human infantryman's refuses during a deploy action, and Walk
                // Stop `0x0075ADA0` consumes a pending Deploy through owner
                // +0x54C and keeps a paid head. An attacking Aircraft with a
                // TarCom skips the Stop (`0x004D9672`). Building455D50 clears
                // an eligible rally ArchiveTarget without touching Foot NavCom;
                // its native matrix is factory_destination.json.
                if phobos_stop {
                    self.phobos_stop(*entity_id, hidden, rules, frame_effects);
                } else {
                    self.assign_null_destination(*entity_id, rules);
                    self.apply_call_follow_ups(rules, frame_effects);
                    // Event Stop4C75F8 invokes virtual+3C8 AFTER its null
                    // destination4C75ED, including the Infantry class effects.
                    let _ = self.assign_target_represented(*entity_id, None, rules, frame_effects);
                }
                // NPatch (NPExt item 74, #2962): Stop must drop what this
                // techno holds aloft, not only its radio and destination.
                if rules.releases_lift_without_beam()
                    && self
                        .substrate
                        .entities
                        .get(*entity_id)
                        .is_some_and(|entity| entity.lift().target().is_some())
                {
                    self.release_locomotor(
                        *entity_id,
                        true,
                        rules,
                        overlay_registry,
                        frame_effects,
                    );
                }
                // `0x004C75FE..0x004C7624`: a `BalloonHover=` type takes both
                // again. Its setter's arm (`0x00741983`) kept the NavCom while
                // the Target stood; without the Target this one clears it.
                let balloon = self
                    .substrate
                    .entities
                    .get(*entity_id)
                    .and_then(|entity| self.object_type(entity.type_ref(), rules))
                    .is_some_and(|object| object.balloon_hover);
                if balloon && !phobos_stop {
                    self.assign_null_destination(*entity_id, rules);
                    self.apply_call_follow_ups(rules, frame_effects);
                    let _ = self.assign_target_represented(*entity_id, None, rules, frame_effects);
                }
                // `0x004C762A..0x004C7634`: a spawner's manager drops its
                // targets, so a queued launch is cancelled and an attacking
                // wing is recalled at the next pass.
                crate::sim::spawn_manager::clear_all_spawn_targets(
                    self,
                    *entity_id,
                    rules,
                    frame_effects,
                );
                // The IDLE arm leaves the installed locomotor alone: a stopped
                // Chrono Miner's harvest Drive ends at the next frame's
                // FootClass::AI tail (`0x004DAE5F..0x004DAEC3`, `object_turn`),
                // when Is_Ok_To_End (`0x004AF970`) allows, so an order after
                // the Stop in the same frame still finds the Drive.
                // Ore-miner arm, last — retail runs it after the radio break,
                // the navigation clear, the target clear and the path-cursor
                // reset. A vehicle carrying the miner type flag whose committed
                // mission is Harvest or Return is force-assigned Guard and
                // commenced in the same command, so it is off the harvest loop
                // until it is re-ordered. Without it the miner halts for a beat
                // and then drives straight back to the ore field, ignoring the
                // order outright.
                //
                // `0x004C7639..0x004C7650`: an open-topped transport's riders
                // let go of their targets too.
                open_topped_passengers_take_target(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    &self.map,
                    *entity_id,
                    None,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                // `0x004C7655..0x004C765F`: only a Unit (vt+0x2C is 1) goes on
                // to the miner arm and `0x004C769C..0x004C76AC`, which takes a
                // Slave Miner off its hunt (`sim::slave_manager`). A selected
                // Slave refinery's slaves keep working.
                if self
                    .substrate
                    .entities
                    .get(*entity_id)
                    .is_some_and(|e| e.category().is_unit())
                {
                    commit_stop_miner_guard(
                        &mut self.substrate,
                        &self.interner,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        *entity_id,
                        rules,
                    );
                    reset_slave_manager(&mut self.substrate, &self.session, *entity_id);
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                Ok(())
            }
            // A Cell target is the Ctrl click on the ground.
            Command::Attack {
                attacker_id,
                target_id,
            } => self
                .apply_megamission_command(
                    *attacker_id,
                    MissionType::Attack,
                    Some(combat::TargetKind::Entity(*target_id)),
                    None,
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::ForceAttackCell {
                attacker_id,
                target_rx,
                target_ry,
            } => self
                .apply_megamission_command(
                    *attacker_id,
                    MissionType::Attack,
                    Some(combat::TargetKind::Cell(*target_rx, *target_ry)),
                    None,
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::AttackMove {
                entity_id,
                target,
                destination,
            } => self
                .apply_megamission_command(
                    *entity_id,
                    MissionType::AttackMove,
                    *target,
                    *destination,
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::Guard { entity_id, target } => self
                .apply_megamission_command(
                    *entity_id,
                    MissionType::AreaGuard,
                    *target,
                    None,
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            _ => unreachable!("dispatched by apply_command_with_overlays"),
        }
    }

    fn apply_deploy_and_rally_command(
        &mut self,
        ctx: &CommandExecContext<'_>,
        cmd: &Command,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        skip_postlude: &mut bool,
    ) -> Result<(), CommandRefusal> {
        let CommandExecContext {
            command_owner,
            sender: _,
            house_order: _,
            module_order,
            has_grants: _,
            granted_source,
            planned: _,
            auxiliary,
        } = *ctx;
        match cmd {
            Command::DeployMcv { entity_id } => {
                // Phobos `DeployCommandClass_Execute` (hook 0x730B09): a
                // BuildingType with DeployFire enters the Unload mission.
                // Factory, GapGenerator, a loaded absorber and every other
                // Unload arm keep their priority inside Mission_Unload.
                let building_deploy = rules.phobos()
                    && self
                        .substrate
                        .entities
                        .get(*entity_id)
                        .is_some_and(|entity| {
                            entity.category().is_structure()
                                && entity.building_online()
                                && self
                                    .object_type(entity.type_ref(), rules)
                                    .is_some_and(|object| object.building_deploy_fire_admitted())
                        });
                if building_deploy {
                    if !command_entity_allowed(
                        &self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &self.houses,
                        command_owner,
                        granted_source,
                        *entity_id,
                        CommandCapability::Tactical,
                    ) {
                        return Err(CommandRefusal::Other);
                    }
                    *skip_postlude = true;
                    return self
                        .apply_megamission_command(
                            *entity_id,
                            MissionType::Unload,
                            None,
                            None,
                            auxiliary,
                            rules,
                            frame_effects,
                        )
                        .result();
                }
                // Event09's4C76BC receiver has no actor-owner comparison.
                // D/self-click selection checks belong to their producers.
                CommandRefusal::Other.unless(crate::sim::deploy::issue_order(
                    self,
                    *entity_id,
                    rules,
                    frame_effects,
                ))
            }
            // Legacy targetless order: no client sends it since the deploy key
            // refuses buildings (CanDeploySlashUnload), but recorded commands
            // keep it. The cell-click path sends SetRally followed by
            // SellBuilding, preserving native event1E/16.
            Command::UndeployBuilding { entity_id } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *entity_id,
                    CommandCapability::FullControl,
                ) {
                    return Err(CommandRefusal::Other);
                }
                let delegated = command_delegates_yard_redeploy(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.ext_modules,
                    granted_source,
                    module_order,
                    *entity_id,
                    rules,
                );
                let undeployed = super::world_spawn::undeploy_building(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    *entity_id,
                    delegated,
                    rules,
                    overlay_registry.is_some(),
                );
                self.apply_call_follow_ups(rules, frame_effects);
                CommandRefusal::Other.unless(undeployed)
            }
            // Native Event9 DEPLOY (`0x004C76D7..0x004C7818`) is the shared
            // receiver for MCVs, deployers, deploy-fire units, transports and
            // bunker occupants. `deploy::issue_order` owns its flat-cell
            // projection, Construction/Selling mission and WeaponsFactory cell
            // gates before the Break/null-destination/null-target/Unload tail.
            // Local D-key records decode to `DeployMcv` above; semantic
            // producers (AI and module orders) share this receiver too.
            Command::ToggleInfantryDeploy { entity_id } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *entity_id,
                    CommandCapability::Tactical,
                ) {
                    return Err(CommandRefusal::Other);
                }
                let Some(actor) = self.substrate.entities.get_if_object_alive(*entity_id) else {
                    return Err(CommandRefusal::Other);
                };
                if !actor.category().is_infantry()
                    || !self
                        .object_type(actor.type_ref(), rules)
                        .is_some_and(|object| object.deployer)
                {
                    return Err(CommandRefusal::Other);
                }
                CommandRefusal::Other.unless(crate::sim::deploy::issue_order(
                    self,
                    *entity_id,
                    rules,
                    frame_effects,
                ))
            }
            Command::SetRally {
                rx,
                ry,
                producer_ids,
            } => CommandRefusal::Other.unless(set_rally_point_for_producers(
                &mut self.substrate.entities,
                &self.terrain_objects,
                &self.session,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                &mut self.planning,
                producer_ids,
                *rx,
                *ry,
                rules.refuses_selling_archive(),
            )),
            Command::ArchiveObject {
                entity_id,
                target_id,
            } => CommandRefusal::Other.unless(execute_archive_event(
                &mut self.substrate.entities,
                &self.terrain_objects,
                &self.session,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                &mut self.planning,
                *entity_id,
                Some(combat::TargetKind::Entity(*target_id)),
                rules.refuses_selling_archive(),
            )),
            _ => unreachable!("dispatched by apply_command_with_overlays"),
        }
    }

    fn apply_production_and_building_command(
        &mut self,
        ctx: &CommandExecContext<'_>,
        cmd: &Command,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        skip_postlude: &mut bool,
    ) -> Result<(), CommandRefusal> {
        let CommandExecContext {
            command_owner,
            sender: _,
            house_order,
            module_order,
            has_grants: _,
            granted_source,
            planned: _,
            auxiliary: _,
        } = *ctx;
        match cmd {
            // Production events act on the event's own house (the
            // EventClass header's house id); the payload names no owner.
            Command::CameoAtFactory {
                type_id,
                category,
                scope_buildings,
                event,
                repeat,
            } => {
                let object = self
                    .interner
                    .object_type_in_category(*type_id, category.object_category(), rules)
                    .filter(|object| production::category_for_object(object) == *category)
                    .ok_or(CommandRefusal::Other)?;
                if !self.plays_per_factory(rules, command_owner) {
                    return Err(CommandRefusal::Other);
                }
                self.cameo_at_factory(
                    rules,
                    command_owner,
                    object,
                    *event,
                    scope_buildings,
                    *repeat,
                    frame_effects,
                )
            }
            Command::QueueProduction { type_id }
            | Command::QueueProductionAtFactory { type_id, .. } => {
                // VERA: a Wasm module's house order passes the checks its
                // house's player would (RFC 0001 6g), where a computer
                // house's own CanBuild asks no prerequisites.
                if house_order
                    && let Some(owner) = self.interner.key_id(command_owner)
                    && let Some(object) = self.interner.object_type(*type_id, rules)
                    && !production::buildable_by_player(
                        &self.substrate.entities,
                        &self.interner,
                        &self.type_tech_levels,
                        &self.production,
                        &self.session,
                        &self.debug_tools,
                        &self.houses,
                        &self.trigger_runtime,
                        &self.ext_modules,
                        rules,
                        owner,
                        object,
                    )
                {
                    return Err(CommandRefusal::Prerequisite);
                }
                // VERA `PerFactoryQueues=yes`: the order waits for a factory
                // in its scope (docs/en/multi-factory-production.md).
                if self.plays_per_factory(rules, command_owner) {
                    let (scope, repeat) = match cmd {
                        Command::QueueProductionAtFactory {
                            scope_buildings,
                            repeat,
                            ..
                        } => (&scope_buildings[..], *repeat),
                        _ => (&[][..], false),
                    };
                    return production::queue_demand(
                        self,
                        rules,
                        command_owner,
                        *type_id,
                        scope,
                        repeat,
                        frame_effects,
                    );
                }
                production::production_selection(&self.interner, rules, *type_id).and_then(
                    |selection| {
                        // A commander can order from a second sidebar tab.
                        // Like orders started in Factory_AI, a new product needs
                        // automatic delivery. A player or module places its own.
                        // Appending or resuming must never claim a held product.
                        let start = (house_order && !module_order).then(|| {
                            let owner = self.interner.key_id(command_owner)?;
                            let category = selection.category(rules)?;
                            self.production.factories().view(owner, category)
                                .is_none_or(|f| f.object.is_none() && f.queue.is_empty())
                                .then_some((owner, category))
                        }).flatten();
                        production::enqueue_selected(
                            self,
                            rules,
                            command_owner,
                            selection,
                            frame_effects,
                            false,
                        )?;
                        if let Some((owner, category)) = start {
                            self.production.edit_factories().mark_commander_order(owner, category);
                        }
                        Ok(())
                    },
                )
            }
            Command::SuspendProduction { category }
            | Command::SuspendProductionAtFactory { category, .. } => {
                if self.plays_per_factory(rules, command_owner) {
                    let (scope, type_id) = match cmd {
                        Command::SuspendProductionAtFactory {
                            scope_buildings,
                            type_id,
                            ..
                        } => (&scope_buildings[..], *type_id),
                        _ => (&[][..], None),
                    };
                    return CommandRefusal::Other.unless(production::suspend_at_factory(
                        self,
                        command_owner,
                        *category,
                        scope,
                        type_id,
                    ));
                }
                CommandRefusal::Other.unless(production::suspend_production(
                    &self.interner,
                    &mut self.production,
                    &self.session,
                    command_owner,
                    *category,
                ))
            }
            Command::TogglePrimaryFactory { entity_id } => {
                // Event17 4C718F resolves a Building, then6386E0 receives
                // that pointer (NULL is a no-op). Only afterward4C71A7 tests
                // +90. A failed cast must not detach an unrelated Foot plan.
                let Some(alive) = self
                    .substrate
                    .entities
                    .get_with_status(*entity_id)
                    .and_then(|(entity, status)| {
                        (entity.category().is_structure()).then_some(status.is_object_alive())
                    })
                else {
                    return Err(CommandRefusal::Other);
                };
                planning_detach_actor(
                    &self.substrate.entities,
                    &self.session,
                    &self.houses,
                    &mut self.planning,
                    *entity_id,
                );
                if !alive {
                    return Err(CommandRefusal::Other);
                }
                // The issuer adds no ownership/online/limbo/HP admission.
                CommandRefusal::Other.unless(production::toggle_factory_primary(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.production,
                    &self.session,
                    &mut self.sound_events,
                    &mut self.houses,
                    rules,
                    *entity_id,
                ))
            }
            Command::CycleProducerFocus { category } => {
                CommandRefusal::Other.unless(production::cycle_active_producer_for_owner_category(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.production,
                    &self.session,
                    &mut self.sound_events,
                    &mut self.houses,
                    rules,
                    command_owner,
                    *category,
                ))
            }
            Command::PlaceReadyBuilding { type_id, rx, ry } => {
                production::place_production_with_overlays(
                    self,
                    rules,
                    command_owner,
                    production::ProductionPlacement::Building {
                        type_id: (*type_id).into(),
                        cell: (*rx, *ry),
                    },
                    overlay_registry,
                    frame_effects,
                )
            }
            Command::PlaceProducedMobile { category } => {
                production::place_production_with_overlays(
                    self,
                    rules,
                    command_owner,
                    production::ProductionPlacement::Mobile {
                        category: *category,
                    },
                    overlay_registry,
                    frame_effects,
                )
            }
            Command::CancelProductionByType { type_id, all }
            | Command::CancelProductionAtFactory { type_id, all, .. } => {
                if self.plays_per_factory(rules, command_owner) {
                    let scope = match cmd {
                        Command::CancelProductionAtFactory {
                            scope_buildings, ..
                        } => &scope_buildings[..],
                        _ => &[][..],
                    };
                    return CommandRefusal::Other.unless(production::cancel_demand(
                        self,
                        rules,
                        command_owner,
                        *type_id,
                        scope,
                        *all,
                        frame_effects,
                    ));
                }
                let naval = self
                    .interner
                    .object_type(*type_id, rules)
                    .is_some_and(|object| object.naval);
                let cancelled = production::cancel_production_notes(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    &mut self.production,
                    &self.session,
                    &mut self.lifecycle_outputs,
                    &mut self.houses,
                    rules,
                    command_owner,
                    crate::sim::production::ProductionCancellation::Type {
                        type_id: (*type_id).into(),
                        naval,
                    },
                    *all,
                );
                if cancelled {
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                CommandRefusal::Other.unless(cancelled)
            }
            // EventClass::Execute @ 0x004C6CB0, SELL arm 0x004C6F12:
            // the prefix above detaches Planning (4C6F20), then +90/alive
            // and current Owner+30 must match the signed event House
            // (4C6F2D..4C6F48). A building takes SellBack(-1) at4C6FA2;
            // CanSell belongs to input admission, not this receiver.
            // VERA refuses a building whose type neither of the player's SELL
            // producers sends SELL for (`production::player_sell_type_admits`:
            // an `Unsellable=yes` type, unless it is `UndeploysInto=`).
            // Depot Unit/Aircraft sales at4C6F5A..4C6F96 run only when Ares
            // plays (below); otherwise buildings alone are sold.
            Command::SellBuilding { entity_id } => {
                let Some((entity, status)) = self.substrate.entities.get_with_status(*entity_id)
                else {
                    return Err(CommandRefusal::Other);
                };
                if !status.is_object_alive()
                    || !command_house_allowed(
                        &self.interner,
                        &self.session,
                        &self.houses,
                        command_owner,
                        granted_source,
                        entity.owner(),
                        CommandCapability::FullControl,
                    )
                {
                    return Err(CommandRefusal::Other);
                }
                // 4C6F5A..4C6F96: a Unit or Aircraft with a Building in the
                // cell of its coordinate takes On_Sold(-1). Ares makes the
                // player's SellUnit click send it (hook 0x6929FC); a game
                // without Ares keeps the building-only receiver. VERA also
                // asks the SellUnit cursor's type test of that Building and
                // the unit (`production::player_unit_sale_type_admits`).
                if rules.ares()
                    && matches!(
                        entity.category(),
                        crate::map::entities::EntityCategory::Unit
                            | crate::map::entities::EntityCategory::Aircraft
                    )
                {
                    let at = crate::sim::movement::ground_pose::object_get_coords(
                        entity,
                        status.on_bridge(),
                        self.map.resolved_terrain.as_ref(),
                    );
                    let building = u16::try_from(at.x.div_euclid(256))
                        .ok()
                        .zip(u16::try_from(at.y.div_euclid(256)).ok())
                        .and_then(|(rx, ry)| {
                            self.substrate.occupancy.first_building_on_layer(
                                rx,
                                ry,
                                crate::sim::movement::locomotor::MovementLayer::Ground,
                            )
                        });
                    *skip_postlude = true;
                    return CommandRefusal::Other.unless(
                        building.is_some_and(|building| {
                            production::player_unit_sale_type_admits(
                                &self.substrate.entities,
                                &self.interner,
                                rules,
                                *entity_id,
                                building,
                            )
                        }) && production::foot_on_sold(
                            self,
                            rules,
                            *entity_id,
                            crate::sim::world::UninitContext::new(rules)
                                .with_effects(frame_effects),
                        ),
                    );
                }
                // `command_house_allowed` above still owns the native
                // owner/authority admission.
                if !production::player_sell_type_admits(
                    &self.substrate.entities,
                    &self.interner,
                    rules,
                    *entity_id,
                ) {
                    return Err(CommandRefusal::Other);
                }
                let order = if command_delegates_yard_redeploy(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.ext_modules,
                    granted_source,
                    module_order,
                    *entity_id,
                    rules,
                ) {
                    production::SellOrder::DelegatedRedeploy { explicit: false }
                } else {
                    production::SellOrder::Player
                };
                CommandRefusal::Other.unless(production::sell_back(
                    self,
                    rules,
                    *entity_id,
                    order,
                    overlay_registry,
                    frame_effects,
                ))
            }
            Command::SellWallAtCell { x, y } => {
                let Some(overlays) = overlay_registry else {
                    return Err(CommandRefusal::Other);
                };
                // Event 0x4C6FC4 passes 0; ordinary SELL remains audible.
                let sale = begin_wall_sale(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.sound_events,
                    &self.houses,
                    &mut self.map,
                    &mut self.dirty_cells,
                    command_owner,
                    granted_source,
                    *x,
                    *y,
                    false,
                    rules,
                    overlays,
                );
                let went = sale.is_some();
                if let Some(wall) = sale {
                    // House4FD018 calls 70D4A0, then the sale's tail
                    // (`sell_wall_at_cell` is the tests' composite).
                    self.stop_all_targeting_target(
                        combat::TargetKind::Cell(wall.rx, wall.ry),
                        rules,
                        frame_effects,
                    );
                    wall.finish(self.playfield_bounds(), &mut self.map);
                }
                CommandRefusal::Other.unless(went)
            }
            // Event1/Event2 (0x004C6CB0 branches 0x004C6CF0/0x004C6D4D) drive the
            // BuildingClass+0x660 power latch through GoOnline 0x00452260 /
            // GoOffline 0x00452360. go_building_online/offline carry the native
            // semantics (idempotent latch, house power + tech-tree invalidation,
            // Stuff flag, factory queue refresh, EVA line for a human house). The
            // dispatch has no owner check; only the VERA network gate above adds one.
            Command::SetBuildingOnLine { entity_id, on } => {
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                if !self.houses.contains_key(&owner) {
                    return Err(CommandRefusal::Other);
                }
                // `0x004C6D09`/`0x004C6D17` (and `0x004C6D68`/`0x004C6D76` on the
                // 0x02 branch): a null target, one whose ObjectClass IsAlive
                // (`+0x90`) is clear, or one in Limbo (`+0x81`) is dropped
                // before GoOnline/GoOffline. `+0x81` is Limbo, not a busy flag:
                // `0x005438DB` sets it while clearing `+0x80` and detaching the
                // object's cells (Limbo), `0x00543805` clears it (Unlimbo), and
                // the create path at `0x0044EC68`/`0x0044ECC4` brackets object
                // construction with a save/set/restore of the same byte.
                let Some((entity, status)) = self.substrate.entities.get_with_status(*entity_id)
                else {
                    return Err(CommandRefusal::Other);
                };
                if !status.is_object_alive() || status.in_limbo() {
                    return Err(CommandRefusal::Other);
                }
                let type_ref = entity.type_ref();
                // The branch's last gate reads `[target+0x520]+0x16C0`, and
                // `+0x520` is `BuildingClass::pType` (docs/en/ghidra-workflow.md):
                // the target TYPE's `FirestormWall=` byte
                // (`ObjectType.firestorm_wall`). A Firestorm Wall building is
                // driven by the firestorm logic, not an On/Off Line event, so
                // the record is dropped. Stock rules leave the key unset.
                if self
                    .object_type(type_ref, rules)
                    .is_some_and(|object| object.firestorm_wall)
                {
                    return Err(CommandRefusal::Other);
                }
                let turned = if *on {
                    set_building_online(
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
                        *entity_id,
                        rules,
                    )
                } else {
                    set_building_offline(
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
                        *entity_id,
                        rules,
                    )
                };
                if turned {
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                CommandRefusal::Other.unless(turned)
            }
            _ => unreachable!("dispatched by apply_command_with_overlays"),
        }
    }

    fn apply_session_and_diplomacy_command(
        &mut self,
        ctx: &CommandExecContext<'_>,
        cmd: &Command,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), CommandRefusal> {
        let CommandExecContext {
            command_owner,
            sender,
            house_order: _,
            module_order: _,
            has_grants: _,
            granted_source: _,
            planned: _,
            auxiliary: _,
        } = *ctx;
        match cmd {
            // Offline game-speed transitions are consumed at master-frame
            // ingress so early authoritative animation work sees the new rate.
            // Reaching the ordinary EventClass-shaped tail must not apply one.
            Command::SetGameSpeed { .. } => Err(CommandRefusal::Other),
            // 0x0D (type 13, `0x004C794B`) stores the setting at the
            // EventClass tail, before any House check; then its House, if
            // any, gets its line (`0x004C7954..0x004C79EF`).
            Command::LiveGameSpeed { speed } => {
                if !self.session.apply_in_game_speed(*speed) {
                    return Err(CommandRefusal::Other);
                }
                if let Some(house) = self
                    .interner
                    .key_id(command_owner)
                    .filter(|house| self.houses.contains_key(house))
                {
                    self.sound_events
                        .emit(crate::sim::world::SimSoundEvent::GameSpeedChanged { house });
                }
                Ok(())
            }
            Command::Cheer => {
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                if !self.houses.contains_key(&owner) {
                    return Err(CommandRefusal::Other);
                }
                house_cheer(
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
                    &*self.team_script_vm,
                    &self.houses,
                    self.map.zone_grid.as_ref(),
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    self.map.overlay_grid.as_ref(),
                    &self.super_weapons,
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    owner,
                    rules,
                    frame_effects,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                Ok(())
            }
            // VERA extension: a Wasm client module's message, queued for
            // its source's `on_message` (`sim::ext_modules::messages`).
            Command::ModuleMessage { source, data } => {
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                self.receive_ext_module_message(owner, *source, data)
            }
            // The picks of a player still choosing in the loadout phase: the
            // draft so far (0x39), and the ones they continue with (0x38). A
            // draft that changes nothing says only that they still choose.
            Command::DropshipLoadout { picks, base } | Command::DropshipDraft { picks, base } => {
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                if !self.dropship_phase_active()
                    || !self.dropship_players().contains(&owner)
                    || self.session.dropship_loadouts().has_committed(owner)
                    || picks.len().max(base.len()) > 15
                {
                    return Err(CommandRefusal::Other);
                }
                let continues = matches!(cmd, Command::DropshipLoadout { .. });
                if !continues && picks == base {
                    self.session.dropship_loadouts_mut().still_choosing(owner);
                    return Ok(());
                }
                self.change_dropship_slots(owner, base, picks, rules);
                if let Some(sender) = executing_sender(&self.session, &self.houses, sender, owner) {
                    self.session.dropship_loadouts_mut().hear(sender, continues);
                }
                if continues {
                    let slots = self.dropship_picks(owner).slot_picks();
                    self.commit_dropship_slots(owner, &slots, rules);
                }
                Ok(())
            }
            Command::Destruct => {
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                // VERA shared control: one player resigning (B6 Leave beside
                // Observe, Surrender's OK) leaves a House other players still
                // control in the game; the EXIT that follows retires only them.
                if executing_sender(&self.session, &self.houses, sender, owner).is_some_and(
                    |sender| house_keeps_other_sender(&self.session, &self.houses, owner, sender),
                ) {
                    return Ok(());
                }
                // Type-8 entry 0x004C7BDF: Flag_To_Die on the header House,
                // with no human or mode test. Destruction waits for the
                // House rung (Update 0x004F87C2).
                flag_house_to_die(&mut self.houses, self.session.binary_frame(), owner);
                Ok(())
            }
            Command::ExitMatch => {
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                if !self.houses.contains_key(&owner) {
                    return Err(CommandRefusal::Other);
                }
                let sender = executing_sender(&self.session, &self.houses, sender, owner);
                // VERA shared control: a House another player still controls
                // stays in the game; only this sender leaves.
                let house_left = !sender.is_some_and(|sender| {
                    house_keeps_other_sender(&self.session, &self.houses, owner, sender)
                });
                // Execute_DoList's EXIT block (0x0064C7BF..0x0064C862), for
                // every sender: House+0x248, then Flag_To_Die when no other
                // human House is undefeated (0x005E2BA0).
                if house_left {
                    self.houses
                        .get_mut(&owner)
                        .expect("checked House")
                        .mark_left_game();
                }
                // Execute_DoList64C9B1 destroys this source on every peer.
                // Retire its existing NodeNameTag timing row at the same shared
                // event, before later records may choose another publisher.
                if let Some(sender) = sender {
                    self.session.retire_network_command_source(sender);
                }
                if house_left && other_undefeated_humans(&self.houses, owner) == 0 {
                    flag_house_to_die(&mut self.houses, self.session.binary_frame(), owner);
                }
                // VERA's Computer Takeover: with a teammate still playing, the
                // computer plays the leaver's base on. Any other base goes, as
                // the DESTRUCT before an EXIT has it: Leave sends none here.
                if house_left && self.session.computer_takeover() {
                    if !self.computer_takes_over_from_leaver(owner, rules, frame_effects)
                        && self.houses[&owner].is_player_seat()
                        && !self.session.is_observer_house(owner)
                    {
                        flag_house_to_die(&mut self.houses, self.session.binary_frame(), owner);
                    }
                    self.end_abandoned_stand_ins();
                }
                // A Simulation without a current House (diagnostic and replay
                // drivers) has no remote senders. A shared House's senders
                // are told apart by their own sources. A watcher sends
                // nothing: the followed player's EXIT is a remote one too.
                let local = !self.session.watcher()
                    && match (self.session.local_shared_house_source(), sender) {
                        (Some(local), Some(sender)) => local == sender,
                        _ => self
                            .session
                            .current_house()
                            .is_none_or(|local| local == owner),
                    };
                if local {
                    // The local sender's EventClass__Execute (0x004C7903)
                    // writes the termination byte at 0x004C7917. The app
                    // consumes the owner-tagged edge after this tail.
                    if !self.quit_requested {
                        self.executed_exit_owner = Some(owner);
                    }
                    self.quit_requested = true;
                } else {
                    // A remote sender never reaches Execute (0x0064C91B):
                    // DestroyConnection(house, 0) runs for it (0x0064C9B1).
                    // Its WOL tournament tail (0x005DA8F7..0x005DA90F) kills
                    // the leaver's House here, where replays run it too; the
                    // app runs the connection and message work.
                    if house_left && self.session.wol_tournament_game() {
                        flag_house_to_die(&mut self.houses, self.session.binary_frame(), owner);
                    }
                    self.departed_senders.extend(sender);
                }
                Ok(())
            }
            Command::MoveFlash { rx, ry } => CommandRefusal::Other.unless(spawn_move_flash(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                (*rx, *ry),
                Some(&self.houses),
            )),
            Command::Ally { house_index } => {
                // EventClass::Execute 0x004C6DEE..0x004C6E23: no admission
                // gate; the sender toggles on its own mask, announced.
                let (Some(owner), Some(other)) = (
                    self.interner.key_id(command_owner),
                    usize::try_from(*house_index)
                        .ok()
                        .and_then(|index| self.houses.order().get(index).copied()),
                ) else {
                    return Err(CommandRefusal::Other);
                };
                if crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(self.house_alliances()),
                    &self.interner,
                    owner,
                    other,
                ) {
                    make_enemy(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &self.interner,
                        &self.session,
                        &mut self.fog,
                        &mut self.house_alliances,
                        &mut self.sound_events,
                        &self.projectiles,
                        &*self.team_script_vm,
                        &mut self.houses,
                        &mut self.reveal_viewers,
                        &self.map.path_grid,
                        &self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.dirty_cells,
                        &mut self.power_states,
                        &self.trigger_runtime,
                        owner,
                        other,
                        rules,
                        frame_effects,
                        true,
                    );
                } else {
                    make_ally(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &mut self.substrate,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.object_placement_scope,
                        &mut self.fog,
                        &mut self.house_alliances,
                        &mut self.sound_events,
                        &self.projectiles,
                        &*self.team_script_vm,
                        &mut self.houses,
                        &mut self.reveal_viewers,
                        &self.map,
                        &mut self.dirty_cells,
                        &mut self.power_states,
                        &self.trigger_runtime,
                        owner,
                        other,
                        rules,
                        overlay_registry,
                        frame_effects,
                        true,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                Ok(())
            }
            Command::HandOver {
                house_index,
                controller,
            } => {
                let (Some(sender), Some(house)) = (
                    self.interner.key_id(command_owner),
                    usize::try_from(*house_index)
                        .ok()
                        .and_then(|index| self.houses.order().get(index).copied()),
                ) else {
                    return Err(CommandRefusal::Other);
                };
                CommandRefusal::Other.unless(self.hand_house_over(
                    sender,
                    house,
                    *controller,
                    rules,
                    frame_effects,
                ))
            }
            // VERA: a player's game says that they are here, or leave for now.
            Command::Presence { here, reached } => {
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                let Some(player) = executing_sender(&self.session, &self.houses, sender, owner)
                else {
                    return Err(CommandRefusal::Other);
                };
                CommandRefusal::Other.unless(self.hear_player(
                    owner,
                    player,
                    *here,
                    *reached,
                    rules,
                    frame_effects,
                ))
            }
            Command::RemovePlayer { source } => {
                // EventClass::Execute 0x004C7B73: IsHumanControlled
                // (0x0050B730, House+0x1EC outside mode 0), then
                // Flag_To_Die (0x004C7BE1). A WOL tournament game skips the
                // human test (0x004C7BBF..0x004C7BCE).
                // RESIDUAL: mode 4's ladder-stats call (0x004C7BA0..0x004C7BBA)
                // is backend.
                let Ok(source) = i8::try_from(*source) else {
                    return Err(CommandRefusal::Other);
                };
                let Some(owner) = command_sender_owner(&self.session, &self.houses, source) else {
                    return Err(CommandRefusal::Other);
                };
                // VERA: a player who was away too long still has a place here.
                if !self.session.wol_tournament_game()
                    && !self
                        .houses
                        .get(&owner)
                        .is_some_and(|house| house.is_human() || house.player_may_return())
                {
                    return Err(CommandRefusal::Other);
                }
                // VERA shared control: a House another player still controls
                // survives losing one of them. VERA's Computer Takeover: so
                // does one whose teammate still plays, with the computer.
                if !house_keeps_other_sender(&self.session, &self.houses, owner, source) {
                    if self.session.computer_takeover() {
                        self.houses
                            .get_mut(&owner)
                            .expect("sender's House")
                            .mark_left_game();
                    }
                    if !self.computer_takes_over_from_leaver(owner, rules, frame_effects) {
                        flag_house_to_die(&mut self.houses, self.session.binary_frame(), owner);
                    }
                    self.end_abandoned_stand_ins();
                }
                // REMOVEPLAYER is synchronized source loss, distinct from
                // DESTRUCT/defeat: a connected WOL observer remains a publisher.
                self.session.retire_network_command_source(source);
                Ok(())
            }
            _ => unreachable!("dispatched by apply_command_with_overlays"),
        }
    }

    fn apply_tactical_special_command(
        &mut self,
        ctx: &CommandExecContext<'_>,
        cmd: &Command,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), CommandRefusal> {
        let CommandExecContext {
            command_owner,
            sender: _,
            house_order: _,
            module_order: _,
            has_grants: _,
            granted_source,
            planned: _,
            auxiliary,
        } = *ctx;
        match cmd {
            // Event4C6ED2 resolves Techno and detaches planning6386E0 above,
            // before its only admission: Object+90. Accepted events survive
            // capture; neither sender ownership nor CanRepair is rechecked.
            // Source: original gamemd.exe instructions4C6ED2..4C6F01.
            // VERA rechecks the wrench's *type* permission here so a REPAIR
            // event that skipped the cursor (a replayed native record, a
            // synchronized record, a captured object) cannot toggle a
            // ClickRepairable=no building. It shares the flags with the click
            // producer (`BuildingClass::Can_Repair @ 0x00452630`, byte
            // +0x157A) but keeps the native receiver's admission: a live
            // full-health building still takes an event; `player_repair_type_admits`
            // owns the shared decision, `can_repair_building` adds damage.
            Command::ToggleRepair { entity_id } => {
                if !self.substrate.entities.is_object_alive(*entity_id)
                    || !production::player_repair_type_admits(
                        &self.substrate.entities,
                        &self.interner,
                        rules,
                        *entity_id,
                    )
                {
                    return Err(CommandRefusal::Other);
                }
                let toggled = production::toggle_repair(
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.sound_events,
                    &self.houses,
                    rules,
                    *entity_id,
                    production::RepairControl::Toggle,
                    production::RepairToggleSource::Command,
                );
                // Unify with every automatic/engineer/capture/selling switch:
                // the low-level writer records only real 0<->1 transitions;
                // drain them here into the exact `RepairToggled` event.
                self.drain_repair_toggles(rules, frame_effects);
                CommandRefusal::Other.unless(toggled)
            }
            Command::UnloadPassengers { transport_id } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *transport_id,
                    CommandCapability::Tactical,
                ) {
                    return Err(CommandRefusal::Other);
                }
                let has_passengers = self
                    .substrate
                    .entities
                    .get_if_object_alive(*transport_id)
                    .is_some_and(|t| {
                        !t.passenger_role().occupants().is_empty()
                            || t.passenger_role()
                                .cargo()
                                .is_some_and(|cargo| !cargo.is_empty())
                    });
                // A gap generator's self click sends the same Unload
                // (`0x004434FF..0x00443514`) with no cargo; its mission
                // toggles the super-charge.
                let gap_generator = self
                    .substrate
                    .entities
                    .get(*transport_id)
                    .filter(|t| t.category().is_structure())
                    .and_then(|t| self.interner.object_type(t.type_ref(), rules))
                    .is_some_and(|object| object.gap_generator);
                // Ares 3.0 100173A0 (hook 0x44731C): a tunnel entrance
                // unloads its owner's network (`sim::ares_tunnel`).
                let has_passengers = if rules.ares() {
                    has_passengers
                        || ares_tunnel_offers_unload(
                            &self.substrate.entities,
                            &self.interner,
                            &self.ares_tunnels,
                            *transport_id,
                            rules,
                        )
                } else {
                    has_passengers
                };
                if !has_passengers && !gap_generator {
                    return Err(CommandRefusal::Other);
                }
                let category = self
                    .substrate
                    .entities
                    .get(*transport_id)
                    .map(|t| t.category());
                match category {
                    Some(crate::map::entities::EntityCategory::Structure) => {
                        // A garrison's Unload is its own mission
                        // (`BuildingClass::Mission_Unload @ 0x0044D880`),
                        // commenced at the building's ready checks.
                        //
                        // Ordinary self-click is encoded as MEGAMISSION with
                        // its own target and NULL destination before dispatch.
                        // This direct DTO adapter remains for internal/test
                        // callers. D uses the separate Event9 receiver, whose
                        // class setters clear both target and destination.
                        if !order_actor_admits(&self.substrate.entities, *transport_id) {
                            return Err(CommandRefusal::Other);
                        }
                        queue_megamission(
                            &mut self.substrate,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.object_placement_scope,
                            &self.house_alliances,
                            &mut self.lifecycle_test_events,
                            &mut *self.team_script_vm,
                            &self.houses,
                            &self.map,
                            &self.ares_tunnels,
                            &mut self.trigger_runtime,
                            *transport_id,
                            MissionType::Unload,
                            None,
                            None,
                            rules,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                        Self::flash_order_object(
                            &self.interner,
                            &self.session,
                            &self.fog,
                            &self.house_alliances,
                            &mut self.substrate,
                            *transport_id,
                            Some(combat::TargetKind::Entity(*transport_id)),
                            None,
                        );
                        Ok(())
                    }
                    Some(crate::map::entities::EntityCategory::Unit)
                    | Some(crate::map::entities::EntityCategory::Aircraft) => {
                        // Vehicle/aircraft transports unload through the Unload
                        // mission (`UnitClass::Mission_Unload @ 0x0073D630`
                        // transport branch; Aircraft slot `0x004151E0`). An
                        // aircraft needs only a loaded hold (+0x114, its
                        // What_Action `0x00417DCD..0x00417DDA`), a Carryall's
                        // cargo included.
                        let is_transport = category.is_some_and(|c| c.is_aircraft())
                            || self
                                .substrate
                                .entities
                                .get(*transport_id)
                                .and_then(|t| self.object_type(t.type_ref(), rules))
                                .is_some_and(|obj| obj.passengers > 0);
                        if !is_transport {
                            return Err(CommandRefusal::Other);
                        }
                        // Both ground transports and aircraft route self-click
                        // unload through the shared megamission path with null
                        // target and destination, matching lockstep playback.
                        self.apply_megamission_command(
                            *transport_id,
                            MissionType::Unload,
                            None,
                            None,
                            auxiliary,
                            rules,
                            frame_effects,
                        )
                        .result()
                    }
                    _ => Err(CommandRefusal::Other),
                }
            }
            Command::PlantC4 {
                attacker_id,
                target_building_id,
            } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *attacker_id,
                    CommandCapability::Tactical,
                ) {
                    return Err(CommandRefusal::Other);
                }
                if self
                    .substrate
                    .entities
                    .get(*attacker_id)
                    .is_some_and(|e| e.is_deployed())
                {
                    return Err(CommandRefusal::Other);
                }
                // Validate attacker has C4=yes or rank-granted C4 ability.
                let c4_ok = self
                    .substrate
                    .entities
                    .get_if_object_alive(*attacker_id)
                    .and_then(|e| {
                        let obj = self.object_type(e.type_ref(), rules)?;
                        crate::sim::combat::veterancy::holds_c4(e.veterancy.rank_kind(), obj)
                            .then_some(())
                    });
                if c4_ok.is_none() {
                    return Err(CommandRefusal::Other);
                }
                // Validate target is a CanC4, non-invisible building, not iron-curtained.
                // These gates stand in for the cursor's (What_Action), which
                // is unread for a building being sold (Mission 0x13); the
                // arrival plants nothing on one (`sim::c4_plant`).
                let target_info = self
                    .substrate
                    .entities
                    .get_with_status(*target_building_id)
                    .and_then(|(b, b_status)| {
                        if !b.category().is_structure() {
                            return None;
                        }
                        if b_status.is_dying() {
                            return None;
                        }
                        let obj = self.object_type(b.type_ref(), rules)?;
                        if !obj.can_c4 || obj.invisible_in_game {
                            return None;
                        }
                        if crate::sim::superweapon::invulnerability::is_invulnerable(
                            self.substrate.entities.invulnerability(*target_building_id).as_ref(),
                            self.session.binary_frame(),
                        ) {
                            return None;
                        }
                        // The class setter samples the building's +4C.
                        crate::sim::movement::nav_target_coordinate(
                            crate::sim::components::NavTargetRef::object(*target_building_id),
                            Some(*attacker_id),
                            &self.substrate.entities,
                            &self.substrate.voxel_anims,
                            &self.terrain_objects,
                            self.map.resolved_terrain.as_ref(),
                            Some((rules, &self.interner)),
                        )
                        .ok()?;
                        Some(())
                    });
                let Some(()) = target_info else {
                    return Err(CommandRefusal::Other);
                };
                // The command carries the selected Sabotage action. Native
                // What_Action permits Ctrl on allies (7003C4..700406); the
                // click arm4D7788 emits mission17. That arm and arrival
                // 51A4BF..51A664 do not test the target's alliance.
                // Event4C747C: Set_Destination(target building, 1). The building is
                // the NavCom, so the Infantry +1AC admits its footprint cells to a
                // Sabotage C4 carrier (`0x0051C2D3..`); the walk ends inside, where
                // the arrival plants the charge (`sim::c4_plant`).
                self.apply_megamission_command(
                    *attacker_id,
                    MissionType::Sabotage,
                    None,
                    Some(combat::TargetKind::Entity(*target_building_id)),
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result()
            }
            Command::CaptureBuilding {
                engineer_id,
                target_building_id,
            } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *engineer_id,
                    CommandCapability::Tactical,
                ) {
                    return Err(CommandRefusal::Other);
                }
                // A Building destination with a coordinate; the event arm
                // gates its liveness. Capture's class arrival owner evaluates
                // its specific entry action.
                let target_info = self
                    .substrate
                    .entities
                    .get(*target_building_id)
                    .and_then(|b| {
                        if !b.category().is_structure() {
                            return None;
                        }
                        // The class setter samples the building's +4C.
                        crate::sim::movement::nav_target_coordinate(
                            crate::sim::components::NavTargetRef::object(*target_building_id),
                            Some(*engineer_id),
                            &self.substrate.entities,
                            &self.substrate.voxel_anims,
                            &self.terrain_objects,
                            self.map.resolved_terrain.as_ref(),
                            Some((rules, &self.interner)),
                        )
                        .ok()
                    });
                if target_info.is_none() {
                    return Err(CommandRefusal::Other);
                }
                // Infantry51F190 maps actions28/29 toFootaction9 before
                // delayed Event delivery. Mutable type, relation and HP
                // action predicates are re-evaluated only at actual arrival.
                // Event4C747C dispatches Infantry51AA40 with the Building
                // token; the class publishes NavCom and the Walk destination
                // after its prelude.
                self.apply_megamission_command(
                    *engineer_id,
                    MissionType::Capture,
                    None,
                    Some(combat::TargetKind::Entity(*target_building_id)),
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result()
            }
            Command::LaunchSuperWeapon { .. }
            | Command::CompletePaidSuperWeapon { .. }
            | Command::CancelPaidSuperWeapon { .. }
            | Command::BeginPaidSuperWeapon { .. } => {
                let owner = self.interner.intern_key(command_owner);
                self.apply_superweapon_command_for_house(
                    owner,
                    cmd,
                    None,
                    rules,
                    overlay_registry,
                    frame_effects,
                )
            }
            // VERA-only opcode 0x31: keep the record decodable for old
            // recordings, but never release the tank here. Native
            // `BuildingClass::EmptyBunker @ 0x004595C0` has one caller, the
            // linked Unit's `Mission_Unload @ 0x0073D66D`, whose DEPLOY
            // receiver (`Event9` `0x004C76BC..0x004C7812`) owns the radio
            // Break, null destination/target, Unload queue and the actor's
            // alive/limbo admission. The release then happens in that Unit's
            // Logic update, not during command execution (#3675).
            Command::EjectBunker { bunker_id } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *bunker_id,
                    CommandCapability::Tactical,
                ) {
                    return Err(CommandRefusal::Other);
                }
                let Some(unit_id) = self
                    .substrate
                    .entities
                    .get(*bunker_id)
                    .and_then(|b| b.bunker.occupant())
                else {
                    return Err(CommandRefusal::Other);
                };
                CommandRefusal::Other.unless(crate::sim::deploy::issue_order(
                    self,
                    unit_id,
                    rules,
                    frame_effects,
                ))
            }
            _ => unreachable!("dispatched by apply_command_with_overlays"),
        }
    }

    /// Postlude of [`Self::apply_command_with_overlays`]: cancels arrival/pace
    /// state and joins or prepares A* corridor path batches after an admitted
    /// command succeeds.
    fn finish_path_batch_for_command(
        &mut self,
        cmd: &Command,
        ctx: &CommandExecContext<'_>,
        together: Option<crate::sim::command::MoveTogetherRecord>,
        ordinary_actor: Option<u64>,
        rules: &RuleSet,
    ) {
        if let Some(actor) = ordinary_actor
            && let Some(batch) = self.path_batch.as_mut()
        {
            let last = batch.cancel_arrival(actor);
            batch.cancel_pace(actor);
            if let Some(order) = together
                && !ctx.house_order
                && let Some((unit, core)) = self.substrate.entities.get_with_core(actor)
                && core.status().is_live_on_map(core.is_alive())
            {
                batch.join_move(
                    unit,
                    order,
                    self.session.binary_frame(),
                    &self.interner,
                    rules,
                );
            }
            if rules.general.astar_corridor
                && !ctx.planned
                && !ctx.house_order
                && matches!(
                    cmd,
                    Command::Move { .. }
                        | Command::MegaMission {
                            mission: MissionType::Move,
                            target: None,
                            destination: Some(combat::TargetKind::Cell(..)),
                            ..
                        }
                )
                && let Some(unit) = self.substrate.entities.get_if_object_alive(actor)
            {
                batch.prepare_move(
                    &self.substrate.entities,
                    unit,
                    last,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    &self.interner,
                    rules,
                );
            }
        }
    }

    /// A superweapon command for `owner`. A refusal is `Prerequisite` when
    /// the house holds no granted Super of the command's type, `NotReady`
    /// when that Super is not charged, `Other` otherwise (VERA-only reasons,
    /// read after the refusal changed nothing of the Super).
    fn apply_superweapon_command_for_house(
        &mut self,
        owner: InternedId,
        command: &Command,
        preferred_building: Option<u64>,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), CommandRefusal> {
        let sw_type = match command {
            Command::LaunchSuperWeapon { sw_type_id, .. } => Some(*sw_type_id),
            Command::CompletePaidSuperWeapon { selection, .. } => Some(selection.destination),
            Command::BeginPaidSuperWeapon { selection, .. } => Some(selection.source),
            _ => None,
        };
        let applied = match command {
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx,
                target_ry,
            } => {
                // The SPECIAL_PLACE event (`EventClass::Execute 0x004C78D6`) or
                // VERA's targeted per-building launch (`SuperBuildingPlaceRecord`).
                self.place_super_weapon(
                    rules,
                    owner,
                    *sw_type_id,
                    preferred_building,
                    (*target_rx, *target_ry),
                    overlay_registry,
                    frame_effects,
                )
            }
            Command::CompletePaidSuperWeapon {
                selection,
                target_rx,
                target_ry,
            } => self.fire_super_weapon_selected(
                rules,
                owner,
                selection.destination,
                None,
                (*target_rx, *target_ry),
                overlay_registry,
                frame_effects,
                crate::sim::superweapon::SuperWeaponTargetSource::Manual,
                Some(*selection),
            ),
            Command::CancelPaidSuperWeapon { selection } => {
                Self::cancel_paid_super_weapon_selection(
                    &mut self.substrate,
                    &mut self.sound_events,
                    &mut self.super_weapons,
                    rules,
                    owner,
                    *selection,
                )
            }
            Command::BeginPaidSuperWeapon {
                selection,
                target_rx,
                target_ry,
            } => self.fire_super_weapon_selected(
                rules,
                owner,
                selection.source,
                None,
                (*target_rx, *target_ry),
                overlay_registry,
                frame_effects,
                crate::sim::superweapon::SuperWeaponTargetSource::Manual,
                Some(*selection),
            ),
            _ => false,
        };
        if applied {
            return Ok(());
        }
        let instance = sw_type.and_then(|sw_type| {
            self.super_weapons
                .get(&owner)
                .and_then(|supers| supers.get(&sw_type))
        });
        Err(match instance {
            Some(instance) if !instance.is_active() => CommandRefusal::Prerequisite,
            None if sw_type.is_some() => CommandRefusal::Prerequisite,
            Some(instance) if !instance.is_ready() => CommandRefusal::NotReady,
            _ => CommandRefusal::Other,
        })
    }
}

/// The rally click's event 0x1E for each selected factory:
/// `BuildingClass::SetRallyPoint @ 0x00443860` queues it and
/// [`execute_archive_event`] runs it, so the factory archives the
/// cell (its only store). Input uses [`Simulation::takes_rally_point`] before
/// issuing it. The accepted event does not repeat ownership/admission:
/// native4C6DAA..4C6DDE tests only the resolved actor's Alive byte. A
/// capture between enqueue and dispatch must retain an accepted event,
/// even if a full OutList refuses the new owner's replacement rally.
///
/// The input owner `factory_rally_cell_input` has already run native
/// Map56DC20's nearby-passable search separately for each producer. This
/// synchronized event stores that prepared target without searching again.
/// `refuse_selling` is
/// [`RuleSet::refuses_selling_archive`](crate::rules::ruleset::RuleSet::refuses_selling_archive).
fn set_rally_point_for_producers(
    entities: &mut EntityStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut PlanningState,
    producer_ids: &[u64],
    rx: u16,
    ry: u16,
    refuse_selling: bool,
) -> bool {
    for &stable_id in producer_ids {
        execute_archive_event(
            entities,
            terrain_objects,
            session,
            houses,
            terrain,
            planning,
            stable_id,
            Some(crate::sim::combat::TargetKind::Cell(rx, ry)),
            refuse_selling,
        );
    }
    // `EVA_NewRallyPointEstablished` is not a sim fact: `BuildingClass::
    // SetRallyPoint 0x00443A69` speaks inside the click handler, after the
    // rally EventClass is pushed and before it executes — the app owns it.
    true
}

/// The DETONATE arm of `EventClass::Execute @ 0x004C6CB0`
/// (`0x004C7823..0x004C7850`) up to its Detonate: the event's object as a
/// Techno (`TargetClass::As_Techno`) drops its planning tokens
/// (`TechnoClass::ClearPlanningTokens`, [`planning_detach_actor`]). Answers
/// whether it carries a bomb, which the executor then sets off
/// ([`Simulation::bomb_detonate`]). The event's house and the carrier's owner
/// are not asked here; online, the VERA network gate
/// (`network_command_actor_foreign`) has already refused another House's
/// bomb.
fn prepare_detonate_event(
    entities: &EntityStore,
    bombs: &crate::sim::bomb::BombList,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &mut PlanningState,
    carrier: u64,
) -> bool {
    // Every entity in the store is a Techno; a half-dead pending-delete
    // carrier already lost its native pointer at UnInit.
    if !entities.is_object_alive(carrier) {
        return false;
    }
    let armed = bombs.has_bomb(carrier);
    planning_detach_actor(entities, session, houses, planning, carrier);
    armed
}

/// `EventClass::Execute @ 0x004C6DAA`'s event 0x1E (ARCHIVE) for
/// `entity_id`: its planning tokens are cleared (`0x006386E0`, event
/// NULL), a dead object (`+0x90`) is skipped, and otherwise
/// `Set_ArchiveTarget @ 0x0070C610` stores `target` as the event resolves
/// it ([`resolve_event_token`]): null for an object no longer
/// present, while a Cell always resolves. Returns whether it archived.
/// `refuse_selling` is
/// [`RuleSet::refuses_selling_archive`](crate::rules::ruleset::RuleSet::refuses_selling_archive):
/// Ares plays or VERA's Fix Original Gameplay Bugs is on.
fn execute_archive_event(
    entities: &mut EntityStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut PlanningState,
    entity_id: u64,
    target: Option<crate::sim::combat::TargetKind>,
    refuse_selling: bool,
) -> bool {
    planning_detach_actor(&*entities, session, houses, planning, entity_id);
    // The target resolves only for a live object (`0x004C6DCD` precedes
    // `0x006E6E20`), so a dead one stamps no fallback Cell.
    if !entities.is_object_alive(entity_id) {
        return false;
    }
    let target = resolve_event_token(&*entities, terrain_objects, terrain, target);
    if let Some((object, mission)) = entities.get_mut_with_mission(entity_id) {
        // Ares 3.0 Networking_RespondToEvent_Selling (1005CE40, hook
        // 0x4C6DDB): an object on Selling (0x13) that has no archive
        // yet keeps none. Fix Original Gameplay Bugs plays the same.
        if refuse_selling
            && mission.current().known() == Some(crate::sim::mission::MissionType::Selling)
            && object.archive_target().is_none()
        {
            return true;
        }
        object.set_archive_target(target);
    }
    true
}

impl Simulation {
    /// The acting object's half of the native order-admission gate.
    ///
    /// Before the synchronized order path touches anything it requires the
    /// acting object to be present, natively alive, above zero strength and out
    /// of limbo. Any failure abandons the **whole** order, so the object keeps
    /// the mission, target and destination it already had rather than being
    /// retasked. `in_limbo` is a genuinely independent byte here — an object
    /// riding inside a transport, sitting in a tank bunker or garrisoning a
    /// building is alive and at full strength but still refuses orders.
    ///
    /// Note the strength test is `> 0` for the actor and merely `!= 0` for a
    /// target/destination token (see [`Simulation::order_object_token_admits`]);
    /// the two collapse to the same predicate on VERA's unsigned HP but the
    /// asymmetry is preserved so a future signed-HP change keeps the native
    /// meaning.
    ///
    /// Residuals on this gate, recorded not fixed:
    ///
    /// * Event9 DEPLOY orders (`deploy::issue_order`,
    ///   `0x004C76BC..0x004C7812`) carry their own alive/limbo/tether gate
    ///   rather than this one. `Command::EjectBunker` shares that route
    ///   (#3675): the bunker-eject residual about an ungated command-time
    ///   release is gone with it.
    /// * Aircraft reservation teardown remains a legacy command policy.
    /// * For any actor, a queued mission other than Attack resets the slave
    ///   manager through `reset_slave_manager`. Stop does so only for vehicles.
    /// * Deploy bypasses both that reset and the queued mission's team removal.
    ///   Unload also skips team removal, including the dormant aircraft path.
    #[cfg(any(test, feature = "test-support"))]
    pub fn order_actor_admits(&self, stable_id: u64) -> bool {
        order_actor_admits(&self.substrate.entities, stable_id)
    }
}

/// The acting object's half of the native order-admission gate.
///
/// Before the synchronized order path touches anything it requires the
/// acting object to be present, natively alive, above zero strength and out
/// of limbo. Any failure abandons the **whole** order, so the object keeps
/// the mission, target and destination it already had rather than being
/// retasked. `in_limbo` is a genuinely independent byte here — an object
/// riding inside a transport, sitting in a tank bunker or garrisoning a
/// building is alive and at full strength but still refuses orders.
///
/// Note the strength test is `> 0` for the actor and merely `!= 0` for a
/// target/destination token (see [`Simulation::order_object_token_admits`]);
/// the two collapse to the same predicate on VERA's unsigned HP but the
/// asymmetry is preserved so a future signed-HP change keeps the native
/// meaning.
///
/// Residuals on this gate, recorded not fixed:
///
/// * Event9 DEPLOY orders (`deploy::issue_order`,
///   `0x004C76BC..0x004C7812`) carry their own alive/limbo/tether gate
///   rather than this one. `Command::EjectBunker` shares that route
///   (#3675): the bunker-eject residual about an ungated command-time
///   release is gone with it.
/// * Aircraft reservation teardown remains a legacy command policy.
/// * For any actor, a queued mission other than Attack resets the slave
///   manager through `reset_slave_manager`. Stop does so only for vehicles.
/// * Deploy bypasses both that reset and the queued mission's team removal.
///   Unload also skips team removal, including the dormant aircraft path.
pub(crate) fn order_actor_admits(entities: &EntityStore, stable_id: u64) -> bool {
    entities.core_of(stable_id).is_some_and(|core| {
        let status = core.status();
        status.is_object_alive() && core.health().current() > 0 && !status.in_limbo()
    })
}

/// The Target/Destination half of the native order-admission gate.
///
/// When the order names an object, that object is subjected to the same
/// three tests as the actor, and a failure abandons the whole order. This
/// is what keeps an attacker on its previous order when the unit it was
/// clicked onto dies in the same tick, instead of retasking it onto a
/// corpse that is still resolvable in the store.
/// `EventClass::Execute @ 0x004C6CB0`'s MEGAMISSION token tests of `+0x90`, `+0x6C` != 0
/// and `+0x81` (target `0x004C7225..0x004C725D`, destination `0x004C7263..0x004C7299`).
pub(crate) fn order_object_token_admits(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    stable_id: u64,
) -> bool {
    if let Some(core) = entities.core_of(stable_id) {
        let status = core.status();
        status.is_object_alive() && core.health().current() != 0 && !status.in_limbo()
    } else {
        // Event4C7225..725D reads Object lifetime/Health, not Techno RTTI.
        terrain_objects
            .objects()
            .get(&stable_id)
            .is_some_and(|target| target.is_live() && target.health() != 0)
    }
}

/// Whether a re-issued Enter order onto `destination_id` is the native
/// duplicate-Enter no-op: the receiver's committed mission is already
/// `Enter`, the destination is a Building, and the receiver is already
/// radio-linked to that same building. The synchronized order path returns
/// without touching a single field in that case — no radio break, no queued
/// mission, no re-path — so a player who re-clicks a garrison, service
/// depot, Grinder or bunker while the unit is already at the door does not
/// see it stall and re-approach.
///
/// Structures never take this branch (it is gated on the Foot bit), and the
/// link tested is contact slot 0, the same slot the original reads.
/// `EventClass::Execute @ 0x004C6CB0`, MEGAMISSION `0x004C729F..0x004C72E2`: an Enter event,
/// `+0xAC` Enter, the Foot bit, then the destination token converted
/// (`0x004C72BF`, which stamps the fallback CellClass for a Cell off the
/// map), a Building, and contact slot 0 (`+0xE4`, `0x0065AD30`).
pub(crate) fn duplicate_enter_is_noop(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    receiver_id: u64,
    destination: Option<combat::TargetKind>,
) -> bool {
    let Some((slot, receiver)) = entities.get_in_hot_slot(receiver_id) else {
        return false;
    };
    if receiver.category().is_structure() {
        return false;
    }
    if entities.mission_at(slot).current()
        != crate::sim::mission::MissionId::from_known(MissionType::Enter)
    {
        return false;
    }
    let Some(combat::TargetKind::Entity(destination_id)) =
        resolve_event_token(entities, terrain_objects, terrain, destination)
    else {
        return false;
    };
    let destination_is_building = entities
        .get(destination_id)
        .is_some_and(|d| d.category().is_structure());
    if !destination_is_building {
        return false;
    }
    receiver.seldom.radio_contacts.slot(0) == Some(destination_id)
}

/// TargetClass `0x006E6FF0`: the object an event token names, while it
/// is still present. A Cell names none and is not looked up.
pub(crate) fn event_token_object(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    token: Option<combat::TargetKind>,
) -> Option<u64> {
    let combat::TargetKind::Entity(id) = token? else {
        return None;
    };
    (entities.contains(id) || terrain_objects.objects().contains_key(&id)).then_some(id)
}

/// TargetClass `0x006E6E20`: what an event token resolves to. An object
/// no longer present resolves to NULL. A Cell always resolves, through
/// `MapClass::Get_CellClass` (`0x006E6F05`), which stamps the shared
/// fallback CellClass with a cell off the map: a Cell TarCom then reads
/// that CellClass as it stands ([`combat::TargetKind::cell_identity`]).
pub(crate) fn resolve_event_token(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    token: Option<combat::TargetKind>,
) -> Option<combat::TargetKind> {
    match token? {
        combat::TargetKind::Entity(_) => {
            event_token_object(entities, terrain_objects, token).map(combat::TargetKind::Entity)
        }
        combat::TargetKind::Cell(x, y) => {
            crate::sim::cell_rect::get_cellclass_fallback(terrain, i32::from(x), i32::from(y));
            token
        }
    }
}

impl Simulation {
    /// The MEGAMISSION event's flash (`0x004C7385..0x004C739F`): vt+0x148
    /// Flash(7) ([`Self::flash_object`]) on one object when the current
    /// player (A83D4C) is allied with the ordering object
    /// (`HouseClass::IsAlliedWith(ObjectClass*) @ 0x004F9A90`: its owner, or
    /// a bit of the player's ally mask). `0x004C7225..0x004C727E` picks that
    /// object: As_Object of a present destination token, else of the target
    /// token, so a Cell destination flashes nothing. It runs after the
    /// actor/token refusals and the repeated-Enter exit, before the setters.
    fn flash_order_object(
        interner: &StringInterner,
        session: &ScenarioSession,
        fog: &FogState,
        house_alliances: &HouseAlliances,
        substrate: &mut ObjectSubstrate,
        actor_id: u64,
        target: Option<combat::TargetKind>,
        destination: Option<combat::TargetKind>,
    ) {
        let Some(combat::TargetKind::Entity(flashed)) = destination.or(target) else {
            return;
        };
        let Some(player) = session.current_house() else {
            return;
        };
        if substrate
            .entities
            .get_if_object_alive(actor_id)
            .is_some_and(|actor| {
                combat::combat_weapon::is_ally_by_object(
                    Some(house_alliances),
                    interner,
                    player,
                    actor.owner(),
                )
            })
        {
            Self::flash_object(
                interner,
                session,
                fog,
                house_alliances,
                substrate,
                flashed,
                7,
            );
        }
    }

    /// The MEGAMISSION event's arm (`EventClass::Execute`,
    /// `0x004C71F6..0x004C74BA`) and its one port. Move, Attack (Ctrl and
    /// Cell clicks included), attack-move (mission 29), Area Guard, a vehicle
    /// transport's Unload and Enter, Capture and Sabotage onto their object
    /// and Harvest run here. A tank bunker's Enter uses the same destination
    /// and radio owners.
    /// A garrison's self-click Unload uses this event's self-target codec;
    /// its D key uses the separate DEPLOY event. Direct semantic Unload and
    /// dormant aircraft Unload retain their adapters. In native order:
    ///
    /// 1. The actor gate (`0x004C71F6..0x004C721F`,
    ///    [`order_actor_admits`]), then each object token's (target
    ///    `0x004C7225..0x004C725D`, destination `0x004C7263..0x004C7299`,
    ///    [`Self::order_object_token_admits`]): a dead, zero-strength or
    ///    limboed object abandons the whole order before any write. An
    ///    object no longer present resolves to NULL
    ///    ([`Self::resolve_event_token`]) and the event runs.
    /// 2. A repeated Enter onto the building the actor is already linked to
    ///    returns before any write (`0x004C729F..0x004C72E2`,
    ///    [`Self::duplicate_enter_is_noop`]).
    /// 3. The shared prefix, `Assign_Target_Command`, Queue_Mission and the
    ///    archive, slave-manager and Foot clears
    ///    ([`crate::sim::mission::retask::queue_megamission`]).
    /// 4. Area Guard on a Foot (`0x004C73EF..0x004C7430`): the target setter
    ///    takes NULL, and the target token becomes the destination and the
    ///    ArchiveTarget. The retained post belongs to the AreaGuard
    ///    handler (`0x004D6AA0`), including acquisition and return.
    /// 5. Otherwise the class target setter (vt+0x3C8, `0x004C7467`), the
    ///    class destination setter (vt+0x480 mode 1, `0x004C747C`) and, for
    ///    a non-null target, an open-topped transport's riders
    ///    (`0x004C7482..0x004C749D`). The setters are void, so a class
    ///    refusal still executes the event: BuildingClass::SetTarget
    ///    (`0x00443B90`) drops a target its weapon cannot reach and the
    ///    queued Attack stands, for Mission_Attack's null-target arm to hand
    ///    back to Guard (`techno_ai::building_missions`).
    ///
    /// The tail (`0x004C749D..0x004C74BA`) hands a non-NULL third token to
    /// the NavComAux setter (vt+0x47C), after Set_Destination clears it.
    ///
    /// The arm tests neither the actor's owner (`0x004C71CA` resolves it
    /// independently of the event house) nor friendship nor the actor's
    /// weapon; the input decides those (What_Action). The event has no
    /// queued form: a Shift-click still builds an ordinary MegaMission
    /// (walk_first_path.json `gi_reissue`).
    ///
    /// Before the setters the event flashes one object
    /// ([`Self::flash_order_object`]).
    pub(crate) fn apply_megamission_command(
        &mut self,
        entity_id: u64,
        mission: MissionType,
        target: Option<combat::TargetKind>,
        destination: Option<combat::TargetKind>,
        auxiliary: MegaMissionTarget,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> MegaMissionExecution {
        self.apply_megamission_with_deck(
            entity_id,
            mission,
            target,
            destination,
            auxiliary,
            None,
            rules,
            frame_effects,
        )
    }

    /// Both click generation and command execution check the live support.
    /// A delayed command must never fall back to the surviving bridge.
    pub fn accepts_deck_move(&self, id: u64, cell: (u16, u16), level: i16) -> bool {
        use crate::rules::locomotor_type::LocomotorKind;
        self.map
            .resolved_terrain
            .as_ref()
            .and_then(|t| t.bridge_spans())
            .and_then(|s| s.walkable_deck(cell, level))
            .is_some()
            && self
                .substrate
                .entities
                .get(id)
                .and_then(|e| e.locomotor.as_ref())
                .is_some_and(|l| {
                    matches!(
                        l.active_kind(),
                        LocomotorKind::Drive | LocomotorKind::Walk | LocomotorKind::Mech
                    )
                })
    }

    fn apply_megamission_with_deck(
        &mut self,
        entity_id: u64,
        mission: MissionType,
        target: Option<combat::TargetKind>,
        destination: Option<combat::TargetKind>,
        auxiliary: MegaMissionTarget,
        deck_level: Option<i16>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> MegaMissionExecution {
        use crate::sim::components::NavTargetRef;
        let nav_target = |target| match (target, deck_level) {
            (combat::TargetKind::Cell(rx, ry), Some(level)) => NavTargetRef::Deck { rx, ry, level },
            _ => NavTargetRef::from(target),
        };
        // A capture after issue does not revoke an event. Event4C7353 queues
        // Move and clears Target before the class applies its own refusal.
        // Infantry51AA40 tests human Doing; Unit741970 tests deployment
        // after the same-Nav/force arm. Original non-Deployer GI and delayed
        // deployed MTNK controls in walk_first_path.json retain queued2 even
        // when the void class setter leaves NavCom NULL. Decoded commands
        // must not repeat the input wrapper's separate no-order decision.
        if !order_actor_admits(&self.substrate.entities, entity_id) {
            return MegaMissionExecution::ActorRefused;
        }
        for token in [target, destination] {
            if let Some(id) =
                event_token_object(&self.substrate.entities, &self.terrain_objects, token)
                && !order_object_token_admits(&self.substrate.entities, &self.terrain_objects, id)
            {
                return MegaMissionExecution::TokenRefused;
            }
        }
        if mission == MissionType::Enter
            && duplicate_enter_is_noop(
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                entity_id,
                destination,
            )
        {
            return MegaMissionExecution::RepeatedEnter;
        }
        // In RA2 an Enter order can break the factory contact before
        // the door opens. Keep the normal exit track until the unit is out.
        if mission == MissionType::Enter
            && rules.general.fix_original_bugs
            && rules.ra2()
            && let Some(combat::TargetKind::Entity(id)) = destination
            && self
                .substrate
                .entities
                .get(id)
                .and_then(|b| super::entity_object_type(&self.interner, b, rules))
                .is_some_and(|ty| ty.unit_repair)
            && crate::sim::production::production_spawn::unit_in_contact_war_factory(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                entity_id,
                rules,
            )
        {
            return MegaMissionExecution::TokenRefused;
        }
        // A tanker guarding without a fixed post resumes automatic dispatch.
        // The normal Guard mission releases its previous destination.
        let mission = if mission == MissionType::AreaGuard
            && target.is_none()
            && destination.is_none()
            && self.fuel_player_order(entity_id, super::fuel::DispatchOrder::Auto, rules)
        {
            MissionType::Guard
        } else {
            self.fuel_player_order(entity_id, super::fuel::DispatchOrder::Manual, rules);
            mission
        };
        // Assign_Target_Command reads the event tokens only for mission 29.
        // The destination/radio owners handle any existing dock contact.
        queue_megamission(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.object_placement_scope,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut *self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_tunnels,
            &mut self.trigger_runtime,
            entity_id,
            mission,
            target,
            destination,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        Self::flash_order_object(
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.substrate,
            entity_id,
            target,
            destination,
        );
        // Each setter takes what its token resolves to, converted just before
        // it: a Cell's lookup can restamp the fallback CellClass.
        let foot = self
            .substrate
            .entities
            .get(entity_id)
            .is_some_and(|actor| !actor.category().is_structure());
        if mission == MissionType::AreaGuard && foot {
            // A refused setter is logged, as the ordinary arm below does
            // (a mod type built without a locomotor has no coordinate).
            if let Err(cause) =
                self.assign_target_represented(entity_id, None, rules, frame_effects)
            {
                log::warn!("Area Guard order target for {entity_id} refused: {cause}");
            }
            // The target token, converted at `0x004C7418` for the
            // destination and again at `0x004C7428` for the archive.
            let post = resolve_event_token(
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                target,
            );
            if let Err(cause) = self.assign_destination_represented(
                entity_id,
                post.map(Into::into),
                rules,
                frame_effects,
            ) {
                log::warn!("Area Guard order destination for {entity_id} refused: {cause}");
            }
            // The archive write follows the virtual destination call even
            // when that class setter refuses its request.
            let archive = resolve_event_token(
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                target,
            );
            // The order's actor was admitted above; the setters do not remove
            // it from the store, but a peer's record must not stop the game
            // if one ever did.
            if let Some(actor) = self.substrate.entities.get_mut_if_object_alive(entity_id) {
                actor.set_archive_target(archive);
            }
            return MegaMissionExecution::Executed;
        }
        // Phobos' 0x004C7462 hook: a Unit type with KeepTargetOnMove keeps
        // the TarCom it already has when this ordinary Move carries no target
        // object and the target is still in reach. It writes the destination
        // itself and skips the SetTarget(NULL)/open-topped tail below. Every
        // other Unit MegaMission that reaches this common path clears the
        // latch before the setters; AreaGuard returned above.
        let unit = self
            .substrate
            .entities
            .category_of(entity_id)
            .is_some_and(|c| c.is_unit());
        let keep_target = mission == MissionType::Move
            && target.is_none()
            && unit
            && super::keep_target_on_move::keep_target_on_move_keeps_move_target(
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
                entity_id,
                rules,
            );
        if keep_target {
            let destination = resolve_event_token(
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                destination,
            );
            if let Err(cause) = self.assign_destination_represented(
                entity_id,
                destination.map(nav_target),
                rules,
                frame_effects,
            ) {
                log::warn!("KeepTargetOnMove destination {entity_id}: {cause}");
            }
            if let Some(actor) = self.substrate.entities.get_mut_if_object_alive(entity_id) {
                actor.keep_target_on_move = true;
            }
            return MegaMissionExecution::Executed;
        }
        if unit && let Some(actor) = self.substrate.entities.get_mut_if_object_alive(entity_id) {
            actor.keep_target_on_move = false;
        }
        // `0x004C745B`, then the target setter.
        let target = resolve_event_token(
            &self.substrate.entities,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            target,
        );
        // Its changed-null path6FCF5B also resets retained burst state;
        // dropping Target alone cannot.
        let _ = self.assign_target_represented(entity_id, target, rules, frame_effects);
        // `0x004C7474`, then the destination setter: Unit741970,
        // Infantry51AA40, Aircraft41AA80 or Building455D50, whatever the
        // locomotor. Each owns its same-NavCom return, preprocessing and
        // queue clearing. Native: track_destination.json Unit rows, replayed
        // by command_move_destinations_match_native_unit_setter; original
        // delayed 6E0 MTNK: walk_first_path.json.
        let destination = resolve_event_token(
            &self.substrate.entities,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            destination,
        );
        if let Err(cause) = self.assign_destination_represented(
            entity_id,
            destination.map(nav_target),
            rules,
            frame_effects,
        ) {
            log::warn!("MegaMission destination {entity_id}: {cause}");
        }
        if let Some(target) = target {
            open_topped_passengers_take_target(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                &self.houses,
                &self.map,
                entity_id,
                Some(target),
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        if foot && auxiliary != MegaMissionTarget::Null {
            let auxiliary = match auxiliary {
                MegaMissionTarget::Null => None,
                MegaMissionTarget::Cell { x, y } => {
                    Some(combat::TargetKind::Cell(x as u16, y as u16))
                }
                MegaMissionTarget::Object { id } => {
                    u64::try_from(id).ok().map(combat::TargetKind::Entity)
                }
            };
            let auxiliary = resolve_event_token(
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                auxiliary,
            );
            if let Some(actor) = self.substrate.entities.get_mut_if_object_alive(entity_id) {
                actor.navigation.set_nav_com_aux(auxiliary.map(Into::into));
            }
        }
        MegaMissionExecution::Executed
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "battle_opening_tests.rs"]
mod battle_opening_tests;

#[cfg(all(test, tests_sim_world_t_z))]
mod tests;

#[cfg(all(test, tests_sim_world_t_z))]
mod yard_redeploy_tests;

/// Phobos's Stop exception (`EventClass_RespondToEvent_Stop`, hook
/// `0x4C75DA`): an aircraft on Sleep, Guard or Enter whose dock (`+0x6CC`)
/// is its first radio contact. Phobos's Airstrike and IsALoaner tests are
/// left out, as those planes never get a dock; leaving out a spawner's
/// aircraft is VERA's own choice.
fn aircraft_holds_its_pad(
    entity: &crate::sim::game_entity::GameEntity,
    mission: crate::sim::mission::MissionCom,
) -> bool {
    use crate::sim::mission::MissionType;
    entity.category().is_aircraft()
        && entity.seldom.spawn_owner_id.owner().is_none()
        && matches!(
            mission.current().known(),
            Some(MissionType::Sleep | MissionType::Guard | MissionType::Enter)
        )
        && entity
            .ammo()
            .and_then(|ammo| ammo.dock())
            .is_some_and(|dock| entity.seldom.radio_contacts.slot(0) == Some(dock))
}
