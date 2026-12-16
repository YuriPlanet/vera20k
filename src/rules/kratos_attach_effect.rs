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
    if let Ok(value) = raw.parse::<i32>() {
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
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeAnimationSlot {
    pub enabled: bool,
    pub type_name: String,
    pub offset: KratosAeOffset,
    pub remove_in_cloak: bool,
    pub translucent_in_cloak: bool,
    /// `Relation` (`RelationData.h`): 0=All, 1=Master, 2=Stand.
    pub visibility: u8,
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
    Some(match raw.trim().chars().next()?.to_ascii_uppercase() {
        'A' => 0,
        'M' => 1,
        'S' => 2,
        '0' => 0,
        '1' => 1,
        '2' => 2,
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
    fn enabled(&self) -> bool {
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
                if let Ok(value) = raw.parse::<i32>() {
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
            |prior, raw| {
                if let Ok(value) = raw.trim().parse::<i32>() {
                    value
                } else {
                    prior
                }
            },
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
            value.attach_chances = tokens
                .iter()
                .map(|raw| raw.trim().parse::<f64>().unwrap_or(1.0).clamp(0.0, 1.0))
                .collect();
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
            value.get_chances = tokens
                .iter()
                .map(|raw| raw.trim().parse::<f64>().unwrap_or(1.0).clamp(0.0, 1.0))
                .collect();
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
                .map(|tokens| {
                    tokens
                        .iter()
                        .map(|raw| raw.trim().parse::<f64>().unwrap_or(1.0).clamp(0.0, 1.0))
                        .collect()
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
            .map(|tokens| {
                tokens
                    .iter()
                    .map(|raw| raw.trim().parse::<f64>().unwrap_or(1.0).clamp(0.0, 1.0))
                    .collect()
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
            max_attach_techno: section
                .read_int("CellSpread.MaxAttachTechno", current.max_attach_techno),
            max_attach_bullet: section
                .read_int("CellSpread.MaxAttachBullet", current.max_attach_bullet),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.assign.is_empty()
    }
}

/// Shared assign keys plus the weapon `Feedback*` groups. Kept together so
/// `WeaponType` stores one value rather than two extension blocks.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeWeaponRules {
    pub assign: KratosAeAssign,
    pub feedback: BTreeMap<i32, KratosAeFeedback>,
}

impl Default for KratosAeWeaponRules {
    fn default() -> Self {
        Self {
            assign: KratosAeAssign::default(),
            feedback: BTreeMap::new(),
        }
    }
}

impl KratosAeWeaponRules {
    pub fn read(section: &IniSection, current: &Self) -> Self {
        let assign = KratosAeAssign::read(section, &current.assign);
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
        Self { assign, feedback }
    }

    pub fn is_empty(&self) -> bool {
        self.assign.is_empty() && self.feedback.is_empty()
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
    const EXACT: &[&str] = &[
        "HoldDuration",
        "RandomDelay",
        "InitialDelay",
        "InitialRandomDelay",
        "DiscardOnEntry",
        "DiscardOnTransform",
        "DiscardOnUndeploying",
        "DiscardOnSelling",
        "PenetratesIronCurtain",
        "FromTransporter",
        "ReceiverOwn",
        "TreatSellingAsDeath",
        "StartAfterBuildup",
        "Cumulative",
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
        "AffectsOwner",
        "AffectsAllies",
        "AffectsEnemies",
        "AffectsCivilian",
        "OnlyAffectMarks",
        "NotAffectMarks",
        "AuxBuildings",
        "NegBuildings",
    ];
    const PREFIXES: &[&str] = &[
        "Animation",
        "Anim.",
        "ActiveAnim",
        "HitAnim",
        "DoneAnim",
        "Status.",
        "Mark.",
        "DamageSelf.",
        "Freeze.",
        "Weapon.",
        "Select.",
        "DestroySelf",
        "NoMoneyNoTalk",
        "Paintball.",
        "OverrideWeapon.",
    ];
    section.physical_keys().any(|key| {
        EXACT.iter().any(|name| name.eq_ignore_ascii_case(key))
            || PREFIXES.iter().any(|prefix| {
                key.len() >= prefix.len() && key[..prefix.len()].eq_ignore_ascii_case(prefix)
            })
    })
}

fn references_ae_names(section: &IniSection) -> bool {
    section.physical_keys().any(|key| {
        key.eq_ignore_ascii_case("AttachEffectTypes")
            || key.eq_ignore_ascii_case("GetEffectTypes")
            || (key.len() > "AttachEffectTypes".len()
                && key[.."AttachEffectTypes".len()].eq_ignore_ascii_case("AttachEffectTypes")
                && key["AttachEffectTypes".len()..]
                    .chars()
                    .all(|c| c.is_ascii_digit()))
    })
}

fn collect_referenced_ae_types(section: &IniSection, out: &mut Vec<String>) {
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
    add_list("AttachEffectTypes");
    add_list("GetEffectTypes");
    for index in 0..MAX_AE_GROUPS {
        add_list(&format!("AttachEffectTypes{index}"));
    }
    // `Next`, `AttachWithOutTypes` belong to AE definitions and are read when
    // that definition is parsed; reading them here keeps a next chain target
    // discovered in the same pass.
    add_list("Next");
    add_list("AttachWithOutTypes");
    for index in 0..128 {
        add_list(&format!("Feedback{index}.AttachEffects"));
    }
    add_list("Feedback.AttachEffects");
}
