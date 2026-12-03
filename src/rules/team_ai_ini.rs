//! Active-YR AIMD + map registry ingestion.
//!
//! `gamemd.exe` keeps these definitions outside `RulesClass`: fixed
//! `AIMD.INI` records are visited first and the scenario INI then re-reads
//! matching identities in place or appends new ones. This module preserves
//! that source order and raw payload. It does not select AI triggers, create
//! Teams, recruit members, or consume simulation RNG.

use std::collections::BTreeMap;

use crate::assets::asset_manager::AssetManager;
use crate::rules::ini_parser::{IniFile, IniSection, is_native_none_type_name};
use crate::rules::ini_value::{
    crt_atoi, parse_leading_f64, scan_decimal_i32, strtrim_ascii, truncate_native_bytes,
};
use crate::rules::rule_policy::RulePolicy;
use crate::util::native_x87::NativeF64Bits;

const SCRIPT_ACTION_CAPACITY: usize = 50;
const TASK_FORCE_CAPACITY: usize = 6;
const AI_TRIGGER_TOKEN_COUNT: usize = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TeamAiDefinitionSource {
    FixedAimd,
    Scenario,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptActionIni {
    pub action_id: i32,
    pub argument: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptTypeIni {
    pub id: String,
    pub actions: Vec<ScriptActionIni>,
    pub source: TeamAiDefinitionSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskForceEntryIni {
    pub count: i32,
    pub member_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskForceIni {
    pub id: String,
    pub group: i32,
    pub entries: Vec<TaskForceEntryIni>,
    pub source: TeamAiDefinitionSource,
}

/// One TeamType's authored fields after fixed/map current-field overlay.
///
/// Typed consumers resolve only fields backed by their own native evidence;
/// retaining the ordered raw payload prevents later AI-trigger/recruitment
/// work from having to reconstruct the loader. The payload stays private:
/// consumers read it through [`Self::section`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamTypeIni {
    pub id: String,
    fields: IniSection,
    /// Immutable original section for this read transaction. Reference
    /// factories must run once for the actual physical pass, not replay the
    /// accumulated current-field projection and reconstruct a stored pointer.
    physical_read_fields: IniSection,
    pub source: TeamAiDefinitionSource,
}

impl TeamTypeIni {
    /// The overlaid fields as a section for the `read_*` readers.
    pub fn section(&self) -> &IniSection {
        &self.fields
    }

    /// Native reference-resolution readers consume only this transaction's
    /// physical section. Other typed readers keep the existing projection.
    pub(crate) fn physical_read_section(&self) -> &IniSection {
        &self.physical_read_fields
    }

    fn overlay(&mut self, section: &IniSection, source: TeamAiDefinitionSource) {
        // Original TeamType ReadINI6F1371..6F1391 passes retained +F2 to
        // ReadBool5295F0. Preserve reached values through the shared INI
        // projection so malformed later reads keep that field, rather than
        // falling back to its constructor default. Executable controls:
        // tools/spatial_oracle/astar_threat_inputs.json (team_readers).
        self.fields.overlay_rules_pass(section);
        self.physical_read_fields = section.clone();
        self.source = source;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiTriggerOwnerIni {
    All,
    Country(String),
}

/// One AITriggerType after the fixed/map replacement pass.
///
/// The typed fields are limited to storage proven in the active YR raw reader
/// at `0x0041F580`. Token 11 is read and discarded (the `strtok` at
/// `0x0041F942`); 12 is [`Self::side`], 13 [`Self::storage_flag_d1`] and 14
/// [`Self::secondary_team_type`]. `tokens` keeps every token's raw text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiTriggerTypeIni {
    pub id: String,
    pub tokens: [String; AI_TRIGGER_TOKEN_COUNT],
    pub display_name: String,
    pub primary_team_type: Option<String>,
    pub owner: AiTriggerOwnerIni,
    pub condition: i32,
    pub object_type: Option<String>,
    pub comparison_mask: [u8; 32],
    /// Tokens 7, 8 and 9: the weight (`+0xB8`), its minimum (`+0xC0`) and
    /// maximum (`+0xC8`), see [`ai_trigger_weight`].
    pub weights: [NativeF64Bits; 3],
    /// Token 10 (`+0xD0`): the trigger may run in a multiplayer game.
    pub multiplayer: bool,
    /// Token 12 (`+0xAC`): 1, 2 or 3 limits it to side 0, 1 or 2.
    pub side: i32,
    pub storage_flag_d1: bool,
    pub secondary_team_type: Option<String>,
    /// Tokens 15, 16 and 17 (`+0xD2`, `+0xD3`, `+0xD4`): the easy, normal and
    /// hard difficulties it runs at.
    pub difficulty_enabled: [bool; 3],
    pub enabled: bool,
    pub source: TeamAiDefinitionSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeamAiIniDiagnostic {
    MissingDefinitionSection {
        registry: &'static str,
        id: String,
        source: TeamAiDefinitionSource,
    },
    MalformedScriptAction {
        script_id: String,
        key: usize,
        value: String,
        source: TeamAiDefinitionSource,
    },
    MalformedTaskForceEntry {
        task_force_id: String,
        key: usize,
        value: String,
        source: TeamAiDefinitionSource,
    },
    MalformedAiTrigger {
        trigger_id: String,
        token_count: usize,
        source: TeamAiDefinitionSource,
    },
    MalformedAiTriggerComparison {
        trigger_id: String,
        value: String,
        source: TeamAiDefinitionSource,
    },
    UnknownAiTriggerEnable {
        trigger_id: String,
    },
}

impl TeamAiIniDiagnostic {
    fn source(&self) -> TeamAiDefinitionSource {
        match self {
            Self::MissingDefinitionSection { source, .. }
            | Self::MalformedScriptAction { source, .. }
            | Self::MalformedTaskForceEntry { source, .. }
            | Self::MalformedAiTrigger { source, .. }
            | Self::MalformedAiTriggerComparison { source, .. } => *source,
            Self::UnknownAiTriggerEnable { .. } => TeamAiDefinitionSource::Scenario,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TeamAiRegistryCounts {
    pub team_types: usize,
    pub scripts: usize,
    pub task_forces: usize,
    pub ai_triggers: usize,
}

/// Immutable definitions captured immediately after the fixed AIMD pass for
/// each registry. Map overlays may replace the live record, but cannot erase a
/// fixed-source resolution obligation that production loading must validate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct FixedTeamAiDefinitions {
    team_types: Vec<TeamTypeIni>,
    scripts: Vec<ScriptTypeIni>,
    task_forces: Vec<TaskForceIni>,
    ai_triggers: Vec<AiTriggerTypeIni>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TeamTypeReadTransaction {
    id: String,
    definition: Option<TeamTypeIni>,
}

/// Ordered unresolved AI definitions from fixed AIMD and the scenario INI.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeamAiIniRegistry {
    pub team_types: Vec<TeamTypeIni>,
    pub scripts: Vec<ScriptTypeIni>,
    pub task_forces: Vec<TaskForceIni>,
    pub ai_triggers: Vec<AiTriggerTypeIni>,
    pub diagnostics: Vec<TeamAiIniDiagnostic>,
    pub fixed_counts: TeamAiRegistryCounts,
    fixed_definitions: FixedTeamAiDefinitions,
    team_type_read_transactions: Vec<TeamTypeReadTransaction>,
    fixed_team_type_read_count: usize,
    uses_house_team_rules: bool,
}

impl TeamAiIniRegistry {
    /// Load the definitions a scenario installs: the active-YR `AIMD.INI`
    /// root, extended by the scenario INI.
    ///
    /// Retail provenance: `Load_Game_Rules @ 0x0052CD70` opens `AIMD.INI` as
    /// its standalone root, never merged with the Rules layers; the scenario
    /// passes of [`Self::from_sources`] then extend each registry.
    pub fn load_retail(
        assets: &AssetManager,
        scenario: &IniFile,
        rule_policy: RulePolicy,
    ) -> Result<Self, String> {
        Self::load_for_match(
            assets,
            scenario,
            rule_policy,
            crate::rules::retail_sources::AiFile::GameFolder,
        )
    }

    /// [`Self::load_retail`] from the AI INI a match reads
    /// (`retail_sources::match_ai_file`).
    pub fn load_for_match(
        assets: &AssetManager,
        scenario: &IniFile,
        rule_policy: RulePolicy,
        file: crate::rules::retail_sources::AiFile,
    ) -> Result<Self, String> {
        let name = assets.ini_roots().ai();
        let mut fixed = crate::rules::retail_sources::select_ai_ini(assets, file)?;
        // Load_Game_Rules52D378 reads AIMD through ReadCCFile4741F0 with
        // checkDigest=1 before Full_Init68797F..6879DA consumes its registries.
        // Raw source inspection and metadata keep their unchecked INI view.
        fixed.remove_digest_for_checked_load();
        let registry = Self::from_sources(&fixed, scenario, rule_policy);
        // Only a root that is not an AI INI at all is refused. A listed type
        // with no section, or a TaskForce entry that does not scan, is a
        // diagnostic: TeamTypeClass::LoadFromINIList (`0x006F19B0`) allocates
        // each listed type and calls its ReadINI whatever it returns, and
        // TaskForceClass::ReadINI (`0x006E8420`) counts only resolved members.
        // Residual: VERA leaves such a type out where native keeps it with
        // its constructor's values.
        if !registry.fixed_source_has_every_registry() {
            return Err(format!(
                "selected AI root {name} failed structural validation: fixed_counts={:?}, diagnostics={:?}",
                registry.fixed_counts, registry.diagnostics
            ));
        }
        for diagnostic in &registry.diagnostics {
            log::warn!("Team AI INI diagnostic: {diagnostic:?}");
        }
        Ok(registry)
    }

    /// Reproduce the active-YR per-registry fixed/map pass sequence.
    ///
    /// Retail provenance: `ScenarioClass::Full_Init @ 0x00686B20`, exact
    /// calls `0x0068797A..0x006879E3`.
    pub fn from_sources(fixed_aimd: &IniFile, scenario: &IniFile, rule_policy: RulePolicy) -> Self {
        let mut registry = Self {
            uses_house_team_rules: rule_policy.uses_house_team_rules(),
            ..Self::default()
        };

        registry.read_team_types(fixed_aimd, TeamAiDefinitionSource::FixedAimd);
        registry.fixed_counts.team_types = registry.team_types.len();
        registry.fixed_definitions.team_types = registry.team_types.clone();
        registry.fixed_team_type_read_count = registry.team_type_read_transactions.len();
        registry.read_team_types(scenario, TeamAiDefinitionSource::Scenario);

        registry.read_scripts(fixed_aimd, TeamAiDefinitionSource::FixedAimd);
        registry.fixed_counts.scripts = registry.scripts.len();
        registry.fixed_definitions.scripts = registry.scripts.clone();
        registry.read_scripts(scenario, TeamAiDefinitionSource::Scenario);

        registry.read_task_forces(fixed_aimd, TeamAiDefinitionSource::FixedAimd);
        registry.fixed_counts.task_forces = registry.task_forces.len();
        registry.fixed_definitions.task_forces = registry.task_forces.clone();
        registry.read_task_forces(scenario, TeamAiDefinitionSource::Scenario);

        registry.read_ai_triggers(fixed_aimd, TeamAiDefinitionSource::FixedAimd);
        registry.fixed_counts.ai_triggers = registry.ai_triggers.len();
        registry.fixed_definitions.ai_triggers = registry.ai_triggers.clone();
        registry.read_ai_triggers(scenario, TeamAiDefinitionSource::Scenario);
        registry.read_ai_trigger_enables(scenario, registry.uses_house_team_rules);

        registry
    }

    /// Whether the fixed AIMD source produced all four registries: what
    /// [`Self::load_retail`] requires of the selected root.
    pub fn fixed_source_has_every_registry(&self) -> bool {
        self.fixed_counts.team_types > 0
            && self.fixed_counts.scripts > 0
            && self.fixed_counts.task_forces > 0
            && self.fixed_counts.ai_triggers > 0
    }

    /// Whether the required fixed AIMD source produced all four non-empty
    /// registries without a refused definition. Scenario diagnostics do not
    /// invalidate the fixed source because map additions are optional overlays.
    pub fn fixed_source_is_complete(&self) -> bool {
        self.fixed_source_has_every_registry()
            && !self
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.source() == TeamAiDefinitionSource::FixedAimd)
    }

    /// Script action 51 (`0x006EF610`) constructs the AnimType its argument's
    /// low 16 bits index. Loading binds these names tolerantly: native loads
    /// each image in `AnimTypeClass::ReadINI` (`0x00427D00`) or on demand
    /// (`0x00428C30`) and never fails the scenario, so art VERA cannot bind
    /// must not fail the map.
    /// Bound names join the scheduler closure that saved resources rebind.
    pub fn script_anim_class_roots(&self, rules: &crate::rules::ruleset::RuleSet) -> Vec<String> {
        self.scripts
            .iter()
            .flat_map(|script| &script.actions)
            .filter(|action| action.action_id == 51)
            .filter_map(|action| rules.anim_type_runtime_key_by_index(action.argument & 0xffff))
            .map(std::borrow::Cow::into_owned)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub(crate) fn fixed_resolution_view(&self) -> Self {
        Self {
            team_types: self.fixed_definitions.team_types.clone(),
            scripts: self.fixed_definitions.scripts.clone(),
            task_forces: self.fixed_definitions.task_forces.clone(),
            ai_triggers: self.fixed_definitions.ai_triggers.clone(),
            diagnostics: Vec::new(),
            fixed_counts: self.fixed_counts,
            fixed_definitions: self.fixed_definitions.clone(),
            team_type_read_transactions: self.team_type_read_transactions
                [..self.fixed_team_type_read_count]
                .to_vec(),
            fixed_team_type_read_count: self.fixed_team_type_read_count,
            uses_house_team_rules: self.uses_house_team_rules,
        }
    }

    pub(crate) const fn uses_house_team_rules(&self) -> bool {
        self.uses_house_team_rules
    }

    /// TeamTypes are read from fixed AIMD and then from the map before either
    /// referenced registry is populated. Keep every successful read in that
    /// source's encounter order and with the current-field state at that read:
    /// the merged identity vector cannot reconstruct a map pass that lists a
    /// new identity before an override of an existing one.
    pub(crate) fn team_type_read_sequence(&self) -> impl Iterator<Item = &TeamTypeIni> {
        self.team_type_read_transactions
            .iter()
            .filter_map(|read| read.definition.as_ref())
    }

    /// LoadFromINIList6F19B0 constructs before ReadINI6F1A8B, including a
    /// failed section read. Failed reads do not replay reference factories.
    pub(crate) fn team_type_registration_sequence(
        &self,
    ) -> impl Iterator<Item = (&str, Option<&TeamTypeIni>)> {
        self.team_type_read_transactions
            .iter()
            .map(|read| (read.id.as_str(), read.definition.as_ref()))
    }

    /// AbstractType ctor4108B8 copies the stored ID to Name. ReadINI410A91
    /// then reads Name with capacity49/current default, unconditionally.
    /// Physical INI values have no leading whitespace, so subsequent absent
    /// reads are idempotent; the immutable projection needs no Name cache.
    pub(crate) fn team_type_name(&self, stored_id: &str) -> String {
        self.team_types
            .iter()
            .find(|team| team.id.eq_ignore_ascii_case(stored_id))
            .map_or_else(
                || stored_id.to_owned(),
                |team| team.section().read_string("Name", stored_id, 49),
            )
    }

    fn read_team_types(&mut self, ini: &IniFile, source: TeamAiDefinitionSource) {
        let Some(list) = ini.section("TeamTypes") else {
            return;
        };
        let mut index = identity_index(self.team_types.iter().map(|entry| entry.id.as_str()));
        // `0x006F19B0`: each entry through ReadString(0x20); the factory
        // allocates nothing for `none`/`<none>`.
        for key in list.keys() {
            let Some(id) = list
                .read_name(key, 0x20)
                .filter(|id| !is_native_none_type_name(id))
            else {
                continue;
            };
            // LoadFromINIList6F1A30 compares against stored IDs and retains
            // the first constructor spelling. AbstractType::ReadINI410A79
            // then finds the section by that stored ID, not this list token.
            let stored_id = self
                .team_type_read_transactions
                .iter()
                .map(|read| truncate_native_bytes(&read.id, 24))
                .find(|stored| stored.eq_ignore_ascii_case(id))
                .unwrap_or_else(|| truncate_native_bytes(id, 24))
                .to_owned();
            let Some(section) = ini.section(&stored_id) else {
                self.team_type_read_transactions
                    .push(TeamTypeReadTransaction {
                        id: id.to_string(),
                        definition: None,
                    });
                self.diagnostics
                    .push(TeamAiIniDiagnostic::MissingDefinitionSection {
                        registry: "TeamTypes",
                        id: id.to_string(),
                        source,
                    });
                continue;
            };
            let identity = canonical_identity(&stored_id);
            let position = if let Some(position) = index.get(&identity).copied() {
                self.team_types[position].overlay(section, source);
                position
            } else {
                let mut definition = TeamTypeIni {
                    id: stored_id.clone(),
                    fields: IniSection::new(stored_id.clone()),
                    physical_read_fields: IniSection::new(stored_id),
                    source,
                };
                definition.overlay(section, source);
                let position = self.team_types.len();
                index.insert(identity, position);
                self.team_types.push(definition);
                position
            };
            self.team_type_read_transactions
                .push(TeamTypeReadTransaction {
                    id: id.to_string(),
                    definition: Some(self.team_types[position].clone()),
                });
        }
    }

    fn read_scripts(&mut self, ini: &IniFile, source: TeamAiDefinitionSource) {
        let Some(list) = ini.section("ScriptTypes") else {
            return;
        };
        let mut index = identity_index(self.scripts.iter().map(|entry| entry.id.as_str()));
        // `0x00691970`: each entry through ReadString(0x18); the factory
        // allocates nothing for `none`/`<none>`.
        for key in list.keys() {
            let Some(id) = list
                .read_name(key, 0x18)
                .filter(|id| !is_native_none_type_name(id))
            else {
                continue;
            };
            let Some(section) = ini.section(id) else {
                self.diagnostics
                    .push(TeamAiIniDiagnostic::MissingDefinitionSection {
                        registry: "ScriptTypes",
                        id: id.to_string(),
                        source,
                    });
                continue;
            };
            // ScriptTypeClass::Read_INI `0x006918A0`: ReadString 0x80 per
            // numbered key, then `sscanf("%d,%d")` (`0x00723CA0`). A partial
            // scan leaves stale stack values natively; VERA refuses the entry.
            let mut actions = Vec::new();
            for key in 0..SCRIPT_ACTION_CAPACITY {
                let name = key.to_string();
                let Some(value) = section.read_name(&name, 0x80) else {
                    continue;
                };
                let Some([action_id, argument]) = section.read_int_fields_complete(&name, 0x80)
                else {
                    self.diagnostics
                        .push(TeamAiIniDiagnostic::MalformedScriptAction {
                            script_id: id.to_string(),
                            key,
                            value: value.to_string(),
                            source,
                        });
                    continue;
                };
                actions.push(ScriptActionIni {
                    action_id,
                    argument,
                });
            }
            let definition = ScriptTypeIni {
                id: id.to_string(),
                actions,
                source,
            };
            upsert_ordered(&mut self.scripts, &mut index, definition, |entry| &entry.id);
        }
    }

    fn read_task_forces(&mut self, ini: &IniFile, source: TeamAiDefinitionSource) {
        let Some(list) = ini.section("TaskForces") else {
            return;
        };
        let mut index = identity_index(self.task_forces.iter().map(|entry| entry.id.as_str()));
        // `0x006E8220`: each entry through ReadString(0x18); the factory
        // allocates nothing for `none`/`<none>`.
        for key in list.keys() {
            let Some(id) = list
                .read_name(key, 0x18)
                .filter(|id| !is_native_none_type_name(id))
            else {
                continue;
            };
            let Some(section) = ini.section(id) else {
                self.diagnostics
                    .push(TeamAiIniDiagnostic::MissingDefinitionSection {
                        registry: "TaskForces",
                        id: id.to_string(),
                        source,
                    });
                continue;
            };
            // TaskForceClass::Read_INI `0x006E8420`: ReadString 0x80 per
            // numbered key, then `sscanf("%d,%s")` (`0x004C4EF0`) and the
            // member type lookup; an unresolved member adds no entry.
            let mut entries = Vec::new();
            for key in 0..TASK_FORCE_CAPACITY {
                let Some(value) = section.read_name(&key.to_string(), 0x80) else {
                    continue;
                };
                let Some((count, member_type)) = scan_count_and_word(value) else {
                    self.diagnostics
                        .push(TeamAiIniDiagnostic::MalformedTaskForceEntry {
                            task_force_id: id.to_string(),
                            key,
                            value: value.to_string(),
                            source,
                        });
                    continue;
                };
                if !valid_identity(member_type) {
                    self.diagnostics
                        .push(TeamAiIniDiagnostic::MalformedTaskForceEntry {
                            task_force_id: id.to_string(),
                            key,
                            value: value.to_string(),
                            source,
                        });
                    continue;
                }
                entries.push(TaskForceEntryIni {
                    count,
                    member_type: member_type.to_string(),
                });
            }
            // gamemd.exe TaskForceClass::Read_INI6E8420 passes its current
            // +98 Group as ReadInt's default at6E84CD..6E84E2. A reread that
            // omits Group retains it; only the constructor starts at -1.
            let group_default = index
                .get(&canonical_identity(id))
                .map_or(-1, |&position| self.task_forces[position].group);
            let definition = TaskForceIni {
                id: id.to_string(),
                group: section.read_int("Group", group_default),
                entries,
                source,
            };
            upsert_ordered(&mut self.task_forces, &mut index, definition, |entry| {
                &entry.id
            });
        }
    }

    fn read_ai_triggers(&mut self, ini: &IniFile, source: TeamAiDefinitionSource) {
        let Some(section) = ini.section("AITriggerTypes") else {
            return;
        };
        let mut index = identity_index(self.ai_triggers.iter().map(|entry| entry.id.as_str()));
        // AITriggerTypeClass::Read_INI `0x0041F580`: ReadString 0x200, then
        // one `strtok(",")` per field. Native skips a missing field; VERA
        // refuses a record without all eighteen.
        for id in section.keys().filter(|id| valid_identity(id)) {
            let Some(tokens) = section.read_list(id, 0x200) else {
                continue;
            };
            let token_count = tokens.len();
            let Ok(tokens) = <[&str; AI_TRIGGER_TOKEN_COUNT]>::try_from(tokens) else {
                self.diagnostics
                    .push(TeamAiIniDiagnostic::MalformedAiTrigger {
                        trigger_id: id.to_string(),
                        token_count,
                        source,
                    });
                continue;
            };
            let tokens = tokens.map(str::to_string);
            let Some(comparison_mask) = parse_ai_trigger_comparison(&tokens[6]) else {
                self.diagnostics
                    .push(TeamAiIniDiagnostic::MalformedAiTriggerComparison {
                        trigger_id: id.to_string(),
                        value: tokens[6].clone(),
                        source,
                    });
                continue;
            };
            let identity = canonical_identity(id);
            let enabled = index
                .get(&identity)
                .map_or(source == TeamAiDefinitionSource::FixedAimd, |position| {
                    self.ai_triggers[*position].enabled
                });
            let definition = AiTriggerTypeIni {
                id: id.to_string(),
                display_name: tokens[0].clone(),
                primary_team_type: ai_trigger_team_reference(&tokens[1]),
                owner: if tokens[2].eq_ignore_ascii_case("<all>") {
                    AiTriggerOwnerIni::All
                } else {
                    AiTriggerOwnerIni::Country(tokens[2].clone())
                },
                condition: crt_atoi(&tokens[4]),
                object_type: optional_reference(&tokens[5]),
                comparison_mask,
                weights: [
                    ai_trigger_weight(&tokens[7]),
                    ai_trigger_weight(&tokens[8]),
                    ai_trigger_weight(&tokens[9]),
                ],
                // `atoi(token) != 0` (`0x0041F929`..`0x0041FA56`).
                multiplayer: crt_atoi(&tokens[10]) != 0,
                side: crt_atoi(&tokens[12]),
                storage_flag_d1: crt_atoi(&tokens[13]) != 0,
                secondary_team_type: ai_trigger_team_reference(&tokens[14]),
                difficulty_enabled: [
                    crt_atoi(&tokens[15]) != 0,
                    crt_atoi(&tokens[16]) != 0,
                    crt_atoi(&tokens[17]) != 0,
                ],
                tokens,
                enabled,
                source,
            };
            if let Some(position) = index.get(&identity).copied() {
                self.ai_triggers[position] = definition;
            } else {
                index.insert(identity, self.ai_triggers.len());
                self.ai_triggers.push(definition);
            }
        }
    }

    fn read_ai_trigger_enables(&mut self, scenario: &IniFile, force_enabled: bool) {
        let Some(section) = scenario.section("AITriggerTypesEnable") else {
            return;
        };
        let index = identity_index(self.ai_triggers.iter().map(|entry| entry.id.as_str()));
        for id in section.keys() {
            let Some(position) = index.get(&canonical_identity(id)).copied() else {
                self.diagnostics
                    .push(TeamAiIniDiagnostic::UnknownAiTriggerEnable {
                        trigger_id: id.to_string(),
                    });
                continue;
            };
            // `0x0041F451` ReadBool(false): a false authored value disables
            // only when `g_GameMode == 0`; every listed key is enabled in
            // skirmish/MP.
            self.ai_triggers[position].enabled = section.read_bool(id, false) || force_enabled;
        }
    }
}

fn valid_identity(id: &str) -> bool {
    let id = id.trim();
    !id.is_empty() && !id.starts_with('<')
}

fn optional_reference(raw: &str) -> Option<String> {
    valid_identity(raw).then(|| raw.trim().to_string())
}

/// AITriggerTypeClass::ReadINI @ 0x0041F580, original gamemd.exe:
/// both Team buffers copy 24 bytes, overwrite byte 23 with NUL, then call
/// strtrim (0x0041F626..0x0041F63E / 0x0041F9A0..0x0041F9B8).
/// Only the case-insensitive `<none>` sentinel skips the Team lookup.
fn ai_trigger_team_reference(raw: &str) -> Option<String> {
    let name = strtrim_ascii(truncate_native_bytes(raw, 23));
    (!name.eq_ignore_ascii_case("<none>")).then(|| name.to_string())
}

fn parse_ai_trigger_comparison(raw: &str) -> Option<[u8; 32]> {
    let bytes = raw.trim().as_bytes();
    if bytes.len() != 64 {
        return None;
    }

    let mut decoded = [0_u8; 32];
    for (index, slot) in decoded.iter_mut().enumerate() {
        let high = hex_nibble(bytes[index * 2])?;
        let low = hex_nibble(bytes[index * 2 + 1])?;
        *slot = (high << 4) | low;
    }
    Some(decoded)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn canonical_identity(id: &str) -> String {
    id.trim().to_ascii_uppercase()
}

fn identity_index<'a>(ids: impl Iterator<Item = &'a str>) -> BTreeMap<String, usize> {
    ids.enumerate()
        .map(|(position, id)| (canonical_identity(id), position))
        .collect()
}

fn upsert_ordered<T>(
    entries: &mut Vec<T>,
    index: &mut BTreeMap<String, usize>,
    definition: T,
    id: impl Fn(&T) -> &str,
) {
    let identity = canonical_identity(id(&definition));
    if let Some(position) = index.get(&identity).copied() {
        entries[position] = definition;
    } else {
        index.insert(identity, entries.len());
        entries.push(definition);
    }
}

/// One AITrigger weight token as the raw reader stores it
/// (`0x0041F892..0x0041F8AC` and the two after it): CRT `atof`, `Math::ftol`
/// toward zero, the low dword zero-extended and loaded as a 64-bit integer, so
/// a weight is a whole number in `0..2^32` (`-1` reads 4294967295).
fn ai_trigger_weight(token: &str) -> NativeF64Bits {
    use crate::util::native_x87::X87Chop53;
    let parsed = NativeF64Bits::from_bits(parse_leading_f64(token).to_bits());
    let whole = X87Chop53::load_f64(parsed).map_or(0, X87Chop53::ftol_i32_low_masked) as u32;
    NativeF64Bits::from_bits(f64::from(whole).to_bits())
}

/// `sscanf("%d,%s")`: a decimal, a comma right after it, then one
/// whitespace-free word.
fn scan_count_and_word(value: &str) -> Option<(i32, &str)> {
    let mut bytes = value.as_bytes();
    let count = scan_decimal_i32(&mut bytes)?;
    let rest = bytes.strip_prefix(b",")?;
    let rest = &value[value.len() - rest.len()..];
    let is_space = |c: char| matches!(c, '\t'..='\r' | ' ');
    let word = rest
        .trim_start_matches(is_space)
        .split(is_space)
        .next()
        .filter(|word| !word.is_empty())?;
    Some((count, word))
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    fn eighteen_tokens(name: &str, primary: &str) -> String {
        let comparison = "00".repeat(32);
        [
            name,
            primary,
            "<all>",
            "2",
            "4",
            "<none>",
            comparison.as_str(),
            "40.0",
            "10.0",
            "40.0",
            "1",
            "0",
            "1",
            "0",
            "<none>",
            "1",
            "1",
            "1",
        ]
        .join(",")
    }

    fn complete_fixed_aimd() -> IniFile {
        IniFile::from_str(&format!(
            "[TeamTypes]\n0=TEAM\n[TEAM]\nScript=SCRIPT\nTaskForce=FORCE\n\
             [ScriptTypes]\n0=SCRIPT\n[SCRIPT]\n0=2,0\n\
             [TaskForces]\n0=FORCE\n[FORCE]\n0=1,E1\nGroup=-1\n\
             [AITriggerTypes]\nTRIGGER={}\n",
            eighteen_tokens("Trigger", "TEAM")
        ))
    }

    #[test]
    fn ai_team_buffers_cut_before_native_strtrim() {
        let row = eighteen_tokens("Team buffers", "  ABCDEFGHIJKLMNOPQRSTUsuffix")
            .replace(",<none>,1,1,1", ",  x  ,1,1,1");
        let fixed = IniFile::from_str(&format!("[AITriggerTypes]\nA={row}\n"));
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let trigger = &loaded.ai_triggers[0];

        assert_eq!(
            trigger.primary_team_type.as_deref(),
            Some("ABCDEFGHIJKLMNOPQRSTU"),
            "the 23-byte buffer includes leading spaces before strtrim"
        );
        assert_eq!(
            trigger.secondary_team_type.as_deref(),
            Some("x "),
            "native strtrim retains this trailing space after shifting"
        );
        assert_eq!(trigger.tokens[1], "  ABCDEFGHIJKLMNOPQRSTUsuffix");
        assert_eq!(trigger.tokens[14], "  x  ");
    }

    #[test]
    fn ai_team_buffers_preserve_non_ascii_spaces_and_other_angle_names() {
        let row = eighteen_tokens("Team names", "<team>")
            .replace(",<none>,1,1,1", ",\u{a0}TEAM\u{a0},1,1,1");
        let fixed = IniFile::from_str(&format!("[AITriggerTypes]\nA={row}\n"));
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let trigger = &loaded.ai_triggers[0];

        assert_eq!(trigger.primary_team_type.as_deref(), Some("<team>"));
        assert_eq!(
            trigger.secondary_team_type.as_deref(),
            Some("\u{a0}TEAM\u{a0}")
        );
    }

    #[test]
    fn complete_fixed_source_requires_all_four_nonempty_clean_registries() {
        let loaded = TeamAiIniRegistry::from_sources(
            &complete_fixed_aimd(),
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );

        assert_eq!(
            loaded.fixed_counts,
            TeamAiRegistryCounts {
                team_types: 1,
                scripts: 1,
                task_forces: 1,
                ai_triggers: 1,
            }
        );
        assert!(loaded.fixed_source_is_complete());
        assert!(loaded.diagnostics.is_empty());
    }

    #[test]
    fn script_gaps_compact_and_task_forces_stop_after_six_keys() {
        let fixed = IniFile::from_str(
            "[ScriptTypes]\n0=S\n[S]\n0=2,0\n3=-1,9\n49=64,-7\n50=6,2\n\
             [TaskForces]\n0=T\n[T]\n0=-2,E0\n5=3,E5\n6=4,E6\nGroup=-1\n",
        );
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );

        assert_eq!(
            loaded.scripts[0].actions,
            vec![
                ScriptActionIni {
                    action_id: 2,
                    argument: 0
                },
                ScriptActionIni {
                    action_id: -1,
                    argument: 9
                },
                ScriptActionIni {
                    action_id: 64,
                    argument: -7
                },
            ]
        );
        assert_eq!(
            loaded.task_forces[0].entries,
            vec![
                TaskForceEntryIni {
                    count: -2,
                    member_type: "E0".to_string()
                },
                TaskForceEntryIni {
                    count: 3,
                    member_type: "E5".to_string()
                },
            ]
        );
    }

    #[test]
    fn malformed_ai_trigger_is_refused_without_padding() {
        let fixed = IniFile::from_str("[AITriggerTypes]\nBAD=a,b,c\n");
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );

        assert!(loaded.ai_triggers.is_empty());
        assert_eq!(
            loaded.diagnostics,
            vec![TeamAiIniDiagnostic::MalformedAiTrigger {
                trigger_id: "BAD".to_string(),
                token_count: 3,
                source: TeamAiDefinitionSource::FixedAimd,
            }]
        );
    }

    #[test]
    fn malformed_ai_trigger_comparison_is_a_source_tagged_refusal() {
        let fixed = IniFile::from_str(&format!(
            "[AITriggerTypes]\nBAD={}\n",
            [
                "Bad", "<none>", "<all>", "0", "0", "<none>", "0g", "1", "1", "1", "1", "0", "1",
                "0", "<none>", "1", "1", "1",
            ]
            .join(",")
        ));
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );

        assert!(loaded.ai_triggers.is_empty());
        assert_eq!(
            loaded.diagnostics,
            vec![TeamAiIniDiagnostic::MalformedAiTriggerComparison {
                trigger_id: "BAD".to_string(),
                value: "0g".to_string(),
                source: TeamAiDefinitionSource::FixedAimd,
            }]
        );
        assert!(!loaded.fixed_source_is_complete());
    }

    #[test]
    fn sentinel_task_force_member_is_a_source_tagged_refusal() {
        let fixed = IniFile::from_str("[TaskForces]\n0=BAD_FORCE\n[BAD_FORCE]\n0=1,<none>\n");
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );

        assert!(loaded.task_forces[0].entries.is_empty());
        assert_eq!(
            loaded.diagnostics,
            vec![TeamAiIniDiagnostic::MalformedTaskForceEntry {
                task_force_id: "BAD_FORCE".to_string(),
                key: 0,
                value: "1,<none>".to_string(),
                source: TeamAiDefinitionSource::FixedAimd,
            }]
        );
        assert!(!loaded.fixed_source_is_complete());
    }
}
