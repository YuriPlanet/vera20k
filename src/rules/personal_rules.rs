//! The player's own rule switches: Terrain Deformation and the Superweapon
//! Limit of the skirmish page's Game Options and the Options page's Building
//! Production Queue, which a network room's host shares, and the Options
//! page's Original AI and the skirmish Game Options' CnCNet options
//! (Engineers Dog Immune, Super Weapon Set, Crate Frequency), which only
//! offline games play. VERA-only.
//!
//! VERARULES.INI, a file of the player's own rule keys, was read here until
//! it was retired for New Mod (docs/en/modding.md); `persistence::rules_profile`
//! tells a player whose file still holds changes.
//!
//! Compose before the existing Rules readers rather than adding a Process pass:
//! another pass can reset omitted fields and repeat native postprocessing.

use std::borrow::Cow;

use crate::rules::ini_parser::IniFile;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonalRules {
    /// The skirmish Game Options' Terrain Deformation box (`[VERA] TerrainDeformation=`
    /// in VERA.INI). Each new scenario's root reads it, so it needs no restart.
    terrain_deformation: bool,
    /// The skirmish Game Options' Superweapon Limit (`[VERA] SuperweaponLimit=` in
    /// VERA.INI), read as Terrain Deformation is: 0 while off, else
    /// [`admitted_superweapon_limit`]'s 2 to [`SUPERWEAPON_LIMIT_MAX`].
    superweapon_limit: u8,
    /// The Options page's Building Production Queue box (`[VERA]
    /// BuildingProductionQueue=` in VERA.INI). It sets Phobos' `[General]
    /// BuildingProductionQueue=` in the scenario root, so the simulation
    /// reads it from the rules every peer, save and replay reads. A network
    /// room shares its host's ([`HostRules`](crate::skirmish_launch::HostRules)).
    building_production_queue: bool,
    /// `[VERA] WasmBudget=` in VERA.INI: the Wasm mod module's operations
    /// per frame in place of the mod's `[VeraWasm] Budget=` (RFC 0001
    /// 15.4); 0 for none. A network room plays its host's.
    #[serde(default)]
    wasm_budget: u32,
    /// The room switch "Allow automation" (RFC 0001 6i, 10): Wasm client
    /// modules may send player orders for their player
    /// (`client_send_order`), and simulation modules read it as the global
    /// `AutomationAllowed`. Off by default; a network room plays its host's.
    #[serde(default)]
    automation_allowed: bool,
    /// VERA improvement: the Options page's Original AI box (`[VERA]
    /// OriginalAI=` in VERA.INI). Computer houses play the original game's AI
    /// in place of VERA AI: it sets `[General] VeraAI=no` in the scenario
    /// root (docs/en/vera-ai.md). Offline games only: a network room and a
    /// launcher's match share none of it and play VERA AI.
    #[serde(default)]
    original_ai: bool,
    /// The skirmish Game Options' Engineers Dog Immune box (`[VERA]
    /// EngineersDogImmune=`): the CnCNet client's "Engi Dog Immune"
    /// (`INI/Game Options/No Dog Engi Eat.ini`). Offline games only, as
    /// Original AI.
    #[serde(default)]
    engineers_dog_immune: bool,
    /// The skirmish Game Options' Super Weapon Set (`[VERA] SuperweaponSet=`):
    /// the CnCNet client's Super Weapons choice. Offline games only.
    #[serde(default)]
    superweapon_set: SuperweaponSet,
    /// The skirmish Game Options' Crate Frequency (`[VERA] CrateFrequency=`):
    /// the CnCNet client's Crate Frequency choice. Offline games only.
    #[serde(default)]
    crate_frequency: CrateFrequency,
}

/// The CnCNet YR client's Super Weapons choice (`cmbSuperWeaponsModifier` in
/// its `Resources/GameLobbyBase.ini`): which superweapons the match builds
/// while the Super Weapons box is on. Its files under `INI/Game
/// Options/SuperWeapons/` take each left-out superweapon's building off the
/// sidebar and the AI's list (`TechLevel=-1`, `AIBuildThis=no`,
/// `BuildLimit=0`); None also takes the Battle Labs' Force Shield.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SuperweaponSet {
    /// Every superweapon, as the original game.
    #[default]
    All,
    /// `Offensive.ini`: the Nuclear Missile Silo, Weather Controller and
    /// Psychic Dominator, without the Iron Curtain, Chronosphere and Genetic
    /// Mutator.
    Strategic,
    /// `Defensive.ini`: the Iron Curtain, Chronosphere and Genetic Mutator,
    /// without the three strategic ones.
    Tactical,
    /// `Disabled.ini`: none of the six, and no Force Shield.
    None,
}

impl SuperweaponSet {
    pub const ALL: [Self; 4] = [Self::All, Self::Strategic, Self::Tactical, Self::None];

    /// The name VERA.INI keeps, the client's item label.
    pub const fn ini_value(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Strategic => "Strategic",
            Self::Tactical => "Tactical",
            Self::None => "None",
        }
    }

    /// The choice VERA.INI names, any case; `None` for another name.
    pub fn from_ini_value(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|set| set.ini_value().eq_ignore_ascii_case(value.trim()))
    }

    /// Whether the set leaves out superweapons of `Type=` `kind`: the
    /// strategic MultiMissile, LightningStorm and PsychicDominator, the
    /// tactical IronCurtain, ChronoSphere and GeneticConverter, the files'
    /// six buildings on the retail rules.
    fn leaves_out(self, kind: &str) -> bool {
        const STRATEGIC: [&str; 3] = ["MultiMissile", "LightningStorm", "PsychicDominator"];
        const TACTICAL: [&str; 3] = ["IronCurtain", "ChronoSphere", "GeneticConverter"];
        let any = |kinds: [&str; 3]| kinds.iter().any(|k| k.eq_ignore_ascii_case(kind));
        match self {
            Self::All => false,
            Self::Strategic => any(TACTICAL),
            Self::Tactical => any(STRATEGIC),
            Self::None => any(STRATEGIC) || any(TACTICAL),
        }
    }
}

/// The CnCNet YR client's Crate Frequency choice (`cmbCratesModifier`): how
/// many crates a match keeps on the map while the Crates box is on, from its
/// files under `INI/Game Options/Crates/`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CrateFrequency {
    /// `Minimal.ini`: `CrateMaximum=1`.
    Minimal,
    /// The rules' own (`Enabled.ini` sets nothing).
    #[default]
    Normal,
    /// `Increased.ini`: `CrateMinimum=8`, `CrateMaximum=255`.
    Increased,
    /// `Extreme.ini`: `CrateMinimum=40`, `CrateMaximum=255`.
    Extreme,
}

impl CrateFrequency {
    pub const ALL: [Self; 4] = [Self::Minimal, Self::Normal, Self::Increased, Self::Extreme];

    /// The name VERA.INI keeps.
    pub const fn ini_value(self) -> &'static str {
        match self {
            Self::Minimal => "Minimal",
            Self::Normal => "Normal",
            Self::Increased => "Increased",
            Self::Extreme => "Extreme",
        }
    }

    /// The choice VERA.INI names, any case; `None` for another name.
    pub fn from_ini_value(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|frequency| frequency.ini_value().eq_ignore_ascii_case(value.trim()))
    }

    /// Its `[CrateRules]` keys.
    const fn crate_rules(self) -> &'static str {
        match self {
            Self::Minimal => "CrateMaximum=1\n",
            Self::Normal => "",
            Self::Increased => "CrateMinimum=8\nCrateMaximum=255\n",
            Self::Extreme => "CrateMinimum=40\nCrateMaximum=255\n",
        }
    }
}

impl PersonalRules {
    pub fn set_wasm_budget(&mut self, budget: u32) {
        self.wasm_budget = budget;
    }

    pub fn wasm_budget(&self) -> u32 {
        self.wasm_budget
    }

    pub fn set_automation_allowed(&mut self, allowed: bool) {
        self.automation_allowed = allowed;
    }

    pub fn automation_allowed(&self) -> bool {
        self.automation_allowed
    }

    pub fn set_terrain_deformation(&mut self, on: bool) {
        self.terrain_deformation = on;
    }

    pub fn terrain_deformation(&self) -> bool {
        self.terrain_deformation
    }

    /// Below 2 turns it off and past [`SUPERWEAPON_LIMIT_MAX`] takes the
    /// most ([`admitted_superweapon_limit`]).
    pub fn set_superweapon_limit(&mut self, limit: i32) {
        self.superweapon_limit = admitted_superweapon_limit(limit);
    }

    pub fn superweapon_limit(&self) -> u8 {
        self.superweapon_limit
    }

    pub fn set_building_production_queue(&mut self, on: bool) {
        self.building_production_queue = on;
    }

    pub fn building_production_queue(&self) -> bool {
        self.building_production_queue
    }

    pub fn set_original_ai(&mut self, on: bool) {
        self.original_ai = on;
    }

    pub fn original_ai(&self) -> bool {
        self.original_ai
    }

    pub fn set_engineers_dog_immune(&mut self, on: bool) {
        self.engineers_dog_immune = on;
    }

    pub fn engineers_dog_immune(&self) -> bool {
        self.engineers_dog_immune
    }

    pub fn set_superweapon_set(&mut self, set: SuperweaponSet) {
        self.superweapon_set = set;
    }

    pub fn superweapon_set(&self) -> SuperweaponSet {
        self.superweapon_set
    }

    pub fn set_crate_frequency(&mut self, frequency: CrateFrequency) {
        self.crate_frequency = frequency;
    }

    pub fn crate_frequency(&self) -> CrateFrequency {
        self.crate_frequency
    }

    /// These switches with the CnCNet options at their defaults, for a
    /// campaign mission.
    pub fn without_cncnet_options(&self) -> Self {
        Self {
            engineers_dog_immune: false,
            superweapon_set: SuperweaponSet::All,
            crate_frequency: CrateFrequency::Normal,
            ..self.clone()
        }
    }

    /// A switch changes the game: [`Self::scenario_root`] composes it and
    /// [`Self::compatibility_crc`] adds it to the network rules digest.
    pub fn in_effect(&self) -> bool {
        self.changes_rules() || self.wasm_budget != 0 || self.automation_allowed
    }

    /// A switch that composes rules into the scenario root.
    fn changes_rules(&self) -> bool {
        self.terrain_deformation
            || self.superweapon_limit != 0
            || self.building_production_queue
            || self.original_ai
            || self.engineers_dog_immune
            || self.superweapon_set != SuperweaponSet::All
            || self.crate_frequency != CrateFrequency::Normal
    }

    /// The selected root as each scenario reads it: the switches' rules
    /// composed over it; unchanged while all are off. Composing here rather
    /// than before the cold start lets a process play another player's
    /// switches without rebuilding its one registry
    /// (`NativeRulesProcessOwner::use_personal_rules`). Terrain Deformation
    /// turns on
    /// `[CombatDamage] TerrainDeformation=` and gives the nuke's warhead each
    /// of `Deform=100%`, `DeformDepth=3` and `DeformRadius=10` the root does
    /// not set, so a nuke digs a crater three levels deep and 23 cells across,
    /// as wide as its retail `CellSpread=10` blast: gamemd names that warhead
    /// `NUKE` (0x0081AF98), and retail sets none of them. Superweapon
    /// Limit gives each building [`superweapon_limit`] picks its
    /// `BuildLimit=` and `SuperWeaponPerBuilding=yes`. Building Production
    /// Queue sets `[General] BuildingProductionQueue=yes` and Original AI
    /// `[General] VeraAI=no`, in one `[General]`: a merge reads only a
    /// section's first copy. The CnCNet options ([`cncnet_options`]) add
    /// what the client's files merge, and a building Super Weapon Set leaves
    /// out takes no Superweapon Limit. Map and mode rules still read after
    /// it and can turn any of them off.
    pub(crate) fn scenario_root<'a>(&self, root: &'a IniFile) -> Cow<'a, IniFile> {
        if !self.changes_rules() {
            return Cow::Borrowed(root);
        }
        let (mut options, left_out) = cncnet_options(
            root,
            self.engineers_dog_immune,
            self.superweapon_set,
            self.crate_frequency,
        );
        if self.superweapon_limit != 0 {
            options.push_str(&superweapon_limit(root, self.superweapon_limit, &left_out));
        }
        if self.terrain_deformation {
            options.push_str(&terrain_deformation(root));
        }
        let mut general = String::new();
        if self.building_production_queue {
            general.push_str("BuildingProductionQueue=yes\n");
        }
        if self.original_ai {
            general.push_str("VeraAI=no\n");
        }
        if !general.is_empty() {
            options.push_str("[General]\n");
            options.push_str(&general);
        }
        let mut root = root.clone();
        root.merge_source_sections(&IniFile::from_str(&options), true);
        Cow::Owned(root)
    }

    /// What the switches add to the network rules digest; `None` while all
    /// are off. The header keeps the words it had while VERARULES.INI was
    /// read, so a game with only the switches on digests as it did.
    pub fn compatibility_crc(&self) -> Option<u32> {
        if !self.in_effect() {
            return None;
        }
        let mut header = String::from("[VERA]\nPersonalRulesVersion=1\nOverrideMapRules=no\n");
        if self.terrain_deformation {
            header.push_str("TerrainDeformation=yes\n");
        }
        if self.superweapon_limit != 0 {
            header.push_str(&format!("SuperweaponLimit={}\n", self.superweapon_limit));
        }
        if self.building_production_queue {
            header.push_str("BuildingProductionQueue=yes\n");
        }
        if self.wasm_budget != 0 {
            header.push_str(&format!("WasmBudget={}\n", self.wasm_budget));
        }
        if self.automation_allowed {
            header.push_str("AllowAutomation=yes\n");
        }
        if self.original_ai {
            header.push_str("OriginalAI=yes\n");
        }
        if self.engineers_dog_immune {
            header.push_str("EngineersDogImmune=yes\n");
        }
        if self.superweapon_set != SuperweaponSet::All {
            header.push_str(&format!(
                "SuperweaponSet={}\n",
                self.superweapon_set.ini_value()
            ));
        }
        if self.crate_frequency != CrateFrequency::Normal {
            header.push_str(&format!(
                "CrateFrequency={}\n",
                self.crate_frequency.ini_value()
            ));
        }
        Some(IniFile::from_str(&header).native_crc())
    }
}

/// Terrain Deformation's rules: the switch, and the crater keys `root`'s
/// `NUKE` warhead leaves unset.
fn terrain_deformation(root: &IniFile) -> String {
    let mut options = String::from("[CombatDamage]\nTerrainDeformation=yes\n");
    if let Some(nuke) = root.section("NUKE") {
        let crater: String = [
            ("Deform", "100%"),
            ("DeformDepth", "3"),
            ("DeformRadius", "10"),
        ]
        .into_iter()
        .filter(|(key, _)| !nuke.is_present(key))
        .map(|(key, value)| format!("{key}={value}\n"))
        .collect();
        if !crater.is_empty() {
            options.push_str("[NUKE]\n");
            options.push_str(&crater);
        }
    }
    options
}

/// The most of each superweapon building Superweapon Limit allows.
pub const SUPERWEAPON_LIMIT_MAX: u8 = 20;

/// A Superweapon Limit from VERA.INI, a network room or a Game Options slider
/// as the game plays it: 0 (off) below 2, at most [`SUPERWEAPON_LIMIT_MAX`].
pub const fn admitted_superweapon_limit(limit: i32) -> u8 {
    if limit < 2 {
        0
    } else if limit > SUPERWEAPON_LIMIT_MAX as i32 {
        SUPERWEAPON_LIMIT_MAX
    } else {
        limit as u8
    }
}

/// Superweapon Limit's rules: each `[BuildingTypes]` entry of `root` whose
/// `SuperWeapon=` or `SuperWeapon2=` names a Super and whose positive
/// `BuildLimit=` is below `limit` (retail's six superweapons, each limited
/// to one) may be built `limit` times, each charging its own shot. A building with
/// no limit, such as a Battle Lab or a radar, keeps the house's one charge.
/// Names read as the Rules reader reads them: list entries and Supers into
/// 32 bytes (`RulesClass::Process @ 0x00668BF0`), `BuildLimit=` with its
/// constructor's default, no limit.
fn superweapon_limit(
    root: &IniFile,
    limit: u8,
    left_out: &std::collections::BTreeSet<String>,
) -> String {
    let list = root.section_or_empty("BuildingTypes");
    let mut options = String::new();
    for name in list.keys().filter_map(|key| list.read_name(key, 0x20)) {
        if left_out.contains(&name.to_ascii_uppercase()) {
            continue;
        }
        let Some(building) = root.section(name) else {
            continue;
        };
        let provides = ["SuperWeapon", "SuperWeapon2"].into_iter().any(|key| {
            building
                .read_name(key, 0x20)
                .is_some_and(|sw| !crate::rules::ini_parser::is_native_none_type_name(sw))
        });
        let own = building.read_int("BuildLimit", i32::MAX);
        if provides && (1..i32::from(limit)).contains(&own) {
            options.push_str(&format!(
                "[{name}]\nBuildLimit={limit}\nSuperWeaponPerBuilding=yes\n"
            ));
        }
    }
    options
}

/// The CnCNet YR client's map-code options, as its files under `INI/Game
/// Options/` set them on the retail rules, and the buildings they change
/// the superweapons of (upper case), which Superweapon Limit leaves alone:
/// - Engineers Dog Immune (`No Dog Engi Eat.ini`): `Unnatural=yes` on every
///   `[InfantryTypes]` entry with `Engineer=yes` (the file's ENGINEER,
///   SENGINEER and YENGINEER on the retail rules), which a `Natural=` firer
///   such as an attack dog does not attack (`fire_error`).
/// - Super Weapon Set ([`SuperweaponSet`]): each building whose
///   `SuperWeapon=` or `SuperWeapon2=` is of a left-out `Type=` gets
///   `TechLevel=-1`, `AIBuildThis=no` and `BuildLimit=0`; None also sets the
///   Force Shield key of a building to none (the files' Battle Labs).
///   Its files also make the kept superweapons `DisableableFromShell=no`,
///   which plays them with the Super Weapons box off; here that box still
///   decides.
/// - Crate Frequency ([`CrateFrequency`]): its `[CrateRules]` keys.
fn cncnet_options(
    root: &IniFile,
    engineers_dog_immune: bool,
    superweapon_set: SuperweaponSet,
    crate_frequency: CrateFrequency,
) -> (String, std::collections::BTreeSet<String>) {
    let mut options = String::new();
    let mut left_out = std::collections::BTreeSet::new();
    if engineers_dog_immune {
        let list = root.section_or_empty("InfantryTypes");
        for name in list.keys().filter_map(|key| list.read_name(key, 0x20)) {
            if root
                .section(name)
                .is_some_and(|infantry| infantry.read_bool("Engineer", false))
            {
                options.push_str(&format!("[{name}]\nUnnatural=yes\n"));
            }
        }
    }
    if superweapon_set != SuperweaponSet::All {
        let list = root.section_or_empty("BuildingTypes");
        for name in list.keys().filter_map(|key| list.read_name(key, 0x20)) {
            let Some(building) = root.section(name) else {
                continue;
            };
            let kind = |key: &str| {
                building
                    .read_name(key, 0x20)
                    .filter(|sw| !crate::rules::ini_parser::is_native_none_type_name(sw))
                    .and_then(|sw| root.section(sw))
                    .and_then(|sw| sw.read_name("Type", 0x20))
                    .map(str::to_owned)
            };
            let kinds = ["SuperWeapon", "SuperWeapon2"].map(|key| (key, kind(key)));
            if kinds.iter().any(|(_, kind)| {
                kind.as_deref()
                    .is_some_and(|k| superweapon_set.leaves_out(k))
            }) {
                options.push_str(&format!(
                    "[{name}]\nTechLevel=-1\nAIBuildThis=no\nBuildLimit=0\n"
                ));
                left_out.insert(name.to_ascii_uppercase());
            } else if superweapon_set == SuperweaponSet::None {
                let shields: String = kinds
                    .iter()
                    .filter(|(_, kind)| {
                        kind.as_deref()
                            .is_some_and(|k| k.eq_ignore_ascii_case("ForceShield"))
                    })
                    .map(|(key, _)| format!("{key}=none\n"))
                    .collect();
                if !shields.is_empty() {
                    options.push_str(&format!("[{name}]\n{shields}"));
                    left_out.insert(name.to_ascii_uppercase());
                }
            }
        }
    }
    let crates = crate_frequency.crate_rules();
    if !crates.is_empty() {
        options.push_str("[CrateRules]\n");
        options.push_str(crates);
    }
    (options, left_out)
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::assets::asset_manager::AssetManager;
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    use crate::rules::retail_sources::RetailRulesSources;
    use crate::test_fixture::TestDirectory;

    fn sources(root: &[u8]) -> RetailRulesSources {
        let directory = TestDirectory::new("personal-rules");
        directory.write("rulesmd.ini", root);
        directory.write("artmd.ini", b"[TEST]\nImage=TEST\n");
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        RetailRulesSources::select(&assets).unwrap()
    }

    #[test]
    fn a_room_plays_another_players_switches_and_keeps_what_the_shell_read() {
        let root = b"[Countries]\n0=Alpha\n[Orphan]\nMultiplay=yes\n[Warheads]\n0=NUKE\n[NUKE]\nVerses=100%\n";
        let mut owner = sources(root)
            .into_owner(Default::default(), Default::default())
            .unwrap();
        let settings = IniFile::from_str("[MultiPlayer]\nSide=Orphan\n");
        assert_eq!(owner.read_multiplayer_country(&settings, -1), 1);
        let deforms = |owner: &mut NativeRulesProcessOwner| {
            let loaded = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap();
            loaded.into_parts().0.combat_damage.terrain_deformation
        };
        // The host's switches replace the player's own, and the Country the
        // shell allocated stays for the match's loading to bind.
        let mut host = PersonalRules::default();
        host.set_terrain_deformation(true);
        owner.use_personal_rules(host);
        assert_eq!(owner.country_name(1), Some("Orphan"));
        assert!(deforms(&mut owner));
        owner.use_personal_rules(PersonalRules::default());
        assert!(!deforms(&mut owner));
    }

    #[test]
    fn terrain_deformation_box_reaches_the_next_scenario_and_network_agreement() {
        let scenario = |root: &[u8], on: bool| {
            let mut owner = sources(root)
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let digests = owner.multiplayer_source_digests();
            owner.set_terrain_deformation(on);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            let nuke = rules.warhead("NUKE").unwrap();
            (
                rules.combat_damage.terrain_deformation,
                (nuke.deform_f64, nuke.deform_depth, nuke.deform_radius),
                digests != owner.multiplayer_source_digests(),
                owner.personal_rules_compatibility_crc().is_some(),
            )
        };
        let root = b"[Warheads]\n0=NUKE\n[NUKE]\nVerses=100%\n";
        assert_eq!(scenario(root, false), (false, (0.0, 1, 0), false, false));
        assert_eq!(scenario(root, true), (true, (1.0, 3, 10), true, true));
        // Keys the root already sets, from a mod, stay.
        let modded = b"[Warheads]\n0=NUKE\n[NUKE]\nDeform=25%\nDeformRadius=2\n";
        assert_eq!(scenario(modded, true).1, (0.25, 3, 2));
    }

    /// The Options box reaches the simulation through the scenario's rules,
    /// which every peer, save and replay reads, not through a per-client flag.
    #[test]
    fn building_production_queue_box_sets_the_scenarios_general_key() {
        let scenario = |on: bool| {
            let mut owner = sources(b"[General]\nMaximumQueuedObjects=5\n")
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let mut rules = PersonalRules::default();
            rules.set_building_production_queue(on);
            owner.use_personal_rules(rules);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            (
                rules.general.building_production_queue,
                rules.general.maximum_queued_objects,
                owner.personal_rules_compatibility_crc().is_some(),
            )
        };
        assert_eq!(scenario(false), (false, 5, false));
        // A room shares it, so peers compare it.
        assert_eq!(scenario(true), (true, 5, true));
    }

    /// Original AI reaches the simulation as the scenario's `[General]
    /// VeraAI=no` (docs/en/vera-ai.md). With the Building Production Queue on
    /// too, both keys share the one `[General]` a merge reads.
    #[test]
    fn original_ai_box_sets_the_scenarios_general_key_beside_the_queue() {
        let scenario = |queue: bool, original_ai: bool| {
            let mut owner = sources(b"[General]\nMaximumQueuedObjects=5\n")
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let mut rules = PersonalRules::default();
            rules.set_building_production_queue(queue);
            rules.set_original_ai(original_ai);
            owner.use_personal_rules(rules);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            (
                rules.general.vera_ai,
                rules.general.building_production_queue,
            )
        };
        assert_eq!(scenario(false, false), (true, false));
        assert_eq!(scenario(false, true), (false, false));
        assert_eq!(scenario(true, true), (false, true));
    }

    /// A rules root the selected mod supplies plays Original AI unless it
    /// sets `[General] VeraAI=` (`vera_ai::mod_scenario_root`); the
    /// installation's root plays VERA AI, with or without a mod.
    #[test]
    fn a_mods_own_rules_play_original_ai_unless_they_ask_for_vera_ai() {
        let vera_ai = |mod_file: Option<(&str, &[u8])>| {
            let game = TestDirectory::new("vera-ai-game");
            game.write("rulesmd.ini", b"[General]\nMaximumQueuedObjects=5\n");
            game.write("artmd.ini", b"[TEST]\nImage=TEST\n");
            let folder = TestDirectory::new("vera-ai-mod");
            let assets = match mod_file {
                Some((name, bytes)) => {
                    folder.write(name, bytes);
                    AssetManager::from_loose_roots_with_mod_for_test(game.path(), folder.path())
                }
                None => AssetManager::from_loose_root_for_test(game.path()),
            };
            let mut owner = RetailRulesSources::select(&assets)
                .unwrap()
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            rules.general.vera_ai
        };
        assert!(vera_ai(None));
        let mod_rules = |root: &'static [u8]| Some(("rulesmd.ini", root));
        assert!(!vera_ai(mod_rules(b"[General]\nMaximumQueuedObjects=5\n")));
        assert!(vera_ai(mod_rules(b"[General]\nVeraAI=yes\n")));
        // An art-only mod plays the installation's rules.
        assert!(vera_ai(Some(("artmd.ini", b"[TEST]\nImage=TEST\n"))));
    }

    #[test]
    fn superweapon_limit_lifts_only_limited_superweapon_buildings() {
        let root = b"[BuildingTypes]\n0=NAMISL\n1=GATECH\n2=GAPOWR\n\
            [SuperWeaponTypes]\n0=NukeSpecial\n1=ForceShieldSpecial\n\
            [NAMISL]\nSuperWeapon=NukeSpecial\nBuildLimit=1\n\
            [GATECH]\nSuperWeapon=ForceShieldSpecial\n[GAPOWR]\nBuildLimit=1\n";
        let scenario = |limit: i32| {
            let mut owner = sources(root)
                .into_owner(Default::default(), Default::default())
                .unwrap();
            owner.set_superweapon_limit(limit);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            let building = |name| {
                let object = rules.object(name).unwrap();
                (object.build_limit, object.super_weapon_per_building)
            };
            (
                [building("NAMISL"), building("GATECH"), building("GAPOWR")],
                owner.personal_rules_compatibility_crc().is_some(),
            )
        };
        let off = ([(1, false), (i32::MAX, false), (1, false)], false);
        assert_eq!(scenario(0), off);
        assert_eq!(scenario(1), off);
        // The silo may be built that many times, each charging its own
        // shot; the Battle Lab keeps no limit and the house's one charge.
        assert_eq!(
            scenario(2),
            ([(2, true), (i32::MAX, false), (1, false)], true)
        );
        assert_eq!(
            scenario(99),
            ([(20, true), (i32::MAX, false), (1, false)], true)
        );
    }

    /// The CnCNet options set what the client's files set on the retail
    /// rules: Engineers Dog Immune makes each engineer Unnatural, each Super
    /// Weapon Set takes the left-out superweapons' buildings off (None also
    /// the Battle Lab's Force Shield, keeping the radar's Spy Plane), and the
    /// left-out ones take no Superweapon Limit; Crate Frequency sets the
    /// crate counts. All off, the rules and the digest stay.
    #[test]
    fn cncnet_options_set_what_the_clients_files_set() {
        let root = b"[InfantryTypes]\n0=E1\n1=ENGINEER\n2=SENGINEER\n\
            [E1]\nStrength=100\n[ENGINEER]\nEngineer=yes\n[SENGINEER]\nEngineer=yes\n\
            [BuildingTypes]\n0=NAMISL\n1=GAWEAT\n2=NAIRON\n3=GACSPH\n4=GATECH\n5=NARADR\n\
            [SuperWeaponTypes]\n0=NukeSpecial\n1=LightningStormSpecial\n\
            2=IronCurtainSpecial\n3=ChronoSphereSpecial\n4=ForceShieldSpecial\n5=SpyPlaneSpecial\n\
            [NukeSpecial]\nType=MultiMissile\n[LightningStormSpecial]\nType=LightningStorm\n\
            [IronCurtainSpecial]\nType=IronCurtain\n[ChronoSphereSpecial]\nType=ChronoSphere\n\
            [ForceShieldSpecial]\nType=ForceShield\n[SpyPlaneSpecial]\nType=SpyPlane\n\
            [NAMISL]\nSuperWeapon=NukeSpecial\nBuildLimit=1\nTechLevel=10\nAIBuildThis=yes\n\
            [GAWEAT]\nSuperWeapon=LightningStormSpecial\nBuildLimit=1\nTechLevel=10\nAIBuildThis=yes\n\
            [NAIRON]\nSuperWeapon=IronCurtainSpecial\nBuildLimit=1\nTechLevel=10\nAIBuildThis=yes\n\
            [GACSPH]\nSuperWeapon=ChronoSphereSpecial\nBuildLimit=1\nTechLevel=10\nAIBuildThis=yes\n\
            [GATECH]\nSuperWeapon=ForceShieldSpecial\nTechLevel=8\nAIBuildThis=yes\n\
            [NARADR]\nSuperWeapon=SpyPlaneSpecial\nTechLevel=3\nAIBuildThis=yes\n\
            [CrateRules]\nCrateMinimum=1\nCrateMaximum=255\n";
        type Scenario = (Vec<(i32, i32, bool, bool)>, [bool; 3], (i32, i32), bool);
        let scenario = |rules: PersonalRules| -> Scenario {
            let mut owner = sources(root)
                .into_owner(Default::default(), Default::default())
                .unwrap();
            owner.use_personal_rules(rules);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            let buildings = ["NAMISL", "GAWEAT", "NAIRON", "GACSPH", "GATECH", "NARADR"]
                .map(|name| {
                    let object = rules.object(name).unwrap();
                    (
                        object.tech_level,
                        object.build_limit,
                        object.ai_build_this,
                        object.super_weapon.as_deref().is_some_and(|sw| {
                            !crate::rules::ini_parser::is_native_none_type_name(sw)
                        }),
                    )
                })
                .to_vec();
            let unnatural =
                ["E1", "ENGINEER", "SENGINEER"].map(|name| rules.object(name).unwrap().unnatural);
            (
                buildings,
                unnatural,
                (rules.crate_rules.minimum, rules.crate_rules.maximum),
                owner.personal_rules_compatibility_crc().is_some(),
            )
        };
        let on = (10, 1, true, true);
        let off = (-1, 0, false, true);
        let lab = (8, i32::MAX, true, true);
        let radar = (3, i32::MAX, true, true);
        let stock = scenario(PersonalRules::default());
        assert_eq!(stock.0, vec![on, on, on, on, lab, radar]);
        assert_eq!(stock.1, [false; 3]);
        assert_eq!(stock.2, (1, 255));
        assert!(!stock.3);

        let mut rules = PersonalRules::default();
        rules.set_engineers_dog_immune(true);
        let immune = scenario(rules.clone());
        assert_eq!(immune.1, [false, true, true]);
        assert_eq!(immune.0, stock.0);
        assert!(immune.3);

        let set = |set: SuperweaponSet| {
            let mut rules = PersonalRules::default();
            rules.set_superweapon_set(set);
            rules.set_superweapon_limit(3);
            scenario(rules).0
        };
        let limited = (10, 3, true, true);
        assert_eq!(
            set(SuperweaponSet::All),
            vec![limited; 4]
                .into_iter()
                .chain([lab, radar])
                .collect::<Vec<_>>()
        );
        assert_eq!(
            set(SuperweaponSet::Strategic),
            vec![limited, limited, off, off, lab, radar]
        );
        assert_eq!(
            set(SuperweaponSet::Tactical),
            vec![off, off, limited, limited, lab, radar]
        );
        assert_eq!(
            set(SuperweaponSet::None),
            vec![off, off, off, off, (8, i32::MAX, true, false), radar]
        );

        let crates = |frequency: CrateFrequency| {
            let mut rules = PersonalRules::default();
            rules.set_crate_frequency(frequency);
            let played = scenario(rules);
            (played.2, played.3)
        };
        assert_eq!(crates(CrateFrequency::Normal), ((1, 255), false));
        assert_eq!(crates(CrateFrequency::Minimal), ((1, 1), true));
        assert_eq!(crates(CrateFrequency::Increased), ((8, 255), true));
        assert_eq!(crates(CrateFrequency::Extreme), ((40, 255), true));
    }
}
