//! The House ally graph and its live transitions.
//!
//! `Simulation::house_alliances` holds each house's ally mask
//! (`HouseClass+0x5788`) as a directed graph, `A -> {B}` when A's mask has
//! B's bit; `HouseClass::Is_Ally` reads only the asking house's mask. This
//! module writes it: the scenario's install, then MakeAlly and MakeEnemy,
//! which Computer_Paranoid drives for the computer houses. It is the only
//! graph: fog, fire and scan readers borrow it, so a later reader in the
//! same frame sees each write as native's single mask does.
//!
//! The ALLY event (`EventClass::Execute 0x004C6DEE`) is the only announced
//! caller; its human line and the local EVA voice leave as
//! `SimSoundEvent::AllianceChanged` (`announce_alliance`).
//!
//! Evidence: instruction reading of `HouseClass::Can_Ally @ 0x00501540`,
//! `HouseClass::Make_Ally @ 0x004F9B70`, `HouseClass::Make_Enemy @
//! 0x004F9F90`, `HouseClass::Computer_Paranoid @ 0x00501640` and its skirmish
//! callers: a computer MCV's deploy (`0x007398D9` -> `0x00505180`, Paranoid at
//! `0x005051AF`) and a computer house's defeat (`0x004FC10D`). Base
//! initialization also calls it (`0x0050C2F0`, reached by TAction30).
//!
//! For a remote EXIT, `Execute_DoList` sends GameModes 1 and 2 to `0x005F0180`
//! (`0x0064C942..0x0064C94A`). That path can call `HouseClass::ComputerTakeover`
//! (`0x005F031A` -> `0x0050A5C0`), whose BuildConst yard branch calls
//! Computer_Paranoid (`0x0050A7B4`). LAN and WOL use GameModes 3 and 4 and
//! take the connection cleanup path (`0x0064C94C..0x0064C9B6`). The later
//! takeover and Paranoid call (`0x0064C9F4..0x0064CA0D`) require the native
//! recording-playback bit (`0x0064C9C3` checks `0x00A8D5F8 & 2`).
//!
//! MakeAlly and MakeEnemy bracket their work with Map4ADEE0/4ADCD0.
//! The shared sight visitor walks the Techno registry before and after the
//! graph change, including a no-edge MakeEnemy: discovered Human objects,
//! directed allied Buildings (also unchanged edges), RevealToAll admission
//! and the separate gap callbacks. Source counters, caches and lifecycle
//! remain with the existing sight/gap owners. Synchronous discovery carries
//! the caller's rules, overlay registry and frame effects.
//!
//! RESIDUALS
//! - A newly allied Building still opens one bracket earlier than native's
//!   shared250 latch permits (#2415); see shroud_refresh::walk_map_sight.
//! - Only the session's current House has the native Human41B history.
//!   Additional multiplayer clients' independent discovery is unrepresented.
//! - Native's ReReveal on an ex-ally's mobile leaves this map's counters
//!   alone (`MapClass::RevealArea`'s house gate rejects it), so the last
//!   footprint it revealed stays counted there; VERA's per-map caches take it
//!   off at that mobile's next release. Trigger: MakeEnemy between Houses
//!   with standing allied units. Effect: native's ex-ally keeps seeing those
//!   cells. Frequency: rare (Paranoid, triggers).
//! - Whole-map transitions retain their separately bounded callback
//!   projection. Full FogOfWar object hiding/snapshots remain unimplemented
//!   (#2454); a corrected source counter is not visual-parity evidence.
//! - The radar redraw (`0x004F42F0`) is presentation; the app re-reads the
//!   graph and fog each frame.
//! - IsParanoid (`+0x24A`, `0x005016D5`) has no reader and is not stored.
//! - VERA's EXIT path covers connection cleanup for LAN and WOL. Native
//!   recording playback can also convert the departing House to a computer
//!   and re-form alliances; the EXIT playback gate is unmodeled.

use std::collections::BTreeSet;

use crate::map::houses::{HouseAllianceMap, HouseRoster, normalize_house_name};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon::is_ally_by_object;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_strategy::update_anger_nodes;
use crate::sim::house_threat::rebuild_house_spatial_threat;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::FrameChannel;
use crate::sim::world::LogicVector;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::admit_alliance_sight;
use crate::sim::world::close_alliance_walks;
use crate::sim::world::house_type_is_civilian;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::local_player_defeated;
use crate::sim::world::only_ai_play;
use crate::sim::world::open_alliance_walks;
use crate::sim::world::release_alliance_sight;
use crate::sim::world::{FrameEffects, ParanoidMaps, Simulation};

pub(crate) use vera20k_sim_world::sim::house_diplomacy_state::AskerAllies;
pub use vera20k_sim_world::sim::house_diplomacy_state::HouseAlliances;

/// The native ScenarioInit counter is nonzero during ReadScenarioINI's House
/// pass (ordinary campaign prior2). CanAlly501540 then bypasses live-world
/// defeated/count gates; MakeAlly4F9B70 writes only the sender's ally mask.
pub enum HouseAllianceAdmission<'a> {
    ScenarioInitialization { roster: &'a HouseRoster },
    Admitted(HouseAllianceMap),
}

impl Simulation {
    /// Existing launch diplomacy graph owner: commit its admitted graph, then
    /// rebuild only recipients whose ally bits changed, in House array order.
    /// This retains the threat dependency of4F9BB9/4FA062/4FA0D5. The fresh
    /// ScenarioInit arm precedes every Techno, so live target/anger/paranoid
    /// sight effects cannot run. Live CanAlly/EVA remain outside that bound.
    pub fn install_house_alliances(
        &mut self,
        admission: HouseAllianceAdmission<'_>,
        rules: &RuleSet,
    ) {
        install_house_alliances(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &self.session,
            &mut self.fog,
            &mut self.house_alliances,
            &mut self.houses,
            &mut self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            admission,
            rules,
        )
    }
}

/// Existing launch diplomacy graph owner: commit its admitted graph, then
/// rebuild only recipients whose ally bits changed, in House array order.
/// This retains the threat dependency of4F9BB9/4FA062/4FA0D5. The fresh
/// ScenarioInit arm precedes every Techno, so live target/anger/paranoid
/// sight effects cannot run. Live CanAlly/EVA remain outside that bound.
pub(crate) fn install_house_alliances(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    house_alliances: &mut crate::sim::house_diplomacy::HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    admission: HouseAllianceAdmission<'_>,
    rules: &RuleSet,
) {
    let alliances = match admission {
        HouseAllianceAdmission::Admitted(alliances) => alliances,
        HouseAllianceAdmission::ScenarioInitialization { roster } => {
            assert!(
                substrate.entities.is_empty() && terrain_objects.objects().is_empty(),
                "ScenarioInit diplomacy precedes map objects"
            );
            assert!(
                session.uses_campaign_world(),
                "this ScenarioInit admission is the campaign map-read family"
            );
            assert_eq!(
                roster.houses.len(),
                houses.order().len(),
                "House ReadScenarioINI follows complete House construction"
            );
            roster.alliance_map()
        }
    };
    let changed: Vec<_> = houses
        .order()
        .iter()
        .copied()
        .filter(|owner| {
            let key = normalize_house_name(interner.resolve(*owner));
            house_alliances
                .as_map()
                .get(&key)
                .into_iter()
                .flatten()
                .ne(alliances.get(&key).into_iter().flatten())
        })
        .collect();
    // A live install uses the same map visitor as individual writes.
    // Campaign ScenarioInit reaches this before any Techno exists.
    let sight_changed = !changed.is_empty();
    let mut context = crate::sim::world::UninitContext::new(rules);
    if sight_changed {
        release_alliance_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            &*house_alliances,
            houses,
            &*reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            context.reborrow(),
        );
    }
    house_alliances.replace(alliances);
    reveal_viewers.forget();
    for owner in changed {
        rebuild_house_spatial_threat(
            &substrate.entities,
            interner,
            session,
            &*house_alliances,
            &mut *houses,
            resolved_terrain.as_ref(),
            owner,
            rules,
        );
    }
    if sight_changed {
        admit_alliance_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            &*house_alliances,
            houses,
            &*reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            context,
        );
    }
}

/// `HouseClass::Computer_Paranoid @ 0x00501640`: each live computer house
/// turns on every live human house and allies with every other live one.
/// Original RA2's (game.exe `0x004EC5E0`) has the same body behind the
/// same gate but for the team test: its lobby has no teams.
pub(crate) fn computer_paranoid(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &mut FogState,
    alliances: &mut crate::sim::house_diplomacy::HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    map: &WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    // 0x00501640..0x00501662: the mode's vt+4, else Rules AlliesAllowed.
    // Only Cooperative's vt+4 (0x005C4EE0) answers true, so its
    // computers turn paranoid although MPCoopMD sets AlliesAllowed=no.
    // Original RA2 asks the same (game.exe 0x004EC5E0..0x004EC602): of
    // its six mode classes only Cooperative's vt+4 (0x005A6280) answers
    // true, the others' (0x005A2380) false.
    if !session.rule_policy().paranoid_ignores_allies_allowed() && !rules.general.allies_allowed {
        return;
    }
    // VERA `[General] AINearestEnemy=` (off by default): the computers
    // neither band together nor all turn on the humans.
    if rules.general.ai_nearest_enemy {
        return;
    }
    // 0x00501668..0x00501675. game.exe has no such test, its lobby no
    // teams; VERA's RA2 Mode lobby has them and keeps the test.
    if session.computer_slot_has_team() {
        return;
    }
    // VERA: in a match only AI play there is no human for the computers
    // to turn on together (`Simulation::only_ai_play`); Can_Ally
    // refuses only an alliance that leaves no enemy, so two of three
    // left would gang up on the third.
    if only_ai_play(session, &*houses) {
        return;
    }
    // Each bracket's walks visit only the maps that may change.
    let mut maps = ParanoidMaps::default();
    // Both walks reload the House count after each call (0x005016DB,
    // 0x00501736).
    let mut index = 0;
    while index < houses.order().len() {
        let owner = houses.order()[index];
        index += 1;
        // VERA: a player's House the computer plays for them sides with the
        // player: no computer's ally here, and turned on like a human's.
        if !houses.get(&owner).is_some_and(|house| {
            !house.is_defeated()
                && !house.is_controlled_by_human(session.rule_policy())
                && house.stand_in().is_none()
        }) {
            continue;
        }
        let mut peer_index = 0;
        while peer_index < houses.order().len() {
            let other = houses.order()[peer_index];
            peer_index += 1;
            let Some(peer) = houses.get(&other).filter(|peer| !peer.is_defeated()) else {
                continue;
            };
            // Itself too: CanAlly refuses it.
            let maps = Some(&mut maps);
            if peer.is_controlled_by_human(session.rule_policy()) || peer.stand_in().is_some() {
                make_enemy_with(
                    playfield_bounds,
                    playfield_size_height,
                    object_placement_scope.depth(),
                    &mut *substrate,
                    interner,
                    session,
                    &mut *fog,
                    &mut *alliances,
                    &mut *sounds,
                    projectiles,
                    teams,
                    &mut *houses,
                    &mut *reveal_viewers,
                    &map.path_grid,
                    &map.resolved_terrain,
                    &map.shared_cell_dummy,
                    &mut *dirty_cells,
                    &mut *power_states,
                    triggers,
                    owner,
                    other,
                    rules,
                    effects,
                    false,
                    maps,
                );
            } else {
                make_ally_with(
                    playfield_bounds,
                    playfield_size_height,
                    substrate,
                    interner,
                    terrain_objects,
                    session,
                    object_placement_scope,
                    fog,
                    alliances,
                    sounds,
                    projectiles,
                    teams,
                    houses,
                    reveal_viewers,
                    map,
                    dirty_cells,
                    power_states,
                    triggers,
                    owner,
                    other,
                    rules,
                    registry,
                    effects,
                    false,
                    maps,
                );
            }
        }
    }
}

/// `Apply_Squad_Alliances @ 0x0069B170`, which Read_Scenario calls after
/// FillInData (`0x00684B45..0x00684B53`). In GameMode 4 it clears
/// FixedAlliance (`0x0069B18A..0x0069B19E`); when both of Start Game
/// Now's clan lists hold a name, each entry gathers every human House
/// (`+0x1EC`) whose name (`+0x15FF4`) matches it under `_stricmp`, in
/// House array order (`0x0069B29B..0x0069B33A`). Each list's Houses then
/// ally every other one in it, unannounced (`0x0069B41E..0x0069B4BE`),
/// and FixedAlliance is set (`0x0069B4DB..0x0069B4E5`).
/// GameMode 4 skips Make_Ally's initialization bypass
/// (`0x004F9C1F..0x004F9C28`), so the live tail runs here even while
/// ScenarioInit is held; Can_Ally takes its initialization arm
/// (`0x005015A1`).
/// RESIDUAL: Session+0x688, set beside the flag (`0x0069B4D4`), has no
/// traced reader. Whether the live tail's alliance lines reach the
/// message list at start is not checked.
///
/// Make_Ally's notes wait for the caller, which applies them after the
/// pass. Sim-scale deviation (native applies them inside each Make_Ally):
/// a later pair's walk reads a TarCom its `Assign_Target(NULL)`
/// (`0x004F9C7F..0x004F9D48`) has not cleared yet and leaves the same
/// clear again, which changes nothing: the setter returns at the
/// same-target test (`0x006FCDCC`), and the Infantry one repeats only the
/// first clear's path head and latch writes (`0x0051B201..0x0051B310`).
pub(crate) fn apply_squad_alliances(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &mut ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &mut FogState,
    alliances: &mut crate::sim::house_diplomacy::HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    map: &WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    if session.game_mode() != crate::sim::scenario_session::ScenarioGameMode::Wol {
        return;
    }
    session.set_fixed_alliance(false);
    let lists = session.wol_squad_lists().clone();
    if lists.iter().any(Vec::is_empty) {
        return;
    }
    for list in &lists {
        let mut group = Vec::new();
        for name in list {
            for owner in houses.order() {
                let house = &houses[owner];
                if house.is_human()
                    && house.native_scenario_name().is_some_and(|house_name| {
                        crate::util::native_string::crt_strcmpi(house_name, name).is_eq()
                    })
                {
                    group.push(*owner);
                }
            }
        }
        if group.len() > 1 {
            for &owner in &group {
                for &other in &group {
                    if owner != other {
                        make_ally(
                            playfield_bounds,
                            playfield_size_height,
                            &mut *substrate,
                            interner,
                            terrain_objects,
                            &*session,
                            object_placement_scope,
                            &mut *fog,
                            &mut *alliances,
                            &mut *sounds,
                            projectiles,
                            teams,
                            &mut *houses,
                            &mut *reveal_viewers,
                            map,
                            &mut *dirty_cells,
                            &mut *power_states,
                            triggers,
                            owner,
                            other,
                            rules,
                            registry,
                            &mut FrameEffects::default(),
                            false,
                        );
                    }
                }
            }
        }
    }
    session.set_fixed_alliance(true);
}

impl Simulation {
    /// [`make_ally`] for the trigger actions that ally two houses,
    /// out of line: its owners would widen that recursive caller's frame,
    /// which the 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn make_ally(
        &mut self,
        owner: InternedId,
        other: InternedId,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        announce: bool,
    ) {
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
            registry,
            effects,
            announce,
        )
    }
}

/// `HouseClass::Make_Ally @ 0x004F9B70`. Only the ALLY event passes
/// `announce` (`0x004C6E1E`); Paranoid, the triggers and the launch
/// alliances pass 0.
pub fn make_ally(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &mut FogState,
    alliances: &mut crate::sim::house_diplomacy::HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    map: &WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: InternedId,
    other: InternedId,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    announce: bool,
) {
    make_ally_with(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        session,
        object_placement_scope,
        fog,
        alliances,
        sounds,
        projectiles,
        teams,
        houses,
        reveal_viewers,
        map,
        dirty_cells,
        power_states,
        triggers,
        owner,
        other,
        rules,
        registry,
        effects,
        announce,
        None,
    );
}

/// [`Self::make_ally`], within a Paranoid call walking only `paranoid`'s
/// maps that may change.
fn make_ally_with(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &mut FogState,
    alliances: &mut crate::sim::house_diplomacy::HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    map: &WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: InternedId,
    other: InternedId,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    announce: bool,
    mut paranoid: Option<&mut ParanoidMaps>,
) {
    // Keep the live and initialization arms in this same graph owner.
    if !can_ally(
        object_placement_scope.depth(),
        interner,
        session,
        &*alliances,
        &*houses,
        owner,
        other,
        rules,
    ) {
        return;
    }
    let mut context = crate::sim::world::UninitContext::new(rules).with_effects(effects);
    // 0x004F9B9A. Its write adds `other` to `owner`'s mask. Of the live
    // tail only Paranoid and Assign_Target write state the walks read.
    // Sim-scale deviation (notes wait for the world caller): the
    // Assign_Target(NULL)s below are left as notes, so a make_ally nested
    // in Paranoid reads TarComs they have not cleared yet: it may walk
    // where it could skip (`may_drop_targets`) and leave the same clears
    // again, which change nothing.
    let quiet = paranoid.is_some()
        && !houses
            .get(&owner)
            .is_some_and(|house| house.is_controlled_by_human(session.rule_policy()))
        && !may_drop_targets(&substrate.logic, &substrate.entities, owner);
    let edge_maps = maps_keyed_like(interner, &*houses, other);
    let walks = open_alliance_walks(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope.depth(),
        &mut *substrate,
        interner,
        session,
        &mut *fog,
        &*alliances,
        &mut *houses,
        &*reveal_viewers,
        &map.path_grid,
        &map.resolved_terrain,
        &mut *dirty_cells,
        &mut *power_states,
        triggers,
        paranoid.as_deref_mut(),
        edge_maps,
        quiet,
        context.reborrow(),
    );
    // 0x004F9B9F..0x004F9BB3, then the threat rebuild (0x004F9BB9).
    Simulation::set_ally_bit(
        interner,
        &mut *alliances,
        &mut *reveal_viewers,
        owner,
        other,
        true,
    );
    rebuild_house_spatial_threat(
        &substrate.entities,
        interner,
        session,
        &*alliances,
        &mut *houses,
        map.resolved_terrain.as_ref(),
        owner,
        rules,
    );
    // 0x004F9BBE..0x004F9BEA: the ally's anger is cancelled, which
    // rescans the enemy; 0x004F9BEF..0x004F9BFC: the ally is no enemy.
    let anger = houses
        .get(&owner)
        .and_then(|house| house.grudge_scores().get(&other).copied())
        .unwrap_or(0);
    update_anger_nodes(
        &mut *houses,
        &*alliances,
        interner,
        owner,
        other,
        anger.wrapping_neg(),
        session.rule_policy(),
        rules.ares_form(),
        crate::sim::house_strategy::NearestEnemy::of(rules, map.resolved_terrain.as_ref()),
    );
    if let Some(house) = houses.get_mut(&owner)
        && house.enemy_house() == Some(other)
    {
        house.forget_enemy();
    }
    'live: {
        if object_placement_scope.active() && !session.is_wol_game_mode() {
            // 0x004F9C06..0x004F9C31: ordinary initialization skips the
            // live Paranoid, target and announcement tail. GameMode 4
            // skips this bypass (0x004F9C1F..0x004F9C28), so its live
            // tail runs even while ScenarioInit is held.
            break 'live;
        }
        // 0x004F9C37..0x004F9C7A: a human house allying with a house type
        // that is not MultiplayPassive turns the computers paranoid.
        if session.rule_policy().permits_paranoid_reactions()
            && rules.general.paranoid
            && houses.get(&owner).is_some_and(|house| house.is_human())
            && houses
                .get(&other)
                .is_some_and(|house| !house.multiplay_passive())
        {
            computer_paranoid(
                playfield_bounds,
                playfield_size_height,
                substrate,
                interner,
                terrain_objects,
                session,
                object_placement_scope,
                fog,
                alliances,
                sounds,
                projectiles,
                teams,
                houses,
                reveal_viewers,
                map,
                dirty_cells,
                power_states,
                triggers,
                rules,
                registry,
                context.effects(),
            );
        }
        // 0x004F9C7F..0x004F9D48: in Logic order, each of the house's
        // Technos (As_Techno 0x0040DD70) out of limbo (+0x81) whose
        // target is a Techno of a house it now counts as friendly takes
        // Assign_Target(NULL) (vt+0x3C8), left as a note for the world
        // caller, so Logic stands still during the walk.
        for id in substrate.logic.iter() {
            let Some((entity, core)) = substrate.entities.get_with_core(id) else {
                continue;
            };
            if entity.owner() != owner
                || !entity.is_ai_alive_with(core.status(), core.health())
                || core.status().in_limbo()
            {
                continue;
            }
            let Some(TargetKind::Entity(target)) = core.attack_target().target() else {
                continue;
            };
            if let Some(target_owner) = substrate.entities.get(target).map(|t| t.owner())
                && is_ally_by_object(Some(&*alliances), interner, owner, target_owner)
            {
                let _ = crate::sim::mission::authority::leave_target_represented(
                    &substrate.entities,
                    &mut substrate.call_follow_ups,
                    &substrate.voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    &*alliances,
                    &*houses,
                    map.resolved_terrain.as_ref(),
                    map.overlay_grid.as_ref(),
                    id,
                    None,
                    rules,
                    false,
                );
            }
        }
        announce_alliance(
            interner,
            session,
            &*alliances,
            &mut *sounds,
            &*houses,
            owner,
            other,
            true,
            announce,
        );
    }
    // 0x004F9F46..0x004F9F4F: both arms end in the re-admission bracket.
    close_alliance_walks(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope.depth(),
        &mut *substrate,
        interner,
        session,
        &mut *fog,
        &*alliances,
        projectiles,
        teams,
        &mut *houses,
        &*reveal_viewers,
        &map.path_grid,
        &map.resolved_terrain,
        &map.shared_cell_dummy,
        &mut *dirty_cells,
        &mut *power_states,
        triggers,
        walks,
        paranoid,
        context,
    );
}

/// Whether Make_Ally's live tail may pass one of `owner`'s Technos to
/// Assign_Target (`0x004F9C7F..0x004F9D48`): one out of limbo with a
/// Techno target, whoever owns it.
fn may_drop_targets(logic: &LogicVector, entities: &EntityStore, owner: InternedId) -> bool {
    logic.iter().any(|id| {
        entities.get_with_core(id).is_some_and(|(entity, core)| {
            entity.owner() == owner
                && entity.is_ai_alive_with(core.status(), core.health())
                && !core.status().in_limbo()
                && matches!(core.attack_target().target(), Some(TargetKind::Entity(_)))
        })
    })
}

/// The maps whose alliance reads change when a House's mask gains or
/// loses `house`: each House the graph keys by `house`'s name
/// ([`normalize_house_name`]).
fn maps_keyed_like(
    interner: &StringInterner,
    houses: &Houses,
    house: InternedId,
) -> BTreeSet<InternedId> {
    let key = normalize_house_name(interner.resolve(house));
    houses
        .order()
        .iter()
        .copied()
        .filter(|&peer| normalize_house_name(interner.resolve(peer)) == key)
        .collect()
}

/// `HouseClass::Make_Enemy @ 0x004F9F90`. Only the ALLY event passes
/// `announce` (`0x004C6E08`).
pub fn make_enemy(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &mut crate::sim::house_diplomacy::HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: InternedId,
    other: InternedId,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
    announce: bool,
) {
    make_enemy_with(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        sounds,
        projectiles,
        teams,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        dirty_cells,
        power_states,
        triggers,
        owner,
        other,
        rules,
        effects,
        announce,
        None,
    );
}

/// [`make_enemy`], within a Paranoid call walking only `paranoid`'s
/// maps that may change.
fn make_enemy_with(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &mut crate::sim::house_diplomacy::HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: InternedId,
    other: InternedId,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
    announce: bool,
    mut paranoid: Option<&mut ParanoidMaps>,
) {
    // The current graph/anger writes also run during initialization.
    // Initial saved-mask stores 0x004FA03A/0x004FA0B0 share the map-INI export
    // boundary documented by MakeAlly; they are not a second live graph.
    let (Some(house), Some(other_house)) = (houses.get(&owner), houses.get(&other)) else {
        return;
    };
    // 0x004F9FA9..0x004F9FC9.
    if !session.rule_policy().uses_campaign_diplomacy()
        && (other_house.multiplay_passive() || house.multiplay_passive())
    {
        return;
    }
    let mut context = crate::sim::world::UninitContext::new(rules).with_effects(effects);
    // 0x004F9FD8. Breaking an alliance takes `other` from `owner`'s mask
    // and may take `owner` from `other`'s.
    let mut edge_maps = BTreeSet::new();
    if is_ally_by_object(Some(&*alliances), interner, owner, other) {
        edge_maps = maps_keyed_like(interner, &*houses, other);
        edge_maps.extend(maps_keyed_like(interner, &*houses, owner));
    }
    let walks = open_alliance_walks(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        &*alliances,
        houses,
        &*reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        paranoid.as_deref_mut(),
        edge_maps,
        true,
        context.reborrow(),
    );
    // 0x004F9FDD..0x004F9FE2.
    update_anger_nodes(
        &mut *houses,
        &*alliances,
        interner,
        owner,
        other,
        1,
        session.rule_policy(),
        rules.ares_form(),
        crate::sim::house_strategy::NearestEnemy::of(rules, resolved_terrain.as_ref()),
    );
    // 0x004F9FE7..0x004FA01A: only an alliance is broken.
    if is_ally_by_object(Some(&*alliances), interner, owner, other) {
        Simulation::set_ally_bit(
            interner,
            &mut *alliances,
            &mut *reveal_viewers,
            owner,
            other,
            false,
        );
        rebuild_house_spatial_threat(
            &substrate.entities,
            interner,
            session,
            &*alliances,
            &mut *houses,
            resolved_terrain.as_ref(),
            owner,
            rules,
        );
        // 0x004FA067..0x004FA0DF: the other house breaks its side too, then
        // rescans its enemy: native passes it as both house and peer, and a
        // house holds no anger node of its own.
        let both = is_ally_by_object(Some(&*alliances), interner, other, owner);
        if both {
            Simulation::set_ally_bit(
                interner,
                &mut *alliances,
                &mut *reveal_viewers,
                other,
                owner,
                false,
            );
            rebuild_house_spatial_threat(
                &substrate.entities,
                interner,
                session,
                &*alliances,
                &mut *houses,
                resolved_terrain.as_ref(),
                other,
                rules,
            );
            update_anger_nodes(
                &mut *houses,
                &*alliances,
                interner,
                other,
                other,
                1,
                session.rule_policy(),
                rules.ares_form(),
                crate::sim::house_strategy::NearestEnemy::of(rules, resolved_terrain.as_ref()),
            );
        }
        if !object_placement_scope_active(object_placement_scope_depth) {
            announce_alliance(
                interner,
                session,
                &*alliances,
                &mut *sounds,
                &*houses,
                owner,
                other,
                false,
                announce && both,
            );
        }
    }
    //4FA1DA is shared by changed-edge and no-edge paths.
    close_alliance_walks(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        &*alliances,
        projectiles,
        teams,
        houses,
        &*reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        dirty_cells,
        power_states,
        triggers,
        walks,
        paranoid,
        context,
    );
}

/// The human tail of MakeAlly (`0x004F9D4E..0x004F9F35`) and MakeEnemy
/// (`0x004FA0E4..0x004FA1D5`), outside initialization. Every client
/// prints `TXT_HAS_ALLIED` / `TXT_AT_WAR` with both UI names when the
/// sender is human in a nonzero mode (MakeAlly also needs a target that
/// is not MultiplayPassive). The EVA line depends on the local House, so
/// it is chosen here, at the call, against the graph as it now stands.
/// `voice` is `announce`, and for a break also that both sides broke.
fn announce_alliance(
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    owner: InternedId,
    other: InternedId,
    formed: bool,
    voice: bool,
) {
    let uses_match_diplomacy = !session.rule_policy().uses_campaign_diplomacy();
    let human = houses
        .get(&owner)
        .is_some_and(|house| house.is_controlled_by_human(session.rule_policy()));
    let passive_target = houses
        .get(&other)
        .is_some_and(|house| house.multiplay_passive());
    let line = uses_match_diplomacy && human && (!formed || !passive_target);
    let local = session.current_house();
    let allied = |asker, house| is_ally_by_object(Some(alliances), interner, asker, house);
    // Every voice sits inside the line's gate (0x004F9D72..0x004F9D8D and
    // 0x004FA0EB..0x004FA106 jump past both).
    let eva = match (voice && line, formed, local) {
        (false, _, _) | (_, _, None) => None,
        // 0x004F9E01..0x004F9E85: the alliance is now mutual.
        (true, true, Some(local)) if allied(other, owner) => {
            if local_player_defeated(session, houses) {
                None
            } else if allied(local, other) && allied(local, owner) {
                Some(crate::sim::world::AllianceEva::Formed)
            } else {
                Some(crate::sim::world::AllianceEva::EnemyFormed)
            }
        }
        // 0x004F9E8A..0x004F9F35: one way, only the two Houses hear it.
        (true, true, Some(local)) if local == owner => {
            Some(crate::sim::world::AllianceEva::Requesting)
        }
        (true, true, Some(local)) if local == other => {
            Some(crate::sim::world::AllianceEva::Requested)
        }
        (true, true, _) => None,
        // 0x004FA186..0x004FA1D5.
        (true, false, Some(local)) if local == owner || local == other => {
            Some(crate::sim::world::AllianceEva::Broken)
        }
        (true, false, _) => None,
    };
    if line || eva.is_some() {
        sounds.emit(crate::sim::world::SimSoundEvent::AllianceChanged {
            owner,
            other,
            formed,
            line,
            eva,
        });
    }
}

/// `HouseClass::Can_Ally @ 0x00501540`, including its initialization gate.
fn can_ally(
    object_placement_scope_depth: u32,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    houses: &Houses,
    owner: InternedId,
    other: InternedId,
    rules: &RuleSet,
) -> bool {
    // 0x00501548..0x00501579: itself, or an existing ally.
    if is_ally_by_object(Some(alliances), interner, owner, other) {
        return false;
    }
    let (Some(house), Some(_)) = (houses.get(&owner), houses.get(&other)) else {
        return false;
    };
    // 0x0050157C..0x0050159E: a house type of the `Civilian` side, in a
    // nonzero game mode.
    if !session.rule_policy().uses_campaign_diplomacy()
        && house_type_is_civilian(interner, houses, other, rules)
    {
        return false;
    }
    if object_placement_scope_active(object_placement_scope_depth) {
        // 0x005015A1..0x005015AE precedes the defeated/live-house-count gates.
        return true;
    }
    // 0x005015B1..0x005015BF.
    if house.is_defeated() {
        return false;
    }
    // 0x005015C2..0x00501638: among the live houses whose type is not
    // MultiplayPassive, an alliance that leaves no enemy is refused. The
    // friends among them are the house itself and its allies; the new
    // ally counts whatever its type (0x0050162F).
    let mut live = 0;
    let mut friends = 1;
    for &peer in houses.order() {
        if !houses
            .get(&peer)
            .is_some_and(|peer| !peer.is_defeated() && !peer.multiplay_passive())
        {
            continue;
        }
        live += 1;
        if is_ally_by_object(Some(alliances), interner, owner, peer) {
            friends += 1;
        }
    }
    live != friends
}

impl Simulation {
    /// Write `owner`'s ally bit for `other`.
    fn set_ally_bit(
        interner: &StringInterner,
        house_alliances: &mut HouseAlliances,
        reveal_viewers: &mut RevealViewers,
        owner: InternedId,
        other: InternedId,
        allied: bool,
    ) {
        let owner_key = normalize_house_name(interner.resolve(owner));
        let other_key = normalize_house_name(interner.resolve(other));
        house_alliances.set_ally_bit(owner_key, other_key, allied);
        reveal_viewers.forget();
    }
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "house_diplomacy_tests.rs"]
mod tests;
