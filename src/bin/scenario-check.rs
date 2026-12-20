//! Exercise a selected mod's scenario bootstrap and first simulation frames.
//!
//! Run with `python -m tools.cargo_run -- run -p vera20k-core --bin scenario-check -- RETAIL MOD mission:normal MAP 300`.
//! RETAIL and MOD are directories. MAP is a loose path or archive entry.
//! A mission starts fresh without campaign carry-over. Battle uses one
//! American player and one normal Russian AI. Both use seed 0x5eed.
//! The JSON summary reports the first frame (one-based) for each localized
//! message label. No player commands are issued.
use anyhow::{Context, Result, ensure};
use std::path::Path;
use vera20k_core::{
    GameAssetManager,
    assets::{
        asset_manager::{MediaArchiveMode, mod_resources},
        mod_definition::ModDefinition,
    },
    headless_scenario::{self, SelectedScenario},
    sim::scenario_bootstrap::MatchLaunchDescriptor,
    skirmish_launch::{AiDifficulty, LaunchCountry},
    util::mod_package::ModFolder,
};

fn mission_difficulty(kind: &str) -> Result<Option<i32>> {
    // The campaign human row is complementary to the opponent's AI row.
    match kind {
        "mission:easy" => Ok(Some(0)),
        "mission" | "mission:normal" => Ok(Some(1)),
        "mission:hard" => Ok(Some(2)),
        "battle" => Ok(None),
        _ => anyhow::bail!("unknown scenario kind {kind}"),
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    let [_, retail, folder, kind, map, frames] = args.as_slice() else {
        anyhow::bail!(
            "usage: scenario-check RETAIL MOD mission[:easy|normal|hard]|battle MAP FRAMES"
        );
    };
    let kind = kind.to_str().context("scenario kind must be UTF-8")?;
    let map = map.to_str().context("map name must be UTF-8")?;
    let frames: u32 = frames
        .to_str()
        .context("frame count must be UTF-8")?
        .parse()?;
    ensure!(frames > 0, "expected a positive frame count");
    let difficulty = mission_difficulty(kind)?;
    let retail = Path::new(retail);
    let folder = ModFolder::open(Path::new(folder), None)?;
    let config = mod_resources(
        &folder,
        &ModDefinition::read(&folder).map_err(anyhow::Error::msg)?,
        &Default::default(),
    )
    .map_err(anyhow::Error::msg)?;
    let ares = config
        .effective_ares(Default::default())
        .map_err(anyhow::Error::msg)?;
    let phobos = config
        .effective_phobos(Default::default())
        .map_err(anyhow::Error::msg)?;
    eprintln!(
        "archives={:?} ini={:?} ares={ares:?} phobos={phobos:?}",
        config.archives, config.ini
    );
    let mut assets = GameAssetManager::with_mod_and_ares(
        retail,
        Some(&folder),
        MediaArchiveMode::STOCK_DIGITAL,
        ares,
        &config.archives,
    )?
    .with_resource_config(&config)?;
    assets.set_kratos_setting(
        config
            .effective_kratos(Default::default())
            .map_err(anyhow::Error::msg)?,
    );
    assets.set_phobos_setting(phobos);
    assets.open_for_play();
    let descriptor;
    let scenario = match difficulty {
        Some(difficulty) => SelectedScenario::Mission { difficulty },
        None => {
            let session = headless_scenario::battle_session(
                map,
                &[(LaunchCountry::Russia, AiDifficulty::Normal)],
            );
            descriptor =
                MatchLaunchDescriptor::from_resolved(session).map_err(anyhow::Error::msg)?;
            SelectedScenario::Battle(&descriptor)
        }
    };
    let mut scene = headless_scenario::load_selected(retail, map, 0x5eed, &mut assets, scenario)
        .map_err(anyhow::Error::msg)?;
    let start = scene.sim().session().tick();
    ensure!(
        scene.sim().session().current_house().is_some(),
        "no player house"
    );
    let mut effect_count = 0usize;
    let mut messages = std::collections::BTreeMap::<String, u32>::new();
    for i in 0..frames {
        use vera20k_core::sim::{
            trigger_runtime::TriggerEffect,
            world::{FrameEffects, TickLane},
        };
        let step = scene.runtime.advance_frame(
            &[],
            headless_scenario::SIM_TICK_MS,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )?;
        effect_count += step.trigger_effects.len();
        for effect in step.trigger_effects {
            if let TriggerEffect::LocalizedMessage { csf_label } = effect {
                messages.entry(csf_label).or_insert(i + 1);
            }
        }
    }
    let committed = scene.sim().session().tick() - start;
    let rules = &scene.runtime.resources.rules;
    println!(
        "{}",
        serde_json::json!({
            "map":map, "rules":assets.ini_roots().rules(), "ares":rules.ares(), "phobos":rules.phobos(),
            "houses":scene.sim().houses().len(), "theater":scene.map.header.theater,
            "triggers":scene.map.ini.section_or_empty("Triggers").entry_count(),
            "frames":committed, "local_trigger_effects":effect_count, "first_messages":messages,
        })
    );
    ensure!(
        committed == u64::from(frames),
        "only {committed}/{frames} frames advanced"
    );
    Ok(())
}
