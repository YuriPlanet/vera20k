//! Authored health writes around class Unlimbo. Native arithmetic and class
//! differences: object_health.json/map_health (416 original-byte executions).
//! Unit7435DA, Aircraft41B3A5, Infantry51FE5C, Building44FB67.

use super::*;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::sim::game_entity::voxel_recoil_state::VoxelRecoil;
use crate::util::native_x87::{NativeF64Bits, X87Chop53 as X87};

pub(super) fn map_object_type<'a>(
    category: EntityCategory,
    name: &str,
    rules: &'a RuleSet,
) -> Option<&'a ObjectType> {
    let category = match category {
        EntityCategory::Unit => ObjectCategory::Vehicle,
        EntityCategory::Aircraft => ObjectCategory::Aircraft,
        EntityCategory::Infantry => ObjectCategory::Infantry,
        EntityCategory::Structure => ObjectCategory::Building,
    };
    rules.object_in_category(category, name)
}

pub(super) fn authored_health(category: EntityCategory, authored: i32, strength: i32) -> i32 {
    let authored = if category.is_structure() {
        authored.min(256)
    } else {
        authored
    };
    let fraction = X87::load_f64(NativeF64Bits::from_bits(0x3f70_0000_0000_0000))
        .expect("exact binary fraction");
    let input = X87::load_i32(authored);
    let strength_value = X87::load_i32(strength);
    let product = match category {
        EntityCategory::Unit | EntityCategory::Aircraft => {
            X87::mul(X87::mul(input, strength_value), fraction)
        }
        EntityCategory::Infantry | EntityCategory::Structure => {
            X87::mul(X87::mul(input, fraction), strength_value)
        }
    };
    let mut actual = X87::ftol_i32_low_masked(product);
    if actual > strength.wrapping_sub(3) {
        actual = strength;
    }
    match category {
        EntityCategory::Unit | EntityCategory::Aircraft if actual == 0 => 1,
        EntityCategory::Infantry => actual.max(1),
        _ => actual,
    }
}

/// Health and EstimatedHealth from the authored value: `UnitClass::Read_INI`
/// stores them at `0x007435F5..0x00743620`, `AircraftClass::Read_INI` at
/// `0x0041B3C0..0x0041B3EB`, `InfantryClass::Read_INI` at
/// `0x0051FE77..0x0051FEA3` and `CCINIClass::ReadScenarioBuildings` at
/// `0x0044FB9F..0x0044FBCF`.
fn apply(
    entities: &mut crate::sim::entity_store::EntityStore,
    id: u64,
    authored: i32,
    strength: i32,
) {
    let Some((entity, health)) = entities.get_mut_with_health(id) else {
        return;
    };
    let actual = authored_health(entity.category(), authored, strength);
    health.set(actual);
    if let Some(estimated) = entities.estimated_health_mut(id) {
        estimated.reset(actual);
    }
}

impl Simulation {
    /// Mobile loaders write authored HP only after successful Unlimbo and reload
    /// live type Strength then. Building44FB67..44FBF9 writes both fields first.
    /// Keeping this transaction separate also preserves constructor health
    /// (type Strength, or Phobos InitialStrength) for manager creation and
    /// admission callbacks of mobile classes.
    pub(super) fn unlimbo_authored_techno(
        &mut self,
        entity: GameEntity,
        hot: crate::sim::entity_store::HotRow,
        voxel_recoil: Option<Box<VoxelRecoil>>,
        parasite: crate::sim::combat::parasite_state::FootParasite,
        capture_manager: Option<Box<crate::sim::capture_manager_state::CaptureManagerState>>,
        authored: i32,
        check_infantry_cell: bool,
        terrain: Option<&ResolvedTerrainGrid>,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> (u64, RevealOutcome) {
        let building = entity.category().is_structure();
        // InitManagers belongs to construction, before the map loader's stores.
        let (id, position) = store_with_constructor_managers(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.houses,
            &mut self.planning,
            entity,
            hot,
            voxel_recoil,
            parasite,
            capture_manager,
            rules,
            &mut super::FrameEffects::default(),
            None,
        );
        // A map infantry row consumes its constructor identity even on a
        // missing cell. Real cells outside the playable area remain legal.
        if check_infantry_cell && let Some(terrain) = terrain.or(self.map.resolved_terrain.as_ref())
        {
            let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&position);
            if NativeCellQuery::canonical(terrain).lookup_world(x, y) == NativeCellIdentity::Dummy {
                return (
                    id,
                    RevealOutcome::Failed(
                        crate::sim::world::lifecycle::RevealFailure::RejectedEarly,
                    ),
                );
            }
        }
        if building {
            let entity = self
                .substrate
                .entities
                .get(id)
                .expect("constructed map Techno");
            let strength = map_object_type(
                entity.category(),
                self.interner.resolve(entity.type_ref()),
                rules,
            )
            .expect("map class type was resolved before construction")
            .strength;
            apply(&mut self.substrate.entities, id, authored, strength);
        }
        let (id, outcome) = self.unlimbo_constructed_parent(
            id,
            position,
            rules,
            overlay_registry,
            true,
            &mut super::FrameEffects::default(),
        );
        if !building && matches!(outcome, RevealOutcome::Revealed { .. }) {
            let strength = self
                .substrate
                .entities
                .get(id)
                .and_then(|entity| {
                    map_object_type(
                        entity.category(),
                        self.interner.resolve(entity.type_ref()),
                        rules,
                    )
                })
                .expect("admitted map Techno retains a resolved live type")
                .strength;
            apply(&mut self.substrate.entities, id, authored, strength);
        }
        (id, outcome)
    }
}
