//! VERA-only: the multiplayer rules agreement in parts, so a launcher or a
//! lobby can say which file or setting two players' games disagree on
//! (docs/en/spawn.md, "Rules parts").
//!
//! `ProcessAssets::multiplayer_rules_parts` builds it from the sources
//! `ProcessAssets::multiplayer_rules_digest` digests, one file part per
//! component in that order. The parts never replace the digest: two games
//! play together when their `rules_digest`s agree, and the parts only
//! explain a difference. This module owns the object's shape: its canonical
//! form and digest, and the size cap.

use serde::Serialize;

/// The object's form; a later form gets another number.
pub const VERSION: u8 = 2;
/// The most bytes the serialized object takes: lists are cut to fit.
pub const MAX_BYTES: usize = 8192;
/// The most names one list holds before the cap needs fewer.
const LISTED: usize = 20;
/// The most characters a free-text string keeps when the lists alone do not
/// bring the object under the cap.
const TEXT: usize = 64;

/// This game's rules agreement in parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RulesParts {
    v: u8,
    /// The first 16 hex digits of the SHA-256 of the canonical form: this
    /// object serialized without `digest`, fields in declaration order.
    /// Empty only while that form is serialized.
    #[serde(skip_serializing_if = "String::is_empty")]
    digest: String,
    files: Vec<RulesFile>,
    settings: RulesSettings,
    mod_check: Option<ModCheck>,
}

/// One component of the rules digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RulesFile {
    /// `rules`, `langrule`, `art`, `ai`, `mode`, `theater:<ini name>`,
    /// `tiles`, `mod_files` or `map_additions`.
    pub id: String,
    /// The file name players recognise, never a path.
    pub name: String,
    /// The first 16 hex digits of the component's digest, or `absent`.
    pub digest: String,
    /// `retail`, `loose`, `mix:<archive>`, `mod` or `unknown`.
    pub source: String,
    /// Differs from the retail copy.
    pub changed: bool,
    /// A changed INI's sections that differ from the retail copy, sorted;
    /// with [`Self::sections_more`], which counts the ones left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sections: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sections_more: Option<usize>,
}

/// What the game plays besides its files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RulesSettings {
    pub terrain_deformation: bool,
    pub superweapon_limit: u8,
    /// The Building Production Queue switch. Left out while off, so a game
    /// without it has the parts it had before the switch was named here.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub building_production_queue: bool,
    /// The Fix Original Gameplay Bugs switch
    /// (docs/en/original-bug-fixes.md). Left out while off, so a game
    /// without it has the parts it had before the switch was named here.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fix_original_bugs: bool,
    /// Optional Unit Rebalance switch. Left out while off, so stock games
    /// keep their original parts and digest.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unit_rebalance: bool,
    /// The Dropships switch. Left out while off, so stock games keep their
    /// original parts and digest.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dropship_loadout: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub retail_pathfinding: bool,
    /// Experimental per-factory independent queues. Left out while off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub per_factory_queues: bool,
    /// Offline override. Network rooms keep their own rules and omit it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub production_queue_limit: Option<i32>,
    /// The per-frame Wasm module budget from VERA.INI (`[VERA] WasmBudget`,
    /// RFC 0001); 0 for the mod's own. Left out at 0, so a game without it
    /// has the parts it had before the setting was named here.
    #[serde(skip_serializing_if = "is_zero")]
    pub wasm_budget: u32,
    /// The room switch "Allow automation" (Wasm client modules, RFC 0001
    /// 6i). Left out while off, so a game without it has the parts it had
    /// before the switch was named here.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub automation_allowed: bool,
    /// The Ares setting where it decides which game this is, as the digest
    /// counts it (`ProcessAssets::agreed_ares_setting`): `on`, `off`, or
    /// `auto` for Auto and for a setting that opens the game Auto opens.
    pub ares: &'static str,
    /// `ares.mix` is mounted.
    pub ares_mix: bool,
    /// Effective Kratos behavior of the startup rules. Stock games keep their original parts.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub kratos: bool,
    /// Any NPatch feature or fix plays in the startup rules: a feature key,
    /// `[General] NPatch=yes`, or the launch setting On. Left out while off,
    /// so stock games keep their original parts.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub npatch: bool,
    /// The NPExt fix chains play in the startup rules: `[General] NPatch=yes`
    /// or the launch setting On. Left out while off, so stock games keep their
    /// original parts.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub npatch_fixes: bool,
    /// Phobos plays in the startup rules: a Phobos key, `[General] Phobos=yes`,
    /// or the launch setting On. Left out while off, so stock games keep their
    /// original parts.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub phobos: bool,
    /// The INI roots listed under `resources` and the theater suffix are all
    /// YR's (`ProcessAssets::stock_ini_roots`).
    pub ini_roots_stock: bool,
    /// RA2 Mode is on (docs/en/ra2-mode.md). Left out while off, so a game
    /// without it has the parts it had before the setting was named here.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ra2: bool,
    /// Skirmish crate and tiberium overrides. Absent while the scenario's own
    /// rules stand, so older games keep their original parts and digest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crate_maximum: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crate_minimum: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crate_regen_minutes: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiberium_value_percent: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiberium_growth_percent: Option<u16>,
    /// The INI roots and archive names players' games compare, when a mod
    /// requires Ares or any of them is not YR's; absent otherwise. The rules
    /// digest compares them then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resources: Option<ResourceSelection>,
    #[serde(rename = "mod")]
    pub mod_in_use: Option<ModIdentity>,
    /// The VERA.INI values this game read that its rules digest covers
    /// ([`agreed_ini`]), by section and key, as VERA.INI writes them. Always
    /// sent, defaults included: a launcher writes a host's into its player's
    /// VERA.INI to play the host's game without knowing what each key means,
    /// and names a differing one by its key (AGENTS.md, "Multiplayer rules").
    pub ini: AgreedIni,
}

/// VERA.INI sections, each holding its keys' values as VERA.INI writes them.
pub type AgreedIni =
    std::collections::BTreeMap<&'static str, std::collections::BTreeMap<&'static str, String>>;

/// The VERA.INI keys whose values a launcher's network match plays and its
/// rules digest covers: the launch settings (Ares, Kratos, NPatch, Phobos, RA2
/// Mode)
/// and the player's own rule switches that match plays (`spawn_launch::start_spawn`,
/// which leaves the Building Production Queue and Dropships off). A new
/// VERA.INI setting that changes the digest is named here in the same change.
pub fn agreed_ini(
    ares: crate::util::ares_launch::AresSetting,
    kratos: crate::util::kratos_launch::KratosSetting,
    npatch: crate::util::npatch_launch::NpatchSetting,
    phobos: crate::util::phobos_launch::PhobosSetting,
    ra2: bool,
    personal: &crate::rules::personal_rules::PersonalRules,
) -> AgreedIni {
    let yes_no = |on: bool| if on { "yes" } else { "no" }.to_owned();
    let mut vera = std::collections::BTreeMap::from([
        ("Ares", ares.ini_value().to_owned()),
        ("Kratos", kratos.ini_value().to_owned()),
        ("NPatch", npatch.ini_value().to_owned()),
        ("Phobos", phobos.ini_value().to_owned()),
        ("RA2Mode", yes_no(ra2)),
        ("TerrainDeformation", yes_no(personal.terrain_deformation())),
        ("SuperweaponLimit", personal.superweapon_limit().to_string()),
        ("FixOriginalBugs", yes_no(personal.fix_original_bugs())),
        ("UnitRebalance", yes_no(personal.unit_rebalance())),
        ("WasmBudget", personal.wasm_budget().to_string()),
    ]);
    // Only insert the crate/tiberium keys when set, so a game without these
    // options keeps the exact VERA.INI digest older builds recorded.
    if let Some(max) = personal.crate_maximum() {
        vera.insert("CrateMaximum", max.to_string());
    }
    if let Some(min) = personal.crate_minimum() {
        vera.insert("CrateMinimum", min.to_string());
    }
    if let Some(regen) = personal.crate_regen_minutes() {
        vera.insert("CrateRegen", regen.to_string());
    }
    if let Some(percent) = personal.tiberium_value_percent() {
        vera.insert("TiberiumValuePercent", percent.to_string());
    }
    if let Some(percent) = personal.tiberium_growth_percent() {
        vera.insert("TiberiumGrowthPercent", percent.to_string());
    }
    AgreedIni::from([("VERA", vera)])
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModIdentity {
    pub title: String,
    /// `mod.ini`'s `Version=`; empty without one.
    pub version: String,
}

/// The resources a game selects (`ProcessAssets::resource_selection`), each
/// name lowercased.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResourceSelection {
    /// The selected mod's `mod.ini` requires Ares.
    pub requires_ares: bool,
    /// The Rules, Art, AI, mode and map catalog files, in that order
    /// (`IniRoots::agreed_files`).
    pub roots: Vec<String>,
    /// The expansion and map archive prefixes, the multiplayer and theme
    /// archives and the movie archive prefix, in that order.
    pub archives: Vec<String>,
}

/// Where the mod's files part from its maker's `mod-files.txt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModCheck {
    pub changed: Vec<String>,
    pub missing: Vec<String>,
    pub extra: Vec<String>,
}

/// The first 16 hex digits of a component's digest, or `absent`.
pub fn short_digest(digest: Option<&str>) -> String {
    digest.map_or_else(
        || "absent".to_owned(),
        |digest| digest.get(..16).unwrap_or(digest).to_owned(),
    )
}

impl RulesFile {
    /// A changed INI's differing sections: the first [`LISTED`] and how many
    /// more.
    pub fn set_sections(&mut self, mut sections: Vec<String>) {
        let more = sections.len().saturating_sub(LISTED);
        sections.truncate(LISTED);
        self.sections = Some(sections);
        self.sections_more = Some(more);
    }
}

impl RulesParts {
    pub fn new(
        files: Vec<RulesFile>,
        settings: RulesSettings,
        mod_check: Option<ModCheck>,
    ) -> Self {
        let mut parts = Self {
            v: VERSION,
            digest: String::new(),
            files,
            settings,
            mod_check,
        };
        // The cap cuts lists first, shorter each time, till the object fits;
        // then the free text (names, the mod's title and version, the selected
        // resources), and last the files from the end. The digest is always the emitted object's.
        for limit in [LISTED, 10, 5, 2, 0] {
            parts.limit_lists(limit);
            if parts.fits() {
                return parts;
            }
        }
        parts.shorten_text();
        while !parts.fits() && parts.files.pop().is_some() {}
        parts
    }

    /// Digest the object as it stands and say whether it is under the cap.
    fn fits(&mut self) -> bool {
        self.digest = self.canonical_digest();
        self.json().len() <= MAX_BYTES
    }

    /// Cut each free-text string to [`TEXT`] characters.
    fn shorten_text(&mut self) {
        let shorten = |text: &mut String| {
            if let Some((cut, _)) = text.char_indices().nth(TEXT) {
                text.truncate(cut);
                text.push('…');
            }
        };
        for file in &mut self.files {
            shorten(&mut file.name);
            shorten(&mut file.source);
        }
        if let Some(identity) = &mut self.settings.mod_in_use {
            shorten(&mut identity.title);
            shorten(&mut identity.version);
        }
        if let Some(selection) = &mut self.settings.resources {
            selection
                .roots
                .iter_mut()
                .chain(&mut selection.archives)
                .for_each(shorten);
        }
    }

    /// The object as one line of JSON.
    pub fn json(&self) -> String {
        serde_json::to_string(self).expect("rules parts serialize")
    }

    /// Parts of a game with no file and nothing switched on.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test() -> Self {
        Self::new(
            Vec::new(),
            RulesSettings {
                terrain_deformation: false,
                superweapon_limit: 0,
                building_production_queue: false,
                fix_original_bugs: false,
                unit_rebalance: false,
                dropship_loadout: false,
                retail_pathfinding: false,
                per_factory_queues: false,
                production_queue_limit: None,
                wasm_budget: 0,
                automation_allowed: false,
                ares: "auto",
                ares_mix: false,
                kratos: false,
                npatch: false,
                npatch_fixes: false,
                phobos: false,
                ini_roots_stock: true,
                ra2: false,
                crate_maximum: None,
                crate_minimum: None,
                crate_regen_minutes: None,
                tiberium_value_percent: None,
                tiberium_growth_percent: None,
                resources: None,
                mod_in_use: None,
                ini: AgreedIni::new(),
            },
            None,
        )
    }

    fn canonical_digest(&self) -> String {
        let canonical = Self {
            digest: String::new(),
            ..self.clone()
        };
        short_digest(Some(&crate::util::sha256::sha256_hex(
            canonical.json().as_bytes(),
        )))
    }

    fn limit_lists(&mut self, limit: usize) {
        for file in &mut self.files {
            if let (Some(sections), Some(more)) = (&mut file.sections, &mut file.sections_more) {
                *more += sections.len().saturating_sub(limit);
                sections.truncate(limit);
            }
        }
        if let Some(check) = &mut self.mod_check {
            for list in [&mut check.changed, &mut check.missing, &mut check.extra] {
                list.truncate(limit);
            }
        }
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    fn settings() -> RulesSettings {
        RulesParts::for_test().settings
    }

    fn file(id: &str, changed: bool) -> RulesFile {
        RulesFile {
            id: id.into(),
            name: format!("{id}md.ini"),
            digest: "0123456789abcdef".into(),
            source: if changed { "loose" } else { "retail" }.into(),
            changed,
            sections: None,
            sections_more: None,
        }
    }

    /// The digest is the canonical form's, which the contract fixes byte for
    /// byte: other platforms and the browser give the same.
    #[test]
    fn the_digest_hashes_the_canonical_form_without_itself() {
        let parts = RulesParts::new(vec![file("rules", false)], settings(), None);
        let canonical = r#"{"v":2,"files":[{"id":"rules","name":"rulesmd.ini","digest":"0123456789abcdef","source":"retail","changed":false}],"settings":{"terrain_deformation":false,"superweapon_limit":0,"ares":"auto","ares_mix":false,"ini_roots_stock":true,"mod":null,"ini":{}},"mod_check":null}"#;
        assert_eq!(
            parts.digest,
            &crate::util::sha256::sha256_hex(canonical.as_bytes())[..16]
        );
        assert_eq!(
            parts.json(),
            canonical.replacen(
                r#""v":2,"#,
                &format!(r#""v":2,"digest":"{}","#, parts.digest),
                1
            )
        );
        let mut deformation = settings();
        deformation.terrain_deformation = true;
        assert_ne!(
            RulesParts::new(vec![file("rules", false)], deformation, None).digest,
            parts.digest
        );
        let mut queue = settings();
        queue.building_production_queue = true;
        let queue = RulesParts::new(vec![file("rules", false)], queue, None);
        assert_ne!(queue.digest, parts.digest);
        assert!(
            queue
                .json()
                .contains(r#""superweapon_limit":0,"building_production_queue":true,"#)
        );
        let mut ra2 = settings();
        ra2.ra2 = true;
        let ra2 = RulesParts::new(vec![file("rules", false)], ra2, None);
        assert_ne!(ra2.digest, parts.digest);
        assert!(ra2.json().contains(r#""ini_roots_stock":true,"ra2":true,"#));
    }

    /// The agreed INI is always present in production, defaults included, so
    /// a launcher can copy the host's Phobos setting. It is part of the v2
    /// form; a stock game with the setting left out still names it.
    #[test]
    fn the_production_ini_names_the_phobos_setting() {
        let mut settings = settings();
        settings.ini = agreed_ini(
            crate::util::ares_launch::AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
            crate::util::npatch_launch::NpatchSetting::Auto,
            crate::util::phobos_launch::PhobosSetting::Auto,
            false,
            &crate::rules::personal_rules::PersonalRules::default(),
        );
        let parts = RulesParts::new(Vec::new(), settings, None);
        assert_eq!(parts.v, 2);
        let value: serde_json::Value = serde_json::from_str(&parts.json()).unwrap();
        assert_eq!(value["settings"]["ini"]["VERA"]["Phobos"], "Auto");
    }

    /// Each of the player's own rule switches (`PersonalRules`, which the
    /// rules digest covers through `compatibility_crc`) has its setting
    /// here by the same name, so a launcher can name the one two games
    /// differ on (AGENTS.md, "Multiplayer rules").
    #[test]
    fn every_personal_rules_switch_is_a_setting() {
        let mut all = settings();
        all.building_production_queue = true;
        all.fix_original_bugs = true;
        all.unit_rebalance = true;
        all.dropship_loadout = true;
        all.retail_pathfinding = true;
        all.per_factory_queues = true;
        all.production_queue_limit = Some(250);
        all.wasm_budget = 1;
        all.automation_allowed = true;
        let settings = serde_json::to_value(&all).unwrap();
        // Every switch on, so one left out while off is named too.
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_fix_original_bugs(true);
        own.set_unit_rebalance(true);
        own.set_dropship_loadout(true);
        own.set_production_queue_limit(250);
        own.set_retail_pathfinding(true);
        let personal = serde_json::to_value(own).unwrap();
        for key in personal.as_object().unwrap().keys() {
            assert!(
                settings.get(key).is_some(),
                "PersonalRules::{key} changes the rules digest but is not in RulesSettings"
            );
        }
    }

    /// A changed INI lists twenty sections and counts the rest; the cap cuts
    /// the lists further, sections and the mod's alike, till the object fits.
    #[test]
    fn lists_are_cut_to_twenty_names_and_then_to_the_size_cap() {
        let mut changed = file("art", true);
        changed.set_sections((0..25).map(|index| format!("Section{index:02}")).collect());
        let parts = RulesParts::new(vec![changed.clone()], settings(), None);
        let value: serde_json::Value = serde_json::from_str(&parts.json()).unwrap();
        assert_eq!(value["files"][0]["sections"].as_array().unwrap().len(), 20);
        assert_eq!(value["files"][0]["sections"][19], "Section19");
        assert_eq!(value["files"][0]["sections_more"], 5);

        let long = |prefix: &str| -> Vec<String> {
            (0..20)
                .map(|index| format!("{prefix}/{index}/{}", "x".repeat(150)))
                .collect()
        };
        changed.set_sections(long("Section"));
        let check = ModCheck {
            changed: long("Art"),
            missing: long("Maps"),
            extra: long("Notes"),
        };
        let parts = RulesParts::new(vec![changed], settings(), Some(check));
        let json = parts.json();
        assert!(json.len() <= MAX_BYTES, "{}", json.len());
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let sections = value["files"][0]["sections"].as_array().unwrap().len();
        assert!(sections < 20);
        assert_eq!(value["files"][0]["sections_more"], 20 - sections);
        assert_eq!(
            value["mod_check"]["changed"].as_array().unwrap().len(),
            sections
        );
    }

    /// With every list empty and still too big, the free text is cut and then
    /// the last files dropped: the cap holds, and the digest is the emitted
    /// object's.
    #[test]
    fn the_cap_holds_past_the_lists_with_the_digest_of_what_is_emitted() {
        let long = |name: &str| format!("{name}{}", "x".repeat(3000));
        let mut settings = settings();
        settings.mod_in_use = Some(ModIdentity {
            title: long("Title"),
            version: long("1."),
        });
        let mut additions = file("map_additions", true);
        additions.name = long("Additions");
        let parts = RulesParts::new(vec![additions], settings.clone(), None);
        let value: serde_json::Value = serde_json::from_str(&parts.json()).unwrap();
        assert_eq!(value["files"].as_array().unwrap().len(), 1);
        assert_eq!(
            value["files"][0]["name"].as_str().unwrap().chars().count(),
            TEXT + 1
        );
        assert_eq!(
            value["settings"]["mod"]["title"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            TEXT + 1
        );

        let files: Vec<RulesFile> = (0..200)
            .map(|index| file(&format!("theater:{index}"), false))
            .collect();
        let parts = RulesParts::new(files, settings, None);
        let json = parts.json();
        assert!(json.len() <= MAX_BYTES, "{}", json.len());
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value["files"].as_array().unwrap().len() < 200);
        let canonical = json.replacen(&format!(r#""digest":"{}","#, parts.digest), "", 1);
        assert_eq!(
            parts.digest,
            &crate::util::sha256::sha256_hex(canonical.as_bytes())[..16]
        );
    }

    #[test]
    fn agreed_ini_names_crate_and_tiberium_keys_as_vera_ini_does() {
        let call = |rules: &crate::rules::personal_rules::PersonalRules| {
            agreed_ini(
                crate::util::ares_launch::AresSetting::Auto,
                crate::util::kratos_launch::KratosSetting::Auto,
                crate::util::npatch_launch::NpatchSetting::Auto,
                crate::util::phobos_launch::PhobosSetting::Auto,
                false,
                rules,
            )
        };
        let base = call(&crate::rules::personal_rules::PersonalRules::default());
        for key in [
            "CrateMaximum",
            "CrateMinimum",
            "CrateRegen",
            "TiberiumValuePercent",
            "TiberiumGrowthPercent",
        ] {
            assert!(!base["VERA"].contains_key(key), "unexpected {key}");
        }

        let mut rules = crate::rules::personal_rules::PersonalRules::default();
        rules.set_crate_maximum(64);
        rules.set_crate_minimum(4);
        rules.set_crate_regen_minutes(5);
        rules.set_tiberium_value_percent(200);
        rules.set_tiberium_growth_percent(0);
        let agreed = call(&rules);
        let mut profile =
            crate::app::persistence::options_profile::RetailOptionsProfile::default();
        profile.set_crate_and_tiberium_settings(64, 4, 5, 200, 0);
        let written_bytes = profile.transform_settings(b"");
        let written = String::from_utf8_lossy(&written_bytes);
        for (key, value) in [
            ("CrateMaximum", "64"),
            ("CrateMinimum", "4"),
            ("CrateRegen", "5"),
            ("TiberiumValuePercent", "200"),
            ("TiberiumGrowthPercent", "0"),
        ] {
            assert_eq!(agreed["VERA"].get(key).map(String::as_str), Some(value));
            assert!(
                written.lines().any(|line| line == &format!("{key}={value}")),
                "VERA.INI is missing {key}={value}: {written}"
            );
        }
    }
}
