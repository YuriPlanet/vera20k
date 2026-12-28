//! Modules during rules processing (RFC 0001 sections 2, 3 and 8): the mod's
//! `[VeraWasm]` policy, the map's `VeraMinVersion`, and `vera_init` plus
//! `on_rules` at each module's rules layer.
//!
//! The scenario loader builds a [`PreparedExtModules`] before it processes
//! the rules and hands it to the native rules owner as the
//! [`ExtRulesHook`]. At the mod layer (after `RULESMD.INI`, `LANGRULE.INI`
//! and the mode) a mod module that exports `on_rules` runs `vera_init` and
//! `on_rules`; at the map layer such a map module does. `rules_set` there
//! writes INI text, which the rules owner processes as one more pass before
//! later layers, so the native readers, clamps and postprocessing apply.
//! Once the simulation exists,
//! [`Simulation::install_scenario_ext_modules`](crate::sim::world::Simulation::install_scenario_ext_modules)
//! takes the modules over without running their initialization again; a
//! module without `on_rules` runs `vera_init` there, as before.
//!
//! Initialization here answers what the rules answer: names of rules types,
//! the modules' declared variables (IDs as the match numbers them, from
//! every loaded module's `vera.vars`) and `has_kind`. TeamType names need
//! the map's teams and answer `Unsupported` here.
//!
//! Residuals:
//! - In `vera_init` and `on_rules`, `random` writes 0 with `Ok`: the ABI's
//!   `random` has no status the host can set; the RFC wants `Unsupported`.
//! - `set` on a type reference in `on_rules` answers `Unsupported` instead
//!   of writing the value's INI text.
//! - Lobby and save checks do not compare `on_rules` results; every machine
//!   reproduces them from the same module bytes, and the processed rules a
//!   save carries include them.
//! - The mod's `Api=` and `MapUI=` are read and kept; nothing checks `Api=`
//!   against a module's import version yet, and `MapUI` waits for phase 2.

use vera20k_wasm_ext::client::{CLIENT_FRAME_BUDGET, CLIENT_MAP_FRAME_BUDGET, Source};
use vera20k_wasm_ext::{
    ActionParams, Export, FindPage, Invalid, NAME_MODULE_EVENT, NAME_STRING, NAME_VARIABLE, Query,
    SimHost, SimModule, Status, property_name,
};

use crate::skirmish_launch::BotSeatPolicy;
use super::vars::VarStore;
use super::{
    BOT_FRAME_BUDGET, FRAME_BUDGET, MAP_FRAME_BUDGET, MIN_BUDGET, ModuleSource, ONCE_BUDGET,
    SEAT_BUDGET,
};

/// A budget key's value: at most `ceiling`; below [`MIN_BUDGET`] it is an
/// error naming the key.
fn checked_budget(key: &str, value: i64, ceiling: u64) -> Result<u64, String> {
    match u64::try_from(value) {
        Ok(value) if value >= MIN_BUDGET => Ok(value.min(ceiling)),
        _ => Err(format!(
            "[VeraWasm] {key}={value} is below {MIN_BUDGET} operations per frame"
        )),
    }
}
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::{ExtRulesHook, ExtRulesLayer};
use crate::rules::ruleset::RuleSet;
use crate::sim::headless_scenario::ScenarioModules;

/// How a mod lets map modules show interface (`[VeraWasm] MapUI=`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MapUi {
    #[default]
    Overlay,
    Full,
    No,
}

impl MapUi {
    /// `[VeraWasm] MapUI=` of the mod's own `rulesmd.ini` (the stock one
    /// without a mod). The client reads it when it installs its modules
    /// (`app::ui_modules::install`), for a new match and a restored save
    /// alike: the simulation does not hold it, so a save does not carry it.
    pub fn read(mod_rules: &IniFile) -> Self {
        match mod_rules
            .section_or_empty("VeraWasm")
            .read_name("MapUI", 16)
        {
            Some(name) if name.eq_ignore_ascii_case("full") => Self::Full,
            Some(name) if name.eq_ignore_ascii_case("no") => Self::No,
            _ => Self::Overlay,
        }
    }
}

/// The mod's `rulesmd.ini` `[VeraWasm]` keys (appendix "INI keys"), read
/// from that file alone, without layering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmPolicy {
    /// `Api=`: the API `major.minor` the mod's modules need.
    pub api: Option<String>,
    /// `Budget=`: the mod module's operations per frame.
    pub budget: u64,
    /// `MapBudget=`: the map module's operations per frame.
    pub map_budget: u64,
    /// `SeatBudget=`: what each claimed seat adds to the mod module's
    /// budget (RFC 0001 6i).
    pub seat_budget: u64,
    /// `UIBudget=`: the mod's `ui.wasm` operations per render frame. The
    /// client reads it when it installs its modules
    /// (`app::ui_modules::install`); a value below [`MIN_BUDGET`] refuses
    /// the match here, as the simulation's budgets do.
    pub ui_budget: u64,
    /// `MapUIBudget=`: the map's `ui.wasm` operations per render frame.
    pub map_ui_budget: u64,
    /// `MapWasm=`: whether maps with modules may start under this mod.
    pub map_wasm: bool,
    /// `Controller=`: the lobby offers "mod AI" for computer seats, and
    /// such a seat's house starts with every domain claimed by the mod
    /// module (RFC 6i, `claims`).
    pub controller: bool,
    /// The room switch "Allow automation" (global `AutomationAllowed`,
    /// appendix 7.8): a room setting, not a `[VeraWasm]` key; the loader
    /// sets it from the room's settings
    /// ([`PreparedExtModules::set_automation_allowed`]).
    pub automation_allowed: bool,
}

impl Default for WasmPolicy {
    fn default() -> Self {
        Self {
            api: None,
            budget: FRAME_BUDGET,
            map_budget: MAP_FRAME_BUDGET,
            seat_budget: SEAT_BUDGET,
            ui_budget: CLIENT_FRAME_BUDGET,
            map_ui_budget: CLIENT_MAP_FRAME_BUDGET,
            map_wasm: true,
            controller: false,
            automation_allowed: false,
        }
    }
}

impl WasmPolicy {
    /// Reads `[VeraWasm]` from the mod's own `rulesmd.ini`; `player_budget`
    /// (the room's `[VERA] WasmBudget=`, 0 for none) replaces `Budget=`.
    /// Budgets above the engine ceiling are lowered to it; one below
    /// [`MIN_BUDGET`] refuses the match (RFC 15.4).
    pub fn read(mod_rules: &IniFile, player_budget: u32) -> Result<Self, String> {
        let section = mod_rules.section_or_empty("VeraWasm");
        let budget = |key: &str, default: u64, ceiling: u64| -> Result<u64, String> {
            let value = section.read_int(key, i32::try_from(default).unwrap_or(i32::MAX));
            checked_budget(key, i64::from(value), ceiling)
        };
        let mod_budget = match player_budget {
            0 => budget("Budget", FRAME_BUDGET, FRAME_BUDGET)?,
            value => checked_budget("WasmBudget", i64::from(value), FRAME_BUDGET)?,
        };
        Ok(Self {
            api: section.read_name("Api", 16).map(str::to_owned),
            budget: mod_budget,
            map_budget: budget("MapBudget", MAP_FRAME_BUDGET, FRAME_BUDGET)?,
            seat_budget: budget("SeatBudget", SEAT_BUDGET, SEAT_BUDGET)?,
            ui_budget: budget("UIBudget", CLIENT_FRAME_BUDGET, CLIENT_FRAME_BUDGET)?,
            map_ui_budget: budget("MapUIBudget", CLIENT_MAP_FRAME_BUDGET, CLIENT_FRAME_BUDGET)?,
            map_wasm: section.read_bool("MapWasm", true),
            controller: section.read_bool("Controller", false),
            automation_allowed: false,
        })
    }

    /// A bot's budget is the same for every bot and no key sets it (RFC
    /// 0001 6j).
    pub const fn budget_of(&self, source: ModuleSource) -> u64 {
        match source {
            ModuleSource::Mod | ModuleSource::ModLayer(_) => self.budget,
            ModuleSource::Map => self.map_budget,
            ModuleSource::Bot(_) => BOT_FRAME_BUDGET,
        }
    }

    /// What each claimed seat adds to `source`'s budget: `SeatBudget=`,
    /// nothing for a bot, whose one seat its own budget covers.
    pub const fn seat_budget_of(&self, source: ModuleSource) -> u64 {
        match source {
            ModuleSource::Bot(_) => 0,
            _ => self.seat_budget,
        }
    }

    /// The render-frame budget of the `ui.wasm` from `source`.
    /// Player co-pilots always use the standard client frame budget,
    /// independent of mod/map `[VeraWasm]` overrides.
    pub const fn ui_budget_of(&self, source: Source) -> u64 {
        match source {
            Source::Mod => self.ui_budget,
            Source::Map => self.map_ui_budget,
            Source::Player => CLIENT_FRAME_BUDGET,
        }
    }
}

/// A module loaded for a scenario, initialized during rules processing.
pub(super) struct PreparedModule {
    pub(super) source: ModuleSource,
    /// A bot's file name (`Slot::name`).
    pub(super) name: Option<String>,
    pub(super) module: SimModule,
    pub(super) initialized: bool,
    /// The "mod AI" seats its memory limit counts ([`vera20k_wasm_ext::Limits::with_seats`]).
    pub(super) memory_seats: usize,
}

/// A scenario's modules before the simulation exists: the rules hook.
#[derive(Default)]
pub struct PreparedExtModules {
    pub(super) policy: WasmPolicy,
    pub(super) modules: Vec<PreparedModule>,
    /// Lines the modules logged before the match.
    pub(super) log: Vec<String>,
    /// What the players are told when the match starts
    /// ([`map_wasm_tags_notice`]).
    pub(super) notices: Vec<String>,
    /// The mod's INI triggers (`Wasm.Tags`), built at install.
    pub(super) ini_triggers: super::ini_triggers::IniTriggers,
    /// What the modules' `vera_init` registered at the rules stage; the
    /// simulation takes it over at install.
    pub(super) ini: super::ini_names::IniNames,
}

impl PreparedExtModules {
    /// Read the selected mod's loose rules module through the asset catalogue.
    pub fn read_mod_file(
        assets: &crate::assets::asset_manager::AssetManager,
    ) -> Result<Option<std::sync::Arc<[u8]>>, String> {
        assets
            .read_mod_file_bounded("rules.wasm", crate::map::ext_module_pack::MAX_MODULE_BYTES)
            .map_err(|error| format!("the mod's rules.wasm: {error}"))
    }

    /// Read all mod `rules.wasm` layers in manifest order when running a
    /// Multi-Mod stack, else fall back to [`Self::read_mod_file`].
    pub fn read_mod_files(
        assets: &crate::assets::asset_manager::AssetManager,
    ) -> Result<Vec<(Option<String>, std::sync::Arc<[u8]>)>, String> {
        if let Some(mod_dir) = assets.mod_dir()
            && let Some(manifest) =
                crate::util::multi_mod_manifest::WasmOrderManifest::read_from_mod_dir(mod_dir)?
            && !manifest.rules.is_empty()
        {
            let mut out = Vec::with_capacity(manifest.rules.len());
            for entry in manifest.rules {
                let bytes = crate::util::multi_mod_manifest::read_staged_file_bounded(
                    mod_dir,
                    &entry.relative_path,
                    crate::map::ext_module_pack::MAX_MODULE_BYTES,
                )
                .map_err(|error| format!("the mod's {}: {error}", entry.relative_path))?
                .ok_or_else(|| {
                    format!(
                        "the mod's {} is missing from the staged mod folder",
                        entry.relative_path
                    )
                })?;
                let label = (!entry.label.is_empty()).then_some(entry.label);
                out.push((label, bytes));
            }
            return Ok(out);
        }
        Ok(Self::read_mod_file(assets)?
            .map(|bytes| vec![(None, bytes)])
            .unwrap_or_default())
    }

    /// Loads the selected mod's `rules.wasm` and the map's embedded module,
    /// under the mod's `[VeraWasm]` policy (read from `mod_rules`, the mod's
    /// own `rulesmd.ini`, or the stock one without a mod). Checks the map's
    /// `[Basic] VeraMinVersion=`. An error is the reason the match cannot
    /// start; it names the module.
    pub fn load(
        mod_rules: &IniFile,
        mod_module: Option<&[u8]>,
        map: &IniFile,
        player_budget: u32,
        mod_ai_seats: usize,
    ) -> Result<Self, String> {
        let single = mod_module.map(|bytes| (None, bytes));
        Self::load_many(
            mod_rules,
            single.as_slice(),
            map,
            player_budget,
            mod_ai_seats,
        )
    }

    /// Loads one or more ordered mod `rules.wasm` layers (`Mod`, then
    /// `ModLayer(1..)`), plus the map's embedded module if present.
    pub fn load_many(
        mod_rules: &IniFile,
        mod_modules: &[(Option<String>, &[u8])],
        map: &IniFile,
        player_budget: u32,
        mod_ai_seats: usize,
    ) -> Result<Self, String> {
        if mod_modules.len() > crate::util::multi_mod_manifest::MAX_MOD_LAYERS {
            return Err(format!(
                "too many mod rules.wasm layers (max {})",
                crate::util::multi_mod_manifest::MAX_MOD_LAYERS
            ));
        }
        let current = crate::util::version::GAME_VERSION;
        if let Some(needs) = map
            .section_or_empty("Basic")
            .read_name("VeraMinVersion", 32)
            && !crate::util::version::version_serves(current, needs)
        {
            return Err(format!(
                "this map needs VERA20k {needs} or newer; this is {current}"
            ));
        }
        let policy = WasmPolicy::read(mod_rules, player_budget)?;
        let ini_triggers = super::ini_triggers::IniTriggers::read(mod_rules)
            .map_err(|e| format!("the mod's rulesmd.ini: {e}"))?;
        let mut modules = Vec::new();
        for (idx, (name, bytes)) in mod_modules.iter().enumerate() {
            let source = if idx == 0 {
                ModuleSource::Mod
            } else {
                ModuleSource::ModLayer(idx as u8)
            };
            // A controller mod's module gets memory for each "mod AI" seat
            // of the room (RFC 0001 15.2, 6i). Only layer 0 receives these
            // seats so controller mods should sit first in Multi-Mod order.
            let seats = if policy.controller && idx == 0 {
                mod_ai_seats
            } else {
                0
            };
            let label = name.as_deref().unwrap_or("mod");
            modules.push(PreparedModule {
                source,
                name: name.clone(),
                module: SimModule::load(bytes, source.limits().with_seats(seats))
                    .map_err(|e| format!("the {label} rules.wasm: {e}"))?,
                initialized: false,
                memory_seats: seats,
            });
        }
        let embedded = crate::map::ext_module_pack::rules_module(map)
            .map_err(|e| format!("the map's rules module: {e}"))?;
        if let Some(bytes) = embedded {
            if !policy.map_wasm {
                return Err("the selected mod does not allow maps with Wasm modules \
                     ([VeraWasm] MapWasm=no); choose another map or play without the mod"
                    .to_owned());
            }
            modules.push(PreparedModule {
                source: ModuleSource::Map,
                name: None,
                module: SimModule::load(&bytes, ModuleSource::Map.limits())
                    .map_err(|e| format!("the map's rules module: {e}"))?,
                initialized: false,
                memory_seats: 0,
            });
        }
        // Check notification ID collisions across every ordered pair of modules.
        for i in 0..modules.len() {
            for j in (i + 1)..modules.len() {
                check_notify_collision(&modules[i].module, &modules[j].module)?;
            }
        }
        Ok(Self {
            policy,
            modules,
            log: Vec::new(),
            notices: map_wasm_tags_notice(map).into_iter().collect(),
            ini_triggers,
            ini: Default::default(),
        })
    }

    pub fn policy(&self) -> &WasmPolicy {
        &self.policy
    }

    /// Reads the bots of `launch`'s seats (`bot_files::read_verified`) into
    /// these modules ([`Self::add_bot`]), in seat order: only seats whose
    /// computer the launch still seats, the ones its houses will be given to.
    pub fn add_launch_bots(
        &mut self,
        launch: &crate::skirmish_launch::SkirmishLaunchSession,
    ) -> Result<(), String> {
        if launch.uses_replay_bot_inputs() {
            if !self.modules.is_empty() || launch.bot_houses().is_empty() {
                return Err(
                    "bot input replay requires bot seats and no map or mod controller".into(),
                );
            }
            return Ok(());
        }
        for (seat, _) in launch.bot_houses() {
            let bytes = crate::bot_files::read_verified(seat)?;
            self.add_bot_with_policy(seat.raw_slot_index, &seat.file, &bytes, seat.policy)?;
        }
        Ok(())
    }

    /// Adds the bot module `bytes` for computer seat `seat` (its
    /// `raw_slot_index`), from the file `name` (RFC 0001 6j). A bot never
    /// runs at the rules stage and declares no variables, so one that
    /// exports `on_rules` or has `vera.vars` entries cannot be seated. An
    /// error is what the player is told; the match must not start.
    pub fn add_bot(&mut self, seat: u8, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.add_bot_with_policy(seat, name, bytes, BotSeatPolicy::Compatibility)
    }

    fn add_bot_with_policy(
        &mut self,
        seat: u8,
        name: &str,
        bytes: &[u8],
        policy: BotSeatPolicy,
    ) -> Result<(), String> {
        let source = ModuleSource::Bot(seat);
        let label = super::module_label(source, Some(name));
        if self.modules.iter().any(|m| m.source == source) {
            return Err(format!("{label}: the seat already has a bot"));
        }
        let module = super::load_bot(policy, bytes, source.limits())
            .map_err(|e| format!("{label}: {e}"))?;
        if module.has_export(Export::Rules) {
            return Err(format!(
                "{label} exports on_rules; a bot does not run at the rules stage"
            ));
        }
        if !module.vars().is_empty() {
            return Err(format!(
                "{label} declares variables (vera.vars); a bot declares none"
            ));
        }
        self.modules.push(PreparedModule {
            source,
            name: Some(name.to_owned()),
            module,
            initialized: false,
            memory_seats: 0,
        });
        Ok(())
    }

    /// The room switch "Allow automation" (`PersonalRules::automation_allowed`;
    /// a network room plays its host's), read as the global
    /// `AutomationAllowed`. Off unless set.
    pub fn set_automation_allowed(&mut self, allowed: bool) {
        self.policy.automation_allowed = allowed;
    }

    /// The variables the modules declare, numbered as the match numbers
    /// them (mod module first).
    fn declared_vars(&self) -> VarStore {
        let mut vars = VarStore::default();
        vars.declare(self.modules.iter().map(|m| (m.source, m.module.vars())));
        vars
    }

    /// A module that exports `on_rules` but missed its rules stage: these
    /// modules were not handed to the rules load (or its layer never came).
    pub(super) fn missed_rules_stage(&self) -> Option<ModuleSource> {
        self.modules
            .iter()
            .find(|m| !m.initialized && m.module.has_export(Export::Rules))
            .map(|m| m.source)
    }
}

/// RFC 0001 section 3, step 7: notification names of the mod module
/// (`first`) and the map module (`second`) that differ but share an ID
/// reject the map module, naming both. The same name in both is one
/// notification. Each module's own names were checked at its load.
pub(super) fn check_notify_collision(first: &SimModule, second: &SimModule) -> Result<(), String> {
    match vera20k_wasm_ext::sections::notify_collision(second.notify_names(), first.notify_names())
    {
        Some((map, mods)) => Err(format!(
            "the map's rules module: its notification {map} has the same ID as the mod's {mods}"
        )),
        None => Ok(()),
    }
}

/// RFC section 2: a map's `Wasm.Tags` is ignored, and the players are told.
/// The notice names the map's sections that carry the key; `None` when none
/// does.
fn map_wasm_tags_notice(map: &IniFile) -> Option<String> {
    let sections: Vec<&str> = map
        .section_names()
        .into_iter()
        .filter(|name| {
            map.section(name)
                .is_some_and(|section| section.raw_value("Wasm.Tags").is_some())
        })
        .collect();
    (!sections.is_empty()).then(|| {
        format!(
            "This map sets Wasm.Tags in [{}]. Only a mod's rulesmd.ini binds triggers to \
             types, so the game ignores it; the map's own module can bind in code.",
            sections.join("], [")
        )
    })
}

/// The modules of a scenario load (`ScenarioPlugins::prepare_modules`):
/// `mod_module`, else the selected mod's `rules.wasm` in `assets`, then the
/// map's, under the rules root `mod_rules` the load selected.
pub fn prepare_scenario_modules(
    assets: &crate::assets::asset_manager::AssetManager,
    mod_module: Option<&[u8]>,
    mod_rules: &IniFile,
    map: &IniFile,
    player_budget: u32,
    mod_ai_seats: usize,
    automation_allowed: bool,
) -> Result<Box<dyn ScenarioModules>, String> {
    let mut prepared = match mod_module {
        Some(bytes) => {
            PreparedExtModules::load(mod_rules, Some(bytes), map, player_budget, mod_ai_seats)
        }
        None => {
            let owned = PreparedExtModules::read_mod_files(assets)?;
            let borrowed: Vec<(Option<String>, &[u8])> = owned
                .iter()
                .map(|(name, bytes)| (name.clone(), bytes.as_ref()))
                .collect();
            PreparedExtModules::load_many(mod_rules, &borrowed, map, player_budget, mod_ai_seats)
        }
    }
    .map_err(|error| format!("Wasm extension module: {error}"))?;
    prepared.set_automation_allowed(automation_allowed);
    Ok(Box::new(prepared))
}

impl ScenarioModules for PreparedExtModules {
    fn add_launch_bots(
        &mut self,
        launch: &crate::skirmish_launch::SkirmishLaunchSession,
    ) -> Result<(), String> {
        PreparedExtModules::add_launch_bots(self, launch)
    }

    fn install(
        self: Box<Self>,
        sim: &mut crate::sim::world::Simulation,
        rules: &RuleSet,
        rules_ini: IniFile,
    ) -> Result<(), String> {
        use super::SimExtModulesExt;
        sim.install_scenario_ext_modules(rules, *self, rules_ini)
    }
}

fn matches_layer(source: ModuleSource, layer: ExtRulesLayer) -> bool {
    match layer {
        ExtRulesLayer::Mod => source.is_mod(),
        ExtRulesLayer::Map => source == ModuleSource::Map,
    }
}

impl ExtRulesHook for PreparedExtModules {
    fn runs_at(&self, layer: ExtRulesLayer) -> bool {
        self.modules
            .iter()
            .any(|m| matches_layer(m.source, layer) && m.module.has_export(Export::Rules))
    }

    fn on_rules(
        &mut self,
        layer: ExtRulesLayer,
        merged: &IniFile,
        rules: &RuleSet,
    ) -> Result<Option<IniFile>, String> {
        let vars = self.declared_vars();
        let mut writes = Vec::new();
        let at_layer = self
            .modules
            .iter_mut()
            .filter(|m| matches_layer(m.source, layer) && m.module.has_export(Export::Rules));
        for prepared in at_layer {
            let mut host = RulesHost {
                merged,
                rules,
                vars: &vars,
                source: prepared.source,
                writes: &mut writes,
                log: &mut self.log,
                in_rules: false,
                ini: &mut self.ini,
            };
            let start = host.log.len();
            prepared
                .module
                .call(Export::Init, ONCE_BUDGET, &mut host)
                .map_err(|fault| {
                    super::stop_reason(
                        format!("{:?} module stopped in vera_init: {fault}", prepared.source),
                        host.log[start..].last().map(String::as_str),
                    )
                })?;
            host.in_rules = true;
            // Only this call's lines: `self.log` keeps every line of the
            // rules stage, and nothing drops any before the match starts.
            let start = host.log.len();
            prepared
                .module
                .call(Export::Rules, ONCE_BUDGET, &mut host)
                .map_err(|fault| {
                    super::stop_reason(
                        format!(
                            "{:?} module stopped in on_rules; its rules writes are incomplete: {fault}",
                            prepared.source
                        ),
                        host.log[start..].last().map(String::as_str),
                    )
                })?;
            prepared.initialized = true;
        }
        Ok((!writes.is_empty()).then(|| writes_to_ini(writes)))
    }
}

/// The writes of one layer, in write order, as one INI pass.
fn writes_to_ini(writes: Vec<(String, String, String)>) -> IniFile {
    let mut sections: Vec<IniSection> = Vec::new();
    for (section, key, value) in writes {
        let index = match sections.iter().position(|s| s.name == section) {
            Some(index) => index,
            None => {
                sections.push(IniSection::new(section));
                sections.len() - 1
            }
        };
        sections[index].set(&key, &value);
    }
    IniFile::from_sections(sections)
}

/// Whether a section, key or value can be written as INI text: no line
/// breaks, and no `]` in a section name or `=` in a key.
fn writable(section: &str, key: &str, value: &str) -> bool {
    let line = |text: &str| !text.contains(['\r', '\n', ';']);
    !section.trim().is_empty()
        && !key.trim().is_empty()
        && line(section)
        && line(key)
        && line(value)
        && !section.contains(']')
        && !key.contains('=')
}

/// Reads `[section] key` from merged rules text.
pub(super) fn raw_rules_value(ini: &IniFile, section: &str, key: &str) -> Option<String> {
    ini.section(section)?.raw_value(key).map(str::to_owned)
}

/// The host during `vera_init` and `on_rules`: names, probes, the log and
/// rules text. Everything else answers `Unsupported` (appendix 1.1).
struct RulesHost<'a> {
    merged: &'a IniFile,
    rules: &'a RuleSet,
    /// Every loaded module's declared variables (names only).
    vars: &'a VarStore,
    source: ModuleSource,
    /// This layer's writes so far: (section, key, value).
    writes: &'a mut Vec<(String, String, String)>,
    log: &'a mut Vec<String>,
    /// Inside `on_rules` rather than `vera_init`.
    in_rules: bool,
    /// INI names registered so far.
    ini: &'a mut super::ini_names::IniNames,
}

impl SimHost for RulesHost<'_> {
    fn frame(&mut self) -> i32 {
        0
    }

    fn random(&mut self, _lo: i32, _hi: i32) -> i32 {
        0
    }

    fn log(&mut self, line: &str) {
        log::info!(target: "ext_module", "rules: {line}");
        self.log.push(line.to_owned());
    }

    fn has_kind(&mut self, table: i32, id: i32) -> bool {
        super::has_kind(self.rules, table, id)
    }

    fn lookup(&mut self, kind: i32, name: &str) -> Result<(i32, Status), Invalid> {
        let id = match kind {
            NAME_VARIABLE => self.vars.lookup(self.source, name),
            NAME_STRING => self.ini.string_id(name),
            NAME_MODULE_EVENT => self.ini.event_id(name),
            _ => match super::rules_name_id(self.rules, kind, name) {
                Some(id) => id,
                None => return Ok((-1, Status::Unsupported)),
            },
        };
        Ok(id.map_or((-1, Status::NotFound), |id| (id, Status::Ok)))
    }

    fn name_of(&mut self, kind: i32, id: i32) -> Result<(String, Status), Invalid> {
        let name = match kind {
            NAME_VARIABLE => return super::variable_name(self.vars, id),
            NAME_STRING | NAME_MODULE_EVENT => return Ok(super::ini_name_of(self.ini, kind, id)),
            _ => match super::rules_id_name(self.rules, kind, id) {
                Some(name) => name,
                None => return Ok((String::new(), Status::Unsupported)),
            },
        };
        super::name_answer(name, kind, id)
    }

    fn get(&mut self, reference: i64, prop: i32) -> Result<(i64, Status), Invalid> {
        // Only type references are readable here (appendix 1.1); a type's
        // `Name` gets its string ID as in a match.
        let name = property_name(prop).unwrap_or_default();
        match super::decode_ref(reference)? {
            Some(super::Ref::Type { kind, id }) if self.in_rules && name == "Name" => {
                let rules = self.rules;
                Ok(match super::props::type_name(rules, kind, id)? {
                    Some(text) => (i64::from(self.ini.intern(text)), Status::Ok),
                    None => (0, Status::Unsupported),
                })
            }
            Some(super::Ref::Type { kind, id }) if self.in_rules => {
                super::type_property(self.rules, kind, id, name)
            }
            _ => Ok((0, Status::Unsupported)),
        }
    }

    fn set(&mut self, _reference: i64, _prop: i32, _value: i64) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }

    fn find(&mut self, _query: &Query, _cap: usize) -> Result<(FindPage, Status), Invalid> {
        Ok((FindPage::default(), Status::Unsupported))
    }

    fn var_get(&mut self, _scope: i64, _var: i32) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }

    fn var_set(&mut self, _scope: i64, _var: i32, _value: i64) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }

    fn action(
        &mut self,
        _kind: i32,
        _target: i64,
        _params: &ActionParams,
        _text: &str,
    ) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }

    fn rules_get(&mut self, section: &str, key: &str) -> Result<(Option<String>, Status), Invalid> {
        // `rules_get` is not available in `vera_init` (RFC 8).
        if !self.in_rules {
            return Ok((None, Status::Unsupported));
        }
        // This layer's own writes first, latest first, then the rules
        // processed before the layer.
        let written = self
            .writes
            .iter()
            .rev()
            .find(|(s, k, _)| s.eq_ignore_ascii_case(section) && k.eq_ignore_ascii_case(key));
        let value = match written {
            Some((_, _, value)) => Some(value.clone()),
            None => raw_rules_value(self.merged, section, key),
        };
        Ok((value, Status::Ok))
    }

    fn rules_set(&mut self, section: &str, key: &str, value: &str) -> Result<Status, Invalid> {
        if !self.in_rules {
            return Ok(Status::Unsupported);
        }
        if !writable(section, key, value) {
            return Ok(Status::Refused);
        }
        self.writes
            .push((section.to_owned(), key.to_owned(), value.to_owned()));
        Ok(Status::Ok)
    }

    fn ini_register(
        &mut self,
        kind: i32,
        section: i32,
        name: &str,
        key: i32,
    ) -> Result<(i32, Status), Invalid> {
        self.ini.register(self.source, kind, section, name, key)
    }

    fn order(&mut self, _house: i64, _order: &vera20k_wasm_ext::Order) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }
}

#[cfg(all(test, tests_sim_ext))]
mod tests {
    use super::*;

    #[test]
    fn bot_init_obeys_launch_policy_before_house_assignment() {
        use crate::sim::ext_modules::{ExtModulesSlotExt, SimExtModulesExt};
        use crate::sim::world::Simulation;

        let guest = wat::parse_str(r#"(module
            (import "vera:sim@1.0" "rules_get"
                (func $read (param i32 i32 i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 32) "HousesPublic0")
            (func (export "vera_init")
                (i32.store (i32.const 0) (call $read (i32.const 32) (i32.const 6)
                    (i32.const 44) (i32.const 1) (i32.const 64) (i32.const 32) (i32.const 8)))
                (i32.store (i32.const 4) (call $read (i32.const 38) (i32.const 6)
                    (i32.const 44) (i32.const 1) (i32.const 96) (i32.const 32) (i32.const 12)))))"#)
            .unwrap();
        let rules = RuleSet::from_ini(&IniFile::empty()).unwrap();
        for (policy, hidden) in [
            (BotSeatPolicy::Compatibility, Status::Ok),
            (BotSeatPolicy::StandardPlayer, Status::Refused),
        ] {
            let mut prepared = PreparedExtModules::default();
            prepared.add_bot_with_policy(0, "probe.wasm", &guest, policy).unwrap();
            let mut sim = Simulation::with_seed(7);
            sim.install_scenario_ext_modules(
                &rules, prepared, IniFile::from_str("[Houses]\n0=Private\n[Public]\n0=Open\n"),
            ).unwrap();
            assert!(sim.ext_modules().claims().bot_house(0).is_none());
            let bytes = sim.ext_modules().slot_memory_for_test(0);
            assert_eq!(&bytes[..4], &(hidden as i32).to_le_bytes());
            assert_eq!(&bytes[4..8], &(Status::Ok as i32).to_le_bytes());
            assert_eq!(&bytes[96..100], b"Open");
        }
    }

    fn policy(text: &str) -> Result<WasmPolicy, String> {
        WasmPolicy::read(&IniFile::from_str(text), 0)
    }

    #[test]
    fn ui_budgets_default_clamp_and_refuse_like_the_simulation_budgets() {
        let stock = policy("").expect("no keys reads");
        assert_eq!(stock.ui_budget_of(Source::Mod), CLIENT_FRAME_BUDGET);
        assert_eq!(stock.ui_budget_of(Source::Map), CLIENT_MAP_FRAME_BUDGET);
        let set = policy("[VeraWasm]\nUIBudget=300000\nMapUIBudget=900000\n").expect("reads");
        assert_eq!(
            (set.ui_budget, set.map_ui_budget),
            (300_000, CLIENT_FRAME_BUDGET)
        );
        let low = policy("[VeraWasm]\nMapUIBudget=19999\n").expect_err("refused");
        assert!(low.contains("MapUIBudget=19999"), "{low}");
    }

    /// The TypeScript SDK's line before its trap.
    const ABORT: &str = "abort: Index out of range at assembly/index.ts:42:7";
    /// Lines with characters the stop reason escapes.
    const ESCAPED: &str = "第一行\n\"第二行\"";

    /// Why a mod module whose `vera_init` and `on_rules` run `init` and
    /// `rules` stops the rules load. `(log N)` logs line N: `init ran`,
    /// [`ABORT`], 200 `x`, [`ESCAPED`] or 100 U+0001.
    fn rules_stop(init: &str, rules: &str) -> String {
        let (x, ctrl) = ("x".repeat(200), "\u{1}".repeat(100));
        let lines = ["init ran", ABORT, &x, ESCAPED, &ctrl];
        let (mut data, mut init, mut rules) = (String::new(), init.to_owned(), rules.to_owned());
        for (index, line) in lines.into_iter().enumerate() {
            let offset = index * 256;
            let bytes: String = line.bytes().map(|b| format!("\\{b:02x}")).collect();
            data += &format!("(data (i32.const {offset}) \"{bytes}\")\n");
            let call = format!(
                "(call $log (i32.const {offset}) (i32.const {}))",
                line.len()
            );
            init = init.replace(&format!("(log {index})"), &call);
            rules = rules.replace(&format!("(log {index})"), &call);
        }
        let module = wat::parse_str(format!(
            r#"(module
  (import "vera:sim@1.0" "log" (func $log (param i32 i32)))
  (memory (export "memory") 1)
  {data}
  (func (export "vera_init") {init})
  (func (export "on_rules") {rules}))"#
        ))
        .expect("test module parses");
        let empty = IniFile::empty();
        let mut modules = PreparedExtModules::load(&empty, Some(&module), &empty, 0, 0)
            .expect("the module loads");
        let rule_set = RuleSet::from_ini(&empty).expect("empty rules read");
        match modules.on_rules(ExtRulesLayer::Mod, &empty, &rule_set) {
            Err(reason) => reason,
            Ok(_) => panic!("the module ran to the end"),
        }
    }

    #[test]
    fn a_rules_stop_quotes_the_last_line_the_module_logged_in_that_call() {
        let in_rules = "Mod module stopped in on_rules; its rules writes are incomplete: \
                        trapped: wasm `unreachable` instruction executed";
        assert_eq!(
            rules_stop("(log 0)", "(log 0) (log 1) unreachable"),
            format!("{in_rules}; its last log line: {ABORT:?}")
        );
        // A line `vera_init` logged is not why `on_rules` stopped.
        assert_eq!(rules_stop("(log 0)", "unreachable"), in_rules);
        assert_eq!(
            rules_stop("(log 1) unreachable", ""),
            format!(
                "Mod module stopped in vera_init: trapped: wasm `unreachable` instruction \
                 executed; its last log line: {ABORT:?}"
            )
        );
        // Line breaks and quotes are escaped; other characters stay.
        assert_eq!(
            rules_stop("", "(log 3) unreachable"),
            format!("{in_rules}; its last log line: {ESCAPED:?}")
        );
        // At most SHOWN_LOG_CHARS characters once escaped: 160 `x`, or 32
        // U+0001, each escaped as the 5 characters `\u{1}`.
        let limit = super::super::SHOWN_LOG_CHARS;
        assert_eq!(
            rules_stop("", "(log 2) unreachable"),
            format!("{in_rules}; its last log line: {:?}", "x".repeat(limit))
        );
        assert_eq!(
            rules_stop("", "(log 4) unreachable"),
            format!(
                "{in_rules}; its last log line: {:?}",
                "\u{1}".repeat(limit / 5)
            )
        );
    }

    #[test]
    fn multi_mod_layers_order_isolate_and_share_mod_var_lookup() {
        assert!(ModuleSource::Mod < ModuleSource::ModLayer(1));
        assert!(ModuleSource::ModLayer(1) < ModuleSource::ModLayer(2));
        assert!(ModuleSource::ModLayer(31) < ModuleSource::Map);
        assert!(ModuleSource::Map < ModuleSource::Bot(0));

        // Verify distinct deterministic RNG tags and unchanged stock tags.
        assert_eq!(ModuleSource::Mod.tag(), 0);
        assert_eq!(ModuleSource::Map.tag(), 1);
        assert_eq!(ModuleSource::Bot(0).tag(), 2);
        assert_eq!(ModuleSource::ModLayer(1).tag(), 0x1081);
        assert_ne!(
            ModuleSource::ModLayer(1).tag() as u8,
            ModuleSource::Map.tag() as u8
        );
        assert_ne!(
            ModuleSource::ModLayer(2).tag() as u8,
            ModuleSource::Bot(0).tag() as u8
        );
        assert_ne!(ModuleSource::ModLayer(1).tag(), ModuleSource::ModLayer(2).tag());

        // VarStore::lookup(ModuleSource::Mod, ...) resolves variables declared in ModLayer(1).
        let mut vars = crate::sim::ext_state::vars::VarStore::default();
        let decl = vera20k_wasm_ext::VarDecl {
            name: "FuelUsed".into(),
            scope: vera20k_wasm_ext::VarScope::Object,
            default: 0,
            visibility: vera20k_wasm_ext::Visibility::Public,
        };
        vars.declare(std::iter::once((
            ModuleSource::ModLayer(1),
            std::slice::from_ref(&decl),
        )));
        assert!(vars.lookup(ModuleSource::Mod, "FuelUsed").is_some());
        assert!(vars.lookup(ModuleSource::Mod, "mod.FuelUsed").is_some());
        assert!(vars.lookup(ModuleSource::Map, "FuelUsed").is_none());

        // Layer 0 (Mod) must still resolve its own variable even when ModLayer(1)
        // declares the same name; engine lookup(Mod, "OnlyInLayer1") still finds it.
        let shared = vera20k_wasm_ext::VarDecl {
            name: "Shared".into(),
            scope: vera20k_wasm_ext::VarScope::Object,
            default: 0,
            visibility: vera20k_wasm_ext::Visibility::Public,
        };
        let mut layered_vars = crate::sim::ext_state::vars::VarStore::default();
        layered_vars.declare(
            [
                (ModuleSource::Mod, std::slice::from_ref(&shared)),
                (ModuleSource::ModLayer(1), std::slice::from_ref(&shared)),
                (ModuleSource::ModLayer(1), std::slice::from_ref(&decl)),
            ]
            .into_iter(),
        );
        let mod_shared = layered_vars.lookup(ModuleSource::Mod, "Shared").unwrap();
        let layer_shared = layered_vars
            .lookup(ModuleSource::ModLayer(1), "Shared")
            .unwrap();
        assert_ne!(mod_shared, layer_shared);
        assert_eq!(layered_vars.declared_by(mod_shared), Some(ModuleSource::Mod));
        assert_eq!(
            layered_vars.declared_by(layer_shared),
            Some(ModuleSource::ModLayer(1))
        );
        assert!(layered_vars.lookup(ModuleSource::Mod, "FuelUsed").is_some());

        // Two minimal valid rules.wasm modules loaded via PreparedExtModules::load_many.
        use crate::sim::ext_modules::SimExtModulesExt;
        use crate::sim::world::Simulation;
        let minimal = wat::parse_str(
            r#"(module
                (memory (export "memory") 1)
                (func (export "vera_init"))
                (func (export "on_rules"))
                (func (export "on_frame"))
            )"#,
        )
        .unwrap();
        let empty = IniFile::empty();
        let rules = RuleSet::from_ini(&empty).unwrap();
        let mut prepared = PreparedExtModules::load_many(
            &empty,
            &[
                (Some("Base".into()), &minimal),
                (Some("Addon".into()), &minimal),
            ],
            &empty,
            0,
            0,
        )
        .unwrap();
        assert_eq!(prepared.modules.len(), 2);
        assert_eq!(prepared.modules[0].source, ModuleSource::Mod);
        assert_eq!(prepared.modules[1].source, ModuleSource::ModLayer(1));
        assert!(prepared.runs_at(ExtRulesLayer::Mod));
        assert!(prepared.on_rules(ExtRulesLayer::Mod, &empty, &rules).is_ok());

        let mut sim = Simulation::with_seed(42);
        sim.install_scenario_ext_modules(&rules, prepared, empty)
            .unwrap();
        // Faulting Mod leaves ModLayer(1) active and enabled.
        super::super::disable_ext_module(
            &mut sim,
            0,
            Export::Frame,
            vera20k_wasm_ext::Fault::Trap("boom".into()),
        );
        let status = sim.ext_modules().status();
        assert_eq!(status[0].0, ModuleSource::Mod);
        assert!(status[0].1.is_some());
        assert_eq!(status[1].0, ModuleSource::ModLayer(1));
        assert!(status[1].1.is_none());
    }

    #[test]
    fn an_ini_trigger_reaches_the_stacked_mod_that_has_its_action() {
        use crate::sim::ext_modules::SimExtModulesExt;
        use crate::sim::ext_modules::ini_triggers::IniTriggers;
        use crate::sim::world::Simulation;

        let base = wat::parse_str(r#"(module (memory (export "memory") 1))"#).unwrap();
        let addon = wat::parse_str(
            r#"(module
                (@custom "vera.delivery" "\01\00\04\00\00\80\03\00\00")
                (@custom "vera.actions" "\01\01\00\00\00\07\00giPanic\07\00\00\00")
                (memory (export "memory") 1)
                (func (export "on_events") (param i32 i32)))"#,
        )
        .unwrap();
        let empty = IniFile::empty();
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=125\n",
        ))
        .unwrap();
        let install = |action: &str| {
            let modules: [(Option<String>, &[u8]); 2] =
                [(Some("Base".into()), &base), (Some("Addon".into()), &addon)];
            let prepared = PreparedExtModules::load_many(&empty, &modules, &empty, 0, 0).unwrap();
            let mut sim = Simulation::with_seed(42);
            sim.install_scenario_ext_modules(&rules, prepared, IniFile::empty())
                .unwrap();
            let triggers = IniTriggers::read(&IniFile::from_str(&format!(
                "[E1]\nWasm.Tags=PanicTag\n[PanicTag]\nTrigger=Panic\n\
                 [Panic]\nEvent=TakeDamage\nAction=Wasm:{action}\nRepeat=Repeating\n"
            )))
            .unwrap();
            sim.install_ini_triggers(&rules, &triggers)
        };
        install("giPanic").unwrap();
        assert!(install("nobodyHasThis").is_err());
    }

    #[test]
    fn read_mod_files_loads_nested_vera_multimod_rules_via_asset_manager() {
        use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};

        let base = TestDirectory::new("rules-multimod-base");
        let staged = TestDirectory::new("rules-multimod-staged");
        let manifest_dir = staged.path().join(crate::util::multi_mod_manifest::DIR_NAME);
        std::fs::create_dir_all(&manifest_dir).unwrap();
        std::fs::write(manifest_dir.join("00-rules.wasm"), b"layer-zero").unwrap();
        std::fs::write(manifest_dir.join("01-rules.wasm"), b"layer-one").unwrap();
        let manifest = crate::util::multi_mod_manifest::WasmOrderManifest {
            rules: vec![
                crate::util::multi_mod_manifest::WasmLayerEntry {
                    relative_path: "vera-multimod/00-rules.wasm".into(),
                    label: "ModA".into(),
                    storage_key: String::new(),
                    rules_layer: None,
                },
                crate::util::multi_mod_manifest::WasmLayerEntry {
                    relative_path: "vera-multimod/01-rules.wasm".into(),
                    label: "ModB".into(),
                    storage_key: String::new(),
                    rules_layer: None,
                },
            ],
            ui: Vec::new(),
        };
        std::fs::write(
            staged.path().join(crate::util::multi_mod_manifest::WASM_MANIFEST),
            manifest.encode(),
        )
        .unwrap();

        let assets = AssetManager::from_loose_roots_with_mod_for_test(base.path(), staged.path());
        let loaded = PreparedExtModules::read_mod_files(&assets).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].0.as_deref(), Some("ModA"));
        assert_eq!(&*loaded[0].1, b"layer-zero");
        assert_eq!(loaded[1].0.as_deref(), Some("ModB"));
        assert_eq!(&*loaded[1].1, b"layer-one");
    }
}
