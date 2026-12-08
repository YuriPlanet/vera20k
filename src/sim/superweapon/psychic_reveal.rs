//! The Psychic Reveal's launch: `SuperClass::Launch @ 0x006CC390` case 11
//! (`0x006CD70C..0x006CD7E7`).
//!
//! A charged Super (`+0x6F`) takes the target cell's GetCoords (vt+0x48,
//! `0x00486840`: its centre at its ground height, no bridge deck) and calls
//! `MapClass::RevealArea @ 0x005678E0` around it twice, with `[CombatDamage]
//! PsychicRevealRadius=` (`Rules+0xFEC`), the Super's house and no outline,
//! unreveal or line of sight: final 0 (`0x006CD773`), then final 1
//! (`0x006CD79C`) — [`Simulation::reveal_area`]. It then plays
//! `[AudioVisual] PsychicRevealActivateSound=` at the cell's coordinate
//! (`0x006CD7BF`). No EVA line, anim or radar event.
//!
//! RevealArea lifts the centre toward the map's north by the coordinate's
//! height, reveals nothing when the lifted centre is off the map `Size=`
//! diamond, skips cells off it, clamps the radius to 10, and writes the
//! Super's house's map and, under `[AudioVisual] AllyReveal=`, the map of
//! each house that house counts as allied.
//!
//! The local player's tail (`0x006CD7C4..0x006CD7E2`, then the shared
//! `0x006CD51E`) clears the selected Super and drops the queued
//! `EVA_PsychicRevealReady` line; the app does both from the launch event.
//!
//! Evidence: `tools/superweapon_oracle.py` section `psychic_launch` (Unicorn
//! on gamemd.exe: case 11, RevealArea a recorded stub), replayed in
//! `psychic_reveal_tests.rs`; RevealArea's walk and house gate against
//! `tools/spatial_oracle/reveal_area.py` in `vision/reveal_area_tests.rs`.
//!
//! RESIDUAL: a negative `PsychicRevealRadius=` indexes before RevealArea's
//! count table natively; VERA reveals nothing. No retail value is negative.
//!
//! Ledger: no Scenario draws, timer writes or detach calls.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, sim/vision, sim/world.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

#[cfg(all(test, tests_sim_superweapon))]
#[path = "psychic_reveal_tests.rs"]
mod tests;

use crate::map::resolved_terrain::NativeAllocatedCellCursor;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::allocated_map_cells;
use crate::sim::world::apply_reveal_map_cell;
use crate::sim::world::fog_viewers;
use crate::sim::world::map_size_diamond;
use crate::sim::world::next_allocated_map_cell_of;
use crate::sim::world::reveal_area;
use crate::sim::world::reveal_notifies_viewer;
use crate::sim::world::sight_reveal_config;

/// What [`launch`] called, in the oracle's terms (observation only).
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Observed {
    /// RevealArea's pair of calls: the coordinate and the radius.
    RevealArea([i32; 3], u16),
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Observation only: what [`launch`] called on this thread while a test
    /// holds `Some`.
    static OBSERVED: std::cell::RefCell<Option<Vec<Observed>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
fn observe(call: Observed) {
    OBSERVED.with(|log| {
        if let Some(log) = log.borrow_mut().as_mut() {
            log.push(call);
        }
    });
}

/// Launch case 11 for `owner`'s Super of type `sw_type` at (target_rx,
/// target_ry): see the module doc. Returns whether the Super was charged.
pub(crate) fn launch(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    super_weapons: &SuperWeapons,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    target_rx: u16,
    target_ry: u16,
    sw_type: InternedId,
) -> bool {
    if !super::is_charged(super_weapons, owner, sw_type) {
        return false;
    }
    let ground = crate::sim::projectile::cell_ground_coord(terrain, target_rx, target_ry);
    let coord = [ground.x, ground.y, ground.z];
    let radius = rules
        .general
        .psychic_reveal_radius
        .clamp(0, i32::from(u16::MAX)) as u16;
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::RevealArea(coord, radius));
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    let viewers = vision::direct_reveal_viewers(
        alliances.as_map(),
        owner,
        &config,
        interner,
        &fog_viewers(session, &*houses, reveal_viewers),
    );
    for final_pass in [false, true] {
        let _ = reveal_area(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            &viewers,
            (target_rx, target_ry),
            coord[2],
            radius,
            None,
            final_pass,
            &config,
            crate::sim::world::UninitContext::new(rules),
            crate::sim::vision::MapRevealProjection::Transient,
            session.current_house(),
        );
    }
    // `0x006CD717..0x006CD737`, `0x006CD7A1..0x006CD7BF`: the cue plays at
    // the cell's GetCoords, the reveal's own centre.
    sounds.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world: ground.into(),
    });
    true
}

/// Ares SW_PsychicReveal::Activate (10075150), hooked at 6CC390: on a
/// charged Super, project the target (including a bridge deck) to the ground
/// plane and map the eligible viewers' cells twice. The common Ares launch
/// owns presentation, charge and cleanup. No RNG or lasting sight source.
pub(super) fn ares_launch(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<NativeAllocatedCellCursor>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    super_weapons: &SuperWeapons,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    target: (u16, u16),
) {
    if !super::is_charged(super_weapons, owner, sw_type) {
        return;
    }
    let Some(metadata) = rules.super_weapon_metadata(&sw.id) else {
        return;
    };
    let (width, height) = metadata
        .launch()
        .range_or_radius(rules.general.psychic_reveal_radius.min(10));
    let center = vision::conceal_area_centre(super::deck_coords(resolved_terrain, target));
    // 100751A1 also admits a radar spy through RadarVisibleTo (+0x54E4).
    // Its House state is the shared residual documented in sim::spy_infiltration.
    let local = session.current_house();
    let viewers: Vec<_> = vision::direct_reveal_viewers(
        alliances.as_map(),
        owner,
        &sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules),
        interner,
        &fog_viewers(session, &*houses, reveal_viewers),
    )
    .into_iter()
    .map(|viewer| {
        (
            viewer,
            reveal_notifies_viewer(session, &*houses, viewer, local),
        )
    })
    .collect();
    if viewers.is_empty() {
        return;
    }

    // RevealHelper 100692D5..10069315 and 10069480: competitive LAN/WOL
    // modes leave three map-relative cells hidden; cooperative vt+4 is true.
    let size = map_size_diamond(playfield_bounds, playfield_size_height);
    let excluded = size
        .filter(|_| {
            session.execution_topology().is_lockstep()
                && session.rule_policy().ares_psychic_reveal_exclusions()
        })
        .map(|(w, h)| [(7, w + 5), (13, w + 11), (h + 13, w + h - 15)]);
    let mut context = crate::sim::world::UninitContext::new(rules);
    for final_pass in [false, true] {
        if width < 0.0 {
            // 10075024..100750CB uses the shared Reset/Next allocated-cell
            // cursor, so discoveries may affect its next step.
            let mut cells = allocated_map_cells(
                playfield_bounds,
                playfield_size_height,
                &*fog,
                resolved_terrain,
                &mut *native_allocated_cell_cursor_slot,
                &context,
            );
            while let Some(cell) = next_allocated_map_cell_of(
                playfield_bounds,
                playfield_size_height,
                resolved_terrain,
                &mut *native_allocated_cell_cursor_slot,
                &mut cells,
                &context,
            ) {
                ares_reveal_cell(
                    object_placement_scope_depth,
                    occupancy,
                    &mut *entities,
                    &mut *discovery_follow_ups,
                    interner,
                    session,
                    &mut *fog,
                    &mut *houses,
                    resolved_terrain,
                    &mut *dirty_cells,
                    &mut *power_states,
                    triggers,
                    cell,
                    &mut context,
                    size,
                    excluded,
                    &viewers,
                    final_pass,
                );
            }
        } else {
            let (cx, cy) = (i32::from(center.0), i32::from(center.1));
            // 10074E40: a positive truncated width and height form a
            // rectangle. Otherwise 10074C90 visits a radius in row order,
            // and 10074DE4 excludes the exact circumference. Bound all
            // visits to stored cells, even for an infinite authored radius.
            let (left, top, right, bottom) = if height > 0 {
                if !(1.0..2147483648.0).contains(&width) {
                    return;
                }
                let w = width as i32;
                let left = cx - w / 2;
                let top = cy - height / 2;
                (left, top, left + w, top + height)
            } else {
                let radius = width.ceil() as i32;
                (
                    cx.saturating_sub(radius),
                    cy.saturating_sub(radius),
                    cx.saturating_add(radius).saturating_add(1),
                    cy.saturating_add(radius).saturating_add(1),
                )
            };
            let radius_sq = f64::from(width) * f64::from(width);
            for y in top.max(0)..bottom.min(i32::from(fog.height())) {
                for x in left.max(0)..right.min(i32::from(fog.width())) {
                    let Some(terrain) = resolved_terrain else {
                        return;
                    };
                    let Some(index) = terrain.native_fixed_cell_index(x as i16, y as i16) else {
                        continue;
                    };
                    let (x, y) = terrain
                        .native_cell_coord(crate::map::cell_index::NativeCellIdentity::Real(index));
                    let dx = f64::from(i32::from(x) - cx);
                    let dy = f64::from(i32::from(y) - cy);
                    if height > 0 || dx * dx + dy * dy < radius_sq {
                        ares_reveal_cell(
                            object_placement_scope_depth,
                            occupancy,
                            &mut *entities,
                            &mut *discovery_follow_ups,
                            interner,
                            session,
                            &mut *fog,
                            &mut *houses,
                            resolved_terrain,
                            &mut *dirty_cells,
                            &mut *power_states,
                            triggers,
                            (x as u16, y as u16),
                            &mut context,
                            size,
                            excluded,
                            &viewers,
                            final_pass,
                        );
                    }
                }
            }
        }
    }
}

/// One cell of [`ares_launch`]'s pass: each viewer's map reveals it unless
/// the map's diamond leaves it out or it is one of the `excluded` cells.
fn ares_reveal_cell(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    cell: (u16, u16),
    context: &mut crate::sim::world::UninitContext<'_>,
    size: Option<(i32, i32)>,
    excluded: Option<[(i32, i32); 3]>,
    viewers: &[(InternedId, bool)],
    final_pass: bool,
) {
    let (x, y) = (i32::from(cell.0), i32::from(cell.1));
    if size.is_some_and(|(w, h)| {
        !crate::map::playfield::size_diamond_contains(w, h, (cell.0 as i16, cell.1 as i16))
    }) || excluded.is_some_and(|cells| cells.contains(&(x, y)))
    {
        return;
    }
    for &(viewer, notify) in viewers {
        let _seat = crate::sim::world::seat_map_walk(
            session,
            &*houses,
            context.terrain().or(terrain),
            viewer,
        );
        apply_reveal_map_cell(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            viewer,
            cell,
            final_pass,
            vision::MapRevealProjection::Transient,
            notify,
            context.reborrow(),
        );
    }
}
