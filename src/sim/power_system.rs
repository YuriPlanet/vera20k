//! Per-player power state tracking and low-power effects.
//!
//! RA2's power system sums each building's `Power=` value per player:
//! positive values generate power (scaled by building health), negative
//! values consume power (always at full rated value). When drain exceeds
//! output the player enters "low power", disabling `Powered=yes` buildings
//! and slowing production.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/ (ObjectType, GeneralRules) and sim/ (EntityStore).
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use std::collections::BTreeMap;

use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::util::native_x87::MaskedX87Value;

/// Building `+0x544`, the actual health `BuildingClass::AI` last sampled
/// for its House's power. The constructor (`0x0043B78F`) and a successful
/// ordinary Unlimbo (`0x00440D2D`) reset it to zero ([`Self::reset`]). The
/// sample (`0x00440042..0x00440074`, [`Self::sample`]) stores a changed
/// health and has the owning House reassess its power. A repair changes
/// actual health without invalidating the House; the next sample does, and
/// any other native dirty writer can expose that live health through an
/// earlier House assessment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct PowerHealthSample(i32);

impl PowerHealthSample {
    /// The sampled health.
    pub(crate) const fn get(self) -> i32 {
        self.0
    }

    /// Whether [`Self::sample`] of `current` changes the sample.
    pub(crate) const fn differs(self, current: i32) -> bool {
        self.0 != current
    }

    /// Sample `current`: answers whether it changed, which invalidates the
    /// owning House's power.
    pub(crate) fn sample(&mut self, current: i32) -> bool {
        if !self.differs(current) {
            return false;
        }
        self.0 = current;
        true
    }

    /// The constructor's and Unlimbo's reset to zero.
    pub(crate) fn reset(&mut self) {
        self.0 = 0;
    }
}

/// Per-House power totals retained until native House+5778 is invalidated.
/// Original gamemd.exe exposes these same retained
/// values through its IHouse interface, rather than reassessing on a query.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PowerState {
    /// Derived trainer override: real totals and outage timers remain untouched.
    #[serde(skip)]
    debug_full_power: bool,
    #[serde(skip)]
    debug_power_changed: bool,
    /// Signed retained generation at House+53A4. `Power_Output4F6A00`
    /// returns interface+5380, where that IHouse receiver is House+24.
    /// The query does not clamp; assessment and the later House clamp own it.
    total_output: i32,
    /// Signed retained drain at House+53A8. `Power_Drain4F6A10` returns
    /// interface+5384 unchanged, including before the House4F87FF clamp.
    total_drain: i32,
    /// House+577B: an admitted positive-output Building has DrainingMe.
    #[serde(default)]
    has_drained_power_source: bool,
    /// Native signed House power ratio is below one.
    is_low_power: bool,
    /// House+2A4/+2AC, read through the shared native countdown owner.
    blackout_timer: crate::sim::timer::CdTimer,
    /// House ctor4F5C5F/4F5C66 initializes both dirty bytes to one.
    power_dirty: bool,
    radar_dirty: bool,
    /// House+2B0/+2B8, the radar outage `CreateRadarOutage @ 0x0050BCD0`
    /// starts (the Lightning Storm, and trigger action 139 RadarBlackout
    /// `0x006E3B40` in `sim::trigger_runtime`). The constructor seeds it like the
    /// blackout timer (`0x004F5843..0x004F584F`).
    radar_outage_timer: crate::sim::timer::CdTimer,
    /// VERA-derived per-owner projection of508DF0's client-local radar
    /// result. Native stores its one local result at Tactical+14D8, not in
    /// House. Inputs are the radar outage, Scenario FreeRadar, cached power
    /// and owned buildings; the projection updates only at the reached
    /// House+5779 receiver.
    radar_available: bool,
    /// Ares HouseExt power the Battery super weapon lends.
    #[serde(default)]
    ares: AresHousePower,
    /// The drain Phobos last worked the spare power out from, kept only
    /// while the spare power scales with drain ([`Self::power_surplus`]).
    /// Zero is the House constructor's drain (`0x004F59A4`), which Phobos'
    /// constructor hook (`0x004F6532`) works from.
    #[serde(default)]
    surplus_drain: i32,
}

/// Ares HouseExt's battery fields (`src/Ext/House/Body.h`): AuxPower
/// (+0x0C), BatteryCount (+0x10), BatteryKeepOnline (+0x70) and
/// BatteryOverpower (+0x7C), written only by SW_Battery's Activate
/// (`0x1006EBD0`) and Deactivate (`0x1006EC40`) here. Lists hold one entry per
/// active battery's BuildingType. Trigger action 0x92 also adds AuxPower
/// ([`PowerState::add_aux_power`]); script action 0x41 does natively but is
/// not ported.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresHousePower {
    aux_power: i32,
    battery_count: i32,
    keep_online: Vec<String>,
    overpower: Vec<String>,
}

impl Default for PowerState {
    fn default() -> Self {
        Self {
            debug_full_power: false,
            debug_power_changed: false,
            total_output: 0,
            total_drain: 0,
            has_drained_power_source: false,
            is_low_power: false,
            //HouseCtor4F583D seeds the native current frame. Scenario Houses
            //are constructed at0; the empty retained timer is not stopped−1.
            blackout_timer: crate::sim::timer::CdTimer::started(0, 0),
            power_dirty: true,
            radar_dirty: true,
            radar_outage_timer: crate::sim::timer::CdTimer::started(0, 0),
            radar_available: false,
            ares: AresHousePower::default(),
            surplus_drain: 0,
        }
    }
}

impl PowerState {
    /// The retained generation (House+53A4), without the trainer's override
    /// ([`Self::effective_totals`]).
    pub fn total_output(&self) -> i32 {
        self.total_output
    }

    /// The retained drain (House+53A8).
    pub fn total_drain(&self) -> i32 {
        self.total_drain
    }

    /// House::Update_Power_And_EVA5018DD..5018E1 adds retained drain
    /// immediately; it neither clamps nor sets the assessment dirty byte.
    pub(crate) fn add_building_drain(&mut self, drain: i32) {
        self.total_drain = self.total_drain.wrapping_add(drain);
        self.is_low_power = !self.retained_full_power();
    }

    /// House+577B.
    pub fn has_drained_power_source(&self) -> bool {
        self.has_drained_power_source
    }

    /// House+0x160B4, the spare power `AI_Choose_Building` keeps before it
    /// puts a power plant first (`0x004FE6FC..0x004FE71D`). Stock only
    /// zeroes it, in the constructor (`0x004F5DC6`). Under `[AI]
    /// EnablePowerSurplus=yes`, Phobos' `HouseExt::CalculatePowerSurplus`
    /// (src/Ext/House/Body.cpp at c783774a) writes `[AI] PowerSurplus` there
    /// when the house is made (hook `0x004F6532`) and after each count of its
    /// buildings (hook `0x00508D8D`); with `PowerSurplus.ScaleToDrainAmount`
    /// above 0, that times the counted drain over the amount.
    pub(crate) fn power_surplus(&self, rules: &RuleSet) -> i32 {
        let general = &rules.general;
        if !rules.phobos() || !general.enable_power_surplus {
            return 0;
        }
        let Some(scale) = surplus_drain_scale(rules) else {
            return general.power_surplus;
        };
        // One IEEE double divide and multiply, as Phobos' SSE2 build
        // (`Phobos.props`) does them, so every platform gets its bits; `as`
        // truncates and saturates like its clamp to int and `static_cast<int>`.
        let factor = f64::from(self.surplus_drain) / f64::from(scale);
        (f64::from(general.power_surplus) * factor) as i32
    }

    /// The retained low-power flag, without the trainer's override
    /// ([`Self::low_power`]).
    pub fn is_low_power(&self) -> bool {
        self.is_low_power
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_has_drained_power_source_for_test(&mut self, value: bool) {
        self.has_drained_power_source = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_low_power_for_test(&mut self, value: bool) {
        self.is_low_power = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_total_drain_for_test(&mut self, value: i32) {
        self.total_drain = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_total_output_for_test(&mut self, value: i32) {
        self.total_output = value;
    }

    pub(crate) fn invalidate(&mut self, radar: bool) {
        self.power_dirty = true;
        self.radar_dirty |= radar;
    }

    pub fn blackout_remaining(&self, binary_frame: u32) -> i32 {
        self.blackout_timer.remaining(binary_frame as i32)
    }

    /// House50BC90, also called by ForceShield6CD18B: replace the timer,
    /// including a shorter or zero duration, and dirty power only. Original
    /// setter/overlap controls are preserved in house_power_consumers.
    pub(crate) fn start_blackout(&mut self, binary_frame: u32, duration: i32) {
        self.blackout_timer.start(binary_frame as i32, duration);
        self.invalidate(false);
    }

    /// `HouseClass::CreateRadarOutage @ 0x0050BCD0`: restart the outage
    /// timer at `binary_frame` for `duration` frames, a shorter one too, and
    /// recheck radar (House+5779).
    pub(crate) fn start_radar_outage(&mut self, binary_frame: u32, duration: i32) {
        self.radar_outage_timer.start(binary_frame as i32, duration);
        self.radar_dirty = true;
    }

    /// House+5779 (RecheckRadar): the next House update reassesses radar.
    /// `LightningStorm::Start` sets it for the player (`0x0053A002`).
    pub(crate) fn recheck_radar(&mut self) {
        self.radar_dirty = true;
    }

    /// House4F84F1 admits both radar and SpySat from this same byte. Retain
    /// its entry value before the radar receiver clears it (508DF0).
    pub(crate) fn radar_recheck_pending(&self) -> bool {
        self.radar_dirty
    }

    /// `RadarClass::SetTacticalMapAvailable(1)` from the current house's
    /// defeat (`0x004FC21B`): the radar comes on whatever the house owns.
    pub(crate) fn set_tactical_map_available(&mut self) {
        self.radar_available = true;
    }

    /// House+5779 cleared without a radar recheck: once the current house is
    /// defeated `HouseClass::Update` skips `0x00508DF0` (`0x004F84FB`), and
    /// `HouseClass::Update_SpySat @ 0x00508F60` still clears the byte.
    pub(crate) fn skip_radar_recheck(&mut self) {
        self.radar_dirty = false;
    }

    /// A state its House update already assessed: nothing to recheck.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn settled_for_test() -> Self {
        Self {
            power_dirty: false,
            radar_dirty: false,
            ..Self::default()
        }
    }

    /// House+5779: the next House update reassesses radar.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn radar_recheck_for_test(&self) -> bool {
        self.radar_dirty
    }

    /// House+5778: the next House update reassesses power.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn power_recheck_for_test(&self) -> bool {
        self.power_dirty
    }

    /// House+2A4/+2AC.
    #[cfg(any(test, feature = "test-support"))]
    pub fn blackout_timer_for_test(&self) -> crate::sim::timer::CdTimer {
        self.blackout_timer
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_radar_outage_for_test(&mut self, timer: crate::sim::timer::CdTimer) {
        self.radar_outage_timer = timer;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn radar_outage_for_test(&self) -> crate::sim::timer::CdTimer {
        self.radar_outage_timer
    }

    pub(crate) fn hash_assessment_state(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.blackout_timer.hash(hasher);
        self.power_dirty.hash(hasher);
        self.radar_dirty.hash(hasher);
        self.radar_available.hash(hasher);
        // A house no outage ever reached keeps its established stream.
        if self.radar_outage_timer != crate::sim::timer::CdTimer::started(0, 0) {
            b"radar-outage-v1".hash(hasher);
            self.radar_outage_timer.hash(hasher);
        }
        // Likewise a House no battery ever reached.
        if self.ares != AresHousePower::default() {
            b"ares-house-power-v1".hash(hasher);
            self.ares.hash(hasher);
        }
        // And one whose spare power never scaled with its drain.
        if self.surplus_drain != 0 {
            b"phobos-surplus-drain-v1".hash(hasher);
            self.surplus_drain.hash(hasher);
        }
    }

    /// SW_Battery::Activate1006EBD0's House writes, then RecheckPower.
    pub(crate) fn activate_battery(
        &mut self,
        power: i32,
        keep_online: &[String],
        overpower: &[String],
    ) {
        self.ares.battery_count = self.ares.battery_count.wrapping_add(1);
        self.ares.aux_power = self.ares.aux_power.wrapping_add(power);
        self.ares.keep_online.extend_from_slice(keep_online);
        self.ares.overpower.extend_from_slice(overpower);
        self.invalidate(false);
    }

    /// Ares trigger action 0x92 (TActionExt::Execute 100396C0, hook
    /// 0x6DD8D7): HouseExt AuxPower += the action's Value2, then
    /// RecheckPower (House+5778).
    pub(crate) fn add_aux_power(&mut self, power: i32) {
        self.ares.aux_power = self.ares.aux_power.wrapping_add(power);
        self.invalidate(false);
    }

    /// SW_Battery::Deactivate1006EC40: the reverse writes; each list item
    /// erases its first equal entry (1006EB70), then RecheckPower.
    pub(crate) fn deactivate_battery(
        &mut self,
        power: i32,
        keep_online: &[String],
        overpower: &[String],
    ) {
        self.ares.battery_count = self.ares.battery_count.wrapping_sub(1);
        self.ares.aux_power = self.ares.aux_power.wrapping_sub(power);
        for (list, items) in [
            (&mut self.ares.keep_online, keep_online),
            (&mut self.ares.overpower, overpower),
        ] {
            for item in items {
                if let Some(index) = list.iter().position(|entry| entry == item) {
                    list.remove(index);
                }
            }
        }
        self.invalidate(false);
    }

    /// HouseExt BatteryCount > 0: the radar hook508E66 (Ares.dll 10024780).
    pub(crate) fn has_battery(&self) -> bool {
        self.ares.battery_count > 0
    }

    /// BatteryKeepOnline holds this BuildingType (hook4555D5, 100140B0).
    pub(crate) fn keeps_online(&self, building_type: &str) -> bool {
        self.ares
            .keep_online
            .iter()
            .any(|id| id.eq_ignore_ascii_case(building_type))
    }

    /// BatteryOverpower holds this BuildingType (hook44019D, 10014690).
    pub(crate) fn overpowers(&self, building_type: &str) -> bool {
        self.ares
            .overpower
            .iter()
            .any(|id| id.eq_ignore_ascii_case(building_type))
    }

    /// House4FCE30 and508D99..DC9: produced>=drained or drained==0 gives1;
    /// otherwise signed produced/drained is compared with1. With finite i32
    /// operands, a negative denominator reverses the strict less-than result.
    pub fn has_full_power(&self) -> bool {
        if self.debug_full_power {
            return true;
        }
        self.retained_full_power()
    }

    fn retained_full_power(&self) -> bool {
        self.total_output >= self.total_drain || self.total_drain <= 0
    }

    /// Gameplay-facing reading; retained native totals stay available for
    /// persistence and diagnostics even while the trainer supplies power.
    pub fn effective_totals(&self) -> (i32, i32) {
        if self.debug_full_power {
            return (self.total_output.max(self.total_drain), self.total_drain);
        }
        (self.total_output, self.total_drain)
    }

    /// YRpp's inline `HouseClass::HasLowPower`, `PowerOutput < PowerDrain &&
    /// PowerDrain`, which Ares compiles into each of its callers: the degrade
    /// (`HouseClass_Update_DamageDelay @ 100247A0`), the computer's power
    /// balancing (`UpdateTogglePower @ 100228A0`) and a spy's superweapon
    /// grant (`InfiltratedBy @ 10012000`). It reads the live totals, not the
    /// retained [`Self::is_low_power`] flag.
    pub(crate) fn has_low_power(&self) -> bool {
        let (output, drain) = self.effective_totals();
        output < drain && drain != 0
    }

    pub fn low_power(&self) -> bool {
        if self.debug_full_power {
            return false;
        }
        self.is_low_power
    }

    pub(crate) fn set_debug_full_power(&mut self, enabled: bool) -> bool {
        if self.debug_full_power == enabled {
            return false;
        }
        self.debug_full_power = enabled;
        self.debug_power_changed = true;
        self.invalidate(true);
        true
    }

    pub(crate) fn take_debug_power_changed(&mut self) -> bool {
        std::mem::take(&mut self.debug_power_changed)
    }

    /// House4F87FF..4F8825 clamps signed totals after its early power/radar
    /// receivers, before team creation and EVA. Factory's rate rewrite has
    /// already consumed the assessment's un-clamped totals at this point.
    pub(crate) fn clamp_negative_totals(&mut self) {
        self.total_output = self.total_output.max(0);
        self.total_drain = self.total_drain.max(0);
        self.is_low_power = !self.retained_full_power();
    }
}

/// Every House's power state. Native HouseClass holds these fields inline, so
/// a House's entry comes into being with its first power event and is never
/// removed; a House without one reads as a fresh `PowerState`. Entries change
/// only through `PowerState`'s operations.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct PowerStates {
    by_house: BTreeMap<InternedId, PowerState>,
}

impl PowerStates {
    /// House `house`'s power state.
    pub fn get(&self, house: &InternedId) -> Option<&PowerState> {
        self.by_house.get(house)
    }

    pub(crate) fn get_mut(&mut self, house: &InternedId) -> Option<&mut PowerState> {
        self.by_house.get_mut(house)
    }

    /// The House's power state, created fresh on its first use.
    pub(crate) fn house_mut(&mut self, house: InternedId) -> &mut PowerState {
        self.by_house.entry(house).or_default()
    }

    pub fn iter(&self) -> std::collections::btree_map::Iter<'_, InternedId, PowerState> {
        self.by_house.iter()
    }

    pub(crate) fn iter_mut(
        &mut self,
    ) -> std::collections::btree_map::IterMut<'_, InternedId, PowerState> {
        self.by_house.iter_mut()
    }

    /// Read view for the queries that take the House-keyed map.
    pub(crate) fn as_map(&self) -> &BTreeMap<InternedId, PowerState> {
        &self.by_house
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn map_mut_for_test(&mut self) -> &mut BTreeMap<InternedId, PowerState> {
        &mut self.by_house
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_map_for_test(by_house: BTreeMap<InternedId, PowerState>) -> Self {
        Self { by_house }
    }
}

impl std::ops::Index<&InternedId> for PowerStates {
    type Output = PowerState;

    fn index(&self, house: &InternedId) -> &PowerState {
        &self.by_house[house]
    }
}

/// Retail house power ratio (`output / drain` under 53-bit x87 chop).
/// Canonical implementation lives in `sim::sim_geo::native_power_ratio`.
pub(crate) use crate::sim::sim_geo::native_power_ratio;

/// BuildingClass::GetPowerDrain44E880: both immediate House registration
/// and the later assessment read this same live contribution. Health does
/// not scale drain; a nonzero upgrade count admits all three type slots.
pub(crate) fn building_power_drain(
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> i32 {
    if status.is_warped_out() || !entity.building_online() {
        return 0;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    let mut drain = object.power_drain();
    if entity.building.gap_generator.supercharged() {
        drain = drain.wrapping_add(object.extra_power.drain());
    }
    let upgrades = entity.building_upgrades();
    if upgrades.count() != 0 {
        for type_ref in upgrades.types().iter().flatten() {
            if let Some(upgrade) = interner.object_type(*type_ref, rules) {
                drain = drain.wrapping_add(upgrade.power_drain());
            }
        }
    }
    drain
}

/// The fields `BuildingClass::Is_Operational_For_Output` (vt+0x350,
/// `0x004555D0`) reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OperationalFacts {
    /// Building `+0x660` online latch and the retained charger charge levels
    /// (`BuildingCharge::operational_charge_levels`): stock counts one per
    /// charger, Phobos sums each charger's `ElectricAssaultLevel`.
    pub online: bool,
    pub tesla_chargers: i32,
    /// The charge levels that bypass power (`0x004555D5` EDI = 2). Ares's
    /// hook there (100140B0) passes 0 for a `Battery.KeepOnline` type.
    /// Phobos `Overpower.KeepOnline` replaces 2; a negative value never
    /// bypasses power.
    pub charger_bypass: i32,
    /// Ares's `Battery.KeepOnline` hook passes a zero threshold and skips the
    /// charge comparison entirely; set when `charger_bypass` came from that
    /// path. Phobos' zero threshold does compare the summed layers.
    pub charger_bypass_ignores_charge: bool,
    /// `+0x504` EMP time and `+0x6C` Health.
    pub emp_remaining: i32,
    pub health: i32,
    /// Type `+0x1573` Powered and `+0xEE4` drain (the negated negative
    /// `Power=`, [`crate::rules::object_type::ObjectType::power_drain`]).
    pub powered: bool,
    pub power_drain: i32,
    /// Type `+0x1574` PoweredSpecial; the owner's blackout timer
    /// (`House+0x2A4/+0x2AC`) has time left or `House+0x577B` is set.
    pub powered_special: bool,
    pub owner_outage: bool,
    /// Type `+0x1552` NeedsEngineer, Building `+0x6CC` HasEngineer.
    pub needs_engineer: bool,
    pub has_engineer: bool,
    /// vt+0x184: current mission, or queued when current is -1.
    pub effective_mission: i32,
}

/// `BuildingClass::Is_Operational_For_Output @ 0x004555D0`. The house power
/// ratio (`0x004FCE30`, below 1.0) is read only for a Powered building with a
/// positive drain.
pub(crate) fn is_operational_for_output(
    facts: &OperationalFacts,
    power_below_full: impl FnOnce() -> bool,
) -> bool {
    // Phobos' negative KeepOnline means "never keep online"; the stock and
    // Ares thresholds are non-negative counts. Ares' Battery path skips the
    // charge comparison entirely, even when the summed layers are negative.
    let charge_bypasses = facts.charger_bypass_ignores_charge
        || (facts.charger_bypass >= 0 && facts.tesla_chargers >= facts.charger_bypass);
    if !facts.online && !charge_bypasses {
        return false;
    }
    if facts.emp_remaining > 0 || facts.health == 0 {
        return false;
    }
    if facts.powered && facts.power_drain > 0 && power_below_full() && !charge_bypasses {
        return false;
    }
    if facts.powered_special && facts.owner_outage {
        return false;
    }
    (!facts.needs_engineer || facts.has_engineer)
        && facts.effective_mission != 0x12
        && facts.effective_mission != 0x13
}

/// Original44E85F calls5F5C60, then FIMUL and _ftol: the host's x87
/// signed-health/live-Strength ratio times its output.
fn health_scaled_output(power: i32, health: Health, strength: i32) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    X87::ftol_i32_low_masked(X87::mul(
        health.ratio(strength),
        X87::load_i32(power),
    ))
}

/// Phobos `ApplyPowerEnhancers`' shared selection: every active same-owner
/// enhancer that names the target adds its `Amount` and multiplies the running
/// binary32 `Factor`; `PowerPlantEnhancer.MaxCount` limits how many enhancers
/// of one type apply. A positive `Range` (leptons) rejects enhancers farther
/// from the target. Returns the factor and additive amount, the amount in the
/// unit path's `std::int64_t` width: Phobos sums `Amount` in `T`, so the
/// building instantiation wraps in `i32` and takes it back there.
fn power_enhancer_multipliers(
    target: &crate::rules::object_type::ObjectType,
    plant: &GameEntity,
    enhancers: &[(&GameEntity, &crate::rules::object_type::ObjectType)],
) -> (f32, i64) {
    let mut factor = 1.0f32;
    let mut amount = 0i64;
    let mut applied: std::collections::HashMap<InternedId, i32> = std::collections::HashMap::new();
    for (enhancer, enhancer_type) in enhancers {
        if enhancer.owner() != plant.owner()
            || !enhancer_type.power_plant_enhancer_enhances(&target.id)
        {
            continue;
        }
        let range = enhancer_type.power_plant_enhancer_range();
        if range > 0 && power_plant_enhancer_distance(enhancer, plant) > range {
            continue;
        }
        let max = enhancer_type.power_plant_enhancer_max_count();
        if max > 0 {
            let count = applied.entry(enhancer.type_ref()).or_insert(0);
            if *count >= max {
                continue;
            }
            *count += 1;
        }
        factor *= enhancer_type.power_plant_enhancer_factor();
        amount = amount.wrapping_add(i64::from(enhancer_type.power_plant_enhancer_amount()));
    }
    (factor, amount)
}

/// Phobos `BuildingTypeExt::GetEnhancedPower<int>`: the `int` instantiation
/// multiplies in binary32 and rounds with `std::round`, unconditionally, and
/// sums its `Amount` in `i32` as its `T` is.
fn enhanced_power(
    target: &crate::rules::object_type::ObjectType,
    output: i32,
    plant: &GameEntity,
    enhancers: &[(&GameEntity, &crate::rules::object_type::ObjectType)],
) -> (i32, i32) {
    let (factor, amount) = power_enhancer_multipliers(target, plant, enhancers);
    let power = (output as f32 * factor).round() as i32;
    (power, amount as i32)
}

/// Phobos `BuildingTypeExt::GetEnhancedPower<std::int64_t>`: the unit path
/// widens the output to binary64 for the product and sums the additive amount
/// in `i64`. `GetUnitPower` then enhances only positive supply.
fn enhanced_unit_power(
    target: &crate::rules::object_type::ObjectType,
    output: i64,
    plant: &GameEntity,
    enhancers: &[(&GameEntity, &crate::rules::object_type::ObjectType)],
) -> (i64, i64) {
    let (factor, amount) = power_enhancer_multipliers(target, plant, enhancers);
    ((output as f64 * f64::from(factor)).round() as i64, amount)
}

/// `pEnhancer->DistanceFrom(pPowerPlant)`: `ObjectClass::Distance_To @
/// 0x005F6440` from the enhancer's GetCoords to the plant's, less the plant's
/// foundation.
fn power_plant_enhancer_distance(enhancer: &GameEntity, plant: &GameEntity) -> i32 {
    use crate::sim::movement::ground_pose::object_center_xy;
    let (width, height) = plant.seldom.type_facts.foundation().dimensions();
    crate::util::native_x87::object_planar_distance(
        object_center_xy(enhancer),
        object_center_xy(plant),
        Some((i32::from(width), i32::from(height))),
    )
}

/// Phobos `HouseExt::PowerPlantEnhancers`: the owner's active registered
/// enhancer buildings, in the same building order the power assessment scans.
/// Destroyed, limboed, offline and non-enhancing buildings drop out.
fn active_power_plant_enhancers<'a>(
    entities: &'a EntityStore,
    building_order: &'a [u64],
    rules: &'a RuleSet,
    interner: &'a crate::sim::intern::StringInterner,
) -> Vec<(&'a GameEntity, &'a crate::rules::object_type::ObjectType)> {
    building_order
        .iter()
        .filter_map(|&id| {
            let (entity, core) = entities.get_with_core(id)?;
            if entity.category() != EntityCategory::Structure
                || !entity.is_power_plant_enhancer_active(core.status(), core.health())
            {
                return None;
            }
            let object = interner.object_type(entity.type_ref(), rules)?;
            object.is_power_plant_enhancer().then_some((entity, object))
        })
        .collect()
}

/// Phobos `PowerPlant.DamageFactor`: the health-driven output loss. The
/// default 1.0 keeps the stock x87 product ([`health_scaled_output`]); 0.0
/// ignores health; any other value follows the hook's binary64 formula and
/// clamps at zero. Phobos is built with `/arch:SSE2` (`Phobos.props`), so its
/// 1.0 product rounds to nearest where the stock product kept here chops; see
/// the residuals in `docs/en/phobos-power-plant-enhancer.md`.
fn scaled_power_plant_output(
    power: i32,
    damage_factor: f64,
    health: Health,
    strength: i32,
) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    if damage_factor == 1.0 {
        health_scaled_output(power, health, strength)
    } else if damage_factor == 0.0 {
        power
    } else {
        let ratio = health.ratio(strength);
        let health = f64::from_bits(X87::store_f64_masked_chop(ratio).bits());
        ((f64::from(power) * (1.0 - damage_factor + damage_factor * health)) as i32).max(0)
    }
}

/// Whether Phobos' unit power accounting is active. `UnitPowerDrain=` is
/// read in the Phobos scope, so its presence also selects the extension; the
/// explicit `rules.phobos()` test keeps a direct `Phobos=no` projection off.
pub(crate) fn unit_power_enabled(rules: &RuleSet) -> bool {
    rules.phobos() && rules.general.unit_power_drain
}

/// The categories Phobos' `UpdateUnitPower` counts. Buildings keep their own
/// native `Power=` path and are not part of it.
const UNIT_POWER_CATEGORIES: [EntityCategory; 3] = [
    EntityCategory::Infantry,
    EntityCategory::Unit,
    EntityCategory::Aircraft,
];

/// Whether `category` contributes unit power. The dirty hooks use the same
/// set the total loops over.
pub(crate) fn unit_power_counts(category: EntityCategory) -> bool {
    UNIT_POWER_CATEGORIES.contains(&category)
}

/// Phobos `HouseExt::UpdateUnitPower`: sum each present InfantryType,
/// UnitType and AircraftType's `Power=` by the native on-map counter
/// (`HouseClass::CountOwnedAndPresent`, `0x0049FAE0`). Positive values add
/// output, negative values add drain; the count can be negative after repeated
/// removal, as the native counter can. Buildings and their health scaling stay
/// in [`recalculate_power_for_owner`].
///
/// This count-only form is used by fixtures that have no live unit instances,
/// and as the base of [`unit_power_totals_for_owner`]. Phobos keeps the unit
/// subtotal in `i64` and clamps the combined building+unit total once, so this
/// returns `i64` too.
pub(crate) fn unit_power_totals_for_house(
    house: &HouseState,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> (i64, i64) {
    if !unit_power_enabled(rules) {
        return (0, 0);
    }
    let mut produced = 0i64;
    let mut drained = 0i64;
    for category in UNIT_POWER_CATEGORIES {
        for (type_id, count) in house.tracking().active_type_counts(category) {
            if count == 0 {
                continue;
            }
            let Some(object) = interner.object_type(type_id, rules) else {
                continue;
            };
            let power = i64::from(object.power);
            let amount = power.saturating_mul(i64::from(count));
            if power > 0 {
                produced = produced.saturating_add(amount);
            } else {
                // Phobos' `addPower` subtracts a non-positive value, so a
                // negative count reduces the drain instead of adding output.
                drained = drained.saturating_sub(amount);
            }
        }
    }
    (produced, drained)
}

/// Phobos `HouseExt::UpdateUnitPower` with live unit instances: for every
/// type named by an active `PowerPlantEnhancer.AffectTypes`, replace the
/// counted base contribution of each live instance with `GetUnitPower`.
///
/// Phobos enhances only the positive supply; a unit's drain remains its base
/// `|Power|`. Ranges are measured from the unit to the enhancer, and
/// `PowerPlantEnhancer.MaxCount` limits each enhancer type per unit. The
/// instance filter matches `CountOwnedAndPresent`: alive and not in limbo;
/// infantry additionally skip `Technician` and `DontScore`.
///
/// Each named type walks its category from the start until the counter is
/// reached, as Phobos walks `InfantryClass::Array` and the other global arrays,
/// so a range enhancer naming a unit type costs one category scan per house
/// per tick on a 20,000-unit map.
pub(crate) fn unit_power_totals_for_owner(
    house: &HouseState,
    owner: InternedId,
    entities: &EntityStore,
    building_order: &[u64],
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> (i64, i64) {
    let (mut produced, mut drained) = unit_power_totals_for_house(house, rules, interner);
    if !unit_power_enabled(rules) {
        return (produced, drained);
    }
    let enhancers = active_power_plant_enhancers(entities, building_order, rules, interner);
    if enhancers.is_empty() {
        return (produced, drained);
    }

    for category in UNIT_POWER_CATEGORIES {
        for (type_id, count) in house.tracking().active_type_counts(category) {
            if count <= 0 {
                continue;
            }
            let Some(object) = interner.object_type(type_id, rules) else {
                continue;
            };
            if !enhancers
                .iter()
                .any(|(_, enhancer)| enhancer.power_plant_enhancer_enhances(&object.id))
            {
                continue;
            }
            let mut remaining = count;
            for entity in entities.values_of_category(category) {
                if remaining == 0 {
                    break;
                }
                if entity.owner() != owner
                    || entity.type_ref() != type_id
                    || !entities.is_alive(entity.stable_id())
                    || entities.in_limbo(entity.stable_id())
                    || (category == EntityCategory::Infantry
                        && (entity.is_nominal_survivor() || entity.tracking_facts().dont_score()))
                {
                    continue;
                }
                let base_power = i64::from(object.power);
                let (power, extra) =
                    enhanced_unit_power(object, base_power.max(0), entity, &enhancers);
                let output = power.saturating_add(extra).max(0);
                let drain = (-base_power).max(0);
                if base_power > 0 {
                    produced = produced.saturating_sub(base_power);
                } else {
                    drained = drained.saturating_sub(drain);
                }
                produced = produced.saturating_add(output);
                drained = drained.saturating_add(drain);
                remaining -= 1;
            }
        }
    }
    (produced, drained)
}

/// Phobos `HouseExt::RecheckUnitPower`: with unit power enabled, a live
/// enhancer whose positive `Range` names any non-building type makes the
/// house's power dirty every update, because a unit can move into or out of
/// the ring without a count change.
pub(crate) fn unit_power_requires_recheck(
    entities: &EntityStore,
    building_order: &[u64],
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> bool {
    if !unit_power_enabled(rules) {
        return false;
    }
    active_power_plant_enhancers(entities, building_order, rules, interner)
        .iter()
        .any(|(_, enhancer)| {
            enhancer.power_plant_enhancer_range() > 0
                && enhancer
                    .power_plant_enhancer_affect_types()
                    .iter()
                    .any(|name| {
                        rules
                            .object_in_category(ObjectCategory::Infantry, name)
                            .is_some()
                            || rules
                                .object_in_category(ObjectCategory::Vehicle, name)
                                .is_some()
                            || rules
                                .object_in_category(ObjectCategory::Aircraft, name)
                                .is_some()
                    })
        })
}

/// Recalculate power totals for a single owner from their buildings, plus the
/// Phobos unit contribution after native building zeroing. The unit
/// contribution is passed separately because the building path is also used by
/// fixtures without a House.
///
/// Building44E85F..44E86A multiplies native signed-health/live-Strength x87
/// ratio by the signed output contribution and consumes _ftol's low EAX.
/// Ratio-first PC53/chop arithmetic intentionally differs from integer division.
/// Drain is always the full rated `|Power|` regardless of health, plus a
/// super-charged gap generator's negated `ExtraPower=`.
///
/// `UnitAbsorb`/`InfantryAbsorb` buildings (e.g., Yuri Bio-Reactor) add
/// `ExtraPower × OccupantCount` to their pre-scaled output when at least
/// one passenger is garrisoned and `ExtraPower > 0`. The bonus is HP-scaled
/// alongside the base power.
///
/// If spy blackout is active, output is forced to 0 after summation.
fn recalculate_power_for_owner(
    state: &mut PowerState,
    entities: &EntityStore,
    building_order: &[u64],
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
    require_discovery: bool,
    unit_power: (i64, i64),
) {
    // Ares HouseClass_UpdatePower_Auxiliary10024650 (hook 508C7F) starts
    // the counters from HouseExt AuxPower: positive as output, negative as
    // drain (the 32-bit negation wraps).
    let ares = rules.ares_form();
    // Phobos plays in this game only when a game's data holds one of its keys
    // (`rules::phobos_switch`); a retail game keeps the stock paths below.
    let phobos = rules.phobos();
    let (mut produced, mut drained): (i32, i32) = if ares {
        (
            state.ares.aux_power.max(0),
            state.ares.aux_power.wrapping_neg().max(0),
        )
    } else {
        (0, 0)
    };
    let mut has_drained_power_source = false;
    // Phobos `HouseExt::PowerPlantEnhancers`: this owner's active registered
    // enhancer buildings. The list is derived from the same building order the
    // assessment scans, so destroyed, limboed and offline enhancers drop out.
    let enhancers = if phobos {
        active_power_plant_enhancers(entities, building_order, rules, interner)
    } else {
        Vec::new()
    };
    // House508C8B..508D3E scans the retained House+68 roster, not all stored
    // entities. Destroy/expiry4FBC1C removes a building before an Explodes
    // zero-fuse body necessarily leaves the map. It skips NULL, limbo(+81),
    // unmarked(+74), and (campaign-only508CC7) undiscovered(+41B) entries;
    // health, Alive and death do not gate it.
    for &id in building_order {
        let Some((entity, core)) = entities.get_with_core(id) else {
            continue;
        };
        let status = core.status();
        if status.in_limbo()
            || !status.cell_marked()
            || (require_discovery && !entity.seldom.discovery.discovered_by_current_house())
        {
            continue;
        }
        let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
            continue;
        };

        // A building still building up counts as well. Native
        // AI_AssessPower iterates every live owned building and lets
        // GetPowerOutput/GetPowerDrain decide its contribution; it has no
        // construction-state exclusion.

        // A building being warped out gives and takes nothing
        // (GetPowerOutput `0x0044E7C7`, GetPowerDrain `0x0044E885`), nor
        // does an offline one (Building+660): GetPowerDrain returns 0 before
        // any addend (`0x0044E88F`), GetPowerOutput after summing a positive
        // total (`0x0044E855`; a non-positive total is 0 anyway), and
        // House508D1E's drained-source test repeats that zero output.
        if status.is_warped_out() || !entity.building_online() {
            continue;
        }

        // Numeric comparison corpus: tools/spatial_oracle/power_health.json.
        // House campaign registration remains a separate lifecycle input.
        // The independent Tesla weapon latch (+661) is not the power-output
        // multiplier at +668.
        // Producer branch: base = max(Power, 0), plus ExtraPower × occupants
        // for InfantryAbsorb/UnitAbsorb buildings (gate is strict on all
        // three conditions, matching gamemd's GetPowerOutput).
        let mut output_contribution: i32 = obj.power.max(0);
        let extra_output = obj.extra_power.output();
        if obj.absorbs_passengers() && extra_output > 0 {
            let occupants = entity.passenger_role().cargo().map_or(0, |c| c.count()) as i32;
            if occupants > 0 {
                output_contribution =
                    output_contribution.wrapping_add(extra_output.wrapping_mul(occupants));
            }
        }
        // Original44E826..44E84D and44E8B5..44E8DA (Steam gamemd):
        // a nonzero count admits all three installed Type slots, including
        // sparse slots beyond the count. Sum before scaling the host's HP;
        // installed upgrades do not own independent power contributors.
        // Native controls: spatial_oracle/building_upgrades.json `power`.
        // Phobos `BuildingClass_GetPowerOutput_Enhancer` (`0x44E826`) replaces
        // that sum: a plant under EMP outputs nothing (its `HasPower` test is
        // the Building+660 one above), and each enhancer naming the host's or
        // an upgrade's type applies to that type's output.
        let (power, extra_power) = if phobos {
            if entity.emp_remaining() > 0 {
                (0, 0)
            } else {
                let (mut power, mut extra) =
                    enhanced_power(obj, output_contribution, entity, &enhancers);
                let upgrades = entity.building_upgrades();
                if upgrades.count() != 0 {
                    for type_ref in upgrades.types().iter().flatten() {
                        let Some(upgrade) = interner.object_type(*type_ref, rules) else {
                            continue;
                        };
                        let (upgrade_power, upgrade_extra) =
                            enhanced_power(upgrade, upgrade.power.max(0), entity, &enhancers);
                        power = power.wrapping_add(upgrade_power);
                        extra = extra.wrapping_add(upgrade_extra);
                    }
                }
                (power, extra)
            }
        } else {
            let upgrades = entity.building_upgrades();
            if upgrades.count() != 0 {
                for type_ref in upgrades.types().iter().flatten() {
                    let Some(upgrade) = interner.object_type(*type_ref, rules) else {
                        continue;
                    };
                    output_contribution = output_contribution.wrapping_add(upgrade.power.max(0));
                }
            }
            (output_contribution, 0)
        };
        // Ares 3.0 BuildingClass_PowerProduced_EMP 10014440 (hook
        // 0x0044E855): an EMP'd plant (`+0x504` > 0) skips the positive sum
        // to 0x0044E873 and outputs nothing; Ares EMP leaves its online latch
        // set. Phobos' replacement above already zeroes it.
        let (power, extra_power) = if !phobos && ares && entity.emp_remaining() > 0 {
            (0, 0)
        } else {
            (power, extra_power)
        };
        if power.wrapping_add(extra_power) > 0 {
            // Original44E85F calls5F5C60, then FIMUL and _ftol; House508CFF
            // adds the signed returned dword with wrapping ADD. No max(1),
            // health clamp or integer product precedes the native division.
            let output = if phobos {
                scaled_power_plant_output(
                    power,
                    obj.power_plant_damage_factor(),
                    core.health(),
                    obj.strength,
                )
                .wrapping_add(extra_power)
            } else {
                health_scaled_output(power, core.health(), obj.strength)
            };
            produced = produced.wrapping_add(output);
            //508D1E calls70FEC0 (DrainingMe != null), then repeats the
            // live GetPowerOutput getter and tests its signed result >0.
            if let Some(drainer) = entity.drain.draining_me()
                && output > 0
            {
                // Ares 3.0 10024690 (hook 0x508D32): when the plant or its
                // drainer is `Drain.Local`, the plant gives up `output`
                // limited by the drainer's and then the plant's
                // `Drain.Amount` (a non-positive amount n: at least -n), in
                // place of zeroing the whole House output.
                let local: Option<i32> = if ares {
                    let drainer = entities
                        .get(drainer)
                        .filter(|drainer| interner.try_resolve(drainer.type_ref()).is_some())
                        .and_then(|drainer| interner.object_type(drainer.type_ref(), rules))
                        .map_or((false, 0), |kind| kind.techno_combat().roles().drain());
                    let plant = obj.techno_combat().roles().drain();
                    (plant.0 || drainer.0).then(|| {
                        let limit = |value: i32, limit: i32| {
                            if limit <= 0 {
                                value.max(limit.wrapping_neg())
                            } else {
                                value.min(limit)
                            }
                        };
                        limit(limit(output, drainer.1), plant.1)
                    })
                } else {
                    None
                };
                match local {
                    Some(drain) if drain > 0 => produced = produced.wrapping_sub(drain),
                    Some(_) => {}
                    None => has_drained_power_source = true,
                }
            }
        }

        // Drain branch: always full rated value regardless of health.
        // Parser46108A NEG and House508D16 ADD both consume dwords.
        drained = drained.wrapping_add(building_power_drain(entity, status, rules, interner));
    }

    //508D4A stores the assessment byte;508D79 forces output to zero for
    // either the outage timer or a drained positive-output contributor.
    // Ares 3.0 10024760 (hook 0x508D4A) first raises a negative total, which
    // only a local drain leaves, to zero.
    if ares {
        produced = produced.max(0);
    }
    state.has_drained_power_source = has_drained_power_source;
    if state.blackout_remaining(binary_frame) > 0 || has_drained_power_source {
        produced = 0;
    }
    // Phobos `HouseClass_UpdatePower_AfterBuildings` (hook 0x00508D8D) adds
    // unit power after native building zeroing, so a blackout or drained
    // building does not erase a unit's own contribution. It keeps the combined
    // building+unit total in `i64` and clamps each final total to `i32` once,
    // unlike clamping the unit subtotal before this addition.
    let (unit_output, unit_drain) = unit_power;
    let produced = i64::from(produced).saturating_add(unit_output);
    let drained = i64::from(drained).saturating_add(unit_drain);
    let produced = produced.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let drained = drained.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;

    state.total_output = produced;
    state.total_drain = drained;
    state.is_low_power = !state.retained_full_power();
    // Phobos `HouseClass_UpdatePower_AfterBuildings` (hook 0x00508D8D, past
    // the zeroing at 0x00508D79) works the spare power out again from this
    // drain. Without Phobos' `AI.Power`, its `UpdateAIPower` drain is this one.
    if surplus_drain_scale(rules).is_some() {
        state.surplus_drain = drained;
    }
}

/// `PowerSurplus.ScaleToDrainAmount` when Phobos' spare power scales with
/// the house's drain in this game ([`PowerState::power_surplus`]).
fn surplus_drain_scale(rules: &RuleSet) -> Option<i32> {
    let general = &rules.general;
    let scale = general.power_surplus_scale_to_drain_amount;
    (rules.phobos() && general.enable_power_surplus && scale > 0).then_some(scale)
}

/// Fixture-only assessment of supplied buildings. Production visits each
/// House through Simulation's native House receiver, using its own dirty
/// bytes and ordered building list. Kernel fixtures explicitly invalidate
/// every assessment because they mutate EntityStore without lifecycle calls.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tick_power_states(
    power_states: &mut PowerStates,
    entities: &mut EntityStore,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
) {
    // House state outlives its last contributing building. Revisit retained
    // owners too: an empty contribution set must clear totals and keep the
    // existing blackout/transition clock advancing after Unmark or removal.
    let mut owners: Vec<InternedId> = power_states.as_map().keys().copied().collect();
    owners.extend(
        entities
            .values()
            .filter(|entity| entity.category() == EntityCategory::Structure)
            .map(GameEntity::owner),
    );
    owners.sort_unstable();
    owners.dedup();

    for &owner_id in &owners {
        let state = power_states.house_mut(owner_id);
        state.invalidate(true);
        let buildings: Vec<u64> = entities
            .values()
            .filter(|entity| {
                entity.owner() == owner_id && entity.category() == EntityCategory::Structure
            })
            .map(|entity| entity.stable_id())
            .collect();
        // This raw-store fixture has no House/session discovery policy, and
        // like the native building-only scan it counts no unit power.
        assess_house_power(
            state,
            entities,
            &buildings,
            rules,
            interner,
            binary_frame,
            false,
            (0, 0),
        );
        assess_house_radar_projection(
            state,
            entities,
            &buildings,
            rules,
            owner_id,
            interner,
            false,
            binary_frame,
            false,
        );
    }
}

/// Original House4F844B..4F84EA. A remaining value of exactly one resets
/// the retained timer and invalidates power; zero does neither. The radar
/// outage's timer then does the same and rechecks radar
/// (`0x004F8490..0x004F84D2`). A clean House keeps its previous totals even
/// if an Engineer changed live health. The host runs Factory4CA6E0 only when
/// this reports an assessment.
pub(crate) fn assess_house_power(
    state: &mut PowerState,
    entities: &EntityStore,
    building_order: &[u64],
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
    require_discovery: bool,
    unit_power: (i64, i64),
) -> bool {
    if state.blackout_remaining(binary_frame) == 1 {
        state.blackout_timer.start(binary_frame as i32, 0);
        state.invalidate(false);
    }
    if state.radar_outage_timer.remaining(binary_frame as i32) == 1 {
        state.radar_outage_timer.start(binary_frame as i32, 0);
        state.radar_dirty = true;
    }
    if !state.power_dirty {
        return false;
    }
    //508C79 clears the byte before scanning, not at a health writer.
    state.power_dirty = false;
    recalculate_power_for_owner(
        state,
        entities,
        building_order,
        rules,
        interner,
        binary_frame,
        require_discovery,
        unit_power,
    );
    state.radar_dirty = true;
    true
}

/// House508DF0's pure availability scan. Rust exposes the same inputs for
/// each viewer owner; native invokes it only for PlayerPtr and writes a
/// client-global flag. The power-blackout timer is not the radar outage
/// [`assess_house_radar_projection`] tests first.
fn radar_provider_available(
    entities: &EntityStore,
    building_order: &[u64],
    state: &PowerState,
    rules: &RuleSet,
    owner: InternedId,
    interner: &crate::sim::intern::StringInterner,
    require_discovery: bool,
) -> bool {
    // Ares HouseClass_UpdateRadar_Battery10024780 (hook 508E66): on low
    // power the radar buildings are checked only while a battery is active.
    let ares = rules.ares_form();
    let low_power_blocks = if ares { !state.has_battery() } else { true };
    if state.low_power() && low_power_blocks {
        return false;
    }
    // Native House+68 order chooses the first otherwise eligible provider;
    // its EMP/warp result terminates, even when a later provider is healthy.
    for &id in building_order {
        let Some((entity, hot)) = entities.get_with_hot(id) else {
            continue;
        };
        let status = hot.status();
        let mission = hot.mission();
        if entity.owner() != owner
            || status.in_limbo()
            || !status.cell_marked()
            // VERA-only: 508E9D..508F06 has no dying test. Invisible: UnInit
            // already puts a dead building in limbo.
            || status.is_dying()
            || !entity.building_online()
            || (require_discovery && !entity.seldom.discovery.discovered_by_current_house())
            || mission.current().known() == Some(crate::sim::mission::MissionType::Selling)
            || mission.queued().known() == Some(crate::sim::mission::MissionType::Selling)
            || !interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|obj| obj.radar)
        {
            continue;
        }
        // Ares Radar_Update_CheckEligible10024550 (hook508EBC) skips a
        // jammed or EMPed (+504 > 0) radar to the next one; a remaining
        // nonzero counter still ends the scan as508F12 does.
        if ares {
            if entity.seldom.ares.radar_jam.is_jammed() || entity.emp_remaining() > 0 {
                continue;
            }
            if entity.emp_remaining() != 0 {
                return false;
            }
        }
        // Building+504 EMP starts zero. VERA has no EMP writer yet; its
        // online latch has independent map/trigger and Temporal writers.
        // EMP and the independent HasPower transitions remain open.
        return !status.is_warped_out();
    }
    false
}

/// House508DF0: a running radar outage (`0x00508E07..0x00508E31`, any
/// remaining time) denies radar before Scenario FreeRadar (`+0x34A4`), power
/// and the providers are asked. Returns whether this visit assessed radar,
/// so the local House can reach the process setter at the same boundary.
pub(crate) fn assess_house_radar_projection(
    state: &mut PowerState,
    entities: &EntityStore,
    building_order: &[u64],
    rules: &RuleSet,
    owner: InternedId,
    interner: &crate::sim::intern::StringInterner,
    free_radar: bool,
    binary_frame: u32,
    require_discovery: bool,
) -> bool {
    if state.radar_dirty {
        state.radar_dirty = false;
        state.radar_available = state.radar_outage_timer.remaining(binary_frame as i32) == 0
            && (free_radar
                || radar_provider_available(
                    entities,
                    building_order,
                    state,
                    rules,
                    owner,
                    interner,
                    require_discovery,
                ));
        return true;
    }
    false
}

/// Check whether a specific building is functionally active (not disabled by low power).
///
/// Returns `false` if the owner is in low power AND the building has `Powered=yes`
/// AND its derived native signed drain is positive. A wrapped MIN drain
/// does not pass this gate, though accounting still adds that signed value.
pub fn is_building_powered(
    power_states: &BTreeMap<InternedId, PowerState>,
    rules: &RuleSet,
    entity: &GameEntity,
    interner: &crate::sim::intern::StringInterner,
) -> bool {
    if entity.category() != EntityCategory::Structure {
        return true;
    }
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return true;
    };
    //4555D0 gates the ratio read on strictly positive native Type+EE4.
    if obj.power_drain() <= 0 {
        return true;
    }
    // Non-Powered buildings are never deactivated.
    if !obj.powered {
        return true;
    }
    power_states
        .get(&entity.owner())
        .is_none_or(PowerState::has_full_power)
}

/// Check if the given owner has at least one active (powered) radar building.
pub fn has_active_radar(
    power_states: &BTreeMap<InternedId, PowerState>,
    owner_id: InternedId,
) -> bool {
    power_states
        .get(&owner_id)
        .is_some_and(|state| state.radar_available)
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern;

    #[test]
    fn original_signed_operational_and_drained_generator_assessment() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/building_power_state.json",
        ))
        .unwrap();
        let rules = rules_from_ini(
            "[BuildingTypes]\n0=B\n1=C\n[B]\nPower=200\nStrength=100\n[C]\nPower=-100\nPowered=yes\nStrength=100\n",
        );
        let (consumer, _) = make_building(2, "C", "A", 100);
        let (generator, _) = make_building(1, "B", "A", 100);
        let interner = test_interner();
        let owner = generator.owner();
        assert_eq!(corpus["predicate_rows"].as_array().unwrap().len(), 121);
        for row in corpus["predicate_rows"].as_array().unwrap() {
            let state = PowerState {
                total_output: row["output"].as_i64().unwrap() as i32,
                total_drain: row["drain"].as_i64().unwrap() as i32,
                ..Default::default()
            };
            assert_eq!(
                state.has_full_power(),
                row["operational"].as_bool().unwrap(),
                "{row}"
            );
            let states = BTreeMap::from([(owner, state)]);
            assert_eq!(
                is_building_powered(&states, &rules, &consumer, &interner),
                row["operational"].as_bool().unwrap(),
                "{row}"
            );
        }
        assert_eq!(corpus["assessment_rows"].as_array().unwrap().len(), 32);
        for row in corpus["assessment_rows"].as_array().unwrap() {
            let mut entity = generator.clone();
            entity
                .drain
                .set_draining_me_for_test(row["draining"].as_bool().unwrap().then_some(99));
            let mut entities = EntityStore::default();
            let id = entities.insert(entity);
            entities
                .health_mut_for_test(id)
                .unwrap()
                .set_for_test(row["current"].as_i64().unwrap() as i32);
            let status = entities.status_mut_for_test(id).unwrap();
            status
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(row["limbo"].as_bool().unwrap());
            status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(row["marked"].as_bool().unwrap());
            let mut states =
                PowerStates::from_map_for_test(BTreeMap::from([(owner, PowerState::default())]));
            tick_power_states(&mut states, &mut entities, &rules, &interner, 0);
            assert_eq!(
                states[&owner].total_output,
                ares_power_output(&rules, row["output"].as_i64().unwrap() as i32),
                "{row}"
            );
            assert_eq!(
                states[&owner].has_drained_power_source,
                row["special_outage"].as_bool().unwrap(),
                "{row}"
            );
            // The next real assessment clears the retained flag on detach.
            entities
                .get_mut(1)
                .unwrap()
                .drain
                .set_draining_me_for_test(None);
            tick_power_states(&mut states, &mut entities, &rules, &interner, 0);
            assert!(!states[&owner].has_drained_power_source);
        }
    }

    /// The radar outage (`House+0x2B0`) against
    /// `tools/superweapon_oracle.json` `radar_outage` (66 timer and frame
    /// pairs each): `HouseClass::Update`'s expiry (`0x004F8490..0x004F84D9`)
    /// restarts a timer with exactly one frame left at zero length and
    /// rechecks radar, and `0x00508DF0` denies radar while any time remains,
    /// Scenario FreeRadar set.
    #[test]
    fn radar_outage_matches_native_rows() {
        use crate::sim::timer::CdTimer;
        let oracle: serde_json::Value =
            serde_json::from_str(crate::test_fixture::text("tools/superweapon_oracle.json"))
                .unwrap();
        let int = |value: &serde_json::Value| i32::try_from(value.as_i64().unwrap()).unwrap();
        let rules = rules_from_ini("[BuildingTypes]\n");
        let mut interner = test_interner();
        let owner = interner.intern("A");
        let entities = EntityStore::default();
        let expiry = oracle["radar_outage"]["expiry"].as_array().unwrap();
        assert_eq!(expiry.len(), 66);
        for row in expiry {
            let mut state = PowerState {
                power_dirty: false,
                radar_dirty: false,
                ..PowerState::default()
            };
            state.set_radar_outage_for_test(CdTimer::from_raw(int(&row[0]), int(&row[1])));
            let frame = int(&row[2]) as u32;
            let _ = assess_house_power(
                &mut state,
                &entities,
                &[],
                &rules,
                &interner,
                frame,
                false,
                (0, 0),
            );
            assert_eq!(
                (state.radar_outage_timer, state.radar_dirty),
                (CdTimer::from_raw(int(&row[3]), int(&row[4])), row[5] == 1),
                "{row}"
            );
        }
        let availability = oracle["radar_outage"]["availability"].as_array().unwrap();
        assert_eq!(availability.len(), 66);
        for row in availability {
            let mut state = PowerState::default();
            state.set_radar_outage_for_test(CdTimer::from_raw(int(&row[0]), int(&row[1])));
            let frame = int(&row[2]) as u32;
            assess_house_radar_projection(
                &mut state,
                &entities,
                &[],
                &rules,
                owner,
                &interner,
                true,
                frame,
                false,
            );
            assert_eq!(state.radar_available, row[3] == 1, "{row}");
        }
    }

    fn test_interner() -> intern::StringInterner {
        intern::test_interner()
    }

    /// A stock total as it is stored when Ares plays: HouseClass_UpdatePower_
    /// LocalDrain2 (10024760, hook 0x508D4A) raises a negative one to zero.
    fn ares_power_output(rules: &RuleSet, native: i32) -> i32 {
        if rules.ares_form() {
            native.max(0)
        } else {
            native
        }
    }

    /// Build a minimal RuleSet with the given INI text.
    fn rules_from_ini(text: &str) -> RuleSet {
        let ini = IniFile::from_str(text);
        RuleSet::from_ini(&ini).expect("test rules")
    }

    fn insert_on_map_building(store: &mut EntityStore, (building, hp): (GameEntity, i32)) {
        let id = store.insert(building);
        store.health_mut_for_test(id).unwrap().set_for_test(hp);
        let status = store.status_mut_for_test(id).unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status.lifecycle_mut_for_test().set_cell_marked_for_test(true);
    }

    fn make_building(id: u64, type_ref: &str, owner: &str, hp: i32) -> (GameEntity, i32) {
        let e = GameEntity::test_default_of_category(
            id,
            type_ref,
            owner,
            10,
            10,
            EntityCategory::Structure,
        );
        (e, hp)
    }

    fn test_rules() -> RuleSet {
        rules_from_ini(
            "\
[BuildingTypes]
0=GAPOWR
1=NAPOWR
2=TESLA
3=GAPILE

[GAPOWR]
Power=200
Strength=600
Powered=no

[NAPOWR]
Power=150
Strength=400
Powered=no

[TESLA]
Power=-75
Strength=400
Powered=yes

[GAPILE]
Power=-10
Strength=500
Powered=yes

[General]
DamageDelay=1.0
SpyPowerBlackout=1000
MinLowPowerProductionSpeed=0.5
MaxLowPowerProductionSpeed=0.8
LowPowerPenaltyModifier=1.25
BuildSpeed=0.02
",
        )
    }

    fn unit_power_rules(unit_power_drain: bool) -> RuleSet {
        let general = if unit_power_drain {
            "UnitPowerDrain=yes"
        } else {
            ""
        };
        rules_from_ini(&format!(
            "\
[General]
{general}
[InfantryTypes]
0=GI
[VehicleTypes]
0=TANK
[AircraftTypes]
0=PLANE
[BuildingTypes]
0=GAPOWR
[GI]
Power=-5
Strength=100
[TANK]
Power=-20
Strength=100
[PLANE]
Power=30
Strength=100
[GAPOWR]
Power=100
Strength=100
Powered=no
"
        ))
    }

    fn unit_power_enhancer_rules(power_plants: &str, range: f64, max_count: i32) -> RuleSet {
        unit_power_enhancer_rules_with(power_plants, None, range, max_count)
    }

    fn unit_power_enhancer_rules_with(
        power_plants: &str,
        affect_types: Option<&str>,
        range: f64,
        max_count: i32,
    ) -> RuleSet {
        let affect_types = affect_types.map_or_else(String::new, |types| {
            format!("PowerPlantEnhancer.AffectTypes={types}\n")
        });
        rules_from_ini(&format!(
            "\
[General]
UnitPowerDrain=yes
[InfantryTypes]
0=GI
[VehicleTypes]
0=TANK
[AircraftTypes]
0=PLANE
[BuildingTypes]
0=ENH
[GI]
Power=-5
Strength=100
[TANK]
Power=-20
Strength=100
[PLANE]
Power=30
Strength=100
[ENH]
Power=0
Strength=100
Powered=no
PowerPlantEnhancer.PowerPlants={power_plants}
{affect_types}PowerPlantEnhancer.Amount=0
PowerPlantEnhancer.Factor=2.0
PowerPlantEnhancer.Range={range}
PowerPlantEnhancer.MaxCount={max_count}
"
        ))
    }

    fn insert_unit(
        entities: &mut EntityStore,
        id: u64,
        type_ref: &str,
        rx: u16,
        ry: u16,
        category: EntityCategory,
    ) {
        entities.insert(GameEntity::test_default_of_category(
            id, type_ref, "A", rx, ry, category,
        ));
        let status = entities.status_mut_for_test(id).unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(true);
        assert!(entities.is_alive(id));
    }

    fn house_with_unit_counts() -> HouseState {
        let mut house = HouseState::new(intern::test_intern("A"), 0, None, false, 0, 10);
        let tracking = house.tracking_mut_for_test();
        tracking.set_active_for_test(EntityCategory::Infantry, intern::test_intern("GI"), 3);
        tracking.set_active_for_test(EntityCategory::Unit, intern::test_intern("TANK"), 1);
        tracking.set_active_for_test(EntityCategory::Aircraft, intern::test_intern("PLANE"), 2);
        // Structures must not be counted twice: their native Power= stays in
        // the building path.
        tracking.set_active_for_test(EntityCategory::Structure, intern::test_intern("GAPOWR"), 1);
        house
    }

    #[test]
    fn unit_power_sums_present_infantry_vehicles_and_aircraft_by_type() {
        let rules = unit_power_rules(true);
        assert!(rules.phobos(), "UnitPowerDrain is a Phobos key");
        let house = house_with_unit_counts();
        let interner = test_interner();
        assert_eq!(
            unit_power_totals_for_house(&house, &rules, &interner),
            (60, 35),
            "PLANE 30x2 produces, GI -5x3 and TANK -20 drain"
        );
    }

    #[test]
    fn unit_power_stays_off_without_unit_power_drain() {
        let rules = unit_power_rules(false);
        assert!(!rules.phobos());
        let house = house_with_unit_counts();
        let interner = test_interner();
        assert_eq!(
            unit_power_totals_for_house(&house, &rules, &interner),
            (0, 0)
        );
    }

    #[test]
    fn unit_power_enhancer_changes_only_supply_and_replaces_counted_instances() {
        let rules = unit_power_enhancer_rules("PLANE,GI", 0.0, -1);
        let house = house_with_unit_counts();
        let mut entities = EntityStore::new();
        insert_on_map_building(&mut entities, building_at(1, "ENH", "A", 10, 10, 100));
        insert_unit(&mut entities, 2, "PLANE", 10, 10, EntityCategory::Aircraft);
        insert_unit(&mut entities, 3, "PLANE", 10, 10, EntityCategory::Aircraft);
        let interner = test_interner();
        assert_eq!(
            unit_power_totals_for_house(&house, &rules, &interner),
            (60, 35),
            "base PLANE 30x2, GI -5x3 and TANK -20"
        );

        assert_eq!(
            unit_power_totals_for_owner(
                &house,
                intern::test_intern("A"),
                &entities,
                &[1],
                &rules,
                &interner,
            ),
            (120, 35),
            "each live PLANE's supply is doubled; GI drain stays 5x3 and TANK stays 20"
        );
    }

    #[test]
    fn unit_power_enhancer_affect_types_replaces_power_plants() {
        let rules = unit_power_enhancer_rules_with("TANK", Some("PLANE"), 0.0, -1);
        let mut house = HouseState::new(intern::test_intern("A"), 0, None, false, 0, 10);
        let tracking = house.tracking_mut_for_test();
        tracking.set_active_for_test(EntityCategory::Unit, intern::test_intern("TANK"), 1);
        tracking.set_active_for_test(EntityCategory::Aircraft, intern::test_intern("PLANE"), 2);
        let mut entities = EntityStore::new();
        insert_on_map_building(&mut entities, building_at(1, "ENH", "A", 10, 10, 100));
        insert_unit(&mut entities, 2, "PLANE", 10, 10, EntityCategory::Aircraft);
        insert_unit(&mut entities, 3, "PLANE", 10, 10, EntityCategory::Aircraft);
        insert_unit(&mut entities, 4, "TANK", 10, 10, EntityCategory::Unit);
        let interner = test_interner();
        assert_eq!(
            unit_power_totals_for_owner(
                &house,
                intern::test_intern("A"),
                &entities,
                &[1],
                &rules,
                &interner,
            ),
            (120, 20),
            "AffectTypes replaces the deprecated PowerPlants names; TANK drain is untouched"
        );
    }

    #[test]
    fn unit_power_enhancer_respects_range_and_max_count() {
        let range_rules = unit_power_enhancer_rules("PLANE", 1.0, -1);
        let mut range_house = HouseState::new(intern::test_intern("A"), 0, None, false, 0, 10);
        range_house.tracking_mut_for_test().set_active_for_test(
            EntityCategory::Aircraft,
            intern::test_intern("PLANE"),
            2,
        );
        let mut entities = EntityStore::new();
        insert_on_map_building(&mut entities, building_at(1, "ENH", "A", 10, 10, 100));
        insert_unit(&mut entities, 2, "PLANE", 10, 10, EntityCategory::Aircraft);
        insert_unit(&mut entities, 3, "PLANE", 10, 13, EntityCategory::Aircraft);
        insert_on_map_building(&mut entities, building_at(4, "ENH", "A", 10, 10, 100));
        let interner = test_interner();
        assert_eq!(
            unit_power_totals_for_owner(
                &range_house,
                intern::test_intern("A"),
                &entities,
                &[1],
                &range_rules,
                &interner,
            ),
            (90, 0),
            "only the PLANE inside the one-cell ring is doubled"
        );

        let max_count_rules = unit_power_enhancer_rules("PLANE", 0.0, 1);
        assert_eq!(
            unit_power_totals_for_owner(
                &range_house,
                intern::test_intern("A"),
                &entities,
                &[1, 4],
                &max_count_rules,
                &interner,
            ),
            (120, 0),
            "MaxCount=1 lets one of the two same-type enhancers apply per PLANE"
        );

        let all_enhancers_rules = unit_power_enhancer_rules("PLANE", 0.0, -1);
        assert_eq!(
            unit_power_totals_for_owner(
                &range_house,
                intern::test_intern("A"),
                &entities,
                &[1, 4],
                &all_enhancers_rules,
                &interner,
            ),
            (240, 0),
            "both same-type enhancers apply without MaxCount"
        );

        let building_only_rules = unit_power_enhancer_rules("ENH", 1.0, -1);
        assert!(
            unit_power_requires_recheck(&entities, &[1], &range_rules, &interner,),
            "a positive-range enhancer naming a unit type needs the per-update recheck"
        );
        assert!(!unit_power_requires_recheck(
            &entities,
            &[1],
            &building_only_rules,
            &interner,
        ));
    }

    #[test]
    fn unit_power_enhancer_amount_sums_in_the_unit_paths_i64() {
        let rules = rules_from_ini(
            "\
[General]
UnitPowerDrain=yes
[AircraftTypes]
0=PLANE
[BuildingTypes]
0=ENH1
1=ENH2
[PLANE]
Power=0
Strength=100
[ENH1]
Power=0
Strength=100
Powered=no
PowerPlantEnhancer.AffectTypes=PLANE
PowerPlantEnhancer.Amount=1500000000
[ENH2]
Power=0
Strength=100
Powered=no
PowerPlantEnhancer.AffectTypes=PLANE
PowerPlantEnhancer.Amount=1500000000
",
        );
        let mut house = HouseState::new(intern::test_intern("A"), 0, None, false, 0, 10);
        house.tracking_mut_for_test().set_active_for_test(
            EntityCategory::Aircraft,
            intern::test_intern("PLANE"),
            1,
        );
        let mut entities = EntityStore::new();
        insert_on_map_building(&mut entities, building_at(1, "ENH1", "A", 0, 0, 100));
        insert_on_map_building(&mut entities, building_at(2, "ENH2", "A", 0, 0, 100));
        insert_unit(&mut entities, 3, "PLANE", 0, 0, EntityCategory::Aircraft);
        let interner = test_interner();
        assert_eq!(
            unit_power_totals_for_owner(
                &house,
                intern::test_intern("A"),
                &entities,
                &[1, 2],
                &rules,
                &interner,
            ),
            (3_000_000_000, 0),
            "the unit path sums two 1.5e9 Amounts in int64, where the int instantiation would wrap"
        );
    }

    #[test]
    fn unit_power_keeps_the_combined_i64_before_clamping_once() {
        let rules = rules_from_ini(
            "\
[General]
UnitPowerDrain=yes
[AircraftTypes]
0=PLANE
[BuildingTypes]
0=DRAIN
[PLANE]
Power=1000000000
Strength=100
[DRAIN]
Power=-1000000000
Strength=100
Powered=no
",
        );
        let mut house = HouseState::new(intern::test_intern("A"), 0, None, false, 0, 10);
        house.tracking_mut_for_test().set_active_for_test(
            EntityCategory::Aircraft,
            intern::test_intern("PLANE"),
            3,
        );
        let mut entities = EntityStore::new();
        insert_on_map_building(&mut entities, building_at(1, "DRAIN", "A", 0, 0, 100));
        let interner = test_interner();
        assert_eq!(
            unit_power_totals_for_house(&house, &rules, &interner),
            (3_000_000_000, 0),
            "the unit subtotal is wider than i32"
        );
        assert_eq!(
            interner
                .object_type(intern::test_intern("DRAIN"), &rules)
                .unwrap()
                .power,
            -1_000_000_000,
            "the test rules retain the full signed drain"
        );
        let mut state = PowerState::default();
        assess_house_power(
            &mut state,
            &entities,
            &[1],
            &rules,
            &interner,
            0,
            false,
            (3_000_000_000, 0),
        );
        assert_eq!(
            (state.total_output(), state.total_drain()),
            (i32::MAX, 1_000_000_000),
            "3e9 unit output and 1e9 building drain each clamp once"
        );
    }

    #[test]
    fn unit_power_is_added_after_building_blackout_zeroing() {
        let rules = unit_power_rules(true);
        let plant_id = intern::test_intern("GAPOWR");
        let interner = test_interner();
        let plant_type = interner.object_type(plant_id, &rules).unwrap();
        assert_eq!((plant_type.power, plant_type.strength), (100, 100));
        let mut entities = EntityStore::new();
        insert_on_map_building(&mut entities, building_at(1, "GAPOWR", "A", 0, 0, 100));
        let mut state = PowerState::default();

        assess_house_power(
            &mut state,
            &entities,
            &[1],
            &rules,
            &interner,
            0,
            false,
            (60, 35),
        );
        assert_eq!((state.total_output(), state.total_drain()), (160, 35));

        // A blackout clears native building output, then Phobos appends the
        // present units' contribution.
        state.start_blackout(0, 10);
        assess_house_power(
            &mut state,
            &entities,
            &[1],
            &rules,
            &interner,
            0,
            false,
            (60, 35),
        );
        assert_eq!((state.total_output(), state.total_drain()), (60, 35));
    }

    #[test]
    fn counted_unit_add_and_remove_dirty_house_power_only_when_enabled() {
        use crate::sim::world::{
            CallFollowUps, begin_house_removed_from_game, house_added_to_game,
        };

        for enabled in [true, false] {
            let rules = unit_power_rules(enabled);
            let owner = intern::test_intern("A");
            let mut houses: crate::sim::houses::Houses =
                [HouseState::new(owner, 0, None, false, 0, 10)]
                    .into_iter()
                    .collect();
            let mut power_states = PowerStates::default();
            *power_states.house_mut(owner) = PowerState::settled_for_test();
            let mut entities = EntityStore::new();
            entities.insert(GameEntity::test_default(1, "TANK", "A", 0, 0));
            let interner = test_interner();

            house_added_to_game(
                &mut entities,
                &interner,
                &mut houses,
                &mut power_states,
                1,
                &rules,
            );
            assert_eq!(
                power_states[&owner].power_recheck_for_test(),
                enabled,
                "Add_Tracking dirty state with UnitPowerDrain={enabled}"
            );

            *power_states.house_mut(owner) = PowerState::settled_for_test();
            let mut follow_ups = CallFollowUps::default();
            assert!(
                begin_house_removed_from_game(
                    &mut entities,
                    &mut follow_ups,
                    &interner,
                    &mut houses,
                    &mut power_states,
                    1,
                    &rules,
                )
                .is_some()
            );
            assert_eq!(
                power_states[&owner].power_recheck_for_test(),
                enabled,
                "Remove_Tracking dirty state with UnitPowerDrain={enabled}"
            );
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn original_signed_health_power_corpus_through_owner_recalculation() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/power_health.json",
        ))
        .unwrap();
        assert_eq!(corpus["rows"].as_array().unwrap().len(), 429);
        let mut compared = 0;
        for row in corpus["rows"].as_array().unwrap() {
            let input = &row["input"];
            // These native branches have no equivalent Rust lifecycle producers
            // yet. The native corpus records them but cannot prove them migrated.
            if input["warped"].as_bool().unwrap() || input["overpowered"].as_bool().unwrap() {
                continue;
            }
            let value = |key: &str| input[key].as_i64().unwrap() as i32;
            let rules = rules_from_ini(&format!(
                "[BuildingTypes]\n0=TEST\n1=PRIOR\n2=DRAINMAX\n3=DRAINMIN\n\
                 [TEST]\nStrength={}\nPower={}\nExtraPower={}\nUnitAbsorb={}\nInfantryAbsorb={}\n\
                 [PRIOR]\nStrength=1\nPower=1\n[DRAINMAX]\nStrength=1\nPower=-2147483647\n\
                 [DRAINMIN]\nStrength=1\nPower=-2147483648\n",
                value("strength"),
                value("power"),
                value("extra"),
                input["unit_absorb"].as_bool().unwrap(),
                input["infantry_absorb"].as_bool().unwrap()
            ));
            let mut store = EntityStore::new();
            let (mut building, building_hp) = make_building(1, "TEST", "Owner", value("actual"));
            building.set_building_online_for_test(input["online"].as_bool().unwrap());
            let occupants = value("occupants") as u32;
            let mut cargo = crate::sim::passenger::PassengerCargo::new(occupants, 0.0);
            cargo.set_passengers_for_test((0..occupants).map(|i| 100 + u64::from(i)).collect());
            cargo.set_passenger_sizes_for_test(vec![1.0; occupants as usize]);
            building.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(
                cargo,
            ));
            insert_on_map_building(&mut store, (building, building_hp));
            // Supply existing aggregate output with a signed-HP Power=1 source.
            insert_on_map_building(&mut store, make_building(2, "PRIOR", "Owner", value("prior_output")));
            match value("prior_drain") {
                0 => {}
                i32::MAX => {
                    insert_on_map_building(&mut store, make_building(3, "DRAINMAX", "Owner", 1));
                }
                i32::MIN => {
                    insert_on_map_building(&mut store, make_building(3, "DRAINMIN", "Owner", 1));
                }
                -1 => {
                    insert_on_map_building(&mut store, make_building(3, "DRAINMAX", "Owner", 1));
                    insert_on_map_building(&mut store, make_building(4, "DRAINMIN", "Owner", 1));
                }
                other => panic!("unrepresented fixture prior drain {other}"),
            }
            let owner = intern::test_intern("Owner");
            let interner = test_interner();
            let mut states = PowerStates::default();
            tick_power_states(&mut states, &mut store, &rules, &interner, 0);
            let state = &states[&owner];
            assert_eq!(
                state.total_output,
                ares_power_output(
                    &rules,
                    row["output"]["total_output"].as_i64().unwrap() as i32,
                ),
                "{row}"
            );
            assert_eq!(
                state.total_drain,
                row["output"]["total_drain"].as_i64().unwrap() as i32,
                "{row}"
            );
            compared += 1;
        }
        assert_eq!(compared, 423);
    }

    #[test]
    fn native_installed_upgrade_power_scales_once_with_host_health() {
        let corpus = crate::test_fixture::json("tools/spatial_oracle/building_upgrades.json");
        let rows = corpus["power"].as_array().unwrap();
        assert_eq!(rows.len(), 6);
        for row in rows {
            let input = &row["inputs"];
            let value = |key: &str| i32::try_from(input[key].as_i64().unwrap()).unwrap();
            // The oracle seeds native +EE0/+EE4 separately. These controls
            // use mutually exclusive output/drain so the production Rules
            // reader can express exactly the same BuildingType with Power=.
            let power = |output: &str, drain: &str| {
                let (output, drain) = (value(output), value(drain));
                assert!(output == 0 || drain == 0);
                if drain == 0 { output } else { -drain }
            };
            let rules = rules_from_ini(&format!(
                "[BuildingTypes]\n0=HOST\n1=UPGRADE\n2=OTHER\n\
                 [HOST]\nStrength={}\nPower={}\nUpgrades=3\n\
                 [UPGRADE]\nPower={}\nPowersUpBuilding=HOST\n\
                 [OTHER]\nPower=70\nPowersUpBuilding=HOST\n",
                value("strength"),
                power("host_power", "host_drain"),
                power("upgrade_power", "upgrade_drain"),
            ));
            let (mut host, host_hp) = make_building(1, "HOST", "Owner", value("hp"));
            host.set_building_upgrades_for_test(
                i8::try_from(value("count")).unwrap(),
                [
                    Some(intern::test_intern("UPGRADE")),
                    None,
                    input["other_slot"]
                        .as_bool()
                        .unwrap()
                        .then(|| intern::test_intern("OTHER")),
                ],
            );
            let mut entities = EntityStore::new();
            insert_on_map_building(&mut entities, (host, host_hp));
            let mut state = PowerState::default();
            recalculate_power_for_owner(
                &mut state,
                &entities,
                &[1],
                &rules,
                &test_interner(),
                0,
                false,
                (0, 0),
            );
            assert_eq!(
                (state.total_output(), state.total_drain()),
                (
                    row["output"].as_i64().unwrap() as i32,
                    row["drain"].as_i64().unwrap() as i32,
                ),
                "{}",
                row["name"]
            );
        }
    }

    #[test]
    fn native_power_admission_uses_cell_mark_not_object_alive_or_signed_health() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/power_health.json",
        ))
        .unwrap();
        let rules = test_rules();
        for row in corpus["admission_rows"].as_array().unwrap() {
            let input = &row["input"];
            let mut store = EntityStore::new();
            let (plant, hp) = make_building(1, "GAPOWR", "Allies", 600);
            store.insert(plant);
            store.health_mut_for_test(1).unwrap().set_for_test(hp);
            let status = store.status_mut_for_test(1).unwrap();
            status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(input["marked"].as_bool().unwrap());
            status
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(input["alive"].as_bool().unwrap());
            status
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(input["limbo"].as_bool().unwrap());
            let mut state = PowerState::default();
            recalculate_power_for_owner(
                &mut state,
                &store,
                &[1],
                &rules,
                &test_interner(),
                0,
                false,
                (0, 0),
            );
            assert_eq!(
                state.total_output,
                if row["admitted"].as_bool().unwrap() {
                    200
                } else {
                    0
                },
                "{row}"
            );
        }
    }

    #[test]
    fn native_empty_house_scan_clears_retained_power_totals() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/power_health.json",
        ))
        .unwrap();
        let rules = test_rules();
        let owner = intern::test_intern("Allies");
        for row in corpus["empty_contribution_rows"].as_array().unwrap() {
            let mut store = EntityStore::new();
            let input = &row["input"];
            match input["member"].as_str().unwrap() {
                "unmarked" | "limbo" => {
                    let (plant, hp) = make_building(1, "GAPOWR", "Allies", 600);
                    store.insert(plant);
                    store.health_mut_for_test(1).unwrap().set_for_test(hp);
                    let status = store.status_mut_for_test(1).unwrap();
                    status
                        .lifecycle_mut_for_test()
                        .set_in_limbo_for_test(input["member"] == "limbo");
                    status
                        .lifecycle_mut_for_test()
                        .set_cell_marked_for_test(input["member"] == "limbo");
                }
                "empty" | "null" => {}
                other => panic!("unexpected native member fixture {other}"),
            }
            let state = PowerState {
                total_output: input["prior_output"].as_i64().unwrap() as i32,
                total_drain: input["prior_drain"].as_i64().unwrap() as i32,
                ..Default::default()
            };
            let mut states = PowerStates::from_map_for_test(BTreeMap::from([(owner, state)]));
            tick_power_states(&mut states, &mut store, &rules, &test_interner(), 0);
            assert_eq!(
                (states[&owner].total_output, states[&owner].total_drain),
                (
                    row["output"]["total_output"].as_i64().unwrap() as i32,
                    row["output"]["total_drain"].as_i64().unwrap() as i32,
                ),
                "{row}",
            );
        }
    }

    // -------- ExtraPower (Yuri Bio-Reactor) bonus tests -----------------

    fn building_at(
        id: u64,
        type_ref: &str,
        owner: &str,
        rx: u16,
        ry: u16,
        hp: i32,
    ) -> (GameEntity, i32) {
        let mut e = GameEntity::test_default_of_category(
            id,
            type_ref,
            owner,
            rx,
            ry,
            EntityCategory::Structure,
        );
        e.set_building_online_for_test(true);
        (e, hp)
    }

    fn output_for(rules: &RuleSet, buildings: Vec<(GameEntity, i32)>) -> i32 {
        let interner = test_interner();
        let owner = buildings[0].0.owner();
        let mut store = EntityStore::new();
        for building in buildings {
            insert_on_map_building(&mut store, building);
        }
        let mut states = PowerStates::default();
        tick_power_states(&mut states, &mut store, rules, &interner, 0);
        states[&owner].total_output
    }

    /// `PowerPlant.DamageFactor`: the half-health example from the request
    /// (300 output, factor 0.5, 50% health) gives 225, and 0.0 ignores health.
    #[test]
    fn phobos_power_plant_damage_factor_scales_the_health_loss() {
        let stock = rules_from_ini("[BuildingTypes]\n0=PLANT\n[PLANT]\nPower=300\nStrength=100\n");
        assert_eq!(
            output_for(&stock, vec![building_at(1, "PLANT", "A", 10, 10, 50)]),
            150
        );

        let scaled = rules_from_ini(
            "[BuildingTypes]\n0=PLANT\n\
             [PLANT]\nPower=300\nStrength=100\nPowerPlant.DamageFactor=0.5\n",
        );
        assert_eq!(
            output_for(&scaled, vec![building_at(1, "PLANT", "A", 10, 10, 50)]),
            225
        );

        let no_loss = rules_from_ini(
            "[BuildingTypes]\n0=PLANT\n\
             [PLANT]\nPower=300\nStrength=100\nPowerPlant.DamageFactor=0\n",
        );
        assert_eq!(
            output_for(&no_loss, vec![building_at(1, "PLANT", "A", 10, 10, 50)]),
            300
        );
    }

    /// `PowerPlant.DamageFactor` belongs to `BuildingTypeExt`; a unit type's
    /// same-named key is ignored and must not decide the Phobos switch.
    #[test]
    fn a_non_building_damage_factor_key_is_ignored() {
        let rules = rules_from_ini(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nPower=300\nStrength=100\n\
             PowerPlant.DamageFactor=0.5\n",
        );
        assert!(!rules.phobos());
        assert_eq!(
            rules.object("MTNK").unwrap().power_plant_damage_factor(),
            1.0
        );
    }

    /// Ares 10014440 (hook 0x44E855): a plant under EMP keeps its online
    /// latch but outputs nothing.
    #[test]
    fn ares_emp_power_plant_outputs_nothing() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = rules_from_ini("[BuildingTypes]\n0=PLANT\n[PLANT]\nPower=100\nStrength=100\n");
        let plant = || building_at(1, "PLANT", "A", 10, 10, 100);
        assert_eq!(output_for(&rules, vec![plant()]), 100);
        let (mut emp, emp_hp) = plant();
        emp.set_emp_remaining_for_test(10);
        assert_eq!(output_for(&rules, vec![(emp, emp_hp)]), 0);
    }

    /// `PowerPlantEnhancer.Amount` and `PowerPlant.DamageFactor` play in
    /// every build: their keys in the rules turn Phobos on
    /// (`rules::phobos_switch`), and retail rules without them keep the
    /// stock assessment.
    #[test]
    fn phobos_enhancer_keys_raise_power_and_scale_the_health_loss() {
        let stock = rules_from_ini(
            "[BuildingTypes]\n0=PLANT\n1=ENH\n\
             [PLANT]\nPower=200\nStrength=100\n[ENH]\nPower=0\nStrength=100\n",
        );
        assert!(!stock.phobos());
        let plant = || building_at(1, "PLANT", "A", 10, 10, 100);
        let enhancer = || building_at(2, "ENH", "A", 12, 10, 100);
        assert_eq!(output_for(&stock, vec![plant(), enhancer()]), 200);

        let rules = rules_from_ini(
            "[BuildingTypes]\n0=PLANT\n1=ENH\n\
             [PLANT]\nPower=200\nStrength=100\n\
             [ENH]\nPower=0\nStrength=100\n\
             PowerPlantEnhancer.PowerPlants=PLANT\nPowerPlantEnhancer.Amount=50\n",
        );
        assert!(rules.phobos());
        let (damaged, _) = plant();
        assert_eq!(output_for(&rules, vec![(damaged, 50), enhancer()]), 150);

        let no_loss = rules_from_ini(
            "[BuildingTypes]\n0=PLANT\n1=ENH\n\
             [PLANT]\nPower=200\nStrength=100\nPowerPlant.DamageFactor=0\n\
             [ENH]\nPower=0\nStrength=100\n\
             PowerPlantEnhancer.PowerPlants=PLANT\nPowerPlantEnhancer.Amount=50\n",
        );
        let (damaged, _) = plant();
        assert_eq!(output_for(&no_loss, vec![(damaged, 50), enhancer()]), 250);
    }

    /// Ares' `Battery.KeepOnline` passes threshold 0 and skips the native
    /// charge comparison, while Phobos' `Overpower.KeepOnline=0` still
    /// compares the summed `ElectricAssaultLevel`s. A negative sum therefore
    /// separates the two zero-threshold paths.
    #[test]
    fn ares_battery_zero_threshold_ignores_negative_charge_levels() {
        let facts = |bypass: i32, ignores_charge: bool| OperationalFacts {
            online: false,
            tesla_chargers: -1,
            charger_bypass: bypass,
            charger_bypass_ignores_charge: ignores_charge,
            emp_remaining: 0,
            health: 1,
            powered: false,
            power_drain: 0,
            powered_special: false,
            owner_outage: false,
            needs_engineer: false,
            has_engineer: false,
            effective_mission: 0,
        };
        assert!(is_operational_for_output(&facts(0, true), || false));
        assert!(!is_operational_for_output(&facts(0, false), || false));
        assert!(!is_operational_for_output(&facts(-1, false), || false));
    }
}
