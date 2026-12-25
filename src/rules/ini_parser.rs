//! Physical INI representation for Westwood data: the `INIClass` analog.
//! Values are read through the `read_*` readers in `rules::ini_value`.
//!
//! Only the store and its readers see raw value text: `ini_value` is a child
//! module, and a private item is visible to its module's descendants alone.
//! Everyone else reads through a reader or tests presence with
//! [`IniSection::is_present`]. Two walks hand out stored text:
//! [`IniSection::raw_entries`], to copy or show entries, and
//! [`IniSection::registry_ids`], for registries `native_processing` rewrote;
//! `architecture_guards` pins their production callers. Tests inspect storage
//! through the test-only `get_for_test`.
//!
//! Active `gamemd.exe` treats raw section and key names as case-sensitive.
//! A fresh load retains duplicate nonempty section bodies, and later copies
//! of a key for `SaveToPipe`. Fresh entry reads use the native CRC index;
//! compatibility projections keep their explicit exact-key overlay policy.
//! Empty keys, values, and physical section bodies are not inserted.
//! Native registry allocation and ordered RulesClass passes live in
//! `rules::native_processing`; typed gameplay projection lives in `ruleset`.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::panic, clippy::unreachable)
)]

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

use crate::rules::error::RulesError;

#[path = "ini_value.rs"]
pub mod ini_value;

/// Opt-in file directives, expanded at source selection, never by raw parsing
/// or deserialization. No directive means the physical INI is left unchanged.
#[path = "ini_directives.rs"]
pub mod directives;

/// Ares's `+` keys, `[Child]:[Base]` sections and later-wins keys, which an
/// Ares launch adds to every INI text load.
#[path = "ini_ares_syntax.rs"]
mod ares_syntax;

use std::borrow::Cow;

use self::ini_value::strtrim_ascii;

const READ_LINE_PAYLOAD: usize = 511;

/// Result of `ReadCCFile(..., checkDigest = true)`'s Digest check, which only
/// the LANGRULE reads make. Physical file absence is represented by the source
/// selector's `None`; this status also records the selected source's physical
/// byte length.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DigestVerification {
    Empty,
    Missing,
    Valid,
    Invalid,
    /// ReadUUBlock can return fewer than 20 bytes for malformed input. The
    /// native comparison still reads all 20 bytes, including unwritten stack
    /// tail bytes, so that path has no stable result to claim here.
    Indeterminate,
}

/// One physical section occurrence in an INI file.
#[derive(Debug, Clone, serde::Serialize)]
pub struct IniSection {
    /// Exact section spelling from the file.
    pub name: String,
    /// Exact keys and their values. Initial duplicate keys are first-wins.
    entries: HashMap<String, String>,
    /// Exact keys in their first insertion order.
    key_order: Vec<String>,
    /// Values presented by successive `RulesClass::Process` passes.
    ///
    /// Raw INIs leave this empty. The compatibility projection retains it so
    /// typed readers can use the current live field as the next pass default.
    projected_values: HashMap<String, Vec<String>>,
    /// Later copies of a key in a fresh load, which native keeps in its
    /// entry list (`LoadFromStraw` `0x00525A60`) and `SaveToPipe` writes:
    /// `(physical index, key, value)`. Fresh CRC lookups may select them.
    /// Saved compatibility projections do not retain this raw-file history.
    #[serde(skip)]
    duplicate_entries: Vec<(usize, String, String)>,
    /// Built once after a fresh physical load. None denotes a compatibility
    /// projection, including saved typed-reader bodies; it is not PutString's
    /// mutable index/cache. The physical payload remains in the fields above.
    #[serde(skip)]
    fresh_index: Option<Vec<(i32, PhysicalEntry)>>,
}

#[derive(Debug, Clone, Copy)]
enum PhysicalEntry {
    First(usize),
    Duplicate(usize),
}

// Source-store equality compares the physical payload. Compatibility reader
// persistence does not retain raw-file index/cache history.
impl PartialEq for IniSection {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.entries == other.entries
            && self.key_order == other.key_order
            && self.projected_values == other.projected_values
            && self.duplicate_entries == other.duplicate_entries
    }
}
impl Eq for IniSection {}

// A standalone retained Type reader body uses this same admission as a whole
// IniFile. Accept neither duplicate order entries nor orphaned reader history.
impl<'de> serde::Deserialize<'de> for IniSection {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct SavedSection {
            name: String,
            entries: HashMap<String, String>,
            key_order: Vec<String>,
            projected_values: HashMap<String, Vec<String>>,
        }
        let saved = <SavedSection as serde::Deserialize>::deserialize(deserializer)?;
        let ordered: std::collections::HashSet<_> = saved.key_order.iter().collect();
        if ordered.len() != saved.key_order.len()
            || ordered.len() != saved.entries.len()
            || ordered.iter().any(|key| !saved.entries.contains_key(*key))
            || saved
                .projected_values
                .keys()
                .any(|key| !saved.entries.contains_key(key))
        {
            return Err(serde::de::Error::custom("invalid saved INI key order"));
        }
        Ok(Self {
            name: saved.name,
            entries: saved.entries,
            key_order: saved.key_order,
            projected_values: saved.projected_values,
            duplicate_entries: Vec::new(),
            fresh_index: None,
        })
    }
}

impl IniSection {
    pub fn new(name: String) -> Self {
        Self {
            name,
            entries: HashMap::new(),
            key_order: Vec::new(),
            projected_values: HashMap::new(),
            duplicate_entries: Vec::new(),
            fresh_index: None,
        }
    }

    pub(super) fn overlay_rules_pass(&mut self, patch: &IniSection) {
        for key in patch.keys() {
            if let Some(value) = patch.get(key) {
                self.set_projected(key, value);
            }
        }
    }

    fn set_projected(&mut self, key: &str, value: &str) {
        self.fresh_index = None;
        if !self.entries.contains_key(key) {
            self.key_order.push(key.to_string());
        }
        self.entries.insert(key.to_string(), value.to_string());
        self.projected_values
            .entry(key.to_string())
            .or_default()
            .push(value.to_string());
    }

    /// Insert during a fresh file load, before building its lookup index.
    fn insert_initial(&mut self, key: &str, value: &str) {
        if self.entries.contains_key(key) {
            let index = self.key_order.len() + self.duplicate_entries.len();
            self.duplicate_entries
                .push((index, key.to_string(), value.to_string()));
            return;
        }
        self.key_order.push(key.to_string());
        self.entries.insert(key.to_string(), value.to_string());
    }

    /// Apply a later load/rules pass. Existing exact keys are replaced and new
    /// keys retain layer source order.
    pub fn set(&mut self, key: &str, value: &str) {
        self.fresh_index = None;
        if !self.entries.contains_key(key) {
            self.key_order.push(key.to_string());
        }
        self.entries.insert(key.to_string(), value.to_string());
        self.projected_values.remove(key);
    }

    /// [`Self::set`] each of a later layer's entries in its source order.
    pub fn overlay(&mut self, patch: &IniSection) {
        for key in patch.keys() {
            if let Some(value) = patch.entries.get(key) {
                self.set(key, value);
            }
        }
    }

    /// Edit the value the physical source actually selects, keeping unrelated
    /// duplicate-key choices intact instead of changing to dictionary lookup.
    fn overlay_source(&mut self, patch: &IniSection) {
        for key in patch.keys() {
            let Some(value) = patch.get(key) else {
                continue;
            };
            let Some(index) = self.fresh_index.as_mut() else {
                self.set(key, value);
                continue;
            };
            let crc = ini_name_crc(key);
            match find_crc_index_value(index, crc).copied() {
                Some(PhysicalEntry::First(at)) => {
                    *self
                        .entries
                        .get_mut(&self.key_order[at])
                        .expect("every key_order key has its entry") = value.to_owned();
                }
                Some(PhysicalEntry::Duplicate(at)) => {
                    self.duplicate_entries[at].2 = value.to_owned();
                }
                None => {
                    insert_source_index(index, crc, PhysicalEntry::First(self.key_order.len()));
                    self.insert_initial(key, value);
                }
            }
        }
    }

    fn physical_slots(&self) -> impl Iterator<Item = PhysicalEntry> {
        let mut first = 0..self.key_order.len();
        let mut duplicates = self.duplicate_entries.iter().enumerate().peekable();
        (0..self.key_order.len() + self.duplicate_entries.len()).filter_map(move |index| {
            if duplicates.peek().is_some_and(|(_, (at, ..))| *at == index) {
                duplicates
                    .next()
                    .map(|(at, _)| PhysicalEntry::Duplicate(at))
            } else {
                first.next().map(PhysicalEntry::First)
            }
        })
    }

    fn physical_entry(&self, slot: PhysicalEntry) -> (&str, &str) {
        match slot {
            PhysicalEntry::First(at) => {
                let key = self.key_order[at].as_str();
                (key, self.entries[key].as_str())
            }
            PhysicalEntry::Duplicate(at) => {
                let (_, key, value) = &self.duplicate_entries[at];
                (key, value)
            }
        }
    }

    /// Every loaded entry in file order, without resolving lookup winners.
    fn physical_entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.physical_slots().map(|slot| self.physical_entry(slot))
    }

    /// [`Self::physical_entries`] but those keyed `dropped`; None when the
    /// section held entries and every one was dropped, so it is left out.
    fn kept_entries(&self, dropped: &[&str]) -> Option<Vec<(&str, &str)>> {
        let mut any = false;
        let kept: Vec<_> = self
            .physical_entries()
            .inspect(|_| any = true)
            .filter(|(key, _)| !dropped.contains(key))
            .collect();
        (!kept.is_empty() || !any).then_some(kept)
    }

    /// GetEntryCount/GetEntryName's physical walk, including duplicate keys
    /// (LoadFromStraw525A60/526177). Value readers still query by name.
    pub fn physical_keys(&self) -> impl Iterator<Item = &str> {
        self.physical_entries().map(|(key, _)| key)
    }

    fn build_fresh_index(&mut self) {
        let mut index: Vec<_> = self
            .physical_slots()
            .map(|slot| (ini_name_crc(self.physical_entry(slot).0), slot))
            .collect();
        // FindEntryByNames526B10 sorts the physical pair array using signed
        // CRC only (CompareINIEntryNameHashes52B6A0), with no identity tie-break.
        crate::util::retail_pointer_sort::sort_by(&mut index, |a, b| a.0.cmp(&b.0));
        self.fresh_index = Some(index);
    }

    /// The section every reader sees when the named section is absent: no
    /// entries, so each `read_*` returns its default, as a native reader does
    /// for a missing section.
    pub fn empty() -> &'static IniSection {
        static EMPTY: LazyLock<IniSection> = LazyLock::new(|| IniSection::new(String::new()));
        &EMPTY
    }

    /// The raw stored text of an exact-case key, private to the store and its
    /// readers.
    fn get(&self, key: &str) -> Option<&str> {
        if let Some(index) = &self.fresh_index {
            // FindINIEntryIndexPair52B6D0 returns the first equal midpoint it
            // visits. Fresh loads have no intervening mutable cache history.
            return find_crc_index_value(index, ini_name_crc(key))
                .map(|slot| self.physical_entry(*slot).1);
        }
        self.entries.get(key).map(String::as_str)
    }

    /// A reader's lookup: the stored text of an exact-case key, noted for the
    /// per-game Ares switch (`rules::ares_switch`). The store's own merges
    /// and walks use [`Self::get`] and are not reads.
    fn value(&self, key: &str) -> Option<&str> {
        #[cfg(any(test, feature = "test-support"))]
        crate::rules::ares_switch::note_asked(&self.name, key);
        let value = self.get(key);
        if value.is_some() {
            crate::rules::ares_switch::note_found(&self.name, key);
        }
        value
    }

    /// Raw text for a reader whose native default depends on a later asset
    /// binding step. The caller must pass the returned value through the
    /// matching `ini_value` reader rather than interpreting it directly.
    pub fn raw_value(&self, key: &str) -> Option<&str> {
        self.value(key)
    }

    /// The stored text of `key` without noting the read, for a scanner that
    /// chooses which reader owns the key before that reader runs. The caller
    /// must not use this in place of a reader's own [`Self::value`] lookup.
    pub(crate) fn peek_value(&self, key: &str) -> Option<&str> {
        self.get(key)
    }

    /// Test builds only: the raw stored text, for tests that inspect storage.
    #[cfg(any(test, feature = "test-support"))]
    pub fn get_for_test(&self, key: &str) -> Option<&str> {
        self.get(key)
    }

    /// Whether the section's reader can find the key, whatever its value.
    pub fn is_present(&self, key: &str) -> bool {
        self.value(key).is_some()
    }

    /// The values successive Rules passes gave `key`, for a reader (noted as
    /// [`Self::value`] notes them).
    fn projected_values(&self, key: &str) -> Option<&[String]> {
        #[cfg(any(test, feature = "test-support"))]
        crate::rules::ares_switch::note_asked(&self.name, key);
        let values = self.projected_values.get(key).map(Vec::as_slice);
        if values.is_some() {
            crate::rules::ares_switch::note_found(&self.name, key);
        }
        values
    }

    /// The type IDs of a registry section `native_processing` rewrote with
    /// native stored IDs, such as `[OverlayTypes]` or `[Animations]`, in
    /// source order. A raw INI registry walk reads each entry through
    /// [`Self::read_name`] with its native capacity instead.
    /// `architecture_guards` pins the production callers.
    pub fn registry_ids(&self) -> Vec<&str> {
        self.key_order
            .iter()
            .filter_map(|key| self.entries.get(key).map(String::as_str))
            .collect()
    }

    /// Every entry's key and stored text in source order, for copying entries
    /// between stores and for diagnostic display. Never interpret the text:
    /// read values through the `ini_value` readers. `architecture_guards`
    /// pins the production callers.
    pub fn raw_entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.key_order
            .iter()
            .filter_map(|key| Some((key.as_str(), self.entries.get(key)?.as_str())))
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.key_order.iter().map(String::as_str)
    }
}

/// Physical section occurrences and their native fresh-load CRC lookup order.
#[derive(Debug, Clone, serde::Serialize)]
pub struct IniFile {
    sections: Vec<IniSection>,
    /// Exact first occurrences used by explicit compatibility projections.
    #[serde(skip)]
    first_section: HashMap<String, usize>,
    /// FindPair52B620 sorts signed hashes through52B720/CRT7C8B48. Removing
    /// a section preserves this permutation instead of sorting survivors.
    /// None denotes a compatibility projection, including saved reader views.
    #[serde(skip)]
    fresh_section_index: Option<Vec<(i32, usize)>>,
    /// The next Ares `+` key number. Only loads read it, so a saved INI,
    /// which nothing loads into again, does not keep it.
    #[serde(skip)]
    next_iterator_key: i32,
    /// The text loaded into this INI and the Ares `[Child]:[Base]` copies
    /// charged against it. Only loads read it, like the `+` counter.
    #[serde(skip)]
    ares_copies: ares_syntax::CopyBudget,
}

impl<'de> serde::Deserialize<'de> for IniFile {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct SavedIni {
            sections: Vec<IniSection>,
        }
        let saved = <SavedIni as serde::Deserialize>::deserialize(deserializer)?;
        let mut first_section = HashMap::new();
        for (index, section) in saved.sections.iter().enumerate() {
            first_section.entry(section.name.clone()).or_insert(index);
        }
        Ok(Self {
            sections: saved.sections,
            first_section,
            fresh_section_index: None,
            next_iterator_key: 0,
            ares_copies: ares_syntax::CopyBudget::default(),
        })
    }
}

impl IniFile {
    pub fn empty() -> Self {
        Self {
            sections: Vec::new(),
            first_section: HashMap::new(),
            fresh_section_index: None,
            next_iterator_key: 0,
            ares_copies: ares_syntax::CopyBudget::default(),
        }
    }

    /// Construct stored sections without parsing text. Native synthetic INIs
    /// write names and values directly; punctuation in them is not syntax.
    /// A repeated section replaces its first stored occurrence.
    pub fn from_sections(sections: impl IntoIterator<Item = IniSection>) -> Self {
        let mut ini = Self::empty();
        for section in sections {
            ini.replace_first_section(section);
        }
        ini
    }

    /// Recorded cache controls may include empty entries the text reader drops.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_sections_for_test(sections: impl IntoIterator<Item = IniSection>) -> Self {
        Self::from_sections(sections)
    }

    /// Parse arbitrary bytes by zero-extending each byte to a Unicode scalar.
    /// This mirrors gamemd's ordinary byte-to-wide helper; INI data is not
    /// interpreted as UTF-8, CP1252, or the Windows active code page.
    ///
    /// `ReadINITextLine` (`0x0065D5C0`) flags the end of the file when it
    /// reaches it without an LF, and `LoadFromStraw` discards the line read
    /// on that call: a last line without a line feed is not loaded.
    /// Executed controls: tools/storage_oracle/ini_crc (`unterminated_last_*`).
    /// Loading into an INI that already holds sections (the `0x00525BFA` arm)
    /// puts that last entry before testing the flag. A game read the Ares way
    /// loads its included files that way (`IniFile::merge_load`). RESIDUAL: loose
    /// `*.PKT` map catalogs merge that way too (`0x00699B58`); VERA reads them
    /// as fresh files.
    pub fn from_bytes(data: &[u8]) -> Result<Self, RulesError> {
        let complete = data
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(&[][..], |end| &data[..=end]);
        let text = crate::util::native_string::widen_bytes(complete);
        Ok(Self::from_str(&text))
    }

    /// `LoadFromStraw` (`0x00525A60`) into an empty INI. An Ares launch
    /// hooks this reader for every INI it loads, so a thread that reads the
    /// Ares way (`ares_switch::ares_way`: a game that ships `ares.mix`) adds
    /// Ares's syntax here.
    #[expect(
        clippy::should_implement_trait,
        reason = "infallible constructor; FromStr would force a Result on every caller"
    )]
    pub fn from_str(text: &str) -> Self {
        if crate::rules::ares_switch::ares_way() {
            ares_syntax::load_fresh(text)
        } else {
            Self::load_fresh(text)
        }
    }

    fn load_fresh(text: &str) -> Self {
        let mut ini = Self::empty();
        let mut current_section = None;
        for line in read_lines(text) {
            match lex_line(&line) {
                Some(NativeLine::Header { name, .. }) => {
                    let index = ini.sections.len();
                    ini.sections.push(IniSection::new(name.to_string()));
                    ini.first_section.entry(name.to_string()).or_insert(index);
                    current_section = Some(index);
                }
                Some(NativeLine::Entry { key, value }) => {
                    if let Some(index) = current_section {
                        ini.sections[index].insert_initial(key, value);
                    }
                }
                None => {}
            }
        }

        // Retail provenance: INI lexical loading — `INIClass__LoadFromStraw` @ `0x00525A60`.
        // Active read mode destroys a candidate section unless at least one
        // accepted nonempty entry was linked into it.
        ini.discard_entryless_sections();
        for section in &mut ini.sections {
            section.build_fresh_index();
        }
        let mut index: Vec<_> = ini
            .sections
            .iter()
            .enumerate()
            .map(|(ordinal, section)| (ini_name_crc(&section.name), ordinal))
            .collect();
        crate::util::retail_pointer_sort::sort_by(&mut index, |a, b| a.0.cmp(&b.0));
        ini.fresh_section_index = Some(index);
        ini
    }

    /// `ReadCCFile` of an Ares `[#include]` or Phobos `$Include` file into
    /// the INI that lists it: `LoadFromStraw`'s merge arm, with an Ares
    /// launch's parser hooks. Returns the file's own entries of section `list`.
    fn merge_load(&mut self, data: &[u8], list: &str) -> IniSection {
        ares_syntax::load_into(self, data, list)
    }

    fn discard_entryless_sections(&mut self) {
        self.fresh_section_index = None;
        self.sections.retain(|section| section.entry_count() != 0);
        self.rebuild_first_sections();
    }

    fn rebuild_first_sections(&mut self) {
        self.first_section.clear();
        for (index, section) in self.sections.iter().enumerate() {
            self.first_section
                .entry(section.name.clone())
                .or_insert(index);
        }
    }

    fn section_position(&self, name: &str) -> Option<usize> {
        if let Some(index) = &self.fresh_section_index {
            find_crc_index_value(index, ini_name_crc(name)).copied()
        } else {
            self.first_section.get(name).copied()
        }
    }

    /// Native fresh-file lookup, or the explicit compatibility projection.
    pub fn section(&self, name: &str) -> Option<&IniSection> {
        self.section_position(name)
            .and_then(|index| self.sections.get(index))
    }

    /// [`Self::section`] for reading: an absent section is
    /// [`IniSection::empty`], so every reader returns its default.
    pub fn section_or_empty(&self, name: &str) -> &IniSection {
        self.section(name).unwrap_or(IniSection::empty())
    }

    pub fn section_names(&self) -> Vec<&str> {
        self.sections
            .iter()
            .map(|section| section.name.as_str())
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    /// Remove a reserved configuration section before composing gameplay data.
    #[cfg(any(test, feature = "test-support"))]
    pub fn remove_section(&mut self, name: &str) {
        while let Some(position) = self
            .sections
            .iter()
            .position(|section| section.name == name)
        {
            self.remove_section_at(position);
        }
    }

    /// ReadCCFile4741F0: a positive ReadUUBlock526FB0("Digest",20) removes
    /// the selected section before scenario initialization, even on mismatch.
    /// Base64Pipe42DDB0/42DF40 emits at least one byte for every nonempty raw
    /// group (Decode42FE50,42FF14); only that predicate is needed here. Short
    /// or invalid text must not be rejected through the strict map decoder.
    pub fn remove_digest_for_checked_load(&mut self) {
        let Some(position) = self.section_position("Digest") else {
            return;
        };
        if self.sections[position].read_packed_text().is_empty() {
            return;
        }
        // Clear5257C0 -> RemoveKey52B2B0 compacts the sorted pair array and
        // clears its cached pair, without resetting the sorted flag. Retain
        // the other physical sections and their lookup order unchanged.
        self.remove_section_at(position);
    }

    /// Verify the selected `[Digest]` section as `ReadCCFile4741F0` does for
    /// LANGRULE (`0x004741F0`). It consumes the same packed physical values as
    /// `ReadUUBlock526FB0`, then compares the first 20 decoded bytes with
    /// `SaveToPipe526470`'s SHA-1 after excluding the selected Digest section.
    /// `ReadCCFile` bypasses Digest for a zero-byte physical file. The section
    /// removal that follows a positive read is `remove_digest_for_checked_load`.
    pub(crate) fn verify_digest(&self, payload_len: usize) -> DigestVerification {
        if payload_len == 0 {
            return DigestVerification::Empty;
        }
        let Some(position) = self.section_position("Digest") else {
            return DigestVerification::Missing;
        };
        let packed = self.sections[position].read_packed_text();
        if packed.is_empty() {
            return DigestVerification::Missing;
        }

        let decoded = crate::util::base64::base64_decode(&packed);
        let expected = crate::util::sha1::sha1_bytes(&self.save_to_pipe(Some("Digest")));
        match decoded {
            Ok(decoded) if decoded.len() >= expected.len() => {
                if decoded[..expected.len()] == expected[..] {
                    DigestVerification::Valid
                } else {
                    DigestVerification::Invalid
                }
            }
            // Short or malformed text may have written some bytes before the
            // native 20-byte compare reads its uninitialized stack tail. Do
            // not claim the map decoder's strict error as native rejection.
            Ok(_) | Err(_) => DigestVerification::Indeterminate,
        }
    }

    fn remove_section_at(&mut self, position: usize) {
        self.sections.remove(position);
        self.rebuild_first_sections();
        if let Some(index) = &mut self.fresh_section_index {
            index.retain_mut(|(_, ordinal)| {
                if *ordinal == position {
                    return false;
                }
                if *ordinal > position {
                    *ordinal -= 1;
                }
                true
            });
        }
    }

    #[cfg(test)]
    pub fn section_count(&self) -> usize {
        self.sections.len()
    }

    /// Clone a fixture with an exact key omitted from every matching section
    /// occurrence, including its retained typed-reader history.
    #[cfg(any(test, feature = "test-support"))]
    pub fn without_entry_for_test(&self, section: &str, key: &str) -> Self {
        let mut ini = self.clone();
        for body in &mut ini.sections {
            if body.name == section {
                body.fresh_index = None;
                body.entries.remove(key);
                body.key_order.retain(|stored| stored.as_str() != key);
                body.projected_values.remove(key);
            }
        }
        ini.discard_entryless_sections();
        ini
    }

    /// Compatibility overlay: later exact keys replace earlier ones. Without
    /// Ares this is also the include extension's policy, not native
    /// PutString528660 parity; a game read the Ares way loads includes through
    /// `IniFile::merge_load`.
    /// Residual: overlapping loose PKT files (699B58) can retain a cached
    /// duplicate pair across insertion, then change selection on a later sort.
    /// That separate map-catalog merge needs native index/capacity/cache history
    /// rather than this dictionary overlay. It has no own RNG/timer/detach.
    pub fn merge(&mut self, patch: &IniFile) {
        self.fresh_section_index = None;
        for (patch_index, patch_section) in patch.sections.iter().enumerate() {
            if patch.first_section.get(&patch_section.name) != Some(&patch_index) {
                continue;
            }
            self.overlay_section(patch_section);
        }
    }

    /// VERA source edits preserve native lookup winners. Later passes set
    /// `add_sections` false so an absent section still skips its native reader.
    pub fn merge_source_sections(&mut self, patch: &IniFile, add_sections: bool) {
        for (patch_index, section) in patch.sections.iter().enumerate() {
            if patch.first_section.get(&section.name) != Some(&patch_index) {
                continue;
            }
            let selected = patch
                .section(&section.name)
                .expect("the name is one of patch's own sections");
            if let Some(index) = self.section_position(&section.name) {
                self.sections[index].overlay_source(selected);
            } else if add_sections {
                let at = self.sections.len();
                self.sections.push(selected.clone());
                self.first_section.insert(selected.name.clone(), at);
                if let Some(index) = self.fresh_section_index.as_mut() {
                    insert_source_index(index, ini_name_crc(&selected.name), at);
                }
            }
        }
    }

    /// Build the typed-reader compatibility view for one ordered rules pass.
    ///
    /// Retail provenance: sequential typed defaults — `RulesClass__Process` @ `0x00668BF0`.
    pub(super) fn merge_rules_projection(&mut self, patch: &IniFile) {
        self.fresh_section_index = None;
        for (patch_index, physical) in patch.sections.iter().enumerate() {
            if patch.first_section.get(&physical.name) != Some(&patch_index) {
                continue;
            }
            // The typed pass must consume the same section as its native
            // readers, even when the CRC index selects a later occurrence.
            let patch_section = patch
                .section(&physical.name)
                .expect("the name is one of patch's own sections");
            if let Some(index) = self.first_section.get(&physical.name).copied() {
                self.sections[index].overlay_rules_pass(patch_section);
            } else {
                let mut section = IniSection::new(physical.name.clone());
                section.overlay_rules_pass(patch_section);
                let index = self.sections.len();
                self.first_section.insert(section.name.clone(), index);
                self.sections.push(section);
            }
        }
    }

    fn overlay_section(&mut self, patch_section: &IniSection) -> usize {
        if let Some(index) = self.first_section.get(&patch_section.name).copied() {
            self.sections[index].overlay(patch_section);
        } else {
            let index = self.sections.len();
            let mut copied = patch_section.clone();
            copied.fresh_index = None;
            self.sections.push(copied);
            self.first_section.insert(patch_section.name.clone(), index);
        }
        patch_section.entry_count()
    }

    /// Obtain the first compatibility section, creating it at the current tail.
    /// Native processing owns which values enter it; INI owns storage/order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn projection_section_mut(&mut self, name: &str) -> &mut IniSection {
        self.fresh_section_index = None;
        let index = if let Some(&index) = self.first_section.get(name) {
            index
        } else {
            let index = self.sections.len();
            self.sections.push(IniSection::new(name.to_string()));
            self.first_section.insert(name.to_string(), index);
            index
        };
        &mut self.sections[index]
    }

    pub fn replace_first_section(&mut self, section: IniSection) {
        self.fresh_section_index = None;
        if let Some(index) = self.first_section.get(&section.name).copied() {
            self.sections[index] = section;
        } else {
            let index = self.sections.len();
            self.first_section.insert(section.name.clone(), index);
            self.sections.push(section);
        }
    }

    /// Deterministic hash over native section occurrence and entry order,
    /// the same on every platform
    /// ([`StateHasher`](crate::util::state_hasher::StateHasher)): replays
    /// carry a map's.
    pub fn content_hash(&self) -> u64 {
        let mut hasher = crate::util::state_hasher::StateHasher::new();
        for section in &self.sections {
            section.name.hash(&mut hasher);
            for key in section.keys() {
                key.hash(&mut hasher);
                if let Some(value) = section.get(key) {
                    value.hash(&mut hasher);
                }
            }
        }
        hasher.finish()
    }

    /// `INIClass::SaveToPipe` (`0x00526470`) as every GetCRC input reads it:
    /// with comments off, `LoadFromStraw` leaves no column pads or inline
    /// comments, so each section is `[name]\r\n` and one `key=value\r\n`
    /// per entry, in list order, with `\r\n` before every section but the
    /// first. `skip` names a section the load removed first.
    fn save_to_pipe(&self, skip: Option<&str>) -> Vec<u8> {
        self.save_to_pipe_without(skip, &[])
    }

    /// [`Self::save_to_pipe`] without the entries keyed `dropped`, and
    /// without a section those were all it held ([`IniSection::kept_entries`]).
    fn save_to_pipe_without(&self, skip: Option<&str>, dropped: &[&str]) -> Vec<u8> {
        let skipped = skip.and_then(|name| self.section_position(name));
        let mut bytes = Vec::new();
        for (index, section) in self.sections.iter().enumerate() {
            if Some(index) == skipped {
                continue;
            }
            let Some(entries) = section.kept_entries(dropped) else {
                continue;
            };
            if !bytes.is_empty() {
                bytes.extend_from_slice(b"\r\n");
            }
            bytes.push(b'[');
            bytes.extend(crate::util::native_string::narrow_widened(&section.name));
            bytes.extend_from_slice(b"]\r\n");
            for (key, value) in entries {
                bytes.extend(crate::util::native_string::narrow_widened(key));
                bytes.push(b'=');
                bytes.extend(crate::util::native_string::narrow_widened(value));
                bytes.extend_from_slice(b"\r\n");
            }
        }
        bytes
    }

    /// VERA: the names of the sections whose entries differ between this
    /// file and `other`, added and removed ones too, in byte order. Entries
    /// compare as [`Self::multiplayer_digest`] reads them: every physical
    /// entry in order, a section's repeated headers as one.
    pub fn differing_sections(&self, other: &IniFile) -> Vec<String> {
        self.differing_sections_without(other, &[])
    }

    /// VERA: [`Self::differing_sections`] as
    /// [`Self::multiplayer_digest_without`] reads both files: without the
    /// entries keyed `dropped`, nor a section those were all it held.
    pub fn differing_sections_without(&self, other: &IniFile, dropped: &[&str]) -> Vec<String> {
        use std::collections::BTreeMap;
        fn entries<'a>(
            ini: &'a IniFile,
            dropped: &[&str],
        ) -> BTreeMap<&'a str, Vec<(&'a str, &'a str)>> {
            let mut sections: BTreeMap<&str, Vec<_>> = BTreeMap::new();
            for section in &ini.sections {
                if let Some(kept) = section.kept_entries(dropped) {
                    sections
                        .entry(section.name.as_str())
                        .or_default()
                        .extend(kept);
                }
            }
            sections
        }
        let (mine, theirs) = (entries(self, dropped), entries(other, dropped));
        let mut names: Vec<&str> = mine.keys().chain(theirs.keys()).copied().collect();
        names.sort_unstable();
        names.dedup();
        names
            .into_iter()
            .filter(|name| mine.get(name) != theirs.get(name))
            .map(str::to_owned)
            .collect()
    }

    /// `CCINIClass::GetCRC` (`0x00476D80`): `CRCEngine` (`0x004A1DE0`) over
    /// the SHA-1 digest (`0x0069E9E0`) of the INI's `SaveToPipe` bytes.
    pub fn native_crc(&self) -> u32 {
        crc_of_pipe(&self.save_to_pipe(None))
    }

    /// VERA: [`Self::native_crc`] over the bytes
    /// [`Self::multiplayer_digest_without`] reads: without the entries keyed
    /// `dropped`, nor a section those were all it held. A file with none of
    /// those keys gives [`Self::native_crc`].
    pub fn native_crc_without(&self, dropped: &[&str]) -> u32 {
        crc_of_pipe(&self.save_to_pipe_without(None, dropped))
    }

    /// Collision-resistant agreement for VERA peers over the same ordered
    /// physical entries as SaveToPipe526470. Presentation-only whitespace and
    /// comments do not change it; duplicate entries and their order do.
    /// This extends the network protocol, not the native GetCRC result.
    pub fn multiplayer_digest(&self) -> String {
        crate::util::sha256::sha256_hex(&self.save_to_pipe(None))
    }

    /// VERA: [`Self::multiplayer_digest`] without the entries keyed
    /// `dropped` (exact case, as the readers take them), and without a
    /// section those were all it held; a section the file leaves empty still
    /// counts. Peers agree whatever they set those keys to.
    pub fn multiplayer_digest_without(&self, dropped: &[&str]) -> String {
        crate::util::sha256::sha256_hex(&self.save_to_pipe_without(None, dropped))
    }

    /// GetCRC after a digest-checked load (`ReadCCFile(file, 1, 0)`,
    /// `0x0047424A..0x004742E3`): `[Digest]` is removed before the hash.
    pub fn digest_checked_crc(&self) -> u32 {
        let mut checked = self.clone();
        checked.remove_digest_for_checked_load();
        checked.native_crc()
    }
}

/// CRCEngine4A1DE0 over the native name bytes, without case folding.
fn ini_name_crc(name: &str) -> i32 {
    // An ASCII name, as every retail key is, narrows to its own bytes.
    // Readers hash a key per lookup, so only other names build the copy.
    let narrowed;
    let bytes = if name.is_ascii() {
        name.as_bytes()
    } else {
        narrowed = crate::util::native_string::narrow_widened(name);
        narrowed.as_slice()
    };
    // The native name ends at its first NUL.
    let name = std::ffi::CStr::from_bytes_until_nul(bytes).map_or(bytes, std::ffi::CStr::to_bytes);
    crate::assets::mix_hash::crc_engine(name) as i32
}

/// One visible line as `LoadFromStraw` (`0x00525A60`) reads it.
enum NativeLine<'a> {
    /// `[name]`, and the text after that first `]`, where Ares reads a base.
    Header {
        name: &'a str,
        tail: &'a str,
    },
    Entry {
        key: &'a str,
        value: &'a str,
    },
}

/// The visible text of each nonempty physical line, as `Straw::ReadLine`
/// stores it for `LoadFromStraw`.
fn read_lines(text: &str) -> impl Iterator<Item = Cow<'_, str>> {
    text.split('\n').filter_map(|physical_line| {
        // Straw::ReadLine removes every CR byte while consuming the line.
        // Most lines end in the one CR of a CRLF pair and hold no other.
        let line = physical_line.strip_suffix('\r').unwrap_or(physical_line);
        let line = if line.contains('\r') {
            Cow::Owned(line.replace('\r', ""))
        } else {
            Cow::Borrowed(line)
        };
        if line.is_empty() {
            return None;
        }
        // Straw::ReadLine stores at most 511 payload bytes and consumes the
        // remainder through LF. The discarded tail is never a second line.
        // A character takes at least one byte, so shorter text is whole.
        let chunk_end = if line.len() <= READ_LINE_PAYLOAD {
            line.len()
        } else {
            line.char_indices()
                .nth(READ_LINE_PAYLOAD)
                .map_or(line.len(), |(index, _)| index)
        };
        // NUL occupies a buffer byte, but subsequent C-string operations
        // make the rest of that physical line invisible to the loader.
        let visible = line[..chunk_end].find('\0').unwrap_or(chunk_end);
        Some(match line {
            Cow::Borrowed(line) => Cow::Borrowed(&line[..visible]),
            Cow::Owned(mut line) => {
                line.truncate(visible);
                Cow::Owned(line)
            }
        })
    })
}

/// Both `LoadFromStraw` arms classify a line alike.
fn lex_line(raw_line: &str) -> Option<NativeLine<'_>> {
    let line = strtrim_ascii(raw_line);
    if line.is_empty() {
        return None;
    }
    if line.starts_with('[')
        && let Some(end) = line.find(']')
    {
        return Some(NativeLine::Header {
            name: &line[1..end],
            tail: &line[end + 1..],
        });
    }
    // Semicolon truncation happens before the first-equals split, and
    // only a cut line is trimmed whole (`0x00525F3A`): otherwise the key
    // and value are trimmed alone, so `strtrim`'s trailing bound applies
    // to the value's own leading run. `#` has no comment meaning in the
    // active parser.
    let payload = raw_line
        .split_once(';')
        .map_or(raw_line, |(head, _)| strtrim_ascii(head));
    let (key, value) = payload.split_once('=')?;
    let key = strtrim_ascii(key);
    let value = strtrim_ascii(value);
    if key.is_empty() || value.is_empty() {
        return None;
    }
    Some(NativeLine::Entry { key, value })
}

/// SectionIndex::FindPair52B620 and FindINIEntryIndexPair52B6D0 use the
/// same signed midpoint search, returning the first equal pair visited.
fn find_crc_index_value<T>(pairs: &[(i32, T)], crc: i32) -> Option<&T> {
    find_crc_index_slot(pairs, crc).map(|slot| &pairs[slot].1)
}

/// The slot [`find_crc_index_value`] answers from.
fn find_crc_index_slot<T>(pairs: &[(i32, T)], crc: i32) -> Option<usize> {
    let mut start = 0;
    let mut remaining = pairs;
    while !remaining.is_empty() {
        let middle = remaining.len() / 2;
        match remaining[middle].0.cmp(&crc) {
            std::cmp::Ordering::Equal => return Some(start + middle),
            std::cmp::Ordering::Greater => remaining = &remaining[..middle],
            std::cmp::Ordering::Less => {
                start += middle + 1;
                remaining = &remaining[middle + 1..];
            }
        }
    }
    None
}

/// Growing a sorted index changes the midpoint used for equal CRCs. Preserve
/// each existing group's selected physical entry before adding a new name;
/// the physical duplicate payload remains untouched for registry walks/CRC.
fn insert_source_index<T: Copy>(pairs: &mut Vec<(i32, T)>, crc: i32, value: T) {
    let mut selected = Vec::with_capacity(pairs.len() + 1);
    for &(existing, _) in pairs.iter() {
        if selected.last().is_none_or(|&(last, _)| last != existing) {
            let value = find_crc_index_value(pairs, existing).expect("existing is a CRC in pairs");
            selected.push((existing, *value));
        }
    }
    let at = selected.partition_point(|&(existing, _)| existing < crc);
    selected.insert(at, (crc, value));
    *pairs = selected;
}

fn crc_of_pipe(bytes: &[u8]) -> u32 {
    crate::assets::mix_hash::crc_engine(&crate::util::sha1::sha1_bytes(bytes))
}

/// Whether a type factory answers null for this exact name.
///
/// `UnitTypeClass__FindOrAllocate @ 0x007480D0` (reached for
/// `UndeploysInto=` by `TechnoTypeClass__ReadINI @ 0x00712170` at
/// `0x0071329D..0x007132E4`) and its sibling factories `_stricmp` the name
/// against `<none>` (`0x00817474`) and `none` (`0x00817694`) before lookup
/// or allocation. The name is compared as given: a list token keeps its
/// spaces, so ` none` is an ordinary type name.
pub fn is_native_none_type_name(value: &str) -> bool {
    value.eq_ignore_ascii_case("none") || value.eq_ignore_ascii_case("<none>")
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "ini_parser_tests.rs"]
mod tests;
