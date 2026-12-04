//! Base64 decoder for IsoMapPack5 and other binary sections in RA2 .map files.
//!
//! The ordinary decoder validates padding length and skips ASCII whitespace.
//! Packed terrain and overlays use the game's four-character decoding pipe.
//!
//! ## Dependency rules
//! - Part of util/ — no dependencies on game modules.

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

/// Decode a base64 string to raw bytes.
///
/// Skips any whitespace/newline characters (map files store base64 data across
/// multiple numbered INI lines). Returns an error if invalid characters are found.
pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    base64_decode_chunks(&[input])
}

/// Decode Base64 text split across consecutive source chunks.
///
/// Map packs store 127-byte values in separate INI entries. Treating the
/// chunks as one byte stream preserves the native concatenation order without
/// allocating a joined copy first.
pub fn base64_decode_chunks(chunks: &[&str]) -> Result<Vec<u8>, String> {
    let input_len = chunks
        .iter()
        .fold(0_usize, |total, chunk| total.saturating_add(chunk.len()));
    let mut output: Vec<u8> = Vec::with_capacity(input_len.saturating_mul(3) / 4);
    let mut group = [0_u8; 4];
    let mut group_len = 0_usize;
    let mut padding: usize = 0;

    for chunk in chunks {
        for &byte in chunk.as_bytes() {
            if byte.is_ascii_whitespace() {
                continue;
            }
            if byte == b'=' {
                padding += 1;
                continue;
            }
            if padding > 0 {
                return Err("Invalid base64: data after padding".into());
            }
            let value = BASE64_DECODE[usize::from(byte)];
            if value == INVALID_BASE64 {
                return Err(format!("Invalid base64 character: {:?}", byte as char));
            }
            group[group_len] = value;
            group_len += 1;
            if group_len == 4 {
                let combined = (u32::from(group[0]) << 18)
                    | (u32::from(group[1]) << 12)
                    | (u32::from(group[2]) << 6)
                    | u32::from(group[3]);
                output.push((combined >> 16) as u8);
                output.push((combined >> 8) as u8);
                output.push(combined as u8);
                group_len = 0;
            }
        }
    }

    if !(group_len + padding).is_multiple_of(4) {
        return Err(format!(
            "Invalid base64: length {} (+ {} padding) is not a multiple of 4",
            group_len, padding
        ));
    }

    if group_len >= 2 {
        let combined = (u32::from(group[0]) << 18) | (u32::from(group[1]) << 12);
        output.push((combined >> 16) as u8);
    }
    if group_len == 3 {
        let combined =
            (u32::from(group[0]) << 18) | (u32::from(group[1]) << 12) | (u32::from(group[2]) << 6);
        output.push((combined >> 8) as u8);
    }

    // If there was padding, trim the extra bytes from the last full group.
    if group_len == 0 && padding > 0 {
        let trim: usize = output.len().saturating_sub(padding);
        output.truncate(trim);
    }

    Ok(output)
}

const INVALID_BASE64: u8 = u8::MAX;
const BASE64_DECODE: [u8; 256] = {
    let mut table = [INVALID_BASE64; 256];
    let mut index = 0;
    while index < 26 {
        table[b'A' as usize + index] = index as u8;
        table[b'a' as usize + index] = index as u8 + 26;
        index += 1;
    }
    index = 0;
    while index < 10 {
        table[b'0' as usize + index] = index as u8 + 52;
        index += 1;
    }
    table[b'+' as usize] = 62;
    table[b'/' as usize] = 63;
    table
};

fn sextet(ch: char) -> Option<u8> {
    let index = usize::try_from(u32::from(ch)).ok()?;
    BASE64_DECODE
        .get(index)
        .copied()
        .filter(|&value| value != INVALID_BASE64)
}

/// Base64Pipe::Put/Flush (0x42DDB0, 0x42DF40) pass four physical input
/// characters at a time to the decoder (0x42FE50), including a final short
/// group. An INI character represents one widened game byte. Within each
/// group '=' ends input and the lookup table skips non-alphabet characters.
pub(crate) fn packed_section_bytes(input: &str) -> impl Iterator<Item = u8> + '_ {
    let mut chars = input.chars();
    std::iter::from_fn(move || {
        let group = [
            Some(chars.next()?),
            chars.next(),
            chars.next(),
            chars.next(),
        ];
        let mut bits = 0u32;
        let mut count = 0;
        for ch in group.into_iter().flatten().take_while(|&ch| ch != '=') {
            if let Some(value) = sextet(ch) {
                bits |= u32::from(value) << (18 - 6 * count);
                count += 1;
            }
        }
        // At 0x42FF14 the first byte is unconditional, then another for
        // three source sextets and another for four.
        let bytes = [(bits >> 16) as u8, (bits >> 8) as u8, bits as u8];
        Some(
            bytes
                .into_iter()
                .take(1 + usize::from(count >= 3) + usize::from(count == 4)),
        )
    })
    .flatten()
}

/// Encode bytes as base64 with the standard alphabet and `=` padding, the
/// form [`base64_decode`] reads.
pub fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let combined = u32::from(group[0]) << 16
            | u32::from(*group.get(1).unwrap_or(&0)) << 8
            | u32::from(*group.get(2).unwrap_or(&0));
        for index in 0..4 {
            if index <= group.len() {
                out.push(ALPHABET[(combined >> (18 - 6 * index) & 0x3F) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn test_hello() {
        // "Hello" = SGVsbG8=
        assert_eq!(base64_decode("SGVsbG8=").unwrap(), b"Hello".to_vec());
    }

    #[test]
    fn test_whitespace_handling() {
        // Simulates how .map files split base64 across lines.
        let input = "SGVs\n  bG8=\n";
        assert_eq!(base64_decode(input).unwrap(), b"Hello".to_vec());
    }

    #[test]
    fn test_invalid_char() {
        assert!(base64_decode("SGVs!G8=").is_err());
    }

    #[test]
    fn test_binary_roundtrip() {
        // Verify decoding of known binary data.
        // [0x00, 0xFF, 0x80] = AP+A
        let result: Vec<u8> = base64_decode("AP+A").unwrap();
        assert_eq!(result, vec![0x00, 0xFF, 0x80]);
    }

    #[test]
    fn chunks_share_one_base64_stream_and_group_state() {
        assert_eq!(
            base64_decode_chunks(&["SG", "Vs", "bG8="]).unwrap(),
            b"Hello"
        );
        assert_eq!(
            base64_decode_chunks(&["SGVs\n", "  bG8=\n"]).unwrap(),
            b"Hello"
        );
    }
}
