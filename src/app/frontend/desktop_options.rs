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
/// rounded position must never quantize another preference on Apply. Any
/// change first settles the saved mods, as every save of the settings does.
fn patch_options(
    before: &RetailOptionsProfile,
    after: &RetailOptionsProfile,
    bytes: &[u8],
) -> Vec<u8> {
    let old = before.formatted_sections();
    let new = after.formatted_sections();
    let mut output = None;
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
            let input = output.unwrap_or_else(|| crate::util::config::settle_mod_order(bytes));
            output = Some(set_ini_values(&input, name, &changes));
        }
    }
    output.unwrap_or_else(|| bytes.to_vec())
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

fn read_regular_profile(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = crate::util::file_system::regular_file(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(all(test, tests_app_frontend))]
fn write_profile(config: &GameConfig, original: &[u8], output: &[u8]) -> Result<()> {
    write_profile_with_sync(config, original, output, None)?;
    Ok(())
}

fn write_profile_with_sync(
    config: &GameConfig,
    original: &[u8],
    output: &[u8],
    profile_sync: Option<crate::app::persistence::play_profiles::ExternalOptionsProfileSync>,
) -> Result<Vec<u8>> {
    let dir = config.paths.settings_dir();
    let path = profile_file::path(dir);
    // Import all first-run files only after successful validation, then check
    // `PROFILE_CHANGED` and create the staging file BEFORE mutating any Play
    // Profile or `_baseline.json` so a rejected write leaves them untouched.
    profile_file::import_legacy(&config.paths)?;
    ensure!(read_regular_profile(&path)? == original, "PROFILE_CHANGED");
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;

    // Optional Play Profile sync: if committing fails (e.g., read-only or
    // unavailable `PlayProfiles/`), log a warning and still persist the user's
    // normal `VERA.INI` edits without writing a dangling forked `ActiveProfile`.
    let committed_sync = match profile_sync {
        Some(plan) => match plan.commit(dir) {
            Ok(committed) => Some(committed),
            Err(error) => {
                log::warn!(
                    "Could not sync Desktop Options edits into Play Profiles; saving VERA.INI without profile sync: {error}"
                );
                None
            }
        },
        None => None,
    };

    let final_output = if let Some(forked_id) = committed_sync
        .as_ref()
        .and_then(|committed| committed.forked_active_profile_id())
    {
        set_ini_values(output, "VERA", &[("ActiveProfile", forked_id)])
    } else {
        output.to_vec()
    };

    let publish = (|| -> Result<()> {
        temp.write_all(&final_output)?;
        crate::util::file_system::sync_file(temp.as_file())?;
        ensure!(read_regular_profile(&path)? == original, "PROFILE_CHANGED");
        temp.persist(&path)?;
        Ok(())
    })();
    if let Err(error) = publish {
        if let Some(rollback) = committed_sync {
            rollback.rollback(dir);
        }
        return Err(error);
    }
    crate::util::file_system::commit_storage()?;
    Ok(final_output)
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
    let mut devices = controls::Devices::new(
        &request.displays,
        window.width as u32,
        window.height as u32,
        &copilots_dirs,
    );
    let depends_on_maps = devices.copilots.is_empty() && !devices.other_automation;
    if depends_on_maps && !before.automation_allowed() {
        devices.other_automation = installed_map_ui(&config, &before, active.as_ref());
    }
    let (after, mut rows) = controls::edit(&before, &request.changes, &devices)?;
    // Validate edits against what the player saw. Apply can change which map
    // includes are active, or revoke the permission that kept the row visible.
    if depends_on_maps && !after.automation_allowed()
        && (before.automation_allowed() || before.ares() != after.ares()
            || before.ra2_mode() != after.ra2_mode())
    {
        config.use_ra2_mode(after.ra2_mode());
        let available = installed_map_ui(&config, &after, active.as_ref());
        if available != devices.other_automation {
            devices.other_automation = available;
            rows = controls::edit(&after, &BTreeMap::new(), &devices)?.1;
        }
    }
    // Snapshot optional mod profile context read-only before `keyboard::edit`
    // consumes `active` (a packaged mod's prepared directory drops with it).
    let sync_profiles = before.play_profiles_enabled() && !request.changes.is_empty();
    let mod_ctx = (sync_profiles && request.writing())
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
    let profile_sync = if save && sync_profiles {
        crate::app::persistence::play_profiles::prepare_external_options_edits_for_active_profile(
            &dir,
            mod_ctx.as_ref(),
            &before,
            &after,
        )
    } else {
        None
    };
    let saved_output = if save {
        write_profile_with_sync(&config, &bytes, &output, profile_sync)?
    } else {
        output
    };
    let rules_changed = save && changes_rules(existing.then_some(&before), &after);
    let result = serde_json::to_string(&json!({
        "version": 1, "revision":revision(&config,&saved_output), "rows":rows, "keyboard":keyboard,
        "matchDefaults":controls::match_defaults(&after),
        "rulesChanged": rules_changed, "installed":installed, "screens":devices.screens,
    }))?;
    Ok(result)
}

/// Inspect the same map sources and root INI as the game without building
/// the rest of its rules or writing to the player's Maps directory.
fn installed_map_ui(
    config: &GameConfig,
    profile: &RetailOptionsProfile,
    active: Option<&mods::ActiveMod>,
) -> bool {
    use crate::sim::ext_modules::MapUi;
    let Ok((mut assets, _resources)) = crate::app::spawn_probe::open_probe_assets(
        config,
        RetailStartupOptions::default().media_archive_mode,
        active,
        profile.ares(),
        profile.kratos(),
        profile.phobos(),
    ) else {
        return false;
    };
    let Ok(root) = crate::rules::retail_sources::select_ini(&assets, assets.ini_roots().rules()) else {
        return false;
    };
    if MapUi::read(&root.ini) == MapUi::No {
        return false;
    }
    let _ = assets.register_neutral_archives();
    crate::map::scenario_sources::installed_maps_have_ui(
        &config.paths.ra2_dir,
        &mut assets,
        &config.paths.downloaded_maps_dir(),
    )
}

#[cfg(all(test, tests_app_frontend))]
mod tests;
