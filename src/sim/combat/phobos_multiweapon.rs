//! Phobos `MultiWeaponCanFire` runtime half: the checks that need the live
//! world (targeting eligibility, houses, AttachEffects, bombs and live target
//! state). The pure selection ladder lives in `combat_weapon`; this module
//! builds its `MultiWeaponExtraCheck` from the simulation owners.

use super::TargetKind;
use super::combat_weapon::{
    AttackerFacts, MultiWeaponExtraCheck, TargetFacts, resolve_selected_weapon_with_extra_check,
    select_weapon_against_in_query_with_extra_check,
    select_weapon_against_resolved_with_extra_check, select_weapon_against_with_extra_check,
    select_weapon_index_against_in_query_with_extra_check,
    what_weapon_should_i_use_with_extra_check,
};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::rules::weapon_type::WeaponType;
use crate::sim::bomb::BombList;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use vera20k_sim_world::sim::terrain_object_state::TerrainObjectIds;

/// The world state the runtime selection entry points pass into the core
/// ladder for Phobos `MultiWeaponCanFire`.
#[derive(Clone, Copy)]
pub struct WeaponSelectionWorld<'a> {
    pub houses: &'a Houses,
    pub bombs: &'a BombList,
    /// Live cell occupancy for `CellClass::GetContent` when selecting against
    /// a Cell or Terrain target. `None` retains the facts' own content answer.
    pub occupancy: Option<&'a OccupancyGrid>,
}

/// Phobos `TechnoExt::MultiWeaponCanFire` (`WeaponHelpers.cpp:412..487`)
/// checks that read the live world beyond a candidate weapon's type data.
struct WorldCheck<'a> {
    rules: &'a RuleSet,
    firer: &'a GameEntity,
    entities: &'a EntityStore,
    houses: &'a Houses,
    alliances: Option<&'a HouseAlliances>,
    interner: &'a StringInterner,
    bombs: Option<&'a BombList>,
    occupancy: Option<&'a OccupancyGrid>,
    terrain: Option<&'a ResolvedTerrainGrid>,
}

impl WorldCheck<'_> {
    fn house_allowed(
        &self,
        weapon: &WeaponType,
        source: Option<crate::sim::intern::InternedId>,
        destination: Option<crate::sim::intern::InternedId>,
        is_ally: bool,
    ) -> bool {
        let (Some(source), Some(destination)) = (source, destination) else {
            return true;
        };
        match self.alliances {
            Some(alliances) => super::can_target_house(
                weapon.can_target_houses(),
                source,
                destination,
                self.houses,
                alliances,
                self.interner,
            ),
            None => super::can_target_house_with_ally(
                weapon.can_target_houses(),
                source,
                destination,
                self.houses,
                is_ally,
            ),
        }
    }

    fn allows(
        &self,
        attacker: &AttackerFacts,
        target: &TargetFacts<'_>,
        weapon: &WeaponType,
    ) -> bool {
        let skip_picking = weapon.skip_weapon_picking();
        match *target {
            TargetFacts::Techno {
                obj,
                kind,
                flight,
                cell_land_type,
                cell_bridge,
                is_ally,
                owner,
                health,
                ..
            } => {
                if !skip_picking {
                    let targeting = weapon.weapon_targeting();
                    let is_in_air = target.is_in_air();
                    if !is_in_air
                        && !super::crit::cell_eligible(
                            LandType::from_index(cell_land_type),
                            targeting.can_target,
                            Some(true),
                            cell_bridge,
                        )
                    {
                        return false;
                    }
                    let category = match kind {
                        super::combat_weapon::TechnoKind::Infantry => EntityCategory::Infantry,
                        super::combat_weapon::TechnoKind::Unit => EntityCategory::Unit,
                        super::combat_weapon::TechnoKind::Aircraft => EntityCategory::Aircraft,
                        super::combat_weapon::TechnoKind::Building => EntityCategory::Structure,
                    };
                    let is_strange_building = kind == super::combat_weapon::TechnoKind::Building
                        && obj.is_1x1_with_undeploy();
                    if !super::crit::techno_eligible(
                        category,
                        is_strange_building,
                        targeting.can_target,
                    ) {
                        return false;
                    }
                    if !self.house_allowed(weapon, attacker.owner, owner, is_ally) {
                        return false;
                    }
                    if let Some(health) = health
                        && !super::health_in_threshold(
                            health,
                            obj.strength,
                            targeting.min_health,
                            targeting.max_health,
                        )
                    {
                        return false;
                    }
                    if let Some(entity) = flight.entity()
                        && !crate::sim::attach_effect::weapon_attach_effects_allow_with_view(
                            self.interner,
                            self.alliances,
                            self.houses,
                            weapon,
                            Some(entity),
                            Some(self.firer),
                            self.rules,
                        )
                    {
                        return false;
                    }
                }
                if let Some(entity) = flight.entity() {
                    let warhead = self.rules.weapon_warhead(weapon);
                    let attached_bomb = self
                        .bombs
                        .is_some_and(|bombs| bombs.has_bomb(entity.stable_id()));
                    if warhead.is_some_and(|w| {
                        if attached_bomb {
                            w.ivan_bomb
                        } else {
                            w.bomb_disarm
                        }
                    }) {
                        return false;
                    }
                    if !warhead.is_some_and(|w| w.temporal)
                        && flight.status().is_some_and(|status| status.is_warped_out())
                    {
                        return false;
                    }
                    if warhead.is_some_and(|w| w.parasite)
                        && (kind == super::combat_weapon::TechnoKind::Building
                            || self
                                .entities
                                .parasite(entity.stable_id())
                                .is_infested())
                    {
                        return false;
                    }
                    if warhead.is_some_and(|w| w.mind_control)
                        && (obj.immune_to_psionics
                            || entity.seldom.mind_control.is_mind_controlled()
                            || matches!(
                                (attacker.owner, owner),
                                (Some(source), Some(destination)) if source == destination
                            ))
                    {
                        return false;
                    }
                    if weapon.drain_weapon
                        && (!obj.drainable || entity.drain.draining_me().is_some() || is_ally)
                    {
                        return false;
                    }
                }
                true
            }
            TargetFacts::Cell {
                cell,
                land_type,
                bridge_flag,
                techno_content,
                ..
            } => {
                if skip_picking {
                    return true;
                }
                let techno_content = self
                    .occupancy
                    .map(|occupancy| {
                        crate::sim::world::native_cell_has_techno_content(
                            occupancy,
                            bridge_flag,
                            cell,
                        )
                    })
                    .or(techno_content);
                super::crit::cell_eligible(
                    LandType::from_index(land_type),
                    weapon.weapon_targeting().can_target,
                    techno_content,
                    bridge_flag,
                )
            }
            TargetFacts::Terrain { cell } => {
                if skip_picking {
                    return true;
                }
                let Some(cell) = cell else {
                    return true;
                };
                let techno_content = self
                    .occupancy
                    .map(|occupancy| {
                        crate::sim::world::native_cell_has_techno_content(
                            occupancy,
                            cell.bridge_flag,
                            cell.cell,
                        )
                    })
                    .or(cell.techno_content);
                super::crit::cell_eligible(
                    LandType::from_index(cell.land_type),
                    weapon.weapon_targeting().can_target,
                    techno_content,
                    cell.bridge_flag,
                )
            }
        }
    }

    fn can_target_house(
        &self,
        attacker: &AttackerFacts,
        target: &TargetFacts<'_>,
        weapon: &WeaponType,
    ) -> bool {
        let TargetFacts::Techno { is_ally, owner, .. } = *target else {
            return true;
        };
        self.house_allowed(weapon, attacker.owner, owner, is_ally)
    }

    fn attached_effects_allowed(&self, target: &TargetFacts<'_>, weapon: &WeaponType) -> bool {
        let target_entity = match *target {
            TargetFacts::Techno { flight, .. } => flight.entity(),
            TargetFacts::Cell { .. } | TargetFacts::Terrain { .. } => None,
        };
        crate::sim::attach_effect::weapon_attach_effects_allow_with_view(
            self.interner,
            self.alliances,
            self.houses,
            weapon,
            target_entity,
            Some(self.firer),
            self.rules,
        )
    }

    fn cell_techno_content(&self, target: &TargetFacts<'_>) -> Option<bool> {
        match *target {
            TargetFacts::Techno { .. } => Some(true),
            TargetFacts::Cell {
                cell,
                bridge_flag,
                techno_content,
                ..
            } => self
                .occupancy
                .map(|occupancy| {
                    crate::sim::world::native_cell_has_techno_content(occupancy, bridge_flag, cell)
                })
                .or(techno_content),
            TargetFacts::Terrain { cell: Some(cell) } => self
                .occupancy
                .map(|occupancy| {
                    crate::sim::world::native_cell_has_techno_content(
                        occupancy,
                        cell.bridge_flag,
                        cell.cell,
                    )
                })
                .or(cell.techno_content),
            TargetFacts::Terrain { cell: None } => None,
        }
    }

    fn target_distance(&self, target: &TargetFacts<'_>) -> Option<i32> {
        let from = crate::sim::movement::ground_pose::object_get_coords(
            self.firer,
            self.entities.on_bridge(self.firer.stable_id()),
            self.terrain,
        );
        let (to, foundation) = match *target {
            TargetFacts::Techno {
                kind,
                flight,
                on_bridge,
                ..
            } => {
                let entity = flight.entity()?;
                let target_terrain = match flight {
                    super::combat_weapon::TargetFlight::Live { terrain, .. } => terrain,
                    super::combat_weapon::TargetFlight::InQuery { cells, .. } => {
                        Some(cells.terrain())
                    }
                    #[cfg(any(test, feature = "test-support"))]
                    super::combat_weapon::TargetFlight::Supplied { .. } => self.terrain,
                };
                let to = crate::sim::movement::ground_pose::object_get_coords(
                    entity,
                    on_bridge,
                    target_terrain,
                );
                let foundation = (kind == super::combat_weapon::TechnoKind::Building).then(|| {
                    let (width, height) = entity.seldom.type_facts.foundation().dimensions();
                    (i32::from(width), i32::from(height))
                });
                (to, foundation)
            }
            TargetFacts::Cell { cell: (rx, ry), .. } => {
                let to = super::attack_target::target_cell_target_coord(
                    TargetKind::Cell(rx, ry),
                    self.terrain,
                )?;
                (
                    crate::sim::sim_geo::DriveCoord {
                        x: to.x,
                        y: to.y,
                        z: to.z,
                    },
                    None,
                )
            }
            TargetFacts::Terrain {
                cell: Some(cell_facts),
            } => {
                let (x, y, z) = cell_facts.world_coord?;
                (crate::sim::sim_geo::DriveCoord { x, y, z }, None)
            }
            TargetFacts::Terrain { cell: None } => return None,
        };
        Some(crate::util::native_x87::object_distance(
            [from.x, from.y, from.z],
            [to.x, to.y, to.z],
            foundation,
        ))
    }

    fn range_with_modifiers(&self, weapon: &WeaponType, range: i32) -> i32 {
        crate::sim::attach_effect_state::range_with_modifiers(
            self.firer,
            &weapon.id,
            range,
            self.rules,
            Some(self.entities),
            self.interner,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn with_world_check<R>(
    rules: &RuleSet,
    firer: &GameEntity,
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    world: Option<&WeaponSelectionWorld<'_>>,
    alliances: Option<&HouseAlliances>,
    interner: &StringInterner,
    run: impl FnOnce(Option<&MultiWeaponExtraCheck<'_>>) -> R,
) -> R {
    let Some(world) = world else {
        return run(None);
    };
    let check = WorldCheck {
        rules,
        firer,
        entities,
        houses: world.houses,
        alliances,
        interner,
        bombs: Some(world.bombs),
        occupancy: world.occupancy,
        terrain,
    };
    run_world_check(check, run)
}

/// Terrain has no attached bombs. Both path searches and immediate movement
/// can evaluate the same target from the entry view's existing owners.
pub(crate) fn terrain_weapon<'r>(
    rules: &'r RuleSet,
    firer: &GameEntity,
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    houses: &Houses,
    occupancy: &OccupancyGrid,
    alliances: &HouseAlliances,
    interner: &StringInterner,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: &TargetFacts<'_>,
    get_weapon: impl FnMut(i32) -> Option<&'r WeaponType>,
) -> i32 {
    let check = WorldCheck {
        rules,
        firer,
        entities,
        houses,
        alliances: Some(alliances),
        interner,
        bombs: None,
        occupancy: Some(occupancy),
        terrain,
    };
    run_world_check(check, |extra| {
        what_weapon_should_i_use_with_extra_check(
            rules,
            obj,
            attacker,
            Some(target),
            extra,
            get_weapon,
        )
    })
}

fn run_world_check<R>(
    check: WorldCheck<'_>,
    run: impl FnOnce(Option<&MultiWeaponExtraCheck<'_>>) -> R,
) -> R {
    let can_fire = |attacker: &AttackerFacts, target: &TargetFacts<'_>, weapon: &WeaponType| {
        check.allows(attacker, target, weapon)
    };
    let cell_techno_content = |target: &TargetFacts<'_>| check.cell_techno_content(target);
    let can_target_house =
        |attacker: &AttackerFacts, target: &TargetFacts<'_>, weapon: &WeaponType| {
            check.can_target_house(attacker, target, weapon)
        };
    let attached_effects_allowed = |target: &TargetFacts<'_>, weapon: &WeaponType| {
        check.attached_effects_allowed(target, weapon)
    };
    let target_distance = |target: &TargetFacts<'_>| check.target_distance(target);
    let range_with_modifiers =
        |weapon: &WeaponType, range: i32| check.range_with_modifiers(weapon, range);
    let extra = MultiWeaponExtraCheck {
        can_fire: &can_fire,
        cell_techno_content: Some(&cell_techno_content),
        can_target_house: Some(&can_target_house),
        attached_effects_allowed: Some(&attached_effects_allowed),
        target_distance: Some(&target_distance),
        range_with_modifiers: Some(&range_with_modifiers),
    };
    run(Some(&extra))
}

/// [`super::combat_weapon::select_weapon_against`] with the live world.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_against_with_world<'a>(
    rules: &'a RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> Option<(i32, Option<super::combat_weapon::SelectedWeapon<'a>>)> {
    with_world_check(
        rules,
        attacker_entity,
        entities,
        terrain,
        world,
        alliances,
        interner,
        |extra| {
            select_weapon_against_with_extra_check(
                rules,
                attacker_entity,
                attacker_obj,
                attacker,
                target,
                entities,
                terrain_objects,
                overlays,
                binary_frame,
                interner,
                terrain,
                alliances,
                extra,
            )
        },
    )
}

/// [`super::combat_weapon::select_weapon_against_resolved`] with the live world.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_against_resolved_with_world<'a>(
    rules: &'a RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    resolved_target: Option<(&GameEntity, Option<&ObjectType>)>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> Option<(i32, Option<super::combat_weapon::SelectedWeapon<'a>>)> {
    with_world_check(
        rules,
        attacker_entity,
        entities,
        terrain,
        world,
        alliances,
        interner,
        |extra| {
            select_weapon_against_resolved_with_extra_check(
                rules,
                attacker_entity,
                attacker_obj,
                attacker,
                target,
                resolved_target,
                entities,
                terrain_objects,
                overlays,
                binary_frame,
                interner,
                terrain,
                alliances,
                extra,
            )
        },
    )
}

/// [`super::combat_weapon::select_weapon_against_in_query`] with the live world.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_against_in_query_with_world<'a>(
    rules: &'a RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    cells: Option<&NativeCellQuery<'_>>,
    alliances: Option<&HouseAlliances>,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> Option<(i32, Option<super::combat_weapon::SelectedWeapon<'a>>)> {
    with_world_check(
        rules,
        attacker_entity,
        entities,
        cells.map(|query| query.terrain()),
        world,
        alliances,
        interner,
        |extra| {
            select_weapon_against_in_query_with_extra_check(
                rules,
                attacker_entity,
                attacker_obj,
                attacker,
                target,
                entities,
                terrain_objects,
                overlays,
                binary_frame,
                interner,
                cells,
                alliances,
                extra,
            )
        },
    )
}

/// [`super::combat_weapon::resolve_selected_weapon`] with the live world.
#[allow(clippy::too_many_arguments)]
pub fn resolve_selected_weapon_with_world<'a>(
    rules: &'a RuleSet,
    entity: &GameEntity,
    obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts<'_>>,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> Option<super::combat_weapon::SelectedWeapon<'a>> {
    with_world_check(
        rules,
        entity,
        entities,
        terrain,
        world,
        alliances,
        interner,
        |extra| {
            resolve_selected_weapon_with_extra_check(
                rules, entity, obj, attacker, target, entities, interner, extra,
            )
        },
    )
}

/// [`super::combat_weapon::what_weapon_should_i_use`] with the live world.
#[allow(clippy::too_many_arguments)]
pub fn what_weapon_should_i_use_with_world<'r>(
    rules: &'r RuleSet,
    firer_entity: &GameEntity,
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    world: Option<&WeaponSelectionWorld<'_>>,
    alliances: Option<&HouseAlliances>,
    interner: &StringInterner,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts<'_>>,
    get_weapon: impl FnMut(i32) -> Option<&'r WeaponType>,
) -> i32 {
    with_world_check(
        rules,
        firer_entity,
        entities,
        terrain,
        world,
        alliances,
        interner,
        |extra| {
            what_weapon_should_i_use_with_extra_check(
                rules, obj, attacker, target, extra, get_weapon,
            )
        },
    )
}

/// [`super::combat_weapon::select_weapon_index_against_in_query`] with the
/// live world.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_index_against_in_query_with_world(
    rules: &RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    cells: Option<&NativeCellQuery<'_>>,
    alliances: Option<&HouseAlliances>,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> Option<i32> {
    with_world_check(
        rules,
        attacker_entity,
        entities,
        cells.map(|query| query.terrain()),
        world,
        alliances,
        interner,
        |extra| {
            select_weapon_index_against_in_query_with_extra_check(
                rules,
                attacker_entity,
                attacker_obj,
                attacker,
                target,
                entities,
                terrain_objects,
                overlays,
                binary_frame,
                interner,
                cells,
                alliances,
                extra,
            )
        },
    )
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::combat_weapon::{
        AttackerFacts, CellEligibilityFacts, TargetFlight, TechnoKind,
    };
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::occupancy::CellListInsertion;

    fn cell_target(bridge_flag: bool) -> TargetFacts<'static> {
        TargetFacts::Cell {
            cell: (5, 5),
            land_type: LandType::Clear.as_index(),
            tile_in_water_set: false,
            bridge_flag,
            webbable: false,
            overlay_wall: false,
            overlay_wall_wood: false,
            overlay_wall_intact: false,
            techno_content: None,
        }
    }

    /// Phobos `MultiWeaponCanFire` asks `CellClass::GetContent` for a
    /// `CanTarget=land` weapon, whose `explicitEmptyCells` gate rejects an
    /// empty cell. Both Cell and Terrain targets must read live occupancy, and
    /// the bridge flag selects the deck list rather than the ground list.
    #[test]
    fn cell_and_terrain_eligibility_read_live_occupancy_content() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [VehicleTypes]\n0=MW\n[MW]\nStrength=100\nPrimary=W\n\
             [WeaponTypes]\n0=W\n[W]\nDamage=1\nCanTarget=land\nWarhead=WH\n\
             [Warheads]\n0=WH\n[WH]\nVerses=100%\n",
        ))
        .unwrap();
        let weapon = rules.weapon("W").unwrap();
        let interner = crate::sim::intern::test_interner();
        let firer = GameEntity::test_default(1, "MW", "Americans", 0, 0);
        let houses = Houses::default();
        let bombs = BombList::default();
        let attacker = AttackerFacts {
            kind: TechnoKind::Unit,
            veterancy: 0,
            current_weapon_number: 0,
            open_transport_weapon: None,
            gattling_stage: 0,
            deploy_fire_active: false,
            is_occupied_building: false,
            drain_target_active: false,
            mission_is_unload: false,
            is_overpowered_building: false,
            aircraft_spawn_collision: false,
            ammo: -1,
            owner: None,
            in_open_topped_transport: false,
            building_upgraded: false,
        };
        fn allows(
            rules: &RuleSet,
            firer: &GameEntity,
            houses: &Houses,
            interner: &StringInterner,
            bombs: &BombList,
            occupancy: &OccupancyGrid,
            attacker: &AttackerFacts,
            target: &TargetFacts<'_>,
            weapon: &WeaponType,
        ) -> bool {
            let entities = EntityStore::default();
            WorldCheck {
                rules,
                firer,
                entities: &entities,
                houses,
                alliances: None,
                interner,
                bombs: Some(bombs),
                occupancy: Some(occupancy),
                terrain: None,
            }
            .allows(attacker, target, weapon)
        }
        let check = |occupancy: &OccupancyGrid, target: &TargetFacts<'_>| {
            allows(
                &rules, &firer, &houses, &interner, &bombs, occupancy, &attacker, target, weapon,
            )
        };

        let empty = OccupancyGrid::new();
        assert!(!check(&empty, &cell_target(false)));
        assert!(!check(
            &empty,
            &TargetFacts::Terrain {
                cell: Some(CellEligibilityFacts {
                    cell: (5, 5),
                    land_type: LandType::Clear.as_index(),
                    bridge_flag: false,
                    techno_content: None,
                    world_coord: None,
                }),
            }
        ));
        assert!(
            check(&empty, &TargetFacts::Terrain { cell: None }),
            "a Terrain target without a cell cannot fail the cell gate"
        );

        let mut occupancy = OccupancyGrid::new();
        occupancy.add(
            5,
            5,
            7,
            MovementLayer::Ground,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        assert!(check(&occupancy, &cell_target(false)));
        assert!(check(
            &occupancy,
            &TargetFacts::Terrain {
                cell: Some(CellEligibilityFacts {
                    cell: (5, 5),
                    land_type: LandType::Clear.as_index(),
                    bridge_flag: false,
                    techno_content: None,
                    world_coord: None,
                }),
            }
        ));
        assert!(!check(&occupancy, &cell_target(true)));
        assert!(!crate::sim::world::native_cell_has_techno_content(
            &occupancy,
            true,
            (5, 5)
        ));
        assert!(crate::sim::world::native_cell_has_techno_content(
            &occupancy,
            false,
            (5, 5)
        ));

        occupancy.add(
            5,
            5,
            8,
            MovementLayer::Bridge,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        assert!(check(&occupancy, &cell_target(true)));
        assert!(crate::sim::world::native_cell_has_techno_content(
            &occupancy,
            true,
            (5, 5)
        ));
    }

    /// A marked target becomes airborne at two levels (208 leptons).
    /// An unmarked target never reports airborne.
    #[test]
    fn multi_weapon_is_in_air_uses_marked_two_level_threshold() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [VehicleTypes]\n0=TGT\n[TGT]\nStrength=100\n",
        ))
        .unwrap();
        let interner = crate::sim::intern::test_interner();
        let target_obj = rules.object("TGT").unwrap();
        let mut entity = GameEntity::test_default(2, "TGT", "Americans", 0, 0);
        for (z, marked, expected) in [(207, true, false), (208, true, true), (500, false, false)] {
            entity.position.set_exact_z_leptons_for_test(Some(z));
            let mut status = crate::sim::entity_store::HotStatus::default();
            status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(marked);
            let facts = TargetFacts::Techno {
                obj: target_obj,
                kind: TechnoKind::Unit,
                flight: TargetFlight::Live {
                    entity: &entity,
                    status,
                    terrain: None,
                    rules: &rules,
                    interner: &interner,
                },
                on_bridge: false,
                cell_bridge: false,
                cell_land_type: LandType::Clear.as_index(),
                submerged: false,
                cloak_state: 0,
                disguised: false,
                under_emp: false,
                is_ally: false,
                webbable: false,
                owner: None,
                health: None,
                veterancy: 0,
                driver_killed: false,
                bunker_linked: false,
            };
            assert_eq!(facts.is_in_air(), expected, "z={z} marked={marked}");
            assert_eq!(facts.is_high_flying(), expected, "z={z} marked={marked}");
        }
    }

    /// Phobos `GetRangeWithModifiers` (`Ext/WeaponType/Body.cpp:404..468`)
    /// applies `max(VeteranRange, 0)` when the source has the `RANGE` rank
    /// ability: veteran reads `VeteranAbilities`, elite either tier; a type
    /// override replaces `[General] VeteranRange` (default 1.0).
    #[test]
    fn phobos_veteran_range_multiplies_only_with_range_ability() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\nVeteranRange=1.5\n\
             [VehicleTypes]\n0=TNK\n1=TNK2\n2=TNKZ\n3=TNKNO\n\
             [TNK]\nStrength=100\nPrimary=W\nVeteranAbilities=RANGE\n\
             [TNK2]\nStrength=100\nPrimary=W\nVeteranRange=0.5\nVeteranAbilities=RANGE\n\
             [TNKZ]\nStrength=100\nPrimary=W\nVeteranRange=-2\nVeteranAbilities=RANGE\n\
             [TNKNO]\nStrength=100\nPrimary=W\n\
             [WeaponTypes]\n0=W\n[W]\nDamage=1\nRange=4\nWarhead=WH\n\
             [Warheads]\n0=WH\n[WH]\nVerses=100%\n",
        ))
        .unwrap();
        for name in ["TNK", "TNK2", "TNKZ", "TNKNO"] {
            crate::sim::intern::test_intern(name);
        }
        let interner = crate::sim::intern::test_interner();
        let range = |name: &str, rank: u16| {
            let mut entity = GameEntity::test_default(1, name, "Americans", 0, 0);
            entity.veterancy.set_rank_for_test(rank);
            let obj = rules.object(name).unwrap();
            let multiplier =
                crate::sim::attach_effect_state::veteran_range_multiplier(&entity, obj, &rules);
            let value = crate::sim::attach_effect_state::range_with_modifiers(
                &entity, "W", 1024, &rules, None, &interner,
            );
            (multiplier, value)
        };
        assert_eq!(range("TNK", 0), (None, 1024));
        assert_eq!(range("TNK", 100), (Some(1.5), 1536));
        assert_eq!(range("TNK", 200), (Some(1.5), 1536));
        assert_eq!(range("TNK2", 100), (Some(0.5), 512));
        assert_eq!(range("TNKZ", 100), (Some(0.0), 0));
        assert_eq!(range("TNKNO", 100), (None, 1024));
        let mut veteran = GameEntity::test_default(1, "TNK", "Americans", 0, 0);
        veteran.veterancy.set_rank_for_test(100);
        assert_eq!(
            crate::sim::attach_effect_state::range_with_modifiers(
                &veteran, "W", -512, &rules, None, &interner,
            ),
            -512
        );
    }
}
