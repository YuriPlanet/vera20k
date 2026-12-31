//! VERA's one-shot commands for the local player in an offline skirmish.

use crate::map::cell_index::square_ring_cells;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::build_site::can_place_building_at;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::cell_rect::{CellPassabilityArgs, CellRef, check_cell_passability};
use crate::sim::find_nearby_cell::RADIUS_HARD_CAP;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::Simulation;
use crate::sim::world::terrain_cell_level;

pub const MAX_SPAWN_COUNT: u16 = 2_000;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkirmishCheat {
    Money(i32),
    SpySat,
    /// Saved before cursor placement. This form always uses the original base position.
    Spawn {
        type_id: String,
        count: u16,
    },
    /// Store the selected map cell so playback is independent of the camera and pointer.
    SpawnAt {
        type_id: String,
        count: u16,
        cell: (u16, u16),
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheatEffect {
    Money(i32),
    SpySat,
    Spawned {
        placed: u16,
        requested: u16,
        type_id: String,
    },
}

/// Chat validates the order before choosing a location. Placement and replay
/// resolve it against the same match rules when executing it.
pub fn skirmish_spawn_type<'a>(
    rules: &'a RuleSet,
    type_id: &str,
    count: u16,
) -> Result<&'a ObjectType, &'static str> {
    if !(1..=MAX_SPAWN_COUNT).contains(&count) {
        return Err("VERA:CheatUsage");
    }
    // A vehicle keeps its ID even if a mod also registers infantry under
    // that name. Existing commands and replays resolved vehicles first.
    rules
        .object_in_category(ObjectCategory::Vehicle, type_id)
        .or_else(|| rules.task_force_member_object(type_id))
        .ok_or("VERA:CheatUnit")
}

/// The catalog and existing replays prefer mobile types when a mod registers
/// the same ID as both a unit and a building. Use that choice for the cursor
/// and for execution.
pub fn skirmish_placeable_type<'a>(
    rules: &'a RuleSet,
    type_id: &str,
    count: u16,
) -> Result<&'a ObjectType, &'static str> {
    match skirmish_spawn_type(rules, type_id, count) {
        Err("VERA:CheatUnit") => rules
            .object_in_category(ObjectCategory::Building, type_id)
            .ok_or("VERA:CheatUnit"),
        result => result,
    }
}

/// Upgrades target the clicked host cell even if a mod gives them a large foundation.
pub fn cheat_building_origin(object: &ObjectType, cursor: (u16, u16)) -> (u16, u16) {
    if object.building_upgrade().host().is_some() {
        cursor
    } else {
        object.foundation.placement_origin_at_cursor(cursor)
    }
}

fn cheat_building_admits(
    sim: &Simulation,
    object: &ObjectType,
    owner: InternedId,
    cell: (u16, u16),
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
) -> bool {
    if object.building_upgrade().host().is_some() {
        return sim.cheat_upgrade_host_admits(owner, object, cell, rules);
    }
    can_place_building_at(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules,
        Some(registry),
        object,
        (cell.0 as i16, cell.1 as i16),
        Some(owner),
        None,
        None,
    )
}

impl Simulation {
    pub fn apply_skirmish_cheat(
        &mut self,
        cheat: &SkirmishCheat,
        rules: &RuleSet,
    ) -> Result<CheatEffect, &'static str> {
        // Offline Skirmish only: no lockstep peers, and multiplayer rules
        // rather than a campaign's.
        if self.session.execution_topology().is_lockstep()
            || !self
                .session
                .rule_policy()
                .bootstrap()
                .uses_multiplayer_rules()
        {
            return Err("VERA:CheatUnavailable");
        }
        let owner = self
            .session
            .current_house()
            .ok_or("VERA:CheatUnavailable")?;
        let house = self.houses.get(&owner).ok_or("VERA:CheatUnavailable")?;
        if self.session.is_observer_house(owner)
            || house.is_defeated()
            || !house.is_controlled_by_human(self.session.rule_policy())
        {
            return Err("VERA:CheatUnavailable");
        }
        let _canonical = self.effective_shared_cell_dummy().attach_canonical();
        match cheat {
            SkirmishCheat::Money(amount) => {
                if *amount <= 0 {
                    return Err("VERA:CheatUsage");
                }
                let wallet = house.economy();
                if wallet
                    .credits()
                    .max(wallet.available_money())
                    .checked_add(*amount)
                    .is_none()
                {
                    return Err("VERA:CheatFunds");
                }
                self.note_revision();
                crate::sim::credit_income::add_credits(&mut self.houses, owner, *amount);
                Ok(CheatEffect::Money(*amount))
            }
            SkirmishCheat::SpySat => {
                self.note_revision();
                // The Reveal crate and the Spy Satellite use MapClass::Reveal @ 0x00577D90.
                self.house_maps().set_explored(owner, true, rules);
                Ok(CheatEffect::SpySat)
            }
            SkirmishCheat::Spawn { type_id, count } => {
                self.spawn_skirmish_placeable(owner, type_id, *count, None, rules)
            }
            SkirmishCheat::SpawnAt {
                type_id,
                count,
                cell,
            } => self.spawn_skirmish_placeable(owner, type_id, *count, Some(*cell), rules),
        }
    }

    pub(crate) fn spawn_skirmish_placeable(
        &mut self,
        owner: InternedId,
        type_id: &str,
        count: u16,
        at: Option<(u16, u16)>,
        rules: &RuleSet,
    ) -> Result<CheatEffect, &'static str> {
        let (object, anchor) = self.validate_skirmish_spawn_plan(owner, type_id, count, at, rules)?;
        if object.category == ObjectCategory::Building {
            self.spawn_skirmish_buildings(owner, object, count, anchor, rules)
        } else {
            self.spawn_skirmish_units(owner, object, count, anchor, rules, |_| {})
        }
    }

    pub(crate) fn validate_skirmish_spawn_plan<'a>(
        &self,
        owner: InternedId,
        type_id: &str,
        count: u16,
        at: Option<(u16, u16)>,
        rules: &'a RuleSet,
    ) -> Result<(&'a ObjectType, (u16, u16)), &'static str> {
        let object = skirmish_placeable_type(rules, type_id, count)?;
        // Reject an invalid wall before a trainer write can end replay recording.
        if object.category == ObjectCategory::Building
            && object.wall
            && crate::sim::production::linked_wall_overlay_id(object, rules.overlay_registry()).is_none()
        {
            return Err("VERA:CheatUnit");
        }
        Ok((object, self.skirmish_anchor(owner, at)?))
    }

    /// An explicit point must be playable. An implicit point follows the
    /// house's base, falling back to a surviving unit before deployment.
    pub(crate) fn skirmish_anchor(
        &self,
        owner: InternedId,
        at: Option<(u16, u16)>,
    ) -> Result<(u16, u16), &'static str> {
        let bounds = self.playfield_bounds().ok_or(if at.is_some() {
            "VERA:CheatPointAtMap"
        } else {
            "VERA:CheatNoBase"
        })?;
        let in_playfield = |cell: &crate::map::resolved_terrain::ResolvedTerrainCell| {
            bounds.contains_height_aware_packed(
                i32::from(cell.rx),
                i32::from(cell.ry),
                cell.level as i8,
                cell.slope_type,
            )
        };
        let anchor = match at {
            Some((x, y)) => {
                if !self
                    .resolved_terrain()
                    .and_then(|grid| grid.cell(x, y))
                    .is_some_and(in_playfield)
                {
                    return Err("VERA:CheatPointAtMap");
                }
                (x, y)
            }
            None => self
                .houses
                .get(&owner)
                .and_then(|house| house.base_center())
                .or_else(|| {
                    self.entities()
                        .iter_with_core()
                        .find(|(_, e, core)| {
                            e.owner() == owner && core.status().is_live_on_map(core.is_alive())
                        })
                        .map(|(_, e, _)| (e.position.rx(), e.position.ry()))
                })
                .ok_or("VERA:CheatNoBase")?,
        };
        Ok(anchor)
    }

    pub(crate) fn spawn_skirmish_units(
        &mut self,
        owner: InternedId,
        object: &ObjectType,
        count: u16,
        (cx, cy): (u16, u16),
        rules: &RuleSet,
        mut on_placed: impl FnMut(u64),
    ) -> Result<CheatEffect, &'static str> {
        let bounds = self.playfield_bounds().ok_or("VERA:CheatPointAtMap")?;
        let in_playfield = |cell: &crate::map::resolved_terrain::ResolvedTerrainCell| {
            bounds.contains_height_aware_packed(
                i32::from(cell.rx),
                i32::from(cell.ry),
                cell.level as i8,
                cell.slope_type,
            )
        };
        let center = (i32::from(cx), i32::from(cy));
        let passability = CellPassabilityArgs {
            speed_type: object.speed_type,
            ignore_infantry: false,
            ignore_vehicles: false,
            zone: None,
            movement_zone: object.movement_zone,
            level: None,
            is_bridge: false,
        };
        self.note_revision();
        let mut placed = 0;
        let max_radius = if count > 1_000 {
            i32::from(RADIUS_HARD_CAP).max(64)
        } else {
            i32::from(RADIUS_HARD_CAP)
        };
        let rings = (1..=max_radius).flat_map(|r| square_ring_cells(center, r));
        for (x, y) in std::iter::once(center).chain(rings) {
            let (Ok(rx), Ok(ry)) = (u16::try_from(x), u16::try_from(y)) else {
                continue;
            };
            let Some(cell) = self
                .map
                .resolved_terrain
                .as_ref()
                .and_then(|t| t.cell(rx, ry))
            else {
                continue;
            };
            if !in_playfield(cell)
                || cell.bridge_facts.has_structural_bridge()
                || !self
                    .occupancy()
                    .is_empty_on_layer(rx, ry, MovementLayer::Ground)
                || self.terrain_objects.cell_index().contains_key(&(rx, ry))
                || self
                    .map
                    .overlay_grid
                    .as_ref()
                    .and_then(|grid| grid.cell(rx, ry).overlay_id)
                    .is_some_and(|id| {
                        rules
                            .overlay_registry()
                            .flags(id)
                            .is_none_or(|flags| !flags.tiberium)
                    })
                || !check_cell_passability(
                    &CellRef::Real(cell),
                    passability,
                    &cell_passability_map(
                        &self.substrate.raw_cell_occupation,
                        self.map.zone_grid.as_ref(),
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                    ),
                )
                .admits()
            {
                continue;
            }
            let type_id = self.interner.intern(&object.id);
            if let Some(id) = self
                .spawn_resolved_object_at_height(
                    object,
                    type_id,
                    owner,
                    rx,
                    ry,
                    0,
                    cell.level,
                    rules,
                    Some(rules.overlay_registry()),
                )
                .filter(|&id| self.entities().is_live_on_map(id))
            {
                on_placed(id);
                placed += 1;
                if placed == count {
                    break;
                }
            }
        }
        // Even a refused Unlimbo can have consumed a constructor RNG draw and an ID.
        // Keep the attempt in the replay when the command placed fewer than requested.
        Ok(CheatEffect::Spawned {
            placed,
            requested: count,
            type_id: object.id.clone(),
        })
    }

    /// Place finished buildings around the clicked cell, starting with the
    /// foundation centered on the cursor just like normal construction. Each
    /// candidate origin is checked through the shared foundation/terrain
    /// authority (`can_place_building_at`, or the upgrade-host predicate), so
    /// buildings never overlap and still respect slopes, bridges, ore and
    /// map bounds. The build-area proximity ring is deliberately bypassed
    /// because this is an offline cheat.
    fn spawn_skirmish_buildings(
        &mut self,
        owner: InternedId,
        object: &ObjectType,
        count: u16,
        (cx, cy): (u16, u16),
        rules: &RuleSet,
    ) -> Result<CheatEffect, &'static str> {
        let registry = rules.overlay_registry();
        let is_upgrade = object.building_upgrade().host().is_some();
        let origin = cheat_building_origin(object, (cx, cy));
        self.note_revision();
        let mut placed = 0_u16;
        let max_radius = if count > 1_000 {
            i32::from(RADIUS_HARD_CAP).max(64)
        } else {
            i32::from(RADIUS_HARD_CAP)
        };
        let center = (i32::from(origin.0), i32::from(origin.1));
        let rings = (1..=max_radius).flat_map(|r| square_ring_cells(center, r));
        for (x, y) in std::iter::once(center).chain(rings) {
            let (Ok(rx), Ok(ry)) = (u16::try_from(x), u16::try_from(y)) else {
                continue;
            };
            if !cheat_building_admits(self, object, owner, (rx, ry), rules, registry) {
                continue;
            }
            let interned = self.interner.intern(&object.id);
            let z = terrain_cell_level(self.map.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
            let Some(id) = self.spawn_resolved_object_at_height(
                object,
                interned,
                owner,
                rx,
                ry,
                0,
                z,
                rules,
                Some(registry),
            ) else {
                continue;
            };
            // Both a wall's overlay and an installed upgrade consume their
            // temporary structure entity on Unlimbo, so their live-on-map
            // check would always be false; `Some(id)` already means revealed.
            if object.wall || is_upgrade || self.entities().is_live_on_map(id) {
                crate::sim::building_art::enable_cheat_placed_tech_building(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    id,
                    rules,
                );
                // `spawn_resolved_object_at_height` only runs `grand_opening`
                // for a human-controlled owner, so a cheat placement into an
                // AI house would otherwise leave its ProduceCash timer dead.
                // Arming here is idempotent for the human case (same frame).
                crate::sim::credit_income::produce_cash_on_grand_opening(
                    &self.interner,
                    &self.session,
                    &mut self.substrate,
                    id,
                    rules,
                );
                self.apply_world_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
                self.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
                placed += 1;
                if placed == count {
                    break;
                }
            }
        }
        Ok(CheatEffect::Spawned {
            placed,
            requested: count,
            type_id: object.id.clone(),
        })
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;

    fn cheat_building_arena() -> (Simulation, RuleSet) {
        let ini = IniFile::from_str(
            "\
[General]
GDIGateOne=GAGATE
SideGateOne=,,YAGATE,FGATE
OverlayWalls=2,26,4,5
[BuildingTypes]
0=GAPOWR
1=GAGATE
2=GAWALL
3=GAFENCE
4=NAYARD
5=GAPLUG
[OverlayTypes]
0=GASAND
1=CYCL
2=GAWALL
3=TIB01
4=YAWALL
5=FWALL
6=XWALL
[GAPOWR]
Strength=750
Upgrades=1
[GAGATE]
Strength=1000
Gate=yes
[NAYARD]
Strength=1500
WaterBound=yes
Naval=yes
[GAWALL]
Strength=300
Wall=yes
[GAFENCE]
Strength=300
LaserFence=yes
[GAPLUG]
Strength=100
PowersUpBuilding=GAPOWR
[GASAND]
Wall=yes
[CYCL]
[GAWALL]
Wall=yes
[TIB01]
Tiberium=yes
[YAWALL]
Wall=yes
[Clear]
Buildable=yes
Float=0%
",
        );
        let art = IniFile::from_str(
            "\
[GAPOWR]
Foundation=2x2
[GAGATE]
Foundation=1x1
[GAWALL]
Foundation=1x1
ToOverlay=GAWALL
[GAFENCE]
Foundation=1x1
[NAYARD]
Foundation=2x2
[GAPLUG]
Foundation=1x1
",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("rules");
        rules.install_art_data(ArtRegistry::from_ini(&art));
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let owner = sim.interner.intern("Player");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 500, 10));
        sim.session.set_current_house_for_test(Some(owner));
        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            ScenarioGameMode::Skirmish,
        );
        (sim, rules)
    }

    #[test]
    fn cheat_building_catalog_resolves_walls_and_upgrades() {
        let (_, rules) = cheat_building_arena();
        for id in ["GAPOWR", "GAWALL", "GAPLUG"] {
            assert_eq!(
                skirmish_placeable_type(&rules, id, 3).map(|obj| obj.id.as_str()),
                Ok(id)
            );
        }
        assert_eq!(
            skirmish_placeable_type(&rules, "GAPOWR", MAX_SPAWN_COUNT + 1).err(),
            Some("VERA:CheatUsage")
        );
    }

    #[test]
    fn spawn_keeps_mobile_priority_for_a_shared_mod_id() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=SHARED\n[BuildingTypes]\n0=SHARED\n[SHARED]\nStrength=300\n",
        ))
        .unwrap();
        assert!(rules.object_in_category(ObjectCategory::Building, "SHARED").is_some());
        assert_eq!(
            skirmish_placeable_type(&rules, "SHARED", 1).unwrap().category,
            ObjectCategory::Vehicle
        );
    }

    #[test]
    fn cheat_preview_skips_factory_and_range_but_requires_a_valid_upgrade_host() {
        let (mut sim, rules) = cheat_building_arena();
        let preview = |sim: &Simulation, id: &str| {
            crate::sim::production::placement_preview_for_cheat_with_overlays(
                sim, &rules, "Player", id, 10, 10, Some(rules.overlay_registry()),
            )
            .unwrap()
        };
        let plant = preview(&sim, "GAPOWR");
        assert!(plant.valid && plant.foundation_visible && plant.in_build_area);
        assert!(!preview(&sim, "GAPLUG").valid);
        sim.apply_skirmish_cheat(
            &SkirmishCheat::SpawnAt {
                type_id: "GAPOWR".into(),
                count: 1,
                cell: (10, 10),
            },
            &rules,
        )
        .unwrap();
        assert!(!preview(&sim, "GAPOWR").valid);
        assert!(preview(&sim, "GAPLUG").valid);
    }

    #[test]
    fn cheat_building_placement_aligns_foundation_and_packs_around_target() {
        let (mut sim, rules) = cheat_building_arena();
        // No base exists in the arena: the build-area ring must be bypassed.
        assert_eq!(
            sim.apply_skirmish_cheat(
                &SkirmishCheat::SpawnAt {
                    type_id: "GAPOWR".into(),
                    count: 4,
                    cell: (10, 10),
                },
                &rules
            ),
            Ok(CheatEffect::Spawned {
                placed: 4,
                requested: 4,
                type_id: "GAPOWR".into(),
            })
        );
        let origins: Vec<(u16, u16)> = sim
            .entities()
            .iter_with_hot()
            .filter(|(_, e, hot)| {
                hot.status().is_live_on_map(hot.is_alive())
                    && sim.resolve(e.type_ref()) == "GAPOWR"
            })
            .map(|(_, e, _)| (e.position.rx(), e.position.ry()))
            .collect();
        assert_eq!(origins.len(), 4);
        assert!(
            origins.contains(&(10, 10)),
            "2x2 origin aligned with the clicked cell (10,10): {origins:?}"
        );
        let mut occupied = std::collections::HashSet::new();
        for (x, y) in origins {
            for dx in 0..2 {
                for dy in 0..2 {
                    assert!(
                        occupied.insert((x + dx, y + dy)),
                        "foundations overlapped at ({},{})",
                        x + dx,
                        y + dy
                    );
                }
            }
        }
    }

    #[test]
    fn malformed_wall_is_rejected_before_marking_the_trainer_modified() {
        let (mut sim, mut rules) = cheat_building_arena();
        sim.set_debug_session_context(crate::sim::cheats::DebugSessionContext::Offline);
        rules.object_mut_for_test("GAWALL").unwrap().to_overlay = None;
        let cell = Some((10, 10));
        assert_eq!(
            sim.can_trainer_spawn_units("GAWALL", 1, cell, None, &rules),
            Err("VERA:CheatUnit")
        );
        assert_eq!(
            sim.trainer_spawn_units("GAWALL", 1, cell, None, &rules),
            Err("VERA:CheatUnit")
        );
        assert!(!sim.trainer_modified());
    }

    #[test]
    fn cheat_building_walls_stamp_their_linked_overlay() {
        let (mut sim, rules) = cheat_building_arena();
        sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
        let owner = sim.session.current_house();
        assert_eq!(
            sim.apply_skirmish_cheat(
                &SkirmishCheat::SpawnAt {
                    type_id: "GAWALL".into(),
                    count: 3,
                    cell: (10, 10),
                },
                &rules
            ),
            Ok(CheatEffect::Spawned {
                placed: 3,
                requested: 3,
                type_id: "GAWALL".into(),
            })
        );
        let grid = sim.map.overlay_grid.as_ref().expect("overlay grid");
        let wall_cells: Vec<_> = (0..32)
            .flat_map(|x| (0..32).map(move |y| (x, y)))
            .filter(|&(x, y)| {
                let cell = grid.cell(x, y);
                cell.overlay_id == Some(2) && cell.wall_owner == owner
            })
            .collect();
        assert!(
            wall_cells.len() >= 3,
            "expected at least 3 owned GAWALL overlay cells, got {wall_cells:?}"
        );
    }

    #[test]
    fn cheat_building_upgrade_installs_on_an_existing_host() {
        let (mut sim, rules) = cheat_building_arena();
        assert_eq!(
            sim.apply_skirmish_cheat(
                &SkirmishCheat::SpawnAt {
                    type_id: "GAPOWR".into(),
                    count: 1,
                    cell: (10, 10),
                },
                &rules
            ),
            Ok(CheatEffect::Spawned {
                placed: 1,
                requested: 1,
                type_id: "GAPOWR".into(),
            })
        );
        assert_eq!(
            sim.apply_skirmish_cheat(
                &SkirmishCheat::SpawnAt {
                    type_id: "GAPLUG".into(),
                    count: 1,
                    cell: (10, 10),
                },
                &rules
            ),
            Ok(CheatEffect::Spawned {
                placed: 1,
                requested: 1,
                type_id: "GAPLUG".into(),
            })
        );
        let hosts: Vec<_> = sim
            .entities()
            .iter_with_hot()
            .filter(|(_, e, hot)| {
                sim.resolve(e.type_ref()) == "GAPOWR"
                    && hot.status().is_live_on_map(hot.is_alive())
            })
            .collect();
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].1.building_upgrades().count(), 1);
        // The temporary upgrade structure is consumed on install.
        assert_eq!(
            sim.entities()
                .iter_with_hot()
                .filter(|(_, e, hot)| {
                    sim.resolve(e.type_ref()) == "GAPLUG"
                        && hot.status().is_live_on_map(hot.is_alive())
                })
                .count(),
            0
        );
    }

    /// Skirmish fixture with a retail-style `NeedsEngineer=yes` oil derrick.
    /// Rival base anchors keep the skirmish from ending before its first
    /// ProduceCash payout.
    fn cheat_needs_engineer_oil_fixture() -> (Simulation, RuleSet, InternedId, InternedId) {
        let ini = IniFile::from_str(
            "\
[BuildingTypes]
0=OIL
1=GAPOWR
[OIL]
Strength=1000
NeedsEngineer=yes
ProduceCashStartup=1000
ProduceCashAmount=20
ProduceCashDelay=100
[GAPOWR]
Strength=750
[Clear]
Buildable=yes
Float=0%
",
        );
        let art = IniFile::from_str("[OIL]\nFoundation=1x1\n[GAPOWR]\nFoundation=2x2\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("rules");
        rules.install_art_data(ArtRegistry::from_ini(&art));

        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let owner = sim.interner.intern("Player");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 500, 10));
        let ai = sim.interner.intern("Soviet");
        sim.houses
            .register(HouseState::new(ai, 1, None, false, 500, 10));
        sim.spawn_object("GAPOWR", "Player", 40, 40, 0, &rules)
            .expect("player base");
        sim.spawn_object("GAPOWR", "Soviet", 44, 44, 0, &rules)
            .expect("soviet base");
        sim.session.set_current_house_for_test(Some(owner));
        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            ScenarioGameMode::Skirmish,
        );
        sim.set_debug_session_context(crate::sim::cheats::DebugSessionContext::Offline);
        (sim, rules, owner, ai)
    }

    /// Retail oil derricks (`CAOILD`) carry `NeedsEngineer=yes`. A cheat
    /// placement skips engineer capture, so the finished building must still
    /// get HasEngineer and its stuff enabled, or its ProduceCash payout is
    /// gated off forever by `building_operational_state`.
    #[test]
    fn cheat_spawned_needs_engineer_oil_derrick_pays_cash() {
        let (mut sim, rules, owner, _) = cheat_needs_engineer_oil_fixture();
        assert_eq!(
            sim.trainer_spawn_units("OIL", 1, Some((10, 10)), None, &rules),
            Ok(CheatEffect::Spawned {
                placed: 1,
                requested: 1,
                type_id: "OIL".into(),
            })
        );
        let (id, _, _) = sim
            .entities()
            .iter_with_core()
            .find(|(_, e, _)| sim.resolve(e.type_ref()) == "OIL")
            .expect("oil entity");
        let oil = sim.entities().get(id).expect("oil entity");
        assert!(oil.building.building_has_engineer.is_set());
        assert!(oil.building_art.stuff_enabled());
        let grid = crate::sim::pathfinding::PathGrid::new(32, 32);
        for _ in 0..150 {
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
        }
        assert_eq!(
            sim.houses[&owner].economy().credits(),
            520,
            "cheat-spawned oil derrick must pay its ProduceCash amount"
        );
    }

    /// `trainer_spawn_units` can name an AI house. Its cheat placement does
    /// not get `grand_opening`, so the ProduceCash timer must be armed by the
    /// cheat placer itself for the derrick to pay its owner.
    #[test]
    fn cheat_spawned_needs_engineer_oil_derrick_for_ai_pays_cash() {
        let (mut sim, rules, _, ai) = cheat_needs_engineer_oil_fixture();
        assert_eq!(
            sim.trainer_spawn_units("OIL", 1, Some((10, 10)), Some("Soviet"), &rules),
            Ok(CheatEffect::Spawned {
                placed: 1,
                requested: 1,
                type_id: "OIL".into(),
            })
        );
        let (id, _, _) = sim
            .entities()
            .iter_with_core()
            .find(|(_, e, _)| sim.resolve(e.type_ref()) == "OIL")
            .expect("oil entity");
        let oil = sim.entities().get(id).expect("oil entity");
        assert_eq!(oil.owner(), ai);
        assert!(oil.building.building_has_engineer.is_set());
        assert!(oil.building_art.stuff_enabled());
        let grid = crate::sim::pathfinding::PathGrid::new(32, 32);
        for _ in 0..150 {
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
        }
        assert_eq!(
            sim.houses[&ai].economy().credits(),
            520,
            "cheat-spawned AI oil derrick must pay its ProduceCash amount"
        );
    }

    #[test]
    fn money_requires_a_living_local_skirmish_player_and_room_in_the_wallet() {
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Player");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 500, 10,
            ));
        sim.session.set_current_house_for_test(Some(owner));
        let rules = RuleSet::empty_for_test();
        for mode in [
            ScenarioGameMode::Lan,
            ScenarioGameMode::Wol,
            ScenarioGameMode::Campaign,
        ] {
            crate::sim::world::install_session_mode(&mut sim.session, &mut sim.mapgen_rng, mode);
            assert_eq!(
                sim.apply_skirmish_cheat(&SkirmishCheat::Money(10000), rules),
                Err("VERA:CheatUnavailable")
            );
        }
        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            ScenarioGameMode::Skirmish,
        );
        assert_eq!(
            sim.apply_skirmish_cheat(&SkirmishCheat::Money(i32::MAX), rules),
            Err("VERA:CheatFunds")
        );
        assert_eq!(sim.houses[&owner].economy().credits(), 500);
        sim.houses.get_mut(&owner).unwrap().mark_defeated();
        assert_eq!(
            sim.apply_skirmish_cheat(&SkirmishCheat::Money(10000), rules),
            Err("VERA:CheatUnavailable")
        );
    }

}
