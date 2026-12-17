//! Phobos Shields: per-object shield points, damage absorption and recovery.
//!
//! Native identity: Phobos `ShieldClass`
//! (`src/New/Entity/ShieldClass.{h,cpp}`), owned by `TechnoExt`. The damage
//! entry is the installed hook `0x701900+0x6`
//! (`src/Ext/Techno/Hooks.ReceiveDamage.cpp`), which runs before gamemd's
//! `TechnoClass::ReceiveDamage` armour divides and replaces `args->Damage`
//! with the damage left after absorption. `ShieldClass::AI` runs from
//! `TechnoClass_AI @ 0x6F9E50+0x5` -> `TechnoExt::OnEarlyUpdate`, i.e. at the
//! start of each object's own AI turn, which is where [`tick`] runs.
//!
//! One owner: this module owns shield points and their timers; the Rules
//! catalog owns the type values. `GameEntity::shield` is the only copy. The
//! warhead shield-modifier detonation arm
//! (`WarheadTypeExt::ApplyShieldModifiers`, `src/Ext/WarheadType/Detonate.cpp:368..465`)
//! also mutates shield state here, called per target from
//! `sim::combat::crit::detonate`. Idle animations, the `HitFlash` spotlight,
//! the plain type conversion (`ConvertCheck`), deploy/redeploy transfer
//! (`SyncShieldToAnother`) and the shield-armour targeting substitution are
//! all owned here.

use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::rules::phobos_shields::{ShieldType, ShieldWarheadRules};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::EntityDamageEvent;
use crate::sim::combat::damage::DefenceDivisors;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::{OreGrowthConfig, OreGrowthState};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::vision::FogState;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{
    AlphaShapes, ExpiryListeners, FrameChannel, ObjectSubstrate, SimSoundEvent, Simulation,
};

/// One `CDTimerClass` with the one bit [`CdTimer`] cannot carry: whether it was
/// ever started. A never-started timer is neither `Completed` nor `InProgress`;
/// a paused timer keeps its remaining frames and resumes.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct ShieldTimer {
    timer: CdTimer,
    started: bool,
}

impl ShieldTimer {
    fn start(&mut self, frame: i32, duration: i32) {
        self.timer.start(frame, duration);
        self.started = true;
    }

    fn stop(&mut self) {
        self.timer = CdTimer::default();
        self.started = false;
    }

    fn pause(&mut self, frame: i32) {
        if self.started {
            self.timer.pause(frame);
        }
    }

    fn resume_if_paused(&mut self, frame: i32) {
        if self.started && !timer_started(self.timer) {
            self.timer.resume(frame);
        }
    }

    fn has_started(self) -> bool {
        timer_started(self.timer)
    }

    fn completed(self, frame: i32) -> bool {
        self.has_started() && self.timer.expired(frame)
    }

    fn in_progress(self, frame: i32) -> bool {
        self.has_started() && !self.timer.expired(frame)
    }

    /// `timer->TimeLeft = X`: replace the stored countdown, keeping the frame
    /// anchor. A running timer's remaining therefore still shrinks by the
    /// frames since its original start, and a paused timer freezes the new
    /// value.
    fn set_time_left(&mut self, time_left: i32) {
        self.timer = CdTimer::from_raw(self.timer.start_frame(), time_left);
    }
}

/// The four `CDTimerClass` instances `ShieldClass` uses for recovery plus the
/// two warhead-modifier timers of `ShieldClass::Timers`
/// (`src/New/Entity/ShieldClass.h:184..197`). The timers are frame-anchored,
/// so pausing stores the remaining frames and resuming re-anchors, matching
/// [`CdTimer`]'s native contract.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct ShieldTimers {
    pub(crate) self_healing_combat_restart: ShieldTimer,
    pub(crate) self_healing: ShieldTimer,
    pub(crate) self_healing_wh_modifier: ShieldTimer,
    pub(crate) respawn_combat_restart: ShieldTimer,
    pub(crate) respawn: ShieldTimer,
    pub(crate) respawn_wh_modifier: ShieldTimer,
}

/// `ShieldClass`'s warhead recovery modifier
/// (`src/New/Entity/ShieldClass.h:170..179`): the values a warhead's
/// `Shield.Respawn.*`/`Shield.SelfHealing.*` install for
/// `duration` frames. `rate`/`delay` follow the constructor's `-1` sentinel
/// (`ShieldClass.cpp:27..28`); `amount` is only read while the matching
/// modifier timer is in progress, which is exactly when it was written.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ShieldRecoveryModifier {
    amount: f64,
    rate: i32,
    restart_in_combat: bool,
    restart_in_combat_delay: i32,
    anim: Vec<String>,
    weapon: Option<String>,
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
    /// `ShieldClass`'s constructor: `SetHP(InitialStrength.Get(Strength))`,
    /// `Online=true`, `Respawn_Rate_Warhead`/`SelfHealing_Rate_Warhead` -1,
    /// no timer started (`ShieldClass.cpp:20..37`).
    pub(crate) fn new(type_name: String, initial_strength: i32, strength: i32) -> Self {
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

    pub(crate) fn new_attached(type_name: String, initial_strength: i32, strength: i32) -> Self {
        let mut state = Self::new(type_name, initial_strength, strength);
        state.attached = true;
        state
    }

    pub(crate) fn is_attached(&self) -> bool {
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
    pub(crate) fn frames_since_last_broken(&self, frame: i32) -> i32 {
        (frame as i64 - i64::from(self.last_break_frame)) as i32
    }

    /// `ShieldClass::GetHealthRatio` (`ShieldClass.h:45..48`).
    fn health_ratio(&self, ty: &ShieldType) -> f64 {
        f64::from(self.hp) / f64::from(ty.strength())
    }

    /// `ShieldClass::SetHP` (`ShieldClass.h:50..53`): `std::min` only.
    fn set_hp(&mut self, ty: &ShieldType, amount: i32) {
        self.hp = amount.min(ty.strength());
    }

    /// `ShieldClass::ConvertCheck`'s type-change tail: rebind the entry,
    /// scale HP by the two `Strength` values, and rescale or restart the
    /// recovery timer the new state uses.
    fn retype(&mut self, old: &ShieldType, new: &ShieldType, frame: i32) {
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
    fn set_respawn(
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
    fn set_self_healing(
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
fn timer_started(timer: CdTimer) -> bool {
    timer.start_frame() != crate::sim::timer::PAUSED_START_FRAME
}

/// `ShieldClass::GetPercentageAmount`.
fn percentage_amount(status: f64, strength: i32) -> i32 {
    if status == 0.0 {
        return 0;
    }
    if (-1.0..=1.0).contains(&status) {
        (f64::from(strength) * status).round() as i32
    } else {
        status.trunc() as i32
    }
}

/// `GeneralUtils::SafeMultiply(int, double)`: truncate toward zero, clamp to
/// the signed 32-bit range.
fn safe_multiply(value: i32, multiplier: f64) -> i32 {
    let product = f64::from(value) * multiplier;
    if product > f64::from(i32::MAX) {
        i32::MAX
    } else if product < f64::from(i32::MIN) {
        i32::MIN
    } else {
        product as i32
    }
}

/// `Math::clamp(value, min, max)`: `value < min` first, then `value > max`.
/// Unlike `Ord::clamp`, a reversed min/max pair yields `min` instead of
/// panicking.
fn clamp_native(value: i32, min: i32, max: i32) -> i32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// `ShieldClass::GetArmorType`: inherit the techno armor when the shield type
/// asks for it and the type's name gates allow it, otherwise the shield type's
/// own armor.
fn shield_armor(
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

/// `WarheadTypeExt::CanTargetHouse` (`src/Ext/WarheadType/Body.cpp:9..35`):
/// neutral, owner and ally/enemy gates in that native order. A null source
/// house passes, as native does. `HouseClass::IsNeutral` reads the house's
/// passive flag, which VERA stamps from `MultiplayPassive=`.
pub(crate) fn can_target_house(
    warhead: &crate::rules::warhead_type::WarheadType,
    source_house: Option<crate::sim::intern::InternedId>,
    target_owner: crate::sim::intern::InternedId,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
) -> bool {
    let Some(source) = source_house else {
        return true;
    };
    if !warhead.affects_neutral
        && houses
            .get(&target_owner)
            .is_some_and(|house| house.multiplay_passive())
    {
        return false;
    }
    let affects_allies = warhead.affects_allies;
    if warhead.affects_owner.unwrap_or(affects_allies) && target_owner == source {
        return true;
    }
    let allied = alliances.is_allied(interner, source, target_owner);
    if affects_allies && allied {
        return target_owner != source;
    }
    warhead.affects_enemies && !allied
}

/// The parsed `ShieldTypeClass*` vector a Phobos list reader built: tokens
/// the catalog does not know never reached the native vector
/// (`detail::parse_values`, `Utilities/TemplateDef.h:1728..1741`, drops
/// every token whose `Parser<T>::Parse` fails).
fn parsed_shield_type_names<'a>(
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
fn shield_type_eligible(rules: &RuleSet, tokens: &[String], current: &str) -> bool {
    for token in parsed_shield_type_names(rules, tokens) {
        if token.eq_ignore_ascii_case(current) {
            return true;
        }
    }
    parsed_shield_type_names(rules, tokens).next().is_none()
}

/// `NullableVector::GetElements(default)` (`Utilities/Template.h:366..375`):
/// an unset override falls back to `Shield.AffectTypes`.
fn override_or_fallback<'a>(
    override_list: Option<&'a Vec<String>>,
    fallback: &'a [String],
) -> &'a [String] {
    override_list.map(Vec::as_slice).unwrap_or(fallback)
}

/// `ShieldClass::BreakShield`'s animation list (`ShieldClass.cpp:852`):
/// `pBreakAnim.empty() ? pType->BreakAnim : pBreakAnim`, where emptiness is
/// the parsed vector's — names with no anim type never reached it.
fn break_anim_names(rules: &RuleSet, shield: &ShieldWarheadRules, ty: &ShieldType) -> Vec<String> {
    let warhead_list: Vec<String> = shield
        .break_anim
        .iter()
        .filter(|name| rules.has_anim_type(name))
        .cloned()
        .collect();
    if warhead_list.is_empty() {
        ty.break_anim().to_vec()
    } else {
        warhead_list
    }
}

/// `BreakShield`'s weapon (`ShieldClass.cpp:854`): the warhead's parsed
/// `Shield.BreakWeapon`, else the shield type's. A warhead token the weapon
/// catalog cannot resolve never reached Phobos's `WeaponTypeClass*` vector,
/// so the type's weapon stays in force instead of a silent no-weapon.
fn break_weapon_name(
    rules: &RuleSet,
    shield: &ShieldWarheadRules,
    ty: &ShieldType,
) -> Option<String> {
    let parsed = |name: &str| rules.weapon(name).is_some().then(|| name.to_owned());
    shield
        .break_weapon
        .as_deref()
        .and_then(parsed)
        .or_else(|| ty.break_weapon().and_then(parsed))
}

/// One `AnimExt::CreateRandomAnim` shield call
/// (`src/Ext/Anim/Body.cpp:407..432`) the committing caller spawns: a random
/// entry over `names` at `coord`, owned by the object's house and attached
/// to the object (`ownedObject=true`).
#[derive(Debug, Clone)]
pub(crate) struct PendingShieldAnim {
    names: Vec<String>,
    coord: crate::sim::anim_class::AnimWorldCoord,
    owner_house: crate::sim::intern::InternedId,
    owner_object: u64,
}

/// One `TechnoExt::FireWeaponAtSelf` shot
/// (`src/Ext/Techno/WeaponHelpers.cpp:102..105`) a `BreakShield` queued:
/// `WeaponTypeExt::DetonateAt(weapon, pThis, pThis)` — the weapon's own
/// `Damage=` on the shield owner, `pFiringHouse = nullptr`
/// (`src/Ext/WeaponType/Body.cpp` DetonateAt target overload). The caller
/// commits it through its receiver run.
#[derive(Debug, Clone)]
pub(crate) struct BreakShot {
    pub(crate) weapon_name: String,
    pub(crate) target_id: u64,
    pub(crate) impact: [i32; 3],
}

/// The stage's deferred presentation: animations to construct and break
/// weapons to detonate. Every committing caller executes it exactly once.
#[derive(Debug, Clone, Default)]
pub(crate) struct ShieldEmissions {
    anims: Vec<PendingShieldAnim>,
    shots: Vec<BreakShot>,
}

impl ShieldEmissions {
    fn spawn_anims(&mut self, world: &mut ShieldWorld<'_>, rules: &RuleSet) {
        for anim in std::mem::take(&mut self.anims) {
            world.spawn_random_owned_anim(
                rules,
                &anim.names,
                anim.coord,
                anim.owner_house,
                Some(anim.owner_object),
            );
        }
    }

    /// The break shots the per-object shield turn queued; the object turn
    /// commits them through its own damage/detonation run.
    pub(crate) fn into_shots(mut self) -> Vec<BreakShot> {
        std::mem::take(&mut self.shots)
    }
}

/// The result of the shield's pre-damage stage: the damage that continues to
/// the native Techno receiver, or `None` when no shield owns this hit.
pub(crate) struct ShieldReceipt {
    pub(crate) remaining: i32,
    /// The shield took a post-clamp positive hit; Phobos `ShieldClass.cpp`
    /// 249..255 then exposes the `DecloakDamagedTargets` uncloak to the
    /// caller before the native receiver body runs.
    pub(crate) shield_damage_positive: bool,
    /// `FireWeaponAtSelf` shots the stage's `BreakShield` queued; the
    /// caller commits them through its receiver run.
    pub(crate) break_shots: Vec<BreakShot>,
}

/// `ShieldClass::ReceiveDamage` (`0x701900+0x6`). `receiver_input` is the
/// value TechnoClass would otherwise receive (after InfantryClass's prone
/// adjustment); it replaces the event's raw damage on return.
pub(crate) fn pre_receive_damage(
    world: &mut ShieldWorld<'_>,
    combat_light_requests: &mut FrameChannel<crate::sim::combat::CombatLightRequest>,
    rules: &RuleSet,
    event: &EntityDamageEvent,
    receiver_input: i32,
    divisors: &DefenceDivisors,
) -> Option<ShieldReceipt> {
    let result = shield_stage(
        &world.substrate.entities,
        world.interner,
        world.session,
        world.houses,
        world.house_alliances,
        world.resolved_terrain.as_ref(),
        rules,
        event,
        receiver_input,
        divisors,
    )?;
    let mut emissions = result.emissions;
    if let Some(target) = world.substrate.entities.get_mut(event.target_id) {
        target.seldom.shield = Some(Box::new(result.state));
    }
    // `BreakShield`'s `KillAnim` runs before the break animation is created.
    if world
        .substrate
        .entities
        .get(event.target_id)
        .and_then(|target| target.seldom.shield.as_ref())
        .is_some_and(|state| state.hp <= 0)
        && let Some(mut state) = world
            .substrate
            .entities
            .get_mut(event.target_id)
            .and_then(|target| target.seldom.shield.take())
    {
        kill_idle_anim(world, &mut state);
        if let Some(target) = world.substrate.entities.get_mut(event.target_id) {
            target.seldom.shield = Some(state);
        }
    }
    emissions.spawn_anims(world, rules);
    if let Some(base_size) = result.hit_flash_size {
        let (target, target_status) = world
            .substrate
            .entities
            .get_with_status(event.target_id)
            .expect("the stage read the target");
        let coords = crate::sim::movement::ground_pose::object_get_coords(
            target,
            target_status.on_bridge(),
            world.resolved_terrain.as_ref(),
        );
        combat_light_requests.emit(crate::sim::combat::CombatLightRequest::ShieldHitFlash {
            coord: crate::sim::projectile::ProjectileCoord::new(coords.x, coords.y, coords.z),
            base_size,
            flags: result.hit_flash_flags,
        });
    }
    Some(ShieldReceipt {
        remaining: result.remaining,
        shield_damage_positive: result.shield_damage_positive,
        break_shots: std::mem::take(&mut emissions.shots),
    })
}

fn shield_stage(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    house_alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    event: &EntityDamageEvent,
    receiver_input: i32,
    divisors: &DefenceDivisors,
) -> Option<ShieldStageResult> {
    // The installed hook sits inside `if (!args->IgnoreDefenses)`.
    if event.receiver_flags.ignore_defenses {
        return None;
    }
    let (target, target_status) = entities.get_with_status(event.target_id)?;
    let mut state = target.seldom.shield.clone()?;
    let target_type = interner.object_type(target.type_ref(), rules)?;
    let warhead = interner.warhead_type(event.warhead_ref, rules)?;
    let frame = session.binary_frame() as i32;
    let ty = rules.shield_type(state.type_name())?;
    let shield_was_active = state.is_active();

    // Keep ShieldClass::ReceiveDamage's early returns inside its body. The
    // enclosing hook applies the recovery policy once to the surviving packet.
    let mut shield_damage_positive = false;
    let mut hit_flash_size = None;
    let mut hit_flash_flags = 0;
    let mut emissions = ShieldEmissions::default();
    // `pTechno->Location` for the break animation, `pTechno->GetCoords()` for
    // the absorbed-hit animation and the `FireWeaponAtSelf` impact.
    let location = crate::sim::movement::ground_pose::object_location(
        target,
        target_status.on_bridge(),
        resolved_terrain,
    );
    let shield_coord = crate::sim::anim_class::AnimWorldCoord {
        x: location.x,
        y: location.y,
        z: location.z,
    };
    let owner_house = target.owner();
    let owner_object = event.target_id;
    let impact = {
        let coords = crate::sim::movement::ground_pose::object_get_coords(
            target,
            target_status.on_bridge(),
            resolved_terrain,
        );
        [coords.x, coords.y, coords.z]
    };
    let shield_return = (|| {
        // `!health || Temporal || damage == 0` returns the damage unchanged.
        let temporal = target_status.is_warped_out();
        let mut remaining = receiver_input;
        if !shield_was_active || temporal || receiver_input == 0 {
            return remaining;
        }

        // `CanAffectInvulnerable`: an active curtain the warhead cannot penetrate
        // leaves the hit untouched (the stock IC gate owns it downstream). VERA
        // has no Ares `PenetratesIronCurtain` reader, so any active curtain blocks.
        let invulnerable = target.invulnerability().is_some_and(|invuln| {
            crate::sim::superweapon::invulnerability::is_invulnerable(
                Some(invuln),
                session.binary_frame(),
            )
        });
        if invulnerable {
            return remaining;
        }
        // `CanBePenetrated`: a penetrating warhead passes straight through, and
        // the shield-type gate may remove types from penetration. A Psychedelic
        // warhead also penetrates unless the shield type is `ImmuneToBerserk`.
        if can_be_penetrated(rules, &state, ty, warhead) {
            return remaining;
        }
        if target_type.immune {
            return remaining;
        }
        let type_immune = target_type.type_immune
            && entities.get(event.attacker_id).is_some_and(|source| {
                source.type_ref() == target.type_ref() && source.owner() == target.owner()
            });
        if type_immune {
            return remaining;
        }

        // Phobos ShieldClass.cpp:204..244 initializes both packet terms to
        // zero. House/Temporal gates skip their calculation, not the clamp.
        let source_house = event.source_house.or_else(|| {
            entities
                .get(event.attacker_id)
                .map(|attacker| attacker.owner())
        });
        let armor = shield_armor(ty, Some(target_type));
        let arms_multiplier = warhead.interaction(armor).multiplier();
        let apply_armor_mult = ty.apply_armor_mult(rules.shield_globals.apply_armor_mult);

        let mut armor_multiplier = 1.0;
        let (shield_damage, health_damage) = if can_target_house(
            warhead,
            source_house,
            target.owner(),
            interner,
            house_alliances,
            houses,
        ) && !warhead.temporal
        {
            let n_damage = if receiver_input >= 0 {
                let mut n_damage = receiver_input;
                if apply_armor_mult {
                    armor_multiplier = divisor_multiplier(divisors);
                    // A zero multiplier's native divide is an infinity; its x86
                    // conversion is INT_MIN, and `Math::max(..., 0)` answers 0.
                    n_damage = if armor_multiplier == 0.0 {
                        0
                    } else {
                        ((f64::from(n_damage) / armor_multiplier) as i32).max(0)
                    };
                }
                crate::sim::combat::damage::kernel::apply_warhead_damage(
                    n_damage,
                    warhead.cell_spread_f64,
                    warhead.percent_at_max_f64,
                    arms_multiplier,
                    event.distance_leptons,
                    session.no_damage(),
                    rules.combat_damage.max_damage,
                )
            } else {
                -crate::sim::combat::damage::kernel::apply_warhead_damage(
                    -receiver_input,
                    warhead.cell_spread_f64,
                    warhead.percent_at_max_f64,
                    arms_multiplier,
                    event.distance_leptons,
                    session.no_damage(),
                    rules.combat_damage.max_damage,
                )
            };
            // Phobos `ShieldClass::ReceiveDamage`, installed at `0x701900+0x6`:
            // src/New/Entity/ShieldClass.cpp (b90ab4b), applies these coefficients
            // after both signs of the damage kernel, including healing warheads.
            // `affectsShield` is the parsed `Shield.AffectTypes` size/contains
            // test (`ShieldClass.cpp:230`), so tokens with no catalog entry
            // never count.
            let affects =
                shield_type_eligible(rules, &warhead.shield.affect_types, state.type_name());
            let absorb = if affects {
                warhead
                    .shield
                    .absorb_percent
                    .unwrap_or_else(|| ty.absorb_percent())
            } else {
                ty.absorb_percent()
            };
            let pass = if affects {
                warhead
                    .shield
                    .pass_percent
                    .unwrap_or_else(|| ty.pass_percent())
            } else {
                ty.pass_percent()
            };
            (
                (f64::from(n_damage) * absorb) as i32,
                (f64::from(receiver_input) * pass) as i32,
            )
        } else {
            (0, 0)
        };

        let original_shield_damage = shield_damage;
        let min = warhead
            .shield
            .received_minimum
            .unwrap_or_else(|| ty.received_damage_minimum());
        let max = warhead
            .shield
            .received_maximum
            .unwrap_or_else(|| ty.received_damage_maximum());
        let shield_damage = clamp_native(
            shield_damage,
            safe_multiply(min, warhead.shield.received_min_multiplier),
            safe_multiply(max, warhead.shield.received_max_multiplier),
        );

        if shield_damage > 0 {
            // `ShieldClass.cpp:249..255` gates the firer-visible response and
            // the `DecloakDamagedTargets` uncloak on this post-clamp value.
            shield_damage_positive = true;
            let residue = shield_damage - state.hp;
            if residue >= 0 {
                // `BreakShield(pWHExt->Shield_BreakAnim,
                // pWHExt->Shield_BreakWeapon.Get(nullptr))`
                // (`ShieldClass.cpp:261..271`): the warhead's lists with the
                // shield type's as fallback.
                let break_anims = break_anim_names(rules, &warhead.shield, ty);
                emissions.anims.push(PendingShieldAnim {
                    names: break_anims,
                    coord: shield_coord,
                    owner_house,
                    owner_object,
                });
                if let Some(weapon) = break_weapon_name(rules, &warhead.shield, ty) {
                    emissions.shots.push(BreakShot {
                        weapon_name: weapon,
                        target_id: event.target_id,
                        impact,
                    });
                }
                if ty.absorb_over_damage() {
                    break_shield_state(&mut state, ty, frame);
                    remaining = health_damage;
                } else {
                    let verses = f64::from_bits(arms_multiplier.bits());
                    let raw_residue =
                        f64::from(original_shield_damage - state.hp) * armor_multiplier / verses;
                    let actual_residue = raw_residue.max(0.0) as i32;
                    break_shield_state(&mut state, ty, frame);
                    remaining = actual_residue.wrapping_add(health_damage);
                }
            } else {
                // `FlashbangWarheadAt(size, ...)` under `HitFlash` and
                // `Shield_HitFlash` (`ShieldClass.cpp:289..297`).
                if ty.hit_flash() && warhead.shield.hit_flash {
                    hit_flash_size = Some(
                        ty.hit_flash_fixed_size()
                            .unwrap_or_else(|| shield_damage.saturating_mul(2)),
                    );
                    let (red, green, blue, black) = ty.hit_flash_color();
                    hit_flash_flags = if black {
                        1
                    } else {
                        (if red { 0 } else { 2 })
                            | (if green { 0 } else { 4 })
                            | (if blue { 0 } else { 8 })
                    };
                }
                // `WeaponNullifyAnim(pWHExt->Shield_HitAnim)` under
                // `!Shield.SkipHitAnim` (`ShieldClass.cpp:297..298`): the
                // warhead's parsed list, else the type's `HitAnim`.
                if !warhead.shield.skip_hit_anim {
                    let mut hit_names: Vec<String> = warhead
                        .shield
                        .hit_anim
                        .iter()
                        .filter(|name| rules.has_anim_type(name))
                        .cloned()
                        .collect();
                    if hit_names.is_empty() {
                        hit_names = ty.hit_anim().to_vec();
                    }
                    emissions.anims.push(PendingShieldAnim {
                        names: hit_names,
                        coord: crate::sim::anim_class::AnimWorldCoord {
                            x: impact[0],
                            y: impact[1],
                            z: impact[2],
                        },
                        owner_house,
                        owner_object,
                    });
                }
                state.hp = -residue;
                remaining = health_damage;
            }
        } else if shield_damage < 0 {
            let lost = ty.strength().wrapping_sub(state.hp);
            if lost == 0 {
                let mut result = receiver_input;
                let verses = f64::from_bits(
                    warhead
                        .interaction(target_type.armor_id())
                        .multiplier()
                        .bits(),
                );
                if f64::from(result) * verses > 0.0 {
                    result = 0;
                }
                remaining = result;
            } else {
                let remain_lost = lost.wrapping_add(shield_damage);
                if remain_lost < 0 {
                    state.hp = ty.strength();
                } else {
                    state.hp = state.hp.wrapping_sub(shield_damage);
                }
                remaining = 0;
            }
        } else {
            remaining = health_damage;
        }
        remaining
    })();

    // Phobos Hooks.ReceiveDamage.cpp:155..163 writes only nonnegative
    // shield returns into args->Damage; a negative return keeps the caller's
    // original healing packet for the ordinary receiver.
    let remaining = if shield_was_active && shield_return >= 0 {
        shield_return
    } else {
        receiver_input
    };
    let restart = restart_is_due(
        receiver_input,
        remaining,
        shield_was_active,
        warhead,
        restart_armor(rules, &state, ty, warhead, target_type),
    );
    Some(finish_stage(
        state,
        ty,
        frame,
        remaining,
        restart,
        shield_damage_positive,
        emissions,
        hit_flash_size,
        hit_flash_flags,
    ))
}

/// `GeneralUtils::GetWarheadVersusArmor(WH, Techno, Type)` for the split
/// targeting check: the shield's armor while it is active and the warhead
/// cannot penetrate it, else the TechnoType's.
#[allow(dead_code)] // called by the Phobos airburst targeting module compiled in its own test group
pub(crate) fn warhead_armor_for_target(
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
    warhead: &crate::rules::warhead_type::WarheadType,
) -> crate::rules::armor::ArmorId {
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return crate::rules::armor::ArmorId::NONE;
    };
    let Some(state) = entity.shield() else {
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
pub(crate) fn can_be_penetrated(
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

/// Whether an active, damaged shield makes its carrier look damaged to a
/// negative-damage weapon. Phobos `HealthRatio_Wrapper` and its GetFireError /
/// WhatAction `AresScheme` prefix use the shield's health ratio unless the
/// warhead penetrates the shield (`Shield.Penetrate` / `Shield.Penetrate.Types`
/// / `ImmuneToBerserk`).
pub(crate) fn shield_blocks_healing_target(
    rules: &RuleSet,
    target: &crate::sim::game_entity::GameEntity,
    warhead: Option<&crate::rules::warhead_type::WarheadType>,
) -> bool {
    let Some(state) = target.shield() else {
        return false;
    };
    if !state.is_active() {
        return false;
    }
    let Some(ty) = rules.shield_type(state.type_name()) else {
        return false;
    };
    if ty.strength() <= 0 || state.hp() >= ty.strength() {
        return false;
    }
    !warhead.is_some_and(|warhead| can_be_penetrated(rules, state, ty, warhead))
}

/// `GeneralUtils::GetWarheadVersusArmor(WH, Techno, Type)`'s armor for a live
/// target: [`restart_armor`] when it carries a shield, else its type's armor.
pub(crate) fn warhead_versus_armor(
    target: &crate::sim::game_entity::GameEntity,
    rules: &RuleSet,
    warhead: &crate::rules::warhead_type::WarheadType,
    target_type: &crate::rules::object_type::ObjectType,
) -> crate::rules::armor::ArmorId {
    match target
        .shield()
        .and_then(|state| Some((state, rules.shield_type(state.type_name())?)))
    {
        Some((state, ty)) => restart_armor(rules, state, ty, warhead, target_type),
        None => target_type.armor_id(),
    }
}

/// `GeneralUtils::GetWarheadVersusArmor(WH, Techno, Type)`: the shield's own
/// armor while it is active and the warhead cannot penetrate it, else the
/// techno's.
fn restart_armor(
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

/// Phobos Hooks.ReceiveDamage.cpp:153..177 (b90ab4bc): an active shield's
/// nonnegative reduced return restarts both timers, including Psychedelic.
/// Independently, a positive non-Psychedelic packet restarts them when damage
/// was reduced or the effective Verses product reaches one point. Timer
/// restarts use the same frame/rate, so satisfying both branches is idempotent.
fn restart_is_due(
    receiver_input: i32,
    remaining: i32,
    shield_was_active: bool,
    warhead: &crate::rules::warhead_type::WarheadType,
    armor: crate::rules::armor::ArmorId,
) -> bool {
    if shield_was_active && remaining >= 0 && receiver_input > remaining {
        return true;
    }
    if receiver_input <= 0 || warhead.psychedelic {
        return false;
    }
    receiver_input.wrapping_sub(remaining) > 0 || {
        let verses = f64::from_bits(warhead.interaction(armor).multiplier().bits());
        verses * f64::from(receiver_input) >= 1.0
    }
}

/// The shield's receive-stage outcome: the state to write on commit and the
/// damage that continues to the native receiver.
struct ShieldStageResult {
    state: ShieldState,
    remaining: i32,
    /// Post-clamp `shieldDamage > 0`: `ShieldClass.cpp:249..255` gates the
    /// shield owner's `DecloakDamagedTargets` uncloak on it.
    shield_damage_positive: bool,
    /// The break/hit animations and break weapons the stage queued.
    emissions: ShieldEmissions,
    /// `FlashbangWarheadAt`'s spotlight size for an absorbed, non-breaking
    /// hit; the committing stage emits it as presentation.
    hit_flash_size: Option<i32>,
    /// Spotlight channel masks for that flash (`1` NoColor, `2` NoRed,
    /// `4` NoGreen, `8` NoBlue).
    hit_flash_flags: u32,
}

/// Finish the stage's state locally; the committing caller writes it back.
fn finish_stage(
    mut state: Box<ShieldState>,
    ty: &ShieldType,
    frame: i32,
    remaining: i32,
    restart: bool,
    shield_damage_positive: bool,
    emissions: ShieldEmissions,
    hit_flash_size: Option<i32>,
    hit_flash_flags: u32,
) -> ShieldStageResult {
    if restart {
        restart_recovery_in_combat(&mut state, ty, frame);
    }
    ShieldStageResult {
        state: *state,
        remaining,
        shield_damage_positive,
        emissions,
        hit_flash_size,
        hit_flash_flags,
    }
}

/// The techno armour multiplier `GetCurrentArmorMultiplier` reads for the
/// shield's own divide: house category float * `Techno+0x158` * STRONGER.
fn divisor_multiplier(divisors: &DefenceDivisors) -> f64 {
    let house = f64::from(f32::from_bits(divisors.house_type_armor.bits()));
    let unit = f64::from_bits(divisors.unit_armor.bits());
    let rank = divisors
        .rank_armor
        .map_or(1.0, |value| f64::from_bits(value.bits()));
    house * unit * rank
}

/// `ShieldClass::BreakShield`'s state part (`ShieldClass.cpp:836..849`):
/// clear points, start the respawn timer under the active warhead modifier
/// or the type's configuration, stop self-healing, remember the frame.
fn break_shield_state(state: &mut ShieldState, ty: &ShieldType, frame: i32) {
    state.hp = 0;
    let has_modifier = state.timers.respawn_wh_modifier.in_progress(frame);
    let respawning = match state.respawn_modifier.as_ref() {
        Some(modifier) if has_modifier => modifier.amount != 0.0,
        _ => ty.respawn() != 0.0,
    };
    if respawning {
        let rate = match state.respawn_modifier.as_ref() {
            Some(modifier) if has_modifier => modifier.rate,
            _ => ty.respawn_rate(),
        };
        state.timers.respawn.start(frame, rate);
    }
    state.timers.self_healing.stop();
    state.last_break_frame = frame as u32;
}

/// `SetRespawnRestartInCombat` (`ShieldClass.cpp:965..985`) and
/// `SetSelfHealingRestartInCombat` (`:1019..1037`) together: the warhead
/// modifier's values govern while its timer is in progress.
fn restart_recovery_in_combat(state: &mut ShieldState, ty: &ShieldType, frame: i32) {
    let respawn_modifier = state
        .respawn_modifier
        .as_ref()
        .filter(|_| state.timers.respawn_wh_modifier.in_progress(frame));
    let (respawn_restart, respawn_delay, respawn_rate) = match respawn_modifier {
        Some(modifier) => (
            modifier.restart_in_combat,
            modifier.restart_in_combat_delay,
            modifier.rate,
        ),
        None => (
            ty.respawn_restart_in_combat(),
            ty.respawn_restart_in_combat_delay(),
            ty.respawn_rate(),
        ),
    };
    if respawn_restart {
        if respawn_delay > 0 {
            state
                .timers
                .respawn_combat_restart
                .start(frame, respawn_delay);
            state.timers.respawn.stop();
        } else if state.hp <= 0 && respawn_rate != 0 {
            state.timers.respawn.start(frame, respawn_rate);
        }
    }
    let healing_modifier = state
        .self_healing_modifier
        .as_ref()
        .filter(|_| state.timers.self_healing_wh_modifier.in_progress(frame));
    let (healing_restart, healing_delay, healing_rate) = match healing_modifier {
        Some(modifier) => (
            modifier.restart_in_combat,
            modifier.restart_in_combat_delay,
            modifier.rate,
        ),
        None => (
            ty.self_healing_restart_in_combat(),
            ty.self_healing_restart_in_combat_delay(),
            ty.self_healing_rate(),
        ),
    };
    if healing_restart {
        if healing_delay > 0 {
            state
                .timers
                .self_healing_combat_restart
                .start(frame, healing_delay);
            state.timers.self_healing.stop();
        } else if state.hp > 0 && healing_rate != 0 {
            state.timers.self_healing.start(frame, healing_rate);
        }
    }
}

/// The AI visit's fixed presentation context: the shield object's identity
/// and coordinates. `location` is `pTechno->Location`
/// (`CreateRandomAnim`'s respawn point), `coords` `pTechno->GetCoords()`
/// (`FireWeaponAtSelf`'s impact).
struct ShieldObjectContext {
    owner_house: crate::sim::intern::InternedId,
    owner_object: u64,
    location: crate::sim::anim_class::AnimWorldCoord,
    coords: [i32; 3],
}

/// The owners a shield pass reads or writes. The pass creates and removes
/// `AnimClass` instances, so it needs the animation constructor's owners
/// together with the shield's entity, houses and map channels, not the whole
/// simulation. This keeps the object pass's owner handouts explicit.
pub(crate) struct ShieldWorld<'a> {
    pub(crate) object_placement_scope_depth: u32,
    pub(crate) substrate: &'a mut ObjectSubstrate,
    pub(crate) interner: &'a mut StringInterner,
    pub(crate) terrain_objects: &'a mut TerrainObjectStore,
    pub(crate) ore_growth_config: &'a OreGrowthConfig,
    pub(crate) ore_growth_state: &'a mut OreGrowthState,
    pub(crate) houses: &'a Houses,
    pub(crate) house_alliances: &'a HouseAlliances,
    pub(crate) session: &'a ScenarioSession,
    pub(crate) rng: &'a mut SimRng,
    pub(crate) native_unique_ids: &'a mut Option<NativeUniqueIdCursor>,
    pub(crate) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(crate) sounds: &'a mut FrameChannel<SimSoundEvent>,
    pub(crate) projectiles: &'a mut ProjectileStore,
    pub(crate) resolved_terrain: &'a mut Option<ResolvedTerrainGrid>,
    pub(crate) shared_cell_dummy: &'a SharedCellDummy,
    pub(crate) overlay_grid: &'a mut Option<OverlayGrid>,
    pub(crate) smudge_grid_slot: &'a mut Option<SmudgeGrid>,
    pub(crate) dirty_cells: &'a mut DirtyCells,
    pub(crate) alpha_shapes: &'a mut AlphaShapes,
    pub(crate) fog: &'a mut FogState,
    pub(crate) expiry_listeners: &'a mut ExpiryListeners,
    pub(crate) power_states: &'a crate::sim::power_system::PowerStates,
}

impl ShieldWorld<'_> {
    /// Resolve one `AnimExt::CreateRandomAnim` shield call: a random
    /// qualifying name, then construction owned by the object's house and
    /// attached to the object.
    fn spawn_random_owned_anim(
        &mut self,
        rules: &RuleSet,
        names: &[String],
        world_coord: crate::sim::anim_class::AnimWorldCoord,
        owner_house: crate::sim::intern::InternedId,
        owner_object: Option<u64>,
    ) -> Option<crate::sim::anim_class::AnimId> {
        let type_name =
            crate::sim::anim_class::pick_random_anim_type(self.interner, self.rng, rules, names)?;
        self.spawn_named_owned_anim(rules, type_name, world_coord, owner_house, owner_object)
    }

    /// One already-resolved idle animation, with no `CreateRandomAnim` draw.
    fn spawn_named_owned_anim(
        &mut self,
        rules: &RuleSet,
        type_name: crate::sim::intern::InternedId,
        world_coord: crate::sim::anim_class::AnimWorldCoord,
        owner_house: crate::sim::intern::InternedId,
        owner_object: Option<u64>,
    ) -> Option<crate::sim::anim_class::AnimId> {
        crate::sim::anim_class::spawn::spawn_owned_anim(
            self.object_placement_scope_depth,
            self.substrate,
            self.interner,
            self.terrain_objects,
            self.ore_growth_config,
            self.ore_growth_state,
            self.session,
            self.rng,
            self.native_unique_ids,
            self.lifecycle_test_events,
            self.sounds,
            self.projectiles,
            self.resolved_terrain,
            self.shared_cell_dummy,
            self.overlay_grid,
            self.smudge_grid_slot,
            self.dirty_cells,
            self.alpha_shapes,
            rules,
            self.houses,
            type_name,
            world_coord,
            0,
            0x600,
            Some(owner_house),
            owner_object,
            None,
        )
    }

    /// `ShieldClass::KillAnim` reaches `AnimClass::UnInit`; keep the scalar
    /// destructor so the owner flag and display registrations go with it.
    fn kill_anim(&mut self, id: crate::sim::anim_class::AnimId) {
        crate::sim::anim_class::scalar_delete_anim(
            self.substrate,
            self.terrain_objects,
            self.fog,
            self.sounds,
            self.projectiles,
            self.expiry_listeners,
            self.alpha_shapes,
            id,
        );
    }
}

/// `ShieldClass::KillAnim`: drop the idle animation with the same full
/// destructor `UnInit` runs, not a bare store removal.
fn kill_idle_anim(world: &mut ShieldWorld<'_>, state: &mut ShieldState) {
    if let Some(anim) = state.idle_anim.take() {
        world.kill_anim(anim);
    }
    state.idle_anim_name = None;
}

/// Phobos TemporalClass_AI (71A88D) -> TechnoExt::UpdateTemporal ->
/// ShieldClass::AI_Temporal. Pause the selected clock only on entry.
pub(crate) fn enter_temporal(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    target: u64,
    frame: i32,
) {
    let Some(state) = substrate
        .entities
        .get_mut_if(target, |entity| {
            entity
                .seldom
                .shield
                .as_ref()
                .is_some_and(|shield| !shield.temporal)
        })
        .and_then(|entity| entity.seldom.shield.as_deref_mut())
    else {
        return;
    };
    state.temporal = true;
    if state.hp <= 0 {
        state.timers.respawn.pause(frame);
    } else {
        state.timers.self_healing.pause(frame);
    }
}

/// Applies `ShieldClass::ConvertCheck`'s type decision to one shield state.
/// The old type is kept when `AllowTransfer.Convert` admits it; otherwise the
/// state adopts `new_ty` and scales its points. `SelfHealing.EnabledBy` is
/// tested on the type the shield actually ends up with, not only the
/// destination.
fn apply_convert_check(
    state: &mut ShieldState,
    old_ty: Option<&ShieldType>,
    new_ty: &ShieldType,
    allow_transfer: bool,
    frame: i32,
) {
    let chosen_ty = match old_ty {
        Some(old_ty) if allow_transfer => old_ty,
        _ => new_ty,
    };
    if let Some(old_ty) = old_ty
        && chosen_ty.name() != old_ty.name()
    {
        state.retype(old_ty, chosen_ty, frame);
    }
    // `ConvertCheck` turns the flag on for the same-type early return too.
    if chosen_ty.self_healing_enabled_by().is_empty() {
        state.self_healing_enabled = true;
    }
}

/// `ShieldClass::ConvertCheck` (`ShieldClass.cpp:ConvertCheck`), the
/// plain type-conversion path (no `pOldShield`): an old shield whose type
/// allows `AllowTransfer.Convert` survives unchanged; otherwise it retypes
/// to the destination's shield type, scaling HP and the running recovery
/// timer. When the destination type has no shield, the old state is parked in
/// `Seldom::saved_shield` until a type with a shield converts it back through
/// the same `AllowTransfer.Convert` decision. A destination type with a shield
/// takes the parked state back (retyped or kept by `AllowTransfer.Convert`) or
/// creates its own initial shield when none was parked. A removed active
/// shield returns the idle animation `KillAnim` would uninit, for the caller's
/// animation owner to delete.
pub(crate) fn convert_shield_for_type_change(
    entities: &mut crate::sim::entity_store::EntityStore,
    frame: i32,
    id: u64,
    rules: &RuleSet,
    destination_shield_type: Option<&str>,
) -> Option<crate::sim::anim_class::AnimId> {
    let destination_ty = destination_shield_type
        .and_then(|name| rules.shield_type(name))
        .filter(|ty| ty.strength() > 0)
        .cloned();
    let actor = entities.get_mut(id)?;

    if let Some(mut state) = actor.seldom.shield.take() {
        let old_name = state.type_name().to_owned();
        let Some(old_ty) = rules.shield_type(&old_name).cloned() else {
            return state.idle_anim;
        };
        let Some(new_ty) = destination_ty else {
            let idle_anim = state.idle_anim.take();
            state.idle_anim_name = None;
            actor.seldom.saved_shield = Some(state);
            return idle_anim;
        };
        let allow_transfer = old_ty.allow_transfer_convert(state.is_attached());
        apply_convert_check(&mut state, Some(&old_ty), &new_ty, allow_transfer, frame);
        actor.seldom.shield = Some(state);
        actor.seldom.saved_shield = None;
        return None;
    }

    if let Some(mut state) = actor.seldom.saved_shield.take() {
        let Some(new_ty) = destination_ty else {
            actor.seldom.saved_shield = Some(state);
            return None;
        };
        let old_ty = rules.shield_type(state.type_name()).cloned();
        let allow_transfer = old_ty
            .as_ref()
            .is_some_and(|ty| ty.allow_transfer_convert(state.is_attached()));
        apply_convert_check(&mut state, old_ty.as_ref(), &new_ty, allow_transfer, frame);
        actor.seldom.shield = Some(state);
        return None;
    }

    if let Some(new_ty) = destination_ty {
        actor.seldom.shield = Some(Box::new(ShieldState::new(
            new_ty.name().to_owned(),
            new_ty.initial_strength(),
            new_ty.strength(),
        )));
    }
    None
}

/// Phobos `ShieldClass::SyncShieldToAnother(TechnoClass* pFrom,
/// TechnoClass* pTo)`: a deploy, undeploy or in-place conversion moves the
/// source shield to the object it becomes. `pTo` first takes the source
/// shield's type; `ConvertCheck(pTo->GetTechnoType(), pFromShield)` then
/// either keeps it because `AllowTransfer` admits the move (tested with the
/// receiving shield's existing `Attached` flag, false when it had no shield;
/// the source's `Attached` is copied only afterward), or replaces it with the
/// destination type's own shield. When the destination type has no shield,
/// the original state is parked in `Seldom::saved_shield` until a conversion
/// back restores it. The source Building drops both its active and parked
/// shield; a source Unit is about to be uninitialized.
pub(crate) fn sync_shield_to_another(
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    frame: i32,
    from: u64,
    to: u64,
    rules: &RuleSet,
) {
    let Some(mut state) = entities
        .get(from)
        .and_then(|entity| {
            entity
                .seldom
                .shield
                .as_deref()
                .or(entity.seldom.saved_shield.as_deref())
        })
        .cloned()
    else {
        return;
    };
    let Some(old_ty) = rules.shield_type(state.type_name()).cloned() else {
        return;
    };
    let Some(destination_entity) = entities.get(to) else {
        return;
    };
    let destination_attached = destination_entity
        .seldom
        .shield
        .as_deref()
        .is_some_and(ShieldState::is_attached);
    let destination_type = interner
        .object_type(destination_entity.type_ref(), rules)
        .and_then(|object| object.shield_type().map(str::to_owned))
        .and_then(|name| rules.shield_type(&name).cloned())
        .filter(|ty| ty.strength() > 0);
    // The idle animation belongs to the source object's attachment; the
    // destination creates its own on the next shield visit.
    state.idle_anim = None;
    state.idle_anim_name = None;
    if let Some(new_ty) = destination_type {
        let allow_transfer = old_ty.allow_transfer(destination_attached);
        apply_convert_check(&mut state, Some(&old_ty), &new_ty, allow_transfer, frame);
        if let Some(entity) = entities.get_mut(to) {
            entity.seldom.shield = Some(Box::new(state));
            entity.seldom.saved_shield = None;
        }
    } else if let Some(entity) = entities.get_mut(to) {
        entity.seldom.shield = None;
        entity.seldom.saved_shield = Some(Box::new(state));
    }
    clear_source_building_shield(entities, from);
}

impl Simulation {
    /// Deferred deploy/undeploy handoff: the caller already owns the frame,
    /// so this hands the entity store and interner to the owner function.
    pub(crate) fn sync_shield_to_another(
        &mut self,
        frame: i32,
        from: u64,
        to: u64,
        rules: &RuleSet,
    ) {
        sync_shield_to_another(
            &mut self.substrate.entities,
            &self.interner,
            frame,
            from,
            to,
            rules,
        );
    }
}

fn clear_source_building_shield(entities: &mut crate::sim::entity_store::EntityStore, id: u64) {
    let is_building = entities
        .get(id)
        .is_some_and(|entity| entity.category() == crate::map::entities::EntityCategory::Structure);
    if !is_building {
        return;
    }
    if let Some(entity) = entities.get_mut(id) {
        entity.seldom.shield = None;
        entity.seldom.saved_shield = None;
    }
}

/// `EnabledByCheck` (`ShieldClass.cpp`): the type's
/// `SelfHealing.EnabledBy` names owner buildings that keep self-healing and
/// respawn active. Phobos stores `BuildingTypeClass*` in that list, so a
/// name that is not a building of the loaded catalog is dropped; an empty
/// resulting list enables every shield. A listed building must be non-offline,
/// outside EMP and online, exactly as `BuildingClass::IsPowerOnline`.
fn enabled_by_owner_building(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    power_states: &crate::sim::power_system::PowerStates,
    owner: crate::sim::intern::InternedId,
    tokens: &[String],
    rules: &RuleSet,
) -> Option<bool> {
    let configured: Vec<&str> = tokens
        .iter()
        .map(String::as_str)
        .filter(|name| rules.building_type_index(name).is_some())
        .collect();
    if configured.is_empty() {
        return None;
    }
    let Some(house) = houses.get(&owner) else {
        return Some(false);
    };
    Some(
        house
            .base_projection()
            .buildings()
            .iter()
            .any(|&building_id| {
                let Some((building, building_status)) = entities.get_with_status(building_id)
                else {
                    return false;
                };
                if building_status.is_offline()
                    || entities.is_under_emp(building_id)
                    || !crate::sim::power_system::is_building_powered(
                        power_states.as_map(),
                        rules,
                        building,
                        interner,
                    )
                {
                    return false;
                }
                interner
                    .object_type(building.type_ref(), rules)
                    .is_some_and(|object| {
                        configured
                            .iter()
                            .any(|name| name.eq_ignore_ascii_case(&object.id))
                    })
            }),
    )
}

/// One `TechnoExt::OnEarlyUpdate -> ShieldClass::AI` visit, in the object's
/// own AI turn.
pub(crate) fn tick(world: &mut ShieldWorld<'_>, id: u64, rules: &RuleSet) -> ShieldEmissions {
    let frame = world.session.binary_frame() as i32;
    let Some((entity, core)) = world.substrate.entities.get_with_core(id) else {
        return ShieldEmissions::default();
    };
    let status = core.status();
    let health = core.health();
    let Some(mut state) = entity.shield().cloned() else {
        return ShieldEmissions::default();
    };
    let Some(ty) = rules.shield_type(state.type_name()) else {
        return ShieldEmissions::default();
    };

    // `InLimbo || IsImmobilized` skips the visit; a dead, removed or sinking
    // object drops its shield entirely.
    if status.in_limbo()
        || !health.is_alive()
        || !status.is_object_alive()
        || entity.sinking().is_active()
    {
        if !health.is_alive() || !status.is_object_alive() || entity.sinking().is_active() {
            // The shield pointer is gone; its attached idle animation still
            // belongs to this object's animation owner until `UnInit`.
            if let Some(mut dropped) = world
                .substrate
                .entities
                .get_mut(id)
                .and_then(|entity| entity.seldom.shield.take())
            {
                kill_idle_anim(world, &mut dropped);
            }
        }
        return ShieldEmissions::default();
    }

    // Phobos `ShieldClass::AI_Temporal` (src/New/Entity/ShieldClass.cpp,
    // b90ab4b) pauses recovery during the leaf's TemporalClass::Update;
    // frozen leaves skip `TechnoClass::AI @ 0x6F9E50` entirely. Persist
    // the pause without entering the normal AI's resume/recovery block.
    let techno_ratio = {
        let entity = world
            .substrate
            .entities
            .get(id)
            .expect("the entity was read above");
        let strength = world
            .interner
            .object_type(entity.type_ref(), rules)
            .map_or(1, |object| object.strength);
        health.ratio(strength)
    };
    state.temporal = status.is_warped_out();
    if state.temporal {
        if state.hp <= 0 {
            state.timers.respawn.pause(frame);
        } else {
            state.timers.self_healing.pause(frame);
        }
        apply_temporal_idle_action(world, ty, &mut state);
        if let Some(entity) = world.substrate.entities.get_mut(id) {
            entity.seldom.shield = Some(Box::new(state));
        }
        return ShieldEmissions::default();
    }

    // Chronosphere skips ShieldClass::AI through IsImmobilized (+0x27C),
    // but never calls AI_Temporal: its global-frame countdown keeps running.
    // The latch also gates the launch frame before BeingWarpedOut is set.
    // Teleport Process state 2 clears it at 0x7198E4 as warp-in begins.
    if entity.chrono_warp_latch() || entity.ai_frozen(status) {
        return ShieldEmissions::default();
    }

    // `EnabledByCheck`: `SelfHealing.EnabledBy` names buildings in the owner's
    // Building list, not the shield object's own type. The type can change
    // through deploy, undeploy or a conversion, so the visit re-reads it.
    let enabled_by = ty.self_healing_enabled_by();
    if let Some(enabled) = enabled_by_owner_building(
        &world.substrate.entities,
        world.interner,
        world.houses,
        world.power_states,
        entity.owner(),
        enabled_by,
        rules,
    ) {
        state.self_healing_enabled = enabled;
    }

    // `OnlineCheck` for a Powered shield type.
    if ty.powered() {
        let active = !status.is_offline()
            && !world.substrate.entities.is_under_emp(id)
            && crate::sim::power_system::is_building_powered(
                world.power_states.as_map(),
                rules,
                entity,
                world.interner,
            );
        if !active {
            state.online = false;
        } else if !state.online {
            state.online = true;
        }
    }

    let mut emissions = ShieldEmissions::default();
    let context = {
        let (entity, status) = world
            .substrate
            .entities
            .get_with_status(id)
            .expect("the entity was read above");
        let location = crate::sim::movement::ground_pose::object_location(
            entity,
            status.on_bridge(),
            world.resolved_terrain.as_ref(),
        );
        let coords = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            world.resolved_terrain.as_ref(),
        );
        ShieldObjectContext {
            owner_house: entity.owner(),
            owner_object: id,
            location: crate::sim::anim_class::AnimWorldCoord {
                x: location.x,
                y: location.y,
                z: location.z,
            },
            coords: [coords.x, coords.y, coords.z],
        }
    };
    if state.online && state.self_healing_enabled {
        // Resume the recovery timer when it is paused; Resume on a never
        // started timer leaves it due immediately, and the bodies below start
        // a fresh one through their `!HasStarted` failsafe.
        if state.hp <= 0 {
            state.timers.respawn.resume_if_paused(frame);
            respawn(&mut state, ty, frame, &context, &mut emissions);
            self_healing(&mut state, ty, frame, &context, &mut emissions);
        } else {
            state.timers.self_healing.resume_if_paused(frame);
            self_healing(&mut state, ty, frame, &context, &mut emissions);
        }
    } else if state.hp <= 0 {
        state.timers.respawn.pause(frame);
    } else {
        state.timers.self_healing.pause(frame);
    }

    sync_idle_anim(
        world,
        id,
        rules,
        ty,
        &mut state,
        f64::from_bits(
            crate::util::native_x87::MaskedX87Chop53::store_f64_masked_chop(techno_ratio).bits(),
        ),
        &context,
    );

    if let Some(entity) = world.substrate.entities.get_mut(id) {
        entity.seldom.shield = Some(Box::new(state));
    }
    // `AnimExt::CreateRandomAnim`'s owner house is the shield object's own,
    // `WeaponTypeExt::DetonateAt(weapon, pThis, pThis)` the break/respawn
    // weapon; the object turn commits through its own effects handle.
    emissions.spawn_anims(world, rules);
    emissions
}

/// `ShieldClass::AI_Temporal`'s `AttachedAnimFlag` switch: `Hides` kills,
/// `Temporal` sets `UnderTemporal`, `Paused` freezes the frame and
/// `PausedTemporal` does both.
fn apply_temporal_idle_action(
    world: &mut ShieldWorld<'_>,
    ty: &ShieldType,
    state: &mut ShieldState,
) {
    let Some(anim_id) = state.idle_anim else {
        return;
    };
    let action = ty.idle_anim_temporal_action();
    if action.hides() {
        kill_idle_anim(world, state);
        return;
    }
    let Some(anim) = world.substrate.anims.get_mut(anim_id) else {
        state.idle_anim = None;
        state.idle_anim_name = None;
        return;
    };
    if action.temporal() {
        anim.pause_attach_effect_anim_for_temporal();
    }
    if action.paused() {
        anim.pause();
    }
}

/// `ShieldClass::UpdateIdleAnim`/`CreateAnim`/`KillAnim` plus the
/// `OnlineCheck` `AttachedAnimFlag` handling: one authoritative owner keeps
/// the attached idle animation in step with the shield's type, strength and
/// online state. Temporal handling is [`apply_temporal_idle_action`], which
/// `AI_Temporal` reaches before normal AI.
fn sync_idle_anim(
    world: &mut ShieldWorld<'_>,
    id: u64,
    rules: &RuleSet,
    ty: &ShieldType,
    state: &mut ShieldState,
    techno_ratio: f64,
    context: &ShieldObjectContext,
) {
    if !rules.phobos() {
        return;
    }
    // A destroyed anim (finished, owner gone) leaves a stale id behind.
    let live = state
        .idle_anim
        .filter(|anim| world.substrate.anims.get(*anim).is_some());
    if live.is_none() {
        state.idle_anim = None;
        state.idle_anim_name = None;
    }

    let yellow = ty.condition_yellow(rules.shield_globals().condition_yellow());
    let red = ty.condition_red(rules.shield_globals().condition_red());
    let shield_ratio = state.health_ratio(ty);
    // `UpdateIdleAnim`'s `isDamaged` is the techno's health against the
    // general `ConditionYellow`, not this shield type's own threshold.
    let damaged = techno_ratio <= rules.general.condition_yellow;
    let desired = damaged
        .then(|| ty.idle_anim_damaged(shield_ratio, yellow, red))
        .flatten()
        .or_else(|| ty.idle_anim(shield_ratio, yellow, red));

    if state.hp <= 0 {
        kill_idle_anim(world, state);
        return;
    }

    if state.idle_anim_name.as_deref() != desired {
        kill_idle_anim(world, state);
    }
    if state.idle_anim.is_none() {
        let Some(name) = desired else {
            return;
        };
        if !state.online {
            return;
        }
        let type_name = world.interner.intern(name);
        let Some(anim) = world.spawn_named_owned_anim(
            rules,
            type_name,
            context.location,
            context.owner_house,
            Some(id),
        ) else {
            return;
        };
        if let Some(anim) = world.substrate.anims.get_mut(anim) {
            // Phobos `CreateAnim`: `RemainingIterations = 0xFF`.
            anim.hold_loops();
        }
        state.idle_anim = Some(anim);
        state.idle_anim_name = Some(name.to_owned());
    }

    let Some(anim_id) = state.idle_anim else {
        return;
    };

    if state.temporal {
        // The temporal visit never reaches this normal-AI owner; keep the
        // guard so a future caller cannot create an anim under a freeze.
        apply_temporal_idle_action(world, ty, state);
        return;
    }

    let offline_action = (!state.online).then(|| ty.idle_anim_offline_action());
    if offline_action.is_some_and(|action| action.hides()) {
        kill_idle_anim(world, state);
        return;
    }

    let Some(anim) = world.substrate.anims.get_mut(anim_id) else {
        state.idle_anim = None;
        state.idle_anim_name = None;
        return;
    };

    if let Some(action) = offline_action {
        if action.temporal() {
            anim.pause_attach_effect_anim_for_temporal();
        }
        if action.paused() {
            anim.pause();
        }
    } else {
        // Restored power clears both offline/temporal anim states.
        anim.clear_attach_effect_anim_temporal();
        anim.resume();
    }
}

/// `ShieldClass::SelfHealing` (`ShieldClass.cpp:766..834`): the warhead
/// modifier's rate and amount govern while `Timers.SelfHealing_WHModifier`
/// runs, and its expiry rescales the timer toward the type's rate.
fn self_healing(
    state: &mut ShieldState,
    ty: &ShieldType,
    frame: i32,
    context: &ShieldObjectContext,
    emissions: &mut ShieldEmissions,
) {
    if state.hp <= 0 {
        return;
    }
    if state.timers.self_healing_combat_restart.in_progress(frame) {
        return;
    }
    // Capture the modifier before the expiry block stops its timer: the
    // values still govern this visit.
    let has_modifier = state.timers.self_healing_wh_modifier.in_progress(frame);
    let modifier = state.self_healing_modifier.clone();
    let modifier_rate = modifier.as_ref().map(|modifier| modifier.rate);
    let rate = if has_modifier {
        modifier_rate.unwrap_or_else(|| ty.self_healing_rate())
    } else {
        ty.self_healing_rate()
    };
    if state.timers.self_healing_combat_restart.completed(frame) {
        state.timers.self_healing.start(frame, rate);
        state.timers.self_healing_combat_restart.stop();
    }

    if state.timers.self_healing_wh_modifier.completed(frame) {
        state.timers.self_healing_wh_modifier.stop();
        if state.timers.self_healing.has_started() {
            if ty.self_healing() != 0.0 {
                // `timer->TimeLeft = GetTimeLeft() * (Rate_Warhead > 0 ?
                // type/warhead : 0)` (`ShieldClass.cpp:788..796`).
                let ratio = match modifier_rate {
                    Some(rate) if rate > 0 => f64::from(ty.self_healing_rate()) / f64::from(rate),
                    _ => 0.0,
                };
                let remaining = f64::from(state.timers.self_healing.timer.remaining(frame)) * ratio;
                state.timers.self_healing.set_time_left(remaining as i32);
            } else {
                state.timers.self_healing.stop();
                return;
            }
        }
    }

    let amount = percentage_amount(
        match modifier.as_ref() {
            Some(modifier) if has_modifier => modifier.amount,
            _ => ty.self_healing(),
        },
        ty.strength(),
    );
    if amount != 0 {
        if !state.timers.self_healing.has_started() && (state.hp < ty.strength() || amount < 0) {
            state.timers.self_healing.start(frame, rate);
        }
        if state.timers.self_healing.completed(frame) {
            state.hp = state.hp.wrapping_add(amount);
            if state.hp > ty.strength() {
                state.hp = ty.strength();
                state.timers.self_healing.stop();
            } else if state.hp <= 0 {
                // `BreakShield(nothing)` (`ShieldClass.cpp:824..827`): the
                // type's break animation and weapon.
                emissions.anims.push(PendingShieldAnim {
                    names: ty.break_anim().to_vec(),
                    coord: context.location,
                    owner_house: context.owner_house,
                    owner_object: context.owner_object,
                });
                if let Some(weapon) = ty.break_weapon() {
                    emissions.shots.push(BreakShot {
                        weapon_name: weapon.to_owned(),
                        target_id: context.owner_object,
                        impact: context.coords,
                    });
                }
                break_shield_state(state, ty, frame);
            } else {
                state.timers.self_healing.start(frame, rate);
            }
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "shield_tests.rs"]
mod tests;

/// `ShieldClass::RespawnShield` (`ShieldClass.cpp:862..928`): the warhead
/// modifier's rate and amount govern while `Timers.Respawn_WHModifier` runs,
/// and its expiry rescales the timer toward the type's rate.
fn respawn(
    state: &mut ShieldState,
    ty: &ShieldType,
    frame: i32,
    context: &ShieldObjectContext,
    emissions: &mut ShieldEmissions,
) {
    if state.hp > 0 {
        return;
    }
    if state.timers.respawn_combat_restart.in_progress(frame) {
        return;
    }
    let has_modifier = state.timers.respawn_wh_modifier.in_progress(frame);
    let modifier = state.respawn_modifier.clone();
    let modifier_rate = modifier.as_ref().map(|modifier| modifier.rate);
    let rate = if has_modifier {
        modifier_rate.unwrap_or_else(|| ty.respawn_rate())
    } else {
        ty.respawn_rate()
    };
    if state.timers.respawn_combat_restart.completed(frame) {
        state.timers.respawn.start(frame, rate);
        state.timers.respawn_combat_restart.stop();
    }

    if state.timers.respawn_wh_modifier.completed(frame) {
        state.timers.respawn_wh_modifier.stop();
        if state.timers.respawn.has_started() {
            if ty.respawn() != 0.0 {
                // `timer->TimeLeft = GetTimeLeft() * (Rate_Warhead > 0 ?
                // type/warhead : 0)` (`ShieldClass.cpp:886..903`).
                let ratio = match modifier_rate {
                    Some(rate) if rate > 0 => f64::from(ty.respawn_rate()) / f64::from(rate),
                    _ => 0.0,
                };
                let remaining = f64::from(state.timers.respawn.timer.remaining(frame)) * ratio;
                state.timers.respawn.set_time_left(remaining as i32);
            } else {
                state.timers.respawn.stop();
                return;
            }
        }
    }

    let amount = percentage_amount(
        match modifier.as_ref() {
            Some(modifier) if has_modifier => modifier.amount,
            _ => ty.respawn(),
        },
        ty.strength(),
    );
    if amount > 0 {
        if !state.timers.respawn.has_started() {
            state.timers.respawn.start(frame, rate);
        }
        if state.timers.respawn.completed(frame) {
            state.timers.respawn.stop();
            state.hp = amount;
            // `CreateRandomAnim(pAnimList, pTechno->Location, pTechno,
            // pTechno->Owner, true, true)` and `FireWeaponAtSelf`
            // (`ShieldClass.cpp:916..925`).
            emissions.anims.push(PendingShieldAnim {
                names: match modifier.as_ref() {
                    Some(modifier) if has_modifier => modifier.anim.clone(),
                    _ => ty.respawn_anim().to_vec(),
                },
                coord: context.location,
                owner_house: context.owner_house,
                owner_object: context.owner_object,
            });
            if let Some(weapon) = match modifier.as_ref() {
                Some(modifier) if has_modifier => modifier.weapon.clone(),
                _ => ty.respawn_weapon().map(str::to_owned),
            } {
                emissions.shots.push(BreakShot {
                    weapon_name: weapon,
                    target_id: context.owner_object,
                    impact: context.coords,
                });
            }
        }
    }
}

/// `WarheadTypeExt::ApplyShieldModifiers` (`src/Ext/WarheadType/Detonate.cpp:368..465`),
/// called once per target from `WarheadTypeExt::Detonate` (`:240`) — in VERA
/// from `sim::combat::crit::detonate`'s per-target pass, before the damage.
/// Remove (`Shield.RemoveTypes`/`Shield.RemoveAll`, capturing the health
/// ratio), attach (`Shield.AttachTypes` with the `ReplaceOnly` index rules,
/// `Strength > 0`, the `ReplaceNonRespawning` + `MinimumReplaceDelay` gate),
/// inherit (`Shield.InheritStateOnReplace` copies `strength * ratio` and
/// restarts the recovery timers), then the eligible-type Break, SetRespawn
/// and SetSelfHealing arms. Spawns the break animation inline; returns the
/// `FireWeaponAtSelf` break shots for the caller to commit through its
/// receiver run.
pub(crate) fn apply_shield_modifiers(
    world: &mut ShieldWorld<'_>,
    rules: &RuleSet,
    warhead: &crate::rules::warhead_type::WarheadType,
    target_id: u64,
) -> Vec<BreakShot> {
    let shield = &warhead.shield;
    if !shield.has_per_target_modifier() {
        return Vec::new();
    }
    let frame = world.session.binary_frame() as i32;
    let mut state = world
        .substrate
        .entities
        .get(target_id)
        .and_then(|target| target.seldom.shield.clone());
    let mut shots = Vec::new();

    // Remove shield (`Detonate.cpp:375..388`): `IndexOf` over the parsed
    // `Shield.RemoveTypes`, or `Shield.RemoveAll`, captures the health ratio
    // and destroys the shield.
    let mut removed_index: i32 = -1;
    let mut ratio = 1.0;
    let mut existing = state.clone();
    if let Some(current) = existing.as_mut() {
        let name = current.type_name().to_owned();
        let parsed_position = parsed_shield_type_names(rules, &shield.remove_types)
            .position(|token| token.eq_ignore_ascii_case(&name));
        if let Some(index) = parsed_position {
            removed_index = index as i32;
        }
        if parsed_position.is_some() || shield.remove_all {
            if let Some(ty) = rules.shield_type(&name) {
                ratio = current.health_ratio(ty);
            }
            kill_idle_anim(world, current);
            state = None;
        }
    }

    // Attach shield (`Detonate.cpp:390..430`): the parsed `Shield.AttachTypes`
    // with the `ReplaceOnly` index rules; the gate needs the new type's
    // `Strength > 0` and, over a live shield, a broken non-respawning one
    // that has been down for `Shield.MinimumReplaceDelay` frames.
    if !shield.attach_types.is_empty() {
        let attach_list: Vec<&str> =
            parsed_shield_type_names(rules, &shield.attach_types).collect();
        let chosen = if shield.replace_only {
            if removed_index >= 0 {
                attach_list
                    .get((removed_index.max(0) as usize).min(attach_list.len().saturating_sub(1)))
                    .copied()
            } else if shield.remove_all {
                attach_list.first().copied()
            } else {
                None
            }
        } else {
            attach_list.first().copied()
        };
        if let Some(name) = chosen
            && let Some(new_ty) = rules.shield_type(name)
            && new_ty.strength() > 0
        {
            let replaceable = match state.as_ref() {
                None => true,
                Some(existing) => {
                    // `pShield->IsBrokenAndNonRespawning() &&
                    // GetFramesSinceLastBroken() >= MinimumReplaceDelay`
                    // (`Detonate.cpp:410..413`). A type the catalog lost has
                    // no native analog: treat it as respawning so the
                    // replace is refused.
                    let existing_broken = rules
                        .shield_type(existing.type_name())
                        .is_some_and(|ty| existing.broken_non_respawning(ty, frame))
                        && existing.frames_since_last_broken(frame) >= shield.minimum_replace_delay;
                    shield.replace_non_respawning && existing_broken
                }
            };
            if replaceable {
                // `pTargetExt->CurrentShieldType = shieldType; pShield =
                // make_unique<ShieldClass>(pTarget, true); pShield->UpdateTint()`.
                let mut new_state = ShieldState::new_attached(
                    name.to_owned(),
                    new_ty.initial_strength(),
                    new_ty.strength(),
                );
                if shield.replace_only && shield.inherit_state_on_replace {
                    new_state.set_hp(new_ty, (f64::from(new_ty.strength()) * ratio) as i32);
                    // Value doesn't matter here, it's just for restarting timer
                    // (`Detonate.cpp:421..427`).
                    new_state.set_respawn(
                        rules,
                        new_ty,
                        frame,
                        0,
                        new_ty.respawn(),
                        new_ty.respawn_rate(),
                        new_ty.respawn_restart_in_combat(),
                        -1,
                        true,
                        new_ty.respawn_anim().to_vec(),
                        new_ty.respawn_weapon().map(str::to_owned),
                    );
                    new_state.set_self_healing(
                        new_ty,
                        frame,
                        0,
                        new_ty.self_healing(),
                        new_ty.self_healing_rate(),
                        new_ty.self_healing_restart_in_combat(),
                        -1,
                        true,
                    );
                }
                if let Some(current) = state.as_mut() {
                    kill_idle_anim(world, current);
                }
                state = Some(Box::new(new_state));
            }
        }
    }

    // Apply other modifiers (`Detonate.cpp:432..463`): the surviving or newly
    // attached shield, gated by the per-arm parsed type lists.
    let current_name = state.as_ref().map(|current| current.type_name().to_owned());
    let ty = current_name
        .as_deref()
        .and_then(|name| rules.shield_type(name));
    if let (Some(ty), Some(current_name)) = (ty, current_name.as_deref()) {
        // Break (`Detonate.cpp:442..443` -> `ShieldClass.cpp:836..860`).
        if shield.break_shield
            && state.as_ref().is_some_and(|current| current.is_active())
            && shield_type_eligible(
                rules,
                override_or_fallback(shield.break_types.as_ref(), &shield.affect_types),
                current_name,
            )
        {
            let location = world
                .substrate
                .entities
                .get_with_status(target_id)
                .map(|(target, target_status)| {
                    let location = crate::sim::movement::ground_pose::object_location(
                        target,
                        target_status.on_bridge(),
                        world.resolved_terrain.as_ref(),
                    );
                    crate::sim::anim_class::AnimWorldCoord {
                        x: location.x,
                        y: location.y,
                        z: location.z,
                    }
                })
                .expect("the state came from this entity");
            let owner_house = world
                .substrate
                .entities
                .get(target_id)
                .map(|target| target.owner())
                .expect("the state came from this entity");
            world.spawn_random_owned_anim(
                rules,
                &break_anim_names(rules, shield, ty),
                location,
                owner_house,
                Some(target_id),
            );
            if let Some(weapon) = break_weapon_name(rules, shield, ty) {
                let impact = world
                    .substrate
                    .entities
                    .get_with_status(target_id)
                    .map(|(target, target_status)| {
                        let coords = crate::sim::movement::ground_pose::object_get_coords(
                            target,
                            target_status.on_bridge(),
                            world.resolved_terrain.as_ref(),
                        );
                        [coords.x, coords.y, coords.z]
                    })
                    .expect("the state came from this entity");
                shots.push(BreakShot {
                    weapon_name: weapon,
                    target_id,
                    impact,
                });
            }
            if let Some(current) = state.as_mut() {
                break_shield_state(current, ty, frame);
                if current.hp <= 0 {
                    kill_idle_anim(world, current);
                }
            }
        }

        // Respawn (`Detonate.cpp:445..453`).
        if (shield.respawn_duration > 0 || shield.respawn_restart_timer)
            && shield_type_eligible(
                rules,
                override_or_fallback(shield.respawn_types.as_ref(), &shield.affect_types),
                current_name,
            )
        {
            let amount = shield.respawn_amount.unwrap_or(ty.respawn());
            let restart_in_combat = shield
                .respawn_restart_in_combat
                .unwrap_or_else(|| ty.respawn_restart_in_combat());
            let anim: Vec<String> = shield
                .respawn_anim
                .iter()
                .filter(|name| rules.has_anim_type(name))
                .cloned()
                .collect();
            if let Some(current) = state.as_mut() {
                current.set_respawn(
                    rules,
                    ty,
                    frame,
                    shield.respawn_duration,
                    amount,
                    shield.respawn_rate,
                    restart_in_combat,
                    shield.respawn_restart_in_combat_delay,
                    shield.respawn_restart_timer,
                    anim,
                    shield.respawn_weapon.clone(),
                );
            }
        }

        // Self-healing (`Detonate.cpp:455..462`).
        if (shield.self_healing_duration > 0 || shield.self_healing_restart_timer)
            && shield_type_eligible(
                rules,
                override_or_fallback(shield.self_healing_types.as_ref(), &shield.affect_types),
                current_name,
            )
        {
            let amount = shield.self_healing_amount.unwrap_or(ty.self_healing());
            let restart_in_combat = shield
                .self_healing_restart_in_combat
                .unwrap_or_else(|| ty.self_healing_restart_in_combat());
            if let Some(current) = state.as_mut() {
                current.set_self_healing(
                    ty,
                    frame,
                    shield.self_healing_duration,
                    amount,
                    shield.self_healing_rate,
                    restart_in_combat,
                    shield.self_healing_restart_in_combat_delay,
                    shield.self_healing_restart_timer,
                );
            }
        }
    }

    if let Some(target) = world.substrate.entities.get_mut(target_id) {
        target.seldom.shield = state;
    }
    shots
}

/// `WeaponTypeExt::DetonateAt(weapon, target, owner, damage, firingHouse)`:
/// a bullet of the weapon detonating on `target_id` at `impact`. `owner`
/// is the bullet's owning techno, which can be missing for a kill without
/// a source. `damage` replaces the weapon's `Damage=` for callers that
/// override it.
fn weapon_detonation_at(
    interner: &mut StringInterner,
    weapon: &crate::rules::weapon_type::WeaponType,
    target_id: u64,
    owner_id: u64,
    firing_house: Option<crate::sim::intern::InternedId>,
    impact: [i32; 3],
    damage: i32,
) -> Option<crate::sim::projectile::ProjectileDetonation> {
    let warhead = weapon
        .warhead
        .as_deref()
        .map(|name| interner.intern(name))?;
    let projectile = weapon
        .projectile
        .as_deref()
        .map(|name| interner.intern(name));
    let weapon_ref = interner.intern(&weapon.id);
    Some(crate::sim::projectile::ProjectileDetonation {
        projectile_id: target_id,
        source_id: owner_id,
        target: crate::sim::projectile::ProjectileTarget::Entity(target_id),
        impact: crate::sim::projectile::ProjectileCoord::new(impact[0], impact[1], impact[2]),
        payload: crate::sim::projectile::ProjectilePayload::new(
            damage,
            warhead,
            projectile,
            weapon.bright,
        )
        .with_installed_weapon(Some(weapon_ref))
        .with_source_house(firing_house),
        reason: crate::sim::projectile::ProjectileDetonationReason::AttachEffectShot,
    })
}

/// Resolve each queued `FireWeaponAtSelf` shot into its
/// `WeaponTypeExt::DetonateAt` detonation (`src/Ext/WeaponType/Body.cpp`
/// DetonateAt target overload): the weapon's own `Damage=` on the shield
/// owner, `pFiringHouse = nullptr`. The committing caller runs these
/// through its receiver run (or a fresh one, for the AI visits).
pub(crate) fn shield_break_detonations(
    interner: &mut StringInterner,
    shots: Vec<BreakShot>,
    rules: &RuleSet,
) -> Vec<crate::sim::projectile::ProjectileDetonation> {
    let mut detonations = Vec::with_capacity(shots.len());
    for shot in shots {
        if let Some(weapon) = rules.weapon(&shot.weapon_name)
            && let Some(detonation) = weapon_detonation_at(
                interner,
                weapon,
                shot.target_id,
                shot.target_id,
                None,
                shot.impact,
                weapon.damage,
            )
        {
            detonations.push(detonation);
        }
    }
    detonations
}
