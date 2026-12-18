//! Kratos `AttachEffectTypes`: per-object effect instances, attachment rules
//! and the shared effect pass.
//!
//! Native identity: Kratos `AttachEffect` (`src/Ext/ObjectType/AttachEffect.{h,cpp}`),
//! `AttachEffectScript` (`src/Ext/EffectType/AttachEffectScript.cpp`) and the
//! simple effect modules under `src/Ext/EffectType/Effect` / `StateType/State`.
//! Kratos keeps one `AttachEffect` component per object holding an ordered
//! list of `AttachEffectScript` children. Attachment filters, group/cumulative
//! merging, delay timers, `Next` hand-off and stack limits all run in `Attach`
//! and `CheckDurationAndDisable`; this module owns that state.
//!
//! Effect modules read the folded [`KratosAeStats`] cache each frame. Other
//! systems that already consult the Phobos AttachEffect getters also fold
//! these multipliers, because both extension families describe the same
//! gameplay stats and Kratos stays off unless its data turns its switch on.

use std::collections::BTreeMap;

use crate::rules::kratos_attach_effect::{
    KratosAeCategory, KratosAeDamageControlEntity, KratosAeDamageReactionMode,
    KratosAeFortitudeAction, KratosAeFortitudeCompare, KratosAeImmune, KratosAeModifyAction,
    KratosAeNumberType, KratosAeOffset, KratosAeReactionMode, KratosAeType, KratosAeWarhead,
    KratosCumulativeMode,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::SimRng;
use crate::sim::sim_geo::DriveCoord;
use crate::sim::world::{Simulation, terrain_cell_level};

/// Who attached an instance (`AttachEffectScript::pSource`/`pSourceHouse`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct KratosAeSource {
    pub entity: Option<u64>,
    #[serde(default)]
    pub house: Option<InternedId>,
}

/// One live `AttachEffectScript` instance on an object.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeInstance {
    /// Index into the Kratos AE catalog.
    pub type_index: usize,
    pub source: KratosAeSource,
    pub from_passenger: bool,
    /// `AttachEffectScript::FromWarhead`: set when the attach call came from a
    /// warhead detonation with a non-empty coordinate.
    #[serde(default)]
    pub from_warhead: bool,
    /// `AttachEffectScript::WarheadLocation`: the detonation coordinate for a
    /// warhead-attached instance (zero when `from_warhead` is false).
    #[serde(default)]
    pub warhead_location: [i32; 3],
    pub ae_mode: i32,
    /// `_duration`: total life set by `ResetDuration`/`MergeDuration`; -1 is
    /// immortal.
    pub duration_total: i32,
    /// Frames left before `Deactivate`; ignored while `hold` is true.
    pub remaining: i32,
    pub hold: bool,
    /// Frames left before `EnableEffects`; `-1` once started.
    pub initial_delay: i32,
    pub started: bool,
    /// Set when an effect module ended early (e.g. health gate); it still gets
    /// cleaned up by the next pass.
    pub ended: bool,
    /// `AttachEffectScript::_paused`: an active instance whose
    /// `ActiveWhenHealthPercent`/`DeactiveWhenHealthPercent` band does not
    /// contain the host's current health percentage.
    #[serde(default)]
    pub paused: bool,
    /// Original type of a Kratos `Transform` instance, restored when the
    /// effect ends or the host dies.
    #[serde(default)]
    pub transform_original: Option<String>,
    pub skip_next: bool,
    /// Frames left until `DestroySelf` or `DamageSelf` fires; -1 idle.
    #[serde(default)]
    pub destroy_timer: i32,
    #[serde(default)]
    pub damage_timer: i32,
    /// Live attached animation per slot (`Idle`, `Active`, `Hit`, `Done`).
    #[serde(default)]
    pub anims: [Option<u64>; 4],
    /// `DamageSelf` amount fixed at start from the source's firepower fold.
    #[serde(default)]
    pub damage_self_amount: i32,
    /// Per-instance `TriggeredTimes` counter.
    #[serde(default)]
    pub trigger_count: i32,
    /// Per-module / per-action trigger counters.
    #[serde(default)]
    pub counters: BTreeMap<String, i32>,
    /// `CounterEffect::CountNum` and the clamping bounds captured at reset.
    #[serde(default)]
    pub counter_value: Option<f64>,
    #[serde(default)]
    pub counter_min: f64,
    #[serde(default)]
    pub counter_max: f64,
    #[serde(default)]
    pub copy_timer: i32,
    #[serde(default)]
    pub trace_timer: i32,
    /// `FireSuperWeapon.Reload` countdown; `-1` idle, `<= 0` expired.
    #[serde(default = "default_minus_one")]
    pub fire_super_reload: i32,
    /// `GiftBoxState` open delay / retrigger cooldown timer.
    #[serde(default)]
    pub gift_delay: i32,
    /// Set when a health-open gift box released its gifts this frame.
    #[serde(default)]
    pub gift_opened: bool,
    /// Object created by this instance's `Stand` module (`StandEffect::pStand`).
    #[serde(default)]
    pub stand_id: Option<u64>,
    /// `StandEffect::_isMoving`: the Stand's last UpdateLocation mark changed.
    #[serde(default)]
    pub stand_is_moving: bool,
    /// `StandEffect::_walkRateTimer` frames left before the next forced body
    /// animation frame (`<= 0` is expired, matching CDTimerClass).
    #[serde(default)]
    pub stand_walk_timer: i32,
    /// `StandEffect::_lastLocationMark.Location` from the previous update.
    #[serde(default)]
    pub stand_last_location: [i32; 3],
}

fn default_minus_one() -> i32 {
    -1
}

impl KratosAeInstance {
    fn new(type_index: usize, source: KratosAeSource, ctx: KratosAeAttachContext) -> Self {
        Self {
            type_index,
            source,
            from_passenger: ctx.from_passenger,
            from_warhead: ctx.from_warhead,
            warhead_location: ctx.warhead_location,
            ae_mode: ctx.ae_mode,
            duration_total: -1,
            remaining: -1,
            hold: true,
            initial_delay: -1,
            started: false,
            ended: false,
            paused: false,
            transform_original: None,
            skip_next: false,
            destroy_timer: -1,
            damage_timer: -1,
            anims: [None; 4],
            damage_self_amount: 0,
            trigger_count: 0,
            counters: BTreeMap::new(),
            counter_value: None,
            counter_min: 0.0,
            counter_max: -1.0,
            copy_timer: 0,
            trace_timer: 0,
            fire_super_reload: -1,
            gift_delay: 0,
            gift_opened: false,
            stand_id: None,
            stand_is_moving: false,
            stand_walk_timer: 0,
            stand_last_location: [0; 3],
        }
    }

    fn bump_counter(&mut self, key: &str) -> i32 {
        let entry = self.counters.entry(key.to_owned()).or_insert(0);
        *entry += 1;
        *entry
    }
}

/// Where one attach call came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KratosAeAttachContext {
    pub source_entity: Option<u64>,
    pub source_house: Option<InternedId>,
    pub from_passenger: bool,
    pub from_warhead: bool,
    pub warhead_location: [i32; 3],
    pub ae_mode: i32,
    /// `onceCheck`: TechnoType-level `Attach` honours `AttachOnceInTechnoType`.
    pub once_check: bool,
}

/// World context for `AttachEffect::Attach` preconditions that read house
/// money (`AttachNeedMoney`/`ReceiverNeedMoney`) or the target's curtain
/// state (`PenetratesIronCurtain`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct KratosAeGate<'a> {
    pub houses: Option<&'a Houses>,
    pub frame: i32,
}

fn kratos_money_need_fails(money: i32, need: i32) -> bool {
    let money = i64::from(money);
    let need = i64::from(need);
    if need > 0 {
        money < need
    } else {
        money > need.abs()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeDelayTimer {
    pub name: String,
    pub remaining: i32,
}

/// One queued `AttachFire::SimulateBurst` job (`AttachFire.cpp:57..76`,
/// `AttachFire.h:122..250`): custom weapon shots released one at a time on
/// `SimulateBurstDelay` with the mode-driven `FlipY` sequence.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeSimulateBurst {
    pub target: crate::sim::combat::TargetKind,
    #[serde(default)]
    pub target_point: Option<[i32; 3]>,
    #[serde(default)]
    pub attacker_override: Option<u64>,
    #[serde(default)]
    pub owner_override: Option<InternedId>,
    pub weapon: String,
    pub weapon_index: i32,
    pub check_range: bool,
    #[serde(default)]
    pub launch: Option<crate::sim::combat::fire_coord::CustomFireLaunch>,
    pub burst: i32,
    pub index: i32,
    pub flip_y: i32,
    #[serde(default)]
    pub delay: i32,
    #[serde(default)]
    pub remaining: i32,
    #[serde(default)]
    pub mode: i32,
}

impl KratosAeSimulateBurst {
    /// `SimulateBurst::CountOne`: advances `Index` and updates `FlipY` for
    /// modes 1 (alternate sides) and 2 (left half then right half).
    pub(crate) fn advance(&mut self) {
        self.index += 1;
        match self.mode {
            1 => self.flip_y = -self.flip_y,
            2 => {
                self.flip_y = if (self.index as f32) < (self.burst as f32 / 2.0) {
                    1
                } else {
                    -1
                };
            }
            _ => {}
        }
    }
}

/// The folded Kratos AttachEffect status cache of one object.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeStats {
    pub firepower: f64,
    pub armor: f64,
    pub speed: f64,
    pub rof: f64,
    pub range_multiplier: f64,
    pub range_cell: f64,
    pub cloakable: bool,
    pub force_decloak: bool,
    pub disable_weapon: bool,
    pub deselect: bool,
    pub freeze: bool,
    pub no_money_no_talk: i32,
    pub paintball: Option<KratosAePaintballLook>,
    pub immune: Option<KratosAeImmune>,
}

/// The active `PaintballState` copied into the host's `MyPaintData`
/// (`Paintball.cpp:211..237`). `Color2` is the RGB565 word the native SHP/VXL
/// draw hooks write over `Color2`, and `BrightMultiplier` scales the draw's
/// brightness through `GetBright`.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAePaintballLook {
    /// `Color2` computed from the configured `Paintball.Color` (RGB565).
    pub color_rgb565: u16,
    /// Configured color bytes, retained in case no house color map is present.
    pub color_rgb: [u8; 3],
    /// `Paintball.IsHouseColor`: when color changes, `pAEHouse` (or the host
    /// owner when the source has no house) supplies `LaserColor`.
    pub is_house_color: bool,
    pub change_color: bool,
    pub change_bright: bool,
    pub bright_multiplier: f32,
    /// The source house `PaintballState::pAEHouse`; `None` falls back to the
    /// host's owning house.
    pub source_house: Option<InternedId>,
}

impl KratosAePaintballLook {
    /// Native `Add2RGB565(ToColorAdd(ColorStruct))`: RGB565 with the red and
    /// blue channels shifted to five bits and green to six.
    pub fn rgb565_from_rgb(color: [u8; 3]) -> u16 {
        (u16::from(color[0] >> 3) << 11)
            | (u16::from(color[1] >> 2) << 5)
            | u16::from(color[2] >> 3)
    }

    /// RGB565 word of the house's `LaserColor`, chosen from `pAEHouse` first
    /// and the host owner second.
    pub fn house_color_rgb565(
        &self,
        host_owner: Option<InternedId>,
        mut house_laser_rgb: impl FnMut(InternedId) -> [u8; 3],
    ) -> u16 {
        let house = self.source_house.or(host_owner);
        house.map_or(0, |owner| Self::rgb565_from_rgb(house_laser_rgb(owner)))
    }
}

impl Default for KratosAeStats {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl KratosAeStats {
    pub const IDENTITY: KratosAeStats = KratosAeStats {
        firepower: 1.0,
        armor: 1.0,
        speed: 1.0,
        rof: 1.0,
        range_multiplier: 1.0,
        range_cell: 0.0,
        cloakable: false,
        force_decloak: false,
        disable_weapon: false,
        deselect: false,
        freeze: false,
        no_money_no_talk: 0,
        paintball: None,
        immune: None,
    };
}

/// `TechnoStatus::pMyMaster` + `MyStandData` stored on a spawned Stand object.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeStandLink {
    pub master: u64,
    /// `TechnoStatus::MyMasterIsSpawned`: captured when the Stand spawns.
    #[serde(default)]
    pub master_is_spawned: bool,
    /// `TechnoStatus::StandIsMoving`: the Kratos SHP Unit draw hook
    /// (`UnitExtHook.cpp:434`, `0x73C69D`) treats it as a moving body.
    #[serde(default)]
    pub stand_is_moving: bool,
    pub data: crate::rules::kratos_attach_effect::KratosAeStand,
}

/// One recorded trail point for Kratos `Stand.IsTrain=yes` cabins
/// (`AttachEffect::_locationMarks` / `LocationMark`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeTrainMark {
    #[serde(default)]
    pub location: [i32; 3],
    #[serde(default)]
    pub dir: u16,
}

/// All Kratos AE state of one object.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeState {
    pub instances: Vec<KratosAeInstance>,
    /// Reverse link stored on a spawned Stand: `TechnoStatus::pMyMaster` and
    /// `MyStandData` (`Stand.cpp:48..52`), needed by damage sharing, ammo,
    /// command and selection hooks that receive the stand object.
    #[serde(default)]
    pub stand_link: Option<KratosAeStandLink>,
    #[serde(default)]
    pub delay_timers: Vec<KratosAeDelayTimer>,
    /// Whether the TechnoType-level attach groups have been seeded.
    #[serde(default)]
    pub initial_attach_done: bool,
    /// `AttachEffect::PassengerIds`, refreshed from the transport's passengers.
    #[serde(default)]
    pub passenger_ids: Vec<i32>,
    /// `BodySpin` sweep phase (`TechnoStatus::_spinTime` / `_spinFlip`).
    #[serde(default)]
    pub body_spin_time: i32,
    #[serde(default)]
    pub body_spin_flip: bool,
    #[serde(default)]
    pub turret_spin_time: i32,
    #[serde(default)]
    pub turret_spin_flip: bool,
    /// `TechnoStatus::AttackBeaconRecruited`: set when an AttackBeacon
    /// recruits this object; the next `OnFire` clears its target.
    #[serde(default)]
    pub attack_beacon_recruited: bool,
    #[serde(default)]
    pub simulate_bursts: Vec<KratosAeSimulateBurst>,
    /// `AttachEffect::_locationMarks`, newest first.
    #[serde(default)]
    pub stand_train_marks: Vec<KratosAeTrainMark>,
    /// `AttachEffect::_lastLocation`: last position seen by `MarkLocation`.
    #[serde(default)]
    pub stand_train_last_location: [i32; 3],
    /// `AttachEffect::_totalMileage`.
    #[serde(default)]
    pub stand_train_total_mileage: f64,
    pub stats: KratosAeStats,
}

impl Default for KratosAeState {
    fn default() -> Self {
        Self {
            instances: Vec::new(),
            stand_link: None,
            delay_timers: Vec::new(),
            initial_attach_done: false,
            passenger_ids: Vec::new(),
            body_spin_time: 0,
            body_spin_flip: false,
            turret_spin_time: 0,
            turret_spin_flip: false,
            attack_beacon_recruited: false,
            simulate_bursts: Vec::new(),
            stand_train_marks: Vec::new(),
            stand_train_last_location: [0; 3],
            stand_train_total_mileage: 0.0,
            stats: KratosAeStats::IDENTITY,
        }
    }
}

impl KratosAeState {
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
            && self.stand_link.is_none()
            && self.delay_timers.is_empty()
            && !self.initial_attach_done
            && self.passenger_ids.is_empty()
            && self.body_spin_time == 0
            && !self.body_spin_flip
            && self.turret_spin_time == 0
            && !self.turret_spin_flip
            && !self.attack_beacon_recruited
            && self.simulate_bursts.is_empty()
            && self.stand_train_marks.is_empty()
            && self.stand_train_last_location == [0, 0, 0]
            && self.stand_train_total_mileage == 0.0
            && self.stats == KratosAeStats::IDENTITY
    }

    pub fn mark_names(&self, types: &[KratosAeType]) -> Vec<String> {
        let mut marks = Vec::new();
        for instance in &self.instances {
            if !instance.started || instance.ended {
                continue;
            }
            let Some(effect) = types.get(instance.type_index) else {
                continue;
            };
            if effect.mark.activation.enabled {
                marks.extend(effect.mark.names.iter().cloned());
            }
        }
        marks
    }

    fn count_type_by_name(&self, name: &str, types: &[KratosAeType]) -> usize {
        self.instances
            .iter()
            .filter(|instance| {
                !instance.ended
                    && types
                        .get(instance.type_index)
                        .is_some_and(|entry| entry.name.eq_ignore_ascii_case(name))
            })
            .count()
    }

    fn live_stacks(&self, types: &[KratosAeType]) -> BTreeMap<String, i32> {
        let mut stacks = BTreeMap::new();
        for instance in &self.instances {
            if instance.ended {
                continue;
            }
            let Some(effect) = types.get(instance.type_index) else {
                continue;
            };
            *stacks.entry(effect.name.to_ascii_lowercase()).or_insert(0) += 1;
        }
        stacks
    }

    /// `AttachEffect::DetachByName(map)`: level < 0 removes every copy,
    /// otherwise the first `level` attachment-order copies of each name.
    fn detach_by_names(
        &mut self,
        types: &[KratosAeType],
        names: &[(String, i32)],
        skip_next: bool,
    ) {
        if names.is_empty() {
            return;
        }
        let mut counts: BTreeMap<String, i32> = BTreeMap::new();
        for instance in &mut self.instances {
            if instance.ended {
                continue;
            }
            let Some(effect) = types.get(instance.type_index) else {
                continue;
            };
            let Some((_, level)) = names
                .iter()
                .find(|(name, _)| effect.name.eq_ignore_ascii_case(name))
            else {
                continue;
            };
            let key = effect.name.to_ascii_lowercase();
            let count = counts.entry(key).or_insert(0);
            if *level < 0 || *count < *level {
                instance.skip_next = skip_next;
                instance.ended = true;
                *count += 1;
            }
        }
    }

    /// `AttachEffect::DetachByMarks`.
    fn detach_by_marks(&mut self, types: &[KratosAeType], marks: &[String], skip_next: bool) {
        if marks.is_empty() {
            return;
        }
        for instance in &mut self.instances {
            if instance.ended {
                continue;
            }
            let Some(effect) = types.get(instance.type_index) else {
                continue;
            };
            if !effect.mark.activation.enabled {
                continue;
            }
            if effect.mark.names.iter().any(|owned| {
                marks
                    .iter()
                    .any(|wanted| owned.eq_ignore_ascii_case(wanted))
            }) {
                instance.skip_next = skip_next;
                instance.ended = true;
            }
        }
    }

    fn counter_index(&self, types: &[KratosAeType], watch: &str) -> Option<usize> {
        self.instances.iter().rposition(|instance| {
            !instance.ended
                && instance.started
                && instance.counter_value.is_some()
                && types.get(instance.type_index).is_some_and(|effect| {
                    effect.counter.activation.enabled
                        && effect.counter.mark.eq_ignore_ascii_case(watch)
                })
        })
    }

    fn delay_active(&self, name: &str) -> bool {
        self.delay_timers
            .iter()
            .any(|timer| timer.remaining > 0 && timer.name.eq_ignore_ascii_case(name))
    }

    fn start_delay(&mut self, name: &str, delay: i32) {
        if delay <= 0 {
            return;
        }
        if let Some(timer) = self
            .delay_timers
            .iter_mut()
            .find(|timer| timer.name.eq_ignore_ascii_case(name))
        {
            timer.remaining = timer.remaining.max(delay);
        } else {
            self.delay_timers.push(KratosAeDelayTimer {
                name: name.to_owned(),
                remaining: delay,
            });
        }
    }

    fn ticks_delays(&mut self) {
        self.delay_timers.retain_mut(|timer| {
            if timer.remaining > 0 {
                timer.remaining -= 1;
            }
            timer.remaining > 0
        });
    }
}

fn category_of(entity_category: crate::map::entities::EntityCategory) -> KratosAeCategory {
    match entity_category {
        crate::map::entities::EntityCategory::Structure => KratosAeCategory::Building,
        crate::map::entities::EntityCategory::Infantry => KratosAeCategory::Infantry,
        crate::map::entities::EntityCategory::Unit => KratosAeCategory::Unit,
        crate::map::entities::EntityCategory::Aircraft => KratosAeCategory::Aircraft,
    }
}

/// Kratos `AttachEffectScript::CheckHealthPercent` (AttachEffectScript.cpp:587):
/// `ActiveWhenHealthPercent`/`DeactiveWhenHealthPercent` only gate the effect
/// when at least one lies strictly inside `(0, 1)`. A band whose upper edge is
/// not above its lower edge disables the gate instead of blocking the effect.
fn kratos_activation_health_ok(
    activation: &crate::rules::kratos_attach_effect::KratosAeActivation,
    current: i32,
    strength: i32,
) -> bool {
    let active = activation.active_when_health_percent;
    let deactive = activation.deactive_when_health_percent;
    let checks_health = (active > 0.0 && active < 1.0) || (deactive > 0.0 && deactive < 1.0);
    if !checks_health {
        return true;
    }
    if active <= deactive {
        return true;
    }
    let percent = if strength > 0 {
        f64::from(current) / f64::from(strength)
    } else {
        0.0
    };
    percent <= active && percent >= deactive
}

fn random_range(rng: &mut SimRng, range: [i32; 2], fallback: i32) -> i32 {
    if range[0] > 0 || range[1] > 0 {
        let low = range[0].min(range[1]).max(0);
        let high = range[0].max(range[1]).max(0);
        if high == low {
            return low;
        }
        let span = (high - low + 1) as u32;
        return low + (rng.next_u32() % span) as i32;
    }
    fallback.max(0)
}

/// Why one attach request was rejected; tests read this and production only
/// needs the boolean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KratosAeAttachResult {
    Attached,
    Merged,
    Disabled,
    Filtered,
    OnDelay,
    Contradiction,
    Duplicate,
    StackFull,
    UnknownType,
}

fn put_state(entities: &mut EntityStore, id: u64, state: KratosAeState) {
    if let Some(entity) = entities.get_mut(id) {
        entity.set_kratos_attach_effects(state);
    }
}

/// Kratos `AttachEffect::FindInsertIndex` (`AttachEffect.cpp:1232..1286`):
/// train Stand scripts are ordered by `CabinHead` / `CabinGroup` instead of
/// plain attachment order.
fn kratos_train_stand_insert_index(
    instances: &[KratosAeInstance],
    types: &[KratosAeType],
    stand: &crate::rules::kratos_attach_effect::KratosAeStand,
) -> Option<usize> {
    let count = instances.len();
    if !stand.enabled || !stand.is_train || count == 0 {
        return None;
    }
    let matches_group = |instance: &KratosAeInstance| {
        if instance.ended {
            return false;
        }
        let Some(effect) = types.get(instance.type_index) else {
            return false;
        };
        let other = &effect.residual.stand;
        other.enabled && other.is_train && other.cabin_group == stand.cabin_group
    };
    if stand.cabin_head {
        if stand.cabin_group > -1 {
            for index in (0..count).rev() {
                if matches_group(&instances[index]) {
                    return Some(index);
                }
            }
        }
        None
    } else {
        if stand.cabin_group > -1 {
            for (index, instance) in instances.iter().enumerate() {
                if matches_group(instance) {
                    return Some(index);
                }
            }
        }
        Some(0)
    }
}

fn kratos_stand_train_space(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> i32 {
    let configured = entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| object.kratos_attach_effect().stand_train_cabin_length)
        .unwrap_or(512);
    if configured > 0 { configured } else { 512 }
}

/// Kratos `AttachEffect::MarkLocation` (`AttachEffect.cpp:1318..1351`):
/// records at most one trail point per `min(16, StandTrainCabinLength)`
/// leptons traversed by the host.
fn kratos_mark_train_location(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    frame: u32,
    state: &mut KratosAeState,
) {
    let space = kratos_stand_train_space(entities, interner, rules, id);
    let mark_distance = space.min(16);
    let Some((location, dir)) = kratos_offset_mark(
        entities,
        interner,
        rules,
        id,
        &crate::rules::kratos_attach_effect::KratosAeOffset::default(),
        frame,
    ) else {
        return;
    };
    let current = [location.x, location.y, location.z];
    if state.stand_train_last_location == [0, 0, 0] {
        state.stand_train_last_location = current;
        return;
    }
    let last = state.stand_train_last_location;
    let dx = f64::from(current[0]) - f64::from(last[0]);
    let dy = f64::from(current[1]) - f64::from(last[1]);
    let dz = f64::from(current[2]) - f64::from(last[2]);
    let mileage = (dx * dx + dy * dy + dz * dz).sqrt();
    if mileage.is_nan() || mileage <= f64::from(mark_distance) {
        return;
    }
    state.stand_train_last_location = current;
    let total = state.stand_train_total_mileage + mileage;
    state.stand_train_marks.insert(
        0,
        KratosAeTrainMark {
            location: current,
            dir,
        },
    );
    let capacity = (state.instances.len() as i64 + 1).saturating_mul(i64::from(space));
    if total > capacity as f64 {
        state.stand_train_marks.pop();
    } else {
        state.stand_train_total_mileage = total;
    }
}

/// Kratos `AttachEffect::UpdateTrainStandLocation` (`AttachEffect.cpp:1288..1316`):
/// picks the trail mark at least one cabin length behind the previous one and
/// advances the shared `mark_index`.
fn kratos_train_stand_mark(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    host: u64,
    mark_index: &mut usize,
) -> Option<(crate::sim::sim_geo::DriveCoord, u16)> {
    let state = entities.get(host)?.kratos_attach_effects();
    let marks = &state.stand_train_marks;
    if marks.is_empty() {
        return None;
    }
    let space = kratos_stand_train_space(entities, interner, rules, host);
    let mut length = 0.0;
    let mut pre_mark = KratosAeTrainMark::default();
    let mut j = *mark_index;
    while j < marks.len() {
        *mark_index = j;
        let mark = marks[j];
        if pre_mark.location == [0, 0, 0] {
            pre_mark = mark;
            j += 1;
            continue;
        }
        let dx = f64::from(mark.location[0]) - f64::from(pre_mark.location[0]);
        let dy = f64::from(mark.location[1]) - f64::from(pre_mark.location[1]);
        let dz = f64::from(mark.location[2]) - f64::from(pre_mark.location[2]);
        length += (dx * dx + dy * dy + dz * dz).sqrt();
        pre_mark = mark;
        if length >= f64::from(space) {
            break;
        }
        j += 1;
    }
    if pre_mark.location == [0, 0, 0] {
        return None;
    }
    Some((
        crate::sim::sim_geo::DriveCoord {
            x: pre_mark.location[0],
            y: pre_mark.location[1],
            z: pre_mark.location[2],
        },
        pre_mark.dir,
    ))
}

fn reset_instance_duration(instance: &mut KratosAeInstance, effect: &KratosAeType) {
    instance.duration_total = effect.duration;
    instance.hold = effect.hold_duration;
    if !instance.hold {
        instance.remaining = effect.duration;
    }
}

fn merge_instance_duration(instance: &mut KratosAeInstance, other_duration: i32) {
    if !instance.started || other_duration == 0 {
        return;
    }
    if other_duration < 0 {
        let time_left = if instance.hold {
            instance.duration_total
        } else {
            instance.remaining
        };
        instance.duration_total += other_duration;
        if instance.duration_total <= 0 || time_left <= 0 {
            instance.remaining = 0;
        } else {
            let left = time_left + other_duration;
            if left <= 0 {
                instance.remaining = 0;
            } else {
                instance.hold = false;
                instance.remaining = left;
            }
        }
    } else {
        instance.duration_total += other_duration;
        if !instance.hold {
            instance.remaining += other_duration;
        }
    }
}

fn outermost_owner(entities: &EntityStore, start: Option<u64>) -> Option<u64> {
    let mut current = start?;
    for _ in 0..8 {
        let Some(entity) = entities.get(current) else {
            return Some(current);
        };
        if let Some(transport) = entity.passenger_role().inside_transport_id() {
            current = transport;
        } else {
            return Some(current);
        }
    }
    Some(current)
}

fn passenger_ae_modes(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    transport: u64,
) -> Vec<i32> {
    let Some(entity) = entities.get(transport) else {
        return Vec::new();
    };
    let mut modes = Vec::new();
    let passengers: Vec<u64> = if let Some(cargo) = entity.passenger_role().cargo() {
        cargo.passengers().to_vec()
    } else {
        entity.passenger_role().occupants().ids().to_vec()
    };
    for passenger in passengers {
        if let Some(passenger_entity) = entities.get(passenger)
            && let Some(object_type) = interner.object_type(passenger_entity.type_ref(), rules)
        {
            let assign = object_type.kratos_attach_effect();
            if assign.ae_mode >= 0 {
                modes.push(assign.ae_mode);
            }
        }
    }
    modes
}

/// `AttachEffect::Attach(types, chances, onceCheck, ...)`.
pub(crate) fn attach_types(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    target: u64,
    types: &[String],
    chances: &[f64],
    ctx: KratosAeAttachContext,
    rules: &RuleSet,
    gate: KratosAeGate<'_>,
) {
    for (index, name) in types.iter().enumerate() {
        let chance = chances.get(index).copied().unwrap_or(1.0);
        if chance < 1.0
            && (chance <= 0.0 || f64::from(rng.next_u32() % 1_000_000) / 1_000_000.0 >= chance)
        {
            continue;
        }
        attach_one(entities, interner, rng, target, name, ctx, rules, gate);
    }
}

/// One named attach call. Returns why it attached or was rejected.
pub(crate) fn attach_one(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    target: u64,
    name: &str,
    ctx: KratosAeAttachContext,
    rules: &RuleSet,
    gate: KratosAeGate<'_>,
) -> KratosAeAttachResult {
    if !rules.kratos() {
        return KratosAeAttachResult::Disabled;
    }
    let Some(type_index) = rules.kratos_attach_effect_types().index_of(name) else {
        return KratosAeAttachResult::UnknownType;
    };
    let types = rules.kratos_attach_effect_types().types();
    let effect = &types[type_index];
    if !effect.enabled || effect.duration == 0 {
        return KratosAeAttachResult::Disabled;
    }
    if ctx.once_check && effect.attach_once_in_techno_type {
        return KratosAeAttachResult::Duplicate;
    }
    let (type_id, category) = {
        let Some(entity) = entities.get(target) else {
            return KratosAeAttachResult::Filtered;
        };
        let Some(object_type) = interner.object_type(entity.type_ref(), rules) else {
            return KratosAeAttachResult::Filtered;
        };
        (object_type.id.clone(), category_of(entity.category()))
    };
    if !effect
        .activation
        .filter
        .allows_techno_type(&type_id, category)
    {
        return KratosAeAttachResult::Filtered;
    }
    // Native `AttachEffect::Attach` (AttachEffect.cpp:372): an active curtain
    // rejects attachment unless the effect penetrates it.
    if !effect.penetrates_iron_curtain {
        let invulnerability = entities
            .get(target)
            .and_then(|entity| entity.invulnerability());
        if crate::sim::superweapon::invulnerability::is_invulnerable(
            invulnerability,
            gate.frame.max(0) as u32,
        ) {
            return KratosAeAttachResult::Filtered;
        }
    }
    // Native `AttachEffect::Attach` (`AttachEffect.cpp:396..439`): a missing
    // source becomes the object itself, then `FromTransporter` climbs to the
    // shooter unless the effect came from a passenger.
    let mut source = ctx.source_entity.unwrap_or(target);
    if !ctx.from_passenger && effect.from_transporter {
        source = outermost_owner(entities, Some(source)).unwrap_or(source);
    }
    let source_house = ctx
        .source_house
        .or_else(|| entities.get(source).map(|entity| entity.owner()));
    // Native `AttachEffect::Attach` (`AttachEffect.cpp:442..475`): both money
    // gates read the attacking/source house's Available_Money. A positive
    // threshold requires at least that much; a negative one rejects money
    // above its absolute value.
    if effect.attach_need_money != 0 {
        let Some(houses) = gate.houses else {
            return KratosAeAttachResult::Filtered;
        };
        let Some(house) = source_house else {
            return KratosAeAttachResult::Filtered;
        };
        let money = crate::sim::credit_income::available_money(houses, house);
        if kratos_money_need_fails(money, effect.attach_need_money) {
            return KratosAeAttachResult::Filtered;
        }
    }
    if effect.receiver_need_money != 0 {
        let Some(houses) = gate.houses else {
            return KratosAeAttachResult::Filtered;
        };
        let Some(house) = source_house else {
            return KratosAeAttachResult::Filtered;
        };
        if entities.get(target).is_none() {
            return KratosAeAttachResult::Filtered;
        }
        let money = crate::sim::credit_income::available_money(houses, house);
        if kratos_money_need_fails(money, effect.receiver_need_money) {
            return KratosAeAttachResult::Filtered;
        }
    }
    let source_ae = KratosAeSource {
        entity: Some(source),
        house: source_house,
    };
    let mut state = entities
        .get_mut(target)
        .expect("target checked above")
        .take_kratos_attach_effects();
    let marks = state.mark_names(types);
    if !effect.activation.filter.allows_marks(&marks) {
        put_state(entities, target, state);
        return KratosAeAttachResult::Filtered;
    }
    if !effect.attach_with_out_types.is_empty()
        && state.instances.iter().any(|instance| {
            types.get(instance.type_index).is_some_and(|other| {
                effect
                    .attach_with_out_types
                    .iter()
                    .any(|blocked| other.name.eq_ignore_ascii_case(blocked))
            })
        })
    {
        put_state(entities, target, state);
        return KratosAeAttachResult::Contradiction;
    }
    let cumulative = effect.cumulative;
    let is_attack_mark = (ctx.from_passenger && cumulative != KratosCumulativeMode::No)
        || cumulative == KratosCumulativeMode::Attacker;
    let is_house_mark = cumulative == KratosCumulativeMode::House;

    let mut add = cumulative == KratosCumulativeMode::Yes;
    if !add {
        if !is_attack_mark && !is_house_mark && state.delay_active(&effect.name) {
            put_state(entities, target, state);
            return KratosAeAttachResult::OnDelay;
        }
        let mut find_same_ae = false;
        let mut find_same_group = false;
        let mut override_same_group = false;
        let has_group = !effect.group.is_empty() && !effect.group.eq_ignore_ascii_case("none");
        for instance in &mut state.instances {
            let Some(other) = types.get(instance.type_index) else {
                continue;
            };
            if !has_group {
                let mark_matched = if !is_attack_mark && !is_house_mark {
                    true
                } else if is_attack_mark {
                    instance.source.entity == Some(source)
                } else {
                    instance.source.house == source_house
                };
                if !find_same_ae && other.name.eq_ignore_ascii_case(&effect.name) && mark_matched {
                    find_same_ae = true;
                    if effect.reset_duration_on_reapply {
                        reset_instance_duration(instance, effect);
                    }
                }
            } else if !other.group.is_empty() && other.group.eq_ignore_ascii_case(&effect.group) {
                find_same_group = true;
                if effect.override_same_group {
                    if !other.name.eq_ignore_ascii_case(&effect.name) {
                        instance.ended = true;
                        override_same_group = true;
                    } else if effect.reset_duration_on_reapply {
                        reset_instance_duration(instance, effect);
                        find_same_ae = true;
                    }
                } else {
                    merge_instance_duration(instance, effect.duration);
                    find_same_ae = true;
                }
            }
        }
        add = if has_group {
            (!find_same_group || override_same_group)
                && (effect.hold_duration || effect.duration > 0)
        } else {
            !find_same_ae
        };
    }
    if add {
        // `MaxStack` counts live copies of the same type; ended copies are
        // already waiting for cleanup and do not hold a slot.
        let stack = state
            .instances
            .iter()
            .filter(|instance| {
                !instance.ended
                    && types
                        .get(instance.type_index)
                        .is_some_and(|entry| entry.name.eq_ignore_ascii_case(&effect.name))
            })
            .count();
        if effect.max_stack > 0 && stack >= effect.max_stack as usize {
            put_state(entities, target, state);
            return KratosAeAttachResult::StackFull;
        }
        let _ = state.count_type_by_name(&effect.name, types);
        let mut instance = KratosAeInstance::new(type_index, source_ae, ctx);
        instance.duration_total = effect.duration;
        instance.hold = effect.hold_duration;
        instance.remaining = effect.duration;
        let initial = random_range(rng, effect.initial_random_delay, effect.initial_delay);
        instance.initial_delay = if initial > 0 { initial + 1 } else { 0 };
        let insert_at =
            kratos_train_stand_insert_index(&state.instances, types, &effect.residual.stand);
        if let Some(index) = insert_at {
            state.instances.insert(index, instance);
        } else {
            state.instances.push(instance);
        }
        put_state(entities, target, state);
        KratosAeAttachResult::Attached
    } else {
        put_state(entities, target, state);
        KratosAeAttachResult::Merged
    }
}

/// `AttachEffect::Attach(typeData)`: unindexed list then indexed groups. Called
/// on the object's first active Kratos frame, which seeds the `AEMode` groups
/// from the transport's current passengers.
pub(crate) fn seed_type_groups(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    id: u64,
    rules: &RuleSet,
    gate: KratosAeGate<'_>,
) {
    let (assign, source_house) = {
        let Some(entity) = entities.get(id) else {
            return;
        };
        if entity.kratos_attach_effects().initial_attach_done {
            return;
        }
        let Some(object_type) = interner.object_type(entity.type_ref(), rules) else {
            return;
        };
        (object_type.kratos_attach_effect().clone(), entity.owner())
    };
    if assign.is_empty() {
        return;
    }
    let mut state = entities
        .get_mut(id)
        .expect("entity checked above")
        .take_kratos_attach_effects();
    if state.initial_attach_done {
        put_state(entities, id, state);
        return;
    }
    let passenger_ids = passenger_ae_modes(entities, interner, rules, id);
    state.passenger_ids = passenger_ids.clone();
    let ctx = KratosAeAttachContext {
        source_entity: None,
        source_house: Some(source_house),
        once_check: true,
        ..Default::default()
    };
    put_state(entities, id, state);
    if !assign.attach_types.is_empty() {
        attach_types(
            entities,
            interner,
            rng,
            id,
            &assign.attach_types,
            &assign.attach_chances,
            ctx,
            rules,
            gate,
        );
    }
    for group in assign.groups.values() {
        if group.attach_by_passenger {
            if passenger_ids.contains(&group.index) {
                let group_ctx = KratosAeAttachContext {
                    ae_mode: group.index,
                    ..ctx
                };
                attach_types(
                    entities,
                    interner,
                    rng,
                    id,
                    &group.types,
                    &group.chances,
                    group_ctx,
                    rules,
                    gate,
                );
            }
        } else {
            attach_types(
                entities,
                interner,
                rng,
                id,
                &group.types,
                &group.chances,
                ctx,
                rules,
                gate,
            );
        }
    }
    let mut state = entities
        .get_mut(id)
        .expect("entity checked above")
        .take_kratos_attach_effects();
    state.initial_attach_done = true;
    put_state(entities, id, state);
}

/// Deferred `DestroySelf` triggered while folding one object's effects.
struct KratosAeDestroyTrigger {
    peaceful: bool,
}

/// Deferred `DamageSelf` tick; resolved to a damage event by the world owner
/// because the warhead and source firepower live outside the entity store.
struct KratosAeDamageTrigger {
    source: Option<u64>,
    source_house: Option<InternedId>,
    damage: i32,
    warhead: String,
    warhead_anim: bool,
    decloak: bool,
    ignore_armor: bool,
    peaceful: bool,
}

#[derive(Clone)]
pub(crate) struct KratosAeBroadcastAction {
    host: u64,
    data: crate::rules::kratos_attach_effect::KratosAeBroadcastData,
    activation: crate::rules::kratos_attach_effect::KratosAeActivation,
    max_attach_techno: i32,
    host_house: Option<InternedId>,
    source: KratosAeAttachContext,
}

#[derive(Clone)]
pub(crate) struct KratosAeAttackBeaconAction {
    host: u64,
    data: crate::rules::kratos_attach_effect::KratosAeAttackBeacon,
    activation: crate::rules::kratos_attach_effect::KratosAeActivation,
    host_house: Option<InternedId>,
    elite: bool,
}

#[derive(Clone)]
pub(crate) enum KratosAeAnimActionKind {
    Spawn {
        type_name: String,
        coord: DriveCoord,
        slot: usize,
        type_index: usize,
        visibility: u8,
        translucent: bool,
    },
    Kill {
        anim_id: u64,
    },
    SetTranslucent {
        anim_id: u64,
        translucent: bool,
    },
}

#[derive(Clone)]
pub(crate) struct KratosAeAnimAction {
    host: u64,
    kind: KratosAeAnimActionKind,
}

#[derive(Clone)]
pub(crate) struct KratosAeTeleportAction {
    id: u64,
    destination: DriveCoord,
    clear_target: bool,
}

#[derive(Clone)]
pub(crate) struct KratosAeScatterAction {
    id: u64,
    destination: Option<(u16, u16)>,
}

#[derive(Clone)]
pub(crate) struct KratosAeTransformAction {
    id: u64,
    type_name: String,
}

#[derive(Clone)]
pub(crate) struct KratosAeBlackHoleAction {
    host: u64,
    host_house: Option<InternedId>,
    range: f64,
    full_airspace: bool,
    capture_speed: f64,
    clear_target: bool,
    activation: crate::rules::kratos_attach_effect::KratosAeActivation,
}

#[derive(Clone)]
pub(crate) struct KratosAeGiftBoxAction {
    id: u64,
    data: crate::rules::kratos_attach_effect::KratosAeGiftBox,
    source: Option<u64>,
    elite: bool,
    /// House override from `AttachEffectData.ReceiverOwn` / `Host` source house.
    owner: Option<InternedId>,
}

#[derive(Clone, Copy)]
pub(crate) enum KratosAeStandActionKind {
    Spawn,
    Sync,
    Remove { explode: bool },
}

#[derive(Clone)]
pub(crate) struct KratosAeStandAction {
    host: u64,
    instance: usize,
    stand_id: Option<u64>,
    kind: KratosAeStandActionKind,
    data: crate::rules::kratos_attach_effect::KratosAeStand,
    source: KratosAeSource,
    receiver_own: bool,
}

#[derive(Clone)]
pub(crate) struct KratosAeAutoWeaponAction {
    /// Object that owns the AE instance and its ROF timers.
    holder: u64,
    /// `pShooter`: the receiver normally, or its source for an attacker mark
    /// with `ReceiverAttack=no`.
    shooter: u64,
    /// `pAttacker`: the bullet's Construct owner (`ReceiverOwnBullet` and
    /// `AttackFromSpawnOwner`); `None` uses `shooter`.
    attacker_override: Option<u64>,
    /// `pAttackingHouse` override from `ReceiverOwnBullet` or
    /// `AttackFromSpawnOwner`; the projectile still spawns at `shooter`.
    owner_override: Option<crate::sim::intern::InternedId>,
    instance: usize,
    weapon_index: i32,
    weapon_name: String,
    target: crate::sim::combat::TargetKind,
    target_point: Option<[i32; 3]>,
    launch: crate::sim::combat::fire_coord::CustomFireLaunch,
    fire_once: bool,
    rof_ticks: i32,
}

#[derive(Default)]
pub(crate) struct KratosAeFrameActions {
    destroy_self: Vec<KratosAeDestroyTrigger>,
    damage_self: Vec<KratosAeDamageTrigger>,
    broadcast: Vec<KratosAeBroadcastAction>,
    attack_beacon: Vec<KratosAeAttackBeaconAction>,
    auto_weapon: Vec<KratosAeAutoWeaponAction>,
    animation: Vec<KratosAeAnimAction>,
    teleport: Vec<KratosAeTeleportAction>,
    scatter: Vec<KratosAeScatterAction>,
    transform: Vec<KratosAeTransformAction>,
    gift_box: Vec<KratosAeGiftBoxAction>,
    host: Vec<KratosAeGiftBoxAction>,
    stand: Vec<KratosAeStandAction>,
    black_hole: Vec<KratosAeBlackHoleAction>,
}

struct KratosAePendingAttach {
    target: u64,
    types: Vec<String>,
    chances: Vec<f64>,
    ctx: KratosAeAttachContext,
    times: i32,
}

struct KratosAePendingDetach {
    target: u64,
    names: Vec<(String, i32)>,
    marks: Vec<String>,
    skip_next: bool,
    times: i32,
}

#[derive(Clone)]
struct KratosAeCopyClue {
    name: String,
    source_entity: Option<u64>,
    marks: Vec<String>,
    has_copy: bool,
}

fn collect_clue_from_instance(
    instance: &KratosAeInstance,
    types: &[KratosAeType],
) -> Option<KratosAeCopyClue> {
    if instance.ended || !instance.started {
        return None;
    }
    let effect = types.get(instance.type_index)?;
    Some(KratosAeCopyClue {
        name: effect.name.clone(),
        source_entity: instance.source.entity,
        marks: effect.mark.names.clone(),
        has_copy: effect.copy.activation.enabled,
    })
}

fn collect_clues_from_state(
    state: &KratosAeState,
    types: &[KratosAeType],
) -> Vec<KratosAeCopyClue> {
    state
        .instances
        .iter()
        .filter_map(|instance| collect_clue_from_instance(instance, types))
        .collect()
}

fn collect_live_ae_clues(
    entities: &mut EntityStore,
    types: &[KratosAeType],
    id: u64,
) -> Vec<KratosAeCopyClue> {
    let Some(entity) = entities.get_mut(id) else {
        return Vec::new();
    };
    let state = entity.take_kratos_attach_effects();
    let clues: Vec<KratosAeCopyClue> = state
        .instances
        .iter()
        .filter_map(|instance| collect_clue_from_instance(instance, types))
        .collect();
    put_state(entities, id, state);
    clues
}

fn copy_mark_matches(wanted: &[String], marks: &[String]) -> bool {
    marks.iter().any(|mark| {
        wanted
            .iter()
            .any(|wanted_mark| mark.eq_ignore_ascii_case(wanted_mark))
    })
}

fn copy_clue_allowed(
    watch: &crate::rules::kratos_attach_effect::KratosAeCopyWatch,
    clue: &KratosAeCopyClue,
) -> bool {
    if clue.has_copy {
        return false;
    }
    if watch
        .ignore_types
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&clue.name))
    {
        return false;
    }
    if !watch.ignore_marks.is_empty() && copy_mark_matches(&watch.ignore_marks, &clue.marks) {
        return false;
    }
    if !watch.watch.is_empty()
        && !watch
            .watch
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&clue.name))
    {
        return false;
    }
    if !watch.watch_marks.is_empty() && !copy_mark_matches(&watch.watch_marks, &clue.marks) {
        return false;
    }
    true
}

fn copy_target_allowed(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    types: &[KratosAeType],
    filter: &crate::rules::kratos_attach_effect::KratosAeFilter,
    target: u64,
    local_state: Option<&KratosAeState>,
) -> bool {
    let Some(entity) = entities.get(target) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let type_id = object.id.clone();
    let category = category_of(entity.category());
    if !filter.allows_techno_type(&type_id, category) {
        return false;
    }
    let marks = if let Some(state) = local_state {
        state.mark_names(types)
    } else {
        let state = entities
            .get_mut(target)
            .expect("target checked above")
            .take_kratos_attach_effects();
        let marks = state.mark_names(types);
        put_state(entities, target, state);
        marks
    };
    filter.allows_marks(&marks)
}

fn copy_resolve_source(
    mode: crate::rules::kratos_attach_effect::KratosAeCopyAttachFrom,
    initial: Option<u64>,
    copy_source: Option<u64>,
    host: u64,
    entities: &EntityStore,
) -> u64 {
    use crate::rules::kratos_attach_effect::KratosAeCopyAttachFrom as From;
    match mode {
        From::Source => {
            if copy_source.is_some_and(|id| kratos_entity_alive(entities, id)) {
                copy_source.unwrap_or(host)
            } else {
                host
            }
        }
        From::Target => host,
        From::InitialSource => {
            if initial.is_some_and(|id| kratos_entity_alive(entities, id)) {
                initial.unwrap_or(host)
            } else if copy_source.is_some_and(|id| kratos_entity_alive(entities, id)) {
                copy_source.unwrap_or(host)
            } else {
                host
            }
        }
    }
}

const KRATOS_TRIGGER_REPEAT_CAP: i32 = 4096;

pub(crate) fn kratos_entity_alive(entities: &EntityStore, id: u64) -> bool {
    entities
        .get_with_core(id)
        .is_some_and(|(entity, core)| entity_alive(entity, &core))
}

/// Kratos `IsDead(TechnoClass*)` (`Helper/Status.cpp:155`): missing/alive
/// checks plus a missing type, sinking or crashing states. Unlike
/// [`kratos_entity_alive`] it does not treat limbo or warp as death.
pub(crate) fn kratos_stand_hook_techno_alive(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some((entity, core)) = entities.get_with_core(id) else {
        return false;
    };
    let status = core.status();
    interner.object_type(entity.type_ref(), rules).is_some()
        && status.is_object_alive()
        && core.is_alive()
        && !entity.sinking().is_active()
        && !entity.crash.is_crashing()
}

/// Resolve the master that receives a Stand's redirected kill credit or death
/// weapon ownership (`Stand.cpp:131..139` and `TechnoExtHook.cpp:996..1008`):
/// the living master, or for a spawned/missile-spawn master with
/// `ExperienceToSpawnOwner=yes` its living spawn owner. `None` while the
/// master is missing or dead.
pub(crate) fn kratos_stand_master_or_spawn_owner(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    stand_id: u64,
) -> Option<u64> {
    let stand = entities.get(stand_id)?;
    let link = stand.kratos_attach_effects().stand_link.as_ref()?;
    let master_id = link.master;
    if !kratos_stand_hook_techno_alive(entities, interner, rules, master_id) {
        return None;
    }
    if link.master_is_spawned
        && link.data.experience_to_spawn_owner
        && let Some(master) = entities.get(master_id)
        && let Some(spawn_owner) = master.seldom.spawn_owner_id.owner()
        && kratos_stand_hook_techno_alive(entities, interner, rules, spawn_owner)
    {
        return Some(spawn_owner);
    }
    Some(master_id)
}

/// `Stand.cpp::OnReceiveDamage_Stand` (`Stand.cpp:71..124`): split one
/// receiver call's damage between a Stand and its master. Returns the damage
/// kept by this receiver plus the nested receiver calls to apply afterwards.
pub(crate) fn kratos_stand_damage_shares(
    entities: &EntityStore,
    rules: &RuleSet,
    target_id: u64,
    damage: i32,
) -> (i32, Vec<(u64, i32)>) {
    if damage == 0 {
        return (damage, Vec::new());
    }
    let Some(entity) = entities.get(target_id) else {
        return (damage, Vec::new());
    };
    let state = entity.kratos_attach_effects();
    if let Some(link) = state.stand_link.as_ref() {
        let data = &link.data;
        if damage < 0 && !data.allow_share_repair {
            return (damage, Vec::new());
        }
        if data.immune {
            return (0, Vec::new());
        }
        if data.damage_to_master > 0.0 && kratos_entity_alive(entities, link.master) {
            let to = (f64::from(damage) * data.damage_to_master) as i32;
            return (damage - to, vec![(link.master, to)]);
        }
        return (damage, Vec::new());
    }
    let types = rules.kratos_attach_effect_types().types();
    let mut remaining = damage;
    let mut shares = Vec::new();
    for instance in &state.instances {
        if !instance.started || instance.ended {
            continue;
        }
        let Some(stand_id) = instance.stand_id else {
            continue;
        };
        let Some(stand) = types
            .get(instance.type_index)
            .map(|effect| &effect.residual.stand)
        else {
            continue;
        };
        if !stand.enabled || stand.immune || stand.damage_from_master <= 0.0 {
            continue;
        }
        if remaining < 0 && !stand.allow_share_repair {
            continue;
        }
        if !kratos_entity_alive(entities, stand_id) {
            continue;
        }
        let to = (f64::from(remaining) * stand.damage_from_master) as i32;
        remaining -= to;
        shares.push((stand_id, to));
    }
    (remaining, shares)
}

fn resolve_kratos_number(
    kind: KratosAeNumberType,
    number: f64,
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> f64 {
    if kind == KratosAeNumberType::Number || !kratos_entity_alive(entities, id) {
        return number;
    }
    let Some(entity) = entities.get(id) else {
        return number;
    };
    let object = interner.object_type(entity.type_ref(), rules);
    match kind {
        KratosAeNumberType::Number => number,
        KratosAeNumberType::Hp => entities
            .health(id)
            .map(|health| f64::from(health.current()))
            .unwrap_or(number),
        KratosAeNumberType::MaxHp => object
            .map(|object| f64::from(object.strength))
            .unwrap_or(number),
        KratosAeNumberType::Ammo => entity
            .ammo()
            .map(|ammo| f64::from(ammo.current()))
            .unwrap_or(number),
        KratosAeNumberType::MaxAmmo => object
            .map(|object| f64::from(object.ammo))
            .unwrap_or(number),
    }
}

fn modify_kratos_value(value: f64, action: KratosAeModifyAction, num: f64) -> f64 {
    match action {
        KratosAeModifyAction::Init => num,
        KratosAeModifyAction::Add => value + num,
        KratosAeModifyAction::Sub => value - num,
        KratosAeModifyAction::Mul => value * num,
    }
}

fn modify_kratos_ammo(value: i32, action: KratosAeModifyAction, num: f64) -> i32 {
    match action {
        KratosAeModifyAction::Init => num as i32,
        KratosAeModifyAction::Add => value.wrapping_add(num as i32),
        KratosAeModifyAction::Sub => value.wrapping_sub(num as i32),
        KratosAeModifyAction::Mul => (f64::from(value) * num) as i32,
    }
}

fn modify_kratos_counter(instance: &mut KratosAeInstance, action: KratosAeModifyAction, num: f64) {
    let current = instance.counter_value.unwrap_or(0.0);
    let mut value = modify_kratos_value(current, action, num);
    if value < instance.counter_min {
        value = instance.counter_min;
    }
    if instance.counter_max >= 0.0 && value > instance.counter_max {
        value = instance.counter_max;
    }
    instance.counter_value = Some(value);
}

fn reset_kratos_counter(
    instance: &mut KratosAeInstance,
    effect: &KratosAeType,
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    self_id: u64,
) {
    let counter = &effect.counter;
    let mut value = counter.num;
    let mut min = counter.min;
    let mut max = counter.max;
    if counter.num_type != KratosAeNumberType::Number {
        let from_id = if counter.num_from_source {
            instance.source.entity.unwrap_or(self_id)
        } else {
            self_id
        };
        if kratos_entity_alive(entities, from_id) {
            value =
                resolve_kratos_number(counter.num_type, value, entities, interner, rules, from_id);
            if counter.num_type == KratosAeNumberType::MaxHp {
                min = 0.0;
                max = value;
            }
        }
    }
    instance.counter_min = min;
    instance.counter_max = max;
    instance.counter_value = Some(value);
}

fn kratos_range_matches(value: f64, range: [i32; 2]) -> bool {
    if range[1] >= range[0] {
        value >= f64::from(range[0]) && (range[1] < 0 || value <= f64::from(range[1]))
    } else {
        true
    }
}

fn kratos_stack_matches(
    stacks: &BTreeMap<String, i32>,
    stack: &crate::rules::kratos_attach_effect::KratosAeStack,
) -> bool {
    let mut action = false;
    let mut index = 0usize;
    for watch in &stack.watch {
        if index > 0 {
            if stack.action_mode_and {
                if !action {
                    break;
                }
            } else if action {
                break;
            }
        }
        let level = stack.level.get(index).copied().unwrap_or(0);
        let condition = stack
            .condition
            .get(index)
            .copied()
            .unwrap_or(crate::rules::kratos_attach_effect::KratosAeStackCondition::Eq);
        let count = stacks
            .get(&watch.to_ascii_lowercase())
            .copied()
            .unwrap_or(0);
        action = count > 0 && condition.matches(count, level);
        index += 1;
    }
    action
}

fn mission_name_matches(mission: crate::rules::mission_data::MissionType, canonical: &str) -> bool {
    format!("{mission:?}").eq_ignore_ascii_case(canonical)
}

fn kratos_remove_map(effects: &[String], levels: &[i32]) -> Vec<(String, i32)> {
    if levels.is_empty() {
        return effects.iter().map(|name| (name.clone(), -1)).collect();
    }
    let count = effects.len();
    let mut map: Vec<(String, i32)> = Vec::new();
    for (idx, name) in effects.iter().enumerate() {
        let level = if idx < count {
            levels.get(idx).copied().unwrap_or(-1)
        } else {
            -1
        };
        if level > 0 {
            if let Some(existing) = map
                .iter_mut()
                .find(|(owned, _)| owned.eq_ignore_ascii_case(name))
            {
                existing.1 = level;
            } else {
                map.push((name.clone(), level));
            }
        }
    }
    map
}

/// Kratos `GetFLHAbsoluteCoords` for an F/L/H offset from a world coordinate.
fn kratos_flh_world(origin: DriveCoord, flh: [i32; 3], facing: u16) -> DriveCoord {
    let (dx, dy, dz) = crate::util::native_trig::kratos_flh_world_delta(flh, facing);
    DriveCoord {
        x: origin.x.wrapping_add(dx),
        y: origin.y.wrapping_add(dy),
        z: origin.z.wrapping_add(dz),
    }
}

/// Kratos `GetRelativeLocation(owner, OffsetData)` (`Helper/FLH.cpp:211`):
/// `IsOnWorld` fixes the offset to the world north/east axes and returns
/// north (`DirStruct{}`); otherwise the body facing rotates it, and
/// `IsOnTurret` first moves the origin by `TurretOffset` along the body and
/// rotates the offset by the turret facing. The returned facing is
/// `GetRelativeDir(owner, Direction, IsOnTurret)`: the owner's facing turned
/// clockwise by `Direction` 16ths (`DirNormalized(dir, 16)`).
fn kratos_offset_mark(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    offset: &KratosAeOffset,
    frame: u32,
) -> Option<(DriveCoord, u16)> {
    let host_coord = entities
        .get(id)
        .map(|entity| crate::sim::movement::ground_pose::position_world_coord(&entity.position))?;
    if offset.is_on_world {
        return Some((kratos_flh_world(host_coord, offset.offset, 0), 0));
    }
    let (body_facing, turret_facing, turret_offset) = {
        let (entity, body) = entities.get_mut_with_body_facing(id)?;
        let body_facing = body.current(frame);
        let turret_facing = entity
            .barrel_facing
            .as_ref()
            .map(|facing| facing.current(frame));
        let turret_offset = interner
            .object_type(entity.type_ref(), rules)
            .and_then(|object| crate::sim::combat::fire_coord::firer_art(rules, object))
            .map_or([0, 0, 0], |art| art.turret_offset);
        (body_facing, turret_facing, turret_offset)
    };
    let (origin, facing) = if offset.is_on_turret {
        let origin = if turret_offset == [0, 0, 0] {
            host_coord
        } else {
            let delta =
                kratos_flh_world(DriveCoord { x: 0, y: 0, z: 0 }, turret_offset, body_facing);
            DriveCoord {
                x: host_coord.x.wrapping_add(delta.x),
                y: host_coord.y.wrapping_add(delta.y),
                z: host_coord.z.wrapping_add(delta.z),
            }
        };
        (origin, turret_facing.unwrap_or(body_facing))
    } else {
        (host_coord, body_facing)
    };
    let direction = offset.direction.rem_euclid(16) as u16;
    let mark_facing = facing.wrapping_sub(direction.wrapping_mul(0x1000));
    Some((kratos_flh_world(origin, offset.offset, facing), mark_facing))
}

fn kratos_offset_world(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    offset: &KratosAeOffset,
    frame: u32,
) -> Option<DriveCoord> {
    kratos_offset_mark(entities, interner, rules, id, offset, frame).map(|(coord, _)| coord)
}

/// Per-frame `AttachEffect::CheckDurationAndDisable`: advance initial delays
/// and lifetime, run `Next` hand-off and fold the status cache.
pub(crate) fn update_entity(
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    rng: &mut SimRng,
    id: u64,
    rules: &RuleSet,
    frame: u32,
    host_power_off: bool,
    host_cloaked: bool,
) -> KratosAeFrameActions {
    let mut actions = KratosAeFrameActions::default();
    if entities.get(id).is_none() {
        return actions;
    }
    let gate = KratosAeGate {
        houses: Some(houses),
        frame: frame.min(i32::MAX as u32) as i32,
    };
    // Only build Kratos state for objects whose type or current state cares.
    let (type_has_assign, initial_attach_done) = {
        let Some(entity) = entities.get(id) else {
            return actions;
        };
        let type_has_assign = interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object_type| !object_type.kratos_attach_effect().is_empty());
        (
            type_has_assign,
            type_has_assign && entity.kratos_attach_effects().initial_attach_done,
        )
    };
    if type_has_assign && !initial_attach_done {
        seed_type_groups(entities, interner, rng, id, rules, gate);
    }
    let has_state = entities
        .get(id)
        .is_some_and(|entity| entity.kratos_attach_effects().is_empty() == false);
    if !has_state {
        return actions;
    }
    let in_transport = entities
        .get(id)
        .and_then(|entity| entity.passenger_role().inside_transport_id())
        .is_some();
    let mut state = entities
        .get_mut(id)
        .expect("entity checked above")
        .take_kratos_attach_effects();
    let types = rules.kratos_attach_effect_types().types();
    let host_health_strength = entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| object.strength)
        .unwrap_or(0);
    let host_health_current = entities
        .health(id)
        .map(|health| health.current())
        .unwrap_or(0);
    let host_elite = entities
        .get(id)
        .is_some_and(crate::sim::combat::gattling::is_elite);
    let host_owner = entities.get(id).map(|entity| entity.owner());
    let host_is_civilian = host_owner.is_some_and(|house| {
        crate::sim::world::house_type_is_civilian(interner, houses, house, rules)
    });
    state.ticks_delays();
    let stacks = state.live_stacks(types);
    let mut pending_attach: Vec<KratosAePendingAttach> = Vec::new();
    let mut pending_detach: Vec<KratosAePendingDetach> = Vec::new();
    let mut next_to_attach: Vec<String> = Vec::new();
    let mut names_to_delay: Vec<(String, i32)> = Vec::new();
    for idx in 0..state.instances.len() {
        let Some(effect) = types.get(state.instances[idx].type_index) else {
            state.instances[idx].ended = true;
            continue;
        };
        if state.instances[idx].ended {
            names_to_delay.push((
                effect.name.clone(),
                random_range(rng, effect.random_delay, effect.delay),
            ));
            if !state.instances[idx].skip_next {
                next_to_attach.extend(effect.next.iter().cloned());
            }
            continue;
        }
        let health_ok = kratos_activation_health_ok(
            &effect.activation,
            host_health_current,
            host_health_strength,
        );
        let was_started = state.instances[idx].started;
        let was_paused = state.instances[idx].paused;
        if !was_started {
            if state.instances[idx].initial_delay > 0 {
                state.instances[idx].initial_delay -= 1;
                if state.instances[idx].initial_delay > 0 {
                    continue;
                }
            }
            state.instances[idx].started = true;
        }
        if !health_ok {
            state.instances[idx].paused = true;
        } else {
            state.instances[idx].paused = false;
        }
        if state.instances[idx].paused {
            // `PauseEffects` keeps the AttachEffectScript alive while its
            // children stay inactive; the life timer does not restart.
            if !state.instances[idx].hold && state.instances[idx].remaining > 0 {
                state.instances[idx].remaining -= 1;
            }
            if effect.residual.stand.enabled && state.instances[idx].stand_id.is_some() {
                actions.stand.push(KratosAeStandAction {
                    host: id,
                    instance: idx,
                    stand_id: state.instances[idx].stand_id,
                    kind: KratosAeStandActionKind::Remove {
                        explode: effect.residual.stand.explodes,
                    },
                    data: effect.residual.stand.clone(),
                    source: state.instances[idx].source,
                    receiver_own: effect.receiver_own,
                });
            }
            continue;
        }
        let started_now = !was_started || was_paused;
        if started_now {
            // `TransformEffect` replaces the FootClass type while active and
            // restores the original type when the effect ends.
            let transform = &effect.residual.transform;
            if transform.enabled && state.instances[idx].transform_original.is_none() {
                let current = entities
                    .get(id)
                    .and_then(|host| interner.object_type(host.type_ref(), rules))
                    .map(|object| (object.id.clone(), object.category));
                if let Some((current_name, category)) = current
                    && category != crate::rules::object_type::ObjectCategory::Building
                    && !current_name.eq_ignore_ascii_case(&transform.transform_to)
                    && rules
                        .object_in_category(category, &transform.transform_to)
                        .is_some()
                {
                    state.instances[idx].transform_original = Some(current_name);
                    actions.transform.push(KratosAeTransformAction {
                        id,
                        type_name: transform.transform_to.clone(),
                    });
                }
            }
            let gift = &effect.residual.gift_box;
            if gift.enabled {
                state.instances[idx].gift_opened = false;
                state.instances[idx].gift_delay =
                    random_range(rng, gift.random_delay, gift.delay).max(0);
                state.instances[idx]
                    .counters
                    .insert("gift:elite".to_owned(), 0);
            }
            if effect.animation.enabled() {
                let idle_remove_in_cloak =
                    effect.animation.idle.enabled && effect.animation.idle.remove_in_cloak;
                let idle_translucent_in_cloak = effect.animation.idle.enabled
                    && effect.animation.idle.translucent_in_cloak
                    && !idle_remove_in_cloak;
                if idle_remove_in_cloak || idle_translucent_in_cloak {
                    state.instances[idx]
                        .counters
                        .insert("anim:owner_cloak".to_owned(), i32::from(host_cloaked));
                }
                for (slot, anim_slot) in [
                    (1usize, &effect.animation.active),
                    (0usize, &effect.animation.idle),
                ] {
                    if slot == 0 && idle_remove_in_cloak && host_cloaked {
                        continue;
                    }
                    if anim_slot.enabled && !anim_slot.type_name.is_empty() {
                        if let Some(coord) = kratos_offset_world(
                            entities,
                            interner,
                            rules,
                            id,
                            &anim_slot.offset,
                            frame,
                        ) {
                            actions.animation.push(KratosAeAnimAction {
                                host: id,
                                kind: KratosAeAnimActionKind::Spawn {
                                    type_name: anim_slot.type_name.clone(),
                                    coord,
                                    slot,
                                    type_index: state.instances[idx].type_index,
                                    visibility: if slot == 0 { anim_slot.visibility } else { 7 },
                                    translucent: slot == 0
                                        && idle_translucent_in_cloak
                                        && host_cloaked,
                                },
                            });
                        }
                    }
                }
            }
            if !state.instances[idx].hold && (!was_started || state.instances[idx].remaining < 0) {
                state.instances[idx].remaining = state.instances[idx].duration_total;
            }
            state.instances[idx].destroy_timer = if effect.destroy_self.activation.enabled {
                effect.destroy_self.delay.max(0)
            } else {
                -1
            };
            state.instances[idx].damage_timer = if effect.damage_self.activation.enabled {
                0
            } else {
                -1
            };
            state.instances[idx].damage_self_amount = if effect.damage_self.activation.enabled {
                let source_id = state.instances[idx].source.entity.unwrap_or(id);
                let firepower = if effect.damage_self.firepower_multiplier
                    && entities
                        .get_with_core(source_id)
                        .is_some_and(|(entity, core)| entity_alive(entity, &core))
                {
                    entities
                        .get(source_id)
                        .map(|source| {
                            crate::sim::combat::crit::current_firepower_multiplier(
                                entities, interner, houses, rules, source,
                            )
                        })
                        .unwrap_or(1.0)
                } else {
                    1.0
                };
                (f64::from(effect.damage_self.damage) * firepower) as i32
            } else {
                0
            };
            if effect.counter.activation.enabled {
                reset_kratos_counter(
                    &mut state.instances[idx],
                    effect,
                    entities,
                    interner,
                    rules,
                    id,
                );
            }
            if effect.ammo.activation.enabled {
                let source_id = state.instances[idx].source.entity;
                let from_id = if effect.ammo.num_from_source {
                    source_id.unwrap_or(id)
                } else {
                    id
                };
                let num = resolve_kratos_number(
                    effect.ammo.num_type,
                    effect.ammo.num,
                    entities,
                    interner,
                    rules,
                    from_id,
                );
                let max_ammo = entities
                    .get(id)
                    .and_then(|entity| interner.object_type(entity.type_ref(), rules))
                    .map(|object| object.ammo)
                    .unwrap_or(0);
                if max_ammo <= 0 {
                    state.instances[idx].ended = true;
                } else if let Some(ammo) = entities.get_mut(id).and_then(|e| e.ammo_mut()) {
                    let next = modify_kratos_ammo(ammo.current(), effect.ammo.action, num);
                    ammo.set_clamped_kratos(next, max_ammo);
                }
            }
        }
        let stand = &effect.residual.stand;
        if !state.instances[idx].ended && stand.enabled {
            if let Some(stand_id) = state.instances[idx].stand_id {
                if kratos_entity_alive(entities, stand_id) {
                    actions.stand.push(KratosAeStandAction {
                        host: id,
                        instance: idx,
                        stand_id: Some(stand_id),
                        kind: KratosAeStandActionKind::Sync,
                        data: stand.clone(),
                        source: state.instances[idx].source,
                        receiver_own: effect.receiver_own,
                    });
                }
            } else if started_now {
                actions.stand.push(KratosAeStandAction {
                    host: id,
                    instance: idx,
                    stand_id: None,
                    kind: KratosAeStandActionKind::Spawn,
                    data: stand.clone(),
                    source: state.instances[idx].source,
                    receiver_own: effect.receiver_own,
                });
            }
        }
        sync_kratos_veterancy_counters(effect, &mut state.instances[idx], host_elite);
        // Kratos `AnimationEffect::OnUpdate` (`AnimationEffect.cpp:190..229`):
        // a transition between uncloaked and any hidden/transition cloak state
        // kills the idle animation with `RemoveInCloak`, or recreates it when
        // the host becomes visible again.
        let idle_anim = &effect.animation.idle;
        let idle_translucent_in_cloak =
            idle_anim.enabled && idle_anim.translucent_in_cloak && !idle_anim.remove_in_cloak;
        if !state.instances[idx].ended
            && (state.instances[idx].hold || state.instances[idx].remaining > 1)
            && effect.animation.enabled()
            && (idle_anim.remove_in_cloak || idle_translucent_in_cloak)
        {
            let was_cloaked = state.instances[idx]
                .counters
                .get("anim:owner_cloak")
                .copied()
                .unwrap_or(0)
                != 0;
            if was_cloaked != host_cloaked {
                state.instances[idx]
                    .counters
                    .insert("anim:owner_cloak".to_owned(), i32::from(host_cloaked));
                if host_cloaked {
                    if idle_anim.remove_in_cloak {
                        if let Some(anim_id) = state.instances[idx].anims[0].take() {
                            actions.animation.push(KratosAeAnimAction {
                                host: id,
                                kind: KratosAeAnimActionKind::Kill { anim_id },
                            });
                        }
                    } else if idle_translucent_in_cloak
                        && let Some(anim_id) = state.instances[idx].anims[0]
                    {
                        actions.animation.push(KratosAeAnimAction {
                            host: id,
                            kind: KratosAeAnimActionKind::SetTranslucent {
                                anim_id,
                                translucent: true,
                            },
                        });
                    }
                } else if !idle_anim.remove_in_cloak {
                    if idle_translucent_in_cloak
                        && let Some(anim_id) = state.instances[idx].anims[0]
                    {
                        actions.animation.push(KratosAeAnimAction {
                            host: id,
                            kind: KratosAeAnimActionKind::SetTranslucent {
                                anim_id,
                                translucent: false,
                            },
                        });
                    }
                } else if let Some(coord) =
                    kratos_offset_world(entities, interner, rules, id, &idle_anim.offset, frame)
                {
                    if let Some(anim_id) = state.instances[idx].anims[0].take() {
                        actions.animation.push(KratosAeAnimAction {
                            host: id,
                            kind: KratosAeAnimActionKind::Kill { anim_id },
                        });
                    }
                    actions.animation.push(KratosAeAnimAction {
                        host: id,
                        kind: KratosAeAnimActionKind::Spawn {
                            type_name: idle_anim.type_name.clone(),
                            coord,
                            slot: 0,
                            type_index: state.instances[idx].type_index,
                            visibility: idle_anim.visibility,
                            translucent: false,
                        },
                    });
                }
            }
        }
        if !state.instances[idx].hold {
            if state.instances[idx].remaining > 0 {
                state.instances[idx].remaining -= 1;
            }
            if state.instances[idx].remaining <= 0 {
                state.instances[idx].ended = true;
            }
        }
        if state.instances[idx].fire_super_reload > 0 {
            state.instances[idx].fire_super_reload -= 1;
        }
        if state.instances[idx].gift_delay > 0 {
            state.instances[idx].gift_delay -= 1;
        }
        let gift = &effect.residual.gift_box;
        let gift_view = gift.gift_view(host_elite);
        let gift_marks_ok = gift.only_open_when_marks.is_empty() || {
            let marks = state.mark_names(types);
            gift.only_open_when_marks
                .iter()
                .any(|wanted| marks.iter().any(|mark| mark.eq_ignore_ascii_case(wanted)))
        };
        let gift_owner = if effect.receiver_own {
            host_owner
        } else {
            state.instances[idx].source.house.or(host_owner)
        };
        // `GiftBoxState::OnUpdate` (`GiftBoxState.cpp:59..78`): a host
        // veterancy change while the delay timer is expired calls
        // `ResetGiftBox()` with the new elite/base data delay.
        let previous_elite = state.instances[idx]
            .counters
            .get("gift:elite")
            .copied()
            .unwrap_or(0)
            != 0;
        if gift.enabled
            && !state.instances[idx].ended
            && previous_elite != host_elite
            && state.instances[idx].gift_delay <= 0
        {
            state.instances[idx].gift_opened = false;
            state.instances[idx].gift_delay =
                random_range(rng, gift_view.random_delay, gift_view.delay).max(0);
        }
        if gift.enabled && !state.instances[idx].ended {
            state.instances[idx]
                .counters
                .insert("gift:elite".to_owned(), i32::from(host_elite));
        }
        if gift.enabled && !state.instances[idx].ended {
            if state.instances[idx].gift_opened {
                if gift.remove {
                    state.instances[idx].ended = true;
                    actions.destroy_self.push(KratosAeDestroyTrigger {
                        peaceful: !gift.destroy,
                    });
                } else {
                    state.instances[idx].gift_opened = false;
                    state.instances[idx].gift_delay =
                        random_range(rng, gift_view.random_delay, gift_view.delay).max(0);
                }
            } else if gift_view.enabled
                && gift.open_when_health_percent
                && gift_marks_ok
                && state.instances[idx].gift_delay <= 0
                && host_health_strength > 0
                && host_health_current > 0
                && f64::from(host_health_current) / f64::from(host_health_strength)
                    <= gift.open_health_percent
            {
                state.instances[idx].gift_opened = true;
                actions.gift_box.push(KratosAeGiftBoxAction {
                    id,
                    data: gift.clone(),
                    source: state.instances[idx].source.entity,
                    elite: host_elite,
                    owner: gift_owner,
                });
            }
        }
        // Kratos `HostEffect::OnUpdate`: while alive, spawn the configured
        // gifts repeatedly on its `Delay`/`RandomDelay` cadence until
        // `TriggeredTimes` is reached.
        let host = &effect.residual.host;
        let host_view = host.gift_view(host_elite);
        if host.enabled && !state.instances[idx].ended {
            if started_now {
                let initial = random_range(rng, host_view.random_delay, host_view.delay).max(0);
                state.instances[idx]
                    .counters
                    .insert("host:delay".to_owned(), initial);
            }
            let blocked_by_power = host.activation.powered && host_power_off;
            let blocked_by_civilian = host.activation.deactive_when_civilian && host_is_civilian;
            if host_view.enabled && !blocked_by_power && !blocked_by_civilian {
                let key = "host:delay";
                let mut remaining = state.instances[idx].counters.get(key).copied().unwrap_or(0);
                if remaining > 0 {
                    remaining -= 1;
                    state.instances[idx]
                        .counters
                        .insert(key.to_owned(), remaining);
                }
                if remaining <= 0 {
                    actions.host.push(KratosAeGiftBoxAction {
                        id,
                        data: host.clone(),
                        source: state.instances[idx].source.entity,
                        elite: host_elite,
                        owner: gift_owner,
                    });
                    let count = state.instances[idx].bump_counter("host:count");
                    let triggered = host.activation.triggered_times;
                    if triggered > 0 && count >= triggered {
                        state.instances[idx].ended = true;
                    } else {
                        let delay =
                            random_range(rng, host_view.random_delay, host_view.delay).max(0);
                        state.instances[idx].counters.insert(key.to_owned(), delay);
                    }
                }
            }
        }
        if effect.destroy_self.activation.enabled && state.instances[idx].destroy_timer >= 0 {
            if state.instances[idx].destroy_timer > 0 {
                state.instances[idx].destroy_timer -= 1;
            }
            if state.instances[idx].destroy_timer == 0
                && (effect.destroy_self.in_transport || !in_transport)
            {
                state.instances[idx].destroy_timer = -1;
                actions.destroy_self.push(KratosAeDestroyTrigger {
                    peaceful: effect.destroy_self.peaceful,
                });
            }
        }
        if effect.damage_self.activation.enabled
            && state.instances[idx].damage_timer >= 0
            && !(effect.damage_self.activation.powered && host_power_off)
            && !(effect.damage_self.activation.deactive_when_civilian && host_is_civilian)
        {
            if state.instances[idx].damage_timer > 0 {
                state.instances[idx].damage_timer -= 1;
            }
            if state.instances[idx].damage_timer <= 0 {
                actions.damage_self.push(KratosAeDamageTrigger {
                    source: state.instances[idx].source.entity,
                    source_house: state.instances[idx].source.house,
                    damage: state.instances[idx].damage_self_amount,
                    warhead: effect.damage_self.warhead.clone(),
                    warhead_anim: effect.damage_self.warhead_anim,
                    decloak: effect.damage_self.decloak,
                    ignore_armor: effect.damage_self.ignore_armor,
                    peaceful: effect.damage_self.peaceful,
                });
                state.instances[idx].trigger_count += 1;
                let triggered_times = effect.damage_self.activation.triggered_times;
                if triggered_times > 0 && state.instances[idx].trigger_count >= triggered_times {
                    state.instances[idx].ended = true;
                } else {
                    state.instances[idx].damage_timer = effect.damage_self.rof.max(0);
                }
            }
        }
        if !state.instances[idx].ended && effect.broadcast.enabled() {
            let host_elite = entities
                .get(id)
                .is_some_and(crate::sim::combat::gattling::is_elite);
            let broadcast = &effect.broadcast;
            let powered_off = broadcast.activation.powered && host_power_off;
            let civilian_off = broadcast.activation.deactive_when_civilian && host_is_civilian;
            let data = if powered_off || civilian_off {
                None
            } else if host_elite && broadcast.elite_data.enabled {
                Some(broadcast.elite_data.clone())
            } else if broadcast.data.enabled {
                Some(broadcast.data.clone())
            } else {
                None
            };
            let ready = state.instances[idx]
                .counters
                .get("broadcast:ready")
                .copied()
                .unwrap_or(0);
            if ready <= frame as i32
                && let Some(data) = data
            {
                let host_house = entities.get(id).map(|entity| entity.owner());
                let source = state.instances[idx]
                    .source
                    .entity
                    .zip(state.instances[idx].source.house)
                    .map(|(source_entity, source_house)| KratosAeAttachContext {
                        source_entity: Some(source_entity),
                        source_house: Some(source_house),
                        ..Default::default()
                    })
                    .unwrap_or(KratosAeAttachContext {
                        source_entity: Some(id),
                        source_house: host_house,
                        ..Default::default()
                    });
                actions.broadcast.push(KratosAeBroadcastAction {
                    host: id,
                    data: data.clone(),
                    activation: effect.broadcast.activation.clone(),
                    max_attach_techno: effect.broadcast.max_attach_techno,
                    host_house,
                    source,
                });
                let count = state.instances[idx].bump_counter("broadcast:trigger");
                let limit = effect.broadcast.activation.triggered_times;
                if limit > 0 && count >= limit {
                    state.instances[idx].ended = true;
                }
                state.instances[idx].counters.insert(
                    "broadcast:ready".to_owned(),
                    frame.saturating_add(data.rate.max(0) as u32) as i32,
                );
            }
        }
        if !state.instances[idx].ended && effect.residual.attack_beacon.enabled {
            let host_elite = entities
                .get(id)
                .is_some_and(crate::sim::combat::gattling::is_elite);
            let beacon = &effect.residual.attack_beacon;
            let active_for_host = (host_elite && beacon.elite_enabled) || beacon.enable_key;
            let ready = state.instances[idx]
                .counters
                .get("attack_beacon:ready")
                .copied()
                .unwrap_or(0);
            if active_for_host
                && ready <= frame as i32
                && !(beacon.activation.powered && host_power_off)
                && !(beacon.activation.deactive_when_civilian && host_is_civilian)
            {
                let host_house = entities.get(id).map(|entity| entity.owner());
                actions.attack_beacon.push(KratosAeAttackBeaconAction {
                    host: id,
                    data: effect.residual.attack_beacon.clone(),
                    activation: effect.residual.attack_beacon.activation.clone(),
                    host_house,
                    elite: host_elite,
                });
                let count = state.instances[idx].bump_counter("attack_beacon:trigger");
                let limit = effect.residual.attack_beacon.activation.triggered_times;
                if limit > 0 && count >= limit {
                    state.instances[idx].ended = true;
                }
                state.instances[idx].counters.insert(
                    "attack_beacon:ready".to_owned(),
                    frame.saturating_add(effect.residual.attack_beacon.rate.max(0) as u32) as i32,
                );
            }
        }
        if !state.instances[idx].ended
            && !state.instances[idx].paused
            && effect.residual.auto_weapon.enabled
        {
            let data = &effect.residual.auto_weapon;
            let host_elite = entities
                .get(id)
                .is_some_and(crate::sim::combat::gattling::is_elite);
            let use_elite = host_elite && data.elite_enabled;
            let weapon_index = if use_elite {
                data.elite_weapon_index
            } else {
                data.weapon_index
            };
            let civilian = entities.get(id).is_some_and(|entity| {
                crate::sim::world::house_type_is_civilian(interner, houses, entity.owner(), rules)
            });
            if !(data.activation.deactive_when_civilian && civilian)
                && !(data.activation.powered && host_power_off)
            {
                // `AutoWeaponEffect::TryGetShooterAndTarget`: an attacker mark
                // lets the receiver shoot its source, or the source shoot the
                // receiver when `ReceiverAttack=no`; otherwise the receiver
                // either uses its own target (`FireToTarget=yes`) or a fake
                // target at its `TargetFLH`.
                let target_flh = if use_elite {
                    data.elite_target_flh
                } else {
                    data.target_flh
                };
                let custom_launch = crate::sim::combat::fire_coord::CustomFireLaunch {
                    flh: if use_elite {
                        data.elite_fire_flh
                    } else {
                        data.fire_flh
                    },
                    is_on_target: data.is_on_target,
                    on_body: false,
                    source_pos: (data.launch_from_projectile && state.instances[idx].from_warhead)
                        .then_some(state.instances[idx].warhead_location),
                };
                let mut launch: Option<(u64, crate::sim::combat::TargetKind)> = None;
                let mut launch_point = None;
                let mut end_effect = false;
                if data.is_attacker_mark {
                    match state.instances[idx]
                        .source
                        .entity
                        .filter(|source| kratos_entity_alive(entities, *source))
                    {
                        Some(source) if data.receiver_attack => {
                            launch = Some((id, crate::sim::combat::TargetKind::Entity(source)));
                        }
                        Some(source) => {
                            launch = Some((source, crate::sim::combat::TargetKind::Entity(id)));
                        }
                        None => end_effect = true,
                    }
                } else if !data.receiver_attack {
                    end_effect = true;
                } else if data.fire_to_target {
                    launch = entities
                        .get_mut_with_attack_target(id)
                        .and_then(|(_, attack_target)| attack_target.target())
                        .map(|target| (id, target));
                } else {
                    let offset = KratosAeOffset {
                        offset: target_flh,
                        is_on_turret: data.is_on_turret,
                        is_on_world: data.is_on_world,
                        ..Default::default()
                    };
                    if let Some(coord) =
                        kratos_offset_world(entities, interner, rules, id, &offset, frame)
                    {
                        let rx = crate::util::lepton::lepton_to_cell(coord.x)
                            .clamp(0, i32::from(u16::MAX)) as u16;
                        let ry = crate::util::lepton::lepton_to_cell(coord.y)
                            .clamp(0, i32::from(u16::MAX)) as u16;
                        launch = Some((id, crate::sim::combat::TargetKind::Cell(rx, ry)));
                        launch_point = Some([coord.x, coord.y, coord.z]);
                    }
                }
                if end_effect {
                    state.instances[idx].ended = true;
                }
                if let Some((shooter, target)) = launch {
                    // `AutoWeaponEffect::OnUpdate` separates the shooter from
                    // the attacking house: `ReceiverOwnBullet` picks the
                    // receiver (`yes`) or AE source (`no`), then
                    // `AttackFromSpawnOwner` replaces that attacker with its
                    // spawn owner when present.
                    let host_owner = entities.get(id).map(|entity| entity.owner());
                    let mut attacker_entity = if data.receiver_own_bullet {
                        Some(id)
                    } else {
                        state.instances[idx].source.entity
                    };
                    let mut attacking_owner = if data.receiver_own_bullet {
                        host_owner
                    } else {
                        state.instances[idx]
                            .source
                            .house
                            .or_else(|| {
                                attacker_entity
                                    .and_then(|entity_id| entities.get(entity_id))
                                    .map(|entity| entity.owner())
                            })
                            .or_else(|| entities.get(shooter).map(|entity| entity.owner()))
                    };
                    if data.attack_from_spawn_owner
                        && let Some(spawn_id) = attacker_entity
                            .and_then(|entity_id| entities.get(entity_id))
                            .and_then(|entity| entity.seldom.spawn_owner_id.owner())
                        && let Some(spawn_owner) = entities.get(spawn_id)
                    {
                        attacker_entity = Some(spawn_id);
                        attacking_owner = Some(spawn_owner.owner());
                    }
                    let attacker_override = attacker_entity.filter(|attacker| *attacker != shooter);
                    let owner_override = attacking_owner.filter(|owner| {
                        entities
                            .get(shooter)
                            .is_some_and(|entity| entity.owner() != *owner)
                    });
                    let frame_i32 = frame.min(i32::MAX as u32) as i32;
                    let rof_multiplier = state.stats.rof.max(0.0)
                        * entities
                            .get(shooter)
                            .map(|entity| {
                                let mut mult = entity.effect_rof_multiplier().max(0.0);
                                if let Some(obj) = interner.object_type(entity.type_ref(), rules) {
                                    let rank = crate::sim::combat::veterancy::rank_from_u16(
                                        entity.veterancy.rank(),
                                    );
                                    if crate::sim::combat::veterancy::has_weapon_ability(
                                        rank,
                                        obj,
                                        crate::rules::object_type::Ability::Rof,
                                    ) {
                                        mult *= rules.general.veteran_rof;
                                    }
                                }
                                if let Some(house) = houses.get(&entity.owner()) {
                                    mult *= f64::from_bits(house.rof_bias().bits());
                                }
                                mult
                            })
                            .unwrap_or(1.0);
                    let mut queue_fire = |weapon_name: &str, weapon_slot: i32| {
                        let Some(weapon) = rules.weapon(weapon_name) else {
                            return;
                        };
                        let rof_key =
                            format!("auto_weapon:rof:{}", weapon_name.to_ascii_lowercase());
                        let ready = state.instances[idx]
                            .counters
                            .get(&rof_key)
                            .copied()
                            .unwrap_or(i32::MIN);
                        if frame_i32 < ready {
                            return;
                        }
                        let rof_ticks = ((weapon.rof as f64) * rof_multiplier).max(0.0) as i32;
                        actions.auto_weapon.push(KratosAeAutoWeaponAction {
                            holder: id,
                            shooter,
                            attacker_override,
                            owner_override,
                            instance: idx,
                            weapon_index: weapon_slot,
                            weapon_name: weapon_name.to_owned(),
                            target,
                            target_point: launch_point,
                            launch: custom_launch,
                            fire_once: data.fire_once,
                            rof_ticks,
                        });
                    };
                    if weapon_index >= 0 {
                        // `GetWeapon(WeaponIndex)` returns the shooter's own
                        // weapon slot; AutoWeapon still fires it through
                        // `AttachFire::FireCustomWeapon` (own ROF timer, no
                        // host ammo/ROF bookkeeping).
                        let own_name = entities.get(shooter).and_then(|entity| {
                            let obj = interner.object_type(entity.type_ref(), rules)?;
                            crate::sim::combat::combat_weapon::get_weapon(
                                entity,
                                obj,
                                weapon_index,
                                entities,
                                rules,
                                interner,
                            )
                            .map(|weapon| weapon.id.clone())
                        });
                        if let Some(name) = own_name {
                            queue_fire(&name, weapon_index);
                        }
                    } else {
                        let (list, random_num, weights) = if use_elite {
                            (
                                &data.elite_weapon_types,
                                data.elite_random_types_num,
                                &data.elite_random_weights,
                            )
                        } else {
                            (
                                &data.weapon_types,
                                data.random_types_num,
                                &data.random_weights,
                            )
                        };
                        if !list.is_empty() {
                            let selected: Vec<&str> = if random_num > 0 {
                                let weights: Vec<i64> = (0..list.len())
                                    .map(|index| {
                                        weights
                                            .get(index)
                                            .copied()
                                            .filter(|weight| *weight > 0)
                                            .map(i64::from)
                                            .unwrap_or(1)
                                    })
                                    .collect();
                                let max_value = weights.iter().sum::<i64>().max(1);
                                let mut selected = Vec::new();
                                for _ in 0..random_num.min(256) {
                                    let roll = i64::from(rng.next_range_i32_inclusive(
                                        0,
                                        max_value.min(i64::from(i32::MAX)) as i32,
                                    ));
                                    let mut cursor = 0i64;
                                    let mut index = 0usize;
                                    for (candidate, weight) in weights.iter().enumerate() {
                                        let next = cursor + *weight;
                                        if roll >= cursor && roll < next {
                                            index = candidate;
                                            break;
                                        }
                                        cursor = next;
                                    }
                                    selected.push(list[index].as_str());
                                }
                                selected
                            } else {
                                list.iter().map(String::as_str).collect()
                            };
                            for weapon_name in selected {
                                if weapon_name.is_empty()
                                    || weapon_name.eq_ignore_ascii_case("none")
                                {
                                    continue;
                                }
                                queue_fire(weapon_name, -1);
                            }
                        }
                    }
                }
            }
        }
        if !state.instances[idx].ended
            && effect.residual.teleport.enabled
            && entities
                .get(id)
                .is_some_and(|entity| category_of(entity.category()) != KratosAeCategory::Building)
        {
            if started_now {
                state.instances[idx].counters.insert(
                    "teleport:delay".to_owned(),
                    effect.residual.teleport.delay.max(0),
                );
            }
            let timer = state.instances[idx]
                .counters
                .get("teleport:delay")
                .copied()
                .unwrap_or(0);
            if timer > 0 {
                state.instances[idx]
                    .counters
                    .insert("teleport:delay".to_owned(), timer - 1);
            } else {
                let facing = entities
                    .get_mut_with_body_facing(id)
                    .map(|(_, facing)| facing.current(frame))
                    .unwrap_or(0);
                if let Some(host) = entities.get(id) {
                    let host_coord =
                        crate::sim::movement::ground_pose::position_world_coord(&host.position);
                    let teleport = &effect.residual.teleport;
                    let mut destination = if teleport.move_to != [0; 3] {
                        Some(kratos_flh_world(host_coord, teleport.move_to, facing))
                    } else {
                        host.navigation.nav_com().and_then(|target| match target {
                            crate::sim::components::NavTargetRef::Cell { rx, ry } => {
                                Some(DriveCoord {
                                    x: i32::from(rx) * 256 + 128,
                                    y: i32::from(ry) * 256 + 128,
                                    z: host_coord.z,
                                })
                            }
                            crate::sim::components::NavTargetRef::Object { id: target } => {
                                entities.get(target).map(|target| {
                                    crate::sim::movement::ground_pose::position_world_coord(
                                        &target.position,
                                    )
                                })
                            }
                        })
                    };
                    if let Some(target) = destination.as_mut()
                        && teleport.offset != [0; 3]
                    {
                        *target = kratos_flh_world(*target, teleport.offset, facing);
                    }
                    if let Some(mut target) = destination {
                        let dx = f64::from(target.x.wrapping_sub(host_coord.x));
                        let dy = f64::from(target.y.wrapping_sub(host_coord.y));
                        let dz = f64::from(target.z.wrapping_sub(host_coord.z));
                        let distance = (dx * dx + dy * dy + dz * dz).sqrt();
                        let min_distance = teleport.range_min.max(0.0) * 256.0;
                        let max_distance = teleport.range_max;
                        let in_range = distance > min_distance
                            && (max_distance < 0.0 || distance < max_distance * 256.0);
                        if in_range {
                            let limit = teleport.distance.max(0.0) * 256.0;
                            if limit > 0.0 && distance > limit {
                                let scale = limit / distance;
                                target.x = host_coord.x
                                    + ((target.x - host_coord.x) as f64 * scale) as i32;
                                target.y = host_coord.y
                                    + ((target.y - host_coord.y) as f64 * scale) as i32;
                                target.z = host_coord.z
                                    + ((target.z - host_coord.z) as f64 * scale) as i32;
                            }
                            actions.teleport.push(KratosAeTeleportAction {
                                id,
                                destination: target,
                                clear_target: teleport.clear_target,
                            });
                            state.instances[idx]
                                .counters
                                .insert("teleport:delay".to_owned(), teleport.delay.max(0));
                            let count = state.instances[idx].bump_counter("teleport:trigger");
                            let limit = teleport.activation.triggered_times;
                            if limit > 0 && count >= limit {
                                state.instances[idx].ended = true;
                            }
                        }
                    }
                }
            }
        }
        if !state.instances[idx].ended
            && effect.residual.scatter.enabled
            && entities
                .get(id)
                .is_some_and(|entity| category_of(entity.category()) != KratosAeCategory::Building)
        {
            let force_moving = state.instances[idx]
                .counters
                .get("scatter:force")
                .copied()
                .unwrap_or(0)
                != 0;
            if !force_moving && effect.residual.scatter.move_to_flh != [0; 3] {
                let facing = entities
                    .get_mut_with_body_facing(id)
                    .map(|(_, facing)| facing.current(frame))
                    .unwrap_or(0);
                if let Some(host) = entities.get(id) {
                    let host_coord =
                        crate::sim::movement::ground_pose::position_world_coord(&host.position);
                    let target =
                        kratos_flh_world(host_coord, effect.residual.scatter.move_to_flh, facing);
                    actions.scatter.push(KratosAeScatterAction {
                        id,
                        destination: Some((
                            crate::util::lepton::lepton_to_cell(target.x)
                                .clamp(0, i32::from(u16::MAX)) as u16,
                            crate::util::lepton::lepton_to_cell(target.y)
                                .clamp(0, i32::from(u16::MAX)) as u16,
                        )),
                    });
                    state.instances[idx]
                        .counters
                        .insert("scatter:force".to_owned(), 1);
                }
            } else {
                actions.scatter.push(KratosAeScatterAction {
                    id,
                    destination: None,
                });
            }
        }
        if !state.instances[idx].ended && effect.residual.black_hole.enabled {
            let ready = state.instances[idx]
                .counters
                .get("blackhole:ready")
                .copied()
                .unwrap_or(0);
            if ready <= frame as i32 {
                let host_house = entities.get(id).map(|entity| entity.owner());
                let host_elite = entities
                    .get(id)
                    .is_some_and(crate::sim::combat::gattling::is_elite);
                let range = if host_elite && effect.residual.black_hole.elite_range > 0.0 {
                    effect.residual.black_hole.elite_range
                } else {
                    effect.residual.black_hole.range
                };
                // `BlackHoleState::StartCapture`: `Reload()` runs before the
                // civilian check, so the cooldown always advances.
                state.instances[idx].counters.insert(
                    "blackhole:ready".to_owned(),
                    frame.saturating_add(effect.residual.black_hole.rate.max(0) as u32) as i32,
                );
                if !(effect.residual.black_hole.activation.deactive_when_civilian
                    && host_is_civilian)
                {
                    actions.black_hole.push(KratosAeBlackHoleAction {
                        host: id,
                        host_house,
                        range,
                        full_airspace: effect.residual.black_hole.full_airspace,
                        capture_speed: effect.residual.black_hole.capture_speed,
                        clear_target: effect.residual.black_hole.clear_target,
                        activation: effect.residual.black_hole.activation.clone(),
                    });
                }
            }
        }
        if !state.instances[idx].ended && effect.counter.activation.enabled {
            if let Some(value) = state.instances[idx].counter_value {
                if effect.counter.remove_when_nums.values().any(|range| {
                    range[1] >= range[0]
                        && value >= f64::from(range[0])
                        && (range[1] < 0 || value <= f64::from(range[1]))
                }) {
                    state.instances[idx].ended = true;
                }
            }
        }
        if !state.instances[idx].ended && effect.ammo.activation.enabled {
            let current_ammo = entities
                .get(id)
                .and_then(|entity| entity.ammo())
                .map(|ammo| ammo.current())
                .unwrap_or(0);
            if effect.ammo.remove_when_nums.values().any(|range| {
                range[1] >= range[0]
                    && current_ammo >= range[0]
                    && (range[1] < 0 || current_ammo <= range[1])
            }) {
                state.instances[idx].ended = true;
            }
        }
        if !state.instances[idx].ended && effect.stack.activation.enabled {
            let current_source = state.instances[idx].source.entity;
            let current_source_house = state.instances[idx].source.house;
            let mission_ok = match &effect.stack.watch_mission {
                Some(canonical) => entities
                    .current_mission(id)
                    .is_some_and(|mission| mission_name_matches(mission, canonical)),
                None => true,
            };
            if mission_ok {
                let matched =
                    if effect.stack.watch_mission.is_some() && effect.stack.watch.is_empty() {
                        true
                    } else {
                        kratos_stack_matches(&stacks, &effect.stack)
                    };
                if matched {
                    let count = state.instances[idx].bump_counter("stack");
                    if !effect.stack.attach_effects.is_empty() {
                        if effect.stack.attach_to_source {
                            if let Some(target) = current_source
                                && kratos_entity_alive(entities, target)
                            {
                                pending_attach.push(KratosAePendingAttach {
                                    target,
                                    types: effect.stack.attach_effects.clone(),
                                    chances: effect.stack.attach_chances.clone(),
                                    ctx: KratosAeAttachContext {
                                        source_entity: Some(id),
                                        source_house: entities.get(id).map(|e| e.owner()),
                                        from_passenger: state.instances[idx].from_passenger,
                                        from_warhead: false,
                                        warhead_location: [0; 3],
                                        ae_mode: state.instances[idx].ae_mode,
                                        once_check: false,
                                    },
                                    times: 1,
                                });
                            }
                        } else {
                            pending_attach.push(KratosAePendingAttach {
                                target: id,
                                types: effect.stack.attach_effects.clone(),
                                chances: effect.stack.attach_chances.clone(),
                                ctx: KratosAeAttachContext {
                                    source_entity: current_source,
                                    source_house: current_source_house,
                                    from_passenger: state.instances[idx].from_passenger,
                                    from_warhead: false,
                                    warhead_location: [0; 3],
                                    ae_mode: state.instances[idx].ae_mode,
                                    once_check: false,
                                },
                                times: 1,
                            });
                        }
                    }
                    if !effect.stack.remove_effects.is_empty()
                        || !effect.stack.remove_effects_with_marks.is_empty()
                    {
                        let target = if effect.stack.remove_to_source {
                            current_source
                        } else {
                            Some(id)
                        };
                        if let Some(target) = target
                            && entities.get(target).is_some()
                        {
                            let names = kratos_remove_map(
                                &effect.stack.remove_effects,
                                &effect.stack.remove_effects_level,
                            );
                            if !names.is_empty()
                                || !effect.stack.remove_effects_with_marks.is_empty()
                            {
                                pending_detach.push(KratosAePendingDetach {
                                    target,
                                    names,
                                    marks: effect.stack.remove_effects_with_marks.clone(),
                                    skip_next: effect.stack.remove_effects_skip_next,
                                    times: 1,
                                });
                            }
                        }
                    }
                    if !effect.stack.source_get_effects.is_empty()
                        && let Some(target) = current_source
                        && kratos_entity_alive(entities, target)
                    {
                        pending_attach.push(KratosAePendingAttach {
                            target,
                            types: effect.stack.source_get_effects.clone(),
                            chances: effect.stack.source_get_effect_chances.clone(),
                            ctx: KratosAeAttachContext {
                                source_entity: Some(id),
                                source_house: entities.get(id).map(|e| e.owner()),
                                from_passenger: state.instances[idx].from_passenger,
                                from_warhead: false,
                                warhead_location: [0; 3],
                                ae_mode: state.instances[idx].ae_mode,
                                once_check: false,
                            },
                            times: 1,
                        });
                    }
                    if !effect.stack.source_remove_effects.is_empty()
                        && let Some(target) = current_source
                        && entities.get(target).is_some()
                    {
                        pending_detach.push(KratosAePendingDetach {
                            target,
                            names: effect
                                .stack
                                .source_remove_effects
                                .iter()
                                .map(|name| (name.clone(), -1))
                                .collect(),
                            marks: Vec::new(),
                            skip_next: false,
                            times: 1,
                        });
                    }
                    if !effect.stack.watch.is_empty() {
                        let mut removed = false;
                        if !effect.stack.remove_level.is_empty() {
                            let names =
                                kratos_remove_map(&effect.stack.watch, &effect.stack.remove_level);
                            if !names.is_empty() {
                                pending_detach.push(KratosAePendingDetach {
                                    target: id,
                                    names,
                                    marks: Vec::new(),
                                    skip_next: effect.stack.remove_skip_next,
                                    times: 1,
                                });
                                removed = true;
                            }
                        }
                        if !removed && effect.stack.remove_all {
                            pending_detach.push(KratosAePendingDetach {
                                target: id,
                                names: effect
                                    .stack
                                    .watch
                                    .iter()
                                    .map(|name| (name.clone(), -1))
                                    .collect(),
                                marks: Vec::new(),
                                skip_next: effect.stack.remove_skip_next,
                                times: 1,
                            });
                        }
                    }
                    let triggered = effect.stack.activation.triggered_times;
                    if triggered > 0 && count >= triggered {
                        state.instances[idx].ended = true;
                    }
                }
            }
        }
        if !state.instances[idx].ended && effect.count_trigger.activation.enabled {
            let watch = effect.count_trigger.watch.clone();
            if let Some(counter_idx) = state.counter_index(types, &watch) {
                for (action_idx, action) in &effect.count_trigger.actions {
                    let count_num = state.instances[counter_idx].counter_value.unwrap_or(0.0);
                    if !kratos_range_matches(count_num, action.range) {
                        continue;
                    }
                    let times = if action.trigger_num_times {
                        count_num as i32
                    } else {
                        1
                    }
                    .clamp(0, KRATOS_TRIGGER_REPEAT_CAP);
                    let current_source = state.instances[idx].source.entity;
                    let current_source_house = state.instances[idx].source.house;
                    let counter_source = state.instances[counter_idx].source.entity;
                    let counter_source_house = state.instances[counter_idx].source.house;
                    if action.num != 0.0 {
                        let from_id = match action.num_from {
                            crate::rules::kratos_attach_effect::KratosAeCounterWho::Me => Some(id),
                            crate::rules::kratos_attach_effect::KratosAeCounterWho::Source => {
                                current_source
                            }
                            crate::rules::kratos_attach_effect::KratosAeCounterWho::Counter => {
                                counter_source
                            }
                        };
                        let resolved = resolve_kratos_number(
                            action.num_type,
                            action.num,
                            entities,
                            interner,
                            rules,
                            from_id.unwrap_or(0),
                        );
                        modify_kratos_counter(
                            &mut state.instances[counter_idx],
                            action.action,
                            resolved,
                        );
                    }
                    if action.reset_num {
                        let counter_type = state.instances[counter_idx].type_index;
                        let counter_effect = &types[counter_type];
                        reset_kratos_counter(
                            &mut state.instances[counter_idx],
                            counter_effect,
                            entities,
                            interner,
                            rules,
                            id,
                        );
                    }
                    if !action.attach_effects.is_empty() {
                        let target = match action.attach_to {
                            crate::rules::kratos_attach_effect::KratosAeCounterWho::Me => Some(id),
                            crate::rules::kratos_attach_effect::KratosAeCounterWho::Source => {
                                current_source
                            }
                            crate::rules::kratos_attach_effect::KratosAeCounterWho::Counter => {
                                counter_source
                            }
                        };
                        if let Some(target) = target
                            && kratos_entity_alive(entities, target)
                        {
                            let (source_entity, source_house) = match action.attach_from {
                                crate::rules::kratos_attach_effect::KratosAeCounterWho::Me => {
                                    (None, None)
                                }
                                crate::rules::kratos_attach_effect::KratosAeCounterWho::Source => {
                                    (current_source, current_source_house)
                                }
                                crate::rules::kratos_attach_effect::KratosAeCounterWho::Counter => {
                                    (counter_source, counter_source_house)
                                }
                            };
                            pending_attach.push(KratosAePendingAttach {
                                target,
                                types: action.attach_effects.clone(),
                                chances: action.attach_chances.clone(),
                                ctx: KratosAeAttachContext {
                                    source_entity,
                                    source_house,
                                    from_passenger: state.instances[idx].from_passenger,
                                    from_warhead: false,
                                    warhead_location: [0; 3],
                                    ae_mode: state.instances[idx].ae_mode,
                                    once_check: false,
                                },
                                times,
                            });
                        }
                    }
                    if !action.remove_effects.is_empty()
                        || !action.remove_effects_with_marks.is_empty()
                    {
                        let target = match action.remove_who {
                            crate::rules::kratos_attach_effect::KratosAeCounterWho::Me => Some(id),
                            crate::rules::kratos_attach_effect::KratosAeCounterWho::Source => {
                                current_source
                            }
                            crate::rules::kratos_attach_effect::KratosAeCounterWho::Counter => {
                                counter_source
                            }
                        };
                        if let Some(target) = target
                            && entities.get(target).is_some()
                        {
                            let names = kratos_remove_map(
                                &action.remove_effects,
                                &action.remove_effects_level,
                            );
                            if !names.is_empty() || !action.remove_effects_with_marks.is_empty() {
                                pending_detach.push(KratosAePendingDetach {
                                    target,
                                    names,
                                    marks: action.remove_effects_with_marks.clone(),
                                    skip_next: action.remove_effects_skip_next,
                                    times,
                                });
                            }
                        }
                    }
                    if action.remove_counter {
                        state.instances[counter_idx].ended = true;
                        if counter_idx == idx {
                            state.instances[idx].ended = true;
                        }
                    }
                    if action.triggered_times > 0 {
                        let key = format!("ct:{action_idx}");
                        let count = state.instances[idx].bump_counter(&key);
                        if count >= action.triggered_times {
                            state.instances[idx].ended = true;
                            break;
                        }
                    }
                }
            }
        }
        if !state.instances[idx].ended && effect.ammo_trigger.activation.enabled {
            let ammo_value = entities
                .get(id)
                .and_then(|entity| entity.ammo())
                .map(|ammo| ammo.current())
                .unwrap_or(0);
            let max_ammo = entities
                .get(id)
                .and_then(|entity| interner.object_type(entity.type_ref(), rules))
                .map(|object| object.ammo)
                .unwrap_or(0);
            for (action_idx, action) in &effect.ammo_trigger.actions {
                if !kratos_range_matches(f64::from(ammo_value), action.range) {
                    continue;
                }
                let times = if action.trigger_num_times {
                    ammo_value
                } else {
                    1
                }
                .clamp(0, KRATOS_TRIGGER_REPEAT_CAP);
                let current_source = state.instances[idx].source.entity;
                let current_source_house = state.instances[idx].source.house;
                if action.num != 0.0 {
                    let from_id = match action.num_from {
                        crate::rules::kratos_attach_effect::KratosAeAmmoWho::Me => Some(id),
                        crate::rules::kratos_attach_effect::KratosAeAmmoWho::Source => {
                            current_source
                        }
                    };
                    let resolved = resolve_kratos_number(
                        action.num_type,
                        action.num,
                        entities,
                        interner,
                        rules,
                        from_id.unwrap_or(0),
                    );
                    if max_ammo > 0
                        && let Some(ammo) = entities.get_mut(id).and_then(|e| e.ammo_mut())
                    {
                        let kind = if action.reset_num {
                            KratosAeModifyAction::Init
                        } else {
                            action.action
                        };
                        let next = modify_kratos_ammo(ammo.current(), kind, resolved);
                        ammo.set_clamped_kratos(next, max_ammo);
                    }
                }
                if !action.attach_effects.is_empty() {
                    let target = match action.attach_to {
                        crate::rules::kratos_attach_effect::KratosAeAmmoWho::Me => Some(id),
                        crate::rules::kratos_attach_effect::KratosAeAmmoWho::Source => {
                            current_source
                        }
                    };
                    if let Some(target) = target
                        && kratos_entity_alive(entities, target)
                    {
                        let (source_entity, source_house) = match action.attach_from {
                            crate::rules::kratos_attach_effect::KratosAeAmmoWho::Me => (None, None),
                            crate::rules::kratos_attach_effect::KratosAeAmmoWho::Source => {
                                (current_source, current_source_house)
                            }
                        };
                        pending_attach.push(KratosAePendingAttach {
                            target,
                            types: action.attach_effects.clone(),
                            chances: action.attach_chances.clone(),
                            ctx: KratosAeAttachContext {
                                source_entity,
                                source_house,
                                from_passenger: state.instances[idx].from_passenger,
                                from_warhead: false,
                                warhead_location: [0; 3],
                                ae_mode: state.instances[idx].ae_mode,
                                once_check: false,
                            },
                            times,
                        });
                    }
                }
                if !action.remove_effects.is_empty() || !action.remove_effects_with_marks.is_empty()
                {
                    let target = match action.remove_who {
                        crate::rules::kratos_attach_effect::KratosAeAmmoWho::Me => Some(id),
                        crate::rules::kratos_attach_effect::KratosAeAmmoWho::Source => {
                            current_source
                        }
                    };
                    if let Some(target) = target
                        && entities.get(target).is_some()
                    {
                        let names =
                            kratos_remove_map(&action.remove_effects, &action.remove_effects_level);
                        if !names.is_empty() || !action.remove_effects_with_marks.is_empty() {
                            pending_detach.push(KratosAePendingDetach {
                                target,
                                names,
                                marks: action.remove_effects_with_marks.clone(),
                                skip_next: action.remove_effects_skip_next,
                                times,
                            });
                        }
                    }
                }
                if action.triggered_times > 0 {
                    let key = format!("at:{action_idx}");
                    let count = state.instances[idx].bump_counter(&key);
                    if count >= action.triggered_times {
                        state.instances[idx].ended = true;
                        break;
                    }
                }
            }
        }
        if !state.instances[idx].ended && effect.copy.activation.enabled {
            let delay = effect.copy.delay.max(1);
            let should_exec = if started_now {
                true
            } else {
                if state.instances[idx].copy_timer > 0 {
                    state.instances[idx].copy_timer -= 1;
                }
                state.instances[idx].copy_timer <= 0
            };
            if should_exec {
                let copy_source = state.instances[idx].source.entity;
                let from_object = if effect.copy.from
                    == crate::rules::kratos_attach_effect::KratosAeCopyFrom::Source
                {
                    copy_source
                } else {
                    Some(id)
                };
                if let Some(from_obj) = from_object
                    && kratos_entity_alive(entities, from_obj)
                {
                    let clues = if from_obj == id {
                        collect_clues_from_state(&state, types)
                    } else {
                        collect_live_ae_clues(entities, types, from_obj)
                    };
                    let mut list: Vec<KratosAeCopyClue> = clues
                        .into_iter()
                        .filter(|clue| copy_clue_allowed(&effect.copy.watch, clue))
                        .collect();
                    if effect.copy.discard_on_initial_source_dead {
                        list.retain(|clue| {
                            clue.source_entity
                                .is_some_and(|source| kratos_entity_alive(entities, source))
                        });
                    }
                    if !list.is_empty() {
                        if effect.copy.cut {
                            let mut names: Vec<(String, i32)> = Vec::new();
                            for clue in &list {
                                if clue.has_copy {
                                    continue;
                                }
                                if !names
                                    .iter()
                                    .any(|(name, _)| name.eq_ignore_ascii_case(&clue.name))
                                {
                                    names.push((clue.name.clone(), -1));
                                }
                            }
                            if !names.is_empty() {
                                pending_detach.push(KratosAePendingDetach {
                                    target: from_obj,
                                    names,
                                    marks: Vec::new(),
                                    skip_next: true,
                                    times: 1,
                                });
                            }
                        }
                        let all_items: Vec<usize> = (0..list.len()).collect();
                        let mut dispatches: Vec<(u64, Vec<usize>)> = Vec::new();
                        match effect.copy.attach_to {
                            crate::rules::kratos_attach_effect::KratosAeCopyAttachTo::Source => {
                                if let Some(source) = copy_source
                                    && kratos_entity_alive(entities, source)
                                {
                                    dispatches.push((source, all_items));
                                }
                            }
                            crate::rules::kratos_attach_effect::KratosAeCopyAttachTo::Target => {
                                dispatches.push((id, all_items));
                            }
                            crate::rules::kratos_attach_effect::KratosAeCopyAttachTo::InitialSource => {
                                let mut sources: Vec<u64> = Vec::new();
                                for clue in &list {
                                    if let Some(source) = clue.source_entity
                                        && kratos_entity_alive(entities, source)
                                        && !sources.contains(&source)
                                    {
                                        sources.push(source);
                                    }
                                }
                                for source in sources {
                                    dispatches.push((source, all_items.clone()));
                                }
                            }
                            crate::rules::kratos_attach_effect::KratosAeCopyAttachTo::Return => {
                                for (item, clue) in list.iter().enumerate() {
                                    let Some(source) = clue.source_entity else {
                                        continue;
                                    };
                                    if !kratos_entity_alive(entities, source) {
                                        continue;
                                    }
                                    if let Some(entry) = dispatches
                                        .iter_mut()
                                        .find(|(target, _)| *target == source)
                                    {
                                        entry.1.push(item);
                                    } else {
                                        dispatches.push((source, vec![item]));
                                    }
                                }
                            }
                        }
                        let mut has_attached = false;
                        for (target, items) in dispatches {
                            if !copy_target_allowed(
                                entities,
                                interner,
                                rules,
                                types,
                                &effect.copy.activation.filter,
                                target,
                                if target == id { Some(&state) } else { None },
                            ) {
                                continue;
                            }
                            for item in items {
                                let clue = &list[item];
                                let resolved = copy_resolve_source(
                                    effect.copy.attach_from,
                                    clue.source_entity,
                                    copy_source,
                                    id,
                                    entities,
                                );
                                pending_attach.push(KratosAePendingAttach {
                                    target,
                                    types: vec![clue.name.clone()],
                                    chances: Vec::new(),
                                    ctx: KratosAeAttachContext {
                                        source_entity: Some(resolved),
                                        source_house: entities
                                            .get(resolved)
                                            .map(|entity| entity.owner()),
                                        from_passenger: false,
                                        from_warhead: false,
                                        warhead_location: [0; 3],
                                        ae_mode: -1,
                                        once_check: false,
                                    },
                                    times: 1,
                                });
                                has_attached = true;
                            }
                        }
                        if has_attached {
                            let count = state.instances[idx].bump_counter("copy:exec");
                            let limit = effect.copy.activation.triggered_times;
                            if limit > 0 && count >= limit {
                                state.instances[idx].ended = true;
                            }
                        }
                    }
                }
                if !state.instances[idx].ended {
                    state.instances[idx].copy_timer = delay;
                }
            }
        }
        if !state.instances[idx].ended && effect.trace.activation.enabled {
            let delay = effect.trace.delay.max(1);
            let should_exec = if started_now {
                true
            } else {
                if state.instances[idx].trace_timer > 0 {
                    state.instances[idx].trace_timer -= 1;
                }
                state.instances[idx].trace_timer <= 0
            };
            if should_exec {
                let copy_source = state.instances[idx].source.entity;
                let mut has_attach = !effect.trace.attach_effects.is_empty();
                let has_remove_target = !effect.trace.remove_effects_target.is_empty()
                    || !effect.trace.remove_effects_target_marks.is_empty();
                let has_remove_source = !effect.trace.remove_effects_source.is_empty()
                    || !effect.trace.remove_effects_source_marks.is_empty();
                let mut has_remove_init = !effect.trace.remove_effects_initial_source.is_empty()
                    || !effect.trace.remove_effects_initial_source_marks.is_empty();
                if has_attach || has_remove_target || has_remove_source || has_remove_init {
                    let need_observe = has_attach || has_remove_init;
                    let mut observed = false;
                    let mut clues: Vec<KratosAeCopyClue> = Vec::new();
                    if need_observe {
                        let from_object = if effect.trace.from
                            == crate::rules::kratos_attach_effect::KratosAeCopyFrom::Source
                        {
                            copy_source
                        } else {
                            Some(id)
                        };
                        if let Some(from_obj) = from_object
                            && kratos_entity_alive(entities, from_obj)
                        {
                            clues = if from_obj == id {
                                collect_clues_from_state(&state, types)
                            } else {
                                collect_live_ae_clues(entities, types, from_obj)
                            };
                            observed = true;
                        }
                    }
                    if need_observe && !observed {
                        has_attach = false;
                        has_remove_init = false;
                    }
                    let skip_all =
                        need_observe && !observed && !has_remove_target && !has_remove_source;
                    let mut sources: Vec<u64> = Vec::new();
                    if observed {
                        let filtered: Vec<KratosAeCopyClue> = clues
                            .into_iter()
                            .filter(|clue| copy_clue_allowed(&effect.trace.watch, clue))
                            .collect();
                        clues = filtered;
                        for clue in &clues {
                            if let Some(source) = clue.source_entity
                                && kratos_entity_alive(entities, source)
                                && !sources.contains(&source)
                            {
                                sources.push(source);
                            }
                        }
                    }
                    if !skip_all {
                        let skip_next = effect.trace.remove_effects_skip_next;
                        if has_remove_target && kratos_entity_alive(entities, id) {
                            pending_detach.push(KratosAePendingDetach {
                                target: id,
                                names: effect
                                    .trace
                                    .remove_effects_target
                                    .iter()
                                    .map(|name| (name.clone(), -1))
                                    .collect(),
                                marks: effect.trace.remove_effects_target_marks.clone(),
                                skip_next,
                                times: 1,
                            });
                        }
                        if has_remove_source
                            && copy_source
                                .is_some_and(|source| kratos_entity_alive(entities, source))
                        {
                            pending_detach.push(KratosAePendingDetach {
                                target: copy_source.unwrap_or(id),
                                names: effect
                                    .trace
                                    .remove_effects_source
                                    .iter()
                                    .map(|name| (name.clone(), -1))
                                    .collect(),
                                marks: effect.trace.remove_effects_source_marks.clone(),
                                skip_next,
                                times: 1,
                            });
                        }
                        if has_remove_init && !sources.is_empty() {
                            for source in &sources {
                                if !kratos_entity_alive(entities, *source) {
                                    continue;
                                }
                                pending_detach.push(KratosAePendingDetach {
                                    target: *source,
                                    names: effect
                                        .trace
                                        .remove_effects_initial_source
                                        .iter()
                                        .map(|name| (name.clone(), -1))
                                        .collect(),
                                    marks: effect.trace.remove_effects_initial_source_marks.clone(),
                                    skip_next,
                                    times: 1,
                                });
                            }
                        }
                        let has_removed = has_remove_target
                            || has_remove_source
                            || (has_remove_init && !sources.is_empty());
                        if has_attach && observed {
                            let need_list = effect.trace.attach_to
                                == crate::rules::kratos_attach_effect::KratosAeCopyAttachTo::InitialSource
                                || effect.trace.attach_from
                                    == crate::rules::kratos_attach_effect::KratosAeCopyAttachFrom::InitialSource;
                            if need_list && sources.is_empty() {
                                has_attach = false;
                            }
                        }
                        let mut has_attached = false;
                        if has_attach && observed {
                            let targets: Vec<u64> = match effect.trace.attach_to {
                                crate::rules::kratos_attach_effect::KratosAeCopyAttachTo::Source => {
                                    copy_source
                                        .filter(|source| kratos_entity_alive(entities, *source))
                                        .into_iter()
                                        .collect()
                                }
                                crate::rules::kratos_attach_effect::KratosAeCopyAttachTo::Target => {
                                    vec![id]
                                }
                                crate::rules::kratos_attach_effect::KratosAeCopyAttachTo::InitialSource => {
                                    sources.clone()
                                }
                                crate::rules::kratos_attach_effect::KratosAeCopyAttachTo::Return => {
                                    Vec::new()
                                }
                            };
                            let per_source = effect.trace.attach_from
                                == crate::rules::kratos_attach_effect::KratosAeCopyAttachFrom::InitialSource;
                            let froms: Vec<u64> = if per_source {
                                sources.clone()
                            } else {
                                vec![copy_resolve_source(
                                    effect.trace.attach_from,
                                    None,
                                    copy_source,
                                    id,
                                    entities,
                                )]
                            };
                            for target in targets {
                                if !kratos_entity_alive(entities, target) {
                                    continue;
                                }
                                if !copy_target_allowed(
                                    entities,
                                    interner,
                                    rules,
                                    types,
                                    &effect.trace.activation.filter,
                                    target,
                                    if target == id { Some(&state) } else { None },
                                ) {
                                    continue;
                                }
                                for share in &froms {
                                    if per_source
                                        && effect.trace.discard_on_initial_source_dead
                                        && !kratos_entity_alive(entities, *share)
                                    {
                                        continue;
                                    }
                                    let resolved = if per_source {
                                        copy_resolve_source(
                                            crate::rules::kratos_attach_effect::KratosAeCopyAttachFrom::InitialSource,
                                            Some(*share),
                                            copy_source,
                                            id,
                                            entities,
                                        )
                                    } else {
                                        *share
                                    };
                                    pending_attach.push(KratosAePendingAttach {
                                        target,
                                        types: effect.trace.attach_effects.clone(),
                                        chances: Vec::new(),
                                        ctx: KratosAeAttachContext {
                                            source_entity: Some(resolved),
                                            source_house: entities
                                                .get(resolved)
                                                .map(|entity| entity.owner()),
                                            from_passenger: false,
                                            from_warhead: false,
                                            warhead_location: [0; 3],
                                            ae_mode: -1,
                                            once_check: false,
                                        },
                                        times: 1,
                                    });
                                    has_attached = true;
                                }
                            }
                        }
                        if has_attached || has_removed {
                            let count = state.instances[idx].bump_counter("trace:exec");
                            let limit = effect.trace.activation.triggered_times;
                            if limit > 0 && count >= limit {
                                state.instances[idx].ended = true;
                            }
                        }
                    }
                }
                if !state.instances[idx].ended {
                    state.instances[idx].trace_timer = delay;
                }
            }
        }
        if state.instances[idx].ended {
            if effect.residual.stand.enabled && state.instances[idx].stand_id.is_some() {
                actions.stand.push(KratosAeStandAction {
                    host: id,
                    instance: idx,
                    stand_id: state.instances[idx].stand_id,
                    kind: KratosAeStandActionKind::Remove {
                        explode: effect.residual.stand.explodes,
                    },
                    data: effect.residual.stand.clone(),
                    source: state.instances[idx].source,
                    receiver_own: effect.receiver_own,
                });
            }
            if let Some(original) = state.instances[idx].transform_original.take() {
                actions.transform.push(KratosAeTransformAction {
                    id,
                    type_name: original,
                });
            }
            if let Some(idle) = state.instances[idx].anims[0].take() {
                actions.animation.push(KratosAeAnimAction {
                    host: id,
                    kind: KratosAeAnimActionKind::Kill { anim_id: idle },
                });
            }
            if effect.animation.done.enabled && !effect.animation.done.type_name.is_empty() {
                if let Some(coord) = kratos_offset_world(
                    entities,
                    interner,
                    rules,
                    id,
                    &effect.animation.done.offset,
                    frame,
                ) {
                    actions.animation.push(KratosAeAnimAction {
                        host: id,
                        kind: KratosAeAnimActionKind::Spawn {
                            type_name: effect.animation.done.type_name.clone(),
                            coord,
                            slot: 3,
                            type_index: state.instances[idx].type_index,
                            visibility: 7,
                            translucent: false,
                        },
                    });
                }
            }
            names_to_delay.push((
                effect.name.clone(),
                random_range(rng, effect.random_delay, effect.delay),
            ));
            if !state.instances[idx].skip_next {
                next_to_attach.extend(effect.next.iter().cloned());
            }
        }
    }
    state.instances.retain(|instance| !instance.ended);
    for (name, delay) in names_to_delay {
        state.start_delay(&name, delay);
    }
    state.stats = fold_kratos_stats(&state, types);
    // `TechnoStatus::OnUpdate_BodySpin` (`BodySpin.cpp`): the last live,
    // enabled BodySpin module turns the body heading each frame.
    let body_spin = state.instances.iter().rev().find_map(|instance| {
        if !instance.started || instance.ended || instance.paused {
            return None;
        }
        let effect = types.get(instance.type_index)?;
        effect
            .body_spin
            .enabled()
            .then_some((effect.body_spin.speed, effect.body_spin.sweep_period))
    });
    if let Some((speed, period)) = body_spin
        && kratos_entity_alive(entities, id)
        && let Some((_, facing)) = entities.get_mut_with_body_facing(id)
    {
        let mut rad = i32::from(facing.current(frame));
        if period <= 0 {
            rad = (rad + speed).rem_euclid(65536);
        } else {
            rad = (rad + state.body_spin_time * speed).rem_euclid(65536);
            if state.body_spin_flip {
                state.body_spin_time += 1;
                if state.body_spin_time >= period {
                    state.body_spin_flip = false;
                }
            } else {
                state.body_spin_time -= 1;
                if state.body_spin_time <= -period {
                    state.body_spin_flip = true;
                }
            }
        }
        facing.snap(rad as u16, frame);
    }
    // `TechnoStatus::OnUpdate_TurretSpin` (`Status/TurretSpin.cpp`): the last
    // live TurretSpin module drives the barrel facing.
    let turret_spin = state.instances.iter().rev().find_map(|instance| {
        if !instance.started || instance.ended || instance.paused {
            return None;
        }
        let effect = types.get(instance.type_index)?;
        effect
            .turret_spin
            .enabled()
            .then_some((effect.turret_spin.speed, effect.turret_spin.sweep_period))
    });
    if let Some((speed, period)) = turret_spin
        && kratos_entity_alive(entities, id)
        && let Some(entity) = entities.get_mut(id)
        && let Some(facing) = entity.barrel_facing.as_mut()
    {
        let mut rad = i32::from(facing.current(frame));
        if period <= 0 {
            rad = (rad + speed).rem_euclid(65536);
        } else {
            rad = (rad + state.turret_spin_time * speed).rem_euclid(65536);
            if state.turret_spin_flip {
                state.turret_spin_time += 1;
                if state.turret_spin_time >= period {
                    state.turret_spin_flip = false;
                }
            } else {
                state.turret_spin_time -= 1;
                if state.turret_spin_time <= -period {
                    state.turret_spin_flip = true;
                }
            }
        }
        facing.snap(rad as u16, frame);
    }
    if kratos_entity_alive(entities, id) {
        kratos_mark_train_location(entities, interner, rules, id, frame, &mut state);
    }
    put_state(entities, id, state);
    for command in pending_attach {
        if command.times <= 0 {
            continue;
        }
        if entities.get(command.target).is_none() || !kratos_entity_alive(entities, command.target)
        {
            continue;
        }
        for _ in 0..command.times.min(KRATOS_TRIGGER_REPEAT_CAP) {
            attach_types(
                entities,
                interner,
                rng,
                command.target,
                &command.types,
                &command.chances,
                command.ctx,
                rules,
                gate,
            );
        }
    }
    for command in pending_detach {
        if command.times <= 0 || entities.get(command.target).is_none() {
            continue;
        }
        let mut target_state = entities
            .get_mut(command.target)
            .expect("target checked above")
            .take_kratos_attach_effects();
        for _ in 0..command.times.min(KRATOS_TRIGGER_REPEAT_CAP) {
            if !command.names.is_empty() {
                target_state.detach_by_names(types, &command.names, command.skip_next);
            }
            if !command.marks.is_empty() {
                target_state.detach_by_marks(types, &command.marks, command.skip_next);
            }
        }
        put_state(entities, command.target, target_state);
    }
    // `Next` attaches after the old instance is removed and the old state is
    // back on the entity, so group/delay checks see it.
    let source_house = entities.get(id).map(|entity| entity.owner());
    for name in next_to_attach {
        let ctx = KratosAeAttachContext {
            source_entity: None,
            source_house,
            ..Default::default()
        };
        attach_one(entities, interner, rng, id, &name, ctx, rules, gate);
    }
    actions
}

/// `AttachEffect::FeedbackAttach`: feedback of the fired weapon on its holder
/// (or on the holder's transport when `AttachToTransporter=true`).
pub(crate) fn feedback(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    holder: u64,
    weapon_id: &str,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &RuleSet,
    gate: KratosAeGate<'_>,
) {
    let Some(weapon) = rules.weapon(weapon_id) else {
        return;
    };
    let feedback = weapon.kratos_attach_effect.feedback.clone();
    if feedback.is_empty() {
        return;
    }
    if !entities
        .get_with_core(holder)
        .is_some_and(|(entity, core)| entity_alive(entity, &core))
    {
        return;
    }
    let in_transport = entities
        .get(holder)
        .and_then(|entity| entity.passenger_role().inside_transport_id());
    let outer = outermost_owner(entities, Some(holder)).unwrap_or(holder);
    let target = if in_transport.is_some() {
        outer
    } else {
        holder
    };
    let Some((type_id, category)) = entities.get(target).and_then(|entity| {
        let object_type = interner.object_type(entity.type_ref(), rules)?;
        Some((object_type.id.clone(), category_of(entity.category())))
    }) else {
        return;
    };
    let in_air = entities
        .get_with_core(target)
        .is_some_and(|(entity, core)| {
            crate::sim::movement::air_movement::current_fly_height(
                entity,
                core.status().on_bridge(),
                terrain,
            ) > 0
        });
    let holder_civilian = gate.houses.is_some_and(|houses| {
        entities
            .get(holder)
            .map(|entity| entity.owner())
            .is_some_and(|owner| {
                crate::sim::world::house_type_is_civilian(interner, houses, owner, rules)
            })
    });
    let types = rules.kratos_attach_effect_types().types();
    for group in feedback.values() {
        if !group.activation.enabled || group.attach_effects.is_empty() {
            continue;
        }
        if group.activation.deactive_when_civilian && holder_civilian {
            continue;
        }
        if !group
            .activation
            .filter
            .allows_techno_type(&type_id, category)
        {
            continue;
        }
        if !group.activation.filter.affect_in_air && in_air {
            continue;
        }
        let marks = entities
            .get(target)
            .map(|entity| entity.kratos_attach_effects().mark_names(types))
            .unwrap_or_default();
        if !group.activation.filter.allows_marks(&marks) {
            continue;
        }
        let ctx = KratosAeAttachContext::default();
        attach_types(
            entities,
            interner,
            rng,
            target,
            &group.attach_effects,
            &group.attach_chances,
            ctx,
            rules,
            gate,
        );
    }
}

fn reaction_warhead_on_mark(only: &[String], not: &[String], warhead_id: &str) -> bool {
    let has_white = !only.is_empty();
    let has_black = !not.is_empty();
    let mut mark = !has_white;
    if has_white && only.iter().any(|id| id.eq_ignore_ascii_case(warhead_id)) {
        mark = true;
    }
    if has_black && not.iter().any(|id| id.eq_ignore_ascii_case(warhead_id)) {
        mark = false;
    }
    mark
}

fn damage_exchange_ctx(
    from_attacker: bool,
    attacker_id: u64,
    source_house: Option<InternedId>,
) -> KratosAeAttachContext {
    if from_attacker {
        KratosAeAttachContext {
            source_entity: (attacker_id != 0).then_some(attacker_id),
            source_house,
            ..Default::default()
        }
    } else {
        KratosAeAttachContext::default()
    }
}

struct PendingDamageTrigger {
    target: u64,
    effects: Vec<String>,
    chances: Vec<f64>,
    ctx: KratosAeAttachContext,
}

fn damage_control_done(
    data: &KratosAeDamageControlEntity,
    instance: &KratosAeInstance,
    tick: i32,
) -> bool {
    if data.triggered_times <= 0 {
        return false;
    }
    let count = instance
        .counters
        .get("damage_control_count")
        .copied()
        .unwrap_or(0);
    let frame = instance
        .counters
        .get("damage_control_frame")
        .copied()
        .unwrap_or(-1);
    if data.infinite_times_per_frame && frame == tick {
        return false;
    }
    count >= data.triggered_times
}

fn damage_control_usable(
    data: &KratosAeDamageControlEntity,
    instance: &KratosAeInstance,
    tick: i32,
    warhead_id: &str,
    rng: &mut SimRng,
) -> bool {
    if !instance.started || instance.ended || !data.enabled {
        return false;
    }
    if data.mode == KratosAeDamageReactionMode::None {
        return false;
    }
    if damage_control_done(data, instance, tick) {
        return false;
    }
    let frame = instance
        .counters
        .get("damage_control_frame")
        .copied()
        .unwrap_or(-1);
    let same_frame = data.infinite_times_per_frame && frame == tick;
    if !same_frame {
        let ready = instance
            .counters
            .get("damage_control_ready")
            .copied()
            .unwrap_or(0);
        if ready > tick {
            return false;
        }
    }
    if !reaction_warhead_on_mark(
        &data.only_reaction_warheads,
        &data.not_reaction_warheads,
        warhead_id,
    ) {
        return false;
    }
    kratos_bingo(rng, data.chance)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KratosAeDamageAnimRequest {
    pub anim: String,
    pub flh: [i32; 3],
}

fn kratos_anim_type_exists(rules: &RuleSet, name: &str) -> bool {
    crate::util::native_string::with_ascii_uppercase(name, |canonical| {
        rules.anim_type_names.contains(canonical)
            || rules.art().anim_runtime_config(canonical).is_some()
    })
}

#[allow(clippy::too_many_arguments)]
fn kratos_damage_schedule_anim(
    rules: &RuleSet,
    anim: &str,
    flh: [i32; 3],
    anim_delay: i32,
    instance: &mut KratosAeInstance,
    ready_key: &str,
    tick: i32,
    requests: &mut Vec<KratosAeDamageAnimRequest>,
) {
    if anim.is_empty() || !kratos_anim_type_exists(rules, anim) {
        return;
    }
    let ready = instance
        .counters
        .get(ready_key)
        .copied()
        .unwrap_or(i32::MIN);
    if tick < ready {
        return;
    }
    requests.push(KratosAeDamageAnimRequest {
        anim: anim.to_owned(),
        flh,
    });
    instance
        .counters
        .insert(ready_key.to_owned(), tick.saturating_add(anim_delay.max(0)));
}

fn damage_control_trigger(
    data: &KratosAeDamageControlEntity,
    instance: &mut KratosAeInstance,
    tick: i32,
    pending: &mut Vec<PendingDamageTrigger>,
    target_id: u64,
    attacker_id: u64,
    source_house: Option<InternedId>,
    rules: &RuleSet,
    anims: &mut Vec<KratosAeDamageAnimRequest>,
) {
    let frame = tick;
    let last = instance
        .counters
        .get("damage_control_frame")
        .copied()
        .unwrap_or(-1);
    let mut count = instance
        .counters
        .get("damage_control_count")
        .copied()
        .unwrap_or(0);
    if !data.infinite_times_per_frame || last != frame {
        count += 1;
        instance
            .counters
            .insert("damage_control_count".to_owned(), count);
        instance
            .counters
            .insert("damage_control_frame".to_owned(), frame);
        instance.counters.insert(
            "damage_control_ready".to_owned(),
            tick.saturating_add(data.delay),
        );
        if data.active_once || (data.triggered_times > 0 && count >= data.triggered_times) {
            instance.ended = true;
        }
    }
    let attach_frame = instance
        .counters
        .get("damage_control_attach_frame")
        .copied()
        .unwrap_or(-1);
    if (!data.infinite_attach_per_frame || attach_frame != frame)
        && !data.triggered_attach_effects.is_empty()
    {
        instance
            .counters
            .insert("damage_control_attach_frame".to_owned(), frame);
        pending.push(PendingDamageTrigger {
            target: target_id,
            effects: data.triggered_attach_effects.clone(),
            chances: data.triggered_attach_chances.clone(),
            ctx: damage_exchange_ctx(
                data.triggered_attach_from_attacker,
                attacker_id,
                source_house,
            ),
        });
    }
    kratos_damage_schedule_anim(
        rules,
        &data.anim,
        data.anim_flh,
        data.anim_delay,
        instance,
        "damage_control_anim_ready",
        tick,
        anims,
    );
}

fn damage_control_compare(compare: KratosAeFortitudeCompare, damage: i32, value: i32) -> bool {
    match compare {
        KratosAeFortitudeCompare::Eq => damage == value,
        KratosAeFortitudeCompare::Ne => damage != value,
        KratosAeFortitudeCompare::Gt => damage > value,
        KratosAeFortitudeCompare::Lt => damage < value,
        KratosAeFortitudeCompare::Ge => damage >= value,
        KratosAeFortitudeCompare::Le => damage <= value,
    }
}

fn sync_kratos_veterancy_counters(
    effect: &crate::rules::kratos_attach_effect::KratosAeType,
    instance: &mut KratosAeInstance,
    elite: bool,
) {
    if effect.damage_reaction.enabled() {
        let selected = if elite {
            effect
                .damage_reaction
                .elite_data
                .as_deref()
                .unwrap_or(&effect.damage_reaction)
        } else {
            &effect.damage_reaction
        };
        if let Some(previous) = instance.counters.get("damage_reaction_elite").copied() {
            if (previous != 0) != elite && selected.reset_times {
                instance
                    .counters
                    .insert("damage_reaction_count".to_owned(), 0);
            }
        }
        instance
            .counters
            .insert("damage_reaction_elite".to_owned(), i32::from(elite));
    }
    if effect.damage_control.enabled() {
        let selected = selected_damage_control(&effect.damage_control, elite);
        if let Some(previous) = instance.counters.get("damage_control_elite").copied() {
            if (previous != 0) != elite && selected.reset_times {
                instance
                    .counters
                    .insert("damage_control_count".to_owned(), 0);
            }
        }
        instance
            .counters
            .insert("damage_control_elite".to_owned(), i32::from(elite));
    }
}

fn selected_damage_control<'a>(
    control: &'a crate::rules::kratos_attach_effect::KratosAeDamageControl,
    elite: bool,
) -> &'a crate::rules::kratos_attach_effect::KratosAeDamageControlEntity {
    if elite && control.elite_data.enabled {
        &control.elite_data
    } else {
        &control.data
    }
}

fn kratos_real_damage(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    target_id: u64,
    damage: i32,
    warhead: Option<&crate::rules::warhead_type::WarheadType>,
    distance_leptons: i32,
    scenario_no_damage: bool,
) -> i32 {
    let Some(warhead) = warhead else {
        return damage;
    };
    let armor = entities
        .get(target_id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| object.armor_id())
        .unwrap_or(crate::rules::armor::ArmorId::NONE);
    let multiplier = warhead.interaction(armor).multiplier();
    let magnitude = damage.saturating_abs();
    let total = crate::sim::combat::damage::kernel::apply_warhead_damage(
        magnitude,
        warhead.cell_spread_f64,
        warhead.percent_at_max_f64,
        multiplier,
        distance_leptons,
        scenario_no_damage,
        rules.combat_damage.max_damage,
    );
    if damage < 0 { -total } else { total }
}

/// Kratos `DamageReactionState::OnReceiveDamage` and
/// `DamageControlState::OnReceiveDamage`: rewrite the incoming damage packet
/// before armor/verses resolution. Returns the surviving incoming damage.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_incoming_damage_reaction(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    rules: &RuleSet,
    target_id: u64,
    mut damage: i32,
    warhead_id: &str,
    warhead: Option<&crate::rules::warhead_type::WarheadType>,
    distance_leptons: i32,
    scenario_no_damage: bool,
    attacker_id: u64,
    source_house: Option<InternedId>,
    ignore_defenses: bool,
    tick: u64,
    gate: KratosAeGate<'_>,
) -> (i32, Vec<KratosAeDamageAnimRequest>) {
    if !rules.kratos() || damage == 0 || ignore_defenses || entities.get(target_id).is_none() {
        return (damage, Vec::new());
    }
    let mut anims: Vec<KratosAeDamageAnimRequest> = Vec::new();
    let host_elite = entities
        .get(target_id)
        .is_some_and(crate::sim::combat::gattling::is_elite);
    let tick = tick.min(i32::MAX as u64) as i32;
    let types = rules.kratos_attach_effect_types().types();
    let mut state = entities
        .get_mut(target_id)
        .expect("target checked above")
        .take_kratos_attach_effects();
    let mut pending: Vec<PendingDamageTrigger> = Vec::new();
    let health_now = |entities: &EntityStore| {
        entities
            .health(target_id)
            .map(|health| health.current())
            .unwrap_or(i32::MAX)
    };

    // Legacy `DamageReaction` segments in attachment order.
    for index in 0..state.instances.len() {
        let Some(effect) = types.get(state.instances[index].type_index).map(|effect| {
            if host_elite {
                effect
                    .damage_reaction
                    .elite_data
                    .as_deref()
                    .unwrap_or(&effect.damage_reaction)
                    .clone()
            } else {
                effect.damage_reaction.clone()
            }
        }) else {
            continue;
        };
        if !effect.entity_enabled() {
            continue;
        }
        let instance = &mut state.instances[index];
        if !instance.started || instance.ended {
            continue;
        }
        let count = instance
            .counters
            .get("damage_reaction_count")
            .copied()
            .unwrap_or(0);
        if effect.triggered_times > 0 && count >= effect.triggered_times {
            continue;
        }
        let ready = instance
            .counters
            .get("damage_reaction_ready")
            .copied()
            .unwrap_or(0);
        if ready > tick {
            continue;
        }
        if !reaction_warhead_on_mark(
            &effect.only_reaction_warheads,
            &effect.not_reaction_warheads,
            warhead_id,
        ) {
            continue;
        }
        if !kratos_bingo(rng, effect.chance) {
            continue;
        }
        let mut action = false;
        match effect.mode {
            KratosAeDamageReactionMode::Reduce => {
                damage = (f64::from(damage) * effect.reduce_percent) as i32;
                action = true;
            }
            KratosAeDamageReactionMode::Fortitude => {
                if damage > effect.max_damage {
                    damage = effect.max_damage;
                    action = true;
                }
            }
            KratosAeDamageReactionMode::Prevent => {
                if damage > 0 {
                    let real = kratos_real_damage(
                        entities,
                        interner,
                        rules,
                        target_id,
                        damage,
                        warhead,
                        distance_leptons,
                        scenario_no_damage,
                    );
                    if real >= health_now(entities) {
                        damage = 0;
                        action = true;
                    }
                }
            }
            KratosAeDamageReactionMode::Evasion => {
                damage = 0;
                action = true;
            }
            KratosAeDamageReactionMode::None => {}
        }
        if !action {
            continue;
        }
        let next_count = count + 1;
        instance
            .counters
            .insert("damage_reaction_count".to_owned(), next_count);
        instance.counters.insert(
            "damage_reaction_ready".to_owned(),
            tick.saturating_add(effect.delay),
        );
        if effect.active_once
            || (effect.triggered_times > 0 && next_count >= effect.triggered_times)
        {
            instance.ended = true;
        }
        kratos_damage_schedule_anim(
            rules,
            &effect.anim,
            effect.anim_flh,
            effect.anim_delay,
            instance,
            "damage_reaction_anim_ready",
            tick,
            &mut anims,
        );
        if !effect.triggered_attach_effects.is_empty() {
            pending.push(PendingDamageTrigger {
                target: target_id,
                effects: effect.triggered_attach_effects.clone(),
                chances: effect.triggered_attach_chances.clone(),
                ctx: damage_exchange_ctx(
                    effect.triggered_attach_from_attacker,
                    attacker_id,
                    source_house,
                ),
            });
        }
    }

    // `DamageControl`: evasion phase, then modifiers by priority, then
    // prevents in attachment order.
    if state.instances.iter().any(|instance| {
        types
            .get(instance.type_index)
            .is_some_and(|effect| effect.damage_control.enabled())
    }) {
        let mut evasion_candidates: Vec<(i32, usize)> = Vec::new();
        let mut modifier_candidates: Vec<(i32, usize)> = Vec::new();
        let mut prevent_candidates: Vec<usize> = Vec::new();
        for index in 0..state.instances.len() {
            let Some(effect) = types.get(state.instances[index].type_index) else {
                continue;
            };
            let control = &effect.damage_control;
            let data = selected_damage_control(control, host_elite);
            if !data.enabled {
                continue;
            }
            match data.mode {
                KratosAeDamageReactionMode::Evasion => {
                    evasion_candidates.push((data.priority, index));
                }
                KratosAeDamageReactionMode::Reduce | KratosAeDamageReactionMode::Fortitude => {
                    modifier_candidates.push((data.priority, index));
                }
                KratosAeDamageReactionMode::Prevent => prevent_candidates.push(index),
                KratosAeDamageReactionMode::None => {}
            }
        }
        let filter_priority = |mut candidates: Vec<(i32, usize)>, keep_comparer: bool| {
            candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            let mut result = Vec::new();
            let mut i = 0;
            while i < candidates.len() {
                let priority = candidates[i].0;
                let mut j = i;
                while j < candidates.len() && candidates[j].0 == priority {
                    j += 1;
                }
                let is_comparer = |index: usize| {
                    types
                        .get(state.instances[index].type_index)
                        .and_then(|effect| {
                            let control = &effect.damage_control;
                            let data = selected_damage_control(control, host_elite);
                            data.enabled.then_some(
                                keep_comparer
                                    && data.mode == KratosAeDamageReactionMode::Fortitude
                                    && data.fortitude_action == KratosAeFortitudeAction::None,
                            )
                        })
                        .unwrap_or(false)
                };
                let mut winner: Option<usize> = None;
                for k in i..j {
                    let index = candidates[k].1;
                    if !is_comparer(index) {
                        winner = Some(index);
                    }
                }
                for k in i..j {
                    let index = candidates[k].1;
                    if is_comparer(index) || winner == Some(index) {
                        result.push(index);
                    }
                }
                i = j;
            }
            result
        };
        let evasion_order = filter_priority(evasion_candidates, false);
        let modifier_order = filter_priority(modifier_candidates, true);

        // Phase 1: evasion (positive incoming damage only).
        if damage > 0 {
            let mut dodge_rate = 0.0f64;
            let mut hits: Vec<usize> = Vec::new();
            for index in evasion_order {
                let Some(effect) = types.get(state.instances[index].type_index) else {
                    continue;
                };
                let control = &effect.damage_control;
                let data = selected_damage_control(control, host_elite);
                if !damage_control_usable(data, &state.instances[index], tick, warhead_id, rng) {
                    continue;
                }
                hits.push(index);
                if data.dodge_stack == crate::rules::kratos_attach_effect::KratosAeDodgeStack::Mul {
                    dodge_rate = 1.0 - (1.0 - dodge_rate) * (1.0 - data.dodge_rate);
                } else {
                    dodge_rate += data.dodge_rate;
                }
            }
            if !hits.is_empty() && kratos_bingo(rng, dodge_rate) {
                for index in hits {
                    let Some(effect) = types.get(state.instances[index].type_index) else {
                        continue;
                    };
                    let control = &effect.damage_control;
                    let data = selected_damage_control(control, host_elite);
                    damage_control_trigger(
                        data,
                        &mut state.instances[index],
                        tick,
                        &mut pending,
                        target_id,
                        attacker_id,
                        source_house,
                        rules,
                        &mut anims,
                    );
                }
                put_state(entities, target_id, state);
                for trigger in pending {
                    attach_types(
                        entities,
                        interner,
                        rng,
                        trigger.target,
                        &trigger.effects,
                        &trigger.chances,
                        trigger.ctx,
                        rules,
                        gate,
                    );
                }
                return (0, anims);
            }
        }

        // Phase 2: reduce / fortitude modifiers.
        let mut exit = false;
        for index in modifier_order {
            let Some(effect) = types.get(state.instances[index].type_index) else {
                continue;
            };
            let control = &effect.damage_control;
            let data = selected_damage_control(control, host_elite);
            if !damage_control_usable(data, &state.instances[index], tick, warhead_id, rng) {
                continue;
            }
            let triggered = match data.mode {
                KratosAeDamageReactionMode::Reduce => {
                    if damage > 0 {
                        damage = (damage - data.damage_value).max(0);
                        true
                    } else {
                        false
                    }
                }
                KratosAeDamageReactionMode::Fortitude => {
                    if damage_control_compare(data.fortitude_compare, damage, data.damage_value) {
                        match data.fortitude_action {
                            KratosAeFortitudeAction::Set => {
                                damage = data.fortitude_target;
                            }
                            KratosAeFortitudeAction::Discard => {
                                damage = 0;
                                exit = true;
                            }
                            KratosAeFortitudeAction::None => {}
                        }
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            };
            if triggered {
                damage_control_trigger(
                    data,
                    &mut state.instances[index],
                    tick,
                    &mut pending,
                    target_id,
                    attacker_id,
                    source_house,
                    rules,
                    &mut anims,
                );
            }
            if exit {
                break;
            }
        }

        // Phase 3: prevent lethal damage in attachment order.
        if !exit {
            for index in prevent_candidates {
                let Some(effect) = types.get(state.instances[index].type_index) else {
                    continue;
                };
                let control = &effect.damage_control;
                let data = selected_damage_control(control, host_elite);
                if !damage_control_usable(data, &state.instances[index], tick, warhead_id, rng) {
                    continue;
                }
                if damage <= 0 {
                    continue;
                }
                let real = kratos_real_damage(
                    entities,
                    interner,
                    rules,
                    target_id,
                    damage,
                    warhead,
                    distance_leptons,
                    scenario_no_damage,
                );
                if real < health_now(entities) {
                    continue;
                }
                damage_control_trigger(
                    data,
                    &mut state.instances[index],
                    tick,
                    &mut pending,
                    target_id,
                    attacker_id,
                    source_house,
                    rules,
                    &mut anims,
                );
                damage = 0;
                if data.i_must_regroup_my_forces
                    && let Some(health) = entities.health_mut(target_id)
                {
                    health.set(1);
                }
            }
        }
    }

    put_state(entities, target_id, state);
    for trigger in pending {
        attach_types(
            entities,
            interner,
            rng,
            trigger.target,
            &trigger.effects,
            &trigger.chances,
            trigger.ctx,
            rules,
            gate,
        );
    }
    if damage < 0 {
        // Upstream turns a negative fortitude result into a direct heal and
        // leaves the damage packet at zero.
        let heal = i64::from(-(i64::from(damage).min(0)));
        let strength = entities
            .get(target_id)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            .map(|object| i64::from(object.strength))
            .unwrap_or(i64::MAX);
        if let Some(health) = entities.health_mut(target_id) {
            let next = (i64::from(health.current()) + heal).min(strength);
            health.set(next.min(i64::from(i32::MAX)) as i32);
        }
        damage = 0;
    }
    (damage, anims)
}

/// Kratos `CounterEffect` / `AmmoEffect` `OnReceiveDamageReal`: consume the
/// counter/ammo pool on the target's live instances. `HitPoint` reactions only
/// consume the pool; `Shield` reactions also replace the packet.
pub(crate) fn apply_damage_reaction(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    target_id: u64,
    mut damage: i32,
    warhead_id: &str,
) -> i32 {
    if !rules.kratos() || entities.get(target_id).is_none() {
        return damage;
    }
    let types = rules.kratos_attach_effect_types().types();
    let mut state = entities
        .get_mut(target_id)
        .expect("target checked above")
        .take_kratos_attach_effects();
    for instance in &mut state.instances {
        if !instance.started || instance.ended {
            continue;
        }
        let Some(effect) = types.get(instance.type_index) else {
            continue;
        };
        if effect.counter.activation.enabled
            && effect.counter.reaction_mode != KratosAeReactionMode::Normal
            && effect.counter.reaction.warhead_on_mark(warhead_id)
        {
            let reaction = &effect.counter.reaction;
            let remaining = if damage <= 0 {
                0
            } else if reaction.protect <= 0.0 || reaction.percent <= 0.0 {
                damage
            } else {
                let mut damage_to_protect = damage;
                if reaction.limit > 0 && damage_to_protect > reaction.limit {
                    damage_to_protect = reaction.limit;
                }
                let protected_part = f64::from(damage_to_protect) * reaction.protect;
                let required_count = protected_part * reaction.percent;
                let count_num = instance.counter_value.unwrap_or(0.0);
                let actual_used = count_num.min(required_count);
                modify_kratos_counter(instance, KratosAeModifyAction::Sub, actual_used);
                let actual_protected = actual_used / reaction.percent;
                let int_protected = actual_protected.round() as i32;
                (damage - int_protected).max(0)
            };
            if effect.counter.reaction_mode == KratosAeReactionMode::Shield {
                damage = remaining;
            }
        }
        if effect.ammo.activation.enabled
            && effect.ammo.reaction_mode != KratosAeReactionMode::Normal
            && effect.ammo.reaction.warhead_on_mark(warhead_id)
        {
            let reaction = &effect.ammo.reaction;
            let remaining = if damage <= 0 {
                0
            } else if reaction.protect <= 0.0 || reaction.percent <= 0.0 {
                damage
            } else {
                let mut damage_to_protect = damage;
                if reaction.limit > 0 && damage_to_protect > reaction.limit {
                    damage_to_protect = reaction.limit;
                }
                let protected_part = f64::from(damage_to_protect) * reaction.protect;
                let required_count = protected_part * reaction.percent;
                let max_ammo = entities
                    .get(target_id)
                    .and_then(|entity| interner.object_type(entity.type_ref(), rules))
                    .map(|object| object.ammo)
                    .unwrap_or(0);
                let current_ammo = entities
                    .get(target_id)
                    .and_then(|entity| entity.ammo())
                    .map(|ammo| ammo.current())
                    .unwrap_or(0);
                let mut actual_used = required_count.ceil() as i32;
                if actual_used < 1 {
                    actual_used = 1;
                }
                actual_used = actual_used.min(current_ammo);
                if max_ammo > 0
                    && let Some(ammo) = entities.get_mut(target_id).and_then(|e| e.ammo_mut())
                {
                    let next = ammo.current().wrapping_sub(actual_used);
                    ammo.set_clamped_kratos(next, max_ammo);
                }
                let actual_protected = actual_used as f64 / reaction.percent;
                let int_protected = actual_protected.round() as i32;
                (damage - int_protected).max(0)
            };
            if effect.ammo.reaction_mode == KratosAeReactionMode::Shield {
                damage = remaining;
            }
        }
    }
    put_state(entities, target_id, state);
    damage
}

fn kratos_bingo(rng: &mut SimRng, chance: f64) -> bool {
    chance > 0.0 && (chance >= 1.0 || chance >= f64::from(rng.next_u32() % 1_000_000) / 1_000_000.0)
}

/// `MathEx.h MakeTargetPad` + `Hit`: weights default to 1, the range is
/// inclusive on `0..=sum`, and a roll at `sum` leaves index 0.
fn kratos_weighted_pick(rng: &mut SimRng, weights: &[i32], count: usize) -> usize {
    if count <= 1 {
        return 0;
    }
    let mut total = 0i64;
    let mut resolved = Vec::with_capacity(count);
    for index in 0..count {
        let weight = weights
            .get(index)
            .copied()
            .filter(|weight| *weight > 0)
            .map(i64::from)
            .unwrap_or(1);
        resolved.push(weight);
        total += weight;
    }
    let max_value = total.min(i64::from(i32::MAX)) as i32;
    let roll = i64::from(rng.next_range_i32_inclusive(0, max_value));
    let mut cursor = 0i64;
    for (index, weight) in resolved.into_iter().enumerate() {
        let next = cursor + weight;
        if roll >= cursor && roll < next {
            return index;
        }
        cursor = next;
    }
    0
}

/// `TechnoStatus::OnReceiveDamageEnd_Vampire` (`Vampire.cpp:8..44`):
/// every live `Vampire` AE on the attacker rolls its chance and heals the
/// attacker for `-(realDamage * Percent)`. The count ends the instance.
/// A reflected `TakeDamage` that the receiver queues as a direct follow-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RevengeReflection {
    pub target_id: u64,
    pub damage: i32,
    pub source_house: Option<InternedId>,
}

/// `RevengeEffect::OnReceiveDamageEnd` (`RevengeEffect.cpp:162..172`) fires
/// the revenger's own weapon slot or its custom `Types` list at the revenge
/// target through `AttachFire::FireCustomWeapon`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RevengeShot {
    pub shooter_id: u64,
    pub target_id: u64,
    pub weapon_index: i32,
    pub custom_weapon: Option<String>,
}

fn marks_of_entity(entities: &mut EntityStore, id: u64, types: &[KratosAeType]) -> Vec<String> {
    let Some(entity) = entities.get_mut(id) else {
        return Vec::new();
    };
    let state = entity.take_kratos_attach_effects();
    let marks = state.mark_names(types);
    put_state(entities, id, state);
    marks
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_revenge_on_damage(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    rules: &RuleSet,
    target_id: u64,
    real_damage: i32,
    warhead_id: &str,
    attacker_id: u64,
    ignore_defenses: bool,
    lethal: bool,
    tick: u64,
    houses: &Houses,
    alliances: &HouseAlliances,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    gate: KratosAeGate<'_>,
) -> (i32, Vec<RevengeReflection>, Vec<RevengeShot>) {
    if !rules.kratos() || real_damage <= 0 || !kratos_entity_alive(entities, target_id) {
        return (real_damage, Vec::new(), Vec::new());
    }
    let Some(target_house) = entities.get(target_id).map(|entity| entity.owner()) else {
        return (real_damage, Vec::new(), Vec::new());
    };
    let types = rules.kratos_attach_effect_types().types();
    let target_marks = {
        let state = entities
            .get_mut(target_id)
            .expect("target checked")
            .take_kratos_attach_effects();
        let marks = state.mark_names(types);
        put_state(entities, target_id, state);
        marks
    };
    let target_civilian =
        crate::sim::world::house_type_is_civilian(interner, houses, target_house, rules);
    let attacker_valid = attacker_id != 0 && kratos_entity_alive(entities, attacker_id);
    let tick = tick.min(i32::MAX as u64) as i32;
    let mut state = entities
        .get_mut(target_id)
        .expect("target checked")
        .take_kratos_attach_effects();
    let mut reflected: Vec<RevengeReflection> = Vec::new();
    let mut shots: Vec<RevengeShot> = Vec::new();
    let mut attachments: Vec<(u64, Vec<String>, Vec<f64>, KratosAeAttachContext)> = Vec::new();
    let mut new_damage = real_damage;
    for index in 0..state.instances.len() {
        let Some(effect) = types
            .get(state.instances[index].type_index)
            .map(|effect| effect.revenge.clone())
        else {
            continue;
        };
        if !effect.enabled() {
            continue;
        }
        let instance = &mut state.instances[index];
        if !instance.started || instance.ended {
            continue;
        }
        if effect.active_once {
            match instance.counters.get("revenge:frame").copied() {
                None => {
                    instance.counters.insert("revenge:frame".to_owned(), tick);
                }
                Some(frame) if frame != tick => {
                    instance.ended = true;
                    continue;
                }
                Some(_) => {}
            }
        }
        if !reaction_warhead_on_mark(
            &effect.only_reaction_warheads,
            &effect.not_reaction_warheads,
            warhead_id,
        ) {
            continue;
        }
        if effect.activation.deactive_when_civilian && target_civilian {
            continue;
        }
        let (revenger_id, revenger_house) = if effect.from_source {
            let Some(source_id) = instance.source.entity else {
                instance.ended = true;
                continue;
            };
            if !kratos_entity_alive(entities, source_id) {
                instance.ended = true;
                continue;
            }
            let house = instance.source.house.or_else(|| {
                entities
                    .get(source_id)
                    .map(|entity| entity.owner())
                    .filter(|_| kratos_entity_alive(entities, source_id))
            });
            (Some(source_id), house)
        } else {
            (Some(target_id), Some(target_house))
        };
        let revenge_target = if effect.to_source {
            instance
                .source
                .entity
                .filter(|id| kratos_entity_alive(entities, *id))
        } else {
            attacker_valid.then_some(attacker_id)
        };
        if !kratos_bingo(rng, effect.chance) {
            continue;
        }
        if !ignore_defenses {
            if effect.damage_self_percent != 1.0 {
                new_damage = (f64::from(real_damage) * effect.damage_self_percent) as i32;
            }
            if effect.damage_source_percent != 0.0
                && let Some(source_id) = instance.source.entity
                && kratos_entity_alive(entities, source_id)
            {
                let amount = (f64::from(real_damage) * effect.damage_source_percent) as i32;
                if amount != 0 {
                    reflected.push(RevengeReflection {
                        target_id: source_id,
                        damage: amount,
                        source_house: revenger_house,
                    });
                }
            }
            if effect.damage_enemy_percent != 0.0
                && let Some(revenge_target_id) = revenge_target
            {
                let amount = (f64::from(real_damage) * effect.damage_enemy_percent) as i32;
                if amount != 0 && revenge_target_id != target_id {
                    reflected.push(RevengeReflection {
                        target_id: revenge_target_id,
                        damage: amount,
                        source_house: revenger_house,
                    });
                }
            }
        }
        if effect.realtime || lethal {
            let count = instance.bump_counter("revenge:trigger");
            if effect.active_once || (effect.triggered_times > 0 && count >= effect.triggered_times)
            {
                instance.ended = true;
            }
            if let Some(revenge_target_id) = revenge_target
                && (!effect.attach_effects.is_empty()
                    || !effect.types.is_empty()
                    || (effect.weapon_index >= 0 && revenger_id.is_some()))
            {
                let revenger_house = revenger_house.unwrap_or(target_house);
                let Some(revenge_target_house) =
                    entities.get(revenge_target_id).map(|entity| entity.owner())
                else {
                    continue;
                };
                let civilian = crate::sim::world::house_type_is_civilian(
                    interner,
                    houses,
                    revenge_target_house,
                    rules,
                );
                let same_house = revenger_house == revenge_target_house;
                let allied = alliances.is_allied(interner, revenger_house, revenge_target_house);
                let target_in_air = entities.get(revenge_target_id).is_some_and(|entity| {
                    let coord =
                        crate::sim::movement::ground_pose::position_world_coord(&entity.position);
                    let cells =
                        terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                    let height = crate::sim::movement::air_movement::object_height_in_query(
                        coord,
                        false,
                        cells.as_ref(),
                    );
                    crate::sim::movement::air_movement::object_flight_predicate(
                        true,
                        || height,
                        true,
                    )
                });
                if !effect.activation.filter.affect_in_air && target_in_air {
                    continue;
                }
                if !effect.activation.filter.allows_house(
                    Some(revenger_house.index()),
                    Some(revenge_target_house.index()),
                    same_house,
                    allied,
                    civilian,
                ) {
                    continue;
                }
                let Some((target_type_id, target_category)) = entities
                    .get(revenge_target_id)
                    .and_then(|entity| interner.object_type(entity.type_ref(), rules))
                    .map(|object| {
                        (
                            object.id.clone(),
                            category_of(
                                entities
                                    .get(revenge_target_id)
                                    .expect("target checked")
                                    .category(),
                            ),
                        )
                    })
                else {
                    continue;
                };
                let target_marks = if revenge_target_id == target_id {
                    target_marks.clone()
                } else {
                    marks_of_entity(entities, revenge_target_id, types)
                };
                if !effect
                    .activation
                    .filter
                    .allows_techno_type(&target_type_id, target_category)
                    || !effect.activation.filter.allows_marks(&target_marks)
                {
                    continue;
                }
                if let Some(shooter_id) = revenger_id {
                    for weapon_name in &effect.types {
                        if weapon_name.is_empty() || weapon_name.eq_ignore_ascii_case("none") {
                            continue;
                        }
                        shots.push(RevengeShot {
                            shooter_id,
                            target_id: revenge_target_id,
                            weapon_index: -1,
                            custom_weapon: Some(weapon_name.clone()),
                        });
                    }
                    if effect.weapon_index >= 0 {
                        shots.push(RevengeShot {
                            shooter_id,
                            target_id: revenge_target_id,
                            weapon_index: effect.weapon_index,
                            custom_weapon: None,
                        });
                    }
                }
                if !effect.attach_effects.is_empty() {
                    attachments.push((
                        revenge_target_id,
                        effect.attach_effects.clone(),
                        effect.attach_chances.clone(),
                        KratosAeAttachContext {
                            source_entity: revenger_id,
                            source_house: Some(revenger_house),
                            ..Default::default()
                        },
                    ));
                }
            }
        }
    }
    put_state(entities, target_id, state);
    for (attach_target, effects, chances, ctx) in attachments {
        attach_types(
            entities,
            interner,
            rng,
            attach_target,
            &effects,
            &chances,
            ctx,
            rules,
            gate,
        );
    }
    (new_damage, reflected, shots)
}

pub(crate) fn apply_vampire_on_damage(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    attacker_id: u64,
    target_id: u64,
    real_damage: i32,
    rng: &mut SimRng,
    houses: &Houses,
    alliances: &HouseAlliances,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) {
    if !rules.kratos()
        || real_damage <= 0
        || attacker_id == target_id
        || !kratos_entity_alive(entities, attacker_id)
        || !kratos_entity_alive(entities, target_id)
    {
        return;
    }
    let Some(target_house) = entities.get(target_id).map(|entity| entity.owner()) else {
        return;
    };
    let Some(attacker_house) = entities.get(attacker_id).map(|entity| entity.owner()) else {
        return;
    };
    let Some((target_type_id, target_category)) = entities
        .get(target_id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| {
            (
                object.id.clone(),
                category_of(entities.get(target_id).expect("target checked").category()),
            )
        })
    else {
        return;
    };
    let target_civilian =
        crate::sim::world::house_type_is_civilian(interner, houses, target_house, rules);
    let attacker_civilian =
        crate::sim::world::house_type_is_civilian(interner, houses, attacker_house, rules);
    let same_house = attacker_house == target_house;
    let allied = alliances.is_allied(interner, attacker_house, target_house);
    let target_in_air = entities.get(target_id).is_some_and(|entity| {
        let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        let height = crate::sim::movement::air_movement::object_height_in_query(
            coord,
            false,
            cells.as_ref(),
        );
        crate::sim::movement::air_movement::object_flight_predicate(true, || height, true)
    });
    let types = rules.kratos_attach_effect_types().types();
    let target_marks = {
        let state = entities
            .get_mut(target_id)
            .expect("target checked")
            .take_kratos_attach_effects();
        let marks = state.mark_names(types);
        put_state(entities, target_id, state);
        marks
    };
    let mut state = entities
        .get_mut(attacker_id)
        .expect("attacker checked")
        .take_kratos_attach_effects();
    let mut heal = 0i64;
    for instance in &mut state.instances {
        if !instance.started || instance.ended {
            continue;
        }
        let Some(effect) = types.get(instance.type_index) else {
            continue;
        };
        if !effect.vampire.enabled() || !kratos_bingo(rng, effect.vampire.chance) {
            continue;
        }
        let activation = &effect.vampire.activation;
        if (activation.deactive_when_civilian && attacker_civilian)
            || (!activation.filter.affect_in_air && target_in_air)
            || !activation.filter.allows_house(
                Some(attacker_house.index()),
                Some(target_house.index()),
                same_house,
                allied,
                target_civilian,
            )
            || !activation
                .filter
                .allows_techno_type(&target_type_id, target_category)
            || !activation.filter.allows_marks(&target_marks)
        {
            continue;
        }
        let count = instance.bump_counter("vampire:trigger");
        let limit = effect.vampire.activation.triggered_times;
        if limit > 0 && count >= limit {
            instance.ended = true;
        }
        let amount = (f64::from(real_damage) * effect.vampire.percent) as i32;
        if amount != 0 {
            heal += i64::from(amount);
        }
    }
    put_state(entities, attacker_id, state);
    if heal != 0 {
        let strength = entities
            .get(attacker_id)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            .map(|object| object.strength)
            .unwrap_or(i32::MAX);
        if let Some(health) = entities.health_mut(attacker_id) {
            let next = i64::from(health.current()) + heal;
            health.set(next.clamp(0, i64::from(strength)) as i32);
        }
    }
}

/// Fold active modules into the cache read by combat/movement owners.
fn fold_kratos_stats(state: &KratosAeState, types: &[KratosAeType]) -> KratosAeStats {
    let mut stats = KratosAeStats::IDENTITY;
    for instance in &state.instances {
        if !instance.started || instance.ended || instance.paused {
            continue;
        }
        let Some(effect) = types.get(instance.type_index) else {
            continue;
        };
        let status = &effect.status;
        if status.activation.enabled {
            stats.firepower *= status.firepower_multiplier;
            stats.armor *= status.armor_multiplier;
            stats.speed *= status.speed_multiplier;
            stats.rof *= status.rof_multiplier;
            stats.range_multiplier *= status.range_multiplier;
            stats.range_cell += status.range_cell;
            stats.cloakable |= status.cloakable;
            stats.force_decloak |= status.force_decloak;
        }
        if effect.disable_weapon.activation.enabled && effect.disable_weapon.disable {
            stats.disable_weapon = true;
        }
        if effect.deselect.activation.enabled && effect.deselect.disable {
            stats.deselect = true;
        }
        if effect.freeze.activation.enabled {
            stats.freeze = true;
        }
        if effect.no_money_no_talk.activation.enabled {
            stats.no_money_no_talk = stats.no_money_no_talk.max(effect.no_money_no_talk.money);
        }
        if effect.paintball.activation.enabled {
            let paintball = &effect.paintball;
            stats.paintball = Some(KratosAePaintballLook {
                color_rgb565: KratosAePaintballLook::rgb565_from_rgb(paintball.color),
                color_rgb: paintball.color,
                is_house_color: paintball.is_house_color,
                change_color: paintball.change_color,
                change_bright: paintball.change_bright,
                bright_multiplier: paintball.bright_multiplier,
                source_house: instance.source.house,
            });
        }
        if effect.immune.enabled() {
            let immune = stats.immune.get_or_insert_with(KratosAeImmune::default);
            immune.psionics |= effect.immune.psionics;
            immune.psionic_weapons |= effect.immune.psionic_weapons;
            immune.radiation |= effect.immune.radiation;
            immune.poison |= effect.immune.poison;
            immune.emp |= effect.immune.emp;
            immune.parasite |= effect.immune.parasite;
            immune.temporal |= effect.immune.temporal;
            immune.is_locomotor |= effect.immune.is_locomotor;
            immune
                .anti_warheads
                .extend(effect.immune.anti_warheads.iter().cloned());
            immune
                .accept_warheads
                .extend(effect.immune.accept_warheads.iter().cloned());
        }
    }
    stats
}

/// Kratos `FindAndAttachEffect` (`Finder.cpp:479..635`) reached from the
/// `MapClass::DamageArea` hook (`0x489280`): every live techno in the
/// warhead's `CellSpread` gets the warhead's attach list, or the attacker gets
/// `GetEffectTypes`/`AttachToSource` with the scanned target as the source.
pub(crate) fn trigger_warhead_attach(
    world: &mut Simulation,
    rules: &RuleSet,
    warhead_ref: InternedId,
    impact: ProjectileCoord,
    damage: i32,
    source_id: u64,
    source_house: Option<InternedId>,
) {
    let Some(warhead) = world.interner.warhead_type(warhead_ref, rules) else {
        return;
    };
    let config: KratosAeWarhead = warhead.kratos_attach_effect.clone();
    if config.is_empty() {
        return;
    }
    let assign = &config.assign;
    let kratos_frame = world.session.binary_frame() as i32;
    let warhead_location = [impact.x, impact.y, impact.z];
    let from_warhead = warhead_location != [0, 0, 0];
    let source_usable = source_id != 0
        && world
            .substrate
            .entities
            .get_with_core(source_id)
            .is_some_and(|(entity, core)| entity_alive(entity, &core));
    if assign.attach_to_source && !source_usable {
        return;
    }
    let has_get = !assign.get_types.is_empty();
    let source_has_ae = !assign.attach_to_source || source_usable;
    let targets = crate::sim::combat::phobos_airburst::cell_spread_technos_by_distance(
        &world.substrate.occupancy,
        &world.substrate.entities,
        &world.interner,
        &world.terrain_objects,
        &world.session,
        world.map.resolved_terrain.as_ref(),
        rules,
        impact,
        warhead.cell_spread_f64,
        assign.attach_full_airspace,
    );
    let mut ranked: Vec<(f64, u64)> = targets
        .into_iter()
        .map(|(target, distance_squared)| (distance_squared, target))
        .collect();
    if config.affect_stand {
        ranked.extend(kratos_stand_targets(world, &warhead, impact));
    }
    ranked.sort_by(|left, right| {
        left.0
            .total_cmp(&right.0)
            .then_with(|| left.1.cmp(&right.1))
    });
    let terrain = world.map.resolved_terrain.as_ref();
    let mut eligible: Vec<u64> = Vec::new();
    for (_, target) in ranked {
        if eligible.contains(&target) {
            continue;
        }
        let Some((entity, core)) = world.substrate.entities.get_with_core(target) else {
            continue;
        };
        if !entity_alive(entity, &core) {
            continue;
        }
        // Kratos `Finder.cpp:412..417`: without `AffectStand`, stands and
        // virtual units (all VERA stand entities carry `stand_link`) are not
        // valid warhead-AE targets.
        if !config.affect_stand && entity.kratos_attach_effects().stand_link.is_some() {
            continue;
        }
        if !config.affect_shooter && target == source_id {
            continue;
        }
        if !config.affect_in_air {
            let fly_height = crate::sim::movement::air_movement::current_fly_height(
                entity,
                core.status().on_bridge(),
                terrain,
            );
            if fly_height > 0 {
                continue;
            }
        }
        if !warhead_house_allows(
            &warhead,
            source_house,
            entity.owner(),
            &world.house_alliances,
            &world.interner,
        ) {
            continue;
        }
        // Kratos `Finder.cpp:418..423` gates attach on `CanDamageMe`
        // (`Status.cpp:460..487`): Verses/MaxDamage preview, then the real
        // damage at the impact distance when `EffectsRequireDamage` is set.
        let location = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            core.status().on_bridge(),
            terrain,
        );
        let target_location = ProjectileCoord::new(location.x, location.y, location.z);
        let distance = target_location.distance_from_squared(impact).sqrt() as i32;
        let armor = world
            .interner
            .object_type(entity.type_ref(), rules)
            .map(|object| object.armor_id())
            .unwrap_or(crate::rules::armor::ArmorId::NONE);
        if !kratos_warhead_can_damage_me(&config, &warhead, rules, damage, armor, distance) {
            continue;
        }
        eligible.push(target);
    }
    let mut attach_count = 0i32;
    for target in eligible {
        let target_house = world
            .substrate
            .entities
            .get(target)
            .map(|entity| entity.owner());
        if assign.attach_to_source {
            let ctx = KratosAeAttachContext {
                source_entity: Some(target),
                source_house: target_house,
                from_warhead,
                warhead_location,
                ..Default::default()
            };
            attach_types(
                &mut world.substrate.entities,
                &world.interner,
                &mut world.scenario_rng,
                source_id,
                &assign.attach_types,
                &assign.attach_chances,
                ctx,
                rules,
                KratosAeGate {
                    houses: Some(&world.houses),
                    frame: kratos_frame,
                },
            );
            attach_count += 1;
        } else {
            let ctx = KratosAeAttachContext {
                source_entity: Some(source_id),
                source_house,
                from_warhead,
                warhead_location,
                ..Default::default()
            };
            attach_types(
                &mut world.substrate.entities,
                &world.interner,
                &mut world.scenario_rng,
                target,
                &assign.attach_types,
                &assign.attach_chances,
                ctx,
                rules,
                KratosAeGate {
                    houses: Some(&world.houses),
                    frame: kratos_frame,
                },
            );
            attach_count += 1;
        }
        if has_get && source_has_ae && source_usable {
            let ctx = KratosAeAttachContext {
                source_entity: Some(target),
                source_house: target_house,
                from_warhead,
                warhead_location,
                ..Default::default()
            };
            attach_types(
                &mut world.substrate.entities,
                &world.interner,
                &mut world.scenario_rng,
                source_id,
                &assign.get_types,
                &assign.get_chances,
                ctx,
                rules,
                KratosAeGate {
                    houses: Some(&world.houses),
                    frame: kratos_frame,
                },
            );
        }
        if config.max_attach_techno > 0 && attach_count >= config.max_attach_techno {
            break;
        }
    }
}

/// Kratos `Finder.cpp:384..402`: with `AffectStand=yes`, stands registered in
/// `TechnoExt::StandArray` are searched through `FindObject` (`Finder.h:108..123`,
/// `Finder.cpp:34..56`): 3D impact distance unless `location` is empty, with
/// `CellSpread=0` widened to one cell and airborne aircraft halved.
fn kratos_stand_targets(
    world: &Simulation,
    warhead: &crate::rules::warhead_type::WarheadType,
    impact: ProjectileCoord,
) -> Vec<(f64, u64)> {
    let spread = warhead.cell_spread_f64;
    let max_range = if spread > 0.0 {
        spread * 256.0
    } else if spread == 0.0 {
        256.0
    } else {
        0.0
    };
    let location_empty = impact.x == 0 && impact.y == 0 && impact.z == 0;
    let terrain = world.map.resolved_terrain.as_ref();
    let mut targets: Vec<(f64, u64)> = Vec::new();
    for index in 0..world.substrate.entities.len() {
        let Some((_, id)) = world.substrate.entities.live_slot_at(index) else {
            continue;
        };
        let Some((entity, core)) = world.substrate.entities.get_with_core(id) else {
            continue;
        };
        if entity.kratos_attach_effects().stand_link.is_none() {
            continue;
        }
        if max_range == 0.0 || location_empty {
            targets.push((0.0, id));
            continue;
        }
        if !entity_alive(entity, &core) {
            continue;
        }
        let coords = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            core.status().on_bridge(),
            terrain,
        );
        let stand_location = ProjectileCoord::new(coords.x, coords.y, coords.z);
        let mut distance = stand_location.distance_from_squared(impact).sqrt();
        let in_air = crate::sim::movement::air_movement::current_fly_height(
            entity,
            core.status().on_bridge(),
            terrain,
        ) > 0;
        if entity.category() == crate::map::entities::EntityCategory::Aircraft && in_air {
            distance *= 0.5;
        }
        if !distance.is_finite() || distance > max_range {
            continue;
        }
        targets.push((distance * distance, id));
    }
    targets.sort_by(|left, right| {
        left.0
            .total_cmp(&right.0)
            .then_with(|| left.1.cmp(&right.1))
    });
    targets
}

/// Kratos `Status.cpp:460..495` `CanDamageMe` / `GetRealDamage`.
fn kratos_warhead_can_damage_me(
    config: &KratosAeWarhead,
    warhead: &crate::rules::warhead_type::WarheadType,
    rules: &RuleSet,
    damage: i32,
    armor: crate::rules::armor::ArmorId,
    distance: i32,
) -> bool {
    if damage == 0 {
        return config.allow_zero_damage;
    }
    if !config.effects_require_verses {
        return true;
    }
    let max_damage = rules.combat_damage.max_damage;
    let multiplier = warhead.interaction(armor).multiplier();
    let total_damage = crate::sim::combat::damage::kernel::apply_warhead_damage(
        max_damage,
        warhead.cell_spread_f64,
        warhead.percent_at_max_f64,
        multiplier,
        0,
        false,
        max_damage,
    );
    if total_damage == 0 {
        return false;
    }
    if config.effects_require_damage {
        let magnitude = if damage < 0 {
            damage.wrapping_neg()
        } else {
            damage
        };
        let real_damage = crate::sim::combat::damage::kernel::apply_warhead_damage(
            magnitude,
            warhead.cell_spread_f64,
            warhead.percent_at_max_f64,
            multiplier,
            distance,
            false,
            max_damage,
        );
        if real_damage == 0 {
            return false;
        }
    }
    true
}

fn entity_alive(
    entity: &crate::sim::game_entity::GameEntity,
    core: &crate::sim::entity_store::HotCore,
) -> bool {
    let status = core.status();
    !status.in_limbo()
        && status.is_object_alive()
        && core.is_alive()
        && !entity.sinking().is_active()
        && !status.is_warped_out()
}

fn warhead_house_allows(
    warhead: &crate::rules::warhead_type::WarheadType,
    source_house: Option<InternedId>,
    target_house: InternedId,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    interner: &StringInterner,
) -> bool {
    let Some(source_house) = source_house else {
        return true;
    };
    let owner = warhead.affects_owner.unwrap_or(warhead.affects_allies);
    if source_house == target_house {
        return owner;
    }
    if alliances.is_allied(interner, source_house, target_house) {
        warhead.affects_allies
    } else {
        warhead.affects_enemies
    }
}

/// `AbstractClass::IsInAir` for the Kratos attach-fire target: terrain and
/// cell targets are never in the air; a techno uses the stock height/flight
/// predicate.
pub(crate) fn kratos_attach_fire_target_in_air(
    entities: &EntityStore,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    target: &crate::sim::combat::TargetKind,
) -> bool {
    let crate::sim::combat::TargetKind::Entity(target_id) = target else {
        return false;
    };
    entities.get(*target_id).is_some_and(|entity| {
        let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        let height = crate::sim::movement::air_movement::object_height_in_query(
            coord,
            false,
            cells.as_ref(),
        );
        crate::sim::movement::air_movement::object_flight_predicate(true, || height, true)
    })
}

fn kratos_attach_fire_health_ratio(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> f64 {
    let Some(entity) = entities.get(id) else {
        return 1.0;
    };
    let strength = interner
        .object_type(entity.type_ref(), rules)
        .map(|object| object.strength)
        .unwrap_or(0);
    if strength <= 0 {
        return 1.0;
    }
    entities.health(id).map_or(1.0, |health| {
        f64::from(health.current()) / f64::from(strength)
    })
}

/// `AttachFire::FireCustomWeapon` target gate:
/// `AttachFireData::CanFireToTarget`, then `CheckAA`/`CheckAAOnly`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn kratos_attach_fire_allows_target(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    alliances: &HouseAlliances,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    rules: &RuleSet,
    shooter_id: u64,
    attacker_override: Option<u64>,
    owner_override: Option<InternedId>,
    target: &crate::sim::combat::TargetKind,
    target_in_air: bool,
    weapon: &crate::rules::weapon_type::WeaponType,
    attach_fire: &crate::rules::kratos_attach_effect::KratosAeAttachFireRules,
) -> bool {
    let attacker_id = attacker_override
        .filter(|id| entities.get(*id).is_some())
        .unwrap_or(shooter_id);
    let projectile = rules.weapon_projectile(weapon);
    let projectile_aa = projectile.is_some_and(|projectile| projectile.aa);
    let projectile_ag = projectile.is_some_and(|projectile| projectile.ag);
    let projectile_aa_only = projectile.is_some_and(|projectile| projectile.aa_only);
    if target_in_air {
        if attach_fire.check_aa && !projectile_aa {
            return false;
        }
    } else if attach_fire.check_aa_only
        && projectile_aa
        && projectile_aa_only
        && entities
            .get(attacker_id)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.land_targeting != 1)
    {
        return false;
    }
    if attach_fire.check_shooter_hp {
        let hp = kratos_attach_fire_health_ratio(entities, interner, rules, attacker_id);
        if hp < attach_fire.only_fire_when_hp[0] || hp > attach_fire.only_fire_when_hp[1] {
            return false;
        }
    }
    match target {
        crate::sim::combat::TargetKind::Entity(target_id)
            if terrain_objects.objects().contains_key(target_id) =>
        {
            attach_fire.affect_terrain
        }
        crate::sim::combat::TargetKind::Cell(..) => {
            attach_fire.affect_cell && !(attach_fire.check_ag && !projectile_ag)
        }
        crate::sim::combat::TargetKind::Entity(target_id) => {
            let Some(entity) = entities.get(*target_id) else {
                return false;
            };
            if attach_fire.check_target_hp {
                let hp = kratos_attach_fire_health_ratio(entities, interner, rules, *target_id);
                if hp < attach_fire.only_fire_when_target_hp[0]
                    || hp > attach_fire.only_fire_when_target_hp[1]
                {
                    return false;
                }
            }
            let Some(object) = interner.object_type(entity.type_ref(), rules) else {
                return false;
            };
            let types = rules.kratos_attach_effect_types().types();
            let target_marks = entity.kratos_attach_effects().mark_names(types);
            if !attach_fire
                .filter
                .allows_techno_type(&object.id, category_of(entity.category()))
                || !attach_fire.filter.allows_marks(&target_marks)
            {
                return false;
            }
            if attach_fire.check_versus {
                let Some(warhead) = rules.weapon_warhead(weapon) else {
                    return false;
                };
                let interaction = warhead.interaction(object.armor_id());
                let verses = f64::from_bits(interaction.multiplier().bits());
                if !(verses > 0.0) || !interaction.can_fire() {
                    return false;
                }
            }
            let attacker_house =
                owner_override.or_else(|| entities.get(shooter_id).map(|entity| entity.owner()));
            let target_house = entity.owner();
            let Some(attacker_house) = attacker_house else {
                return true;
            };
            let same_house = attacker_house == target_house;
            let allied = alliances.is_allied(interner, attacker_house, target_house);
            let civilian =
                crate::sim::world::house_type_is_civilian(interner, houses, target_house, rules);
            attach_fire.filter.allows_house(
                Some(attacker_house.index()),
                Some(target_house.index()),
                same_house,
                allied,
                civilian,
            )
        }
    }
}

/// `Simulation` entry points used by the combat and update call sites. Each
/// splits the `Simulation` borrow to hand its sub-owners to the free functions.
impl Simulation {
    /// Kratos `AttachFire::OnUpdate` (`AttachFire.cpp:269..310`): release
    /// queued `SimulateBurst` custom-weapon shots on their delay timer,
    /// validating the surviving attacker/target/range/AA before each shot.
    fn update_kratos_simulate_bursts(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        let has_queue = self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| !entity.kratos_attach_effects().simulate_bursts.is_empty());
        if !has_queue {
            return;
        }
        let shooter_alive = kratos_entity_alive(&self.substrate.entities, id)
            && self
                .substrate
                .entities
                .get_with_status(id)
                .is_some_and(|(_, status)| status.is_object_alive() && !status.in_limbo());
        let queue = {
            let Some(entity) = self.substrate.entities.get_mut(id) else {
                return;
            };
            let mut state = entity.take_kratos_attach_effects();
            let queue = std::mem::take(&mut state.simulate_bursts);
            entity.set_kratos_attach_effects(state);
            queue
        };
        if !shooter_alive {
            return;
        }
        let mut survivors = Vec::new();
        for mut entry in queue {
            if entry.index >= entry.burst {
                continue;
            }
            if entry.remaining > 0 {
                entry.remaining -= 1;
            }
            if entry.remaining > 0 {
                survivors.push(entry);
                continue;
            }
            entry.remaining = entry.delay.max(0);
            if !self.kratos_simulate_burst_entry_valid(id, &entry, rules) {
                continue;
            }
            if entry.mode == 3 {
                let _ = self.commit_custom_weapon_shot(
                    id,
                    entry.target,
                    entry.weapon.as_str(),
                    entry.weapon_index,
                    entry.check_range,
                    entry.attacker_override,
                    entry.owner_override,
                    entry.launch,
                    entry.target_point,
                    Some(crate::sim::combat::world_fire::KratosCustomBurstShot {
                        index: entry.index,
                        flip_y: -entry.flip_y,
                    }),
                    rules,
                    Some(rules.overlay_registry()),
                    effects,
                );
            }
            let _ = self.commit_custom_weapon_shot(
                id,
                entry.target,
                entry.weapon.as_str(),
                entry.weapon_index,
                entry.check_range,
                entry.attacker_override,
                entry.owner_override,
                entry.launch,
                entry.target_point,
                Some(crate::sim::combat::world_fire::KratosCustomBurstShot {
                    index: entry.index,
                    flip_y: entry.flip_y,
                }),
                rules,
                Some(rules.overlay_registry()),
                effects,
            );
            entry.advance();
            if entry.index < entry.burst {
                survivors.push(entry);
            }
        }
        if !survivors.is_empty() && kratos_entity_alive(&self.substrate.entities, id) {
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                let mut state = entity.take_kratos_attach_effects();
                state.simulate_bursts.extend(survivors);
                entity.set_kratos_attach_effects(state);
            }
        }
    }

    fn kratos_simulate_burst_entry_valid(
        &self,
        id: u64,
        entry: &KratosAeSimulateBurst,
        rules: &RuleSet,
    ) -> bool {
        if entry
            .attacker_override
            .is_some_and(|attacker| !kratos_entity_alive(&self.substrate.entities, attacker))
        {
            return false;
        }
        if let crate::sim::combat::TargetKind::Entity(target) = entry.target {
            if !self.terrain_objects.objects().contains_key(&target) {
                let Some(entity) = self.substrate.entities.get(target) else {
                    return false;
                };
                if !kratos_entity_alive(&self.substrate.entities, target)
                    || entity.is_falling_down()
                {
                    return false;
                }
            }
        }
        let Some(weapon) = rules.weapon(&entry.weapon) else {
            return false;
        };
        let target_in_air = kratos_attach_fire_target_in_air(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            &entry.target,
        );
        let projectile = rules.weapon_projectile(weapon);
        if target_in_air
            && weapon.kratos_attach_effect.attach_fire.check_aa
            && !projectile.is_some_and(|projectile| projectile.aa)
        {
            return false;
        }
        if entry.check_range {
            let air_range_bonus = if target_in_air {
                self.substrate
                    .entities
                    .get(id)
                    .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                    .and_then(|object| object.air_range_bonus)
                    .map_or(0, |cells| (i64::from(cells.to_bits()) * 256) >> 16)
            } else {
                0
            };
            let max_range = i64::from(weapon.range_leptons) + air_range_bonus;
            let distance = match entry.target_point {
                Some(point) => crate::sim::combat::object_distance_to_point(
                    id,
                    point,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    &self.projectiles,
                    self.map.resolved_terrain.as_ref(),
                ),
                None => crate::sim::combat::object_distance_to(
                    id,
                    &entry.target,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    &self.projectiles,
                    self.map.resolved_terrain.as_ref(),
                ),
            };
            let in_range = distance.is_some_and(|distance| {
                i64::from(distance) <= max_range
                    && i64::from(distance) >= i64::from(weapon.minimum_range_leptons)
            });
            if !in_range {
                return false;
            }
        }
        true
    }

    pub(crate) fn update_kratos_attach_effects(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        if !rules.kratos() {
            return;
        }
        self.update_kratos_simulate_bursts(id, rules, effects);
        let frame = self.session.binary_frame();
        let host_cloaked = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.cloak())
            .is_some_and(|cloak| cloak.is_cloaked_or_changing());
        let host_power_off = self.substrate.entities.get(id).is_some_and(|entity| {
            let owner = entity.owner();
            let low_power = self
                .power_states
                .get(&owner)
                .is_some_and(|state| state.low_power());
            let building_offline = matches!(
                crate::rules::object_type::ObjectCategory::from(entity.category()),
                crate::rules::object_type::ObjectCategory::Building
            ) && self.substrate.entities.is_offline(id);
            low_power || building_offline
        });
        let actions = {
            let Self {
                substrate,
                interner,
                houses,
                scenario_rng,
                ..
            } = self;
            update_entity(
                &mut substrate.entities,
                interner,
                houses,
                scenario_rng,
                id,
                rules,
                frame,
                host_power_off,
                host_cloaked,
            )
        };
        let immune_emp = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.kratos_attach_effects().stats.immune.as_ref())
            .is_some_and(|immune| immune.emp);
        if immune_emp && let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.clear_kratos_ae_emp_lock();
        }
        self.apply_kratos_ae_actions(id, actions, rules, effects);
        self.apply_call_follow_ups(rules, effects);
        // `TechnoStatus::OnUpdate_Deselect` clears an active selection while
        // the `Select.Disable` state is alive.
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.kratos_ae_stats().deselect)
        {
            self.substrate
                .entities
                .set_selected_without_waking(id, false);
        }
    }

    fn apply_kratos_broadcast_action(&mut self, action: KratosAeBroadcastAction, rules: &RuleSet) {
        if !kratos_entity_alive(&self.substrate.entities, action.host) {
            return;
        }
        let Some(host_coord) = self.substrate.entities.get(action.host).map(|entity| {
            crate::sim::movement::ground_pose::position_world_coord(&entity.position)
        }) else {
            return;
        };
        let types = rules.kratos_attach_effect_types().types();
        let mut candidates: Vec<(u64, f64)> = self
            .substrate
            .entities
            .iter_sorted()
            .filter_map(|(id, entity)| {
                if id == action.host || !kratos_entity_alive(&self.substrate.entities, id) {
                    return None;
                }
                let coord =
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position);
                let dx = f64::from(coord.x) - f64::from(host_coord.x);
                let dy = f64::from(coord.y) - f64::from(host_coord.y);
                let dist_cells = (dx * dx + dy * dy).sqrt() / 256.0;
                if action.data.range_max >= 0.0 && dist_cells > action.data.range_max {
                    return None;
                }
                if dist_cells < action.data.range_min {
                    return None;
                }
                Some((id, dist_cells))
            })
            .collect();
        candidates.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let mut attach_requests: Vec<(u64, Vec<String>, Vec<f64>, KratosAeAttachContext)> =
            Vec::new();
        let mut attached_techno = 0;
        for (candidate_id, _) in candidates {
            if action.max_attach_techno > 0 && attached_techno >= action.max_attach_techno {
                break;
            }
            let Some(candidate) = self.substrate.entities.get(candidate_id) else {
                continue;
            };
            let candidate_house = candidate.owner();
            let same_house = action.host_house == Some(candidate_house);
            let allied = action.host_house.is_some_and(|house| {
                self.house_alliances
                    .is_allied(&self.interner, house, candidate_house)
            });
            let civilian = crate::sim::world::house_type_is_civilian(
                &self.interner,
                &self.houses,
                candidate_house,
                rules,
            );
            let Some((candidate_type, candidate_category)) = self
                .interner
                .object_type(candidate.type_ref(), rules)
                .map(|object| (object.id.clone(), category_of(candidate.category())))
            else {
                continue;
            };
            let in_air = {
                let coord =
                    crate::sim::movement::ground_pose::position_world_coord(&candidate.position);
                let cells = self
                    .map
                    .resolved_terrain
                    .as_ref()
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                let height = crate::sim::movement::air_movement::object_height_in_query(
                    coord,
                    false,
                    cells.as_ref(),
                );
                crate::sim::movement::air_movement::object_flight_predicate(true, || height, true)
            };
            if in_air && (!action.data.full_airspace || !action.activation.filter.affect_in_air) {
                continue;
            }
            if !action.activation.filter.allows_house(
                action.host_house.map(|house| house.index()),
                Some(candidate_house.index()),
                same_house,
                allied,
                civilian,
            ) {
                continue;
            }
            if !action
                .activation
                .filter
                .allows_techno_type(&candidate_type, candidate_category)
            {
                continue;
            }
            let marks = marks_of_entity(&mut self.substrate.entities, candidate_id, types);
            if !action.activation.filter.allows_marks(&marks) {
                continue;
            }
            if !action.data.types.is_empty() {
                attach_requests.push((
                    candidate_id,
                    action.data.types.clone(),
                    action.data.attach_chances.clone(),
                    action.source,
                ));
            }
            if !action.data.get_types.is_empty() {
                attach_requests.push((
                    action.host,
                    action.data.get_types.clone(),
                    action.data.get_chances.clone(),
                    KratosAeAttachContext {
                        source_entity: Some(candidate_id),
                        source_house: Some(candidate_house),
                        ..Default::default()
                    },
                ));
            }
            attached_techno += 1;
        }
        let kratos_frame = self.session.binary_frame() as i32;
        let Self {
            substrate,
            interner,
            scenario_rng,
            houses,
            ..
        } = self;
        let gate = KratosAeGate {
            houses: Some(&*houses),
            frame: kratos_frame,
        };
        for (target, effects, chances, ctx) in attach_requests {
            attach_types(
                &mut substrate.entities,
                interner,
                scenario_rng,
                target,
                &effects,
                &chances,
                ctx,
                rules,
                gate,
            );
        }
    }

    /// Kratos `AnimationEffect::OnReceiveDamage` (`AnimationEffect.cpp:237`):
    /// every live effect with `HitAnim` plays its configured animation at the
    /// host position plus the slot `Offset` (host-relative FLH).
    pub(crate) fn apply_kratos_ae_hit(&mut self, id: u64, rules: &RuleSet) {
        if !rules.kratos() {
            return;
        }
        let mut spawns: Vec<(String, crate::rules::kratos_attach_effect::KratosAeOffset)> =
            Vec::new();
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let types = rules.kratos_attach_effect_types().types();
        for instance in &entity.kratos_attach_effects().instances {
            if !instance.started || instance.ended {
                continue;
            }
            let Some(effect) = types.get(instance.type_index) else {
                continue;
            };
            let slot = &effect.animation.hit;
            if slot.enabled && !slot.type_name.is_empty() {
                spawns.push((slot.type_name.clone(), slot.offset.clone()));
            }
        }
        for (type_name, offset) in spawns {
            let frame = self.session.binary_frame();
            let Some(coord) = kratos_offset_world(
                &mut self.substrate.entities,
                &self.interner,
                rules,
                id,
                &offset,
                frame,
            ) else {
                continue;
            };
            let Some(owner) = self.substrate.entities.get(id).map(|entity| entity.owner()) else {
                continue;
            };
            let type_id = self.interner.intern(type_name.as_str());
            let _ = self.spawn_owned_anim(
                rules,
                type_id,
                coord.into(),
                0,
                0,
                owner,
                Some(id),
                Some(id),
            );
        }
    }

    /// Kratos `AnimationEffect` (`AnimationEffect.cpp:94`): `ActiveAnim` plays
    /// at start, `IdleAnim` persists until the effect ends, and `DoneAnim`
    /// plays when the effect ends. Hit playback is not wired yet.
    fn apply_kratos_animation_action(&mut self, action: KratosAeAnimAction, rules: &RuleSet) {
        match action.kind {
            KratosAeAnimActionKind::Kill { anim_id } => {
                // `AnimationEffect::KillIdleAnim` calls `AnimClass::UnInit`
                // directly, so retire the anim synchronously.
                self.scalar_delete_anim(anim_id);
            }
            KratosAeAnimActionKind::SetTranslucent {
                anim_id,
                translucent,
            } => {
                if let Some(anim) = self.substrate.anims.get_mut(anim_id) {
                    anim.set_kratos_translucent(translucent);
                }
            }
            KratosAeAnimActionKind::Spawn {
                type_name,
                coord,
                slot,
                type_index,
                visibility,
                translucent,
            } => {
                let Some(owner) = self
                    .substrate
                    .entities
                    .get(action.host)
                    .map(|entity| entity.owner())
                else {
                    return;
                };
                let type_id = self.interner.intern(type_name.as_str());
                let Some(anim_id) = self.spawn_owned_anim(
                    rules,
                    type_id,
                    coord.into(),
                    0,
                    0,
                    owner,
                    Some(action.host),
                    Some(action.host),
                ) else {
                    return;
                };
                if let Some(anim) = self.substrate.anims.get_mut(anim_id) {
                    anim.set_kratos_style(visibility, translucent);
                }
                if slot == 0 {
                    if let Some(entity) = self.substrate.entities.get_mut(action.host) {
                        let mut state = entity.take_kratos_attach_effects();
                        if let Some(instance) = state.instances.iter_mut().find(|instance| {
                            instance.started && !instance.ended && instance.type_index == type_index
                        }) {
                            instance.anims[slot] = Some(anim_id);
                        }
                        entity.set_kratos_attach_effects(state);
                    }
                }
            }
        }
    }

    /// Kratos `Status::CanAttack(attacker, target)` (`Status.cpp`):
    /// SelectWeapon, the selected warhead's non-zero versus the target armor,
    /// then `GetFireError(target, weaponIndex, true)` not ILLEGAL/CANT.
    fn kratos_can_attack(&self, attacker_id: u64, target_id: u64, rules: &RuleSet) -> bool {
        use crate::sim::combat::combat_weapon;
        use crate::sim::combat::fire_error::FireError;
        use crate::sim::combat::fire_error_world::FireSubject;
        let Some((slot, attacker)) = self.substrate.entities.get_in_hot_slot(attacker_id) else {
            return false;
        };
        let Some(attacker_obj) = self.interner.object_type(attacker.type_ref(), rules) else {
            return false;
        };
        let Some(target) = self.substrate.entities.get(target_id) else {
            return false;
        };
        let Some(target_obj) = self.interner.object_type(target.type_ref(), rules) else {
            return false;
        };
        let cells = self
            .map
            .resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        let facts = combat_weapon::attacker_facts(
            attacker,
            self.substrate.entities.mission_at(slot),
            attacker_obj,
        );
        let target_kind = crate::sim::combat::TargetKind::Entity(target_id);
        let Some(weapon_index) = combat_weapon::select_weapon_index_against_in_query(
            rules,
            attacker,
            attacker_obj,
            &facts,
            Some(&target_kind),
            &self.substrate.entities,
            &self.terrain_objects,
            self.map.overlay_grid.as_ref(),
            self.session.binary_frame(),
            &self.interner,
            cells.as_ref(),
            Some(&self.house_alliances),
        ) else {
            return false;
        };
        let Some(selected) = combat_weapon::resolve_weapon_index(
            rules,
            attacker,
            attacker_obj,
            weapon_index,
            &self.substrate.entities,
            &self.interner,
        ) else {
            return false;
        };
        let armor =
            crate::sim::shield::warhead_versus_armor(target, rules, selected.warhead, target_obj);
        if !selected.warhead.interaction(armor).can_fire() {
            return false;
        }
        let subject = FireSubject {
            occupancy: &self.substrate.occupancy,
            entities: &self.substrate.entities,
            spawn_managers: &self.substrate.spawn_managers,
            bombs: &self.bombs,
            voxel_anims: &self.substrate.voxel_anims,
            interner: &self.interner,
            terrain_objects: &self.terrain_objects,
            session: &self.session,
            alliances: &self.house_alliances,
            active_wave_links: &self.active_wave_links,
            houses: &self.houses,
            terrain: self.map.resolved_terrain.as_ref(),
            overlays: self.map.overlay_grid.as_ref(),
            power_states: &self.power_states,
            rules,
            fog: None,
            firer: attacker,
            obj: attacker_obj,
            target: Some(target_kind),
            weapon_index,
        };
        !matches!(
            subject.fire_error(true),
            FireError::Illegal | FireError::Cant
        )
    }

    /// Kratos `AttackBeaconEffect::OnUpdate` (`AttackBeaconEffect.cpp:33`):
    /// nearby idle/guard technos are recruited by setting their attack target
    /// to the beacon host (or its cell), with per-type and total limits.
    fn apply_kratos_attack_beacon_action(
        &mut self,
        action: KratosAeAttackBeaconAction,
        rules: &RuleSet,
    ) {
        if !kratos_entity_alive(&self.substrate.entities, action.host) {
            return;
        }
        if action.activation.deactive_when_civilian
            && action.host_house.is_some_and(|house| {
                crate::sim::world::house_type_is_civilian(
                    &self.interner,
                    &self.houses,
                    house,
                    rules,
                )
            })
        {
            return;
        }
        let Some(host_coord) = self.substrate.entities.get(action.host).map(|entity| {
            crate::sim::movement::ground_pose::position_world_coord(&entity.position)
        }) else {
            return;
        };
        let data = &action.data;
        let use_elite = action.elite && data.elite_enabled;
        if !data.enable_key && !use_elite {
            return;
        }
        let types = if use_elite {
            &data.elite_types
        } else {
            &data.types
        };
        let nums = if use_elite {
            &data.elite_nums
        } else {
            &data.nums
        };
        let range_min = if use_elite {
            data.elite_range_min
        } else {
            data.range_min
        };
        let range_max = if use_elite {
            data.elite_range_max
        } else {
            data.range_max
        };
        let force = if use_elite {
            data.elite_force
        } else {
            data.force
        };
        let count = if use_elite {
            data.elite_count
        } else {
            data.count
        };
        let target_to_cell = if use_elite {
            data.elite_target_to_cell
        } else {
            data.target_to_cell
        };
        let mut candidates: Vec<(String, u64, f64)> = self
            .substrate
            .entities
            .iter_sorted()
            .filter_map(|(id, entity)| {
                if id == action.host || !kratos_entity_alive(&self.substrate.entities, id) {
                    return None;
                }
                let Some(object_type) = self.interner.object_type(entity.type_ref(), rules) else {
                    return None;
                };
                let type_id = object_type.id.clone();
                if !types.is_empty()
                    && !types
                        .iter()
                        .any(|wanted| wanted.eq_ignore_ascii_case(&type_id))
                {
                    return None;
                }
                if !force {
                    let Some(hot) = self.substrate.entities.hot_of(id) else {
                        return None;
                    };
                    let mission = hot.current_mission();
                    if !matches!(
                        mission,
                        crate::rules::mission_data::MissionType::None
                            | crate::rules::mission_data::MissionType::Sleep
                            | crate::rules::mission_data::MissionType::Guard
                            | crate::rules::mission_data::MissionType::AreaGuard
                            | crate::rules::mission_data::MissionType::Stop
                    ) {
                        return None;
                    }
                    if hot.attack_target().target()
                        == Some(crate::sim::combat::TargetKind::Entity(action.host))
                    {
                        return None;
                    }
                }
                let coord =
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position);
                let dx = f64::from(coord.x) - f64::from(host_coord.x);
                let dy = f64::from(coord.y) - f64::from(host_coord.y);
                let dz = f64::from(coord.z) - f64::from(host_coord.z);
                let mut dist_cells = (dx * dx + dy * dy + dz * dz).sqrt() / 256.0;
                if entity.category() == crate::map::entities::EntityCategory::Aircraft {
                    let on_bridge = self
                        .substrate
                        .entities
                        .status(id)
                        .is_some_and(|status| status.on_bridge());
                    if crate::sim::movement::air_movement::current_fly_height(
                        entity,
                        on_bridge,
                        self.map.resolved_terrain.as_ref(),
                    ) > 0
                    {
                        dist_cells *= 0.5;
                    }
                }
                // Kratos Finder.cpp: maxSpread > 0 is the radius, 0 or negative
                // means no distance check; minSpread <= 0 is no lower bound.
                if range_max > 0.0 && dist_cells > range_max {
                    return None;
                }
                if range_min > 0.0 && dist_cells < range_min {
                    return None;
                }
                let candidate_house = entity.owner();
                let same_house = action.host_house == Some(candidate_house);
                let allied = action.host_house.is_some_and(|house| {
                    self.house_alliances
                        .is_allied(&self.interner, house, candidate_house)
                });
                let civilian = crate::sim::world::house_type_is_civilian(
                    &self.interner,
                    &self.houses,
                    candidate_house,
                    rules,
                );
                if !action.activation.filter.allows_house(
                    action.host_house.map(|house| house.index()),
                    Some(candidate_house.index()),
                    same_house,
                    allied,
                    civilian,
                ) {
                    return None;
                }
                if !self.kratos_can_attack(id, action.host, rules) {
                    return None;
                }
                Some((type_id, id, dist_cells))
            })
            .collect();
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.total_cmp(&b.2)).then(a.1.cmp(&b.1)));
        let mut numbers = std::collections::HashMap::new();
        for (index, type_id) in types.iter().enumerate() {
            let num = nums.get(index).copied().unwrap_or(-1);
            numbers.insert(
                type_id.to_ascii_lowercase(),
                if num >= 0 { num } else { i16::MAX as i32 },
            );
        }
        let recruit_max = if count > 1 { count } else { 99_999 };
        let mut recruited = 0;
        let mut type_counts: std::collections::HashMap<String, i32> =
            std::collections::HashMap::new();
        let target = if target_to_cell {
            let rx = crate::util::lepton::lepton_to_cell(host_coord.x).clamp(0, i32::from(u16::MAX))
                as u16;
            let ry = crate::util::lepton::lepton_to_cell(host_coord.y).clamp(0, i32::from(u16::MAX))
                as u16;
            crate::sim::combat::TargetKind::Cell(rx, ry)
        } else {
            crate::sim::combat::TargetKind::Entity(action.host)
        };
        for (type_id, candidate_id, _) in candidates {
            if recruited >= recruit_max {
                break;
            }
            if !types.is_empty() {
                let key = type_id.to_ascii_lowercase();
                let count = type_counts.entry(key.clone()).or_insert(0);
                let limit = numbers.get(&key).copied().unwrap_or(i16::MAX as i32);
                if *count >= limit {
                    continue;
                }
                *count += 1;
            }
            let Some((candidate, attack_target)) = self
                .substrate
                .entities
                .get_mut_with_attack_target(candidate_id)
            else {
                continue;
            };
            let note = candidate.note_names();
            attack_target.set(Some(target), note);
            candidate.set_kratos_attack_beacon_recruited(true);
            recruited += 1;
        }
    }

    /// `DamageReactionState::OnReceiveDamage` / `DamageControlEffect::PlayAnim`:
    /// spawn the configured response animation at the host's `GetCoords` or at
    /// `AnimFLH` rotated by the body facing, owned by the host.
    pub(crate) fn play_kratos_damage_reaction_anims(
        &mut self,
        host_id: u64,
        requests: &[KratosAeDamageAnimRequest],
        rules: &RuleSet,
    ) {
        if requests.is_empty() {
            return;
        }
        let frame = self.session.binary_frame();
        let Some(host_coord) =
            self.substrate
                .entities
                .get_with_status(host_id)
                .map(|(entity, status)| {
                    crate::sim::movement::ground_pose::object_get_coords(
                        entity,
                        status.on_bridge(),
                        self.map.resolved_terrain.as_ref(),
                    )
                })
        else {
            return;
        };
        let Some(owner) = self.substrate.entities.get(host_id).map(|e| e.owner()) else {
            return;
        };
        let body_facing = self
            .substrate
            .entities
            .get_mut_with_body_facing(host_id)
            .map(|(_, body)| body.current(frame))
            .unwrap_or(0);
        for request in requests {
            let coord = if request.flh == [0, 0, 0] {
                host_coord
            } else {
                kratos_flh_world(host_coord, request.flh, body_facing)
            };
            let type_id = self.interner.intern(request.anim.as_str());
            let _ = self.spawn_owned_anim(
                rules,
                type_id,
                coord.into(),
                0,
                0,
                owner,
                Some(host_id),
                Some(host_id),
            );
        }
    }

    /// Kratos `StandEffect::OnRocketExplosion` (`StandEffect.cpp:1000`),
    /// delivered from `RocketLocomotionClass::663030`'s hook (`0x66304F`)
    /// before the rocket's own explosion: a rocket master's active Stand is
    /// removed at once through `ExplodesOrDisappear`. `ExplodesWithMaster`
    /// removes it peacefully; otherwise `Explodes` or `ExplodesWithRocket`
    /// makes it explode. A warped-out Stand is left alone.
    pub(crate) fn kratos_on_rocket_explosion(&mut self, rocket_id: u64, rules: &RuleSet) {
        let Some(entity) = self.substrate.entities.get(rocket_id) else {
            return;
        };
        let state = entity.kratos_attach_effects().clone();
        if state.instances.is_empty() {
            return;
        }
        let types = rules.kratos_attach_effect_types().types();
        let mut removals = Vec::new();
        for (idx, instance) in state.instances.iter().enumerate() {
            if instance.ended {
                continue;
            }
            let Some(effect) = types.get(instance.type_index) else {
                continue;
            };
            let Some(stand_id) = instance.stand_id else {
                continue;
            };
            if !effect.residual.stand.enabled {
                continue;
            }
            let stand_warped_out = self
                .substrate
                .entities
                .get_with_status(stand_id)
                .is_some_and(|(_, status)| status.is_warped_out());
            let data = &effect.residual.stand;
            let explodes = !stand_warped_out
                && !data.explodes_with_master
                && (data.explodes || data.explodes_with_rocket);
            removals.push((idx, stand_id, explodes));
        }
        if removals.is_empty() {
            return;
        }
        if let Some(entity) = self.substrate.entities.get_mut(rocket_id) {
            let mut state = entity.take_kratos_attach_effects();
            for (idx, _, _) in &removals {
                if let Some(instance) = state.instances.get_mut(*idx) {
                    instance.stand_id = None;
                }
            }
            entity.set_kratos_attach_effects(state);
        }
        for (_, stand_id, explode) in removals {
            self.kratos_remove_stand_entity(stand_id, explode, rules);
        }
    }

    /// Kratos `GiftBox` / `Host` death opening (`GiftBoxState::OnDestroy`):
    /// spawns each configured gift at the dying object's cell.
    pub(crate) fn apply_kratos_ae_death(
        &mut self,
        id: u64,
        rules: &RuleSet,
        _effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let state = entity.kratos_attach_effects().clone();
        if state.instances.is_empty() {
            return;
        }
        let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let owner = entity.owner();
        let host_elite = crate::sim::combat::gattling::is_elite(entity);
        let facing = entity
            .barrel_facing
            .map(|facing| facing.destination())
            .unwrap_or(0);
        let types = rules.kratos_attach_effect_types().types();
        // `OnReceiveDamageDestroy_Transform`: restore the original type before
        // the death effects run.
        for instance in &state.instances {
            if let Some(original) = instance.transform_original.clone() {
                self.apply_kratos_transform_action(
                    KratosAeTransformAction {
                        id,
                        type_name: original,
                    },
                    rules,
                    _effects,
                );
            }
        }
        let mut anims: Vec<String> = Vec::new();
        let active_marks = state.mark_names(types);
        for instance in &state.instances {
            if !instance.started || instance.ended {
                continue;
            }
            let Some(effect) = types.get(instance.type_index) else {
                continue;
            };
            if effect.residual.stand.enabled
                && let Some(stand_id) = instance.stand_id
            {
                self.kratos_remove_stand_entity(
                    stand_id,
                    effect.residual.stand.explodes_with_master,
                    rules,
                );
            }
            if effect.residual.destroy_anim.enabled
                && !effect.residual.destroy_anim.anims.is_empty()
            {
                if effect.residual.destroy_anim.random {
                    let index = self.main_rng.next_range_i32_inclusive(
                        0,
                        effect.residual.destroy_anim.anims.len() as i32 - 1,
                    ) as usize;
                    if let Some(name) = effect.residual.destroy_anim.anims.get(index) {
                        anims.push(name.clone());
                    }
                } else {
                    anims.extend(effect.residual.destroy_anim.anims.iter().cloned());
                }
            }
            let data = &effect.residual.gift_box;
            {
                if !data.enabled || !data.open_when_destroyed {
                    continue;
                }
                if !data.only_open_when_marks.is_empty()
                    && !data.only_open_when_marks.iter().any(|wanted| {
                        active_marks
                            .iter()
                            .any(|mark| mark.eq_ignore_ascii_case(wanted))
                    })
                {
                    continue;
                }
                let view = data.gift_view(host_elite);
                if !view.enabled {
                    continue;
                }
                let owners = if effect.receiver_own {
                    Some(owner)
                } else {
                    instance.source.house.or(Some(owner))
                };
                let gifts = self.kratos_gift_types(&view, id, instance.source.entity);
                let requests = self.kratos_gift_requests(&view, &gifts);
                self.kratos_spawn_gift_requests(
                    requests,
                    owners,
                    coord,
                    facing,
                    rules,
                    data,
                    Some(id),
                );
            }
        }
        if anims.is_empty() {
            return;
        }
        let anim_coord: crate::sim::anim_class::AnimWorldCoord = coord.into();
        for anim_name in anims {
            let type_id = self.interner.intern(anim_name.as_str());
            let _ =
                self.spawn_owned_anim(rules, type_id, anim_coord, 0, 0, owner, Some(id), Some(id));
        }
    }

    fn kratos_gift_types(
        &self,
        view: &crate::rules::kratos_attach_effect::KratosAeGiftView<'_>,
        host_id: u64,
        source_id: Option<u64>,
    ) -> Vec<String> {
        if !view.dynamic && !view.dynamic_from_source {
            return view.gifts.to_vec();
        }
        let mut gifts = Vec::new();
        if view.dynamic_from_source
            && let Some(source) = source_id
            && let Some(entity) = self.substrate.entities.get(source)
        {
            gifts.push(self.interner.resolve(entity.type_ref()).to_owned());
        }
        if view.dynamic
            && let Some(entity) = self.substrate.entities.get(host_id)
        {
            gifts.push(self.interner.resolve(entity.type_ref()).to_owned());
        }
        gifts.sort();
        gifts.dedup();
        if gifts.is_empty() {
            view.gifts.to_vec()
        } else {
            gifts
        }
    }

    fn kratos_gift_requests(
        &mut self,
        view: &crate::rules::kratos_attach_effect::KratosAeGiftView<'_>,
        gifts: &[String],
    ) -> Vec<String> {
        // `GetGiftList` (`Gift.cpp:358..422`) returns one string per spawn:
        // `RandomType` rolls `Nums` total weighted picks (one when `Nums` is
        // empty); the fixed path rolls `Bingo(Chances, index)` once per copy.
        const MAX_GIFT_SPAWNS: usize = 256;
        if gifts.is_empty() {
            return Vec::new();
        }
        let mut selected = Vec::new();
        if view.random_type {
            let times = if view.nums.is_empty() {
                1
            } else {
                view.nums
                    .iter()
                    .map(|num| i64::from((*num).max(0)))
                    .sum::<i64>()
                    .min(MAX_GIFT_SPAWNS as i64) as usize
            };
            let weights: Vec<i64> = (0..gifts.len())
                .map(|index| {
                    view.random_weights
                        .get(index)
                        .copied()
                        .filter(|weight| *weight > 0)
                        .map(i64::from)
                        .unwrap_or(1)
                })
                .collect();
            let max_value: i64 = weights.iter().sum::<i64>().max(1);
            for _ in 0..times {
                if selected.len() >= MAX_GIFT_SPAWNS {
                    break;
                }
                // `Hit` uses `RandomRanged(0, maxValue)` (inclusive); a roll
                // past the last band leaves `index = 0` as in upstream.
                let roll = i64::from(
                    self.main_rng
                        .next_range_i32_inclusive(0, max_value.min(i64::from(i32::MAX)) as i32),
                );
                let mut cursor = 0i64;
                let mut index = 0usize;
                for (candidate, weight) in weights.iter().enumerate() {
                    let next = cursor + *weight;
                    if roll >= cursor && roll < next {
                        index = candidate;
                        break;
                    }
                    cursor = next;
                }
                let chance = view.chances.get(index).copied().unwrap_or(1.0);
                if chance > 0.0
                    && kratos_bingo(&mut self.main_rng, chance)
                    && !gifts[index].is_empty()
                    && !gifts[index].eq_ignore_ascii_case("none")
                {
                    selected.push(gifts[index].clone());
                }
            }
        } else {
            'fixed: for (index, gift) in gifts.iter().enumerate() {
                if gift.is_empty() || gift.eq_ignore_ascii_case("none") {
                    continue;
                }
                let times = view
                    .nums
                    .get(index)
                    .copied()
                    .unwrap_or(1)
                    .max(0)
                    .min(MAX_GIFT_SPAWNS as i32) as usize;
                for _ in 0..times {
                    if selected.len() >= MAX_GIFT_SPAWNS {
                        break 'fixed;
                    }
                    if kratos_bingo(
                        &mut self.main_rng,
                        view.chances.get(index).copied().unwrap_or(1.0),
                    ) {
                        selected.push(gift.clone());
                    }
                }
            }
        }
        selected
    }

    fn kratos_spawn_gift_requests(
        &mut self,
        requests: Vec<String>,
        owner: Option<InternedId>,
        coord: DriveCoord,
        facing: u16,
        rules: &RuleSet,
        data: &crate::rules::kratos_attach_effect::KratosAeGiftBox,
        source_id: Option<u64>,
    ) {
        if requests.is_empty() {
            return;
        }
        let Some(owner) = owner else {
            return;
        };
        let source_health = source_id.and_then(|id| {
            let current = self.substrate.entities.health(id)?.current();
            let entity = self.substrate.entities.get(id)?;
            let strength = self
                .interner
                .object_type(entity.type_ref(), rules)
                .map(|object| object.strength)
                .unwrap_or(0);
            let percent = if current <= 0 || strength <= 0 {
                1.0
            } else {
                f64::from(current) / f64::from(strength)
            };
            Some((current, percent))
        });
        let source_health = source_health.unwrap_or((0, 1.0));
        let rx = crate::util::lepton::lepton_to_cell(coord.x).clamp(0, i32::from(u16::MAX)) as u16;
        let ry = crate::util::lepton::lepton_to_cell(coord.y).clamp(0, i32::from(u16::MAX)) as u16;
        let owner_name = self.interner.resolve(owner).to_owned();
        let host_target = source_id.and_then(|id| {
            self.substrate
                .entities
                .hot_of(id)
                .and_then(|hot| hot.attack_target().target())
        });
        let host_mission = source_id.and_then(|id| {
            self.substrate
                .entities
                .hot_of(id)
                .map(|hot| hot.current_mission())
        });
        let host_selected = source_id.is_some_and(|id| self.substrate.entities.is_selected(id));
        let facing_byte = ((i32::from(facing) + 0x800) >> 12) as u8 & 0x1F;
        // `ReleaseGifts`: `RandomRange > 0` enumerates CellSpread offsets and
        // picks one per attempt; `RandomRange <= 0` releases on the host cell.
        let offsets: Vec<(i16, i16)> = if data.random_range > 0 {
            crate::sim::cell_rect::cell_spread_offsets(data.random_range as usize).collect()
        } else {
            Vec::new()
        };
        for type_name in requests {
            let obj = self
                .interner
                .key_object_type(
                    crate::sim::intern::InternKey::Name(type_name.as_str()),
                    rules,
                )
                .cloned();
            let Some(obj) = obj else {
                continue;
            };
            let chosen = if offsets.is_empty() {
                None
            } else {
                // `RealReleaseGift`: draw `cellOffsets` indices up to `max`
                // times; each candidate must pass `IsClearToMove` with the
                // `!EmptyCell` occupancy flag. If none passes, the gift still
                // releases on the host cell.
                let mut chosen = None;
                let terrain = self.map.resolved_terrain.as_ref();
                if let Some(terrain) = terrain {
                    for _ in 0..offsets.len() {
                        let index = self
                            .main_rng
                            .next_range_i32_inclusive(0, offsets.len() as i32 - 1)
                            as usize;
                        let (ox, oy) = offsets[index];
                        let (Some(x), Some(y)) = (
                            i32::from(rx).checked_add(i32::from(ox)),
                            i32::from(ry).checked_add(i32::from(oy)),
                        ) else {
                            continue;
                        };
                        if x < 0 || y < 0 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
                            continue;
                        }
                        let Some(cell) = terrain.cell(x as u16, y as u16) else {
                            continue;
                        };
                        let args = crate::sim::cell_rect::CellPassabilityArgs {
                            speed_type: obj.speed_type,
                            ignore_infantry: !data.empty_cell,
                            ignore_vehicles: !data.empty_cell,
                            zone: None,
                            movement_zone: obj.movement_zone,
                            level: None,
                            is_bridge: cell.bridge_facts.has_structural_bridge(),
                        };
                        let map = crate::sim::cell_rect::cell_passability_map(
                            &self.substrate.raw_cell_occupation,
                            self.map.zone_grid.as_ref(),
                            self.map.resolved_terrain.as_ref(),
                            self.map.overlay_grid.as_ref(),
                        );
                        if crate::sim::cell_rect::check_cell_passability(
                            &crate::sim::cell_rect::CellRef::Real(cell),
                            args,
                            &map,
                        )
                        .admits()
                        {
                            chosen = Some((x as u16, y as u16));
                            break;
                        }
                    }
                }
                chosen
            };
            let (x, y) = chosen.unwrap_or((rx, ry));
            let placed = self.kratos_release_gift_at_cell(
                &obj,
                owner_name.as_str(),
                x,
                y,
                facing_byte,
                rules,
            );
            if let Some(gift_id) = placed {
                self.kratos_apply_gift_health(gift_id, data, source_health, rules);
                self.kratos_apply_gift_inheritance(gift_id, data, source_id, rules);
                self.kratos_attach_gift_effects(gift_id, data, Some(owner), source_id, rules);
                if host_selected {
                    self.substrate
                        .entities
                        .set_selected_without_waking(gift_id, true);
                }
                let forced = crate::rules::mission_data::MissionType::from_map_name(
                    data.force_mission.trim(),
                );
                if let Some(mission) = forced
                    && mission != crate::rules::mission_data::MissionType::None
                    && mission != crate::rules::mission_data::MissionType::Move
                {
                    self.queue_order_mission(gift_id, mission, rules);
                } else if data.inherit_target
                    && let Some(crate::sim::combat::TargetKind::Entity(target_id)) = host_target
                    && self.kratos_can_attack(gift_id, target_id, rules)
                {
                    if let Some((entity, attack_target)) =
                        self.substrate.entities.get_mut_with_attack_target(gift_id)
                    {
                        let note = entity.note_names();
                        attack_target.set(
                            Some(crate::sim::combat::TargetKind::Entity(target_id)),
                            note,
                        );
                    }
                    if let Some(mission) = host_mission
                        && mission != crate::rules::mission_data::MissionType::None
                    {
                        self.queue_order_mission(gift_id, mission, rules);
                    }
                } else if !data.remove
                    || forced == Some(crate::rules::mission_data::MissionType::Move)
                {
                    self.substrate.call_follow_ups.scatter(
                        gift_id,
                        None,
                        crate::sim::movement::ScatterFlags::new(true, false),
                    );
                }
            }
        }
    }

    fn kratos_release_gift_at_cell(
        &mut self,
        obj: &crate::rules::object_type::ObjectType,
        owner_name: &str,
        rx: u16,
        ry: u16,
        facing_byte: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        // `TryPutTechno` raises `IKnowWhatImDoing` around Unlimbo, so the
        // gift is placed on the chosen cell even while occupied.
        let z = terrain_cell_level(self.map.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
        let mut local = crate::sim::world::FrameEffects::default();
        let stable_id = self.construct_resolved_object_limbo_at_height(
            obj,
            owner_name,
            rx,
            ry,
            facing_byte,
            z,
            rules,
            &mut local,
        )?;
        let bracket = self.object_placement_scope.open();
        let placed = self.reveal_constructed_object_at_height(
            stable_id,
            rx,
            ry,
            facing_byte,
            z,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            rules,
            &mut local,
        );
        self.object_placement_scope.close(bracket);
        if placed.is_none() {
            let _ = self.discard_constructed_limbo(stable_id, rules, &mut local);
        } else {
            self.apply_world_follow_ups(rules, &mut local);
        }
        placed
    }

    fn kratos_apply_gift_health(
        &mut self,
        gift_id: u64,
        data: &crate::rules::kratos_attach_effect::KratosAeGiftBox,
        source_health: (i32, f64),
        rules: &RuleSet,
    ) {
        let change_health = data.is_transform || data.inherit_health;
        if !change_health {
            return;
        }
        let Some(entity) = self.substrate.entities.get(gift_id) else {
            return;
        };
        let strength = self
            .interner
            .object_type(entity.type_ref(), rules)
            .map(|object| object.strength)
            .unwrap_or(0);
        let health = if data.inherit_health_number {
            source_health.0
        } else if data.health_number > 0 {
            data.health_number
        } else {
            (f64::from(strength) * source_health.1) as i32
        };
        let health = health.max(1);
        if health < strength {
            if let Some(component) = self.substrate.entities.health_mut(gift_id) {
                component.set(health);
            }
        }
    }

    fn apply_kratos_gift_box_action(&mut self, action: KratosAeGiftBoxAction, rules: &RuleSet) {
        let Some((entity, status)) = self.substrate.entities.get_with_status(action.id) else {
            return;
        };
        // `ReleaseGift`: `GetRenderCoords()` (`0x41BE00`) forwards to virtual
        // `GetCoords()` (`+0x48`, building override `0x447AC0`), so the host
        // centre is used for both `RealCoords` values.
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
        );
        let host_owner = entity.owner();
        let facing = entity
            .barrel_facing
            .map(|facing| facing.destination())
            .unwrap_or(0);
        let view = action.data.gift_view(action.elite);
        let owner = action.owner.or(Some(host_owner));
        let gifts = self.kratos_gift_types(&view, action.id, action.source);
        let requests = self.kratos_gift_requests(&view, &gifts);
        self.kratos_spawn_gift_requests(
            requests,
            owner,
            coord,
            facing,
            rules,
            &action.data,
            Some(action.id),
        );
    }

    fn kratos_apply_gift_inheritance(
        &mut self,
        gift_id: u64,
        data: &crate::rules::kratos_attach_effect::KratosAeGiftBox,
        source_id: Option<u64>,
        rules: &RuleSet,
    ) {
        if !(data.inherit_experience
            || data.inherit_ammo
            || data.inherit_rof
            || (data.inherit_ae && data.remove))
        {
            return;
        }
        let Some(source_id) = source_id else {
            return;
        };
        let Some(source_entity) = self.substrate.entities.get(source_id) else {
            return;
        };
        let source_raw_veterancy = source_entity.veterancy.raw();
        let source_ammo = source_entity.ammo().map(|ammo| ammo.current());
        let source_max_ammo = self
            .interner
            .object_type(source_entity.type_ref(), rules)
            .map(|object| object.ammo)
            .unwrap_or(0);
        let Some(gift_entity) = self.substrate.entities.get(gift_id) else {
            return;
        };
        let Some(gift_object) = self.interner.object_type(gift_entity.type_ref(), rules) else {
            return;
        };
        let gift_trainable = gift_object.trainable;
        let gift_max_ammo = gift_object.ammo;
        if data.inherit_experience && gift_trainable {
            if let Some(entity) = self.substrate.entities.get_mut(gift_id) {
                entity.veterancy.inherit_raw(source_raw_veterancy);
            }
        }
        if data.inherit_ammo
            && gift_max_ammo > 1
            && source_max_ammo > 1
            && let Some(ammo) = source_ammo
            && ammo >= 0
            && let Some(component) = self
                .substrate
                .entities
                .get_mut(gift_id)
                .and_then(|entity| entity.ammo_mut())
        {
            component.set_clamped_kratos(ammo, gift_max_ammo);
        }
        let frame = self.session.binary_frame() as i32;
        if data.inherit_rof {
            let remaining = self
                .substrate
                .entities
                .hot_of(source_id)
                .map(|hot| hot.rearm_timer().remaining(frame))
                .unwrap_or(0);
            if remaining > 0
                && let Some(timer) = self.substrate.entities.rearm_timer_mut(gift_id)
            {
                timer.start(frame, remaining);
            }
        }
        // `InheritAE` (`Gift.cpp:424..484`, `GiftBox.cpp: data.Remove &&
        // InheritAE`): the box's whole AttachEffect manager moves to the gift
        // after discarding `DiscardOnTransform`, GiftBox and Transform
        // instances and anything the gift's type filter rejects. A surviving
        // instance whose source was the box rebinds to the gift and its owner.
        if data.inherit_ae && data.remove {
            let types = rules.kratos_attach_effect_types().types();
            let gift_type = self.substrate.entities.get(gift_id).and_then(|entity| {
                let owner = entity.owner();
                let category = category_of(entity.category());
                let type_id = self
                    .interner
                    .object_type(entity.type_ref(), rules)
                    .map(|object| object.id.clone())?;
                Some((owner, type_id, category))
            });
            if let Some((gift_owner, gift_type_id, gift_category)) = gift_type {
                let host_state = self
                    .substrate
                    .entities
                    .get_mut(source_id)
                    .map(|entity| entity.take_kratos_attach_effects())
                    .unwrap_or_default();
                let gift_old = self
                    .substrate
                    .entities
                    .get_mut(gift_id)
                    .map(|entity| entity.take_kratos_attach_effects())
                    .unwrap_or_default();
                let mut inherited = host_state;
                inherited.instances.retain(|instance| {
                    if instance.ended {
                        return false;
                    }
                    let Some(effect) = types.get(instance.type_index) else {
                        return false;
                    };
                    if effect.discard_on_transform
                        || effect.residual.gift_box.enabled
                        || effect.residual.transform.enabled
                    {
                        return false;
                    }
                    effect
                        .activation
                        .filter
                        .allows_techno_type(&gift_type_id, gift_category)
                });
                for instance in &mut inherited.instances {
                    if instance.source.entity == Some(source_id) {
                        instance.source.entity = Some(gift_id);
                        instance.source.house = Some(gift_owner);
                    }
                }
                if let Some(entity) = self.substrate.entities.get_mut(gift_id) {
                    entity.set_kratos_attach_effects(inherited);
                }
                if let Some(entity) = self.substrate.entities.get_mut(source_id) {
                    entity.set_kratos_attach_effects(gift_old);
                }
            }
        }
    }

    fn kratos_attach_gift_effects(
        &mut self,
        gift_id: u64,
        data: &crate::rules::kratos_attach_effect::KratosAeGiftBox,
        owner: Option<InternedId>,
        source_id: Option<u64>,
        rules: &RuleSet,
    ) {
        if !data.remove_effects.is_empty() {
            let types = rules.kratos_attach_effect_types().types();
            if let Some(entity) = self.substrate.entities.get_mut(gift_id) {
                let mut state = entity.take_kratos_attach_effects();
                state.instances.retain(|instance| {
                    let Some(effect) = types.get(instance.type_index) else {
                        return true;
                    };
                    !data
                        .remove_effects
                        .iter()
                        .any(|wanted| effect.name.eq_ignore_ascii_case(wanted))
                });
                entity.set_kratos_attach_effects(state);
            }
        }
        if data.attach_effects.is_empty() {
            return;
        }
        let ctx = KratosAeAttachContext {
            source_entity: source_id,
            source_house: owner,
            ..KratosAeAttachContext::default()
        };
        self.kratos_ae_attach_types(
            gift_id,
            &data.attach_effects,
            &data.attach_chances,
            ctx,
            rules,
        );
    }

    fn apply_kratos_transform_action(
        &mut self,
        action: KratosAeTransformAction,
        rules: &RuleSet,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(action.id) else {
            return;
        };
        let category = crate::rules::object_type::ObjectCategory::from(entity.category());
        if !matches!(
            category,
            crate::rules::object_type::ObjectCategory::Infantry
                | crate::rules::object_type::ObjectCategory::Vehicle
                | crate::rules::object_type::ObjectCategory::Aircraft
        ) || rules
            .object_in_category(category, &action.type_name)
            .is_none()
        {
            return;
        }
        let target = crate::rules::superweapon_type::DeliveryType {
            category,
            id: action.type_name,
        };
        let _ = self.convert_techno_type(action.id, &target, rules, effects);
    }

    fn apply_kratos_black_hole_action(&mut self, action: KratosAeBlackHoleAction, rules: &RuleSet) {
        if !kratos_entity_alive(&self.substrate.entities, action.host) {
            return;
        }
        let Some(host_coord) = self.substrate.entities.get(action.host).map(|entity| {
            crate::sim::movement::ground_pose::position_world_coord(&entity.position)
        }) else {
            return;
        };
        let types = rules.kratos_attach_effect_types().types();
        let max_distance = action.range.max(0.0) * 256.0;
        let mut candidates: Vec<(u64, f64)> = self
            .substrate
            .entities
            .iter_sorted()
            .filter_map(|(id, entity)| {
                if id == action.host || !kratos_entity_alive(&self.substrate.entities, id) {
                    return None;
                }
                let coord =
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position);
                let dx = f64::from(coord.x) - f64::from(host_coord.x);
                let dy = f64::from(coord.y) - f64::from(host_coord.y);
                let dist = (dx * dx + dy * dy).sqrt();
                if dist > max_distance {
                    return None;
                }
                Some((id, dist))
            })
            .collect();
        candidates.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let mut moves: Vec<(u64, [i32; 2], bool)> = Vec::new();
        for (candidate_id, dist) in candidates {
            let Some(candidate) = self.substrate.entities.get(candidate_id) else {
                continue;
            };
            let candidate_house = candidate.owner();
            let same_house = action.host_house == Some(candidate_house);
            let allied = action.host_house.is_some_and(|house| {
                self.house_alliances
                    .is_allied(&self.interner, house, candidate_house)
            });
            let civilian = crate::sim::world::house_type_is_civilian(
                &self.interner,
                &self.houses,
                candidate_house,
                rules,
            );
            let Some((candidate_type, candidate_category)) = self
                .interner
                .object_type(candidate.type_ref(), rules)
                .map(|object| (object.id.clone(), category_of(candidate.category())))
            else {
                continue;
            };
            let coord =
                crate::sim::movement::ground_pose::position_world_coord(&candidate.position);
            let in_air = {
                let cells = self
                    .map
                    .resolved_terrain
                    .as_ref()
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                let height = crate::sim::movement::air_movement::object_height_in_query(
                    coord,
                    false,
                    cells.as_ref(),
                );
                crate::sim::movement::air_movement::object_flight_predicate(true, || height, true)
            };
            if in_air && (!action.full_airspace || !action.activation.filter.affect_in_air) {
                continue;
            }
            if !action.activation.filter.allows_house(
                action.host_house.map(|house| house.index()),
                Some(candidate_house.index()),
                same_house,
                allied,
                civilian,
            ) {
                continue;
            }
            if !action
                .activation
                .filter
                .allows_techno_type(&candidate_type, candidate_category)
            {
                continue;
            }
            let marks = marks_of_entity(&mut self.substrate.entities, candidate_id, types);
            if !action.activation.filter.allows_marks(&marks) {
                continue;
            }
            let dx = f64::from(host_coord.x.wrapping_sub(coord.x));
            let dy = f64::from(host_coord.y.wrapping_sub(coord.y));
            let step = action.capture_speed.min(dist);
            let scale = if dist > 0.0 { step / dist } else { 0.0 };
            let next = [
                coord.x.wrapping_add((dx * scale) as i32),
                coord.y.wrapping_add((dy * scale) as i32),
            ];
            moves.push((candidate_id, next, action.clear_target));
        }
        for (target, xy, clear_target) in moves {
            if let Some(entity) = self.substrate.entities.get_mut(target) {
                entity.position.put_world_xy(xy);
            }
            if clear_target {
                self.substrate.call_follow_ups.target(target, None, true);
            }
        }
    }

    /// Kratos `StandEffect::UpdateStateTechno`/`CreateAndPutStand`
    /// (`StandEffect.cpp:33,225`): `UpdatePlacement(PlacementType::Remove)`
    /// keeps a Stand out of the map's cell lists, so it does not occupy
    /// cells, block movement or enter cell-based targeting. Structures use
    /// the building Mark(REMOVE) transaction to release every foundation
    /// cell instead of only the origin cell.
    fn kratos_stand_drop_placement(&mut self, stand_id: u64, rules: &RuleSet) {
        let Some(category) = self
            .substrate
            .entities
            .get(stand_id)
            .map(|entity| entity.category())
        else {
            return;
        };
        if category == crate::map::entities::EntityCategory::Structure {
            let _ =
                self.unmark_entity_remove(stand_id, crate::sim::world::UninitContext::new(rules));
            return;
        }
        let bounds = self.playfield_bounds();
        let _ = crate::sim::movement::foot_mark::foot_mark_remove(
            bounds,
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            stand_id,
            rules,
            Some(rules.overlay_registry()),
        );
    }

    fn kratos_remove_stand_entity(&mut self, stand_id: u64, explode: bool, rules: &RuleSet) {
        if !kratos_entity_alive(&self.substrate.entities, stand_id) {
            return;
        }
        if explode {
            self.queue_kratos_c4_damage(stand_id, None, rules);
        } else {
            if let Some(entity) = self.substrate.entities.get_mut(stand_id) {
                let mut state = entity.take_kratos_attach_effects();
                if state.stand_link.take().is_some() {
                    entity.set_kratos_attach_effects(state);
                }
            }
            self.substrate
                .call_follow_ups
                .push(crate::sim::world::CallFollowUp::Teardown(
                    crate::sim::world::Teardown::UnInit {
                        id: stand_id,
                        effects: true,
                    },
                ));
        }
    }

    fn kratos_attach_stand_effects(
        &mut self,
        host_id: u64,
        stand_id: u64,
        source: KratosAeSource,
        data: &crate::rules::kratos_attach_effect::KratosAeStand,
        stand_owner: InternedId,
        rules: &RuleSet,
    ) {
        if !data.attach {
            return;
        }
        if !data.attach_effects.is_empty() {
            self.kratos_ae_attach_types(
                stand_id,
                &data.attach_effects,
                &[],
                KratosAeAttachContext {
                    source_entity: Some(stand_id),
                    source_house: Some(stand_owner),
                    ..Default::default()
                },
                rules,
            );
        }
        let Some(host_owner) = self
            .substrate
            .entities
            .get(host_id)
            .map(|entity| entity.owner())
        else {
            return;
        };
        if !data.attach_effects_from_master.is_empty() {
            self.kratos_ae_attach_types(
                stand_id,
                &data.attach_effects_from_master,
                &[],
                KratosAeAttachContext {
                    source_entity: Some(host_id),
                    source_house: Some(host_owner),
                    ..Default::default()
                },
                rules,
            );
        }
        if !data.attach_effects_from_source.is_empty() {
            self.kratos_ae_attach_types(
                stand_id,
                &data.attach_effects_from_source,
                &[],
                KratosAeAttachContext {
                    source_entity: source.entity,
                    source_house: source.house,
                    ..Default::default()
                },
                rules,
            );
        }
        let master_is_spawned = self
            .substrate
            .entities
            .get(host_id)
            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.missile_spawn || object.spawned);
        if !data.attach_effects_from_spawn_owner.is_empty() && master_is_spawned {
            self.kratos_ae_attach_types(
                stand_id,
                &data.attach_effects_from_spawn_owner,
                &[],
                KratosAeAttachContext {
                    source_entity: Some(host_id),
                    source_house: Some(host_owner),
                    ..Default::default()
                },
                rules,
            );
        }
    }

    fn apply_kratos_stand_action(
        &mut self,
        action: KratosAeStandAction,
        rules: &RuleSet,
        effects: &mut crate::sim::world::FrameEffects<'_>,
        train_mark_index: &mut usize,
    ) {
        match action.kind {
            KratosAeStandActionKind::Spawn => {
                if action.stand_id.is_none() {
                    self.spawn_kratos_stand(action, rules);
                }
            }
            KratosAeStandActionKind::Remove { explode } => {
                let Some(stand_id) = action.stand_id else {
                    return;
                };
                if kratos_entity_alive(&self.substrate.entities, stand_id) {
                    self.kratos_remove_stand_entity(stand_id, explode, rules);
                }
                if let Some(entity) = self.substrate.entities.get_mut(action.host) {
                    let mut state = entity.take_kratos_attach_effects();
                    if let Some(instance) = state.instances.get_mut(action.instance) {
                        instance.stand_id = None;
                    }
                    entity.set_kratos_attach_effects(state);
                }
            }
            KratosAeStandActionKind::Sync => {
                let Some(stand_id) = action.stand_id else {
                    return;
                };
                if !kratos_entity_alive(&self.substrate.entities, stand_id) {
                    return;
                }
                let host_sinking = self
                    .substrate
                    .entities
                    .get(action.host)
                    .is_some_and(|entity| entity.sinking().is_active());
                // Kratos `StandEffect::UpdateStateTechno` (`StandEffect.cpp:214`):
                // a sinking host removes its Stand peacefully when
                // `RemoveAtSinking` is set.
                if action.data.remove_at_sinking && host_sinking {
                    self.kratos_remove_stand_entity(stand_id, false, rules);
                    if let Some(entity) = self.substrate.entities.get_mut(action.host) {
                        let mut state = entity.take_kratos_attach_effects();
                        if let Some(instance) = state.instances.get_mut(action.instance) {
                            instance.stand_id = None;
                        }
                        entity.set_kratos_attach_effects(state);
                    }
                    return;
                }
                self.kratos_stand_drop_placement(stand_id, rules);
                let host_going_down = host_sinking
                    || self
                        .substrate
                        .entities
                        .get(action.host)
                        .is_some_and(|entity| entity.crash.is_crashing());
                let frame = self.session.binary_frame();
                let train_mark = if action.data.is_train {
                    kratos_train_stand_mark(
                        &self.substrate.entities,
                        &self.interner,
                        rules,
                        action.host,
                        train_mark_index,
                    )
                } else {
                    None
                };
                let (coord, mark_facing) = if let Some(mark) = train_mark {
                    mark
                } else {
                    let Some(mark) = kratos_offset_mark(
                        &mut self.substrate.entities,
                        &self.interner,
                        rules,
                        action.host,
                        &action.data.offset,
                        frame,
                    ) else {
                        return;
                    };
                    mark
                };
                // Kratos `StandEffect::UpdateLocation` (`StandEffect.cpp:571`):
                // the mark moved when its non-empty world coordinate differs
                // from the previous frame's; `_walkRateTimer` (a CDTimerClass)
                // ticks once per logic frame regardless of the master's motion.
                let coord_xyz = [coord.x, coord.y, coord.z];
                if let Some(entity) = self.substrate.entities.get_mut(action.host) {
                    let mut state = entity.take_kratos_attach_effects();
                    if let Some(instance) = state.instances.get_mut(action.instance) {
                        if coord_xyz != [0, 0, 0] && !instance.stand_is_moving {
                            instance.stand_is_moving = instance.stand_last_location != coord_xyz;
                        }
                        instance.stand_last_location = coord_xyz;
                        if instance.stand_walk_timer > 0 {
                            instance.stand_walk_timer -= 1;
                        }
                    }
                    entity.set_kratos_attach_effects(state);
                }
                let Some(host_owner) = self
                    .substrate
                    .entities
                    .get(action.host)
                    .map(|entity| entity.owner())
                else {
                    return;
                };
                let Some(mut stand_owner) = self
                    .substrate
                    .entities
                    .get(stand_id)
                    .map(|entity| entity.owner())
                else {
                    return;
                };
                if action.data.same_house
                    && (action.receiver_own || action.data.is_virtual_turret)
                    && stand_owner != host_owner
                {
                    self.change_owner_with_rules(
                        stand_id,
                        host_owner,
                        rules,
                        Some(rules.overlay_registry()),
                        effects,
                    );
                    stand_owner = self
                        .substrate
                        .entities
                        .get(stand_id)
                        .map(|entity| entity.owner())
                        .unwrap_or(stand_owner);
                }
                let (
                    stand_has_turret,
                    stand_turret_spins,
                    stand_ammo_max,
                    stand_trainable,
                    stand_jumpjet,
                    stand_is_foot,
                ) = self
                    .substrate
                    .entities
                    .get(stand_id)
                    .and_then(|entity| {
                        let has_turret = entity.barrel_facing.is_some();
                        let is_foot = entity.category().is_foot();
                        self.interner
                            .object_type(entity.type_ref(), rules)
                            .map(|object| {
                                (
                                    has_turret,
                                    object.turret_spins,
                                    object.ammo,
                                    object.trainable,
                                    object.jumpjet,
                                    is_foot,
                                )
                            })
                    })
                    .unwrap_or((false, false, 0, false, false, false));
                let stand_on_bridge = self
                    .substrate
                    .entities
                    .get_with_core(stand_id)
                    .is_some_and(|(_, core)| core.status().on_bridge());
                let stick_to_floor = action.data.same_moving
                    && action.data.stick_on_floor
                    && !action.data.is_train
                    && !stand_jumpjet
                    && stand_is_foot
                    && !host_going_down
                    && {
                        let host_world = self.substrate.entities.get(action.host).map(|entity| {
                            crate::sim::movement::ground_pose::position_world_coord(
                                &entity.position,
                            )
                        });
                        host_world.is_some_and(|host| {
                            let host_on_bridge = self
                                .substrate
                                .entities
                                .get_with_core(action.host)
                                .is_some_and(|(_, core)| core.status().on_bridge());
                            let ground = crate::sim::movement::ground_pose::ground_surface_z_at(
                                [host.x, host.y],
                                host_on_bridge,
                                self.map.resolved_terrain.as_ref(),
                                self.map.path_grid.as_deref(),
                            );
                            ground.map_or(true, |ground| host.z <= ground)
                        })
                    };
                let terrain = self.map.resolved_terrain.as_ref();
                let path_grid = self.map.path_grid.as_deref();
                if let Some(entity) = self.substrate.entities.get_mut(stand_id) {
                    entity.position.put_location(coord);
                    if stick_to_floor {
                        entity
                            .position
                            .set_height(stand_on_bridge, 0, terrain, path_grid);
                    }
                }
                self.sync_kratos_stand_display_layer(stand_id, action.host, rules);
                let stand_target = self
                    .substrate
                    .entities
                    .hot_of(stand_id)
                    .and_then(|hot| hot.attack_target().target());
                if !action.data.free_direction {
                    let force_body = stand_has_turret || action.data.lock_direction;
                    let sync_turret = (stand_target.is_none() || action.data.lock_direction)
                        && !stand_turret_spins;
                    let desired_barrel = sync_turret && stand_has_turret;
                    let desired_body = sync_turret && !stand_has_turret && !force_body;
                    if let Some((entity, body)) =
                        self.substrate.entities.get_mut_with_body_facing(stand_id)
                    {
                        if force_body {
                            body.snap(mark_facing, frame);
                        }
                        if desired_body {
                            body.set(mark_facing, frame);
                        }
                        if desired_barrel && let Some(barrel) = entity.barrel_facing.as_mut() {
                            barrel.set(mark_facing, frame);
                        }
                    }
                }
                // Kratos `StandEffect::UpdateStateTechno` (`StandEffect.cpp:251..257`):
                // while the master is sinking or crashing, its Stand keeps
                // following position/facing but loses its target and sleeps.
                if host_going_down {
                    if let Some((entity, attack_target)) =
                        self.substrate.entities.get_mut_with_attack_target(stand_id)
                    {
                        let note = entity.note_names();
                        attack_target.set(None, note);
                    }
                    let stand_mission = self
                        .substrate
                        .entities
                        .hot_of(stand_id)
                        .map(|hot| hot.current_mission());
                    if stand_mission != Some(crate::rules::mission_data::MissionType::Sleep) {
                        self.queue_order_mission(
                            stand_id,
                            crate::rules::mission_data::MissionType::Sleep,
                            rules,
                        );
                    }
                    return;
                }
                // Kratos `StandEffect::OnGScreenRender` (`StandEffect.cpp:759..824`):
                // copy the master's tilt angles into a non-building Foot Stand,
                // rotated by the facing difference, and zero its own rates.
                if action.data.same_tilter && !action.data.is_train && stand_is_foot {
                    let master_bits = self
                        .substrate
                        .entities
                        .get(action.host)
                        .and_then(|entity| entity.rocking())
                        .map(|rocking| rocking.native_bits())
                        .unwrap_or([0; 4]);
                    let master_facing = self
                        .substrate
                        .entities
                        .get_mut_with_body_facing(action.host)
                        .map(|(_, body)| body.current(frame))
                        .unwrap_or(0);
                    let stand_facing = self
                        .substrate
                        .entities
                        .get_mut_with_body_facing(stand_id)
                        .map(|(_, body)| body.current(frame))
                        .unwrap_or(master_facing);
                    let needs_state = master_bits[0] != 0
                        || master_bits[1] != 0
                        || self
                            .substrate
                            .entities
                            .get(stand_id)
                            .is_some_and(|entity| entity.rocking().is_some());
                    if needs_state && let Some(entity) = self.substrate.entities.get_mut(stand_id) {
                        entity.rocking_mut().sync_tilt_from(
                            crate::util::native_x87::NativeF32Bits::from_bits(master_bits[0]),
                            crate::util::native_x87::NativeF32Bits::from_bits(master_bits[1]),
                            stand_facing,
                            master_facing,
                        );
                    }
                }
                if action.data.same_ammo && stand_ammo_max > 0 {
                    if let Some(host_ammo) = self
                        .substrate
                        .entities
                        .get(action.host)
                        .and_then(|entity| entity.ammo())
                        .map(|ammo| ammo.current())
                    {
                        if let Some(ammo) = self
                            .substrate
                            .entities
                            .get_mut(stand_id)
                            .and_then(|entity| entity.ammo_mut())
                        {
                            ammo.set_clamped_kratos(host_ammo, stand_ammo_max);
                        }
                    }
                }
                if stand_trainable {
                    let master_is_spawned = self
                        .substrate
                        .entities
                        .get(action.host)
                        .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                        .is_some_and(|object| object.missile_spawn || object.spawned);
                    let spawn_owner_id = self
                        .substrate
                        .entities
                        .get(action.host)
                        .and_then(|entity| entity.seldom.spawn_owner_id.owner());
                    let promote_source = if action.data.promote_from_spawn_owner
                        && master_is_spawned
                        && spawn_owner_id
                            .is_some_and(|id| kratos_entity_alive(&self.substrate.entities, id))
                    {
                        spawn_owner_id
                    } else if action.data.promote_from_master {
                        Some(action.host)
                    } else {
                        None
                    };
                    if let Some(source_id) = promote_source
                        && let Some(rank_u16) = self
                            .substrate
                            .entities
                            .get(source_id)
                            .map(|entity| entity.veterancy.rank())
                        && let Some(stand_entity) = self.substrate.entities.get_mut(stand_id)
                    {
                        match crate::sim::combat::veterancy::rank_from_u16(rank_u16) {
                            crate::sim::combat::veterancy::VeterancyRank::Rookie => {
                                stand_entity.veterancy.set_rookie();
                            }
                            crate::sim::combat::veterancy::VeterancyRank::Veteran => {
                                stand_entity.veterancy.set_veteran();
                            }
                            crate::sim::combat::veterancy::VeterancyRank::Elite => {
                                stand_entity.veterancy.set_elite();
                            }
                        }
                    }
                }
                let host_is_building = self
                    .substrate
                    .entities
                    .get(action.host)
                    .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                    .is_some_and(|object| {
                        matches!(
                            object.category,
                            crate::rules::object_type::ObjectCategory::Building
                        )
                    });
                let host_mission = self
                    .substrate
                    .entities
                    .hot_of(action.host)
                    .map(|hot| hot.current_mission());
                let host_is_moving = !host_is_building
                    && (matches!(
                        host_mission,
                        Some(
                            crate::rules::mission_data::MissionType::Move
                                | crate::rules::mission_data::MissionType::AttackMove
                        )
                    ) || self
                        .substrate
                        .entities
                        .get(action.host)
                        .is_some_and(|entity| {
                            crate::sim::movement::motion_query::is_moving(entity) == Some(true)
                        }));
                let low_power = self
                    .power_states
                    .get(&host_owner)
                    .is_some_and(|state| state.low_power());
                let host_offline =
                    host_is_building && self.substrate.entities.is_offline(action.host);
                let power_off = action.data.activation.powered && (low_power || host_offline);
                let can_fire = !power_off && (action.data.mobile_fire || !host_is_moving);
                let follow_master = stand_owner == host_owner;
                let stand_mission = self
                    .substrate
                    .entities
                    .hot_of(stand_id)
                    .map(|hot| hot.current_mission());
                if !can_fire {
                    if let Some((entity, attack_target)) =
                        self.substrate.entities.get_mut_with_attack_target(stand_id)
                    {
                        let note = entity.note_names();
                        attack_target.set(None, note);
                    }
                    if stand_mission != Some(crate::rules::mission_data::MissionType::Sleep) {
                        self.queue_order_mission(
                            stand_id,
                            crate::rules::mission_data::MissionType::Sleep,
                            rules,
                        );
                    }
                } else if follow_master
                    && let Some(mission) = host_mission
                    && matches!(
                        mission,
                        crate::rules::mission_data::MissionType::Guard
                            | crate::rules::mission_data::MissionType::AreaGuard
                    )
                    && stand_mission != Some(crate::rules::mission_data::MissionType::Attack)
                {
                    self.queue_order_mission(stand_id, mission, rules);
                }
                let host_target = self
                    .substrate
                    .entities
                    .hot_of(action.host)
                    .and_then(|hot| hot.attack_target().target());
                let mut next_target: Option<Option<crate::sim::combat::TargetKind>> = None;
                if action.data.force_attack_master {
                    if !power_off
                        && kratos_entity_alive(&self.substrate.entities, action.host)
                        && self.kratos_can_attack(stand_id, action.host, rules)
                    {
                        next_target =
                            Some(Some(crate::sim::combat::TargetKind::Entity(action.host)));
                    }
                } else if follow_master {
                    let current = self
                        .substrate
                        .entities
                        .hot_of(stand_id)
                        .and_then(|hot| hot.attack_target().target());
                    if let Some(crate::sim::combat::TargetKind::Entity(target_id)) = current {
                        if !self.kratos_can_attack(stand_id, target_id, rules) {
                            next_target = Some(None);
                        }
                    }
                    match host_target {
                        Some(crate::sim::combat::TargetKind::Entity(target_id)) => {
                            if action.data.same_target
                                && can_fire
                                && self.kratos_can_attack(stand_id, target_id, rules)
                            {
                                next_target =
                                    Some(Some(crate::sim::combat::TargetKind::Entity(target_id)));
                            }
                        }
                        Some(target) => {
                            if action.data.same_target && can_fire {
                                next_target = Some(Some(target));
                            }
                        }
                        None => {
                            if action.data.same_lose_target || !can_fire {
                                next_target = Some(None);
                            }
                        }
                    }
                }
                let targeting_blocked = {
                    let in_air = kratos_attach_fire_target_in_air(
                        &self.substrate.entities,
                        self.map.resolved_terrain.as_ref(),
                        &crate::sim::combat::TargetKind::Entity(stand_id),
                    );
                    match action.data.targeting {
                        crate::rules::kratos_attach_effect::KratosAeStandTargeting::Both => false,
                        crate::rules::kratos_attach_effect::KratosAeStandTargeting::Land => in_air,
                        crate::rules::kratos_attach_effect::KratosAeStandTargeting::Air => !in_air,
                    }
                };
                if targeting_blocked {
                    next_target = Some(None);
                }
                if let Some(target) = next_target
                    && let Some((entity, attack_target)) =
                        self.substrate.entities.get_mut_with_attack_target(stand_id)
                {
                    let note = entity.note_names();
                    attack_target.set(target, note);
                }
                // Kratos `StandEffect::UpdateStateTechno` (`StandEffect.cpp:483..559`):
                // a Drive/Walk/Mech Foot Stand follows a moving master's facing,
                // advances its WalkRate body-animation counter, and mirrors
                // StandIsMoving plus the Walk/Mech animation bytes. Stopping the
                // master clears those bytes and the location-change latch.
                if (action.data.is_train || action.data.same_moving) && stand_is_foot {
                    let stand_loco_kind = self
                        .substrate
                        .entities
                        .get(stand_id)
                        .and_then(|entity| entity.locomotor.as_ref())
                        .map(|loco| loco.active_kind());
                    let supported = matches!(
                        stand_loco_kind,
                        Some(
                            crate::rules::locomotor_type::LocomotorKind::Drive
                                | crate::rules::locomotor_type::LocomotorKind::Walk
                                | crate::rules::locomotor_type::LocomotorKind::Mech
                        )
                    );
                    if supported {
                        let (location_moving, mut walk_timer) = self
                            .substrate
                            .entities
                            .get(action.host)
                            .and_then(|entity| {
                                entity
                                    .kratos_attach_effects()
                                    .instances
                                    .get(action.instance)
                            })
                            .map(|instance| (instance.stand_is_moving, instance.stand_walk_timer))
                            .unwrap_or((false, 0));
                        let clear_location_moving = !host_is_moving;
                        if host_is_moving && !host_going_down && location_moving {
                            if !action.data.is_train
                                && let Some(master_facing) = self
                                    .substrate
                                    .entities
                                    .get_mut_with_body_facing(action.host)
                                    .map(|(_, body)| body.current(frame))
                                && let Some((_, body)) =
                                    self.substrate.entities.get_mut_with_body_facing(stand_id)
                            {
                                body.snap(master_facing, frame);
                            }
                            if walk_timer <= 0 {
                                let walk_rate = self
                                    .substrate
                                    .entities
                                    .get(stand_id)
                                    .and_then(|entity| {
                                        self.interner.object_type(entity.type_ref(), rules)
                                    })
                                    .map(|object| object.walk_rate)
                                    .unwrap_or(0);
                                if let Some(counter) =
                                    self.substrate.entities.body_frame_counter_mut(stand_id)
                                {
                                    crate::sim::animation::tick_foot_body_frame_counter(
                                        counter, true,
                                    );
                                }
                                walk_timer = walk_rate.max(0);
                            }
                            if let Some(entity) = self.substrate.entities.get_mut(stand_id) {
                                match stand_loco_kind {
                                    Some(crate::rules::locomotor_type::LocomotorKind::Walk) => {
                                        if let Some(loco) = entity.locomotor.as_mut() {
                                            loco.write_walk_animation_moving(true);
                                        }
                                    }
                                    Some(crate::rules::locomotor_type::LocomotorKind::Mech) => {
                                        if let Some(loco) = entity.locomotor.as_mut() {
                                            loco.write_mech_moving(true);
                                        }
                                    }
                                    _ => {}
                                }
                                let mut state = entity.take_kratos_attach_effects();
                                if let Some(link) = state.stand_link.as_mut() {
                                    link.stand_is_moving = true;
                                }
                                entity.set_kratos_attach_effects(state);
                            }
                        } else if clear_location_moving {
                            if location_moving {
                                if let Some(entity) = self.substrate.entities.get_mut(stand_id) {
                                    match stand_loco_kind {
                                        Some(crate::rules::locomotor_type::LocomotorKind::Walk) => {
                                            if let Some(loco) = entity.locomotor.as_mut() {
                                                loco.write_walk_animation_moving(false);
                                            }
                                        }
                                        Some(crate::rules::locomotor_type::LocomotorKind::Mech) => {
                                            if let Some(loco) = entity.locomotor.as_mut() {
                                                loco.write_mech_moving(false);
                                            }
                                        }
                                        _ => {}
                                    }
                                    let mut state = entity.take_kratos_attach_effects();
                                    if let Some(link) = state.stand_link.as_mut() {
                                        link.stand_is_moving = false;
                                    }
                                    entity.set_kratos_attach_effects(state);
                                }
                            }
                        }
                        if let Some(entity) = self.substrate.entities.get_mut(action.host) {
                            let mut state = entity.take_kratos_attach_effects();
                            if let Some(instance) = state.instances.get_mut(action.instance) {
                                instance.stand_walk_timer = walk_timer;
                                if clear_location_moving {
                                    instance.stand_is_moving = false;
                                }
                            }
                            entity.set_kratos_attach_effects(state);
                        }
                    }
                }
            }
        }
    }

    fn spawn_kratos_stand(&mut self, action: KratosAeStandAction, rules: &RuleSet) {
        let Some(host_owner) = self
            .substrate
            .entities
            .get(action.host)
            .map(|entity| entity.owner())
        else {
            return;
        };
        let frame = self.session.binary_frame();
        let master_is_spawned = self
            .substrate
            .entities
            .get(action.host)
            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.missile_spawn || object.spawned);
        let Some((coord, mark_facing)) = kratos_offset_mark(
            &mut self.substrate.entities,
            &self.interner,
            rules,
            action.host,
            &action.data.offset,
            frame,
        ) else {
            return;
        };
        let Some(object) = self
            .interner
            .key_object_type(
                crate::sim::intern::InternKey::Name(action.data.type_name.as_str()),
                rules,
            )
            .cloned()
        else {
            return;
        };
        let owner = action.source.house.unwrap_or(host_owner);
        let owner_name = self.interner.resolve(owner).to_owned();
        let rx = crate::util::lepton::lepton_to_cell(coord.x).clamp(0, i32::from(u16::MAX)) as u16;
        let ry = crate::util::lepton::lepton_to_cell(coord.y).clamp(0, i32::from(u16::MAX)) as u16;
        let facing_byte = ((i32::from(mark_facing) + 0x800) >> 12) as u8 & 0x1F;
        let Some(stand_id) =
            self.kratos_release_gift_at_cell(&object, &owner_name, rx, ry, facing_byte, rules)
        else {
            return;
        };
        if let Some(entity) = self.substrate.entities.get_mut(stand_id) {
            entity.position.put_location(coord);
        }
        self.kratos_stand_drop_placement(stand_id, rules);
        if let Some((entity, body)) = self.substrate.entities.get_mut_with_body_facing(stand_id) {
            body.snap(mark_facing, frame);
            if let Some(barrel) = entity.barrel_facing.as_mut() {
                barrel.snap(mark_facing, frame);
            }
        }
        if let Some(entity) = self.substrate.entities.get_mut(action.host) {
            let mut state = entity.take_kratos_attach_effects();
            if let Some(instance) = state.instances.get_mut(action.instance) {
                instance.stand_id = Some(stand_id);
            }
            entity.set_kratos_attach_effects(state);
        }
        if let Some(entity) = self.substrate.entities.get_mut(stand_id) {
            let mut state = entity.take_kratos_attach_effects();
            state.stand_link = Some(KratosAeStandLink {
                master: action.host,
                master_is_spawned,
                stand_is_moving: false,
                data: action.data.clone(),
            });
            entity.set_kratos_attach_effects(state);
        }
        let is_building = matches!(
            object.category,
            crate::rules::object_type::ObjectCategory::Building
        );
        let controlled_by_human = self
            .houses
            .get(&owner)
            .is_some_and(|house| house.is_human());
        let mission = if is_building || controlled_by_human {
            crate::rules::mission_data::MissionType::Guard
        } else {
            crate::rules::mission_data::MissionType::Hunt
        };
        self.queue_order_mission(stand_id, mission, rules);
        self.kratos_attach_stand_effects(
            action.host,
            stand_id,
            action.source,
            &action.data,
            owner,
            rules,
        );
        if action.data.attack_source
            && let Some(source_id) = action.source.entity
            && kratos_entity_alive(&self.substrate.entities, source_id)
            && self.kratos_can_attack(stand_id, source_id, rules)
            && let Some((entity, attack_target)) =
                self.substrate.entities.get_mut_with_attack_target(stand_id)
        {
            let note = entity.note_names();
            attack_target.set(
                Some(crate::sim::combat::TargetKind::Entity(source_id)),
                note,
            );
        }
    }

    fn apply_kratos_ae_actions(
        &mut self,
        id: u64,
        actions: KratosAeFrameActions,
        rules: &RuleSet,
        _effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        if let Some(destroy) = actions.destroy_self.into_iter().next() {
            let alive = self
                .substrate
                .entities
                .get_with_core(id)
                .is_some_and(|(entity, core)| entity_alive(entity, &core));
            if alive {
                if destroy.peaceful {
                    let owner = self.substrate.entities.get(id).map(|entity| entity.owner());
                    if let Some(health) = self.substrate.entities.health_mut(id) {
                        health.set(0);
                    }
                    self.substrate
                        .call_follow_ups
                        .push(crate::sim::world::CallFollowUp::Teardown(
                            crate::sim::world::Teardown::RecordKillAndUnInit {
                                id,
                                source: crate::sim::combat::KillSource::House(owner),
                            },
                        ));
                } else {
                    self.queue_kratos_c4_damage(id, None, rules);
                }
            }
        }
        for action in actions.broadcast {
            self.apply_kratos_broadcast_action(action, rules);
        }
        for action in actions.attack_beacon {
            self.apply_kratos_attack_beacon_action(action, rules);
        }
        for action in actions.auto_weapon {
            let fired = self.fire_custom_weapon_now_with_range(
                action.shooter,
                action.target,
                action.weapon_name.as_str(),
                action.weapon_index,
                true,
                action.attacker_override,
                action.owner_override,
                Some(action.launch),
                action.target_point,
                rules,
                Some(rules.overlay_registry()),
                _effects,
            );
            if fired {
                let rof_key = format!(
                    "auto_weapon:rof:{}",
                    action.weapon_name.to_ascii_lowercase()
                );
                let ready = self
                    .session
                    .binary_frame()
                    .min(i32::MAX as u32)
                    .saturating_add(action.rof_ticks.max(0) as u32);
                let host = action.holder;
                let instance = action.instance;
                let fire_once = action.fire_once;
                if let Some(mut state) = self
                    .substrate
                    .entities
                    .get_mut(host)
                    .map(|entity| entity.take_kratos_attach_effects())
                {
                    if let Some(entry) = state.instances.get_mut(instance) {
                        entry.counters.insert(rof_key, ready as i32);
                        if fire_once {
                            entry.ended = true;
                            entry.counters.insert("auto_weapon:used".to_owned(), 1);
                        }
                    }
                    put_state(&mut self.substrate.entities, host, state);
                }
            }
        }
        for action in actions.animation {
            self.apply_kratos_animation_action(action, rules);
        }
        for action in actions.teleport {
            if let Some((entity, attack_target)) = self
                .substrate
                .entities
                .get_mut_with_attack_target(action.id)
            {
                entity.position.put_location(action.destination);
                if action.clear_target {
                    let note = entity.note_names();
                    attack_target.set(None, note);
                }
            }
        }
        for action in actions.transform {
            self.apply_kratos_transform_action(action, rules, _effects);
        }
        for action in actions.gift_box {
            self.apply_kratos_gift_box_action(action, rules);
        }
        for action in actions.host {
            self.apply_kratos_gift_box_action(action, rules);
        }
        let mut train_mark_index = 0usize;
        for action in actions.stand {
            self.apply_kratos_stand_action(action, rules, _effects, &mut train_mark_index);
        }
        for action in actions.scatter {
            if let Some((rx, ry)) = action.destination {
                self.substrate.call_follow_ups.destination(
                    action.id,
                    Some(crate::sim::components::NavTargetRef::cell(rx, ry)),
                    true,
                );
            } else {
                self.substrate.call_follow_ups.scatter(
                    action.id,
                    None,
                    crate::sim::movement::ScatterFlags::new(true, false),
                );
            }
        }
        for action in actions.black_hole {
            self.apply_kratos_black_hole_action(action, rules);
        }
        for tick in actions.damage_self {
            if self.substrate.entities.get(id).is_none() {
                break;
            }
            let warhead_name = if tick.warhead.is_empty() {
                rules.bridge_warheads.c4_name.as_str()
            } else if rules.warhead(&tick.warhead).is_some() {
                tick.warhead.as_str()
            } else {
                rules.bridge_warheads.c4_name.as_str()
            };
            let Some(warhead) = rules.warhead(warhead_name).cloned() else {
                continue;
            };
            let impact_location = self.substrate.entities.get(id).map(|entity| {
                let coord =
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position);
                crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z)
            });
            if tick.peaceful {
                let current = self
                    .substrate
                    .entities
                    .health(id)
                    .map(|health| health.current())
                    .unwrap_or(0);
                if current <= 0 {
                    continue;
                }
                let multiplier = if tick.ignore_armor {
                    1.0_f64
                } else {
                    let armor = self
                        .substrate
                        .entities
                        .get(id)
                        .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                        .map(|object| object.armor_id())
                        .unwrap_or(crate::rules::armor::ArmorId::NONE);
                    f64::from_bits(warhead.interaction(armor).multiplier().bits())
                };
                let real_damage = crate::sim::combat::damage::kernel::apply_warhead_damage(
                    tick.damage,
                    warhead.cell_spread_f64,
                    warhead.percent_at_max_f64,
                    crate::util::native_x87::NativeF64Bits::from_bits(multiplier.to_bits()),
                    0,
                    self.session.no_damage(),
                    rules.combat_damage.max_damage,
                );
                if real_damage >= current && real_damage > 0 {
                    let owner = self.substrate.entities.get(id).map(|entity| entity.owner());
                    if let Some(health) = self.substrate.entities.health_mut(id) {
                        health.set(0);
                    }
                    self.substrate
                        .call_follow_ups
                        .push(crate::sim::world::CallFollowUp::Teardown(
                            crate::sim::world::Teardown::RecordKillAndUnInit {
                                id,
                                source: crate::sim::combat::KillSource::House(owner),
                            },
                        ));
                    break;
                }
                if real_damage != 0
                    && let Some(health) = self.substrate.entities.health_mut(id)
                {
                    health.heal(-real_damage);
                }
                if tick.warhead_anim
                    && let Some(location) = impact_location
                {
                    self.play_kratos_warhead_anim_at(rules, &warhead, real_damage, location);
                }
            } else {
                let cloaked = self
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|entity| entity.cloak())
                    .is_some_and(|cloak| cloak.state() != 0);
                let mut anim_damage = tick.damage;
                if tick.damage > 0 && cloaked && !tick.decloak {
                    let current = self
                        .substrate
                        .entities
                        .health(id)
                        .map(|health| health.current())
                        .unwrap_or(0);
                    let multiplier = if tick.ignore_armor {
                        1.0_f64
                    } else {
                        let armor = self
                            .substrate
                            .entities
                            .get(id)
                            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                            .map(|object| object.armor_id())
                            .unwrap_or(crate::rules::armor::ArmorId::NONE);
                        f64::from_bits(warhead.interaction(armor).multiplier().bits())
                    };
                    let real_damage = crate::sim::combat::damage::kernel::apply_warhead_damage(
                        tick.damage,
                        warhead.cell_spread_f64,
                        warhead.percent_at_max_f64,
                        crate::util::native_x87::NativeF64Bits::from_bits(multiplier.to_bits()),
                        0,
                        self.session.no_damage(),
                        rules.combat_damage.max_damage,
                    );
                    anim_damage = real_damage;
                    // `DamageSelfEffect.cpp:117`: a cloaked target hit without
                    // `Decloak=yes` must not enter `ReceiveDamage` unless the
                    // hit is lethal; subtract health directly instead.
                    if real_damage < current {
                        if let Some(health) = self.substrate.entities.health_mut(id) {
                            health.set(current - real_damage);
                        }
                        if tick.warhead_anim
                            && let Some(location) = impact_location
                        {
                            self.play_kratos_warhead_anim_at(
                                rules,
                                &warhead,
                                anim_damage,
                                location,
                            );
                        }
                        continue;
                    }
                }
                let attacker = tick
                    .source
                    .filter(|source| *source != id && *source != 0)
                    .unwrap_or(crate::sim::combat::RAD_NO_ATTACKER);
                let crewed = self
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                    .is_some_and(|object| object.crewed);
                let warhead_ref = self.interner.intern(&warhead.id);
                let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                    id,
                    tick.damage,
                    0,
                    attacker,
                    tick.source_house,
                    warhead_ref,
                    crate::sim::combat::ReceiverCallFlags {
                        ignore_defenses: tick.ignore_armor,
                        arg6: crewed,
                    },
                );
                self.substrate
                    .call_follow_ups
                    .push(crate::sim::world::CallFollowUp::Damage(
                        crate::sim::world::DamageNote::Object(event),
                    ));
                if tick.warhead_anim
                    && let Some(location) = impact_location
                {
                    self.play_kratos_warhead_anim_at(rules, &warhead, anim_damage, location);
                }
            }
        }
    }

    fn queue_kratos_c4_damage(
        &mut self,
        id: u64,
        attacker: Option<(u64, Option<InternedId>)>,
        rules: &RuleSet,
    ) {
        let Some(health) = self
            .substrate
            .entities
            .health(id)
            .map(|health| health.current())
        else {
            return;
        };
        let crewed = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.crewed);
        let warhead_ref = self.interner.intern(&rules.bridge_warheads.c4_name);
        let (attacker_id, source_house) = attacker.unwrap_or((
            crate::sim::combat::RAD_NO_ATTACKER,
            self.substrate.entities.get(id).map(|entity| entity.owner()),
        ));
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            health.saturating_add(1),
            0,
            attacker_id,
            source_house,
            warhead_ref,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: crewed,
            },
        );
        self.substrate
            .call_follow_ups
            .push(crate::sim::world::CallFollowUp::Damage(
                crate::sim::world::DamageNote::Object(event),
            ));
    }

    pub(crate) fn kratos_ae_attach_types(
        &mut self,
        target: u64,
        types: &[String],
        chances: &[f64],
        ctx: KratosAeAttachContext,
        rules: &RuleSet,
    ) {
        if !rules.kratos() || types.is_empty() {
            return;
        }
        let kratos_frame = self.session.binary_frame() as i32;
        let Self {
            substrate,
            interner,
            scenario_rng,
            houses,
            ..
        } = self;
        let gate = KratosAeGate {
            houses: Some(&*houses),
            frame: kratos_frame,
        };
        attach_types(
            &mut substrate.entities,
            interner,
            scenario_rng,
            target,
            types,
            chances,
            ctx,
            rules,
            gate,
        );
    }

    pub(crate) fn kratos_ae_attach_one(
        &mut self,
        target: u64,
        name: &str,
        ctx: KratosAeAttachContext,
        rules: &RuleSet,
    ) -> KratosAeAttachResult {
        if !rules.kratos() {
            return KratosAeAttachResult::Disabled;
        }
        let kratos_frame = self.session.binary_frame() as i32;
        let Self {
            substrate,
            interner,
            scenario_rng,
            houses,
            ..
        } = self;
        let gate = KratosAeGate {
            houses: Some(&*houses),
            frame: kratos_frame,
        };
        attach_one(
            &mut substrate.entities,
            interner,
            scenario_rng,
            target,
            name,
            ctx,
            rules,
            gate,
        )
    }

    /// Kratos `OverrideWeaponState::TryGetOverrideWeapon` (`TechnoExtHook.cpp`
    /// hooks `0x6FDD61` inside `TechnoClass::Fire` and `0x70D6B4` inside
    /// `TechnoClass::Fire_Death_Weapon`). `OnFire` writes the current weapon
    /// index immediately before this check, so `_weaponIndex` is the slot being
    /// fired now; the death weapon hook always passes `isDeadWeapon=true`,
    /// which bypasses the index test. The last active AE with this state is
    /// the one whose `Data` owns the state script.
    pub(crate) fn kratos_override_weapon<'r>(
        &mut self,
        holder: u64,
        weapon_index: i32,
        is_death_weapon: bool,
        rules: &'r RuleSet,
    ) -> Option<&'r crate::rules::weapon_type::WeaponType> {
        if !rules.kratos() {
            return None;
        }
        let types = rules.kratos_attach_effect_types().types();
        let Self {
            substrate,
            scenario_rng,
            ..
        } = self;
        let entity = substrate.entities.get(holder)?;
        let host_elite = crate::sim::combat::gattling::is_elite(entity);
        let state = entity.kratos_attach_effects();
        let mut active = None;
        for instance in state.instances.iter().rev() {
            if !instance.started || instance.ended || instance.paused {
                continue;
            }
            let Some(effect) = types.get(instance.type_index) else {
                continue;
            };
            if !effect.override_weapon.activation.enabled {
                continue;
            }
            active = Some(&effect.override_weapon);
            break;
        }
        let data = active?;
        if data.use_to_death_weapon && !is_death_weapon {
            return None;
        }
        let slot = if host_elite {
            &data.elite_data
        } else {
            &data.data
        };
        if !slot.enabled || slot.types.is_empty() {
            return None;
        }
        let index = if slot.types.len() > 1 {
            kratos_weighted_pick(scenario_rng, &slot.weights, slot.types.len())
        } else {
            0
        };
        let name = slot.types.get(index)?;
        if name.is_empty() || name.eq_ignore_ascii_case("none") {
            return None;
        }
        if slot.index >= 0 && !is_death_weapon && slot.index != weapon_index {
            return None;
        }
        if slot.chance < 1.0 && !kratos_bingo(scenario_rng, slot.chance) {
            return None;
        }
        let weapon = rules.weapon(name)?;
        rules.weapon_warhead(weapon)?;
        Some(weapon)
    }

    pub(crate) fn kratos_ae_feedback(&mut self, holder: u64, weapon_id: &str, rules: &RuleSet) {
        if !rules.kratos() {
            return;
        }
        let kratos_frame = self.session.binary_frame() as i32;
        let Self {
            substrate,
            interner,
            scenario_rng,
            houses,
            map,
            ..
        } = self;
        let gate = KratosAeGate {
            houses: Some(&*houses),
            frame: kratos_frame,
        };
        feedback(
            &mut substrate.entities,
            interner,
            scenario_rng,
            holder,
            weapon_id,
            map.resolved_terrain.as_ref(),
            rules,
            gate,
        );
    }

    /// Kratos `FireSuperEffect::OnFire` / `ExtraFireEffect::OnFire`: a
    /// successful shot lets each active holder AE launch its configured
    /// SuperWeapons and extra weapons when its weapon index and timers admit
    /// it. Existing callers without a target use the target cell.
    #[cfg(test)]
    pub(crate) fn kratos_ae_on_fire(
        &mut self,
        holder: u64,
        weapon_index: i32,
        host_cell: (u16, u16),
        target_cell: (u16, u16),
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        self.kratos_ae_on_fire_target(
            holder,
            weapon_index,
            host_cell,
            target_cell,
            crate::sim::combat::TargetKind::Cell(target_cell.0, target_cell.1),
            true,
            rules,
            overlay_registry,
            effects,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn kratos_ae_on_fire_target(
        &mut self,
        holder: u64,
        weapon_index: i32,
        host_cell: (u16, u16),
        target_cell: (u16, u16),
        target: crate::sim::combat::TargetKind,
        allow_extra_fire: bool,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        if !rules.kratos() {
            return;
        }
        if !kratos_entity_alive(&self.substrate.entities, holder) {
            return;
        }
        // `TechnoStatus::OnFire_AttackBeaconRecruit`: a unit recruited by an
        // AttackBeacon drops its forced target after firing once.
        if self
            .substrate
            .entities
            .get(holder)
            .is_some_and(|entity| entity.kratos_attach_effects().attack_beacon_recruited)
            && let Some((entity, attack_target)) =
                self.substrate.entities.get_mut_with_attack_target(holder)
        {
            entity.take_kratos_attack_beacon_recruited();
            let note = entity.note_names();
            attack_target.set(None, note);
        }
        let Some(entity) = self.substrate.entities.get(holder) else {
            return;
        };
        let owner = entity.owner();
        if self.houses.get(&owner).is_none() {
            return;
        }
        let host_elite = crate::sim::combat::gattling::is_elite(entity);
        let state = entity.kratos_attach_effects().clone();
        let transporter = entity.passenger_role().transporter();
        let in_transport = transporter.is_some();
        let transport_alternate_flh = transporter.and_then(|transport_id| {
            kratos_transport_alternate_flh(
                &self.substrate.entities,
                &self.interner,
                rules,
                holder,
                transport_id,
            )
        });
        let weapon_count = self
            .substrate
            .entities
            .get(holder)
            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
            .map(|object| object.weapon_count)
            .unwrap_or(0);
        let types = rules.kratos_attach_effect_types().types();
        let civilian =
            crate::sim::world::house_type_is_civilian(&self.interner, &self.houses, owner, rules);
        let frame_i32 = self.session.binary_frame().min(i32::MAX as u32) as i32;
        let rof_multiplier = state.stats.rof.max(0.0)
            * self
                .substrate
                .entities
                .get(holder)
                .map(|entity| {
                    let mut mult = entity.effect_rof_multiplier().max(0.0);
                    if let Some(obj) = self.interner.object_type(entity.type_ref(), rules) {
                        let rank =
                            crate::sim::combat::veterancy::rank_from_u16(entity.veterancy.rank());
                        if crate::sim::combat::veterancy::has_weapon_ability(
                            rank,
                            obj,
                            crate::rules::object_type::Ability::Rof,
                        ) {
                            mult *= rules.general.veteran_rof;
                        }
                    }
                    if let Some(house) = self.houses.get(&entity.owner()) {
                        mult *= f64::from_bits(house.rof_bias().bits());
                    }
                    mult
                })
                .unwrap_or(1.0);
        let mut launches: Vec<(String, bool, (u16, u16))> = Vec::new();
        let mut updates: Vec<(usize, Option<i32>, bool)> = Vec::new();
        // `(instance, weapon, target, weapon index, check_range, rof key, launch)`
        let mut extra_fires: Vec<(
            usize,
            String,
            crate::sim::combat::TargetKind,
            i32,
            bool,
            Option<(String, i32)>,
            crate::sim::combat::fire_coord::CustomFireLaunch,
        )> = Vec::new();
        for (idx, instance) in state.instances.iter().enumerate() {
            if !instance.started || instance.ended {
                continue;
            }
            let Some(effect) = types.get(instance.type_index) else {
                continue;
            };
            if instance.fire_super_reload <= 0 {
                let data = &effect.residual.fire_super;
                if data.enabled
                    && data.activation.enabled
                    && !(data.activation.deactive_when_civilian && civilian)
                {
                    let (types, chances, weapon_cfg, to_target, real_launch, reload) = if host_elite
                    {
                        (
                            &data.elite_types,
                            &data.elite_chances,
                            data.elite_weapon_index,
                            data.elite_to_target,
                            data.elite_real_launch,
                            data.elite_reload,
                        )
                    } else {
                        (
                            &data.types,
                            &data.chances,
                            data.weapon_index,
                            data.to_target,
                            data.real_launch,
                            data.reload,
                        )
                    };
                    if (weapon_cfg < 0 || weapon_cfg == weapon_index)
                        && !(data.activation.deactive_when_civilian && civilian)
                    {
                        let cell = if to_target { target_cell } else { host_cell };
                        for (index, name) in types.iter().enumerate() {
                            let chance = chances.get(index).copied().unwrap_or(1.0);
                            if !kratos_bingo(&mut self.scenario_rng, chance) {
                                continue;
                            }
                            launches.push((name.clone(), real_launch, cell));
                        }
                        let count = instance.trigger_count + 1;
                        let triggered_times = data.activation.triggered_times;
                        let triggered = triggered_times > 0 && count >= triggered_times;
                        updates.push((idx, (reload > 0).then_some(reload), triggered));
                    }
                }
            }
            if allow_extra_fire {
                let extra = &effect.residual.extra_fire;
                if extra.enabled
                    && extra.activation.enabled
                    && !(extra.activation.deactive_when_civilian && civilian)
                {
                    let use_elite = host_elite && extra.elite_enabled();
                    let (primary, secondary, weapon_x) = if use_elite {
                        (
                            &extra.elite_primary,
                            &extra.elite_secondary,
                            &extra.elite_weapon_x,
                        )
                    } else {
                        (&extra.primary, &extra.secondary, &extra.weapon_x)
                    };
                    let flh_data = if use_elite {
                        &extra.elite_flh
                    } else {
                        &extra.flh
                    };
                    // `ExtraFireEffect.cpp:66..88`: an enabled rules FLH wins;
                    // otherwise read the ART section of `WhoIsShooter(pTechno)`,
                    // the outermost transport.
                    let mut flh_data = flh_data;
                    if !flh_data.enabled {
                        let shooter_id = crate::sim::capture_manager::outermost_transporter(
                            &self.substrate.entities,
                            holder,
                        )
                        .unwrap_or(holder);
                        let shooter_art = self
                            .substrate
                            .entities
                            .get(shooter_id)
                            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                            .and_then(|object| {
                                crate::sim::combat::fire_coord::firer_art(rules, object)
                            });
                        if let Some(art) = shooter_art {
                            let art_flh = if use_elite {
                                &art.kratos_extra_fire_flh.elite
                            } else {
                                &art.kratos_extra_fire_flh.base
                            };
                            if art_flh.enabled {
                                flh_data = art_flh;
                            }
                        }
                    }
                    let (base_flh, is_on_target, is_on_body) =
                        flh_data.select(weapon_count, weapon_index);
                    let names = if weapon_count > 0 {
                        weapon_x.get(&weapon_index)
                    } else if weapon_index == 0 {
                        Some(primary)
                    } else if weapon_index == 1 {
                        Some(secondary)
                    } else {
                        None
                    };
                    let Some(names) = names else {
                        continue;
                    };
                    for name in names {
                        let Some(weapon) = rules.weapon(name) else {
                            continue;
                        };
                        let attach_fire = &weapon.kratos_attach_effect.attach_fire;
                        if attach_fire.only_fire_in_transport && !in_transport {
                            continue;
                        }
                        let mut flh = base_flh;
                        if attach_fire.use_alternate_flh
                            && let Some(alternate) = transport_alternate_flh
                        {
                            flh = alternate;
                        }
                        let custom_launch = crate::sim::combat::fire_coord::CustomFireLaunch {
                            flh,
                            is_on_target,
                            on_body: is_on_body,
                            source_pos: None,
                        };
                        let rof_key = format!("extra_fire:rof:{}", name.to_ascii_lowercase());
                        if attach_fire.check_rof
                            && frame_i32
                                < instance.counters.get(&rof_key).copied().unwrap_or(i32::MIN)
                        {
                            continue;
                        }
                        let rof_ticks = ((weapon.rof as f64) * rof_multiplier).max(0.0) as i32;
                        let fire_target = if attach_fire.feedback {
                            crate::sim::combat::TargetKind::Entity(holder)
                        } else {
                            target
                        };
                        extra_fires.push((
                            idx,
                            name.clone(),
                            fire_target,
                            weapon_index,
                            attach_fire.check_range,
                            attach_fire
                                .check_rof
                                .then(|| (rof_key, frame_i32.saturating_add(rof_ticks))),
                            custom_launch,
                        ));
                    }
                }
            }
        }
        if updates.is_empty() && extra_fires.is_empty() {
            return;
        }
        let mut latest = self
            .substrate
            .entities
            .get_mut(holder)
            .map(|entity| entity.take_kratos_attach_effects())
            .unwrap_or(state);
        for (idx, reload, triggered) in updates {
            let Some(instance) = latest.instances.get_mut(idx) else {
                continue;
            };
            instance.trigger_count += 1;
            if triggered {
                instance.ended = true;
            }
            if let Some(reload) = reload {
                instance.fire_super_reload = reload;
            }
        }
        for (idx, _, _, _, _, rof, _) in &extra_fires {
            let Some((key, ready)) = rof else {
                continue;
            };
            if let Some(instance) = latest.instances.get_mut(*idx) {
                instance.counters.insert(key.clone(), *ready);
            }
        }
        put_state(&mut self.substrate.entities, holder, latest);
        for (name, real_launch, cell) in launches {
            let Some(sw) = rules.super_weapon(&name) else {
                continue;
            };
            let sw_id = self.interner.intern(&name);
            let current_frame = self.session.binary_frame();
            let frame = current_frame as i32;
            self.super_weapons
                .ensure_house_instance(owner, sw_id, frame);
            let Some(instance) = self.super_weapons.instance_mut(&owner, &sw_id) else {
                continue;
            };
            if !real_launch {
                instance.force_charged_for_kratos(sw, current_frame);
            } else if !instance.is_ready() {
                continue;
            }
            let _ =
                self.fire_super_weapon(rules, owner, sw_id, cell, overlay_registry, effects, true);
        }
        for (_, name, target, weapon_index, check_range, _, launch) in extra_fires {
            let _ = self.fire_custom_weapon_now_with_range(
                holder,
                target,
                &name,
                weapon_index,
                check_range,
                None,
                None,
                Some(launch),
                None,
                rules,
                overlay_registry,
                effects,
            );
        }
    }
}

/// Kratos `ExtraFireEffect.cpp:169..177`: with `AttachFire.UseAlternateFLH`,
/// a passenger takes the transport type's stock `AlternateFLH` port for its
/// 1-based cargo position (`Passengers.IndexOf`, head first), ports 0..4 only.
fn kratos_transport_alternate_flh(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    holder: u64,
    transport_id: u64,
) -> Option<[i32; 3]> {
    let transport = entities.get(transport_id)?;
    let position = transport
        .passenger_role()
        .cargo()?
        .passengers()
        .iter()
        .position(|&passenger| passenger == holder)?;
    if position >= 5 {
        return None;
    }
    let object = interner.object_type(transport.type_ref(), rules)?;
    let flh = object.alternate_fire_flh(position, false);
    Some([flh.forward, flh.lateral, flh.height])
}
