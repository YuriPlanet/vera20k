//! Exercise a selected mod's scenario bootstrap and first simulation frames.
//!
//! Run with `python -m tools.cargo_run -- run -p vera20k-core --bin scenario-check -- RETAIL MOD mission:normal MAP 300`.
//! RETAIL and MOD are directories. MAP is a loose path or archive entry.
//! A mission starts fresh without campaign carry-over. Battle uses one
//! American player and one normal Russian AI. Both use seed 0x5eed.
//! Battle uses the mod's Battle mode (prefer ID 1, then the first Battle row).
//! Battle checks the authored map and mode rules. Launcher-specific map
//! additions are not applied. Supply the merged map to check those changes.
//! FRAMES is an upper bound. A victory or defeat ends the run immediately.
//! The JSON reports committed frames and the first step (one-based) for each
//! message, including effects on the final step even if it did not commit.
//! No player commands are issued.
use anyhow::{Context, Result};
use std::num::NonZeroU32;
use std::path::Path;
use vera20k_core::{
    GameAssetManager,
    assets::{
        asset_manager::{MediaArchiveMode, mod_resources},
        mod_definition::ModDefinition,
    },
    headless_scenario::check_selected,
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
    // Standalone tools don't inherit the game's larger Windows stack.
    std::thread::Builder::new()
        .stack_size(vera20k_core::util::GAME_STACK_BYTES)
        .spawn(run)?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    let [_, retail, folder, kind, map, frames] = args.as_slice() else {
        anyhow::bail!(
            "usage: scenario-check RETAIL MOD mission[:easy|normal|hard]|battle MAP FRAMES"
        );
    };
    let kind = kind.to_str().context("scenario kind must be UTF-8")?;
    let map = map.to_str().context("map name must be UTF-8")?;
    let frames: NonZeroU32 = frames
        .to_str()
        .context("frame count must be UTF-8")?
        .parse()
        .context("expected a positive frame count")?;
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
    let report = check_selected(&mut assets, map, difficulty, frames)?;
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}
