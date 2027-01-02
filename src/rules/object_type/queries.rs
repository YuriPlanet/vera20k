//! `ObjectType` queries: the accessors and derived answers the simulation, AI,
//! render and UI read from a parsed type (weapons, voices and sounds, pips,
//! factory roles, extension keys), plus the projections `RuleSet` stamps in.

use crate::rules::flh::Flh;
use crate::rules::ini_parser::ini_value::PartialIntPair;
use crate::rules::ini_parser::{IniSection, is_native_none_type_name};
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::sound_ini::SoundRegistry;
use crate::util::native_x87::NativeF64Bits;

use super::PhobosOreGathering;
use super::SelfHealGainType;
use super::WEAPON_SLOT_PRIMARY;
#[cfg(any(test, feature = "test-support"))]
use super::WEAPON_SLOT_SECONDARY;
use super::{BuildCategory, DOCK_CONTACT_LIMIT, FactoryType, HouseMasks, InfantryArt};
use super::{InfantryInfiltration, InfantryPips, ObjectCategory, ObjectType, PipScale};

impl ObjectType {
    /// A storage building has capacity but no production or field pump.
    pub fn is_fuel_reserve(&self) -> bool {
        self.category == ObjectCategory::Building
            && self.fuel_cargo > 0
            && self.fuel_production == 0
            && self.fuel_radius == 0
            && !self.fuel_well
    }

    /// Phobos per-type targeting cadence for `kind` and the owner's side, or
    /// `None` when the type leaves the key unset and inherits `[General]`.
    #[inline]
    pub fn targeting_delay(
        &self,
        kind: crate::rules::targeting_delay::TargetingDelayKind,
        human: bool,
    ) -> Option<i32> {
        self.targeting_delays.delays.delay(kind, human)
    }

    /// Phobos `TechnoTypeExt::DistributeTargetingFrame`; `None` inherits
    /// `[General] DistributeTargetingFrame=`.
    #[inline]
    pub fn distribute_targeting_frame(&self) -> Option<bool> {
        self.targeting_delays.distribute_targeting_frame
    }

    /// Phobos `TechnoTypeExt::SelfHealGainType`, resolved to the stock arm it
    /// replaces. An absent key keeps the original class default: Infantry and
    /// organic Units use the infantry arm; other Units use the unit arm;
    /// Buildings and Aircraft get no house self-heal. `NoHeal` refuses both.
    #[inline]
    pub fn self_heal_gain_type(&self) -> Option<SelfHealGainType> {
        match self.self_heal_gain_type {
            Some(SelfHealGainType::NoHeal) => None,
            Some(kind @ (SelfHealGainType::Infantry | SelfHealGainType::Units)) => Some(kind),
            None => match self.category {
                ObjectCategory::Infantry => Some(SelfHealGainType::Infantry),
                ObjectCategory::Vehicle if self.organic => Some(SelfHealGainType::Infantry),
                ObjectCategory::Vehicle => Some(SelfHealGainType::Units),
                ObjectCategory::Aircraft | ObjectCategory::Building => None,
            },
        }
    }

    #[inline]
    pub fn threat_coefficients(&self) -> super::threat_coefficients::ThreatCoefficients {
        self.threat_coefficients
    }

    /// Phobos `TechnoTypeExt::ChronoTrigger`: whether the Teleport delay
    /// scales with distance. With Phobos off, or when the type leaves the key
    /// unset, this is `[General] ChronoTrigger=`.
    pub fn chrono_trigger(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        if !rules.phobos() {
            return rules.general.chrono_trigger;
        }
        self.phobos_chrono_trigger
            .unwrap_or(rules.general.chrono_trigger)
    }

    /// Phobos `TechnoTypeExt::ChronoDistanceFactor`, defaulting to
    /// `[General] ChronoDistanceFactor=`.
    pub fn chrono_distance_factor(&self, rules: &crate::rules::ruleset::RuleSet) -> i32 {
        if !rules.phobos() {
            return rules.general.chrono_distance_factor;
        }
        self.phobos_chrono_distance_factor
            .unwrap_or(rules.general.chrono_distance_factor)
    }

    /// Phobos `TechnoTypeExt::ChronoMinimumDelay`, defaulting to
    /// `[General] ChronoMinimumDelay=`.
    pub fn chrono_minimum_delay(&self, rules: &crate::rules::ruleset::RuleSet) -> i32 {
        if !rules.phobos() {
            return rules.general.chrono_minimum_delay;
        }
        self.phobos_chrono_minimum_delay
            .unwrap_or(rules.general.chrono_minimum_delay)
    }

    /// Phobos `TechnoTypeExt::ChronoRangeMinimum`, defaulting to
    /// `[General] ChronoRangeMinimum=`.
    pub fn chrono_range_minimum(&self, rules: &crate::rules::ruleset::RuleSet) -> i32 {
        if !rules.phobos() {
            return rules.general.chrono_range_minimum;
        }
        self.phobos_chrono_range_minimum
            .unwrap_or(rules.general.chrono_range_minimum)
    }

    /// Phobos `TechnoTypeExt::ChronoDelay` (native `0x719973`): the post-warp
    /// lock stored at `+0x284`; unset follows `[General] ChronoDelay=`.
    pub fn chrono_delay(&self, rules: &crate::rules::ruleset::RuleSet) -> i32 {
        if !rules.phobos() {
            return rules.general.chrono_delay;
        }
        self.phobos_chrono_delay
            .unwrap_or(rules.general.chrono_delay)
    }

    /// Phobos `TechnoTypeExt::ChronoSpherePreDelay` (native `0x7197E4`):
    /// frames before a Chronosphere warp starts. Phobos off keeps the stock
    /// 60-frame state-0 timer.
    pub fn chrono_sphere_pre_delay(&self, rules: &crate::rules::ruleset::RuleSet) -> i32 {
        if !rules.phobos() {
            return 60;
        }
        self.phobos_chrono_sphere_pre_delay
            .unwrap_or(rules.general.phobos_chrono_sphere_pre_delay)
    }

    /// Phobos `TechnoTypeExt::ChronoSphereDelay` (native `0x719BD9`): extra
    /// warp-in frames after the Chronosphere state machine. Phobos off has
    /// none.
    pub fn chrono_sphere_delay(&self, rules: &crate::rules::ruleset::RuleSet) -> i32 {
        if !rules.phobos() {
            return 0;
        }
        self.phobos_chrono_sphere_delay
            .unwrap_or(rules.general.phobos_chrono_sphere_delay)
    }

    /// Phobos departure animations: `Chronoshift.WarpOut` first for a
    /// Chronosphere warp, then `WarpOut`. `None` means the stock
    /// `[General] WarpOut=`. Multiple names pick one draw in the caller.
    pub fn warp_out_anims(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        chronoshift: bool,
    ) -> Option<&[String]> {
        if !rules.phobos() {
            return None;
        }
        let chronoshift_list = if chronoshift {
            (!self.phobos_chronoshift_warp_out.is_empty())
                .then_some(self.phobos_chronoshift_warp_out.as_slice())
        } else {
            None
        };
        chronoshift_list
            .or((!self.phobos_warp_out.is_empty()).then_some(self.phobos_warp_out.as_slice()))
    }

    /// Phobos arrival animations: `Chronoshift.WarpIn` first for a
    /// Chronosphere warp, then `WarpIn`. `None` means the stock global:
    /// `[General] WarpOut=` with Phobos off, `[General] WarpIn=` with it on.
    pub fn warp_in_anims(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        chronoshift: bool,
    ) -> Option<&[String]> {
        if !rules.phobos() {
            return None;
        }
        let chronoshift_list = if chronoshift {
            (!self.phobos_chronoshift_warp_in.is_empty())
                .then_some(self.phobos_chronoshift_warp_in.as_slice())
        } else {
            None
        };
        chronoshift_list
            .or((!self.phobos_warp_in.is_empty()).then_some(self.phobos_warp_in.as_slice()))
    }

    /// Phobos `TechnoTypeExt::WarpAway`: the Temporal erasure list. `None`
    /// leaves Ares' warhead key and the stock `[General] WarpAway=` in charge.
    pub fn warp_away_anims(&self, rules: &crate::rules::ruleset::RuleSet) -> Option<&[String]> {
        (rules.phobos() && !self.phobos_warp_away.is_empty())
            .then_some(self.phobos_warp_away.as_slice())
    }

    /// Phobos `TechnoTypeExt::MakesWake`: whether the active locomotor leaves a
    /// wake on water. The type key overrides the `[AudioVisual]` switch for its
    /// current locomotor; with Phobos off the stock three locomotors answer
    /// true and Walk remains silent.
    pub fn makes_wake(
        &self,
        locomotor: LocomotorKind,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        if !rules.phobos() {
            return matches!(
                locomotor,
                LocomotorKind::Drive | LocomotorKind::Hover | LocomotorKind::Ship
            );
        }
        if !matches!(
            locomotor,
            LocomotorKind::Walk | LocomotorKind::Hover | LocomotorKind::Drive | LocomotorKind::Ship
        ) {
            return false;
        }
        self.makes_wake.unwrap_or(match locomotor {
            LocomotorKind::Walk => rules.general.walk_locomotor_makes_wake,
            LocomotorKind::Hover => rules.general.hover_locomotor_makes_wake,
            LocomotorKind::Drive => rules.general.drive_locomotor_makes_wake,
            LocomotorKind::Ship => rules.general.ship_locomotor_makes_wake,
            _ => false,
        })
    }

    /// Phobos `TechnoTypeExt::Wake`: the movement wake, else `[General] Wake`.
    pub fn wake_name<'a>(&'a self, rules: &'a crate::rules::ruleset::RuleSet) -> &'a str {
        if rules.phobos() {
            self.wake.as_deref().unwrap_or(&rules.general.wake.name)
        } else {
            &rules.general.wake.name
        }
    }

    /// Phobos `TechnoTypeExt::Wake_Grapple`: the parasite wake chain.
    pub fn grapple_wake_name<'a>(&'a self, rules: &'a crate::rules::ruleset::RuleSet) -> &'a str {
        if rules.phobos() {
            self.wake_grapple
                .as_deref()
                .or(rules.general.wake_grapple.as_deref())
                .or(self.wake.as_deref())
                .unwrap_or(&rules.general.wake.name)
        } else {
            &rules.general.wake.name
        }
    }

    /// Phobos `TechnoTypeExt::Wake_Sinking`: the sinking wake chain.
    pub fn sinking_wake_name<'a>(&'a self, rules: &'a crate::rules::ruleset::RuleSet) -> &'a str {
        if rules.phobos() {
            self.wake_sinking
                .as_deref()
                .or(rules.general.wake_sinking.as_deref())
                .or(self.wake.as_deref())
                .unwrap_or(&rules.general.wake.name)
        } else {
            &rules.general.wake.name
        }
    }

    /// The authored Phobos wake inputs, for the multiplayer rules digest.
    pub(crate) fn phobos_wake_config(
        &self,
    ) -> (Option<bool>, Option<&str>, Option<&str>, Option<&str>) {
        (
            self.makes_wake,
            self.wake.as_deref(),
            self.wake_grapple.as_deref(),
            self.wake_sinking.as_deref(),
        )
    }

    pub(crate) fn project_threat_coefficients(
        &mut self,
        coefficients: super::threat_coefficients::ThreatCoefficients,
    ) {
        self.threat_coefficients = coefficients;
    }

    /// Phobos `AllowAirstrike` as the cursor and `CanFire` tests read it: an
    /// explicit value wins, a building otherwise follows `CanC4`, and every
    /// other kind is targetable by default. Callers also check
    /// `RuleSet::phobos()`; the value is retained when Phobos is off.
    pub fn allows_airstrike(&self, is_building: bool) -> bool {
        self.allow_airstrike
            .unwrap_or(if is_building { self.can_c4 } else { true })
    }

    /// The weapon-choice reading of `AllowAirstrike`. Its vanilla default also
    /// refuses a building that is both a resource destination and a resource
    /// gatherer (`0x6F3477`), which the cursor test above does not apply.
    /// Callers also check `RuleSet::phobos()`.
    pub fn allows_airstrike_weapon(&self, is_building: bool) -> bool {
        self.allow_airstrike.unwrap_or(if is_building {
            self.can_c4 && (!self.resource_destination || !self.resource_gatherer)
        } else {
            true
        })
    }

    pub(crate) fn bind_weapon_offsets(
        &mut self,
        offsets: &crate::rules::weapon_offsets::WeaponOffsets,
    ) {
        self.weapon_offsets = offsets.clone();
    }

    /// GetFLH6F3B28 after GetWeapon has qualified the base or elite record.
    #[inline]
    pub fn weapon_flh(&self, index: i32, use_elite: bool) -> crate::rules::flh::Flh {
        self.weapon_offsets.weapon(index, use_elite)
    }

    /// The Kratos crawling offsets retained by this type.
    pub fn kratos_crawling(&self) -> crate::rules::kratos_crawling_flh::CrawlingFlh<'_> {
        self.weapon_offsets.kratos_crawling()
    }

    /// Kratos' frozen status inputs for this type (`kratos_freeze`).
    #[inline]
    pub fn kratos_freeze(&self) -> &crate::rules::kratos_freeze::FreezeRules {
        &self.kratos_freeze
    }

    /// Kratos AE assignment keys and passenger groups for this type.
    pub fn kratos_attach_effect(
        &self,
    ) -> &crate::rules::kratos_attach_effect::KratosAeAssign {
        &self.kratos_attach_effect
    }

    /// GetFLH6F3AF5: an open transport lends its zero-based cargo port.
    /// While `phobos` is on every port answers from Phobos' `AlternateFLHs`.
    pub fn alternate_fire_flh(&self, port: usize, phobos: bool) -> crate::rules::flh::Flh {
        self.weapon_offsets.alternate(port, phobos)
    }

    /// The latest read's Phobos `AlternateFLH5=`, for the config digest. Shots
    /// take the sixth port from [`Self::alternate_fire_flh`].
    pub(crate) fn alternate_fire_flh_five(&self) -> Option<crate::rules::flh::Flh> {
        self.weapon_offsets.alternate5()
    }

    /// Phobos' `AlternateFLHs` where they answer some port apart from the
    /// stock five and `AlternateFLH5=`.
    pub(crate) fn distinct_phobos_alternate_fire_flhs(&self) -> Option<&[[i32; 3]]> {
        self.weapon_offsets.distinct_phobos_alternate_flhs()
    }

    /// Phobos UnitType `ExtraTurretCount=`.
    pub fn extra_turret_count(&self) -> i32 {
        self.weapon_offsets.extra_turret_count()
    }

    /// Phobos UnitType `ExtraTurretOffsetN=`.
    pub fn extra_turret_offset(&self, index: usize) -> Option<crate::rules::flh::Flh> {
        self.weapon_offsets.extra_turret_offset(index)
    }

    /// The numbered offsets actually read, for the simulation config digest.
    pub fn extra_turret_offsets(&self) -> &[(usize, [i32; 3])] {
        self.weapon_offsets.extra_turret_offsets()
    }

    /// Phobos UnitType `BurstPerTurret=`.
    pub fn burst_per_turret(&self) -> i32 {
        self.weapon_offsets.burst_per_turret()
    }

    pub fn fire_up(&self) -> i32 {
        self.weapon_offsets.fire_up()
    }

    pub fn fire_up_reset_in_retarget(&self) -> bool {
        self.weapon_offsets.fire_up_reset_in_retarget()
    }

    pub fn barrel_over_turret(&self) -> Option<bool> {
        self.weapon_offsets.barrel_over_turret()
    }

    pub fn barrel_offset(&self) -> i32 {
        self.weapon_offsets.barrel_offset()
    }

    pub fn extra_barrel_count(&self) -> i32 {
        self.weapon_offsets.extra_barrel_count()
    }

    pub fn extra_barrel_offset(&self, index: usize) -> i32 {
        self.weapon_offsets.extra_barrel_offset(index)
    }

    pub fn extra_barrel_offsets(&self) -> &[(usize, i32)] {
        self.weapon_offsets.extra_barrel_offsets()
    }

    pub fn ammo_auto_deploy_min(&self) -> i32 {
        self.ammo_auto_deploy_min
    }

    pub fn ammo_auto_deploy_max(&self) -> i32 {
        self.ammo_auto_deploy_max
    }

    pub fn ammo_deploy_unlock_min(&self) -> i32 {
        self.ammo_deploy_unlock_min
    }

    pub fn ammo_deploy_unlock_max(&self) -> i32 {
        self.ammo_deploy_unlock_max
    }

    pub fn amphibious_enter(&self) -> Option<bool> {
        self.amphibious_enter
    }

    pub fn amphibious_unload(&self) -> Option<bool> {
        self.amphibious_unload
    }

    pub fn image_condition_yellow(&self) -> Option<&str> {
        self.image_condition_yellow.as_deref()
    }

    pub fn image_condition_red(&self) -> Option<&str> {
        self.image_condition_red.as_deref()
    }

    pub fn water_image_condition_yellow(&self) -> Option<&str> {
        self.water_image_condition_yellow.as_deref()
    }

    pub fn water_image_condition_red(&self) -> Option<&str> {
        self.water_image_condition_red.as_deref()
    }

    pub fn jumpjet_tilt(&self) -> Option<bool> {
        self.jumpjet_tilt
    }

    pub fn jumpjet_tilt_forward_accel_factor(&self) -> Option<f64> {
        self.jumpjet_tilt_forward_accel_factor
    }

    pub fn jumpjet_tilt_forward_speed_factor(&self) -> Option<f64> {
        self.jumpjet_tilt_forward_speed_factor
    }

    pub fn jumpjet_tilt_sideways_rotation_factor(&self) -> Option<f64> {
        self.jumpjet_tilt_sideways_rotation_factor
    }

    pub fn jumpjet_tilt_sideways_speed_factor(&self) -> Option<f64> {
        self.jumpjet_tilt_sideways_speed_factor
    }

    pub fn turret_response(&self) -> Option<bool> {
        self.turret_response
    }

    pub fn deploy_skip_passenger_unload(&self) -> bool {
        self.deploy_skip_passenger_unload
    }

    pub fn deploy_no_passenger(&self) -> bool {
        self.deploy_no_passenger
    }

    pub fn deploy_no_tiberium(&self) -> bool {
        self.deploy_no_tiberium
    }

    pub fn hover_drownable(&self) -> Option<bool> {
        self.hover_drownable
    }

    pub fn default_mirage_disguises(&self) -> Option<&[String]> {
        self.default_mirage_disguises.as_deref()
    }

    /// Phobos `MultiWeapon=`: active when `phobos` is on, `MultiWeapon=yes`,
    /// `WeaponCount > 0`, and the type is neither `IsGattling` nor `Gunner`.
    #[inline]
    pub fn uses_multi_weapon(&self, phobos: bool) -> bool {
        phobos && self.multi_weapon && self.weapon_count > 0 && !self.is_gattling && !self.gunner
    }

    /// Phobos `AutoTargetOwnPosition=`; inactive while the Phobos switch is
    /// off, matching the extension reader's gate.
    pub fn auto_target_own_position_enabled(&self, phobos: bool) -> bool {
        phobos && self.auto_target_own_position
    }

    /// Phobos `AutoTargetOwnPosition.Self=`: pass the object itself to
    /// `Assign_Target` rather than its own cell; native `Assign_Target` then
    /// folds that self target to the object's cell (`0x006FCEB8`).
    pub fn auto_target_own_position_targets_self(&self) -> bool {
        self.auto_target_own_position_self
    }

    /// Phobos `RevengeWeapon=`, active only while Phobos is on.
    pub fn revenge_weapon_name(&self, phobos: bool) -> Option<&str> {
        phobos.then_some(self.revenge_weapon.as_deref()).flatten()
    }

    /// Number of leading weapon slots evaluated by Phobos `MultiWeapon`
    /// selection and guard range (`MultiWeapon.SelectCount=`, default 2,
    /// bounded by `WeaponCount` and `weapon_record_count()`).
    #[inline]
    pub fn multi_weapon_select_count(&self) -> usize {
        let count_limit = usize::try_from(self.weapon_count.max(0))
            .unwrap_or(0)
            .min(self.weapon_record_count());
        usize::try_from(self.multi_weapon_select_count.max(0))
            .unwrap_or(0)
            .min(count_limit)
    }

    /// The secondary list uses zero-based indices even though weapon keys start at one.
    #[inline]
    pub fn multi_weapon_is_secondary(&self, weapon_index: i32) -> bool {
        weapon_index >= 0 && self.multi_weapon_is_secondary.contains(&weapon_index)
    }

    /// Phobos `ParseBurstFLHs`: authored per-burst FLH override for
    /// `(weapon_index, use_elite, burst_index)`.
    #[inline]
    pub fn burst_flh(
        &self,
        weapon_index: i32,
        use_elite: bool,
        burst_index: i32,
    ) -> Option<crate::rules::flh::Flh> {
        self.weapon_offsets
            .burst_flh(weapon_index, use_elite, burst_index)
    }

    /// Authored base and elite `Burst.FLH` tables, for the simulation config digest.
    #[inline]
    pub fn burst_flh_entries(&self) -> (&[(usize, usize, [i32; 3])], &[(usize, usize, [i32; 3])]) {
        self.weapon_offsets.burst_flh_entries()
    }

    /// Phobos ART `AlternateFLH.OnTurret=` (`Ext/TechnoType/Body.cpp:1365`);
    /// `None` asks the `[General]` fallback.
    pub fn alternate_flh_on_turret(&self) -> Option<bool> {
        self.weapon_offsets.alternate_flh_on_turret()
    }

    /// Phobos ART `AlternateFLH.ApplyVehicle=` (`Ext/TechnoType/Body.cpp:1366`);
    /// `None` asks the `[General]` fallback.
    pub fn alternate_flh_apply_vehicle(&self) -> Option<bool> {
        self.weapon_offsets.alternate_flh_apply_vehicle()
    }

    /// Native TechnoType `PitchSpeed` double used by the normal Fly draw gate.
    pub fn fly_pitch_speed(&self) -> f64 {
        f64::from_bits(self.pitch_speed.bits())
    }

    /// Native TechnoType `RollAngle` in radians for normal Fly presentation.
    pub fn fly_roll_angle_radians(&self) -> f64 {
        f64::from_bits(self.roll_angle.bits())
    }

    /// Fly4CF7C5..4CF801 stores RollAngle to binary32 with native chop before
    /// table trig. Negating this stored finite value also preserves the
    /// negative-turn arm's sign-before-store result.
    pub fn fly_roll_angle_f32(&self) -> f32 {
        use crate::util::native_x87::X87Chop53 as X;
        // `RollAngle=1e999` reads as infinity and `1e41` overflows the
        // binary32 store; native FSTP stores an indefinite value there. A
        // rules file is outside data: the angle is zero instead of a panic.
        X::load_f64(self.roll_angle)
            .ok()
            .and_then(|angle| X::store_f32(angle).ok())
            .map_or(0.0, |stored| f32::from_bits(stored.bits()))
    }

    /// Existing typed PitchAngle value shared with Fly approach and normal
    /// Fly rendering. Rendering converts only at the f32 matrix boundary.
    pub fn fly_pitch_angle_radians(&self) -> f32 {
        self.pitch_angle.to_num::<f32>()
    }

    pub(crate) fn project_image_state(
        &mut self,
        state: &crate::rules::object_image::ObjectImageState,
    ) {
        self.image = state.image().to_string();
        self.shp_image_loads = state.shp_loads().to_vec();
        self.voxel_image_load = state.voxel_load().map(str::to_string);
        self.voxel_model_slots = state.model_slots.clone();
    }

    /// Immutable load request consumed by the client SHP atlas.
    pub fn shp_image_loads(&self) -> &[crate::rules::object_image::ObjectImageLoad] {
        &self.shp_image_loads
    }

    /// The voxel this scenario's `TechnoTypeClass::ReadINI` loaded
    /// (`0x0071609C`), if a pass reached the load.
    pub fn voxel_image_load(&self) -> Option<&str> {
        self.voxel_image_load.as_deref()
    }

    pub fn additional_super_weapons(&self) -> &[String] {
        &self.additional_super_weapons
    }

    pub(crate) fn project_additional_super_weapons(&mut self, names: &[String]) {
        self.additional_super_weapons = names.to_vec();
    }

    /// Phobos `UnitTypeExt`'s gather-overlay lists. Every list is empty for a
    /// type that authors none, which is the constructor state.
    pub fn ore_gathering(&self) -> &PhobosOreGathering {
        &self.ore_gathering
    }

    pub(crate) fn project_ore_gathering(&mut self, gathering: &PhobosOreGathering) {
        self.ore_gathering = gathering.clone();
    }

    /// Phobos `TechnoTypeExt::ParadropMission`: `None` inherits
    /// `[General] ParadropMission=`.
    pub fn paradrop_mission(&self) -> Option<crate::rules::mission_data::MissionType> {
        self.paradrop_mission
    }

    /// Phobos `TechnoTypeExt::AIParadropMission`: `None` inherits
    /// `[General] AIParadropMission=`.
    pub fn ai_paradrop_mission(&self) -> Option<crate::rules::mission_data::MissionType> {
        self.ai_paradrop_mission
    }

    /// Phobos `AircraftTypeExt::ParadropDelay`: `None` inherits
    /// `[General] ParadropDelay=`.
    pub fn paradrop_delay(&self) -> Option<i32> {
        self.paradrop_delay
    }

    /// Phobos `AircraftTypeExt::ParadropEndDelay`: `None` inherits
    /// `[General] ParadropEndDelay=`.
    pub fn paradrop_end_delay(&self) -> Option<i32> {
        self.paradrop_end_delay
    }

    #[inline]
    pub fn emp_rules(&self) -> Option<&crate::rules::ares_emp::EmpTypeRules> {
        self.emp.as_ref()
    }
    #[inline]
    pub fn promotion_abilities(&self) -> Option<&crate::rules::ares_abilities::PromotionAbilities> {
        self.promotion_abilities.as_ref()
    }
    #[inline]
    pub fn self_attach_effect(&self) -> Option<&crate::rules::ares_warhead::AttachEffectRules> {
        self.self_attach_effect.as_ref()
    }
    #[inline]
    pub fn cloak_allowed(&self) -> bool {
        self.cloak_allowed
    }
    pub(crate) fn bind_ares_spotlight(
        &mut self,
        enabled: bool,
        options: crate::rules::ares_spotlight::SpotlightTypeRules,
    ) {
        self.has_spotlight = enabled;
        self.spotlight = options;
    }

    pub fn spotlight_rules(&self) -> crate::rules::ares_spotlight::SpotlightTypeRules {
        self.spotlight
    }

    pub fn driver_rules(&self) -> &crate::rules::ares_driver::DriverTypeRules {
        &self.driver
    }

    pub fn bounty_rules(&self) -> &crate::rules::ares_bounty::BountyTypeRules {
        &self.bounty
    }

    pub(crate) fn bind_bounty_rules(
        &mut self,
        bounty: &crate::rules::ares_bounty::BountyTypeRules,
    ) {
        self.bounty = bounty.clone();
    }

    /// AircraftType's retained fixed-ART Trailer and signed SpawnDelay.
    pub fn aircraft_trailer(&self) -> &crate::rules::aircraft_trailer::AircraftTrailer {
        &self.aircraft_trailer
    }

    pub(crate) fn project_aircraft_trailer(
        &mut self,
        trailer: &crate::rules::aircraft_trailer::AircraftTrailer,
    ) {
        self.aircraft_trailer.clone_from(trailer);
    }

    pub fn aircraft_crashable_override(&self) -> Option<bool> {
        self.aircraft_crashable
    }

    /// Ares `IronCurtain.Modifier` and `ForceShield.Modifier`, in that order.
    pub fn ares_curtain_modifiers(&self) -> [NativeF64Bits; 2] {
        self.curtain_modifiers
    }

    pub fn crew_rules(&self) -> &crate::rules::ares_crew::CrewTypeRules {
        &self.crew
    }

    pub(crate) fn bind_crew_rules(&mut self, crew: &crate::rules::ares_crew::CrewTypeRules) {
        self.crew = crew.clone();
    }

    /// The type's TechnoTypeExt combat and movement keys.
    #[inline]
    pub fn techno_combat(&self) -> &crate::rules::ares_techno_type::AresTechnoTypeRules {
        &self.techno_combat
    }

    /// Ares TechnoTypeExt `PrerequisiteLists` (+0x40): `Prerequisite=`
    /// (list 0, also `Prerequisite.List0=`), then `Prerequisite.List1=` on.
    /// A human needs any one of them on the map (`PrerequisitesMet @
    /// 10021CA0`); the planner any one among its types (`10021C50`).
    pub fn ares_prerequisite_lists(
        &self,
    ) -> impl Iterator<Item = &[crate::rules::prerequisite::Prerequisite]> {
        std::iter::once(self.prerequisite.as_slice()).chain(
            self.techno_combat
                .prerequisites()
                .extra_lists()
                .iter()
                .map(Vec::as_slice),
        )
    }

    pub(crate) fn bind_techno_combat_rules(
        &mut self,
        rules: &crate::rules::ares_techno_type::AresTechnoTypeRules,
    ) {
        self.techno_combat = rules.clone();
    }

    pub fn cloak_power(&self) -> &crate::rules::ares_cloak_power::CloakPowerTypeRules {
        &self.cloak_power
    }

    pub(crate) fn bind_cloak_power_rules(
        &mut self,
        rules: &crate::rules::ares_cloak_power::CloakPowerTypeRules,
    ) {
        self.cloak_power = rules.clone();
    }

    /// The progress stages of this type's cloak: Ares Cloakable.Stages
    /// (StartUncloaking hook7036EB ->10048400, VisualCharacter hook703A79 ->
    /// 100484D0), else `[General]CloakingStages`.
    pub fn cloaking_stages(&self, general: i32) -> i32 {
        self.cloak_power.cloaking_stages(general)
    }

    /// Ares `SensorArray.Warn=` (TypeExt+204, default true): a sensed
    /// enemy of this type raises the radar event (hook70DA95).
    pub fn sensor_array_warn(&self) -> bool {
        self.cloak_power.sensor_array_warn()
    }

    /// The cloak (`false`) or decloak (`true`) sound override, `None` when
    /// unset. Hooks70380A/70375B use it before their Rules fallbacks.
    pub fn cloak_sound_override(&self, decloak: bool) -> Option<Option<&str>> {
        self.cloak_sounds[usize::from(decloak)]
            .as_ref()
            .map(|cue| cue.as_deref())
    }

    pub(crate) fn bind_driver_rules(
        &mut self,
        driver: &crate::rules::ares_driver::DriverTypeRules,
    ) {
        self.driver = driver.clone();
    }

    pub(crate) fn bind_selection_group(&mut self, group: &str) {
        group.clone_into(&mut self.selection_group);
    }

    /// Installed Ares GetSelectionGroupID1003DB30: an empty override uses
    /// the type's stored ID, not its localized name or another type's group.
    pub fn type_selection_key(&self) -> &str {
        if self.selection_group.is_empty() {
            &self.id
        } else {
            &self.selection_group
        }
    }

    pub(crate) fn bind_ares_techno_rules(
        &mut self,
        emp: Option<&crate::rules::ares_emp::EmpTypeRules>,
        abilities: Option<&crate::rules::ares_abilities::PromotionAbilities>,
        attachment: Option<&crate::rules::ares_warhead::AttachEffectRules>,
        cloak_allowed: bool,
        turret_rot_override: Option<i32>,
        aircraft_crashable: Option<bool>,
        curtain_modifiers: [NativeF64Bits; 2],
    ) {
        self.emp = emp.cloned();
        if crate::rules::ares_switch::ares_way() {
            self.promotion_abilities = abilities.cloned();
            self.self_attach_effect = attachment.cloned();
            self.cloak_allowed = cloak_allowed;
            self.turret_rot_override = turret_rot_override;
            self.aircraft_crashable = aircraft_crashable;
            self.curtain_modifiers = curtain_modifiers;
        }
    }

    pub fn script_conversion(&self) -> Option<&crate::rules::superweapon_type::DeliveryType> {
        self.convert_script.as_ref()
    }

    /// Retained nullable input; preserve presence independently of ROT.
    pub(crate) fn turret_rot_override(&self) -> Option<i32> {
        self.turret_rot_override
    }

    /// Ares conversion1004380E..10043839 selects the optional secondary ROT.
    pub fn secondary_turn_rate(&self) -> i32 {
        self.turret_rot_override.unwrap_or(self.turret_rot)
    }

    pub(crate) fn bind_script_conversion(
        &mut self,
        target: Option<&crate::rules::superweapon_type::DeliveryType>,
    ) {
        self.convert_script = target.cloned();
    }

    pub(crate) fn bind_super_weapon_techno_rules(
        &mut self,
        retained: &crate::rules::superweapon_influence::TechnoSuperWeaponRules,
    ) {
        self.designator_range = retained.designator_range;
        self.inhibitor_range = retained.inhibitor_range;
        self.hunter_seeker_ignore = retained.hunter_seeker_ignore;
        self.chronoshift = retained.chronoshift;
    }

    /// TechnoTypeExt `Chronoshift.Allow`/`.IsVehicle`/`.Crushable`.
    pub fn ares_chronoshift(&self) -> crate::rules::superweapon_influence::ChronoshiftRules {
        self.chronoshift
    }

    pub fn hunter_seeker_ignored(&self) -> bool {
        self.hunter_seeker_ignore
    }

    pub fn designator_range(&self) -> Option<i32> {
        self.designator_range
    }

    pub fn inhibitor_range(&self) -> Option<i32> {
        self.inhibitor_range
    }

    pub fn surface_conversion(
        &self,
        water: bool,
    ) -> Option<&crate::rules::superweapon_type::DeliveryType> {
        if water {
            self.convert_water.as_ref()
        } else {
            self.convert_land.as_ref()
        }
    }

    pub(crate) fn bind_surface_conversions(
        &mut self,
        water: Option<&crate::rules::superweapon_type::DeliveryType>,
        land: Option<&crate::rules::superweapon_type::DeliveryType>,
    ) {
        self.convert_water = water.cloned();
        self.convert_land = land.cloned();
    }

    /// `NoSpawnAlt=yes`.
    pub fn no_spawn_alt(&self) -> bool {
        self.no_spawn_alt
    }

    /// `SmallVisceroid=` or `LargeVisceroid=` of a VehicleType (UnitType
    /// `+0xE18`/`+0xE19`); the SHP Unit shadow refuses both
    /// (`0x00705FF3..0x00706007`, and Ares' `UnitClass_DrawSHP_DrawShadowEarlier`).
    pub fn visceroid(&self) -> bool {
        self.small_visceroid || self.large_visceroid
    }

    /// Read-only projection of the retained WaterImage pointer.
    pub fn water_image(&self) -> Option<&str> {
        self.water_image.as_deref()
    }

    pub(crate) fn bind_water_image(&mut self, image: Option<&str>) {
        self.water_image = image.map(str::to_owned);
    }

    /// Retained TechnoType+C9E; building crew admission reads this input
    /// separately from the constructed Infantry's survivor marker.
    pub const fn nominal(&self) -> bool {
        self.nominal
    }

    /// Ares `Saboteur=` ([`Self::saboteur`] field doc).
    pub const fn saboteur(&self) -> bool {
        self.saboteur
    }

    pub fn infiltration_rules(&self) -> &crate::rules::ares_infiltration::InfiltrationTypeRules {
        &self.infiltration
    }

    /// Phobos `RevealToAll.Radius=`: the radius in cells a `RevealToAll=`
    /// building's reveal passes to `UpdateSight` (`0x446816`, `0x4ADE55`), or
    /// `None` for its `Sight=`. The caller gates it on `RuleSet::phobos()`.
    pub fn reveal_to_all_radius(&self) -> Option<i32> {
        self.reveal_to_all_radius
    }

    /// Phobos `BuildingTypeExt::DeployFireDelay`: the configured gap between
    /// building deploy-fire attempts, or `None` for the native
    /// `RandomRanged(0, 2) + 14`.
    pub fn deploy_fire_delay(&self) -> Option<i32> {
        self.deploy_fire_delay
    }

    /// Phobos `BuildingClass_Mission_Unload_DeployFire` reaches its arm only
    /// when the building is neither a `GapGenerator=`, nor a `Factory=` (whose
    /// primary-factory self action owns the click). An absorber building with
    /// actual cargo runs the stock absorber arm ahead of it; other passengers
    /// and an empty `Passengers=` capacity do not block DeployFire.
    pub fn building_deploy_fire_admitted(&self) -> bool {
        self.deploy_fire && !self.gap_generator && !self.has_factory()
    }

    /// Phobos `BuildingTypeExt::NoAlphaImageOnBuildup`: the per-type answer,
    /// or `None` to inherit `[AudioVisual] NoAlphaImageOnBuildup=`.
    pub fn no_alpha_image_on_buildup(&self) -> Option<bool> {
        self.no_alpha_image_on_buildup
    }

    /// Ares `SpyEffect.RevealProduction`, which the status text asks.
    pub fn spy_reveals_production(&self) -> bool {
        self.infiltration.reveal_production
    }

    pub(crate) fn bind_infiltration_rules(
        &mut self,
        infiltration: &crate::rules::ares_infiltration::InfiltrationTypeRules,
    ) {
        self.infiltration = infiltration.clone();
    }

    /// Ares BuildingTypeExt rubble and repair keys (`rules::ares_building_type`).
    #[inline]
    pub fn building_type_ext(&self) -> &crate::rules::ares_building_type::BuildingTypeExtRules {
        &self.building_type_ext
    }

    /// Whether an engineer may enter to repair this building: when Ares is
    /// active, honors `BuildingTypeExt::EngineerRepairable` (defaulting to
    /// `Repairable=`); otherwise returns `Repairable=` directly.
    #[inline]
    pub fn is_engineer_repairable(&self, ares: bool) -> bool {
        if ares {
            self.building_type_ext.engineer_repairable(self.repairable)
        } else {
            self.repairable
        }
    }

    /// BuildingTypeExt `Fake=`, which DrawExtraInfo (Ares 10015F10, hook
    /// 0x70AA60) labels `TXT_FAKE` in place of its other texts.
    pub fn ares_fake(&self) -> bool {
        self.building_type_ext.fake()
    }

    /// BuildingTypeExt `Firestorm.Wall` (`sim::ares_firestorm`), for the
    /// client's health bar (hook `0x6F64CB`).
    pub fn ares_firestorm_wall(&self) -> bool {
        self.building_type_ext.firestorm_wall
    }

    pub(crate) fn bind_building_type_ext(
        &mut self,
        ext: &crate::rules::ares_building_type::BuildingTypeExtRules,
    ) {
        self.building_type_ext = ext.clone();
    }

    /// Ares CompleteInitialization (`1000D380`, hook 0x679CAF) over this
    /// building's final foundation; `foundation_of` resolves a BuildingType
    /// by name.
    pub(crate) fn complete_building_type_ext<'a>(
        &mut self,
        foundation_of: impl Fn(&str) -> Option<&'a crate::rules::foundation::Foundation>,
    ) {
        self.building_type_ext
            .complete_initialization(&self.id, &self.foundation, foundation_of);
    }

    /// Ares Experience.*/Promote.* (`rules::ares_veterancy`).
    pub fn ares_veterancy(&self) -> &crate::rules::ares_veterancy::VeterancyTypeRules {
        &self.veterancy
    }

    pub(crate) fn bind_ares_veterancy(
        &mut self,
        veterancy: &crate::rules::ares_veterancy::VeterancyTypeRules,
    ) {
        self.veterancy = veterancy.clone();
    }

    /// The EVA cue a promotion to veteran or elite queues, `None` silent.
    pub fn promotion_eva(&self, elite: bool) -> Option<&str> {
        self.promotion_eva[usize::from(elite)].as_deref()
    }

    pub(crate) fn bind_promotion_eva(&mut self, eva: [Option<String>; 2]) {
        self.promotion_eva = eva;
    }

    /// Ares BuildingTypeExt `LostEvaEvent`.
    pub fn lost_eva(&self) -> Option<&str> {
        self.lost_eva.as_deref()
    }

    pub(crate) fn bind_lost_eva(&mut self, eva: Option<String>) {
        self.lost_eva = eva;
    }

    /// Ares TechnoTypeExt `EnemyUIName`, the CSF label a non-allied player
    /// reads for a building of this type (BuildingClass_GetUIName, Ares.dll
    /// 10015DA0, hook 0x459ED0).
    pub fn enemy_ui_name(&self) -> Option<&str> {
        self.techno_combat.presentation().enemy_ui_name()
    }

    /// Ares BuildingTypeExt `SlamSound`: `None` keeps `[AudioVisual]
    /// BuildingSlam`, `Some(None)` silences it.
    pub fn slam_sound(&self) -> Option<Option<&str>> {
        self.building_type_ext.slam_sound()
    }

    /// Ares TechnoTypeExt `EVA.Lost` (`rules::ares_techno_type`).
    pub(crate) fn bind_unit_lost_eva(&mut self, eva: Option<String>) {
        self.techno_combat.bind_unit_lost_eva(eva);
    }

    /// Ares TechnoTypeExt `EVA.Lost`: `Some(None)` is the silent -1, `None`
    /// rules read without the EVA catalog, where Initialize's seed applies
    /// (`EVA_UnitLost` for a non-building, -1 for a building).
    pub fn unit_lost_eva(&self) -> Option<Option<&str>> {
        self.techno_combat.unit_lost_eva()
    }

    /// Ares BuildingTypeExt Academy.* (`rules::ares_veterancy`).
    pub fn academy(&self) -> &crate::rules::ares_veterancy::AcademyTypeRules {
        &self.academy
    }

    /// Ares BuildTime.*, FactoryPlant.Multiplier and cloning
    /// (`rules::ares_production`).
    pub fn ares_production(&self) -> &crate::rules::ares_production::ProductionTypeRules {
        &self.production
    }

    pub(crate) fn bind_ares_production(
        &mut self,
        production: &crate::rules::ares_production::ProductionTypeRules,
    ) {
        self.production = production.clone();
    }

    /// The type's Ares `[MouseCursors]` keys (`Cursor.Move`, `Cursor.Spy`, ...).
    pub fn ares_cursors(&self) -> &crate::rules::ares_mouse_cursor::TechnoCursors {
        &self.ares_cursors
    }

    pub(crate) fn bind_ares_cursors(
        &mut self,
        cursors: crate::rules::ares_mouse_cursor::TechnoCursors,
    ) {
        self.ares_cursors = cursors;
    }

    pub(crate) fn ares_production_mut(
        &mut self,
    ) -> &mut crate::rules::ares_production::ProductionTypeRules {
        &mut self.production
    }

    /// Whether `[General] WallBuildSpeedCoefficient=` scales this type's
    /// build time: a `Wall=` BuildingType (Time_To_Build6F4917,
    /// Select6AB8BB), with Ares only while `BuildTime.Speed` is unset
    /// (10041C6C..10041C87, 10041950).
    pub fn wall_build_speed_applies(&self) -> bool {
        self.category == ObjectCategory::Building
            && self.wall
            && self.production.build_time_speed().is_none()
    }

    pub(crate) fn bind_academy(
        &mut self,
        academy: &crate::rules::ares_veterancy::AcademyTypeRules,
    ) {
        self.academy = academy.clone();
    }

    /// The optional Ares manual-action restriction, shared by cursor and
    /// click through the existing action owner. Only a Rules read the Ares
    /// way sets it.
    pub const fn no_manual_fire(&self) -> bool {
        self.no_manual_fire
    }

    /// Ares TechnoTypeExt+4C5 `NoManualUnload` (`rules::ares_techno_type`);
    /// false unless the Rules are read the Ares way.
    pub fn no_manual_unload(&self) -> bool {
        self.techno_combat.movement().no_manual_unload()
    }

    /// Optional Ares tracking override (reader1003F47C, constructor1003CF8E).
    pub const fn keep_alive(&self) -> Option<bool> {
        self.keep_alive
    }

    /// BuiltAt BuildingTypes ordinals, bound at each reached TechnoType read.
    /// An empty list leaves the source factory unspecified; duplicates are kept.
    pub fn built_at(&self) -> &[i32] {
        self.factory_owners.built_at()
    }

    /// BuildingExt+126: source factory only admits an explicit BuiltAt match.
    pub fn factory_explicit_only(&self) -> bool {
        self.explicit_factory.explicit_only()
    }

    /// Allowed original factory Countries in native list order, duplicates kept.
    pub fn factory_owners(&self) -> &[crate::rules::ruleset::CountryIdx] {
        self.factory_owners.allowed()
    }

    /// Countries excluded for the same candidate that satisfies FactoryOwners.
    pub fn forbidden_factory_owners(&self) -> &[crate::rules::ruleset::CountryIdx] {
        self.factory_owners.forbidden()
    }

    /// TypeExt+320: HaveAllPlans followed by Permanent writes the same field.
    pub fn factory_owners_permanent(&self) -> bool {
        self.factory_owners.permanent()
    }

    /// Independent TypeExt+321: a live building supplies all factory categories.
    pub fn factory_has_all_plans(&self) -> bool {
        self.factory_owners.has_all_plans()
    }

    /// Retained custom palette request; the asset loader remains responsible
    /// for resolving it. Empty ART Palette reads retain this name (717820).
    pub fn custom_palette_name(&self) -> Option<&str> {
        self.custom_palette.as_deref()
    }

    pub(crate) fn project_custom_palette(&mut self, name: Option<&str>) {
        self.custom_palette = name.map(str::to_owned);
    }

    pub(crate) fn project_factory_owners(
        &mut self,
        state: &crate::rules::native_processing::AresFactoryOwners,
    ) {
        self.factory_owners.clone_from(state);
    }

    pub(crate) fn factory_owners_hash_state(&self) -> impl std::hash::Hash + '_ {
        (&self.factory_owners, &self.explicit_factory)
    }

    pub(crate) fn project_explicit_factory(
        &mut self,
        state: &crate::rules::native_processing::AresExplicitFactory,
    ) {
        self.explicit_factory.clone_from(state);
    }

    #[inline]
    pub fn armor_id(&self) -> crate::rules::armor::ArmorId {
        self.armor_id
    }

    pub(crate) fn bind_armor(&mut self, armor: crate::rules::armor::ArmorId) {
        self.armor_id = armor;
    }

    /// Phobos `ShieldType=`: the bound `[ShieldTypes]` entry name.
    pub fn shield_type(&self) -> Option<&str> {
        self.shield_type.as_deref()
    }

    /// Phobos `TechnoTypeExt::ImmuneToCrit`.
    pub fn immune_to_crit(&self) -> bool {
        self.immune_to_crit
    }

    /// Phobos `Explodes.KillPassengers`: the type's value, else `[General]`,
    /// default true. Only a game with Phobos switched on reads it; stock rules
    /// and a game with Phobos off always kill the passengers.
    pub fn explodes_kill_passengers(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        !rules.phobos()
            || self
                .phobos_explodes_kill_passengers
                .unwrap_or(rules.general.explodes_kill_passengers)
    }

    /// Phobos `Explodes.DuringBuildup`: the building's value, else `[General]`,
    /// default true. Only a game with Phobos switched on reads it.
    pub fn explodes_during_buildup(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        !rules.phobos()
            || self
                .phobos_explodes_during_buildup
                .unwrap_or(rules.general.explodes_during_buildup)
    }

    /// Phobos `BuildingTypeExt::SellBuildupLength`: the number of buildup
    /// frames an archive-less `UndeploysInto=` sale plays before it becomes
    /// ready. The stock answer is 23; a game with Phobos off keeps it.
    pub fn sell_buildup_length(&self, rules: &crate::rules::ruleset::RuleSet) -> i32 {
        if rules.phobos() {
            self.phobos_sell_buildup_length.unwrap_or(23)
        } else {
            23
        }
    }

    /// Phobos `Parasite.AllowWaterExit`: the type's value, else `[General]`'s.
    /// `None` keeps the original release rule, the type's `Naval=` byte. Only
    /// a game with Phobos switched on reads it.
    pub fn parasite_allow_water_exit(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Option<bool> {
        if !rules.phobos() {
            return None;
        }
        self.phobos_parasite_allow_water_exit
            .or(rules.general.parasite_allow_water_exit)
    }

    /// Phobos `BuildingRadioLink.SyncOwner`: the type's nullable value, else
    /// `[General]`'s. True keeps the stock take-along. Only a game with Phobos
    /// switched on reads the key; the stock answer is true.
    pub fn building_radio_link_sync_owner(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        if !rules.phobos() {
            return true;
        }
        self.phobos_building_radio_link_sync_owner
            .unwrap_or(rules.general.phobos_building_radio_link_sync_owner)
    }

    /// Phobos `TiltsWhenCrushes.Vehicles`: the type's value, else the stock
    /// `TiltsWhenCrushes=` byte. Only a game with Phobos switched on reads the
    /// Phobos key; without it the stock byte answers as before.
    pub fn tilts_when_crushes_vehicles(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        if !rules.phobos() {
            return self.tilts_when_crushes;
        }
        self.phobos_tilts_when_crushes_vehicles
            .unwrap_or(self.tilts_when_crushes)
    }

    /// Phobos `TiltsWhenCrushes.Overlays`: the type's value, else the stock
    /// `TiltsWhenCrushes=` byte.
    pub fn tilts_when_crushes_overlays(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        if !rules.phobos() {
            return self.tilts_when_crushes;
        }
        self.phobos_tilts_when_crushes_overlays
            .unwrap_or(self.tilts_when_crushes)
    }

    /// Phobos `CrushForwardTiltPerFrame`: the authored rate, else the stock
    /// `-0.02` for a Ship crushing an overlay and `-0.050000001` otherwise.
    /// A non-finite authored value keeps the stock answer.
    pub fn crush_forward_tilt_per_frame(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay: bool,
        ship: bool,
    ) -> f32 {
        if rules.phobos()
            && let Some(value) = self.phobos_crush_forward_tilt_per_frame
            && value.is_finite()
        {
            let rate = value as f32;
            if rate.is_finite() {
                return rate;
            }
        }
        if overlay && ship {
            f32::from_bits(0xbca3_d70a)
        } else {
            f32::from_bits(0xbd4c_cccd)
        }
    }

    /// Phobos `CrushOverlayExtraForwardTilt`: the authored rate, else the
    /// stock `+0.02`. A non-finite authored value keeps the stock answer.
    pub fn crush_overlay_extra_forward_tilt(&self, rules: &crate::rules::ruleset::RuleSet) -> f32 {
        if rules.phobos()
            && let Some(value) = self.phobos_crush_overlay_extra_forward_tilt
            && value.is_finite()
        {
            let rate = value as f32;
            if rate.is_finite() {
                return rate;
            }
        }
        f32::from_bits(0x3ca3_d70a)
    }

    /// Phobos `CrushSlowdownMultiplier`: the type's value, else `[General]`,
    /// else the stock `0.2`. A negative or non-finite authored value is
    /// refused (keeps the fallback) so bad map data cannot invert speed.
    pub fn crush_slowdown_multiplier(&self, rules: &crate::rules::ruleset::RuleSet) -> f64 {
        let value = if rules.phobos() {
            self.phobos_crush_slowdown_multiplier
                .or(rules.general.crush_slowdown_multiplier)
        } else {
            None
        };
        value
            .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
            .unwrap_or(0.2)
    }

    /// Phobos `SkipCrushSlowdown`: the type's value, else `[General]`, else
    /// false. Only a game with Phobos switched on reads the keys.
    pub fn skip_crush_slowdown(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        if !rules.phobos() {
            return false;
        }
        self.phobos_skip_crush_slowdown
            .or(rules.general.skip_crush_slowdown)
            .unwrap_or(false)
    }

    /// Whether this type takes the Phobos no-queue passenger entry path.
    /// Buildings use `[General] NoQueueUpToEnter.Buildings` (inheriting
    /// `NoQueueUpToEnter`) before the type override; every other techno type
    /// inherits `[General] NoQueueUpToEnter` directly. Ares tunnels are not
    /// consulted here: the feature leaves tunnel buildings on their stock
    /// path.
    pub fn phobos_no_queue_up_to_enter(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        if !rules.phobos() {
            return false;
        }
        let general = &rules.general;
        let fallback = if self.category == ObjectCategory::Building {
            general
                .phobos_no_queue_up_to_enter_buildings
                .unwrap_or(general.phobos_no_queue_up_to_enter)
        } else {
            general.phobos_no_queue_up_to_enter
        };
        self.phobos_no_queue_up_to_enter.unwrap_or(fallback)
    }

    /// Whether this type takes the Phobos no-queue unloading path. The
    /// building fallback is `NoQueueUpToUnload.Buildings`, which inherits
    /// `NoQueueUpToUnload`.
    pub fn phobos_no_queue_up_to_unload(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        if !rules.phobos() {
            return false;
        }
        let general = &rules.general;
        let fallback = if self.category == ObjectCategory::Building {
            general
                .phobos_no_queue_up_to_unload_buildings
                .unwrap_or(general.phobos_no_queue_up_to_unload)
        } else {
            general.phobos_no_queue_up_to_unload
        };
        self.phobos_no_queue_up_to_unload.unwrap_or(fallback)
    }

    /// Phobos `NoQueueUpToEnter.BoardDistance`: the transport's square
    /// lepton boarding radius, inheriting `[General]`'s default 384.
    pub fn phobos_no_queue_board_distance(&self, rules: &crate::rules::ruleset::RuleSet) -> i32 {
        if rules.phobos() {
            self.phobos_no_queue_up_to_enter_board_distance
                .unwrap_or(rules.general.phobos_no_queue_up_to_enter_board_distance)
        } else {
            384
        }
    }

    /// Phobos `TechnoTypeExt::VeteranCritChance`; `None` inherits
    /// `[General] VeteranCritChance`.
    pub fn veteran_crit_chance(&self) -> Option<f64> {
        self.veteran_crit_chance
    }

    /// Phobos `TechnoTypeExt::VeteranRange`; `None` inherits
    /// `[General] VeteranRange`.
    pub fn veteran_range(&self) -> Option<f64> {
        self.veteran_range
    }

    /// Phobos extension rank abilities (`ReadAdditionalAbilities`).
    #[inline]
    pub fn phobos_abilities(&self) -> &crate::rules::phobos_crit::PhobosAbilityFlags {
        &self.phobos_abilities
    }

    /// Phobos `DigitalDisplayTypes=`, in authored list order.
    pub fn digital_display_types(&self) -> &[String] {
        &self.digital_display_types
    }

    /// Phobos `PassengerDeletion.*`; `None` when the merged section configures
    /// no positive rate.
    pub fn phobos_passenger_deletion(
        &self,
    ) -> Option<&crate::rules::phobos_passenger_deletion::PassengerDeletionSettings> {
        self.phobos_passenger_deletion.as_ref()
    }

    /// Phobos `AutoDeath.*`; `Behavior=` absent disables the mechanism.
    #[inline]
    pub fn phobos_auto_death(&self) -> &crate::rules::phobos_auto_death::AutoDeathTypeSettings {
        &self.phobos_auto_death
    }

    /// Phobos `HealthBar.Permanent=`.
    pub fn health_bar_permanent(&self) -> bool {
        self.health_bar_permanent
    }

    /// Phobos `HealthBar.Hide=`.
    pub fn health_bar_hide(&self) -> bool {
        self.health_bar_hide
    }

    /// Resolved Kratos `HealthText.*` settings for this type.
    pub fn kratos_health_text(&self) -> &crate::rules::kratos_health_text::HealthTextData {
        &self.kratos_health_text
    }

    /// Kratos `BuildingRange.*` for this type (buildings only; other
    /// categories hold the defaults).
    pub fn kratos_building_range(
        &self,
    ) -> &crate::rules::kratos_building_range::KratosBuildingRangeData {
        &self.kratos_building_range
    }

    /// Kratos `AircraftAttitude.*` for this type (aircraft only; other
    /// categories hold the defaults).
    pub fn kratos_aircraft_attitude(
        &self,
    ) -> &crate::rules::kratos_aircraft_attitude::KratosAircraftAttitudeData {
        &self.kratos_aircraft_attitude
    }

    /// Phobos `HealthBar.HidePips=`.
    pub fn health_bar_hide_pips(&self) -> bool {
        self.health_bar_hide_pips
    }

    /// Phobos `HealthBar.Permanent.PipScale=`.
    pub fn health_bar_permanent_pip_scale(&self) -> bool {
        self.health_bar_permanent_pip_scale
    }
    /// Phobos `AttachEffect.AttachTypes`, in authored list order.
    pub fn attach_effect_attach_types(&self) -> &[String] {
        &self.attach_effect_attach_types
    }

    /// Phobos `AttachEffect.DurationOverrides`, paired by index with
    /// [`Self::attach_effect_attach_types`]; the last value covers the rest.
    pub fn attach_effect_duration_overrides(&self) -> &[i32] {
        &self.attach_effect_duration_overrides
    }

    /// Phobos `AttachEffect.Delays`, paired by index with
    /// [`Self::attach_effect_attach_types`].
    pub fn attach_effect_delays(&self) -> &[i32] {
        &self.attach_effect_delays
    }

    /// Phobos `AttachEffect.InitialDelays`, paired by index with
    /// [`Self::attach_effect_attach_types`].
    pub fn attach_effect_initial_delays(&self) -> &[i32] {
        &self.attach_effect_initial_delays
    }

    /// Phobos `AttachEffect.RecreationDelays`, paired by index with
    /// [`Self::attach_effect_attach_types`].
    pub fn attach_effect_recreation_delays(&self) -> &[i32] {
        &self.attach_effect_recreation_delays
    }

    /// Phobos `DigitalDisplay.Disable=`.
    pub fn digital_display_disable(&self) -> bool {
        self.digital_display_disable
    }

    /// Phobos `TechnoTypeExt::OpenTopped_UseTransportRangeModifiers`;
    /// `None` inherits `[General] OpenTopped.UseTransportRangeModifiers`.
    pub fn open_topped_use_transport_range_modifiers(&self) -> Option<bool> {
        self.open_topped_use_transport_range_modifiers
    }

    /// Phobos `TechnoTypeExt::OpenTopped_CheckTransportDisableWeapons`;
    /// `None` inherits `[General] OpenTopped.CheckTransportDisableWeapons`.
    pub fn open_topped_check_transport_disable_weapons(&self) -> Option<bool> {
        self.open_topped_check_transport_disable_weapons
    }

    /// Phobos `BuildingTypeExt::BuildingOccupyDamageMult`; `None` inherits
    /// `[CombatDamage] OccupyDamageMultiplier=`.
    pub fn occupy_damage_multiplier(&self) -> Option<f32> {
        self.occupy_damage_multiplier
    }

    /// Phobos `BuildingTypeExt::BuildingBunkerDamageMult`; `None` inherits
    /// `[CombatDamage] BunkerDamageMultiplier=`.
    pub fn bunker_damage_multiplier(&self) -> Option<f32> {
        self.bunker_damage_multiplier
    }

    /// Phobos `BuildingTypeExt::BuildingOccupyROFMult`; `None` inherits
    /// `[CombatDamage] OccupyROFMultiplier=`.
    pub fn occupy_rof_multiplier(&self) -> Option<f32> {
        self.occupy_rof_multiplier
    }

    /// Phobos `BuildingTypeExt::BuildingBunkerROFMult`; `None` inherits
    /// `[CombatDamage] BunkerROFMultiplier=`.
    pub fn bunker_rof_multiplier(&self) -> Option<f32> {
        self.bunker_rof_multiplier
    }

    /// Phobos `BuildingTypeExt::BunkerWallsUpSound`; `None` inherits
    /// `[AudioVisual] BunkerWallsUpSound=`.
    /// `Some(None)` explicitly silences the cue.
    pub fn bunker_walls_up_sound(&self) -> Option<Option<&str>> {
        self.bunker_walls_up_sound
            .as_ref()
            .map(|cue| cue.as_deref())
    }

    /// Phobos `BuildingTypeExt::BunkerWallsDownSound`; `None` inherits
    /// `[AudioVisual] BunkerWallsDownSound=`.
    /// `Some(None)` explicitly silences the cue.
    pub fn bunker_walls_down_sound(&self) -> Option<Option<&str>> {
        self.bunker_walls_down_sound
            .as_ref()
            .map(|cue| cue.as_deref())
    }

    /// Phobos `TechnoTypeExt::OpenTopped_DamageMultiplier`; `None` inherits
    /// `[CombatDamage] OpenToppedDamageMultiplier=`.
    pub fn open_topped_damage_multiplier(&self) -> Option<f32> {
        self.open_topped_damage_multiplier
    }

    /// Phobos `TechnoTypeExt::OpenTransport_DamageMultiplier`; `None` inherits
    /// `[CombatDamage] OpenTransport.DamageMultiplier=`.
    pub fn open_transport_damage_multiplier(&self) -> Option<f32> {
        self.open_transport_damage_multiplier
    }

    /// Phobos `TechnoTypeExt::ReloadInTransport`.
    pub fn reload_in_transport(&self) -> Option<bool> {
        self.reload_in_transport
    }

    /// Phobos `TechnoTypeExt::OpenTopped_RangeBonus`.
    pub fn open_topped_range_bonus(&self) -> Option<i32> {
        self.open_topped_range_bonus
    }

    /// Phobos `TechnoTypeExt::OpenTopped_WarpDistance`.
    pub fn open_topped_warp_distance(&self) -> Option<i32> {
        self.open_topped_warp_distance
    }

    /// Phobos `TechnoTypeExt::OpenTopped_IgnoreRangefinding`.
    pub fn open_topped_ignore_rangefinding(&self) -> Option<bool> {
        self.open_topped_ignore_rangefinding
    }

    /// Phobos `TechnoTypeExt::OpenTopped_AllowFiringIfDeactivated`.
    pub fn open_topped_allow_firing_if_deactivated(&self) -> Option<bool> {
        self.open_topped_allow_firing_if_deactivated
    }

    /// Phobos `TechnoTypeExt::OpenTopped_AllowFiringIfAttackedByLocomotor`.
    pub fn open_topped_allow_firing_if_attacked_by_locomotor(&self) -> Option<bool> {
        self.open_topped_allow_firing_if_attacked_by_locomotor
    }

    /// Phobos `TechnoTypeExt::OpenTopped_ShareTransportTarget`.
    pub fn open_topped_share_transport_target(&self) -> Option<bool> {
        self.open_topped_share_transport_target
    }

    /// Phobos `TechnoTypeExt::OpenTopped_DecloakToFire`.
    pub fn open_topped_decloak_to_fire(&self) -> Option<bool> {
        self.open_topped_decloak_to_fire
    }

    /// Phobos `TechnoTypeExt::OpenTransport_RangeBonus`.
    pub fn open_transport_range_bonus(&self) -> Option<i32> {
        self.open_transport_range_bonus
    }

    /// Phobos `TechnoTypeExt::Ammo_Shared`.
    pub fn ammo_shared(&self) -> bool {
        self.ammo_shared
    }

    /// Phobos `TechnoTypeExt::Ammo_Shared_Group`, default `-1` (wildcard).
    pub fn ammo_shared_group(&self) -> i32 {
        self.ammo_shared_group.unwrap_or(-1)
    }

    /// Phobos `TechnoTypeExt::Passengers_SyncOwner`.
    pub fn passengers_sync_owner(&self) -> Option<bool> {
        self.passengers_sync_owner
    }

    /// Phobos `TechnoTypeExt::Passengers_SyncOwner_RevertOnExit`.
    pub fn passengers_sync_owner_revert_on_exit(&self) -> Option<bool> {
        self.passengers_sync_owner_revert_on_exit
    }

    /// Phobos `DigitalDisplay.Health.FakeAtDisguise=`, `None` when inheriting.
    pub fn digital_display_health_fake_at_disguise(&self) -> Option<bool> {
        self.digital_display_health_fake_at_disguise
    }

    /// Phobos `PlacementPreview=` (per building type).
    pub fn placement_preview(&self) -> bool {
        self.placement_preview
    }

    /// Phobos `PlacementPreview.Shape=`.
    pub fn placement_preview_shape(&self) -> Option<&str> {
        self.placement_preview_shape.as_deref()
    }

    /// Phobos `PlacementPreview.ShapeFrame=`.
    pub fn placement_preview_shape_frame(&self) -> Option<i32> {
        self.placement_preview_shape_frame
    }

    /// Phobos `PlacementPreview.Offset=` in leptons.
    pub fn placement_preview_offset(&self) -> [i32; 3] {
        self.placement_preview_offset
    }

    /// Phobos `PlacementPreview.Remap=`.
    pub fn placement_preview_remap(&self) -> bool {
        self.placement_preview_remap
    }

    /// Phobos `PlacementPreview.Palette=`.
    pub fn placement_preview_palette(&self) -> Option<&str> {
        self.placement_preview_palette.as_deref()
    }

    /// Phobos `PlacementPreview.Translucency=`; `None` inherits the global.
    pub fn placement_preview_translucency(
        &self,
    ) -> Option<crate::rules::phobos_placement_preview::Translucency> {
        self.placement_preview_translucency
    }

    /// Phobos `StartFacing=`; `None` inherits `[General] BuildingStartFacing=`.
    pub fn start_facing(&self) -> Option<i32> {
        self.start_facing
    }

    /// Phobos `StartFacing.Random=`; `None` inherits the rules global.
    pub fn start_facing_random(&self) -> Option<bool> {
        self.start_facing_random
    }

    /// Phobos `GuardRetryDelay=`; `None` inherits
    /// `[General] BuildingGuardRetryDelay=`, then the stock AARate delay.
    pub const fn guard_retry_delay(&self) -> Option<PartialIntPair> {
        self.guard_retry_delay
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_guard_retry_delay_for_test(&mut self, delay: Option<PartialIntPair>) {
        self.guard_retry_delay = delay;
    }

    /// Native fixed-ART ShadowIndex, retained by the ordered Type reader.
    pub const fn voxel_shadow_index(&self) -> i32 {
        self.voxel_shadow_index
    }

    pub fn set_voxel_shadow_index(&mut self, index: i32) {
        self.voxel_shadow_index = index;
    }

    /// Type+C95 also selects Fly's flat shadow-matrix arm (4CFB4B).
    pub const fn is_dropship(&self) -> bool {
        self.is_dropship
    }

    /// Phobos `AircraftTypeExt::LandingAnim`, unset when the key is absent or
    /// cleared by `<default>`/`none`.
    pub fn landing_anim(&self) -> Option<&str> {
        self.landing_anim.as_deref()
    }

    /// Phobos `TechnoTypeExt::CrashSpin.Multiplier` (hook `0x4DECBB`); 1.0
    /// keeps retail and a non-positive value skips the crash spin block.
    pub const fn crash_spin_multiplier(&self) -> f32 {
        self.crash_spin_multiplier
    }

    /// Phobos `TechnoTypeExt::ApproachTarget_PursuitTarget`.
    pub const fn approach_target_pursuit_target(&self) -> bool {
        self.approach_target_pursuit_target
    }

    /// Phobos `TechnoTypeExt::ApproachTarget_StopWhenInRange`; `None`
    /// inherits `[General] ApproachTarget.StopWhenInRange=`.
    pub const fn approach_target_stop_when_in_range(&self) -> Option<bool> {
        self.approach_target_stop_when_in_range
    }

    /// Phobos `InfantryTypeExt::InfantryAutoDeploy`, unset when the key is
    /// absent.
    pub const fn infantry_auto_deploy(&self) -> Option<bool> {
        self.infantry_auto_deploy
    }

    /// Phobos `InfantryTypeExt::ProneSpeed`, unset when the key is absent.
    pub(crate) const fn prone_speed(&self) -> Option<f64> {
        self.prone_speed
    }

    /// Phobos `InfantryTypeExt::SecondaryFireSequenceLandOnly`, the ART key of
    /// the Image section; unset when neither that section nor an earlier pass
    /// set it.
    pub const fn secondary_fire_sequence_land_only(&self) -> Option<bool> {
        self.secondary_fire_sequence_land_only
    }

    /// Phobos ART `OnlyUseLandSequences=` for this infantry image.
    pub const fn only_use_land_sequences(&self) -> Option<bool> {
        self.only_use_land_sequences
    }

    /// Phobos `InfantryTypeExt::GetSimpleFLH`: the prone/deployed muzzle
    /// coordinate for weapon slot 0 or 1, preferring deployed over crawling.
    pub fn infantry_state_flh(&self, weapon_index: i32, deployed: bool, crawling: bool) -> Option<Flh> {
        let flh = if deployed {
            match weapon_index {
                0 => self.deployed_primary_fire_flh,
                1 => self.deployed_secondary_fire_flh,
                _ => None,
            }
        } else if crawling {
            match weapon_index {
                0 => self.prone_primary_fire_flh,
                1 => self.prone_secondary_fire_flh,
                _ => None,
            }
        } else {
            None
        }?;
        Some(Flh::from(flh))
    }

    /// Phobos `TechnoExt::GetBurstFLH`'s Prone/Deployed tables. A state table
    /// replaces the regular `Burst.FLH` table for that posture even when empty.
    pub fn infantry_state_bursts_present(&self) -> bool {
        self.weapon_offsets.infantry_state_bursts_present()
    }

    pub fn prone_primary_fire_flh_raw(&self) -> Option<[i32; 3]> {
        self.weapon_offsets.prone_primary_fire_flh()
    }

    pub fn prone_secondary_fire_flh_raw(&self) -> Option<[i32; 3]> {
        self.weapon_offsets.prone_secondary_fire_flh()
    }

    pub fn deployed_primary_fire_flh_raw(&self) -> Option<[i32; 3]> {
        self.weapon_offsets.deployed_primary_fire_flh()
    }

    pub fn deployed_secondary_fire_flh_raw(&self) -> Option<[i32; 3]> {
        self.weapon_offsets.deployed_secondary_fire_flh()
    }

    pub fn infantry_state_burst_flh(
        &self,
        weapon_index: i32,
        use_elite: bool,
        burst_index: i32,
        deployed: bool,
        crawling: bool,
    ) -> Option<Flh> {
        self.weapon_offsets.infantry_state_burst_flh(
            weapon_index,
            use_elite,
            burst_index,
            deployed,
            crawling,
        )
    }

    pub fn infantry_state_burst_entries(
        &self,
    ) -> (
        &[(usize, usize, [i32; 3])],
        &[(usize, usize, [i32; 3])],
        &[(usize, usize, [i32; 3])],
        &[(usize, usize, [i32; 3])],
    ) {
        self.weapon_offsets.infantry_state_burst_entries()
    }

    pub fn slaved_owner_when_master_killed(&self) -> crate::rules::object_type::SlaveChangeOwnerType {
        self.slaved_owner_when_master_killed
    }

    pub fn slaved_free_sound(&self) -> Option<&str> {
        self.slaved_free_sound.as_deref()
    }

    pub fn not_human_random_death_sequence(&self) -> Option<bool> {
        self.not_human_random_death_sequence
    }

    pub fn convert_deploy(&self) -> Option<&str> {
        self.convert_deploy.as_deref()
    }

    pub fn convert_undeploy(&self) -> Option<&str> {
        self.convert_undeploy.as_deref()
    }

    /// Phobos `UnitTypeExt::DamagedSpeed`, unset when the key is absent.
    #[inline]
    pub(crate) const fn damaged_speed(&self) -> Option<NativeF64Bits> {
        self.damaged_speed
    }

    /// Phobos `UnitTypeExt::Sinkable`, unset when the key is absent.
    pub const fn sinkable(&self) -> Option<bool> {
        self.sinkable
    }

    /// Phobos `UnitTypeExt::SinkSpeed`, unset when the key is absent.
    pub const fn sink_speed(&self) -> Option<i32> {
        self.sink_speed
    }

    /// Phobos `UnitTypeExt::Sinkable_SquidGrab`, unset when the key is absent.
    pub const fn sinkable_squid_grab(&self) -> Option<bool> {
        self.sinkable_squid_grab
    }

    /// Test fixture for a Phobos sink key that is normally INI-only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_phobos_sinking_for_test(
        &mut self,
        sinkable: Option<bool>,
        sink_speed: Option<i32>,
        sinkable_squid_grab: Option<bool>,
    ) {
        self.sinkable = sinkable;
        self.sink_speed = sink_speed;
        self.sinkable_squid_grab = sinkable_squid_grab;
    }

    /// Phobos `AircraftTypeExt::FlyNoWobbles`, unset when the key is absent.
    pub(crate) const fn fly_no_wobbles(&self) -> Option<bool> {
        self.fly_no_wobbles
    }

    /// Phobos `AircraftTypeExt::FiringForceScatter`, unset when the key is
    /// absent.
    pub(crate) const fn firing_force_scatter(&self) -> Option<bool> {
        self.firing_force_scatter
    }

    /// Phobos `AircraftTypeExt::IsALoaner`, unset when the key is absent.
    pub const fn phobos_is_a_loaner(&self) -> Option<bool> {
        self.phobos_is_a_loaner
    }

    /// The authored Phobos `BuildingTypeExt::ConsideredVehicle`; `None` keeps
    /// the stock 1x1-with-`UndeploysInto` answer.
    pub const fn phobos_considered_vehicle(&self) -> Option<bool> {
        self.phobos_considered_vehicle
    }

    /// Phobos `TechnoTypeExt::LaserTargetColor`, unset when the key is absent.
    pub const fn laser_target_color(&self) -> Option<i32> {
        self.laser_target_color
    }

    /// Phobos `TechnoTypeExt::AirstrikeLineColor`, unset when the key is absent.
    pub const fn airstrike_line_color(&self) -> Option<[u8; 3]> {
        self.airstrike_line_color
    }

    pub const fn building_light(&self) -> crate::rules::building_light::BuildingLightRules {
        self.building_light
    }

    pub(crate) fn project_building_light(
        &mut self,
        light: crate::rules::building_light::BuildingLightRules,
    ) {
        self.building_light = light;
    }

    pub fn building_upgrade(&self) -> &crate::rules::building_upgrade::BuildingUpgradeRules {
        &self.building_upgrade
    }

    pub(crate) fn project_building_upgrade(
        &mut self,
        upgrade: crate::rules::building_upgrade::BuildingUpgradeRules,
    ) {
        self.building_upgrade = upgrade;
    }

    pub const fn carries_crate(&self) -> bool {
        self.carries_crate
    }

    pub const fn has_radial_indicator(&self) -> bool {
        self.has_radial_indicator
    }

    pub const fn concentric_radial_indicator(&self) -> bool {
        self.concentric_radial_indicator
    }

    /// Phobos registers a building as a power plant enhancer only when its
    /// `PowerPlantEnhancer.AffectTypes` list is non-empty and its `Amount` or
    /// `Factor` actually changes the output (`src/Ext/Building/Hooks.cpp`:
    /// Unlimbo `0x441553`, SetOwningHouse `0x449197`).
    pub fn is_power_plant_enhancer(&self) -> bool {
        !self.power_plant_enhancer_affect_types.is_empty()
            && (self.power_plant_enhancer_amount != 0 || self.power_plant_enhancer_factor != 1.0)
    }

    /// Whether this enhancer's `PowerPlantEnhancer.AffectTypes` list names
    /// `target_type` (case-insensitive, like `BuildingTypeClass::Find`).
    pub fn power_plant_enhancer_enhances(&self, target_type: &str) -> bool {
        self.power_plant_enhancer_affect_types
            .iter()
            .any(|name| name.eq_ignore_ascii_case(target_type))
    }

    /// The retained `PowerPlantEnhancer.AffectTypes` names, in INI order.
    pub fn power_plant_enhancer_affect_types(&self) -> &[String] {
        &self.power_plant_enhancer_affect_types
    }

    /// `PowerPlantEnhancer.Range` in leptons (`Valueable<Leptons>`); 0
    /// disables the ring.
    pub const fn power_plant_enhancer_range(&self) -> i32 {
        self.power_plant_enhancer_range
    }

    pub const fn power_plant_enhancer_amount(&self) -> i32 {
        self.power_plant_enhancer_amount
    }

    pub const fn power_plant_enhancer_factor(&self) -> f32 {
        self.power_plant_enhancer_factor
    }

    /// Signed `PowerPlantEnhancer.MaxCount`; a non-positive value means no
    /// per-type limit.
    pub const fn power_plant_enhancer_max_count(&self) -> i32 {
        self.power_plant_enhancer_max_count
    }

    /// `PowerPlant.DamageFactor`, the multiplier on the health-driven output
    /// loss; 1.0 is the stock curve.
    pub const fn power_plant_damage_factor(&self) -> f64 {
        self.power_plant_damage_factor
    }

    /// Phobos `ExcludeFromMultipleFactoryBonus=`.
    pub const fn exclude_from_multiple_factory_bonus(&self) -> bool {
        self.exclude_from_multiple_factory_bonus
    }

    /// Phobos `FactoryPlant.AllowTypes=`, in authored order.
    pub fn factory_plant_allow_types(&self) -> &[String] {
        &self.factory_plant_allow_types
    }

    /// Phobos `FactoryPlant.DisallowTypes=`, in authored order.
    pub fn factory_plant_disallow_types(&self) -> &[String] {
        &self.factory_plant_disallow_types
    }

    /// Phobos `FactoryPlant.MaxCount=`; a negative value means no per-type
    /// limit.
    pub const fn factory_plant_max_count(&self) -> i32 {
        self.factory_plant_max_count
    }

    /// Building GetSensorRange4566B0. The caller supplies retained+268 and
    /// GetCurrentWeapon70E1A0's resolved range; Option already represents the
    /// null WeaponStruct/WeaponType test70E240. No General.GapRadius fallback.
    /// `ares` is [`RuleSet::ares`](crate::rules::ruleset::RuleSet::ares).
    ///
    /// NPATCH deviation (issue #2930, NPExt bug-fix changelog item 53): under
    /// NPatch `SensorArray=` is out of the ring-radius choice, so a plain
    /// sensor array falls through to the weapon-range arm instead of drawing
    /// `CloakRadiusInCells=`; the cloak-generator arm stays native.
    pub fn building_sensor_range(
        &self,
        gap_supercharged: bool,
        weapon_range: Option<i32>,
        ares: bool,
        npatch: bool,
    ) -> i32 {
        // Ares BuildingClass_GetRangeOfRadial_Radius (10048E60, hook
        // 0x4566B0) answers a set RadialIndicatorRadius at the entry.
        if ares && let Some(radius) = self.techno_combat.presentation().radial_indicator_radius() {
            return radius;
        }
        if self.psychic_detection_radius > 0 {
            self.psychic_detection_radius
        } else if self.gap_generator {
            if gap_supercharged {
                self.super_gap_radius_in_cells
            } else {
                self.gap_radius_in_cells
            }
        } else if ares && self.sensor_array {
            // Ares GetRangeOfRadial_SensorArray10016D30 (hook4566F9) shows
            // the SensorsSight the array deposits.
            i32::from(self.sensors_sight)
        } else if (self.sensor_array && !npatch) || self.cloak_generator {
            i32::from(self.cloak_radius_in_cells)
        } else {
            weapon_range
                .filter(|range| *range > 0)
                .map_or(0, |range| range / 256)
        }
    }

    /// Ares ObjectClass_DrawRadialIndicator (10049A70, hook 0x0041BE80): the
    /// ring radius in cells of a Techno that is no Building. A set
    /// RadialIndicatorRadius wins, a GapGenerator shows GapRadiusInCells, and
    /// any other type shows its current weapon's range (vt+0x3F4) in whole
    /// cells (`Range >> 8`). Zero or less draws nothing.
    pub fn ares_techno_radial_radius(&self, weapon_range: Option<i32>) -> i32 {
        if let Some(radius) = self.techno_combat.presentation().radial_indicator_radius() {
            radius
        } else if self.gap_generator {
            self.gap_radius_in_cells
        } else {
            weapon_range
                .filter(|range| *range > 0)
                .map_or(0, |range| range >> 8)
        }
    }

    pub const fn attacks_friendlies(&self) -> bool {
        self.attack_friendlies
    }

    /// Signed PipWrap configuration, before the draw caller's division.
    pub const fn pip_wrap(&self) -> i32 {
        self.pip_wrap
    }

    /// Phobos `TechnoTypeExt::AmmoPipFrame=` (PIPS2 frame, default 13).
    pub const fn ammo_pip_frame(&self) -> i32 {
        self.ammo_pip_frame
    }

    /// Phobos `TechnoTypeExt::EmptyAmmoPipFrame=` (PIPS2 frame, default -1;
    /// negative draws no empty slot).
    pub const fn empty_ammo_pip_frame(&self) -> i32 {
        self.empty_ammo_pip_frame
    }

    /// Phobos `TechnoTypeExt::AmmoPipWrapStartFrame=` (default 14).
    pub const fn ammo_pip_wrap_start_frame(&self) -> i32 {
        self.ammo_pip_wrap_start_frame
    }

    /// Phobos `TechnoTypeExt::AmmoPipSize=`, `None` for the global size.
    pub const fn ammo_pip_size(&self) -> Option<[i32; 2]> {
        self.ammo_pip_size
    }

    /// Phobos `TechnoTypeExt::AmmoPipOffset=` in pixels (default `0,0`).
    pub const fn ammo_pip_offset(&self) -> [i32; 2] {
        self.ammo_pip_offset
    }

    /// Phobos `TechnoTypeExt::ShowSpawnsPips=` (default true).
    pub const fn show_spawns_pips(&self) -> bool {
        self.show_spawns_pips
    }

    /// Phobos `TechnoTypeExt::SpawnsPipFrame=` (default 1).
    pub const fn spawns_pip_frame(&self) -> i32 {
        self.spawns_pip_frame
    }

    /// Phobos `TechnoTypeExt::EmptySpawnsPipFrame=` (default 0).
    pub const fn empty_spawns_pip_frame(&self) -> i32 {
        self.empty_spawns_pip_frame
    }

    /// Phobos `TechnoTypeExt::SpawnsPipSize=`, `None` for the global size.
    pub const fn spawns_pip_size(&self) -> Option<[i32; 2]> {
        self.spawns_pip_size
    }

    /// Phobos `TechnoTypeExt::SpawnsPipOffset=` in pixels (default `0,0`).
    pub const fn spawns_pip_offset(&self) -> [i32; 2] {
        self.spawns_pip_offset
    }

    /// Building4598A0's current-type query: UnitAbsorb OR InfantryAbsorb.
    /// Class-specific entry and lifecycle admission remain with each caller.
    /// Original instructions/readers: procedural_drawing_oracle/absorber_pips.
    pub const fn absorbs_passengers(&self) -> bool {
        self.unit_absorb || self.infantry_absorb
    }

    /// Ares `Passengers.BySize=`, which the passenger pips also read
    /// (TechnoExt::GetPassengerPips 10044C90).
    pub const fn ares_passengers_by_size(&self) -> bool {
        self.ares_passengers_by_size
    }

    pub const fn pips_draw_for_all(&self) -> bool {
        self.pips_draw_for_all
    }

    /// InfantryType+DFC: passenger frame in Building PIPS or mobile PIPS2.
    pub const fn pip(&self) -> u32 {
        self.infantry_pips.pip
    }

    /// InfantryType+E00: raw PIPS frame for this infantry in a garrison.
    /// Admitted missing-key passes can produce1..5 as well as person frames.
    pub const fn occupy_pip(&self) -> u32 {
        self.infantry_pips.occupy_pip
    }

    pub(crate) fn project_infantry_pips(&mut self, pips: InfantryPips) {
        self.infantry_pips = pips;
    }

    pub(crate) fn project_infantry_art(&mut self, art: InfantryArt) {
        self.crawls = art.crawls;
        self.secondary_fire_sequence_land_only = art.secondary_fire_sequence_land_only;
        self.only_use_land_sequences = art.only_use_land_sequences;
        self.prone_primary_fire_flh = art.prone_primary_fire_flh;
        self.prone_secondary_fire_flh = art.prone_secondary_fire_flh;
        self.deployed_primary_fire_flh = art.deployed_primary_fire_flh;
        self.deployed_secondary_fire_flh = art.deployed_secondary_fire_flh;
        [
            self.fire_up_frame,
            self.fire_prone_frame,
            self.secondary_fire_frame,
            self.secondary_prone_frame,
        ] = art.discharge_frames;
    }

    pub(crate) fn project_infantry_sequence_bank(
        &mut self,
        bank: &crate::rules::infantry_sequence::InfantrySequenceBank,
    ) {
        self.infantry_sequence_bank = Some(bank.clone());
    }

    pub(crate) fn infantry_sequence_bank(
        &self,
    ) -> Option<&crate::rules::infantry_sequence::InfantrySequenceBank> {
        self.infantry_sequence_bank.as_ref()
    }

    /// Derive presentation names from saved Voc ordinals, without rereading ART.
    pub(crate) fn bind_sequence_sounds(&mut self, sounds: &crate::rules::sound_ini::SoundRegistry) {
        self.sequence_sounds = self
            .infantry_sequence_bank
            .as_ref()
            .map(|bank| bank.bound_sounds(sounds))
            .unwrap_or_default();
    }

    /// The sounds of DoType `action`'s record, in slot order.
    pub fn sequence_sounds(
        &self,
        action: i32,
    ) -> impl Iterator<Item = &crate::rules::infantry_sequence::SequenceSound> {
        self.sequence_sounds
            .iter()
            .filter(move |sound| i32::from(sound.action) == action)
    }

    pub fn project_infantry_infiltration(&mut self, flags: InfantryInfiltration) {
        self.infiltrate = flags.infiltrate;
        self.c4 = flags.c4;
        self.engineer = flags.engineer;
        self.agent = flags.agent;
        // Older serialized processing states lack these two members. Keep
        // their merged-INI projection until a reached read supplies a byte.
        self.thief = flags.thief.unwrap_or(self.thief);
        self.vehicle_thief = flags.vehicle_thief.unwrap_or(self.vehicle_thief);
    }

    /// GetPipMax, virtual+74: BuildingType's override (0x0045ECE0) for a
    /// Building, else TechnoType's (0x00716290). Signed configuration
    /// capacity; callers own allocation/fill bounds. Uses the live bound base
    /// weapon0, not a capture manager's retained admission capacity or elite
    /// weapon.
    pub fn pip_max(&self, rules: &crate::rules::ruleset::RuleSet) -> i32 {
        // BuildingTypeClass::GetPipMax 0x0045ECE0: the foundation width
        // (table 0x008192B8) times 60, divided by 8 toward zero
        // (0x0045ECED..0x0045ED02), caps Tiberium pips at `Storage=`, or a
        // Weeder's at `[General] WeedCapacity=`, a negative one answering 0;
        // Power answers the cap, every other scale TechnoType's. Ares
        // BuildingTypeClass_GetMaxPips (Ares.dll 10010150, hook 0x45ECE0)
        // only loads a custom foundation's `Foundation.X` as that width and
        // resumes at 0x0045ECED. Stock buildings draw no Tiberium pips
        // (DrawPipScalePips 0x00709B61), so the Tiberium arm shows only with
        // Ares' storage pips (docs/en/ares-tiberium.md).
        if self.category == ObjectCategory::Building {
            let cap = i32::from(self.foundation.dimensions().0) * 60 / 8;
            match self.pip_scale {
                PipScale::Tiberium => {
                    let held = if self.weeder {
                        rules.general.weed_capacity
                    } else {
                        self.storage
                    };
                    return if held < 0 { 0 } else { held.min(cap) };
                }
                PipScale::Power => return cap,
                _ => {}
            }
        }
        // TechnoTypeClass::GetPipMax 0x00716290.
        match self.pip_scale {
            PipScale::None => 0,
            PipScale::Ammo => self.ammo,
            PipScale::Tiberium => {
                if self.category == ObjectCategory::Infantry {
                    3
                } else {
                    5
                }
            }
            PipScale::Passengers => self.passengers,
            PipScale::Power => 10,
            // Ares TechnoTypeClass_GetPipMax_MindControl (1004B910, hook
            // 0x7162B0): the first of the two base weapons whose warhead is
            // `MindControl=` with a positive Damage, else the second's
            // MindControl Damage, else 0.
            PipScale::MindControl if rules.ares() => {
                let mind_damage = |slot| {
                    self.weapon_at(slot)
                        .and_then(|name| rules.weapon(name))
                        .filter(|weapon| {
                            weapon
                                .warhead
                                .as_deref()
                                .and_then(|warhead| rules.warhead(warhead))
                                .is_some_and(|warhead| warhead.mind_control)
                        })
                        .map_or(0, |weapon| weapon.damage)
                };
                let primary = mind_damage(0);
                if primary > 0 { primary } else { mind_damage(1) }
            }
            // Native7162B0 dereferences an admitted primary. Preserve the
            // existing host's safe0 for an invalid missing binding; stock
            // MindControl has a bound weapon and follows the original read.
            PipScale::MindControl => self
                .weapon_at(0)
                .and_then(|name| rules.weapon(name))
                .map_or(0, |weapon| weapon.damage),
        }
    }

    /// The authoritative BuildingType+EB8 class, including non-production
    /// RTTI names. Consumers must keep their own native comparisons.
    pub const fn factory_rtti(&self) -> i32 {
        self.factory_rtti
    }

    /// Native nonzero-Factory gates (HasOccurred17, AI, quarry and exit).
    pub const fn has_factory(&self) -> bool {
        self.factory_rtti != 0
    }

    /// Exact Type comparisons used by FindFactory, exit arms and rally.
    /// Object RTTIs (Unit1/Infantry15/...) are deliberately not type RTTIs.
    pub const fn factory_type(&self) -> Option<FactoryType> {
        FactoryType::from_rtti(self.factory_rtti)
    }

    pub fn target_coord_offset(&self) -> [i32; 3] {
        self.target_coord_offset
    }

    /// Publish the value retained by the native type-processing owner.
    pub(crate) fn set_target_coord_offset(&mut self, offset: [i32; 3]) {
        debug_assert_eq!(self.category, ObjectCategory::Building);
        self.target_coord_offset = offset;
    }

    /// Publish the Building-family ReadINI owner's retained smoke locations.
    pub(crate) fn set_half_damage_smoke_locations(
        &mut self,
        location1: [i32; 3],
        location2: [i32; 3],
    ) {
        debug_assert_eq!(self.category, ObjectCategory::Building);
        self.half_damage_smoke_location1 = location1;
        self.half_damage_smoke_location2 = location2;
    }

    pub fn voice_harvest(&self) -> Option<&str> {
        self.voice_harvest.as_deref()
    }

    pub fn voice_move(&self) -> &[String] {
        &self.voice_move
    }

    pub fn voice_enter(&self) -> Option<&str> {
        self.voice_enter.as_deref()
    }

    pub fn voice_capture(&self) -> Option<&str> {
        self.voice_capture.as_deref()
    }

    /// Phobos `AircraftTypeExt::VoicePickup`: the cue a `Carryall=` aircraft
    /// queues instead of its VoiceMove response when ordered onto a vehicle
    /// (`TechnoClass_ResponseMove @ 0x708FC0`). `None` keeps VoiceMove.
    pub fn voice_pickup(&self) -> Option<&str> {
        self.voice_pickup.as_deref()
    }

    pub fn voice_attack(&self) -> &[String] {
        &self.voice_attack
    }

    /// VoiceAttack7090F8..70914A reads primary for index0, otherwise
    /// secondary; its caller supplies the raw750010 elite predicate.
    pub fn voice_attack_override(&self, weapon_index: i32, elite: bool) -> Option<&str> {
        self.voice_attack_overrides[usize::from(weapon_index != 0) * 2 + usize::from(elite)]
            .as_deref()
    }

    /// Phobos `TechnoTypeExt::MultiWeapon` active for this game.
    pub fn multi_weapon_active(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        rules.phobos() && self.multi_weapon
    }

    /// Phobos `MultiWeapon.IsSecondary` slot-index list (empty = default).
    pub fn multi_weapon_secondary_flags(&self) -> &[i32] {
        &self.multi_weapon_is_secondary
    }

    pub fn voice_weapon_attacks(&self) -> &[Option<String>] {
        &self.voice_weapon_attacks
    }

    pub fn voice_elite_weapon_attacks(&self) -> &[Option<String>] {
        &self.voice_elite_weapon_attacks
    }

    pub fn voice_elite_weapon_attack_suppressed(&self) -> &[bool] {
        &self.voice_elite_weapon_attack_suppressed
    }

    /// Install the pass-retained Phobos voice vectors. A missing elite entry is
    /// baked at parse time (it never inherits a later pass's normal voice), so
    /// every `None` elite slot suppresses the query-time normal fallback.
    pub fn set_phobos_voice_weapon_states(
        &mut self,
        normal: Vec<Option<String>>,
        elite: Vec<Option<String>>,
    ) {
        self.voice_elite_weapon_attack_suppressed = elite.iter().map(Option::is_none).collect();
        self.voice_weapon_attacks = normal;
        self.voice_elite_weapon_attacks = elite;
    }

    /// Phobos `TechnoTypeExt::VoiceIFVRepair` per type.
    pub fn phobos_voice_ifv_repair(&self) -> Option<&str> {
        self.phobos_voice_ifv_repair.as_deref()
    }

    /// Phobos `TechnoTypeExt::IsSecondary(index)` (`Ext/TechnoType/Body.cpp`):
    /// gattling uses odd non-zero slots; a MultiWeapon type with a non-empty
    /// `MultiWeapon.IsSecondary` list uses its index flag; otherwise `index != 0`.
    pub fn is_secondary_weapon(&self, rules: &crate::rules::ruleset::RuleSet, index: i32) -> bool {
        if rules.phobos() {
            if self.is_gattling {
                return index != 0 && index % 2 != 0;
            }
            if self.multi_weapon && index >= 0 && !self.multi_weapon_is_secondary.is_empty() {
                return self.multi_weapon_is_secondary.contains(&index);
            }
        }
        index != 0
    }

    /// Phobos `VoiceWeaponNAttack` / `VoiceEliteWeaponNAttack` lookup for a
    /// zero-based weapon index. `None` lets the caller use the primary/secondary
    /// override and then the random VoiceAttack list.
    pub fn voice_weapon_attack(&self, weapon_index: i32, elite: bool) -> Option<&str> {
        let index = usize::try_from(weapon_index).ok()?;
        if elite {
            if self
                .voice_elite_weapon_attack_suppressed
                .get(index)
                .copied()
                .unwrap_or(false)
            {
                return None;
            }
            let elite_voice = self
                .voice_elite_weapon_attacks
                .get(index)
                .and_then(Option::as_deref);
            let normal_voice = self
                .voice_weapon_attacks
                .get(index)
                .and_then(Option::as_deref);
            elite_voice.or(normal_voice)
        } else {
            self.voice_weapon_attacks
                .get(index)
                .and_then(Option::as_deref)
        }
    }

    /// Phobos `GetVoiceAttack` primary/secondary override fallback: an elite
    /// override falls back to the non-elite one before the slot is dropped.
    pub fn phobos_voice_attack_override(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        weapon_index: i32,
        elite: bool,
    ) -> Option<&str> {
        if !rules.phobos() {
            return self.voice_attack_override(weapon_index, elite);
        }
        let secondary = self.is_secondary_weapon(rules, weapon_index);
        let base = usize::from(secondary) * 2;
        let normal = self.voice_attack_overrides[base].as_deref();
        let elite_voice = self.voice_attack_overrides[base + 1].as_deref();
        if elite {
            elite_voice.or(normal)
        } else {
            normal
        }
    }

    /// Bind the existing native type reader's list and scalar slots against
    /// the one fixed catalog and its reached processed-section history.
    pub(crate) fn bind_order_voice_references(
        &mut self,
        section: Option<&IniSection>,
        sounds: &SoundRegistry,
        phobos: bool,
    ) {
        self.voice_move = section.map_or_else(Vec::new, |section| {
            sounds.read_rules_sound_list(section, "VoiceMove")
        });
        self.voice_attack = section.map_or_else(Vec::new, |section| {
            sounds.read_rules_sound_list(section, "VoiceAttack")
        });
        self.voice_enter =
            section.and_then(|section| sounds.read_rules_reference(section, "VoiceEnter", None));
        self.voice_capture =
            section.and_then(|section| sounds.read_rules_reference(section, "VoiceCapture", None));
        // Phobos `AircraftTypeExt` `VoicePickup` (NullableIdx<VocClass>); its
        // key probe in `ObjectType::from_ini_section` already selected Phobos.
        if self.category == ObjectCategory::Aircraft {
            self.voice_pickup = section
                .and_then(|section| sounds.read_rules_reference(section, "VoicePickup", None));
        }
        self.voice_attack_overrides = [
            "VoicePrimaryWeaponAttack",
            "VoicePrimaryEliteWeaponAttack",
            "VoiceSecondaryWeaponAttack",
            "VoiceSecondaryEliteWeaponAttack",
        ]
        .map(|key| section.and_then(|section| sounds.read_rules_reference(section, key, None)));
        if phobos {
            self.phobos_voice_ifv_repair = section
                .and_then(|section| sounds.read_phobos_reference(section, "VoiceIFVRepair", None));
        } else {
            self.phobos_voice_ifv_repair = None;
        }
        let has_processed_voice_state = !self.voice_weapon_attacks.is_empty()
            || !self.voice_elite_weapon_attacks.is_empty()
            || !self.voice_elite_weapon_attack_suppressed.is_empty();
        if phobos && (self.turret_count > 0 || self.multi_weapon) && !has_processed_voice_state {
            let count = usize::try_from(self.weapon_count.max(0)).unwrap_or(0);
            let normal: Vec<Option<String>> = (0..count)
                .map(|index| {
                    section.and_then(|section| {
                        sounds.read_rules_reference(
                            section,
                            &format!("VoiceWeapon{}Attack", index + 1),
                            None,
                        )
                    })
                })
                .collect();
            let mut elite = Vec::with_capacity(count);
            let mut suppressed = Vec::with_capacity(count);
            for index in 0..count {
                let parsed = section.and_then(|section| {
                    crate::rules::sound_ini::SoundRegistry::read_nullable_reference(
                        Some(sounds),
                        section,
                        &format!("VoiceEliteWeapon{}Attack", index + 1),
                    )
                });
                match parsed {
                    Some(Some(id)) => {
                        elite.push(Some(id));
                        suppressed.push(false);
                    }
                    // `NullableIdx` records `none`/`<none>` as Value=-1 and
                    // stops the slot from inheriting the normal voice.
                    Some(None) => {
                        elite.push(None);
                        suppressed.push(true);
                    }
                    None => {
                        elite.push(normal[index].clone());
                        suppressed.push(false);
                    }
                }
            }
            self.voice_weapon_attacks = normal;
            self.voice_elite_weapon_attacks = elite;
            self.voice_elite_weapon_attack_suppressed = suppressed;
        } else if !phobos || !(self.turret_count > 0 || self.multi_weapon) {
            self.voice_weapon_attacks.clear();
            self.voice_elite_weapon_attacks.clear();
            self.voice_elite_weapon_attack_suppressed.clear();
        }
        // Rules passes store resolved cues when SOUNDMD was already fixed, and
        // raw names when a fixture deferred sound binding. Reconcile both
        // against the one catalog being bound now.
        for voices in [
            &mut self.voice_weapon_attacks,
            &mut self.voice_elite_weapon_attacks,
        ] {
            for cue in voices {
                *cue = cue
                    .as_deref()
                    .and_then(|name| sounds.get(name).map(|entry| entry.id.clone()));
            }
        }
        if crate::rules::ares_switch::ares_way() {
            self.ares_voice_repair = section
                .and_then(|section| sounds.read_rules_reference(section, "VoiceRepair", None));
        }
    }

    /// Ares `VoiceRepair`, see [`Self::ares_voice_repair`]'s field.
    pub fn ares_voice_repair(&self) -> Option<&str> {
        self.ares_voice_repair.as_deref()
    }

    pub fn voice_deploy(&self) -> Option<&str> {
        self.voice_deploy.as_deref()
    }

    pub fn voice_undeploy(&self) -> Option<&str> {
        self.voice_undeploy.as_deref()
    }

    /// Original scalar readers71363D/713769/7137A5; constructor -1 is
    /// represented by None. Reuse the processed pass/current-ID owner.
    pub(crate) fn bind_deploy_voice_references(
        &mut self,
        section: Option<&IniSection>,
        sounds: &SoundRegistry,
    ) {
        self.voice_harvest =
            section.and_then(|section| sounds.read_rules_reference(section, "VoiceHarvest", None));
        self.voice_deploy =
            section.and_then(|section| sounds.read_rules_reference(section, "VoiceDeploy", None));
        self.voice_undeploy =
            section.and_then(|section| sounds.read_rules_reference(section, "VoiceUndeploy", None));
    }

    pub fn damage_sound(&self) -> Option<&str> {
        self.damage_sound.as_deref()
    }

    /// Phobos `BuildingTypeExt::DisableDamageSound`: this building's struck cue
    /// stays silent.
    pub const fn disable_damage_sound(&self) -> bool {
        self.disable_damage_sound
    }

    pub fn secret_lab(&self) -> &crate::rules::secret_lab::SecretLabRules {
        &self.secret_lab
    }

    pub fn set_secret_lab(&mut self, rules: crate::rules::secret_lab::SecretLabRules) {
        self.secret_lab = rules;
    }

    pub fn create_sound(&self) -> Option<&str> {
        self.create_sound.as_deref()
    }

    /// Bind TechnoType+534/+538 in original712E75..712F07 read order,
    /// using only passes where this type existed in the native processing order.
    pub(crate) fn bind_scalar_sound_references(
        &mut self,
        section: Option<&IniSection>,
        sounds: &SoundRegistry,
    ) {
        self.create_sound =
            section.and_then(|section| sounds.read_rules_reference(section, "CreateSound", None));
        self.damage_sound =
            section.and_then(|section| sounds.read_rules_reference(section, "DamageSound", None));
        // TechnoType ReadINI713949..713985: current fixed Voc ID, with
        // ctor710FA5=-1. Unknown/empty later reads retain a valid override.
        self.mind_cleared_sound = section
            .and_then(|section| sounds.read_rules_reference(section, "MindClearedSound", None));
        self.overload_death_sound = section.and_then(|section| {
            crate::rules::phobos_switch::phobos_read(|| {
                SoundRegistry::read_nullable_reference(
                    Some(sounds),
                    section,
                    "Overload.DeathSound",
                )
            })
        });
        if self.category == ObjectCategory::Building {
            let wall_cue = |key| {
                section.and_then(|section| {
                    crate::rules::phobos_switch::phobos_read(|| {
                        SoundRegistry::read_nullable_reference(Some(sounds), section, key)
                    })
                })
            };
            self.bunker_walls_up_sound = wall_cue("BunkerWallsUpSound");
            self.bunker_walls_down_sound = wall_cue("BunkerWallsDownSound");
        }
        // The Ares TypeExt sound keys bind only for Rules read the Ares way.
        if !crate::rules::ares_switch::ares_way() {
            return;
        }
        for (slot, key) in ["Promote.VeteranSound", "Promote.EliteSound"]
            .into_iter()
            .enumerate()
        {
            // TypeExt LoadFromINI1003F0C5/1003F0DB reuses NullableIdx<Voc>
            // 1000E9D0:2048-byte read, fixed-catalog lookup, unknown retains.
            self.promotion_sounds[slot] =
                section.and_then(|section| sounds.read_ares_reference(section, key));
        }
        for (slot, key) in ["CloakSound", "DecloakSound"].into_iter().enumerate() {
            // TypeExt LoadFromINI1003DFB0: NullableIdx<Voc>1000E9D0.
            self.cloak_sounds[slot] =
                section.and_then(|section| sounds.read_ares_reference(section, key));
        }
        for (slot, key) in ["VehicleThief.EnterSound", "VehicleThief.LeaveSound"]
            .into_iter()
            .enumerate()
        {
            // Nonnullable Voc reader1003FA80 at1003E72D/1003E743 uses the
            // same 2048-byte lookup/none rules; unset and -1 both mean silence.
            self.vehicle_thief_sounds[slot] = section
                .and_then(|section| sounds.read_ares_reference(section, key))
                .flatten();
        }
        self.techno_combat.bind_sound_references(section, sounds);
        if self.category == ObjectCategory::Building {
            self.building_type_ext
                .bind_sound_references(section, sounds);
        }
    }

    pub fn promotion_sound_override(&self, elite: bool) -> Option<Option<&str>> {
        self.promotion_sounds[usize::from(elite)]
            .as_ref()
            .map(|cue| cue.as_deref())
    }

    pub fn vehicle_thief_sound(&self, leaving: bool) -> Option<&str> {
        self.vehicle_thief_sounds[usize::from(leaving)].as_deref()
    }

    /// Every sound name this type's own fields hold, for the set's
    /// sound-name table (`RuleSet::rebuild_sound_names`).
    pub fn sound_names(&self) -> impl Iterator<Item = &str> {
        let lists = [
            &self.voice_select,
            &self.voice_select_enslaved,
            &self.voice_select_deactivated,
            &self.voice_move,
            &self.voice_attack,
            &self.voice_die,
            &self.die_sounds,
            &self.move_sound,
            &self.voice_comment,
            &self.voice_feedback,
            &self.voice_special_attack,
        ];
        let scalars = [
            &self.voice_harvest,
            &self.voice_deploy,
            &self.voice_undeploy,
            &self.voice_enter,
            &self.voice_capture,
            &self.voice_pickup,
            &self.ares_voice_repair,
            &self.phobos_voice_ifv_repair,
            &self.create_sound,
            &self.damage_sound,
            &self.crashing_sound,
            &self.voice_crashing,
            &self.sinking_sound,
            &self.voice_sinking,
            &self.voice_falling,
            &self.turret_rotate_sound,
            &self.activate_sound,
            &self.deactivate_sound,
            &self.ambient_sound,
            &self.impact_water_sound,
            &self.impact_land_sound,
            &self.crush_sound,
            &self.deploy_sound,
            &self.buildup_sound,
            &self.working_sound,
            &self.not_working_sound,
            &self.undeploy_sound,
            &self.enter_water_sound,
            &self.leave_water_sound,
            &self.packup_sound,
            &self.enter_transport_sound,
            &self.leave_transport_sound,
            &self.chrono_in_sound,
            &self.chrono_out_sound,
            &self.mind_cleared_sound,
            &self.aux_sound1,
            &self.aux_sound2,
        ];
        let overrides = self
            .promotion_sounds
            .iter()
            .chain(&self.cloak_sounds)
            .chain([&self.bunker_walls_up_sound, &self.bunker_walls_down_sound])
            .chain([&self.overload_death_sound])
            .flatten();
        let airstrike_voices = [false, true]
            .into_iter()
            .filter_map(|abort| self.techno_combat().presentation().airstrike_voice(abort))
            .flatten();
        lists
            .into_iter()
            .flatten()
            .map(String::as_str)
            .chain(
                scalars
                    .into_iter()
                    .chain(&self.voice_attack_overrides)
                    .chain(&self.voice_weapon_attacks)
                    .chain(&self.voice_elite_weapon_attacks)
                    .chain(&self.vehicle_thief_sounds)
                    .chain(overrides)
                    .filter_map(|name| name.as_deref()),
            )
            .chain(airstrike_voices)
            .chain(
                self.sequence_sounds
                    .iter()
                    .map(|sound| sound.sound_id.as_str()),
            )
    }

    /// Storage reached by GetWeapon7177C0/7177E0; Ares1003DBC0 adds
    /// extension records, while a stock-way read keeps the fixed bound of
    /// `WEAPON_SLOT_COUNT`. Ares TechnoTypeClass_LoadFromINI_Weapons1
    /// (10042570, hook 0x7128C0) replaces the stock WeaponN block with
    /// LoadWeapons 10040020, which `native_processing::WeaponSlots` ports.
    #[inline]
    pub fn weapon_record_count(&self) -> usize {
        self.weapon_list.len()
    }

    /// `Weapon[index]` (`TechnoTypeClass+0x898 + index*0x1C`): the weapon in
    /// base slot `index`, or `None` for an empty slot or an index past the
    /// array. `TechnoTypeClass::ReadINI @ 0x007128B2` writes `Weapon1=` and
    /// `Primary=` to the same `+0x898`, so the `TurretCount` branch is decided
    /// while Rules are processed (`native_processing::WeaponSlots`); no reader
    /// has to know which INI keys a type authored.
    #[inline]
    pub fn weapon_at(&self, index: usize) -> Option<&str> {
        self.weapon_list.get(index).and_then(|slot| slot.as_deref())
    }

    /// `EliteWeapon[index]` (`TechnoTypeClass+0xA94 + index*0x1C`).
    #[inline]
    pub fn elite_weapon_at(&self, index: usize) -> Option<&str> {
        self.elite_weapon_list
            .get(index)
            .and_then(|slot| slot.as_deref())
    }

    /// Base weapon-array slot 0 (`TechnoTypeClass+0x898`), the field gamemd
    /// calls `Primary`. Filled from `Primary=` for an ordinary type and from
    /// `Weapon1=` for a `TurretCount>0` type — the same storage either way, see
    /// `native_processing::WeaponSlots`. Read it as the native field, not as
    /// "the `Primary=` key": for `[SREF]` and `[YAGGUN]` it holds the
    /// `Weapon1=` weapon even though neither section authors a live `Primary=`.
    #[inline]
    pub fn primary(&self) -> Option<&str> {
        self.weapon_at(WEAPON_SLOT_PRIMARY)
    }

    /// Base weapon-array slot 1 (`TechnoTypeClass+0x8B4`), gamemd's `Secondary`
    /// field. `Secondary=` or `Weapon2=`, same storage.
    #[cfg(any(test, feature = "test-support"))]
    pub fn secondary(&self) -> Option<&str> {
        self.weapon_at(WEAPON_SLOT_SECONDARY)
    }

    /// Whether the type accepts an attack-move order (type vtable `+0xA4`).
    /// `TechnoTypeClass::Can_Attack_Move @ 0x00711E90`, which Infantry
    /// (`0x005247C0`) and Unit (`0x007473D0`) types jump to, answers
    /// `Primary (+0x898) != null && !PreventAttackMove (+0x6C8)`; Aircraft
    /// (`0x0041CB60`) and Building (`0x00465920`) types answer false.
    ///
    /// The raw slot-0 field, not `GetWeapon`: the elite tier does not apply,
    /// and a `TurretCount>0` type passes on its `Weapon1=` ([`Self::primary`]),
    /// so a Prism Tank attack-moves although its `Primary=` is commented out.
    /// The weapon factory answers null for `none` and `<none>`. `Secondary` is
    /// never read, so a secondary-only type is refused. The class follows list
    /// membership: the `[VehicleTypes]` helicopters (`SHAD`, `HIND`, `SCHP`,
    /// `SCHD`) are units here, refused by their `PreventAttackMove=yes`.
    pub fn can_attack_move(&self) -> bool {
        matches!(
            self.category,
            ObjectCategory::Infantry | ObjectCategory::Vehicle
        ) && !self.prevent_attack_move
            && self
                .primary()
                .is_some_and(|primary| !is_native_none_type_name(primary))
    }

    /// Phobos `AircraftTypeExt::ExtendedAircraftMissions` with its global
    /// fallback. Only an Aircraft type can answer true, and a type key that
    /// is unset defers to `[General] ExtendedAircraftMissions`.
    pub fn extended_aircraft_missions(&self, global: bool) -> bool {
        self.category == ObjectCategory::Aircraft
            && self.phobos_extended_aircraft_missions.unwrap_or(global)
    }

    /// `ExtendedAircraftMissions.SmoothMoving=`, defaulting to the type's
    /// effective extended-missions answer.
    pub fn extended_aircraft_smooth_moving(&self, extended: bool) -> bool {
        self.category == ObjectCategory::Aircraft
            && self
                .phobos_extended_aircraft_smooth_moving
                .unwrap_or(extended)
    }

    /// `ExtendedAircraftMissions.EarlyDescend=`, same fallback.
    pub fn extended_aircraft_early_descend(&self, extended: bool) -> bool {
        self.category == ObjectCategory::Aircraft
            && self
                .phobos_extended_aircraft_early_descend
                .unwrap_or(extended)
    }

    /// `ExtendedAircraftMissions.RearApproach=`, same fallback.
    pub fn extended_aircraft_rear_approach(&self, extended: bool) -> bool {
        self.category == ObjectCategory::Aircraft
            && self
                .phobos_extended_aircraft_rear_approach
                .unwrap_or(extended)
    }

    /// `ExtendedAircraftMissions.FastScramble=`, same fallback.
    pub fn extended_aircraft_fast_scramble(&self, extended: bool) -> bool {
        self.category == ObjectCategory::Aircraft
            && self
                .phobos_extended_aircraft_fast_scramble
                .unwrap_or(extended)
    }

    /// `ExtendedAircraftMissions.UnlandDamage=`, defaulting to the global
    /// value (-1 when unset).
    pub fn extended_aircraft_unland_damage(&self, global: i32) -> i32 {
        if self.category == ObjectCategory::Aircraft {
            self.phobos_extended_aircraft_unland_damage
                .unwrap_or(global)
        } else {
            global
        }
    }

    /// Phobos `AircraftTypeClass_CanUseWaypoint` (`0x0041CB50` vtable
    /// `0x7E2908`): an Aircraft accepts planning waypoints only with
    /// extended missions; Infantry and Vehicle types keep the stock true.
    /// A Building follows Phobos `[General] BuildingWaypoints=` (the
    /// `BuildingTypeClass_CanUseWaypoint` vtable `0x7E4610`), default false.
    pub fn can_use_waypoint(&self, extended: bool, buildings: bool) -> bool {
        match self.category {
            ObjectCategory::Aircraft => extended,
            ObjectCategory::Infantry | ObjectCategory::Vehicle => true,
            ObjectCategory::Building => buildings,
        }
    }

    /// Elite weapon-array slot 0 (`TechnoTypeClass+0xA94`), gamemd's
    /// `ElitePrimary` field: `ElitePrimary=` or `EliteWeapon1=`. Replaces
    /// [`Self::primary`] when the unit is at Elite tier (veterancy >= 200) and
    /// this slot names a weapon; Veteran tier (100..199) does NOT swap.
    #[cfg(any(test, feature = "test-support"))]
    pub fn elite_primary(&self) -> Option<&str> {
        self.elite_weapon_at(WEAPON_SLOT_PRIMARY)
    }

    /// Elite weapon-array slot 1 (`TechnoTypeClass+0xAB0`), gamemd's
    /// `EliteSecondary` field: `EliteSecondary=` or `EliteWeapon2=`. Replaces
    /// [`Self::secondary`] at Elite tier under the same rule.
    #[cfg(test)]
    pub fn elite_secondary(&self) -> Option<&str> {
        self.elite_weapon_at(WEAPON_SLOT_SECONDARY)
    }

    /// BuildingType+ED8 is initialized to zero at45DEE6 and has no active-YR
    /// reader/write override. Construction449AFE and Selling449DAA/449DE9
    /// use this raw byte, shifted8, to reset FacingClass's two direction words.
    /// DeployFacing lives separately at+EDC. Keep this invariant with the type
    /// metadata instead of adding a configurable or per-instance copy.
    pub const BUILDING_FACING: u8 = 0;

    /// Native barracks classification read by GetDockCell44EFB0 and
    /// ExitObject443C60; independent from Factory=InfantryType.
    pub fn gdi_barracks(&self) -> bool {
        self.gdi_barracks
    }

    pub fn armory(&self) -> bool {
        self.armory
    }

    /// Native BuildingType+16E5 classification, independent from Factory=.
    pub fn nod_barracks(&self) -> bool {
        self.nod_barracks
    }

    /// Native BuildingType+16E6 classification, independent from Factory=.
    pub fn yuri_barracks(&self) -> bool {
        self.yuri_barracks
    }

    /// Native TechnoType virtual+BC (717800), used by Fly takeoff4CF9F2
    /// and Aircraft Unlimbo414383. Zero and other negatives are literal.
    pub fn flight_level(&self, general_flight_level: i32) -> i32 {
        if self.flight_level == -1 {
            general_flight_level
        } else {
            self.flight_level
        }
    }

    /// `Owner=` (`+0x6CC`) as a House-type mask: `Get_Ownable @ 0x00711EC0`
    /// answers it outside `DoubleOwned=`.
    pub fn owner_mask(&self, rules: &crate::rules::ruleset::RuleSet) -> u32 {
        self.house_masks(rules).owner
    }

    /// ReadOwners4750D0 / Type reader714531: absent/empty ReadString keeps
    /// the constructor's -1 (711633), but nonempty comma-only input writes0.
    /// CanBuild4F79E4 and FirstBuildable505230 both test this raw mask.
    pub fn required_houses_mask(&self, rules: &crate::rules::ruleset::RuleSet) -> u32 {
        self.house_masks(rules).required
    }

    /// `ForbiddenHouses=` as a House-type mask (CanBuild4F7A7D).
    pub fn forbidden_houses_mask(&self, rules: &crate::rules::ruleset::RuleSet) -> u32 {
        self.house_masks(rules).forbidden
    }

    /// The masks [`crate::rules::ruleset::RuleSet`] projected; debug builds
    /// compare them with a fresh read of the lists against `rules`.
    fn house_masks(&self, rules: &crate::rules::ruleset::RuleSet) -> HouseMasks {
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || self.house_masks == HouseMasks::derive(self, rules),
            "{}: house masks projected against another Country registry",
            self.id
        );
        self.house_masks
    }

    /// Store masks derived against the current Country registry.
    pub(crate) fn project_house_masks(&mut self, masks: HouseMasks) {
        self.house_masks = masks;
    }

    /// The type's weapon records as its RuleSet resolved them; reads go
    /// through `RuleSet::resolved_weapon`, which checks the resolving set.
    #[inline]
    pub fn resolved_weapons(&self) -> &crate::rules::ruleset::TypeWeapons {
        &self.resolved_weapons
    }

    /// Store the weapon records resolved against the current weapons.
    pub(crate) fn project_resolved_weapons(&mut self, weapons: crate::rules::ruleset::TypeWeapons) {
        self.resolved_weapons = weapons;
    }

    /// `debris_types` as its RuleSet resolved it; reads go through
    /// `RuleSet::object_debris_types`, which checks the resolving set.
    pub(crate) fn resolved_debris(&self) -> &crate::rules::ruleset::ResolvedDebris {
        &self.resolved_debris
    }

    /// Store `debris_types` resolved against the current `[VoxelAnims]`.
    pub fn project_resolved_debris(&mut self, debris: crate::rules::ruleset::ResolvedDebris) {
        self.resolved_debris = debris;
    }

    /// The ART `SiloDamage=` [`crate::rules::ruleset::RuleSet`] projected;
    /// debug builds compare it with a fresh resolution against `rules`' ART.
    pub fn silo_damage(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || self.silo_damage == self.art_silo_damage(rules.art()),
            "{}: SiloDamage projected from another ART",
            self.id
        );
        self.silo_damage
    }

    /// Whether occupants fire from this building: `CanOccupyFire=`
    /// (`+0x157C`), or in RA2 Mode, which has no such key, always
    /// ([`Self::ra2_occupy_fire`]). `IsOccupied` and GetFireError's B1 read it.
    #[inline]
    pub fn occupants_fire(&self) -> bool {
        self.can_occupy_fire || self.ra2_occupy_fire
    }

    /// An infantry garrison built as a base defense. The stock YR rules
    /// give this combination to the Soviet Battle Bunker.
    #[inline]
    pub fn is_battle_bunker(&self) -> bool {
        self.is_base_defense
            && self.can_be_occupied
            && self.can_occupy_fire
            && !self.ra2_occupy_fire
    }

    /// Store the type's `SiloDamage=` resolved in `art`.
    pub(crate) fn project_silo_damage(&mut self, art: &crate::rules::art_data::ArtRegistry) {
        self.silo_damage = self.art_silo_damage(art);
    }

    fn art_silo_damage(&self, art: &crate::rules::art_data::ArtRegistry) -> bool {
        art.resolve_metadata_entry(&self.id, &self.image)
            .is_some_and(|entry| entry.silo_damage)
    }

    /// The ART `Refinery.UseNormalActiveAnim=` [`crate::rules::ruleset::RuleSet`]
    /// projected; debug builds compare it with a fresh resolution against
    /// `rules`' ART. A refinery with it opens with the ordinary active-anim
    /// slots and keeps them as storage changes (`0x445FE4`, `0x450DAA`).
    pub fn refinery_use_normal_active_anim(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || self.refinery_use_normal_active_anim
                    == self.art_refinery_use_normal_active_anim(rules.art()),
            "{}: Refinery.UseNormalActiveAnim projected from another ART",
            self.id
        );
        self.refinery_use_normal_active_anim
    }

    /// Store the type's `Refinery.UseNormalActiveAnim=` resolved in `art`.
    pub(crate) fn project_refinery_use_normal_active_anim(
        &mut self,
        art: &crate::rules::art_data::ArtRegistry,
    ) {
        self.refinery_use_normal_active_anim = self.art_refinery_use_normal_active_anim(art);
    }

    fn art_refinery_use_normal_active_anim(
        &self,
        art: &crate::rules::art_data::ArtRegistry,
    ) -> bool {
        art.resolve_metadata_entry(&self.id, &self.image)
            .is_some_and(|entry| entry.refinery_use_normal_active_anim)
    }

    /// The AI base planning side filter: `AIBasePlanningSide=` (`+0x6D0`) is
    /// -1 or the house's side (`HouseTypeClass+0xBC`), as
    /// `FirstBuildableFromArray @ 0x005051E0` and `AI_BuildWalls @ 0x0050C340`
    /// test it.
    pub fn planned_for_side(&self, side_index: i32) -> bool {
        self.ai_base_planning_side == -1 || self.ai_base_planning_side == side_index
    }

    /// Building43BCBD..43BCD0 allocates at least one radio contact even when
    /// the signed type count is nonpositive. This is not the coordinate-query count.
    /// VERA clamps it to [`DOCK_CONTACT_LIMIT`].
    pub fn dock_contact_capacity(&self) -> u32 {
        self.number_of_docks.clamp(1, DOCK_CONTACT_LIMIT) as u32
    }

    /// Phobos `BuildingTypeExt::AircraftDockingDirs`: the landing heading for
    /// an aircraft in dock contact slot `slot`. A slot without its own
    /// `AircraftDockingDirN` falls back to `AircraftDockingDir`/slot 0, as the
    /// documentation defines those keys; an unknown or absent contact also
    /// reads slot 0. `None` means the building has no explicit override and
    /// the docking-default branch decides between `LandingDir`/`PoseDir` and
    /// the building's current facing.
    pub fn phobos_aircraft_docking_dir(&self, slot: Option<usize>) -> Option<u8> {
        let slot_zero = self.phobos_aircraft_docking_dirs.first().copied().flatten();
        match slot {
            Some(index) => self
                .phobos_aircraft_docking_dirs
                .get(index)
                .copied()
                .flatten()
                .or(slot_zero),
            None => slot_zero,
        }
    }

    /// Phobos `AircraftDockingDir.DefaultToPoseDir=` (BuildingType ART):
    /// whether a dock landing with no explicit `AircraftDockingDir*` falls
    /// through to the aircraft's `LandingDir`/`PoseDir` (`true`, the default)
    /// instead of the building's current `PrimaryFacing` (`false`). The
    /// building's ART key overrides the `[AudioVisual]` value in `global`.
    pub fn phobos_aircraft_docking_dir_default_to_pose_dir(&self, global: bool) -> bool {
        self.phobos_aircraft_docking_dir_default_to_pose_dir
            .unwrap_or(global)
    }

    /// Store this building's ART `AircraftDockingDir.DefaultToPoseDir=` value.
    pub(crate) fn project_phobos_aircraft_docking_dir_default_to_pose_dir(
        &mut self,
        art: &crate::rules::art_data::ArtRegistry,
    ) {
        self.phobos_aircraft_docking_dir_default_to_pose_dir = art
            .resolve_metadata_entry(&self.id, &self.image)
            .and_then(|entry| entry.phobos_aircraft_docking_dir_default_to_pose_dir);
    }

    /// BuildingType virtual used by the Building receive-damage prelude and
    /// the native base-reservation writer.
    ///
    /// gamemd-derived: `BuildingClass` vtable `+0x80` resolves through
    /// `0x00457620` to `BuildingTypeClass__Is1x1WithUndeploy @ 0x00465D40`.
    /// Ares 3.0 BuildingTypeClass_IsUndeployable 100101D0 (hook 0x465D4A)
    /// tests a custom foundation's own width and height, which
    /// `Foundation::dimensions` already answers.
    ///
    /// Phobos `BuildingTypeExt::ConsideredVehicle` replaces the whole stock
    /// answer at its `0x00465D40` `BuildingTypeClass_IsVehicle` hook, including
    /// types that do not have a 1x1 foundation or `UndeploysInto`.
    pub fn is_1x1_with_undeploy(&self) -> bool {
        if let Some(considered_vehicle) = self.phobos_considered_vehicle {
            return considered_vehicle;
        }
        self.undeploys_into.is_some() && self.foundation.dimensions() == (1, 1)
    }

    /// Mobile search arrays steer their own unarmed turret. Only vehicles
    /// that opt into a directional sector use the separate selection group.
    pub fn is_directional_radar(&self) -> bool {
        self.category == ObjectCategory::Vehicle
            && self.radar
            && self.radar_arc < 360
            && self.has_turret
            && !self.turret_spins
            && self.weapon_list.iter().all(Option::is_none)
    }

    /// BuildingType::ReadINI at 0x0046108A negates a negative `Power=`
    /// into the signed drain dword. INT_MIN stays negative on x86.
    pub fn power_drain(&self) -> i32 {
        if self.power < 0 {
            self.power.wrapping_neg()
        } else {
            0
        }
    }

    /// YRpp `BuildingTypeClass::CanTogglePower`, inlined in DetermineAction's
    /// power arm (`0x0069286F..0x00692891`) and Ares 3.0's (`1005C790`):
    /// `TogglePower=` (`+0x154A`) with a positive drain (`+0xEE4`) or
    /// `Powered=` (`+0x1573`).
    pub fn can_toggle_power(&self) -> bool {
        self.toggle_power && (self.power_drain() > 0 || self.powered)
    }

    /// BuildingClass::CanBeSelectedNow's type test (`0x00459C03`): whether a
    /// band box may select the building, [`Self::is_1x1_with_undeploy`]; Ares
    /// 3.0 BuildingClass_CanBeSelectedNow_MassSelectable 10013CF0 lets
    /// `MassSelectable=` override it.
    pub fn band_selectable(&self) -> bool {
        self.band_selectable_in(false)
    }

    /// [`Self::band_selectable_in`] with an extension hook that makes the
    /// `0x00465D40` type query answer true (Phobos `BuildingTypeSelectable`);
    /// Ares `MassSelectable=` (`0x00459C03`) still overrides the result.
    pub(crate) fn band_selectable_in_with_type_query_hook(
        &self,
        per_factory_queues: bool,
        type_query_hook: bool,
    ) -> bool {
        self.building_type_ext.mass_selectable(
            type_query_hook
                || self.is_1x1_with_undeploy()
                || (per_factory_queues && self.has_factory()),
        )
    }

    /// [`Self::band_selectable`], where VERA's `PerFactoryQueues=yes` makes a
    /// factory (`Factory=`) mass selectable unless `MassSelectable=no` says
    /// otherwise (docs/en/multi-factory-production.md).
    pub fn band_selectable_in(&self, per_factory_queues: bool) -> bool {
        self.band_selectable_in_with_type_query_hook(per_factory_queues, false)
    }

    /// The slot the per-class House and HouseType factor getters select by the
    /// type's RTTI: InfantryType 0, UnitType 1, AircraftType 2, BuildingType 3,
    /// or 4 for a `BuildCat=Combat` BuildingType (`+0xE08 == 5`)
    /// (`HouseClass::GetCostBonus @ 0x0050BDF0`,
    /// `HouseClass::GetAccumulatedBonus @ 0x0050BEB0`, the build-time factor
    /// `0x0050C0A0`).
    pub fn factor_slot(&self) -> usize {
        match self.category {
            ObjectCategory::Infantry => 0,
            ObjectCategory::Vehicle => 1,
            ObjectCategory::Aircraft => 2,
            ObjectCategory::Building if self.build_cat == Some(BuildCategory::Combat) => 4,
            ObjectCategory::Building => 3,
        }
    }

    /// Membership in the ruleset's ordered `[AI] BuildConst=` list.
    pub fn build_const_eligible(&self) -> bool {
        self.build_const_eligible
    }

    /// BuildingType gate used by the native base-reservation setter. With
    /// Ares, `BuildingExt::ExtData::IsBaseNormal @ 10011810` (hooks
    /// `0x00440C08` Unlimbo, `0x00445A72` Limbo, `0x00456370` the neighbour
    /// repair) answers `AIBaseNormal=` when set (only a read the Ares way sets
    /// it); a delivery's per-building `NoBaseNormal` belongs to the
    /// superweapon chain.
    pub fn base_reservation_writer_eligible(&self) -> bool {
        if let Some(normal) = self.building_type_ext.ai_base_normal {
            return self.category == ObjectCategory::Building && normal;
        }
        self.category == ObjectCategory::Building
            && (self.undeploys_into.is_none() || !self.resource_gatherer)
            && !self.is_1x1_with_undeploy()
    }

    /// gamemd's TechnoTypeClass `+0xC8F`: whether `AI_Update` runs the per-tick
    /// damage-Spark roll for this type (`0x006FACD9`). Only
    /// `InfantryTypeClass::ReadINI` writes it: every pass clears it
    /// (`0x005240BD`) and a pass that reads the type's section sets it when
    /// `Cyborg` holds (`0x005243DD..0x005243E7`). So the last Rules pass
    /// (usually the map) must have the section; other leaves keep the ctor 0.
    /// Ares skips the clear, so there any pass that sets it keeps it set.
    /// Dormant in stock YR (no `Cyborg=yes` types).
    pub fn emits_damage_spark(&self) -> bool {
        self.damage_sparks
    }

    /// `BuildingClass` vt+0x284 (`0x00455DA0`, HasRallyPoint): a
    /// Factory=UnitType or InfantryType, UnitRepair or Cloning building. The
    /// rally click archives only on these, and their rally lines draw.
    pub fn has_rally_line(&self) -> bool {
        matches!(
            self.factory_type(),
            Some(FactoryType::InfantryType | FactoryType::UnitType)
        ) || self.unit_repair
            || self.cloning
            || self.ares_cloning_facility()
    }

    /// Ares BuildingClass_IsFactory_CloningFacility (hook `0x00455DA0` ->
    /// `10041560`): a `CloningFacility=` building answers true.
    fn ares_cloning_facility(&self) -> bool {
        self.production.cloning_facility()
    }

    /// Phobos `DroppodTypeClass` values this type authored.
    pub fn phobos_drop_pod(&self) -> &crate::rules::object_type::PhobosDropPod {
        &self.phobos_drop_pod
    }

    /// Replace this type's `DroppodTypeClass` values with those a reached
    /// Rules pass read.
    pub(crate) fn project_phobos_drop_pod(
        &mut self,
        drop_pod: crate::rules::object_type::PhobosDropPod,
    ) {
        self.phobos_drop_pod = drop_pod;
    }
}
