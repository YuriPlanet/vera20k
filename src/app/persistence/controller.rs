//! Horizon pad bindings share the existing preservation-safe VERA.INI writer.
use std::path::Path;

use crate::rules::ini_parser::IniFile;
use crate::util::ini_writer::set_ini_values;
use winit::platform::horizon::{ACTIONS, Chord, PadSettings};

use super::profile_file;

const SECTION: &str = "SwitchController";
const DEAD_ZONE_KEYS: [&str; 2] = ["LeftDeadZone", "RightDeadZone"];

pub(crate) fn load(directory: &Path) -> PadSettings {
    let path = profile_file::path(directory);
    let Some(ini) = crate::util::file_system::read(path)
        .ok()
        .and_then(|bytes| IniFile::from_bytes(&bytes).ok())
    else {
        return PadSettings::default();
    };
    let section = ini.section_or_empty(SECTION);
    let bindings = ACTIONS.map(|action| {
        let value = section.read_string(action.key, "", 16);
        Chord::parse_profile(&value)
    });
    let dead_zones = DEAD_ZONE_KEYS.map(|key| {
        section
            .read_string(key, "", 16)
            .parse::<i32>()
            .map_or(15, |value| {
                value.clamp(0, i32::from(winit::platform::horizon::MAX_DEAD_ZONE)) as u8
            })
    });
    PadSettings::from_profile(bindings, dead_zones)
}

pub(crate) fn save(directory: &Path, settings: &PadSettings) -> std::io::Result<()> {
    let mut values = ACTIONS
        .iter()
        .enumerate()
        .map(|(index, action)| {
            let value = settings.binding(index).map_or_else(
                || Chord::PROFILE_UNBOUND.to_string(),
                |chord| chord.profile_value(),
            );
            (action.key, value)
        })
        .collect::<Vec<_>>();
    values.extend(
        DEAD_ZONE_KEYS
            .into_iter()
            .zip(settings.dead_zones.map(|value| value.to_string())),
    );
    let entries = values
        .iter()
        .map(|(key, value)| (*key, value.as_str()))
        .collect::<Vec<_>>();
    profile_file::update(directory, |bytes| set_ini_values(bytes, SECTION, &entries))
}
