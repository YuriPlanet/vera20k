//! Corrections to gameplay terrain. Raw asset inspection still decodes the
//! original file, and neither the source bytes nor the map are rewritten.

use crate::assets::error::AssetError;
use crate::assets::tmp_file::TmpFile;
use crate::util::sha256::sha256_hex;

/// The NEWURBAN paved roads in ra2md.mix/isoubn.mix have slopes 1,1,3,3.
/// Like their URBAN counterparts, the two 3x1 road templates slope along Y.
/// All three subtiles should rise (2) or fall (4) as Y increases.
/// `original` keeps the file's slopes, as the original plays them.
pub(super) fn parse_terrain_tmp(
    filename: &str,
    bytes: &[u8],
    original: bool,
) -> Result<TmpFile, AssetError> {
    let mut tmp = TmpFile::from_bytes(bytes)?;
    if original {
        return Ok(tmp);
    }
    let (digest, slope) = if filename.eq_ignore_ascii_case("prslpe02.ubn") {
        (
            "21eeae854209c590cba6666266e29cb7fd7fb6c7daa6a4912d57834678a3935e",
            2,
        )
    } else if filename.eq_ignore_ascii_case("prslpe04.ubn") {
        (
            "a404057f85a22a62d2dcc6bbe44b8a26cd2b966ed7bb620d850e429d37c731f1",
            4,
        )
    } else {
        return Ok(tmp);
    };
    // Mods can replace the same names with different geometry.
    if sha256_hex(bytes) == digest {
        for tile in tmp.tiles.iter_mut().flatten() {
            tile.ramp_type = slope;
        }
    }
    Ok(tmp)
}
