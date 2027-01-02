//! Phobos `TechnoTypeExt` keys that no other type owner reads, one group per
//! mechanism family.
//!
//! Read order follows `TechnoTypeExt::LoadFromINI`
//! (`Ext/TechnoType/Body.cpp`):
//!
//! ```ini
//! SellSound=         ; NullableIdx<VocClass>, unset     :846
//! VoiceCreated=      ; NullableIdx<VocClass>, unset     :853
//! DropCrate=         ; Nullable<Powerup>, unset          :1446
//! ```
//!
//! `SellSound=` and `VoiceCreated=` are `NullableIdx<VocClass>` natively, so
//! Phobos converts each name to a Voc index while reading
//! (`Utilities/TemplateDef.h:1922-1939` calls `Lookuper::FindIndex`). The raw
//! type reader keeps the spelling for rules-only projections, and
//! `bind_type_sound_references` resolves each against the fixed sound catalog
//! after the type readers ran, preserving the occupied/pass history and the
//! explicit blank `-1` state.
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
    /// `SellSound=` (`:846`), `NullableIdx<VocClass>`: the sale sound a sold
    /// object plays at its location, falling back to `[AudioVisual] SellSound=`
    /// when unset. `Some(None)` is native `-1` (silence).
    pub sell_sound: Option<Option<String>>,
    /// `VoiceCreated=` (`:853`), `NullableIdx`: the voice an object plays when
    /// a factory produces it (`Ext/House/Hooks.UnitFromFactory.cpp:7-24`).
    /// `None` is unset, `Some(None)` an explicit `-1` silence, and
    /// `Some(Some(name))` a resolved sound id.
    pub voice_created: Option<Option<String>>,
    /// `DropCrate=` (`:1446`), `Nullable<Powerup>`: the fixed `[Powerups]`
    /// slot a dying object leaves as a crate (`Ext/Techno/Hooks.cpp:667-686`).
    pub drop_crate: Option<usize>,
}

/// Read one `NullableIdx<VocClass>` spelling before catalog binding: catalog
/// resolution happens in `bind_type_sound_references`, which replays every
/// projected rules pass. `none`/`<none>` are already native `-1`; an unknown
/// name stays in the spelling for rules-only callers.
fn read_nullable_sound_spelling(section: &IniSection, key: &str) -> Option<Option<String>> {
    section.read_phobos_nullable_index_presence(key, None, |raw| {
        if crate::rules::ini_parser::is_native_none_type_name(raw) {
            Some(None)
        } else if raw.eq_ignore_ascii_case("<default>") {
            None
        } else {
            Some(Some(raw.to_owned()))
        }
    })
}

impl PhobosTechnoExtras {
    /// Reads every key in `LoadFromINI` order.
    pub fn from_section(section: &IniSection) -> Self {
        Self {
            sell_sound: read_nullable_sound_spelling(section, "SellSound"),
            voice_created: read_nullable_sound_spelling(section, "VoiceCreated"),
            drop_crate: section.read_name("DropCrate", 2048).and_then(|raw| {
                POWERUP_NAMES
                    .iter()
                    .position(|name| name.eq_ignore_ascii_case(raw))
            }),
        }
    }
}
