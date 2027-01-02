//! Binary serde format for save games and state round trips.
//!
//! Writes exactly the bytes `bincode::serialize` 1.3 wrote with its default
//! (legacy) options, which saves used before this module replaced the crate:
//!
//! - integers and floats are fixed-width little-endian; `bool` is one byte and
//!   only 0 and 1 decode;
//! - `char` is its UTF-8 bytes;
//! - strings, byte strings, sequences and maps start with a `u64` length;
//! - `Option` is a 0/1 tag byte, then the value;
//! - an enum variant is its `u32` index, then its fields;
//! - tuples, arrays and structs are their fields in order, without a length;
//!   unit types write nothing.
//!
//! The format does not describe itself: a struct decodes by reading every field
//! in declaration order, so `deserialize_any`, `deserialize_ignored_any` and
//! identifiers are refused. A value decodes from a prefix of its input; the
//! save header is read that way without decoding the body behind it.
//! [`layout`] describes what a type reads, so saves can name their layout.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::cell::Cell;
use std::fmt;

use serde::de::{self, DeserializeSeed, Deserializer as _, IntoDeserializer, Visitor};
use serde::ser::{self, Serialize};

#[path = "save_codec/layout.rs"]
pub mod layout;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unexpected end of input")]
    UnexpectedEnd,
    #[error("invalid bool byte {0}")]
    InvalidBool(u8),
    #[error("invalid Option tag {0}")]
    InvalidOptionTag(u8),
    #[error("invalid char encoding")]
    InvalidChar,
    #[error("invalid UTF-8 string: {0}")]
    InvalidUtf8(#[from] std::str::Utf8Error),
    #[error("length {0} does not fit in memory")]
    LengthOverflow(u64),
    #[error("a sequence or map must know its length before its first element")]
    UnknownLength,
    #[error("{0} needs a self-describing format")]
    NotSelfDescribing(&'static str),
    #[error("{0}")]
    Custom(String),
}

impl ser::Error for Error {
    fn custom<T: fmt::Display>(message: T) -> Self {
        Self::Custom(message.to_string())
    }
}

impl de::Error for Error {
    fn custom<T: fmt::Display>(message: T) -> Self {
        Self::Custom(message.to_string())
    }
}

pub fn serialize<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, Error> {
    let mut serializer = Serializer {
        output: Vec::new(),
        absent_fields: &[],
        common_absent_fields: &[],
        always_absent_fields: &[],
        widened_fields: &[],
        shifted_variants: &[],
        structs: Vec::new(),
    };
    value.serialize(&mut serializer)?;
    Ok(serializer.output)
}

/// Encode `value` as the writer of `layout` did: without its absent fields and
/// with widened fields stored one byte per element. A value must not
/// contain an absent variant. Branch-specific tags use their old numbers.
/// Tests use it for an old save of a current world.
#[cfg(any(test, feature = "test-support"))]
pub fn serialize_previous<T: Serialize + ?Sized>(
    value: &T,
    layout: &PreviousLayout,
) -> Result<Vec<u8>, Error> {
    let _historical = HistoricalLayoutGuard::enter(layout.uses_legacy_entity_manager_caches());
    let mut serializer = Serializer {
        output: Vec::new(),
        absent_fields: layout.absent_fields,
        common_absent_fields: layout.common_absent_fields,
        always_absent_fields: layout.always_absent_fields,
        widened_fields: layout.widened_fields,
        shifted_variants: layout.shifted_variants,
        structs: Vec::new(),
    };
    value.serialize(&mut serializer)?;
    Ok(serializer.output)
}

/// Decode a `T` from the start of `bytes`; any bytes after it are ignored.
pub fn deserialize<'de, T: serde::Deserialize<'de>>(bytes: &'de [u8]) -> Result<T, Error> {
    T::deserialize(&mut Deserializer {
        input: bytes,
        previous: None,
    })
}

/// Decode a value and return the bytes that its decoder did not read. Kept
/// apart from [`deserialize`], which every load calls: handing the value back
/// in a pair costs an unoptimized build another copy of it on the stack.
pub fn deserialize_with_remainder<'de, T: serde::Deserialize<'de>>(
    bytes: &'de [u8],
) -> Result<(T, &'de [u8]), Error> {
    let mut decoder = Deserializer {
        input: bytes,
        previous: None,
    };
    let value = T::deserialize(&mut decoder)?;
    Ok((value, decoder.input))
}

/// Struct fields and enum variants added since a particular player-save
/// writer, and fields the current writer no longer stores. An absent field
/// reads as all-zero bytes: false, None, 0, an empty sequence or the first
/// variant, unless `absent_fills` names it. A struct may be named in more
/// than one entry, one per change that added fields.
#[derive(Clone, Copy)]
pub struct PreviousLayout {
    pub absent_fields: &'static [(&'static str, &'static [&'static str])],
    /// Fields absent from every layout this build converts, whatever writer
    /// produced the save. Kept apart from each writer's own list so a field
    /// added to the current writer need not be repeated in every matchup arm.
    pub common_absent_fields: &'static [(&'static str, &'static [&'static str])],
    /// Fields absent from every converted layout independently of the
    /// source's rule-specific lists. A field every released writer lacked
    /// belongs here; the source lists stay about their own changes.
    pub always_absent_fields: &'static [(&'static str, &'static [&'static str])],
    /// Absent fields whose zero bytes would not read as the value an older
    /// world needs, each with the bytes it reads as instead: struct, field,
    /// encoding. An entry for a field the source stored has no effect.
    pub absent_fills: &'static [(&'static str, &'static str, &'static [u8])],
    /// Fields the source layout wrote and this layout no longer stores. Their
    /// bytes are decoded and their spans recorded so the converter can remove
    /// them without disturbing any other byte.
    pub removed_fields: &'static [(&'static str, &'static [&'static str])],
    /// Fields whose element type widened from `u8` to `u16` after this layout.
    /// The decoder reads one byte per element and records the replacement
    /// bytes so the converter can widen the stored list in place.
    pub widened_fields: &'static [(&'static str, &'static str)],
    pub absent_variants: &'static [(&'static str, &'static str)],
    /// Enum, variant and number of earlier tags introduced on another
    /// branch. All other absent variants must still be a trailing suffix.
    pub shifted_variants: &'static [(&'static str, &'static str, u32)],
}

impl PreviousLayout {
    /// Check the historical suffix in declaration order. A sibling branch
    /// can use the same number for a different variant. Only named shifts
    /// permit a retained variant after the first gap.
    fn current_tag(&self, name: &str, variants: &[&str], tag: u32) -> Result<u32, Error> {
        let mut absent = self
            .absent_variants
            .iter()
            .filter_map(|&(owner, variant)| (owner == name).then_some(variant))
            .peekable();
        let Some(&first) = absent.peek() else {
            return Ok(tag);
        };
        let invalid = || Error::Custom(format!("invalid {name} tag {tag} for the saved layout"));
        let start = variants
            .iter()
            .position(|&v| v == first)
            .ok_or_else(invalid)?;
        let mut mapped = ((tag as usize) < start).then_some(tag);
        let mut skipped = 0;
        for (index, &variant) in variants.iter().enumerate().skip(start) {
            if absent.next_if_eq(&variant).is_some() {
                skipped += 1;
            } else if self.shifted_variants.contains(&(name, variant, skipped)) {
                if index - skipped as usize == tag as usize {
                    mapped = Some(index as u32);
                }
            } else {
                return Err(invalid());
            }
        }
        if absent.next().is_some() {
            return Err(invalid());
        }
        mapped.ok_or_else(invalid)
    }

    /// Whether this historical layout stored the six legacy manager caches on
    /// `GameEntity` instead of the envelope `ManagerStores` block.
    pub fn uses_legacy_entity_manager_caches(&self) -> bool {
        lacks(self.removed_fields, "GameEntity", "bomb")
    }
}

thread_local! {
    /// The historical codec is reading or writing a pre-manager-store layout
    /// whose six manager caches lived on `GameEntity` rather than in the
    /// envelope `ManagerStores` block.
    static HISTORICAL_LAYOUT: Cell<bool> = const { Cell::new(false) };
}

/// Whether [`serialize_previous`] or [`deserialize_previous_with_removals`] is
/// running for a pre-manager-store layout whose manager caches lived on
/// `GameEntity`.
pub fn historical_layout() -> bool {
    HISTORICAL_LAYOUT.get()
}

struct HistoricalLayoutGuard(bool);

impl HistoricalLayoutGuard {
    fn enter(active: bool) -> Self {
        Self(HISTORICAL_LAYOUT.replace(active))
    }
}

impl Drop for HistoricalLayoutGuard {
    fn drop(&mut self) {
        HISTORICAL_LAYOUT.set(self.0);
    }
}

/// Whether some entry of `absent_fields` names struct `owner`'s `field`.
fn lacks(
    absent_fields: &[(&'static str, &'static [&'static str])],
    owner: &str,
    field: &str,
) -> bool {
    absent_fields
        .iter()
        .any(|&(name, fields)| name == owner && fields.contains(&field))
}

fn removes(layout: &PreviousLayout, owner: &str, field: &str) -> bool {
    lacks(layout.removed_fields, owner, field)
}

fn widens(layout: &PreviousLayout, owner: &str, field: &str) -> bool {
    layout
        .widened_fields
        .iter()
        .any(|&(name, widened)| name == owner && widened == field)
}

/// Bytes a historical field stored as one-byte elements, and the bytes the
/// current writer stores for the same decoded value.
#[derive(Debug)]
pub struct RewrittenField {
    pub offset: usize,
    pub span: usize,
    pub replacement: Vec<u8>,
}

/// Read the old layout and record each missing field's wire offset and the
/// bytes it read as. The caller can then preserve every original byte,
/// including normalized values.
#[cfg(any(test, feature = "test-support"))]
pub fn deserialize_previous<'de, T: serde::Deserialize<'de>>(
    bytes: &'de [u8],
    layout: PreviousLayout,
    missing_fields: &mut Vec<(usize, &'static [u8])>,
) -> Result<(T, &'de [u8]), Error> {
    let mut removed_fields = Vec::new();
    let mut rewritten_fields = Vec::new();
    let (value, rest) = deserialize_previous_with_removals(
        bytes,
        layout,
        missing_fields,
        &mut removed_fields,
        &mut rewritten_fields,
    )?;
    Ok((value, rest))
}

/// Decode an old layout and record both the bytes a new field adds and the
/// spans of fields the current type no longer stores.
pub fn deserialize_previous_with_removals<'de, T: serde::Deserialize<'de>>(
    bytes: &'de [u8],
    layout: PreviousLayout,
    missing_fields: &mut Vec<(usize, &'static [u8])>,
    removed_fields: &mut Vec<(usize, usize)>,
    rewritten_fields: &mut Vec<RewrittenField>,
) -> Result<(T, &'de [u8]), Error> {
    let _historical = HistoricalLayoutGuard::enter(layout.uses_legacy_entity_manager_caches());
    let mut decoder = Deserializer {
        input: bytes,
        previous: Some(PreviousInput {
            layout,
            input_len: bytes.len(),
            missing_fields,
            removed_fields,
            rewritten_fields,
        }),
    };
    let value = T::deserialize(&mut decoder)?;
    Ok((value, decoder.input))
}

struct Serializer {
    output: Vec<u8>,
    /// Fields [`serialize_previous`] leaves out; empty for every save.
    absent_fields: &'static [(&'static str, &'static [&'static str])],
    /// Fields absent from every converted layout, on top of `absent_fields`.
    common_absent_fields: &'static [(&'static str, &'static [&'static str])],
    /// Fields absent from every converted layout, whatever the source's own
    /// list says.
    always_absent_fields: &'static [(&'static str, &'static [&'static str])],
    /// Fields whose elements an older writer stored as bytes.
    widened_fields: &'static [(&'static str, &'static str)],
    shifted_variants: &'static [(&'static str, &'static str, u32)],
    /// The structs being written, innermost last, kept only while a historical
    /// field list is active.
    structs: Vec<&'static str>,
}

impl Serializer {
    fn write_len(&mut self, len: Option<usize>) -> Result<(), Error> {
        let len = len.ok_or(Error::UnknownLength)?;
        self.output.extend_from_slice(&(len as u64).to_le_bytes());
        Ok(())
    }

    fn write_variant(&mut self, name: &str, variant: &str, index: u32) -> Result<(), Error> {
        let shift = self
            .shifted_variants
            .iter()
            .find_map(|&(owner, member, count)| {
                (owner == name && member == variant).then_some(count)
            })
            .unwrap_or(0);
        let tag = index.checked_sub(shift).ok_or_else(|| {
            Error::Custom(format!("invalid historical shift for {name}::{variant}"))
        })?;
        self.output.extend_from_slice(&tag.to_le_bytes());
        Ok(())
    }

    fn enter_struct(&mut self, name: &'static str) {
        if !self.absent_fields.is_empty()
            || !self.common_absent_fields.is_empty()
            || !self.always_absent_fields.is_empty()
            || !self.widened_fields.is_empty()
        {
            self.structs.push(name);
        }
    }

    fn leave_struct(&mut self) {
        self.structs.pop();
    }

    /// Whether the innermost struct's `field` is one the old writer lacked.
    fn absent(&self, field: &'static str) -> bool {
        self.structs.last().is_some_and(|name| {
            lacks(self.absent_fields, name, field)
                || lacks(self.common_absent_fields, name, field)
                || lacks(self.always_absent_fields, name, field)
        })
    }

    /// Whether the innermost struct's `field` was a byte list in the old
    /// writer but is a word list now.
    fn widened(&self, field: &'static str) -> bool {
        self.structs.last().is_some_and(|name| {
            self.widened_fields
                .iter()
                .any(|&(owner, widened)| owner == *name && widened == field)
        })
    }

    /// Write a widened field as the older writer did: the current encoding is
    /// a `u64` length followed by one little-endian `u16` per element; drop
    /// the high byte of each element after proving it was zero.
    fn write_widened<T: Serialize + ?Sized>(&mut self, name: &str, value: &T) -> Result<(), Error> {
        let mut current = Serializer {
            output: Vec::new(),
            absent_fields: self.absent_fields,
            common_absent_fields: self.common_absent_fields,
            always_absent_fields: self.always_absent_fields,
            widened_fields: &[],
            shifted_variants: &[],
            structs: Vec::new(),
        };
        value.serialize(&mut current)?;
        let encoded = current.output;
        let (prefix, payload) = encoded.split_at_checked(8).ok_or(Error::UnexpectedEnd)?;
        let len = u64::from_le_bytes(prefix.try_into().map_err(|_| Error::UnexpectedEnd)?);
        let len = usize::try_from(len).map_err(|_| Error::LengthOverflow(len))?;
        if payload.len()
            != len
                .checked_mul(2)
                .ok_or(Error::LengthOverflow(len as u64))?
        {
            return Err(Error::Custom(format!(
                "widened {name} is not a list of 16-bit elements"
            )));
        }
        let mut narrow = Vec::with_capacity(8 + len);
        narrow.extend_from_slice(prefix);
        for pair in payload.chunks_exact(2) {
            let value = u16::from_le_bytes([pair[0], pair[1]]);
            let byte = u8::try_from(value).map_err(|_| {
                Error::Custom(format!(
                    "widened {name} holds {value}, which the older byte list cannot store"
                ))
            })?;
            narrow.push(byte);
        }
        self.output.extend_from_slice(&narrow);
        Ok(())
    }
}

/// A map being written. Entries buffer until [`ser::SerializeMap::end`],
/// which writes them sorted by their encoded key: a `HashMap` iterates in an
/// order that differs between runs, while two saves of one state must match,
/// since a save is compared and frozen byte for byte.
struct SortedMap<'a> {
    serializer: &'a mut Serializer,
    entries: Vec<(Vec<u8>, Vec<u8>)>,
    pending_key: Option<Vec<u8>>,
}

impl SortedMap<'_> {
    /// Encode one key or value on its own, as the same writer would.
    fn encode<T: Serialize + ?Sized>(&self, value: &T) -> Result<Vec<u8>, Error> {
        let mut serializer = Serializer {
            output: Vec::new(),
            absent_fields: self.serializer.absent_fields,
            common_absent_fields: self.serializer.common_absent_fields,
            always_absent_fields: self.serializer.always_absent_fields,
            widened_fields: self.serializer.widened_fields,
            shifted_variants: self.serializer.shifted_variants,
            structs: Vec::new(),
        };
        value.serialize(&mut serializer)?;
        Ok(serializer.output)
    }
}

macro_rules! serialize_le {
    ($($method:ident: $ty:ty),* $(,)?) => {$(
        fn $method(self, value: $ty) -> Result<(), Error> {
            self.output.extend_from_slice(&value.to_le_bytes());
            Ok(())
        }
    )*};
}

impl<'a> ser::Serializer for &'a mut Serializer {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = SortedMap<'a>;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    serialize_le! {
        serialize_u8: u8, serialize_u16: u16, serialize_u32: u32, serialize_u64: u64,
        serialize_u128: u128, serialize_i8: i8, serialize_i16: i16, serialize_i32: i32,
        serialize_i64: i64, serialize_i128: i128, serialize_f32: f32, serialize_f64: f64,
    }

    fn serialize_bool(self, value: bool) -> Result<(), Error> {
        self.output.push(u8::from(value));
        Ok(())
    }

    fn serialize_char(self, value: char) -> Result<(), Error> {
        let mut utf8 = [0; 4];
        self.output
            .extend_from_slice(value.encode_utf8(&mut utf8).as_bytes());
        Ok(())
    }

    fn serialize_str(self, value: &str) -> Result<(), Error> {
        self.serialize_bytes(value.as_bytes())
    }

    fn serialize_bytes(self, value: &[u8]) -> Result<(), Error> {
        self.write_len(Some(value.len()))?;
        self.output.extend_from_slice(value);
        Ok(())
    }

    fn serialize_none(self) -> Result<(), Error> {
        self.output.push(0);
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        self.output.push(1);
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), Error> {
        Ok(())
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), Error> {
        Ok(())
    }

    fn serialize_unit_variant(
        self,
        name: &'static str,
        index: u32,
        variant: &'static str,
    ) -> Result<(), Error> {
        self.write_variant(name, variant, index)?;
        Ok(())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.write_variant(name, variant, index)?;
        value.serialize(self)
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self, Error> {
        self.write_len(len)?;
        Ok(self)
    }

    fn serialize_tuple(self, _len: usize) -> Result<Self, Error> {
        Ok(self)
    }

    fn serialize_tuple_struct(self, _name: &'static str, _len: usize) -> Result<Self, Error> {
        Ok(self)
    }

    fn serialize_tuple_variant(
        self,
        name: &'static str,
        index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Self, Error> {
        self.write_variant(name, variant, index)?;
        Ok(self)
    }

    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Error> {
        let len = len.ok_or(Error::UnknownLength)?;
        Ok(SortedMap {
            serializer: self,
            entries: Vec::with_capacity(len),
            pending_key: None,
        })
    }

    fn serialize_struct(self, name: &'static str, _len: usize) -> Result<Self, Error> {
        self.enter_struct(name);
        Ok(self)
    }

    fn serialize_struct_variant(
        self,
        name: &'static str,
        index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Self, Error> {
        self.write_variant(name, variant, index)?;
        self.enter_struct(name);
        Ok(self)
    }

    fn is_human_readable(&self) -> bool {
        false
    }
}

impl ser::SerializeSeq for &mut Serializer {
    type Ok = ();
    type Error = Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Error> {
        Ok(())
    }
}

impl ser::SerializeTuple for &mut Serializer {
    type Ok = ();
    type Error = Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Error> {
        Ok(())
    }
}

impl ser::SerializeTupleStruct for &mut Serializer {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Error> {
        Ok(())
    }
}

impl ser::SerializeTupleVariant for &mut Serializer {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Error> {
        Ok(())
    }
}

impl ser::SerializeMap for SortedMap<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        self.pending_key = Some(self.encode(key)?);
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let key = self
            .pending_key
            .take()
            .ok_or_else(|| Error::Custom("a map value precedes its key".to_string()))?;
        let value = self.encode(value)?;
        self.entries.push((key, value));
        Ok(())
    }

    fn end(self) -> Result<(), Error> {
        if self.pending_key.is_some() {
            return Err(Error::Custom("a map key has no value".to_string()));
        }
        let mut entries = self.entries;
        entries.sort_unstable_by(|left, right| left.0.cmp(&right.0));
        let serializer = self.serializer;
        serializer.write_len(Some(entries.len()))?;
        for (key, value) in entries {
            serializer.output.extend_from_slice(&key);
            serializer.output.extend_from_slice(&value);
        }
        Ok(())
    }
}

impl ser::SerializeStruct for &mut Serializer {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        if self.absent(key) {
            return Ok(());
        }
        if self.widened(key) {
            let name = self.structs.last().copied().unwrap_or("");
            let name = format!("{name}.{key}");
            return self.write_widened(&name, value);
        }
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Error> {
        self.leave_struct();
        Ok(())
    }
}

impl ser::SerializeStructVariant for &mut Serializer {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Error> {
        self.leave_struct();
        Ok(())
    }
}

struct PreviousInput<'a> {
    layout: PreviousLayout,
    input_len: usize,
    missing_fields: &'a mut Vec<(usize, &'static [u8])>,
    removed_fields: &'a mut Vec<(usize, usize)>,
    rewritten_fields: &'a mut Vec<RewrittenField>,
}

struct Deserializer<'de, 'a> {
    input: &'de [u8],
    previous: Option<PreviousInput<'a>>,
}

impl<'de> Deserializer<'de, '_> {
    fn take(&mut self, len: usize) -> Result<&'de [u8], Error> {
        let (head, tail) = self
            .input
            .split_at_checked(len)
            .ok_or(Error::UnexpectedEnd)?;
        self.input = tail;
        Ok(head)
    }

    fn take_array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let (head, tail) = self
            .input
            .split_first_chunk::<N>()
            .ok_or(Error::UnexpectedEnd)?;
        self.input = tail;
        Ok(*head)
    }

    fn read_len(&mut self) -> Result<usize, Error> {
        let len = u64::from_le_bytes(self.take_array()?);
        usize::try_from(len).map_err(|_| Error::LengthOverflow(len))
    }
}

macro_rules! deserialize_le {
    ($($method:ident => $visit:ident: $ty:ty),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.$visit(<$ty>::from_le_bytes(self.take_array()?))
        }
    )*};
}

impl<'de> de::Deserializer<'de> for &mut Deserializer<'de, '_> {
    type Error = Error;

    deserialize_le! {
        deserialize_u8 => visit_u8: u8, deserialize_u16 => visit_u16: u16,
        deserialize_u32 => visit_u32: u32, deserialize_u64 => visit_u64: u64,
        deserialize_u128 => visit_u128: u128, deserialize_i8 => visit_i8: i8,
        deserialize_i16 => visit_i16: i16, deserialize_i32 => visit_i32: i32,
        deserialize_i64 => visit_i64: i64, deserialize_i128 => visit_i128: i128,
        deserialize_f32 => visit_f32: f32, deserialize_f64 => visit_f64: f64,
    }

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Error> {
        Err(Error::NotSelfDescribing("deserialize_any"))
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Error> {
        Err(Error::NotSelfDescribing("deserialize_ignored_any"))
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Error> {
        Err(Error::NotSelfDescribing("deserialize_identifier"))
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.take_array::<1>()? {
            [0] => visitor.visit_bool(false),
            [1] => visitor.visit_bool(true),
            [other] => Err(Error::InvalidBool(other)),
        }
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let [first] = self.take_array()?;
        let width = match first {
            0x00..=0x7F => 1,
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => return Err(Error::InvalidChar),
        };
        let mut utf8 = [first, 0, 0, 0];
        let rest = self.take(width - 1).map_err(|_| Error::InvalidChar)?;
        utf8[1..width].copy_from_slice(rest);
        let value = std::str::from_utf8(&utf8[..width])
            .ok()
            .and_then(|text| text.chars().next())
            .ok_or(Error::InvalidChar)?;
        visitor.visit_char(value)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let len = self.read_len()?;
        visitor.visit_borrowed_str(std::str::from_utf8(self.take(len)?)?)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let len = self.read_len()?;
        visitor.visit_string(std::str::from_utf8(self.take(len)?)?.to_owned())
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let len = self.read_len()?;
        visitor.visit_borrowed_bytes(self.take(len)?)
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let len = self.read_len()?;
        visitor.visit_byte_buf(self.take(len)?.to_vec())
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.take_array::<1>()? {
            [0] => visitor.visit_none(),
            [1] => visitor.visit_some(self),
            [tag] => Err(Error::InvalidOptionTag(tag)),
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let len = self.read_len()?;
        self.deserialize_tuple(len, visitor)
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(Elements {
            de: self,
            remaining: len,
        })
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_tuple(len, visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let len = self.read_len()?;
        visitor.visit_map(Elements {
            de: self,
            remaining: len,
        })
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        if let Some(previous) = &self.previous
            && (previous.layout.absent_fields.iter().any(|p| p.0 == name)
                || previous
                    .layout
                    .common_absent_fields
                    .iter()
                    .any(|p| p.0 == name)
                || previous
                    .layout
                    .always_absent_fields
                    .iter()
                    .any(|p| p.0 == name)
                || previous.layout.removed_fields.iter().any(|p| p.0 == name)
                || previous.layout.widened_fields.iter().any(|p| p.0 == name))
        {
            let mut missing = previous
                .layout
                .absent_fields
                .iter()
                .chain(previous.layout.common_absent_fields)
                .chain(previous.layout.always_absent_fields)
                .filter(|p| p.0 == name);
            if let Some(field) =
                missing.find_map(|p| p.1.iter().find(|field| !fields.contains(field)))
            {
                return Err(Error::Custom(format!("missing {name}.{field} in reader")));
            }
            return visitor.visit_seq(HistoricalFields {
                de: self,
                name,
                fields: fields.iter(),
            });
        }
        self.deserialize_tuple(fields.len(), visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        let tag = u32::from_le_bytes(self.take_array()?);
        let index = if let Some(previous) = &mut self.previous {
            let current = previous.layout.current_tag(name, variants, tag)?;
            if current != tag {
                previous.rewritten_fields.push(RewrittenField {
                    offset: previous.input_len - self.input.len() - 4,
                    span: 4,
                    replacement: current.to_le_bytes().to_vec(),
                });
            }
            current
        } else {
            tag
        };
        visitor.visit_enum(VariantTag { index, de: self })
    }

    fn is_human_readable(&self) -> bool {
        false
    }
}

/// Supply new fields to serde at their declared positions without
/// consuming the following fields' bytes from the historical record.
struct HistoricalFields<'a, 'de, 'layout> {
    de: &'a mut Deserializer<'de, 'layout>,
    name: &'static str,
    fields: std::slice::Iter<'static, &'static str>,
}

impl<'de> de::SeqAccess<'de> for HistoricalFields<'_, 'de, '_> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        let Some(&field) = self.fields.next() else {
            return Ok(None);
        };
        if let Some(previous) = self.de.previous.as_ref()
            && removes(&previous.layout, self.name, field)
        {
            let start = previous.input_len - self.de.input.len();
            let missing = previous.missing_fields.len();
            let value = seed.deserialize(&mut *self.de)?;
            if let Some(previous) = &mut self.de.previous {
                // The decoded value includes defaults for its newer fields.
                // Its old bytes are removed as a whole, so never insert those
                // defaults there as well (e.g. sight words in an entity bomb).
                previous.missing_fields.truncate(missing);
                let end = previous.input_len - self.de.input.len();
                previous.removed_fields.push((start, end - start));
            }
            return Ok(Some(value));
        }
        if let Some(previous) = &mut self.de.previous
            && (lacks(previous.layout.absent_fields, self.name, field)
                || lacks(previous.layout.common_absent_fields, self.name, field)
                || lacks(previous.layout.always_absent_fields, self.name, field))
        {
            // The widest absent field is the Wasm modules' saved state
            // (`SavedExtModules`, 170 bytes of empty lengths, a None tag and a false).
            // Each field is decoded independently.
            static ZEROS: [u8; 256] = [0; 256];
            let fill: &'static [u8] = previous
                .layout
                .absent_fills
                .iter()
                .find(|&&(owner, name, _)| owner == self.name && name == field)
                .map_or(ZEROS.as_slice(), |&(_, _, fill)| fill);
            let mut absent = Deserializer {
                input: fill,
                previous: None,
            };
            let value = seed.deserialize(&mut absent)?;
            // The bytes the field read, which a conversion inserts.
            let read = fill.strip_suffix(absent.input).ok_or_else(|| {
                Error::Custom(format!("{}.{field} read past its absent bytes", self.name))
            })?;
            previous
                .missing_fields
                .push((previous.input_len - self.de.input.len(), read));
            return Ok(Some(value));
        }
        if let Some(previous) = &self.de.previous
            && widens(&previous.layout, self.name, field)
        {
            let start = previous.input_len - self.de.input.len();
            let len = self.de.read_len()?;
            if len > self.de.input.len() {
                return Err(Error::UnexpectedEnd);
            }
            let capacity = len
                .checked_mul(2)
                .and_then(|bytes| bytes.checked_add(8))
                .ok_or(Error::LengthOverflow(len as u64))?;
            let mut replacement = Vec::with_capacity(capacity);
            replacement.extend_from_slice(&(len as u64).to_le_bytes());
            let value = seed.deserialize(WidenedList {
                inner: &mut *self.de,
                remaining: len,
                replacement: &mut replacement,
            })?;
            if replacement.len() != capacity {
                return Err(Error::Custom(format!(
                    "widened {}.{field} left unread bytes",
                    self.name
                )));
            }
            if len > 0
                && let Some(previous) = &mut self.de.previous
            {
                let end = previous.input_len - self.de.input.len();
                previous.rewritten_fields.push(RewrittenField {
                    offset: start,
                    span: end - start,
                    replacement,
                });
            }
            return Ok(Some(value));
        }
        seed.deserialize(&mut *self.de).map(Some)
    }
}

/// Deserialize a widened list's current `Vec<u16>` from the older byte wire
/// format while recording the current bytes for conversion.
struct WidenedList<'a, 'de, 'b> {
    inner: &'a mut Deserializer<'de, 'b>,
    remaining: usize,
    replacement: &'a mut Vec<u8>,
}

impl<'de> de::Deserializer<'de> for WidenedList<'_, 'de, '_> {
    type Error = Error;

    fn deserialize_any<V: de::Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Error> {
        Err(Error::Custom(
            "a widened historical field is not a list of 16-bit elements".into(),
        ))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct tuple
        tuple_struct map struct enum identifier ignored_any
    }

    fn deserialize_seq<V: de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let mut elements = WidenedElements {
            inner: self.inner,
            remaining: self.remaining,
            replacement: self.replacement,
        };
        let value = visitor.visit_seq(&mut elements)?;
        if elements.remaining != 0 {
            return Err(Error::Custom(
                "a widened historical list left unread elements".into(),
            ));
        }
        Ok(value)
    }
}

struct WidenedElements<'a, 'de, 'b> {
    inner: &'a mut Deserializer<'de, 'b>,
    remaining: usize,
    replacement: &'a mut Vec<u8>,
}

impl<'de> de::SeqAccess<'de> for WidenedElements<'_, 'de, '_> {
    type Error = Error;

    fn next_element_seed<T: de::DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        seed.deserialize(WidenedElement {
            inner: self.inner,
            replacement: self.replacement,
        })
        .map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.remaining)
    }
}

struct WidenedElement<'a, 'de, 'b> {
    inner: &'a mut Deserializer<'de, 'b>,
    replacement: &'a mut Vec<u8>,
}

impl<'de> de::Deserializer<'de> for WidenedElement<'_, 'de, '_> {
    type Error = Error;

    fn deserialize_any<V: de::Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Error> {
        Err(Error::Custom(
            "a widened historical element is not a 16-bit integer".into(),
        ))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 u8 u32 u64 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }

    fn deserialize_u16<V: de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let byte = *self.inner.take(1)?.first().ok_or(Error::UnexpectedEnd)?;
        let word = u16::from(byte);
        self.replacement.extend_from_slice(&word.to_le_bytes());
        visitor.visit_u16(word)
    }
}

/// The remaining elements of a sequence, tuple, struct or map.
struct Elements<'a, 'de, 'layout> {
    de: &'a mut Deserializer<'de, 'layout>,
    remaining: usize,
}

impl<'de> de::SeqAccess<'de> for Elements<'_, 'de, '_> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        seed.deserialize(&mut *self.de).map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.remaining)
    }
}

impl<'de> de::MapAccess<'de> for Elements<'_, 'de, '_> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        seed.deserialize(&mut *self.de).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(&mut *self.de)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.remaining)
    }
}

struct VariantTag<'a, 'de, 'b> {
    index: u32,
    de: &'a mut Deserializer<'de, 'b>,
}

impl<'a, 'de, 'b> de::EnumAccess<'de> for VariantTag<'a, 'de, 'b> {
    type Error = Error;
    type Variant = &'a mut Deserializer<'de, 'b>;

    fn variant_seed<V: DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Self::Variant), Error> {
        let variant: Result<V::Value, Error> = seed.deserialize(self.index.into_deserializer());
        Ok((variant?, self.de))
    }
}

impl<'de> de::VariantAccess<'de> for &mut Deserializer<'de, '_> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self)
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_tuple(len, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_tuple(fields.len(), visitor)
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use serde::{Deserialize, Serialize};

    use super::{Error, PreviousLayout, deserialize, deserialize_previous, serialize};

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    enum Shape {
        Unit,
        Newtype(u16),
        Tuple(i8, bool),
        Struct { corner: char },
    }

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Unit;

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Pair(u8, i16);

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Sample {
        flag: bool,
        small: i8,
        word: u32,
        wide: i128,
        ratio: f32,
        text: String,
        letter: char,
        missing: Option<u8>,
        present: Option<u8>,
        list: Vec<u16>,
        array: [u8; 2],
        map: BTreeMap<u8, bool>,
        unit: Unit,
        pair: Pair,
        shapes: Vec<Shape>,
    }

    fn sample() -> Sample {
        Sample {
            flag: true,
            small: -2,
            word: 0x0403_0201,
            wide: -1,
            ratio: 1.5,
            text: "hé".to_string(),
            letter: '€',
            missing: None,
            present: Some(7),
            list: vec![1, 0x0302],
            array: [9, 8],
            map: BTreeMap::from([(1, false), (2, true)]),
            unit: Unit,
            pair: Pair(5, -3),
            shapes: vec![
                Shape::Unit,
                Shape::Newtype(0x0102),
                Shape::Tuple(-1, false),
                Shape::Struct { corner: 'A' },
            ],
        }
    }

    /// The layout bincode 1.3's `serialize` wrote; existing saves are these bytes.
    #[rustfmt::skip]
    const SAMPLE_BYTES: &[u8] = &[
        1,                                              // flag
        0xFE,                                           // small
        1, 2, 3, 4,                                     // word
        0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, // wide
        0, 0, 0xC0, 0x3F,                               // ratio
        3, 0, 0, 0, 0, 0, 0, 0, b'h', 0xC3, 0xA9,       // text: u64 length, UTF-8
        0xE2, 0x82, 0xAC,                               // letter: UTF-8, no length
        0,                                              // missing
        1, 7,                                           // present
        2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2, 3,             // list
        9, 8,                                           // array: no length
        2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2, 1,             // map
                                                        // unit: nothing
        5, 0xFD, 0xFF,                                  // pair
        4, 0, 0, 0, 0, 0, 0, 0,                         // shapes
        0, 0, 0, 0,                                     // Unit
        1, 0, 0, 0, 2, 1,                               // Newtype
        2, 0, 0, 0, 0xFF, 0,                            // Tuple
        3, 0, 0, 0, b'A',                               // Struct
    ];

    #[test]
    fn writes_the_bincode_1_legacy_layout() {
        assert_eq!(serialize(&sample()).unwrap(), SAMPLE_BYTES);
        assert_eq!(deserialize::<Sample>(SAMPLE_BYTES).unwrap(), sample());
    }

    /// A save is compared and frozen byte for byte, but `HashMap` iteration
    /// order differs between runs; the writer orders map entries itself.
    #[test]
    fn hash_maps_encode_in_one_order() {
        let entries = [
            ("Zulu", 26u32),
            ("Alpha", 1),
            ("Mike", 13),
            ("Echo", 5),
            ("Sierra", 19),
            ("Bravo", 2),
            ("Tango", 20),
            ("Foxtrot", 6),
        ];
        let mut first = HashMap::new();
        let mut second = HashMap::new();
        for &(key, value) in &entries {
            first.insert(key.to_string(), value);
            second.insert(key.to_string(), value);
        }
        let encoded = serialize(&first).unwrap();
        assert_eq!(encoded, serialize(&second).unwrap());
        assert_eq!(
            deserialize::<HashMap<String, u32>>(&encoded).unwrap(),
            first
        );
    }

    #[test]
    fn decodes_a_prefix_and_leaves_trailing_bytes() {
        let mut bytes = serialize(&(7u32, "header")).unwrap();
        bytes.extend_from_slice(b"body");
        assert_eq!(deserialize::<u32>(&bytes).unwrap(), 7);
        assert_eq!(deserialize::<(u32, &str)>(&bytes).unwrap(), (7, "header"));
    }

    #[test]
    fn rejects_malformed_input() {
        assert!(matches!(
            deserialize::<bool>(&[2]),
            Err(Error::InvalidBool(2))
        ));
        assert!(matches!(
            deserialize::<Option<u8>>(&[3, 0]),
            Err(Error::InvalidOptionTag(3))
        ));
        assert!(matches!(
            deserialize::<char>(&[0x80]),
            Err(Error::InvalidChar)
        ));
        assert!(matches!(
            deserialize::<u32>(&[1, 2, 3]),
            Err(Error::UnexpectedEnd)
        ));
        assert!(matches!(
            deserialize::<String>(&[2, 0, 0, 0, 0, 0, 0, 0, 0xC3, 0x28]),
            Err(Error::InvalidUtf8(_))
        ));
        assert!(matches!(
            deserialize::<Shape>(&[9, 0, 0, 0]),
            Err(Error::Custom(_))
        ));
    }

    /// An older layout that lacked the last two `Shape` variants reads the
    /// first two as saved and refuses either newer tag.
    #[test]
    fn a_previous_layout_refuses_every_appended_variant() {
        fn layout(absent_variants: &'static [(&'static str, &'static str)]) -> PreviousLayout {
            PreviousLayout {
                absent_fields: &[],
                common_absent_fields: &[],
                always_absent_fields: &[],
                absent_fills: &[],
                removed_fields: &[],
                widened_fields: &[],
                absent_variants,
                shifted_variants: &[],
            }
        }
        let read = |layout, shape: &Shape| {
            deserialize_previous::<Shape>(&serialize(shape).unwrap(), layout, &mut Vec::new())
                .map(|(shape, _)| shape)
        };
        let older = layout(&[("Shape", "Tuple"), ("Shape", "Struct")]);
        for shape in [Shape::Unit, Shape::Newtype(3)] {
            assert_eq!(read(older, &shape).unwrap(), shape);
        }
        for shape in [Shape::Tuple(1, true), Shape::Struct { corner: 'B' }] {
            assert!(matches!(read(older, &shape), Err(Error::Custom(_))));
        }
        // Absent variants must be the enum's last ones, in order.
        for misplaced in [
            layout(&[("Shape", "Newtype"), ("Shape", "Tuple")]),
            layout(&[("Shape", "Struct"), ("Shape", "Tuple")]),
        ] {
            assert!(matches!(
                read(misplaced, &Shape::Unit),
                Err(Error::Custom(_))
            ));
        }
    }

    #[test]
    fn a_widened_list_refuses_a_length_past_its_input() {
        #[derive(Deserialize)]
        #[allow(dead_code)]
        struct WideList {
            walls: Vec<u16>,
        }

        let layout = PreviousLayout {
            absent_fields: &[],
            common_absent_fields: &[],
            always_absent_fields: &[],
            absent_fills: &[],
            removed_fields: &[],
            widened_fields: &[("WideList", "walls")],
            absent_variants: &[],
            shifted_variants: &[],
        };
        let absurd = (isize::MAX as usize / 2 + 1) as u64;
        let mut bytes = absurd.to_le_bytes().to_vec();
        bytes.push(7);
        assert!(matches!(
            deserialize_previous::<WideList>(&bytes, layout, &mut Vec::new()),
            Err(Error::UnexpectedEnd)
        ));
    }
}
