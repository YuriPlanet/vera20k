//! Phobos `TiberiumEater`: a foot unit periodically consumes tib on cells at
//! its facing-relative `TiberiumEater.Cell*` offsets and converts their value
//! into credits.
//!
//! Native owner: `TechnoTypeExt::LoadFromINI` creates or destroys the optional
//! `TiberiumEaterTypeClass` from `TiberiumEater.TransDelay`
//! (`Ext/TechnoType/Body.cpp:1379-1392`); the fields are read by
//! `TiberiumEaterTypeClass::LoadFromINI` (`New/Type/Affiliated/TiberiumEaterTypeClass.cpp:3-47`).
//! `FootExt::UpdateTiberiumEater` (`Ext/Foot/Body.cpp:16-124`) runs from the
//! `FootClass_AI` tail (`Ext/Techno/Hooks.cpp:42-47`) after `UpdateWarpInDelay`
//! and before the auto-convert actions. Runtime behavior lives in
//! [`crate::sim::phobos_tiberium_eater`].

use crate::rules::ini_parser::{IniSection, is_native_none_type_name};
use crate::rules::phobos_shields::{AffectedHouse, read_affected_house};
use crate::rules::phobos_switch::phobos_read;
use std::hash::{Hash, Hasher};

/// `TiberiumEaterTypeClass`'s per-type fields with the constructor defaults
/// from `New/Type/Affiliated/TiberiumEaterTypeClass.h:9-16`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PhobosTiberiumEaterType {
    /// `TransDelay`: a non-negative value creates the type and spaces eats.
    pub trans_delay: i32,
    pub cash_multiplier: f32,
    pub amount_per_cell: i32,
    /// `Cells`: lepton offsets from the eater's FLH origin, each `[x, y]`.
    /// Constructor starts with one `(0, 0)` cell.
    pub cells: Vec<[i32; 2]>,
    pub display: bool,
    pub display_to_house: AffectedHouse,
    pub display_offset: [i32; 2],
    pub anims: Vec<String>,
    /// `Anims_Tiberiums[0..4]`: `None` means the `ValueableVector` is unset
    /// and falls back to `anims`; `Some` (even empty) replaces it.
    pub anims_tiberiums: [Option<Vec<String>>; 4],
    pub anim_move: bool,
    pub under_emp: bool,
}

impl Default for PhobosTiberiumEaterType {
    fn default() -> Self {
        Self {
            trans_delay: -1,
            cash_multiplier: 1.0,
            amount_per_cell: 0,
            cells: vec![[0, 0]],
            display: true,
            display_to_house: AffectedHouse::ALL,
            display_offset: [0, 0],
            anims: Vec::new(),
            anims_tiberiums: std::array::from_fn(|_| None),
            anim_move: true,
            under_emp: false,
        }
    }
}

impl Hash for PhobosTiberiumEaterType {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.trans_delay.hash(state);
        // `f32` has no `Hash`; normalize both zeros to one bit pattern so
        // `PartialEq`-equal values keep equal hashes. NaN is never equal to
        // itself, so its bit pattern only affects the same stored value.
        let cash_bits = if self.cash_multiplier == 0.0 {
            0
        } else {
            self.cash_multiplier.to_bits()
        };
        cash_bits.hash(state);
        self.amount_per_cell.hash(state);
        self.cells.hash(state);
        self.display.hash(state);
        self.display_to_house.hash(state);
        self.display_offset.hash(state);
        self.anims.hash(state);
        self.anims_tiberiums.hash(state);
        self.anim_move.hash(state);
        self.under_emp.hash(state);
    }
}

impl PhobosTiberiumEaterType {
    /// `TiberiumEaterTypeClass::LoadFromINI`: every key keeps its current
    /// value on an absent or invalid read (`Valueable` readers).
    pub fn load_from_section(&mut self, section: &IniSection) {
        self.trans_delay = section.read_phobos_int("TiberiumEater.TransDelay", self.trans_delay);
        self.cash_multiplier =
            section.read_float("TiberiumEater.CashMultiplier", self.cash_multiplier);
        self.amount_per_cell =
            section.read_phobos_int("TiberiumEater.AmountPerCell", self.amount_per_cell);

        // `Cells` is a Vector indexed until the first missing `Cell%d` key.
        // Each `Cell%d` is read into a fresh `Nullable<Vector2D<int>>`; a
        // present value replaces the existing slot (or appends past the end),
        // while an unset read (failed, blank, `<default>` or `none`) skips an
        // existing slot unchanged and ends the scan once past the vector.
        let mut index = 0usize;
        loop {
            let key = format!("TiberiumEater.Cell{index}");
            let cell = section.read_phobos_nullable_int_pair(&key, None);
            if cell.is_none() && index >= self.cells.len() {
                break;
            }
            if let Some([x, y]) = cell {
                let lepton_cell = [x.wrapping_mul(256), y.wrapping_mul(256)];
                if index < self.cells.len() {
                    self.cells[index] = lepton_cell;
                } else {
                    self.cells.push(lepton_cell);
                }
            }
            index += 1;
        }

        self.display = section.read_phobos_bool("TiberiumEater.Display", self.display);
        self.display_to_house = read_affected_house(
            section,
            "TiberiumEater.Display.Houses",
            self.display_to_house,
        );
        self.display_offset =
            section.read_phobos_int_pair("TiberiumEater.Display.Offset", self.display_offset);

        // `ValueableVector<AnimTypeClass*>`: a present read replaces the list
        // with the names `AnimTypeClass::Find` accepts; blank tokens are
        // skipped by the pointer parser. Unresolved names are kept here and
        // filtered against `[AnimTypes]` at the same point as the native
        // pointer read's later consumers (`resolved_anim_names`).
        if let Some(tokens) = section.read_list("TiberiumEater.Anims", 0x800) {
            self.anims = anim_tokens(tokens);
        }

        // `NullableVector<AnimTypeClass*>`: an absent or blank read keeps the
        // current entry; `<default>` clears `HasValue`; any other text stores
        // a new list (possibly empty) that replaces `Anims` in the runtime.
        for (index, slot) in self.anims_tiberiums.iter_mut().enumerate() {
            let key = format!("TiberiumEater.Anims.Tiberium{index}");
            let Some(value) = section.read_list(&key, 0x800) else {
                continue;
            };
            if value.len() == 1 && value[0].eq_ignore_ascii_case("<default>") {
                *slot = None;
            } else {
                *slot = Some(anim_tokens(value));
            }
        }

        self.anim_move = section.read_phobos_bool("TiberiumEater.AnimMove", self.anim_move);
        self.under_emp = section.read_phobos_bool("TiberiumEater.UnderEMP", self.under_emp);
    }
}

fn anim_tokens(tokens: Vec<&str>) -> Vec<String> {
    tokens
        .into_iter()
        .filter(|token| !is_native_none_type_name(token))
        .map(str::to_owned)
        .collect()
}

/// The retained `TechnoTypeExt::TiberiumEaterType` across Rules passes. The
/// optional object exists only once a reached pass supplies a non-negative
/// `TiberiumEater.TransDelay`; an explicitly negative value on a later pass
/// destroys it, while `<default>`, blank and failed reads retain it.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PhobosTiberiumEaterState {
    current: Option<PhobosTiberiumEaterType>,
}

impl PhobosTiberiumEaterState {
    pub fn current(&self) -> Option<&PhobosTiberiumEaterType> {
        self.current.as_ref()
    }

    /// `TechnoTypeExt::LoadFromINI`'s `TiberiumEaterType` block for one raw
    /// reached Rules pass (`Ext/TechnoType/Body.cpp:1379-1392`). The nullable
    /// `TransDelay` distinguishes absent/sentinel reads (`None`) from an
    /// explicit value (`Some`): only an explicit non-negative value creates
    /// the object, and only an explicit negative value destroys it.
    pub fn apply_pass(&mut self, section: &IniSection) {
        phobos_read(|| {
            let trans_delay = section.read_phobos_nullable_int("TiberiumEater.TransDelay", None);
            if trans_delay.is_some_and(|delay| delay >= 0) && self.current.is_none() {
                self.current = Some(PhobosTiberiumEaterType::default());
            }
            if trans_delay.is_some_and(|delay| delay < 0) {
                self.current = None;
            } else if let Some(current) = self.current.as_mut() {
                current.load_from_section(section);
            }
        });
    }
}
