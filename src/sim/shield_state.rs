//! State that `shield` owns.

use crate::rules::phobos_shields::ShieldType;
use crate::rules::ruleset::RuleSet;
use crate::sim::timer::CdTimer;

/// One `CDTimerClass` with the one bit [`CdTimer`] cannot carry: whether it was
/// ever started. A never-started timer is neither `Completed` nor `InProgress`;
/// a paused timer keeps its remaining frames and resumes.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct ShieldTimer {
    timer: CdTimer,
    started: bool,
}

impl ShieldTimer {
    /// `timer`.
    pub fn timer(&self) -> CdTimer {
        self.timer
    }

    pub fn start(&mut self, frame: i32, duration: i32) {
        self.timer.start(frame, duration);
        self.started = true;
    }

    pub fn stop(&mut self) {
        self.timer = CdTimer::default();
        self.started = false;
    }

    pub fn pause(&mut self, frame: i32) {
        if self.started {
            self.timer.pause(frame);
        }
    }

    pub fn resume_if_paused(&mut self, frame: i32) {
        if self.started && !timer_started(self.timer) {
            self.timer.resume(frame);
        }
    }

    pub fn has_started(self) -> bool {
        timer_started(self.timer)
    }

    pub fn completed(self, frame: i32) -> bool {
        self.has_started() && self.timer.expired(frame)
    }

    pub fn in_progress(self, frame: i32) -> bool {
        self.has_started() && !self.timer.expired(frame)
    }

    /// `timer->TimeLeft = X`: replace the stored countdown, keeping the frame
    /// anchor. A running timer's remaining therefore still shrinks by the
    /// frames since its original start, and a paused timer freezes the new
    /// value.
    pub fn set_time_left(&mut self, time_left: i32) {
        self.timer = CdTimer::from_raw(self.timer.start_frame(), time_left);
    }
}

/// The four `CDTimerClass` instances `ShieldClass` uses for recovery plus the
/// two warhead-modifier timers of `ShieldClass::Timers`
/// (`src/New/Entity/ShieldClass.h:184..197`). The timers are frame-anchored,
/// so pausing stores the remaining frames and resuming re-anchors, matching
/// [`CdTimer`]'s native contract.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ShieldTimers {
    pub self_healing_combat_restart: ShieldTimer,
    pub self_healing: ShieldTimer,
    pub self_healing_wh_modifier: ShieldTimer,
    pub respawn_combat_restart: ShieldTimer,
    pub respawn: ShieldTimer,
    pub respawn_wh_modifier: ShieldTimer,
}

/// The shield's two recovery tracks (Phobos `ShieldClass`): the respawn after a
/// break and the self-healing while it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShieldTrack {
    Respawn,
    SelfHealing,
}

impl ShieldTimers {
    fn track_mut(&mut self, track: ShieldTrack) -> &mut ShieldTimer {
        match track {
            ShieldTrack::Respawn => &mut self.respawn,
            ShieldTrack::SelfHealing => &mut self.self_healing,
        }
    }

    fn combat_restart_mut(&mut self, track: ShieldTrack) -> &mut ShieldTimer {
        match track {
            ShieldTrack::Respawn => &mut self.respawn_combat_restart,
            ShieldTrack::SelfHealing => &mut self.self_healing_combat_restart,
        }
    }

    fn warhead_modifier_mut(&mut self, track: ShieldTrack) -> &mut ShieldTimer {
        match track {
            ShieldTrack::Respawn => &mut self.respawn_wh_modifier,
            ShieldTrack::SelfHealing => &mut self.self_healing_wh_modifier,
        }
    }
}

/// `ShieldClass`'s warhead recovery modifier
/// (`src/New/Entity/ShieldClass.h:170..179`): the values a warhead's
/// `Shield.Respawn.*`/`Shield.SelfHealing.*` install for
/// `duration` frames. `rate`/`delay` follow the constructor's `-1` sentinel
/// (`ShieldClass.cpp:27..28`); `amount` is only read while the matching
/// modifier timer is in progress, which is exactly when it was written.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ShieldRecoveryModifier {
    amount: f64,
    rate: i32,
    restart_in_combat: bool,
    restart_in_combat_delay: i32,
    anim: Vec<String>,
    weapon: Option<String>,
}

impl ShieldRecoveryModifier {
    /// `weapon`.
    pub fn weapon(&self) -> &Option<String> {
        &self.weapon
    }

    /// `anim`.
    pub fn anim(&self) -> &Vec<String> {
        &self.anim
    }

    /// `amount`.
    pub fn amount(&self) -> f64 {
        self.amount
    }

    /// `rate`.
    pub fn rate(&self) -> i32 {
        self.rate
    }

    /// `restart_in_combat_delay`.
    pub fn restart_in_combat_delay(&self) -> i32 {
        self.restart_in_combat_delay
    }

    /// `restart_in_combat`.
    pub fn restart_in_combat(&self) -> bool {
        self.restart_in_combat
    }
}

impl std::hash::Hash for ShieldRecoveryModifier {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.amount.to_bits().hash(state);
        self.rate.hash(state);
        self.restart_in_combat.hash(state);
        self.restart_in_combat_delay.hash(state);
        self.anim.hash(state);
        self.weapon.hash(state);
    }
}

impl Eq for ShieldRecoveryModifier {}

/// One object's shield. `type_name` is the bound `[ShieldTypes]` entry; a
/// shield whose entry disappeared from the catalog keeps no behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ShieldState {
    type_name: String,
    hp: i32,
    online: bool,
    temporal: bool,
    self_healing_enabled: bool,
    /// `ShieldClass::LastBreakFrame`, the age the
    /// `Shield.MinimumReplaceDelay` replace gate reads.
    last_break_frame: u32,
    timers: ShieldTimers,
    /// `Respawn_Warhead`/`Respawn_Rate_Warhead`/... while
    /// `Timers.Respawn_WHModifier` runs.
    respawn_modifier: Option<ShieldRecoveryModifier>,
    /// `SelfHealing_Warhead`/`SelfHealing_Rate_Warhead`/... while
    /// `Timers.SelfHealing_WHModifier` runs.
    self_healing_modifier: Option<ShieldRecoveryModifier>,
    /// `ShieldClass::IdleAnim`, the live attached idle animation.
    #[serde(default)]
    idle_anim: Option<crate::sim::anim_class::AnimId>,
    /// The chosen `IdleAnim*` name, kept to detect a `Damageable` selection
    /// change without resolving the anim's interned type again.
    #[serde(default)]
    idle_anim_name: Option<String>,
    /// Whether this shield came from a warhead's `Shield.AttachTypes` rather
    /// than the TechnoType's own `ShieldType=`. `AllowTransfer` defaults to
    /// this flag when the key is unset.
    #[serde(default)]
    attached: bool,
}

impl ShieldState {
    /// The track's own timer starts for `duration`.
    pub fn start_track(&mut self, track: ShieldTrack, frame: i32, duration: i32) {
        self.timers.track_mut(track).start(frame, duration);
    }

    /// The track's own timer stops.
    pub fn stop_track(&mut self, track: ShieldTrack) {
        self.timers.track_mut(track).stop();
    }

    /// The track's own timer pauses (a warp or a powered shield offline).
    pub fn pause_track(&mut self, track: ShieldTrack, frame: i32) {
        self.timers.track_mut(track).pause(frame);
    }

    /// The track's own timer resumes if it was paused.
    pub fn resume_track(&mut self, track: ShieldTrack, frame: i32) {
        self.timers.track_mut(track).resume_if_paused(frame);
    }

    /// A finished warhead modifier rescales the track's time left.
    pub fn rescale_track(&mut self, track: ShieldTrack, time_left: i32) {
        self.timers.track_mut(track).set_time_left(time_left);
    }

    /// Combat delays the track's restart by `delay`.
    pub fn start_combat_restart(&mut self, track: ShieldTrack, frame: i32, delay: i32) {
        self.timers.combat_restart_mut(track).start(frame, delay);
    }

    /// The combat restart delay is over.
    pub fn stop_combat_restart(&mut self, track: ShieldTrack) {
        self.timers.combat_restart_mut(track).stop();
    }

    /// The warhead modifier on the track ran out.
    pub fn stop_warhead_modifier(&mut self, track: ShieldTrack) {
        self.timers.warhead_modifier_mut(track).stop();
    }

    /// `ShieldClass::ReceiveDamage` takes `damage` off the shield.
    pub fn absorb(&mut self, damage: i32) {
        self.hp = self.hp.wrapping_sub(damage);
    }

    /// A hit through the broken shield leaves `residue` below zero.
    pub fn break_with_residue(&mut self, residue: i32) {
        self.hp = -residue;
    }

    /// The shield stands at `hp`: full after a heal past its strength, a
    /// respawn's amount, or a hit that left it whole.
    pub fn fill(&mut self, hp: i32) {
        self.hp = hp;
    }

    /// Self-healing adds `amount`.
    pub fn heal(&mut self, amount: i32) {
        self.hp = self.hp.wrapping_add(amount);
    }

    /// `ShieldClass::BreakShield`'s state part (`ShieldClass.cpp:836..849`):
    /// clear points, start the respawn timer under the active warhead modifier
    /// or the type's configuration, stop self-healing, remember the frame.
    pub fn break_shield(&mut self, ty: &ShieldType, frame: i32) {
        self.hp = 0;
        let has_modifier = self.timers.respawn_wh_modifier.in_progress(frame);
        let respawning = match self.respawn_modifier.as_ref() {
            Some(modifier) if has_modifier => modifier.amount != 0.0,
            _ => ty.respawn() != 0.0,
        };
        if respawning {
            let rate = match self.respawn_modifier.as_ref() {
                Some(modifier) if has_modifier => modifier.rate,
                _ => ty.respawn_rate(),
            };
            self.timers.respawn.start(frame, rate);
        }
        self.timers.self_healing.stop();
        self.last_break_frame = frame as u32;
    }

    /// The object went into a Chrono warp (`ShieldClass::OnTemporalUpdate`).
    pub fn enter_temporal(&mut self) {
        self.temporal = true;
    }

    /// The shield follows whether its object is warped out.
    pub fn observe_temporal(&mut self, warped_out: bool) {
        self.temporal = warped_out;
    }

    /// `ConvertCheck` turns self-healing on.
    pub fn enable_self_healing(&mut self) {
        self.self_healing_enabled = true;
    }

    /// `SelfHealing.EnabledBy=` decides whether self-healing runs.
    pub fn allow_self_healing(&mut self, enabled: bool) {
        self.self_healing_enabled = enabled;
    }

    /// The shield goes offline (`Powered=` without power).
    pub fn go_offline(&mut self) {
        self.online = false;
    }

    /// The shield comes back online.
    pub fn go_online(&mut self) {
        self.online = true;
    }

    /// The idle animation `name` now plays as `anim`.
    pub fn attach_idle_anim(&mut self, anim: crate::sim::anim_class::AnimId, name: String) {
        self.idle_anim = Some(anim);
        self.idle_anim_name = Some(name);
    }

    /// The idle animation leaves the shield (`ShieldClass::KillAnim`).
    pub fn take_idle_anim(&mut self) -> Option<crate::sim::anim_class::AnimId> {
        self.idle_anim_name = None;
        self.idle_anim.take()
    }

    /// The idle animation is gone already; the shield forgets it.
    pub fn forget_idle_anim(&mut self) {
        self.idle_anim = None;
        self.idle_anim_name = None;
    }

    /// `idle_anim_name`.
    pub fn idle_anim_name(&self) -> &Option<String> {
        &self.idle_anim_name
    }

    /// `self_healing_enabled`.
    pub fn self_healing_enabled(&self) -> bool {
        self.self_healing_enabled
    }

    /// `idle_anim`.
    pub fn idle_anim(&self) -> Option<crate::sim::anim_class::AnimId> {
        self.idle_anim
    }

    /// `temporal`.
    pub fn temporal(&self) -> bool {
        self.temporal
    }

    /// `self_healing_modifier`.
    pub fn self_healing_modifier(&self) -> &Option<ShieldRecoveryModifier> {
        &self.self_healing_modifier
    }

    /// `respawn_modifier`.
    pub fn respawn_modifier(&self) -> &Option<ShieldRecoveryModifier> {
        &self.respawn_modifier
    }

    /// `timers`.
    pub fn timers(&self) -> &ShieldTimers {
        &self.timers
    }

    /// `ShieldClass`'s constructor: `SetHP(InitialStrength.Get(Strength))`,
    /// `Online=true`, `Respawn_Rate_Warhead`/`SelfHealing_Rate_Warhead` -1,
    /// no timer started (`ShieldClass.cpp:20..37`).
    pub fn new(type_name: String, initial_strength: i32, strength: i32) -> Self {
        Self {
            type_name,
            hp: initial_strength.min(strength),
            online: true,
            temporal: false,
            self_healing_enabled: true,
            last_break_frame: 0,
            timers: ShieldTimers::default(),
            respawn_modifier: None,
            self_healing_modifier: None,
            idle_anim: None,
            idle_anim_name: None,
            attached: false,
        }
    }

    pub fn new_attached(type_name: String, initial_strength: i32, strength: i32) -> Self {
        let mut state = Self::new(type_name, initial_strength, strength);
        state.attached = true;
        state
    }

    pub fn is_attached(&self) -> bool {
        self.attached
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    pub fn hp(&self) -> i32 {
        self.hp
    }

    pub fn is_active(&self) -> bool {
        self.hp > 0 && self.online
    }

    /// `ShieldClass`'s `EnabledByCheck` runs each AI visit; see [`tick`].
    pub fn online(&self) -> bool {
        self.online
    }

    /// `ShieldClass::IsBrokenAndNonRespawning` (`ShieldClass.h:66..69`): no
    /// points and no recovery — the warhead's `Shield.Respawn.*` amount
    /// counts while its modifier timer is in progress.
    pub fn broken_non_respawning(&self, ty: &ShieldType, frame: i32) -> bool {
        if self.hp > 0 {
            return false;
        }
        let respawning = match &self.respawn_modifier {
            Some(modifier) if self.timers.respawn_wh_modifier.in_progress(frame) => {
                modifier.amount != 0.0
            }
            _ => ty.respawn() != 0.0,
        };
        !respawning
    }

    /// `ShieldClass::GetFramesSinceLastBroken`
    /// (`ShieldClass.h:77`): `CurrentFrame - LastBreakFrame`.
    pub fn frames_since_last_broken(&self, frame: i32) -> i32 {
        (frame as i64 - i64::from(self.last_break_frame)) as i32
    }

    /// `ShieldClass::GetHealthRatio` (`ShieldClass.h:45..48`).
    pub fn health_ratio(&self, ty: &ShieldType) -> f64 {
        f64::from(self.hp) / f64::from(ty.strength())
    }

    /// `ShieldClass::SetHP` (`ShieldClass.h:50..53`): `std::min` only.
    pub fn set_hp(&mut self, ty: &ShieldType, amount: i32) {
        self.hp = amount.min(ty.strength());
    }

    /// `ShieldClass::ConvertCheck`'s type-change tail: rebind the entry,
    /// scale HP by the two `Strength` values, and rescale or restart the
    /// recovery timer the new state uses.
    pub fn retype(&mut self, old: &ShieldType, new: &ShieldType, frame: i32) {
        self.type_name = new.name().to_owned();
        // `ConvertCheck`: `if (!pNewType->Powered) this->Online = true;`
        if !new.powered() {
            self.online = true;
        }
        // `ConvertCheck`: an empty `SelfHealing.EnabledBy` turns the saved
        // flag on before the same-type early return.
        if new.self_healing_enabled_by().is_empty() {
            self.self_healing_enabled = true;
        }
        let respawning = self.hp <= 0;
        if !respawning && old.strength() > 0 {
            self.hp = ((f64::from(self.hp) * f64::from(new.strength())) / f64::from(old.strength()))
                .round() as i32;
        }
        let respawning = respawning || self.hp <= 0;
        let (timer, modifier_timer, old_rate, new_rate, old_gain, new_gain) = if respawning {
            (
                &mut self.timers.respawn,
                &self.timers.respawn_wh_modifier,
                old.respawn_rate(),
                new.respawn_rate(),
                old.respawn(),
                new.respawn(),
            )
        } else {
            (
                &mut self.timers.self_healing,
                &self.timers.self_healing_wh_modifier,
                old.self_healing_rate(),
                new.self_healing_rate(),
                old.self_healing(),
                new.self_healing(),
            )
        };
        if modifier_timer.in_progress(frame) {
            return;
        }
        if new_gain == 0.0 {
            timer.stop();
            return;
        }
        if old_gain != 0.0 {
            if old_rate > 0 {
                let ratio = f64::from(new_rate) / f64::from(old_rate);
                let remaining = f64::from(timer.timer.remaining(frame)) * ratio;
                timer.set_time_left(remaining as i32);
            }
        } else {
            let combat_timer = if respawning {
                &self.timers.respawn_combat_restart
            } else {
                &self.timers.self_healing_combat_restart
            };
            if !combat_timer.in_progress(frame) {
                timer.start(frame, new_rate);
            }
        }
    }

    /// `ShieldClass::SetRespawn` (`ShieldClass.cpp:930..963`): `duration > 0`
    /// installs the warhead modifier for that many frames; a broken shield
    /// then restarts or rescales its respawn timer.
    pub fn set_respawn(
        &mut self,
        rules: &RuleSet,
        ty: &ShieldType,
        frame: i32,
        duration: i32,
        amount: f64,
        rate: i32,
        restart_in_combat: bool,
        restart_in_combat_delay: i32,
        reset_timer: bool,
        anim: Vec<String>,
        weapon: Option<String>,
    ) {
        let old_rate = match &self.respawn_modifier {
            Some(modifier) if modifier.rate >= 0 => modifier.rate,
            _ => ty.respawn_rate(),
        };

        if duration > 0 {
            self.respawn_modifier = Some(ShieldRecoveryModifier {
                amount,
                rate: if rate >= 0 { rate } else { ty.respawn_rate() },
                restart_in_combat,
                restart_in_combat_delay: if restart_in_combat_delay >= 0 {
                    restart_in_combat_delay
                } else {
                    ty.respawn_restart_in_combat_delay()
                },
                anim: if anim.is_empty() {
                    ty.respawn_anim().to_vec()
                } else {
                    anim
                },
                weapon: weapon
                    .filter(|name| rules.weapon(name).is_some())
                    .or_else(|| {
                        ty.respawn_weapon()
                            .filter(|name| rules.weapon(name).is_some())
                            .map(str::to_owned)
                    }),
            });
            self.timers.respawn_wh_modifier.start(frame, duration);
        }

        if self.hp > 0 {
            return;
        }

        let rate = match &self.respawn_modifier {
            Some(modifier) if modifier.rate >= 0 => modifier.rate,
            _ => ty.respawn_rate(),
        };
        if reset_timer {
            if !self.timers.respawn_combat_restart.in_progress(frame) {
                self.timers.respawn.start(frame, rate);
            }
        } else if duration > 0 && rate != old_rate && self.timers.respawn.has_started() {
            // `timer->TimeLeft = GetTimeLeft() * (oldRate > 0 ? new/old : 1)`
            // (`ShieldClass.cpp:958..962`).
            let ratio = if old_rate > 0 {
                f64::from(rate) / f64::from(old_rate)
            } else {
                1.0
            };
            let remaining = f64::from(self.timers.respawn.timer.remaining(frame)) * ratio;
            self.timers.respawn.set_time_left(remaining as i32);
        }
    }

    /// `ShieldClass::SetSelfHealing` (`ShieldClass.cpp:987..1017`), the
    /// active-shield counterpart of [`Self::set_respawn`].
    pub fn set_self_healing(
        &mut self,
        ty: &ShieldType,
        frame: i32,
        duration: i32,
        amount: f64,
        rate: i32,
        restart_in_combat: bool,
        restart_in_combat_delay: i32,
        reset_timer: bool,
    ) {
        let old_rate = match &self.self_healing_modifier {
            Some(modifier) if modifier.rate >= 0 => modifier.rate,
            _ => ty.self_healing_rate(),
        };

        if duration > 0 {
            self.self_healing_modifier = Some(ShieldRecoveryModifier {
                amount,
                rate: if rate >= 0 {
                    rate
                } else {
                    ty.self_healing_rate()
                },
                restart_in_combat,
                restart_in_combat_delay: if restart_in_combat_delay >= 0 {
                    restart_in_combat_delay
                } else {
                    ty.self_healing_restart_in_combat_delay()
                },
                anim: Vec::new(),
                weapon: None,
            });
            self.timers.self_healing_wh_modifier.start(frame, duration);
        }

        if self.hp <= 0 {
            return;
        }

        let rate = match &self.self_healing_modifier {
            Some(modifier) if modifier.rate >= 0 => modifier.rate,
            _ => ty.self_healing_rate(),
        };
        if reset_timer {
            if !self.timers.self_healing_combat_restart.in_progress(frame) {
                self.timers.self_healing.start(frame, rate);
            }
        } else if duration > 0 && rate != old_rate && self.timers.self_healing.has_started() {
            let ratio = if old_rate > 0 {
                f64::from(rate) / f64::from(old_rate)
            } else {
                1.0
            };
            let remaining = f64::from(self.timers.self_healing.timer.remaining(frame)) * ratio;
            self.timers.self_healing.set_time_left(remaining as i32);
        }
    }
}

/// `CDTimerClass::HasStarted`.
pub fn timer_started(timer: CdTimer) -> bool {
    timer.start_frame() != crate::sim::timer::PAUSED_START_FRAME
}

/// `ShieldClass::GetArmorType`: inherit the techno armor when the shield type
/// asks for it and the type's name gates allow it, otherwise the shield type's
/// own armor.
pub fn shield_armor(
    ty: &ShieldType,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> crate::rules::armor::ArmorId {
    if ty.inherit_armor_from_techno()
        && let Some(object) = object
    {
        let allowed = ty.inherit_armor_allowed().is_empty()
            || ty
                .inherit_armor_allowed()
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&object.id))
                && !ty
                    .inherit_armor_disallowed()
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&object.id));
        if allowed {
            return object.armor_id();
        }
    }
    crate::rules::armor::armor_index(ty.armor())
}

/// The parsed `ShieldTypeClass*` vector a Phobos list reader built: tokens
/// the catalog does not know never reached the native vector
/// (`detail::parse_values`, `Utilities/TemplateDef.h:1728..1741`, drops
/// every token whose `Parser<T>::Parse` fails).
pub fn parsed_shield_type_names<'a>(
    rules: &'a RuleSet,
    tokens: &'a [String],
) -> impl Iterator<Item = &'a str> + 'a {
    tokens
        .iter()
        .map(String::as_str)
        .filter(|token| rules.shield_type(token).is_some())
}

/// `isShieldTypeEligible` (`Detonate.cpp:437..440`):
/// `!(list.size() > 0 && !list.contains(shieldType))` over the parsed list,
/// so a list with no catalog entry reaches every shield type.
pub fn shield_type_eligible(rules: &RuleSet, tokens: &[String], current: &str) -> bool {
    for token in parsed_shield_type_names(rules, tokens) {
        if token.eq_ignore_ascii_case(current) {
            return true;
        }
    }
    parsed_shield_type_names(rules, tokens).next().is_none()
}

/// `NullableVector::GetElements(default)` (`Utilities/Template.h:366..375`):
/// an unset override falls back to `Shield.AffectTypes`.
pub fn override_or_fallback<'a>(
    override_list: Option<&'a Vec<String>>,
    fallback: &'a [String],
) -> &'a [String] {
    override_list.map(Vec::as_slice).unwrap_or(fallback)
}

/// `GeneralUtils::GetWarheadVersusArmor(WH, Techno, Type)` for the split
/// targeting check: the shield's armor while it is active and the warhead
/// cannot penetrate it, else the TechnoType's.
pub fn warhead_armor_for_target(
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    entity: &crate::sim::game_entity_state::GameEntity,
    shield: Option<&ShieldState>,
    warhead: &crate::rules::warhead_type::WarheadType,
) -> crate::rules::armor::ArmorId {
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return crate::rules::armor::ArmorId::NONE;
    };
    let Some(state) = shield else {
        return object.armor_id();
    };
    let Some(ty) = rules.shield_type(state.type_name()) else {
        return object.armor_id();
    };
    restart_armor(rules, state, ty, warhead, object)
}

/// Phobos `ShieldClass::CanBePenetrated`, used by the receive hook at
/// `0x701900+0x6`: Psychedelic selects ImmuneToBerserk before Shield.Penetrate.
/// Source: Phobos b90ab4bc, src/New/Entity/ShieldClass.cpp:379..395.
pub fn can_be_penetrated(
    rules: &RuleSet,
    state: &ShieldState,
    ty: &ShieldType,
    warhead: &crate::rules::warhead_type::WarheadType,
) -> bool {
    // `affectedTypes = Penetrate_Types.GetElements(AffectTypes)`; the
    // `size > 0 && !contains` test runs over the parsed vector.
    if !shield_type_eligible(
        rules,
        override_or_fallback(
            warhead.shield.penetrate_types.as_ref(),
            &warhead.shield.affect_types,
        ),
        state.type_name(),
    ) {
        return false;
    }
    if warhead.psychedelic {
        !ty.immune_to_berserk()
    } else {
        warhead.shield.penetrate
    }
}

/// `GeneralUtils::GetWarheadVersusArmor(WH, Techno, Type)`: the shield's own
/// armor while it is active and the warhead cannot penetrate it, else the
/// techno's.
pub fn restart_armor(
    rules: &RuleSet,
    state: &ShieldState,
    ty: &ShieldType,
    warhead: &crate::rules::warhead_type::WarheadType,
    target_type: &crate::rules::object_type::ObjectType,
) -> crate::rules::armor::ArmorId {
    if state.is_active() && !can_be_penetrated(rules, state, ty, warhead) {
        shield_armor(ty, Some(target_type))
    } else {
        target_type.armor_id()
    }
}
