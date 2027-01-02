//! Phobos `TechnoTypeExt` keys that no other type owner reads, one group per
//! mechanism family.
//!
//! Read order follows `TechnoTypeExt::LoadFromINI`
//! (`Ext/TechnoType/Body.cpp`):
//!
//! ```ini
//! VoiceCreated=      ; NullableIdx<VocClass>, unset     :853
//! DropCrate=         ; Nullable<Powerup>, unset          :1446
//! ```
//!
//! `VoiceCreated=` is a `NullableIdx<VocClass>` natively, so Phobos converts
//! the name to a Vox index while reading (`Utilities/TemplateDef.h:1878-1895`
//! calls `Lookuper::FindIndex`). The raw type reader keeps the spelling for
//! rules-only projections, and `bind_type_sound_references` resolves it
//! against the fixed sound catalog after the type readers ran, preserving the
//! occupied/pass history and the explicit blank `-1` state.
//!
//! `DropCrate=` is a `Nullable<Powerup>`: `detail::read<Powerup>`
//! (`Utilities/TemplateDef.h:648-676`) scans the fixed `[Powerups]` name table
//! case-insensitively, and an unknown name is a parse failure leaving it unset.
//!
//! ## Dependency rules
//! - Part of rules/ — no dependency on sim/, render/, ui/, etc.

use crate::rules::ini_parser::IniSection;
use crate::rules::powerups::POWERUP_NAMES;

/// The `TechnoTypeExt` keys owned here.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PhobosTechnoExtras {
    /// `VoiceCreated=` (`:853`), `NullableIdx`: the voice an object plays when
    /// a factory produces it (`Ext/House/Hooks.UnitFromFactory.cpp:7-24`).
    /// `None` is unset, `Some(None)` an explicit `-1` silence, and
    /// `Some(Some(name))` a resolved sound id.
    pub voice_created: Option<Option<String>>,
    /// `DropCrate=` (`:1446`), `Nullable<Powerup>`: the fixed `[Powerups]`
    /// slot a dying object leaves as a crate (`Ext/Techno/Hooks.cpp:667-686`).
    pub drop_crate: Option<usize>,
}

impl PhobosTechnoExtras {
    /// Reads every key in `LoadFromINI` order.
    pub fn from_section(section: &IniSection) -> Self {
        Self {
            voice_created: section.read_phobos_nullable_index_presence(
                "VoiceCreated",
                None,
                |raw| {
                    if crate::rules::ini_parser::is_native_none_type_name(raw) {
                        Some(None)
                    } else if raw.eq_ignore_ascii_case("<default>") {
                        None
                    } else {
                        Some(Some(raw.to_owned()))
                    }
                },
            ),
            drop_crate: section.read_name("DropCrate", 2048).and_then(|raw| {
                POWERUP_NAMES
                    .iter()
                    .position(|name| name.eq_ignore_ascii_case(raw))
            }),
        }
    }
}
