//! Lowercase SHA-256 text shared by the engine and the host build scripts.

use std::fmt::Write as _;

pub fn digest_hex(digest: [u8; 32]) -> String {
    let mut output = String::with_capacity(64);
    for byte in digest {
        write!(&mut output, "{byte:02x}").expect("writing into String cannot fail");
    }
    output
}
