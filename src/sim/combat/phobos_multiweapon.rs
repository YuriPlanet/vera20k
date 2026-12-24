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
    houses: &'a Houses,
    alliances: Option<&'a HouseAlliances>,
    interner: &'a StringInterner,
    bombs: &'a BombList,
    occupancy: Option<&'a OccupancyGrid>,
}

impl WorldCheck<'_> {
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
                    if let (Some(source), Some(destination)) = (attacker.owner, owner) {
                        let allowed = match self.alliances {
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
                        };
                        if !allowed {
                            return false;
                        }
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
                    let attached_bomb = self.bombs.has_bomb(entity.stable_id());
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
                            || entity.parasite().is_infested())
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
}

#[allow(clippy::too_many_arguments)]
fn with_world_check<R>(
    rules: &RuleSet,
    firer: &GameEntity,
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
        houses: world.houses,
        alliances,
        interner,
        bombs: world.bombs,
        occupancy: world.occupancy,
    };
    let closure = |attacker: &AttackerFacts, target: &TargetFacts<'_>, weapon: &WeaponType| {
        check.allows(attacker, target, weapon)
    };
    run(Some(&closure))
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
    alliances: Option<&HouseAlliances>,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> Option<super::combat_weapon::SelectedWeapon<'a>> {
    with_world_check(rules, entity, world, alliances, interner, |extra| {
        resolve_selected_weapon_with_extra_check(
            rules, entity, obj, attacker, target, entities, interner, extra,
        )
    })
}

/// [`super::combat_weapon::what_weapon_should_i_use`] with the live world.
#[allow(clippy::too_many_arguments)]
pub fn what_weapon_should_i_use_with_world<'r>(
    rules: &'r RuleSet,
    firer_entity: &GameEntity,
    world: Option<&WeaponSelectionWorld<'_>>,
    alliances: Option<&HouseAlliances>,
    interner: &StringInterner,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts<'_>>,
    get_weapon: impl FnMut(i32) -> Option<&'r WeaponType>,
) -> i32 {
    with_world_check(rules, firer_entity, world, alliances, interner, |extra| {
        what_weapon_should_i_use_with_extra_check(rules, obj, attacker, target, extra, get_weapon)
    })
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
            WorldCheck {
                rules,
                firer,
                houses,
                alliances: None,
                interner,
                bombs,
                occupancy: Some(occupancy),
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

    /// `IsInAir` (`0x005F6B90`) is marked + two levels (208 leptons), not any
    /// positive altitude: 207 is still below the threshold, while an unmarked
    /// target never reports airborne.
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
                is_ally: false,
                webbable: false,
                owner: None,
                health: None,
            };
            assert_eq!(facts.is_in_air(), expected, "z={z} marked={marked}");
            assert_eq!(facts.is_high_flying(), expected, "z={z} marked={marked}");
        }
    }
}
