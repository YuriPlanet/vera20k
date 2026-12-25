// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Shared tactical simulation/visibility/observer/queue queries and the
//! action-line countdown state (`Layer::Match`), read by both `Input` and
//! `Presentation` without upward layer references.

use crate::app::config::Config;
use crate::app::match_runtime::sim_host::SimHost;
use crate::map::entities::EntityCategory;
use crate::map::houses::HouseAllianceMap;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::ruleset::RuleSet;
use crate::sim::components::Position;
use crate::sim::intern::InternedId;
use crate::sim::production::QueueItemView;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::timer::CdTimer;
use crate::sim::vision::FogState;
use crate::sim::world::Simulation;

/// How long selected action lines remain visible after a command is issued.
const TARGET_LINE_DURATION_TICKS: i32 = 25;

/// `Sidebar+0x53AC` holds eight Houses (`0x006A55B7..0x006A581A`).
pub const OBSERVER_HOUSES: usize = 8;

/// Tactical6D8F19..6D95A9 visits the five retained Display vectors forward.
/// Store-only and Logic-only entities cannot become render/pick candidates.
/// Ground is in draw order (`Simulation::display_draw_order`) under `rules`.
pub fn tactical_entity_encounter_order(sim: &Simulation, rules: Option<&RuleSet>) -> Vec<u64> {
    display_draw_ids(sim, rules)
        .into_iter()
        .filter(|&id| sim.entities().contains(id))
        .collect()
}

/// Every Display member's id in draw order
/// (`Simulation::display_draw_order`) under `rules`.
pub fn display_draw_ids(sim: &Simulation, rules: Option<&RuleSet>) -> Vec<u64> {
    sim.display_draw_order(rules)
        .into_iter()
        .map(|(_, id)| id)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellVisibilityState {
    Visible,
    Shrouded,
}

/// Is `owner`'s object at `pos` shown to the local player? The one rule
/// VERA's translucent fog and input picking (TypeSelect's screen stage,
/// translucent pick concealment) share; callers keep their own
/// full-visibility switch. Screen selection and the band preflight take no
/// shroud test (`TacticalClass::AddSelectable @ 0x006D9EF0`).
///
/// Without a known local player everything is shown. The local player's
/// allies, as its house counts them, always are (VERA's policy, with no native
/// ally test). Anyone else's object needs an explored anchor cell no hostile
/// gap covers; `current_sight_only` (translucent fog under FogOfWar) also
/// needs the viewer's current sight there.
pub fn object_shown_to_local_owner(
    local_owner: Option<&str>,
    local_owner_id: Option<InternedId>,
    fog: &FogState,
    alliances: &HouseAllianceMap,
    pos: &Position,
    owner: &str,
    current_sight_only: bool,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    let Some(local_owner) = local_owner else {
        return true;
    };
    crate::map::houses::is_allied_with(alliances, local_owner, owner)
        || fog.shows_objects_to(
            local_owner_id.unwrap_or_default(),
            pos.rx(),
            pos.ry(),
            current_sight_only,
            terrain,
        )
}

/// VERA's translucent fog removes the A buffer's native concealment, so what
/// it used to black out must leave the draw plan instead. Terrain stays
/// visible, but an enemy cell shows no object until the viewer actually sees
/// it; friendly and allied objects always draw.
pub fn translucent_fog_conceals_cell(
    viewer: Option<InternedId>,
    fog: Option<&FogState>,
    rx: u16,
    ry: u16,
    fog_of_war: bool,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    let (Some(viewer), Some(fog)) = (viewer, fog) else {
        return false;
    };
    !fog.shows_objects_to(viewer, rx, ry, fog_of_war, terrain)
}

/// The local house VERA's translucent fog conceals other houses' unseen
/// objects from, or `None` under the retail fog or full visibility. The draw
/// plan and the tactical pickers both read it, so whatever the fog takes out
/// of the plan no pick finds.
pub fn translucent_fog_viewer_for(
    config: &Config,
    sandbox_full_visibility: bool,
    local_owner: Option<&str>,
    sim: &Simulation,
) -> Option<InternedId> {
    if !config.translucent_fog_enabled(sim.session()) || sandbox_full_visibility {
        return None;
    }
    sim.interner().get(local_owner?)
}

/// [`object_shown_to_local_owner`] as VERA's translucent fog applies it to
/// one live object: everyone but the viewer's allies follows the viewer's
/// sight at the anchor cell, current sight under FogOfWar.
///
/// Native draws such an object and lets the A buffer darken it: the IsFogged
/// gates of `Tactical_ObjectRenderingLoop @ 0x006D8DB0` (`0x006D8FDA`,
/// `0x006D920E`, `0x006D929F`, `0x006D965D`) call `MapClass::IsFogged @
/// 0x005865E0`, which is `xor al, al; ret 4`. Its click stays pickable too:
/// `DisplayClass::ProcessClickCoords @ 0x00692300` refuses the pick under
/// FogOfWar (`0x006924A4..0x006924FA`) only for a fogged Building (`+0x6E7`)
/// on the clicked cell, and otherwise asks that same stub.
///
/// In a match, a hostile building needs current sight on its footprint.
/// Other modes keep the live building until a saved picture replaces it.
#[cfg(any(test, feature = "test-support"))]
pub fn translucent_fog_conceals(
    sim: &Simulation,
    viewer: InternedId,
    id: u64,
    position: &Position,
    owner: InternedId,
) -> bool {
    let interner = sim.interner();
    if owner == viewer || sim.house_alliances().is_allied(interner, viewer, owner) {
        return false;
    }
    let fog_of_war = sim.effective_fog_of_war(Some(viewer));
    let building = fog_of_war
        .then(|| sim.entities().get(id))
        .flatten()
        .filter(|entity| entity.category() == EntityCategory::Structure);
    translucent_fog_conceals_with_building(sim, viewer, owner, position, building, fog_of_war)
}

/// An empty house and an enemy-held one look alike on explored ground
/// outside sight. A neutral picture must not expose a live cursor target
/// or tooltip. Shroud and hostile gaps still hide the whole building.
pub fn civilian_exterior_owner(
    sim: &Simulation,
    viewer: InternedId,
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
) -> Option<InternedId> {
    if !object.can_be_occupied || !sim.requires_local_sight(viewer) {
        return None;
    }
    let origin = entity.initial_owner();
    let sight = sim.fog().client_sight(viewer);
    if sim.object_tech_level(object) != -1
        || (entity.owner() != origin && !sight.match_requires_sight(entity.owner())?)
        || !sim.houses().get(&origin)?.multiplay_passive()
        || sight.match_requires_sight(origin)?
    {
        return None;
    }
    let terrain = sim.resolved_terrain();
    (!sight.shows_building(entity, true, terrain) && sight.shows_building(entity, false, terrain))
        .then_some(origin)
}

/// Translucent-fog concealment for a live entity without an extra entity-store
/// lookup (used by picking on the live world).
pub fn translucent_fog_conceals_entity(
    sim: &Simulation,
    viewer: InternedId,
    entity: &crate::sim::game_entity::GameEntity,
) -> bool {
    let interner = sim.interner();
    let owner = entity.owner();
    if owner == viewer || sim.house_alliances().is_allied(interner, viewer, owner) {
        return false;
    }
    let fog_of_war = sim.effective_fog_of_war(Some(viewer));
    translucent_fog_conceals_with_building(
        sim,
        viewer,
        owner,
        &entity.position,
        (entity.category() == EntityCategory::Structure).then_some(entity),
        fog_of_war,
    )
}

/// [`translucent_fog_conceals_entity`] when the caller already verified the
/// entity is neither owned by nor allied to `viewer` and computed
/// `sim.effective_fog_of_war(Some(viewer))` once for the frame.
pub fn translucent_fog_conceals_hostile_entity(
    sim: &Simulation,
    viewer: InternedId,
    entity: &crate::sim::game_entity::GameEntity,
    fog_of_war: bool,
) -> bool {
    translucent_fog_conceals_with_building(
        sim,
        viewer,
        entity.owner(),
        &entity.position,
        (entity.category() == EntityCategory::Structure).then_some(entity),
        fog_of_war,
    )
}

fn translucent_fog_conceals_with_building(
    sim: &Simulation,
    viewer: InternedId,
    owner: InternedId,
    position: &Position,
    building: Option<&crate::sim::game_entity::GameEntity>,
    fog_of_war: bool,
) -> bool {
    let sight = sim.fog().client_sight(viewer);
    let current = sight.match_requires_sight(owner);
    let terrain = sim.resolved_terrain();
    if fog_of_war && let Some(building) = building {
        return !sight.shows_building(building, current.unwrap_or(false), terrain)
            || (current.is_none() && sim.fog().building_all_fogged(viewer, building, terrain));
    }
    !sight.shows_objects_at(
        position.rx(),
        position.ry(),
        current.unwrap_or_else(|| sim.houses().requires_local_sight(viewer, fog_of_war)),
        terrain,
    )
}

pub fn cell_visibility_for_local_owner(
    local_owner_id: Option<InternedId>,
    fog: Option<&FogState>,
    rx: u16,
    ry: u16,
    ignore_visibility: bool,
    terrain: Option<&ResolvedTerrainGrid>,
) -> CellVisibilityState {
    if ignore_visibility {
        return CellVisibilityState::Visible;
    }
    let Some(local_owner_id) = local_owner_id else {
        return CellVisibilityState::Visible;
    };
    let Some(fog) = fog else {
        return CellVisibilityState::Visible;
    };
    let cells = terrain.map(NativeCellQuery::isolated);
    if cell_revealed(fog, local_owner_id, (rx, ry), cells.as_ref()) {
        CellVisibilityState::Visible
    } else {
        CellVisibilityState::Shrouded
    }
}

/// Read the viewer's shroud with the caller's cell query. A draw shares
/// its isolated query (including its private Dummy) across visible objects.
pub fn cell_revealed(
    fog: &FogState,
    viewer: InternedId,
    cell: (u16, u16),
    cells: Option<&NativeCellQuery<'_>>,
) -> bool {
    // Display::ProcessClickCoords69244C..692480 asks Map578080 for the
    // clicked Cell centre's floor, then IsShrouded586360. The shroud lattice
    // is flat: raw map coordinates reject visible high-ground targets.
    // CellGetCoords486840 has the same floor input and no bridge-deck term.
    // Executed suffix/Pick controls: spatial_oracle/click_shroud.json.
    // Standard YR has FogOfWar=false; current sight is not an extra gate.
    cells.map_or_else(
        || fog.is_cell_revealed(viewer, cell.0, cell.1),
        |cells| !crate::sim::vision::cell_is_shrouded(fog, cells, viewer, cell),
    )
}

/// One listed House and the values `StripClass::AI @ 0x006A8B30` keeps for
/// it each frame (`0x006A903E..0x006A9235`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObserverHouse {
    pub house: InternedId,
    /// The Kills total (`0x00658330`), counting every victim House.
    pub kills: i32,
    /// [`crate::sim::house_tracking::HouseTracking::observer_units`].
    pub units: i32,
    /// Available money, a negative balance shown as 0.
    pub credits: i32,
    /// `+0x1F5`, which greys the House's lines.
    pub defeated: bool,
}

/// Show the observer's sidebar for an observer House, a live watcher in
/// observer mode, or a replay opened by the game shell.
pub fn shows_observer_sidebar(sim: &Simulation, local: InternedId) -> bool {
    let session = sim.session();
    session.is_observer_house(local) || session.watcher_observes() || session.replay_observer()
}

/// The observer strip lists participating Houses in House order. Live LAN
/// and online matches list up to eight human players (`SidebarClass::Init`
/// at `0x006A5310`, with the list at `0x006A55B7..`). Replay playback lists
/// the full roster, including computer players in skirmish. VERA: so does a
/// match where only AI play, which gamemd never starts (VERA's rooms, and
/// Skirmish's Observer offline): its strip lists the computers.
pub fn observer_houses(sim: &Simulation, local: InternedId) -> Option<Vec<ObserverHouse>> {
    let session = sim.session();
    let replay = session.replay_observer();
    if !shows_observer_sidebar(sim, local) {
        return None;
    }
    let only_ai = !sim.houses().order().iter().any(|&id| {
        !session.is_observer_house(id)
            && sim.houses().get(&id).is_some_and(|house| house.is_human())
    });
    let roster = replay || only_ai;
    if !roster
        && !matches!(
            session.game_mode(),
            ScenarioGameMode::Lan | ScenarioGameMode::Wol
        )
    {
        return Some(Vec::new());
    }
    let limit = if roster {
        sim.houses().order().len()
    } else {
        OBSERVER_HOUSES
    };
    Some(
        sim.houses()
            .order()
            .iter()
            .filter_map(|&id| {
                let house = sim.houses().get(&id)?;
                ((roster || house.is_human())
                    && !house.multiplay_passive()
                    && !session.is_observer_house(id))
                    .then(|| ObserverHouse {
                        house: id,
                        kills: house.stats().kills() as i32,
                        units: house.tracking().observer_units(),
                        credits: crate::sim::production::credits_for_owner(
                            sim,
                            sim.interner().resolve(id),
                        )
                        .max(0),
                        defeated: house.is_defeated(),
                    })
            })
            .take(limit)
            .collect(),
    )
}

/// Global selected action line state stored on `MatchPresentationState`.
#[derive(Debug, Clone)]
pub struct TargetLineState {
    timer: CdTimer,
    unit_action_lines_enabled: bool,
}

impl Default for TargetLineState {
    fn default() -> Self {
        Self {
            timer: CdTimer::default(),
            unit_action_lines_enabled: true,
        }
    }
}

impl TargetLineState {
    /// Foot4DC089..4DC0AD uses signed wrapping elapsed and a positive
    /// remainder, including the native paused sentinel. It is not !expired.
    pub fn is_selected_action_active(&self, binary_frame: u32) -> bool {
        self.unit_action_lines_enabled && self.remaining_frames(binary_frame) > 0
    }

    /// Countdown observation for sealed input/capture receipts, independent
    /// of the option gate. Reading it cannot advance or restart the timer.
    pub fn remaining_frames(&self, binary_frame: u32) -> i32 {
        self.timer.remaining(binary_frame as i32)
    }

    pub fn set_unit_action_lines_enabled(&mut self, enabled: bool) {
        self.unit_action_lines_enabled = enabled;
    }

    pub fn unit_action_lines_enabled(&self) -> bool {
        self.unit_action_lines_enabled
    }

    /// Open the action-line window.
    ///
    /// The original's start-timer helper has four unconditional callers and
    /// three of them are selection events — band-box release, click-select and
    /// control-group recall — with order dispatch the fourth. So selecting a
    /// group flashes what it is already doing; the lines are not an order-only
    /// cue.
    pub fn start_timer(&mut self, binary_frame: u32) {
        // Original70D150. No RNG draw or simulation mutation.
        self.timer
            .start(binary_frame as i32, TARGET_LINE_DURATION_TICKS);
    }

    /// Successful load685167..6851A1 preserves the remaining countdown at
    /// the restored frame, then reanchors it. It never restarts25 here.
    pub fn reanchor_after_load(&mut self, binary_frame: u32) {
        let frame = binary_frame as i32;
        self.timer.start(frame, self.timer.remaining(frame));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_timer_raw_for_test(&mut self, start_frame: i32, duration: i32) {
        self.timer = CdTimer::from_raw(start_frame, duration);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn timer_raw_for_test(&self) -> (i32, i32) {
        (self.timer.start_frame(), self.timer.duration())
    }
}

/// The Repair and Sell modes need a building the issuing seat can manage.
pub fn local_has_manageable_building(sim: &Simulation) -> bool {
    let control = sim.control_projection();
    if control.local_command_house().is_none() {
        return false;
    }
    let tracked_buildings = |owner| {
        sim.houses()
            .get(&owner)
            .is_some_and(|house| house.tracking().buildings() > 0)
    };
    sim.houses()
        .order()
        .iter()
        .copied()
        .any(|owner| control.can_manage(owner) && tracked_buildings(owner))
}

/// The local player's queue of record, in queue order (empty without a sim).
pub fn local_queue_view_for(sim_runtime: &SimHost, rules: Option<&RuleSet>) -> Vec<QueueItemView> {
    let Some(sim) = sim_runtime.runtime().map(|rt| &rt.simulation) else {
        return Vec::new();
    };
    let Some(owner) = sim.control_projection().local_command_house() else {
        return Vec::new();
    };
    let owner = sim.interner().resolve(owner);
    match rules {
        Some(rules) => crate::sim::production::queue_view_for_owner(sim, rules, owner),
        None => Vec::new(),
    }
}

/// Whether the local player's House has the tactical radar.
pub fn local_has_radar_for(sim_runtime: &SimHost, rules: Option<&RuleSet>) -> bool {
    match (
        sim_runtime.presentation().map(|rt| &rt.simulation),
        rules,
        sim_runtime.local_player_owner(),
    ) {
        (Some(sim), Some(rules), Some(owner)) => {
            crate::sim::radar::has_radar_for_owner(sim, rules, owner)
        }
        _ => false,
    }
}

/// The first selected entity's locomotor `SpeedType`, or `Track`: what the
/// terrain cost overlay shows until a `SpeedType` is cycled to.
pub fn selected_speed_type(sim_runtime: &SimHost) -> crate::rules::locomotor_type::SpeedType {
    sim_runtime
        .home_runtime()
        .map(|rt| &rt.simulation)
        .and_then(|sim| {
            sim.entities()
                .selected_ids()
                .next()
                .and_then(|id| sim.entities().get(id))
                .and_then(|e| e.locomotor.as_ref())
                .map(|l| l.speed_type())
        })
        .unwrap_or(crate::rules::locomotor_type::SpeedType::Track)
}
