//! Bridge damage orchestrator — 4-path dispatcher + cascade consumers.
//!
//! Each area-damage continuation calls this owner synchronously after its
//! receivers and before returning to the bullet's animation/cluster tail.
//! The four native admission blocks run in fixed order, selecting drivers from
//! live state. Every driver publishes synchronously through the live host.
//! Debris uses the shared AnimClass lifecycle;
//! tagged collapse notification remains a required dependency.
//!
//! ## Dependency rules
//! Same as sim/world: depends on sim/bridge_state, sim/rng, rules/, map/;
//! never render / ui / audio / net.

use crate::sim::world::FrameEffects;
use std::collections::BTreeSet;

#[path = "bridge_damage_dispatch.rs"]
pub mod damage_dispatch;
pub use damage_dispatch::BridgeDamageDrivers;
pub(super) use damage_dispatch::PendingBridgeCells;
pub(super) use damage_dispatch::dispatch_event;
pub use damage_dispatch::{LiveCells, PendingBridgeCell};

#[path = "bridge_moving_collapse.rs"]
pub mod moving_collapse;

#[path = "bridge_ground.rs"]
mod ground_fallout;

#[path = "bridge_publication.rs"]
pub mod live_publication;

/// Rebuild the derived bridge record vector after a crate overlay mark batch.
/// Returns true only when the records or their source size change, so callers do
/// not force a navigation rebuild for an ordinary crate that left every
/// bridge endpoint untouched.
pub fn refresh_bridge_runtime_after_crate_mark(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state_slot: &mut Option<BridgeRuntimeState>,
) -> bool {
    let Some((destroyable, bridge_strength)) = bridge_state_slot
        .as_ref()
        .map(|state| (state.is_destroyable(), state.bridge_strength()))
    else {
        return false;
    };
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let (Some(bounds), Some(size_height)) = (playfield_bounds, playfield_size_height) else {
        return false;
    };
    let bridges = BridgeRuntimeState::from_resolved_terrain_with_map_size(
        terrain,
        destroyable,
        bridge_strength,
        (bounds.base, size_height),
    );
    let unchanged = bridge_state_slot.as_ref().is_some_and(|current| {
        current.endpoint_records() == bridges.endpoint_records()
            && current.native_zone_source_size() == bridges.native_zone_source_size()
    });
    if unchanged {
        return false;
    }
    crate::sim::world::install_bridge_runtime(bridge_state_slot, bridges);
    true
}

/// A bridge image can change the local deck without changing any endpoints.
/// Always publish those cells to navigation. A tunnel or bridge tile touched
/// by an ordinary crate only needs publication if the scan finds a change.
pub(super) fn refresh_bridges_after_crate_regeneration(
    bounds: Option<PlayfieldBounds>,
    size_height: Option<i32>,
    terrain: &ResolvedTerrainGrid,
    grid: &crate::sim::overlay_grid::OverlayGrid,
    bridge_state: &mut Option<BridgeRuntimeState>,
) -> bool {
    let tunnel = crate::rules::terrain_rules::LandType::Tunnel.as_index();
    let mut scan_endpoints = false;
    let mut deck_changed = false;
    for &(rx, ry) in grid.pending_dirty_cells() {
        if grid
            .cell(rx, ry)
            .overlay_id
            .is_some_and(crate::rules::overlay_types::is_bridge_overlay_index)
        {
            deck_changed = true;
            break;
        }
        if let Some(cell) = terrain.cell(rx, ry) {
            if cell.bridge_facts.has_structural_bridge() {
                deck_changed = true;
                break;
            }
            scan_endpoints |= cell.base_land_type == tunnel
                || cell.land_type == tunnel
                || terrain.high_bridge_tile_offset(cell).is_some();
        }
    }
    if !scan_endpoints && !deck_changed {
        return false;
    }
    let records_changed =
        refresh_bridge_runtime_after_crate_mark(bounds, size_height, Some(terrain), bridge_state);
    deck_changed || records_changed
}

pub use live_publication::repair_from_engineer;

#[cfg(test)]
pub(super) use live_publication::{ready_engineer, ready_repair_fixture, repair_frame};

use crate::map::bridge_facts::{BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_STRUCTURAL};
use crate::map::bridge_rim_tiles::HighBridgeRimTiles;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
#[cfg(test)]
use crate::sim::anim_class::AnimStore;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::bridge_state::ramp_repair::{self, Family as HutBridgeFamily};
use crate::sim::bridge_state::{Axis, BridgeDamageEvent, DispatchPath};
use crate::sim::bridge_state::{ordinary, rim};
use crate::sim::cell_rect::NativeStartBounds;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
#[cfg(test)]
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::drop_as_bomb;
use crate::sim::world::trigger_camera::trigger_waypoint_location;
use crate::sim::{intern::InternedId, rng::SimRng};
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, LEPTONS_PER_LEVEL};
use crate::util::native_random::unit_draw_threshold;
use crate::util::native_x87::{NativeF64Bits, X87Chop53};

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "bridge_debris_tests.rs"]
mod debris_tests;

/// Apply bridge inputs through the four native admission blocks.
///
/// Per-event behavior:
/// 1. Outer gate: if `SpecialFlags::DestroyableBridges` is clear, bail
///    early — bridges are immune.
/// 2. For each event, evaluate paths in fixed order
///    concrete/wood admission, then low/high direct-overlay admission.
/// 3. For each matching path, run the per-path RNG gate against
///    BridgeStrength (`damage > rand(1..=BridgeStrength)`). IonCannon
///    bypasses the gate.
/// 4. State-machine paths get up to 3 retries when the warhead is
///    IonCannon (4 attempts total). Direct-overlay paths are single-shot.
/// 5. All four blocks run against live post-callback state, even after a
///    prior block succeeds. Successful calls detach the targeted cell.
///
/// Returns `true` if any driver collapsed a span. Callers use this to signal
/// `TickResult.bridge_state_changed`, the frame's end rebuild of the
/// projection. Each driver runs its own cascade (fallout, rim, zones)
/// synchronously and publishes its navigation itself.
#[cfg(any(test, feature = "test-support"))]
pub fn apply_bridge_damage_events(
    sim: &mut Simulation,
    rules: &RuleSet,
    events: &[BridgeDamageEvent],
) -> bool {
    let mut frame_effects = crate::sim::world::FrameEffects::default();
    let mut collapsed = false;
    for event in events {
        if let Some(strength) = destroyable_bridge_strength(sim.map.bridge_state.as_ref()) {
            collapsed |=
                damage_dispatch::dispatch_event(sim, event, strength, rules, &mut frame_effects);
        }
    }
    collapsed
}

/// Apply_area_damage's bridge blocks for `events`. Each event's dispatch is
/// the call's last act, so it waits for the caller as a
/// [`CallFollowUp::BridgeDamage`] note; the caller applies them before the
/// rest of Apply_area_damage reads the cells. The notes apply in order, so
/// each event's callbacks finish before another event can enter the live
/// body driver: otherwise its immediate fallout would overtake an earlier
/// event's still-pending direct/head fallout. A collapse ([`dispatch_event`]
/// answers it) tells the frame's end.
///
/// [`CallFollowUp::BridgeDamage`]: crate::sim::world::CallFollowUp::BridgeDamage
pub(crate) fn apply_bridge_damage_events_with_overlay_registry(
    call_follow_ups: &mut CallFollowUps,
    map: &WorldMap,
    events: &[BridgeDamageEvent],
) {
    for event in events {
        apply_one_bridge_damage_event(call_follow_ups, map, event);
    }
}

/// The outer gate's BridgeStrength: `None` while `DestroyableBridges` is
/// clear. Both are fixed when the map loads.
fn destroyable_bridge_strength(bridge_state: Option<&BridgeRuntimeState>) -> Option<i32> {
    bridge_state
        .filter(|state| state.is_destroyable())
        .map(BridgeRuntimeState::bridge_strength)
}

/// `TActionClass::Execute`63 (`0x006DDDC9`) -> DamageAtWaypoint6E0490.
/// Five synchronous AreaDamage489280 visits precede the direct587180 tail.
/// Re-query the waypoint before each visit: an earlier bridge collapse can
/// change the following height. +90 is the waypoint, not the trailing+44.
/// Original dispatch/geometry and NANRCT receiver controls:
/// `tools/spatial_oracle/trigger_damage_at_waypoint.json` (+ metadata).
/// Receiver and bridge state remain with their existing shared owners.
pub(crate) fn damage_at_waypoint(
    sim: &mut Simulation,
    rules: &RuleSet,
    waypoint: i32,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> Option<bool> {
    use crate::sim::combat::{RAD_NO_ATTACKER, world_receiver::apply_area_damage};
    use crate::sim::projectile::ProjectileCoord;

    let warhead = rules.warhead(&rules.bridge_warheads.c4_name)?;
    let warhead_id = sim.interner.intern(&rules.bridge_warheads.c4_name);
    let mut changed = false;
    for (dx, dy) in [(0, 0), (85, 85), (-85, 85), (85, -85), (-85, -85)] {
        let [x, y, z] =
            trigger_waypoint_location(&sim.session, sim.map.resolved_terrain.as_ref(), waypoint)?;
        changed |= apply_area_damage(
            sim,
            rules,
            overlay_registry,
            ProjectileCoord::new(x.wrapping_add(dx), y.wrapping_add(dy), z),
            100,
            warhead,
            true,
            (RAD_NO_ATTACKER, None, warhead_id),
            frame_effects,
        )
        .bridge_state_changed;
    }
    // IsWaypointValid68BD80 gates only the tail, after all five area visits.
    // The retained unset coordinate is zero; the shared session bounds the index.
    if sim.session.waypoint_is_valid(waypoint)
        && let Some(cell) = sim.session.waypoint_cell(waypoint)
    {
        let mut drivers = BridgeDamageDrivers {
            sim,
            rules,
            collapsed: false,
            frame_effects: frame_effects.reborrow(),
        };
        for _ in 0..4 {
            // Waypoints carry no height. Stop after breaking the topmost
            // standing row so repeated hits cannot cascade to the lower span.
            if let Some(broken) = super::elevated_bridges::hit(
                drivers.sim,
                rules,
                (cell.0 as u16, cell.1 as u16),
                None,
                &mut drivers.frame_effects,
            ) {
                drivers.collapsed |= broken;
                if broken {
                    break;
                }
            } else if drivers.apply_damage_to_cell(cell) {
                break;
            }
        }
        changed |= drivers.collapsed;
        // 6E0705..6E077A invalidates a256px tactical rectangle. VERA redraws
        // the whole tactical scene each frame; no retained screen pixels exist.
    }
    Some(changed)
}

fn apply_one_bridge_damage_event(
    call_follow_ups: &mut CallFollowUps,
    map: &WorldMap,
    event: &BridgeDamageEvent,
) {
    // Outer gate + read bridge_strength up front.
    let Some(strength) = destroyable_bridge_strength(map.bridge_state.as_ref()) else {
        return;
    };
    // Every driver publishes its cascade synchronously when the note applies.
    call_follow_ups.push(crate::sim::world::CallFollowUp::BridgeDamage {
        event: *event,
        strength,
    });
}

/// For a test: [`dispatch_bridge_collapse_from_hut_with_overlay_registry`]
/// outside a frame's effects.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn dispatch_bridge_collapse_from_hut(
    sim: &mut Simulation,
    rules: &RuleSet,
    hut_center: (u16, u16),
) -> bool {
    dispatch_bridge_collapse_from_hut_with_overlay_registry(
        sim,
        rules,
        hut_center,
        &mut crate::sim::world::FrameEffects::default(),
    )
}

/// Bridge-collapse dispatch from a `BridgeRepairHut`: a bomb's blast on it or
/// its C4 running out. Chooses low/high from hut-local evidence; a 5x5
/// overlay seed runs the bounded collapse walker, and without one the
/// fallback walk ([`run_hut_fallback`]) damages the bridge through
/// ApplyDamageToCell. Both ordinary overlay families publish Recalc and
/// occupant callbacks synchronously.
///
/// A bridge cell that collapsed, or a fallback that found an anchor (after
/// which native always rebuilds zones), tells the frame's end to rebuild
/// the bridge projection, as an area damage collapse ([`dispatch_event`])
/// does: the native callers read no result. Returns whether it did.
///
/// Caller ensures the hut itself is not damaged — the hut survives the
/// collapse, mirroring the original game's `BridgeRepairHut` death branch.
///
/// `MapClass::DestroyBridge_High_OnHutDeath` 0x00574000 and
/// `DestroyBridge_Low_OnHutDeath` 0x00574C20 — the CABHUT death entry.
/// Concrete callers are `BombClass::Detonate` 0x00438720 (0x00438982)
/// and `BuildingClass::Update` 0x0043FB20 (0x0044031B). The wooden alternatives
/// call574C20 at43896A/440301. The 5x5
/// overlay scan hands its first hit to
/// `MapClass::DestroyBridgeFromCell_Low` 0x00574780 /
/// `_High` 0x005749C0, which classify the anchor overlay into the NS or EW
/// band, walk back up to two cells to the canonical edge anchor, and call
/// the matching `CollapseBridge_*`.
pub fn dispatch_bridge_collapse_from_hut_with_overlay_registry(
    sim: &mut Simulation,
    rules: &RuleSet,
    hut_center: (u16, u16),
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    if let Some(changed) =
        super::elevated_bridges::hut(sim, rules, hut_center, false, frame_effects)
    {
        return changed;
    }
    let scan: Vec<(u16, u16)> = hut_destroy_5x5_scan(hut_center).collect();
    let family = choose_hut_bridge_family(
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &scan,
    );
    if sim.map.bridge_state.is_none() || sim.map.resolved_terrain.is_none() {
        return false;
    }
    let seed_axis = find_destroy_overlay_seed(
        &|x, y| {
            bridge_overlay_at(
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                x,
                y,
            )
        },
        &scan,
        family,
    );
    let mut host = BridgeDamageDrivers {
        sim,
        rules,
        collapsed: false,
        frame_effects: frame_effects.reborrow(),
    };
    let fallback = if let Some((rx, ry, axis)) = seed_axis {
        run_hut_collapse_bounded(&mut host, family, axis, rx, ry);
        HutFallbackExecution::default()
    } else {
        run_hut_fallback(&mut host, family, hut_center)
    };
    let collapsed = host.collapsed;
    let changed = host.publication().finish_hut_fallback(fallback) || collapsed;
    if changed {
        sim.navigation_requests.bridge_changed();
    }
    changed
}

/// Engineer WhatAction's complete Map587410 admission. Each ordinary input
/// producer gets an isolated fallback identity, so hover cadence cannot change
/// simulation state. The query still retains that identity across all nested
/// lookups; the live records and registered TMP metadata remain map-owned.
pub fn bridge_hut_can_repair(sim: &Simulation, hut_center: (u16, u16)) -> bool {
    let Some(terrain) = sim.map.resolved_terrain.as_ref() else {
        return false;
    };
    let records = sim
        .map
        .bridge_state
        .as_ref()
        .map_or(&[][..], |state| state.endpoint_records());
    crate::sim::bridge_state::repair_query::can_repair(
        &crate::map::resolved_terrain::NativeCellQuery::isolated(terrain),
        sim.map.overlay_grid.as_ref(),
        records,
        (hut_center.0 as i16, hut_center.1 as i16),
    )
}

fn hut_destroy_5x5_scan(center: (u16, u16)) -> impl Iterator<Item = (u16, u16)> {
    let (cx, cy) = (center.0 as i32, center.1 as i32);
    (-2..=2i32).flat_map(move |dx| {
        (-2..=2i32).filter_map(move |dy| {
            let nx = cx + dx;
            let ny = cy + dy;
            if nx < 0 || ny < 0 || nx > u16::MAX as i32 || ny > u16::MAX as i32 {
                None
            } else {
                Some((nx as u16, ny as u16))
            }
        })
    })
}

/// Find the first cell in `scan` whose overlay maps to a physical collapse
/// sweep axis for this bridge family.
///
/// This is intentionally separate from `BridgeRuntimeState::*_destroy_overlay_axis`:
/// those helpers classify the per-cell walker/write family, while the hut
/// `CollapseBridge_*` entry walks along the bridge's physical span. The binary
/// dispatcher proves these are opposite for the bridge overlay subranges:
/// `0xCD`/`0x4A` families route to `CollapseBridge_EW_*`, which steps in X.
fn find_destroy_overlay_seed(
    overlay_at: &impl Fn(u16, u16) -> Option<crate::rules::overlay_types::OverlayId>,
    scan: &[(u16, u16)],
    family: HutBridgeFamily,
) -> Option<(u16, u16, Axis)> {
    scan.iter().copied().find_map(|(rx, ry)| {
        let overlay = overlay_at(rx, ry)?;
        let axis = physical_span_axis_for_destroy_overlay(family, overlay)?;
        let seed = canonicalize_hut_destroy_seed(overlay_at, family, (rx, ry), axis)?;
        Some((seed.0, seed.1, axis))
    })
}

fn canonicalize_hut_destroy_seed(
    overlay_at: &impl Fn(u16, u16) -> Option<crate::rules::overlay_types::OverlayId>,
    family: HutBridgeFamily,
    matched: (u16, u16),
    physical_axis: Axis,
) -> Option<(u16, u16)> {
    // `DestroyBridgeFromCell_*` recenters the first hut-scan hit onto the
    // bridge lane before calling the bounded walker. The probes are
    // perpendicular to the physical span: EW walkers probe Y, NS walkers probe X.
    let probe_axis = match physical_axis {
        Axis::EW => Axis::NS,
        Axis::NS => Axis::EW,
    };
    let back_one = step_axis(matched, probe_axis, -1);
    let back_two = step_axis(matched, probe_axis, -2);
    let back_one_in_band = back_one
        .and_then(|(rx, ry)| overlay_at(rx, ry))
        .is_some_and(|overlay| in_bridge_band(family, overlay));
    if !back_one_in_band {
        return step_axis(matched, probe_axis, 1);
    }
    let back_two_in_band = back_two
        .and_then(|(rx, ry)| overlay_at(rx, ry))
        .is_some_and(|overlay| in_bridge_band(family, overlay));
    if back_two_in_band {
        back_one
    } else {
        Some(matched)
    }
}

// Hard cap of the bounded walker: gamemd's `CollapseBridge_*_*` uses
// `local_2c = 4`. See `BRIDGE_COLLAPSE_CHAIN_MECHANISM_GHIDRA_REPORT.md` §4.
const MAX_HUT_SWEEP_STEPS: usize = 4;
const MAX_HUT_ATTEMPTS_PER_STEP: usize = 3;
const NORMALIZED_RNG_MAX_INCLUSIVE: u32 = 0x7FFF_FFFE;
/// A collapsing cell throws debris when its draw passes `[0x007E4F58]`, 0.95
/// (`0x0047DE5D..0x0047DE72`).
const BRIDGE_DEBRIS_OUTER_GATE: u32 = unit_draw_threshold(0.95);
/// The debris adds a MetallicDebris anim when the next draw passes
/// `[0x007E1738]`, 0.5 (`0x0047DF4C..0x0047DF61`).
const BRIDGE_METALLIC_GATE: u32 = unit_draw_threshold(0.5);

/// The CABHUT fallback's own cascade requests.
#[derive(Debug, Default)]
struct HutFallbackExecution {
    /// RebuildZoneConnectivity (0x0056C510) after any anchor was found.
    zones_dirty: bool,
    /// UpdateAdjacentBridges_High (576770) at the ramp cell, which both
    /// twins call (0x005745B4, 0x005751D0).
    rim_cell: Option<(i16, i16)>,
}

fn choose_hut_bridge_family(
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    scan: &[(u16, u16)],
) -> HutBridgeFamily {
    if scan
        .iter()
        .any(|&(rx, ry)| is_low_hut_scan_evidence(terrain, overlays, rx, ry))
    {
        HutBridgeFamily::Low
    } else {
        HutBridgeFamily::High
    }
}

fn is_low_hut_scan_evidence(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    rx: u16,
    ry: u16,
) -> bool {
    bridge_overlay_at(resolved_terrain, overlays, rx, ry)
        .is_some_and(|overlay| ordinary::member(i32::from(overlay), HutBridgeFamily::Low))
        || resolved_terrain
            .and_then(|terrain| terrain.cell(rx, ry))
            .is_some_and(|cell| cell.is_wood_bridge_repair_tile)
}

fn bridge_overlay_at(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    rx: u16,
    ry: u16,
) -> Option<crate::rules::overlay_types::OverlayId> {
    // Every bridge writer publishes CellClass+44 synchronously; hut searches
    // read that authority.
    resolved_terrain.and_then(|terrain| terrain.cell(rx, ry))?;
    overlays?.cell(rx, ry).overlay_id
}

/// The CABHUT death fallback: the tail of
/// `MapClass::DestroyBridge_High_OnHutDeath` 0x00574000 and of its wooden twin
/// 0x00574C20, run when the 5x5 overlay scan finds no seed. On stock maps
/// that is every hut beside a bridgehead rather than over the span.
///
/// 1. Starter and anchor ([`ramp_repair::hut_anchor`], shared with the
///    repair). No starter: return without a zone rebuild (0x00574244).
/// 2. From the anchor, walk direction 6 (starter 0x800) or 0 through the
///    MapClass cell-array rectangle to the first allocated cell
///    [`HighBridgeRimTiles::is_ramp`] accepts, and call ApplyDamageToCell
///    there up to three times until one returns true. No ramp: only the zone
///    rebuild (0x00574465).
/// 3. Walk back from the ramp through live cells to the first one
///    [`HighBridgeRimTiles::is_end`] accepts. Unless its tile is two below the
///    tile base (0x00574551), call ApplyDamageToCell up to three times on the
///    cell one step back toward the ramp. Leaving the rectangle skips this.
/// 4. UpdateAdjacentBridges_High (576770) at the ramp (0x005745B4), then the
///    zone rebuild (0x005745CC): the caller runs both after this returns, the
///    rim refresh and base connectivity run in [`live_publication::finish_hut_fallback`].
fn run_hut_fallback(
    host: &mut BridgeDamageDrivers<'_>,
    family: HutBridgeFamily,
    hut_center: (u16, u16),
) -> HutFallbackExecution {
    let center = (hut_center.0 as i16, hut_center.1 as i16);
    // Err is a 0x100 starter without 0x80 or +0x2C, which faults natively;
    // stamped structural cells always carry +0x2C.
    let Ok(Some((anchor, forward))) = ramp_repair::hut_anchor(
        &mut LiveCells::new(
            host.sim.map.resolved_terrain.as_ref(),
            host.sim.map.overlay_grid.as_ref(),
        ),
        center,
    ) else {
        return HutFallbackExecution::default();
    };
    let sim: &Simulation = host.sim;
    let terrain = sim
        .map
        .resolved_terrain
        .as_ref()
        .expect("bridge damage terrain");
    let tiles = hut_tile_keys(terrain, family);
    let bounds = crate::sim::cell_rect::native_start_bounds_from_session(sim.session(), terrain);
    let Some(ramp) = find_hut_fallback_ramp(terrain, bounds, tiles, anchor, forward) else {
        return HutFallbackExecution {
            zones_dirty: true,
            rim_cell: None,
        };
    };
    apply_hut_damage_retries(host, ramp);

    let terrain = host
        .sim
        .map
        .resolved_terrain
        .as_ref()
        .expect("bridge damage terrain");
    let back = (forward + 4) & 7;
    if let Some((end, tile)) = find_hut_fallback_end(terrain, bounds, tiles, ramp, back)
        && tile.wrapping_sub(tiles.base) != -2
    {
        apply_hut_damage_retries(host, rim::step(end, forward));
    }
    HutFallbackExecution {
        zones_dirty: true,
        rim_cell: Some(ramp),
    }
}

/// The live theater keys with the family's tileset base, absent on synthetic
/// grids without an active theater. Each wooden bridge helper reads
/// g_WoodBridgeSet_TileSetBase 0xABAD1C where its concrete twin reads
/// g_BridgeSet_TileSetBase 0xAA0E28.
fn family_rim_tiles(
    terrain: &ResolvedTerrainGrid,
    family: HutBridgeFamily,
) -> Option<HighBridgeRimTiles> {
    terrain
        .high_bridge_rim_tiles()
        .map(|_| hut_tile_keys(terrain, family))
}

/// The `Bridge*` theater keys both CABHUT tails compare, with the family's
/// base. Grids without an active theater read every key as -1.
fn hut_tile_keys(terrain: &ResolvedTerrainGrid, family: HutBridgeFamily) -> HighBridgeRimTiles {
    let mut keys = terrain
        .high_bridge_rim_tiles()
        .unwrap_or(HighBridgeRimTiles::ABSENT);
    if family == HutBridgeFamily::Low {
        keys.base = terrain.wood_bridge_set_base();
    }
    keys
}

/// The ramp walk (0x00574372..0x00574465). Unallocated cells are stepped
/// over without a lookup.
fn find_hut_fallback_ramp(
    terrain: &ResolvedTerrainGrid,
    bounds: NativeStartBounds,
    tiles: HighBridgeRimTiles,
    mut at: (i16, i16),
    forward: u8,
) -> Option<(i16, i16)> {
    while bounds.contains(at) {
        if let Some(index) = terrain.native_fixed_cell_index(at.0, at.1) {
            let cell = NativeCellIdentity::Real(index);
            if tiles.is_ramp(
                terrain.native_cell_tile_index(cell),
                terrain.native_cell_sub_tile(cell),
            ) {
                return Some(at);
            }
        }
        at = rim::step(at, forward);
    }
    None
}

/// The end walk (0x0057449E..0x0057454B): the end cell and its tile, or
/// `None` when the walk leaves the rectangle first.
fn find_hut_fallback_end(
    terrain: &ResolvedTerrainGrid,
    bounds: NativeStartBounds,
    tiles: HighBridgeRimTiles,
    mut at: (i16, i16),
    back: u8,
) -> Option<((i16, i16), i32)> {
    loop {
        at = rim::step(at, back);
        let cell = terrain.native_cell_identity(at);
        if !bounds.contains(at) {
            return None;
        }
        let tile = terrain.native_cell_tile_index(cell);
        if tiles.is_end(tile, terrain.native_cell_sub_tile(cell), back) {
            return Some((at, tile));
        }
    }
}

/// The fallback's ApplyDamageToCell at `target`, up to three times until it
/// returns true (`0x0057447A..0x00574490`, `0x00574591..0x005745A7`; the
/// wooden twin's `0x0057509F`, `0x005751B6`).
fn apply_hut_damage_retries(host: &mut BridgeDamageDrivers<'_>, target: (i16, i16)) {
    for _ in 0..MAX_HUT_ATTEMPTS_PER_STEP {
        if host.apply_damage_to_cell(target) {
            break;
        }
    }
}

fn physical_span_axis_for_destroy_overlay(
    family: HutBridgeFamily,
    overlay: crate::rules::overlay_types::OverlayId,
) -> Option<Axis> {
    let walker_axis = ordinary::axis(i32::from(overlay), family)?;
    match walker_axis {
        Axis::NS => Some(Axis::EW),
        Axis::EW => Some(Axis::NS),
    }
}

fn step_axis(pos: (u16, u16), axis: Axis, dir: i16) -> Option<(u16, u16)> {
    let (rx, ry) = pos;
    match axis {
        Axis::EW => {
            let next = rx as i32 + dir as i32;
            (0..=u16::MAX as i32)
                .contains(&next)
                .then_some((next as u16, ry))
        }
        Axis::NS => {
            let next = ry as i32 + dir as i32;
            (0..=u16::MAX as i32)
                .contains(&next)
                .then_some((rx, next as u16))
        }
    }
}

/// Measure the full contiguous span before damaging it. Signed division
/// chooses the nearer middle cell on even spans. Sweep toward the longer
/// side (positive on a tie), up to four steps and three attempts per step.
fn run_hut_collapse_bounded(
    host: &mut BridgeDamageDrivers<'_>,
    family: HutBridgeFamily,
    axis: Axis,
    seed_rx: u16,
    seed_ry: u16,
) {
    let seed = (seed_rx, seed_ry);
    let back = measure_extent(
        host.sim.map.resolved_terrain.as_ref(),
        host.sim.map.overlay_grid.as_ref(),
        family,
        seed,
        axis,
        -1,
    );
    let fwd = measure_extent(
        host.sim.map.resolved_terrain.as_ref(),
        host.sim.map.overlay_grid.as_ref(),
        family,
        seed,
        axis,
        1,
    );
    let step: i16 = if fwd < back { -1 } else { 1 };
    let bias = (back as i32 - fwd as i32) / 2;
    let Some(mut cur) = step_axis_by(seed, axis, -bias) else {
        return;
    };
    for _ in 0..MAX_HUT_SWEEP_STEPS {
        spawn_hut_walker_pre_destroy_effects(host, family, axis, cur);
        let direct = match family {
            HutBridgeFamily::Low => DispatchPath::LowDirect,
            HutBridgeFamily::High => DispatchPath::HighDirect,
        };
        for _ in 0..MAX_HUT_ATTEMPTS_PER_STEP {
            if host.run((cur.0 as i16, cur.1 as i16), direct) {
                break;
            }
        }
        let Some(next) = step_axis(cur, axis, step) else {
            break;
        };
        let Some(overlay) = bridge_overlay_at(
            host.sim.map.resolved_terrain.as_ref(),
            host.sim.map.overlay_grid.as_ref(),
            next.0,
            next.1,
        ) else {
            break;
        };
        if !in_bridge_band(family, overlay) {
            break;
        }
        cur = next;
    }
}

fn spawn_hut_walker_pre_destroy_effects(
    host: &mut BridgeDamageDrivers<'_>,
    family: HutBridgeFamily,
    physical_axis: Axis,
    center: (u16, u16),
) {
    if host.sim.bridge_explosions.is_empty() {
        return;
    }
    let Some(overlay) = bridge_overlay_at(
        host.sim.map.resolved_terrain.as_ref(),
        host.sim.map.overlay_grid.as_ref(),
        center.0,
        center.1,
    ) else {
        return;
    };
    if overlay == hut_walker_terminal_cap(family, physical_axis) {
        return;
    }
    let perpendicular = match physical_axis {
        Axis::EW => Axis::NS,
        Axis::NS => Axis::EW,
    };
    for delta in [-1, 0, 1] {
        if let Some((rx, ry)) = step_axis(center, perpendicular, delta) {
            //57538A/5756AC (wood) and5759EC/575D1E (concrete) use
            // ground Level*104, without a deck offset.
            let z = host
                .sim
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(rx, ry)
                .map(|c| c.level)
                .unwrap_or(0);
            let rules = host.rules;
            spawn_walker_bridge_explosion(
                host.sim.object_placement_scope_depth(),
                &mut host.sim.substrate,
                &mut host.sim.interner,
                &mut host.sim.terrain_objects,
                &host.sim.ore_growth_config,
                &mut host.sim.ore_growth_state,
                &host.sim.session,
                &mut host.sim.scenario_rng,
                &mut host.sim.native_unique_ids,
                &mut host.sim.lifecycle_test_events,
                &mut host.sim.sound_events,
                &mut host.sim.projectiles,
                &mut host.sim.map.resolved_terrain,
                &host.sim.map.shared_cell_dummy,
                &mut host.sim.map.overlay_grid,
                &mut host.sim.map.smudge_grid,
                &host.sim.bridge_explosions,
                &mut host.sim.dirty_cells,
                &mut host.sim.alpha_shapes,
                rules,
                rx,
                ry,
                z,
            );
        }
    }
}

fn hut_walker_terminal_cap(
    family: HutBridgeFamily,
    physical_axis: Axis,
) -> crate::rules::overlay_types::OverlayId {
    match (family, physical_axis) {
        (HutBridgeFamily::High, Axis::EW) => 0xE7,
        (HutBridgeFamily::High, Axis::NS) => 0xE8,
        (HutBridgeFamily::Low, Axis::EW) => 0x64,
        (HutBridgeFamily::Low, Axis::NS) => 0x65,
    }
}

/// Only adjacent overlays of the same family count. Both directions omit
/// the first miss, which cancels out of the midpoint and direction tests.
fn measure_extent(
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    family: HutBridgeFamily,
    seed: (u16, u16),
    axis: Axis,
    dir: i16,
) -> u32 {
    let Some(grid) = terrain else {
        return 0;
    };
    let limit = match axis {
        Axis::EW => grid.width(),
        Axis::NS => grid.height(),
    };
    let mut count: u32 = 0;
    let mut cur = seed;
    for _ in 0..limit {
        let Some(next) = step_axis(cur, axis, dir) else {
            break;
        };
        let Some(overlay) = bridge_overlay_at(terrain, overlays, next.0, next.1) else {
            break;
        };
        if !in_bridge_band(family, overlay) {
            break;
        }
        count += 1;
        cur = next;
    }
    count
}

fn in_bridge_band(
    family: HutBridgeFamily,
    overlay: crate::rules::overlay_types::OverlayId,
) -> bool {
    ordinary::member(i32::from(overlay), family)
}

/// Multi-cell axial step. Saturates to u16 bounds — out-of-map → None.
fn step_axis_by(pos: (u16, u16), axis: Axis, delta: i32) -> Option<(u16, u16)> {
    let (rx, ry) = pos;
    match axis {
        Axis::EW => {
            let next = rx as i32 + delta;
            (0..=u16::MAX as i32)
                .contains(&next)
                .then_some((next as u16, ry))
        }
        Axis::NS => {
            let next = ry as i32 + delta;
            (0..=u16::MAX as i32)
                .contains(&next)
                .then_some((rx, next as u16))
        }
    }
}

/// Test entry for an already-cleared cell using the ordinary probe: the
/// ground receivers, then the rest of the fallout, as
/// `LivePublication::fallout` runs them.
#[cfg(test)]
pub(super) fn blow_up_bridge_cell_fallout(
    sim: &mut Simulation,
    rules: &RuleSet,
    rx: u16,
    ry: u16,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    kill_ground_occupants_at(sim, rules, rx, ry, overlay_registry, frame_effects);
    publish_bridge_cell_fallout(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.houses,
        &mut sim.map,
        &sim.bridge_explosions,
        &sim.metallic_debris,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &mut sim.alpha_shapes,
        &sim.trigger_runtime,
        rules,
        PendingBridgeCell {
            point: (rx as i16, ry as i16),
            corrected_deck_level: None,
        },
        frame_effects,
    );
}

/// The deck pass and debris RNG of a collapsed cell's fallout, after its
/// ground receivers: the caller runs [`kill_ground_occupants_at`] at the
/// same cell right before this.
fn publish_bridge_cell_fallout(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    houses: &mut Houses,
    map: &mut WorldMap,
    bridge_explosions: &Vec<crate::sim::intern::InternedId>,
    metallic_debris: &Vec<crate::sim::intern::InternedId>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    alpha_shapes: &mut AlphaShapes,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    collapse: PendingBridgeCell,
    frame_effects: &mut FrameEffects<'_>,
) {
    let (rx, ry) = (collapse.point.0 as u16, collapse.point.1 as u16);
    drop_in_bridge_deck_entities(
        playfield_bounds,
        object_placement_scope.depth(),
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        &mut map.zone_grid,
        &mut map.path_grid,
        &map.structure_navigation_cells,
        &mut map.resolved_terrain,
        &mut map.overlay_grid,
        power_states,
        triggers,
        rx,
        ry,
        super::UninitContext::new(rules).with_effects(frame_effects),
    );
    //47DDD5..47DE2B publishes after ground/deck receivers, before debris
    //draws/constructors. Direct callers also leave pending entries for save;
    //only Map587180 owns the clear/consume bracket.
    map.pending_bridge_collapses.append(collapse);
    let mut one_cell = BTreeSet::new();
    one_cell.insert((rx, ry));
    spawn_bridge_debris(
        object_placement_scope.depth(),
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        &mut map.resolved_terrain,
        &map.shared_cell_dummy,
        &mut map.overlay_grid,
        &mut map.smudge_grid,
        bridge_explosions,
        metallic_debris,
        dirty_cells,
        alpha_shapes,
        rules,
        &one_cell,
        collapse.corrected_deck_level,
    );
}

/// `CellClass::BlowUpBridge @ 0x0047DDAE`: every ground occupant takes
/// `ReceiveDamage` (`+0x16C`) with its own HP and `C4Warhead=`, so the kill
/// runs the normal death branch including `Death_Announcement` (`+0x3B8`).
pub(super) fn kill_ground_occupants_at(
    sim: &mut Simulation,
    rules: &RuleSet,
    rx: u16,
    ry: u16,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    ground_fallout::apply(sim, rules, overlay_registry, rx, ry, frame_effects);
}

/// CellClass::BlowUpBridge47DD70 after its ground/deck receiver passes.
/// Constructor/Start completes before the sibling explosion's delay/index
/// draws. Native comparisons: tools/spatial_oracle/bridge_debris_producer.
fn spawn_bridge_debris(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    bridge_explosions: &Vec<crate::sim::intern::InternedId>,
    metallic_debris: &Vec<crate::sim::intern::InternedId>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    cells: &BTreeSet<(u16, u16)>,
    retained_deck_level: Option<i16>,
) {
    let explosion_count = bridge_explosions.len() as u32;
    let metallic_count = metallic_debris.len() as u32;
    if explosion_count == 0 {
        return;
    }
    for &(rx, ry) in cells {
        let outer_draw = rng.next_range_u32_inclusive(0, NORMALIZED_RNG_MAX_INCLUSIVE);
        if outer_draw >= BRIDGE_DEBRIS_OUTER_GATE {
            continue;
        }
        // 47DE78..47DEB6 reads signed Cell.Level and adds416 unconditionally,
        // including after SetBridgeDirection has removed structural flags.
        let level = resolved_terrain
            .as_ref()
            .map(|terrain| terrain.collapse_animation_level(rx as i16, ry as i16))
            .unwrap_or(0);
        let z = retained_deck_level.map_or_else(
            || i32::from(level) * LEPTONS_PER_LEVEL as i32 + BRIDGE_DECK_HEIGHT_LEPTONS,
            |deck| i32::from(deck) * LEPTONS_PER_LEVEL as i32,
        );
        let coord = bridge_jittered_coord(&mut *rng, (rx as i16, ry as i16), z);
        let metallic_draw = rng.next_range_u32_inclusive(0, NORMALIZED_RNG_MAX_INCLUSIVE);
        if metallic_draw < BRIDGE_METALLIC_GATE && metallic_count > 0 {
            let slot = rng.next_range_u32(metallic_count) as usize;
            let spawn = bridge_anim_spawn(metallic_debris[slot], coord, 0);
            construct_bridge_anim(
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                rng,
                native_unique_ids_slot,
                lifecycle_test_events,
                sounds,
                projectiles,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                alpha_shapes,
                rules,
                spawn,
                None,
            );
        }
        // Native does not guard an empty MetallicDebris vector before indexing.
        // Rust safely skips that invalid-list spawn; no successful native
        // construction equivalence is claimed for this authored input.
        let delay = rng.next_range_u32_inclusive(1, 5) as u16;
        let slot = rng.next_range_u32(explosion_count) as usize;
        let spawn = bridge_anim_spawn(bridge_explosions[slot], coord, delay);
        construct_bridge_anim(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            spawn,
            None,
        );
    }
}

const BRIDGE_ANIM_DRAW_FLAGS: u32 = 0x600;

struct BridgeAnimSpawn {
    descriptor: crate::sim::components::AnimClassSpawnDescriptor,
    coord: AnimWorldCoord,
}

/// Both native bridge producers pass loop1/flags600/ZAdjust0/reverse0.
/// Exact world coordinates remain authoritative; descriptor cell fields are
/// only compatibility projections and cannot represent negative Cell levels.
fn bridge_anim_spawn(type_name: InternedId, coord: AnimWorldCoord, delay: u16) -> BridgeAnimSpawn {
    let (rx, ry, sub_x, sub_y, level) = coord.to_cell_sub_z();
    BridgeAnimSpawn {
        descriptor: crate::sim::components::AnimClassSpawnDescriptor {
            delay,
            loop_count: 1,
            draw_flags: BRIDGE_ANIM_DRAW_FLAGS,
            z_adjust: 0,
            reverse: false,
            ..crate::sim::components::AnimClassSpawnDescriptor::new(
                type_name, rx, ry, sub_x, sub_y, level,
            )
        },
        coord,
    }
}

fn construct_bridge_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    spawn: BridgeAnimSpawn,
    houses: Option<&crate::sim::houses::Houses>,
) {
    if let Err(error) = spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        spawn.descriptor,
        spawn.coord,
        houses,
    ) {
        // The loader binds both resolved lists, including registered types
        // without ART such as retail's truncated final MetallicDebris token D.
        log::warn!("bridge anim did not construct: {error}");
    }
}

/// One walker explosion: two jitter draws, the `RandomRanged(1, 5)` start
/// delay, then the slot, in that order (`0x00575540`, `0x00575BA0`).
///
/// Construct before the next cell's draws and before the live damage receiver:
/// wood575481/5757A3 and the concrete575870/575BA0 walkers call421EA0
/// inside the three-cell loop, ahead of57BAA0/57CCF0. Constructor draws and native IDs
/// therefore precede those of any dying occupant.
fn spawn_walker_bridge_explosion(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    bridge_explosions: &Vec<crate::sim::intern::InternedId>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    rx: u16,
    ry: u16,
    z: u8,
) {
    if bridge_explosions.is_empty() {
        return;
    }
    let coord = bridge_jittered_coord(
        &mut *rng,
        (rx as i16, ry as i16),
        i32::from(z as i8) * LEPTONS_PER_LEVEL as i32,
    );
    let delay = rng.next_range_u32_inclusive(1, 5) as u16;
    let slot = rng.next_range_u32(bridge_explosions.len() as u32) as usize;
    construct_bridge_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        bridge_anim_spawn(bridge_explosions[slot], coord, delay),
        None,
    );
}

fn bridge_jittered_coord(rng: &mut SimRng, cell: (i16, i16), z: i32) -> AnimWorldCoord {
    let x_draw = rng.next_range_u32_inclusive(0, NORMALIZED_RNG_MAX_INCLUSIVE);
    let y_draw = rng.next_range_u32_inclusive(0, NORMALIZED_RNG_MAX_INCLUSIVE);
    AnimWorldCoord {
        x: bridge_jittered_axis(cell.0, x_draw),
        y: bridge_jittered_axis(cell.1, y_draw),
        z,
    }
}

/// 47DECF..47DEE9 and47DF0D..47DF27 truncate the final absolute coordinate,
/// not the relative jitter. This matters at negative Cell coordinates. Reuse
/// the deterministic native arithmetic owner for the chained multiply/sub/add;
/// a host floating-point expression can change the emitted flight coordinate.
fn bridge_jittered_axis(cell: i16, draw: u32) -> i32 {
    let scale = X87Chop53::load_f64(crate::util::native_random::RANDOM_RANGED_UNIT_SCALE)
        .expect("finite native normalized random scale");
    let half = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3fe0_0000_0000_0000))
        .expect("finite native one-half");
    let normalized = X87Chop53::mul(X87Chop53::load_i32(draw as i32), scale);
    let offset = X87Chop53::mul(X87Chop53::sub(normalized, half), X87Chop53::load_i32(50));
    let center = i32::from(cell) * 256 + 128;
    X87Chop53::ftol_i32_low_masked(X87Chop53::add(offset, X87Chop53::load_i32(center)))
}

/// BlowUpBridge's deck pass (0x0047DDBA..0x0047DDC9): read the selected
/// head after ground callbacks, capture next BEFORE DropIn removes current.
/// Membership owns selection, including retained corpses and non-anchor cells.
fn drop_in_bridge_deck_entities(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &crate::sim::world::StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    rx: u16,
    ry: u16,
    mut context: super::UninitContext<'_>,
) {
    use crate::sim::movement::locomotor::MovementLayer;
    let mut next = substrate
        .occupancy
        .get(rx, ry)
        .and_then(|cell| cell.first_on_layer(MovementLayer::Bridge));
    while let Some(id) = next {
        next = substrate
            .occupancy
            .get(rx, ry)
            .and_then(|cell| cell.next_on_layer(MovementLayer::Bridge, id));
        drop_as_bomb(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            id,
            context.reborrow(),
        );
    }
}

#[cfg(test)] // shared by test groups
mod tests {
    use super::*;
    use crate::map::bridge_facts::{BRIDGE_FLAG_DESTROYED_OR_RAMP, BRIDGE_FLAG_DIRECTION_ZERO};
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::test_intern;
    use crate::sim::movement::locomotor::{LocomotorState, MovementLayer};
    use crate::sim::occupancy::CellListInsertion;

    /// Write CellClass+44 on each listed cell of `sim`'s overlay grid,
    /// installed over its terrain when absent.
    pub(super) fn seed_bridge_overlay(
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
        cells: &[(u16, u16)],
        overlay: crate::rules::overlay_types::OverlayId,
    ) {
        let terrain = resolved_terrain.expect("seeded terrain");
        let (width, height) = (terrain.width(), terrain.height());
        let grid = overlay_grid
            .get_or_insert_with(|| crate::sim::overlay_grid::OverlayGrid::new(width, height));
        for &(x, y) in cells {
            grid.cell_mut_for_test(x, y).overlay_id = Some(overlay);
        }
    }

    /// A hut-scan overlay reader over the listed CellClass+44 identities.
    fn overlay_lookup(
        cells: &[((u16, u16), crate::rules::overlay_types::OverlayId)],
    ) -> impl Fn(u16, u16) -> Option<crate::rules::overlay_types::OverlayId> + '_ {
        move |x, y| {
            cells
                .iter()
                .find(|(cell, _)| *cell == (x, y))
                .map(|(_, overlay)| *overlay)
        }
    }

    /// Build a single-cell terrain grid where (5,5) is a bridge deck at
    /// `deck_level`, ground level=0, Water below (its land, zone and ground
    /// block). Used to verify DropIn lets deck units survive even with no
    /// walkable ground.
    pub(super) fn water_below_bridge_terrain(deck_level: u8) -> ResolvedTerrainGrid {
        let mut cells = Vec::new();
        for y in 0..=5u16 {
            for x in 0..=5u16 {
                let is_bridge = x == 5 && y == 5;
                let mut cell = ResolvedTerrainCell {
                    has_bridge_deck: is_bridge,
                    bridge_walkable: is_bridge,
                    bridge_transition: is_bridge,
                    bridge_deck_level: if is_bridge { deck_level } else { 0 },
                    ..crate::map::resolved_terrain::test_flat_cell(x, y)
                };
                if is_bridge {
                    let water = crate::rules::terrain_rules::LandType::Water.as_index();
                    cell.land_type = water;
                    cell.base_land_type = water;
                    cell.zone_type = crate::map::resolved_terrain::zone_class::WATER;
                    cell.ground_walk_blocked = true;
                    cell.base_ground_walk_blocked = true;
                    cell.base_build_blocked = true;
                }
                cells.push(cell);
            }
        }
        ResolvedTerrainGrid::from_cells(6, 6, cells)
    }

    /// Build a Drive locomotor on the Bridge layer (mimics `high=true` spawn).
    fn drive_loco_on_bridge() -> LocomotorState {
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.set_layer_for_test(MovementLayer::Bridge);
        loco
    }

    /// Insert a vehicle on the bridge deck at (5,5) with deck_level=3.
    fn spawn_deck_unit(entities: &mut EntityStore) -> u64 {
        let (mut entity, mut hot) = GameEntity::new_at_frame_for_test(
            1,
            5,
            5,
            3,
            64,
            test_intern("Americans"),
            Health::new(256),
            test_intern("MTNK"),
            crate::map::entities::EntityCategory::Unit,
            0,
            5,
            true,
            0,
        );
        hot.status_mut_for_test().set_on_bridge_for_test(true);
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(true);
        entity.locomotor = Some(drive_loco_on_bridge());
        entities.insert_with_hot_for_test(entity, hot);
        1
    }

    /// DropIn (`0x005F4160`) writes no Location: an object falling onto the
    /// deck keeps its Z when the deck goes, and falls on to the ground.
    #[cfg(tests_sim_world_a_b)]
    #[test]
    fn drop_in_keeps_a_falling_objects_z_and_it_falls_to_the_ground() {
        let mut sim = Simulation::new();
        sim.map.resolved_terrain = Some(water_below_bridge_terrain(3));
        let id = spawn_deck_unit(&mut sim.substrate.entities);
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.position.set_exact_z_leptons_for_test(Some(1000));
        entity.set_falling_down_for_test(true);
        sim.substrate.occupancy.add(
            5,
            5,
            id,
            MovementLayer::Bridge,
            None,
            CellListInsertion::PrependNonBuilding,
        );

        drop_in_bridge_deck_entities(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.map.zone_grid,
            &mut sim.map.path_grid,
            &sim.map.structure_navigation_cells,
            &mut sim.map.resolved_terrain,
            &mut sim.map.overlay_grid,
            &mut sim.power_states,
            &sim.trigger_runtime,
            5,
            5,
            super::super::UninitContext::default(),
        );

        let (e, e_status) = sim.substrate.entities.get_with_status(id).unwrap();
        assert!(!e_status.on_bridge());
        assert!(e.is_falling_down());
        assert_eq!(e.position.exact_z_leptons(), Some(1000));
        let mut frames = 0;
        while !sim.advance_fall(
            id,
            -8,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut crate::sim::world::FrameEffects::default(),
        ) {
            frames += 1;
            assert!(frames < 200, "the fall reaches the ground");
        }
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .position
                .exact_z_leptons(),
            Some(0)
        );
    }

    /// Bound synthetic explosion types for the hut-walker fixture.
    fn bridge_explosion_rules() -> crate::rules::ruleset::RuleSet {
        let ini = crate::rules::ini_parser::IniFile::from_str("");
        let mut rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("rules parse");
        let mut art = crate::rules::art_data::ArtRegistry::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(
                "[BRIDGEEXP1]\nTranslucent=yes\n[BRIDGEEXP2]\nTranslucent=yes\n",
            ),
        );
        art.bind_anim_frame_count_for_test("BRIDGEEXP1", 8);
        art.bind_anim_frame_count_for_test("BRIDGEEXP2", 8);
        art.set_anim_sounds_for_test("BRIDGEEXP1", Some("Explosion06"), None);
        art.set_anim_sounds_for_test("BRIDGEEXP2", Some("Explosion07"), None);
        rules.replace_art_registry_for_test(art);
        rules
    }

    fn bridge_explosion_anims<'w>(
        anims: &'w AnimStore,
        bridge_explosions: &'w Vec<crate::sim::intern::InternedId>,
    ) -> Vec<&'w crate::sim::anim_class::AnimObject> {
        anims
            .iter()
            .map(|(_, anim)| anim)
            .filter(|anim| bridge_explosions.contains(&anim.type_id()))
            .collect()
    }

    /// The hut sweep's seed steps along the physical span axis of the
    /// matched overlay range, not the walker family, and canonicalizes along
    /// that axis by its in-band back lanes.
    #[cfg(tests_sim_world_a_b)]
    #[test]
    fn cabhut_seed_canonicalization_follows_in_band_back_lanes() {
        type Case<'a> = (
            &'a [((u16, u16), crate::rules::overlay_types::OverlayId)],
            HutBridgeFamily,
            (u16, u16, Axis),
            &'a str,
        );
        let cases: [Case<'_>; 6] = [
            (
                &[((5, 4), 0xCD), ((5, 5), 0xCD)],
                HutBridgeFamily::High,
                (5, 5, Axis::EW),
                "0xCD high range dispatches to CollapseBridge_EW_High, so the hut sweep must step X; \
                 one in-band back lane and one off-band second back lane keeps the matched cell",
            ),
            (
                &[((4, 5), 0xD6), ((5, 5), 0xD6)],
                HutBridgeFamily::High,
                (5, 5, Axis::NS),
                "0xD6 high range dispatches to CollapseBridge_NS_High, so the hut sweep must step Y",
            ),
            (
                &[((5, 4), 0x4A), ((5, 5), 0x4A)],
                HutBridgeFamily::Low,
                (5, 5, Axis::EW),
                "0x4A low range dispatches to CollapseBridge_EW_Low, so the hut sweep must step X",
            ),
            (
                &[((4, 5), 0x53), ((5, 5), 0x53)],
                HutBridgeFamily::Low,
                (5, 5, Axis::NS),
                "0x53 low range dispatches to CollapseBridge_NS_Low, so the hut sweep must step Y",
            ),
            (
                &[((5, 5), 0xCD)],
                HutBridgeFamily::High,
                (5, 6, Axis::EW),
                "when no back lane is in the bridge band, DestroyBridgeFromCell shifts one cell forward",
            ),
            (
                &[((5, 3), 0xCD), ((5, 4), 0xCD), ((5, 5), 0xCD)],
                HutBridgeFamily::High,
                (5, 4, Axis::EW),
                "two in-band back probes shift the canonical seed one cell backward",
            ),
        ];
        for (state, family, expected, why) in cases {
            assert_eq!(
                find_destroy_overlay_seed(&overlay_lookup(state), &[(5, 5)], family),
                Some(expected),
                "{why}"
            );
        }
    }

    #[cfg(tests_sim_world_a_b)]
    #[test]
    fn hut_demolition_straddles_the_middle_of_short_and_long_bridges() {
        use crate::map::resolved_terrain::install_ordinary_repair_test_catalog;
        use crate::sim::overlay_grid::OverlayGrid;

        let (_, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let mut base = crate::sim::arena_fixture::rival_arena_with_size(&rules, 152, 113);
        install_ordinary_repair_test_catalog(base.map.resolved_terrain.as_mut().unwrap());
        base.map.bridge_state = Some(BridgeRuntimeState::default());

        // Both wooden and concrete spans are three cells wide. Put each hut
        // two cells beyond the end, so its first hit is on that end alone.
        for (axis, body, gap) in [
            (Axis::EW, 74, 100),
            (Axis::NS, 83, 101),
            (Axis::EW, 205, 231),
            (Axis::NS, 214, 232),
        ] {
            let position = |along, lane| match axis {
                Axis::EW => (along, lane),
                Axis::NS => (lane, along),
            };
            for length in [21, 62, 63, 64, 65, 66, 67, 68, 81, 101] {
                let mut strip = OverlayGrid::new(113, 113);
                for offset in 0..length {
                    for lane in 55..=57 {
                        let (x, y) = position(6 + offset, lane);
                        strip.place_overlay(x, y, body, 0);
                    }
                }
                // Even spans start at the nearer of the two middle cells.
                // The remaining three steps continue away from the hut.
                for (hut, first_gap) in [(4, (length - 1) / 2), (length + 7, length / 2 - 3)] {
                    let mut sim = base.clone();
                    sim.map.overlay_grid = Some(strip.clone());
                    assert!(dispatch_bridge_collapse_from_hut(
                        &mut sim,
                        &rules,
                        position(hut, 56)
                    ));
                    let grid = sim.map.overlay_grid.as_ref().unwrap();
                    for lane in 55..=57 {
                        let gaps: Vec<_> = (0..length)
                            .filter(|&offset| {
                                let (x, y) = position(6 + offset, lane);
                                grid.cell(x, y).overlay_id == Some(gap)
                            })
                            .collect();
                        assert_eq!(
                            gaps,
                            [first_gap, first_gap + 1, first_gap + 2, first_gap + 3],
                            "{axis:?} body {body}, length {length}, hut {hut}, lane {lane}"
                        );
                    }
                }
            }
        }
    }

    #[cfg(tests_sim_world_a_b)]
    #[test]
    fn hut_measurement_stops_at_the_grid_edge_or_a_different_bridge_family() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        use crate::sim::overlay_grid::OverlayGrid;

        for axis in [Axis::EW, Axis::NS] {
            let position = |along, across| match axis {
                Axis::EW => (along, across),
                Axis::NS => (across, along),
            };
            let (width, height) = position(1101, 3);
            let terrain = test_grid(width, height, test_flat_cell);
            let mut strip = OverlayGrid::new(width, height);
            let body = if axis == Axis::EW { 74 } else { 83 };
            for i in 0..1101 {
                let (x, y) = position(i, 1);
                strip.place_overlay(x, y, body, 0);
            }
            let measure = |grid: &OverlayGrid, start, dir| {
                measure_extent(
                    Some(&terrain),
                    Some(grid),
                    HutBridgeFamily::Low,
                    position(start, 1),
                    axis,
                    dir,
                )
            };
            assert_eq!(measure(&strip, 0, 1), 1100);
            assert_eq!(measure(&strip, 1100, -1), 1100);
            let (x, y) = position(1001, 1);
            strip.place_overlay(x, y, 205, 0);
            assert_eq!(measure(&strip, 0, 1), 1000);
            assert_eq!(measure(&strip, 1100, -1), 98);
        }
    }

    /// The hut-collapse walk creates its pre-destroy presentation effects from
    /// Scenario only. A non-terminal one-step fixture makes the receiver real
    /// without adding BlowUpBridge fallout draws after the walker effects.
    #[cfg(tests_sim_world_a_b)]
    #[test]
    fn hut_collapse_walker_presentation_uses_scenario_only() {
        let mut sim = Simulation::new();
        let seed = 0x48A7_51DE_u64;
        crate::sim::world::sim_state_access::initialize_random_number_system(
            &mut sim.session,
            &mut sim.scenario_rng,
            &mut sim.main_rng,
            seed as u32,
        );
        sim.map.resolved_terrain = Some(water_below_bridge_terrain(3));
        seed_bridge_overlay(
            sim.map.resolved_terrain.as_ref(),
            &mut sim.map.overlay_grid,
            &[(4, 3), (4, 4)],
            0xE0,
        );
        sim.map.bridge_state = Some(crate::sim::bridge_state::BridgeRuntimeState::default());
        let bridge_explosion = sim.interner.intern("BRIDGEEXP1");
        sim.bridge_explosions.push(bridge_explosion);

        // The X-major hut scan first sees (4,3), then canonicalizes to (4,4).
        // 0xE0 is a non-terminal presentation overlay whose destruction
        // transition is NoChange, while the missing next EW cell bounds the
        // physical walker to exactly one step with no fallout outcome.

        let before = crate::sim::world::sim_state_access::rng_state(
            &sim.scenario_rng,
            &sim.main_rng,
            &sim.mapgen_rng,
        );
        let mut predicted = crate::sim::rng::SimRng::new(seed);
        for _ in 0..3 {
            predicted.next_range_u32_inclusive(0, NORMALIZED_RNG_MAX_INCLUSIVE);
            predicted.next_range_u32_inclusive(0, NORMALIZED_RNG_MAX_INCLUSIVE);
            predicted.next_range_u32_inclusive(1, 5);
            predicted.next_range_u32(1);
        }

        let rules = bridge_explosion_rules();
        let collapsed = dispatch_bridge_collapse_from_hut(&mut sim, &rules, (4, 4));

        assert!(
            !collapsed,
            "intermediate-only fixture must not add BlowUpBridge fallout draws"
        );
        assert_eq!(
            sim.map.overlay_grid.as_ref().unwrap().cell(4, 4).overlay_id,
            Some(0xE0),
            "fixture must run the real hut dispatcher without a terminal transition"
        );
        let anims = bridge_explosion_anims(&sim.substrate.anims, &sim.bridge_explosions);
        assert_eq!(
            anims.len(),
            3,
            "one walker step must construct one explosion for each perpendicular cell"
        );
        for anim in &anims {
            // `CollapseBridge_NS_Low @ 0x00575540`: row `(type, &coord,
            // RandomRanged(1, 5), 1, 0x600, 0, 0)`, Z from the cell level with
            // no deck offset.
            assert_eq!(anim.draw_flags(), 0x600);
            assert_eq!(anim.z_adjust(), 0);
            assert!((1..=5).contains(&anim.runtime().delay_remaining));
            let (.., level) = anim.world_coord().to_cell_sub_z();
            assert_eq!(
                level, 0,
                "walker explosions sit on the cell level, not the deck"
            );
        }
        assert!(
            sim.sound_events.is_empty(),
            "a delayed anim plays its Report= when the delay expires, not at construction"
        );
        assert_eq!(
            sim.scenario_rng.logical_state(),
            predicted.logical_state(),
            "hut walker presentation must consume exactly three jitter/delay/slot groups"
        );
        assert_eq!(
            sim.main_rng.logical_state(),
            before.main,
            "hut walker presentation must not consume Main"
        );
        assert_eq!(
            sim.mapgen_rng.logical_state(),
            before.mapgen,
            "hut walker presentation must not consume MapGen"
        );
    }

    /// BR-01 + BR-02 (lockstep determinism): a single in-band high body cell
    /// matches BOTH the High SM block (binary block A — its overlay-first
    /// driver routes an in-band cell to the direct walker) AND the High direct
    /// block (block D). With the inter-block early-out removed, the dispatcher
    /// consumes exactly TWO `RandomRanged(1,BridgeStrength)` draws for the one
    /// cell. Before BR-01/02 it consumed one; the missing draw desynced
    /// lockstep on every multi-match cell. `damage_dispatch::dispatch_event` is used directly
    /// so only the per-block gate draws are measured (the debris/explosion
    /// draws happen later in the cascade).
    #[cfg(tests_sim_world_a_b)]
    #[test]
    fn dispatcher_in_band_cell_consumes_two_block_strength_draws() {
        let mut sim = Simulation::new();
        let seed = 0x0B11_D6E5_u64;
        crate::sim::world::sim_state_access::initialize_random_number_system(
            &mut sim.session,
            &mut sim.scenario_rng,
            &mut sim.main_rng,
            seed as u32,
        );
        let mut terrain = water_below_bridge_terrain(4);
        // A raw overlay alone admits only D. A also needs a real concrete
        // Middle tile class (without0x100 its height gate is bypassed).
        terrain.cell_mut_for_test(5, 5).unwrap().final_tile_index = 1019;
        terrain.test_set_high_bridge_rim_tiles(
            crate::map::bridge_rim_tiles::HighBridgeRimTiles::from_ini(
                1000,
                b"[General]\nBridgeMiddle1=20\nBridgeMiddle2=40\n",
            ),
        );
        sim.map.resolved_terrain = Some(terrain);
        seed_bridge_overlay(
            sim.map.resolved_terrain.as_ref(),
            &mut sim.map.overlay_grid,
            &[(5, 5)],
            0xCD,
        );
        sim.map.bridge_state = Some(BridgeRuntimeState::default());

        let bridge_strength = 1500i32;
        // Predict exactly two BridgeStrength gate draws (block A + block D).
        let mut predicted = crate::sim::rng::SimRng::new(seed);
        predicted.next_range_u32_inclusive(1, bridge_strength as u32);
        predicted.next_range_u32_inclusive(1, bridge_strength as u32);

        let event = BridgeDamageEvent {
            rx: 5,
            ry: 5,
            // Reject both callbacks so this fixture isolates admission RNG.
            // Concrete callback outcomes are covered by the native corpus.
            damage: 0,
            warhead_ref: crate::sim::intern::InternedId::default(),
            is_ion_cannon: false,
            impact_z_leptons: 0,
        };
        let rules = bridge_explosion_rules();
        let _ = damage_dispatch::dispatch_event(
            &mut sim,
            &event,
            bridge_strength,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );

        assert_eq!(
            sim.scenario_rng.state(),
            predicted.state(),
            "in-band high cell must consume exactly 2 BridgeStrength draws (block A + block D)"
        );
    }

    /// The fallback's starter and anchor (0x0057418A..0x00574355) through the
    /// live cells, for each starter kind, with the hut at (9, 10) and the
    /// starter three cells east.
    #[cfg(tests_sim_world_a_b)]
    #[test]
    fn the_hut_fallback_anchor_follows_the_starter_flags() {
        let hut = (9, 10);
        let grid = |cells: &[((u16, u16), u32)]| {
            let mut terrain = crate::map::resolved_terrain::test_grid(
                20,
                20,
                crate::map::resolved_terrain::test_flat_cell,
            );
            for &((x, y), flags) in cells {
                terrain
                    .cell_mut_for_test(x, y)
                    .unwrap()
                    .bridge_facts
                    .raw_flags = flags;
            }
            terrain
        };
        let hut_fallback_anchor = |terrain: ResolvedTerrainGrid, hut| {
            let mut sim = Simulation::new();
            sim.map.resolved_terrain = Some(terrain);
            ramp_repair::hut_anchor(
                &mut LiveCells::new(
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                ),
                hut,
            )
            .expect("stamped structural starters carry +0x2C")
        };
        let ramp = BRIDGE_FLAG_DESTROYED_OR_RAMP;

        // 0x100 with 0x80 anchors on the starter; 0x800 walks direction 6.
        let terrain = grid(&[(
            (12, 10),
            BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_ANCHOR_SELF | BRIDGE_FLAG_DIRECTION_ZERO,
        )]);
        assert_eq!(hut_fallback_anchor(terrain, hut), Some(((12, 10), 6)));

        // 0x100 alone anchors on +0x2C.
        let mut terrain = grid(&[((12, 10), BRIDGE_FLAG_STRUCTURAL)]);
        let anchor = terrain.native_cell_identity((13, 12));
        terrain
            .cell_mut_for_test(12, 10)
            .unwrap()
            .bridge_facts
            .native_anchor = Some(anchor);
        assert_eq!(hut_fallback_anchor(terrain, hut), Some(((13, 12), 0)));

        // A pure 0x400 starter scans direction 2 over at most three more
        // 0x400 cells and anchors two cells back from the first without it.
        let terrain = grid(&[
            ((12, 10), ramp),
            ((13, 10), ramp),
            ((14, 10), ramp),
            ((15, 10), ramp),
        ]);
        assert_eq!(hut_fallback_anchor(terrain, hut), Some(((14, 10), 0)));
        let terrain = grid(&[
            ((12, 10), ramp),
            ((13, 10), ramp),
            ((14, 10), ramp),
            ((15, 10), ramp),
            ((16, 10), ramp),
        ]);
        assert_eq!(hut_fallback_anchor(terrain, hut), None);
        // With 0x800 it scans direction 4 and steps back along direction 0.
        let terrain = grid(&[((12, 10), ramp | BRIDGE_FLAG_DIRECTION_ZERO)]);
        assert_eq!(hut_fallback_anchor(terrain, hut), Some(((12, 9), 6)));

        // 0x80 and 0x800 alone start nothing.
        let terrain = grid(&[(
            (12, 10),
            BRIDGE_FLAG_ANCHOR_SELF | BRIDGE_FLAG_DIRECTION_ZERO,
        )]);
        assert_eq!(hut_fallback_anchor(terrain, hut), None);
    }

    /// The fallback's walks. The ramp walk (0x00574372..0x00574465) steps
    /// over unallocated cells without a lookup and stops at the first tile
    /// `is_ramp` accepts; the end walk (0x0057449E..0x0057454B) stops at the
    /// first tile `is_end` accepts in the back direction. Both give up where
    /// they leave the cell-array rectangle.
    #[cfg(tests_sim_world_a_b)]
    #[test]
    fn the_hut_fallback_walks_stop_at_ramp_and_end_tiles() {
        let tiles = HighBridgeRimTiles::from_ini(
            100,
            b"[General]\nBridgeTopRight1=5\nBridgeBottomLeft1=7\n",
        );
        let mut terrain = crate::map::resolved_terrain::test_grid(
            20,
            20,
            crate::map::resolved_terrain::test_flat_cell,
        );
        // TopRight1 at sub-tile 12 is a ramp; BottomLeft1 at sub-tile 2 ends
        // a walk heading direction 4. Tiles are base + key - 1.
        for (cell, tile, sub_tile) in [((10, 4), 104, 12), ((10, 6), 104, 12), ((10, 9), 106, 2)] {
            let cell = terrain.cell_mut_for_test(cell.0, cell.1).unwrap();
            cell.final_tile_index = tile;
            cell.final_sub_tile = sub_tile;
        }
        let allocated: Vec<_> = (0..20)
            .flat_map(|y| (0..20).map(move |x| (x, y)))
            .filter(|&cell| cell != (10, 6))
            .collect();
        terrain.test_set_native_allocated_cells(&allocated);
        let bounds = NativeStartBounds {
            min_rx: 1,
            min_ry: 1,
            width: 18,
            height: 18,
        };

        assert_eq!(
            find_hut_fallback_ramp(&terrain, bounds, tiles, (10, 12), 0),
            Some((10, 4)),
            "the unallocated ramp tile at (10, 6) is stepped over"
        );
        assert_eq!(
            find_hut_fallback_ramp(&terrain, bounds, tiles, (3, 12), 0),
            None
        );
        assert_eq!(
            find_hut_fallback_end(&terrain, bounds, tiles, (10, 4), 4),
            Some(((10, 9), 106))
        );
        assert_eq!(
            find_hut_fallback_end(&terrain, bounds, tiles, (3, 4), 4),
            None
        );
    }

    /// Debris helper short-circuits when the required BridgeExplosion list is
    /// empty. MetallicDebris alone does not enable BlowUpBridge presentation.
    #[cfg(tests_sim_world_a_b)]
    #[test]
    fn bridge_debris_requires_bridge_explosion_list() {
        let mut sim = Simulation::new();
        crate::sim::world::sim_state_access::initialize_random_number_system(
            &mut sim.session,
            &mut sim.scenario_rng,
            &mut sim.main_rng,
            7,
        );
        let baseline_state = sim.scenario_rng.state();
        sim.map.resolved_terrain = Some(water_below_bridge_terrain(3));
        let metallic_debris = sim.interner.intern("METALDEB1");
        sim.metallic_debris.push(metallic_debris);
        let rules = bridge_explosion_rules();

        let mut cells = BTreeSet::new();
        cells.insert((5, 5));
        cells.insert((4, 5));
        spawn_bridge_debris(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &sim.bridge_explosions,
            &sim.metallic_debris,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            &cells,
            None,
        );

        assert_eq!(
            sim.scenario_rng.state(),
            baseline_state,
            "no RNG draws when BridgeExplosion metadata is absent"
        );
        assert!(sim.substrate.anims.iter().next().is_none());
    }
}

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "bridge_deck_tests.rs"]
mod deck_tests;

#[cfg(all(test, tests_sim_world_a_b))]
mod crate_bridge_refresh_tests {
    use super::*;
    use crate::map::resolved_terrain::{test_flat_cell, test_grid};
    use crate::rules::terrain_rules::LandType;
    use crate::sim::overlay_grid::OverlayGrid;

    const BOUNDS: PlayfieldBounds = PlayfieldBounds {
        base: 6,
        off_fc: 0,
        off_100: 0,
        off_104: 6,
        off_108: 6,
    };

    #[test]
    fn unchanged_bridge_records_do_not_request_navigation_rebuild() {
        let terrain = test_grid(6, 6, test_flat_cell);
        let mut state = Some(BridgeRuntimeState::from_resolved_terrain_with_map_size(
            &terrain,
            true,
            1000,
            (6, 6),
        ));
        assert!(
            !refresh_bridge_runtime_after_crate_mark(
                Some(BOUNDS),
                Some(6),
                Some(&terrain),
                &mut state
            ),
            "an unchanged bridge record vector must not request a rebuild"
        );

        // A stale connection must be removed even if the dimensions match.
        use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind};
        state
            .as_mut()
            .unwrap()
            .test_set_endpoint_records(vec![BridgeEndpointRecord {
                endpoint_a: (1, 2),
                endpoint_b: (4, 2),
                active: true,
                bridge_kind: BridgeRecordKind::Low,
            }]);
        assert!(refresh_bridge_runtime_after_crate_mark(
            Some(BOUNDS),
            Some(6),
            Some(&terrain),
            &mut state
        ));
        assert!(state.as_ref().unwrap().endpoint_records().is_empty());

        // A change in source map dimensions must still publish the new records.
        assert!(refresh_bridge_runtime_after_crate_mark(
            Some(BOUNDS),
            Some(7),
            Some(&terrain),
            &mut state
        ));
        assert_eq!(state.unwrap().native_zone_source_size(), Some((6, 7)));
    }

    #[test]
    fn ordinary_crates_skip_the_scan_until_a_tunnel_or_bridge_tile_is_dirty() {
        let mut terrain = test_grid(6, 6, test_flat_cell);
        let mut grid = OverlayGrid::new(6, 6);
        // A different stored height makes a rescan observable even on flat ground.
        let mut state = Some(BridgeRuntimeState::from_resolved_terrain_with_map_size(
            &terrain,
            true,
            1000,
            (6, 5),
        ));
        grid.place_overlay(1, 1, 10, 0);
        grid.place_overlay(4, 4, 10, 0);
        terrain.cell_mut_for_test(2, 2).unwrap().base_land_type = LandType::Tunnel.as_index();
        assert!(!refresh_bridges_after_crate_regeneration(
            Some(BOUNDS),
            Some(6),
            &terrain,
            &grid,
            &mut state
        ));
        grid.place_overlay(2, 2, 10, 0);
        assert!(refresh_bridges_after_crate_regeneration(
            Some(BOUNDS),
            Some(6),
            &terrain,
            &grid,
            &mut state
        ));
        assert!(!refresh_bridges_after_crate_regeneration(
            Some(BOUNDS),
            Some(6),
            &terrain,
            &grid,
            &mut state
        ));

        let _ = grid.take_dirty_cells();
        terrain.test_set_high_bridge_set_starts(Some(100), None);
        terrain.cell_mut_for_test(4, 4).unwrap().final_tile_index = 100;
        grid.place_overlay(4, 4, 10, 0);
        assert!(refresh_bridges_after_crate_regeneration(
            Some(BOUNDS),
            Some(7),
            &terrain,
            &grid,
            &mut state
        ));
    }

    #[test]
    fn bridge_overlay_republishes_navigation_even_without_endpoint_changes() {
        for id in [0x18, 0x4a] {
            let mut terrain = test_grid(6, 6, test_flat_cell);
            let mut grid = OverlayGrid::new(6, 6);
            let mut state = Some(BridgeRuntimeState::from_resolved_terrain_with_map_size(
                &terrain,
                true,
                1000,
                (6, 6),
            ));
            grid.place_overlay(2, 2, id, 0);
            terrain.set_runtime_overlay_bridge_identity(2, 2, id);
            assert!(terrain.cell(2, 2).unwrap().has_bridge_deck);
            assert!(refresh_bridges_after_crate_regeneration(
                Some(BOUNDS),
                Some(6),
                &terrain,
                &grid,
                &mut state
            ));
            assert!(state.unwrap().endpoint_records().is_empty());
        }
    }
}
