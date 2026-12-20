// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Pure data types and constants for `vera.vars`, `vera.actions`, `vera.notify`
//! and `vera.delivery` custom sections (RFC 0001).

/// The custom sections' names.
pub const VARS: &str = "vera.vars";
pub const ACTIONS: &str = "vera.actions";
pub const DELIVERY: &str = "vera.delivery";
pub const NOTIFY: &str = "vera.notify";
/// The models a `vera:sim@1.1` module evaluates (RFC 0003 section 3).
pub const MODELS: &str = "vera.models";

/// Models one module may declare.
pub const MAX_MODELS: usize = 8;
/// Longest model name, in bytes: what a launch's binding admits.
pub const MAX_MODEL_NAME: usize = 64;

/// The type and length of a model's request row or of one of its outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModelTensor {
    /// Element width: 8 or 16, or 32 for an output that is an `i32` head.
    pub bits: u8,
    pub len: u32,
}

/// Outputs one model may have.
pub const MAX_MODEL_OUTPUTS: usize = 256;

/// One `vera.models` entry: the structural interface a module was built
/// for. The launch binds a package to it by `name`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModelDecl {
    /// ASCII, compared case-insensitively.
    pub name: String,
    pub package_format: u16,
    pub contract: u16,
    pub input: ModelTensor,
    /// A response row holds these one after another.
    pub outputs: Vec<ModelTensor>,
    /// An optional model may be left unbound: its imports answer
    /// `NotFound`. A required one refuses a match that does not bind it.
    pub optional: bool,
}

/// Variables one module may declare (open question 7).
pub const MAX_VARS: usize = 4096;

/// Notifications one module may declare, as for `vera.actions` (RFC 15.4).
pub const MAX_NOTIFY_NAMES: usize = 4096;

/// A variable's scope (appendix 8.3 `Scope`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VarScope {
    Global,
    House,
    Object,
}

/// Which clients may read a variable (appendix 8.3 `Visibility`). Only the
/// client world reads it; the simulation sees every variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Visibility {
    Private,
    Allies,
    /// Object scope only.
    InSight,
    Public,
}

/// One declared variable.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VarDecl {
    /// ASCII, compared case-insensitively.
    pub name: String,
    pub scope: VarScope,
    pub visibility: Visibility,
    pub default: i64,
}

/// Where `on_events` batches are written in module memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delivery {
    pub offset: u32,
    pub bytes: u32,
}

/// A notification name's ID (RFC 0001 section 10, appendix 8.1 `Notify`):
/// the 32-bit FNV-1a hash of its UTF-8 bytes with ASCII `A`..`Z` folded to
/// lowercase (nothing else folded), as the bits of an `i32`. The same on
/// every machine and in both worlds. A name hashing to −1 cannot be
/// declared (`Sections::read` rejects it).
pub fn notify_id(name: &str) -> i32 {
    name.bytes()
        .map(|b| b.to_ascii_lowercase())
        .fold(0x811C_9DC5u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        }) as i32
}

/// The first pair of different names in `a` and `b` (ASCII
/// case-insensitive) with the same ID: RFC 0001 section 3, step 7. A name
/// both declare is the same notification and no collision.
pub fn notify_collision<'a>(
    a: &'a [(String, i32)],
    b: &'a [(String, i32)],
) -> Option<(&'a str, &'a str)> {
    a.iter().find_map(|(name, id)| {
        b.iter()
            .find(|(other, other_id)| other_id == id && !other.eq_ignore_ascii_case(name))
            .map(|(other, _)| (name.as_str(), other.as_str()))
    })
}
