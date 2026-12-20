// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Deterministic integer inference ([RFC 0003](../../../docs/en/rfcs/0003-deterministic-integer-inference.md)).
//!
//! A model is a closed graph of integer operators over `i8`/`i16` tensors.
//! [`Model::new`] checks every bound the operators rely on, so that a
//! checked model's result is a pure function of its input, identical on
//! every platform and in every order of evaluation: no step can overflow,
//! divide by zero or shift by the operand width. The kernels here are the
//! scalar reference; any faster implementation must give the same bytes.
//!
//! The crate is `no_std` and uses no floating point, so the native engine
//! and the browser build run the same source.

#![no_std]

extern crate alloc;

pub mod arith;
mod graph;
pub mod package;

pub use arith::{Requant, div_trunc, isqrt, requant, saturate, saturation};
pub use graph::{
    BatchMatMul, Embedding, LayerNorm, Linear, MaskedSum, Model, ModelError, Op, ProofItem,
    Refusal, Softmax, Value, key,
};
pub use package::{MAX_PACKAGE_BYTES, Package, PackageError};

/// An element type (RFC 0003 section 4.1), coded by its width in bits.
/// Values are stored little endian.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Dtype {
    I8 = 8,
    I16 = 16,
    /// Only the output of a logits head that skips rescaling.
    I32 = 32,
}

impl Dtype {
    /// The type `bits` wide.
    pub const fn from_bits(bits: u8) -> Option<Self> {
        match bits {
            8 => Some(Self::I8),
            16 => Some(Self::I16),
            32 => Some(Self::I32),
            _ => None,
        }
    }

    /// Width in bits.
    pub const fn bits(self) -> u8 {
        self as u8
    }

    /// Bytes per element.
    pub const fn size(self) -> usize {
        match self {
            Self::I8 => 1,
            Self::I16 => 2,
            Self::I32 => 4,
        }
    }

    /// The largest magnitude an input of this type can hold (`A_max`): the
    /// full signed range, 128 or 32768, so `-128` and `-32768` are valid
    /// inputs.
    pub const fn magnitude(self) -> u64 {
        match self {
            Self::I8 => 128,
            Self::I16 => 32_768,
            Self::I32 => 1 << 31,
        }
    }

    /// Reads element `index` of `bytes`.
    pub(crate) fn read(self, bytes: &[u8], index: usize) -> i32 {
        let at = index * self.size();
        match self {
            Self::I8 => i32::from(bytes[at] as i8),
            Self::I16 => i32::from(i16::from_le_bytes([bytes[at], bytes[at + 1]])),
            Self::I32 => {
                i32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
            }
        }
    }

    /// Appends `value`, which fits this type, to `out`.
    pub(crate) fn write(self, value: i32, out: &mut alloc::vec::Vec<u8>) {
        match self {
            Self::I8 => out.push(value as i8 as u8),
            Self::I16 => out.extend_from_slice(&(value as i16).to_le_bytes()),
            Self::I32 => out.extend_from_slice(&value.to_le_bytes()),
        }
    }
}

#[cfg(test)]
mod package_tests;
#[cfg(test)]
mod reference_tests;
#[cfg(test)]
mod tests;
