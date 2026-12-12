use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Build identity emitted by `vera20k --probe --version` and `vera20k --probe`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuildIdentity {
    #[serde(default)]
    pub package_version: String,
    #[serde(default)]
    pub network_build: String,
    #[serde(default)]
    pub phobos: bool,
    #[serde(default)]
    pub npatch: bool,
    #[serde(default)]
    pub verax: bool,
    #[serde(default)]
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Typed response of `vera20k --probe --version`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VeraVersionReport {
    #[serde(default)]
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_identity: Option<BuildIdentity>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeRulesFile {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub digest: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sections: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sections_more: Option<u64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeRulesParts {
    #[serde(default)]
    pub v: u32,
    #[serde(default)]
    pub digest: String,
    #[serde(default)]
    pub files: Vec<ProbeRulesFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Value>,
    #[serde(default)]
    pub mod_check: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeGameMode {
    #[serde(default)]
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub rules_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline_rules_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules_parts: Option<ProbeRulesParts>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeMapInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub byte_length: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_start_waypoints: Option<i32>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeCountry {
    #[serde(default)]
    pub index: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub side: Option<i64>,
    #[serde(default)]
    pub selectable: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeColor {
    #[serde(default)]
    pub index: u32,
    #[serde(default)]
    pub name: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeCampaignMission {
    #[serde(default)]
    pub scenario: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub briefing: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeCampaign {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub scenario: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debug_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missions: Option<Vec<ProbeCampaignMission>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeQuickMatchMap {
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub name: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeBot {
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeRoomAgreement {
    #[serde(default)]
    pub rules_digest: String,
    #[serde(default)]
    pub official_rules_version: String,
    #[serde(default)]
    pub official_rules_digest: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Typed response of `vera20k --probe`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeReport {
    #[serde(default)]
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_identity: Option<BuildIdentity>,
    #[serde(default)]
    pub rules_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules_parts: Option<ProbeRulesParts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_modes: Option<Vec<ProbeGameMode>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<ProbeMapInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countries: Option<Vec<ProbeCountry>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<Vec<ProbeColor>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_start_waypoints: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campaigns: Option<Vec<ProbeCampaign>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_match_maps: Option<Vec<ProbeQuickMatchMap>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generate_map: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_offline_houses: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_starts: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooperative_shared_starts: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spectators_alone: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub house_bots: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bots: Option<Vec<ProbeBot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<ProbeRoomAgreement>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Typed response of `vera20k --generate-map` augmented with launcher output paths.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GeneratedMapResult {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub byte_length: u64,
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub players: u32,
    #[serde(default, rename = "outputPath")]
    pub output_path: String,
    #[serde(default)]
    pub filename: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
