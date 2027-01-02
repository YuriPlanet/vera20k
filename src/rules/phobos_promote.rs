//! Phobos `Promote.*` globals (`Ext/Rules/Body.{h,cpp}`).
//!
//! `[General] Promote.IncludeSpawns=` and the two `[AudioVisual]`
//! animation lists are read with the Phobos switch. Per-type overrides live on
//! [`crate::rules::object_type::ObjectType`] as
//! `phobos_promote_include_spawns`, `phobos_promote_veteran_animation` and
//! `phobos_promote_elite_animation`.
//!
//! ## Dependency rules
//! - Part of rules/ — no dependencies on sim/, render/, ui/, audio/ or net/.

use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::read_phobos_anim_vector;
use crate::rules::phobos_switch::phobos_read;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosPromoteGlobals {
    /// `[General] Promote.IncludeSpawns=`, default `no`: fallback for an unset
    /// type-level `Promote.IncludeSpawns`.
    pub include_spawns: bool,
    /// `[AudioVisual] Promote.VeteranAnimation=`, `ValueableVector<AnimTypeClass*>`:
    /// fallback for a type with no veteran list.
    pub veteran_animation: Vec<String>,
    /// `[AudioVisual] Promote.EliteAnimation=`, `ValueableVector<AnimTypeClass*>`:
    /// fallback for a type with no elite list.
    pub elite_animation: Vec<String>,
}

impl PhobosPromoteGlobals {
    pub fn from_ini(ini: &IniFile) -> Self {
        phobos_read(|| {
            let general = ini.section_or_empty("General");
            let audio = ini.section_or_empty("AudioVisual");
            Self {
                include_spawns: general.read_phobos_bool("Promote.IncludeSpawns", false),
                veteran_animation: read_phobos_anim_vector(&audio, "Promote.VeteranAnimation"),
                elite_animation: read_phobos_anim_vector(&audio, "Promote.EliteAnimation"),
            }
        })
    }
}
