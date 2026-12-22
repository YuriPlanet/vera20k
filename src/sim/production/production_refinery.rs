//! Refinery detection, completion-owned FreeUnit spawning, and fallback cell finding.
//!
//! Extracted from production_placement.rs for file-size limits.

use crate::map::entities::EntityCategory;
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
            if entity.category() != EntityCategory::Structure || status.is_dying() {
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
