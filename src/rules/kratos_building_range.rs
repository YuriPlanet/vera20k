//! Kratos `BuildingRange.*` placement range display.
//!
//! KratosPP `Ext/TechnoType/BuildingRangeData.h` reads these keys from
//! `[AudioVisual]` first, then from the building type's section. The
//! `0x6D5116` hook in `Hooks/MapExtHook.cpp` draws the range around the
//! current pending building while PLACE cells are on screen, before the
//! Phobos placement ghost at `0x6D528A`.
//!
//! The mode parser accepts the first letter (`L`/`C`/`S`, case-insensitive)
//! and keeps the previous value for anything else. Its default `NONE` is the
//! constructor value; the manual's `BuildingRange.Color` default
//! `254,254,254` differs from the source's `Colors::White` (252,252,252),
//! which is what Kratos actually stores. Both pack to the same RGB565 word.

use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::IniSection;
use crate::rules::kratos_switch::kratos_read;
use crate::rules::object_type::ObjectCategory;

/// Kratos `BuildingRangeMode` (`BuildingRangeData.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildingRangeMode {
    None,
    Line,
    Cell,
    Shp,
}

/// Kratos `BuildingRangeData`: `[AudioVisual]` defaults plus one building
/// type's overrides.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KratosBuildingRangeData {
    pub mode: BuildingRangeMode,
    /// Line/Cell stroke colour (`BuildingRange.Color=`, default `Colors::White`).
    pub color: [u8; 3],
    /// Line/Cell dashed strokes (`BuildingRange.Dashed=`, default `yes`).
    pub dashed: bool,
    /// SHP mode file name, lower-cased (`BuildingRange.SHP=`, default
    /// `placerange.shp`).
    pub shp: String,
    /// Frame index of the flat-cell SHP frame; frames start at
    /// `zero_frame_index + slope + 2` (`BuildingRange.ZeroFrameIndex=`).
    pub zero_frame_index: i32,
}

impl Default for KratosBuildingRangeData {
    fn default() -> Self {
        Self {
            mode: BuildingRangeMode::None,
            color: [252, 252, 252],
            dashed: true,
            shp: "placerange.shp".to_owned(),
            zero_frame_index: 0,
        }
    }
}

impl KratosBuildingRangeData {
    /// `BuildingRangeData::Read`: each key uses Kratos' reader defaults and
    /// leaves the previous value untouched when parsing fails.
    fn read(&mut self, section: &IniSection) {
        if let Some(mode) = section.read_name("BuildingRange.Mode", 2048) {
            let first = mode
                .trim()
                .as_bytes()
                .first()
                .copied()
                .unwrap_or_default()
                .to_ascii_uppercase();
            match first {
                b'L' => self.mode = BuildingRangeMode::Line,
                b'C' => self.mode = BuildingRangeMode::Cell,
                b'S' => self.mode = BuildingRangeMode::Shp,
                _ => {}
            }
        }
        self.color = section.read_kratos_color("BuildingRange.Color", self.color);
        self.dashed = section.read_ares_bool("BuildingRange.Dashed", self.dashed);
        // Kratos' INIFileBuffer only caches a key when YR's ReadString returns
        // nonzero, so an empty `BuildingRange.SHP=` is absent and keeps the
        // previous name.
        if let Some(shp) = section.read_name("BuildingRange.SHP", 2048) {
            self.shp = shp.to_ascii_lowercase();
        }
        self.zero_frame_index =
            section.read_ares_int("BuildingRange.ZeroFrameIndex", self.zero_frame_index);
    }

    /// `IsNotNone`: empty or `none` means no SHP file. Kratos stores the
    /// authored name; VERA keeps it lower-cased for asset lookup.
    pub fn shp_file(&self) -> Option<&str> {
        let name = self.shp.trim();
        (!name.is_empty() && !name.eq_ignore_ascii_case("none")).then_some(name)
    }

    /// Whether this data draws an SHP file in SHP mode.
    pub fn effective_shp_file(&self) -> Option<&str> {
        (self.mode == BuildingRangeMode::Shp)
            .then(|| self.shp_file())
            .flatten()
    }
}

/// `[AudioVisual] BuildingRange.*` defaults, read once during rules loading.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct KratosBuildingRangeGlobals {
    data: KratosBuildingRangeData,
}

impl KratosBuildingRangeGlobals {
    pub fn from_ini(ini: &IniFile) -> Self {
        let mut globals = Self::default();
        let Some(section) = ini.section("AudioVisual") else {
            return globals;
        };
        kratos_read(|| globals.data.read(section));
        globals
    }

    pub fn global(&self) -> &KratosBuildingRangeData {
        &self.data
    }

    /// Resolve one section's building range. Kratos only calls
    /// `INI::GetConfig<BuildingRangeData>` with an actual `BuildingTypeClass`,
    /// so other categories never read these keys and their presence there does
    /// not select Kratos.
    pub fn read_type(
        &self,
        section: &IniSection,
        category: ObjectCategory,
    ) -> KratosBuildingRangeData {
        if category != ObjectCategory::Building {
            return KratosBuildingRangeData::default();
        }
        let mut data = self.data.clone();
        kratos_read(|| data.read(section));
        data
    }
}
