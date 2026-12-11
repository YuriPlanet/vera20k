use crate::config::{clamp_input_delay_ticks, vera_data_dir, EngineSettings};
use std::fs;
use std::path::Path;
use toml_edit::{DocumentMut, Item, Table, TableLike, Value};

pub(super) const BUNDLE_CONFIG_BAK: &str = "config.toml.launcher-bak";

/// Escape a path or string for inclusion inside a TOML basic string ("...").
pub fn escape_toml_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn basic_toml_string_value(raw: &str) -> Value {
    let encoded = format!("\"{}\"", escape_toml_string(raw));
    encoded.parse::<Value>().unwrap_or_else(|_| Value::from(raw))
}

/// Build a valid `config.toml` with the mandatory `[paths]` header directing VERA20k
/// to the user's retail RA2/YR directory and optional mod folder.
pub fn build_config_toml(ra2_dir: &str, mod_folder: Option<&str>) -> String {
    let mut out = format!("[paths]\nra2_dir = \"{}\"\n", escape_toml_string(ra2_dir));
    if let Some(m) = mod_folder.filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("mod = \"{}\"\n", escape_toml_string(m.trim())));
    }
    out
}

/// Build a full VERA20k `config.toml` including `[paths]`, `[graphics]`, `[gameplay]`, and `[profile]`.
pub fn build_config_toml_with_settings(
    ra2_dir: &str,
    mod_folder: Option<&str>,
    player_name: Option<&str>,
    settings: &EngineSettings,
) -> String {
    let mut out = build_config_toml(ra2_dir, mod_folder);
    let delay = clamp_input_delay_ticks(settings.input_delay_ticks);
    out.push_str(&format!(
        "\n[graphics]\nextra_animations = {}\ntranslucent_fog = {}\nhigh_terrain_building_lift = {}\n",
        settings.extra_animations, settings.translucent_fog, settings.high_terrain_building_lift
    ));
    out.push_str(&format!(
        "\n[gameplay]\ninput_delay_ticks = {delay}\npause_on_focus_loss = {}\n",
        settings.pause_on_focus_loss
    ));
    if let Some(name) = player_name.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("\n[profile]\nname = \"{}\"\n", escape_toml_string(name)));
    }
    out
}

fn ensure_table_like<'a>(doc: &'a mut DocumentMut, section: &str) -> &'a mut dyn TableLike {
    if let Some(table) = doc.get_mut(section).and_then(Item::as_table_mut) {
        table.set_implicit(false);
    } else if doc.get(section).and_then(Item::as_table_like).is_none() {
        doc[section] = Item::Table(Table::new());
    }
    doc[section]
        .as_table_like_mut()
        .expect("inserted TOML section must be table-like")
}

fn values_equal(existing: &Value, candidate: &Value) -> bool {
    match (existing, candidate) {
        (Value::String(a), Value::String(b)) => a.value() == b.value(),
        (Value::Boolean(a), Value::Boolean(b)) => a.value() == b.value(),
        (Value::Integer(a), Value::Integer(b)) => a.value() == b.value(),
        _ => false,
    }
}

fn set_table_value(table: &mut dyn TableLike, key: &str, new_val: Value) {
    if let Some(existing_val) = table.get_mut(key).and_then(Item::as_value_mut) {
        if values_equal(existing_val, &new_val) {
            return;
        }
        let decor = existing_val.decor().clone();
        let mut updated = new_val;
        *updated.decor_mut() = decor;
        *existing_val = updated;
    } else {
        table.insert(key, Item::Value(new_val));
    }
}

fn finalize_patched_toml(existing: &str, doc: &DocumentMut) -> String {
    let mut out = doc.to_string();
    if out != existing && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Non-destructively updates only `ra2_dir` inside `[paths]` of an existing `config.toml`,
/// preserving all other sections (`[graphics]`, `[gameplay]`, `[ini]`, `[profile]`) and comments.
#[cfg(test)]
pub fn patch_config_toml_ra2_dir(existing: &str, ra2_dir: &str) -> String {
    let Ok(mut doc) = existing.parse::<DocumentMut>() else {
        return build_config_toml(ra2_dir, None);
    };
    let paths = ensure_table_like(&mut doc, "paths");
    set_table_value(paths, "ra2_dir", basic_toml_string_value(ra2_dir));
    finalize_patched_toml(existing, &doc)
}

/// Non-destructively updates `ra2_dir`, `[graphics]`, `[gameplay]`, and `[profile] name`
/// while preserving comments and unrelated sections such as `[ini]`.
pub fn patch_config_toml_with_settings(
    existing: &str,
    ra2_dir: &str,
    player_name: Option<&str>,
    settings: &EngineSettings,
) -> String {
    let Ok(mut doc) = existing.parse::<DocumentMut>() else {
        return build_config_toml_with_settings(ra2_dir, None, player_name, settings);
    };
    let delay = clamp_input_delay_ticks(settings.input_delay_ticks);

    let paths = ensure_table_like(&mut doc, "paths");
    set_table_value(paths, "ra2_dir", basic_toml_string_value(ra2_dir));

    let graphics = ensure_table_like(&mut doc, "graphics");
    set_table_value(
        graphics,
        "extra_animations",
        Value::from(settings.extra_animations),
    );
    set_table_value(
        graphics,
        "translucent_fog",
        Value::from(settings.translucent_fog),
    );
    set_table_value(
        graphics,
        "high_terrain_building_lift",
        Value::from(settings.high_terrain_building_lift),
    );

    let gameplay = ensure_table_like(&mut doc, "gameplay");
    set_table_value(gameplay, "input_delay_ticks", Value::from(i64::from(delay)));
    set_table_value(
        gameplay,
        "pause_on_focus_loss",
        Value::from(settings.pause_on_focus_loss),
    );

    if let Some(name) = player_name.map(str::trim).filter(|s| !s.is_empty()) {
        let profile = ensure_table_like(&mut doc, "profile");
        set_table_value(profile, "name", basic_toml_string_value(name));
    }

    finalize_patched_toml(existing, &doc)
}

/// Restores an orphaned `config.toml.launcher-bak` inside `dir` and cleans staged spawn files.
pub fn recover_orphaned_bundle_config_in_dir(dir: &Path) {
    let bak = dir.join(BUNDLE_CONFIG_BAK);
    if bak.is_file() {
        let cfg = dir.join("config.toml");
        if let Ok(bytes) = fs::read(&bak) {
            if fs::write(&cfg, bytes).is_ok() {
                let _ = fs::remove_file(&bak);
            }
        }
        let _ = fs::remove_file(dir.join("spawn.ini"));
        let _ = fs::remove_file(dir.join("spawnmap.ini"));
    }
}

/// Restores an orphaned `config.toml.launcher-bak` on startup if the launcher previously
/// exited or crashed while a macOS `.app` bundle launch was active.
pub fn recover_orphaned_bundle_config(vera_bin: Option<&str>) {
    recover_orphaned_bundle_config_in_dir(&vera_data_dir(vera_bin));
}
