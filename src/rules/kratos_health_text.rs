//! Kratos `HealthText` rules (`Ext/TechnoType/HealthTextData.h`).
//!
//! Settings live in `[AudioVisual]` (global, optionally narrowed by one of
//! `Building`/`Infantry`/`Unit`/`Aircraft` and by `Green`/`Yellow`/`Red`) and
//! in each `[TechnoType]` section (that type's overrides). Every property takes
//! the unsuffixed global form first, then the colour form, then the
//! class/category form, finally the per-type section.

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::kratos_switch::kratos_read;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HealthTextClass {
    Building,
    Infantry,
    Unit,
    Aircraft,
}

impl HealthTextClass {
    pub const ALL: [Self; 4] = [Self::Building, Self::Infantry, Self::Unit, Self::Aircraft];

    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Building => "Building",
            Self::Infantry => "Infantry",
            Self::Unit => "Unit",
            Self::Aircraft => "Aircraft",
        }
    }

    pub fn from_object_category(category: crate::rules::object_type::ObjectCategory) -> Self {
        use crate::rules::object_type::ObjectCategory;
        match category {
            ObjectCategory::Building => Self::Building,
            ObjectCategory::Infantry => Self::Infantry,
            ObjectCategory::Vehicle => Self::Unit,
            ObjectCategory::Aircraft => Self::Aircraft,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HealthTextBand {
    Green,
    Yellow,
    Red,
}

impl HealthTextBand {
    pub const ALL: [Self; 3] = [Self::Green, Self::Yellow, Self::Red];

    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Green => "Green",
            Self::Yellow => "Yellow",
            Self::Red => "Red",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HealthTextStyle {
    Full,
    Short,
    Percent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HealthTextAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HealthTextState {
    pub hidden: bool,
    pub show_enemy: bool,
    pub show_hover: bool,
    pub offset: [i32; 2],
    pub align: HealthTextAlign,
    pub style: HealthTextStyle,
    pub hover_style: HealthTextStyle,
    pub color: [u8; 3],
    pub shadow_offset: [i32; 2],
    pub shadow_color: [u8; 3],
    pub use_shp: bool,
    /// Normalised lower-case SHP file name.
    pub shp: String,
    pub image_size: [i32; 2],
    pub zero_frame_index: i32,
}

impl HealthTextState {
    fn default_for(class: HealthTextClass, band: HealthTextBand) -> Self {
        let style = if class == HealthTextClass::Infantry {
            HealthTextStyle::Short
        } else {
            HealthTextStyle::Full
        };
        let color = match band {
            HealthTextBand::Green => [0, 252, 0],
            HealthTextBand::Yellow => [252, 212, 0],
            HealthTextBand::Red => [252, 0, 0],
        };
        let zero_frame_index = match band {
            HealthTextBand::Green => 0,
            HealthTextBand::Yellow => 15,
            HealthTextBand::Red => 30,
        };
        Self {
            hidden: false,
            show_enemy: false,
            show_hover: false,
            offset: [0, 0],
            align: HealthTextAlign::Left,
            style,
            hover_style: HealthTextStyle::Short,
            color,
            shadow_offset: [1, 1],
            shadow_color: [82, 85, 82],
            use_shp: false,
            shp: "pipsnum.shp".to_owned(),
            image_size: [5, 8],
            zero_frame_index,
        }
    }

    fn read(&mut self, section: &IniSection, title: &str) {
        self.hidden = section.read_ares_bool(&format!("{title}Hidden"), self.hidden);
        self.show_enemy = section.read_ares_bool(&format!("{title}ShowEnemy"), self.show_enemy);
        self.show_hover = section.read_ares_bool(&format!("{title}ShowHover"), self.show_hover);
        self.offset = section.read_kratos_int_pair(&format!("{title}PrintOffset"), self.offset);
        self.offset = section.read_kratos_int_pair(&format!("{title}Offset"), self.offset);
        if let Some(align) = section.read_name(&format!("{title}Align"), 0x80) {
            let first = align.as_bytes().first().copied().unwrap_or_default();
            self.align = match first.to_ascii_uppercase() {
                b'C' => HealthTextAlign::Center,
                b'R' => HealthTextAlign::Right,
                _ => HealthTextAlign::Left,
            };
        }
        if let Some(style) = section.read_name(&format!("{title}Style"), 0x80) {
            let first = style.as_bytes().first().copied().unwrap_or_default();
            match first.to_ascii_uppercase() {
                b'F' => self.style = HealthTextStyle::Full,
                b'S' => self.style = HealthTextStyle::Short,
                b'P' => self.style = HealthTextStyle::Percent,
                _ => {}
            }
        }
        if let Some(style) = section.read_name(&format!("{title}HoverStyle"), 0x80) {
            let first = style.as_bytes().first().copied().unwrap_or_default();
            match first.to_ascii_uppercase() {
                b'F' => self.hover_style = HealthTextStyle::Full,
                b'S' => self.hover_style = HealthTextStyle::Short,
                b'P' => self.hover_style = HealthTextStyle::Percent,
                _ => {}
            }
        }
        self.color = section.read_kratos_color(&format!("{title}Color"), self.color);
        self.shadow_offset =
            section.read_kratos_int_pair(&format!("{title}ShadowOffset"), self.shadow_offset);
        self.shadow_color =
            section.read_kratos_color(&format!("{title}ShadowColor"), self.shadow_color);
        self.use_shp = section.read_ares_bool(&format!("{title}UseSHP"), self.use_shp);
        if let Some(shp) = section.read_name(&format!("{title}SHP"), 2048) {
            self.shp = shp.to_ascii_lowercase();
        }
        self.image_size =
            section.read_kratos_int_pair(&format!("{title}ImageSize"), self.image_size);
        self.zero_frame_index =
            section.read_ares_int(&format!("{title}ZeroFrameIndex"), self.zero_frame_index);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HealthTextData {
    /// Global per-category/per-type kill switch (`HealthText.Hidden`).
    pub hidden: bool,
    /// Indexed by [`HealthTextBand`] order: Green, Yellow, Red.
    pub states: [HealthTextState; 3],
}

impl HealthTextData {
    pub fn default_for(class: HealthTextClass) -> Self {
        Self {
            hidden: false,
            states: std::array::from_fn(|index| {
                HealthTextState::default_for(class, HealthTextBand::ALL[index])
            }),
        }
    }

    pub fn state(&self, band: HealthTextBand) -> &HealthTextState {
        let index = match band {
            HealthTextBand::Green => 0,
            HealthTextBand::Yellow => 1,
            HealthTextBand::Red => 2,
        };
        &self.states[index]
    }

    /// Kratos `HealthTextData::Read`: the generic key set first (applying to
    /// all three colours), then each colour's own overrides.
    fn read(&mut self, section: &IniSection, title: &str) {
        self.hidden = section.read_ares_bool(&format!("{title}Hidden"), self.hidden);
        // `HealthTextData::Read` also honours Phobos' `HealthBar.Hide`; it is
        // read without the title prefix even from `[AudioVisual]`.
        self.hidden = section.read_ares_bool("HealthBar.Hide", self.hidden);
        for state in &mut self.states {
            state.read(section, title);
        }
        for (index, band) in HealthTextBand::ALL.into_iter().enumerate() {
            let colour_title = format!("{title}{}.", band.prefix());
            self.states[index].read(section, &colour_title);
        }
    }
}

/// Effective `[AudioVisual] HealthText.*` defaults for the four categories.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KratosHealthTextGlobals {
    classes: [HealthTextData; 4],
}

impl Default for KratosHealthTextGlobals {
    fn default() -> Self {
        Self {
            classes: std::array::from_fn(|index| {
                HealthTextData::default_for(HealthTextClass::ALL[index])
            }),
        }
    }
}

impl KratosHealthTextGlobals {
    pub fn from_ini(ini: &IniFile) -> Self {
        let mut globals = Self::default();
        let Some(section) = ini.section("AudioVisual") else {
            return globals;
        };
        kratos_read(|| {
            for (index, class) in HealthTextClass::ALL.into_iter().enumerate() {
                let title = format!("HealthText.{}.", class.prefix());
                // Kratos reads the generic keys first, then the class keys.
                globals.classes[index].read(section, "HealthText.");
                globals.classes[index].read(section, &title);
            }
        });
        globals
    }

    pub fn for_class(&self, class: HealthTextClass) -> &HealthTextData {
        &self.classes[class as usize]
    }

    pub fn read_type(
        &self,
        section: &IniSection,
        category: crate::rules::object_type::ObjectCategory,
    ) -> HealthTextData {
        let class = HealthTextClass::from_object_category(category);
        let mut data = self.for_class(class).clone();
        kratos_read(|| data.read(section, "HealthText."));
        data
    }
}
