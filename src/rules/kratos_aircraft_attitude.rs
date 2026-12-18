//! Kratos `AircraftAttitude.*` aircraft pitch and spawn-child facing settings.
//!
//! KratosPP `Ext/TechnoType/AircraftAttitudeData.h` reads these keys from
//! `[AudioVisual]` first, then from the type section (`GetConfig` creates the
//! data on demand, so only AircraftType sections are read). The component is
//! attached only to Aircraft types and disables itself at runtime unless that
//! aircraft also uses the Fly locomotor and a Voxel model.
//!
//! The manual documents the direction offsets as a 16-point circle
//! (`N=0, NE=2, E=4, ...`). The source's `DirNormalized`/`GetRadian`/
//! `Radians2Dir` round trip in `GetRelativeDir` rotates the opposite way, so
//! this port follows the source and clamps the documented `[0-15]` range to
//! keep malformed INI values safe.

use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::IniSection;
use crate::rules::kratos_switch::kratos_read;
use crate::rules::object_type::ObjectCategory;

/// Kratos `AircraftAttitudeData`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct KratosAircraftAttitudeData {
    /// `DisableAircraftAutoPitch=`, default `no`.
    pub disable_auto_pitch: bool,
    /// `SpawnTakingOffDir=`, clamped to `[0, 15]`, default `0`.
    pub spawn_takeoff_dir: i32,
    /// `SpawnLandingDir=`, defaults to the resolved `SpawnTakingOffDir`.
    pub spawn_land_dir: i32,
}

impl KratosAircraftAttitudeData {
    pub const fn auto_pitch_enabled(&self) -> bool {
        !self.disable_auto_pitch
    }

    fn read(&mut self, section: &IniSection) {
        self.disable_auto_pitch =
            section.read_ares_bool("DisableAircraftAutoPitch", self.disable_auto_pitch);
        self.spawn_takeoff_dir = section
            .read_ares_int("SpawnTakingOffDir", self.spawn_takeoff_dir)
            .clamp(0, 15);
        // Kratos passes the just-updated takeoff direction as this key's
        // default, not the previous landing direction.
        self.spawn_land_dir = section
            .read_ares_int("SpawnLandingDir", self.spawn_takeoff_dir)
            .clamp(0, 15);
    }
}

/// `[AudioVisual] AircraftAttitude.*` defaults, read once during rules load.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct KratosAircraftAttitudeGlobals {
    data: KratosAircraftAttitudeData,
}

impl KratosAircraftAttitudeGlobals {
    pub fn from_ini(ini: &IniFile) -> Self {
        let mut globals = Self::default();
        let Some(section) = ini.section("AudioVisual") else {
            return globals;
        };
        kratos_read(|| globals.data.read(section));
        globals
    }

    pub const fn global(&self) -> &KratosAircraftAttitudeData {
        &self.data
    }

    /// Kratos calls `GetConfig<AircraftAttitudeData>` only for an
    /// `AircraftTypeClass`; other categories never read these keys.
    pub fn read_type(
        &self,
        section: &IniSection,
        category: ObjectCategory,
    ) -> KratosAircraftAttitudeData {
        if category != ObjectCategory::Aircraft {
            return KratosAircraftAttitudeData::default();
        }
        let mut data = self.data;
        kratos_read(|| data.read(section));
        data
    }
}
