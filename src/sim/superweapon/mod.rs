//! Superweapon system — charging, readiness, suspension, launch dispatch.
//!
//! Each House constructs one `SuperWeaponInstance` per stock type before map
//! objects; buildings grant those retained instances. Its power edge, Super AI visit and
//! dirty tech-tree tail own their distinct passes. `fire` dispatches a launch to its `SuperClass::Launch`
//! case. A computer house fires its charged ones from its Strategy tick
//! (`ai_fire`).
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, sim/power_system, sim/components.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

pub(crate) mod ai_fire;
#[cfg(any(test, feature = "test-support"))]
pub use ai_fire::ai_fires_during_for_test;
pub mod cell_grid;
pub mod chrono_screen;
pub mod chronosphere;
pub(crate) use chronosphere::AresChronoWarps;
pub use chronosphere::CHRONO_WARP_SELECTION_INDEX;
pub use chronosphere::ares_chrono_warp_for;
pub use vera20k_sim_world::sim::superweapon::airstrike_tint;
#[cfg(all(test, tests_sim_superweapon))]
mod airstrike_tint_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod ares_charge_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod ares_common_keys_tests;
mod ares_presentation;
pub use ares_presentation::ares_timer_visible;
#[cfg(all(test, tests_sim_superweapon))]
mod ares_stock_types_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod ares_super_anims_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod ares_target_policy_tests;
mod battery;
#[cfg(all(test, tests_sim_superweapon))]
mod building_charges_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod building_requirements_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod can_fire_tests;
#[cfg(any(test, feature = "test-support"))]
mod cell_receiver_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod charge_drain_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod charge_native_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod chronosphere_tests;
pub(crate) mod drop_pod;
#[cfg(all(test, tests_sim_superweapon))]
mod drop_pod_tests;
mod emp_pulse;
#[cfg(all(test, tests_sim_superweapon))]
mod emp_pulse_tests;
mod fire;
pub(crate) use fire::launch_from_trigger;
mod firewall;
#[cfg(all(test, tests_sim_superweapon))]
mod firewall_tests;
pub mod force_shield;
mod generic_warhead;
pub mod genetic_converter;
mod hunter_seeker;
#[cfg(all(test, tests_sim_superweapon))]
mod hunter_seeker_tests;
pub mod invulnerability;
mod ion_cannon;
pub mod iron_curtain;
pub mod lightning_storm;
#[cfg(all(test, any(tests_sim_superweapon, tests_sim_trigger)))]
pub(crate) mod lightning_storm_tests;
mod money;
pub mod nuke;
#[cfg(all(test, tests_sim_superweapon))]
mod nuke_tests;
pub mod paradrop;
pub(crate) mod phobos_launch;
#[cfg(all(test, tests_sim_superweapon))]
mod phobos_detonate_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod phobos_techno_requirements_tests;
mod protect;
pub mod psychic_dominator;
#[cfg(all(test, tests_sim_superweapon))]
mod psychic_dominator_tests;
pub mod psychic_reveal;
mod sonar_pulse;
mod spy_plane;
mod two_stage;
pub use two_stage::PaidSuperWeaponSelection;
// The sidebar's view of a superweapon, compiled in `vera20k-sim-base` so the
// client's interface reads it without depending on this crate.
pub use vera20k_sim_base::sim::superweapon_view::{
    AresCameoRefusal, SuperWeaponBuildingShot, SuperWeaponDisplay, SuperWeaponStatus,
    SuperWeaponView,
};

/// A cell selected by the Ares selector has already followed its native
/// CanFireAt/preference path. In particular preferred/no-target results are
/// not passed through a second, different target-policy decision.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SuperWeaponTargetSource {
    Manual,
    Automatic,
    SelectedAutomatic,
}
#[cfg(all(test, tests_sim_superweapon))]
mod spy_plane_tests;
mod targeting;
pub(crate) mod unit_delivery;
#[cfg(all(test, tests_sim_superweapon))]
mod view_admission_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod weed_charge_tests;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::building_upgrades::count_owned_building_upgrades;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::light_sources::update_lighting;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_load_id;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::chrono_screen::step_chrono_screen;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::trigger_runtime::raise_ares_super_event;
use crate::sim::vehicle_theft::ares_is_operated;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::native_x87::{MaskedX87Chop53, MaskedX87Ordering, NativeF32Bits, NativeF64Bits};
#[cfg(test)]
pub(crate) use chronosphere::super_placement_anims;
pub use protect::techno_affected;
pub use targeting::ares_house_relation;
#[cfg(any(test, feature = "test-support"))]
pub use targeting::super_weapon_target_check;
pub(crate) use two_stage::validate_paid_super_weapon_selections;
pub(crate) use two_stage::validate_paid_super_weapon_selections_for_load;

/// The `[SuperWeaponTypes]` entry at a type's `PreDependent=` index: the
/// Super Fire_SW pairs a `PostClick=` type with (`HouseClass+0x258` indexed by
/// `Type+0xF0`, `0x004FAE6C..0x004FAE7E`).
pub fn pre_dependent<'r>(
    rules: &'r RuleSet,
    sw: &SuperWeaponType,
) -> Option<(&'r str, &'r SuperWeaponType)> {
    let name = rules
        .super_weapon_order
        .get(usize::try_from(sw.pre_dependent).ok()?)?;
    Some((name.as_str(), rules.super_weapon(name)?))
}

/// The source of a paid two-stage pair (VERA extension, Ares settlement): a
/// `PostClick=` type whose [`pre_dependent`] pair carries money on either
/// side. Stock zero-cost pairs answer `None` and keep the native path, as
/// every pair does in a game Ares doesn't play in.
pub fn paid_pair_source<'r>(
    rules: &'r RuleSet,
    sw: &SuperWeaponType,
) -> Option<(&'r str, &'r SuperWeaponType)> {
    if !rules.ares_form() || !sw.post_click {
        return None;
    }
    // A handler's PostClick type has no PreDependent (LoadFromINIFile
    // writes -1); Fire_SW pairs it with the House's last Super. The
    // ticket pairs it with the first ChronoSphere whose player click
    // selects it (1006ED30), the source that click leaves last.
    let source = if sw.kind.has_ares_handler() {
        rules.super_weapon_order.iter().find_map(|name| {
            let source = rules.super_weapon(name)?;
            (source.kind == crate::rules::superweapon_type::SuperWeaponKind::ChronoSphere
                && chronosphere::ares_chrono_warp_for(rules, source)
                    .is_some_and(|warp| warp.eq_ignore_ascii_case(&sw.id)))
            .then_some((name.as_str(), source))
        })
    } else {
        pre_dependent(rules, sw)
    };
    source.filter(|(_, source)| source.money_amount != 0 || sw.money_amount != 0)
}

/// The type whose money/refusal settings final activation uses. PostClick
/// borrows the source, including a zero source amount; it never adds its fee.
/// Rule-only presentation and runtime views share this same interpretation.
pub fn financial_type<'a>(rules: &'a RuleSet, sw: &'a SuperWeaponType) -> &'a SuperWeaponType {
    paid_pair_source(rules, sw).map_or(sw, |(_, source)| source)
}

/// Leptons `SuperClass::Launch` raises an invoke animation above its cell.
const INVOKE_ANIM_Z_LIFT_LEPTONS: i32 = 5;

/// `AnimClass` draw flags of the superweapon cell animations.
const INVOKE_ANIM_DRAW_FLAGS: u32 = 0x600;

/// Construct a superweapon's invoke animation over a cell.
///
/// `SuperClass::Launch @ 0x006CC390` builds all three the same way: Iron
/// Curtain (`Rules+0x348`, `0x006CCF09`), Force Shield (`Rules+0x34C`,
/// `0x006CD130`) and the Genetic Mutator's `IonBlast=` (`Rules+0x298`,
/// `0x006CD8A5`) each call `AnimClass::AnimClass @ 0x00421EA0` with
/// `(type, &coord, delay 0, loopCount 1, drawFlags 0x600, zAdjust 0, reverse 0)`
/// at the cell's [`deck_coords`] plus 5 leptons: Iron Curtain
/// `0x006CCE76..0x006CCF09`, Force Shield `0x006CD07D..0x006CD130` (executed
/// in `tools/superweapon_oracle.py` `force_shield_launch`), Genetic Mutator
/// `0x006CD7F9..0x006CD8A5`.
///
/// A real `AnimClass` plays the art type's `Report=` from `AnimClass::Start`
/// (retail `[IRONBLST] Report=IronCurtainBlast`) and follows its `Rate=` and
/// `Translucent=`. The store does not build native `Middle @ 0x00424F00`
/// (particles, `Scorch=`, `Crater=`).
pub(super) fn spawn_cell_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    anim_name: &str,
    rx: u16,
    ry: u16,
) {
    let [x, y, z] = deck_coords(resolved_terrain.as_ref(), (rx, ry));
    spawn_super_anim(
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
        anim_name,
        [x, y, z.wrapping_add(INVOKE_ANIM_Z_LIFT_LEPTONS)],
    );
}

/// A cell's GetCoords (vt+0x48, `0x00486840`) raised by the bridge height
/// global (`0x00B0C07C`, initializer `0x006CAD80`: four levels) when the
/// cell carries flag `0x100`. Launch inlines it in cases 1, 3
/// (`0x006CC3C4..0x006CC41F`), 4, 9 and 10 (`0x006CD07D..0x006CD0D3`).
/// CellClass::GetTargetCoords (vt+0x58 @ `0x00486890`,
/// `projectile::cell_target_coord`) makes the same sum with CellClass's own
/// copy of the height (`0x0089E7B4`, the same formula at `0x0047B2C0`), but
/// Launch never calls it; here the flag is read through the superweapons'
/// MapClass lookup (`cell_grid`), as Launch reads the cell it looked up.
fn deck_coords(terrain: Option<&ResolvedTerrainGrid>, (x, y): (u16, u16)) -> [i32; 3] {
    let ground = crate::sim::projectile::cell_ground_coord(terrain, x, y);
    let z = cell_grid::bridge_adjusted_z(terrain, x as i16, y as i16, ground.z);
    [ground.x, ground.y, z]
}

/// `AnimClass::AnimClass @ 0x00421EA0` with the superweapons' row `(type,
/// &coord, delay 0, loopCount 1, drawFlags 0x600, zAdjust 0, reverse 0)` at
/// a world coordinate (leptons) its caller computed: the invoke anims above,
/// the Chronosphere's (`0x006CB431`, `0x006CC5C5..0x006CC674`), the Psychic
/// Dominator's (`0x0053AEE5`, `0x0053B139`) and the Lightning Storm's clouds,
/// bolts and debris (`0x0053A237`, `0x0053A387`, `0x0053A68B`). An empty name
/// or an art type that never bound constructs nothing.
///
/// A name is trimmed and looked up uppercased. An id whose text is already
/// trimmed and not empty is that lookup's answer (the interner looks names
/// up ignoring case), so it is taken as it is and nothing is interned for it.
pub(super) fn spawn_super_anim<'k>(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    anim_name: impl Into<InternKey<'k>>,
    [x, y, z]: [i32; 3],
) -> Option<crate::sim::anim_class::AnimId> {
    let anim_name = anim_name.into();
    let name = interner.key_name(anim_name).trim();
    if name.is_empty() {
        return None;
    }
    let type_id = match anim_name {
        InternKey::Id(id) if name.len() == interner.resolve(id).len() => id,
        _ => {
            let name = name.to_ascii_uppercase();
            interner.intern(&name)
        }
    };
    let world = crate::sim::anim_class::AnimWorldCoord { x, y, z };
    let (rx, ry, sub_x, sub_y, level) = world.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: INVOKE_ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        ..crate::sim::components::AnimClassSpawnDescriptor::new(
            type_id, rx, ry, sub_x, sub_y, level,
        )
    };
    match spawn_anim_at_world(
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
        descriptor,
        world,
        None,
    ) {
        Ok(anim) => Some(anim),
        Err(error) => {
            log::debug!(
                "superweapon anim [{}] did not construct: {error}",
                interner.key_name(anim_name).trim()
            );
            None
        }
    }
}

/// The direct ReceiveDamage (vt+0x16C) Launch hands an object its type's
/// Strength (`+0xA0`) through: `warhead` at distance 0 with no source, from
/// `house`. InfantryClass::IronCurtain (`0x00522600..0x00522632`) and case
/// 9's walk (`0x006CD9F3..0x006CDA29`) ignore defenses and name the
/// launching house; FootClass::IronCurtain's Organic arm
/// (`0x004DEAF8..0x004DEB2B`) does neither. `None` for an object without a
/// type.
fn strength_receiver_event(
    interner: &mut StringInterner,
    substrate: &ObjectSubstrate,
    rules: &RuleSet,
    id: u64,
    warhead: &str,
    house: Option<InternedId>,
    ignore_defenses: bool,
) -> Option<crate::sim::combat::EntityDamageEvent> {
    let strength = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| object.strength)?;
    Some(crate::sim::combat::EntityDamageEvent::direct_receiver(
        id,
        strength,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        house,
        interner.intern(warhead),
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses,
            arg6: false,
        },
    ))
}

/// A House's super weapons, keyed by type.
pub(crate) type HouseSuperWeapons = std::collections::BTreeMap<InternedId, SuperWeaponInstance>;

/// Every House's super weapons. The HouseClass constructor's Supers vector
/// ([`construct_house_supers`]) installs a House's set once; nothing adds or
/// removes a type afterwards, and instances change only through their own
/// operations.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SuperWeapons {
    by_house: std::collections::BTreeMap<InternedId, HouseSuperWeapons>,
    /// The House and type a map trigger is launching, for the length of that
    /// launch (`fire::launch_from_trigger`).
    #[serde(skip)]
    trigger_launch: Option<(InternedId, InternedId)>,
}

impl SuperWeapons {
    /// Whether the Launch of `owner`'s Super of `sw_type` runs for a map
    /// trigger: Launch's second argument (`[ESP+8]`) is then 0 even for the
    /// player's House, and its player tail does not run.
    pub(super) fn trigger_launches(&self, owner: InternedId, sw_type: InternedId) -> bool {
        self.trigger_launch == Some((owner, sw_type))
    }

    /// What Launch reports to the clients once it fired.
    pub(super) fn launched_event(
        &self,
        owner: InternedId,
        sw_type: InternedId,
        world: crate::sim::anim_class::AnimWorldCoord,
    ) -> SimSoundEvent {
        if self.trigger_launches(owner, sw_type) {
            SimSoundEvent::SuperWeaponLaunchedByTrigger {
                owner,
                sw_type,
                world,
            }
        } else {
            SimSoundEvent::SuperWeaponLaunched {
                owner,
                sw_type,
                world,
            }
        }
    }

    pub fn get(&self, house: &InternedId) -> Option<&HouseSuperWeapons> {
        self.by_house.get(house)
    }

    pub(crate) fn instance_mut(
        &mut self,
        house: &InternedId,
        ty: &InternedId,
    ) -> Option<&mut SuperWeaponInstance> {
        self.by_house.get_mut(house)?.get_mut(ty)
    }

    pub(crate) fn ensure_house_instance(
        &mut self,
        house: InternedId,
        ty: InternedId,
        frame: i32,
    ) -> &mut SuperWeaponInstance {
        self.by_house
            .entry(house)
            .or_default()
            .entry(ty)
            .or_insert_with(|| SuperWeaponInstance::new(ty, house, frame))
    }

    /// A House's instances in type order; the set itself stays fixed.
    pub(crate) fn house_instances_mut(
        &mut self,
        house: &InternedId,
    ) -> impl Iterator<Item = (&InternedId, &mut SuperWeaponInstance)> {
        self.by_house
            .get_mut(house)
            .into_iter()
            .flat_map(|supers| supers.iter_mut())
    }

    /// Every running charge counts `frames` later (the dropship loadout
    /// phase). A stopped one keeps its remainder.
    pub(crate) fn delay_charges(&mut self, frames: i32) {
        for instance in self
            .by_house
            .values_mut()
            .flat_map(|supers| supers.values_mut())
        {
            let mut timer = instance.charge_timer();
            timer.delay(frames);
            instance.store_charge_timer(timer);
        }
    }

    pub(crate) fn iter(
        &self,
    ) -> std::collections::btree_map::Iter<'_, InternedId, HouseSuperWeapons> {
        self.by_house.iter()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.by_house.is_empty()
    }

    /// Native 100226D0 always writes the count and frame together. A restored
    /// nonzero count cannot omit the frame used to hash that retained pair.
    /// Signed counts may wrap; their sign is not an admission constraint.
    pub(crate) fn validate_ares_launch_history(&self) -> Result<(), &'static str> {
        if self
            .by_house
            .values()
            .flat_map(|weapons| weapons.values())
            .any(|instance| {
                instance.ares_launch_count != 0 && instance.ares_charge_origin_frame.is_none()
            })
        {
            return Err("nonzero successful-launch count without a last frame");
        }
        Ok(())
    }

    /// The HouseClass constructor's Supers vector: each House's set, once.
    fn install_house(&mut self, house: InternedId, supers: HouseSuperWeapons) {
        assert!(
            self.by_house.insert(house, supers).is_none(),
            "a House constructs its Supers once"
        );
    }

    /// Read view for the app.
    pub(crate) fn as_map(&self) -> &std::collections::BTreeMap<InternedId, HouseSuperWeapons> {
        &self.by_house
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn map_mut_for_test(
        &mut self,
    ) -> &mut std::collections::BTreeMap<InternedId, HouseSuperWeapons> {
        &mut self.by_house
    }
}

impl std::ops::Index<&InternedId> for SuperWeapons {
    type Output = HouseSuperWeapons;

    fn index(&self, house: &InternedId) -> &HouseSuperWeapons {
        &self.by_house[house]
    }
}

/// Per-house, per-superweapon-type runtime state.
///
/// Tracks charging progress, readiness, and power suspension.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SuperWeaponInstance {
    /// Actual AbstractClass+10 identity assigned by the admitted Scenario
    /// before House registration. Synthetic fixtures leave it unavailable.
    #[serde(default)]
    native_unique_id: Option<i32>,
    /// Which SuperWeaponType this instance represents (interned ID of the INI section name).
    type_id: InternedId,
    /// Which house owns this instance.
    owner: InternedId,
    /// Whether the SW is granted (owning building exists and is alive).
    is_active: bool,
    /// Whether the SW is fully charged and ready to fire.
    is_ready: bool,
    /// Whether charging is paused due to low power.
    is_suspended: bool,
    /// Super+6E: Grant6CB57D stores its one-time argument. ClickFire6CBB18
    /// consumes it after Launch; Deactivate deliberately leaves it retained.
    #[serde(default)]
    one_time: bool,
    /// Super+60: constructor6CAFC7 sets it; Execute34 6DE9BB clears it.
    /// Both House50AF5B and Suspend6CB4EA gate provider loss/power on it.
    #[serde(default = "default_can_lose")]
    can_lose: bool,
    /// Native frame when charging began. -1 = timer stopped.
    charge_start_tick: i32,
    /// Total charge duration in native frames (may be adjusted on suspend/resume).
    charge_duration: i32,
    /// Super+24, initialized to -1 by 0x006CAFA7. Exactly -1 inherits the type's
    /// recharge time; every other signed value is retained verbatim.
    #[serde(default = "inherited_recharge_time")]
    custom_recharge_time: i32,
    /// Charge/drain state: -1=N/A, 0=empty, 1=charged, 2=draining.
    /// Native authored UseChargeDrain branch; no stock type enables it.
    charge_drain_state: i32,
    /// Native frame when the SW became ready. Construction uses -100.
    ready_tick: i32,
    /// `SuperClass+0x62` (ChronoMapCoords): the cell a Chronosphere click
    /// stores (`0x006CC3D3`) and a PostClick Fire_SW copies from its
    /// PreDependent Super (`0x004FAE8F`). Construction copies the static
    /// `0x00B0C000`, zeroed by its initializer `0x006CADB0`.
    #[serde(default)]
    chrono_cell: (u16, u16),
    /// `SuperClass+0x68`: the ChronoPlacement anim the Chronosphere loops
    /// over that cell (`SuperClass::CreateChronoAnim @ 0x006CB3A0`) until a
    /// release winds it down ([`Simulation::release_super_anim`]).
    #[serde(default)]
    placement_anim: Option<crate::sim::anim_class::AnimId>,
    /// `SuperClass+0x50`: SuperClass::AI calls left until the type's
    /// `SpecialSound=` plays (`step_fade`); -1, the constructor's
    /// (`0x006CAFC4`), is idle. Only the Force Shield's launch arms it
    /// (`0x006CD14F`); a grant leaves it.
    #[serde(default = "idle_fade")]
    fade_countdown: i32,
    /// `SuperClass+0x54`: where that sound plays, the launch's deck
    /// coordinate (leptons).
    #[serde(default)]
    fade_coords: [i32; 3],
    /// The place the Super took in the Super timer list `0x00A83D50`, which
    /// only TacticalClass::Draw reads ([`super_timer_views`]), at its last
    /// grant: Grant appends a `ShowTimer=` Super whose owner is not
    /// `MultiplayPassive` (`0x006CB5D2..0x006CB63B`), and Deactivate removes
    /// it (`0x006CB7C0..0x006CB807`), the others keeping their order. So the
    /// Super is listed while granted with a place, a later place later in
    /// the list; the place outlives Deactivate so that each grant takes a
    /// new one. None when that grant did not list it.
    #[serde(default)]
    timer_place: Option<u32>,
    #[serde(default)]
    paid_sequence: u64,
    #[serde(default)]
    paid_selection: Option<PaidSuperWeaponSelection>,
    /// HouseExt's per-definition launch pair (+88 vector), shared by grants
    /// and launches. Grant10022710 records the first recharge origin; successful
    /// Launch100226D0 replaces it. The existing Super remains the sole owner
    /// across grant, revoke, snapshot restoration and charge changes. Only
    /// Ares code writes the pair, so it stays 0 and unset in a game Ares
    /// doesn't play in.
    ares_launch_count: i32,
    #[serde(rename = "ares_last_launch_frame")]
    ares_charge_origin_frame: Option<i32>,
    /// The building whose shot the native charge timer above is counting:
    /// VERA's Superweapon Limit (`SuperWeaponPerBuilding=`,
    /// `docs/en/superweapon-limit.md`). `None` while no such building exists or
    /// the key is off, and then the timer is the house's one charge as in
    /// gamemd.
    #[serde(default)]
    charge_owner: Option<u64>,
    /// VERA's Superweapon Limit: the frames left on the shots the house's
    /// other such buildings charge, each with the building that charges it.
    /// gamemd has one charge per Super; this stays empty unless the rules set
    /// the key.
    #[serde(default)]
    building_charges: Vec<BuildingCharge>,
}

/// One shot a `SuperWeaponPerBuilding=` building charges on its own.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct BuildingCharge {
    /// The building's stable id, as `Simulation::spawn_object_at_height`
    /// answered it.
    pub building: u64,
    /// Frames left until this building's shot is ready.
    pub left: i32,
}

fn idle_fade() -> i32 {
    -1
}

fn inherited_recharge_time() -> i32 {
    -1
}

fn default_can_lose() -> bool {
    true
}

impl SuperWeaponInstance {
    /// The timer arm of `10014A90` (`+0x30`/`+0x38`): GetTimeLeft less
    /// `amount`, at least 0, restarts at `frame`. A draining Super's drain
    /// ends sooner; a charging one charges sooner.
    fn shorten_for_firestorm_hit(&mut self, frame: i32, amount: i32) {
        let left = self.charge_timer().remaining(frame);
        self.store_charge_timer(CdTimer::started(frame, left.wrapping_sub(amount).max(0)));
    }

    /// 100226D0: called only after an admitted Ares Activate returned true.
    fn record_ares_launch(&mut self, frame: i32) {
        self.ares_launch_count = self.ares_launch_count.wrapping_add(1);
        self.ares_charge_origin_frame = Some(frame);
    }

    /// Folded only once Ares set the origin frame, so a game Ares doesn't
    /// play in hashes as before.
    pub(crate) fn hash_ares_launch_history(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(frame) = self.ares_charge_origin_frame {
            std::hash::Hash::hash(b"ares-super-launch-history-v1", hasher);
            std::hash::Hash::hash(&(self.ares_launch_count, frame), hasher);
        }
    }
    /// The SuperWeaponType this instance represents.
    pub fn type_id(&self) -> InternedId {
        self.type_id
    }

    pub fn owner(&self) -> InternedId {
        self.owner
    }

    /// Granted (`SuperClass+0x6D`).
    pub fn is_active(&self) -> bool {
        self.is_active
    }

    /// Charged (`SuperClass+0x6F`).
    pub fn is_ready(&self) -> bool {
        self.is_ready
    }

    /// Kratos `FireSuperManager::RealLaunch`: non-real launches force the
    /// retained Super charged before the stock Launch consumes it.
    pub(crate) fn force_charged_for_kratos(
        &mut self,
        sw: &crate::rules::superweapon_type::SuperWeaponType,
        current_frame: u32,
    ) {
        self.is_active = true;
        self.set_charged(sw, current_frame);
    }

    /// Held for low power or by the user ([`Self::suspend`]).
    pub fn is_suspended(&self) -> bool {
        self.is_suspended
    }

    /// Consumes and deactivates after one launch.
    pub fn is_one_time(&self) -> bool {
        self.one_time
    }

    /// Whether building loss or low power can revoke/suspend this superweapon.
    pub fn can_lose(&self) -> bool {
        self.can_lose
    }

    pub fn charge_start_tick(&self) -> i32 {
        self.charge_start_tick
    }

    pub fn charge_duration(&self) -> i32 {
        self.charge_duration
    }

    pub fn charge_drain_state(&self) -> i32 {
        self.charge_drain_state
    }

    pub fn ready_tick(&self) -> i32 {
        self.ready_tick
    }

    /// `SuperClass::ShouldFlashTab @ 0x006CE1A0` gates the strip's Defense
    /// flash on `+0x70` suspension, then type `+0xE5` selects charge state
    /// `+0x7C != 0` or ready flag `+0x6F`. It then applies
    /// `FlashSidebarTabFrames=` to ready frame `+0x74`. The native signed
    /// add/comparison wraps at 32 bits before testing `ReadyFrame + N > frame`.
    fn should_flash_tab(&self, sw: &SuperWeaponType, current_frame: i32) -> bool {
        if self.is_suspended {
            return false;
        }
        if sw.use_charge_drain {
            if self.charge_drain_state == 0 {
                return false;
            }
        } else if !self.is_ready {
            return false;
        }

        let frames = sw.flash_sidebar_tab_frames;
        if frames == -1 {
            return true;
        }
        frames != 0 && self.ready_tick.wrapping_add(frames) > current_frame
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_charge_drain_state_for_test(&mut self, value: i32) {
        self.charge_drain_state = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_charge_duration_for_test(&mut self, value: i32) {
        self.charge_duration = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_charge_start_tick_for_test(&mut self, value: i32) {
        self.charge_start_tick = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_active_for_test(&mut self, value: bool) {
        self.is_active = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_ready_for_test(&mut self, value: bool) {
        self.is_ready = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_suspended_for_test(&mut self, value: bool) {
        self.is_suspended = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ready_tick_for_test(&mut self, value: i32) {
        self.ready_tick = value;
    }

    /// Superweapon Limit: put `building`'s own charge `left` frames from
    /// ready, whether it holds the native timer or one of its own.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_charge_left_for_test(&mut self, building: u64, left: i32, frame: i32) {
        if self.charge_owner == Some(building) {
            self.store_charge_timer(CdTimer::started(frame, left));
        } else if let Some(charge) = self
            .building_charges
            .iter_mut()
            .find(|charge| charge.building == building)
        {
            charge.left = left;
        }
    }

    #[inline]
    fn charge_timer(&self) -> CdTimer {
        CdTimer::from_raw(self.charge_start_tick, self.charge_duration)
    }

    #[inline]
    fn store_charge_timer(&mut self, timer: CdTimer) {
        self.charge_start_tick = timer.start_frame();
        self.charge_duration = timer.duration();
    }

    /// The charge timer's remaining frames (`SuperClass+0x30`/`+0x38`).
    pub fn charge_remaining(&self, current_frame: i32) -> i32 {
        self.charge_timer().remaining(current_frame)
    }

    /// `SuperClass::GetRechargeTime @ 0x006CC260`: the Super's own charge
    /// time (`+0x24`) unless it is -1, else its type's `RechargeTime=`.
    pub fn recharge_time(&self, sw: &SuperWeaponType) -> i32 {
        if self.custom_recharge_time == -1 {
            sw.recharge_time_frames
        } else {
            self.custom_recharge_time
        }
    }

    /// SuperClass::SetRechargeTime @ 0x006CC280, called by TAction1326E4320:
    /// only Super+24 changes, including before grant. The existing charge
    /// timer, ready/held flags and anim are untouched; no RNG or detach.
    /// Identity/controls: tools/spatial_oracle/trigger_superweapon_state.meta.json.
    pub(crate) fn set_recharge_time(&mut self, frames: i32) {
        self.custom_recharge_time = frames;
    }

    /// SuperClass::ResetRechargeTime @ 0x006CC290, reached by Action133
    /// through6E4360: restore Type inheritance without changing the current
    /// timer, grant, ready/held state or animation. No RNG/timer/detach calls.
    /// Original Steam execution: trigger_superweapon_reset.meta.json.
    pub(crate) fn reset_recharge_time(&mut self) {
        self.custom_recharge_time = -1;
    }

    /// This newly retained state affects future grants/recharges even when
    /// it currently equals the type value. Preserve the inherited-time fold.
    pub(crate) fn hash_recharge_time(&self, hasher: &mut impl std::hash::Hasher) {
        if self.custom_recharge_time != -1 {
            std::hash::Hash::hash(b"super-recharge-time-v377", hasher);
            std::hash::Hash::hash(&self.custom_recharge_time, hasher);
        }
    }

    pub(crate) fn hash_grant_flags(&self, hasher: &mut impl std::hash::Hasher) {
        if self.one_time || !self.can_lose {
            std::hash::Hash::hash(b"super-grant-flags-v1", hasher);
            std::hash::Hash::hash(&self.one_time, hasher);
            std::hash::Hash::hash(&self.can_lose, hasher);
        }
    }

    /// Folded only while a building charge exists, so games without Ten
    /// Superweapons keep their hashes. Each charge carries its building, so
    /// the bars and animations that read them hash too.
    pub(crate) fn hash_building_charges(&self, hasher: &mut impl std::hash::Hasher) {
        if self.charge_owner.is_some() || !self.building_charges.is_empty() {
            std::hash::Hash::hash(b"super-building-charges-v2", hasher);
            std::hash::Hash::hash(&self.charge_owner, hasher);
            std::hash::Hash::hash(&self.building_charges, hasher);
        }
    }

    /// The shots charged and waiting: the Super's own when it is ready, and
    /// each building charge with no frames left (Superweapon Limit).
    pub fn ready_shots(&self) -> usize {
        usize::from(self.is_active && self.is_ready)
            + self
                .building_charges
                .iter()
                .filter(|charge| charge.left == 0)
                .count()
    }

    /// VERA's Superweapon Limit: the frames left on the shot `building`
    /// charges, `None` when it charges none (the key is off, the Super keeps
    /// the house's one charge, or `building` is not one of its providers).
    pub fn building_charge_remaining(&self, building: u64, current_frame: i32) -> Option<i32> {
        if self.charge_owner == Some(building) {
            return Some(self.charge_remaining(current_frame));
        }
        self.building_charges
            .iter()
            .find(|charge| charge.building == building)
            .map(|charge| charge.left)
    }

    /// VERA's Superweapon Limit: the building whose charge the native timer
    /// counts, i.e. the shot the House can fire; `None` when the Super keeps
    /// the House's one charge.
    pub fn charge_owner(&self) -> Option<u64> {
        self.charge_owner
    }

    /// How many per-building secondary charges this Super currently tracks
    /// (VERA's Superweapon Limit); zero in stock games.
    pub fn building_charge_count(&self) -> usize {
        self.building_charges.len()
    }

    /// Whether a launch from the left support powers bar names its building
    /// (VERA's `SuperBuildingPlaceRecord`, 0x35). With one building the stock
    /// SPECIAL_PLACE (0x12) fires that building's shot. With more, the charge
    /// owner can change before the order runs (another launch inside the
    /// command delay), so every click names its building.
    pub fn launch_names_its_building(&self) -> bool {
        self.charge_owner.is_some() && !self.building_charges.is_empty()
    }

    /// Superweapon Limit: make `buildings` this Super's providers, as the
    /// tech tree recheck does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_providers_for_test(&mut self, buildings: &[u64], recharge: i32, frame: u32) {
        self.set_building_count(buildings, recharge, frame);
    }

    /// Whether `building` currently holds a ready shot on this Super.
    /// When the Super does not track per-building charges, falls back to
    /// `self.is_ready`.
    pub(super) fn is_building_ready(&self, building: u64) -> bool {
        if self.charge_owner.is_none() && self.building_charges.is_empty() {
            return self.is_ready;
        }
        if self.charge_owner == Some(building) {
            return self.is_ready;
        }
        self.building_charges
            .iter()
            .find(|charge| charge.building == building)
            .is_some_and(|charge| charge.left <= 0)
    }

    /// Promote a specific ready provider `building` into `charge_owner` right
    /// before launching so `launch_from_silo`, `release_super_anim`, and
    /// `next_recharge` fire and reset THAT building rather than whichever silo
    /// happened to hold the primary timer. Returns `false` if `building` is
    /// missing or still recharging.
    pub(super) fn focus_ready_building_for_fire(
        &mut self,
        building: u64,
        current_frame: i32,
    ) -> bool {
        if self.charge_owner.is_none() && self.building_charges.is_empty() {
            return true;
        }
        if self.charge_owner == Some(building) {
            return self.is_ready;
        }
        let Some(index) = self
            .building_charges
            .iter()
            .position(|charge| charge.building == building && charge.left <= 0)
        else {
            return false;
        };
        let old_owner = self.charge_owner;
        let old_left = if self.is_ready {
            0
        } else {
            self.charge_remaining(current_frame).max(0)
        };
        let chosen = self.building_charges.remove(index);
        if let Some(prev) = old_owner {
            self.building_charges.push(BuildingCharge {
                building: prev,
                left: old_left,
            });
        }
        self.charge_owner = Some(chosen.building);
        self.is_ready = true;
        self.store_charge_frames(0, current_frame);
        true
    }

    /// Store `left` frames in the native timer, keeping a stopped timer
    /// stopped (a hold keeps all of it).
    fn store_charge_frames(&mut self, left: i32, current_frame: i32) {
        let stopped = self.charge_start_tick == -1;
        let mut timer = CdTimer::started(current_frame, left.max(0));
        if stopped {
            timer.pause(current_frame);
        }
        self.store_charge_timer(timer);
    }

    /// Superweapon Limit: one charge for each of `buildings`, the house's live
    /// providers of this Super in its building order. The first takes the
    /// native timer, the rest get a charge of their own that starts empty at
    /// `recharge` frames. A lost building takes its own charge with it; when
    /// it held the native timer the fullest surviving charge takes it over,
    /// keeping its frames left.
    fn set_building_count(&mut self, buildings: &[u64], recharge: i32, current_frame: u32) {
        let frame = current_frame as i32;
        let recharge = recharge.max(0);
        let mut lost_owner = false;
        if let Some(owner) = self.charge_owner
            && !buildings.contains(&owner)
        {
            lost_owner = true;
            self.charge_owner = None;
            if let Some(index) = self
                .building_charges
                .iter()
                .enumerate()
                .filter(|(_, charge)| buildings.contains(&charge.building))
                .min_by_key(|(index, charge)| (charge.left, *index))
                .map(|(index, _)| index)
            {
                let promoted = self.building_charges.remove(index);
                self.charge_owner = Some(promoted.building);
                self.store_charge_frames(promoted.left, frame);
                if promoted.left > 0 {
                    self.is_ready = false;
                    self.paid_selection = None;
                }
            }
        }
        let owner = self.charge_owner;
        self.building_charges.retain(|charge| {
            Some(charge.building) != owner && buildings.contains(&charge.building)
        });
        if self.charge_owner.is_none()
            && let Some(&first) = buildings.first()
        {
            self.charge_owner = Some(first);
            if lost_owner {
                self.store_charge_frames(recharge, frame);
                if recharge > 0 {
                    self.is_ready = false;
                    self.paid_selection = None;
                }
            }
        }
        for &building in buildings {
            if Some(building) == self.charge_owner {
                continue;
            }
            if !self
                .building_charges
                .iter()
                .any(|charge| charge.building == building)
            {
                self.building_charges.push(BuildingCharge {
                    building,
                    left: recharge,
                });
            }
        }
    }

    /// One frame of the building charges, which run while the Super is
    /// granted and not held, ready or not.
    fn step_building_charges(&mut self) {
        if self.is_active && !self.is_suspended {
            for charge in &mut self.building_charges {
                charge.left = (charge.left - 1).max(0);
            }
        }
    }

    /// The recharge a launch restarts the Super's timer with. Without
    /// building charges [`Self::recharge_time`]. With them the shot fired is
    /// the native timer's building's, which starts over empty: the fullest
    /// other charge takes the native timer keeping its frames left, so a
    /// house with charged shots waiting is ready again at once. Returns the
    /// frames the native timer restarts with.
    fn next_recharge(&mut self, sw: &SuperWeaponType) -> i32 {
        let recharge = self.recharge_time(sw);
        let Some(owner) = self.charge_owner else {
            return recharge;
        };
        let Some(index) = self
            .building_charges
            .iter()
            .enumerate()
            .min_by_key(|(index, charge)| (charge.left, *index))
            .map(|(index, _)| index)
        else {
            // One building: its shot restarts in place.
            return recharge;
        };
        let promoted = self.building_charges.remove(index);
        self.charge_owner = Some(promoted.building);
        self.building_charges.push(BuildingCharge {
            building: owner,
            left: recharge.max(0),
        });
        promoted.left
    }

    /// SuperClass constructor6CAF90: its charge timer starts at currentFrame
    /// with duration0; flags6C..70 begin false. The House constructs all types
    /// before its own attack-timer draw. See campaign_start --houses receipts.
    pub fn new(type_id: InternedId, owner: InternedId, frame: i32) -> Self {
        Self {
            native_unique_id: None,
            type_id,
            owner,
            is_active: false,
            is_ready: false,
            is_suspended: false,
            one_time: false,
            can_lose: true,
            charge_start_tick: frame,
            charge_duration: 0,
            custom_recharge_time: inherited_recharge_time(),
            charge_drain_state: -1,
            ready_tick: -100,
            chrono_cell: (0, 0),
            placement_anim: None,
            fade_countdown: idle_fade(),
            fade_coords: [0; 3],
            timer_place: None,
            paid_sequence: 0,
            paid_selection: None,
            ares_launch_count: 0,
            ares_charge_origin_frame: None,
            charge_owner: None,
            building_charges: Vec::new(),
        }
    }

    pub(crate) fn bind_native_identity(&mut self, id: i32) {
        assert!(
            self.native_unique_id.is_none(),
            "Super construction bound once"
        );
        self.native_unique_id = Some(id);
    }

    pub(crate) const fn native_unique_id(&self) -> Option<i32> {
        self.native_unique_id
    }

    /// Launch case 10's arm (`0x006CD135..0x006CD162`).
    fn arm_fade(&mut self, frames: i32, coords: [i32; 3]) {
        self.fade_countdown = frames;
        self.fade_coords = coords;
    }

    /// The head of `SuperClass::AI @ 0x006CBCA0` (`0x006CBCA8..0x006CBCCF`):
    /// a positive countdown drops by one; one at zero goes idle and returns
    /// where `SpecialSound=` plays (`VocClass::PlayAt @ 0x007509E0`).
    fn step_fade(&mut self) -> Option<[i32; 3]> {
        if self.fade_countdown > 0 {
            self.fade_countdown -= 1;
        }
        if self.fade_countdown != 0 {
            return None;
        }
        self.fade_countdown = idle_fade();
        Some(self.fade_coords)
    }

    /// `SuperClass+0x50` and `+0x54`, for the world hash and map observation.
    pub fn fade(&self) -> (i32, [i32; 3]) {
        (self.fade_countdown, self.fade_coords)
    }

    /// `SuperClass+0x62`, the Chronosphere's source cell.
    pub fn chrono_cell(&self) -> (u16, u16) {
        self.chrono_cell
    }

    /// Install a fixture source cell for ChronoSourceCell tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_chrono_cell_for_test(&mut self, cell: (u16, u16)) {
        self.chrono_cell = cell;
    }

    /// `SuperClass+0x68`, the ChronoPlacement anim the Super holds.
    pub(crate) fn placement_anim(&self) -> Option<crate::sim::anim_class::AnimId> {
        self.placement_anim
    }

    /// Retained-state part of Grant6CB560, coordinated by `grant_super` below.
    /// This Boolean is Rust admission, not native AL's timer-restart receipt.
    /// One-time grants retain an old hold and immediately charge via6CC080;
    /// ordinary grants only clear/pause a hold when the +60 gate permits it.
    fn apply_grant_state(
        &mut self,
        sw: &SuperWeaponType,
        rules: &RuleSet,
        current_frame: u32,
        one_time: bool,
        on_hold: bool,
    ) -> bool {
        if self.is_active {
            return false;
        }
        self.is_active = true;
        self.one_time = one_time;
        let frame = current_frame as i32;
        if !one_time && self.is_suspended && self.can_lose {
            let mut timer = self.charge_timer();
            if sw.manual_control {
                timer.pause(frame);
            } else {
                timer.resume(frame);
            }
            self.store_charge_timer(timer);
            self.is_suspended = false;
        }
        if sw.manual_control {
            let mut timer = CdTimer::started(frame, self.recharge_time(sw));
            timer.pause(frame);
            self.store_charge_timer(timer);
        } else if !self.is_ready && (!self.is_suspended || sw.pre_click) {
            self.store_charge_timer(CdTimer::started(frame, self.recharge_time(sw)));
            if sw.use_charge_drain {
                self.charge_drain_state = 0;
            }
            if rules.ares_form()
                && sw.kind.has_ares_handler()
                && let Some(metadata) = rules.super_weapon_metadata(&sw.id)
            {
                // These handlers already retain successful launch history.
                // Stock redirects need their own success boundary before using
                // initial/virtual charge; do not invent history for them.
                self.apply_ares_grant_charge(sw, metadata.charge(), frame);
            }
        }
        if on_hold && !one_time && !self.is_suspended && self.can_lose {
            let mut timer = self.charge_timer();
            timer.pause(frame);
            self.store_charge_timer(timer);
            self.is_suspended = true;
        }
        if one_time {
            self.set_charged(sw, current_frame);
        }
        true
    }

    /// Ares3.0 Grant hook100354E0 replaces original6CB70C..6CB74D,
    /// before Grant's on-hold and one-time tails. HouseExt10021480 reads
    /// (shots,origin);10022710 records an initial recharge origin if unset.
    /// Launch100226D0 later updates this same pair. No second cooldown exists.
    fn apply_ares_grant_charge(
        &mut self,
        sw: &SuperWeaponType,
        charge: &crate::rules::superweapon_type::AresSuperWeaponCharge,
        frame: i32,
    ) {
        if charge.initial_ready && self.ares_launch_count == 0 {
            self.charge_duration = 0;
        }
        if charge.virtual_charge
            && let Some(origin) = self.ares_charge_origin_frame.filter(|origin| *origin >= 0)
        {
            self.charge_start_tick = origin;
        }
        //1003556F..1003559C uses a signed wrapping (start-now)+duration,
        // clamped to zero; it does not replace the retained timer with zero.
        if self.charge_start_tick != -1
            && self
                .charge_start_tick
                .wrapping_sub(frame)
                .wrapping_add(self.charge_duration)
                <= 0
        {
            self.mark_ready(frame as u32);
            if sw.use_charge_drain {
                self.charge_drain_state = 1;
            }
        }
        if self
            .ares_charge_origin_frame
            .is_none_or(|origin| origin < 0)
        {
            self.ares_charge_origin_frame = Some(frame);
        }
    }

    /// Silent SetCharged6CC080 as reached from Grant6CB791.
    /// Its fild(i32)/ftol identity subtracts exactly the recharge from itself,
    /// so the new countdown is zero even for signed extreme overrides.
    /// The announcement argument is zero for Execute33; no EVA is queued.
    fn set_charged(&mut self, sw: &SuperWeaponType, current_frame: u32) {
        if !self.is_active {
            return;
        }
        self.set_charged_unchecked(sw, current_frame);
    }

    /// Phobos `SW.Next` calls `SuperClass::SetReadiness(true)` on the target
    /// Super even in non-`RealLaunch` mode, where the instance need not be
    /// present. Unlike a grant, readiness does not activate the Super.
    fn set_charged_for_phobos_launch(&mut self, sw: &SuperWeaponType, current_frame: u32) {
        self.set_charged_unchecked(sw, current_frame);
    }

    fn set_charged_unchecked(&mut self, sw: &SuperWeaponType, current_frame: u32) {
        self.is_ready = true;
        self.store_charge_timer(CdTimer::started(current_frame as i32, 0));
        self.ready_tick = current_frame as i32;
        if sw.use_charge_drain {
            self.charge_drain_state = 1;
        }
    }

    /// SuperClass::AI's readiness edge: the charge is ready at `frame`.
    fn mark_ready(&mut self, frame: u32) {
        self.is_ready = true;
        self.ready_tick = frame as i32;
    }

    /// The trainer's Superweapons Ready action on a granted, unheld
    /// instance: charges directly to 100% Ready without disturbing an
    /// actively draining `UseChargeDrain` instance.
    pub(crate) fn debug_charge_full(&mut self, sw: &SuperWeaponType, frame: u32) {
        if !self.is_active
            || self.is_suspended
            || (sw.use_charge_drain && self.charge_drain_state == 2)
        {
            return;
        }
        self.set_charged(sw, frame);
    }

    /// Whether the trainer's instant-recharge switch needs to top off this
    /// active instance on the current tick (avoids rewriting steady ready timers
    /// or interfering with an active two-stage pre-click selection or active
    /// charge-drain duration).
    pub(crate) fn needs_debug_instant_charge(&self, sw: &SuperWeaponType, frame: u32) -> bool {
        if !self.is_active || self.is_suspended || sw.post_click {
            return false;
        }
        if sw.pre_click && (self.placement_anim.is_some() || self.paid_selection.is_some()) {
            return false;
        }
        if sw.use_charge_drain {
            match self.charge_drain_state {
                ..=0 => true,
                1 => !self.is_ready || self.charge_timer().remaining(frame as i32) > 0,
                _ => false,
            }
        } else {
            !self.is_ready || self.charge_start_tick == -1
        }
    }

    /// Force an active superweapon ready immediately for the offline trainer,
    /// lifting any power/manual hold without firing EVA announcements or
    /// corrupting an actively draining `UseChargeDrain` instance.
    pub(crate) fn debug_ready_now(&mut self, sw: &SuperWeaponType, frame: u32) {
        if !self.is_active {
            return;
        }
        self.is_suspended = false;
        if sw.use_charge_drain && self.charge_drain_state == 2 {
            return;
        }
        self.set_charged(sw, frame);
    }

    /// Upgrade an already-active instance to a permanent trainer grant that
    /// survives building loss and power outages until explicitly cleared.
    pub(crate) fn set_trainer_permanent(&mut self) {
        self.one_time = false;
        self.can_lose = false;
    }

    /// Restore pre-trainer ownership flags (`can_lose`, `one_time`) when
    /// revoking or unwinding a trainer grant so building-backed and campaign
    /// trigger-granted superweapons retain their original rules.
    pub(crate) fn restore_trainer_grant_flags(&mut self, can_lose: bool, one_time: bool) {
        self.can_lose = can_lose;
        self.one_time = one_time;
    }

    /// SetPercentage6CC1E0, called by Execute1296E430D. The actual f32 0.01
    /// (3C23D70A) is5368709/2^29. With percentage0..100 and an i32 recharge,
    /// the product fits i64; PC53 chop discards at most8 low bits, all below
    /// that29-bit binary point, so signed division gives the same ftol integer.
    /// Native execution: trigger_super_charge_percent.json setter_controls.
    /// Preserve ready/held except that a zero remainder sets ready, and restart
    /// the raw timer even while held. TAction132 changes the same effective
    /// recharge time, without retroactively changing an existing timer.
    pub(crate) fn set_charge_percentage(
        &mut self,
        percentage: i32,
        sw: &SuperWeaponType,
        current_frame: u32,
    ) -> bool {
        if !self.is_active || !(0..=100).contains(&percentage) {
            return false;
        }
        let recharge = self.recharge_time(sw);
        let scaled = (i64::from(percentage) * i64::from(recharge) * 5_368_709) / (1_i64 << 29);
        let remaining = recharge.wrapping_sub(scaled as i32);
        if remaining == 0 {
            self.is_ready = true;
        }
        self.store_charge_timer(CdTimer::started(current_frame as i32, remaining));
        true
    }

    /// `SuperClass::Deactivate @ 0x006CB7B0` when no building provides the
    /// Super any more, or the Super Weapons option withholds it: the grant
    /// (`+0x6D`) and the charge (`+0x6F`) end, which takes the Super off the
    /// timer list; its timer and hold stay as they were. The entry stays; a
    /// later grant activates it again.
    pub fn deactivate(&mut self) {
        self.paid_selection = None;
        self.is_active = false;
        self.is_ready = false;
        // VERA: a Super no building provides holds no building charges.
        self.charge_owner = None;
        self.building_charges.clear();
    }

    /// `SuperClass::Suspend @ 0x006CB4D0` for a granted Super that is not
    /// one-time and can hold (`+0x60`, set by the
    /// constructor): holding, or anything for a `ManualControl=` type, stops
    /// a running recharge keeping the time left; releasing restarts a stopped
    /// one. A charged Super holds too, and ClickFire refuses a stopped timer.
    /// Returns whether the hold changed.
    pub(crate) fn suspend(&mut self, on: bool, manual_control: bool, current_frame: u32) -> bool {
        if !self.is_active || self.one_time || !self.can_lose || on == self.is_suspended {
            return false;
        }
        let mut timer = self.charge_timer();
        if on || manual_control {
            timer.pause(current_frame as i32);
        } else {
            timer.resume(current_frame as i32);
        }
        self.store_charge_timer(timer);
        self.is_suspended = on;
        if on {
            self.paid_selection = None;
        }
        true
    }

    /// Ares SetOnHold10035750's charge-drain tail after the shared hold
    /// change: holding clears the drain state (-1); releasing starts it
    /// charging (0), readies a never-fired `SW.InitialReady` type at once
    /// (state 1) and otherwise restarts the timer with the type's own
    /// RechargeTime (+0xB0, not the Super's override). The caller runs the
    /// draining type's Deactivate.
    fn ares_drain_hold(&mut self, on: bool, sw: &SuperWeaponType, rules: &RuleSet, frame: u32) {
        if on {
            self.charge_drain_state = -1;
            return;
        }
        self.charge_drain_state = 0;
        if rules
            .super_weapon_metadata(&sw.id)
            .is_some_and(|metadata| metadata.charge().initial_ready)
            && self.ares_launch_count == 0
        {
            self.mark_ready(frame);
            self.charge_drain_state = 1;
        }
        if !self.is_ready {
            self.store_charge_timer(CdTimer::started(frame as i32, sw.recharge_time_frames));
        }
    }

    fn draining_paid_battery(&self, sw: &SuperWeaponType) -> bool {
        self.charge_drain_state == 2
            && sw.kind == crate::rules::superweapon_type::SuperWeaponKind::Battery
            && sw.use_charge_drain
            && sw.money_amount != 0
    }

    // Stopping reverses the power effect without a second transaction.
    fn can_stop_paid_battery(&self, rules: &RuleSet, sw: &SuperWeaponType) -> bool {
        self.draining_paid_battery(sw)
            && !sw.pre_click
            && !sw.post_click
            && self.is_active
            && !self.is_suspended
            && rules
                .super_weapon_metadata(&sw.id)
                .is_some_and(|metadata| !metadata.charge().unstoppable())
    }

    /// SuperClass::CanFire6CC360, used by Select6AAEEA before selecting a
    /// target. This is distinct from ClickFire: no granted/timer test, and
    /// charge-drain types read their signed state rather than IsReady.
    fn can_fire(&self, sw: &SuperWeaponType) -> bool {
        !self.is_suspended
            && if sw.use_charge_drain {
                self.charge_drain_state != 0
            } else {
                self.is_ready
            }
    }

    /// `SuperClass::ClickFire @ 0x006CB920`'s admission without charge drain
    /// (`0x006CB933..0x006CB95F`): a running recharge timer on a granted,
    /// charged Super. A timer held for low power does not run.
    fn click_fire_admits(&self) -> bool {
        self.charge_start_tick != -1 && self.is_active && self.is_ready
    }

    /// ClickFire after its Launch (`0x006CBA72..0x006CBB8A`), whatever the
    /// launch did: a one-time instance clears its one-time/granted/ready
    /// flags and leaves its timer/hold intact (6CBB18..6CBB60). Otherwise,
    /// readiness ends unless the type is `PostClick=`; a `ManualControl=`
    /// type's timer starts with the recharge time and is paused at once,
    /// keeping all of it; any other type but `PreClick=`/`PostClick=`
    /// restarts the recharge of a granted Super that is not ready and not
    /// held, for [`Self::recharge_time`] (VERA: [`Self::next_recharge`],
    /// which differs only with building charges). `CameoChargeState`, -1 on
    /// both restarts, is the sidebar's.
    fn finish_click_fire(&mut self, sw: &SuperWeaponType, current_frame: u32) {
        let frame = current_frame as i32;
        if !sw.post_click {
            self.is_ready = false;
        }
        if self.one_time {
            self.one_time = false;
            if self.is_active {
                self.deactivate();
            }
            return;
        }
        if sw.manual_control {
            let mut timer = CdTimer::started(frame, self.recharge_time(sw));
            timer.pause(frame);
            self.store_charge_timer(timer);
            return;
        }
        if !sw.pre_click && !sw.post_click && self.is_active && !self.is_ready && !self.is_suspended
        {
            let recharge = self.next_recharge(sw);
            self.store_charge_timer(CdTimer::started(frame, recharge));
        }
    }

    /// `SuperClass::StopPreclickAnim @ 0x006CB830` after its anim release
    /// ([`Simulation::release_super_anim`]): a granted Super without a
    /// charge restarts its recharge ([`Self::next_recharge`]), unless it holds a type that is not
    /// `PreClick=` (`0x006CB89F..0x006CB8FF`). `CameoChargeState` (`+0x78`,
    /// -1 here) is the sidebar's; a `UseChargeDrain=` type's drain state
    /// (`+0x7C`) returns to 0. Returns whether it restarted.
    pub(super) fn stop_preclick(&mut self, sw: &SuperWeaponType, current_frame: u32) -> bool {
        if !self.is_active || self.is_ready || (self.is_suspended && !sw.pre_click) {
            return false;
        }
        let recharge = self.next_recharge(sw);
        self.store_charge_timer(CdTimer::started(current_frame as i32, recharge));
        if sw.use_charge_drain {
            self.charge_drain_state = 0;
        }
        true
    }

    /// `SuperClass::Reset @ 0x006CE0B0` past its anim release
    /// ([`reset_super`]): the charge ends (`+0x6F`) and the recharge timer
    /// restarts with [`Self::recharge_time`]; a stopped timer is stopped again
    /// at once, keeping all of it (`0x006CE12A..0x006CE18F`). VERA: with Ten
    /// Superweapons' building charges it restarts with
    /// [`Self::next_recharge`], so a spy costs the house one shot, not all.
    /// `CameoChargeState` (`+0x78`, -1) is the sidebar's. The grant, the hold
    /// and the drain state stay.
    fn reset(&mut self, sw: &SuperWeaponType, current_frame: u32) {
        self.paid_selection = None;
        let frame = current_frame as i32;
        let stopped = self.charge_start_tick == -1;
        self.is_ready = false;
        let mut timer = CdTimer::started(frame, self.next_recharge(sw));
        if stopped {
            timer.pause(frame);
        }
        self.store_charge_timer(timer);
    }

    /// Put back the recharge `before` had, each building's own included.
    fn restore_recharge(&mut self, before: Self) {
        self.store_charge_timer(before.charge_timer());
        self.charge_owner = before.charge_owner;
        self.building_charges = before.building_charges;
    }

    /// ClickFire6CB954/6CB9D9: human stop/start. The timer/state writes
    /// precede Launch and bypass the ordinary ready/one-time finish. The
    /// Boolean reports whether to call Launch, not native AL (always zero).
    /// `ares` is the game's switch (`RuleSet::ares`).
    fn click_charge_drain(
        &mut self,
        sw: &SuperWeaponType,
        current_frame: u32,
        ratio: NativeF64Bits,
        ares: bool,
    ) -> bool {
        use MaskedX87Chop53 as F;
        let full = self.recharge_time(sw);
        let frame = current_frame as i32;
        let remaining = self.charge_timer().remaining(frame);
        let q = F::load_f64(ratio);
        let (duration, launch) = match self.charge_drain_state {
            1 => {
                self.charge_drain_state = 2;
                //6CBA0E integer SUB precedes FILD/FMUL/ftol-low32.
                (F::mul(F::load_i32(full.wrapping_sub(remaining)), q), true)
            }
            2 => {
                self.charge_drain_state = 1;
                //6CB995..6CB9B0: T - (R/q), no intermediate f64 store.
                (
                    F::sub(F::load_i32(full), F::div(F::load_i32(remaining), q)),
                    false,
                )
            }
            _ => return false,
        };
        // Ares ClickFire10035130 replaces both conversions with Game::F2I,
        // CRT100772B0's signed32 store.
        let duration = if ares {
            F::fistp_i32_masked(duration)
        } else {
            F::ftol_i32_low_masked(duration)
        };
        self.store_charge_timer(CdTimer::started(frame, duration));
        launch
    }

    /// AnimStage6CBEE0, including state2's original expression and masked
    /// PC53/chop order. Only an upper cap follows ftol; signed lower stages
    /// are admitted by the shared SHP clock owner. `ares` is the game's
    /// switch (`RuleSet::ares`).
    fn anim_stage(
        &self,
        sw: &SuperWeaponType,
        frame: i32,
        ratio: NativeF64Bits,
        ares: bool,
    ) -> i32 {
        use MaskedX87Chop53 as F;
        if !self.is_active {
            return 0;
        }
        if !sw.use_charge_drain && self.is_ready {
            return 54;
        }
        let full = self.recharge_time(sw);
        let remaining = self.charge_timer().remaining(frame);
        // Ares3.0 10035420 (hook 6CBF5B) replaces the drain expression: the
        // type's ratio, a zero fraction unless |T*q| exceeds 0.001
        // (1009C870), and Game::F2I (CRT100772B0); its jump lands on the
        // 54-step clamp of 100354C0 below.
        if ares && sw.use_charge_drain && self.charge_drain_state == 2 {
            use crate::util::native_x87::MaskedX87Ordering as O;
            let total = F::mul(F::load_i32(full), F::load_f64(ratio));
            let epsilon = F::load_f64(NativeF64Bits::from_bits(0.001_f64.to_bits()));
            let fraction = if F::compare(total, epsilon) == O::Greater
                || F::compare(total, F::neg(epsilon)) == O::Less
            {
                F::sub(
                    F::load_i32(1),
                    F::div(F::sub(total, F::load_i32(remaining)), total),
                )
            } else {
                F::load_i32(0)
            };
            return F::fistp_i32_masked(F::mul(fraction, F::load_i32(54))).min(54);
        }
        let fraction = if sw.use_charge_drain && self.charge_drain_state == 2 {
            let total = F::mul(F::load_i32(full), F::load_f64(ratio));
            F::sub(
                F::load_i32(1),
                F::div(F::sub(total, F::load_i32(remaining)), total),
            )
        } else {
            F::div(F::load_i32(full.wrapping_sub(remaining)), F::load_i32(full))
        };
        let stage = F::ftol_i32_low_masked(F::mul(fraction, F::load_i32(54)));
        // Ares3.0 100354C0 (hook 6CC053) caps the stage at 54 instead of the
        // stock 53, so a full charge clears the clock's last wedge.
        let cap = if ares { 54 } else { 53 };
        stage.min(cap)
    }

    fn sidebar_display(
        &self,
        sw: &SuperWeaponType,
        frame: i32,
        ratio: NativeF64Bits,
        ares: bool,
    ) -> SuperWeaponDisplay {
        // NameReadiness6CC2B0: HOLD has priority, independently of rawReady.
        let status = if self.is_suspended {
            Some(SuperWeaponStatus::Hold)
        } else if sw.use_charge_drain {
            match self.charge_drain_state {
                0 => Some(SuperWeaponStatus::Charging),
                1 => Some(SuperWeaponStatus::Ready),
                2 => Some(SuperWeaponStatus::Active),
                _ => None,
            }
        } else {
            self.is_ready.then_some(SuperWeaponStatus::Ready)
        };
        SuperWeaponDisplay {
            stage: self.anim_stage(sw, frame, ratio, ares),
            // ShouldDrawProgress6CDE90; draining still draws while rawReady.
            draw_progress: sw.use_charge_drain || !self.is_ready,
            status,
        }
    }
}

/// `SuperClass::Reset @ 0x006CE0B0` on `owner`'s Super of `sw_type`: the
/// anim release ([`Simulation::release_super_anim`],
/// `0x006CE0B6..0x006CE121`), then [`SuperWeaponInstance::reset`]. Its
/// callers are `BuildingClass::Infiltrate` (`0x00457388`,
/// `sim::spy_infiltration`) and Action134 (`0x006E43A0`). Both use this owner
/// without grant, ready or hold admission. A missing constructed instance
/// cannot be reset. Executed dispatch controls and signed timer boundaries:
/// `tools/spatial_oracle/trigger_superweapon_reset.meta.json`.
pub(crate) fn reset_super(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: &str,
) {
    let (Some(type_id), Some(sw)) = (interner.get(sw_type), rules.super_weapon(sw_type)) else {
        return;
    };
    if let Some(selection) = super_weapons.paid_selection(owner)
        && (selection.source == type_id || selection.destination == type_id)
    {
        Simulation::cancel_paid_super_weapon_selection(
            substrate,
            sound_events,
            super_weapons,
            rules,
            owner,
            selection,
        );
    }
    Simulation::release_super_anim(substrate, super_weapons, owner, type_id);
    let frame = session.binary_frame();
    if let Some(instance) = super_weapons.instance_mut(&owner, &type_id) {
        instance.reset(sw, frame);
    }
}

/// Whether `owner`'s Super of `sw_type` is charged (`SuperClass+0x6F`), the
/// flag each Launch case and the computer's launchers read first.
fn is_charged(
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    owner: InternedId,
    sw_type: InternedId,
) -> bool {
    super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&sw_type))
        .is_some_and(|instance| instance.is_ready)
}

/// The `[SuperWeaponTypes]` entries whose `Type=` value (`+0xB4`) is
/// `type_value`, in the order of a house's Supers (`HouseClass+0x258`),
/// which hold one Super per entry from the house's constructor
/// (`0x004F620E..0x004F6290`).
pub fn super_types_with_type(rules: &RuleSet, type_value: i32) -> impl Iterator<Item = &str> {
    rules
        .super_weapon_order
        .iter()
        .filter(move |name| {
            rules
                .super_weapon(name)
                .is_some_and(|sw| type_value >= 0 && sw.kind.native_index() == type_value)
        })
        .map(String::as_str)
}

/// `SuperWeaponTypeClass::FindFirstOfAction @ 0x006CEEB0`: the first
/// `[SuperWeaponTypes]` entry whose `Action=` (`+0xBC`) is `action`
/// ([`SuperWeaponType::has_action`]), or none.
pub fn first_super_type_with_action<'a>(rules: &'a RuleSet, action: &str) -> Option<&'a str> {
    rules
        .super_weapon_order
        .iter()
        .find(|name| {
            rules
                .super_weapon(name)
                .is_some_and(|sw| sw.has_action(action))
        })
        .map(String::as_str)
}

/// `owner`'s Super of `type_name` is granted (`+0x6D`) and, in PC53/chop, its
/// remaining charge over its recharge time is not above `1.0f - [General]
/// AIMinorSuperReadyPercent=` (`FCOMPP`, `TEST AH,0x1`, so an unordered
/// compare fails it): the AI trigger conditions 5 and 6 (`0x0041F0D0`,
/// `0x0041F180`) and the wait test of team script actions 55 and 57
/// (`0x006EFDC9..0x006EFE4F`, `0x006F032B..0x006F039C`). A Super the house
/// was never granted is not. The recharge time is
/// [`SuperWeaponInstance::recharge_time`]; game.exe's conditions
/// (`0x0041D330`, `0x0041D3E0`) and script actions read the type's
/// `RechargeTime=` itself (no `GetRechargeTime`).
pub fn super_nearly_ready(
    interner: &StringInterner,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    type_name: &str,
) -> bool {
    let Some(instance) = interner.get(type_name).and_then(|type_id| {
        super_weapons
            .get(&owner)
            .and_then(|weapons| weapons.get(&type_id))
    }) else {
        return false;
    };
    if !instance.is_active {
        return false;
    }
    let remaining = instance.charge_remaining(binary_frame as i32);
    let recharge = rules.super_weapon(type_name).map_or(0, |sw| {
        if rules.ra2() {
            sw.recharge_time_frames
        } else {
            instance.recharge_time(sw)
        }
    });
    charge_nearly_full(
        remaining,
        recharge,
        rules.general.ai_minor_super_ready_percent,
    )
}

/// `1.0f` (`[0x007E2AC8]`).
const ONE_F32: NativeF32Bits = NativeF32Bits::from_bits(0x3F80_0000);

/// `0x0041F148..0x0041F167`: in PC53/chop with masked exceptions,
/// `remaining / recharge` is not above `1.0f - percent` (`FCOMPP`,
/// `TEST AH,0x1`, which also fails an unordered compare). A zero recharge
/// gives +inf or NaN, which fail, or -inf, which passes; an infinite
/// `AIMinorSuperReadyPercent=` (ReadDouble overflows from about `1.8e308`,
/// e.g. `1e309`, and the chop store to float keeps it; `1e39` stores the
/// largest finite float) loads as infinity too.
pub(crate) fn charge_nearly_full(remaining: i32, recharge: i32, percent: NativeF32Bits) -> bool {
    type X = MaskedX87Chop53;
    let ratio = X::div(X::load_i32(remaining), X::load_i32(recharge));
    let threshold = X::sub(X::load_f32(ONE_F32), X::load_f32(percent));
    matches!(
        X::compare(threshold, ratio),
        MaskedX87Ordering::Greater | MaskedX87Ordering::Equal
    )
}

/// The charge each of `owner`'s Supers with `Type=` value `kind_index` has
/// left, in the house's Supers order (`SuperWeaponTypeClass` array order).
///
/// BuildingClass's SuperAnim code compares a Super's `Type=` (`+0xB4`) with
/// its building type's `SuperWeapon=` array index (`0x0045101C`,
/// `0x00446430`); retail lists every type at the index of its `Type=`, so
/// the two name the same weapon. A Super the house was never granted keeps
/// the constructor's timer, started with no duration
/// (`SuperClass::SuperClass @ 0x006CAF90`): nothing remains.
pub(crate) fn supers_of_kind_remaining(
    interner: &StringInterner,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    kind_index: i32,
) -> Vec<i32> {
    let frame = binary_frame as i32;
    let weapons = super_weapons.get(&owner);
    super_types_with_type(rules, kind_index)
        .map(|name| {
            interner
                .get(name)
                .and_then(|id| weapons?.get(&id))
                .map_or(0, |inst| inst.charge_remaining(frame))
        })
        .collect()
}

/// The place a Super joining the timer list takes: after every place taken.
fn next_timer_place(super_weapons: &SuperWeapons) -> u32 {
    super_weapons
        .iter()
        .flat_map(|(_, weapons)| weapons.values())
        .filter_map(|instance| instance.timer_place)
        .max()
        .map_or(0, |place| place + 1)
}

/// A Super of the timer list `0x00A83D50` as TacticalClass::Draw reads it
/// (`0x006D49C9..0x006D4A6B`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuperTimerView {
    owner: InternedId,
    sw_type: InternedId,
    frames_left: i32,
    on_hold: bool,
    recharge_frames: i32,
    place: u32,
    is_ready: bool,
}

impl SuperTimerView {
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        owner: InternedId,
        sw_type: InternedId,
        frames_left: i32,
        on_hold: bool,
        recharge_frames: i32,
        place: u32,
    ) -> Self {
        Self {
            owner,
            sw_type,
            frames_left,
            on_hold,
            recharge_frames,
            place,
            is_ready: false,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_ready_for_test(self, is_ready: bool) -> Self {
        Self { is_ready, ..self }
    }

    pub fn owner(self) -> InternedId {
        self.owner
    }

    pub fn sw_type(self) -> InternedId {
        self.sw_type
    }

    /// The recharge timer's frames left (`+0x30`/`+0x38`).
    pub fn frames_left(self) -> i32 {
        self.frames_left
    }

    /// Held for low power (`+0x70`).
    pub fn on_hold(self) -> bool {
        self.on_hold
    }

    /// [`SuperWeaponInstance::recharge_time`].
    pub fn recharge_frames(self) -> i32 {
        self.recharge_frames
    }

    /// The Super's place in the list; each grant takes a new one, larger
    /// than any taken before.
    pub fn place(self) -> u32 {
        self.place
    }

    /// Fully charged and ready to fire (`+0x6F`).
    pub fn is_ready(self) -> bool {
        self.is_ready
    }
}

/// The timer list, in its order.
pub fn super_timer_views(sim: &Simulation, rules: &RuleSet) -> Vec<SuperTimerView> {
    let frame = sim.session.binary_frame() as i32;
    let mut views: Vec<SuperTimerView> = sim
        .super_weapons
        .iter()
        .flat_map(|(&owner, weapons)| {
            weapons.values().filter_map(move |instance| {
                if !instance.is_active {
                    return None;
                }
                Some(SuperTimerView {
                    owner,
                    sw_type: instance.type_id,
                    frames_left: instance.charge_remaining(frame),
                    on_hold: instance.is_suspended,
                    recharge_frames: rules
                        .super_weapon(sim.interner.resolve(instance.type_id))
                        .map_or(0, |sw| instance.recharge_time(sw)),
                    place: instance.timer_place?,
                    is_ready: instance.is_ready,
                })
            })
        })
        .collect();
    views.sort_by_key(|view| view.place);
    views
}

/// The charge-to-drain ratio a type's AnimStage and ClickFire read: Ares
/// GetChargeToDrainRatio10032690's `SW.ChargeToDrainRatio`, else (and when
/// Ares doesn't play) `[General] ChargeToDrainRatio=` (Rules+0xEC0).
pub(crate) fn charge_to_drain_ratio(rules: &RuleSet, sw: &SuperWeaponType) -> NativeF64Bits {
    if rules.ares_form()
        && let Some(metadata) = rules.super_weapon_metadata(&sw.id)
    {
        return metadata
            .charge()
            .charge_to_drain_ratio(rules.general.charge_to_drain_ratio);
    }
    rules.general.charge_to_drain_ratio
}

/// Query active superweapons for a specific owner (for sidebar rendering).
pub fn superweapon_views_for_owner(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &InternedId,
) -> Vec<SuperWeaponView> {
    let Some(weapons) = sim.super_weapons.get(owner) else {
        return Vec::new();
    };
    let current_frame = sim.session.binary_frame() as i32;
    let ares = rules.ares_form();
    let extension = ares || rules.phobos();
    let mut views = Vec::new();
    for inst in weapons.values() {
        if !inst.is_active {
            continue;
        }
        let type_id_str = sim.interner.resolve(inst.type_id);
        let Some(sw_type) = rules.super_weapon(type_id_str) else {
            continue;
        };
        let paid_source = paid_pair_source(rules, sw_type);
        let mut display = inst.sidebar_display(
            sw_type,
            current_frame,
            charge_to_drain_ratio(rules, sw_type),
            ares,
        );
        // Phobos cameo progress for a weed Super (`Hooks.cpp:130-145`):
        // `StorageTimer` draws `store * 54 / Amount`, otherwise there is no
        // progress bar; `Ready` keeps the ordinary full stage.
        if sw_type.use_weeds && !inst.is_ready {
            if sw_type.use_weeds_storage_timer {
                let total = sim
                    .houses
                    .get(owner)
                    .map_or(0, |house| house.economy().weed_storage_total());
                display.stage = weeds_cameo_stage(
                    total,
                    sw_type
                        .use_weeds_amount
                        .unwrap_or(rules.general.weed_capacity),
                );
                display.draw_progress = true;
            } else {
                display.stage = 0;
                display.draw_progress = false;
            }
        }
        let native_can_fire = if paid_source.is_some() {
            sim.paid_super_weapon_selection(*owner)
                .is_some_and(|selection| selection.destination == inst.type_id)
        } else {
            inst.can_fire(sw_type)
        };
        // The wallet, the target constraints and the select hook's refusal
        // belong to the extension that reads them: Ares, or Phobos's own
        // copies when Ares is absent. Without either a cameo is never
        // darkened or refused for them.
        let can_afford = !extension
            || (ares && inst.can_stop_paid_battery(rules, sw_type))
            || money::can_afford(&sim.houses, *owner, financial_type(rules, sw_type));
        let constraints_blocked = extension
            && rules
                .super_weapon_metadata(type_id_str)
                .is_some_and(|metadata| {
                    let targeting = metadata.targeting();
                    targeting.use_ai_targeting()
                        && !targeting.constraints().allows_manual_fire(
                            sim.houses
                                .get(owner)
                                .map(|house| house.target_constraints_observations())
                                .unwrap_or_default(),
                        )
                });
        views.push(SuperWeaponView {
            type_id: inst.type_id,
            use_ai_targeting: rules.super_weapon_uses_ai_targeting(type_id_str),
            display_name: type_id_str.to_string(),
            progress: display.stage as f32 / 54.0,
            display,
            is_ready: inst.is_ready,
            is_online: !inst.is_suspended,
            should_flash_tab: inst.should_flash_tab(sw_type, current_frame),
            can_fire: native_can_fire,
            can_afford,
            constraints_blocked,
            ares_refusal: if ares {
                ai_fire::manual_cameo_refusal(
                    rules,
                    sw_type,
                    native_can_fire,
                    can_afford,
                    constraints_blocked,
                    // 10034DA0's unstoppable test: a draining charge-drain
                    // type with SW.Unstoppable cannot be clicked off.
                    sw_type.use_charge_drain
                        && inst.charge_drain_state == 2
                        && rules
                            .super_weapon_metadata(type_id_str)
                            .is_some_and(|metadata| metadata.charge().unstoppable()),
                )
            } else {
                None
            },
            ready_shots: inst.ready_shots(),
            building_shots: {
                let mut shots = Vec::new();
                if inst.charge_owner.is_some() || !inst.building_charges.is_empty() {
                    let recharge = inst.recharge_time(sw_type).max(1);
                    if let Some(primary_bid) = inst.charge_owner {
                        let frames_left = if inst.is_ready {
                            0
                        } else {
                            inst.charge_remaining(current_frame).max(0)
                        };
                        shots.push(SuperWeaponBuildingShot {
                            building_id: primary_bid,
                            progress: display.stage as f32 / 54.0,
                            display,
                            is_ready: inst.is_ready,
                            frames_left,
                        });
                    }
                    for bc in &inst.building_charges {
                        let frames_left = bc.left.max(0);
                        let is_ready = frames_left == 0;
                        let stage = if is_ready {
                            54
                        } else {
                            ((i64::from(recharge - frames_left).clamp(0, i64::from(recharge)) * 54)
                                / i64::from(recharge))
                            .min(53) as i32
                        };
                        let shot_display = SuperWeaponDisplay {
                            stage,
                            draw_progress: !is_ready,
                            status: if inst.is_suspended {
                                Some(SuperWeaponStatus::Hold)
                            } else if is_ready {
                                Some(SuperWeaponStatus::Ready)
                            } else {
                                None
                            },
                        };
                        shots.push(SuperWeaponBuildingShot {
                            building_id: bc.building,
                            progress: stage as f32 / 54.0,
                            display: shot_display,
                            is_ready,
                            frames_left,
                        });
                    }
                    shots.sort_by_key(|shot| shot.building_id);
                }
                shots
            },
            ares_show_cameo: !ares
                || sw_type.sw_show_cameo
                || !rules
                    .super_weapon_target_policy(type_id_str)
                    .is_some_and(|policy| policy.auto_fire()),
            phobos_tab_index: if rules.phobos() {
                rules
                    .phobos_super_weapon_metadata(type_id_str)
                    .map_or(1, |metadata| metadata.tab_index)
            } else {
                1
            },
        });
    }
    views
}

/// Phobos `GetWeedsPercentage`'s cameo stage: `total * 54 / amount`, capped at
/// 54. The store and amount are whole bales, so this stays integer.
pub(crate) fn weeds_cameo_stage(total: i64, amount: i32) -> i32 {
    if amount <= 0 {
        return 0;
    }
    (total.max(0).saturating_mul(54) / i64::from(amount)).min(54) as i32
}

/// The decision `SuperClass_AI_UseWeeds` (hook `0x6CBD2C`) makes on one visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WeedChargeStep {
    /// The Super is (or just became) ready.
    pub ready: bool,
    /// This visit consumed `UseWeeds.Amount` from the House store.
    pub consumed: bool,
    /// Frames the readiness timer should hold this visit.
    pub timer_left: i32,
}

/// Phobos `SuperClass_AI_UseWeeds`: enough weeds consume one charge and are
/// ready; otherwise the timer only stages the building's animation at 15
/// frames once the store reaches `ReadinessAnimationPercentage`, or 915 frames
/// (past the 60-second animation threshold) below it.
pub(crate) fn weed_charge_step(
    total: i64,
    amount: i32,
    readiness_percentage: f64,
    already_ready: bool,
) -> WeedChargeStep {
    if already_ready {
        return WeedChargeStep {
            ready: true,
            consumed: false,
            timer_left: 0,
        };
    }
    if amount > 0 && total >= i64::from(amount) {
        return WeedChargeStep {
            ready: true,
            consumed: true,
            timer_left: 0,
        };
    }
    let threshold = readiness_percentage * f64::from(amount.max(0));
    WeedChargeStep {
        ready: false,
        consumed: false,
        timer_left: if amount > 0 && total as f64 >= threshold {
            15
        } else {
            915
        },
    }
}

/// House4F8E28..4F8E84: each existing stock Super's AI6CBCA0, in type
/// registry order, after this House's power/teams/EVA and before its defeat.
/// Hold/revoke50AF10 and grant50B1D0 have their own reached caller phases.
pub(crate) fn tick_house_superweapon_instances(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    effects: &mut FrameEffects<'_>,
) {
    let current_frame = sim.session.binary_frame();
    if rules.phobos() {
        // A suspended entry is released when its firing structure dies or no
        // longer carries the firing state (upstream `Update` drops entries
        // whose suspender is gone).
        let stale: Vec<i32> = sim.houses.get(&owner).map_or_else(Vec::new, |house| {
            house
                .phobos_suspended_empulse_entries()
                .iter()
                .filter_map(|entry| {
                    let suspender = entry.suspender;
                    let live = house.base_projection().buildings().iter().any(|&id| {
                        sim.substrate.entities.get(id).is_some_and(|entity| {
                            entity
                                .mission_leaf
                                .as_building()
                                .is_some_and(|leaf| leaf.firing_super_weapon() == suspender)
                        })
                    });
                    (!live).then_some(suspender)
                })
                .collect()
        });
        for suspender in stale {
            phobos_launch::restore_emp_suspended(
                &mut sim.houses,
                &mut sim.super_weapons,
                &sim.interner,
                rules,
                owner,
                suspender,
            );
        }
    }
    let ares = rules.ares_form();
    let human = ares
        && sim
            .houses
            .get(&owner)
            .is_some_and(|house| house.is_controlled_by_human(sim.session.rule_policy()));
    for name in &rules.super_weapon_order {
        let Some(type_id) = house_super(&sim.interner, &sim.super_weapons, owner, name) else {
            continue;
        };
        // An exact-name hit in the rules' map for the order's own name.
        let sw = rules.super_weapon(name);
        // Phobos `SuperClass_AI_UseWeeds` (hook 0x6CBD2C): a weed-charged
        // Super never follows its recharge timer. Each AI visit starts the
        // timer at 0 when the owner holds enough weeds (consuming them once),
        // or at 15 / 915 frames only so the building's readiness animation
        // changes; readiness itself comes from the store.
        if let Some(sw) = sw
            && sw.use_weeds
        {
            let amount = sw
                .use_weeds_amount
                .unwrap_or(rules.general.weed_capacity)
                .max(0);
            let (ready, consumed) = {
                let Some(house) = sim.houses.get_mut(&owner) else {
                    continue;
                };
                let total = house.economy().weed_storage_total();
                let Some(instance) = sim.super_weapons.instance_mut(&owner, &type_id) else {
                    continue;
                };
                let step = weed_charge_step(
                    total,
                    amount,
                    sw.use_weeds_readiness_animation_percentage,
                    instance.is_ready,
                );
                if step.consumed {
                    house.economy_mut().take_weed(amount);
                }
                instance.is_ready = step.ready;
                instance.charge_start_tick = current_frame as i32;
                instance.charge_duration = 0;
                instance
                    .store_charge_timer(CdTimer::started(current_frame as i32, step.timer_left));
                if step.ready && step.consumed {
                    instance.mark_ready(current_frame);
                }
                (step.ready, step.consumed)
            };
            if consumed {
                sim.sound_events.emit(SimSoundEvent::SuperWeaponReady {
                    owner,
                    sw_type: type_id,
                });
            }
            if ready {
                // Native returns through the charged exit; the ordinary
                // ReadyFrame/EVA tail below is not reached for a weed Super.
                continue;
            }
            continue;
        }
        let (fade, ready, drain_ended) = {
            let instance = sim
                .super_weapons
                .instance_mut(&owner, &type_id)
                .expect("selected retained Super");
            // The fade head precedes the granted/held/readiness gates.
            let fade = instance.step_fade();
            instance.step_building_charges();
            let charge_drain = sw.is_some_and(|sw| sw.use_charge_drain);
            let running = instance.is_active
                && (!instance.is_ready || charge_drain)
                && !instance.is_suspended
                && instance.charge_start_tick != -1;
            let expired = running && instance.charge_timer().expired(current_frame as i32);
            // Ares SuperClass_Update_DrainMoney100358A0 (hook 6CBD6B), on a
            // running draining timer: every Money.DrainDelay frames left it
            // transacts Money.DrainAmount; an unaffordable one ends the drain
            // as the timer's expiry would (6CBD73).
            let expired = expired
                || (ares
                    && running
                    && !expired
                    && charge_drain
                    && instance.charge_drain_state == 2
                    && sw.is_some_and(|sw| {
                        let remaining = instance.charge_remaining(current_frame as i32);
                        !drain_money(
                            &mut sim.houses,
                            &mut sim.sound_events,
                            rules,
                            owner,
                            type_id,
                            sw,
                            remaining,
                            human,
                        )
                    }));
            // AI6CBD7E..6CBDBD returns before ordinary ReadyFrame/EVA.
            // Drain expiry does not clear rawReady; the next recharge must
            // therefore remain visitable while that flag is already true.
            let ready = expired && !charge_drain;
            let drain_ended = expired && charge_drain && instance.charge_drain_state == 2;
            if expired && charge_drain && !drain_ended {
                instance.charge_drain_state = 1;
                instance.is_ready = true;
            }
            if ready {
                instance.mark_ready(current_frame);
            }
            (fade, ready, drain_ended)
        };
        if drain_ended && let Some(sw) = sw {
            // Ares Progress_Charged at 0x1003573F deactivates the draining type
            // before returning to 0x006CBD86. A House Tag may change this
            // instance's recharge override before the native reload at 0x006CBD8D.
            if ares {
                deactivate_ares_handler(
                    &mut sim.substrate.call_follow_ups,
                    &mut sim.power_states,
                    rules,
                    owner,
                    type_id,
                    sw,
                    true,
                );
                sim.apply_call_follow_ups(rules, effects);
            }
            if let Some(instance) = sim.super_weapons.instance_mut(&owner, &type_id) {
                instance.charge_drain_state = 0;
                instance.store_charge_timer(CdTimer::started(
                    current_frame as i32,
                    instance.recharge_time(sw),
                ));
            }
        }
        if let Some([x, y, z]) = fade
            && let Some(sound_id) = sw.and_then(|sw| sw.special_sound.as_deref())
        {
            let (rx, ry, sub_x, sub_y, _) =
                crate::sim::anim_class::AnimWorldCoord { x, y, z }.to_cell_sub_z();
            sim.sound_events.emit(SimSoundEvent::VocAt {
                sound_id: rules.sound_name(sound_id),
                audible_to: None,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons: z,
            });
        }
        if ready {
            sim.sound_events.emit(SimSoundEvent::SuperWeaponReady {
                owner,
                sw_type: type_id,
            });
        }
    }
}

/// SuperClass_Update_DrainMoney100358A0's body for one running draining
/// Super with `remaining` frames left: false when the House could not pay,
/// which ends the drain. A ControlledByHuman House announces the refusal on
/// every client. No RNG, timer or detach call.
fn drain_money(
    houses: &mut Houses,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &SuperWeaponType,
    remaining: i32,
    human: bool,
) -> bool {
    let Some((amount, delay)) = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.charge().money_drain())
    else {
        return true;
    };
    if remaining <= 0 || amount == 0 || delay <= 0 || remaining % delay != 0 {
        return true;
    }
    if !money::can_transact(houses, owner, amount) {
        if human {
            sound_events.emit(SimSoundEvent::AresSuperWeaponDrainRefused { owner, sw_type });
        }
        return false;
    }
    crate::sim::credit_income::transact_money(houses, owner, amount);
    true
}

/// SWTypeExt::Deactivate100325D0: the new type's Deactivate (Battery's
/// 1006EC40 and the Firestorm's 100715F0 have bodies among the ported
/// types), then trigger event 76 (superweapon deactivated, source the Super)
/// on the owner's House Tags. A stock type without a handler returns before
/// both. Leaves any FirestormState and Tag(76) notes in order for the caller
/// to drain. Drain expiry passes `true` for `is_player`, loss and hold pass
/// `false`, and a manual toggle passes ClickFire's value.
pub(super) fn deactivate_ares_handler(
    call_follow_ups: &mut CallFollowUps,
    power_states: &mut PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    typ: InternedId,
    sw: &SuperWeaponType,
    is_player: bool,
) {
    if !sw.kind.has_ares_handler() {
        return;
    }
    match sw.kind {
        crate::rules::superweapon_type::SuperWeaponKind::Battery => {
            battery::deactivate(power_states, rules, owner, sw);
        }
        crate::rules::superweapon_type::SuperWeaponKind::Firestorm => {
            firewall::deactivate(call_follow_ups, owner, is_player);
        }
        _ => {}
    }
    raise_ares_super_event(
        call_follow_ups,
        owner,
        76,
        crate::sim::trigger_runtime::AresEventSource::Super(typ),
    );
}

/// SWTypeExt::Activate10032020 after its Launch10032ED0 accepted the Super:
/// trigger event 77 (fired near a waypoint, source the Super and its target
/// Cell), then 75 (activated, source the Super), each on every House Tag of
/// the owner. They end Activate: left for the caller, which raises them
/// when its call returns.
pub(super) fn raise_ares_activation_events(
    call_follow_ups: &mut CallFollowUps,
    owner: InternedId,
    typ: InternedId,
    (rx, ry): (u16, u16),
) {
    use crate::sim::trigger_runtime::AresEventSource;
    let launch = AresEventSource::Launch {
        sw_type: typ,
        cell: (rx as i16, ry as i16),
    };
    raise_ares_super_event(call_follow_ups, owner, 77, launch);
    let activated = AresEventSource::Super(typ);
    raise_ares_super_event(call_follow_ups, owner, 75, activated);
}

/// `HouseClass::HouseClass` builds the House's whole Supers vector, one
/// Super per `[SuperWeaponTypes]` entry in that order
/// (`0x004F620E..0x004F6290`), for every House in every game mode; the grant
/// and hold passes only walk that list ([`house_super`]). Only the
/// admitted campaign prefix has a measured native-ID cursor, so only it binds
/// each Super's ID (`bind_native_ids`).
pub(crate) fn construct_house_supers(
    interner: &mut StringInterner,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    bind_native_ids: bool,
) {
    let frame = binary_frame as i32;
    let mut supers = std::collections::BTreeMap::new();
    for name in &rules.super_weapon_order {
        let type_id = interner.intern(name);
        let mut instance = SuperWeaponInstance::new(type_id, owner, frame);
        if bind_native_ids {
            let super_id = next_native_load_id(native_unique_ids_slot)
                .expect("admitted campaign native-ID cursor");
            instance.bind_native_identity(super_id);
        }
        assert!(
            supers.insert(type_id, instance).is_none(),
            "distinct Super type registry"
        );
    }
    super_weapons.install_house(owner, supers);
}

/// Supers are constructed by the scenario House owner before map objects.
/// Storage-key order is not the original SuperWeaponTypes registry order.
/// Ares BuildingClass_ReceiveDamage_FSW (`10014A90`): `owner`'s first
/// `Type=Firestorm` Super (HouseClass::FindSuperWeapon, in
/// `[SuperWeaponTypes]` order) has `amount` frames taken off its charge
/// timer, which restarts now ([`SuperWeaponInstance::shorten_for_firestorm_hit`]).
pub(crate) fn shorten_ares_firestorm_drain(
    interner: &StringInterner,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    amount: i32,
) {
    let Some(type_id) = rules.super_weapon_order.iter().find_map(|name| {
        let id = house_super(interner, &*super_weapons, owner, name)?;
        rules
            .super_weapon(name)
            .is_some_and(|sw| sw.kind == crate::rules::superweapon_type::SuperWeaponKind::Firestorm)
            .then_some(id)
    }) else {
        return;
    };
    let frame = binary_frame as i32;
    if let Some(instance) = super_weapons.instance_mut(&owner, &type_id) {
        instance.shorten_for_firestorm_hit(frame, amount);
    }
}

/// `owner`'s Super of the `[SuperWeaponTypes]` entry `name`, if it holds one.
/// The House walks walk `rules.super_weapon_order` and ask this per entry:
/// a House's set never changes after [`construct_house_supers`], and an
/// interned name keeps its id, so asking as the walk goes answers as a copy
/// of the order taken before it would, without building one per House per
/// tick. Each entry is one probe of the name, uppercased on the stack, with
/// no allocation: the rules hold the order as names and the ids are the
/// interner's, which gives a name its id only when it is first interned.
fn house_super(
    interner: &StringInterner,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    owner: InternedId,
    name: &str,
) -> Option<InternedId> {
    let id = interner.get(name)?;
    super_weapons.get(&owner)?.contains_key(&id).then_some(id)
}

/// Tick already-active global superweapon effects in their native pre-object
/// scheduler slot: `LightningStorm::Process @ 0x0053A6C0` steps the nuke's
/// screen flash, then runs the Psychic Dominator's Process (`0x0053A742`)
/// then ChronoScreenEffect (`0x0053A747`), and the storm's own work.
/// Returns whether a bridge changed.
pub(crate) fn tick_active_superweapon_effects(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let frame = sim.session.binary_frame() as i32;
    if sim.session.lighting_mut().step_nuke_flash(frame) {
        // `0x0053A705`; the screen redraw (`0x0053A711`) is presentation.
        update_lighting(
            &mut sim.session,
            &mut sim.lighting_sources,
            &sim.lightning_storm,
            &sim.psychic_dominator,
        );
    }
    psychic_dominator::process(sim, rules, overlay_registry, frame_effects);
    let chrono = step_chrono_screen(
        &mut sim.session,
        &mut sim.lighting_sources,
        &sim.lightning_storm,
        &sim.psychic_dominator,
    );
    sim.publish_trigger_effects(chrono);
    lightning_storm::process(sim, rules, overlay_registry, frame_effects);
    if rules.ares_form() {
        unit_delivery::tick(sim, rules, overlay_registry, frame_effects);
        chronosphere::ares_tick_chrono_warps(sim, rules, overlay_registry, frame_effects);
    }
}

/// The owner's buildings the grant and hold passes scan: on the map, out
/// of limbo and not dying (`0x0050B22E..0x0050B240`,
/// `0x0050AFB0..0x0050AFC6`). Native walks `BuildingClass::Array` for the
/// owner's; the house's own list (House+0x68), which Unlimbo and
/// ChangeOwner append to and the building's expiry clears, holds the same
/// buildings. The passes' answers do not depend on the order.
fn owned_live_buildings<'w>(
    entities: &'w EntityStore,
    houses: &'w Houses,
    owner: InternedId,
) -> impl Iterator<Item = &'w crate::sim::game_entity::GameEntity> {
    houses
        .get(&owner)
        .into_iter()
        .flat_map(|house| house.base_projection().buildings())
        .filter_map(|&id| entities.get_with_status(id))
        .filter(move |&(building, status)| {
            building.category().is_structure()
                && !status.is_dying()
                && !status.in_limbo()
                && building.owner() == owner
        })
        .map(|(building, _)| building)
}

/// `BuildingClass::FirstActiveSWIdx @ 0x00457630`: the building's first
/// `SuperWeapon=` slot is active when its type names a superweapon whose
/// `AuxBuilding=` the owner has present.
pub(crate) fn building_first_active_sw_idx(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    object: &crate::rules::object_type::ObjectType,
) -> Option<usize> {
    let name = object.super_weapon.as_deref()?;
    let sw = rules.super_weapon(name)?;
    let present = |id: &str| owned_building_present(interner, houses, rules, owner, id);
    aux_building_present(sw, present).then_some(0)
}

/// Whether `owner` meets `sw`'s `AuxBuilding=` (`+0xC8`, which
/// `BuildingTypeClass::FindOrAllocate @ 0x004653C0` resolves): `sw` names
/// none, or the house has a building of that type on the map
/// (`HouseClass+0x5550`). The provider test (`0x00457630`) and the
/// detection EVA (`0x004468FA..0x00446935`) read it. Retail names none.
fn aux_building_present(sw: &SuperWeaponType, present: impl Fn(&str) -> bool) -> bool {
    sw.aux_building.as_deref().is_none_or(present)
}

fn owned_building_present(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    id: &str,
) -> bool {
    use crate::map::entities::EntityCategory;
    use crate::rules::object_type::ObjectCategory;
    rules
        .object_in_category(ObjectCategory::Building, id)
        .and_then(|building| interner.get(&building.id))
        .zip(houses.get(&owner))
        .is_some_and(|(building, house)| {
            house
                .tracking()
                .active_count(EntityCategory::Structure, building)
                .saturating_add(house.phobos_limbo_building_count(building))
                > 0
        })
}

/// Shared grant/hold, detection, command and building-Anim availability owner.
/// Phobos `SWTypeExt::IsAvailable` opens with the owner's TechLevel against
/// `SW.TechLevel`; Ares100329E0 then tests retained shot count, mode-aware
/// controller, native Aux, actual Country mask and extension Aux/Neg lists,
/// and Phobos closes with `SW.AuxTechnos`/`SW.NegTechnos`. Presence is owned,
/// present or limboed, not power. A game Ares doesn't play in keeps the stock
/// Aux-only gate in its place.
pub fn super_weapon_available(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
) -> bool {
    available_with_capture(
        entities,
        interner,
        session,
        houses,
        super_weapons,
        rules,
        owner,
        name,
        None,
    )
}

/// Predict a tech site's benefit using the same eligibility rules as a grant.
/// Include the site itself when evaluating required and forbidden buildings.
pub fn capture_grants_power(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    site: &crate::rules::object_type::ObjectType,
    accepts: impl Fn(&str) -> bool,
) -> bool {
    type_super_weapons(site).any(|name| {
        accepts(name)
            && rules.super_weapon(name).is_some_and(|power| {
                sim.session.game_options().super_weapons || !power.disableable_from_shell
            })
            && available_with_capture(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                &sim.super_weapons,
                rules,
                owner,
                name,
                Some(&site.id),
            )
    })
}

fn available_with_capture(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
    incoming: Option<&str>,
) -> bool {
    let phobos = rules.phobos();
    if phobos && !phobos_tech_level_allows(houses, rules, owner, name) {
        return false;
    }
    if phobos && !phobos_controller_allows(houses, session, rules, owner, name) {
        return false;
    }
    if phobos
        && let Some(metadata) = rules.phobos_super_weapon_metadata(name)
        && metadata.shots >= 0
    {
        let count = interner
            .get(name)
            .zip(houses.get(&owner))
            .map_or(0, |(id, house)| house.phobos_shot_count(id));
        if count >= metadata.shots {
            return false;
        }
    }

    let present = |id: &str| {
        incoming.is_some_and(|site| site.eq_ignore_ascii_case(id))
            || owned_building_present(interner, houses, rules, owner, id)
    };
    let allowed = if rules.ares_form() {
        let Some(metadata) = rules.super_weapon_metadata(name) else {
            return false;
        };
        let policy = metadata.availability();
        let count = interner
            .get(name)
            .and_then(|id| super_weapons.get(&owner)?.get(&id))
            .map_or(0, |instance| instance.ares_launch_count);
        if !policy.allows_shots(count) {
            return false;
        }
        let Some(house) = houses.get(&owner) else {
            return false;
        };
        if !policy.allows_controller(house.is_controlled_by_human(session.rule_policy())) {
            return false;
        }
        if metadata.native_auxiliary().is_some_and(|aux| !present(aux)) {
            return false;
        }
        let country = house
            .country()
            .map(|id| interner.resolve(id))
            .and_then(|id| rules.country_index(id))
            .map_or(0, |index| i32::from(index.0));
        policy.allows_country(country)
            && metadata
                .building_requirements()
                .is_none_or(|requirements| requirements.allows(present))
    } else {
        rules
            .super_weapon(name)
            .is_some_and(|sw| aux_building_present(sw, present))
    };

    let allowed = allowed && phobos_technos_allow(entities, interner, houses, rules, owner, name);

    allowed
}

/// `SW.TechLevel`: the owner's current TechLevel must reach the weapon's. The
/// value is a plain minimum (`-1` is not special); `pHouse->TechLevel <
/// SW_TechLevel` is the native test.
fn phobos_tech_level_allows(
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
) -> bool {
    let Some(metadata) = rules.phobos_super_weapon_metadata(name) else {
        return true;
    };
    houses
        .get(&owner)
        .is_some_and(|house| metadata.availability.allows_tech_level(house.tech_level()))
}

/// `SW.AllowPlayer`/`SW.AllowAI`: Phobos reads them as its own controller
/// gates when Ares does not read the type.
fn phobos_controller_allows(
    houses: &Houses,
    session: &ScenarioSession,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
) -> bool {
    let Some(metadata) = rules.phobos_super_weapon_metadata(name) else {
        return true;
    };
    houses.get(&owner).is_some_and(|house| {
        metadata
            .availability
            .allows_controller(house.is_controlled_by_human(session.rule_policy()))
    })
}

/// `SW.AuxTechnos`/`SW.NegTechnos`: owned technos that are present or in
/// limbo (`HouseExt::CountOwnedPresentAndLimboed`), across every techno
/// category.
fn phobos_technos_allow(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
) -> bool {
    if !rules.phobos() {
        return true;
    }
    let Some(metadata) = rules.phobos_super_weapon_metadata(name) else {
        return true;
    };
    metadata
        .availability
        .allows_technos(|id| owned_techno_present(entities, interner, houses, rules, owner, id))
}

/// Whether `owner` owns a `id` techno that is present on the map or in limbo.
/// Read HouseTracking's active plus Phobos limbo counters. Add_Tracking's
/// owned count also includes unfinished factory products and omits present
/// Insignificant types, so it cannot supply this predicate.
fn owned_techno_present(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    id: &str,
) -> bool {
    use crate::map::entities::EntityCategory;
    use crate::rules::object_type::ObjectCategory;

    [
        (ObjectCategory::Infantry, EntityCategory::Infantry),
        (ObjectCategory::Vehicle, EntityCategory::Unit),
        (ObjectCategory::Aircraft, EntityCategory::Aircraft),
        (ObjectCategory::Building, EntityCategory::Structure),
    ]
    .into_iter()
    .any(|(object_category, entity_category)| {
        let Some(object) = rules.object_in_category(object_category, id) else {
            return false;
        };
        // SWTypeExt::IsAvailable uses GetUpgradesAmount for upgrades; the
        // temporary Building's counters cease to represent the installed type.
        if object_category == ObjectCategory::Building
            && let Some(count) =
                count_owned_building_upgrades(entities, interner, houses, owner, object, rules)
        {
            return count > 0;
        }
        interner
            .get(&object.id)
            .zip(houses.get(&owner))
            .is_some_and(|(type_id, house)| {
                house
                    .tracking()
                    .count_owned_present_and_limboed(entity_category, type_id)
                    > 0
            })
    })
}

/// Base type first, then installed upgrades in slot order when the caller
/// includes them (Ares HasSuperWeapon 10011E60, GetSuperWeaponStatuses
/// 10039032..10039085). Each type uses its primary, secondary and extra Supers.
fn building_super_weapon_definitions<'r>(
    interner: &'r StringInterner,
    rules: &'r RuleSet,
    building: &'r crate::sim::game_entity::GameEntity,
    with_upgrades: bool,
) -> impl Iterator<Item = &'r str> {
    use crate::rules::object_type::ObjectCategory;
    let upgrades: &[Option<InternedId>] = if with_upgrades {
        building.building_upgrades().types()
    } else {
        &[]
    };
    interner
        .object_type(building.type_ref(), rules)
        .into_iter()
        .chain(upgrades.iter().flatten().filter_map(move |&id| {
            interner.object_type_in_category(id, ObjectCategory::Building, rules)
        }))
        .flat_map(type_super_weapons)
}

/// Supers available to the building's owner. Ares includes its upgrades in
/// the House grant/hold pass (100390DE checks availability for each type).
/// The destructor checks only the base type (Ares hook 43BE50, 10034980).
/// RESIDUAL: stock grant/hold also counts upgrade Supers without testing
/// AuxBuilding (50B242..50B267, 50AFF2..50B02A). Retail has no upgrades.
pub(crate) fn provided_supers<'r>(
    entities: &'r EntityStore,
    interner: &'r StringInterner,
    session: &'r ScenarioSession,
    houses: &'r Houses,
    super_weapons: &'r crate::sim::superweapon::SuperWeapons,
    rules: &'r RuleSet,
    building: &'r crate::sim::game_entity::GameEntity,
    with_upgrades: bool,
) -> impl Iterator<Item = &'r str> {
    let owner = building.owner();
    building_super_weapon_definitions(interner, rules, building, with_upgrades).filter(
        move |name| {
            super_weapon_available(
                entities,
                interner,
                session,
                houses,
                super_weapons,
                rules,
                owner,
                name,
            )
        },
    )
}

/// One countdown line a building draws above itself (VERA's Super Weapon
/// Building Timers, on while its hotkey switch is): the Super it provides and
/// the frames left on that Super's charge, in the BuildingType's own order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuperChargeLine {
    /// The `SuperWeaponTypes` entry's interned name, which the line's label
    /// resolves to its `UIName=` text.
    pub super_id: InternedId,
    /// Frames left before the House can fire it.
    pub left: i32,
    /// This Super is charged per building (`SuperWeaponPerBuilding=` with
    /// VERA's Superweapon Limit), so this building's line is its own shot and
    /// not the House's one shared charge. A radar or a battle lab provides a
    /// shared one, as its animations show.
    pub own: bool,
}

/// Every countdown line `building_id` draws: one per Super its type provides
/// that its House is charging, `SuperWeapon=`, `SuperWeapon2=` and Ares'
/// `SuperWeapons=` in that order. A building without one, or a Super the
/// House was never granted, contributes nothing. A Super that is momentarily
/// not granted keeps its timer, so a line never blinks out while the House's
/// grants are recomputed.
///
/// A House the local player is not allied with draws only the Supers its
/// timer list draws anyway (`timer_place`, granted when `SW.ShowTimer=` is
/// on): a radar's paratroopers or a battle lab's Force Shield on an enemy
/// base is a capability the right-hand list never reads out, and a line above
/// the building would leak it. The player's own and its allies' providers
/// draw everything, and a view with no local House (an observer) reads all.
///
/// Unlike [`provided_supers`] this asks no availability question: the label
/// reports the timers the House holds, and `aux_building_present`'s search
/// would cost a scan per building.
pub fn building_super_charges(
    sim: &Simulation,
    rules: &RuleSet,
    building_id: u64,
) -> Vec<SuperChargeLine> {
    let Some(building) = sim.substrate.entities.get(building_id) else {
        return Vec::new();
    };
    let Some(object) = sim.object_type(building.type_ref(), rules) else {
        return Vec::new();
    };
    let mut supers = type_super_weapons(object).peekable();
    if supers.peek().is_none() {
        return Vec::new();
    }
    let Some(held) = sim.super_weapons.get(&building.owner()) else {
        return Vec::new();
    };
    let frame = sim.session.binary_frame() as i32;
    let draws_all = sim.session.current_house().is_none_or(|house| {
        sim.house_alliances()
            .is_allied(&sim.interner, house, building.owner())
    });
    supers
        .filter_map(|name| {
            let id = sim.interner.get(name)?;
            let instance = held.get(&id)?;
            // `SuperClass::Deactivate` keeps the timer, so an ungranted
            // instance that had one still has a countdown to draw; one that
            // was never granted has a zero duration.
            if !instance.is_active() && instance.charge_duration() <= 0 {
                return None;
            }
            if !draws_all && instance.timer_place.is_none() {
                return None;
            }
            // A building with a charge of its own has one in the instance's
            // per-building list (or holds the native timer); otherwise the
            // line reports the House's one shared charge.
            let own = instance.building_charge_remaining(building_id, frame);
            Some(SuperChargeLine {
                super_id: id,
                left: own.unwrap_or_else(|| instance.charge_remaining(frame)),
                own: own.is_some(),
            })
        })
        .collect()
}

/// A BuildingType's Super definitions: `SuperWeapon=`, `SuperWeapon2=` and
/// `SuperWeapons=` (`BuildingTypeExt::ExtData::GetSuperWeapons @ 1000D700`),
/// in that order, unfiltered. Ares fills the list when it plays; Phobos also
/// reads it without Ares, so a Phobos game without Ares can carry additional
/// superweapon references here.
pub(crate) fn type_super_weapons(
    object: &crate::rules::object_type::ObjectType,
) -> impl Iterator<Item = &str> {
    let primary = [
        object.super_weapon.as_deref(),
        object.super_weapon2.as_deref(),
    ]
    .into_iter()
    .flatten();
    primary.chain(object.additional_super_weapons().iter().map(String::as_str))
}

/// Ares BuildingExt::HasSuperWeapon (10011E60) with upgrades, as called by
/// PickTarget (100389FC) and IsLaunchSite (1006DA11). A matching definition
/// still needs to be available to this building's owner (10011F12).
fn building_has_super_weapon(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    building: &crate::sim::game_entity::GameEntity,
    sw_id: &str,
) -> bool {
    building_super_weapon_definitions(interner, rules, building, true)
        .any(|name| name.eq_ignore_ascii_case(sw_id))
        && super_weapon_available(
            entities,
            interner,
            session,
            houses,
            super_weapons,
            rules,
            building.owner(),
            sw_id,
        )
}

/// BuildingTypeExt::GetSuperWeapon1000D610: primary, secondary and additional
/// definitions, first available instance; no granted/charge admission and no
/// second Super store. The House constructor owns every retained instance.
pub(crate) fn first_available_building_super<'a>(
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    session: &'a ScenarioSession,
    houses: &'a Houses,
    super_weapons: &'a crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    building: &crate::sim::game_entity::GameEntity,
) -> Option<&'a SuperWeaponInstance> {
    let name = provided_supers(
        entities,
        interner,
        session,
        houses,
        super_weapons,
        rules,
        building,
        false,
    )
    .next()?;
    let id = interner.get(name)?;
    super_weapons.get(&building.owner())?.get(&id)
}

/// The Super whose type's SWTypeExt the common Launch (10032ED0) reads for
/// `typ`: a PostClick handler's (10032F2B..10032F45) is the owner's Super at
/// HouseExt SWLastIndex when that index is above 0 (3.0's test; index 0 never
/// qualifies), any other type's its own.
pub(super) fn ares_launch_data_type(
    interner: &StringInterner,
    houses: &Houses,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    typ: InternedId,
) -> InternedId {
    use crate::rules::superweapon_type::AresSuperWeaponFlags as F;
    let post_click = rules
        .super_weapon(interner.resolve(typ))
        .is_some_and(|sw| sw.kind.ares_flags().has(F::POST_CLICK));
    if !post_click {
        return typ;
    }
    let last = houses.get(&owner).map(|house| house.ares_last_super());
    last.filter(|&index| index > 0)
        .and_then(|index| rules.super_weapon_order.get(index as usize))
        .and_then(|name| interner.get(name))
        .filter(|data| {
            super_weapons
                .get(&owner)
                .is_some_and(|weapons| weapons.contains_key(data))
        })
        .unwrap_or(typ)
}

/// Fire_SW's PostClick source when Ares plays (hook 4FAE72, 10034C90): the
/// owner's Super at HouseExt SWLastIndex, which only a negative index
/// leaves unset; the type's PreDependent is not read. Paired only for a
/// handler's PostClick type; the unported stock redirects keep PreDependent.
pub(super) fn ares_post_click_source<'r>(
    houses: &Houses,
    rules: &'r RuleSet,
    owner: InternedId,
) -> Option<(&'r str, &'r SuperWeaponType)> {
    let index = houses.get(&owner)?.ares_last_super();
    let name = rules.super_weapon_order.get(usize::try_from(index).ok()?)?;
    Some((name.as_str(), rules.super_weapon(name)?))
}

/// Accepted Ares handler -> HouseExt100226D0, then the common Launch's
/// bookkeeping up to its EVA (10032ED0). Do not call this for merely
/// selected, refused or unsupported stock-redirected Activate paths.
fn finish_ares_launch(
    interner: &StringInterner,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    typ: InternedId,
    cell: (u16, u16),
) {
    use crate::rules::superweapon_type::AresSuperWeaponFlags as F;
    let frame = binary_frame as i32;
    let flags = rules
        .super_weapon(interner.resolve(typ))
        .map_or(F::NONE, |sw| sw.kind.ares_flags());
    // 100226D0 counts the fired Super's shot before the PostClick switch.
    if let Some(instance) = super_weapons.instance_mut(&owner, &typ) {
        instance.record_ares_launch(frame);
    }
    let data = ares_launch_data_type(interner, &*houses, &*super_weapons, rules, owner, typ);
    let recheck = super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&data))
        .is_some_and(|instance| {
            instance.one_time
                || rules
                    .super_weapon_metadata(interner.resolve(data))
                    .is_some_and(|metadata| {
                        !metadata
                            .availability()
                            .allows_shots(instance.ares_launch_count)
                    })
        });
    // Common Launch10032F54..10032F8F dirties House+1FC when one-time or
    // the successful write reaches its limit; normal provider/hold ownership
    // performs revocation at the reached House tail.
    if recheck && let Some(house) = houses.get_mut(&owner) {
        house.request_tech_recheck();
    }
    // 10032F91..10032FBB: neither a PostClick type nor an SW.AutoFire one
    // becomes the House's last Super (the type index of the data Super).
    let auto_fire = rules
        .super_weapon_target_policy(interner.resolve(data))
        .is_some_and(|policy| policy.auto_fire());
    if !flags.has(F::POST_CLICK)
        && !auto_fire
        && let Some(index) = rules.super_weapon_index(interner.resolve(data))
        && let Some(house) = houses.get_mut(&owner)
    {
        house.remember_ares_last_super(index as i32);
    }
    // Common Launch10032F15 records success before its activation EVA.
    // Emit once here, after Activate has finished all immediate payloads.
    let [x, y, z] = deck_coords(terrain, cell);
    sounds.emit(super_weapons.launched_event(
        owner,
        typ,
        crate::sim::components::DriveCoord { x, y, z }.into(),
    ));
    // 10032FC3: the data type's EVA_Activated unless the Flags hold NoEVA.
    if !flags.has(F::NO_EVA) {
        sounds.emit(SimSoundEvent::AresSuperWeaponActivatedEva { sw_type: data });
    }
}

/// One House pass's provider facts (`provider_supers`).
#[derive(Default)]
struct SuperProviders {
    /// A live provider building (stock found flag; Ares Available).
    provided: std::collections::BTreeSet<InternedId>,
    /// A provider that powers it, before the low-power pass: stock reads its
    /// online byte `+0x660` (`0x0050B020`); Ares GetSuperWeaponStatuses
    /// `10038F10` (PowerSourced) also wants it not under EMP (vt+0x37C) and
    /// operated (`10062F50`).
    online: std::collections::BTreeSet<InternedId>,
    /// Ares Charging, which only the Ares hold pass reads: such a provider
    /// that is not warped out (vt+0x1D4) and whose current and queued
    /// missions are neither Construction nor Selling.
    charging: std::collections::BTreeSet<InternedId>,
}

/// Shared provider facts for one reached House pass. Source authority is the
/// retained House building list and the existing457630/457690 provider readers.
fn provider_supers(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
) -> SuperProviders {
    let mut providers = SuperProviders::default();
    // Ares GetSuperWeaponStatuses10038F10: the observer House has none; an
    // available `SW.AlwaysGranted` type is Available, PowerSourced and
    // Charging without a provider (the low-power pass still holds a powered
    // one, as the shared hold decision does). Ares reads the client's own
    // Observer pointer; VERA's observer list comes from every start slot, so
    // all peers skip the same Houses.
    let ares = rules.ares_form();
    if ares {
        if session.is_observer_house(owner) {
            return providers;
        }
        for name in &rules.super_weapon_order {
            if rules
                .super_weapon_metadata(name)
                .is_some_and(|metadata| metadata.availability().always_granted())
                && super_weapon_available(
                    entities,
                    interner,
                    session,
                    houses,
                    super_weapons,
                    rules,
                    owner,
                    name,
                )
                && let Some(id) = interner.get(name)
            {
                providers.provided.insert(id);
                providers.online.insert(id);
                providers.charging.insert(id);
            }
        }
    }
    for building in owned_live_buildings(entities, houses, owner) {
        // 10038F10 asks the building's power once: HasPower, not under EMP
        // and NoOperatorRequired or operated (10062F50). The stock pass
        // reads the online byte alone and has no Charging status.
        let powered = building.building_online()
            && (!ares
                || (building.emp_remaining() <= 0
                    && ares_is_operated(entities, interner, building.stable_id(), rules)));
        let charging = ares && powered && !entities.is_warped_out(building.stable_id()) && {
            use crate::sim::mission::MissionType::{Construction, Selling};
            let mission = entities.mission(building.stable_id()).unwrap_or_default();
            ![mission.current().known(), mission.queued().known()]
                .iter()
                .any(|mission| matches!(mission, Some(Construction | Selling)))
        };
        for name in provided_supers(
            entities,
            interner,
            session,
            houses,
            super_weapons,
            rules,
            building,
            ares,
        ) {
            if let Some(id) = interner.get(name) {
                providers.provided.insert(id);
                if powered {
                    providers.online.insert(id);
                }
                if charging {
                    providers.charging.insert(id);
                }
            }
        }
    }
    // Phobos LimboDelivery buildings are in House->Buildings without map
    // objects: they provide the supers of their types, reported online and
    // charging as the provider pass does for live buildings.
    if rules.phobos()
        && let Some(house) = houses.get(&owner)
    {
        for building in house.phobos_limbo_buildings() {
            let Some(name) = interner.try_resolve(building.type_id) else {
                continue;
            };
            let Some(object) =
                rules.object_in_category(crate::rules::object_type::ObjectCategory::Building, name)
            else {
                continue;
            };
            for sw_name in type_super_weapons(object) {
                if let Some(id) = interner.get(sw_name) {
                    providers.provided.insert(id);
                    providers.online.insert(id);
                    providers.charging.insert(id);
                }
            }
        }
    }
    providers
}

/// Building43BE47..43BEF0 rechecks existing grants when one of its actual
/// providers departs. The destructor checks only the base type, not upgrades.
/// The recheck is its last act ([`CallFollowUp::OwnedSupers`]), which its
/// world caller applies right after the call.
pub(crate) fn recheck_owned_supers_on_building_destruction(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    building: u64,
    game_active: bool,
) {
    if !game_active {
        return;
    }
    let Some(owner) = entities.get(building).and_then(|entity| {
        provided_supers(
            entities,
            interner,
            session,
            houses,
            super_weapons,
            rules,
            entity,
            false,
        )
        .next()
        .map(|_| entity.owner())
    }) else {
        return;
    };
    call_follow_ups.push(CallFollowUp::OwnedSupers { owner });
}

/// House50AF10 holds, releases or revokes an owned Super after a power change,
/// a House tech-tree recheck, building destruction or removal of a provider upgrade.
/// Native code reads the shared building providers and retained power totals;
/// it does not grant or construct. Changed hold/loss re-dirties House+1FC.
/// Pending tail of one superweapon in [`OwnedSupersWalk`] after
/// [`deactivate_ares_handler`] pauses for the caller to drain its follow-ups.
struct PendingOwnedSuper {
    type_id: InternedId,
    sw_index: usize,
    suspend_on: Option<bool>,
    frame: u32,
}

/// Cursor for `HouseClass::UpdateOwnedSupers @ 0x0050AF10`
/// ([`begin_owned_supers_walk`], [`step_owned_supers_walk`]).
#[must_use = "drive with step_owned_supers_walk + apply_call_follow_ups"]
pub(crate) struct OwnedSupersWalk {
    owner: InternedId,
    paid_before: Option<PaidSuperWeaponSelection>,
    defeated: bool,
    ares: bool,
    low_power: bool,
    providers: SuperProviders,
    index: usize,
    pending: Option<PendingOwnedSuper>,
}

/// Test composite for [`begin_owned_supers_walk`] + [`step_owned_supers_walk`]
/// (production DRAINs: `CallFollowUp::OwnedSupers`, `recheck_house_tech_tree`,
/// `assess_house_derived_state`).
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn update_owned_supers(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    effects: &mut FrameEffects<'_>,
) {
    let Some(mut walk) = begin_owned_supers_walk(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.power_states,
        &sim.super_weapons,
        rules,
        owner,
    ) else {
        return;
    };
    while step_owned_supers_walk(
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.sound_events,
        &mut sim.houses,
        &mut sim.power_states,
        &mut sim.super_weapons,
        &mut walk,
        rules,
    ) {
        sim.apply_call_follow_ups(rules, effects);
    }
}

/// Begin `HouseClass::UpdateOwnedSupers @ 0x0050AF10` for `owner`.
pub(crate) fn begin_owned_supers_walk(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    power_states: &PowerStates,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<OwnedSupersWalk> {
    let paid_before = super_weapons.paid_selection(owner);
    let house = houses.get(&owner)?;
    let defeated = house.is_defeated();
    let ares = rules.ares_form();
    let low_power = power_states
        .get(&owner)
        .is_some_and(|state| state.low_power());
    let providers = provider_supers(
        entities,
        interner,
        session,
        houses,
        super_weapons,
        rules,
        owner,
    );
    Some(OwnedSupersWalk {
        owner,
        paid_before,
        defeated,
        ares,
        low_power,
        providers,
        index: 0,
        pending: None,
    })
}

/// Advance `walk` through `rules.super_weapon_order`, pausing (`true`) when
/// [`deactivate_ares_handler`] leaves follow-ups that must drain before
/// `ares_drain_hold` and the next Super. Finishes the paid-selection cleanup
/// and `sync_building_charges` and returns `false` when complete.
pub(crate) fn step_owned_supers_walk(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    walk: &mut OwnedSupersWalk,
    rules: &RuleSet,
) -> bool {
    if let Some(pending) = walk.pending.take() {
        if walk.ares
            && let Some(on) = pending.suspend_on
            && let Some(name) = rules.super_weapon_order.get(pending.sw_index)
            && let Some(sw) = rules.super_weapon(name)
            && sw.use_charge_drain
            && let Some(instance) = super_weapons.instance_mut(&walk.owner, &pending.type_id)
        {
            instance.ares_drain_hold(on, sw, rules, pending.frame);
        }
        houses.request_house_tech_tree_recheck(walk.owner);
        sounds.emit(SimSoundEvent::SuperWeaponStatusChanged {
            owner: walk.owner,
            sw_type: pending.type_id,
        });
    }
    while walk.index < rules.super_weapon_order.len() {
        let sw_index = walk.index;
        walk.index += 1;
        let name = &rules.super_weapon_order[sw_index];
        let Some(type_id) = house_super(interner, super_weapons, walk.owner, name) else {
            continue;
        };
        let Some(sw) = rules.super_weapon(name) else {
            continue;
        };
        let allowed = session.game_options().super_weapons || !sw.disableable_from_shell;
        let frame = session.binary_frame();
        let instance = super_weapons
            .instance_mut(&walk.owner, &type_id)
            .expect("selected retained Super");
        let hold = super_hold(
            instance,
            sw,
            walk.defeated,
            allowed,
            walk.providers.provided.contains(&type_id),
            !walk.low_power && walk.providers.online.contains(&type_id),
            walk.providers.charging.contains(&type_id),
            walk.ares,
        );
        let draining = sw.use_charge_drain && instance.charge_drain_state == 2;
        let ending = match hold {
            SuperHold::Unchanged => continue,
            SuperHold::Deactivate => {
                instance.deactivate();
                if rules.fixes_original_bugs()
                    && sw.kind == crate::rules::superweapon_type::SuperWeaponKind::ChronoSphere
                    && sw.pre_click
                {
                    instance.one_time = false;
                    // The cursor has moved to the destination. Paid selections
                    // already release their animation and notify it below.
                    if walk
                        .paid_before
                        .is_none_or(|ticket| ticket.source != type_id)
                    {
                        Simulation::release_super_anim(
                            substrate,
                            super_weapons,
                            walk.owner,
                            type_id,
                        );
                        for sw_type in paired_post_click_destinations(interner, rules, type_id, sw)
                        {
                            sounds.emit(SimSoundEvent::SuperWeaponStatusChanged {
                                owner: walk.owner,
                                sw_type,
                            });
                        }
                    }
                }
                true
            }
            SuperHold::Suspend(on) => {
                if !instance.suspend(on, sw.manual_control, frame) {
                    continue;
                }
                on
            }
        };
        // Lose at 0x10035683 has cleared the grant. SetOnHold at 0x100357E3
        // has paused the timer, but does not write drain state -1 until
        // 0x100357E8, after the synchronous House Tag callback returns.
        if walk.ares && draining && ending {
            deactivate_ares_handler(
                &mut substrate.call_follow_ups,
                power_states,
                rules,
                walk.owner,
                type_id,
                sw,
                false,
            );
            walk.pending = Some(PendingOwnedSuper {
                type_id,
                sw_index,
                suspend_on: match hold {
                    SuperHold::Suspend(on) => Some(on),
                    _ => None,
                },
                frame,
            });
            return true;
        }
        if walk.ares
            && sw.use_charge_drain
            && let SuperHold::Suspend(on) = hold
            && let Some(instance) = super_weapons.instance_mut(&walk.owner, &type_id)
        {
            instance.ares_drain_hold(on, sw, rules, frame);
        }
        houses.request_house_tech_tree_recheck(walk.owner);
        sounds.emit(SimSoundEvent::SuperWeaponStatusChanged {
            owner: walk.owner,
            sw_type: type_id,
        });
    }
    if let Some(selection) = walk.paid_before
        && super_weapons.paid_selection(walk.owner) != Some(selection)
    {
        Simulation::release_super_anim(substrate, super_weapons, walk.owner, selection.source);
        sounds.emit(SimSoundEvent::SuperWeaponStatusChanged {
            owner: walk.owner,
            sw_type: selection.destination,
        });
    }
    sync_building_charges(
        &substrate.entities,
        interner,
        session,
        houses,
        super_weapons,
        rules,
        walk.owner,
    );
    false
}

/// VERA's Superweapon Limit (`SuperWeaponPerBuilding=`,
/// `docs/en/superweapon-limit.md`): each of `owner`'s live buildings of such a
/// type charges its own shot of each Super it provides
/// ([`SuperWeaponInstance::set_building_count`]). The hold and grant passes
/// call it last, once they have decided which Supers stay granted; a held
/// Super keeps its charges, a one-time, `ManualControl=`, `UseChargeDrain=`
/// or `PostClick=` one has none. Without the key every list is empty and
/// nothing changes.
fn sync_building_charges(
    entities: &EntityStore,
    string_interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
) {
    let mut buildings: std::collections::BTreeMap<InternedId, Vec<u64>> = Default::default();
    for building in owned_live_buildings(entities, houses, owner) {
        if !string_interner
            .object_type(building.type_ref(), rules)
            .is_some_and(|object| object.super_weapon_per_building)
        {
            continue;
        }
        for name in provided_supers(
            entities,
            string_interner,
            session,
            houses,
            &*super_weapons,
            rules,
            building,
            false,
        ) {
            if let Some(id) = string_interner.get(name) {
                buildings.entry(id).or_default().push(building.stable_id());
            }
        }
    }
    let interner = string_interner;
    let frame = session.binary_frame();
    for (type_id, instance) in super_weapons.house_instances_mut(&owner) {
        let Some(sw) = rules.super_weapon(interner.resolve(*type_id)) else {
            continue;
        };
        let stacks = instance.is_active
            && !instance.one_time
            && !sw.manual_control
            && !sw.use_charge_drain
            && !sw.post_click;
        let recharge = instance.recharge_time(sw);
        if stacks {
            let ids = buildings.get(type_id).cloned().unwrap_or_default();
            instance.set_building_count(&ids, recharge, frame);
        } else {
            instance.set_building_count(&[], recharge, frame);
        }
    }
}

/// One instance's outcome in [`begin_owned_supers_walk`]'s hold pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SuperHold {
    Unchanged,
    Deactivate,
    /// Suspend (`true`) or resume (`false`) the charge.
    Suspend(bool),
}

/// The hold pass's decision for one retained instance: `allowed` is the shell
/// option, `provided` a live provider building, `powered_online` an online
/// provider while the House is not low on power, `charging` the Ares
/// Charging status (`SuperProviders::charging`).
pub(super) fn super_hold(
    instance: &SuperWeaponInstance,
    sw: &SuperWeaponType,
    defeated: bool,
    allowed: bool,
    provided: bool,
    powered_online: bool,
    charging: bool,
    ares: bool,
) -> SuperHold {
    if !instance.is_active {
        SuperHold::Unchanged
    } else if !defeated && (!instance.can_lose || instance.one_time) {
        //50AF5B..50AF78 bypasses shell/provider/power checks, but a
        //defeated House still reaches the ordinary Deactivate owner.
        SuperHold::Unchanged
    } else if defeated || !allowed || !provided {
        SuperHold::Deactivate
    } else if ares {
        // Ares HouseClass_UpdateSuperWeaponsOwned10039450 (hook50AF10
        // replaces the whole pass): an IsPowered (+0xE6) type is held
        // without PowerSourced (low power clears it), any other type without
        // Charging, so an EMPed or building-up provider holds it too.
        SuperHold::Suspend(if sw.is_powered {
            !powered_online
        } else {
            !charging
        })
    } else if powered_online {
        SuperHold::Suspend(false)
    } else if sw.is_powered {
        SuperHold::Suspend(true)
    } else {
        SuperHold::Unchanged
    }
}

/// House50B1D0: grant provided stock instances in the existing type registry
/// order. Native dirty-tail callers run hold/revoke before this pass. Ordinary
/// placement merely requests that tail; upgrade attachment calls it
/// synchronously (`0x004409EF`, `sim::building_upgrades`). Never construct a
/// missing Super here.
pub(crate) fn grant_provided_supers(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    power_states: &PowerStates,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
) {
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if house.is_defeated() {
        return;
    }
    let ares = rules.ares_form();
    //50B2C7..50B305 uses the power ratio even for an unpowered Super type.
    let low_power = power_states
        .get(&owner)
        .is_some_and(|state| state.low_power());
    let providers = provider_supers(
        &substrate.entities,
        interner,
        session,
        houses,
        &*super_weapons,
        rules,
        owner,
    );
    for name in &rules.super_weapon_order {
        let Some(type_id) = house_super(interner, &*super_weapons, owner, name) else {
            continue;
        };
        if !providers.provided.contains(&type_id) {
            continue;
        }
        let Some(sw) = rules.super_weapon(name) else {
            continue;
        };
        if !session.game_options().super_weapons && sw.disableable_from_shell {
            continue;
        }
        // Ares 10039580 grants with `!PowerSourced` (10038F10): a powered
        // provider (or SW.AlwaysGranted), withdrawn on low power only for an
        // IsPowered type. The stock pass holds on the power ratio alone.
        let low_power = if ares {
            !(providers.online.contains(&type_id) && !(low_power && sw.is_powered))
        } else {
            low_power
        };
        grant_super(
            interner,
            session,
            &mut *substrate,
            houses,
            &mut *super_weapons,
            rules,
            owner,
            type_id,
            false,
            low_power,
        );
    }
    sync_building_charges(
        &substrate.entities,
        interner,
        session,
        houses,
        super_weapons,
        rules,
        owner,
    );
}

/// Full Grant6CB560 owner: retained instance flags/timers, timer-list admission
/// and placement-Anim release. House and trigger producers share this path.
/// Original AL reports timer restart; both native callers ignore it. The
/// private state helper instead reports admission to coordinate these effects.
fn grant_super(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
    one_time: bool,
    on_hold: bool,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let passive = house.multiplay_passive();
    let Some(sw) = rules.super_weapon(interner.resolve(type_id)) else {
        return false;
    };
    let place = next_timer_place(super_weapons);
    let Some(instance) = super_weapons.instance_mut(&owner, &type_id) else {
        return false;
    };
    if !instance.apply_grant_state(sw, rules, session.binary_frame(), one_time, on_hold) {
        return false;
    }
    instance.timer_place = (sw.shows_timer() && !passive).then_some(place);
    if !sw.manual_control {
        Simulation::release_super_anim(substrate, super_weapons, owner, type_id);
    }
    true
}

/// Ares `SpyEffect.SuperWeapon` (`BuildingExt::ExtData::InfiltratedBy @
/// 10012000`, hook `0x004571E0`): Grant6CB560 of `owner`'s Super of
/// `type_id`, one-time unless `permanent`, on hold when the type is
/// `IsPowered=` and the house has low power (`PowerDrain` nonzero above
/// `PowerOutput`). A permanent grant that went through clears +60. Answers
/// whether Grant went through.
pub(crate) fn spy_grant_super(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    power_states: &PowerStates,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
    permanent: bool,
) -> bool {
    let Some(sw) = rules.super_weapon(interner.resolve(type_id)) else {
        return false;
    };
    let on_hold = sw.is_powered
        && power_states
            .get(&owner)
            .is_some_and(|state| state.has_low_power());
    let granted = grant_super(
        interner,
        session,
        &mut *substrate,
        houses,
        &mut *super_weapons,
        rules,
        owner,
        type_id,
        !permanent,
        on_hold,
    );
    if granted
        && permanent
        && let Some(instance) = super_weapons.instance_mut(&owner, &type_id)
    {
        instance.can_lose = false;
    }
    granted
}

impl crate::sim::world::Simulation {
    /// Initialize a house's superweapon instances from the native constructor.
    #[cfg(any(test, feature = "test-support"))]
    pub fn construct_house_supers_for_test(&mut self, rules: &RuleSet, owner: InternedId) {
        construct_house_supers(
            &mut self.interner,
            &mut self.native_unique_ids,
            &mut self.super_weapons,
            self.session.binary_frame(),
            rules,
            owner,
            false,
        );
    }

    /// [`trigger_grant_super`] of `type_id` to `owner` in this world.
    #[cfg(any(test, feature = "test-support"))]
    pub fn trigger_grant_super_for_test(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        type_id: InternedId,
        one_time: bool,
    ) -> bool {
        trigger_grant_super(
            &self.interner,
            &self.session,
            &mut self.substrate,
            &self.houses,
            &mut self.super_weapons,
            rules,
            owner,
            type_id,
            one_time,
        )
    }
}

/// Execute33/34 at6DE925/6DE98E: use the incoming House's retained Super.
/// The repeat action clears +60 even if Grant rejected an already-active
/// instance; it does not convert that instance's existing one-time flag.
/// Native local Sidebar Add/Recalc is projected by the existing active views,
/// not by StatusChanged (whose distinct hold/revoke consumer clears selection).
pub fn trigger_grant_super(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
    one_time: bool,
) -> bool {
    if !super_weapons
        .get(&owner)
        .is_some_and(|weapons| weapons.contains_key(&type_id))
    {
        return false;
    }
    grant_super(
        interner,
        session,
        substrate,
        houses,
        super_weapons,
        rules,
        owner,
        type_id,
        one_time,
        false,
    );
    if !one_time {
        super_weapons
            .instance_mut(&owner, &type_id)
            .unwrap()
            .can_lose = false;
    }
    true
}

/// Snapshot of an instance's pre-trainer grant state returned by
/// [`grant_super_for_trainer`] so revoking or resetting restores campaign
/// trigger-granted and building-owned superweapons cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TrainerSuperGrantReceipt {
    pub prev_active: bool,
    pub prev_can_lose: bool,
    pub prev_one_time: bool,
    /// True when the trainer created a new grant or altered ownership flags;
    /// false when `FIRE` only topped off an already-active unheld superweapon.
    pub modified_ownership: bool,
}

/// Resolve the paired `PreClick` source type for a `PostClick` superweapon
/// (e.g., `ChronoWarpSpecial` -> `ChronoSphereSpecial`, or a paid two-stage
/// destination -> its source).
pub fn paired_pre_click_source(
    interner: &StringInterner,
    houses: &Houses,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    post_sw: &SuperWeaponType,
) -> Option<InternedId> {
    if !post_sw.post_click {
        return None;
    }
    if let Some(ticket) = super_weapons.paid_selection(owner)
        && interner
            .get(&post_sw.id)
            .is_some_and(|post_id| ticket.destination == post_id)
    {
        return Some(ticket.source);
    }
    let source_name = if rules.ares_form() && post_sw.kind.has_ares_handler() {
        ares_post_click_source(houses, rules, owner).map(|(name, _)| name)
    } else {
        pre_dependent(rules, post_sw).map(|(name, _)| name)
    }?;
    interner.get(source_name)
}

impl Simulation {
    /// Resolve the paired `PreClick` source type for a `PostClick` superweapon
    /// (e.g., `ChronoWarpSpecial` -> `ChronoSphereSpecial`).
    pub fn paired_pre_click_superweapon(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        post_sw: &SuperWeaponType,
    ) -> Option<InternedId> {
        paired_pre_click_source(
            &self.interner,
            &self.houses,
            &self.super_weapons,
            rules,
            owner,
            post_sw,
        )
    }
}

fn paired_post_click_destinations(
    interner: &StringInterner,
    rules: &RuleSet,
    pre_id: InternedId,
    pre_sw: &SuperWeaponType,
) -> Vec<InternedId> {
    if !pre_sw.pre_click {
        return Vec::new();
    }
    let mut destinations = Vec::new();
    if let Some(paid_dest) = two_stage::destination_for_source(interner, rules, pre_id, pre_sw) {
        destinations.push(paid_dest);
    }
    if pre_sw.kind == crate::rules::superweapon_type::SuperWeaponKind::ChronoSphere
        && let Some(warp_name) = chronosphere::ares_chrono_warp_for(rules, pre_sw)
        && let Some(warp_id) = interner.get(warp_name)
        && !destinations.contains(&warp_id)
    {
        destinations.push(warp_id);
    }
    for name in &rules.super_weapon_order {
        let Some(dest_sw) = rules.super_weapon(name) else {
            continue;
        };
        if !dest_sw.post_click {
            continue;
        }
        if pre_dependent(rules, dest_sw).is_some_and(|(src_name, _)| src_name == pre_sw.id)
            && let Some(dest_id) = interner.get(name)
            && !destinations.contains(&dest_id)
        {
            destinations.push(dest_id);
        }
    }
    destinations
}

/// Offline trainer helper: grant (or upgrade) `type_id` for `owner` and charge
/// it to 100% Ready immediately without emitting `SuperWeaponStatusChanged`
/// (which would cancel a newly armed targeting cursor).
pub(crate) fn grant_super_for_trainer(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &mut Houses,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
    one_time: bool,
) -> Option<TrainerSuperGrantReceipt> {
    let sw = rules.super_weapon(interner.resolve(type_id))?;
    let frame = session.binary_frame();
    let (prev_active, prev_can_lose, prev_one_time, prev_suspended) = {
        let inst = super_weapons.ensure_house_instance(owner, type_id, frame as i32);
        (
            inst.is_active(),
            inst.can_lose(),
            inst.is_one_time(),
            inst.is_suspended(),
        )
    };
    if !prev_active {
        grant_super(
            interner,
            session,
            substrate,
            houses,
            super_weapons,
            rules,
            owner,
            type_id,
            one_time,
            false,
        );
    }
    let upgrade_permanent =
        (!prev_active && !one_time) || (prev_active && (!one_time || prev_suspended));
    if let Some(instance) = super_weapons.instance_mut(&owner, &type_id) {
        if upgrade_permanent {
            instance.set_trainer_permanent();
        }
        instance.debug_ready_now(sw, frame);
    }
    houses.request_house_tech_tree_recheck(owner);
    Some(TrainerSuperGrantReceipt {
        prev_active,
        prev_can_lose,
        prev_one_time,
        modified_ownership: !prev_active || upgrade_permanent,
    })
}

/// Offline trainer helper: undo a trainer grant on `type_id` for `owner`.
/// Restores pre-trainer ownership flags, preserves campaign trigger-granted
/// superweapons and building-backed superweapons, and otherwise deactivates
/// immediately (releasing any active two-stage placement animation and notifying
/// the selection handler for both the superweapon and any paired `PostClick`
/// destination).
#[allow(clippy::too_many_arguments)]
pub(crate) fn revoke_super_for_trainer(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
    prev_active: bool,
    prev_can_lose: bool,
    prev_one_time: bool,
) -> bool {
    let Some(sw) = rules.super_weapon(interner.resolve(type_id)) else {
        return false;
    };
    let allowed = session.game_options().super_weapons || !sw.disableable_from_shell;
    let providers = provider_supers(
        &substrate.entities,
        interner,
        session,
        houses,
        super_weapons,
        rules,
        owner,
    );
    let has_provider = allowed && providers.provided.contains(&type_id);
    let had_scripted_grant = prev_active && (!prev_can_lose || prev_one_time);
    let keep_active = has_provider || had_scripted_grant;
    let Some(instance) = super_weapons.instance_mut(&owner, &type_id) else {
        return false;
    };
    let draining = rules.ares_form() && sw.use_charge_drain && instance.charge_drain_state() == 2;
    let restored_can_lose = if prev_active { prev_can_lose } else { true };
    let restored_one_time = if prev_active { prev_one_time } else { false };
    instance.restore_trainer_grant_flags(restored_can_lose, restored_one_time);
    let deactivated = if instance.is_active() && !keep_active {
        Simulation::release_super_anim(substrate, super_weapons, owner, type_id);
        if let Some(instance) = super_weapons.instance_mut(&owner, &type_id) {
            instance.deactivate();
            if sw.use_charge_drain {
                instance.charge_drain_state = -1;
            }
        }
        if draining {
            deactivate_ares_handler(
                &mut substrate.call_follow_ups,
                power_states,
                rules,
                owner,
                type_id,
                sw,
                false,
            );
        }
        sounds.emit(SimSoundEvent::SuperWeaponStatusChanged {
            owner,
            sw_type: type_id,
        });
        for dest_id in paired_post_click_destinations(interner, rules, type_id, sw) {
            sounds.emit(SimSoundEvent::SuperWeaponStatusChanged {
                owner,
                sw_type: dest_id,
            });
        }
        true
    } else {
        false
    };
    houses.request_house_tech_tree_recheck(owner);
    deactivated
}

#[cfg(any(test, feature = "test-support"))]
impl SuperWeaponInstance {
    /// [`Self::set_recharge_time`] for a fixture's instance.
    pub fn set_recharge_time_for_test(&mut self, frames: i32) {
        self.set_recharge_time(frames)
    }
}

/// [`charge_nearly_full`] for the AI's charge rows.
#[cfg(any(test, feature = "test-support"))]
pub fn charge_nearly_full_for_test(remaining: i32, recharge: i32, percent: NativeF32Bits) -> bool {
    charge_nearly_full(remaining, recharge, percent)
}
