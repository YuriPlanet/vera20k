//! Serializable Kratos AttachEffect state owned by `game_entity` and
//! manipulated by the root crate's `kratos_attach_effect` module.

use std::collections::BTreeMap;

use crate::rules::kratos_attach_effect::{KratosAeImmune, KratosAeType};
use crate::sim::intern::InternedId;

/// Kratos `AttachFire::FireCustomWeapon` source override (`AttachFire.cpp:15`):
/// the FLH is `ExtraFire.*FLH` / `AutoWeapon.FireFLH`, and `is_on_target`
/// rotates it around the target coordinate instead of the firing object
/// (`GetSourcePosOnTarget`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CustomFireLaunch {
    pub flh: [i32; 3],
    pub is_on_target: bool,
    /// `AttachFire` `isOnBody`: `GetFLHAbsoluteCoords(..., !isOnBody)` skips
    /// the `TurretOffset` and turret turn, using the body transform only
    /// (`FLH.cpp:123..147`).
    pub on_body: bool,
    /// `FireCustomWeapon` `sourcePos`: an explicit world launch coordinate
    /// (AutoWeapon `LaunchFromProjectile` uses the AE warhead location). A
    /// non-zero value skips `GetSourcePos` entirely, as upstream.
    pub source_pos: Option<[i32; 3]>,
}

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
    pub fn new(type_index: usize, source: KratosAeSource, ctx: KratosAeAttachContext) -> Self {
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

    pub fn bump_counter(&mut self, key: &str) -> i32 {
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
    pub launch: Option<CustomFireLaunch>,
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
    pub fn advance(&mut self) {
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

    pub fn count_type_by_name(&self, name: &str, types: &[KratosAeType]) -> usize {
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

    pub fn live_stacks(&self, types: &[KratosAeType]) -> BTreeMap<String, i32> {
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
    pub fn detach_by_names(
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
    pub fn detach_by_marks(&mut self, types: &[KratosAeType], marks: &[String], skip_next: bool) {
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

    pub fn counter_index(&self, types: &[KratosAeType], watch: &str) -> Option<usize> {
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

    pub fn delay_active(&self, name: &str) -> bool {
        self.delay_timers
            .iter()
            .any(|timer| timer.remaining > 0 && timer.name.eq_ignore_ascii_case(name))
    }

    pub fn start_delay(&mut self, name: &str, delay: i32) {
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

    pub fn ticks_delays(&mut self) {
        self.delay_timers.retain_mut(|timer| {
            if timer.remaining > 0 {
                timer.remaining -= 1;
            }
            timer.remaining > 0
        });
    }
}
