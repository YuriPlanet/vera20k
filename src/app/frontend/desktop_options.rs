//! Headless desktop game preferences. Only the engine translates profile bytes.
//! Readers can inspect legacy settings before the first game without importing them.
mod controls;
mod keyboard;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::frontend::startup_options::RetailStartupOptions;
use crate::app::mods::{self, ModSwitch};
use crate::app::persistence::{
    options_profile::{RetailOptionsLoad, RetailOptionsProfile, player_launch_window_size},
    profile_file,
};
use crate::rules::ini_parser::IniFile;
use crate::util::{config::GameConfig, ini_writer::set_ini_values, sha256::sha256_hex};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Request {
    version: u8,
    #[serde(default)]
    displays: Vec<Display>,
    #[serde(default)]
    keyboard: bool,
    #[serde(default)]
    defaults_only: bool,
    #[serde(default)]
    revision: Option<String>,
    #[serde(default)]
    changes: BTreeMap<String, Value>,
    #[serde(default)]
    bindings: Vec<keyboard::Assignment>,
    #[serde(default)]
    reset_keys: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Display {
    id: String,
    width: u32,
    height: u32,
    #[serde(default)]
    scale: Option<f64>,
}

impl Request {
    fn edits_keys(&self) -> bool {
        self.reset_keys || !self.bindings.is_empty()
    }

    fn writing(&self) -> bool {
        self.edits_keys() || !self.changes.is_empty()
    }

    fn validate(&self) -> Result<()> {
        ensure!(self.version == 1, "Unsupported options version");
        ensure!(
            !self.defaults_only || (!self.writing() && !self.keyboard),
            "The defaults query is read-only"
        );
        ensure!(
            !self.writing() || self.revision.is_some(),
            "Missing profile revision"
        );
        ensure!(
            self.displays.len() <= 64
                && self.displays.iter().all(|d| !d.id.is_empty()
                    && d.id.len() <= 1024
                    && !d.id.contains(['\r', '\n', '\0'])
                    && (1..=65536).contains(&d.width)
                    && (1..=65536).contains(&d.height)
                    && (0.25..=8.0).contains(&d.scale.unwrap_or(1.0))),
            "Invalid monitor"
        );
        Ok(())
    }
}

fn lock_file(dir: &Path) -> std::io::Result<File> {
    fs::create_dir_all(dir)?;
    File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(".game-options.lock"))
}

/// A game retains its in-memory settings until exit. Multiple game readers are
/// fine, but an external editor must never commit underneath a running game.
pub(crate) fn hold_game_profile(dir: &Path) -> std::io::Result<File> {
    let file = lock_file(dir)?;
    file.lock_shared()?;
    Ok(file)
}

fn revision(config: &GameConfig, bytes: &[u8]) -> String {
    let mut input = config
        .paths
        .settings_dir()
        .as_os_str()
        .as_encoded_bytes()
        .to_vec();
    input.push(0);
    input.extend_from_slice(bytes);
    sha256_hex(&input)
}

/// Only the keys whose typed representation changed are written. A slider's
/// rounded position must never quantize another preference on Apply.
fn patch_options(
    before: &RetailOptionsProfile,
    after: &RetailOptionsProfile,
    bytes: &[u8],
) -> Vec<u8> {
    let old = before.formatted_sections();
    let new = after.formatted_sections();
    let mut output = bytes.to_vec();
    for (name, left, right) in [
        ("Options", old.options.as_slice(), new.options.as_slice()),
        ("Video", &old.video, &new.video),
        ("Audio", &old.audio, &new.audio),
        ("VERA", &old.vera, &new.vera),
    ] {
        let changes: Vec<_> = left
            .iter()
            .zip(right)
            .filter(|(a, b)| a != b)
            .map(|(_, (key, value))| (*key, value.as_str()))
            .collect();
        if !changes.is_empty() {
            output = set_ini_values(&output, name, &changes);
        }
    }
    output
}

/// A normal probe uses defaults until VERA.INI exists. The first save can
/// therefore activate legacy rules even when the only edit was a volume.
fn changes_rules(previous: Option<&RetailOptionsProfile>, after: &RetailOptionsProfile) -> bool {
    let Some(before) = previous else {
        return true;
    };
    before.personal_rules() != after.personal_rules()
        || before.ares() != after.ares()
        || before.kratos() != after.kratos()
        || before.phobos() != after.phobos()
        || before.npatch() != after.npatch()
}

fn write_profile(config: &GameConfig, original: &[u8], output: &[u8]) -> Result<()> {
    let dir = config.paths.settings_dir();
    let path = profile_file::path(dir);
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(output)?;
    temp.as_file().sync_all()?;
    // Import all first-run files only after successful validation. Another
    // profile owner may also have completed the import since opening Options.
    profile_file::import_legacy(&config.paths)?;
    ensure!(fs::read(&path)? == original, "PROFILE_CHANGED");
    temp.persist(path)?;
    Ok(())
}

pub(super) fn run(
    ra2_dir: Option<&Path>,
    mod_switch: Option<&ModSwitch>,
    lang: Option<&str>,
    stdin: bool,
) -> Result<String> {
    let request = if stdin {
        let mut bytes = vec![];
        std::io::stdin()
            .lock()
            .take(262145)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 262144, "Oversized options request");
        serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("Invalid options request"))?
    } else {
        Request {
            version: 1,
            ..Default::default()
        }
    };
    request.validate()?;
    let ra2_dir = ra2_dir.map(Path::canonicalize).transpose()?;
    let mut config = GameConfig::load_with_game(ra2_dir.as_deref())?;
    let dir = config.paths.settings_dir().to_owned();
    let installed = crate::assets::asset_manager::holds_master_archives(&config.paths.ra2_dir);
    let _guard = if request.writing() {
        ensure!(installed, "Verify the game installation first");
        let file = lock_file(&dir)?;
        file.try_lock()
            .map_err(|_| anyhow::anyhow!("PROFILE_BUSY"))?;
        Some(file)
    } else {
        None
    };
    let (bytes, existing) = profile_file::options_snapshot(&config.paths, installed)
        .context("Cannot read game options")?;
    if let Some(expected) = &request.revision {
        ensure!(expected == &revision(&config, &bytes), "PROFILE_CHANGED");
    }
    let ini = IniFile::from_bytes(&bytes).map_err(|_| anyhow::anyhow!("Invalid VERA.INI"))?;
    let loaded = RetailOptionsLoad::from_ini_snapshot(&RetailStartupOptions::default(), Some(&ini));
    let before = loaded.retained_profile;
    // The launcher reads only setup preferences on startup and game exit.
    // Skip device enumeration, localization and mod loading for this read.
    if request.defaults_only {
        return Ok(serde_json::to_string(&json!({
            "version":1, "revision":revision(&config,&bytes), "installed":installed,
            "matchDefaults":controls::match_defaults(&before),
            "rows":[], "screens":[], "keyboard":null, "rulesChanged":false
        }))?);
    }
    config.use_ra2_mode(before.ra2_mode());
    crate::app::spawn_probe::init_probe_language(&dir, &before, lang);
    let active = mods::launch_mod(&config.paths, mod_switch).map_err(anyhow::Error::msg)?;
    crate::map::source::set_mod_dir(active.as_ref().map(|m| m.dir.to_path_buf()));
    crate::render::hd_art::refresh_pack_available();
    let window = player_launch_window_size(loaded.startup_shell_screen);
    let copilots_dirs = config.paths.copilots_dirs();
    let devices = controls::Devices::new(
        &request.displays,
        window.width as u32,
        window.height as u32,
        &copilots_dirs,
    );
    let (mut after, rows) = controls::edit(&before, &request.changes, &devices)?;
    // Snapshot optional mod profile context read-only before `keyboard::edit`
    // consumes `active` (a packaged mod's prepared directory drops with it).
    let mod_ctx = (request.writing() && !request.changes.is_empty())
        .then(|| {
            active.as_ref().map(|m| {
                let shipped =
                    crate::util::play_profiles::load_mod_profile(m.dir.path(), &m.title);
                crate::util::play_profiles::ActiveModProfile::new(&m.folder, shipped)
            })
        })
        .flatten();
    let mut output = patch_options(&before, &after, &bytes);
    let keyboard = if request.keyboard || request.edits_keys() {
        // A combined save can change which commands the keyboard offers.
        keyboard::edit(&config, active, &after, &request, &mut output)?
    } else {
        Value::Null
    };
    let save = request.writing() && output != bytes;
    if save
        && !request.changes.is_empty()
        && crate::app::persistence::play_profiles::sync_external_options_edits_into_active_profile_mut(
            &dir,
            mod_ctx.as_ref(),
            &before,
            &mut after,
        )
    {
        output = set_ini_values(&output, "VERA", &[("ActiveProfile", after.active_profile_id())]);
    }
    let rules_changed = save && changes_rules(existing.then_some(&before), &after);
    let result = serde_json::to_string(&json!({
        "version": 1, "revision":revision(&config,&output), "rows":rows, "keyboard":keyboard,
        "matchDefaults":controls::match_defaults(&after),
        "rulesChanged": rules_changed, "installed":installed, "screens":devices.screens,
    }))?;
    if save {
        write_profile(&config, &bytes, &output)?;
    }
    Ok(result)
}

#[cfg(all(test, tests_app_frontend))]
mod tests;
