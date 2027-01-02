//! Orders issued to the current selection from keys and the command bar:
//! Stop, Guard, area Guard, Scatter and Deploy/Undeploy.

use super::selected_stable_ids_in_order;
use crate::app::input::commands::CommandBus;
use crate::app::input::state::MatchInputState;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::map::entities::EntityCategory;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::world::ControlProjection;

/// `Selection__IssueStopCommand @ 0x00730EA0`, reached from the Stop key
/// (`0x00536B80`) and the command bar. Planning refusal at730EF5 ->6FFE00
/// ->639FD0 ends the walk with ScoldSound and no StopSound; it is only
/// reached for a qualifying object.
pub fn queue_stop_for_selected(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    sounds: &mut UiSounds,
) {
    input.cancel_unit_target();
    let (selected_ids, qualifies) = {
        let sim = bus.sim_runtime.runtime().map(|rt| &rt.simulation);
        let rules = bus.rules();
        let selected_ids = selected_stable_ids_in_order(
            sim,
            rules,
            input.selection_order(),
            input.selection_order_pending(),
        );
        let qualifies = match (sim, rules) {
            (Some(sim), Some(rules)) => {
                let control = sim.control_projection();
                selected_ids
                    .iter()
                    .any(|&id| stop_qualifies(sim, &control, rules, id))
            }
            _ => false,
        };
        (selected_ids, qualifies)
    };
    if qualifies && input.planning().active() {
        let mut msg_ctx = bus.message_ctx();
        let rules = msg_ctx.rules;
        crate::app::input::planning_mode::refuse_clicked_event_with(
            input.planning_mut(),
            &mut msg_ctx,
            rules,
            match_audio,
            strings,
            crate::app::input::planning_mode::PlanningRefusal::Stop,
            1,
        );
        return;
    }
    if !has_key_order_capacity(bus, sounds, &selected_ids) {
        return;
    }
    // VERA ferry & guard zone: Stop also ends active local routes/assignments.
    crate::app::input::ferry::stop_selected(input, &selected_ids);
    crate::app::input::guard_zone::stop_selected(input, &selected_ids);
    let Some(runtime) = bus.sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    for sound in queue_stop_orders(
        &mut runtime.simulation,
        &runtime.resources.rules,
        selected_ids,
    ) {
        match_audio.sound_events_mut().push(sound);
    }
}

/// Whether everything Stop or Guard sends for `selected` still fits the order
/// queue. If not, the player is told and nothing is sent.
fn has_key_order_capacity(
    bus: &mut CommandBus<'_>,
    sounds: &mut UiSounds,
    selected: &[u64],
) -> bool {
    let runtime = bus.sim_runtime.runtime();
    let orders = runtime
        .zip(bus.rules())
        .map_or(selected.len(), |(runtime, rules)| {
            key_order_count(&runtime.simulation, rules, selected)
        });
    bus.has_selection_capacity(sounds, orders)
}

/// How many orders Stop or Guard sends for `selected`: one each, and one for
/// every companion ordered with it (`Simulation::stands_ordered_with`).
pub(super) fn key_order_count(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
) -> usize {
    selected
        .iter()
        .map(|&id| 1 + sim.stands_ordered_with(id, selected, rules).len())
        .sum()
}

/// Whether the Stop walk issues to this object: one it may control (vt+0xA0)
/// or that is active (vt+0x9C, `0x00730ECD..0x00730EE3`), so an offline
/// Robot Tank a click selected stays put. Ares 3.0
/// StopCommandClass_Execute_Berzerk (1005D110, hook 0x730EE5) passes over a
/// berserk one, as Fix Original Gameplay Bugs does.
pub fn stop_qualifies(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
) -> bool {
    (sim.local_techno_controllable_with(control, id, rules)
        || sim.local_techno_is_active_with(control, id, rules))
        && !(rules.stop_skips_berserk() && sim.entities().berserk_is_active(id))
}

/// The Stop walk, then its cue `PlayGlobal(Rules+720, 0x2000, 1.0)`
/// (`0x00730F00..0x00730F17`). An empty selection plays nothing
/// (`0x00730EAB`); the walk's result starts true, so a selection where
/// nothing qualified still plays it. Events are sent as the player's house
/// (`ClickedEvent 0x006FFE00`), as Guard and Scatter do.
/// Each stopped unit's unselected companions get a Stop of their own right
/// after it.
pub(super) fn queue_stop_orders(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: Vec<u64>,
) -> Vec<crate::audio::events::GameSoundEvent> {
    if selected.is_empty() {
        return Vec::new();
    }
    let control = sim.control_projection();
    let Some(owner) = control.local_command_house() else {
        return Vec::new();
    };
    let owner = sim.interner().resolve(owner).to_owned();
    // A qualifying Stop actor already passed the same tactical check as
    // the ordinary issue gate. Release the read before writing the OutList.
    let stopped: Vec<u64> = selected
        .iter()
        .filter(|&&id| stop_qualifies(sim, &control, rules, id))
        .flat_map(|&id| std::iter::once(id).chain(sim.stands_ordered_with(id, &selected, rules)))
        .collect();
    for entity_id in stopped {
        let payload = Command::Stop { entity_id };
        if super::commands::schedule_command_in_sim(sim, &owner, payload).is_none() {
            // A refused Rust schedule fails closed, as Guard's does.
            return Vec::new();
        }
    }
    rules
        .general
        .stop_sound
        .as_deref()
        .map_or_else(Vec::new, |sound_id| {
            vec![crate::audio::events::GameSoundEvent::UiSound {
                sound_id: rules.sound_name(sound_id),
            }]
        })
}

/// GuardObject536D00 and command-bar slot6 both execute730D60 immediately.
/// The input ledger already contains pending selection order; never sort it
/// or require that the selected bits have reached the simulation yet.
pub fn queue_guard_for_selected(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    sounds: &mut UiSounds,
) {
    input.cancel_unit_target();
    if input.planning().active() {
        let mut msg_ctx = bus.message_ctx();
        let rules = msg_ctx.rules;
        crate::app::input::planning_mode::refuse_with(
            input.planning_mut(),
            &mut msg_ctx,
            rules,
            match_audio,
            strings,
            crate::app::input::planning_mode::PlanningRefusal::Guard,
        );
        return;
    }
    // VERA support deploy zone: pressing G with only support/superweapon
    // building(s) selected (no retail-guardable units) arms support-deploy zone
    // selection without interfering with Ctrl+G factory guard bindings.
    if crate::app::input::guard_zone::try_support_hotkey_pressed(input, bus.sim_runtime) {
        return;
    }
    let selected = selected_stable_ids_in_order(
        bus.sim_runtime.runtime().map(|rt| &rt.simulation),
        bus.rules(),
        input.selection_order(),
        input.selection_order_pending(),
    );
    if !has_key_order_capacity(bus, sounds, &selected) {
        return;
    }
    // VERA guard zone: pressing Guard cancels any active zone assignment on
    // the selected units so the in-place guard order takes over.
    crate::app::input::guard_zone::stop_selected(input, &selected);
    let Some(runtime) = bus.sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    for event in queue_area_guard_orders(
        &mut runtime.simulation,
        &runtime.resources.rules,
        &selected,
        input.selection_voice_enabled(),
    ) {
        match_audio.sound_events_mut().push(event);
    }
}

/// ScatterCommand536D80 ->730FE0 uses the same pending selection-order
/// owner as Guard. No per-object voice or selection-voice latch is involved.
pub fn queue_scatter_for_selected(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    sounds: &mut UiSounds,
) {
    input.cancel_unit_target();
    let selected = selected_stable_ids_in_order(
        bus.sim_runtime.runtime().map(|rt| &rt.simulation),
        bus.rules(),
        input.selection_order(),
        input.selection_order_pending(),
    );
    //730FE0 only reaches6FFE00 for a controllable Techno. Use the
    // existing Scatter producer admission; an empty/refused selection
    // produces neither a HUD row nor an ordinary event.
    if input.planning().active() {
        let eligible = bus.sim_runtime.runtime().is_some_and(|runtime| {
            selected.iter().any(|&id| {
                runtime
                    .simulation
                    .scatter_key_command(id, &runtime.resources.rules)
                    .is_some()
            })
        });
        if eligible {
            let mut msg_ctx = bus.message_ctx();
            let rules = msg_ctx.rules;
            crate::app::input::planning_mode::refuse_clicked_event_with(
                input.planning_mut(),
                &mut msg_ctx,
                rules,
                match_audio,
                strings,
                crate::app::input::planning_mode::PlanningRefusal::Scatter,
                1,
            );
        }
        return;
    }
    if !bus.has_selection_capacity(sounds, selected.len()) {
        return;
    }
    crate::app::input::guard_zone::stop_selected(input, &selected);
    let Some(runtime) = bus.sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    for sound in queue_scatter_orders(&mut runtime.simulation, &runtime.resources.rules, &selected)
    {
        match_audio.sound_events_mut().push(sound);
    }
}

pub(super) fn queue_scatter_orders(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
) -> Vec<crate::audio::events::GameSoundEvent> {
    use crate::audio::events::GameSoundEvent;

    if selected.is_empty() {
        return Vec::new();
    }
    let Some(owner) = sim.control_projection().local_command_house() else {
        return Vec::new();
    };
    let owner = sim.interner().resolve(owner).to_owned();
    for &entity_id in selected {
        let Some(payload) = sim.scatter_key_command(entity_id, rules) else {
            continue;
        };
        if super::commands::schedule_rules_command_in_sim(sim, rules, &owner, payload).is_none() {
            return Vec::new();
        }
    }
    // 731032..73104A: one PlayAtPos750920, gain1, center2000, arg0.
    // A nonempty selection that admits no actor still produces this cue.
    // PlanningMode637AA0/639FD0 refusal is admitted by handle_scatter_key.
    // The existing offline ingress bypasses bounded native OutList admission;
    // its saturation and network-pump integration remain outside this path.
    rules
        .general
        .scatter_sound
        .as_deref()
        .map_or_else(Vec::new, |sound_id| {
            vec![GameSoundEvent::UiSound {
                sound_id: rules.sound_name(sound_id),
            }]
        })
}

/// The ordinary Guard selection loop730D79..730E8A. Simulation owns each
/// actor's eligibility/current Cell and the shared MegaMission codec. This
/// caller preserves list order, leaves the voice latch enabled for every
/// actor, and emits GuardSound even if a nonempty selection was all skipped.
/// Planning-mode637AA0/63A0D0 is handled before this ordinary producer.
/// Each guarding unit's unselected companions then guard their own cells,
/// silently.
pub(super) fn queue_area_guard_orders(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
    voices_enabled: bool,
) -> Vec<crate::audio::events::GameSoundEvent> {
    use crate::audio::events::GameSoundEvent;

    let mut sounds = Vec::new();
    if selected.is_empty() {
        return sounds;
    }
    let Some(owner) = sim.control_projection().local_command_house() else {
        return sounds;
    };
    let owner = sim.interner().resolve(owner).to_owned();
    for &entity_id in selected {
        let Some(payload) = sim.area_guard_key_command(entity_id, rules) else {
            continue;
        };
        // 6FFCBD..6FFDA5 precedes the event constructor/post. Native normal
        // 6FFBE0 still returns true after a full OutList rejects insertion.
        if let Some(event) = crate::app::match_runtime::sound_dispatch::default_order_voice_event(
            sim,
            rules,
            entity_id,
            None,
            voices_enabled,
        ) {
            sounds.push(event);
        }
        if super::commands::schedule_rules_command_in_sim(sim, rules, &owner, payload).is_none() {
            // A missing Rust registration or unrepresentable record fails
            // closed. This invariant boundary is not native issuer false;
            // Planning Mode is the separate native false-return route.
            return sounds;
        }
        for stand in sim.stands_ordered_with(entity_id, selected, rules) {
            let Some(target) = sim
                .entities()
                .get(stand)
                .map(|stand| TargetKind::Cell(stand.position.rx(), stand.position.ry()))
            else {
                continue;
            };
            let payload = Command::Guard {
                entity_id: stand,
                target: Some(target),
            };
            if super::commands::schedule_command_in_sim(sim, &owner, payload).is_none() {
                return sounds;
            }
        }
    }
    if let Some(sound_id) = rules.general.guard_sound.as_deref() {
        // 730E73..730E8A: PlayAtPos750920, centre2000, volume1, no handle.
        sounds.push(GameSoundEvent::UiSound {
            sound_id: rules.sound_name(sound_id),
        });
    }
    sounds
}

/// The deploy key over the selection ([`deploy_key_commands`]).
pub fn queue_deploy_undeploy_for_selected(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    sounds: &mut UiSounds,
    priority_deploy_filtering: bool,
) {
    input.cancel_unit_target();
    let selected_ids = selected_stable_ids_in_order(
        bus.sim_runtime.runtime().map(|rt| &rt.simulation),
        bus.rules(),
        input.selection_order(),
        input.selection_order_pending(),
    );
    if !bus.has_selection_capacity(sounds, selected_ids.len()) {
        return;
    }
    if selected_ids.is_empty() {
        return;
    }
    // Collect commands first to avoid borrow conflict with bus.schedule.
    let Some(owner) = bus.command_owner() else {
        return;
    };
    let commands = {
        let Some(sim) = bus.sim_runtime.runtime().map(|rt| &rt.simulation) else {
            return;
        };
        let local_owner = sim.interner().get(&owner);
        deploy_key_commands_filtered(
            sim,
            bus.rules(),
            &selected_ids,
            local_owner,
            priority_deploy_filtering,
        )
    };
    // Selection730AF0 sends DEPLOY9 through Techno6FFE00. During
    // Planning Mode that reaches639FD0 and the NoDeploy refusal at638238,
    // rather than executing an immediate deployment or adding a mission.
    if !commands.is_empty() && input.planning().active() {
        let mut msg_ctx = bus.message_ctx();
        let rules = msg_ctx.rules;
        crate::app::input::planning_mode::refuse_clicked_event_with(
            input.planning_mut(),
            &mut msg_ctx,
            rules,
            match_audio,
            strings,
            crate::app::input::planning_mode::PlanningRefusal::Deploy,
            commands.len(),
        );
        return;
    }
    if !commands.is_empty() {
        crate::app::input::guard_zone::stop_selected(input, &selected_ids);
    }
    for cmd in commands {
        //730D15 calls ClickedEvent6FFE00 with Event9. Self-click uses the
        //separate MegaMission Unload producer, even for the same AMCV.
        let cmd = if let Command::DeployMcv { entity_id }
        | Command::ToggleInfantryDeploy { entity_id } = cmd
        {
            let Some(record) = bus.sim_runtime.runtime().and_then(|runtime| {
                let sim = &runtime.simulation;
                sim.encode_deploy_record(sim.interner().get(&owner)?, entity_id)
            }) else {
                continue;
            };
            Command::SynchronizedRecord { record }
        } else {
            cmd
        };
        bus.schedule(sounds, &owner, cmd);
    }
}

/// `Selection::IssueDeployCommand @ 0x00730AF0`, over the local player's
/// selection in order.
/// - A first selected building with occupants (`vt+0x408`, `0x004581F0`)
///   unloads them alone.
/// - Otherwise a first walk (`0x00730B8C..0x00730C0E`) notes whether any
///   deployer is deployed and any is not, berserk ones included.
/// - The issue walk then admits only an object the player may control
///   (vt+0xA0) or that is active (vt+0x9C, `0x00730C38`, `0x00730C46`), as
///   the Stop key does, that CanDeploySlashUnload admits (vt+0x314,
///   `0x00730C74`; its vt+0x310 and Techno-flag tests before it refuse
///   nothing more in a selection), skips a berserk object (`0x00730C82`)
///   and, when the first walk found both, every deployed deployer, so only
///   the undeployed ones deploy. A building never passes vt+0x314, so a
///   construction yard does not undeploy from the deploy key.
///
/// Its closing sound reads `Rules+0x72C`, which no INI key sets: the
/// constructor's -1 (`0x0066606A`) plays nothing.
pub(super) fn deploy_key_commands(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    selection: &[u64],
    local_owner: Option<crate::sim::intern::InternedId>,
) -> Vec<Command> {
    deploy_key_commands_filtered(sim, rules, selection, local_owner, false)
}

/// [`deploy_key_commands`] with the client switch for the Phobos
/// `ProcessDeployCommand_DeployFilter` hook at `0x730D0F`
/// (`Ext/Techno/Hooks.Misc.cpp:941-993`): for a multi-object selection, the
/// whole raw selection gives every selected techno's `HighDeployPriority` /
/// `LowDeployPriority` rank (high 1, normal 0, all-low -1). `DeployForbidTypes`
/// always blocks an object when any selected type, including its own type, is
/// listed. With
/// `[Phobos] PriorityDeployFiltering=yes`, a high rank deploys only
/// high-priority objects and any non-negative rank drops low-priority objects.
/// A single-object selection is never filtered.
pub(super) fn deploy_key_commands_filtered(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    selection: &[u64],
    local_owner: Option<crate::sim::intern::InternedId>,
    priority_deploy_filtering: bool,
) -> Vec<Command> {
    let control = sim.control_projection();
    let selected = selection.iter().copied().filter(|id| {
        !sim.session().has_custom_control_grants()
            || sim
                .entities()
                .get(*id)
                .is_some_and(|entity| control.can_order(entity.owner()))
    });
    let first = selected
        .clone()
        .next()
        .and_then(|id| sim.entities().get(id));
    if let Some(building) = first.filter(|entity| {
        entity.category().is_structure() && entity.passenger_role().occupants().count() > 0
    }) {
        return deploy_key_command_with(sim, &control, rules, building.stable_id(), local_owner)
            .into_iter()
            .collect();
    }
    let deployed = |id: u64| deployer_is_deployed(sim, rules, id);
    let mut found_deployed = false;
    let mut found_undeployed = false;
    for id in selected.clone() {
        match deployed(id) {
            Some(true) => found_deployed = true,
            Some(false) => found_undeployed = true,
            None => continue,
        }
        if found_deployed && found_undeployed {
            break;
        }
    }
    let mixed = found_deployed && found_undeployed;
    let priority = deploy_priority_snapshot(sim, rules, selection);
    selected
        .filter(|&id| {
            rules.is_none_or(|rules| {
                (sim.local_techno_controllable_with(&control, id, rules)
                    || sim.local_techno_is_active_with(&control, id, rules))
                    && sim.can_deploy_slash_unload(id, rules)
            }) && sim.entities().get(id).is_some()
                && !sim.entities().berserk_is_active(id)
                && !(mixed && deployed(id) == Some(true))
                && !deploy_filter_skips(sim, rules, &priority, id, priority_deploy_filtering)
        })
        .filter_map(|id| deploy_key_command_with(sim, &control, rules, id, local_owner))
        .collect()
}

/// The hook's per-frame selection facts over the raw ordered selection:
/// every selected techno type's ID and the highest priority rank. Phobos
/// caches this per frame from `ObjectClass::CurrentObjects`; recomputing it
/// from the same selection is equivalent and keeps no hidden frame state.
struct DeployPrioritySnapshot {
    active: bool,
    selected_types: Vec<String>,
    rank: i8,
}

fn deploy_priority_snapshot(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    selection: &[u64],
) -> DeployPrioritySnapshot {
    let mut snapshot = DeployPrioritySnapshot {
        active: selection.len() > 1 && rules.is_some(),
        selected_types: Vec::new(),
        rank: -1,
    };
    let Some(rules) = rules else {
        return snapshot;
    };
    if !snapshot.active {
        return snapshot;
    }
    for &id in selection {
        let Some(entity) = sim.entities().get(id) else {
            continue;
        };
        let Some(object) = sim.interner().object_type(entity.type_ref(), rules) else {
            continue;
        };
        let type_id = object.id.to_ascii_uppercase();
        if !snapshot.selected_types.contains(&type_id) {
            snapshot.selected_types.push(type_id);
        }
        if object.phobos_high_deploy_priority {
            snapshot.rank = 1;
        } else if snapshot.rank < 0 && !object.phobos_low_deploy_priority {
            snapshot.rank = 0;
        }
    }
    snapshot
}

/// `ProcessDeployCommand_DeployFilter` (`Ext/Techno/Hooks.Misc.cpp:941-993`):
/// `DeployForbidTypes` applies regardless of `PriorityDeployFiltering`, while
/// the rank rules run only when the client switch is on.
fn deploy_filter_skips(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    priority: &DeployPrioritySnapshot,
    id: u64,
    priority_deploy_filtering: bool,
) -> bool {
    if !priority.active {
        return false;
    }
    let Some(rules) = rules else {
        return false;
    };
    let Some(entity) = sim.entities().get(id) else {
        return false;
    };
    let Some(object) = sim.interner().object_type(entity.type_ref(), rules) else {
        return false;
    };
    if object.phobos_deploy_forbid_types.iter().any(|forbidden| {
        priority
            .selected_types
            .iter()
            .any(|selected| selected.eq_ignore_ascii_case(forbidden))
    }) {
        return true;
    }
    if !priority_deploy_filtering {
        return false;
    }
    if priority.rank > 0 && !object.phobos_high_deploy_priority {
        return true;
    }
    object.phobos_low_deploy_priority && priority.rank >= 0
}

/// The deploy walk's deployer state: a `Deployer=` infantryman
/// (`0x005224E0`) is deployed in Doing 27..30 (`0x00522510`); an
/// `IsSimpleDeployer=` Unit is deployed or still deploying (`0x00746D90`:
/// `+0x6E0` or `+0x6E1`). Anything else is no deployer.
fn deployer_is_deployed(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    id: u64,
) -> Option<bool> {
    let entity = sim.entities().get(id)?;
    let object = sim.interner().object_type(entity.type_ref(), rules?)?;
    match entity.category() {
        EntityCategory::Infantry if object.deployer => Some(entity.infantry_deploy_doing()),
        EntityCategory::Unit if object.is_simple_deployer => Some(
            entity
                .mission_leaf
                .as_unit()
                .is_some_and(|leaf| leaf.deployed() != 0 || leaf.deploy_begin_active() != 0),
        ),
        _ => None,
    }
}

/// The deploy key's per-object event for an object it admits: DEPLOY event
/// opcode9 (vt+0x374(9), `0x00730D15`), whose receiver queues Mission Unload16.
/// The historical `DeployMcv` wire name also carries a SimpleDeployer toggle,
/// a transport's empty or loaded order and a tank bunker's deploy out.
/// The walk admits a bunkered unit only through IsActive (vt+0x9C):
/// vt+0xA0 refuses a bunker link, and a box
/// never selects one, but a click does.
#[cfg(test)]
pub(super) fn deploy_key_command(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    entity_id: u64,
    local_owner: Option<crate::sim::intern::InternedId>,
) -> Option<Command> {
    deploy_key_command_with(
        sim,
        &sim.control_projection(),
        rules,
        entity_id,
        local_owner,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deployment {
    Deploy,
    Pack,
    Unload,
    Fire,
}

/// The effect of pressing Deploy on this actor right now. Use the same
/// admission and issuer as the key, with no empty passenger button.
pub fn panel_deployment(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
    owner: crate::sim::intern::InternedId,
) -> Option<Deployment> {
    let entity = sim.entities().get(id)?;
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    if entity.category().is_structure() {
        return deploy_key_command_with(sim, control, Some(rules), id, Some(owner))
            .map(|_| Deployment::Unload);
    }
    let passengers = entity.passenger_role().passenger_count();
    let bunker = entity.bunker.link().installed_in().is_some();
    if !(object.deployer
        || object.is_simple_deployer
        || object.deploys_into.is_some()
        || object.deploy_fire
        || bunker
        || passengers > 0)
    {
        return None;
    }
    if sim.entities().berserk_is_active(id)
        || !(sim.local_techno_controllable_with(control, id, rules)
            || sim.local_techno_is_active_with(control, id, rules))
        || !sim.can_deploy_slash_unload(id, rules)
    {
        return None;
    }
    deploy_key_command_with(sim, control, Some(rules), id, Some(owner))?;
    Some(if bunker || passengers > 0 {
        Deployment::Unload
    } else if deployer_is_deployed(sim, Some(rules), id) == Some(true) {
        Deployment::Pack
    } else if crate::sim::deploy::unit_fires_on_deploy(sim.interner(), entity, rules) {
        Deployment::Fire
    } else {
        Deployment::Deploy
    })
}

fn deploy_key_command_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    entity_id: u64,
    local_owner: Option<crate::sim::intern::InternedId>,
) -> Option<Command> {
    let entity = sim.entities().get(entity_id)?;
    let local_owner = if sim.session().has_custom_control_grants() {
        if !control.can_order(entity.owner()) {
            return None;
        }
        control.local_command_house()
    } else {
        local_owner
    };
    let obj = rules.and_then(|rules| sim.interner().object_type(entity.type_ref(), rules));
    match entity.category() {
        // Selection730B28..730B5E sends Event9 for an occupied Building.
        // Its native receiver owns NULL setters and Unload; self-click keeps
        // the separate MEGAMISSION/absorber admission in transport_orders.
        EntityCategory::Structure => (!entity.passenger_role().occupants().is_empty()
            && local_owner.is_none_or(|owner| {
                super::transport_orders::can_order_self(control, entity, owner)
            }))
        .then_some(Command::DeployMcv { entity_id }),
        EntityCategory::Infantry => Some(Command::ToggleInfantryDeploy { entity_id }),
        // A unit in a tank bunker deploys out of it: its Unload's bunker arm
        // (`0x0073D63B`) runs before the transport arm.
        EntityCategory::Unit if entity.bunker.link().installed_in().is_some() => {
            Some(Command::DeployMcv { entity_id })
        }
        // Unit D emits Event9 without a cargo-count test (`0x00730D15` →
        // `0x006FFE00`); self-click keeps its separate loaded-only admission.
        // Native controls: tools/spatial_oracle/ground_transport_deploy.json.
        EntityCategory::Unit if obj.is_some_and(|object| object.passengers > 0) => {
            Some(Command::DeployMcv { entity_id })
        }
        _ => {
            // Aircraft and other deployers retain their existing routing.
            super::transport_orders::unload_command_with(sim, control, entity, obj, local_owner)
                .or_else(|| {
                    let object = obj?;
                    (super::context_order::is_simple_deploy_unit(entity, object)
                        || object.deploys_into.is_some()
                        || rules.is_some_and(|rules| {
                            crate::sim::deploy::unit_fires_on_deploy(sim.interner(), entity, rules)
                        }))
                    .then_some(Command::DeployMcv { entity_id })
                })
        }
    }
}
