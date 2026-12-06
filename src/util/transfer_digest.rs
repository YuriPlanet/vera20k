/// VERA transfer identity is the exact consumed file, not the native [Digest]
/// text (which can be absent or shared by different files).
pub fn valid_source_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
