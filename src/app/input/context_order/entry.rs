//! Garrison, transport entry and capture actions: which infantry enter or capture
//! the hovered object and the orders they receive.

use super::{
    AttackAction, LeftRelease, ObjectKeyAction, OrderModifier, attack_action_with, cursor_owner,
    left_release, object_key_action_with,
};
use crate::app::input::entity_pick::HoverTargetKindWithId;
use crate::app::types::HoverTargetKind;
use crate::map::entities::EntityCategory;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::world::ControlProjection;

/// Infantry's garrison arm (`0x0051E668..0x0051E6B1`): `actor_id` may
/// occupy the `CanBeOccupied=` building `building_id`
/// ([`crate::sim::passenger::can_enter_transport`]). It ignores Foot's
/// answer, save Shift's ToggleSelect, which returns first (`0x0051E453`),
/// and only Ctrl without Shift refuses it (`0x0051E3B0..0x0051E42A`): Alt
/// and Ctrl+Shift+Alt garrison, Ctrl and Ctrl+Alt do not. Cursor and click
/// ask it alike.
pub(in crate::app::input) fn infantry_garrisons(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    building_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
) -> bool {
    infantry_garrisons_with(
        sim,
        &sim.control_projection(),
        rules,
        actor_id,
        building_id,
        modifier,
        force_move_key,
    )
}

pub(super) fn infantry_garrisons_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    building_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
) -> bool {
    !matches!(
        modifier,
        OrderModifier::ForceFire | OrderModifier::GuardArea
    ) && sim
        .entities()
        .get(building_id)
        .filter(|target| target.category() == EntityCategory::Structure)
        .and_then(|target| sim.interner().object_type(target.type_ref(), rules))
        .is_some_and(|object| object.can_be_occupied)
        && object_key_action_with(
            sim,
            control,
            rules,
            actor_id,
            building_id,
            Some(building_id),
            modifier,
            force_move_key,
        ) != Some(ObjectKeyAction::ToggleSelect)
        && sim.can_enter_transport(rules, actor_id, building_id)
}

/// The garrison orders of the `selected` objects [`infantry_garrisons`]
/// admits: Infantry What_Action answers action 9, and Foot ClickedAction
/// (`0x004D7716..0x004D773A`) sends Capture8 with NULL Target and the
/// building as Destination. Actual arrival belongs to the existing
/// Capture/PerCell owners, as for computer occupiers (#1400). Passenger
/// carriers take [`entry_orders`].
pub(super) fn garrison_entry_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
    building_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
) -> Vec<Command> {
    let control = sim.control_projection();
    selected
        .iter()
        .copied()
        .filter(|&id| {
            infantry_garrisons_with(
                sim,
                &control,
                rules,
                id,
                building_id,
                modifier,
                force_move_key,
            )
        })
        .map(|engineer_id| Command::CaptureBuilding {
            engineer_id,
            target_building_id: building_id,
        })
        .collect()
}

/// [`Simulation::entry_click_action`] under the base action the key rungs
/// ([`object_key_action`]) and [`attack_action`] give:
/// - Shift's ToggleSelect (8) returns first (`0x0051E453`), and Ctrl+Alt's
///   GuardArea (0x1A) skips every entry row;
/// - Alt answers Move (1) first (`0x007001E9`), in the Ctrl+Shift+Alt chord
///   too, which only the passenger rows take, as they take the Move or
///   NoMove Foot's shroud rung makes of Shift's or Alt's answer in a
///   campaign;
/// - otherwise [`attack_action`], forced under Ctrl: Select (7) takes every
///   row, and Attack (5) none. Every other answer takes only the passenger
///   rows: an armed player's object over another house's object (0,
///   `0x0070056C`) or a selected one. In RA2 mode a Unit's building arm
///   also takes every answer that reaches it, Alt's Move included (game.exe
///   `0x00703E7B`), and answers only Enter. Ctrl leaves the attack rung to the
///   tail for an actor neither armed nor `Infiltrate=`
///   (`0x00700444..0x00700474`), so an Engineer's Ctrl over a carrier still
///   asks it.
///
/// A player's deployed `Deployer=` infantryman (Doing 27..30) answers NoMove
/// (2) for a Move before the rows (`0x0051EB81..0x0051EBD7`).
///
/// RESIDUAL: Ctrl+Alt skips the rows also where its guard rung refuses (an
/// Aircraft, `0x007001B4..0x007001BA`) and Alt's Move answers, or where the
/// campaign shroud rung rewrites it; natively the rows that take Alt's Move
/// take those. Cursor and click skip them alike. Trigger: Ctrl+Alt by an
/// Aircraft over a friendly object it may enter, or over a shrouded carrier
/// in a campaign; rare.
///
/// [`Simulation::entry_click_action`]: crate::sim::world::Simulation::entry_click_action
#[cfg(test)]
pub(super) fn entry_action(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<crate::sim::world::EntryClickAction> {
    entry_action_with(
        sim,
        &sim.control_projection(),
        rules,
        actor_id,
        target_id,
        modifier,
        force_move_key,
        overlay_registry,
    )
}

pub(in crate::app::input) fn hovered_entry_action(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    hover: &HoverTargetKindWithId,
    modifier: OrderModifier,
    force_move_key: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<crate::sim::world::EntryClickAction> {
    use crate::sim::world::EntryClickAction;

    let grind_only = match hover.kind {
        HoverTargetKind::FriendlyStructure | HoverTargetKind::FriendlyUnit => false,
        // The pick classifies for the local player, but each row asks the
        // actor's own House: the passenger rows whether it is allied with
        // the target's (`0x004F9A90` in Infantry `0x0051ED10..0x0051EE36`,
        // Unit `0x0074029F..0x00740378`), CAN_LOAD and the Unit building
        // arm whether the target's is allied with it (`0x0043C2D0` case
        // 0xF). A campaign can hand the player a `PlayerControl=` House
        // allied with one the player is not, so either direction lets the
        // rows decide. TacticalPick classifies for the represented House
        // under control grants; there a delegated actor may still enter its
        // own Grinder (Infantry 0x0051F0AF, Unit 0x00740122), even when that
        // House is hostile to the viewer.
        HoverTargetKind::EnemyStructure | HoverTargetKind::EnemyUnit => {
            let actor = sim.entities().get(actor_id)?.owner();
            let target = sim.entities().get(hover.stable_id)?.owner();
            if hover.kind == HoverTargetKind::EnemyStructure
                && sim.session().has_custom_control_grants()
                && actor == target
            {
                true
            } else {
                let alliances = sim.house_alliances();
                if !alliances.is_allied(sim.interner(), actor, target)
                    && !alliances.is_allied(sim.interner(), target, actor)
                {
                    return None;
                }
                false
            }
        }
        HoverTargetKind::HiddenEnemy => return None,
    };
    let action = entry_action_with(
        sim,
        control,
        rules,
        actor_id,
        hover.stable_id,
        modifier,
        force_move_key,
        overlay_registry,
    )?;
    (!grind_only || action == EntryClickAction::Grind).then_some(action)
}

fn entry_action_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<crate::sim::world::EntryClickAction> {
    use crate::sim::world::EntryBaseAction;
    let ra2_unit_guard_area = modifier == OrderModifier::GuardArea
        && rules.ra2()
        && sim
            .entities()
            .get(actor_id)
            .is_some_and(|actor| actor.category() == EntityCategory::Unit)
        && sim
            .entities()
            .get(target_id)
            .is_some_and(|target| target.category() == EntityCategory::Structure);
    if modifier == OrderModifier::GuardArea && !ra2_unit_guard_area {
        return None;
    }
    let key = object_key_action_with(
        sim,
        control,
        rules,
        actor_id,
        target_id,
        Some(target_id),
        modifier,
        force_move_key,
    );
    let force_fire = modifier == OrderModifier::ForceFire;
    let (base, moves) = match key {
        Some(ObjectKeyAction::ToggleSelect) => return None,
        Some(ObjectKeyAction::GuardArea) => {
            if ra2_unit_guard_area {
                (EntryBaseAction::Attack, false)
            } else {
                return None;
            }
        }
        Some(ObjectKeyAction::Move) => (EntryBaseAction::Other, true),
        Some(ObjectKeyAction::NoMove) => (EntryBaseAction::Other, false),
        None => match attack_action_with(
            sim,
            control,
            rules,
            actor_id,
            &TargetKind::Entity(target_id),
            force_fire,
            overlay_registry,
        ) {
            AttackAction::Select => (EntryBaseAction::Select, false),
            AttackAction::Attack => (EntryBaseAction::Attack, false),
            action => (EntryBaseAction::Other, action == AttackAction::Move),
        },
    };
    let deployed_deployer_moves = moves
        && sim.entities().get(actor_id).is_some_and(|actor| {
            actor.category() == EntityCategory::Infantry
                && control.can_order(actor.owner())
                && actor.infantry_deploy_doing()
                && sim
                    .interner()
                    .object_type(actor.type_ref(), rules)
                    .is_some_and(|object| object.deployer)
        });
    sim.entry_click_action_with_modifiers(
        control,
        actor_id,
        target_id,
        base,
        force_fire,
        deployed_deployer_moves,
        rules,
    )
}

/// The selected objects whose action over an object is Enter, Grind
/// or NoEnter ([`entry_action`]) leave `selected`, each on its own
/// What_Action as `Selection__DispatchMultiUnitOrder`'s object loop
/// (`0x004AE829..0x004AE85A`) asks it. Foot ClickedAction (`0x004D74E0`)
/// sends a controllable (vt+0xA0) one mission Enter (case 3) or Eaten (case
/// 0xB) with NULL Target and the object as Destination; NoEnter has no case
/// and orders nothing. Without Alt the loop runs only when the action of the
/// object that owns the cursor ([`cursor_owner`] of `current_objects`) is an
/// order: one of these, or its [`attack_action`] when the [`left_release`]
/// of that dispatches. For its Select, or a 0 over an object the player may
/// select, BandBox_LeftUp selects the object instead (`0x004AB9B0` ->
/// `0x004ABE18`) and never reaches the dispatcher. A selected carrier that
/// owns the cursor over itself answers NoMove (its rung skips itself at
/// `0x00740312`, and `0x007403EB` turns the 0 into NoMove), so the passengers
/// selected with it still enter. Alt's Move is an order, so the loop always
/// runs, and the objects it leaves take the force-move. None when no
/// selected object takes an entry action.
pub(super) fn entry_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    current_objects: &[u64],
    selected: &mut Vec<u64>,
    hover: &HoverTargetKindWithId,
    modifier: OrderModifier,
    force_move_key: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<Vec<Command>> {
    // Over another House's object each actor's own House decides
    // ([`hovered_entry_action`]).
    if hover.kind == HoverTargetKind::HiddenEnemy {
        return None;
    }
    let control = sim.control_projection();
    let action = |id| {
        hovered_entry_action(
            sim,
            &control,
            rules,
            id,
            hover,
            modifier,
            force_move_key,
            overlay_registry,
        )
    };
    let force_move = modifier == OrderModifier::ForceMove
        || (modifier == OrderModifier::AttackMove && force_move_key);
    if !force_move {
        let owner = cursor_owner(sim, rules, current_objects, hover.stable_id)?;
        let owner_dispatches = action(owner).is_some()
            || if modifier == OrderModifier::GuardArea {
                match object_key_action_with(
                    sim,
                    &control,
                    rules,
                    owner,
                    hover.stable_id,
                    Some(hover.stable_id),
                    modifier,
                    force_move_key,
                ) {
                    Some(
                        ObjectKeyAction::GuardArea
                        | ObjectKeyAction::Move
                        | ObjectKeyAction::NoMove,
                    ) => true,
                    Some(ObjectKeyAction::ToggleSelect) => false,
                    None => {
                        left_release(
                            sim,
                            rules,
                            attack_action_with(
                                sim,
                                &control,
                                rules,
                                owner,
                                &TargetKind::Entity(hover.stable_id),
                                true,
                                overlay_registry,
                            )
                            .into(),
                            Some(hover.stable_id),
                        ) == LeftRelease::Dispatch
                    }
                }
            } else {
                left_release(
                    sim,
                    rules,
                    attack_action_with(
                        sim,
                        &control,
                        rules,
                        owner,
                        &TargetKind::Entity(hover.stable_id),
                        modifier == OrderModifier::ForceFire,
                        overlay_registry,
                    )
                    .into(),
                    Some(hover.stable_id),
                ) == LeftRelease::Dispatch
            };
        if !owner_dispatches {
            return None;
        }
    }
    let mut assigned_stops = Vec::new();
    let mut consumed = false;
    let mut orders = Vec::new();
    selected.retain(|&id| {
        let Some(action) = action(id) else {
            return true;
        };
        consumed = true;
        let mission = match action {
            crate::sim::world::EntryClickAction::FuelDock {
                preferred,
                alternate,
            } => {
                // Don't send two selected trucks to the same patch of ground.
                if sim.local_techno_controllable_with(&control, id, rules)
                    && let Some((target_rx, target_ry)) = std::iter::once(preferred)
                        .chain(alternate)
                        .find(|cell| !assigned_stops.contains(cell))
                {
                    assigned_stops.push((target_rx, target_ry));
                    orders.push(Command::Move {
                        entity_id: id,
                        target_rx,
                        target_ry,
                    });
                }
                return false;
            }
            crate::sim::world::EntryClickAction::Enter => crate::sim::mission::MissionType::Enter,
            crate::sim::world::EntryClickAction::Grind => crate::sim::mission::MissionType::Eaten,
            crate::sim::world::EntryClickAction::NoEnter
            | crate::sim::world::EntryClickAction::Nothing => return false,
            // Aircraft ClickedAction (`0x00417BD0`) case 0x11:
            // Player_Assign_Mission(Move, NULL, unit).
            crate::sim::world::EntryClickAction::Tote => {
                if sim.local_techno_controllable_with(&control, id, rules) {
                    orders.push(Command::MoveToObject {
                        entity_id: id,
                        target_id: hover.stable_id,
                    });
                }
                return false;
            }
        };
        if sim.local_techno_controllable_with(&control, id, rules) {
            orders.push(Command::MegaMission {
                entity_id: id,
                mission,
                target: None,
                destination: Some(TargetKind::Entity(hover.stable_id)),
            });
        }
        false
    });
    consumed.then_some(orders)
}

/// Whether `actor` captures the vehicle `target` under either Ares vehicle
/// capture rules or stock `VehicleThief=yes` rules, shared by cursor and click.
pub(in crate::app::input) fn vehicle_capture_action(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor: u64,
    target: u64,
    modifier: OrderModifier,
    force_move_key: bool,
) -> bool {
    if matches!(
        object_key_action_with(
            sim,
            control,
            rules,
            actor,
            target,
            Some(target),
            modifier,
            force_move_key
        ),
        Some(ObjectKeyAction::ToggleSelect | ObjectKeyAction::GuardArea)
    ) {
        return false;
    }
    if rules.ares() {
        sim.ares_vehicle_capture_action(control, actor, target, rules)
    } else {
        sim.stock_vehicle_thief_action(control, actor, target, rules)
            == Some(crate::sim::world::StockVehicleThiefAction::Capture)
    }
}

/// Whether a stock `VehicleThief=yes` infantryman refuses capture with a plain
/// select action over a train or truce-protected harvester.
pub(in crate::app::input) fn stock_vehicle_thief_selects(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor: u64,
    target: u64,
    modifier: OrderModifier,
    force_move_key: bool,
) -> bool {
    !rules.ares()
        && !matches!(
            object_key_action_with(
                sim,
                control,
                rules,
                actor,
                target,
                Some(target),
                modifier,
                force_move_key
            ),
            Some(ObjectKeyAction::ToggleSelect | ObjectKeyAction::GuardArea)
        )
        && sim.stock_vehicle_thief_action(control, actor, target, rules)
            == Some(crate::sim::world::StockVehicleThiefAction::Select)
}

/// Engineer object actions before event enqueue. No duplicate geometry query.
/// Some(empty) is a consumed no-order hut click; None allows other actions.
pub(super) fn engineer_capture_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &mut Vec<u64>,
    hover: &HoverTargetKindWithId,
) -> Option<Vec<Command>> {
    if !matches!(
        hover.kind,
        HoverTargetKind::FriendlyStructure | HoverTargetKind::EnemyStructure
    ) {
        return None;
    }
    let mut consumed = false;
    let mut orders = Vec::new();
    let control = sim.control_projection();
    selected.retain(|&id| {
        let Some(actor) = sim.entities().get(id) else {
            return true;
        };
        if actor.category() != EntityCategory::Infantry
            || !sim
                .interner()
                .object_type(actor.type_ref(), rules)
                .is_some_and(|o| o.engineer)
        {
            return true;
        }
        let Some(action) = sim.engineer_building_action_with(&control, id, hover.stable_id, rules)
        else {
            return true;
        };
        use crate::sim::world::EngineerBuildingAction;
        consumed = true;
        // Foot4D7716 calls Infantry+A0/Techno700C40 before enqueue.
        if sim.local_techno_controllable_with(&control, id, rules) {
            match action {
                EngineerBuildingAction::Capture
                | EngineerBuildingAction::Damage
                | EngineerBuildingAction::Repair(true) => orders.push(Command::CaptureBuilding {
                    engineer_id: id,
                    target_building_id: hover.stable_id,
                }),
                // Foot clicked actions3/11, 4D76F6/4D7761: NULL Target,
                // building Destination. Event4 and Event36 share these tokens.
                EngineerBuildingAction::EnterHospital | EngineerBuildingAction::EnterGrinder => {
                    orders.push(Command::MegaMission {
                        entity_id: id,
                        mission: if action == EngineerBuildingAction::EnterHospital {
                            crate::sim::mission::MissionType::Enter
                        } else {
                            crate::sim::mission::MissionType::Eaten
                        },
                        target: None,
                        destination: Some(TargetKind::Entity(hover.stable_id)),
                    });
                }
                // Ares NoEnter (10025220) gives no order either.
                EngineerBuildingAction::Repair(false) | EngineerBuildingAction::NoEnter => {}
            }
        }
        false
    });
    consumed.then_some(orders)
}
