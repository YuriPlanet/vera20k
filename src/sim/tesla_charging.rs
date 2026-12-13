//! Tesla Trooper charging: Foot target intent, Building charger order and the
//! separately sampled overpowered weapon latch. Native bodies: Guard4D5116,
//! AreaGuard4D6F44, Bullet46937A, Building452820/44010D..440196/44EA77.
//!
//! An ElectricAssault impact refreshes the infantry at the back of the
//! building's list. Only the building's later AI tail prunes changed targets
//! and samples its weapon latch. Two retained chargers bypass the operational
//! power gate (4555D0); three, or one at full house power while online, enable
//! the overpowered weapon. Phobos' `Overpower.KeepOnline`,
//! `Overpower.ChargeWeapon` and `ElectricAssaultLevel` replace those counts
//! with summed levels when its switch plays; the stock path keeps the native
//! thresholds. Charging changes no house power output or drain.
//! These operations draw no RNG and write no timers. Mission/target owners
//! retain their own ordering and side effects.
//! The same charger-prune/latch body also exists out of line at450590;
//! the active Building update reaches the inline44010D body.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
#[cfg(all(test, tests_sim_t_z))]
use crate::sim::mission::MissionId;
use crate::sim::mission::MissionType;
use crate::sim::movement::ground_pose;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
#[cfg(all(test, tests_sim_t_z))]
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
use serde::{Deserialize, Serialize};

#[cfg(all(test, tests_sim_t_z))]
#[path = "tesla_charging_tests.rs"]
mod tests;

/// Foot+68E, initially clear (constructor4D33CC). It records an automatically
/// acquired charging target, not whether a shot has reached the building.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TeslaCharger {
    active: bool,
}

impl TeslaCharger {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn for_test(active: bool) -> Self {
        Self { active }
    }

    pub fn is_active(self) -> bool {
        self.active
    }

    /// Infantry51B310/51B33F and a successful charging Attack scan4D4E53.
    pub(crate) fn clear(&mut self) {
        self.active = false;
    }

    /// The adjacency scan took a coil
    /// ([`acquire_adjacent_tesla_coil`]).
    pub(crate) fn engage(&mut self) {
        self.active = true;
    }
}

/// Building+66C's ordered pointers and +661's independent weapon latch.
/// Constructor43B889/43B8D6 clears both. Save4541B2..4541F8 writes the list
/// in order; Load453FD8..45406B restores and swizzles it. The raw object save
/// and no-init constructor43B680 preserve +661 without re-sampling power.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct BuildingCharge {
    chargers: Vec<u64>,
    overpowered: bool,
}

impl crate::sim::game_entity::GameEntity {
    /// Whether this object is charging a coil ([`TeslaCharger::is_active`]).
    pub fn tesla_charger_active(&self) -> bool {
        self.seldom.tesla_charger.is_active()
    }
}

impl BuildingCharge {
    pub(crate) fn chargers(&self) -> &[u64] {
        &self.chargers
    }

    /// The total charge layers the retained chargers contribute for Phobos'
    /// AI latch: only a charger whose current secondary weapon has
    /// `ElectricAssault=yes` remains in the list, and its
    /// `ElectricAssaultLevel` is added. Stock counts one per charger.
    pub(crate) fn charge_levels(
        &self,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
    ) -> i32 {
        self.levels(entities, interner, rules, true)
    }

    /// Phobos' power-gate hook sums the secondary warhead's
    /// `ElectricAssaultLevel` for every retained charger that still has a
    /// weapon and warhead. Unlike [`Self::charge_levels`], it neither requires
    /// `ElectricAssault=yes` nor removes stale entries; it only reads the list.
    pub(crate) fn operational_charge_levels(
        &self,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
    ) -> i32 {
        self.levels(entities, interner, rules, false)
    }

    fn levels(
        &self,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        require_electric_assault: bool,
    ) -> i32 {
        if !rules.phobos() {
            return i32::try_from(self.chargers.len()).unwrap_or(i32::MAX);
        }
        self.chargers
            .iter()
            .filter_map(|&id| {
                charger_electric_assault_level(
                    entities,
                    interner,
                    rules,
                    id,
                    require_electric_assault,
                )
            })
            .fold(0i32, i32::wrapping_add)
    }

    pub(crate) fn is_overpowered(&self) -> bool {
        self.overpowered
    }

    pub(crate) fn is_default(&self) -> bool {
        self.chargers.is_empty() && !self.overpowered
    }

    /// Building::PointerExpired44EA77..44EAB6 removes the first matching
    /// pointer for either callback control, without changing +661.
    pub(crate) fn pointer_expired(&mut self, id: u64) {
        if let Some(index) = self.chargers.iter().position(|&charger| charger == id) {
            self.chargers.remove(index);
        }
    }

    /// Building::MoveOverpowererToBack452820. A repeat hit refreshes order
    /// without counting the same infantry twice.
    fn refresh(&mut self, id: u64, _: crate::sim::game_entity::NameNote) {
        self.pointer_expired(id);
        self.chargers.push(id);
    }
}

fn charger_electric_assault_level(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    require_electric_assault: bool,
) -> Option<i32> {
    let weapon = crate::sim::world::weapon_at_index(entities, interner, rules, id, 1)?;
    let warhead = rules.weapon_warhead(weapon)?;
    (!require_electric_assault || warhead.electric_assault)
        .then_some(warhead.electric_assault_level)
}

impl Simulation {
    /// Building4400F9..440196, after delayed fire and before repair/power.
    /// A changed TarCom can remain in the list until this visit, and +661
    /// remains stale even after pointer expiry until this visit samples it.
    pub(crate) fn update_tesla_charge(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        power_states: &PowerStates,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(building) = substrate.entities.get(id) else {
            return;
        };
        let Some(object) = interner.object_type(building.type_ref(), rules) else {
            return;
        };
        // Ares BuildingClass_Update_Battery10014690 (hook 44019D), after the
        // stock sample below and for every building: a `Battery.Overpower`
        // type of an active battery is overpowered. Nothing clears it again
        // for a type that is not Overpowerable.
        let battery = rules.ares_form()
            && power_states
                .get(&building.owner())
                .is_some_and(|state| state.overpowers(&object.id));
        if object.overpowerable {
            Self::sample_tesla_charge(substrate, power_states, interner, rules, id);
        }
        if battery {
            substrate
                .entities
                .get_mut(id)
                .unwrap()
                .building
                .tesla_charge
                .overpowered = true;
        }
    }

    /// The stock Overpowerable block (4400F9..440196): prune changed
    /// chargers, then sample +661. Phobos' customize-overpower hook reads the
    /// same list but sums each charger's secondary-warhead
    /// `ElectricAssaultLevel` and compares the sum with the building type's
    /// `Overpower.KeepOnline` / `Overpower.ChargeWeapon`.
    fn sample_tesla_charge(
        substrate: &mut ObjectSubstrate,
        power_states: &PowerStates,
        interner: &StringInterner,
        rules: &RuleSet,
        id: u64,
    ) {
        let building = substrate.entities.get(id).unwrap();
        let count = building.building.tesla_charge.chargers.len();
        let phobos = rules.phobos();
        // Reverse stable removal is native's order; no temporary list or
        // unconditional mutable store access is needed for unchanged chargers.
        for index in (0..count).rev() {
            let charger = substrate
                .entities
                .get(id)
                .unwrap()
                .building
                .tesla_charge
                .chargers[index];
            let keeps_target =
                substrate.entities.attack_target_of(charger) == Some(TargetKind::Entity(id));
            let keeps_warhead = !phobos
                || charger_electric_assault_level(
                    &substrate.entities,
                    interner,
                    rules,
                    charger,
                    true,
                )
                .is_some();
            if !keeps_target || !keeps_warhead {
                substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .building
                    .tesla_charge
                    .chargers
                    .remove(index);
            }
        }
        let building = substrate.entities.get(id).unwrap();
        let Some(object) = interner.object_type(building.type_ref(), rules) else {
            return;
        };
        let levels =
            building
                .building
                .tesla_charge
                .charge_levels(&substrate.entities, interner, rules);
        let full_power = || {
            power_states.get(&building.owner()).is_none_or(|power| {
                let (output, drain) = power.effective_totals();
                X87::compare(
                    crate::sim::power_system::native_power_ratio(output, drain),
                    X87::load_f64(NativeF64Bits::ONE),
                ) == MaskedX87Ordering::Equal
            })
        };
        let overpowered = if phobos {
            let keep_online = object.overpower_keep_online;
            let charge_weapon = object.overpower_charge_weapon;
            charge_weapon >= 0
                && (levels >= keep_online.wrapping_add(charge_weapon)
                    || (building.building_online() && full_power() && levels >= charge_weapon))
        } else {
            levels >= 3 || (levels >= 1 && building.building_online() && full_power())
        };
        if building.building.tesla_charge.overpowered != overpowered {
            substrate
                .entities
                .get_mut(id)
                .unwrap()
                .building
                .tesla_charge
                .overpowered = overpowered;
        }
    }
}

/// Foot Guard/AreaGuard adjacency. Both callers retain their own idle
/// placement and cadence. A successful search takes the coil as its
/// Target, sets the charge latch and queues Attack without commencing it,
/// all left for the world caller, in that order, which applies them
/// before that cadence.
pub fn acquire_adjacent_tesla_coil(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entities.attack_target_of(id).is_some()
        || !crate::sim::world::weapon_at_index(entities, interner, rules, id, 1)
            .and_then(|weapon| rules.weapon_warhead(weapon))
            .is_some_and(|warhead| warhead.electric_assault)
    {
        return false;
    }
    let owner = entity.owner();
    for (dx, dy) in DIRECTION_DELTAS {
        // 41BEA0 packs signed, truncating Location / 256, then the
        // direction offsets wrap as words before Map5657A0.
        let (entity, status) = entities.get_with_status(id).unwrap();
        let location = ground_pose::object_location(entity, status.on_bridge(), resolved_terrain);
        let x = crate::util::lepton::lepton_to_cell_packed(location.x).wrapping_add(dx as i16);
        let y = crate::util::lepton::lepton_to_cell_packed(location.y).wrapping_add(dy as i16);
        let building = if let Some(terrain) = resolved_terrain {
            match terrain.native_cell_identity((x, y)) {
                crate::map::cell_index::NativeCellIdentity::Real(index) => {
                    let cell = &terrain.cells()[index];
                    occupancy.first_building_on_layer(cell.rx, cell.ry, MovementLayer::Ground)
                }
                crate::map::cell_index::NativeCellIdentity::Dummy => None,
            }
        } else {
            shared_cell_dummy.stamp_coord(i32::from(x), i32::from(y));
            None
        };
        let Some(building) = building.filter(|&building| {
            entities.get(building).is_some_and(|entity| {
                entity.owner() == owner
                    && interner
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.overpowerable)
            })
        }) else {
            continue;
        };
        let _ = crate::sim::mission::authority::leave_target_represented(
            entities,
            &mut *call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            resolved_terrain,
            overlays,
            id,
            Some(TargetKind::Entity(building)),
            rules,
            false,
        );
        let notes = &mut *call_follow_ups;
        notes.push(crate::sim::world::CallFollowUp::TeslaCharge { id });
        notes.push(crate::sim::world::CallFollowUp::QueueMission {
            id,
            mission: MissionType::Attack,
            commence: false,
        });
        return true;
    }
    false
}

impl crate::sim::world::ObjectSubstrate {
    /// Bullet::Detonate46937A..4693CE. Only the two concrete object classes
    /// are checked here; alliance, range and Overpowerable are not impact gates.
    /// `ares` is [`RuleSet::ares`](crate::rules::ruleset::RuleSet::ares).
    pub(crate) fn electric_assault_detonation(
        &mut self,
        source: u64,
        target: Option<u64>,
        ares: bool,
    ) {
        // Ares 3.0 BulletClass_Fire_Overpower (1005C650, hook 0x4693B0): a
        // Unit owner charges the building too.
        if !self.entities.get(source).is_some_and(|entity| {
            entity.category() == EntityCategory::Infantry
                || ares && entity.category() == EntityCategory::Unit
        }) {
            return;
        }
        let Some(target) = target.filter(|&id| {
            self.entities
                .get(id)
                .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        }) else {
            return;
        };
        let building = self
            .entities
            .get_mut(target)
            .expect("the admitted building remains present");
        let note = building.note_names();
        building.building.tesla_charge.refresh(source, note);
    }
}
