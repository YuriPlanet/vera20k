//! Pure order queue and command-mapping types for `ExtModules`.

use serde::{Deserialize, Serialize};

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, MegaMissionTarget};
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::MissionType;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::house_record_command;

/// Orders one module may issue per frame (RFC 15.4).
pub const MAX_ORDERS_PER_FRAME: usize = 256;
/// Unit entries one module's orders may carry per frame.
pub const MAX_UNITS_PER_FRAME: usize = 4096;

/// An order waiting for the command step (RFC 6g "Timing").
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PendingOrder {
    /// The house array index.
    pub house: usize,
    /// The frame it was issued in; it executes in the next command step.
    pub frame: u32,
    pub command: OrderCommand,
    pub units: Vec<u64>,
}

/// An order's command with its checked target and value. New variants are
/// appended: the queue travels in saves.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OrderCommand {
    Move(u16, u16),
    MoveToObject(u64),
    Stop,
    Attack(u64),
    AttackMove(u16, u16),
    Guard(Option<u64>),
    DeployMcv,
    UndeployBuilding,
    SetRally(u16, u16),
    /// A TechnoType, by registry ID.
    QueueProduction(u32),
    CancelProductionByType(u32),
    PlaceReadyBuilding(u32, u16, u16),
    SellBuilding,
    ToggleRepair,
    UnloadPassengers,
    CaptureBuilding(u64),
    PlantC4(u64),
    /// A superweapon type, by `[SuperWeaponTypes]` index.
    LaunchSuperWeapon(u32, u16, u16),
    ToggleInfantryDeploy,
    ForceAttackCell(u16, u16),
    SellWallAtCell(u16, u16),
    Scatter,
    TogglePrimaryFactory,
    /// `Guard` with a cell: guard that area.
    GuardArea(u16, u16),
    /// A TechnoType, by registry ID.
    SuspendProduction(u32),
    Enter(u64),
    Harvest(u16, u16),
    /// A factory kind, an index of `FACTORY_KINDS` (2..5).
    TakeProduct(u32),
    /// A Planning Mode waypoint (`PlanWaypoint`): the command the waypoint
    /// gives, its target the waypoint.
    PlanWaypoint(WaypointCommand),
    /// A Planning Mode click on the waypoint at a cell (`PlanConnect`).
    PlanConnectCell(u16, u16),
    /// A Planning Mode click on the waypoint on an object (`PlanConnect`).
    PlanConnectObject(u64),
    /// Leaving Planning Mode (`PlanCommit`).
    PlanCommit,
}

/// The command a Planning Mode waypoint gives (`OrderCommand::PlanWaypoint`).
/// Kept flat and non-recursive so saved order queues cannot nest arbitrarily
/// deep and can only carry commands valid at a waypoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WaypointCommand {
    Move(u16, u16),
    MoveToObject(u64),
    Attack(u64),
    AttackMove(u16, u16),
    GuardObject(u64),
    GuardArea(u16, u16),
    CaptureBuilding(u64),
    PlantC4(u64),
    ForceAttackCell(u16, u16),
    Enter(u64),
    Harvest(u16, u16),
}

impl WaypointCommand {
    pub const fn into_order_command(self) -> OrderCommand {
        match self {
            Self::Move(x, y) => OrderCommand::Move(x, y),
            Self::MoveToObject(id) => OrderCommand::MoveToObject(id),
            Self::Attack(id) => OrderCommand::Attack(id),
            Self::AttackMove(x, y) => OrderCommand::AttackMove(x, y),
            Self::GuardObject(id) => OrderCommand::Guard(Some(id)),
            Self::GuardArea(x, y) => OrderCommand::GuardArea(x, y),
            Self::CaptureBuilding(id) => OrderCommand::CaptureBuilding(id),
            Self::PlantC4(id) => OrderCommand::PlantC4(id),
            Self::ForceAttackCell(x, y) => OrderCommand::ForceAttackCell(x, y),
            Self::Enter(id) => OrderCommand::Enter(id),
            Self::Harvest(x, y) => OrderCommand::Harvest(x, y),
        }
    }

    pub const fn from_order_command(command: &OrderCommand) -> Option<Self> {
        Some(match *command {
            OrderCommand::Move(x, y) => Self::Move(x, y),
            OrderCommand::MoveToObject(id) => Self::MoveToObject(id),
            OrderCommand::Attack(id) => Self::Attack(id),
            OrderCommand::AttackMove(x, y) => Self::AttackMove(x, y),
            OrderCommand::Guard(Some(id)) => Self::GuardObject(id),
            OrderCommand::GuardArea(x, y) => Self::GuardArea(x, y),
            OrderCommand::CaptureBuilding(id) => Self::CaptureBuilding(id),
            OrderCommand::PlantC4(id) => Self::PlantC4(id),
            OrderCommand::ForceAttackCell(x, y) => Self::ForceAttackCell(x, y),
            OrderCommand::Enter(id) => Self::Enter(id),
            OrderCommand::Harvest(x, y) => Self::Harvest(x, y),
            _ => return None,
        })
    }
}

/// One command as module events describe it (appendix 4.3 `Commanded` and
/// `OrderRefused`, 4.5 `CommandAllowed`): its appendix 8.3 number, its
/// actors (none for a house-wide command), the target object and cell,
/// and for a house-wide command the type it names (−1 for none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRequest {
    pub number: i32,
    pub actors: Vec<u64>,
    pub other: u64,
    pub cell: Option<(u16, u16)>,
    pub id: i32,
}

/// The request of a command the receiver executes; `None` for one without
/// an 8.3 number. A player's production, placement and superweapon records
/// read as the semantic commands they stand for
/// (`Simulation::house_record_command`).
pub fn command_request(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    command: &Command,
) -> Option<CommandRequest> {
    let request = |number, actor, other, cell| {
        Some(CommandRequest {
            number,
            actors: vec![actor],
            other,
            cell,
            id: -1,
        })
    };
    let house = |number, cell, id| {
        Some(CommandRequest {
            number,
            actors: Vec::new(),
            other: 0,
            cell,
            id,
        })
    };
    // A MegaMission token: an object goes to `other`, a cell to `cell`.
    let token = |kind: &Option<TargetKind>| match *kind {
        Some(TargetKind::Entity(id)) => (id, None),
        Some(TargetKind::Cell(x, y)) => (0, Some((x, y))),
        None => (0, None),
    };
    let techno = |type_id: InternedId| {
        rules
            .type_handle(interner.resolve(type_id))
            .and_then(|handle| i32::try_from(handle.0).ok())
            .unwrap_or(-1)
    };
    match *command {
        Command::Move {
            entity_id,
            target_rx,
            target_ry,
        }
        | Command::MoveToDeck {
            entity_id,
            target_rx,
            target_ry,
            ..
        } => request(0, entity_id, 0, Some((target_rx, target_ry))),
        Command::MoveToObject {
            entity_id,
            target_id,
        } => request(1, entity_id, target_id, None),
        Command::Stop { entity_id } => request(2, entity_id, 0, None),
        Command::Attack {
            attacker_id,
            target_id,
        } => request(3, attacker_id, target_id, None),
        Command::AttackMove {
            entity_id,
            ref target,
            ref destination,
        } => {
            // The object attacked, else the destination's object; the
            // destination's cell, else the attacked cell.
            let (target_object, target_cell) = token(target);
            let (destination_object, destination_cell) = token(destination);
            let other = if target_object != 0 {
                target_object
            } else {
                destination_object
            };
            request(4, entity_id, other, destination_cell.or(target_cell))
        }
        Command::Guard {
            entity_id,
            ref target,
        } => {
            let (other, cell) = token(target);
            request(5, entity_id, other, cell)
        }
        Command::DeployMcv { entity_id } => request(6, entity_id, 0, None),
        Command::UndeployBuilding { entity_id } => request(7, entity_id, 0, None),
        Command::SetRally {
            rx,
            ry,
            ref producer_ids,
        } => Some(CommandRequest {
            number: 8,
            actors: producer_ids.clone(),
            other: 0,
            cell: Some((rx, ry)),
            id: -1,
        }),
        Command::CameoAtFactory {
            type_id,
            category,
            event,
            ..
        } => {
            use crate::sim::command::ProductionEvent;
            let number = match event {
                ProductionEvent::Produce => 9,
                ProductionEvent::Suspend => return house(10, None, -1),
                ProductionEvent::Abandon | ProductionEvent::AbandonAll => 11,
            };
            let handle =
                interner.type_handle_in_category(type_id, category.object_category(), rules)?;
            house(number, None, i32::try_from(handle.0).ok()?)
        }
        Command::QueueProduction { type_id }
        | Command::QueueProductionAtFactory { type_id, .. } => house(9, None, techno(type_id)),
        Command::SuspendProduction { .. } | Command::SuspendProductionAtFactory { .. } => {
            house(10, None, -1)
        }
        Command::CancelProductionByType { type_id, .. }
        | Command::CancelProductionAtFactory { type_id, .. } => house(11, None, techno(type_id)),
        Command::PlaceReadyBuilding { type_id, rx, ry } => {
            let handle = interner.type_handle_in_category(
                type_id,
                crate::rules::object_type::ObjectCategory::Building,
                rules,
            );
            let id = handle.and_then(|h| i32::try_from(h.0).ok()).unwrap_or(-1);
            house(12, Some((rx, ry)), id)
        }
        Command::SellBuilding { entity_id } => request(13, entity_id, 0, None),
        Command::ToggleRepair { entity_id } => request(14, entity_id, 0, None),
        Command::EjectBunker { bunker_id } => request(15, bunker_id, 0, None),
        Command::UnloadPassengers { transport_id } => request(16, transport_id, 0, None),
        Command::CaptureBuilding {
            engineer_id,
            target_building_id,
        } => request(17, engineer_id, target_building_id, None),
        Command::PlantC4 {
            attacker_id,
            target_building_id,
        } => request(18, attacker_id, target_building_id, None),
        Command::LaunchSuperWeapon {
            sw_type_id,
            target_rx,
            target_ry,
        } => {
            let id = rules
                .super_weapon_index(interner.resolve(sw_type_id))
                .and_then(|index| i32::try_from(index).ok())
                .unwrap_or(-1);
            house(19, Some((target_rx, target_ry)), id)
        }
        Command::ToggleInfantryDeploy { entity_id } => request(20, entity_id, 0, None),
        Command::ForceAttackCell {
            attacker_id,
            target_rx,
            target_ry,
        } => request(21, attacker_id, 0, Some((target_rx, target_ry))),
        Command::SellWallAtCell { x, y } => {
            let cell = u16::try_from(x).ok().zip(u16::try_from(y).ok());
            house(22, cell, -1)
        }
        Command::Scatter { entity_id } => request(23, entity_id, 0, None),
        Command::TogglePrimaryFactory { entity_id } => request(24, entity_id, 0, None),
        // The Enter click (`Command::clicked_mission`): a transport, bunker,
        // depot, refinery or Grinder as the destination.
        Command::MegaMission {
            entity_id,
            mission: MissionType::Enter | MissionType::Eaten,
            ref destination,
            ..
        } => {
            let (other, cell) = token(destination);
            request(25, entity_id, other, cell)
        }
        // Capture / Sabotage clicks (including dispatched planned legs).
        Command::MegaMission {
            entity_id,
            mission: MissionType::Capture,
            ref destination,
            ..
        } => {
            let (other, cell) = token(destination);
            request(17, entity_id, other, cell)
        }
        Command::MegaMission {
            entity_id,
            mission: MissionType::Sabotage,
            ref destination,
            ..
        } => {
            let (other, cell) = token(destination);
            request(18, entity_id, other, cell)
        }
        // The harvest click: the cell as the destination.
        Command::MegaMission {
            entity_id,
            mission: MissionType::Harvest,
            ref destination,
            ..
        } => {
            let (other, cell) = token(destination);
            request(26, entity_id, other, cell)
        }
        Command::PlaceProducedMobile { .. } => house(27, None, -1),
        // Planning Mode's append, connect and commit; a path's own
        // dispatches and node deletes have no number.
        Command::PlanningRecord { ref record } => {
            let (number, actor, target) = crate::sim::world::planning_record_request(record)?;
            let (other, cell) = match target {
                MegaMissionTarget::Object { id } => (u64::try_from(id).ok()?, None),
                // The cell words go bit for bit, as the MEGAMISSION arm's.
                MegaMissionTarget::Cell { x, y } => (0, Some((x as u16, y as u16))),
                MegaMissionTarget::Null => (0, None),
            };
            match actor {
                Some(actor) => request(number, actor, other, cell),
                None => house(number, cell, -1),
            }
        }
        Command::SynchronizedRecord { ref record } => {
            let command = house_record_command(
                playfield_bounds,
                playfield_size_height,
                interner,
                session,
                houses,
                terrain,
                record,
                rules,
            )?;
            command_request(
                playfield_bounds,
                playfield_size_height,
                interner,
                session,
                houses,
                terrain,
                rules,
                &command,
            )
        }
        _ => None,
    }
}

/// The `Commanded` serials of one frame (appendix 4.3 `value2`): the frame
/// in the high bits, then a count of command groups. A group is one module
/// order ([`ExtModules::begin_command_group`](super::ExtModules::begin_command_group)),
/// or the consecutive commands of one house with the same number and target,
/// as a player's click sends them. Not saved: it starts again each frame.
#[derive(Default)]
pub(crate) struct CommandSerial {
    frame: u32,
    groups: u32,
    last: Option<(InternedId, i32, u64, Option<(u16, u16)>)>,
}

impl CommandSerial {
    pub(super) fn begin_group(&mut self) {
        self.last = None;
    }

    pub(crate) fn serial(
        &mut self,
        frame: u32,
        key: (InternedId, i32, u64, Option<(u16, u16)>),
    ) -> i64 {
        if self.frame != frame {
            *self = Self {
                frame,
                ..Self::default()
            };
        }
        if self.last != Some(key) {
            self.groups = self.groups.wrapping_add(1);
            self.last = Some(key);
        }
        (i64::from(frame) << 24) | i64::from(self.groups & 0x00FF_FFFF)
    }
}
