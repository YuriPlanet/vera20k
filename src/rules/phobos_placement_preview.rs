//! Phobos building placement preview settings.
//!
//! Native identity: Phobos `RulesExt` placement fields and `BuildingTypeExt`
//! (`src/Ext/Rules/Body.{h,cpp}`, `src/Ext/BuildingType/Body.{h,cpp}`), consumed
//! by `TacticalClass_DrawPlacement_PlacementPreview @ 0x6D528A` and
//! `CellClass_Draw_It_SetPlacementGridTranslucency @ 0x47EFAE`.
//!
//! This module owns the shared translucency value and the `[AudioVisual]`
//! globals. Per-BuildingType fields live on `ObjectType`; the client
//! `[Phobos] ShowPlacementPreview` switch lives in
//! `app::persistence::phobos_settings`. The readers open Phobos' per-game
//! switch through `rules::phobos_switch`; a retail game holds none of these
//! keys and draws the stock grid.

use crate::rules::art_data::{
    ANIM_DRAW_BITS_OPAQUE, ANIM_DRAW_BITS_TRANSLUCENT_25, ANIM_DRAW_BITS_TRANSLUCENT_50,
    ANIM_DRAW_BITS_TRANSLUCENT_75, anim_translucency_source_alpha,
};
use crate::rules::ini_parser::IniFile;

/// Phobos `TranslucencyLevel` (`Utilities/Constructs.h:459..510`), held as the
/// `CC_Draw_Shape` translucency bits it selects: only the exact 0/25/50/75
/// assignments select a blitter; every other integer maps to the opaque
/// default.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct Translucency(u32);

impl Translucency {
    pub const OPAQUE: Self = Self(ANIM_DRAW_BITS_OPAQUE);
    pub const T25: Self = Self(ANIM_DRAW_BITS_TRANSLUCENT_25);
    pub const T50: Self = Self(ANIM_DRAW_BITS_TRANSLUCENT_50);
    pub const T75: Self = Self(ANIM_DRAW_BITS_TRANSLUCENT_75);

    /// `TranslucencyLevel& operator=(int)`: an exact match, else opaque.
    pub fn from_int(value: i32) -> Self {
        match value {
            25 => Self::T25,
            50 => Self::T50,
            75 => Self::T75,
            _ => Self::OPAQUE,
        }
    }

    /// The blitter's source weight, from the shared anim translucency table.
    pub fn opacity(self) -> f32 {
        anim_translucency_source_alpha(self.0)
    }
}

/// `RulesExt`'s placement preview globals.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PlacementPreviewGlobals {
    /// `[AudioVisual] PlacementPreview=`, constructor default `false`.
    pub enabled: bool,
    /// `[AudioVisual] PlacementPreview.Translucency=`, default 75.
    pub translucency: Translucency,
    /// `[AudioVisual] PlacementGrid.Translucency=`, default 0.
    pub grid_translucency: Translucency,
    /// `PlacementGrid.TranslucencyWithPreview`: unset inherits
    /// `grid_translucency` (`Nullable<TranslucencyLevel>`).
    pub grid_translucency_with_preview: Option<Translucency>,
}

impl Default for PlacementPreviewGlobals {
    fn default() -> Self {
        // RulesExt constructor: PlacementPreview false, its translucency 75,
        // the grid 0, and the with-preview override unset.
        Self {
            enabled: false,
            translucency: Translucency::T75,
            grid_translucency: Translucency::OPAQUE,
            grid_translucency_with_preview: None,
        }
    }
}

impl PlacementPreviewGlobals {
    /// Whether no rules key changed the constructor values.
    pub(crate) fn is_default(&self) -> bool {
        self == &Self::default()
    }

    /// The active grid translucency: the with-preview override applies only
    /// while the rules feature and the client switch are both on.
    pub fn effective_grid_translucency(&self, client_switch: bool) -> Translucency {
        if self.enabled && client_switch {
            self.grid_translucency_with_preview
                .unwrap_or(self.grid_translucency)
        } else {
            self.grid_translucency
        }
    }

    pub fn from_ini(ini: &IniFile) -> Self {
        crate::rules::phobos_switch::phobos_read(|| {
            let section = ini.section_or_empty("AudioVisual");
            Self {
                enabled: section.read_bool("PlacementPreview", false),
                translucency: Translucency::from_int(
                    section.read_int("PlacementPreview.Translucency", 75),
                ),
                grid_translucency: Translucency::from_int(
                    section.read_int("PlacementGrid.Translucency", 0),
                ),
                grid_translucency_with_preview: section
                    .read_phobos_nullable_int("PlacementGrid.TranslucencyWithPreview", None)
                    .map(Translucency::from_int),
            }
        })
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    #[test]
    fn translucency_accepts_only_the_native_levels() {
        assert_eq!(Translucency::from_int(0), Translucency::OPAQUE);
        assert_eq!(Translucency::from_int(25), Translucency::T25);
        assert_eq!(Translucency::from_int(50), Translucency::T50);
        assert_eq!(Translucency::from_int(75), Translucency::T75);
        assert_eq!(Translucency::from_int(30), Translucency::OPAQUE);
        assert_eq!(Translucency::from_int(-1), Translucency::OPAQUE);
    }

    #[test]
    fn grid_translucency_with_preview_needs_the_client_switch() {
        let globals = PlacementPreviewGlobals {
            enabled: true,
            translucency: Translucency::T75,
            grid_translucency: Translucency::T25,
            grid_translucency_with_preview: Some(Translucency::T50),
        };
        assert_eq!(
            globals.effective_grid_translucency(false),
            Translucency::T25
        );
        assert_eq!(globals.effective_grid_translucency(true), Translucency::T50);
        let inherited = PlacementPreviewGlobals {
            grid_translucency_with_preview: None,
            ..globals
        };
        assert_eq!(
            inherited.effective_grid_translucency(true),
            Translucency::T25
        );
    }

    #[test]
    fn placement_keys_are_phobos_inputs_and_read_on_the_type() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[AudioVisual]\nPlacementPreview=yes\nPlacementPreview.Translucency=25\n\
             PlacementGrid.Translucency=50\nPlacementGrid.TranslucencyWithPreview=75\n\
             [BuildingTypes]\n0=TEST\n\
             [TEST]\nPlacementPreview=no\nPlacementPreview.Shape=PREVIEW~~~\n\
             PlacementPreview.ShapeFrame=3\nPlacementPreview.Offset=1,2,3\n\
             PlacementPreview.Remap=no\nPlacementPreview.Palette=TEST.PAL\n\
             PlacementPreview.Translucency=50\n",
        ))
        .expect("placement preview rules");

        assert!(rules.phobos(), "a placement preview key turns Phobos on");
        let globals = rules.placement_preview_globals();
        assert!(globals.enabled);
        assert_eq!(globals.translucency, Translucency::T25);
        assert_eq!(globals.grid_translucency, Translucency::T50);
        assert_eq!(
            globals.grid_translucency_with_preview,
            Some(Translucency::T75)
        );

        let object = rules.object("TEST").expect("TEST building");
        assert!(!object.placement_preview());
        assert_eq!(object.placement_preview_shape(), Some("PREVIEW~~~"));
        assert_eq!(object.placement_preview_shape_frame(), Some(3));
        assert_eq!(object.placement_preview_offset(), [1, 2, 3]);
        assert!(!object.placement_preview_remap());
        assert_eq!(object.placement_preview_palette(), Some("TEST.PAL"));
        assert_eq!(
            object.placement_preview_translucency(),
            Some(Translucency::T50)
        );
    }

    #[test]
    fn stock_rules_keep_the_defaults_and_phobos_off() {
        let rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).expect("stock rules");
        assert!(!rules.phobos());
        assert_eq!(
            rules.placement_preview_globals(),
            &PlacementPreviewGlobals::default()
        );
    }

    #[test]
    fn the_master_switch_keeps_placement_preview_off() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=no\n[AudioVisual]\nPlacementPreview=yes\n",
        ))
        .expect("master switch rules");
        assert!(!rules.phobos(), "[General] Phobos=no wins over the key");
        assert!(rules.placement_preview_globals().enabled);
    }
}
