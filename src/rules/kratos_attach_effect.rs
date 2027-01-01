//! Kratos `AttachEffectTypes`: the Kratos AE definitions, attachment filters and
//! the per-section attach keys (`AttachEffectTypes=`, `GetEffectTypes=`,
//! `AEMode=`, `FeedbackN.*`).
//!
//! Native identity: Kratos `AttachEffectData`
//! (`src/Ext/EffectType/AttachEffectData.h`), `AttachEffectTypeData`
//! (`src/Ext/EffectType/AttachEffectTypeData.h`), `EffectData`/`FilterData`
//! (`src/Ext/EffectType/Effect/EffectData.h`, `src/Ext/ObjectType/FilterData.h`)
//! and the per-effect `*Data.h` readers. Kratos has no list registry: any
//! Rules section whose `Duration` is non-zero and whose keys carry AE data is
//! an AE type and is read by name when a key or another AE names it.
//!
//! Every read goes through `kratos_read`, so an AE section turns the Kratos
//! run-time switch on just as the other Kratos readers do. Retail data names
//! none of these keys.

use std::collections::BTreeMap;

use crate::rules::ares_switch::kratos_reads;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ini_value::parse_ares_int;

const LIST_CAP: usize = 0x800;
const NAME_CAP: usize = 0x100;
/// Kratos `AttachEffectGroupData` reads the indexed groups up to the session's
/// `AeGroupLimit`; a map that writes higher groups still expects them read.
const MAX_AE_GROUPS: i32 = 32;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum KratosCumulativeMode {
    #[default]
    No = 0,
    Yes = 1,
    Attacker = 2,
    House = 3,
}

impl KratosCumulativeMode {
    fn parse(raw: &str) -> Option<Self> {
        let first = raw.trim().chars().next()?.to_ascii_uppercase();
        Some(match first {
            '1' | 'T' | 'Y' => Self::Yes,
            '0' | 'F' | 'N' => Self::No,
            'A' => Self::Attacker,
            'H' => Self::House,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum KratosAffectWho {
    #[default]
    Master = 0,
    Stand = 1,
    All = 2,
}

impl KratosAffectWho {
    fn parse(raw: &str) -> Option<Self> {
        let first = raw.trim().chars().next()?.to_ascii_uppercase();
        Some(match first {
            'M' => Self::Master,
            'S' => Self::Stand,
            _ => Self::All,
        })
    }
}

/// `FilterData` (`FilterData.h:71..179`): which targets and houses each
/// effect module may act on.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeFilter {
    pub affect_types: Vec<String>,
    pub not_affect_types: Vec<String>,
    pub affect_techno: bool,
    pub affect_building: bool,
    pub affect_infantry: bool,
    pub affect_unit: bool,
    pub affect_aircraft: bool,
    pub affect_bullet: bool,
    pub affect_missile: bool,
    pub affect_torpedo: bool,
    pub affect_cannon: bool,
    pub affect_bomb: bool,
    pub only_affect_my_bullet: bool,
    pub only_affect_bullet_shooter: bool,
    pub only_affect_spawn_owner: bool,
    pub affect_stand: bool,
    pub affect_self: bool,
    pub affect_in_air: bool,
    pub not_affect_marks: Vec<String>,
    pub only_affect_marks: Vec<String>,
    pub affects_owner: bool,
    pub affects_allies: bool,
    pub affects_enemies: bool,
    pub affects_civilian: bool,
    pub aux_buildings: Vec<String>,
    pub neg_buildings: Vec<String>,
}

impl KratosAeFilter {
    /// Constructor defaults: every category on, all houses on, in air on.
    fn new() -> Self {
        Self {
            affect_techno: true,
            affect_building: true,
            affect_infantry: true,
            affect_unit: true,
            affect_aircraft: true,
            affect_bullet: true,
            affect_missile: true,
            affect_torpedo: true,
            affect_cannon: true,
            affect_bomb: true,
            affect_in_air: true,
            affects_owner: true,
            affects_allies: true,
            affects_enemies: true,
            affects_civilian: true,
            ..Self::default()
        }
    }

    fn canon(self) -> Self {
        let mut value = self;
        if !value.affect_building
            && !value.affect_infantry
            && !value.affect_unit
            && !value.affect_aircraft
        {
            value.affect_techno = false;
        }
        if !value.affect_missile && !value.affect_cannon && !value.affect_bomb {
            value.affect_bullet = false;
        }
        value
    }

    /// `FilterData::CanAffectType(TechnoClass*)`.
    pub fn allows_techno_type(&self, id: &str, category: KratosAeCategory) -> bool {
        if !self.affect_techno {
            return false;
        }
        let category_ok = match category {
            KratosAeCategory::Building => self.affect_building,
            KratosAeCategory::Infantry => self.affect_infantry,
            KratosAeCategory::Unit => self.affect_unit,
            KratosAeCategory::Aircraft => self.affect_aircraft,
        };
        if !category_ok {
            return false;
        }
        if self
            .not_affect_types
            .iter()
            .any(|name| name.eq_ignore_ascii_case(id))
        {
            return false;
        }
        self.affect_types.is_empty()
            || self
                .affect_types
                .iter()
                .any(|name| name.eq_ignore_ascii_case(id))
    }

    pub fn allows_house(
        &self,
        source_house: Option<u32>,
        target_house: Option<u32>,
        same_house: bool,
        allied: bool,
        civilian: bool,
    ) -> bool {
        if source_house.is_none() || target_house.is_none() {
            return true;
        }
        if same_house {
            return self.affects_owner;
        }
        if civilian {
            return self.affects_civilian;
        }
        if allied {
            self.affects_allies
        } else {
            self.affects_enemies
        }
    }

    pub fn allows_marks(&self, marks: &[String]) -> bool {
        let has_white = !self.only_affect_marks.is_empty();
        let has_black = !self.not_affect_marks.is_empty();
        let contains_any = |list: &[String]| {
            list.iter()
                .any(|wanted| marks.iter().any(|mark| mark.eq_ignore_ascii_case(wanted)))
        };
        (!has_white || contains_any(&self.only_affect_marks))
            && (!has_black || marks.is_empty() || !contains_any(&self.not_affect_marks))
    }
}

/// `AbstractType` of the target, for `FilterData::CanAffectType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KratosAeCategory {
    Building,
    Infantry,
    Unit,
    Aircraft,
}

/// `EffectData` (`EffectData.h:46..88`): activation gates shared by every
/// module of an AE type.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeActivation {
    pub enabled: bool,
    pub powered: bool,
    pub active_when_health_percent: f64,
    pub deactive_when_health_percent: f64,
    pub triggered_times: i32,
    pub affect_who: KratosAffectWho,
    pub deactive_when_civilian: bool,
    pub filter: KratosAeFilter,
}

impl Default for KratosAeActivation {
    fn default() -> Self {
        Self {
            enabled: false,
            powered: false,
            active_when_health_percent: 1.0,
            deactive_when_health_percent: 0.0,
            triggered_times: -1,
            affect_who: KratosAffectWho::Master,
            deactive_when_civilian: false,
            filter: KratosAeFilter::new(),
        }
    }
}

impl KratosAeActivation {
    fn read(section: &IniSection, title: &str, current: &Self) -> Self {
        let filter = read_filter(section, title, &current.filter);
        let mut active = current.active_when_health_percent;
        let mut deactive = current.deactive_when_health_percent;
        // The misspelled keys stay as accepted aliases, then the correct
        // spelling wins as in `EffectData::Read`.
        active = section.read_double(&format!("{title}ActiveWhenHealthPrecent"), active);
        deactive = section.read_double(&format!("{title}DeactiveWhenHealthPrecent"), deactive);
        active = section.read_double(&format!("{title}ActiveWhenHealthPercent"), active);
        deactive = section.read_double(&format!("{title}DeactiveWhenHealthPercent"), deactive);
        Self {
            enabled: section.read_bool(&format!("{title}Enable"), current.enabled),
            powered: section.read_bool(&format!("{title}Powered"), current.powered),
            active_when_health_percent: active,
            deactive_when_health_percent: deactive,
            triggered_times: section
                .read_int(&format!("{title}TriggeredTimes"), current.triggered_times),
            affect_who: section.read_string_with(
                &format!("{title}AffectWho"),
                NAME_CAP,
                current.affect_who,
                |prior, raw| KratosAffectWho::parse(raw).unwrap_or(prior),
            ),
            deactive_when_civilian: section.read_bool(
                &format!("{title}DeactiveWhenCivilian"),
                current.deactive_when_civilian,
            ),
            filter,
        }
    }
}

fn read_filter(section: &IniSection, title: &str, current: &KratosAeFilter) -> KratosAeFilter {
    let mut value = current.clone();
    if let Some(tokens) = section.read_list(&format!("{title}AffectTypes"), LIST_CAP) {
        value.affect_types = tokens.into_iter().map(str::to_owned).collect();
    }
    if let Some(tokens) = section.read_list(&format!("{title}NotAffectTypes"), LIST_CAP) {
        value.not_affect_types = tokens.into_iter().map(str::to_owned).collect();
    }
    value.affect_techno = section.read_bool(&format!("{title}AffectTechno"), value.affect_techno);
    value.affect_building =
        section.read_bool(&format!("{title}AffectBuilding"), value.affect_building);
    value.affect_infantry =
        section.read_bool(&format!("{title}AffectInfantry"), value.affect_infantry);
    value.affect_unit = section.read_bool(&format!("{title}AffectUnit"), value.affect_unit);
    value.affect_aircraft =
        section.read_bool(&format!("{title}AffectAircraft"), value.affect_aircraft);
    value.affect_bullet = section.read_bool(&format!("{title}AffectBullet"), value.affect_bullet);
    value.affect_missile =
        section.read_bool(&format!("{title}AffectMissile"), value.affect_missile);
    value.affect_torpedo =
        section.read_bool(&format!("{title}AffectTorpedo"), value.affect_torpedo);
    value.affect_cannon = section.read_bool(&format!("{title}AffectCannon"), value.affect_cannon);
    value.affect_bomb = section.read_bool(&format!("{title}AffectBomb"), value.affect_bomb);
    value.only_affect_my_bullet = section.read_bool(
        &format!("{title}OnlyAffectMyBullet"),
        value.only_affect_my_bullet,
    );
    value.only_affect_bullet_shooter = section.read_bool(
        &format!("{title}OnlyAffectBulletShooter"),
        value.only_affect_bullet_shooter,
    );
    value.only_affect_spawn_owner = section.read_bool(
        &format!("{title}OnlyAffectSpawnOwner"),
        value.only_affect_spawn_owner,
    );
    value.affect_stand = section.read_bool(&format!("{title}AffectStand"), value.affect_stand);
    value.affect_self = section.read_bool(&format!("{title}AffectSelf"), value.affect_self);
    value.affect_in_air = section.read_bool(&format!("{title}AffectInAir"), value.affect_in_air);
    if let Some(tokens) = section.read_list(&format!("{title}NotAffectMarks"), LIST_CAP) {
        value.not_affect_marks = tokens.into_iter().map(str::to_owned).collect();
    }
    if let Some(tokens) = section.read_list(&format!("{title}OnlyAffectMarks"), LIST_CAP) {
        value.only_affect_marks = tokens.into_iter().map(str::to_owned).collect();
    }
    // `AffectsAllies=` seeds both allies and owner; an explicit `AffectsOwner=`
    // then wins.
    if let Some(allies) = section.read_bool_value(&format!("{title}AffectsAllies")) {
        value.affects_allies = allies;
        value.affects_owner = allies;
    }
    value.affects_owner = section.read_bool(&format!("{title}AffectsOwner"), value.affects_owner);
    value.affects_enemies =
        section.read_bool(&format!("{title}AffectsEnemies"), value.affects_enemies);
    value.affects_civilian =
        section.read_bool(&format!("{title}AffectsCivilian"), value.affects_civilian);
    if let Some(tokens) = section.read_list(&format!("{title}AuxBuildings"), LIST_CAP) {
        value.aux_buildings = tokens.into_iter().map(str::to_owned).collect();
    }
    if let Some(tokens) = section.read_list(&format!("{title}NegBuildings"), LIST_CAP) {
        value.neg_buildings = tokens.into_iter().map(str::to_owned).collect();
    }
    value.canon()
}

/// `OffsetData` (`OffsetData.h:7..42`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeOffset {
    pub offset: [i32; 3],
    pub stack_offset: [i32; 3],
    pub stack_group: String,
    pub stack_group_offset: [i32; 3],
    pub is_on_turret: bool,
    pub is_on_world: bool,
    pub direction: i32,
}

impl KratosAeOffset {
    fn read(&self, section: &IniSection, title: &str) -> Self {
        Self {
            offset: section.read_coord3(&format!("{title}Offset"), self.offset),
            stack_offset: section.read_coord3(&format!("{title}StackOffset"), self.stack_offset),
            stack_group: section.read_string(
                &format!("{title}StackGroup"),
                &self.stack_group,
                NAME_CAP,
            ),
            stack_group_offset: section
                .read_coord3(&format!("{title}StackGroupOffset"), self.stack_group_offset),
            is_on_turret: section.read_bool(&format!("{title}IsOnTurret"), self.is_on_turret),
            is_on_world: section.read_bool(&format!("{title}IsOnWorld"), self.is_on_world),
            direction: section.read_string_with(
                &format!("{title}Direction"),
                NAME_CAP,
                self.direction,
                |prior, raw| read_dir16(raw).unwrap_or(prior),
            ),
        }
    }
}

fn read_dir16(raw: &str) -> Option<i32> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(value) = parse_ares_int(raw) {
        return Some(if value > 15 { value % 16 } else { value });
    }
    Some(match raw.to_ascii_uppercase().as_str() {
        "N" | "NORTH" => 0,
        "NE" | "NORTHEAST" => 2,
        "E" | "EAST" => 4,
        "SE" | "SOUTHEAST" => 6,
        "S" | "SOUTH" => 8,
        "SW" | "SOUTHWEST" => 10,
        "W" | "WEST" => 12,
        "NW" | "NORTHWEST" => 14,
        _ => return None,
    })
}

/// `AnimationEntity` (`AnimationData.h:13..65`): one animation slot.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeAnimationSlot {
    pub enabled: bool,
    pub type_name: String,
    pub offset: KratosAeOffset,
    pub remove_in_cloak: bool,
    pub translucent_in_cloak: bool,
    /// `Relation` (`RelationData.h`): bitmask `OWNER=1`, `ALLIES=2`,
    /// `ENEMIES=4`; `7`/`0` (NONE) means every viewer sees the anim.
    pub visibility: u8,
}

impl Default for KratosAeAnimationSlot {
    fn default() -> Self {
        Self {
            enabled: false,
            type_name: String::new(),
            offset: KratosAeOffset::default(),
            // Upstream `AnimEntity::RemoveInCloak` defaults true.
            remove_in_cloak: true,
            translucent_in_cloak: false,
            visibility: 7,
        }
    }
}

impl KratosAeAnimationSlot {
    fn read(
        &self,
        section: &IniSection,
        title: &str,
        fallback_type: &str,
    ) -> KratosAeAnimationSlot {
        let type_name = section.read_string(&format!("{title}Type"), fallback_type, NAME_CAP);
        if type_name.is_empty() || type_name.eq_ignore_ascii_case("none") {
            return self.clone();
        }
        Self {
            enabled: true,
            offset: self.offset.read(section, title),
            type_name,
            remove_in_cloak: section
                .read_bool(&format!("{title}RemoveInCloak"), self.remove_in_cloak),
            translucent_in_cloak: section.read_bool(
                &format!("{title}TranslucentInCloak"),
                self.translucent_in_cloak,
            ),
            visibility: section.read_string_with(
                &format!("{title}Visibility"),
                NAME_CAP,
                self.visibility,
                |prior, raw| read_relation(raw).unwrap_or(prior),
            ),
        }
    }
}

fn read_relation(raw: &str) -> Option<u8> {
    Some(match raw.trim().to_ascii_uppercase().as_str() {
        "NONE" | "N" | "ALL" | "A" | "0" => 7,
        "OWNER" | "O" | "1" => 1,
        "ALLIES" | "ALLY" => 2,
        "TEAM" | "T" | "3" => 3,
        "ENEMIES" | "ENEMY" | "E" | "2" => 4,
        _ => return None,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeAnimation {
    pub idle: KratosAeAnimationSlot,
    pub active: KratosAeAnimationSlot,
    pub hit: KratosAeAnimationSlot,
    pub done: KratosAeAnimationSlot,
}

impl KratosAeAnimation {
    pub fn enabled(&self) -> bool {
        self.idle.enabled || self.active.enabled || self.hit.enabled || self.done.enabled
    }

    fn read(&self, section: &IniSection) -> Self {
        let mut idle_type = section.read_string("Animation", "", NAME_CAP);
        let mut idle = self.idle.clone();
        idle = idle.read(section, "Anim.", &idle_type);
        idle_type = if idle.enabled {
            idle.type_name.clone()
        } else {
            idle_type
        };
        let idle = idle.read(section, "Anim.Idle.", &idle_type);

        let mut active_type = section.read_string("ActiveAnim", "", NAME_CAP);
        let active = self
            .active
            .clone()
            .read(section, "Anim.Active.", &active_type);
        active_type.clear();

        let mut hit_type = section.read_string("HitAnim", "", NAME_CAP);
        let hit = self.hit.clone().read(section, "Anim.Hit.", &hit_type);
        hit_type.clear();

        let done_type = section.read_string("DoneAnim", "", NAME_CAP);
        let done = self.done.clone().read(section, "Anim.Done.", &done_type);
        Self {
            idle: if idle.enabled {
                idle
            } else {
                self.idle.clone()
            },
            active: if active.enabled {
                active
            } else {
                self.active.clone()
            },
            hit: if hit.enabled { hit } else { self.hit.clone() },
            done: if done.enabled {
                done
            } else {
                self.done.clone()
            },
        }
    }
}

/// `CrateBuffData` (`CrateBuffData.h:11..74`), read under `Status.`
/// (`AttachEffectData` invokes its `Read(reader)` override).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeStatus {
    pub activation: KratosAeActivation,
    pub firepower_multiplier: f64,
    pub armor_multiplier: f64,
    pub speed_multiplier: f64,
    pub rof_multiplier: f64,
    pub cloakable: bool,
    pub force_decloak: bool,
    pub range_multiplier: f64,
    pub range_cell: f64,
}

impl Default for KratosAeStatus {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation {
                affect_who: KratosAffectWho::All,
                ..KratosAeActivation::default()
            },
            firepower_multiplier: 1.0,
            armor_multiplier: 1.0,
            speed_multiplier: 1.0,
            rof_multiplier: 1.0,
            cloakable: false,
            force_decloak: false,
            range_multiplier: 1.0,
            range_cell: 0.0,
        }
    }
}

impl KratosAeStatus {
    fn read(&self, section: &IniSection) -> Self {
        let activation = KratosAeActivation::read(section, "Status.", &self.activation);
        let firepower_multiplier =
            section.read_double("Status.FirepowerMultiplier", self.firepower_multiplier);
        let armor_multiplier = section.read_double("Status.ArmorMultiplier", self.armor_multiplier);
        let speed_multiplier = section.read_double("Status.SpeedMultiplier", self.speed_multiplier);
        let rof_multiplier = section.read_double("Status.ROFMultiplier", self.rof_multiplier);
        let cloakable = section.read_bool("Status.Cloakable", self.cloakable);
        let force_decloak = section.read_bool("Status.ForceDecloak", self.force_decloak);
        let range_multiplier = section.read_double("Status.RangeMultiplier", self.range_multiplier);
        let range_cell = section.read_double("Status.RangeCell", self.range_cell);
        let enabled = firepower_multiplier != 1.0
            || armor_multiplier != 1.0
            || speed_multiplier != 1.0
            || rof_multiplier != 1.0
            || cloakable
            || force_decloak
            || range_multiplier != 1.0
            || range_cell != 0.0;
        Self {
            activation: KratosAeActivation {
                enabled,
                ..activation
            },
            firepower_multiplier,
            armor_multiplier,
            speed_multiplier,
            rof_multiplier,
            cloakable,
            force_decloak,
            range_multiplier,
            range_cell,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeMark {
    pub activation: KratosAeActivation,
    pub names: Vec<String>,
}

impl KratosAeMark {
    fn read(&self, section: &IniSection) -> Self {
        let activation = KratosAeActivation::read(section, "Mark.", &self.activation);
        let names = section
            .read_list("Mark.Names", LIST_CAP)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_else(|| self.names.clone());
        let enabled = !names.is_empty();
        Self {
            activation: KratosAeActivation {
                enabled,
                ..activation
            },
            names,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeDamageSelf {
    pub activation: KratosAeActivation,
    pub damage: i32,
    pub rof: i32,
    pub warhead: String,
    pub warhead_anim: bool,
    pub decloak: bool,
    pub ignore_armor: bool,
    pub firepower_multiplier: bool,
    pub peaceful: bool,
}

impl Default for KratosAeDamageSelf {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            damage: 0,
            rof: 0,
            warhead: String::new(),
            warhead_anim: false,
            decloak: false,
            ignore_armor: true,
            firepower_multiplier: false,
            peaceful: false,
        }
    }
}

impl KratosAeDamageSelf {
    fn read(&self, section: &IniSection) -> Self {
        let activation = KratosAeActivation::read(section, "DamageSelf.", &self.activation);
        let damage = section.read_int("DamageSelf.Damage", self.damage);
        Self {
            activation: KratosAeActivation {
                enabled: damage != 0,
                ..activation
            },
            damage,
            rof: section.read_int("DamageSelf.ROF", self.rof),
            warhead: section.read_string("DamageSelf.Warhead", &self.warhead, NAME_CAP),
            warhead_anim: section.read_bool("DamageSelf.WarheadAnim", self.warhead_anim),
            decloak: section.read_bool("DamageSelf.Decloak", self.decloak),
            ignore_armor: section.read_bool("DamageSelf.IgnoreArmor", self.ignore_armor),
            firepower_multiplier: section
                .read_bool("DamageSelf.FirepowerMultiplier", self.firepower_multiplier),
            peaceful: section.read_bool("DamageSelf.Peaceful", self.peaceful),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeFreeze {
    pub activation: KratosAeActivation,
}

impl Default for KratosAeFreeze {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation {
                affect_who: KratosAffectWho::All,
                ..KratosAeActivation::default()
            },
        }
    }
}

impl KratosAeFreeze {
    fn read(&self, section: &IniSection) -> Self {
        Self {
            activation: KratosAeActivation::read(section, "Freeze.", &self.activation),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeDisableWeapon {
    pub activation: KratosAeActivation,
    pub disable: bool,
    pub disable_with_target: bool,
    pub disable_on_lands: Vec<String>,
}

impl Default for KratosAeDisableWeapon {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation {
                affect_who: KratosAffectWho::All,
                ..KratosAeActivation::default()
            },
            disable: false,
            disable_with_target: false,
            disable_on_lands: Vec::new(),
        }
    }
}

impl KratosAeDisableWeapon {
    fn read(&self, section: &IniSection) -> Self {
        let activation = KratosAeActivation::read(section, "Weapon.", &self.activation);
        let disable = section.read_bool("Weapon.Disable", self.disable);
        Self {
            activation: KratosAeActivation {
                enabled: disable,
                ..activation
            },
            disable,
            disable_with_target: section
                .read_bool("Weapon.DisableWithTarget", self.disable_with_target),
            disable_on_lands: section
                .read_list("Weapon.DisableOnLands", LIST_CAP)
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_else(|| self.disable_on_lands.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeDeselect {
    pub activation: KratosAeActivation,
    pub disable: bool,
    pub disappear: bool,
}

impl Default for KratosAeDeselect {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation {
                affect_who: KratosAffectWho::All,
                ..KratosAeActivation::default()
            },
            disable: false,
            disappear: false,
        }
    }
}

impl KratosAeDeselect {
    fn read(&self, section: &IniSection) -> Self {
        let activation = KratosAeActivation::read(section, "Select.", &self.activation);
        let disable = section.read_bool("Select.Disable", self.disable);
        Self {
            activation: KratosAeActivation {
                enabled: disable,
                ..activation
            },
            disable,
            disappear: section.read_bool("Select.Disappear", self.disappear),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeDestroySelf {
    pub activation: KratosAeActivation,
    pub delay: i32,
    pub peaceful: bool,
    pub in_transport: bool,
}

impl Default for KratosAeDestroySelf {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            delay: -1,
            peaceful: false,
            in_transport: false,
        }
    }
}

impl KratosAeDestroySelf {
    fn read(&self, section: &IniSection) -> Self {
        let activation = KratosAeActivation::read(section, "DestroySelf.", &self.activation);
        let mut delay = self.delay;
        if let Some(raw) = section.read_name("DestroySelf", NAME_CAP) {
            let raw = raw.trim();
            if !raw.is_empty() {
                if let Some(value) = parse_ares_int(raw) {
                    delay = value;
                } else if matches!(
                    raw.chars().next().map(|c| c.to_ascii_uppercase()),
                    Some('Y' | 'T')
                ) {
                    delay = 0;
                }
            }
        } else {
            delay = section.read_int("DestroySelf.Delay", delay);
        }
        Self {
            activation: KratosAeActivation {
                enabled: delay >= 0,
                ..activation
            },
            delay,
            peaceful: section.read_bool("DestroySelf.Peaceful", self.peaceful),
            in_transport: section.read_bool("DestroySelf.InTransport", self.in_transport),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeImmune {
    pub psionics: bool,
    pub psionic_weapons: bool,
    pub radiation: bool,
    pub poison: bool,
    pub emp: bool,
    pub parasite: bool,
    pub temporal: bool,
    pub is_locomotor: bool,
    pub anti_warheads: Vec<String>,
    pub accept_warheads: Vec<String>,
}

impl KratosAeImmune {
    fn read(&self, section: &IniSection) -> Self {
        let mut value = self.clone();
        value.psionics = section.read_bool("Immune.Psionics", value.psionics);
        value.psionic_weapons = section.read_bool("Immune.PsionicWeapons", value.psionic_weapons);
        value.radiation = section.read_bool("Immune.Radiation", value.radiation);
        value.poison = section.read_bool("Immune.Poison", value.poison);
        value.emp = section.read_bool("Immune.EMP", value.emp);
        value.parasite = section.read_bool("Immune.Parasite", value.parasite);
        value.temporal = section.read_bool("Immune.Temporal", value.temporal);
        value.is_locomotor = section.read_bool("Immune.IsLocomotor", value.is_locomotor);
        if let Some(tokens) = section.read_list("Immune.AntiWarheads", LIST_CAP) {
            value.anti_warheads = tokens
                .into_iter()
                .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
                .map(str::to_owned)
                .collect();
        }
        if let Some(tokens) = section.read_list("Immune.AcceptWarheads", LIST_CAP) {
            value.accept_warheads = tokens
                .into_iter()
                .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
                .map(str::to_owned)
                .collect();
        }
        value
    }

    pub fn enabled(&self) -> bool {
        self.psionics
            || self.psionic_weapons
            || self.radiation
            || self.poison
            || self.emp
            || self.parasite
            || self.temporal
            || self.is_locomotor
            || !self.anti_warheads.is_empty()
            || !self.accept_warheads.is_empty()
    }

    pub fn ceases_fire(&self, warhead_id: &str) -> bool {
        if self
            .anti_warheads
            .iter()
            .any(|name| name.eq_ignore_ascii_case(warhead_id))
        {
            return true;
        }
        !self.accept_warheads.is_empty()
            && !self
                .accept_warheads
                .iter()
                .any(|name| name.eq_ignore_ascii_case(warhead_id))
    }

    /// The target-side `CanFire` refusal: Kratos checks `AntiWarheads` /
    /// `AcceptWarheads` against the weapon's warhead id
    /// (`TechnoStatus.cpp` `OnCanFire`) and also refuses Temporal / IsLocomotor
    /// weapons through `Immune.Temporal` / `Immune.IsLocomotor`
    /// (`AttachEffect.cpp` `OnCanFire`).
    pub fn blocks_fire(&self, warhead_id: &str, temporal: bool, is_locomotor: bool) -> bool {
        self.ceases_fire(warhead_id)
            || (temporal && self.temporal)
            || (is_locomotor && self.is_locomotor)
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeNoMoneyNoTalk {
    pub activation: KratosAeActivation,
    pub money: i32,
}

impl Default for KratosAeNoMoneyNoTalk {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation {
                affect_who: KratosAffectWho::All,
                ..KratosAeActivation::default()
            },
            money: 0,
        }
    }
}

impl KratosAeNoMoneyNoTalk {
    fn read(&self, section: &IniSection) -> Self {
        let activation = KratosAeActivation::read(section, "NoMoneyNoTalk.", &self.activation);
        let money = section.read_int("NoMoneyNoTalk", self.money);
        Self {
            activation: KratosAeActivation {
                enabled: money != 0,
                ..activation
            },
            money,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAePaintball {
    pub activation: KratosAeActivation,
    pub color: [u8; 3],
    pub is_house_color: bool,
    pub bright_multiplier: f32,
    pub change_color: bool,
    pub change_bright: bool,
}

impl Default for KratosAePaintball {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            color: [0, 0, 0],
            is_house_color: false,
            bright_multiplier: 1.0,
            change_color: false,
            change_bright: false,
        }
    }
}

impl KratosAePaintball {
    fn read(&self, section: &IniSection) -> Self {
        let activation = KratosAeActivation::read(section, "Paintball.", &self.activation);
        let color = section.read_color_rgb("Paintball.Color", self.color, None);
        let is_house_color = section.read_bool("Paintball.IsHouseColor", self.is_house_color);
        let bright_multiplier = section
            .read_double(
                "Paintball.BrightMultiplier",
                f64::from(self.bright_multiplier),
            )
            .clamp(0.0, 2.0) as f32;
        let change_color = color != [0, 0, 0] || is_house_color;
        let change_bright = bright_multiplier != 1.0;
        Self {
            activation: KratosAeActivation {
                enabled: change_color || change_bright,
                ..activation
            },
            color,
            is_house_color,
            bright_multiplier,
            change_color,
            change_bright,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeOverrideWeaponSlot {
    pub enabled: bool,
    pub types: Vec<String>,
    pub weights: Vec<i32>,
    pub index: i32,
    pub chance: f64,
}

impl KratosAeOverrideWeaponSlot {
    fn read(&self, section: &IniSection, title: &str) -> Self {
        let mut types = section
            .read_list(&format!("{title}Types"), LIST_CAP)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_else(|| self.types.clone());
        if types.len() == 1 && types[0].eq_ignore_ascii_case("none") {
            types.clear();
        }
        let weights = section
            .read_int_list(&format!("{title}Weights"))
            .unwrap_or_else(|| self.weights.clone());
        let index = section.read_string_with(
            &format!("{title}Index"),
            NAME_CAP,
            self.index,
            |prior, raw| parse_ares_int(raw.trim()).unwrap_or(prior),
        );
        let chance = section
            .read_double(&format!("{title}Chance"), self.chance)
            .clamp(0.0, 1.0);
        Self {
            enabled: !types.is_empty(),
            types,
            weights,
            index,
            chance,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeOverrideWeapon {
    pub activation: KratosAeActivation,
    pub data: KratosAeOverrideWeaponSlot,
    pub elite_data: KratosAeOverrideWeaponSlot,
    pub use_to_death_weapon: bool,
}

impl Default for KratosAeOverrideWeapon {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            data: KratosAeOverrideWeaponSlot {
                index: -1,
                chance: 1.0,
                ..Default::default()
            },
            elite_data: KratosAeOverrideWeaponSlot {
                index: -1,
                chance: 1.0,
                ..Default::default()
            },
            use_to_death_weapon: false,
        }
    }
}

impl KratosAeOverrideWeapon {
    fn read(&self, section: &IniSection) -> Self {
        let activation = KratosAeActivation::read(section, "OverrideWeapon.", &self.activation);
        let mut data = self.data.clone();
        let mut elite_data = self.elite_data.clone();
        let fresh = KratosAeOverrideWeaponSlot {
            index: -1,
            chance: 1.0,
            ..Default::default()
        };
        let parsed = fresh.read(section, "OverrideWeapon.");
        if parsed.enabled {
            data = parsed;
            elite_data = data.clone();
        }
        let parsed_elite = KratosAeOverrideWeaponSlot {
            index: -1,
            chance: 1.0,
            ..Default::default()
        }
        .read(section, "OverrideWeapon.Elite");
        if parsed_elite.enabled {
            elite_data = parsed_elite;
        }
        let enabled = data.enabled || elite_data.enabled;
        Self {
            activation: KratosAeActivation {
                enabled,
                ..activation
            },
            data,
            elite_data,
            use_to_death_weapon: section
                .read_bool("OverrideWeapon.UseToDeathWeapon", self.use_to_death_weapon),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum KratosAeModifyAction {
    #[default]
    Init = 0,
    Add = 1,
    Sub = 2,
    Mul = 3,
}

impl KratosAeModifyAction {
    fn parse(raw: &str) -> Self {
        match raw.trim().chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('I') => Self::Init,
            Some('S') => Self::Sub,
            Some('M') => Self::Mul,
            _ => Self::Add,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum KratosAeReactionMode {
    #[default]
    Normal = 0,
    HitPoint = 1,
    Shield = 2,
}

impl KratosAeReactionMode {
    fn parse(raw: &str) -> Self {
        match raw.trim().chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('H') => Self::HitPoint,
            Some('S') => Self::Shield,
            _ => Self::Normal,
        }
    }
}

/// `CounterType` / `AmmoType` union of the two numbered-source parsers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum KratosAeNumberType {
    #[default]
    Number = 0,
    Hp = 1,
    MaxHp = 2,
    Ammo = 3,
    MaxAmmo = 4,
}

fn read_special_number(
    section: &IniSection,
    key: &str,
    num: &mut f64,
    kind: &mut KratosAeNumberType,
    ammo: bool,
) {
    let Some(raw) = section.read_name(key, NAME_CAP) else {
        return;
    };
    let raw = raw.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("none") {
        return;
    }
    if let Some(value) = parse_ares_int(raw) {
        *num = f64::from(value);
        *kind = KratosAeNumberType::Number;
        return;
    }
    let upper = raw.to_ascii_uppercase();
    if ammo && upper.starts_with("MAXAMM") {
        *num = 0.0;
        *kind = KratosAeNumberType::MaxAmmo;
        return;
    }
    *kind = match upper.chars().next() {
        Some('H') => {
            *num = 0.0;
            KratosAeNumberType::Hp
        }
        Some('M') => {
            *num = 0.0;
            KratosAeNumberType::MaxHp
        }
        Some('A') if ammo => {
            *num = 0.0;
            KratosAeNumberType::Ammo
        }
        _ => return,
    };
}

fn parse_chance_tokens(tokens: &[&str]) -> Vec<f64> {
    let mut chances = Vec::new();
    for token in tokens {
        let Some(value) = crate::rules::ini_value::parse_kratos_double(token) else {
            break;
        };
        chances.push(value.clamp(0.0, 1.0));
    }
    chances
}

fn read_chance_list(section: &IniSection, key: &str, current: &[f64]) -> Vec<f64> {
    let Some(tokens) = section.read_list(key, LIST_CAP) else {
        return current.to_vec();
    };
    let chances = parse_chance_tokens(&tokens);
    if chances.is_empty() {
        current.to_vec()
    } else {
        chances
    }
}

fn read_int_pair(section: &IniSection, key: &str, current: [i32; 2]) -> [i32; 2] {
    let Some(raw) = section.read_name(key, 128) else {
        return current;
    };
    let mut out = [0, 0];
    let mut any = false;
    for (index, part) in raw.split(',').take(2).enumerate() {
        if let Some(value) = parse_ares_int(part.trim()) {
            out[index] = value;
            any = true;
        }
    }
    if any { out } else { current }
}

fn read_warhead_list(section: &IniSection, key: &str, current: &[String]) -> Vec<String> {
    let Some(tokens) = section.read_list(key, LIST_CAP) else {
        return current.to_vec();
    };
    tokens
        .into_iter()
        .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
        .map(str::to_owned)
        .collect()
}

/// `CounterReactionEntity` / `AmmoReactionEntity`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeReaction {
    pub limit: i32,
    pub protect: f64,
    pub percent: f64,
    pub only_warheads: Vec<String>,
    pub not_warheads: Vec<String>,
}

impl Default for KratosAeReaction {
    fn default() -> Self {
        Self {
            limit: -1,
            protect: 1.0,
            percent: 1.0,
            only_warheads: Vec::new(),
            not_warheads: Vec::new(),
        }
    }
}

impl KratosAeReaction {
    fn read(&self, section: &IniSection, title: &str) -> Self {
        Self {
            limit: section.read_int(&format!("{title}Limit"), self.limit),
            protect: section
                .read_double(&format!("{title}Protect"), self.protect)
                .clamp(0.0, 1.0),
            percent: section
                .read_double(&format!("{title}Percent"), self.percent)
                .max(0.0),
            only_warheads: read_warhead_list(
                section,
                &format!("{title}OnlyReactionWarheads"),
                &self.only_warheads,
            ),
            not_warheads: read_warhead_list(
                section,
                &format!("{title}NotReactionWarheads"),
                &self.not_warheads,
            ),
        }
    }

    pub fn warhead_on_mark(&self, warhead_id: &str) -> bool {
        let has_white = !self.only_warheads.is_empty();
        let has_black = !self.not_warheads.is_empty();
        let mut mark = !has_white;
        if has_white {
            for id in &self.only_warheads {
                if id.eq_ignore_ascii_case(warhead_id) {
                    mark = true;
                    break;
                }
            }
        }
        if (!mark || !has_white) && has_black {
            for id in &self.not_warheads {
                if id.eq_ignore_ascii_case(warhead_id) {
                    mark = false;
                    break;
                }
            }
        }
        mark
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeCounter {
    pub activation: KratosAeActivation,
    pub mark: String,
    pub num: f64,
    pub num_type: KratosAeNumberType,
    pub num_from_source: bool,
    pub min: f64,
    pub max: f64,
    pub action: KratosAeModifyAction,
    pub attach_if_not_found: bool,
    pub remove_when_nums: BTreeMap<i32, [i32; 2]>,
    pub reaction_mode: KratosAeReactionMode,
    pub reaction: KratosAeReaction,
}

impl Default for KratosAeCounter {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            mark: String::new(),
            num: 0.0,
            num_type: KratosAeNumberType::Number,
            num_from_source: false,
            min: 0.0,
            max: -1.0,
            action: KratosAeModifyAction::Add,
            attach_if_not_found: true,
            remove_when_nums: BTreeMap::new(),
            reaction_mode: KratosAeReactionMode::Normal,
            reaction: KratosAeReaction::default(),
        }
    }
}

impl KratosAeCounter {
    fn read(&self, section: &IniSection) -> Self {
        let title = "Counter.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let mark = section.read_string(&format!("{title}Mark"), &self.mark, NAME_CAP);
        let mut num = self.num;
        let mut num_type = self.num_type;
        read_special_number(
            section,
            &format!("{title}Num"),
            &mut num,
            &mut num_type,
            false,
        );
        let mut remove_when_nums = self.remove_when_nums.clone();
        for index in std::iter::once(0).chain(1..128) {
            let prefix = if index == 0 {
                title.to_owned()
            } else {
                format!("Counter{index}.")
            };
            if let Some(pair) = read_range_if_present(section, &format!("{prefix}RemoveWhenNum")) {
                if pair[1] >= 0 && pair[1] >= pair[0] {
                    remove_when_nums.insert(index, pair);
                }
            }
        }
        let reaction_mode_raw = section.read_string(&format!("{title}Reaction"), "", NAME_CAP);
        let mut reaction_mode = if reaction_mode_raw.trim().is_empty() {
            self.reaction_mode
        } else {
            KratosAeReactionMode::parse(&reaction_mode_raw)
        };
        let reaction_mode_alias =
            section.read_string(&format!("{title}ReactionMode"), "", NAME_CAP);
        if !reaction_mode_alias.trim().is_empty() {
            reaction_mode = KratosAeReactionMode::parse(&reaction_mode_alias);
        }
        let reaction = self.reaction.read(section, &format!("{title}Reaction."));
        Self {
            activation: KratosAeActivation {
                enabled: !mark.is_empty(),
                ..activation
            },
            mark,
            num,
            num_type,
            num_from_source: section
                .read_bool(&format!("{title}NumFromSource"), self.num_from_source),
            min: section.read_double(&format!("{title}Min"), self.min),
            max: section.read_double(&format!("{title}Max"), self.max),
            action: section.read_string_with(
                &format!("{title}Action"),
                NAME_CAP,
                self.action,
                |_prior, raw| KratosAeModifyAction::parse(raw),
            ),
            attach_if_not_found: section.read_bool(
                &format!("{title}AttachIfNotFound"),
                self.attach_if_not_found,
            ),
            remove_when_nums,
            reaction_mode,
            reaction,
        }
    }
}

fn read_range_if_present(section: &IniSection, key: &str) -> Option<[i32; 2]> {
    let raw = section.read_name(key, 128)?;
    let mut out = [0, 0];
    let mut any = false;
    for (index, part) in raw.split(',').take(2).enumerate() {
        if let Some(value) = parse_ares_int(part.trim()) {
            out[index] = value;
            any = true;
        }
    }
    any.then_some(out)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum KratosAeCounterWho {
    #[default]
    Me = 0,
    Source = 1,
    Counter = 2,
}

impl KratosAeCounterWho {
    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().chars().next()?.to_ascii_uppercase() {
            'S' => Some(Self::Source),
            'C' => Some(Self::Counter),
            'M' => Some(Self::Me),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeCountTriggerAction {
    pub enabled: bool,
    pub range: [i32; 2],
    pub triggered_times: i32,
    pub num: f64,
    pub num_type: KratosAeNumberType,
    pub num_from: KratosAeCounterWho,
    pub action: KratosAeModifyAction,
    pub reset_num: bool,
    pub remove_counter: bool,
    pub attach_effects: Vec<String>,
    pub attach_chances: Vec<f64>,
    pub attach_to: KratosAeCounterWho,
    pub attach_from: KratosAeCounterWho,
    pub remove_effects: Vec<String>,
    pub remove_effects_level: Vec<i32>,
    pub remove_effects_with_marks: Vec<String>,
    pub remove_effects_skip_next: bool,
    pub remove_who: KratosAeCounterWho,
    pub trigger_num_times: bool,
}

impl Default for KratosAeCountTriggerAction {
    fn default() -> Self {
        Self {
            enabled: false,
            range: [0, -1],
            triggered_times: -1,
            num: 0.0,
            num_type: KratosAeNumberType::Number,
            num_from: KratosAeCounterWho::Me,
            action: KratosAeModifyAction::Add,
            reset_num: false,
            remove_counter: false,
            attach_effects: Vec::new(),
            attach_chances: Vec::new(),
            attach_to: KratosAeCounterWho::Me,
            attach_from: KratosAeCounterWho::Source,
            remove_effects: Vec::new(),
            remove_effects_level: Vec::new(),
            remove_effects_with_marks: Vec::new(),
            remove_effects_skip_next: false,
            remove_who: KratosAeCounterWho::Me,
            trigger_num_times: false,
        }
    }
}

impl KratosAeCountTriggerAction {
    fn read(&self, section: &IniSection, title: &str) -> Self {
        let range = read_int_pair(section, &format!("{title}Range"), self.range);
        let triggered_times =
            section.read_int(&format!("{title}TriggeredTimes"), self.triggered_times);
        let mut num = self.num;
        let mut num_type = self.num_type;
        read_special_number(
            section,
            &format!("{title}Num"),
            &mut num,
            &mut num_type,
            false,
        );
        let num_from = section.read_string_with(
            &format!("{title}NumFrom"),
            NAME_CAP,
            self.num_from,
            |prior, raw| KratosAeCounterWho::parse(raw).unwrap_or(prior),
        );
        let action = section.read_string_with(
            &format!("{title}Action"),
            NAME_CAP,
            self.action,
            |_prior, raw| KratosAeModifyAction::parse(raw),
        );
        let reset_num = section.read_bool(&format!("{title}ResetNum"), self.reset_num);
        let remove_counter =
            section.read_bool(&format!("{title}RemoveCounter"), self.remove_counter);
        let attach_effects = read_effect_list(
            section,
            &format!("{title}AttachEffects"),
            &self.attach_effects,
        );
        let attach_chances = read_chance_list(
            section,
            &format!("{title}AttachChances"),
            &self.attach_chances,
        );
        let attach = !attach_effects.is_empty();
        let attach_to = section.read_string_with(
            &format!("{title}AttachTo"),
            NAME_CAP,
            self.attach_to,
            |prior, raw| KratosAeCounterWho::parse(raw).unwrap_or(prior),
        );
        let attach_from = section.read_string_with(
            &format!("{title}AttachFrom"),
            NAME_CAP,
            self.attach_from,
            |prior, raw| KratosAeCounterWho::parse(raw).unwrap_or(prior),
        );
        let remove_effects = read_effect_list(
            section,
            &format!("{title}RemoveEffects"),
            &self.remove_effects,
        );
        let remove_effects_level = section
            .read_int_list(&format!("{title}RemoveEffectsLevel"))
            .unwrap_or_else(|| self.remove_effects_level.clone());
        let remove_effects_with_marks = read_effect_list(
            section,
            &format!("{title}RemoveEffectsWithMarks"),
            &self.remove_effects_with_marks,
        );
        let remove = !remove_effects.is_empty() || !remove_effects_with_marks.is_empty();
        let remove_effects_skip_next = section.read_bool(
            &format!("{title}RemoveEffectsSkipNext"),
            self.remove_effects_skip_next,
        );
        let remove_who = section.read_string_with(
            &format!("{title}RemoveWho"),
            NAME_CAP,
            self.remove_who,
            |prior, raw| KratosAeCounterWho::parse(raw).unwrap_or(prior),
        );
        let trigger_num_times =
            section.read_bool(&format!("{title}TriggerNumTimes"), self.trigger_num_times);
        Self {
            enabled: num != 0.0
                || num_type != KratosAeNumberType::Number
                || reset_num
                || remove_counter
                || attach
                || remove,
            range,
            triggered_times,
            num,
            num_type,
            num_from,
            action,
            reset_num,
            remove_counter,
            attach_effects,
            attach_chances,
            attach_to,
            attach_from,
            remove_effects,
            remove_effects_level,
            remove_effects_with_marks,
            remove_effects_skip_next,
            remove_who,
            trigger_num_times,
        }
    }
}

fn read_effect_list(section: &IniSection, key: &str, current: &[String]) -> Vec<String> {
    let Some(tokens) = section.read_list(key, LIST_CAP) else {
        return current.to_vec();
    };
    tokens
        .into_iter()
        .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
        .map(str::to_owned)
        .collect()
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeCountTrigger {
    pub activation: KratosAeActivation,
    pub watch: String,
    pub actions: BTreeMap<i32, KratosAeCountTriggerAction>,
}

impl Default for KratosAeCountTrigger {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            watch: String::new(),
            actions: BTreeMap::new(),
        }
    }
}

impl KratosAeCountTrigger {
    fn read(&self, section: &IniSection) -> Self {
        let title = "CountTrigger.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let mut watch = section.read_string(&format!("{title}Mark"), &self.watch, NAME_CAP);
        watch = section.read_string(&format!("{title}Watch"), &watch, NAME_CAP);
        let mut actions = self.actions.clone();
        for index in std::iter::once(0).chain(1..128) {
            let prefix = if index == 0 {
                title.to_owned()
            } else {
                format!("CountTrigger{index}.")
            };
            let action = KratosAeCountTriggerAction::default().read(section, &prefix);
            if action.enabled {
                actions.insert(index, action);
            }
        }
        let enabled = !watch.is_empty() && !actions.is_empty();
        Self {
            activation: KratosAeActivation {
                enabled,
                ..activation
            },
            watch,
            actions,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum KratosAeStackCondition {
    Eq,
    Ne,
    Gt,
    Lt,
    Ge,
    Le,
}

impl KratosAeStackCondition {
    fn parse(raw: &str) -> Option<Self> {
        Some(match raw.trim().to_ascii_lowercase().as_str() {
            "eq" => Self::Eq,
            "ne" => Self::Ne,
            "gt" => Self::Gt,
            "lt" => Self::Lt,
            "ge" => Self::Ge,
            "le" => Self::Le,
            _ => return None,
        })
    }

    pub fn matches(self, stacks: i32, level: i32) -> bool {
        if level < 0 {
            return true;
        }
        match self {
            Self::Eq => stacks == level,
            Self::Ne => stacks != level,
            Self::Gt => stacks > level,
            Self::Lt => stacks < level,
            Self::Ge => stacks >= level,
            Self::Le => stacks <= level,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeStack {
    pub activation: KratosAeActivation,
    pub watch: Vec<String>,
    /// Parsed mission discriminant; `None` is `Mission::None`.
    pub watch_mission: Option<String>,
    pub level: Vec<i32>,
    pub condition: Vec<KratosAeStackCondition>,
    pub action_mode_and: bool,
    pub attach_effects: Vec<String>,
    pub attach_chances: Vec<f64>,
    pub attach_to_source: bool,
    pub source_get_effects: Vec<String>,
    pub source_get_effect_chances: Vec<f64>,
    pub remove_effects: Vec<String>,
    pub remove_effects_level: Vec<i32>,
    pub remove_effects_with_marks: Vec<String>,
    pub remove_effects_skip_next: bool,
    pub remove_to_source: bool,
    pub source_remove_effects: Vec<String>,
    pub remove_level: Vec<i32>,
    pub remove_all: bool,
    pub remove_skip_next: bool,
}

impl Default for KratosAeStack {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            watch: Vec::new(),
            watch_mission: None,
            level: Vec::new(),
            condition: Vec::new(),
            action_mode_and: false,
            attach_effects: Vec::new(),
            attach_chances: Vec::new(),
            attach_to_source: false,
            source_get_effects: Vec::new(),
            source_get_effect_chances: Vec::new(),
            remove_effects: Vec::new(),
            remove_effects_level: Vec::new(),
            remove_effects_with_marks: Vec::new(),
            remove_effects_skip_next: false,
            remove_to_source: false,
            source_remove_effects: Vec::new(),
            remove_level: Vec::new(),
            remove_all: true,
            remove_skip_next: false,
        }
    }
}

fn mission_discriminant(raw: &str) -> Option<String> {
    let key = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect::<String>();
    if key.is_empty() || key == "none" {
        return None;
    }
    let canonical = match key.as_str() {
        "sleep" => "Sleep",
        "attack" => "Attack",
        "move" => "Move",
        "qmove" => "QMove",
        "retreat" => "Retreat",
        "guard" => "Guard",
        "sticky" => "Sticky",
        "enter" => "Enter",
        "capture" => "Capture",
        "eaten" => "Eaten",
        "harvest" => "Harvest",
        "areaguard" => "AreaGuard",
        "return" => "Return",
        "stop" => "Stop",
        "ambush" => "Ambush",
        "hunt" => "Hunt",
        "unload" => "Unload",
        "sabotage" => "Sabotage",
        "construction" => "Construction",
        "selling" => "Selling",
        "repair" => "Repair",
        "rescue" => "Rescue",
        "missile" => "Missile",
        "harmless" => "Harmless",
        "open" => "Open",
        "patrol" => "Patrol",
        "paradropapproach" => "ParadropApproach",
        "paradropoverfly" => "ParadropOverfly",
        "deliberate" | "wait" => "Deliberate",
        "attackmove" => "AttackMove",
        "spyplaneapproach" => "SpyplaneApproach",
        "spyplaneoverfly" => "SpyplaneOverfly",
        _ => return None,
    };
    Some(canonical.to_owned())
}

impl KratosAeStack {
    fn read(&self, section: &IniSection) -> Self {
        let title = "Stack.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let watch = section
            .read_list(&format!("{title}Watch"), LIST_CAP)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_else(|| self.watch.clone());
        let watch_mission = section
            .read_name(&format!("{title}WatchMission"), NAME_CAP)
            .and_then(|raw| mission_discriminant(raw.trim()))
            .or_else(|| self.watch_mission.clone());
        let level = section
            .read_int_list(&format!("{title}Level"))
            .unwrap_or_else(|| self.level.clone());
        let condition =
            if let Some(tokens) = section.read_list(&format!("{title}Condition"), LIST_CAP) {
                tokens
                    .into_iter()
                    .filter_map(|token| KratosAeStackCondition::parse(token))
                    .collect()
            } else {
                self.condition.clone()
            };
        let action_mode_and = section.read_string_with(
            &format!("{title}ActionMode"),
            NAME_CAP,
            self.action_mode_and,
            |_prior, raw| {
                matches!(
                    raw.trim().chars().next().map(|c| c.to_ascii_uppercase()),
                    Some('1' | 'T' | 'Y' | 'A')
                )
            },
        );
        let attach_effects = read_effect_list(
            section,
            &format!("{title}AttachEffects"),
            &self.attach_effects,
        );
        let attach_chances = read_chance_list(
            section,
            &format!("{title}AttachChances"),
            &self.attach_chances,
        );
        let attach = !attach_effects.is_empty();
        let attach_to_source =
            section.read_bool(&format!("{title}AttachToSource"), self.attach_to_source);
        let source_get_effects = read_effect_list(
            section,
            &format!("{title}SourceGetEffects"),
            &self.source_get_effects,
        );
        let source_get_effect_chances = read_chance_list(
            section,
            &format!("{title}SourceGetEffectChances"),
            &self.source_get_effect_chances,
        );
        let remove_effects = read_effect_list(
            section,
            &format!("{title}RemoveEffects"),
            &self.remove_effects,
        );
        let remove_effects_level = section
            .read_int_list(&format!("{title}RemoveEffectsLevel"))
            .unwrap_or_else(|| self.remove_effects_level.clone());
        let remove_effects_with_marks = read_effect_list(
            section,
            &format!("{title}RemoveEffectsWithMarks"),
            &self.remove_effects_with_marks,
        );
        let remove = !remove_effects.is_empty() || !remove_effects_with_marks.is_empty();
        let remove_effects_skip_next = section.read_bool(
            &format!("{title}RemoveEffectsSkipNext"),
            self.remove_effects_skip_next,
        );
        let remove_to_source =
            section.read_bool(&format!("{title}RemoveToSource"), self.remove_to_source);
        let source_remove_effects = read_effect_list(
            section,
            &format!("{title}SourceRemoveEffects"),
            &self.source_remove_effects,
        );
        let remove_level = section
            .read_int_list(&format!("{title}RemoveLevel"))
            .unwrap_or_else(|| self.remove_level.clone());
        let remove_all = section.read_bool(&format!("{title}RemoveAll"), self.remove_all);
        let remove_skip_next =
            section.read_bool(&format!("{title}RemoveSkipNext"), self.remove_skip_next);
        let enabled = (!watch.is_empty() || watch_mission.is_some())
            && (attach
                || remove
                || !source_get_effects.is_empty()
                || !source_remove_effects.is_empty());
        Self {
            activation: KratosAeActivation {
                enabled,
                ..activation
            },
            watch,
            watch_mission,
            level,
            condition,
            action_mode_and,
            attach_effects,
            attach_chances,
            attach_to_source,
            source_get_effects,
            source_get_effect_chances,
            remove_effects,
            remove_effects_level,
            remove_effects_with_marks,
            remove_effects_skip_next,
            remove_to_source,
            source_remove_effects,
            remove_level,
            remove_all,
            remove_skip_next,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeAmmo {
    pub activation: KratosAeActivation,
    pub num: f64,
    pub num_type: KratosAeNumberType,
    pub num_from_source: bool,
    pub min: f64,
    pub max: f64,
    pub action: KratosAeModifyAction,
    pub remove_when_nums: BTreeMap<i32, [i32; 2]>,
    pub reaction_mode: KratosAeReactionMode,
    pub reaction: KratosAeReaction,
}

impl Default for KratosAeAmmo {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            num: 0.0,
            num_type: KratosAeNumberType::Number,
            num_from_source: false,
            min: 0.0,
            max: -1.0,
            action: KratosAeModifyAction::Add,
            remove_when_nums: BTreeMap::new(),
            reaction_mode: KratosAeReactionMode::Normal,
            reaction: KratosAeReaction::default(),
        }
    }
}

impl KratosAeAmmo {
    fn read(&self, section: &IniSection) -> Self {
        let title = "Ammo.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let mut num = self.num;
        let mut num_type = self.num_type;
        read_special_number(
            section,
            &format!("{title}Num"),
            &mut num,
            &mut num_type,
            true,
        );
        let mut remove_when_nums = self.remove_when_nums.clone();
        for index in std::iter::once(0).chain(1..128) {
            let prefix = if index == 0 {
                title.to_owned()
            } else {
                format!("Ammo{index}.")
            };
            if let Some(pair) = read_range_if_present(section, &format!("{prefix}RemoveWhenNum")) {
                if pair[1] >= 0 && pair[1] >= pair[0] {
                    remove_when_nums.insert(index, pair);
                }
            }
        }
        let mut reaction_mode = self.reaction_mode;
        let raw = section.read_name(&format!("{title}Reaction"), NAME_CAP);
        let raw_alias = section.read_name(&format!("{title}ReactionMode"), NAME_CAP);
        if let Some(raw) = raw.as_deref().or(raw_alias.as_deref()) {
            if !raw.trim().is_empty() {
                reaction_mode = KratosAeReactionMode::parse(raw);
            }
        }
        let reaction = self.reaction.read(section, &format!("{title}Reaction."));
        let enabled = num_type != KratosAeNumberType::Number
            || reaction_mode != KratosAeReactionMode::Normal
            || !remove_when_nums.is_empty();
        Self {
            activation: KratosAeActivation {
                enabled,
                ..activation
            },
            num,
            num_type,
            num_from_source: section
                .read_bool(&format!("{title}NumFromSource"), self.num_from_source),
            min: section.read_double(&format!("{title}Min"), self.min),
            max: section.read_double(&format!("{title}Max"), self.max),
            action: section.read_string_with(
                &format!("{title}Action"),
                NAME_CAP,
                self.action,
                |_prior, raw| KratosAeModifyAction::parse(raw),
            ),
            remove_when_nums,
            reaction_mode,
            reaction,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum KratosAeAmmoWho {
    #[default]
    Me = 0,
    Source = 1,
}

impl KratosAeAmmoWho {
    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().chars().next()?.to_ascii_uppercase() {
            'S' => Some(Self::Source),
            'M' => Some(Self::Me),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeAmmoTriggerAction {
    pub enabled: bool,
    pub range: [i32; 2],
    pub triggered_times: i32,
    pub num: f64,
    pub num_type: KratosAeNumberType,
    pub num_from: KratosAeAmmoWho,
    pub action: KratosAeModifyAction,
    pub reset_num: bool,
    pub attach_effects: Vec<String>,
    pub attach_chances: Vec<f64>,
    pub attach_to: KratosAeAmmoWho,
    pub attach_from: KratosAeAmmoWho,
    pub remove_effects: Vec<String>,
    pub remove_effects_level: Vec<i32>,
    pub remove_effects_with_marks: Vec<String>,
    pub remove_effects_skip_next: bool,
    pub remove_who: KratosAeAmmoWho,
    pub trigger_num_times: bool,
}

impl Default for KratosAeAmmoTriggerAction {
    fn default() -> Self {
        Self {
            enabled: false,
            range: [0, -1],
            triggered_times: -1,
            num: 0.0,
            num_type: KratosAeNumberType::Number,
            num_from: KratosAeAmmoWho::Me,
            action: KratosAeModifyAction::Add,
            reset_num: false,
            attach_effects: Vec::new(),
            attach_chances: Vec::new(),
            attach_to: KratosAeAmmoWho::Me,
            attach_from: KratosAeAmmoWho::Source,
            remove_effects: Vec::new(),
            remove_effects_level: Vec::new(),
            remove_effects_with_marks: Vec::new(),
            remove_effects_skip_next: false,
            remove_who: KratosAeAmmoWho::Me,
            trigger_num_times: false,
        }
    }
}

impl KratosAeAmmoTriggerAction {
    fn read(&self, section: &IniSection, title: &str) -> Self {
        let range = read_int_pair(section, &format!("{title}Range"), self.range);
        let triggered_times =
            section.read_int(&format!("{title}TriggeredTimes"), self.triggered_times);
        let mut num = self.num;
        let mut num_type = self.num_type;
        read_special_number(
            section,
            &format!("{title}Num"),
            &mut num,
            &mut num_type,
            true,
        );
        let num_from = section.read_string_with(
            &format!("{title}NumFrom"),
            NAME_CAP,
            self.num_from,
            |prior, raw| KratosAeAmmoWho::parse(raw).unwrap_or(prior),
        );
        let action = section.read_string_with(
            &format!("{title}Action"),
            NAME_CAP,
            self.action,
            |_prior, raw| KratosAeModifyAction::parse(raw),
        );
        let reset_num = section.read_bool(&format!("{title}ResetNum"), self.reset_num);
        let attach_effects = read_effect_list(
            section,
            &format!("{title}AttachEffects"),
            &self.attach_effects,
        );
        let attach_chances = read_chance_list(
            section,
            &format!("{title}AttachChances"),
            &self.attach_chances,
        );
        let attach = !attach_effects.is_empty();
        let attach_to = section.read_string_with(
            &format!("{title}AttachTo"),
            NAME_CAP,
            self.attach_to,
            |prior, raw| KratosAeAmmoWho::parse(raw).unwrap_or(prior),
        );
        let attach_from = section.read_string_with(
            &format!("{title}AttachFrom"),
            NAME_CAP,
            self.attach_from,
            |prior, raw| KratosAeAmmoWho::parse(raw).unwrap_or(prior),
        );
        let remove_effects = read_effect_list(
            section,
            &format!("{title}RemoveEffects"),
            &self.remove_effects,
        );
        let remove_effects_level = section
            .read_int_list(&format!("{title}RemoveEffectsLevel"))
            .unwrap_or_else(|| self.remove_effects_level.clone());
        let remove_effects_with_marks = read_effect_list(
            section,
            &format!("{title}RemoveEffectsWithMarks"),
            &self.remove_effects_with_marks,
        );
        let remove = !remove_effects.is_empty() || !remove_effects_with_marks.is_empty();
        let remove_effects_skip_next = section.read_bool(
            &format!("{title}RemoveEffectsSkipNext"),
            self.remove_effects_skip_next,
        );
        let remove_who = section.read_string_with(
            &format!("{title}RemoveWho"),
            NAME_CAP,
            self.remove_who,
            |prior, raw| KratosAeAmmoWho::parse(raw).unwrap_or(prior),
        );
        let trigger_num_times =
            section.read_bool(&format!("{title}TriggerNumTimes"), self.trigger_num_times);
        Self {
            enabled: num != 0.0
                || num_type != KratosAeNumberType::Number
                || reset_num
                || attach
                || remove,
            range,
            triggered_times,
            num,
            num_type,
            num_from,
            action,
            reset_num,
            attach_effects,
            attach_chances,
            attach_to,
            attach_from,
            remove_effects,
            remove_effects_level,
            remove_effects_with_marks,
            remove_effects_skip_next,
            remove_who,
            trigger_num_times,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeAmmoTrigger {
    pub activation: KratosAeActivation,
    pub actions: BTreeMap<i32, KratosAeAmmoTriggerAction>,
}

impl Default for KratosAeAmmoTrigger {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            actions: BTreeMap::new(),
        }
    }
}

impl KratosAeAmmoTrigger {
    fn read(&self, section: &IniSection) -> Self {
        let title = "AmmoTrigger.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let mut actions = self.actions.clone();
        for index in std::iter::once(0).chain(1..128) {
            let prefix = if index == 0 {
                title.to_owned()
            } else {
                format!("AmmoTrigger{index}.")
            };
            let action = KratosAeAmmoTriggerAction::default().read(section, &prefix);
            if action.enabled {
                actions.insert(index, action);
            }
        }
        let enabled = !actions.is_empty();
        Self {
            activation: KratosAeActivation {
                enabled,
                ..activation
            },
            actions,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum KratosAeCopyFrom {
    #[default]
    Target = 0,
    Source = 1,
}

impl KratosAeCopyFrom {
    fn parse(raw: &str) -> Self {
        match raw.trim().chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('S') => Self::Source,
            _ => Self::Target,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum KratosAeCopyAttachTo {
    #[default]
    Source = 0,
    Target = 1,
    InitialSource = 2,
    Return = 3,
}

impl KratosAeCopyAttachTo {
    fn parse(raw: &str, allow_return: bool) -> Self {
        match raw.trim().chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('T') => Self::Target,
            Some('I') => Self::InitialSource,
            Some('R') if allow_return => Self::Return,
            _ => Self::Source,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum KratosAeCopyAttachFrom {
    #[default]
    InitialSource = 0,
    Source = 1,
    Target = 2,
}

impl KratosAeCopyAttachFrom {
    fn parse(raw: &str) -> Self {
        match raw.trim().chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('S') => Self::Source,
            Some('T') => Self::Target,
            _ => Self::InitialSource,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeCopyWatch {
    pub watch: Vec<String>,
    pub watch_marks: Vec<String>,
    pub ignore_types: Vec<String>,
    pub ignore_marks: Vec<String>,
}

impl KratosAeCopyWatch {
    fn read(&self, section: &IniSection, title: &str) -> Self {
        Self {
            watch: read_effect_list(section, &format!("{title}Watch"), &self.watch),
            watch_marks: read_effect_list(
                section,
                &format!("{title}WatchMarks"),
                &self.watch_marks,
            ),
            ignore_types: read_effect_list(
                section,
                &format!("{title}IgnoreTypes"),
                &self.ignore_types,
            ),
            ignore_marks: read_effect_list(
                section,
                &format!("{title}IgnoreMarks"),
                &self.ignore_marks,
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeCopy {
    pub activation: KratosAeActivation,
    pub from: KratosAeCopyFrom,
    pub watch: KratosAeCopyWatch,
    pub attach_to: KratosAeCopyAttachTo,
    pub attach_from: KratosAeCopyAttachFrom,
    pub discard_on_initial_source_dead: bool,
    pub cut: bool,
    pub delay: i32,
}

impl Default for KratosAeCopy {
    fn default() -> Self {
        let mut activation = KratosAeActivation::default();
        activation.triggered_times = 1;
        Self {
            activation,
            from: KratosAeCopyFrom::Target,
            watch: KratosAeCopyWatch::default(),
            attach_to: KratosAeCopyAttachTo::Source,
            attach_from: KratosAeCopyAttachFrom::InitialSource,
            discard_on_initial_source_dead: false,
            cut: false,
            delay: 0,
        }
    }
}

impl KratosAeCopy {
    fn read(&self, section: &IniSection) -> Self {
        let title = "Copy.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let from = section.read_string_with(
            &format!("{title}From"),
            NAME_CAP,
            self.from,
            |_prior, raw| KratosAeCopyFrom::parse(raw),
        );
        let watch = self.watch.read(section, title);
        let attach_to = section.read_string_with(
            &format!("{title}AttachTo"),
            NAME_CAP,
            self.attach_to,
            |_prior, raw| KratosAeCopyAttachTo::parse(raw, true),
        );
        let attach_from = section.read_string_with(
            &format!("{title}AttachFrom"),
            NAME_CAP,
            self.attach_from,
            |_prior, raw| KratosAeCopyAttachFrom::parse(raw),
        );
        Self {
            activation,
            from,
            watch,
            attach_to,
            attach_from,
            discard_on_initial_source_dead: section.read_bool(
                &format!("{title}DiscardOnInitialSourceDead"),
                self.discard_on_initial_source_dead,
            ),
            cut: section.read_bool(&format!("{title}Cut"), self.cut),
            delay: section.read_int(&format!("{title}Delay"), self.delay),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeTrace {
    pub activation: KratosAeActivation,
    pub from: KratosAeCopyFrom,
    pub watch: KratosAeCopyWatch,
    pub attach_to: KratosAeCopyAttachTo,
    pub attach_from: KratosAeCopyAttachFrom,
    pub discard_on_initial_source_dead: bool,
    pub attach_effects: Vec<String>,
    pub delay: i32,
    pub remove_effects_skip_next: bool,
    pub remove_effects_target: Vec<String>,
    pub remove_effects_target_marks: Vec<String>,
    pub remove_effects_source: Vec<String>,
    pub remove_effects_source_marks: Vec<String>,
    pub remove_effects_initial_source: Vec<String>,
    pub remove_effects_initial_source_marks: Vec<String>,
}

impl Default for KratosAeTrace {
    fn default() -> Self {
        let mut activation = KratosAeActivation::default();
        activation.triggered_times = 1;
        Self {
            activation,
            from: KratosAeCopyFrom::Target,
            watch: KratosAeCopyWatch::default(),
            attach_to: KratosAeCopyAttachTo::Source,
            attach_from: KratosAeCopyAttachFrom::InitialSource,
            discard_on_initial_source_dead: false,
            attach_effects: Vec::new(),
            delay: 0,
            remove_effects_skip_next: false,
            remove_effects_target: Vec::new(),
            remove_effects_target_marks: Vec::new(),
            remove_effects_source: Vec::new(),
            remove_effects_source_marks: Vec::new(),
            remove_effects_initial_source: Vec::new(),
            remove_effects_initial_source_marks: Vec::new(),
        }
    }
}

impl KratosAeTrace {
    fn read(&self, section: &IniSection) -> Self {
        let title = "Trace.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let from = section.read_string_with(
            &format!("{title}From"),
            NAME_CAP,
            self.from,
            |_prior, raw| KratosAeCopyFrom::parse(raw),
        );
        let watch = self.watch.read(section, title);
        let attach_to = section.read_string_with(
            &format!("{title}AttachTo"),
            NAME_CAP,
            self.attach_to,
            |_prior, raw| KratosAeCopyAttachTo::parse(raw, false),
        );
        let attach_from = section.read_string_with(
            &format!("{title}AttachFrom"),
            NAME_CAP,
            self.attach_from,
            |_prior, raw| KratosAeCopyAttachFrom::parse(raw),
        );
        let attach_effects = read_effect_list(
            section,
            &format!("{title}AttachEffects"),
            &self.attach_effects,
        );
        Self {
            activation,
            from,
            watch,
            attach_to,
            attach_from,
            discard_on_initial_source_dead: section.read_bool(
                &format!("{title}DiscardOnInitialSourceDead"),
                self.discard_on_initial_source_dead,
            ),
            attach_effects,
            delay: section.read_int(&format!("{title}Delay"), self.delay),
            remove_effects_skip_next: section.read_bool(
                &format!("{title}RemoveEffectsSkipNext"),
                self.remove_effects_skip_next,
            ),
            remove_effects_target: read_effect_list(
                section,
                &format!("{title}RemoveEffectsTarget"),
                &self.remove_effects_target,
            ),
            remove_effects_target_marks: read_effect_list(
                section,
                &format!("{title}RemoveEffectsTargetMarks"),
                &self.remove_effects_target_marks,
            ),
            remove_effects_source: read_effect_list(
                section,
                &format!("{title}RemoveEffectsSource"),
                &self.remove_effects_source,
            ),
            remove_effects_source_marks: read_effect_list(
                section,
                &format!("{title}RemoveEffectsSourceMarks"),
                &self.remove_effects_source_marks,
            ),
            remove_effects_initial_source: read_effect_list(
                section,
                &format!("{title}RemoveEffectsInitialSource"),
                &self.remove_effects_initial_source,
            ),
            remove_effects_initial_source_marks: read_effect_list(
                section,
                &format!("{title}RemoveEffectsInitialSourceMarks"),
                &self.remove_effects_initial_source_marks,
            ),
        }
    }
}

/// `VampireData` (`VampireData.h`): heals the attacker for a share of the
/// real damage dealt to this object.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeVampire {
    pub activation: KratosAeActivation,
    pub chance: f64,
    pub percent: f64,
}

impl Default for KratosAeVampire {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            chance: 1.0,
            percent: 0.0,
        }
    }
}

impl KratosAeVampire {
    pub fn enabled(&self) -> bool {
        self.chance > 0.0 && self.percent != 0.0
    }

    fn read(&self, section: &IniSection) -> Self {
        let title = "Vampire.";
        Self {
            activation: KratosAeActivation::read(section, title, &self.activation),
            chance: section.read_double(&format!("{title}Chance"), self.chance),
            percent: section.read_double(&format!("{title}Percent"), self.percent),
        }
    }
}

/// `BodySpinData` (`BodySpinData.h`): spins the body heading every frame.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeBodySpin {
    pub speed: i32,
    pub sweep_period: i32,
}

impl Default for KratosAeBodySpin {
    fn default() -> Self {
        Self {
            speed: 0,
            sweep_period: 0,
        }
    }
}

impl KratosAeBodySpin {
    pub fn enabled(&self) -> bool {
        self.speed != 0 || self.sweep_period > 0
    }

    fn read(&self, section: &IniSection) -> Self {
        let title = "BodySpin.";
        Self {
            speed: section.read_int(&format!("{title}Speed"), self.speed),
            sweep_period: section.read_int(&format!("{title}SweepPeriod"), self.sweep_period),
        }
    }
}

/// `DamageReactionData` (`DamageReactionData.h`): legacy damage response
/// segments (evasion, reduce, fortitude, prevent).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum KratosAeDamageReactionMode {
    #[default]
    None,
    Evasion,
    Reduce,
    Fortitude,
    Prevent,
}

impl KratosAeDamageReactionMode {
    fn parse(raw: &str) -> Self {
        match raw.trim().chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('E') => Self::Evasion,
            Some('R') => Self::Reduce,
            Some('F') => Self::Fortitude,
            Some('P') => Self::Prevent,
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum KratosAeDodgeStack {
    #[default]
    Add,
    Mul,
}

impl KratosAeDodgeStack {
    fn parse(raw: &str) -> Self {
        match raw.trim().chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('M') => Self::Mul,
            _ => Self::Add,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum KratosAeFortitudeCompare {
    Eq,
    Ne,
    #[default]
    Gt,
    Lt,
    Ge,
    Le,
}

impl KratosAeFortitudeCompare {
    fn parse(raw: &str) -> Option<Self> {
        let mut chars = raw.trim().chars();
        let first = chars.next()?.to_ascii_uppercase();
        let second = chars.next().map(|c| c.to_ascii_uppercase());
        match (first, second) {
            ('E', Some('Q')) => Some(Self::Eq),
            ('N', Some('E')) => Some(Self::Ne),
            ('G', Some('T')) => Some(Self::Gt),
            ('L', Some('T')) => Some(Self::Lt),
            ('G', Some('E')) => Some(Self::Ge),
            ('L', Some('E')) => Some(Self::Le),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum KratosAeFortitudeAction {
    None,
    #[default]
    Set,
    Discard,
}

impl KratosAeFortitudeAction {
    fn parse(raw: &str) -> Self {
        match raw.trim().chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('N') => Self::None,
            Some('D') => Self::Discard,
            _ => Self::Set,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeDamageReaction {
    pub activation: KratosAeActivation,
    pub mode: KratosAeDamageReactionMode,
    pub chance: f64,
    pub delay: i32,
    pub active_once: bool,
    pub triggered_times: i32,
    pub reset_times: bool,
    pub elite_data: Option<Box<KratosAeDamageReaction>>,
    pub triggered_attach_effects: Vec<String>,
    pub triggered_attach_chances: Vec<f64>,
    pub triggered_attach_from_attacker: bool,
    pub only_reaction_warheads: Vec<String>,
    pub not_reaction_warheads: Vec<String>,
    pub anim: String,
    pub anim_flh: [i32; 3],
    pub anim_delay: i32,
    pub reduce_percent: f64,
    pub max_damage: i32,
    pub action_text: bool,
    pub text_style: i32,
    pub custom_text: String,
    pub custom_shp: String,
    pub custom_shp_index: i32,
}

impl Default for KratosAeDamageReaction {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            mode: KratosAeDamageReactionMode::None,
            chance: 0.0,
            delay: 0,
            active_once: false,
            triggered_times: -1,
            reset_times: false,
            elite_data: None,
            triggered_attach_effects: Vec::new(),
            triggered_attach_chances: Vec::new(),
            triggered_attach_from_attacker: false,
            only_reaction_warheads: Vec::new(),
            not_reaction_warheads: Vec::new(),
            anim: String::new(),
            anim_flh: [0; 3],
            anim_delay: 0,
            reduce_percent: 1.0,
            max_damage: 10,
            action_text: true,
            text_style: 0,
            custom_text: String::new(),
            custom_shp: String::new(),
            custom_shp_index: 0,
        }
    }
}

impl KratosAeDamageReaction {
    /// Whether the normal or elite entity actually has a mode and chance.
    pub fn enabled(&self) -> bool {
        self.entity_enabled()
            || self
                .elite_data
                .as_deref()
                .is_some_and(KratosAeDamageReaction::entity_enabled)
    }

    pub fn entity_enabled(&self) -> bool {
        self.chance > 0.0 && self.mode != KratosAeDamageReactionMode::None
    }

    fn read(&self, section: &IniSection) -> Self {
        let base = self.read_title(section, "DamageReaction.");
        let mut elite = base.clone();
        let elite_override = Self::default().read_title(section, "DamageReaction.Elite");
        if elite_override.entity_enabled() {
            elite = elite_override;
        }
        let mut result = base;
        result.elite_data = if elite.entity_enabled() {
            Some(Box::new(elite))
        } else {
            None
        };
        result
    }

    fn read_title(&self, section: &IniSection, title: &str) -> Self {
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let mode = section.read_string_with(
            &format!("{title}Mode"),
            NAME_CAP,
            self.mode,
            |_prior, raw| KratosAeDamageReactionMode::parse(raw),
        );
        let triggered_attach_effects = read_effect_list(
            section,
            &format!("{title}TriggeredAttachEffects"),
            &self.triggered_attach_effects,
        );
        let triggered_attach_chances = read_chance_list(
            section,
            &format!("{title}TriggeredAttachEffectChances"),
            &self.triggered_attach_chances,
        );
        let only_reaction_warheads = read_effect_list(
            section,
            &format!("{title}OnlyReactionWarheads"),
            &self.only_reaction_warheads,
        );
        let not_reaction_warheads = read_effect_list(
            section,
            &format!("{title}NotReactionWarheads"),
            &self.not_reaction_warheads,
        );
        Self {
            activation,
            mode,
            chance: section.read_double(&format!("{title}Chance"), self.chance),
            delay: section.read_int(&format!("{title}Delay"), self.delay),
            active_once: section.read_bool(&format!("{title}ActiveOnce"), self.active_once),
            triggered_times: section
                .read_int(&format!("{title}TriggeredTimes"), self.triggered_times),
            reset_times: section.read_bool(&format!("{title}ResetTimes"), self.reset_times),
            elite_data: None,
            triggered_attach_effects,
            triggered_attach_chances,
            triggered_attach_from_attacker: section.read_bool(
                &format!("{title}TriggeredAttachEffectsFromAttacker"),
                self.triggered_attach_from_attacker,
            ),
            only_reaction_warheads,
            not_reaction_warheads,
            anim: section.read_string(&format!("{title}Anim"), &self.anim, NAME_CAP),
            anim_flh: section.read_coord3(&format!("{title}AnimFLH"), self.anim_flh),
            anim_delay: section.read_int(&format!("{title}AnimDelay"), self.anim_delay),
            reduce_percent: section
                .read_double(&format!("{title}ReducePercent"), self.reduce_percent),
            max_damage: section.read_int(&format!("{title}FortitudeMax"), self.max_damage),
            action_text: section.read_bool(&format!("{title}ActionText"), self.action_text),
            text_style: section.read_int(&format!("{title}ActionTextStyle"), self.text_style),
            custom_text: section.read_string(
                &format!("{title}ActionTextCustom"),
                &self.custom_text,
                LIST_CAP,
            ),
            custom_shp: section.read_string(
                &format!("{title}ActionTextSHP"),
                &self.custom_shp,
                NAME_CAP,
            ),
            custom_shp_index: section
                .read_int(&format!("{title}ActionTextSHPIndex"), self.custom_shp_index),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeDamageControlEntity {
    pub enabled: bool,
    pub mode: KratosAeDamageReactionMode,
    pub priority: i32,
    pub dodge_rate: f64,
    pub dodge_stack: KratosAeDodgeStack,
    pub damage_value: i32,
    pub fortitude_compare: KratosAeFortitudeCompare,
    pub fortitude_action: KratosAeFortitudeAction,
    pub fortitude_target: i32,
    pub i_must_regroup_my_forces: bool,
    pub chance: f64,
    pub delay: i32,
    pub active_once: bool,
    pub triggered_times: i32,
    pub reset_times: bool,
    pub infinite_times_per_frame: bool,
    pub infinite_attach_per_frame: bool,
    pub triggered_attach_effects: Vec<String>,
    pub triggered_attach_chances: Vec<f64>,
    pub triggered_attach_from_attacker: bool,
    pub only_reaction_warheads: Vec<String>,
    pub not_reaction_warheads: Vec<String>,
    pub anim: String,
    pub anim_flh: [i32; 3],
    pub anim_delay: i32,
}

impl Default for KratosAeDamageControlEntity {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: KratosAeDamageReactionMode::None,
            priority: 0,
            dodge_rate: 0.0,
            dodge_stack: KratosAeDodgeStack::Add,
            damage_value: 0,
            fortitude_compare: KratosAeFortitudeCompare::Gt,
            fortitude_action: KratosAeFortitudeAction::Set,
            fortitude_target: 0,
            i_must_regroup_my_forces: false,
            chance: 1.0,
            delay: 0,
            active_once: false,
            triggered_times: -1,
            reset_times: false,
            infinite_times_per_frame: true,
            infinite_attach_per_frame: true,
            triggered_attach_effects: Vec::new(),
            triggered_attach_chances: Vec::new(),
            triggered_attach_from_attacker: false,
            only_reaction_warheads: Vec::new(),
            not_reaction_warheads: Vec::new(),
            anim: String::new(),
            anim_flh: [0; 3],
            anim_delay: 0,
        }
    }
}

impl KratosAeDamageControlEntity {
    fn read(&self, section: &IniSection, title: &str) -> Self {
        let mode = section.read_string_with(
            &format!("{title}Mode"),
            NAME_CAP,
            self.mode,
            |_prior, raw| KratosAeDamageReactionMode::parse(raw),
        );
        if mode == KratosAeDamageReactionMode::None {
            return Self {
                enabled: false,
                mode,
                ..self.clone()
            };
        }
        let priority = section
            .read_int(&format!("{title}Priority"), self.priority)
            .max(0);
        let mut dodge_rate = self.dodge_rate;
        let mut damage_value = self.damage_value;
        if mode == KratosAeDamageReactionMode::Evasion {
            dodge_rate = section.read_double(&format!("{title}Value"), dodge_rate);
        } else {
            damage_value = section.read_int(&format!("{title}Value"), damage_value);
        }
        let fortitude_target = section.read_int(&format!("{title}FortitudeTarget"), damage_value);
        let enabled = section.read_bool(&format!("{title}Enable"), true);
        let triggered_attach_effects = read_effect_list(
            section,
            &format!("{title}TriggeredAttachEffects"),
            &self.triggered_attach_effects,
        );
        let triggered_attach_chances = read_chance_list(
            section,
            &format!("{title}TriggeredAttachEffectChances"),
            &self.triggered_attach_chances,
        );
        let only_reaction_warheads = read_effect_list(
            section,
            &format!("{title}OnlyReactionWarheads"),
            &self.only_reaction_warheads,
        );
        let not_reaction_warheads = read_effect_list(
            section,
            &format!("{title}NotReactionWarheads"),
            &self.not_reaction_warheads,
        );
        let dodge_stack = section.read_string_with(
            &format!("{title}DodgeStack"),
            NAME_CAP,
            self.dodge_stack,
            |_prior, raw| KratosAeDodgeStack::parse(raw),
        );
        let fortitude_compare = section.read_string_with(
            &format!("{title}FortitudeCompare"),
            NAME_CAP,
            self.fortitude_compare,
            |prior, raw| KratosAeFortitudeCompare::parse(raw).unwrap_or(prior),
        );
        let fortitude_action = section.read_string_with(
            &format!("{title}FortitudeAction"),
            NAME_CAP,
            self.fortitude_action,
            |_prior, raw| KratosAeFortitudeAction::parse(raw),
        );
        Self {
            enabled,
            mode,
            priority,
            dodge_rate,
            dodge_stack,
            damage_value,
            fortitude_compare,
            fortitude_action,
            fortitude_target,
            i_must_regroup_my_forces: section.read_bool(
                &format!("{title}IMustRegroupMyForces"),
                self.i_must_regroup_my_forces,
            ),
            chance: section.read_double(&format!("{title}Chance"), self.chance),
            delay: section.read_int(&format!("{title}Delay"), self.delay),
            active_once: section.read_bool(&format!("{title}ActiveOnce"), self.active_once),
            triggered_times: section
                .read_int(&format!("{title}TriggeredTimes"), self.triggered_times),
            reset_times: section.read_bool(&format!("{title}ResetTimes"), self.reset_times),
            infinite_times_per_frame: section.read_bool(
                &format!("{title}InfiniteTimesPerFrame"),
                self.infinite_times_per_frame,
            ),
            infinite_attach_per_frame: section.read_bool(
                &format!("{title}InfiniteAttachPerFrame"),
                self.infinite_attach_per_frame,
            ),
            triggered_attach_effects,
            triggered_attach_chances,
            triggered_attach_from_attacker: section.read_bool(
                &format!("{title}TriggeredAttachEffectsFromAttacker"),
                self.triggered_attach_from_attacker,
            ),
            only_reaction_warheads,
            not_reaction_warheads,
            anim: section.read_string(&format!("{title}Anim"), &self.anim, NAME_CAP),
            anim_flh: section.read_coord3(&format!("{title}AnimFLH"), self.anim_flh),
            anim_delay: section.read_int(&format!("{title}AnimDelay"), self.anim_delay),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeDamageControl {
    pub activation: KratosAeActivation,
    pub data: KratosAeDamageControlEntity,
    pub elite_data: KratosAeDamageControlEntity,
}

impl Default for KratosAeDamageControl {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            data: KratosAeDamageControlEntity::default(),
            elite_data: KratosAeDamageControlEntity::default(),
        }
    }
}

impl KratosAeDamageControl {
    pub fn enabled(&self) -> bool {
        self.data.enabled || self.elite_data.enabled
    }

    fn read(&self, section: &IniSection) -> Self {
        let title = "DamageControl.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let data = self.data.read(section, title);
        let mut elite_data = self.elite_data.read(section, &format!("{title}Elite"));
        if data.enabled {
            if !elite_data.enabled {
                elite_data = data.clone();
            }
        } else if !elite_data.enabled {
            elite_data = data.clone();
        }
        Self {
            activation,
            data,
            elite_data,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeRevenge {
    pub activation: KratosAeActivation,
    pub chance: f64,
    pub types: Vec<String>,
    pub weapon_index: i32,
    pub attach_effects: Vec<String>,
    pub attach_chances: Vec<f64>,
    pub damage_self_percent: f64,
    pub damage_enemy_percent: f64,
    pub damage_source_percent: f64,
    pub fire_flh: [i32; 3],
    pub is_on_turret: bool,
    pub is_on_target: bool,
    pub realtime: bool,
    pub from_source: bool,
    pub to_source: bool,
    pub active_once: bool,
    pub only_reaction_warheads: Vec<String>,
    pub not_reaction_warheads: Vec<String>,
    pub triggered_times: i32,
}

impl Default for KratosAeRevenge {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            chance: 1.0,
            types: Vec::new(),
            weapon_index: -1,
            attach_effects: Vec::new(),
            attach_chances: Vec::new(),
            damage_self_percent: 1.0,
            damage_enemy_percent: 0.0,
            damage_source_percent: 0.0,
            fire_flh: [0; 3],
            is_on_turret: true,
            is_on_target: false,
            realtime: false,
            from_source: false,
            to_source: false,
            active_once: false,
            only_reaction_warheads: Vec::new(),
            not_reaction_warheads: Vec::new(),
            triggered_times: -1,
        }
    }
}

impl KratosAeRevenge {
    pub fn enabled(&self) -> bool {
        self.chance > 0.0
            && (!self.types.is_empty()
                || self.weapon_index > -1
                || !self.attach_effects.is_empty()
                || self.damage_self_percent != 1.0
                || self.damage_enemy_percent != 0.0
                || self.damage_source_percent != 0.0)
    }

    fn read(&self, section: &IniSection) -> Self {
        let title = "Revenge.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let types = read_effect_list(section, &format!("{title}Types"), &self.types);
        let attach_effects = read_effect_list(
            section,
            &format!("{title}AttachEffects"),
            &self.attach_effects,
        );
        let attach_chances = read_chance_list(
            section,
            &format!("{title}AttachChances"),
            &self.attach_chances,
        );
        let only_reaction_warheads = read_effect_list(
            section,
            &format!("{title}OnlyReactionWarheads"),
            &self.only_reaction_warheads,
        );
        let not_reaction_warheads = read_effect_list(
            section,
            &format!("{title}NotReactionWarheads"),
            &self.not_reaction_warheads,
        );
        Self {
            activation,
            chance: section.read_double(&format!("{title}Chance"), self.chance),
            types,
            weapon_index: section.read_int(&format!("{title}WeaponIndex"), self.weapon_index),
            attach_effects,
            attach_chances,
            damage_self_percent: section.read_double(
                &format!("{title}DamageSelfPercent"),
                self.damage_self_percent,
            ),
            damage_enemy_percent: section.read_double(
                &format!("{title}DamageEnemyPercent"),
                self.damage_enemy_percent,
            ),
            damage_source_percent: section.read_double(
                &format!("{title}DamageSourcePercent"),
                self.damage_source_percent,
            ),
            fire_flh: section.read_coord3(&format!("{title}FireFLH"), self.fire_flh),
            is_on_turret: section.read_bool(&format!("{title}IsOnTurret"), self.is_on_turret),
            is_on_target: section.read_bool(&format!("{title}IsOnTarget"), self.is_on_target),
            realtime: section.read_bool(&format!("{title}Realtime"), self.realtime),
            from_source: section.read_bool(&format!("{title}FromSource"), self.from_source),
            to_source: section.read_bool(&format!("{title}ToSource"), self.to_source),
            active_once: section.read_bool(&format!("{title}ActiveOnce"), self.active_once),
            only_reaction_warheads,
            not_reaction_warheads,
            triggered_times: section
                .read_int(&format!("{title}TriggeredTimes"), self.triggered_times),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeTurretSpin {
    pub activation: KratosAeActivation,
    pub speed: i32,
    pub sweep_period: i32,
}

impl Default for KratosAeTurretSpin {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            speed: 0,
            sweep_period: 0,
        }
    }
}

impl KratosAeTurretSpin {
    pub fn enabled(&self) -> bool {
        self.speed != 0 || self.sweep_period > 0
    }

    fn read(&self, section: &IniSection) -> Self {
        let title = "TurretSpin.";
        Self {
            activation: KratosAeActivation::read(section, title, &self.activation),
            speed: section.read_int(&format!("{title}Speed"), self.speed),
            sweep_period: section.read_int(&format!("{title}SweepPeriod"), self.sweep_period),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeBroadcastData {
    pub enabled: bool,
    pub types: Vec<String>,
    pub attach_chances: Vec<f64>,
    pub get_types: Vec<String>,
    pub get_chances: Vec<f64>,
    pub rate: i32,
    pub range_min: f64,
    pub range_max: f64,
    pub full_airspace: bool,
}

impl Default for KratosAeBroadcastData {
    fn default() -> Self {
        Self {
            enabled: false,
            types: Vec::new(),
            attach_chances: Vec::new(),
            get_types: Vec::new(),
            get_chances: Vec::new(),
            rate: 15,
            range_min: 0.0,
            range_max: -1.0,
            full_airspace: false,
        }
    }
}

impl KratosAeBroadcastData {
    fn read(&self, section: &IniSection, title: &str) -> Self {
        let types = read_effect_list(section, &format!("{title}Types"), &self.types);
        let attach_chances = read_chance_list(
            section,
            &format!("{title}AttachChances"),
            &self.attach_chances,
        );
        let get_types = read_effect_list(section, &format!("{title}GetTypes"), &self.get_types);
        let get_chances =
            read_chance_list(section, &format!("{title}GetChances"), &self.get_chances);
        let rate = section.read_int(&format!("{title}Rate"), self.rate);
        let range_min = section.read_double(&format!("{title}RangeMin"), self.range_min);
        let range_max = section.read_double(&format!("{title}RangeMax"), self.range_max);
        let full_airspace = section.read_bool(&format!("{title}FullAirspace"), self.full_airspace);
        Self {
            enabled: (!types.is_empty() || !get_types.is_empty()) && range_max != 0.0,
            types,
            attach_chances,
            get_types,
            get_chances,
            rate,
            range_min,
            range_max,
            full_airspace,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeBroadcast {
    pub activation: KratosAeActivation,
    pub data: KratosAeBroadcastData,
    pub elite_data: KratosAeBroadcastData,
    pub max_attach_techno: i32,
    pub max_attach_bullet: i32,
}

impl Default for KratosAeBroadcast {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            data: KratosAeBroadcastData::default(),
            elite_data: KratosAeBroadcastData::default(),
            max_attach_techno: -1,
            max_attach_bullet: -1,
        }
    }
}

impl KratosAeBroadcast {
    pub fn enabled(&self) -> bool {
        self.data.enabled || self.elite_data.enabled
    }

    fn read(&self, section: &IniSection) -> Self {
        let title = "Broadcast.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let base = self.data.read(section, title);
        let elite = self.elite_data.read(section, &format!("{title}Elite"));
        let data = if base.enabled {
            base
        } else {
            self.data.clone()
        };
        let elite_data = if elite.enabled { elite } else { data.clone() };
        Self {
            activation,
            data,
            elite_data,
            max_attach_techno: section
                .read_int(&format!("{title}MaxAttachTechno"), self.max_attach_techno),
            max_attach_bullet: section
                .read_int(&format!("{title}MaxAttachBullet"), self.max_attach_bullet),
        }
    }
}

/// Level-two modules whose gameplay owner is still being wired. Their keys
/// are parsed here so a section never silently drops a configured module.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeResidualModules {
    pub transform: KratosAeTransform,
    pub teleport: KratosAeTeleport,
    pub gift_box: KratosAeGiftBox,
    pub host: KratosAeGiftBox,
    pub destroy_anim: KratosAeDestroyAnim,
    pub info: KratosAeInfo,
    pub attack_beacon: KratosAeAttackBeacon,
    pub fire_super: KratosAeFireSuper,
    pub auto_weapon: KratosAeAutoWeapon,
    pub extra_fire: KratosAeExtraFire,
    pub stand: KratosAeStand,
    pub pump: KratosAePump,
    pub scatter: KratosAeScatter,
    pub ecm: KratosAeEcm,
    pub anti_bullet: KratosAeAntiBullet,
    pub black_hole: KratosAeBlackHole,
    pub vector_enabled: bool,
}

impl KratosAeResidualModules {
    pub fn enabled(&self) -> bool {
        self.transform.enabled
            || self.teleport.enabled
            || self.gift_box.enabled
            || self.host.enabled
            || self.destroy_anim.enabled
            || self.info.enabled
            || self.attack_beacon.enabled
            || self.fire_super.enabled
            || self.auto_weapon.enabled
            || self.extra_fire.enabled
            || self.stand.enabled
            || self.pump.enabled
            || self.scatter.enabled
            || self.ecm.enabled
            || self.anti_bullet.enabled
            || self.black_hole.enabled
            || self.vector_enabled
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeTransform {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub transform_to: String,
}

impl KratosAeTransform {
    fn read(&self, section: &IniSection) -> Self {
        let activation = KratosAeActivation::read(section, "Transform.", &self.activation);
        let transform_to = section.read_string("Transform.Type", &self.transform_to, NAME_CAP);
        Self {
            activation,
            enabled: !transform_to.is_empty(),
            transform_to,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeTeleport {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub mode: String,
    pub offset: [i32; 3],
    pub is_on_target: bool,
    pub is_on_turret: bool,
    pub move_to: [i32; 3],
    pub move_forward: bool,
    pub clear_target: bool,
    pub freezing_in_air: bool,
    pub super_teleport: bool,
    pub delay: i32,
    pub range_min: f64,
    pub range_max: f64,
    pub distance: f64,
}

impl Default for KratosAeTeleport {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            enabled: false,
            mode: String::new(),
            offset: [0; 3],
            is_on_target: false,
            is_on_turret: false,
            move_to: [0; 3],
            move_forward: false,
            clear_target: false,
            freezing_in_air: false,
            super_teleport: false,
            delay: 0,
            range_min: 0.0,
            range_max: -1.0,
            distance: 0.0,
        }
    }
}

impl KratosAeTeleport {
    fn read(&self, section: &IniSection) -> Self {
        let title = "Teleport.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let mode = section.read_string(&format!("{title}Mode"), &self.mode, NAME_CAP);
        let offset = section.read_coord3(&format!("{title}Offset"), self.offset);
        let move_to = section.read_coord3(&format!("{title}MoveTo"), self.move_to);
        let range_min = section.read_double(&format!("{title}RangeMin"), self.range_min);
        let range_max = section.read_double(&format!("{title}RangeMax"), self.range_max);
        let distance = section.read_double(&format!("{title}Distance"), self.distance);
        let enabled = activation.enabled
            || section.read_bool(&format!("{title}Enable"), false)
            || !mode.is_empty()
            || offset != [0; 3]
            || move_to != [0; 3]
            || range_max != 0.0
            || distance != 0.0;
        Self {
            activation,
            enabled,
            mode,
            offset,
            is_on_target: section.read_bool(&format!("{title}IsOnTarget"), self.is_on_target),
            is_on_turret: section.read_bool(&format!("{title}IsOnTurret"), self.is_on_turret),
            move_to,
            move_forward: section.read_bool(&format!("{title}MoveForward"), self.move_forward),
            clear_target: section.read_bool(&format!("{title}ClearTarget"), self.clear_target),
            freezing_in_air: section
                .read_bool(&format!("{title}FreezingInAir"), self.freezing_in_air),
            super_teleport: section
                .read_bool(&format!("{title}SuperTeleport"), self.super_teleport),
            delay: section.read_int(&format!("{title}Delay"), self.delay),
            range_min,
            range_max,
            distance,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeGiftEntity {
    pub enabled: bool,
    pub dynamic: bool,
    pub dynamic_from_source: bool,
    pub gifts: Vec<String>,
    pub nums: Vec<i32>,
    pub chances: Vec<f64>,
    pub random_type: bool,
    pub random_weights: Vec<i32>,
    pub delay: i32,
    pub random_delay: [i32; 2],
}

impl Default for KratosAeGiftEntity {
    fn default() -> Self {
        Self {
            enabled: false,
            dynamic: false,
            dynamic_from_source: false,
            gifts: Vec::new(),
            nums: Vec::new(),
            chances: Vec::new(),
            random_type: false,
            random_weights: Vec::new(),
            delay: 0,
            random_delay: [0, 0],
        }
    }
}

/// Borrowed view of either the base `GiftBoxEntity` or its `EliteData`.
pub struct KratosAeGiftView<'a> {
    pub enabled: bool,
    pub dynamic: bool,
    pub dynamic_from_source: bool,
    pub gifts: &'a [String],
    pub nums: &'a [i32],
    pub chances: &'a [f64],
    pub random_type: bool,
    pub random_weights: &'a [i32],
    pub delay: i32,
    pub random_delay: [i32; 2],
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeGiftBox {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub title: String,
    pub dynamic: bool,
    pub dynamic_from_source: bool,
    pub gifts: Vec<String>,
    pub nums: Vec<i32>,
    pub chances: Vec<f64>,
    pub random_type: bool,
    pub random_weights: Vec<i32>,
    pub delay: i32,
    pub random_delay: [i32; 2],
    pub elite: KratosAeGiftEntity,
    pub remove: bool,
    pub destroy: bool,
    pub real_coords: bool,
    pub random_range: i32,
    pub empty_cell: bool,
    pub open_when_destroyed: bool,
    pub open_when_health_percent: bool,
    pub open_health_percent: f64,
    pub only_open_when_marks: Vec<String>,
    pub is_transform: bool,
    pub inherit_health: bool,
    pub health_percent: f64,
    pub health_number: i32,
    pub inherit_health_number: bool,
    pub inherit_target: bool,
    pub inherit_experience: bool,
    pub inherit_passenger: bool,
    pub inherit_rof: bool,
    pub inherit_ammo: bool,
    pub inherit_ae: bool,
    pub force_mission: String,
    pub remove_effects: Vec<String>,
    pub attach_effects: Vec<String>,
    pub attach_chances: Vec<f64>,
}

impl Default for KratosAeGiftBox {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            enabled: false,
            title: String::new(),
            dynamic: false,
            dynamic_from_source: false,
            gifts: Vec::new(),
            nums: Vec::new(),
            chances: Vec::new(),
            random_type: false,
            random_weights: Vec::new(),
            delay: 0,
            random_delay: [0, 0],
            elite: KratosAeGiftEntity::default(),
            remove: true,
            destroy: false,
            real_coords: false,
            random_range: 0,
            empty_cell: false,
            open_when_destroyed: false,
            open_when_health_percent: false,
            open_health_percent: 0.0,
            only_open_when_marks: Vec::new(),
            is_transform: false,
            inherit_health: false,
            health_percent: 1.0,
            health_number: 0,
            inherit_health_number: false,
            inherit_target: true,
            inherit_experience: true,
            inherit_passenger: false,
            inherit_rof: false,
            inherit_ammo: false,
            inherit_ae: false,
            force_mission: String::new(),
            remove_effects: Vec::new(),
            attach_effects: Vec::new(),
            attach_chances: Vec::new(),
        }
    }
}

impl KratosAeGiftBox {
    fn read(&self, section: &IniSection, title: &str) -> Self {
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let dynamic = section.read_bool(&format!("{title}Dynamic"), self.dynamic);
        let dynamic_from_source = section.read_bool(
            &format!("{title}DynamicFromSource"),
            self.dynamic_from_source,
        );
        let gifts = section
            .read_list(&format!("{title}Types"), LIST_CAP)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_else(|| self.gifts.clone());
        let nums = section
            .read_int_list(&format!("{title}Nums"))
            .unwrap_or_else(|| self.nums.clone());
        let chances = read_chance_list(section, &format!("{title}Chances"), &self.chances);
        let random_weights = section
            .read_int_list(&format!("{title}RandomWeights"))
            .unwrap_or_else(|| self.random_weights.clone());
        let open_health_percent = section.read_double(
            &format!("{title}OpenWhenHealthPercent"),
            self.open_health_percent,
        );
        let is_transform = section.read_bool(&format!("{title}IsTransform"), self.is_transform);
        let health_number = section.read_int(&format!("{title}HealthNumber"), self.health_number);
        let inherit_health_number = section.read_bool(
            &format!("{title}InheritHealthNumber"),
            self.inherit_health_number,
        );
        let mut health_percent =
            section.read_double(&format!("{title}HealthPercent"), self.health_percent);
        let mut inherit_health;
        if health_percent <= 0.0 {
            health_percent = 1.0;
            inherit_health = true;
        } else {
            health_percent = health_percent.min(1.0);
            inherit_health = false;
        }
        if health_number > 0 || inherit_health_number {
            inherit_health = true;
        }
        let is_host = title.eq_ignore_ascii_case("Host.");
        let default_random_range = if is_host { 1 } else { self.random_range };
        let enabled = !gifts.is_empty() || dynamic || dynamic_from_source;
        let mut value = Self {
            activation,
            enabled,
            title: title.to_owned(),
            dynamic,
            dynamic_from_source,
            gifts,
            nums,
            chances,
            random_type: section.read_bool(&format!("{title}RandomType"), self.random_type),
            random_weights,
            delay: section.read_int(&format!("{title}Delay"), self.delay),
            random_delay: read_minmax(section, &format!("{title}RandomDelay"), self.random_delay),
            elite: KratosAeGiftEntity::default(),
            remove: section.read_bool(&format!("{title}Remove"), self.remove),
            destroy: section.read_bool(&format!("{title}Explodes"), self.destroy),
            real_coords: section.read_bool(&format!("{title}RealCoords"), self.real_coords),
            random_range: section.read_int(&format!("{title}RandomRange"), default_random_range),
            empty_cell: section.read_bool(&format!("{title}RandomToEmptyCell"), self.empty_cell),
            open_when_destroyed: section.read_bool(
                &format!("{title}OpenWhenDestroyed"),
                self.open_when_destroyed,
            ),
            open_when_health_percent: open_health_percent > 0.0 && open_health_percent < 1.0,
            open_health_percent,
            only_open_when_marks: section
                .read_list(&format!("{title}OnlyOpenWhenMarks"), LIST_CAP)
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_else(|| self.only_open_when_marks.clone()),
            is_transform,
            inherit_health,
            health_percent,
            health_number,
            inherit_health_number,
            inherit_target: section
                .read_bool(&format!("{title}InheritTarget"), self.inherit_target),
            inherit_experience: section.read_bool(
                &format!("{title}InheritExp"),
                section.read_bool(
                    &format!("{title}InheritExperience"),
                    self.inherit_experience,
                ),
            ),
            inherit_passenger: section
                .read_bool(&format!("{title}InheritPassenger"), self.inherit_passenger),
            inherit_rof: section.read_bool(&format!("{title}InheritROF"), self.inherit_rof),
            inherit_ammo: section.read_bool(&format!("{title}InheritAmmo"), self.inherit_ammo),
            inherit_ae: section.read_bool(&format!("{title}InheritAE"), self.inherit_ae),
            force_mission: section.read_string(
                &format!("{title}ForceMission"),
                &self.force_mission,
                NAME_CAP,
            ),
            remove_effects: section
                .read_list(&format!("{title}RemoveEffects"), LIST_CAP)
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_else(|| self.remove_effects.clone()),
            attach_effects: section
                .read_list(&format!("{title}AttachEffects"), LIST_CAP)
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_else(|| self.attach_effects.clone()),
            attach_chances: read_chance_list(
                section,
                &format!("{title}AttachChances"),
                &self.attach_chances,
            ),
        };
        // `GiftBoxData::Read` seeds `EliteData` from `Data` and then re-reads
        // it under `title + "Elite"` (e.g. `GiftBox.EliteTypes`).
        let elite_title = format!("{title}Elite");
        let elite_dynamic = section.read_bool(&format!("{elite_title}Dynamic"), value.dynamic);
        let elite_dynamic_from_source = section.read_bool(
            &format!("{elite_title}DynamicFromSource"),
            value.dynamic_from_source,
        );
        let elite_gifts = section
            .read_list(&format!("{elite_title}Types"), LIST_CAP)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_else(|| value.gifts.clone());
        let elite_nums = section
            .read_int_list(&format!("{elite_title}Nums"))
            .unwrap_or_else(|| value.nums.clone());
        let elite_chances =
            read_chance_list(section, &format!("{elite_title}Chances"), &value.chances);
        let elite_random_weights = section
            .read_int_list(&format!("{elite_title}RandomWeights"))
            .unwrap_or_else(|| value.random_weights.clone());
        let elite_random_type =
            section.read_bool(&format!("{elite_title}RandomType"), value.random_type);
        let elite_delay = section.read_int(&format!("{elite_title}Delay"), value.delay);
        let elite_random_delay = read_minmax(
            section,
            &format!("{elite_title}RandomDelay"),
            value.random_delay,
        );
        let base_enabled = !value.gifts.is_empty() || value.dynamic || value.dynamic_from_source;
        let elite_enabled = !elite_gifts.is_empty() || elite_dynamic || elite_dynamic_from_source;
        value.enabled = base_enabled || elite_enabled;
        value.elite = KratosAeGiftEntity {
            enabled: elite_enabled,
            dynamic: elite_dynamic,
            dynamic_from_source: elite_dynamic_from_source,
            gifts: elite_gifts,
            nums: elite_nums,
            chances: elite_chances,
            random_type: elite_random_type,
            random_weights: elite_random_weights,
            delay: elite_delay,
            random_delay: elite_random_delay,
        };
        if value.is_transform {
            value.remove = true;
            value.destroy = false;
            value.open_when_destroyed = false;
            value.open_when_health_percent = false;
            value.health_percent = 1.0;
            value.inherit_health = true;
            value.inherit_target = true;
            value.inherit_experience = true;
            value.inherit_passenger = true;
            value.inherit_rof = true;
            value.inherit_ammo = true;
            value.inherit_ae = true;
        }
        if is_host && !value.is_transform {
            // HostData::Read forces these after the shared GiftBoxData read.
            value.remove = false;
            value.destroy = false;
            value.empty_cell = true;
            value.is_transform = false;
            value.inherit_passenger = false;
            value.inherit_rof = false;
            value.inherit_ammo = false;
            value.inherit_ae = false;
        }
        value
    }

    /// `GiftBoxState::GetGiftData`: elite hosts use `EliteData` when it is enabled.
    pub fn gift_view(&self, elite: bool) -> KratosAeGiftView<'_> {
        if elite && self.elite.enabled {
            KratosAeGiftView {
                enabled: self.elite.enabled,
                // `GiftBoxState::OnStart` / `HostEffect::OnStart` test the
                // base Dynamic flags once, then write the resolved list into
                // both `Data.Gifts` and `Data.Gifts.EliteData.Gifts`.
                dynamic: self.dynamic,
                dynamic_from_source: self.dynamic_from_source,
                gifts: &self.elite.gifts,
                nums: &self.elite.nums,
                chances: &self.elite.chances,
                random_type: self.elite.random_type,
                random_weights: &self.elite.random_weights,
                delay: self.elite.delay,
                random_delay: self.elite.random_delay,
            }
        } else {
            KratosAeGiftView {
                enabled: !self.gifts.is_empty() || self.dynamic || self.dynamic_from_source,
                dynamic: self.dynamic,
                dynamic_from_source: self.dynamic_from_source,
                gifts: &self.gifts,
                nums: &self.nums,
                chances: &self.chances,
                random_type: self.random_type,
                random_weights: &self.random_weights,
                delay: self.delay,
                random_delay: self.random_delay,
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeDestroyAnim {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub anims: Vec<String>,
    pub random: bool,
    pub play_in_air: bool,
    pub wreck: bool,
}

impl KratosAeDestroyAnim {
    fn read(&self, section: &IniSection) -> Self {
        let title = "DestroyAnim.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let anims = section
            .read_list(&format!("{title}Types"), LIST_CAP)
            .or_else(|| section.read_list(&format!("{title}Anim"), LIST_CAP))
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_else(|| self.anims.clone());
        Self {
            enabled: !anims.is_empty(),
            activation,
            anims,
            random: section.read_bool(&format!("{title}Random"), self.random),
            play_in_air: section.read_bool(&format!("{title}PlayInAir"), self.play_in_air),
            wreck: section.read_bool(&format!("{title}OnWreck"), self.wreck),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeInfo {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub text: String,
}

impl KratosAeInfo {
    fn read(&self, section: &IniSection) -> Self {
        let activation = KratosAeActivation::read(section, "Info.", &self.activation);
        let text = section.read_string("Info.Text", &self.text, NAME_CAP);
        let enabled = activation.enabled || !text.is_empty();
        Self {
            activation,
            enabled,
            text,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeAttackBeacon {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub enable_key: bool,
    pub types: Vec<String>,
    pub nums: Vec<i32>,
    pub rate: i32,
    pub range_min: f64,
    pub range_max: f64,
    pub force: bool,
    pub count: i32,
    pub target_to_cell: bool,
    pub elite_enabled: bool,
    pub elite_types: Vec<String>,
    pub elite_nums: Vec<i32>,
    pub elite_rate: i32,
    pub elite_range_min: f64,
    pub elite_range_max: f64,
    pub elite_force: bool,
    pub elite_count: i32,
    pub elite_target_to_cell: bool,
}

impl Default for KratosAeAttackBeacon {
    fn default() -> Self {
        // `AttackBeaconData` constructor (AttackBeaconData.h:111): the host's
        // own house is recruited by default, allies/enemies/civilians are not,
        // and civilians switch the effect off.
        let mut activation = KratosAeActivation::default();
        activation.deactive_when_civilian = true;
        activation.filter.affects_owner = true;
        activation.filter.affects_allies = false;
        activation.filter.affects_enemies = false;
        activation.filter.affects_civilian = false;
        Self {
            activation,
            enabled: false,
            enable_key: false,
            types: Vec::new(),
            nums: Vec::new(),
            rate: 0,
            range_min: 0.0,
            range_max: -1.0,
            force: false,
            count: 1,
            target_to_cell: false,
            elite_enabled: false,
            elite_types: Vec::new(),
            elite_nums: Vec::new(),
            elite_rate: 0,
            elite_range_min: 0.0,
            elite_range_max: -1.0,
            elite_force: false,
            elite_count: 1,
            elite_target_to_cell: false,
        }
    }
}

impl KratosAeAttackBeacon {
    fn read(&self, section: &IniSection) -> Self {
        let title = "AttackBeacon.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let enable_key = section.read_bool(&format!("{title}Enable"), self.enable_key);
        let types = section
            .read_list(&format!("{title}Types"), LIST_CAP)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_else(|| self.types.clone());
        let elite_types: Vec<String> = section
            .read_list(&format!("{title}EliteTypes"), LIST_CAP)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_default();
        let elite_enabled = section.read_bool(&format!("{title}EliteEnable"), false);
        let nums = section
            .read_int_list(&format!("{title}Nums"))
            .unwrap_or_else(|| self.nums.clone());
        let rate = section.read_int(&format!("{title}Rate"), self.rate);
        let range_min = section.read_double(&format!("{title}RangeMin"), self.range_min);
        let range_max = section.read_double(&format!("{title}RangeMax"), self.range_max);
        let force = section.read_bool(&format!("{title}Force"), self.force);
        let count = section.read_int(&format!("{title}Count"), self.count);
        let target_to_cell =
            section.read_bool(&format!("{title}TargetToCell"), self.target_to_cell);
        // `AttackBeaconData::Read`: `AttackBeaconEntity` defaults are used for
        // any elite field the `AttackBeacon.Elite*` block leaves out.
        let elite_nums = section
            .read_int_list(&format!("{title}EliteNums"))
            .unwrap_or_default();
        Self {
            enabled: enable_key || elite_enabled,
            activation,
            enable_key,
            types,
            nums,
            rate,
            range_min,
            range_max,
            force,
            count,
            target_to_cell,
            elite_enabled,
            elite_types,
            elite_nums,
            elite_rate: section.read_int(&format!("{title}EliteRate"), 0),
            elite_range_min: section.read_double(&format!("{title}EliteRangeMin"), 0.0),
            elite_range_max: section.read_double(&format!("{title}EliteRangeMax"), -1.0),
            elite_force: section.read_bool(&format!("{title}EliteForce"), false),
            elite_count: section.read_int(&format!("{title}EliteCount"), 1),
            elite_target_to_cell: section.read_bool(&format!("{title}EliteTargetToCell"), false),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeFireSuper {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub types: Vec<String>,
    pub chances: Vec<f64>,
    pub init_delay: i32,
    pub delay: i32,
    pub launch_count: i32,
    pub real_launch: bool,
    pub weapon_index: i32,
    pub to_target: bool,
    pub reload: i32,
    pub elite_enabled: bool,
    pub elite_types: Vec<String>,
    pub elite_chances: Vec<f64>,
    pub elite_launch_count: i32,
    pub elite_real_launch: bool,
    pub elite_weapon_index: i32,
    pub elite_to_target: bool,
    pub elite_reload: i32,
}

impl Default for KratosAeFireSuper {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            enabled: false,
            types: Vec::new(),
            chances: Vec::new(),
            init_delay: 0,
            delay: 0,
            launch_count: 1,
            real_launch: false,
            weapon_index: -1,
            to_target: true,
            reload: -1,
            elite_enabled: false,
            elite_types: Vec::new(),
            elite_chances: Vec::new(),
            elite_launch_count: 1,
            elite_real_launch: false,
            elite_weapon_index: -1,
            elite_to_target: true,
            elite_reload: -1,
        }
    }
}

impl KratosAeFireSuper {
    fn read(&self, section: &IniSection) -> Self {
        let title = "FireSuperWeapon.";
        let mut activation = KratosAeActivation::read(section, title, &self.activation);
        let types = section
            .read_list(&format!("{title}Types"), LIST_CAP)
            .or_else(|| section.read_list("FireSuper.Types", LIST_CAP))
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_else(|| self.types.clone());
        let enabled = !types.is_empty();
        // `FireSuperData::Read` sets the module flag from `Supers` itself.
        activation.enabled = enabled;
        let chances = read_chance_list(section, &format!("{title}Chances"), &self.chances);
        let launch_count = section.read_int(&format!("{title}LaunchCount"), self.launch_count);
        let real_launch = section.read_bool(&format!("{title}RealLaunch"), self.real_launch);
        let weapon_index = section.read_int(&format!("{title}Weapon"), self.weapon_index);
        let to_target = section.read_bool(&format!("{title}ToTarget"), self.to_target);
        let reload = section.read_int(&format!("{title}Reload"), self.reload);
        let elite_title = format!("{title}Elite");
        let elite_types: Vec<String> = section
            .read_list(&format!("{elite_title}Types"), LIST_CAP)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_default();
        let elite_chances = read_chance_list(section, &format!("{elite_title}Chances"), &chances);
        Self {
            enabled: enabled || !elite_types.is_empty(),
            activation,
            types,
            chances,
            init_delay: section.read_int(&format!("{title}InitDelay"), self.init_delay),
            delay: section.read_int(&format!("{title}Delay"), self.delay),
            launch_count,
            real_launch,
            weapon_index,
            to_target,
            reload,
            elite_enabled: !elite_types.is_empty(),
            elite_types,
            elite_chances,
            elite_launch_count: section
                .read_int(&format!("{elite_title}LaunchCount"), launch_count),
            elite_real_launch: section.read_bool(&format!("{elite_title}RealLaunch"), real_launch),
            elite_weapon_index: section.read_int(&format!("{elite_title}Weapon"), weapon_index),
            elite_to_target: section.read_bool(&format!("{elite_title}ToTarget"), to_target),
            elite_reload: section.read_int(&format!("{elite_title}Reload"), reload),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeAutoWeapon {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub weapon_index: i32,
    pub weapon_types: Vec<String>,
    pub random_types_num: i32,
    pub random_weights: Vec<i32>,
    /// `AutoWeapon.FireFLH`: firing offset (for `AttachFire` / fake target).
    pub fire_flh: [i32; 3],
    /// `AutoWeapon.EliteFireFLH`, used with elite auto-weapon data.
    pub elite_fire_flh: [i32; 3],
    /// `AutoWeapon.TargetFLH`, replaced by `FireFLH + MoveTo` when
    /// `MoveTo` is non-zero.
    pub target_flh: [i32; 3],
    /// `AutoWeapon.EliteTargetFLH`, replaced by `EliteFireFLH + EliteMoveTo`.
    pub elite_target_flh: [i32; 3],
    pub elite_move_to: [i32; 3],
    pub move_to: [i32; 3],
    pub fire_once: bool,
    pub fire_to_target: bool,
    pub is_on_target: bool,
    pub is_on_turret: bool,
    pub is_on_world: bool,
    pub is_attacker_mark: bool,
    pub receiver_attack: bool,
    pub receiver_own_bullet: bool,
    pub attack_from_spawn_owner: bool,
    pub launch_from_projectile: bool,
    pub elite_enabled: bool,
    pub elite_weapon_index: i32,
    pub elite_weapon_types: Vec<String>,
    pub elite_random_types_num: i32,
    pub elite_random_weights: Vec<i32>,
}

impl Default for KratosAeAutoWeapon {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            enabled: false,
            weapon_index: -1,
            weapon_types: Vec::new(),
            random_types_num: 0,
            random_weights: Vec::new(),
            fire_flh: [0; 3],
            elite_fire_flh: [0; 3],
            target_flh: [0; 3],
            elite_target_flh: [0; 3],
            elite_move_to: [0; 3],
            move_to: [0; 3],
            fire_once: false,
            fire_to_target: false,
            is_on_target: false,
            is_on_turret: true,
            is_on_world: false,
            is_attacker_mark: false,
            receiver_attack: true,
            receiver_own_bullet: true,
            attack_from_spawn_owner: false,
            launch_from_projectile: false,
            elite_enabled: false,
            elite_weapon_index: -1,
            elite_weapon_types: Vec::new(),
            elite_random_types_num: 0,
            elite_random_weights: Vec::new(),
        }
    }
}

impl KratosAeAutoWeapon {
    fn read(&self, section: &IniSection) -> Self {
        let title = "AutoWeapon.";
        let mut activation = KratosAeActivation::read(section, title, &self.activation);
        let weapon_index = section.read_int(&format!("{title}WeaponIndex"), self.weapon_index);
        let mut weapon_types: Vec<String> = section
            .read_list(&format!("{title}Types"), LIST_CAP)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_else(|| self.weapon_types.clone());
        if weapon_types.len() == 1 && weapon_types[0].eq_ignore_ascii_case("none") {
            weapon_types.clear();
        }
        let elite_title = format!("{title}Elite");
        let mut elite_types: Vec<String> = section
            .read_list(&format!("{elite_title}Types"), LIST_CAP)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_default();
        if elite_types.len() == 1 && elite_types[0].eq_ignore_ascii_case("none") {
            elite_types.clear();
        }
        let elite_weapon_index = section.read_int(
            &format!("{elite_title}WeaponIndex"),
            self.elite_weapon_index,
        );
        let elite_enabled = elite_weapon_index >= 0 || !elite_types.is_empty();
        let enabled = weapon_index >= 0 || !weapon_types.is_empty() || elite_enabled;
        activation.enabled = enabled;
        let random_types_num =
            section.read_int(&format!("{title}RandomTypesNum"), self.random_types_num);
        let random_weights = section
            .read_int_list(&format!("{title}RandomWeights"))
            .unwrap_or_else(|| self.random_weights.clone());
        let receiver_attack =
            section.read_bool(&format!("{title}ReceiverAttack"), self.receiver_attack);
        let receiver_own_bullet_default = self.receiver_own_bullet && receiver_attack;
        let fire_flh = section.read_coord3(&format!("{title}FireFLH"), self.fire_flh);
        let mut target_flh = section.read_coord3(&format!("{title}TargetFLH"), self.target_flh);
        let move_to = section.read_coord3(&format!("{title}MoveTo"), self.move_to);
        if move_to != [0; 3] {
            target_flh = [
                fire_flh[0].wrapping_add(move_to[0]),
                fire_flh[1].wrapping_add(move_to[1]),
                fire_flh[2].wrapping_add(move_to[2]),
            ];
        }
        let elite_fire_flh =
            section.read_coord3(&format!("{elite_title}FireFLH"), self.elite_fire_flh);
        let mut elite_target_flh =
            section.read_coord3(&format!("{elite_title}TargetFLH"), self.elite_target_flh);
        let elite_move_to =
            section.read_coord3(&format!("{elite_title}MoveTo"), self.elite_move_to);
        if elite_move_to != [0; 3] {
            elite_target_flh = [
                elite_fire_flh[0].wrapping_add(elite_move_to[0]),
                elite_fire_flh[1].wrapping_add(elite_move_to[1]),
                elite_fire_flh[2].wrapping_add(elite_move_to[2]),
            ];
        }
        Self {
            activation,
            enabled,
            weapon_index,
            weapon_types,
            random_types_num,
            random_weights,
            fire_flh,
            elite_fire_flh,
            target_flh,
            elite_target_flh,
            elite_move_to,
            move_to,
            fire_once: section.read_bool(&format!("{title}FireOnce"), self.fire_once),
            fire_to_target: section.read_bool(&format!("{title}FireToTarget"), self.fire_to_target),
            is_on_target: section.read_bool(&format!("{title}IsOnTarget"), self.is_on_target),
            is_on_turret: section.read_bool(&format!("{title}IsOnTurret"), self.is_on_turret),
            is_on_world: section.read_bool(&format!("{title}IsOnWorld"), self.is_on_world),
            is_attacker_mark: section
                .read_bool(&format!("{title}IsAttackerMark"), self.is_attacker_mark),
            receiver_attack,
            receiver_own_bullet: section.read_bool(
                &format!("{title}ReceiverOwnBullet"),
                receiver_own_bullet_default,
            ),
            attack_from_spawn_owner: section.read_bool(
                &format!("{title}AttackFromSpawnOwner"),
                self.attack_from_spawn_owner,
            ),
            launch_from_projectile: section.read_bool(
                &format!("{title}LaunchFromProjectile"),
                self.launch_from_projectile,
            ),
            elite_enabled,
            elite_weapon_index,
            elite_weapon_types: elite_types,
            elite_random_types_num: section.read_int(
                &format!("{elite_title}RandomTypesNum"),
                self.elite_random_types_num,
            ),
            elite_random_weights: section
                .read_int_list(&format!("{elite_title}RandomWeights"))
                .unwrap_or_else(|| self.elite_random_weights.clone()),
        }
    }
}

/// Kratos `ExtraFireFLHData` (`ExtraFireFLHData.h`): FLH keys for the
/// `ExtraFire` attachment's custom-weapon launch. `OnTarget=yes` rotates the
/// selected FLH around the target (`AttachFire.cpp:136`); `OnBody=yes` uses
/// the body transform without `TurretOffset` or the turret turn
/// (`FLH.cpp:125..143`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct KratosAeExtraFireFlh {
    pub enabled: bool,
    pub primary_flh: [i32; 3],
    pub primary_on_target: bool,
    pub primary_on_body: bool,
    pub secondary_flh: [i32; 3],
    pub secondary_on_target: bool,
    pub secondary_on_body: bool,
    /// `WeaponNFLH` keyed by the zero-based weapon slot `N-1`.
    pub weapon_flh: BTreeMap<i32, [i32; 3]>,
    /// `WeaponNOnTarget` keyed by the zero-based weapon slot `N-1`.
    pub weapon_on_target: BTreeMap<i32, bool>,
    /// `WeaponNOnBody` keyed by the zero-based weapon slot `N-1`.
    pub weapon_on_body: BTreeMap<i32, bool>,
}

/// Kratos `ExtraFireFLHData` read from a TechnoType ART section
/// (`ExtraFireEffect.cpp:72`). Base data enables the elite copy when the
/// section has no elite FLH of its own (`ExtraFireFLHData.h:110..125`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct KratosExtraFireFlhArt {
    pub base: KratosAeExtraFireFlh,
    pub elite: KratosAeExtraFireFlh,
}

impl KratosExtraFireFlhArt {
    pub fn read(section: &IniSection) -> Self {
        let mut out = Self::default();
        out.read_section(section, "ExtraFire.");
        out
    }

    fn read_section(&mut self, section: &IniSection, title: &str) {
        let base = KratosAeExtraFireFlh::read_entity(section, title);
        if base.enabled {
            self.base = base.clone();
            self.elite = base;
        }
        let elite = KratosAeExtraFireFlh::read_entity(section, &format!("{title}Elite"));
        if elite.enabled {
            self.elite = elite;
        }
    }
}

/// Read the ART `ExtraFireFLHData` of a section only when it names an FLH
/// key, so scanning every ART section for object types stays cheap.
pub fn read_kratos_art_extra_fire_flh(section: &IniSection) -> KratosExtraFireFlhArt {
    let has_flh_key = section.keys().any(|key| {
        let lower = key.to_ascii_lowercase();
        lower.starts_with("extrafire.") && lower.ends_with("flh")
    });
    if !has_flh_key {
        return KratosExtraFireFlhArt::default();
    }
    crate::rules::kratos_switch::kratos_read(|| KratosExtraFireFlhArt::read(section))
}

impl KratosAeExtraFireFlh {
    fn read_entity(section: &IniSection, title: &str) -> Self {
        let primary_flh = section.read_coord3(&format!("{title}PrimaryFLH"), [0; 3]);
        let secondary_flh = section.read_coord3(&format!("{title}SecondaryFLH"), [0; 3]);
        let mut weapon_flh = BTreeMap::new();
        let mut weapon_on_target = BTreeMap::new();
        let mut weapon_on_body = BTreeMap::new();
        for index in 1..=128 {
            let flh = section.read_coord3(&format!("{title}Weapon{index}FLH"), [0; 3]);
            if flh != [0; 3] {
                weapon_flh.insert(index - 1, flh);
            }
            if section.read_bool(&format!("{title}Weapon{index}OnTarget"), false) {
                weapon_on_target.insert(index - 1, true);
            }
            if section.read_bool(&format!("{title}Weapon{index}OnBody"), false) {
                weapon_on_body.insert(index - 1, true);
            }
        }
        let enabled = primary_flh != [0; 3] || secondary_flh != [0; 3] || !weapon_flh.is_empty();
        Self {
            enabled,
            primary_flh,
            primary_on_target: section.read_bool(&format!("{title}PrimaryOnTarget"), false),
            primary_on_body: section.read_bool(&format!("{title}PrimaryOnBody"), false),
            secondary_flh,
            secondary_on_target: section.read_bool(&format!("{title}SecondaryOnTarget"), false),
            secondary_on_body: section.read_bool(&format!("{title}SecondaryOnBody"), false),
            weapon_flh,
            weapon_on_target,
            weapon_on_body,
        }
    }

    /// Pick `(FLH, IsOnTarget, IsOnBody)` for one shot, matching
    /// `ExtraFireEffect.cpp:90..193`: `WeaponNFLH` only for multi-weapon
    /// hosts; otherwise primary slot 0 / secondary slot 1.
    pub fn select(&self, weapon_count: i32, weapon_index: i32) -> ([i32; 3], bool, bool) {
        if !self.enabled {
            return ([0; 3], false, false);
        }
        if weapon_count > 0 {
            if self.weapon_flh.is_empty() {
                return ([0; 3], false, false);
            }
            return (
                self.weapon_flh
                    .get(&weapon_index)
                    .copied()
                    .unwrap_or([0; 3]),
                self.weapon_on_target
                    .get(&weapon_index)
                    .copied()
                    .unwrap_or(false),
                self.weapon_on_body
                    .get(&weapon_index)
                    .copied()
                    .unwrap_or(false),
            );
        }
        match weapon_index {
            0 => (
                self.primary_flh,
                self.primary_on_target,
                self.primary_on_body,
            ),
            1 => (
                self.secondary_flh,
                self.secondary_on_target,
                self.secondary_on_body,
            ),
            _ => ([0; 3], false, false),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeExtraFire {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub primary: Vec<String>,
    pub secondary: Vec<String>,
    pub elite_primary: Vec<String>,
    pub elite_secondary: Vec<String>,
    /// `ExtraFire.WeaponN` lists keyed by the zero-based weapon slot `N-1`.
    pub weapon_x: BTreeMap<i32, Vec<String>>,
    /// `ExtraFire.EliteWeaponN` lists keyed by the zero-based weapon slot `N-1`.
    pub elite_weapon_x: BTreeMap<i32, Vec<String>>,
    pub flh: KratosAeExtraFireFlh,
    pub elite_flh: KratosAeExtraFireFlh,
}

impl KratosAeExtraFire {
    fn read(&self, section: &IniSection) -> Self {
        let title = "ExtraFire.";
        let mut activation = KratosAeActivation::read(section, title, &self.activation);
        let read_list = |key: &str, prior: &[String]| -> Vec<String> {
            section
                .read_list(key, LIST_CAP)
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_else(|| prior.to_vec())
        };
        let primary = read_list(&format!("{title}Primary"), &self.primary);
        let secondary = read_list(&format!("{title}Secondary"), &self.secondary);
        let elite_primary = read_list(&format!("{title}ElitePrimary"), &self.elite_primary);
        let elite_secondary = read_list(&format!("{title}EliteSecondary"), &self.elite_secondary);
        let read_weapon_x = |prefix: &str, prior: &BTreeMap<i32, Vec<String>>| {
            let mut map = BTreeMap::new();
            for index in 1..=128 {
                if let Some(tokens) =
                    section.read_list(&format!("{title}{prefix}Weapon{index}"), LIST_CAP)
                {
                    let names: Vec<String> = tokens
                        .into_iter()
                        .filter(|token| !token.is_empty())
                        .map(str::to_owned)
                        .collect();
                    if !names.is_empty() {
                        map.insert(index - 1, names);
                    }
                }
            }
            if map.is_empty() { prior.clone() } else { map }
        };
        let weapon_x = read_weapon_x("", &self.weapon_x);
        let elite_weapon_x = read_weapon_x("Elite", &self.elite_weapon_x);
        let mut flh = self.flh.clone();
        let mut elite_flh = self.elite_flh.clone();
        let fresh = KratosAeExtraFireFlh::read_entity(section, title);
        if fresh.enabled {
            flh = fresh.clone();
            elite_flh = fresh;
        }
        let fresh_elite = KratosAeExtraFireFlh::read_entity(section, &format!("{title}Elite"));
        if fresh_elite.enabled {
            elite_flh = fresh_elite;
        }
        let enabled = !primary.is_empty()
            || !secondary.is_empty()
            || !elite_primary.is_empty()
            || !elite_secondary.is_empty()
            || !weapon_x.is_empty()
            || !elite_weapon_x.is_empty();
        // Like `FireSuper`, the module's own weapon lists turn it on; the
        // `EffectData::Enable` key remains the shared gate.
        activation.enabled = enabled;
        Self {
            activation,
            enabled,
            primary,
            secondary,
            elite_primary,
            elite_secondary,
            weapon_x,
            elite_weapon_x,
            flh,
            elite_flh,
        }
    }

    pub fn elite_enabled(&self) -> bool {
        !self.elite_primary.is_empty()
            || !self.elite_secondary.is_empty()
            || !self.elite_weapon_x.is_empty()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum KratosAeStandTargeting {
    #[default]
    Both,
    Land,
    Air,
}

impl KratosAeStandTargeting {
    fn read(section: &IniSection, key: &str, current: Self) -> Self {
        let prior = match current {
            Self::Both => "BOTH",
            Self::Land => "LAND",
            Self::Air => "AIR",
        };
        let raw = section.read_string(key, prior, NAME_CAP);
        match raw.as_bytes().first().map(|byte| byte.to_ascii_uppercase()) {
            Some(b'L') => Self::Land,
            Some(b'A') => Self::Air,
            _ => Self::Both,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeStand {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub type_name: String,
    pub offset: KratosAeOffset,
    pub lock_direction: bool,
    pub free_direction: bool,
    pub z_offset: i32,
    pub same_tilter: bool,
    pub same_moving: bool,
    pub stick_on_floor: bool,
    pub same_house: bool,
    pub same_target: bool,
    pub same_lose_target: bool,
    pub same_ammo: bool,
    pub use_master_ammo: bool,
    pub same_passengers: bool,
    pub targeting: KratosAeStandTargeting,
    pub force_attack_master: bool,
    pub attack_source: bool,
    pub mobile_fire: bool,
    pub immune: bool,
    pub damage_from_master: f64,
    pub damage_to_master: f64,
    pub allow_share_repair: bool,
    pub explodes: bool,
    pub explodes_with_master: bool,
    pub explodes_with_rocket: bool,
    pub remove_at_sinking: bool,
    pub promote_from_master: bool,
    pub promote_from_spawn_owner: bool,
    pub experience_to_master: f64,
    pub experience_to_spawn_owner: bool,
    pub select_to_master: bool,
    pub virtual_unit: bool,
    pub is_virtual_turret: bool,
    pub is_train: bool,
    pub cabin_head: bool,
    pub cabin_group: i32,
    pub attach: bool,
    pub attach_effects: Vec<String>,
    pub attach_effects_from_master: Vec<String>,
    pub attach_effects_from_source: Vec<String>,
    pub attach_effects_from_spawn_owner: Vec<String>,
}

impl Default for KratosAeStand {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            enabled: false,
            type_name: String::new(),
            offset: KratosAeOffset::default(),
            lock_direction: false,
            free_direction: false,
            z_offset: 1,
            same_tilter: true,
            same_moving: false,
            stick_on_floor: true,
            same_house: true,
            same_target: true,
            same_lose_target: false,
            same_ammo: false,
            use_master_ammo: false,
            same_passengers: false,
            targeting: KratosAeStandTargeting::Both,
            force_attack_master: false,
            attack_source: false,
            mobile_fire: true,
            immune: true,
            damage_from_master: 0.0,
            damage_to_master: 0.0,
            allow_share_repair: false,
            explodes: false,
            explodes_with_master: false,
            explodes_with_rocket: true,
            remove_at_sinking: false,
            promote_from_master: false,
            promote_from_spawn_owner: false,
            experience_to_master: 0.0,
            experience_to_spawn_owner: false,
            select_to_master: false,
            virtual_unit: true,
            is_virtual_turret: true,
            is_train: false,
            cabin_head: false,
            cabin_group: -1,
            attach: false,
            attach_effects: Vec::new(),
            attach_effects_from_master: Vec::new(),
            attach_effects_from_source: Vec::new(),
            attach_effects_from_spawn_owner: Vec::new(),
        }
    }
}

impl KratosAeStand {
    fn read(&self, section: &IniSection) -> Self {
        let title = "Stand.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let type_name = section.read_string(&format!("{title}Type"), &self.type_name, NAME_CAP);
        let enabled = !type_name.is_empty() && !type_name.eq_ignore_ascii_case("none");
        let offset = self.offset.read(section, title);
        let same_ammo = section.read_bool(&format!("{title}SameAmmo"), self.same_ammo);
        let mut use_master_ammo = self.use_master_ammo;
        // `StandData.h`: SameAmmo seeds UseMasterAmmo=true before the key is
        // read, so an explicit UseMasterAmmo=no overrides it.
        if same_ammo {
            use_master_ammo = true;
        }
        use_master_ammo = section.read_bool(&format!("{title}UseMasterAmmo"), use_master_ammo);
        let read_list = |key: &str, current: &[String]| {
            section
                .read_list(&format!("{title}{key}"), LIST_CAP)
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect::<Vec<_>>())
                .unwrap_or_else(|| current.to_vec())
        };
        let attach_effects = read_list("AttachEffects", &self.attach_effects);
        let attach_effects_from_master =
            read_list("AttachEffectsFromMaster", &self.attach_effects_from_master);
        let attach_effects_from_source =
            read_list("AttachEffectsFromSource", &self.attach_effects_from_source);
        let attach_effects_from_spawn_owner = read_list(
            "AttachEffectsFromSpawnOwner",
            &self.attach_effects_from_spawn_owner,
        );
        let attach = !attach_effects.is_empty()
            || !attach_effects_from_master.is_empty()
            || !attach_effects_from_source.is_empty()
            || !attach_effects_from_spawn_owner.is_empty();
        Self {
            activation,
            enabled,
            type_name,
            offset,
            lock_direction: section
                .read_bool(&format!("{title}LockDirection"), self.lock_direction),
            free_direction: section
                .read_bool(&format!("{title}FreeDirection"), self.free_direction),
            z_offset: section.read_int(&format!("{title}ZOffset"), self.z_offset),
            same_tilter: section.read_bool(&format!("{title}SameTilter"), self.same_tilter),
            same_moving: section.read_bool(&format!("{title}SameMoving"), self.same_moving),
            stick_on_floor: section.read_bool(&format!("{title}StickOnFloor"), self.stick_on_floor),
            same_house: section.read_bool(&format!("{title}SameHouse"), self.same_house),
            same_target: section.read_bool(&format!("{title}SameTarget"), self.same_target),
            same_lose_target: section
                .read_bool(&format!("{title}SameLoseTarget"), self.same_lose_target),
            same_ammo,
            use_master_ammo,
            same_passengers: section
                .read_bool(&format!("{title}SamePassengers"), self.same_passengers),
            targeting: KratosAeStandTargeting::read(
                section,
                &format!("{title}Targeting"),
                self.targeting,
            ),
            force_attack_master: section.read_bool(
                &format!("{title}ForceAttackMaster"),
                self.force_attack_master,
            ),
            attack_source: section.read_bool(&format!("{title}AttackSource"), self.attack_source),
            mobile_fire: section.read_bool(&format!("{title}MobileFire"), self.mobile_fire),
            immune: section.read_bool(&format!("{title}Immune"), self.immune),
            damage_from_master: section
                .read_double(&format!("{title}DamageFromMaster"), self.damage_from_master),
            damage_to_master: section
                .read_double(&format!("{title}DamageToMaster"), self.damage_to_master),
            allow_share_repair: section
                .read_bool(&format!("{title}AllowShareRepair"), self.allow_share_repair),
            explodes: section.read_bool(&format!("{title}Explodes"), self.explodes),
            explodes_with_master: section.read_bool(
                &format!("{title}ExplodesWithMaster"),
                self.explodes_with_master,
            ),
            explodes_with_rocket: section.read_bool(
                &format!("{title}ExplodesWithRocket"),
                self.explodes_with_rocket,
            ),
            remove_at_sinking: section
                .read_bool(&format!("{title}RemoveAtSinking"), self.remove_at_sinking),
            promote_from_master: section.read_bool(
                &format!("{title}PromoteFromMaster"),
                self.promote_from_master,
            ),
            promote_from_spawn_owner: section.read_bool(
                &format!("{title}PromoteFromSpawnOwner"),
                self.promote_from_spawn_owner,
            ),
            experience_to_master: section.read_double(
                &format!("{title}ExperienceToMaster"),
                self.experience_to_master,
            ),
            experience_to_spawn_owner: section.read_bool(
                &format!("{title}ExperienceToSpawnOwner"),
                self.experience_to_spawn_owner,
            ),
            select_to_master: section
                .read_bool(&format!("{title}SelectToMaster"), self.select_to_master),
            virtual_unit: section.read_bool(&format!("{title}VirtualUnit"), self.virtual_unit),
            is_virtual_turret: section
                .read_bool(&format!("{title}IsVirtualTurret"), self.is_virtual_turret),
            is_train: section.read_bool(&format!("{title}IsTrain"), self.is_train),
            cabin_head: section.read_bool(&format!("{title}CabinHead"), self.cabin_head),
            cabin_group: section.read_int(&format!("{title}CabinGroup"), self.cabin_group),
            attach,
            attach_effects,
            attach_effects_from_master,
            attach_effects_from_source,
            attach_effects_from_spawn_owner,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAePump {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub range: i32,
    pub gravity: i32,
    pub power_by_self: bool,
    pub lobber: bool,
    pub inaccurate: bool,
    pub scatter_min: f64,
    pub scatter_max: f64,
}

impl Default for KratosAePump {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            enabled: false,
            range: 0,
            gravity: 0,
            power_by_self: false,
            lobber: false,
            inaccurate: false,
            scatter_min: 0.0,
            scatter_max: 0.0,
        }
    }
}

impl KratosAePump {
    fn read(&self, section: &IniSection) -> Self {
        let title = "Pump.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let range = section.read_int(&format!("{title}Range"), self.range);
        Self {
            enabled: range > 0,
            activation,
            range,
            gravity: section.read_int(&format!("{title}Gravity"), self.gravity),
            power_by_self: section.read_bool(&format!("{title}PowerBySelf"), self.power_by_self),
            lobber: section.read_bool(&format!("{title}Lobber"), self.lobber),
            inaccurate: section.read_bool(&format!("{title}Inaccurate"), self.inaccurate),
            scatter_min: section.read_double(&format!("{title}ScatterMin"), self.scatter_min),
            scatter_max: section.read_double(&format!("{title}ScatterMax"), self.scatter_max),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeScatter {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub move_to_flh: [i32; 3],
    pub panic: bool,
}

impl KratosAeScatter {
    fn read(&self, section: &IniSection) -> Self {
        let title = "Scatter.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let move_to_flh = section.read_coord3(&format!("{title}MoveToFLH"), self.move_to_flh);
        let panic = section.read_bool(&format!("{title}Panic"), self.panic);
        Self {
            enabled: activation.enabled || move_to_flh != [0; 3] || panic,
            activation,
            move_to_flh,
            panic,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeEcm {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub chance: f64,
    pub rate: i32,
    pub lock_duration: i32,
    pub feedback: bool,
    pub feedback_to_source_target: bool,
    pub to_techno_chance: f64,
    pub force_retarget: bool,
    pub no_owner: bool,
    pub around: String,
    pub range_min: f64,
    pub range_max: f64,
    pub full_airspace: bool,
}

impl Default for KratosAeEcm {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            enabled: false,
            chance: 0.0,
            rate: 15,
            lock_duration: 0,
            feedback: false,
            feedback_to_source_target: false,
            to_techno_chance: 0.0,
            force_retarget: false,
            no_owner: false,
            around: String::new(),
            range_min: 0.0,
            range_max: 1.0,
            full_airspace: false,
        }
    }
}

impl KratosAeEcm {
    fn read(&self, section: &IniSection) -> Self {
        let title = "ECM.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let chance = section.read_double(&format!("{title}Chance"), self.chance);
        let feedback = section.read_bool(&format!("{title}Feedback"), self.feedback);
        let feedback_to_source_target = section.read_bool(
            &format!("{title}FeedbackToSourceTarget"),
            self.feedback_to_source_target,
        );
        let range_max = section
            .read_double(&format!("{title}RangeMax"), self.range_max)
            .max(0.0);
        let range_min = section
            .read_double(&format!("{title}RangeMin"), self.range_min)
            .max(0.0)
            .min(range_max);
        Self {
            enabled: chance > 0.0 && (feedback || feedback_to_source_target || range_max > 0.0),
            activation,
            chance,
            rate: section.read_int(&format!("{title}Rate"), self.rate),
            lock_duration: section.read_int(&format!("{title}LockDuration"), self.lock_duration),
            feedback,
            feedback_to_source_target,
            to_techno_chance: section
                .read_double(&format!("{title}ToTechnoChance"), self.to_techno_chance),
            force_retarget: section
                .read_bool(&format!("{title}ForceRetarget"), self.force_retarget),
            no_owner: section.read_bool(&format!("{title}NoOwner"), self.no_owner),
            around: section.read_string(&format!("{title}Around"), &self.around, NAME_CAP),
            range_min,
            range_max,
            full_airspace: section.read_bool(&format!("{title}FullAirspace"), self.full_airspace),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeAntiBullet {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub enable_key: bool,
    pub weapon: i32,
    pub one_shot_one_kill: bool,
    pub harmless: bool,
    pub self_affect: bool,
    pub for_passengers: bool,
    pub scan_all: bool,
    pub range: f64,
    pub elite_range: f64,
    pub rate: i32,
}

impl Default for KratosAeAntiBullet {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            enabled: false,
            enable_key: false,
            weapon: -1,
            one_shot_one_kill: true,
            harmless: false,
            self_affect: true,
            for_passengers: false,
            scan_all: false,
            range: 0.0,
            elite_range: 0.0,
            rate: 0,
        }
    }
}

impl KratosAeAntiBullet {
    fn read(&self, section: &IniSection) -> Self {
        let title = "AntiMissile.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let enable_key = section.read_bool(&format!("{title}Enable"), self.enable_key);
        let range = section.read_double(&format!("{title}Range"), self.range);
        Self {
            enabled: enable_key || activation.enabled,
            activation,
            enable_key,
            weapon: section.read_int(&format!("{title}Weapon"), self.weapon),
            one_shot_one_kill: section
                .read_bool(&format!("{title}OneShotOneKill"), self.one_shot_one_kill),
            harmless: section.read_bool(&format!("{title}Harmless"), self.harmless),
            self_affect: section.read_bool(&format!("{title}Self"), self.self_affect),
            for_passengers: section
                .read_bool(&format!("{title}ForPassengers"), self.for_passengers),
            scan_all: section.read_bool(&format!("{title}ScanAll"), self.scan_all),
            range,
            elite_range: section.read_double(&format!("{title}EliteRange"), range),
            rate: section.read_int(&format!("{title}Rate"), self.rate),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeBlackHole {
    pub activation: KratosAeActivation,
    pub enabled: bool,
    pub range: f64,
    pub elite_range: f64,
    pub full_airspace: bool,
    pub rate: i32,
    pub offset: [i32; 3],
    pub is_on_turret: bool,
    pub dont_scan: bool,
    pub weight: f64,
    pub capture_speed: f64,
    pub damage: i32,
    pub damage_delay: i32,
    pub clear_target: bool,
}

impl Default for KratosAeBlackHole {
    fn default() -> Self {
        let mut activation = KratosAeActivation::default();
        activation.filter.affects_owner = false;
        activation.filter.affects_allies = false;
        activation.filter.affects_enemies = true;
        activation.filter.affects_civilian = false;
        Self {
            activation,
            enabled: false,
            range: 0.0,
            elite_range: 0.0,
            full_airspace: false,
            rate: 0,
            offset: [0; 3],
            is_on_turret: true,
            dont_scan: false,
            weight: -1.0,
            capture_speed: 30.6,
            damage: 0,
            damage_delay: 0,
            clear_target: false,
        }
    }
}

impl KratosAeBlackHole {
    fn read(&self, section: &IniSection) -> Self {
        let title = "BlackHole.";
        let activation = KratosAeActivation::read(section, title, &self.activation);
        let range = section.read_double(&format!("{title}Range"), self.range);
        let elite_range = section.read_double(&format!("{title}EliteRange"), range);
        let dont_scan = section.read_bool(&format!("{title}DontScan"), self.dont_scan);
        let capture_speed = section.read_double(&format!("{title}CaptureSpeed"), 0.0);
        let capture_speed = if capture_speed != 0.0 {
            capture_speed * 2.55
        } else {
            self.capture_speed
        };
        let enabled = (range != 0.0 || elite_range != 0.0) && !dont_scan;
        Self {
            activation,
            enabled,
            range,
            elite_range,
            full_airspace: section.read_bool(&format!("{title}FullAirspace"), self.full_airspace),
            rate: section.read_int(&format!("{title}Rate"), self.rate),
            offset: section.read_coord3(&format!("{title}Offset"), self.offset),
            is_on_turret: section.read_bool(&format!("{title}IsOnTurret"), self.is_on_turret),
            dont_scan,
            weight: section.read_double(&format!("{title}Weight"), self.weight),
            capture_speed,
            damage: section.read_int(&format!("{title}Damage"), self.damage),
            damage_delay: section.read_int(&format!("{title}Damage.Delay"), self.damage_delay),
            clear_target: section.read_bool(&format!("{title}ClearTarget"), self.clear_target),
        }
    }
}

/// One Kratos AE type, the merged read of every Rules pass's section of this
/// name.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeType {
    pub name: String,
    pub enabled: bool,
    pub duration: i32,
    pub hold_duration: bool,
    pub delay: i32,
    pub random_delay: [i32; 2],
    pub initial_delay: i32,
    pub initial_random_delay: [i32; 2],
    pub discard_on_entry: bool,
    pub discard_on_transform: bool,
    pub discard_on_undeploying: bool,
    pub discard_on_selling: bool,
    pub penetrates_iron_curtain: bool,
    pub from_transporter: bool,
    pub receiver_own: bool,
    pub treat_selling_as_death: bool,
    pub start_after_buildup: bool,
    pub cumulative: KratosCumulativeMode,
    pub max_stack: i32,
    pub reset_duration_on_reapply: bool,
    pub group: String,
    pub override_same_group: bool,
    pub next: Vec<String>,
    pub attach_with_out_types: Vec<String>,
    pub attach_once_in_techno_type: bool,
    pub attach_need_money: i32,
    pub receiver_need_money: i32,
    pub activation: KratosAeActivation,
    pub animation: KratosAeAnimation,
    pub status: KratosAeStatus,
    pub mark: KratosAeMark,
    pub damage_self: KratosAeDamageSelf,
    pub freeze: KratosAeFreeze,
    pub disable_weapon: KratosAeDisableWeapon,
    pub deselect: KratosAeDeselect,
    pub destroy_self: KratosAeDestroySelf,
    pub immune: KratosAeImmune,
    pub no_money_no_talk: KratosAeNoMoneyNoTalk,
    pub paintball: KratosAePaintball,
    pub override_weapon: KratosAeOverrideWeapon,
    pub counter: KratosAeCounter,
    pub count_trigger: KratosAeCountTrigger,
    pub stack: KratosAeStack,
    pub ammo: KratosAeAmmo,
    pub ammo_trigger: KratosAeAmmoTrigger,
    pub copy: KratosAeCopy,
    pub trace: KratosAeTrace,
    pub vampire: KratosAeVampire,
    pub body_spin: KratosAeBodySpin,
    pub damage_reaction: KratosAeDamageReaction,
    pub damage_control: KratosAeDamageControl,
    pub revenge: KratosAeRevenge,
    pub turret_spin: KratosAeTurretSpin,
    pub broadcast: KratosAeBroadcast,
    pub residual: KratosAeResidualModules,
}

impl KratosAeType {
    fn named(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            enabled: false,
            duration: -1,
            hold_duration: true,
            delay: 0,
            random_delay: [0, 0],
            initial_delay: -1,
            initial_random_delay: [0, 0],
            discard_on_entry: false,
            discard_on_transform: true,
            discard_on_undeploying: false,
            discard_on_selling: false,
            penetrates_iron_curtain: false,
            from_transporter: true,
            receiver_own: false,
            treat_selling_as_death: true,
            start_after_buildup: true,
            cumulative: KratosCumulativeMode::No,
            max_stack: -1,
            reset_duration_on_reapply: false,
            group: String::new(),
            override_same_group: false,
            next: Vec::new(),
            attach_with_out_types: Vec::new(),
            attach_once_in_techno_type: false,
            attach_need_money: 0,
            receiver_need_money: 0,
            activation: KratosAeActivation::default(),
            animation: KratosAeAnimation::default(),
            status: KratosAeStatus::default(),
            mark: KratosAeMark::default(),
            damage_self: KratosAeDamageSelf::default(),
            freeze: KratosAeFreeze::default(),
            disable_weapon: KratosAeDisableWeapon::default(),
            deselect: KratosAeDeselect::default(),
            destroy_self: KratosAeDestroySelf::default(),
            immune: KratosAeImmune::default(),
            no_money_no_talk: KratosAeNoMoneyNoTalk::default(),
            paintball: KratosAePaintball::default(),
            override_weapon: KratosAeOverrideWeapon::default(),
            counter: KratosAeCounter::default(),
            count_trigger: KratosAeCountTrigger::default(),
            stack: KratosAeStack::default(),
            ammo: KratosAeAmmo::default(),
            ammo_trigger: KratosAeAmmoTrigger::default(),
            copy: KratosAeCopy::default(),
            trace: KratosAeTrace::default(),
            vampire: KratosAeVampire::default(),
            body_spin: KratosAeBodySpin::default(),
            damage_reaction: KratosAeDamageReaction::default(),
            damage_control: KratosAeDamageControl::default(),
            revenge: KratosAeRevenge::default(),
            turret_spin: KratosAeTurretSpin::default(),
            broadcast: KratosAeBroadcast::default(),
            residual: KratosAeResidualModules::default(),
        }
    }

    /// `AttachEffectData::Read` (`AttachEffectData.h:372..420`): a zero
    /// `Duration` disables the whole type; otherwise the core fields and every
    /// module's keys are read.
    fn read(&self, section: &IniSection) -> Self {
        let mut value = self.clone();
        let duration = section.read_int("Duration", value.duration);
        value.duration = duration;
        if duration == 0 {
            value.enabled = false;
            return value;
        }
        value.hold_duration = section.read_bool("HoldDuration", duration == -1);
        value.delay = section.read_int("Delay", value.delay);
        value.random_delay = read_minmax(section, "RandomDelay", value.random_delay);
        value.initial_delay = section.read_int("InitialDelay", value.initial_delay);
        value.initial_random_delay =
            read_minmax(section, "InitialRandomDelay", value.initial_random_delay);
        value.discard_on_entry = section.read_bool("DiscardOnEntry", value.discard_on_entry);
        value.discard_on_transform =
            section.read_bool("DiscardOnTransform", value.discard_on_transform);
        value.discard_on_undeploying =
            section.read_bool("DiscardOnUndeploying", value.discard_on_undeploying);
        value.discard_on_selling = section.read_bool("DiscardOnSelling", value.discard_on_selling);
        value.penetrates_iron_curtain =
            section.read_bool("PenetratesIronCurtain", value.penetrates_iron_curtain);
        value.from_transporter = section.read_bool("FromTransporter", value.from_transporter);
        value.receiver_own = section.read_bool("ReceiverOwn", value.receiver_own);
        value.treat_selling_as_death =
            section.read_bool("TreatSellingAsDeath", value.treat_selling_as_death);
        value.start_after_buildup =
            section.read_bool("StartAfterBuildup", value.start_after_buildup);
        value.cumulative =
            section.read_string_with("Cumulative", NAME_CAP, value.cumulative, |prior, raw| {
                KratosCumulativeMode::parse(raw).unwrap_or(prior)
            });
        value.max_stack = section.read_int("MaxStack", value.max_stack);
        value.reset_duration_on_reapply =
            section.read_bool("ResetDurationOnReapply", value.reset_duration_on_reapply);
        value.group = section.read_string("Group", &value.group, NAME_CAP);
        value.override_same_group =
            section.read_bool("OverrideSameGroup", value.override_same_group);
        if let Some(tokens) = section.read_list("Next", LIST_CAP) {
            value.next = tokens
                .into_iter()
                .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
                .map(str::to_owned)
                .collect();
        }
        if let Some(tokens) = section.read_list("AttachWithOutTypes", LIST_CAP) {
            value.attach_with_out_types = tokens
                .into_iter()
                .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
                .map(str::to_owned)
                .collect();
        }
        value.attach_once_in_techno_type =
            section.read_bool("AttachOnceInTechnoType", value.attach_once_in_techno_type);
        value.attach_need_money = section.read_int("AttachNeedMoney", value.attach_need_money);
        value.receiver_need_money =
            section.read_int("ReceiverNeedMoney", value.receiver_need_money);
        // `AttachEffectData` itself derives from `EffectData`, so the unprefixed
        // activation keys belong to the type as a whole.
        value.activation = KratosAeActivation::read(section, "", &value.activation);
        value.animation = value.animation.read(section);
        value.status = value.status.read(section);
        value.mark = value.mark.read(section);
        value.damage_self = value.damage_self.read(section);
        value.freeze = value.freeze.read(section);
        value.disable_weapon = value.disable_weapon.read(section);
        value.deselect = value.deselect.read(section);
        value.destroy_self = value.destroy_self.read(section);
        value.immune = value.immune.read(section);
        value.no_money_no_talk = value.no_money_no_talk.read(section);
        value.paintball = value.paintball.read(section);
        value.override_weapon = value.override_weapon.read(section);
        value.counter = value.counter.read(section);
        value.count_trigger = value.count_trigger.read(section);
        value.stack = value.stack.read(section);
        value.ammo = value.ammo.read(section);
        value.ammo_trigger = value.ammo_trigger.read(section);
        value.copy = value.copy.read(section);
        value.trace = value.trace.read(section);
        value.vampire = value.vampire.read(section);
        value.body_spin = value.body_spin.read(section);
        value.damage_reaction = value.damage_reaction.read(section);
        value.damage_control = value.damage_control.read(section);
        value.revenge = value.revenge.read(section);
        value.turret_spin = value.turret_spin.read(section);
        value.broadcast = value.broadcast.read(section);
        value.residual = KratosAeResidualModules {
            transform: value.residual.transform.read(section),
            teleport: value.residual.teleport.read(section),
            gift_box: value.residual.gift_box.read(section, "GiftBox."),
            host: value.residual.host.read(section, "Host."),
            destroy_anim: value.residual.destroy_anim.read(section),
            info: value.residual.info.read(section),
            attack_beacon: value.residual.attack_beacon.read(section),
            fire_super: value.residual.fire_super.read(section),
            auto_weapon: value.residual.auto_weapon.read(section),
            extra_fire: value.residual.extra_fire.read(section),
            stand: value.residual.stand.read(section),
            pump: value.residual.pump.read(section),
            scatter: value.residual.scatter.read(section),
            ecm: value.residual.ecm.read(section),
            anti_bullet: value.residual.anti_bullet.read(section),
            black_hole: value.residual.black_hole.read(section),
            vector_enabled: section.read_bool("Vector.Enable", false)
                || section.keys().any(|key| {
                    key.len() > 7
                        && key
                            .as_bytes()
                            .get(..7)
                            .is_some_and(|head| head.eq_ignore_ascii_case(b"Vector."))
                        && !key.eq_ignore_ascii_case("Vector.Enable")
                }),
        };
        // `Inheritable=` is applied after `DiscardOnTransform=`, as in
        // `AttachEffectData::Read`: the key wins with its negated value.
        if let Some(inheritable) = section.read_bool_value("Inheritable") {
            value.discard_on_transform = !inheritable;
        }
        value.enabled = value.any_effect_enabled();
        value
    }

    pub fn any_effect_enabled(&self) -> bool {
        self.activation.enabled
            || self.animation.enabled()
            || self.status.activation.enabled
            || self.mark.activation.enabled
            || self.damage_self.activation.enabled
            || self.freeze.activation.enabled
            || self.disable_weapon.activation.enabled
            || self.deselect.activation.enabled
            || self.destroy_self.activation.enabled
            || self.immune.enabled()
            || self.no_money_no_talk.activation.enabled
            || self.paintball.activation.enabled
            || self.override_weapon.activation.enabled
            || self.counter.activation.enabled
            || self.count_trigger.activation.enabled
            || self.stack.activation.enabled
            || self.ammo.activation.enabled
            || self.ammo_trigger.activation.enabled
            || self.copy.activation.enabled
            || self.trace.activation.enabled
            || self.vampire.enabled()
            || self.body_spin.enabled()
            || self.damage_reaction.enabled()
            || self.damage_control.enabled()
            || self.revenge.enabled()
            || self.turret_spin.enabled()
            || self.broadcast.enabled()
            || self.residual.enabled()
    }

    pub fn effective_duration(&self) -> i32 {
        if self.hold_duration {
            -1
        } else {
            self.duration
        }
    }
}

fn read_minmax(section: &IniSection, key: &str, current: [i32; 2]) -> [i32; 2] {
    section.read_minmax(key, current)
}

/// One `AttachEffectTypesN` group (`AttachEffectTypeData.h:25..60`).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeGroup {
    pub types: Vec<String>,
    pub chances: Vec<f64>,
    pub attach_by_passenger: bool,
    pub index: i32,
}

/// The per-section attachment keys shared by TechnoType, WarheadType, Weapon
/// and BulletType sections.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeAssign {
    pub attach_types: Vec<String>,
    pub attach_chances: Vec<f64>,
    pub attach_to_source: bool,
    pub get_types: Vec<String>,
    pub get_chances: Vec<f64>,
    pub attach_full_airspace: bool,
    pub stand_train_cabin_length: i32,
    pub ae_mode: i32,
    pub groups: BTreeMap<i32, KratosAeGroup>,
}

impl Default for KratosAeAssign {
    fn default() -> Self {
        Self {
            attach_types: Vec::new(),
            attach_chances: Vec::new(),
            attach_to_source: false,
            get_types: Vec::new(),
            get_chances: Vec::new(),
            attach_full_airspace: false,
            stand_train_cabin_length: 512,
            ae_mode: -1,
            groups: BTreeMap::new(),
        }
    }
}

impl KratosAeAssign {
    pub fn is_empty(&self) -> bool {
        self.attach_types.is_empty()
            && self.get_types.is_empty()
            && self.groups.is_empty()
            && self.ae_mode < 0
            && !self.attach_to_source
    }

    /// Whether any assign key differs from its constructor default. Used by
    /// the rules digest so keys that act without an attach list (such as
    /// `StandTrainCabinLength`) still enter the multiplayer identity.
    pub fn has_non_default_config(&self) -> bool {
        !self.attach_types.is_empty()
            || !self.attach_chances.is_empty()
            || self.attach_to_source
            || !self.get_types.is_empty()
            || !self.get_chances.is_empty()
            || self.attach_full_airspace
            || self.stand_train_cabin_length != 512
            || self.ae_mode != -1
            || !self.groups.is_empty()
    }

    /// Read the unindexed attach keys; this is what Warhead and Weapon
    /// sections use. Every read is inside `kratos_read` so the Kratos switch
    /// sees the key.
    pub fn read(section: &IniSection, current: &Self) -> Self {
        let mut value = current.clone();
        if let Some(tokens) = section.read_list("AttachEffectTypes", LIST_CAP) {
            value.attach_types = tokens
                .into_iter()
                .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
                .map(str::to_owned)
                .collect();
        }
        if let Some(tokens) = section.read_list("AttachEffectChances", LIST_CAP) {
            let chances = parse_chance_tokens(&tokens);
            if !chances.is_empty() {
                value.attach_chances = chances;
            }
        }
        value.attach_to_source = section.read_bool("AttachToSource", value.attach_to_source);
        if let Some(tokens) = section.read_list("GetEffectTypes", LIST_CAP) {
            value.get_types = tokens
                .into_iter()
                .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
                .map(str::to_owned)
                .collect();
        }
        if let Some(tokens) = section.read_list("GetEffectChances", LIST_CAP) {
            let chances = parse_chance_tokens(&tokens);
            if !chances.is_empty() {
                value.get_chances = chances;
            }
        }
        value.attach_full_airspace =
            section.read_bool("AttachFullAirspace", value.attach_full_airspace);
        value.stand_train_cabin_length =
            section.read_int("StandTrainCabinLength", value.stand_train_cabin_length);
        value.ae_mode = section.read_int("AEMode", value.ae_mode);
        value
    }

    /// Read the indexed passenger groups (`AttachEffectTypes0..N`,
    /// `.Chances`, `.AttachByPassenger`). A group with no types is removed,
    /// as `AttachEffectGroupData::Read` only stores `Enable` groups.
    pub fn read_groups(section: &IniSection, current: &Self) -> Self {
        let mut value = current.clone();
        for index in 0..MAX_AE_GROUPS {
            let title = format!("AttachEffectTypes{index}");
            let Some(tokens) = section.read_list(&title, LIST_CAP) else {
                continue;
            };
            let types: Vec<String> = tokens
                .into_iter()
                .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
                .map(str::to_owned)
                .collect();
            if types.is_empty() {
                value.groups.remove(&index);
                continue;
            }
            let chances = section
                .read_list(&format!("{title}.Chances"), LIST_CAP)
                .and_then(|tokens| {
                    let parsed = parse_chance_tokens(&tokens);
                    (!parsed.is_empty()).then_some(parsed)
                })
                .unwrap_or_else(|| {
                    value
                        .groups
                        .get(&index)
                        .map(|group| group.chances.clone())
                        .unwrap_or_default()
                });
            let attach_by_passenger =
                section.read_bool(&format!("{title}.AttachByPassenger"), true);
            value.groups.insert(
                index,
                KratosAeGroup {
                    types,
                    chances,
                    attach_by_passenger,
                    index,
                },
            );
        }
        value
    }
}

/// `[Weapon] FeedbackN.AttachEffects/AttachChances/AttachToTransporter` plus
/// the `Feedback.*` filter keys (`FeedbackAttachData.h`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeFeedback {
    pub activation: KratosAeActivation,
    pub attach_effects: Vec<String>,
    pub attach_chances: Vec<f64>,
    pub attach_to_transporter: bool,
}

impl Default for KratosAeFeedback {
    fn default() -> Self {
        Self {
            activation: KratosAeActivation::default(),
            attach_effects: Vec::new(),
            attach_chances: Vec::new(),
            attach_to_transporter: false,
        }
    }
}

impl KratosAeFeedback {
    fn read(&self, section: &IniSection, title: &str) -> Self {
        let current = self;
        let activation = KratosAeActivation::read(section, title, &current.activation);
        let attach_effects = section
            .read_list(&format!("{title}AttachEffects"), LIST_CAP)
            .map(|tokens| {
                tokens
                    .into_iter()
                    .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_else(|| current.attach_effects.clone());
        let attach_chances = section
            .read_list(&format!("{title}AttachChances"), LIST_CAP)
            .and_then(|tokens| {
                let parsed = parse_chance_tokens(&tokens);
                (!parsed.is_empty()).then_some(parsed)
            })
            .unwrap_or_else(|| current.attach_chances.clone());
        let attach_to_transporter = section.read_bool(
            &format!("{title}AttachToTransporter"),
            current.attach_to_transporter,
        );
        let enabled = !attach_effects.is_empty();
        Self {
            activation: KratosAeActivation {
                enabled,
                ..activation
            },
            attach_effects,
            attach_chances,
            attach_to_transporter,
        }
    }
}

/// Warhead-level Kratos AE assignment plus `WarheadTypeExt::TypeData`'s
/// attachment flags (`WarheadTypeExt.h:146..209`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeWarhead {
    pub assign: KratosAeAssign,
    pub affect_in_air: bool,
    pub affect_shooter: bool,
    pub affect_stand: bool,
    /// `WarheadTypeExt.TypeData.IgnoreStandShareDamage` (`WarheadTypeExt.h:173,235`):
    /// skip `Stand::OnReceiveDamage_Stand` damage sharing for this warhead.
    pub ignore_stand_share_damage: bool,
    /// `WarheadTypeExt.TypeData` damage gate read by Kratos
    /// `CanDamageMe` (`Status.cpp:460..487`).
    pub allow_zero_damage: bool,
    pub effects_require_verses: bool,
    pub effects_require_damage: bool,
    pub max_attach_techno: i32,
    pub max_attach_bullet: i32,
}

impl Default for KratosAeWarhead {
    fn default() -> Self {
        Self {
            assign: KratosAeAssign::default(),
            affect_in_air: true,
            affect_shooter: true,
            affect_stand: false,
            ignore_stand_share_damage: false,
            allow_zero_damage: false,
            effects_require_verses: true,
            effects_require_damage: false,
            max_attach_techno: -1,
            max_attach_bullet: -1,
        }
    }
}

impl KratosAeWarhead {
    pub fn read(section: &IniSection, current: &Self) -> Self {
        let assign = KratosAeAssign::read(section, &current.assign);
        Self {
            assign,
            affect_in_air: section.read_bool("AffectInAir", current.affect_in_air),
            affect_shooter: section.read_bool("AffectShooter", current.affect_shooter),
            affect_stand: section.read_bool("AffectStand", current.affect_stand),
            ignore_stand_share_damage: section
                .read_bool("IgnoreStandShareDamage", current.ignore_stand_share_damage),
            allow_zero_damage: crate::rules::kratos_switch::kratos_shared_key_read(|| {
                section.read_bool("AllowZeroDamage", current.allow_zero_damage)
            }),
            effects_require_verses: crate::rules::kratos_switch::kratos_shared_key_read(|| {
                section.read_bool("EffectsRequireVerses", current.effects_require_verses)
            }),
            effects_require_damage: crate::rules::kratos_switch::kratos_shared_key_read(|| {
                section.read_bool("EffectsRequireDamage", current.effects_require_damage)
            }),
            max_attach_techno: section
                .read_int("CellSpread.MaxAttachTechno", current.max_attach_techno),
            max_attach_bullet: section
                .read_int("CellSpread.MaxAttachBullet", current.max_attach_bullet),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.assign.is_empty()
    }

    /// Whether any warhead key differs from its constructor default. Some
    /// keys (notably `IgnoreStandShareDamage`) affect damage sharing even
    /// when no attach list is present, so config hashing cannot use
    /// [`Self::is_empty`] alone.
    pub fn has_non_default_config(&self) -> bool {
        self.assign.has_non_default_config()
            || !self.affect_in_air
            || !self.affect_shooter
            || self.affect_stand
            || self.ignore_stand_share_damage
            || self.allow_zero_damage
            || !self.effects_require_verses
            || self.effects_require_damage
            || self.max_attach_techno != -1
            || self.max_attach_bullet != -1
    }
}

/// Kratos `WeaponTypeExt::TypeData` as `AttachFireData`: the flags used by
/// `AttachFire::FireCustomWeapon` consumers such as `ExtraFire`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeAttachFireRules {
    pub check_rof: bool,
    pub check_range: bool,
    pub only_fire_in_transport: bool,
    pub use_alternate_flh: bool,
    pub feedback: bool,
    pub check_aa: bool,
    pub check_aa_only: bool,
    pub check_ag: bool,
    pub check_versus: bool,
    pub check_shooter_hp: bool,
    pub check_target_hp: bool,
    pub only_fire_when_hp: [f64; 2],
    pub only_fire_when_target_hp: [f64; 2],
    pub affect_terrain: bool,
    pub affect_cell: bool,
    pub filter: KratosAeFilter,
    pub radial_fire: bool,
    pub radial_angle: i32,
    pub radial_z: bool,
    pub simulate_burst: bool,
    pub simulate_burst_delay: i32,
    pub simulate_burst_mode: i32,
}

impl Default for KratosAeAttachFireRules {
    fn default() -> Self {
        Self {
            check_rof: true,
            check_range: false,
            only_fire_in_transport: false,
            use_alternate_flh: false,
            feedback: false,
            check_aa: false,
            check_aa_only: false,
            check_ag: false,
            check_versus: true,
            check_shooter_hp: false,
            check_target_hp: false,
            only_fire_when_hp: [0.0, 0.0],
            only_fire_when_target_hp: [0.0, 0.0],
            affect_terrain: true,
            affect_cell: true,
            filter: KratosAeFilter::new(),
            radial_fire: false,
            radial_angle: 180,
            radial_z: true,
            simulate_burst: false,
            simulate_burst_delay: 7,
            simulate_burst_mode: 0,
        }
    }
}

fn read_attach_fire_hp_range(section: &IniSection, key: &str) -> Option<[f64; 2]> {
    let tokens = section.read_list(key, LIST_CAP)?;
    if tokens.len() <= 1 {
        return None;
    }
    let (Some(first), Some(second)) = (
        crate::rules::ini_value::parse_kratos_double(&tokens[0]),
        crate::rules::ini_value::parse_kratos_double(&tokens[1]),
    ) else {
        return None;
    };
    Some(if first <= second {
        [first, second]
    } else {
        [second, first]
    })
}

impl KratosAeAttachFireRules {
    pub fn read(section: &IniSection, current: &Self) -> Self {
        // Upstream `AttachFireData::Read`: `UseROF` first, then `CheckROF`
        // overrides it when present.
        let check_rof = section.read_bool("AttachFire.UseROF", current.check_rof);
        let check_rof = section.read_bool("AttachFire.CheckROF", check_rof);
        let mut filter = read_filter(section, "AttachFire.", &current.filter);
        // `AttachFireData::Read` repeats the house flags after `FilterData::Read`,
        // with `AffectsOwner` seeded by the freshly read `AffectsAllies`.
        let allies = section.read_bool("AttachFire.AffectsAllies", current.filter.affects_allies);
        filter.affects_allies = allies;
        filter.affects_owner = section.read_bool("AttachFire.AffectsOwner", allies);
        filter.affects_enemies =
            section.read_bool("AttachFire.AffectsEnemies", filter.affects_enemies);
        filter.affects_civilian =
            section.read_bool("AttachFire.AffectsCivilian", filter.affects_civilian);
        let shooter_hp = read_attach_fire_hp_range(section, "AttachFire.OnlyFireWhenHP");
        let target_hp = read_attach_fire_hp_range(section, "AttachFire.OnlyFireWhenTargetHP");
        Self {
            check_rof,
            check_range: section.read_bool("AttachFire.CheckRange", current.check_range),
            only_fire_in_transport: section.read_bool(
                "AttachFire.OnlyFireInTransport",
                current.only_fire_in_transport,
            ),
            use_alternate_flh: section
                .read_bool("AttachFire.UseAlternateFLH", current.use_alternate_flh),
            feedback: section.read_bool("AttachFire.Feedback", current.feedback),
            check_aa: section.read_bool("AttachFire.CheckAA", current.check_aa),
            check_aa_only: section.read_bool("AttachFire.CheckAAOnly", current.check_aa_only),
            check_ag: section.read_bool("AttachFire.CheckAG", current.check_ag),
            check_versus: section.read_bool("AttachFire.CheckVersus", current.check_versus),
            check_shooter_hp: shooter_hp
                .map_or(current.check_shooter_hp, |range| range != [0.0, 0.0]),
            check_target_hp: target_hp.map_or(current.check_target_hp, |range| range != [0.0, 0.0]),
            only_fire_when_hp: shooter_hp.unwrap_or(current.only_fire_when_hp),
            only_fire_when_target_hp: target_hp.unwrap_or(current.only_fire_when_target_hp),
            affect_terrain: section.read_bool("AttachFire.AffectTerrain", current.affect_terrain),
            affect_cell: section.read_bool("AttachFire.AffectCell", current.affect_cell),
            filter,
            radial_fire: section.read_bool("AttachFire.RadialFire", current.radial_fire),
            radial_angle: section.read_int("AttachFire.RadialAngle", current.radial_angle),
            radial_z: section.read_bool("AttachFire.RadialZ", current.radial_z),
            simulate_burst: section.read_bool("AttachFire.SimulateBurst", current.simulate_burst),
            simulate_burst_delay: section.read_int(
                "AttachFire.SimulateBurstDelay",
                current.simulate_burst_delay,
            ),
            simulate_burst_mode: section
                .read_int("AttachFire.SimulateBurstMode", current.simulate_burst_mode),
        }
    }
}

/// Shared assign keys plus the weapon `Feedback*` groups. Kept together so
/// `WeaponType` stores one value rather than two extension blocks.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeWeaponRules {
    pub assign: KratosAeAssign,
    pub feedback: BTreeMap<i32, KratosAeFeedback>,
    pub attach_fire: KratosAeAttachFireRules,
}

impl Default for KratosAeWeaponRules {
    fn default() -> Self {
        Self {
            assign: KratosAeAssign::default(),
            feedback: BTreeMap::new(),
            attach_fire: KratosAeAttachFireRules::default(),
        }
    }
}

impl KratosAeWeaponRules {
    pub fn read(section: &IniSection, current: &Self) -> Self {
        let assign = KratosAeAssign::read(section, &current.assign);
        let attach_fire = KratosAeAttachFireRules::read(section, &current.attach_fire);
        let mut feedback = current.feedback.clone();
        let plain = KratosAeFeedback::default().read(section, "Feedback.");
        if plain.activation.enabled {
            feedback.insert(0, plain);
        }
        for index in 0..128 {
            let title = format!("Feedback{index}.");
            let prior = feedback.get(&index).cloned().unwrap_or_default();
            let parsed = prior.read(section, &title);
            if parsed.activation.enabled {
                feedback.insert(index, parsed);
            } else if section
                .read_list(&format!("{title}AttachEffects"), LIST_CAP)
                .is_some()
            {
                feedback.remove(&index);
            }
        }
        Self {
            assign,
            feedback,
            attach_fire,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.assign.is_empty()
            && self.feedback.is_empty()
            && self.attach_fire == KratosAeAttachFireRules::default()
    }

    /// Whether any weapon key differs from its constructor default, for the
    /// rules digest.
    pub fn has_non_default_config(&self) -> bool {
        self.assign.has_non_default_config()
            || !self.feedback.is_empty()
            || self.attach_fire != KratosAeAttachFireRules::default()
    }
}

/// The Kratos AE catalog, retained across Rules passes so a later layer
/// overrides individual keys and a type declared in one pass is still read.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeCatalog {
    types: Vec<KratosAeType>,
}

impl KratosAeCatalog {
    pub fn types(&self) -> &[KratosAeType] {
        &self.types
    }

    pub fn entry(&self, name: &str) -> Option<&KratosAeType> {
        self.types
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.types
            .iter()
            .position(|entry| entry.name.eq_ignore_ascii_case(name))
    }

    /// Read one Rules pass. Kratos reads any section by name, so this pass
    /// discovers sections that carry AE keys or are named by an attach list,
    /// adds new ones, then re-reads every retained entry whose section the pass
    /// carries.
    pub fn apply_pass(&mut self, pass: &IniFile) {
        let _kratos = kratos_reads();
        let mut candidates: Vec<String> = Vec::new();
        for name in pass.section_names() {
            let Some(section) = pass.section(name) else {
                continue;
            };
            if looks_like_kratos_ae(section) || references_ae_names(section) {
                candidates.push(name.to_owned());
            }
        }
        // Names referenced by an attach list are AE types even if the section
        // only carries `Duration` and `Animation`.
        let mut referenced: Vec<String> = Vec::new();
        for name in pass.section_names() {
            let Some(section) = pass.section(name) else {
                continue;
            };
            collect_referenced_ae_types(section, &mut referenced);
        }
        for entry in &self.types {
            referenced.extend(entry.next.iter().cloned());
        }
        for name in referenced {
            if !candidates
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(&name))
                && pass.section(&name).is_some()
            {
                candidates.push(name);
            }
        }
        for name in candidates {
            let Some(section) = pass.section(&name) else {
                continue;
            };
            if let Some(index) = self.index_of(&name) {
                let prior = self.types[index].clone();
                self.types[index] = prior.read(section);
            } else {
                let parsed = KratosAeType::named(&name).read(section);
                if parsed.duration != 0 && parsed.enabled {
                    self.types.push(parsed);
                }
            }
        }
    }
}

fn looks_like_kratos_ae(section: &IniSection) -> bool {
    // Only keys no stock, Ares or Phobos reader claims may turn an otherwise
    // unreferenced section into a Kratos AE type. A section carrying only
    // shared keys (`AffectsAllies=`, `Cumulative=`, `Animation=`, ...) is a
    // stock or Phobos type; reading it under `kratos_reads` would record its
    // stock/Phobos keys as Kratos-only and switch Kratos on by itself. A
    // Kratos AE type that uses only shared keys is still found through
    // `references_ae_names` when an attach list names it.
    const EXACT: &[&str] = &[
        "HoldDuration",
        "RandomDelay",
        "InitialDelay",
        "InitialRandomDelay",
        "DiscardOnEntry",
        "DiscardOnTransform",
        "DiscardOnUndeploying",
        "DiscardOnSelling",
        "FromTransporter",
        "ReceiverOwn",
        "TreatSellingAsDeath",
        "StartAfterBuildup",
        "MaxStack",
        "ResetDurationOnReapply",
        "OverrideSameGroup",
        "AttachWithOutTypes",
        "AttachOnceInTechnoType",
        "AttachNeedMoney",
        "ReceiverNeedMoney",
        "Inheritable",
        "ActiveWhenHealthPercent",
        "DeactiveWhenHealthPercent",
        "ActiveWhenHealthPrecent",
        "DeactiveWhenHealthPrecent",
        "TriggeredTimes",
        "AffectWho",
        "DeactiveWhenCivilian",
        "NotAffectTypes",
        "AffectTechno",
        "AffectBuilding",
        "AffectInfantry",
        "AffectUnit",
        "AffectAircraft",
        "AffectInAir",
        "AffectsCivilian",
        "OnlyAffectMarks",
        "NotAffectMarks",
        "AuxBuildings",
        "NegBuildings",
    ];
    const PREFIXES: &[&str] = &[
        "Anim.",
        "ActiveAnim",
        "HitAnim",
        "DoneAnim",
        "Status.",
        "Mark.",
        "Immune.",
        "DamageSelf.",
        "Freeze.",
        "Weapon.",
        "Select.",
        "DestroySelf",
        "NoMoneyNoTalk",
        "Paintball.",
        "OverrideWeapon.",
        "Counter.",
        "CountTrigger.",
        "Stack.",
        "Ammo.",
        "AmmoTrigger.",
        "Copy.",
        "Trace.",
        "Vampire.",
        "BodySpin.",
        "TurretSpin.",
        "DamageReaction.",
        "DamageControl.",
        "Revenge.",
        "Broadcast.",
        "Transform.",
        "Teleport.",
        "GiftBox.",
        "Host.",
        "DestroyAnim.",
        "Info.",
        "AttackBeacon.",
        "FireSuperWeapon.",
        "FireSuper.",
        "AutoWeapon.",
        "ExtraFire.",
        "Stand.",
        "Pump.",
        "Scatter.",
        "ECM.",
        "AntiMissile.",
        "AntiBullet.",
        "BlackHole.",
        "Vector.",
    ];
    section.physical_keys().any(|key| {
        EXACT.iter().any(|name| name.eq_ignore_ascii_case(key))
            || PREFIXES.iter().any(|prefix| {
                key.as_bytes()
                    .get(..prefix.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
            })
    })
}

fn references_ae_names(section: &IniSection) -> bool {
    const KEY: &[u8] = b"AttachEffectTypes";
    section.physical_keys().any(|key| {
        key.eq_ignore_ascii_case("AttachEffectTypes")
            || key.eq_ignore_ascii_case("GetEffectTypes")
            || (key.len() > KEY.len()
                && key
                    .as_bytes()
                    .get(..KEY.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(KEY))
                && key.as_bytes()[KEY.len()..]
                    .iter()
                    .all(|byte| byte.is_ascii_digit()))
    })
}

fn kratos_key_names_ae_types(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    if lower == "next"
        || lower == "attachwithouttypes"
        || lower == "geteffecttypes"
        || lower.contains("attacheffects")
        || lower.ends_with("geteffects")
        || lower.contains("removeeffects")
    {
        return true;
    }
    if let Some(rest) = lower.strip_prefix("attacheffecttypes") {
        return rest.is_empty() || rest.bytes().all(|byte| byte.is_ascii_digit());
    }
    // `Broadcast.Types`, `Broadcast.EliteTypes`, `Broadcast.GetTypes`,
    // `Broadcast.EliteGetTypes`: module-internal AE name lists.
    lower.starts_with("broadcast.") && lower.ends_with("types")
}

fn collect_referenced_ae_types(section: &IniSection, out: &mut Vec<String>) {
    let keys: Vec<String> = section
        .physical_keys()
        .filter(|key| kratos_key_names_ae_types(key))
        .map(str::to_owned)
        .collect();
    let mut add_list = |key: &str| {
        if let Some(tokens) = section.read_list(key, LIST_CAP) {
            for name in tokens {
                let name = name.trim();
                if !name.is_empty() && !name.eq_ignore_ascii_case("none") {
                    out.push(name.to_owned());
                }
            }
        }
    };
    for key in keys {
        add_list(&key);
    }
}
