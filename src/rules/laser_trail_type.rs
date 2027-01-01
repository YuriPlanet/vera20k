//! Phobos `[LaserTrailTypes]` catalog and `[LaserTrailType]` settings.
//!
//! Phobos evidence: `src/New/Type/LaserTrailTypeClass.{h,cpp}` (constructor
//! defaults and `LoadFromINI` read order), `Utilities/Enumerable.h`
//! (case-insensitive registry with first-reference dedup), and
//! `docs/New-or-Enhanced-Logics.md` "Laser trails". The runtime effect lives
//! in `app::presentation::laser_trails`; this module only owns the parsed data
//! and its INI readers.

use crate::rules::ini_parser::{IniFile, IniSection};

/// One TechnoType ART trail attachment (`LaserTrailN.Type/FLH/IsOnTurret`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaserTrailAttachment {
    pub type_index: u32,
    pub flh: [i32; 3],
    pub on_turret: bool,
}

/// Phobos `TechnoTypeExt::LoadFromINI` reads `LaserTrailN.*` until the first
/// absent `.Type`; it has no slot cap. The parser uses the section's entry
/// count only as a finite upper bound.

/// Phobos `LaserTrailTypeClass::DrawType` (`Enum<LaserTrailDrawType>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaserTrailDrawType {
    #[default]
    Laser,
    EBolt,
    RadBeam,
}

/// One `[LaserTrailType]` entry, with the constructor defaults from
/// `LaserTrailTypeClass.h`.
#[derive(Debug, Clone, PartialEq)]
pub struct LaserTrailType {
    pub name: String,
    pub draw_type: LaserTrailDrawType,
    pub is_house_color: bool,
    pub color: [u8; 3],
    pub thickness: i32,
    pub is_alternate_color: bool,
    pub bolt_colors: [Option<[u8; 3]>; 3],
    pub bolt_disable: [bool; 3],
    pub bolt_arcs: i32,
    pub bolt_z_adjust: i32,
    pub beam_color: Option<[u8; 3]>,
    pub beam_amplitude: f64,
    pub fade_duration: Option<i32>,
    pub segment_length: i32,
    pub ignore_vertical: bool,
    pub is_intense: bool,
    pub cloak_visible: bool,
    pub cloak_visible_detected_only: bool,
    pub drop_pod_only: bool,
    pub is_hideable: bool,
}

impl LaserTrailType {
    /// `LaserTrailTypeClass::LaserTrailTypeClass(const char*)`.
    pub fn with_defaults(name: &str) -> Self {
        Self {
            name: name.to_string(),
            draw_type: LaserTrailDrawType::Laser,
            is_house_color: false,
            color: [255, 0, 0],
            thickness: 4,
            is_alternate_color: false,
            bolt_colors: [None; 3],
            bolt_disable: [false; 3],
            bolt_arcs: 8,
            bolt_z_adjust: 0,
            beam_color: None,
            beam_amplitude: 40.0,
            fade_duration: None,
            segment_length: 128,
            ignore_vertical: false,
            is_intense: false,
            cloak_visible: false,
            cloak_visible_detected_only: false,
            drop_pod_only: false,
            is_hideable: true,
        }
    }

    /// `LaserTrailTypeClass::LoadFromINI`: same key order, exact-case keys and
    /// Phobos readers. A missing section keeps the constructor defaults.
    pub fn from_ini_section(name: &str, section: Option<&IniSection>) -> Self {
        let mut out = Self::with_defaults(name);
        let Some(section) = section else {
            return out;
        };

        out.draw_type = crate::rules::phobos_switch::phobos_read(|| {
            section.read_string_with("DrawType", 2048, out.draw_type, |current, raw| {
                parse_draw_type(raw).unwrap_or(current)
            })
        });
        out.is_house_color = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_bool("IsHouseColor", out.is_house_color)
        });
        out.color = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_color("Color", out.color)
        });
        out.thickness = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_int("Thickness", out.thickness)
        });

        out.is_alternate_color = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_bool("IsAlternateColor", out.is_alternate_color)
        });

        for (idx, key) in ["Bolt.Color1", "Bolt.Color2", "Bolt.Color3"]
            .into_iter()
            .enumerate()
        {
            out.bolt_colors[idx] = crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_color(key, out.bolt_colors[idx])
            });
        }
        for (idx, key) in ["Bolt.Disable1", "Bolt.Disable2", "Bolt.Disable3"]
            .into_iter()
            .enumerate()
        {
            out.bolt_disable[idx] = crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_bool(key, out.bolt_disable[idx])
            });
        }

        out.bolt_arcs = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_int("Bolt.Arcs", out.bolt_arcs)
        });
        out.bolt_z_adjust = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_int("Bolt.ZAdjust", out.bolt_z_adjust)
        });

        out.beam_color = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_nullable_color("Beam.Color", out.beam_color)
        });
        out.beam_amplitude = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_double("Beam.Amplitude", out.beam_amplitude)
        });

        out.fade_duration = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_nullable_int("FadeDuration", out.fade_duration)
        });
        out.segment_length = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_int("SegmentLength", out.segment_length)
        });
        out.ignore_vertical = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_bool("IgnoreVertical", out.ignore_vertical)
        });
        out.is_intense = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_bool("IsIntense", out.is_intense)
        });
        out.cloak_visible = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_bool("CloakVisible", out.cloak_visible)
        });
        out.cloak_visible_detected_only = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_bool("CloakVisible.DetectedOnly", out.cloak_visible_detected_only)
        });
        out.drop_pod_only = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_bool("DropPodOnly", out.drop_pod_only)
        });
        out.is_hideable = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_bool("IsHideable", out.is_hideable)
        });

        out
    }

    /// `DrawType` fallback durations in `LaserTrailClass::Update`.
    pub const fn fade_duration(&self, default: i32) -> i32 {
        match self.fade_duration {
            Some(value) => value,
            None => default,
        }
    }
}

fn parse_draw_type(raw: &str) -> Option<LaserTrailDrawType> {
    if raw.eq_ignore_ascii_case("laser") {
        Some(LaserTrailDrawType::Laser)
    } else if raw.eq_ignore_ascii_case("ebolt") {
        Some(LaserTrailDrawType::EBolt)
    } else if raw.eq_ignore_ascii_case("radbeam") {
        Some(LaserTrailDrawType::RadBeam)
    } else {
        None
    }
}

/// Phobos `Enumerable<LaserTrailTypeClass>`: the `[LaserTrailTypes]` main
/// section lists type names as values; every listed name gets one entry, in
/// first-listed order, deduplicated case-insensitively. Each entry is loaded
/// from its own section (or keeps the constructor defaults when absent).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LaserTrailRegistry {
    entries: Vec<LaserTrailType>,
}

impl LaserTrailRegistry {
    pub const SECTION: &'static str = "LaserTrailTypes";

    pub fn from_ini(ini: &IniFile) -> Self {
        let Some(section) = section_ci(ini, Self::SECTION) else {
            return Self::default();
        };
        let mut entries: Vec<LaserTrailType> = Vec::new();
        for key in section.keys() {
            let Some(name) = section.read_name(key, 2048) else {
                continue;
            };
            if entries
                .iter()
                .any(|entry| entry.name.eq_ignore_ascii_case(name))
            {
                continue;
            }
            let type_section = section_ci(ini, name);
            entries.push(LaserTrailType::from_ini_section(name, type_section));
        }
        Self { entries }
    }

    pub fn entries(&self) -> &[LaserTrailType] {
        &self.entries
    }

    pub fn get(&self, index: u32) -> Option<&LaserTrailType> {
        self.entries.get(index as usize)
    }

    pub fn find(&self, name: &str) -> Option<u32> {
        self.entries
            .iter()
            .position(|entry| entry.name.eq_ignore_ascii_case(name))
            .map(|index| index as u32)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Phobos `ValueableIdxVector` over the comma-only tokenizer: blank and
    /// none tokens are skipped, unknown names are dropped, and token order is
    /// preserved. Returns `None` when the key is absent so the caller keeps its
    /// previous list.
    pub fn read_name_list(&self, section: &IniSection, key: &str) -> Option<Vec<u32>> {
        let names = read_name_tokens(section, key)?;
        let mut indices = Vec::new();
        for token in names {
            if let Some(index) = self.find(&token) {
                indices.push(index);
            }
        }
        Some(indices)
    }

    /// Resolve a list of raw type names (the Rules-side VoxelAnim field) into
    /// registry indices, dropping unknown and none names.
    pub fn resolve_names<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Vec<u32> {
        names
            .into_iter()
            .filter_map(|name| {
                let name = name.trim_matches(|c| matches!(c, ' ' | '\t' | '\r'));
                if name.is_empty() || crate::rules::ini_parser::is_native_none_type_name(name) {
                    None
                } else {
                    self.find(name)
                }
            })
            .collect()
    }
}

/// Comma-only type-name list used by Phobos `ValueableIdxVector` and the
/// Rules-side VoxelAnim `LaserTrail.Types` fallback. The raw reader keeps the
/// tokens trimmed by `ReadString`; each token is then trimmed like Phobos
/// `detail::parse_indexes`, and blank/none markers are dropped. `None` means
/// the key is absent.
pub fn read_name_tokens(section: &IniSection, key: &str) -> Option<Vec<String>> {
    let tokens = section.read_list(key, 2048)?;
    Some(
        tokens
            .into_iter()
            .filter_map(|token| {
                let token = token.trim_matches(|c| matches!(c, ' ' | '\t' | '\r'));
                if token.is_empty() || crate::rules::ini_parser::is_native_none_type_name(token) {
                    None
                } else {
                    Some(token.to_owned())
                }
            })
            .collect(),
    )
}

/// Native section lookup is case-insensitive; keep an exact hit first and fall
/// back to the first case-insensitive name so Phobos sections authored with
/// mixed case still resolve.
pub(crate) fn section_ci<'a>(ini: &'a IniFile, name: &str) -> Option<&'a IniSection> {
    ini.section(name).or_else(|| {
        ini.section_names()
            .into_iter()
            .find(|candidate| candidate.eq_ignore_ascii_case(name))
            .and_then(|candidate| ini.section(candidate))
    })
}
#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;

    #[test]
    fn registry_keeps_listed_order_deduplicates_and_defaults_missing_sections() {
        let ini = IniFile::from_str(
            "[LaserTrailTypes]\n0=FirstTrail\n1=SecondTrail\n2=firsttrail\n3=missing\n",
        );
        let registry = LaserTrailRegistry::from_ini(&ini);
        assert_eq!(registry.len(), 3);
        assert_eq!(registry.get(0).unwrap().name, "FirstTrail");
        assert_eq!(registry.get(1).unwrap().name, "SecondTrail");
        assert_eq!(registry.get(2).unwrap().name, "missing");
        assert_eq!(
            registry.get(2).unwrap(),
            &LaserTrailType::with_defaults("missing")
        );
        assert_eq!(registry.find("SECONDTRAIL"), Some(1));
        assert_eq!(registry.find("absent"), None);
    }

    #[test]
    fn type_reads_every_documented_key_with_phobos_defaults() {
        let ini = IniFile::from_str(
            "[LaserTrailTypes]\n0=Custom\n\n[Custom]\n\
             DrawType=EBolt\nIsHouseColor=yes\nColor=10,20,30\nThickness=7\n\
             IsAlternateColor=yes\nBolt.Color1=1,2,3\nBolt.Color2=4,5,6\nBolt.Color3=7,8,9\n\
             Bolt.Disable1=yes\nBolt.Disable2=no\nBolt.Disable3=yes\n\
             Bolt.Arcs=12\nBolt.ZAdjust=-4\nBeam.Color=21,22,23\nBeam.Amplitude=55.5\n\
             FadeDuration=33\nSegmentLength=256\nIgnoreVertical=yes\nIsIntense=yes\n\
             CloakVisible=yes\nCloakVisible.DetectedOnly=yes\nDropPodOnly=yes\nIsHideable=no\n",
        );
        let registry = LaserTrailRegistry::from_ini(&ini);
        let trail = registry.get(0).unwrap();
        assert_eq!(trail.draw_type, LaserTrailDrawType::EBolt);
        assert!(trail.is_house_color);
        assert_eq!(trail.color, [10, 20, 30]);
        assert_eq!(trail.thickness, 7);
        assert!(trail.is_alternate_color);
        assert_eq!(
            trail.bolt_colors,
            [Some([1, 2, 3]), Some([4, 5, 6]), Some([7, 8, 9])]
        );
        assert_eq!(trail.bolt_disable, [true, false, true]);
        assert_eq!(trail.bolt_arcs, 12);
        assert_eq!(trail.bolt_z_adjust, -4);
        assert_eq!(trail.beam_color, Some([21, 22, 23]));
        assert_eq!(trail.beam_amplitude, 55.5);
        assert_eq!(trail.fade_duration, Some(33));
        assert_eq!(trail.segment_length, 256);
        assert!(trail.ignore_vertical);
        assert!(trail.is_intense);
        assert!(trail.cloak_visible);
        assert!(trail.cloak_visible_detected_only);
        assert!(trail.drop_pod_only);
        assert!(!trail.is_hideable);
        assert_eq!(trail.fade_duration(64), 33);

        let default = LaserTrailType::with_defaults("D");
        assert_eq!(default.draw_type, LaserTrailDrawType::Laser);
        assert_eq!(default.color, [255, 0, 0]);
        assert_eq!(default.thickness, 4);
        assert_eq!(default.bolt_arcs, 8);
        assert_eq!(default.beam_amplitude, 40.0);
        assert_eq!(default.segment_length, 128);
        assert_eq!(default.fade_duration(64), 64);
        assert_eq!(default.fade_duration(17), 17);
        assert_eq!(default.fade_duration(15), 15);
        assert!(default.is_hideable);
    }

    #[test]
    fn invalid_draw_type_and_nullable_tokens_keep_phobos_semantics() {
        let ini = IniFile::from_str(
            "[LaserTrailTypes]\n0=Bad\n\n[Bad]\nDrawType=plasma\nColor=wat\n\
             FadeDuration=<none>\nBeam.Color=<none>\nBolt.Color1=<none>\n",
        );
        let registry = LaserTrailRegistry::from_ini(&ini);
        let trail = registry.get(0).unwrap();
        assert_eq!(trail.draw_type, LaserTrailDrawType::Laser);
        assert_eq!(trail.color, [255, 0, 0]);
        assert_eq!(trail.fade_duration, None);
        assert_eq!(trail.beam_color, None);
        assert_eq!(trail.bolt_colors[0], None);
    }

    #[test]
    fn art_attachments_stop_at_the_first_missing_or_unknown_type() {
        let ini = IniFile::from_str(
            "[LaserTrailTypes]\n0=Red\n1=Blue\n\n\
             [TRAILUNIT]\n\
             LaserTrail0.Type=Red\nLaserTrail0.FLH=1,2,3\nLaserTrail0.IsOnTurret=yes\n\
             LaserTrail1.Type=Blue\n\
             LaserTrail2.Type=Unknown\nLaserTrail3.Type=Red\n",
        );
        let art = ArtRegistry::from_ini(&ini);
        let entry = art.get("TRAILUNIT").expect("unit art");
        assert_eq!(entry.laser_trail_attachments.len(), 2);
        assert_eq!(
            entry.laser_trail_attachments[0],
            LaserTrailAttachment {
                type_index: 0,
                flh: [1, 2, 3],
                on_turret: true,
            }
        );
        assert_eq!(
            entry.laser_trail_attachments[1],
            LaserTrailAttachment {
                type_index: 1,
                flh: [0, 0, 0],
                on_turret: false,
            }
        );
    }

    #[test]
    fn art_laser_trail_types_list_filters_none_and_unknown_names() {
        let ini = IniFile::from_str(
            "[LaserTrailTypes]\n0=Red\n1=Blue\n\n\
             [ROCKET]\nLaserTrail.Types=blue, <none>, missing, RED\n",
        );
        let art = ArtRegistry::from_ini(&ini);
        let trails = art.laser_trails();
        let entry = art.get("ROCKET").expect("projectile art");
        assert_eq!(
            trails.resolve_names(["BLUE", "", "<none>", "missing", "Red"]),
            vec![1, 0]
        );
        assert_eq!(entry.laser_trail_types, vec![1, 0]);
    }

    #[test]
    fn voxel_anim_rules_fallback_reads_laser_trail_types_list() {
        use crate::rules::voxel_anim_type::VoxelAnimType;
        let ini = IniFile::from_str(
            "[LaserTrailTypes]\n0=Red\n1=Blue\n\n\
             [SPARK]\nLaserTrail.Types=Blue, Red\n",
        );
        let registry = LaserTrailRegistry::from_ini(&ini);
        let section = ini.section("SPARK").unwrap();
        let voxel = VoxelAnimType::from_ini_section("SPARK", section);
        assert_eq!(
            voxel.laser_trail_types,
            vec!["Blue".to_string(), "Red".to_string()]
        );
        assert_eq!(
            registry.resolve_names(voxel.laser_trail_types.iter().map(String::as_str)),
            vec![1, 0]
        );
    }

    #[test]
    fn invalid_numeric_values_keep_the_phobos_defaults_and_keys_are_case_sensitive() {
        let ini = IniFile::from_str(
            "[LaserTrailTypes]\n0=Bad\n\n[Bad]\n\
             Thickness=abc\nSegmentLength=oops\nFadeDuration=bad\n\
             Bolt.Arcs=nope\nBeam.Amplitude=nan? \nColor=10,20\n\
             thickness=99\nsegmentlength=999\n",
        );
        let registry = LaserTrailRegistry::from_ini(&ini);
        let trail = registry.get(0).unwrap();
        assert_eq!(trail.thickness, 4);
        assert_eq!(trail.segment_length, 128);
        assert_eq!(trail.fade_duration, None);
        assert_eq!(trail.bolt_arcs, 8);
        assert_eq!(trail.beam_amplitude, 40.0);
        assert_eq!(trail.color, [255, 0, 0]);
    }

    #[test]
    fn art_attachment_slots_read_all_contiguous_slots_past_sixty_four() {
        let mut ini = String::from("[LaserTrailTypes]\n0=TRAIL\n\n[TRAIL]\n[UNIT]\n");
        for slot in 0..70 {
            ini.push_str(&format!("LaserTrail{slot}.Type=TRAIL\n"));
        }
        ini.push_str("LaserTrail70.FLH=1,2,3\nLaserTrail72.Type=TRAIL\n");
        let ini = IniFile::from_str(&ini);
        let art = ArtRegistry::from_ini(&ini);
        let attachments = &art.get("UNIT").unwrap().laser_trail_attachments;
        assert_eq!(attachments.len(), 70);
        assert!(
            attachments
                .iter()
                .all(|attachment| attachment.type_index == 0)
        );
    }

    #[test]
    fn art_attachment_reads_are_recorded_under_the_phobos_reader() {
        let ini = IniFile::from_str(
            "[LaserTrailTypes]\n0=TRAIL\n\n[TRAIL]\n\n[UNIT]\n\
             LaserTrail0.Type=TRAIL\nLaserTrail0.FLH=1,2,3\nLaserTrail0.IsOnTurret=yes\n",
        );
        let (_, reads) = crate::rules::ares_switch::record(|| ArtRegistry::from_ini(&ini));
        let phobos: Vec<_> = reads.phobos_only().collect();
        for key in [
            "LaserTrail0.Type",
            "LaserTrail0.FLH",
            "LaserTrail0.IsOnTurret",
        ] {
            assert!(
                phobos.contains(&("UNIT", key)),
                "{key} must be attributed to Phobos, got {phobos:?}"
            );
        }
    }
}
