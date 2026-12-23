//! Load the mod's command filters and original keyboard archive only for Keyboard.
use super::{GameConfig, IniFile, Request, RetailOptionsProfile, RetailStartupOptions};
use crate::app::input::hotkeys::{self, HotkeyBindings, catalog::registered_commands};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Assignment {
    command: String,
    key: u16,
}

pub(super) fn edit(
    config: &GameConfig,
    active: Option<crate::app::mods::ActiveMod>,
    profile: &RetailOptionsProfile,
    request: &Request,
    output: &mut Vec<u8>,
) -> Result<Value> {
    let (process, rules, _) = crate::app::spawn_probe::load_process_sources(
        config,
        profile.personal_rules(),
        RetailStartupOptions::default().media_archive_mode,
        active,
        profile.ares(),
        profile.kratos(),
        profile.phobos(),
        false,
    )?;
    let assets = process.manager().context("Game assets missing")?;
    assets.open_for_play();
    let strings =
        crate::app::strings::Strings::new(Some(crate::app::loading::init::load_csf(assets)?));
    let rows = crate::app::input::keyboard::command_rows(rules.as_ref(), &strings);
    let catalog = registered_commands();
    let archive = assets.get_archive_ref("KEYBOARDMD.INI");
    let defaults = HotkeyBindings::reload_from_ini_bytes(archive);
    let ini = IniFile::from_bytes(output).map_err(|_| anyhow::anyhow!("Invalid game profile"))?;
    let mut bindings = if request.reset_keys || ini.section("Hotkey").is_none() {
        ensure!(archive.is_some(), "Keyboard defaults unavailable");
        HotkeyBindings::reload_from_ini_bytes(archive)
    } else {
        HotkeyBindings::reload_from_ini_bytes(Some(output))
    };
    for assignment in &request.bindings {
        let row = rows
            .iter()
            .find(|r| catalog[r.command_index].ini_name == assignment.command)
            .context("Unknown or unavailable key binding")?;
        let key = assignment.key;
        validate_key(key)?;
        crate::app::input::keyboard::assign_key(
            &mut bindings,
            &rows,
            catalog[row.command_index].command,
            key,
        )
        .map_err(|_| {
            let shortcut = hotkeys::key_name(key);
            if let Some(owner) = bindings.command_at(key)
                && let Some(meta) = catalog.iter().find(|meta| meta.command == owner)
            {
                return anyhow::anyhow!(
                    "{shortcut} is assigned to {}. Choose another shortcut.",
                    meta.ini_name
                );
            }
            anyhow::anyhow!("{shortcut} conflicts with a game modifier")
        })?;
    }
    if request.edits_keys() {
        *output = crate::app::persistence::keyboard::transform(output, &bindings);
    }
    let keys:Vec<_>=rows.iter().map(|row|{
        let meta=&catalog[row.command_index];
        let key=bindings.first_key(meta.command);
        let default=defaults.first_key(meta.command);
        json!({"command":meta.ini_name, "label":row.name, "group":row.category, "help":row.description,
            "key":key.unwrap_or(0),"name":key.map(hotkeys::key_name).unwrap_or_default(),
            "defaultKey":default.unwrap_or(0),"defaultName":default.map(hotkeys::key_name).unwrap_or_default()})
    }).collect();
    Ok(json!(keys))
}

pub(super) fn validate_key(key: u16) -> Result<()> {
    // HotkeyBindings::from_ini_bytes always installs these after profile load.
    ensure!(
        !matches!(key, 27 | 32 | 46),
        "The game reserves bare Esc, Space and Delete"
    );
    ensure!(
        key == 0 || (key <= 0x7ff && !matches!(key & 255, 0 | 16..=18 | 91..=93 | 255)),
        "Unsupported shortcut"
    );
    Ok(())
}
