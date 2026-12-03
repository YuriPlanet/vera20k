//! Ordinary Building upgrade admission and host-owned installed type records.
//! Native452670/4408DF/451400/451690; controls:
//! tools/spatial_oracle/building_upgrades.{json,md}.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::building_art::advance_wall_tower_upgrade_art;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::restore_building_art_after_power_up;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::factory_owners::grant_factory_plans;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::set_building_upgrade_art_name;
use std::collections::BTreeMap;

/// Mutable BuildingType normal animation names changed by Unlimbo44099B.
/// RuleSet owns the immutable read result; this one runtime owner overlays
/// those names for every building of the affected type, including later ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct BuildingUpgradeArtNames {
    names: BTreeMap<(InternedId, u8), String>,
}

impl BuildingUpgradeArtNames {
    pub(crate) fn into_entries(self) -> impl Iterator<Item = ((InternedId, u8), String)> {
        self.names.into_iter()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub(crate) fn name(&self, type_id: InternedId, slot: u8) -> Option<&str> {
        self.names.get(&(type_id, slot)).map(String::as_str)
    }

    /// Native4409BF copies at most16 bytes into the selected normal name.
    /// Native art/type identifiers are byte strings; preserve the bounded
    /// ASCII identifiers used by retail rather than making a new type name.
    pub(crate) fn set_name(&mut self, type_id: InternedId, slot: u8, image: &str) {
        if slot >= 3 {
            return;
        }
        let end = image
            .char_indices()
            .map(|(i, c)| i + c.len_utf8())
            .take_while(|&i| i <= 16)
            .last()
            .unwrap_or(0);
        self.names.insert((type_id, slot), image[..end].to_owned());
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::UninitContext;

    /// Installs as the world callers do, UnInit-ing the consumed upgrade.
    fn install(sim: &mut Simulation, upgrade: u64, host: u64, rules: &RuleSet) -> bool {
        let installed = try_install_building_upgrade(
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.map,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &mut sim.super_weapons,
            &mut sim.alpha_shapes,
            upgrade,
            host,
            rules,
        );
        if installed {
            sim.uninit_with_context(upgrade, UninitContext::new(rules));
        }
        installed
    }
    use crate::sim::game_entity::GameEntity;

    #[test]
    fn turret_query_uses_the_retained_prefix_even_for_an_unarmed_upgrade() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=HOST\n1=TURRET\n[HOST]\nTurret=no\n[TURRET]\nTurret=yes\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let turret = sim.interner.intern("TURRET");
        let host = rules.object("HOST").unwrap();
        assert!(rules.object("TURRET").unwrap().primary().is_none());
        let slots = [None, Some(turret), None];
        assert!(BuildingUpgrades::fixture(2, slots).has_turret(host, &rules, &sim.interner));
        assert!(!BuildingUpgrades::fixture(1, slots).has_turret(host, &rules, &sim.interner));
        assert!(!BuildingUpgrades::fixture(-1, slots).has_turret(host, &rules, &sim.interner));
        assert!(BuildingUpgrades::default().has_turret(
            rules.object("TURRET").unwrap(),
            &rules,
            &sim.interner,
        ));
    }

    fn fixture(inputs: &serde_json::Value) -> (Simulation, RuleSet, u64, u64) {
        let host = inputs["host"].as_str().unwrap_or("POWER");
        let requested = inputs["requested"].as_str().unwrap_or("POWER");
        let slots = inputs["slots"].as_i64().unwrap_or(3);
        let level = inputs["level"].as_i64().unwrap_or(-1);
        let tower = if inputs["wall_tower"] == true {
            format!("[General]\nWallTower={host}\n")
        } else {
            String::new()
        };
        let image = inputs["host_image"].as_str().unwrap_or(host);
        let voxel = inputs["voxel"] == true;
        let text = format!(
            "{tower}[BuildingTypes]\n0={host}\n1=UPGRADE\n[{host}]\nStrength=100\nImage={image}\nTurretAnimIsVoxel={voxel}\nUpgrades={slots}\n[UPGRADE]\nStrength=100\nPowersUpBuilding={requested}\nPowersUpToLevel={level}\n"
        );
        let rules =
            RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&text), &IniFile::empty())
                .unwrap();
        let mut sim = Simulation::new();
        let host_type = sim.interner.intern(host);
        let upgrade_type = sim.interner.intern("UPGRADE");
        let owner = sim.interner.intern("OWNER");
        let other = sim.interner.intern("OTHER");
        let host_id =
            crate::sim::world::substrate_mut_for_test(&mut sim.substrate).allocate_stable_id();
        let upgrade_id =
            crate::sim::world::substrate_mut_for_test(&mut sim.substrate).allocate_stable_id();
        let mut host = GameEntity::test_default_of_category(
            host_id,
            host,
            "OWNER",
            1,
            1,
            EntityCategory::Structure,
        );
        host.set_type_ref_for_test(host_type);
        host.set_owner_for_test(owner);
        host.health
            .set_for_test(inputs["hp"].as_i64().unwrap_or(100) as i32);
        host.set_building_upgrades_for_test(inputs["count"].as_i64().unwrap_or(0) as i8, [None; 3]);
        let mut upgrade = GameEntity::test_default_of_category(
            upgrade_id,
            "UPGRADE",
            "OWNER",
            1,
            1,
            EntityCategory::Structure,
        );
        upgrade.set_type_ref_for_test(upgrade_type);
        upgrade.set_owner_for_test(if inputs["same_owner"] == false {
            other
        } else {
            owner
        });
        sim.substrate.entities.insert(host);
        sim.substrate.entities.insert(upgrade);
        (sim, rules, host_id, upgrade_id)
    }

    #[test]
    fn wall_tower_identity_bypasses_only_the_ordinary_power_up_capacity_check() {
        // Original452670 ->4408DF ->451400 controls, including the
        // zero-capacity WallTower and ordinary contrasts. See the native
        // reproduction and allocator boundary in building_upgrades.md.
        for (tower, capacity, voxel, count, variant) in [
            (false, 0, false, 0, -1),
            (true, 0, false, 1, 0),
            (true, 2, false, 1, 0),
            (true, 0, true, 1, -1),
            (false, 2, false, 1, -1),
        ] {
            let (mut sim, rules, host, upgrade) = fixture(&serde_json::json!({
                "host": "GADUMY", "requested": "GADUMY", "host_image": "NTIRON",
                "wall_tower": tower, "slots": capacity, "voxel": voxel,
            }));
            assert!(install(&mut sim, upgrade, host, &rules));
            let actual = sim.substrate.entities.get(host).unwrap();
            assert_eq!(actual.building_upgrades().count(), count);
            assert_eq!(actual.building_art.wall_tower_variant(), variant);
            assert_eq!(actual.building_upgrades().types()[0].is_some(), count == 1);
            assert!(actual.building_art.anim_slots()[9].is_none());
            assert!(
                !sim.substrate
                    .entities
                    .get(upgrade)
                    .unwrap()
                    .is_object_alive()
            );
        }
    }

    #[test]
    fn ordinary_install_admission_levels_hp_and_type_slots_match_native() {
        let golden = crate::test_fixture::json("tools/spatial_oracle/building_upgrades.json");
        for row in golden["admission_and_install"].as_array().unwrap() {
            let (mut sim, rules, host, upgrade) = fixture(&row["inputs"]);
            let object = rules.object("UPGRADE").unwrap();
            let owner = sim.substrate.entities.get(upgrade).unwrap().owner();
            assert_eq!(
                can_install_building_upgrade(
                    &sim.substrate.entities,
                    &sim.interner,
                    host,
                    object,
                    owner,
                    &rules
                ),
                row["admitted"] == true,
                "{}",
                row["name"]
            );
            assert_eq!(
                install(&mut sim, upgrade, host, &rules),
                row["install"]["admitted"] == true,
                "{}",
                row["name"]
            );
            let actual = sim.substrate.entities.get(host).unwrap();
            assert_eq!(
                i64::from(actual.building_upgrades().count()),
                row["install"]["count"].as_i64().unwrap(),
                "{}",
                row["name"]
            );
            assert_eq!(
                i64::from(actual.health.current()),
                row["install"]["hp"].as_i64().unwrap(),
                "{}",
                row["name"]
            );
            for (slot, native) in row["install"]["slots"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
            {
                assert_eq!(
                    actual.building_upgrades().types()[slot].is_some(),
                    native.as_u64().unwrap() != 0,
                    "{} slot{slot}",
                    row["name"]
                );
            }
            let temporary = sim.substrate.entities.get(upgrade).unwrap();
            assert_eq!(
                !temporary.lifecycle.object_alive(),
                row["admitted"] == true,
                "{}",
                row["name"]
            );
        }
    }

    #[test]
    fn ordinary_power_down_preserves_native_sparse_levels() {
        let golden = crate::test_fixture::json("tools/spatial_oracle/building_upgrades.json");
        for row in golden["removal"].as_array().unwrap() {
            let (mut sim, rules, host, _) = fixture(&serde_json::json!({}));
            let mut types = [None; 3];
            if let Some(slot) = row["initial_type_slot"].as_u64() {
                types[slot as usize] = sim.interner.get("UPGRADE");
            }
            sim.substrate
                .entities
                .get_mut(host)
                .unwrap()
                .set_building_upgrades_for_test(
                    row["initial_count"].as_i64().unwrap() as i8,
                    types,
                );
            sim.power_down_building_upgrade_for_test(host, &rules);
            let actual = sim
                .substrate
                .entities
                .get(host)
                .unwrap()
                .building_upgrades();
            assert_eq!(
                i64::from(actual.count()),
                row["count"].as_i64().unwrap(),
                "{}",
                row["name"]
            );
            for (slot, native) in row["slots"].as_array().unwrap().iter().enumerate() {
                assert_eq!(
                    actual.types()[slot].is_some(),
                    native.as_u64().unwrap() != 0,
                    "{} slot{slot}",
                    row["name"]
                );
            }
        }
    }

    #[test]
    fn power_down_uses_only_the_top_types_turret_flag_and_preserves_retained_prefix() {
        use crate::rules::art_data::ArtRegistry;
        use crate::sim::components::AnimClassSpawnDescriptor;
        let golden = crate::test_fixture::json("tools/spatial_oracle/building_upgrades.json");
        for row in golden["turret_removal"].as_array().unwrap() {
            let (mut sim, _, host, _) = fixture(&serde_json::json!({}));
            let text = format!(
                "[BuildingTypes]\n0=POWER\n1=UPGRADE\n2=LOWER\n[POWER]\nStrength=100\nTurret={}\n[UPGRADE]\nTurret={}\n[LOWER]\nTurret={}\n[Animations]\n0=N\n",
                row["host_turret"], row["top_turret"], row["lower_turret"]
            );
            let art_ini = IniFile::from_str("[N]\nLoopCount=-1\nRate=300\n");
            let mut rules =
                RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&text), &art_ini)
                    .unwrap();
            let mut art = ArtRegistry::from_ini(&art_ini);
            art.bind_anim_frame_count_for_test("N", 40);
            rules.install_art_data(art);
            sim.interner.intern("LOWER");
            let types = std::array::from_fn(|slot| {
                row["initial_slots"][slot]
                    .as_str()
                    .map(|name| sim.interner.get(name).unwrap())
            });
            sim.substrate
                .entities
                .get_mut(host)
                .unwrap()
                .set_building_upgrades_for_test(
                    row["initial_count"].as_i64().unwrap() as i8,
                    types,
                );
            // Supplied occupied slots, built through the real Anim constructor;
            // this does not claim a port of the separate slot9 producer.
            let anim_type = sim.interner.intern("N");
            let mut sentinels = Vec::new();
            for slot in [0, 1, 9] {
                let anim = crate::sim::anim_class::spawn_anim_object(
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
                    &mut sim.waves,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    &rules,
                    AnimClassSpawnDescriptor::new(
                        anim_type,
                        1,
                        1,
                        crate::util::fixed_math::SimFixed::ZERO,
                        crate::util::fixed_math::SimFixed::ZERO,
                        0,
                    ),
                )
                .unwrap();
                sim.substrate
                    .entities
                    .get_mut(host)
                    .unwrap()
                    .building_art
                    .anim_slots_mut_for_test()[slot] = Some(anim);
                sentinels.push((slot, anim));
            }
            sim.power_down_building_upgrade_for_test(host, &rules);
            let actual = sim.entities().get(host).unwrap();
            assert_eq!(
                i64::from(actual.building_upgrades().count()),
                row["count"].as_i64().unwrap(),
                "{}",
                row["name"]
            );
            for slot in 0..3 {
                assert_eq!(
                    actual.building_upgrades().types()[slot].map(|id| sim.interner.resolve(id)),
                    row["slots"][slot].as_str(),
                    "{} slot{slot}",
                    row["name"]
                );
            }
            let removed_slot = row["animation_slots"][0].as_u64().unwrap() as usize;
            for (slot, anim) in sentinels {
                assert_eq!(
                    actual.building_art.anim_slots()[slot],
                    (slot != removed_slot).then_some(anim)
                );
                assert_eq!(sim.anim(anim).is_some(), slot != removed_slot);
            }
        }
    }
}

/// Building+702 and the three Building+5EC type pointers. Installed upgrades
/// are consumed temporary Buildings, not independently live child entities.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BuildingUpgrades {
    count: i8,
    types: [Option<InternedId>; 3],
}

impl BuildingUpgrades {
    pub fn count(&self) -> i8 {
        self.count
    }

    pub fn types(&self) -> &[Option<InternedId>; 3] {
        &self.types
    }

    /// BuildingClass::HasTurret (gamemd.exe 0x004527D0): the host flag,
    /// then any turret in the signed positive installed prefix, skipping holes.
    /// Weapon availability is independent; retained types outlive temporaries.
    pub(crate) fn has_turret(
        &self,
        host: &ObjectType,
        rules: &RuleSet,
        interner: &StringInterner,
    ) -> bool {
        host.has_turret
            || self
                .types
                .iter()
                .take(usize::try_from(self.count).unwrap_or(0))
                .flatten()
                .filter_map(|&id| {
                    interner.object_type_in_category(id, ObjectCategory::Building, rules)
                })
                .any(|upgrade| upgrade.has_turret)
    }

    /// Native4515E9 checks ordinary capacity equality;4515D1 increments a
    /// WallTower without that gate. The caller has already admitted a
    /// three-slot host. Reject unsafe
    /// configurations instead of emulating native out-of-array writes.
    pub(crate) fn power_up(&mut self, capacity: i32, wall_tower: bool) -> bool {
        if (!wall_tower && i32::from(self.count) == capacity) || !(0..3).contains(&self.count) {
            return false;
        }
        self.count += 1;
        true
    }

    /// The install caller writes only the final level, even when PowerUp ran
    /// repeatedly. Explicit-level holes remain holes; native does not compact.
    pub(crate) fn commit_type(&mut self, type_id: InternedId) {
        if let Ok(slot) = usize::try_from(i32::from(self.count) - 1)
            && let Some(entry) = self.types.get_mut(slot)
        {
            *entry = Some(type_id);
        }
    }

    pub(crate) fn power_down(&mut self, removed_turret: bool) -> Option<usize> {
        if !(1..=3).contains(&self.count) {
            return None;
        }
        let slot = (self.count - 1) as usize;
        if removed_turret {
            // Building4516DC..4516E7 clears only the live top pointer. Earlier
            // types remain retained even though the counted prefix is empty.
            self.types[slot] = None;
            self.count = 0;
        } else {
            self.count -= 1;
            self.types[slot] = None;
        }
        Some(slot)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn fixture(count: i8, types: [Option<InternedId>; 3]) -> Self {
        Self { count, types }
    }
}

/// Phobos BuildingTypeExt::GetUpgradesAmount (Ext/BuildingType/Body.cpp):
/// read the owning House's Building array and the host's installed types,
/// without counting the temporary/producing upgrade object. A non-upgrade
/// returns None so the caller can use the normal presence counters.
#[cfg(feature = "phobos")]
pub(crate) fn count_owned_building_upgrades(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    owner: InternedId,
    upgrade: &ObjectType,
    rules: &RuleSet,
) -> Option<i32> {
    let host = rules.object_in_category(
        crate::rules::object_type::ObjectCategory::Building,
        upgrade.building_upgrade().host()?,
    )?;
    let host_id = interner.get(&host.id)?;
    let upgrade_id = interner.get(&upgrade.id)?;
    Some(houses.get(&owner).map_or(0, |house| {
        house
            .base_projection()
            .buildings()
            .iter()
            .filter_map(|id| entities.get(*id))
            .filter(|building| {
                building.type_ref() == host_id && building.building_upgrades().count() != 0
            })
            .map(|building| {
                building
                    .building_upgrades()
                    .types()
                    .iter()
                    .filter(|id| **id == Some(upgrade_id))
                    .count() as i32
            })
            .fold(0i32, i32::wrapping_add)
    }))
}

/// Original Building452670; Unlimbo4408DF repeats this same predicate.
/// One owner serves placement UI, flush, site search and installation.
pub(crate) fn can_install_building_upgrade(
    entities: &EntityStore,
    interner: &StringInterner,
    host_id: u64,
    upgrade: &ObjectType,
    owner: InternedId,
    rules: &RuleSet,
) -> bool {
    let Some(host) = entities.get(host_id) else {
        return false;
    };
    if host.category() != EntityCategory::Structure || host.owner() != owner {
        return false;
    }
    let Some(host_type) = interner.object_type(host.type_ref(), rules) else {
        return false;
    };
    if !upgrade
        .building_upgrade()
        .host()
        .is_some_and(|name| name.eq_ignore_ascii_case(&host_type.id))
    {
        return false;
    }
    let count = host.building_upgrades().count();
    // Native can overrun its three-pointer array for malformed capacities.
    // This common path declines such live counts instead of corrupting state.
    if !(0..3).contains(&count) {
        return false;
    }
    match upgrade.building_upgrade().level() {
        -1 => i32::from(count) < host_type.building_upgrade().slots() || count == 0,
        1..=3 => count == 0,
        _ => false,
    }
}

/// Original4408DF..440A26: consume a freshly constructed upgrade Building
/// and retain its type on the host. The caller owns candidate-world lookup
/// and, when this answers true, the consumed upgrade's UnInit: the
/// ordinary power-up path has no satellite flag (the satellite-upgrade
/// mechanism remains separate), so generic pointer disposal always runs.
#[must_use = "UnInit the consumed upgrade when true"]
pub(crate) fn try_install_building_upgrade(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &mut crate::sim::building_upgrades::BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut crate::sim::houses::Houses,
    expiry_listeners: &mut ExpiryListeners,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    super_weapons: &mut SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    temporary_id: u64,
    host_id: u64,
    rules: &RuleSet,
) -> bool {
    if temporary_id == host_id {
        return false;
    }
    let Some(temporary) = substrate.entities.get(temporary_id) else {
        return false;
    };
    if temporary.category() != EntityCategory::Structure {
        return false;
    }
    let (type_id, owner) = (temporary.type_ref(), temporary.owner());
    let Some(upgrade) = interner.object_type(type_id, rules) else {
        return false;
    };
    if !can_install_building_upgrade(
        &substrate.entities,
        interner,
        host_id,
        upgrade,
        owner,
        rules,
    ) {
        return false;
    }
    let level = upgrade.building_upgrade().level();
    let image = upgrade.image.clone();
    let host = substrate.entities.get(host_id).unwrap();
    let (host_type, old_count) = (host.type_ref(), host.building_upgrades().count());
    Simulation::invalidate_house_power(houses, power_states, owner, true);
    set_building_upgrade_art_name(
        interner,
        building_upgrade_art_names,
        host_type,
        old_count as u8,
        &image,
        rules,
    );
    for _ in 0..if level == -1 { 1 } else { level } {
        power_up_building_upgrade(
            object_placement_scope.depth(),
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            dirty_cells,
            power_states,
            alpha_shapes,
            host_id,
            rules,
        );
    }
    // Zero capacity is natively admitted and consumed but stores at+5E8,
    // before the real array. Preserve its visible HP/count/power outcome;
    // deliberately omit that unsafe unrelated memory-field corruption.
    if let Some(host) = substrate.entities.get_mut(host_id) {
        host.commit_building_upgrade_type(type_id);
    }
    // Ares 0x004409F4 -> 10014490, after the new upgrade pointer is
    // committed: the upgrade's own cash timer, then
    // UpdateFactoryOwnersPlans (100449D0) of the upgrade being put (ESI),
    // with its own type and retained Country, not the host's.
    if rules.ares_form() {
        crate::sim::credit_income::ares_produce_cash_on_put(
            session,
            substrate,
            host_id,
            upgrade.produce_cash_delay,
        );
        grant_factory_plans(&substrate.entities, interner, houses, temporary_id, rules);
    }
    crate::sim::superweapon::grant_provided_supers(
        substrate,
        interner,
        session,
        houses,
        power_states,
        super_weapons,
        rules,
        owner,
    );
    houses.request_house_tech_tree_recheck(owner);
    true
}

/// Original451400 PowerUp. HP and occupied art recovery precede both
/// branches.4514F3 checks Rules.WallTower's retained type identity; that
/// branch updates its art then increments without the ordinary capacity
/// rejection (4515E9). See tools/spatial_oracle/building_upgrades.md.
fn power_up_building_upgrade(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &crate::sim::building_upgrades::BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = substrate.entities.get(id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let (strength, capacity) = (object.strength, object.building_upgrade().slots());
    let wall_tower = rules
        .general
        .building_types
        .wall_tower
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case(&object.id));
    if entity.health.current() != strength {
        substrate.entities.get_mut(id).unwrap().health.set(strength);
        restore_building_art_after_power_up(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
        );
    }
    if wall_tower {
        advance_wall_tower_upgrade_art(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
        );
    }
    let entity = substrate.entities.get_mut(id).unwrap();
    if !entity.advance_building_upgrade_level(capacity, wall_tower) {
        return false;
    }
    if wall_tower {
        return true;
    }
    let slot = (entity.building_upgrades().count() - 1) as u8;
    let damaged = crate::sim::building_art::requested_damage_state(
        entity.health,
        strength,
        rules.general.condition_yellow,
    );
    set_building_anim_slot(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        slot,
        damaged,
        false,
        0,
        rules,
    );
    true
}

/// Original BuildingClass::PowerDown451690, called after the sale refund. A
/// null final type still removes that level; callers must validate their
/// refund object before starting a sale of malformed sparse state. A
/// removed Super provider's owned-Super refresh is its last act
/// ([`CallFollowUp::OwnedSupers`]), which its world caller applies right
/// after the call.
pub(crate) fn power_down_building_upgrade(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    fog: &mut FogState,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    map: &WorldMap,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) -> Option<InternedId> {
    let entity = substrate.entities.get(id)?;
    let slot = usize::try_from(i32::from(entity.building_upgrades().count()) - 1).ok()?;
    let removed = *entity.building_upgrades().types().get(slot)?;
    let removed_type = removed
        .and_then(|ty| interner.object_type_in_category(ty, ObjectCategory::Building, rules));
    // The removed type's own CA1 flag selects this branch, not the host
    // or Building HasTurret's scan of the entire installed prefix.
    let removed_turret = removed_type.is_some_and(|ty| ty.has_turret);
    let refresh_supers = removed_type.is_some_and(|ty| ty.super_weapon.is_some());
    clear_building_anim_slot(
        substrate,
        terrain_objects,
        fog,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        map.smudge_grid.as_ref(),
        alpha_shapes,
        id,
        if removed_turret { 9 } else { slot as u8 },
    );
    //451690 re-reads the live count after scalar deletion before changing
    // the prefix; its turret branch also resets variant5FC to -1 (4516EE).
    let entity = substrate.entities.get_mut(id)?;
    entity.remove_building_upgrade_level(removed_turret)?;
    if removed_turret {
        entity.building_art.reset_wall_tower_variant();
    }
    if refresh_supers {
        let owner = substrate.entities.get(id)?.owner();
        substrate
            .call_follow_ups
            .push(CallFollowUp::OwnedSupers { owner });
    }
    removed
}

impl Simulation {
    /// For a test: [`power_down_building_upgrade`] as a sale makes it, with
    /// its owned-Super refresh applied right after.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn power_down_building_upgrade_for_test(
        &mut self,
        id: u64,
        rules: &RuleSet,
    ) -> Option<InternedId> {
        let removed = power_down_building_upgrade(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.fog,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &self.map,
            &mut self.alpha_shapes,
            id,
            rules,
        );
        self.apply_call_follow_ups_for_test(rules);
        removed
    }
}
