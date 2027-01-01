//! Room stages for the campaigns already installed with the game or mod.
//! Only the local campaign registry supplies filenames. A peer can select
//! an entry and prove the same content, never supply a path for us to open.

use super::{CampaignManifest, CampaignSeries, MissionKeys, ProcessAssets, is_logical_name};
use crate::app::campaign_victory_plan::{MapSelectPick, map_select, map_select_stage_of};
use crate::rules::campaigns::CampaignDefinition;
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_sources::SelectedIni;
use anyhow::{Context, Result, ensure};
use std::fmt::Write;

// A directory entry cannot contain a slash, so these IDs never shadow a
// series in campaigns/. The index also distinguishes repeated client IDs.
const PREFIX: &str = "installed/";

pub(super) fn index(id: &str) -> Option<usize> {
    id.strip_prefix(PREFIX)?.parse().ok()
}

fn selection(process: &ProcessAssets) -> Option<SelectedIni> {
    // Imported client rows are individual missions, independent of the
    // campaigns in the installation underneath that client.
    if process.campaigns()?.is_client_catalog() {
        return None;
    }
    let assets = process.manager()?;
    crate::rules::retail_sources::select_ini(assets, assets.ini_roots().mapsel()).ok()
}

pub(super) fn manifest(process: &ProcessAssets, index: usize) -> Result<CampaignManifest> {
    let campaign = process
        .campaigns()
        .and_then(|campaigns| campaigns.get(index))
        .context("installed campaign is unavailable")?;
    Ok(entry(
        index,
        campaign,
        selection(process).as_ref().map(|selected| &selected.ini),
    )?
    .manifest)
}

pub(super) fn series(process: &ProcessAssets) -> Vec<CampaignSeries> {
    let Some(campaigns) = process.campaigns() else {
        return Vec::new();
    };
    let mapsel = selection(process);
    // Localized mission names are presentation data, outside the shared manifest.
    let missions = process.manager().and_then(|assets| {
        crate::rules::retail_sources::select_ini(assets, assets.ini_roots().mission()).ok()
    });
    let mission_names: std::collections::HashMap<_, _> = missions
        .as_ref()
        .map(|source| {
            source
                .ini
                .section_names()
                .into_iter()
                .filter_map(|name| {
                    let section = source.ini.section(name)?;
                    let keys = MissionKeys {
                        title: section.read_string("UIName", "", 32),
                        briefing: section.read_string("Briefing", "", 256),
                        objectives: section.read_string("LSLoadBriefing", "", 31),
                    };
                    Some((name.to_ascii_uppercase(), keys))
                })
                .collect()
        })
        .unwrap_or_default();
    campaigns
        .iter()
        .enumerate()
        .filter_map(|(index, campaign)| {
            entry(
                index,
                campaign,
                mapsel.as_ref().map(|selected| &selected.ini),
            )
            .map_err(|error| log::debug!("Cannot offer campaign {}: {error:#}", campaign.id()))
            .ok()
            .map(|mut entry| {
                entry.mission_keys = entry
                    .manifest
                    .stages
                    .iter()
                    .map(|stage| {
                        mission_names
                            .get(&stage.map.to_ascii_uppercase())
                            .cloned()
                            .unwrap_or_default()
                    })
                    .collect();
                entry
            })
        })
        .collect()
}

fn entry(
    index: usize,
    campaign: &CampaignDefinition,
    mapsel: Option<&IniFile>,
) -> Result<CampaignSeries> {
    ensure!(
        campaign.enabled() && !campaign.debug_only(),
        "campaign is not available to players"
    );
    let id = format!("{PREFIX}{index}");
    let first = campaign.scenario();
    let side = mapsel.and_then(|ini| {
        ini.section_names()
            .into_iter()
            .find(|side| map_select_stage_of(ini, side, first).is_some())
    });
    let mut maps = Vec::<String>::new();
    let mut current = first.replace('\\', "/");
    // Follow the normal map selection route, with the same bound as the
    // campaign probe. Never assume unrelated list entries form a sequence.
    while maps.len() < 64 && !maps.iter().any(|map| map.eq_ignore_ascii_case(&current)) {
        ensure!(
            is_logical_name(&current) && !current.contains(';') && current.trim() == current,
            "invalid installed mission name"
        );
        maps.push(current.clone());
        let MapSelectPick::Next { scenario, .. } = map_select(mapsel, side, &current, None) else {
            break;
        };
        current = scenario.replace('\\', "/");
    }

    // Parse a local in-memory manifest so the normal admission, stage vote,
    // replay and file checks also apply to archive-backed missions. Keep
    // translated labels out of the byte agreement.
    let mut text = String::new();
    for (i, map) in maps.iter().enumerate() {
        writeln!(text, "[Stage M{i}]\nMap={map}\nTitle={map}")?;
        if i + 1 < maps.len() {
            writeln!(text, "[Routes M{i}]\nNext=M{}", i + 1)?;
        }
    }
    let manifest = CampaignManifest::read("installed/campaign.ini", text.as_bytes())?;
    let label = campaign.description(str::to_owned);
    Ok(CampaignSeries {
        id,
        manifest,
        installed_label: Some(label),
        mission_keys: Vec::new(),
    })
}
