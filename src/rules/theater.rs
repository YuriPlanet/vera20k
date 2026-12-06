//! Retail theater definitions and the resource names selected for each theater.

use crate::assets::asset_manager::AssetManager;
use crate::rules::object_image::ImageTheater;

/// VERA's drawing key in a theater INI's tilesets (`PictureFileName=`, the
/// tile pictures, docs/en/picture-model-art.md): it changes no cell's land or
/// height, so the theater INI's multiplayer digest leaves it out and a
/// picture pack agrees with the original theater online.
pub const VERA_THEATER_KEYS: &[&str] = &["PictureFileName"];

/// Static definition for a theater.
pub(crate) struct TheaterDef {
    /// Theater control-file name. `Read_Theater_TileSets_INI` (`0x00545150`)
    /// appends the INI suffix to it (`IniRoots::theater_ini`).
    pub(crate) control_name: &'static str,
    /// The radar's terrain brightness, `+0x58` of the TheaterType records at
    /// `0x007E1B78 + index*0x70` that `CellClass::GetRadarColor` reads: 0.8
    /// for Snow and 1.0 for every other theater.
    radar_brightness: f32,
    /// File extension for TMP files (e.g., "tem" for temperate).
    pub(crate) extension: &'static str,
    /// Exact isometric, unit, and theater/ore palette filenames.
    pub(crate) iso_palette_name: &'static str,
    pub(crate) unit_palette_name: &'static str,
    pub(crate) theater_palette_name: &'static str,
    /// Theater-specific MIX archives in retail construction order.
    pub(crate) mix_archives: &'static [&'static str],
}

/// All active Yuri's Revenge theater definitions.
pub(crate) const THEATER_DEFS: &[(&str, TheaterDef)] = &[
    (
        "TEMPERATE",
        TheaterDef {
            control_name: "temperat",
            radar_brightness: 1.0,
            extension: "tem",
            iso_palette_name: "isotem.pal",
            unit_palette_name: "unittem.pal",
            theater_palette_name: "temperat.pal",
            mix_archives: &["temperat.mix", "tem.mix", "isotemmd.mix", "isotemp.mix"],
        },
    ),
    (
        "SNOW",
        TheaterDef {
            control_name: "snow",
            radar_brightness: 0.8,
            extension: "sno",
            iso_palette_name: "isosno.pal",
            unit_palette_name: "unitsno.pal",
            theater_palette_name: "snow.pal",
            mix_archives: &[
                "snowmd.mix",
                "snow.mix",
                "sno.mix",
                "isosnomd.mix",
                "isosnow.mix",
            ],
        },
    ),
    (
        "URBAN",
        TheaterDef {
            control_name: "urban",
            radar_brightness: 1.0,
            extension: "urb",
            iso_palette_name: "isourb.pal",
            unit_palette_name: "uniturb.pal",
            theater_palette_name: "urban.pal",
            mix_archives: &["urban.mix", "urb.mix", "isourbmd.mix", "isourb.mix"],
        },
    ),
    (
        "LUNAR",
        TheaterDef {
            control_name: "lunar",
            radar_brightness: 1.0,
            extension: "lun",
            iso_palette_name: "isolun.pal",
            unit_palette_name: "unitlun.pal",
            theater_palette_name: "lunar.pal",
            mix_archives: &["lunar.mix", "lun.mix", "isolunmd.mix", "isolun.mix"],
        },
    ),
    (
        "DESERT",
        TheaterDef {
            control_name: "desert",
            radar_brightness: 1.0,
            extension: "des",
            iso_palette_name: "isodes.pal",
            unit_palette_name: "unitdes.pal",
            theater_palette_name: "desert.pal",
            mix_archives: &["desert.mix", "des.mix", "isodesmd.mix", "isodes.mix"],
        },
    ),
    (
        "NEWURBAN",
        TheaterDef {
            control_name: "urbann",
            radar_brightness: 1.0,
            extension: "ubn",
            iso_palette_name: "isoubn.pal",
            unit_palette_name: "unitubn.pal",
            theater_palette_name: "urbann.pal",
            mix_archives: &["urbann.mix", "ubn.mix", "isoubnmd.mix", "isoubn.mix"],
        },
    ),
];

/// The TMP extension of a theater name (e.g. "TEMPERATE" -> "tem").
pub fn theater_extension(name: &str) -> Option<&'static str> {
    theater_def(name).map(|def| def.extension)
}

/// Every active-YR theater as `(name, TMP extension)`, e.g.
/// `("TEMPERATE", "tem")`, in definition order.
pub fn theater_names_and_extensions() -> impl Iterator<Item = (&'static str, &'static str)> {
    THEATER_DEFS
        .iter()
        .map(|(name, def)| (*name, def.extension))
}

/// The radar's terrain brightness for a theater name: that of the theater
/// [`theater_def`] finds, 1.0 when it finds none.
pub fn theater_radar_brightness(name: &str) -> f32 {
    theater_def(name).map_or(1.0, |def| def.radar_brightness)
}

/// Look up the theater definition for a theater name (e.g., "TEMPERATE"):
/// the definition of the theater `FindTheater @ 0x0048DBE0`
/// ([`ImageTheater::from_name`]) finds for it, `None` when it finds none.
pub(crate) fn theater_def(name: &str) -> Option<&'static TheaterDef> {
    let theater = ImageTheater::from_name(name);
    THEATER_DEFS
        .iter()
        .find(|(identifier, _)| ImageTheater::from_name(identifier) == theater)
        .map(|(_, def)| def)
}

/// The theater INI `load_theater` reads for a control name: the one the
/// selected INI roots name (`IniRoots::theater_ini`), else the stock
/// `%sMD.INI` name. VERA: falling back keeps a game folder that loaded the
/// stock INI before a suffix was selected loading.
pub(crate) fn theater_ini_name(asset_manager: &AssetManager, control_name: &str) -> String {
    let selected = asset_manager.ini_roots().theater_ini(control_name);
    if asset_manager.installed_file(&selected).is_some() {
        return selected;
    }
    crate::util::ini_roots::IniRoots::default().theater_ini(control_name)
}

/// VERA: each theater's INI as `load_theater` names it, in table order. Its
/// tilesets decide every map cell's land and height, so the multiplayer
/// agreement and Quick Match's check for changed game files compare it.
/// The lookup sees whichever theater MIX group the last load activated, and a
/// suffixed INI that only a theater MIX holds is outside this; theater MIXes
/// search last, and retail theater INIs come from `localmd.mix`.
pub fn theater_ini_names(asset_manager: &AssetManager) -> Vec<String> {
    THEATER_DEFS
        .iter()
        .map(|(_, def)| theater_ini_name(asset_manager, def.control_name))
        .collect()
}
