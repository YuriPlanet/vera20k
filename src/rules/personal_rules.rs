//! The player's own rule switches: Terrain Deformation and the Superweapon
//! Limit of the skirmish page's Game Options and the Options page's Building
//! Production Queue, which a network room's host shares, and the Options
//! page's Original AI, which only offline games play. VERA-only.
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
    /// The per-superweapon limits (`[VERA] SuperweaponLimits=` in VERA.INI and
    /// the Game Options' Superweapons page). Keyed by the name
    /// `SuperWeapon=`/`SuperWeapon2=` writes, so a mod's own supers are
    /// reached by the name the engine reads. A value is that superweapon's
    /// most, 0 keeping it out of the game; a superweapon without an entry
    /// follows [`Self::superweapon_limit`]. Empty while none is set on its own.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    superweapon_limits: std::collections::BTreeMap<String, u8>,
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

    /// The per-superweapon limits the Game Options' Superweapons page writes,
    /// keyed by the name `SuperWeapon=` writes.
    pub fn superweapon_limits(&self) -> &std::collections::BTreeMap<String, u8> {
        &self.superweapon_limits
    }

    /// Sets one superweapon's own limit from that page: 0 keeps it out of the
    /// game and a larger value is at most [`SUPERWEAPON_LIMIT_MAX`]. Taking
    /// the entry back is [`Self::clear_superweapon_limits`], which returns the
    /// superweapon to [`Self::superweapon_limit`].
    pub fn set_superweapon_limit_for(&mut self, name: &str, limit: i32) {
        let limit = limit.clamp(0, i32::from(SUPERWEAPON_LIMIT_MAX)) as u8;
        self.superweapon_limits.insert(name.to_string(), limit);
    }

    pub fn clear_superweapon_limits(&mut self) {
        self.superweapon_limits.clear();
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
            || !self.superweapon_limits.is_empty()
            || self.building_production_queue
            || self.original_ai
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
    /// section's first copy. Map and mode rules still read after it and can
    /// turn any of them off.
    pub(crate) fn scenario_root<'a>(&self, root: &'a IniFile) -> Cow<'a, IniFile> {
        if !self.changes_rules() {
            return Cow::Borrowed(root);
        }
        let mut options = String::new();
        if self.superweapon_limit != 0 || !self.superweapon_limits.is_empty() {
            options.push_str(&superweapon_limit(
                root,
                self.superweapon_limit,
                &self.superweapon_limits,
            ));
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
        // The page is its own switch: it hashes even while the global limit is
        // Off, so two rooms that differ only on it still refuse each other.
        for (name, limit) in &self.superweapon_limits {
            header.push_str(&format!("SuperweaponLimits.{name}={limit}\n"));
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

/// The superweapon names the Game Options' Superweapons page lists: the ones
/// a building with a `BuildLimit=` of its own gives through `SuperWeapon=` or
/// `SuperWeapon2=`, which are the ones a row can change. They come in
/// `[SuperWeaponTypes]` order, then any the list leaves out in
/// `[BuildingTypes]` order. A name is listed once.
pub fn superweapon_names(root: &IniFile) -> Vec<String> {
    let mut given: Vec<&str> = Vec::new();
    let buildings = root.section_or_empty("BuildingTypes");
    for name in buildings.keys().filter_map(|key| buildings.read_name(key, 0x20)) {
        let Some(building) = root.section(name) else {
            continue;
        };
        if !(1..i32::MAX).contains(&building.read_int("BuildLimit", i32::MAX)) {
            continue;
        }
        for field in ["SuperWeapon", "SuperWeapon2"] {
            if let Some(superweapon) = building.read_name(field, 0x20) {
                if !superweapon.is_empty() && !given.contains(&superweapon) {
                    given.push(superweapon);
                }
            }
        }
    }
    let supers = root.section_or_empty("SuperWeaponTypes");
    let mut names: Vec<String> = Vec::new();
    let listed = supers.keys().filter_map(|key| supers.read_name(key, 0x20));
    for name in listed.chain(given.iter().copied()) {
        if given.contains(&name) && !names.iter().any(|seen| seen == name) {
            names.push(name.to_string());
        }
    }
    names
}

/// The Game Options' per-superweapon page as `[VERA] SuperweaponLimits=`
/// writes it: `Name=Value` pairs joined by commas, in name order.
pub fn format_superweapon_limits(
    limits: &std::collections::BTreeMap<String, u8>,
) -> String {
    limits
        .iter()
        .map(|(name, limit)| format!("{name}={limit}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Reads [`format_superweapon_limits`] back. A pair without `=`, a name the
/// rules never read, or a value outside 0 to [`SUPERWEAPON_LIMIT_MAX`] is
/// dropped, so a hand-edited profile line cannot reach the rules.
pub fn parse_superweapon_limits(text: &str) -> std::collections::BTreeMap<String, u8> {
    let mut limits = std::collections::BTreeMap::new();
    for pair in text.split(',') {
        let Some((name, value)) = pair.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let Ok(value) = value.trim().parse::<i32>() else {
            continue;
        };
        if name.is_empty() || !(0..=i32::from(SUPERWEAPON_LIMIT_MAX)).contains(&value) {
            continue;
        }
        limits.insert(name.to_string(), value as u8);
    }
    limits
}

/// Superweapon Limit's rules: each `[BuildingTypes]` entry of `root` whose
/// `SuperWeapon=` or `SuperWeapon2=` names a Super and whose positive
/// `BuildLimit=` is below `limit` (retail's six superweapons, each limited
/// to one) may be built `limit` times, each charging its own shot. A building with
/// no limit, such as a Battle Lab or a radar, keeps the house's one charge.
/// `per_superweapon` narrows this name by name: a superweapon named there takes
/// its own value instead, 0 leaving its building unbuildable, and a building
/// giving several supers takes the narrowest one.
/// Names read as the Rules reader reads them: list entries and Supers into
/// 32 bytes (`RulesClass::Process @ 0x00668BF0`), `BuildLimit=` with its
/// constructor's default, no limit.
fn superweapon_limit(
    root: &IniFile,
    limit: u8,
    per_superweapon: &std::collections::BTreeMap<String, u8>,
) -> String {
    let list = root.section_or_empty("BuildingTypes");
    let mut options = String::new();
    for name in list.keys().filter_map(|key| list.read_name(key, 0x20)) {
        let Some(building) = root.section(name) else {
            continue;
        };
        // The supers this building gives, as the Rules reader reads the names.
        let mut provided: Vec<&str> = Vec::new();
        for key in ["SuperWeapon", "SuperWeapon2"] {
            if let Some(sw) = building.read_name(key, 0x20)
                && !crate::rules::ini_parser::is_native_none_type_name(sw)
            {
                provided.push(sw);
            }
        }
        if provided.is_empty() {
            continue;
        }
        // Counted as the constructor does: no `BuildLimit=` is no limit, so
        // only a building retail already limits can be raised or lowered here.
        let own = building.read_int("BuildLimit", i32::MAX);
        if !(1..i32::MAX).contains(&own) {
            continue;
        }
        // A superweapon named on the page speaks for its building. A building
        // that gives several takes the narrowest limit among them, so one
        // superweapon set to zero keeps the whole building out of the game.
        let named = provided
            .iter()
            .filter_map(|sw| per_superweapon.get(*sw).copied())
            .min();
        let effective = match named {
            // A named limit is exact: it raises, lowers, or at 0 keeps the
            // superweapon out of the game.
            Some(value) => value,
            // An unnamed one follows Superweapon Limit, and only a building
            // below it is raised, as before this page existed.
            None if limit != 0 && (1..i32::from(limit)).contains(&own) => limit,
            None => continue,
        };
        if effective == 0 {
            options.push_str(&format!("[{name}]\nBuildLimit=0\n"));
        } else {
            options.push_str(&format!(
                "[{name}]\nBuildLimit={effective}\nSuperWeaponPerBuilding=yes\n"
            ));
        }
    }
    options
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

    #[test]
    fn the_page_lists_each_superweapon_once_in_list_order_then_by_building() {
        let root = IniFile::from_str(
            "[SuperWeaponTypes]\n0=NukeSpecial\n1=IronCurtainSpecial\n\
             [BuildingTypes]\n0=NAMISL\n1=GAIRON\n2=GATECH\n\
             [NAMISL]\nSuperWeapon=NukeSpecial\nBuildLimit=1\n\
             [GAIRON]\nSuperWeapon=ChronosphereSpecial\nBuildLimit=1\n\
             [GATECH]\nSuperWeapon2=IronCurtainSpecial\nBuildLimit=1\n",
        );
        assert_eq!(
            superweapon_names(&root),
            [
                "NukeSpecial".to_string(),
                "IronCurtainSpecial".to_string(),
                "ChronosphereSpecial".to_string(),
            ]
        );
    }

    /// A row changes only a building with a `BuildLimit=` of its own, so a
    /// superweapon no such building gives has no row: the spy plane and the
    /// paradrops come from buildings a house may build freely.
    #[test]
    fn the_page_lists_only_superweapons_a_limited_building_gives() {
        let root = IniFile::from_str(
            "[SuperWeaponTypes]\n0=NukeSpecial\n1=SpyPlaneSpecial\n2=ParaDropSpecial\n\
             [BuildingTypes]\n0=NAMISL\n1=NARADR\n2=CAAIRP\n\
             [NAMISL]\nSuperWeapon=NukeSpecial\nBuildLimit=1\n\
             [NARADR]\nSuperWeapon=SpyPlaneSpecial\n\
             [CAAIRP]\nSuperWeapon=ParaDropSpecial\nBuildLimit=-1\n",
        );
        assert_eq!(superweapon_names(&root), ["NukeSpecial".to_string()]);
    }

    #[test]
    fn a_named_row_leaves_a_building_without_a_build_limit_alone() {
        let root = b"[BuildingTypes]\n0=NAMISL\n1=NARADR\n2=AMRADR\n\
            [NAMISL]\nSuperWeapon=NukeSpecial\nBuildLimit=1\n\
            [NARADR]\nSuperWeapon=SpyPlaneSpecial\n\
            [AMRADR]\nSuperWeapon=AmericanParaDropSpecial\n";
        let mut owner = sources(root)
            .into_owner(Default::default(), Default::default())
            .unwrap();
        let mut limits = std::collections::BTreeMap::new();
        limits.insert("NukeSpecial".to_string(), 0u8);
        limits.insert("SpyPlaneSpecial".to_string(), 0u8);
        limits.insert("AmericanParaDropSpecial".to_string(), 3u8);
        owner.set_superweapon_limits(&limits);
        let (rules, _, _, _) = owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::empty(),
            )
            .unwrap()
            .into_parts();
        let building = |name: &str| {
            let object = rules.object(name).unwrap();
            (object.build_limit, object.super_weapon_per_building)
        };
        assert_eq!(building("NAMISL"), (0, false));
        // The radar buildings keep no limit and the house's one charge,
        // whatever their rows say.
        assert_eq!(building("NARADR"), (i32::MAX, false));
        assert_eq!(building("AMRADR"), (i32::MAX, false));
    }
    #[test]
    fn a_named_superweapon_takes_its_own_limit_and_zero_keeps_it_out() {
        let root = b"[BuildingTypes]\n0=NAMISL\n1=GAIRON\n2=GATECH\n\
            [NAMISL]\nSuperWeapon=NukeSpecial\nBuildLimit=1\n\
            [GAIRON]\nSuperWeapon=IronCurtainSpecial\nBuildLimit=1\n\
            [GATECH]\nSuperWeapon=IonCannonSpecial\nSuperWeapon2=NukeSpecial\n\
            BuildLimit=1\n";
        let limits = |nuke: i32, ion: i32| {
            let mut owner = sources(root)
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let mut limits = std::collections::BTreeMap::new();
            limits.insert("NukeSpecial".to_string(), nuke as u8);
            limits.insert("IonCannonSpecial".to_string(), ion as u8);
            owner.set_superweapon_limits(&limits);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            let building = |name: &str| {
                let object = rules.object(name).unwrap();
                (object.build_limit, object.super_weapon_per_building)
            };
            [building("NAMISL"), building("GAIRON"), building("GATECH")]
        };
        // A named superweapon takes its own value and leaves the ones the page
        // did not name on Superweapon Limit, which is off here.
        assert_eq!(limits(4, 2), [(4, true), (1, false), (2, true)]);
        // Zero keeps that superweapon's building out of the game, and the
        // building that gives two supers follows the narrower of them.
        assert_eq!(limits(0, 3), [(0, false), (1, false), (0, false)]);
    }
}
