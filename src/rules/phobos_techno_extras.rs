//! Phobos `TechnoTypeExt` keys that no other type owner reads, one group per
//! mechanism family.
//!
//! Read order follows `TechnoTypeExt::LoadFromINI`
//! (`Ext/TechnoType/Body.cpp`):
//!
//! ```ini
//! VoiceCreated=      ; NullableIdx<VocClass>, unset     :853
//! ```
//!
//! `VoiceCreated=` is a `NullableIdx<VocClass>` natively, so Phobos converts
//! the name to a Vox index while reading (`Utilities/TemplateDef.h:1878-1895`
//! calls `Lookuper::FindIndex`). VERA has no Vox registry at rules-parse time,
//! so the name is kept and resolved at use — the same deferred-lookup DRIFT
//! `[CrateRules] HealCrateSound=` records.
//!
//! ## Dependency rules
//! - Part of rules/ — no dependency on sim/, render/, ui/, etc.

use crate::rules::ini_parser::IniSection;

/// The `TechnoTypeExt` keys owned here.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PhobosTechnoExtras {
    /// `VoiceCreated=` (`:853`), `NullableIdx`: the voice an object plays when
    /// a factory produces it (`Ext/House/Hooks.UnitFromFactory.cpp:7-24`).
    pub voice_created: Option<String>,
}

impl PhobosTechnoExtras {
    /// Reads every key in `LoadFromINI` order.
    pub fn from_section(section: &IniSection) -> Self {
        Self {
            voice_created: section
                .read_phobos_nullable_with("VoiceCreated", None, |raw| Some(raw.to_owned())),
        }
    }
}
