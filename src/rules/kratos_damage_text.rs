//! Kratos `DamageText` rules (`Ext/TechnoType/DamageTextData.h`,
//! `Ext/Common/PrintTextData.h`).
//!
//! `[AudioVisual] DamageText.*` holds the global settings, an optional
//! `DamageText.<InfDeath>.*` group narrows them for one `InfDeath=` value, and
//! a `[WarheadType]` section overrides both with `DamageText.*`. Every
//! `DamageTextData::Read` applies the generic keys to both the Damage and the
//! Repair state first, then that state's own keys.

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::kratos_switch::kratos_read;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrintTextAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShpDrawStyle {
    Number,
    Text,
    Progress,
}

impl Default for ShpDrawStyle {
    fn default() -> Self {
        Self::Number
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PrintTextData {
    pub print_offset: [i32; 2],
    pub shadow_offset: [i32; 2],
    pub color: [u8; 3],
    pub shadow_color: [u8; 3],
    pub is_house_color: bool,
    pub align: PrintTextAlign,
    pub use_shp: bool,
    pub shp_draw_style: ShpDrawStyle,
    /// Normalised lower-case SHP file name.
    pub shp: String,
    pub zero_frame_index: i32,
    pub max_frame_index: i32,
    pub image_size: [i32; 2],
    pub wrap: i32,
    pub no_numbers: bool,
    pub hit_shp: String,
    pub hit_index: i32,
    pub miss_shp: String,
    pub miss_index: i32,
    pub crit_shp: String,
    pub crit_index: i32,
    pub glancing_shp: String,
    pub glancing_index: i32,
    pub block_shp: String,
    pub block_index: i32,
}

impl Default for PrintTextData {
    fn default() -> Self {
        Self {
            print_offset: [0, 0],
            shadow_offset: [1, 1],
            color: [252, 252, 252],
            shadow_color: [82, 85, 82],
            is_house_color: false,
            align: PrintTextAlign::Left,
            use_shp: false,
            shp_draw_style: ShpDrawStyle::Number,
            shp: "pipsnum.shp".to_owned(),
            zero_frame_index: 0,
            max_frame_index: -1,
            image_size: [5, 8],
            wrap: 1,
            no_numbers: false,
            hit_shp: "pipstext.shp".to_owned(),
            hit_index: 0,
            miss_shp: "pipstext.shp".to_owned(),
            miss_index: 2,
            crit_shp: "pipstext.shp".to_owned(),
            crit_index: 3,
            glancing_shp: "pipstext.shp".to_owned(),
            glancing_index: 4,
            block_shp: "pipstext.shp".to_owned(),
            block_index: 5,
        }
    }
}

impl PrintTextData {
    fn read(&mut self, section: &IniSection, title: &str) {
        self.print_offset =
            section.read_kratos_int_pair(&format!("{title}PrintOffset"), self.print_offset);
        self.shadow_offset =
            section.read_kratos_int_pair(&format!("{title}ShadowOffset"), self.shadow_offset);
        self.color = section.read_kratos_color(&format!("{title}Color"), self.color);
        self.shadow_color =
            section.read_kratos_color(&format!("{title}ShadowColor"), self.shadow_color);
        self.is_house_color =
            section.read_ares_bool(&format!("{title}IsHouseColor"), self.is_house_color);
        if let Some(align) = section.read_name(&format!("{title}Align"), 0x80) {
            let first = align.as_bytes().first().copied().unwrap_or_default();
            self.align = match first.to_ascii_uppercase() {
                b'C' => PrintTextAlign::Center,
                b'R' => PrintTextAlign::Right,
                _ => PrintTextAlign::Left,
            };
        }
        self.use_shp = section.read_ares_bool(&format!("{title}UseSHP"), self.use_shp);
        if let Some(shp) = section.read_name(&format!("{title}SHP"), 2048) {
            self.shp = normalize_shp_name(&shp);
        }
        self.zero_frame_index =
            section.read_ares_int(&format!("{title}ZeroFrameIndex"), self.zero_frame_index);
        self.max_frame_index =
            section.read_ares_int(&format!("{title}MaxFrameIndex"), self.max_frame_index);
        self.image_size =
            section.read_kratos_int_pair(&format!("{title}ImageSize"), self.image_size);
        self.wrap = section.read_ares_int(&format!("{title}Wrap"), self.wrap);
        self.no_numbers = section.read_ares_bool(&format!("{title}NoNumbers"), self.no_numbers);
        for suffix in [
            "HIT.SHP",
            "MISS.SHP",
            "CRIT.SHP",
            "GLANCING.SHP",
            "BLOCK.SHP",
        ] {
            if let Some(shp) = section.read_name(&format!("{title}{suffix}"), 2048) {
                let normalized = normalize_shp_name(&shp);
                match suffix {
                    "HIT.SHP" => self.hit_shp = normalized,
                    "MISS.SHP" => self.miss_shp = normalized,
                    "CRIT.SHP" => self.crit_shp = normalized,
                    "GLANCING.SHP" => self.glancing_shp = normalized,
                    "BLOCK.SHP" => self.block_shp = normalized,
                    _ => {}
                }
            }
        }
        self.hit_index = section.read_ares_int(&format!("{title}HIT.Index"), self.hit_index);
        self.miss_index = section.read_ares_int(&format!("{title}MISS.Index"), self.miss_index);
        self.crit_index = section.read_ares_int(&format!("{title}CRIT.Index"), self.crit_index);
        self.glancing_index =
            section.read_ares_int(&format!("{title}GLANCING.Index"), self.glancing_index);
        self.block_index = section.read_ares_int(&format!("{title}BLOCK.Index"), self.block_index);
    }

    /// SHP files this state can actually draw today, in load order. Numeric
    /// damage/repair labels only use `SHP=`; `NoNumbers=` and non-number
    /// styles draw nothing until a long-text label producer exists, so their
    /// status files (which default to `pipstext.shp`) are not preloaded.
    pub fn referenced_shp_names(&self, out: &mut Vec<String>) {
        if !self.use_shp || self.no_numbers || self.shp_draw_style != ShpDrawStyle::Number {
            return;
        }
        let name = &self.shp;
        if is_loadable_shp(name) && !out.iter().any(|existing| existing == name) {
            out.push(name.clone());
        }
    }
}

fn normalize_shp_name(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// Kratos `StringEx::IsNotNone`: empty, `none` and `<none>` name no file.
pub fn is_loadable_shp(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && !name.eq_ignore_ascii_case("none") && !name.eq_ignore_ascii_case("<none>")
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DamageTextEntity {
    pub print: PrintTextData,
    pub hidden: bool,
    pub detail: bool,
    pub rate: i32,
    pub x_offset: [i32; 2],
    pub y_offset: [i32; 2],
    pub roll_speed: i32,
    pub duration: i32,
}

impl DamageTextEntity {
    fn new(is_damage: bool) -> Self {
        let mut print = PrintTextData::default();
        if is_damage {
            print.color = [252, 0, 0];
            print.zero_frame_index = 30;
            print.hit_index = 1;
        } else {
            print.color = [0, 252, 0];
            print.zero_frame_index = 0;
            print.hit_index = 0;
        }
        Self {
            print,
            hidden: false,
            detail: true,
            rate: 0,
            x_offset: [-15, 15],
            y_offset: [-12, 12],
            roll_speed: 1,
            duration: 75,
        }
    }

    fn read(&mut self, section: &IniSection, title: &str) {
        self.print.read(section, title);
        self.hidden = section.read_ares_bool(&format!("{title}Hidden"), self.hidden);
        self.detail = section.read_ares_bool(&format!("{title}Detail"), self.detail);
        self.rate = section.read_ares_int(&format!("{title}Rate"), self.rate);
        self.x_offset = section.read_kratos_int_pair(&format!("{title}XOffset"), self.x_offset);
        self.y_offset = section.read_kratos_int_pair(&format!("{title}YOffset"), self.y_offset);
        self.roll_speed = section.read_ares_int(&format!("{title}RollSpeed"), self.roll_speed);
        self.duration = section.read_ares_int(&format!("{title}Duration"), self.duration);
    }

    pub fn referenced_shp_names(&self, out: &mut Vec<String>) {
        self.print.referenced_shp_names(out);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DamageTextData {
    pub hidden: bool,
    pub damage: DamageTextEntity,
    pub repair: DamageTextEntity,
}

impl Default for DamageTextData {
    fn default() -> Self {
        Self {
            hidden: false,
            damage: DamageTextEntity::new(true),
            repair: DamageTextEntity::new(false),
        }
    }
}

impl DamageTextData {
    fn read(&mut self, section: &IniSection, title: &str) {
        self.hidden = section.read_ares_bool(&format!("{title}Hidden"), self.hidden);
        self.damage.read(section, title);
        self.damage.read(section, &format!("{title}Damage."));
        self.repair.read(section, title);
        self.repair.read(section, &format!("{title}Repair."));
    }

    pub fn entity(&self, is_damage: bool) -> &DamageTextEntity {
        if is_damage {
            &self.damage
        } else {
            &self.repair
        }
    }

    pub fn referenced_shp_names(&self, out: &mut Vec<String>) {
        self.damage.referenced_shp_names(out);
        self.repair.referenced_shp_names(out);
    }
}

/// Effective `[AudioVisual] DamageText.*` settings and the Awake kill switch.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KratosDamageTextGlobals {
    base: DamageTextData,
    disabled: bool,
    default_warhead: DamageTextData,
}

impl Default for KratosDamageTextGlobals {
    fn default() -> Self {
        Self {
            base: DamageTextData::default(),
            disabled: false,
            default_warhead: DamageTextData::default(),
        }
    }
}

impl KratosDamageTextGlobals {
    pub fn from_ini(ini: &IniFile) -> Self {
        let mut globals = Self::default();
        let Some(section) = ini.section("AudioVisual") else {
            return globals;
        };
        let mut base = DamageTextData::default();
        kratos_read(|| base.read(section, "DamageText."));
        // `Awake()` asks for the AudioVisual config directly. Its `Read`
        // takes `InfDeath=` from that section (default 0), layers the matching
        // `DamageText.<InfDeath>.` group, then runs the generic pass again.
        let inf_death = kratos_read(|| section.read_ares_int("InfDeath", 0));
        let mut awake = base.clone();
        let title = format!("DamageText.{inf_death}.");
        kratos_read(|| awake.read(section, &title));
        kratos_read(|| awake.read(section, "DamageText."));
        let mut default_warhead = base.clone();
        kratos_read(|| default_warhead.read(section, "DamageText.0."));
        globals.base = base;
        globals.disabled = awake.hidden;
        globals.default_warhead = default_warhead;
        globals
    }

    pub fn disabled(&self) -> bool {
        self.disabled
    }

    /// Config for a synthetic warhead with no section and `InfDeath=0`
    /// (Phobos' reserved radiation warhead).
    pub fn default_warhead(&self) -> &DamageTextData {
        &self.default_warhead
    }

    pub fn for_warhead(
        &self,
        audio_visual: Option<&IniSection>,
        warhead_section: &IniSection,
    ) -> DamageTextData {
        let inf_death = warhead_section.read_ares_int("InfDeath", 0);
        let mut data = self.base.clone();
        if let Some(section) = audio_visual {
            let title = format!("DamageText.{inf_death}.");
            kratos_read(|| data.read(section, &title));
        }
        kratos_read(|| data.read(warhead_section, "DamageText."));
        data
    }
}
