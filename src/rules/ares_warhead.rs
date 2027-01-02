//! Retained WarheadExt configuration shared by the Ares EMP and AttachEffect
//! receivers. Installed 10051890 owns defaults; 10051B70 owns House admission.
//! The retained processing registry reads it; RuleSet projects an immutable view.
use crate::rules::ini_parser::IniSection;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AresWarheadRules {
    duration: i32,
    cap: i32,
    sparkles: Option<String>,
    affects_enemies: bool,
    affects_owner: Option<bool>,
    attach_effect: AttachEffectRules,
    #[serde(default)]
    kill_driver: KillDriverRules,
    #[serde(default)]
    effects_require_damage: bool,
    #[serde(default = "default_effects_require_verses")]
    effects_require_verses: bool,
    #[serde(default)]
    combat: WarheadCombatRules,
}
impl Default for AresWarheadRules {
    fn default() -> Self {
        Self {
            duration: 0,
            cap: -1,
            sparkles: None,
            affects_enemies: true,
            affects_owner: None,
            attach_effect: Default::default(),
            kill_driver: Default::default(),
            effects_require_damage: false,
            effects_require_verses: true,
            combat: Default::default(),
        }
    }
}
impl AresWarheadRules {
    pub fn duration(&self) -> i32 {
        self.duration
    }
    pub fn cap(&self) -> i32 {
        self.cap
    }
    pub fn can_affect_house(
        &self,
        source_exists: bool,
        same_owner: bool,
        allied: bool,
        affects_allies: bool,
    ) -> bool {
        // Installed WarheadExt10051B70: the source tests the target's bit.
        !source_exists
            || if same_owner && self.affects_owner.is_some() {
                self.affects_owner.expect("present owner override")
            } else if allied {
                affects_allies
            } else {
                self.affects_enemies
            }
    }
    pub fn sparkles(&self) -> Option<&str> {
        self.sparkles.as_deref()
    }
    pub fn attach_effect(&self) -> &AttachEffectRules {
        &self.attach_effect
    }
    #[cfg(all(test, tests_rules_a_n))]
    pub fn affects_enemies(&self) -> bool {
        self.affects_enemies
    }
    #[cfg(all(test, tests_rules_a_n))]
    pub fn affects_owner(&self) -> Option<bool> {
        self.affects_owner
    }
    pub fn kill_driver(&self) -> &KillDriverRules {
        &self.kill_driver
    }
    pub fn effects_require_damage(&self) -> bool {
        self.effects_require_damage
    }
    pub fn effects_require_verses(&self) -> bool {
        self.effects_require_verses
    }
    pub fn combat(&self) -> &WarheadCombatRules {
        &self.combat
    }
    /// The two NullableIdx<Voc> overrides bind against the fixed sound
    /// catalog after the type passes, like every other Voc reference.
    pub(crate) fn combat_mut(&mut self) -> &mut WarheadCombatRules {
        &mut self.combat
    }
    /// Phobos `[CombatDamage] Warhead.PreventScatter=` is the global default
    /// behind the nullable per-type key: the constructor seed, then the
    /// warhead's own Ares read (`AresPreventScatter_Override`,
    /// `src/Misc/Hooks.Ares.cpp:417`). The Ares reader keeps the seed when the
    /// section is absent, blank or unreadable.
    pub(crate) fn seed_prevent_scatter(&mut self, section: &IniSection, global: bool) {
        self.combat.prevent_scatter = section.read_ares_bool("PreventScatter", global);
    }

    /// Seed the synthetic `[Radiation] RadSiteWarhead=` fallback warhead that
    /// has no INI section of its own. It must not record a key read on the
    /// empty section.
    pub(crate) fn seed_synthetic_prevent_scatter(&mut self, global: bool) {
        self.combat.prevent_scatter = global;
    }
    pub fn read_pass(
        &mut self,
        section: &IniSection,
        sparkle: Option<Option<String>>,
        animation: Option<Option<String>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.duration = section.read_ares_int("EMP.Duration", self.duration);
        self.cap = section.read_ares_int("EMP.Cap", self.cap);
        if let Some(sparkle) = sparkle {
            self.sparkles = sparkle;
        }
        self.affects_enemies = section.read_ares_bool("AffectsEnemies", self.affects_enemies);
        self.affects_owner = section.read_ares_nullable_bool("AffectsOwner", self.affects_owner);
        self.kill_driver.read_pass(section);
        // WarheadExt+130/+131, ctor10051A8E=false/true; reads1005231D/33.
        self.effects_require_damage =
            section.read_ares_bool("EffectsRequireDamage", self.effects_require_damage);
        self.effects_require_verses =
            section.read_ares_bool("EffectsRequireVerses", self.effects_require_verses);
        self.attach_effect.read_pass(section, animation);
    }
}

fn default_effects_require_verses() -> bool {
    true
}

/// Installed house-selector table10095264, reader1000A660 and shared
/// resolver10021310. Phobos' `read<OwnerHouseKind>` (`Utilities/TemplateDef.h`)
/// matches the same eight names. The selector's random permission is a
/// consumer input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum HouseSelector {
    Default,
    Invoker,
    Killer,
    Victim,
    Civilian,
    Special,
    Neutral,
    Random,
}

impl HouseSelector {
    pub fn read(self, section: &IniSection, key: &str) -> Self {
        let _ares = crate::rules::ares_switch::ares_reads();
        const VALUES: [(&str, HouseSelector); 8] = [
            ("default", HouseSelector::Default),
            ("invoker", HouseSelector::Invoker),
            ("killer", HouseSelector::Killer),
            ("victim", HouseSelector::Victim),
            ("civilian", HouseSelector::Civilian),
            ("special", HouseSelector::Special),
            ("neutral", HouseSelector::Neutral),
            ("random", HouseSelector::Random),
        ];
        section.read_string_with(key, 2048, self, |current, raw| {
            VALUES
                .iter()
                .find_map(|(name, value)| name.eq_ignore_ascii_case(raw).then_some(*value))
                .unwrap_or(current)
        })
    }
}

/// WarheadExt+5D..74, constructor1005194B/1005194E/10051A70/10051A77.
/// ReadINI1005207E..100520D8 uses the exact full keys, without clamps.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct KillDriverRules {
    enabled: bool,
    kill_below_percent: NativeF64Bits,
    chance: NativeF64Bits,
    owner: HouseSelector,
    remove_veterancy: bool,
}

impl Default for KillDriverRules {
    fn default() -> Self {
        Self {
            enabled: false,
            kill_below_percent: NativeF64Bits::ONE,
            chance: NativeF64Bits::ONE,
            owner: HouseSelector::Special,
            remove_veterancy: false,
        }
    }
}

impl KillDriverRules {
    fn read_pass(&mut self, section: &IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.enabled = section.read_ares_bool("KillDriver", self.enabled);
        self.kill_below_percent =
            section.read_ares_double_bits("KillDriver.KillBelowPercent", self.kill_below_percent);
        self.chance = section.read_ares_double_bits("KillDriver.Chance", self.chance);
        self.owner = self.owner.read(section, "KillDriver.Owner");
        self.remove_veterancy =
            section.read_ares_bool("KillDriver.RemoveVeterancy", self.remove_veterancy);
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn kill_below_percent(&self) -> NativeF64Bits {
        self.kill_below_percent
    }
    pub fn chance(&self) -> NativeF64Bits {
        self.chance
    }
    pub fn owner(&self) -> HouseSelector {
        self.owner
    }
    pub fn remove_veterancy(&self) -> bool {
        self.remove_veterancy
    }
}

/// The RulesExt keys the warhead hooks read: LoadBeforeTypeData 1002AB60
/// reads both with the Valueable<bool> reader on every Rules pass.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct WarheadGlobalRules {
    /// RulesExt+0x111 `[General] DamageAirConsiderBridges`, constructor false.
    damage_air_consider_bridges: bool,
    /// RulesExt+0x14D `[AudioVisual] IronCurtainFlash`, constructor true.
    iron_curtain_flash: bool,
}

impl Default for WarheadGlobalRules {
    fn default() -> Self {
        Self {
            damage_air_consider_bridges: false,
            iron_curtain_flash: true,
        }
    }
}

impl WarheadGlobalRules {
    pub fn read_before_type_data(&mut self, pass: &crate::rules::ini_parser::IniFile) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if let Some(section) = pass.section("General") {
            self.damage_air_consider_bridges = section
                .read_ares_bool("DamageAirConsiderBridges", self.damage_air_consider_bridges);
        }
        if let Some(section) = pass.section("AudioVisual") {
            self.iron_curtain_flash =
                section.read_ares_bool("IronCurtainFlash", self.iron_curtain_flash);
        }
    }
    pub fn damage_air_consider_bridges(&self) -> bool {
        self.damage_air_consider_bridges
    }
    pub fn iron_curtain_flash(&self) -> bool {
        self.iron_curtain_flash
    }
}

/// Victim kinds of WarheadTypeExt::GetRelativeDamage (installed 10051C50),
/// in RelativeDamage.* field order (+E4..+F4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelativeDamageKind {
    Buildings,
    Aircraft,
    Infantry,
    Vehicles,
    Terrain,
}

/// Ares 3.0 WarheadTypeExt damage modifiers and kill presentation. The
/// constructor 10051890 owns the defaults; ReadINI 10051D80 reads each key
/// once per Rules pass with the Valueable/Nullable readers named below.
/// Every key is independent, so the read order inside this group is not
/// observable; `IonCannon` and the other effect keys this struct lacks are
/// not read.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct WarheadCombatRules {
    /// +0x08 `MindControl.Permanent` (detail::read<bool>).
    #[serde(default)]
    mind_control_permanent: bool,
    /// +0x18 `IronCurtain.Duration` and +0x1C `IronCurtain.Cap`
    /// (detail::read<int>).
    #[serde(default)]
    iron_curtain_duration: i32,
    #[serde(default = "default_iron_curtain_cap")]
    iron_curtain_cap: i32,
    /// +0x4C Valueable<AnimTypeClass*> `InfDeathAnim` (Find only; `none`
    /// clears).
    #[serde(default)]
    inf_death_anim: Option<String>,
    /// +0xF8 `Sonar.Duration` (Valueable<int>, constructor 0).
    #[serde(default)]
    sonar_duration: i32,
    /// +0xFC `DisableWeapons.Duration`.
    #[serde(default)]
    disable_weapons_duration: i32,
    /// +0x104..+0x128, the `IonCannon` group.
    #[serde(default)]
    ion_cannon: IonCannonRules,
    /// +0x20 Nullable<bool> `IronCurtain.Flash`.
    iron_curtain_flash: Option<bool>,
    /// +0x38 Valueable<double> `Temporal.HealthFactor`.
    temporal_health_factor: NativeF64Bits,
    /// +0x40 Nullable<AnimTypeClass*> `Temporal.WarpAway`: `Some(None)` is
    /// a successful `none`.
    temporal_warp_away: Option<Option<String>>,
    /// +0x30 `Damage.Deployed`, detail::read<double> (binary64 scan).
    deployed_damage: NativeF64Bits,
    /// +0x75 `Malicious`.
    malicious: bool,
    /// +0x76 `PreventScatter`.
    prevent_scatter: bool,
    /// +0x77 Nullable<bool> `BridgeAbsoluteDestroyer`.
    bridge_absolute_destroyer: Option<bool>,
    /// +0x7C `CellSpread.MaxAffect`.
    cell_spread_max_affect: i32,
    /// +0x80 `DamageAirThreshold`.
    damage_air_threshold: i32,
    /// +0xD0 `UnitLost.Suppress`.
    unit_lost_suppress: bool,
    /// +0xD1/+0xD2 `DeathWeapon.SuppressVehicles`/`.SuppressInfantry`.
    death_weapon_suppress_vehicles: bool,
    death_weapon_suppress_infantry: bool,
    /// +0xD4 ValueableVector<TechnoTypeClass*> `DeathWeapon.Suppress`.
    death_weapon_suppress: Vec<crate::rules::superweapon_type::TechnoTypeReference>,
    /// +0xE0 `RelativeDamage` and +0xE4..+0xF4 its five kinds.
    relative_damage: bool,
    relative_damage_by_kind: [i32; 5],
    /// +0x100 `Flash.Duration`.
    flash_duration: i32,
    /// +0x132 `AllowZeroDamage`.
    allow_zero_damage: bool,
    /// +0x134/+0x13C NullableIdx<VocClass> `DieSound.Override`/
    /// `VoiceDie.Override`: `None` unset, `Some(None)` the -1 index.
    die_sound_override: Option<Option<String>>,
    voice_die_override: Option<Option<String>>,
    /// +0x144/+0x150 Promotable<int> `Culling.%sBelowHealth`/
    /// `Culling.%sChance`, Rookie/Veteran/Elite.
    culling_below_health: [i32; 3],
    culling_chance: [i32; 3],
    /// +0x50 Nullable<int> `NukeFlash.Duration`, +0x58 ValueableIdx<Anim>
    /// `PreImpactAnim` (constructor -1: none) and +0x5C `PreImpactAnim.Moves`,
    /// which the Bullet hooks 467E59 (10036960) and 46670F (1001AC10) read.
    #[serde(default)]
    nuke_flash_duration: Option<i32>,
    #[serde(default)]
    pre_impact_anim: Option<String>,
    #[serde(default)]
    pre_impact_anim_moves: bool,
}

impl Default for WarheadCombatRules {
    fn default() -> Self {
        Self {
            mind_control_permanent: false,
            iron_curtain_duration: 0,
            iron_curtain_cap: default_iron_curtain_cap(),
            inf_death_anim: None,
            sonar_duration: 0,
            disable_weapons_duration: 0,
            ion_cannon: IonCannonRules::default(),
            iron_curtain_flash: None,
            temporal_health_factor: NativeF64Bits::from_bits(0),
            temporal_warp_away: None,
            deployed_damage: NativeF64Bits::ONE,
            malicious: true,
            prevent_scatter: false,
            bridge_absolute_destroyer: None,
            cell_spread_max_affect: -1,
            damage_air_threshold: 0,
            unit_lost_suppress: false,
            death_weapon_suppress_vehicles: false,
            death_weapon_suppress_infantry: false,
            death_weapon_suppress: Vec::new(),
            relative_damage: false,
            relative_damage_by_kind: [0; 5],
            flash_duration: 0,
            allow_zero_damage: false,
            die_sound_override: None,
            voice_die_override: None,
            // Constructor 10051890: Culling_BelowHealth(0) with Elite (+0x14C)
            // then set to -1; Culling_Chance(-1) for all three ranks.
            culling_below_health: [0, 0, -1],
            culling_chance: [-1; 3],
            nuke_flash_duration: None,
            pre_impact_anim: None,
            pre_impact_anim_moves: false,
        }
    }
}

fn default_iron_curtain_cap() -> i32 {
    -1
}

impl WarheadCombatRules {
    /// The ReadINI 10051D80 reads of this group. `temporal_warp_away` is the
    /// pass's resolved `Temporal.WarpAway` (Nullable<Anim> 1002D910: unknown
    /// retains, `none` stores null), `inf_death_anim` its `InfDeathAnim`
    /// (the Valueable<Anim> Find read: unknown retains, `none` clears) and
    /// `death_weapon_suppress` its `DeathWeapon.Suppress` list
    /// (ValueableVector 1000EDD0: a reached read replaces, unknown names are
    /// skipped).
    pub fn read_pass(
        &mut self,
        section: &IniSection,
        temporal_warp_away: Option<Option<String>>,
        inf_death_anim: Option<Option<String>>,
        death_weapon_suppress: Option<Vec<crate::rules::superweapon_type::TechnoTypeReference>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.mind_control_permanent =
            section.read_ares_bool("MindControl.Permanent", self.mind_control_permanent);
        self.iron_curtain_duration =
            section.read_ares_int("IronCurtain.Duration", self.iron_curtain_duration);
        self.iron_curtain_cap = section.read_ares_int("IronCurtain.Cap", self.iron_curtain_cap);
        if let Some(anim) = inf_death_anim {
            self.inf_death_anim = anim;
        }
        // LoadFromINIFile reads Sonar.Duration right before DisableWeapons.
        self.sonar_duration = section.read_ares_int("Sonar.Duration", self.sonar_duration);
        self.disable_weapons_duration =
            section.read_ares_int("DisableWeapons.Duration", self.disable_weapons_duration);
        self.iron_curtain_flash =
            section.read_ares_nullable_bool("IronCurtain.Flash", self.iron_curtain_flash);
        self.temporal_health_factor =
            section.read_ares_double_bits("Temporal.HealthFactor", self.temporal_health_factor);
        if temporal_warp_away.is_some() {
            self.temporal_warp_away = temporal_warp_away;
        }
        self.deployed_damage =
            section.read_ares_double_bits("Damage.Deployed", self.deployed_damage);
        self.malicious = section.read_ares_bool("Malicious", self.malicious);
        self.prevent_scatter = section.read_ares_bool("PreventScatter", self.prevent_scatter);
        self.bridge_absolute_destroyer = section
            .read_ares_nullable_bool("BridgeAbsoluteDestroyer", self.bridge_absolute_destroyer);
        self.cell_spread_max_affect =
            section.read_ares_int("CellSpread.MaxAffect", self.cell_spread_max_affect);
        self.damage_air_threshold =
            section.read_ares_int("DamageAirThreshold", self.damage_air_threshold);
        self.unit_lost_suppress =
            section.read_ares_bool("UnitLost.Suppress", self.unit_lost_suppress);
        self.death_weapon_suppress_vehicles = section.read_ares_bool(
            "DeathWeapon.SuppressVehicles",
            self.death_weapon_suppress_vehicles,
        );
        self.death_weapon_suppress_infantry = section.read_ares_bool(
            "DeathWeapon.SuppressInfantry",
            self.death_weapon_suppress_infantry,
        );
        if let Some(list) = death_weapon_suppress {
            self.death_weapon_suppress = list;
        }
        self.relative_damage = section.read_ares_bool("RelativeDamage", self.relative_damage);
        for (slot, key) in [
            "RelativeDamage.Buildings",
            "RelativeDamage.Aircraft",
            "RelativeDamage.Infantry",
            "RelativeDamage.Vehicles",
            "RelativeDamage.Terrain",
        ]
        .into_iter()
        .enumerate()
        {
            self.relative_damage_by_kind[slot] =
                section.read_ares_int(key, self.relative_damage_by_kind[slot]);
        }
        self.flash_duration = section.read_ares_int("Flash.Duration", self.flash_duration);
        self.allow_zero_damage = section.read_ares_bool("AllowZeroDamage", self.allow_zero_damage);
        self.culling_below_health = read_promotable_int(
            section,
            ["Culling.BelowHealth", "Culling.RookieBelowHealth"],
            ["Culling.VeteranBelowHealth", "Culling.EliteBelowHealth"],
            self.culling_below_health,
        );
        self.culling_chance = read_promotable_int(
            section,
            ["Culling.Chance", "Culling.RookieChance"],
            ["Culling.VeteranChance", "Culling.EliteChance"],
            self.culling_chance,
        );
    }

    /// The `NUKE` Initialize of Extension<WarheadTypeClass>::LoadFromINI
    /// 10051D10's first call (with or without a section; the caller keeps
    /// that state): `PreImpactAnim` = FindIndex("NUKEBALL") and
    /// `NukeFlash.Duration` = 30.
    pub(crate) fn initialize_nuke(&mut self, nuke_ball: Option<String>) {
        self.pre_impact_anim = nuke_ball;
        self.nuke_flash_duration = Some(30);
    }

    /// LoadFromINIFile 10051D80's NukeFlash.Duration, PreImpactAnim (a
    /// ValueableIdx: a found name or `none` replaces, an unknown keeps) and
    /// PreImpactAnim.Moves.
    pub(crate) fn read_nuke_pass(
        &mut self,
        section: &IniSection,
        pre_impact_anim: Option<Option<String>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.nuke_flash_duration =
            section.read_ares_nullable_int("NukeFlash.Duration", self.nuke_flash_duration);
        if let Some(anim) = pre_impact_anim {
            self.pre_impact_anim = anim;
        }
        self.pre_impact_anim_moves =
            section.read_ares_bool("PreImpactAnim.Moves", self.pre_impact_anim_moves);
    }

    /// `NukeFlash.Duration`, unset or a frame count.
    pub fn nuke_flash_duration(&self) -> Option<i32> {
        self.nuke_flash_duration
    }

    /// `PreImpactAnim`, none for index -1.
    pub fn pre_impact_anim(&self) -> Option<&str> {
        self.pre_impact_anim.as_deref()
    }

    /// `PreImpactAnim.Moves`.
    pub fn pre_impact_anim_moves(&self) -> bool {
        self.pre_impact_anim_moves
    }

    /// The Voc overrides, read with NullableIdx<Voc> 1000E9D0.
    pub(crate) fn bind_sound_overrides(
        &mut self,
        section: Option<&IniSection>,
        sounds: &crate::rules::sound_ini::SoundRegistry,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.die_sound_override =
            section.and_then(|section| sounds.read_ares_reference(section, "DieSound.Override"));
        self.voice_die_override =
            section.and_then(|section| sounds.read_ares_reference(section, "VoiceDie.Override"));
    }

    pub fn mind_control_permanent(&self) -> bool {
        self.mind_control_permanent
    }
    /// `IronCurtain.Duration` and `IronCurtain.Cap`.
    pub fn iron_curtain(&self) -> (i32, i32) {
        (self.iron_curtain_duration, self.iron_curtain_cap)
    }
    pub fn inf_death_anim(&self) -> Option<&str> {
        self.inf_death_anim.as_deref()
    }
    pub fn sonar_duration(&self) -> i32 {
        self.sonar_duration
    }
    pub fn disable_weapons_duration(&self) -> i32 {
        self.disable_weapons_duration
    }
    pub fn ion_cannon(&self) -> &IonCannonRules {
        &self.ion_cannon
    }
    /// The pass reads the three type references of the group first.
    pub(crate) fn ion_cannon_mut(&mut self) -> &mut IonCannonRules {
        &mut self.ion_cannon
    }
    pub fn iron_curtain_flash(&self) -> Option<bool> {
        self.iron_curtain_flash
    }
    pub fn temporal_health_factor(&self) -> NativeF64Bits {
        self.temporal_health_factor
    }
    /// The erase anim: the Nullable's value, else `[General] WarpAway=`.
    pub fn temporal_warp_away<'a>(&'a self, rules_warp_away: &'a str) -> Option<&'a str> {
        match &self.temporal_warp_away {
            Some(anim) => anim.as_deref(),
            None => Some(rules_warp_away),
        }
    }
    pub fn deployed_damage(&self) -> NativeF64Bits {
        self.deployed_damage
    }
    pub fn malicious(&self) -> bool {
        self.malicious
    }
    pub fn prevent_scatter(&self) -> bool {
        self.prevent_scatter
    }
    /// DamageArea_BridgeAbsoluteDestroyer 10053880: the Nullable defaults to
    /// "this warhead is `[CombatDamage] IonCannonWarhead`".
    pub fn bridge_absolute_destroyer(&self, is_ion_cannon_warhead: bool) -> bool {
        self.bridge_absolute_destroyer
            .unwrap_or(is_ion_cannon_warhead)
    }
    pub fn cell_spread_max_affect(&self) -> i32 {
        self.cell_spread_max_affect
    }
    pub fn damage_air_threshold(&self) -> i32 {
        self.damage_air_threshold
    }
    pub fn unit_lost_suppress(&self) -> bool {
        self.unit_lost_suppress
    }
    /// TechnoClass_ReceiveDamage_SuppressDeathWeapon (hook 0x702669): Units
    /// by the vehicle flag, Infantry by the infantry flag, any type listed.
    pub fn suppresses_death_weapon(
        &self,
        category: crate::rules::object_type::ObjectCategory,
        type_id: &str,
    ) -> bool {
        use crate::rules::object_type::ObjectCategory;
        (category == ObjectCategory::Vehicle && self.death_weapon_suppress_vehicles)
            || (category == ObjectCategory::Infantry && self.death_weapon_suppress_infantry)
            || self.death_weapon_suppress.iter().any(|listed| {
                listed.category == category && listed.id.eq_ignore_ascii_case(type_id)
            })
    }
    /// GetRelativeDamage (installed 10051C50) when `RelativeDamage=yes`: the
    /// kind's value, positive as a percentage of the type's Strength,
    /// negative of the current Health (32-bit products, C division toward
    /// zero); 0 for a zero value, another kind (`None`) or no type.
    pub fn relative_damage(
        &self,
        kind: Option<RelativeDamageKind>,
        health: i32,
        strength: Option<i32>,
    ) -> Option<i32> {
        if !self.relative_damage {
            return None;
        }
        let value = kind.map_or(0, |kind| self.relative_damage_by_kind[kind as usize]);
        Some(match value {
            0 => 0,
            value if value < 0 => health.wrapping_mul(value).wrapping_div(-100),
            value => strength.map_or(0, |strength| strength.wrapping_mul(value) / 100),
        })
    }
    pub fn flash_duration(&self) -> i32 {
        self.flash_duration
    }
    pub fn allow_zero_damage(&self) -> bool {
        self.allow_zero_damage
    }
    pub fn die_sound_override(&self) -> Option<Option<&str>> {
        self.die_sound_override.as_ref().map(Option::as_deref)
    }
    pub fn voice_die_override(&self) -> Option<Option<&str>> {
        self.voice_die_override.as_ref().map(Option::as_deref)
    }
    /// Promotable<int>::Get for a rank index (Rookie 0, Veteran 1, Elite 2).
    pub fn culling(&self, rank: usize) -> (i32, i32) {
        (self.culling_below_health[rank], self.culling_chance[rank])
    }
}

/// WarheadTypeExt+0x104..+0x128: the ion blast an `IonCannon` or
/// `Ripple.Radius` warhead raises (applyRipples 10051AE0) and what its first
/// frame builds (IonBlastClass_Update_Beam 10053F10).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct IonCannonRules {
    /// +0x104 Valueable<bool> `IonCannon`, constructor false.
    enabled: bool,
    /// +0x105 Valueable<bool> `IonCannon.Rock`, constructor true.
    rock: bool,
    /// +0x108 Nullable<int>, read from `Ripple.Radius`, then
    /// `IonCannon.Ripple` (both write the field).
    ripple_radius: Option<i32>,
    /// +0x110/+0x118 Nullable<AnimTypeClass*> `IonCannon.Blast`/`.Beam` and
    /// +0x120 Nullable<WarheadTypeClass*> `IonCannon.Warhead` (Find reads:
    /// `Some(None)` is a successful `none`).
    blast: Option<Option<String>>,
    beam: Option<Option<String>>,
    warhead: Option<Option<String>>,
    /// +0x128 Nullable<int> `IonCannon.Damage`.
    damage: Option<i32>,
}

impl Default for IonCannonRules {
    fn default() -> Self {
        Self {
            enabled: false,
            rock: true,
            ripple_radius: None,
            blast: None,
            beam: None,
            warhead: None,
            damage: None,
        }
    }
}

impl IonCannonRules {
    /// The ReadINI 10051D80 reads, given the pass's resolved references
    /// (`None` where the read failed and the field retains).
    pub fn read_pass(
        &mut self,
        section: &IniSection,
        blast: Option<Option<String>>,
        beam: Option<Option<String>>,
        warhead: Option<Option<String>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.enabled = section.read_ares_bool("IonCannon", self.enabled);
        self.rock = section.read_ares_bool("IonCannon.Rock", self.rock);
        self.ripple_radius = section.read_ares_nullable_int("Ripple.Radius", self.ripple_radius);
        self.ripple_radius = section.read_ares_nullable_int("IonCannon.Ripple", self.ripple_radius);
        for (field, value) in [
            (&mut self.blast, blast),
            (&mut self.beam, beam),
            (&mut self.warhead, warhead),
        ] {
            if value.is_some() {
                *field = value;
            }
        }
        self.damage = section.read_ares_nullable_int("IonCannon.Damage", self.damage);
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn rock(&self) -> bool {
        self.rock
    }
    /// applyRipples 10051AE0 raises a blast for `IonCannon=yes` or a
    /// positive `Ripple.Radius`.
    pub fn raises_blast(&self) -> bool {
        self.enabled || self.ripple_radius.unwrap_or(0) > 0
    }
    /// IonBlastClass_Update_Duration (100541B0): the blast lives while its
    /// Lifetime is below `Ripple.Radius + 1` (default 79 for an ion cannon,
    /// else 0), at most 79.
    pub fn blast_lifetime(&self) -> i32 {
        let radius = self
            .ripple_radius
            .unwrap_or(if self.enabled { 79 } else { 0 });
        radius.wrapping_add(1).min(79)
    }
    /// The Nullables' value, else the given `[General]`/`[CombatDamage]`
    /// default.
    pub fn blast<'a>(&'a self, rules_default: &'a str) -> Option<&'a str> {
        nullable_name(&self.blast, rules_default)
    }
    pub fn beam<'a>(&'a self, rules_default: &'a str) -> Option<&'a str> {
        nullable_name(&self.beam, rules_default)
    }
    pub fn warhead<'a>(&'a self, rules_default: &'a str) -> Option<&'a str> {
        nullable_name(&self.warhead, rules_default)
    }
    pub fn damage(&self, rules_default: i32) -> i32 {
        self.damage.unwrap_or(rules_default)
    }
}

fn nullable_name<'a>(value: &'a Option<Option<String>>, rules_default: &'a str) -> Option<&'a str> {
    match value {
        Some(name) => name.as_deref(),
        None => Some(rules_default),
    }
}

/// Ares Promotable<int>::Read (TemplateDef.h, noinline): the format with ""
/// (a trailing dot stripped) sets all three ranks when it parses, then the
/// Rookie, Veteran and Elite keys each override one; failures retain.
fn read_promotable_int(
    section: &IniSection,
    [common, rookie]: [&str; 2],
    [veteran, elite]: [&str; 2],
    current: [i32; 3],
) -> [i32; 3] {
    let mut value = section
        .read_ares_nullable_int(common, None)
        .map_or(current, |all| [all; 3]);
    for (slot, key) in [rookie, veteran, elite].into_iter().enumerate() {
        value[slot] = section.read_ares_int(key, value[slot]);
    }
    value
}

/// Shared descriptor: WarheadExt+88 (constructor10051890) and
/// TechnoTypeExt+290 (constructor1003CA84). Both call ReadINI10058A50;
/// TechnoType does so at1003E8D4. Instances live in TechnoExt+20.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AttachEffectRules {
    duration: i32,
    cumulative: bool,
    animation: Option<String>,
    anim_reset_on_reapply: bool,
    temporal_hides_anim: bool,
    penetrates_iron_curtain: bool,
    force_decloak: bool,
    discard_on_entry: bool,
    firepower: NativeF64Bits,
    armor: NativeF64Bits,
    rof: NativeF64Bits,
    pub speed: NativeF64Bits,
    cloakable: bool,
    delay: i32,
    initial_delay: i32,
}
impl Default for AttachEffectRules {
    fn default() -> Self {
        Self {
            duration: 0,
            cumulative: false,
            animation: None,
            anim_reset_on_reapply: false,
            temporal_hides_anim: false,
            penetrates_iron_curtain: false,
            force_decloak: false,
            discard_on_entry: false,
            firepower: NativeF64Bits::ONE,
            armor: NativeF64Bits::ONE,
            rof: NativeF64Bits::ONE,
            speed: NativeF64Bits::ONE,
            cloakable: false,
            delay: 0,
            initial_delay: 0,
        }
    }
}
impl AttachEffectRules {
    pub fn duration(&self) -> i32 {
        self.duration
    }
    pub fn animation(&self) -> Option<&str> {
        self.animation.as_deref()
    }
    pub fn cumulative(&self) -> bool {
        self.cumulative
    }
    pub fn anim_reset_on_reapply(&self) -> bool {
        self.anim_reset_on_reapply
    }
    pub fn discard_on_entry(&self) -> bool {
        self.discard_on_entry
    }
    pub fn force_decloak(&self) -> bool {
        self.force_decloak
    }
    pub fn penetrates_iron_curtain(&self) -> bool {
        self.penetrates_iron_curtain
    }
    pub fn speed_multiplier(&self) -> NativeF64Bits {
        self.speed
    }
    pub fn firepower_multiplier(&self) -> NativeF64Bits {
        self.firepower
    }
    pub fn armor_multiplier(&self) -> NativeF64Bits {
        self.armor
    }
    pub fn rof_multiplier(&self) -> NativeF64Bits {
        self.rof
    }
    pub fn cloakable(&self) -> bool {
        self.cloakable
    }
    pub fn delay(&self) -> i32 {
        self.delay
    }
    pub fn initial_delay(&self) -> i32 {
        self.initial_delay
    }
    pub fn temporal_hides_anim(&self) -> bool {
        self.temporal_hides_anim
    }
    pub fn read_pass(&mut self, section: &IniSection, animation: Option<Option<String>>) {
        let _ares = crate::rules::ares_switch::ares_reads();
        // Exact 10058A59..10058B3A read order. Missing keys retain the live
        // constructor/prior-layer value; existing scalar readers own parsing.
        self.duration = section.read_ares_int("AttachEffect.Duration", self.duration);
        self.cumulative = section.read_ares_bool("AttachEffect.Cumulative", self.cumulative);
        if let Some(animation) = animation {
            self.animation = animation;
        }
        self.anim_reset_on_reapply = section.read_ares_bool(
            "AttachEffect.AnimResetOnReapply",
            self.anim_reset_on_reapply,
        );
        self.temporal_hides_anim =
            section.read_ares_bool("AttachEffect.TemporalHidesAnim", self.temporal_hides_anim);
        self.penetrates_iron_curtain = section.read_ares_bool(
            "AttachEffect.PenetratesIronCurtain",
            self.penetrates_iron_curtain,
        );
        self.force_decloak =
            section.read_ares_bool("AttachEffect.ForceDecloak", self.force_decloak);
        self.discard_on_entry =
            section.read_ares_bool("AttachEffect.DiscardOnEntry", self.discard_on_entry);
        self.firepower =
            section.read_ares_double_bits("AttachEffect.FirepowerMultiplier", self.firepower);
        self.armor = section.read_ares_double_bits("AttachEffect.ArmorMultiplier", self.armor);
        self.rof = section.read_ares_double_bits("AttachEffect.ROFMultiplier", self.rof);
        self.speed = section.read_ares_double_bits("AttachEffect.SpeedMultiplier", self.speed);
        self.cloakable = section.read_ares_bool("AttachEffect.Cloakable", self.cloakable);
        self.delay = section.read_ares_int("AttachEffect.Delay", self.delay);
        self.initial_delay = section.read_ares_int("AttachEffect.InitialDelay", self.initial_delay);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use crate::rules::{ini_parser::IniFile, native_processing::RulesLayerStack, ruleset::RuleSet};

    /// `InfDeathAnim` is the only field naming this animation, so nothing else
    /// puts it in the AnimClass construction-root closure. A warhead may set
    /// only `InfDeathAnim=`, with no `InfDeath=`, and an unrooted type makes the constructor refuse with
    /// `animation type [X] has no bound SHP frame count`, so the kill plays no
    /// death animation at all.
    ///
    /// The assertion reads `ares_combat()`, which is `Some` only for a warhead
    /// read the Ares way.
    #[test]
    fn inf_death_anim_joins_the_anim_class_construction_roots() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let root = IniFile::from_str(
            "[Warheads]\n0=DEATH_WH\n\
             [Animations]\n0=DEATHANIM\n\
             [DEATH_WH]\nCellSpread=1\nInfDeathAnim=DEATHANIM\n",
        );
        let rules =
            RuleSet::from_processed_rules(&RulesLayerStack::new(root).process().unwrap()).unwrap();
        assert_eq!(
            rules
                .warhead("DEATH_WH")
                .and_then(|warhead| warhead.ares_combat())
                .and_then(|combat| combat.inf_death_anim()),
            Some("DEATHANIM")
        );
        assert!(
            crate::rules::effect_asset_catalog::anim_class_roots(&rules)
                .contains(&"DEATHANIM".to_string()),
            "InfDeathAnim must bind its SHP frames or the death anim never builds"
        );
    }
}
