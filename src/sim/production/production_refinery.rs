//! Refinery detection, completion-owned FreeUnit spawning, and fallback cell finding.
//!
//! Extracted from production_placement.rs for file-size limits.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::NearbySearchOptions;
use crate::sim::find_nearby_cell::nearby_wheel_cell;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameEffects;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::{PlacementEvidence, Simulation};

/// Native primary FreeUnit facing byte. Under the project facing convention,
/// 0xC0 is west.
const FREE_UNIT_FACING_PRIMARY: u8 = 0xC0;
/// Native fallback FreeUnit facing byte. Under the project facing convention,
/// 0xA0 is southwest.
const FREE_UNIT_FACING_FALLBACK: u8 = 0xA0;

/// The two ordered nearby-cell searches gamemd runs once the primary placement is
/// refused. Both calls are argument-for-argument identical except for overlay
/// rejection: the first pass refuses to drop the free unit on a cell carrying an
/// overlay (so it walks out to bare ground instead of standing on the ore field),
/// and only the second pass accepts one.
const FREE_UNIT_FALLBACK_ATTEMPTS: [NearbySearchOptions; 2] = [
    NearbySearchOptions {
        reject_any_overlay: true,
    },
    NearbySearchOptions {
        reject_any_overlay: false,
    },
];

/// Original Grand_Opening446AA9's FreeUnit tail. It runs inline for one
/// building, so its constructor and Unlimbo are visible to subsequent Logic
/// visits. ScenarioInit/capture gates belong to the caller.
///
/// Grand_Opening446AE3..446B10 (gamemd) suppresses a human-controlled
/// House's FreeUnit when its retained nonzero start quote is no greater than
/// BuildingType::GetCost45ED50. Zero is the nonproduction constructor sentinel.
/// The original spatial FreeUnit corpus bounds placement below. Answers the
/// building's site for the free unit, which the caller spawns
/// ([`try_spawn_building_free_unit`]).
#[must_use = "spawn the free unit there (try_spawn_building_free_unit)"]
pub(crate) fn building_free_unit_site(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    stable_id: u64,
    rules: &RuleSet,
) -> Option<FreeUnitSite> {
    entities
        .get_with_status(stable_id)
        .and_then(|(entity, status)| {
            if !entity.category().is_structure() || status.is_dying() {
                return None;
            }
            let object = interner.object_type(entity.type_ref(), rules)?;
            let human = houses.get(&entity.owner()).is_some_and(|house| {
                house.uses_player_economy_or_combat_rules(session.rule_policy())
            });
            if human
                && entity.production_start_price() != 0
                && entity.production_start_price() <= rules.type_cost(object)
            {
                return None;
            }
            let (width, height) = entity.seldom.type_facts.foundation().dimensions();
            Some(FreeUnitSite {
                owner: entity.owner(),
                building_type: entity.type_ref(),
                rx: entity.position.rx(),
                ry: entity.position.ry(),
                width,
                height,
            })
        })
}

/// A building's owner, type, cell and foundation, for its FreeUnit.
pub(crate) struct FreeUnitSite {
    owner: InternedId,
    building_type: InternedId,
    rx: u16,
    ry: u16,
    width: u16,
    height: u16,
}

pub(crate) fn try_spawn_building_free_unit(
    sim: &mut Simulation,
    rules: &RuleSet,
    site: FreeUnitSite,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let FreeUnitSite {
        owner,
        building_type,
        rx: building_rx,
        ry: building_ry,
        width,
        height,
    } = site;
    let Some(free_unit_type) = rules.building_free_unit(sim.interner.resolve(building_type)) else {
        return false;
    };

    let primary = primary_free_unit_cell(building_rx, building_ry, width, height);
    // Both nearby searches are seeded from the building's NORTH-WEST footprint cell —
    // not the foundation centre the primary cell is derived from, and not the
    // footprint rectangle.
    let search_seed = (building_rx, building_ry);

    // Native constructs one UnitClass, then retries Unlimbo on that same object.
    // Keep that one stable ID at its constructor's zero Location until a
    // placement commits. Each attempt supplies its own coordinate, and the
    // object is not on the map until one does.
    let (initial_rx, initial_ry) = primary.unwrap_or(search_seed);
    let initial_z =
        terrain_cell_level(sim.map.resolved_terrain.as_ref(), initial_rx, initial_ry).unwrap_or(0);
    let Some(free_unit_id) = sim.construct_object_limbo_at_height(
        free_unit_type,
        owner,
        initial_rx,
        initial_ry,
        FREE_UNIT_FACING_PRIMARY,
        initial_z,
        rules,
        effects,
    ) else {
        let refund = refund_free_unit(&sim.session, &mut sim.houses, rules, owner, free_unit_type);
        log::warn!(
            "{}",
            free_unit_refund_warning(
                &sim.interner,
                &sim.houses,
                owner,
                building_type,
                free_unit_type,
                refund,
                "construct",
            ),
        );
        return false;
    };

    if let Some((primary_rx, primary_ry)) = primary
        && try_place_free_unit(
            sim,
            free_unit_id,
            primary_rx,
            primary_ry,
            FREE_UNIT_FACING_PRIMARY,
            rules,
            overlay_registry,
            effects,
        )
    {
        log::info!(
            "Completed refinery {} spawned free {} at ({},{}) for {}",
            sim.interner.resolve(building_type),
            free_unit_type,
            primary_rx,
            primary_ry,
            sim.house_display_name(owner)
        );
        return true;
    }

    // Exactly two ordered nearby searches, each followed by one placement try. The
    // second attempt runs only when the first produced no cell or its placement was
    // refused, and each search runs here — after the primary has failed — rather
    // than being precomputed, so it sees the occupancy the placement will meet.
    for options in FREE_UNIT_FALLBACK_ATTEMPTS {
        let Some((fallback_rx, fallback_ry)) = find_free_unit_nearby_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            rules,
            free_unit_type,
            search_seed,
            options,
        ) else {
            continue;
        };
        if try_place_free_unit(
            sim,
            free_unit_id,
            fallback_rx,
            fallback_ry,
            FREE_UNIT_FACING_FALLBACK,
            rules,
            overlay_registry,
            effects,
        ) {
            log::info!(
                "Completed refinery {} spawned free {} at fallback ({},{}) for {}",
                sim.interner.resolve(building_type),
                free_unit_type,
                fallback_rx,
                fallback_ry,
                sim.house_display_name(owner)
            );
            return true;
        }
    }

    if rules.places_free_units_around_the_building()
        && place_free_unit_around(sim, free_unit_id, &site, rules, overlay_registry, effects)
    {
        return true;
    }

    // gamemd refunds before uninitializing the constructed UnitClass.
    let refund = refund_free_unit(&sim.session, &mut sim.houses, rules, owner, free_unit_type);
    sim.uninit_with_context(
        free_unit_id,
        crate::sim::world::UninitContext::new(rules).with_effects(effects),
    );
    log::warn!(
        "{}",
        free_unit_refund_warning(
            &sim.interner,
            &sim.houses,
            owner,
            building_type,
            free_unit_type,
            refund,
            "place",
        ),
    );
    false
}

/// Tries the free unit on every cell of [`foundation_rings`], as the CnCNet
/// client's `Bugfixes.FreeUnitPlacement` does.
fn place_free_unit_around(
    sim: &mut Simulation,
    free_unit_id: u64,
    site: &FreeUnitSite,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let corner = (site.rx, site.ry);
    let Some(unit) = sim
        .substrate
        .entities
        .get(free_unit_id)
        .and_then(|unit| sim.object_type(unit.type_ref(), rules))
    else {
        return false;
    };
    let (Some(terrain), Some(zones)) = (&sim.map.resolved_terrain, &sim.map.zone_grid) else {
        return false;
    };
    let args = crate::sim::cell_rect::CellPassabilityArgs {
        speed_type: unit.speed_type,
        ignore_infantry: false,
        ignore_vehicles: false,
        zone: zones.get_zone_id_native(terrain, corner, unit.movement_zone, false),
        movement_zone: unit.movement_zone,
        level: None,
        is_bridge: false,
    };
    foundation_rings(corner, site.width, site.height).any(|(x, y)| {
        let occupation = &sim.substrate.raw_cell_occupation;
        free_unit_ground_clear(&sim.map, occupation, sim.playfield_bounds(), (x, y), args)
            && try_place_free_unit(
                sim,
                free_unit_id,
                x,
                y,
                FREE_UNIT_FACING_FALLBACK,
                rules,
                overlay_registry,
                effects,
            )
    })
}

/// The cells around a foundation at `(x, y)`: six rings, each from its cell
/// nearest to the building's centre, equal ones by row and column.
fn foundation_rings(
    (x, y): (u16, u16),
    width: u16,
    height: u16,
) -> impl Iterator<Item = (u16, u16)> {
    let (x, y, w, h) = (
        i32::from(x),
        i32::from(y),
        i32::from(width),
        i32::from(height),
    );
    let center = (x + w / 2, y + h / 2);
    (1..=6).flat_map(move |r| {
        let (left, right, top, bottom) = (x - r, x + w - 1 + r, y - r, y + h - 1 + r);
        let mut cells = Vec::new();
        for row in top..=bottom {
            if row == top || row == bottom {
                cells.extend((left..=right).map(|col| (col, row)));
            } else {
                cells.extend([(left, row), (right, row)]);
            }
        }
        cells.sort_by_key(|&(cx, cy)| {
            i64::from(cx - center.0).pow(2) + i64::from(cy - center.1).pow(2)
        });
        cells
            .into_iter()
            .filter_map(|(cx, cy)| Some((cx.try_into().ok()?, cy.try_into().ok()?)))
    })
}

/// Whether the free unit's kind may stand on `(x, y)` and drive off it.
fn free_unit_ground_clear(
    map: &crate::sim::world::WorldMap,
    occupation: &RawCellOccupationGrid,
    playfield: Option<PlayfieldBounds>,
    (x, y): (u16, u16),
    args: crate::sim::cell_rect::CellPassabilityArgs,
) -> bool {
    use crate::sim::cell_rect::{cell_passability_map, check_cell_passability};
    use crate::sim::sim_geo::{CellRef, cell_is_in_playfield_height_aware};

    let terrain = map.resolved_terrain.as_ref();
    let Some(cell) = terrain.and_then(|t| t.cell(x, y)) else {
        return false;
    };
    cell_is_in_playfield_height_aware((x.into(), y.into()), playfield, terrain)
        && !cell.bridge_facts.has_structural_bridge()
        && check_cell_passability(
            &CellRef::Real(cell),
            args,
            &cell_passability_map(
                occupation,
                map.zone_grid.as_ref(),
                terrain,
                map.overlay_grid.as_ref(),
            ),
        )
        .admits()
}

fn free_unit_refund_warning(
    interner: &StringInterner,
    houses: &Houses,
    owner: InternedId,
    building_type: InternedId,
    free_unit_type: &str,
    refund: i32,
    failure: &str,
) -> String {
    format!(
        "Completed refinery {} could not {failure} free unit {}; refunded {} to {}",
        interner.resolve(building_type),
        free_unit_type,
        refund,
        houses.display_name(owner, interner),
    )
}

fn try_place_free_unit(
    sim: &mut Simulation,
    free_unit_id: u64,
    rx: u16,
    ry: u16,
    facing: u8,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    // BuildingClass::OnConstructionComplete @ 0x00445F80 invokes the newly
    // constructed UnitClass through virtual Unlimbo for every primary/fallback
    // attempt. ObjectClass::Unlimbo @ 0x005F4EC0 reaches the concrete
    // UnitClass::Can_Enter_Cell @ 0x0073F0A0 before Reveal mutates coordinates
    // or occupancy, so this path must use the same exact gate as every other
    // newly constructed Unit placement. Stock 4x3 refinery primary cells remain
    // occupied by their own live building object and therefore enter the native
    // nearby-search sequence; independent occupants are evaluated in that same
    // ordered cell list rather than through the old coarse ground-blocker model.
    if sim
        .reveal_constructed_object_at_height_with_overlay_context(
            free_unit_id,
            rx,
            ry,
            facing,
            terrain_cell_level(sim.map.resolved_terrain.as_ref(), rx, ry).unwrap_or(0),
            PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            effects,
        )
        .is_none()
    {
        return false;
    }
    // GrandOpening446EA1..446EB1 assigns Harvest even for a non-harvester
    // FreeUnit. Queue(false), then Commence, after the successful Unlimbo.
    // Ares 3.0 BuildingClass_Place_FreeUnit_Mission 10014390 (hook
    // 0x00446E9F) queues Area_Guard for a type without `Harvester=`.
    let mission = if rules.ares_form() {
        if sim
            .substrate
            .entities
            .get(free_unit_id)
            .and_then(|unit| sim.object_type(unit.type_ref(), rules))
            .is_some_and(|object| object.harvester)
        {
            MissionType::Harvest
        } else {
            MissionType::AreaGuard
        }
    } else {
        MissionType::Harvest
    };
    let now = sim.session.binary_frame();
    let _ = mission_queue_exact(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.miners,
        &sim.interner,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        free_unit_id,
        MissionId::from_known(mission),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
    let _ = sim.substrate.mission_commence_exact(free_unit_id, now);
    true
}

/// A free unit that cannot be made or placed pays its house its GetRefund with
/// `full` set ([`super::type_refund`]; `0x00446E71..0x00446E8F`,
/// `0x00446EB9..0x00446EDD`) through `HouseClass::Add_Credits @ 0x004F9950`.
/// Returns the amount credited.
fn refund_free_unit(
    session: &ScenarioSession,
    houses: &mut Houses,
    rules: &RuleSet,
    owner_id: InternedId,
    unit_type: &str,
) -> i32 {
    let refund = match (rules.object(unit_type), houses.get(&owner_id)) {
        (Some(object), Some(house)) => {
            let factors = house.cost_factors_for(object);
            super::type_refund(rules, object, house, &factors, session.rule_policy(), true)
        }
        _ => return 0,
    };
    crate::sim::credit_income::add_credits(houses, owner_id, refund);
    refund
}

fn primary_free_unit_cell(
    building_rx: u16,
    building_ry: u16,
    width: u16,
    height: u16,
) -> Option<(u16, u16)> {
    let center_x = u32::from(building_rx).checked_add(u32::from(width) / 2)?;
    let center_y = u32::from(building_ry).checked_add(u32::from(height) / 2)?;
    let primary_y = center_y.checked_add(1)?;
    Some((
        u16::try_from(center_x).ok()?,
        u16::try_from(primary_y).ok()?,
    ))
}

/// One of the two ordered nearby-cell searches for a refused FreeUnit placement
/// (`0x00446BF4..0x00446CCD`, `0x00446D42..0x00446E10`): seeded at the building's
/// Location cell (`+0x9C`, its north-west footprint cell) for the free unit's
/// MovementZone, with the overlay rejection `options` carries.
///
/// The seed is under the building, but Cell Recalc's zone class ignores
/// buildings, except a FirestormWall one (`0x00483D8E`; none in retail), so
/// the seed answers the zone of the ground around it.
fn find_free_unit_nearby_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    free_unit_type: &str,
    seed: (u16, u16),
    options: NearbySearchOptions,
) -> Option<(u16, u16)> {
    let free_unit = rules.object(free_unit_type)?;
    nearby_wheel_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        seed,
        free_unit.movement_zone,
        options,
    )
}

#[cfg(all(test, tests_sim_production))]
mod tests {
    use super::FREE_UNIT_FALLBACK_ATTEMPTS;

    #[test]
    fn fallback_attempts_reject_overlays_first_then_allow_them() {
        // Exactly two attempts, and the only argument that differs between them is
        // overlay rejection — set on the first, clear on the second. Reversing the
        // order would drop the free unit onto the ore field it should walk off.
        assert_eq!(FREE_UNIT_FALLBACK_ATTEMPTS.len(), 2);
        assert!(FREE_UNIT_FALLBACK_ATTEMPTS[0].reject_any_overlay);
        assert!(!FREE_UNIT_FALLBACK_ATTEMPTS[1].reject_any_overlay);
    }
}

#[cfg(all(test, tests_sim_production))]
mod recorded_free_unit {
    use super::*;
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::occupancy::RawCellKey::Real;

    /// Every cell of six rings around a 4x3 foundation, in the client's order.
    #[test]
    fn the_rings_around_a_foundation_run_from_its_centre() {
        let cells: Vec<_> = foundation_rings((20, 20), 4, 3).collect();
        assert_eq!(&cells[..3], &[(22, 19), (24, 21), (22, 23)]);
        let mut expected = Vec::new();
        for y in 14i32..=28 {
            for x in 14i32..=29 {
                let r = (20 - x).max(x - 23).max(20 - y).max(y - 22);
                if r > 0 {
                    expected.push((r, (x - 22).pow(2) + (y - 21).pow(2), y as u16, x as u16));
                }
            }
        }
        expected.sort();
        assert_eq!(
            cells,
            expected
                .into_iter()
                .map(|(_, _, y, x)| (x, y))
                .collect::<Vec<_>>()
        );
        assert_eq!(foundation_rings((0, 0), 1, 1).count(), 48);
    }

    /// The free miner when its own cell and the nearby search's are refused:
    /// a recorded match tries the rings, any other refunds it.
    #[test]
    fn a_recorded_refinery_finds_its_miner_a_cell_around_it() {
        let mut rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=CAR\n1=MINER\n[CAR]\nStrength=200\nSpeed=6\n[MINER]\nCost=800\nStrength=300\nSpeed=6\nHarvester=yes\nStorage=4\n[BuildingTypes]\n0=REF\n[REF]\nStrength=500\nFoundation=4x3\nFreeUnit=MINER\n"
        )).unwrap();
        let cases = ["primary", "nearby", "first", "last", "outside", "bounds"];
        for (case, recorded) in cases
            .into_iter()
            .flat_map(|case| [(case, false), (case, true)])
        {
            let recording = RecordingRules::new(CncnetClient::V9_5_3);
            rules.set_recording_for_test(recorded.then_some(recording));
            let mut sim = rival_arena_with_size(&rules, 123, 40);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let owner = sim.interner.get("Americans").unwrap();
            let site = FreeUnitSite {
                owner,
                building_type: sim.interner.intern("REF"),
                rx: 20,
                ry: 20,
                width: 4,
                height: 3,
            };
            if case != "primary" {
                sim.spawn_object("CAR", "Russians", 22, 22, 0, &rules)
                    .unwrap();
            }
            if !matches!(case, "primary" | "nearby") {
                // Listed vehicles with their occupation bit already moved away.
                for (x, y) in [(20, 20), (22, 19)] {
                    sim.spawn_object("CAR", "Russians", x, y, 0, &rules)
                        .unwrap();
                    sim.substrate
                        .raw_cell_occupation
                        .clear_ground_at(Real(x, y), 255);
                }
                sim.map
                    .resolved_terrain
                    .as_mut()
                    .unwrap()
                    .cell_mut_for_test(24, 21)
                    .unwrap()
                    .bridge_facts
                    .raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
                // The south cell is in a different ground zone. The east cell
                // has a bridge. Both precede the first valid south-east cell.
                let zones = sim
                    .map
                    .zone_grid
                    .as_mut()
                    .unwrap()
                    .base_topology_mut_for_test();
                zones.zone_ids_mut_for_test()[23 * 40 + 22] = 2;
                for row in zones.raw_zone_ids_by_row_mut_for_test().iter_mut() {
                    *row = vec![1, 1, 2];
                }
                let zone = |p| {
                    sim.map.zone_grid.as_ref().unwrap().get_zone_id_native(
                        sim.map.resolved_terrain.as_ref().unwrap(),
                        p,
                        rules.object("MINER").unwrap().movement_zone,
                        false,
                    )
                };
                assert_eq!((zone((20, 20)), zone((22, 23))), (Some(1), Some(2)));
                for (x, y) in foundation_rings((20, 20), 4, 3) {
                    if !matches!((x, y), (22, 19) | (24, 21) | (22, 23))
                        && !(case == "first" && (x, y) == (23, 23))
                        && !(case == "last" && (x, y) == (29, 28))
                    {
                        sim.substrate
                            .raw_cell_occupation
                            .mark_ground_at(Real(x, y), 0x40);
                    }
                }
            }
            if case == "bounds" {
                sim.substrate
                    .raw_cell_occupation
                    .clear_ground_at(Real(23, 23), 255);
                sim.set_playfield_bounds_for_test(None);
            }
            let before = sim.scenario_rng.index_b();
            let count = sim.substrate.entities.len();
            let ok = try_spawn_building_free_unit(
                &mut sim,
                &rules,
                site,
                None,
                &mut FrameEffects::default(),
            );
            let draws = sim.scenario_rng.index_b() - before;
            let credits = sim.houses[&owner].economy().credits();
            let units: Vec<_> = sim
                .substrate
                .entities
                .iter_sorted()
                .filter(|(_, u)| u.owner() == owner)
                .map(|(id, u)| {
                    (
                        id,
                        u.position.rx(),
                        u.position.ry(),
                        sim.substrate.entities.body_facing_byte(id, 0),
                    )
                })
                .collect();
            let expected = match case {
                "primary" => Some((22, 22, 0xc0)),
                "nearby" => Some((20, 20, 0xa0)),
                "first" if recorded => Some((23, 23, 0xa0)),
                "last" if recorded => Some((29, 28, 0xa0)),
                _ => None,
            };
            assert_eq!(ok, expected.is_some());
            assert_eq!(sim.substrate.entities.len(), count + 1);
            assert_eq!(draws, 1);
            assert_eq!(units.len(), 1);
            let (id, rx, ry, dir) = units[0];
            let (_, status) = sim.substrate.entities.get_with_status(id).unwrap();
            assert_eq!(status.in_limbo(), !ok);
            assert_eq!(status.cell_marked(), ok);
            assert_eq!(sim.substrate.pending_delete.contains_object(&id), !ok);
            let listed = sim.substrate.occupancy.listed_layer(rx, ry, id);
            assert_eq!(listed.is_some(), ok);
            if let Some((x, y, facing)) = expected {
                assert_eq!(credits, 0);

                assert_eq!((rx, ry, dir), (x, y, Some(facing)));
                assert_eq!(
                    sim.substrate
                        .entities
                        .mission(id)
                        .unwrap()
                        .effective()
                        .known(),
                    Some(MissionType::Harvest)
                );
            } else {
                assert_eq!(credits, 800);
                assert_eq!((rx, ry), (0, 0));
            }
        }
    }
}
