//! Fast map preview helpers:
//! - Downscales cached 1600px HD PNGs into lightweight ~520px thumbnails for Collection grids
//! - Decodes built-in RA2/YR `[Preview]` + `[PreviewPack]` (Base64 + chunked LZO1X RGB)
//!   as an instant 0ms fallback before `vera20k --map-picture` finishes rendering HD
//! - Reuses existing VERA20k in-game `MapPreviews/<generation>/<sha256>.png` renders when present

use base64::Engine as _;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

pub const THUMB_MAX_WIDTH: u32 = 520;
pub const THUMB_MAX_HEIGHT: u32 = 360;

/// Ceiling matching VERA20k's `MAX_PREVIEW_SIDE` so malformed maps never allocate huge buffers.
const MAX_PREVIEW_SIDE: u32 = 2048;

/// Encodes 8-bit RGB pixels into a compact PNG byte vector.
pub fn encode_rgb_png(width: u32, height: u32, rgb: &[u8]) -> Result<Vec<u8>, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(3))
        .ok_or_else(|| "PNG dimensions overflow".to_string())?;
    if width == 0 || height == 0 || rgb.len() != expected {
        return Err(format!(
            "Invalid RGB buffer size {} for {}x{}",
            rgb.len(),
            width,
            height
        ));
    }

    let mut out = Vec::with_capacity(expected / 4 + 256);
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG header encode failed: {e}"))?;
        writer
            .write_image_data(rgb)
            .map_err(|e| format!("PNG pixel encode failed: {e}"))?;
    }
    Ok(out)
}

const MAX_THUMBNAIL_INPUT_SIDE: u32 = 8192;
const MAX_THUMBNAIL_INPUT_BYTES: usize = 64 * 1024 * 1024;

/// Decodes an arbitrary PNG and downscales it with box-area averaging to fit `(max_w, max_h)`.
pub fn make_png_thumbnail(png_bytes: &[u8], max_w: u32, max_h: u32) -> Result<Vec<u8>, String> {
    if max_w == 0 || max_h == 0 {
        return Err("Thumbnail max dimensions must be non-zero".to_string());
    }
    let mut decoder = png::Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("PNG decode header failed: {e}"))?;
    {
        let hdr = reader.info();
        if hdr.width == 0
            || hdr.height == 0
            || hdr.width > MAX_THUMBNAIL_INPUT_SIDE
            || hdr.height > MAX_THUMBNAIL_INPUT_SIDE
        {
            return Err(format!(
                "PNG dimensions {}x{} exceed thumbnail bounds",
                hdr.width, hdr.height
            ));
        }
    }
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| "PNG buffer size overflow".to_string())?;
    if buf_size > MAX_THUMBNAIL_INPUT_BYTES {
        return Err(format!(
            "PNG decoded buffer size {buf_size} exceeds safety ceiling"
        ));
    }
    let mut buf = vec![0u8; buf_size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("PNG decode frame failed: {e}"))?;
    let src_w = info.width;
    let src_h = info.height;
    if src_w == 0 || src_h == 0 {
        return Err("PNG has zero dimensions".to_string());
    }

    // If already compact and within bounds, keep original bytes untouched.
    if src_w <= max_w && src_h <= max_h && png_bytes.len() <= 260_000 {
        return Ok(png_bytes.to_vec());
    }

    let pixels = &buf[..info.buffer_size()];
    let src_rgb = to_rgb_buffer(pixels, info.color_type, src_w, src_h)?;

    let (dst_w, dst_h) = if src_w <= max_w && src_h <= max_h {
        (src_w, src_h)
    } else {
        let scale = (max_w as f64 / src_w as f64).min(max_h as f64 / src_h as f64);
        (
            ((src_w as f64 * scale).round() as u32).clamp(1, max_w),
            ((src_h as f64 * scale).round() as u32).clamp(1, max_h),
        )
    };

    if dst_w == src_w && dst_h == src_h {
        return encode_rgb_png(src_w, src_h, &src_rgb);
    }

    let dst_rgb = box_downsample_rgb(&src_rgb, src_w, src_h, dst_w, dst_h);
    encode_rgb_png(dst_w, dst_h, &dst_rgb)
}

fn to_rgb_buffer(
    pixels: &[u8],
    color_type: png::ColorType,
    w: u32,
    h: u32,
) -> Result<Vec<u8>, String> {
    let pixel_count = (w as usize)
        .checked_mul(h as usize)
        .ok_or_else(|| "Image pixel count overflow".to_string())?;
    match color_type {
        png::ColorType::Rgb => {
            if pixels.len() < pixel_count * 3 {
                return Err("Truncated RGB PNG buffer".to_string());
            }
            Ok(pixels[..pixel_count * 3].to_vec())
        }
        png::ColorType::Rgba => {
            if pixels.len() < pixel_count * 4 {
                return Err("Truncated RGBA PNG buffer".to_string());
            }
            let mut rgb = Vec::with_capacity(pixel_count * 3);
            for px in pixels[..pixel_count * 4].chunks_exact(4) {
                let a = px[3] as u32;
                if a == 255 {
                    rgb.extend_from_slice(&[px[0], px[1], px[2]]);
                } else {
                    // Composite over dark orbital background #030812
                    let inv = 255 - a;
                    rgb.push(((px[0] as u32 * a + 3 * inv + 127) / 255) as u8);
                    rgb.push(((px[1] as u32 * a + 8 * inv + 127) / 255) as u8);
                    rgb.push(((px[2] as u32 * a + 18 * inv + 127) / 255) as u8);
                }
            }
            Ok(rgb)
        }
        png::ColorType::Grayscale => {
            if pixels.len() < pixel_count {
                return Err("Truncated grayscale PNG buffer".to_string());
            }
            let mut rgb = Vec::with_capacity(pixel_count * 3);
            for &g in &pixels[..pixel_count] {
                rgb.extend_from_slice(&[g, g, g]);
            }
            Ok(rgb)
        }
        png::ColorType::GrayscaleAlpha => {
            if pixels.len() < pixel_count * 2 {
                return Err("Truncated grayscale-alpha PNG buffer".to_string());
            }
            let mut rgb = Vec::with_capacity(pixel_count * 3);
            for px in pixels[..pixel_count * 2].chunks_exact(2) {
                let g = px[0] as u32;
                let a = px[1] as u32;
                let inv = 255 - a;
                rgb.push(((g * a + 3 * inv + 127) / 255) as u8);
                rgb.push(((g * a + 8 * inv + 127) / 255) as u8);
                rgb.push(((g * a + 18 * inv + 127) / 255) as u8);
            }
            Ok(rgb)
        }
        other => Err(format!("Unsupported PNG color type after EXPAND: {other:?}")),
    }
}

/// Area/box average downsampler that preserves crisp detail on dense isometric map terrain.
fn box_downsample_rgb(src: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let mut dst = vec![0u8; dw * dh * 3];

    for dy in 0..dh {
        let sy0 = (dy * sh) / dh;
        let sy1 = (((dy + 1) * sh) / dh).max(sy0 + 1).min(sh);
        for dx in 0..dw {
            let sx0 = (dx * sw) / dw;
            let sx1 = (((dx + 1) * sw) / dw).max(sx0 + 1).min(sw);
            let mut r_sum: u64 = 0;
            let mut g_sum: u64 = 0;
            let mut b_sum: u64 = 0;
            let mut count: u64 = 0;
            for sy in sy0..sy1 {
                let row_off = sy * sw * 3;
                for sx in sx0..sx1 {
                    let idx = row_off + sx * 3;
                    r_sum += src[idx] as u64;
                    g_sum += src[idx + 1] as u64;
                    b_sum += src[idx + 2] as u64;
                    count += 1;
                }
            }
            let out_idx = (dy * dw + dx) * 3;
            let half = count / 2;
            dst[out_idx] = ((r_sum + half) / count) as u8;
            dst[out_idx + 1] = ((g_sum + half) / count) as u8;
            dst[out_idx + 2] = ((b_sum + half) / count) as u8;
        }
    }
    dst
}

/// Loads `thumb_path` if cached, otherwise generates it atomically from `png_path`.
pub fn ensure_cached_thumbnail(png_path: &Path, thumb_path: &Path) -> Result<Vec<u8>, String> {
    if thumb_path.is_file() {
        if let Ok(bytes) = fs::read(thumb_path) {
            if !bytes.is_empty() {
                return Ok(bytes);
            }
        }
    }
    let png_bytes = fs::read(png_path).map_err(|e| format!("Failed to read HD PNG: {e}"))?;
    let thumb_bytes = make_png_thumbnail(&png_bytes, THUMB_MAX_WIDTH, THUMB_MAX_HEIGHT)?;
    write_file_atomic(thumb_path, &thumb_bytes);
    Ok(thumb_bytes)
}

pub fn write_file_atomic(dest: &Path, bytes: &[u8]) {
    if let Some(parent) = dest.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let file_name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("preview");
    let tmp = dest.with_file_name(format!(
        "{file_name}.{}.{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0)
    ));
    if fs::write(&tmp, bytes).is_ok() {
        if fs::rename(&tmp, dest).is_err() {
            #[cfg(windows)]
            {
                let _ = fs::remove_file(dest);
                if fs::rename(&tmp, dest).is_ok() {
                    return;
                }
            }
            let _ = fs::remove_file(&tmp);
        }
    }
}

/// Looks for an already-rendered HD PNG in VERA20k's own `MapPreviews/<generation>/<sha256>.png`.
pub fn find_vera_engine_cached_preview(vera_previews_dir: &Path, sha256: &str) -> Option<PathBuf> {
    let target = format!("{sha256}.png");
    let direct = vera_previews_dir.join(&target);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = fs::read_dir(vera_previews_dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let candidate = p.join(&target);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Decodes a map's built-in `[Preview]` + `[PreviewPack]` (Base64 + chunked LZO1X RGB) into PNG bytes.
/// Returns `None` gracefully for maps without a preview pack or with malformed data.
pub fn decode_map_preview_pack_png(map_bytes: &[u8]) -> Option<Vec<u8>> {
    let mut section = String::new();
    let mut size: Option<(u32, u32)> = None;
    let mut pack_chunks: Vec<String> = Vec::new();

    for raw_line in map_bytes.split(|&b| b == b'\n') {
        let line = String::from_utf8_lossy(raw_line);
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.split(';').next().unwrap_or("").trim();
        if section == "preview" && key.eq_ignore_ascii_case("Size") {
            let parts: Vec<i32> = val
                .split(',')
                .filter_map(|p| p.trim().parse::<i32>().ok())
                .collect();
            if parts.len() >= 4 {
                let w = u32::try_from(parts[2]).ok()?;
                let h = u32::try_from(parts[3]).ok()?;
                if (2..=MAX_PREVIEW_SIDE).contains(&w) && (2..=MAX_PREVIEW_SIDE).contains(&h) {
                    size = Some((w, h));
                }
            }
        } else if section == "previewpack" && !val.is_empty() {
            pack_chunks.push(val.to_string());
        }
    }

    let (width, height) = size?;
    if pack_chunks.is_empty() {
        return None;
    }

    let expected_rgb = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(3)?;

    let mut clean_b64 = String::new();
    for chunk in &pack_chunks {
        for ch in chunk.chars() {
            if !ch.is_ascii_whitespace() {
                clean_b64.push(ch);
            }
        }
    }
    if clean_b64.is_empty() {
        return None;
    }

    let compressed = base64::engine::general_purpose::STANDARD
        .decode(&clean_b64)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(clean_b64.trim_end_matches('=')))
        .ok()?;

    let rgb = decompress_lzo_chunks(&compressed, expected_rgb).ok()?;
    if rgb.len() != expected_rgb {
        return None;
    }

    encode_rgb_png(width, height, &rgb).ok()
}

// --- Safe, panic-free LZO1X chunk decompressor (matches VERA20k's `src/util/lzo.rs`) ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LzoError {
    InputTruncated,
    OutputOverflow,
    InvalidBackRef,
}

fn read_byte(src: &[u8], pos: &mut usize) -> Result<u8, LzoError> {
    if *pos >= src.len() {
        return Err(LzoError::InputTruncated);
    }
    let b = src[*pos];
    *pos += 1;
    Ok(b)
}

fn read_u16_le(src: &[u8], pos: &mut usize) -> Result<u16, LzoError> {
    if *pos + 2 > src.len() {
        return Err(LzoError::InputTruncated);
    }
    let val = u16::from_le_bytes([src[*pos], src[*pos + 1]]);
    *pos += 2;
    Ok(val)
}

fn read_vle(src: &[u8], pos: &mut usize, max_extra: usize) -> Result<usize, LzoError> {
    let mut extra: usize = 0;
    loop {
        let b = read_byte(src, pos)?;
        if b != 0 {
            return extra
                .checked_add(b as usize)
                .filter(|&v| v <= max_extra)
                .ok_or(LzoError::OutputOverflow);
        }
        extra = extra
            .checked_add(255)
            .filter(|&v| v <= max_extra)
            .ok_or(LzoError::OutputOverflow)?;
    }
}

fn copy_literals(
    src: &[u8],
    ip: &mut usize,
    dst: &mut [u8],
    op: &mut usize,
    count: usize,
) -> Result<(), LzoError> {
    let src_end = ip.checked_add(count).ok_or(LzoError::InputTruncated)?;
    let dst_end = op.checked_add(count).ok_or(LzoError::OutputOverflow)?;
    if src_end > src.len() {
        return Err(LzoError::InputTruncated);
    }
    if dst_end > dst.len() {
        return Err(LzoError::OutputOverflow);
    }
    dst[*op..dst_end].copy_from_slice(&src[*ip..src_end]);
    *ip = src_end;
    *op = dst_end;
    Ok(())
}

fn copy_match(dst: &mut [u8], op: usize, distance: usize, count: usize) -> Result<(), LzoError> {
    if distance == 0 || distance > op {
        return Err(LzoError::InvalidBackRef);
    }
    let dst_end = op.checked_add(count).ok_or(LzoError::OutputOverflow)?;
    if dst_end > dst.len() {
        return Err(LzoError::OutputOverflow);
    }
    let src_start = op - distance;
    for i in 0..count {
        dst[op + i] = dst[src_start + i];
    }
    Ok(())
}

fn lzo1x_decompress(src: &[u8], dst: &mut [u8]) -> Result<usize, LzoError> {
    let mut ip: usize = 0;
    let mut op: usize = 0;
    let max_vle = dst.len();

    if src.is_empty() {
        return Ok(0);
    }

    let mut cmd = read_byte(src, &mut ip)?;
    let mut state: usize;

    if cmd > 17 {
        let count = (cmd - 17) as usize;
        copy_literals(src, &mut ip, dst, &mut op, count)?;
        if count < 4 {
            state = count;
            cmd = read_byte(src, &mut ip)?;
        } else {
            state = 4;
            cmd = read_byte(src, &mut ip)?;
            if cmd < 16 {
                let dist =
                    ((cmd >> 2) as usize) + ((read_byte(src, &mut ip)? as usize) << 2) + 2049;
                copy_match(dst, op, dist, 3)?;
                op += 3;
                state = (cmd & 3) as usize;
                if state > 0 {
                    copy_literals(src, &mut ip, dst, &mut op, state)?;
                }
                cmd = read_byte(src, &mut ip)?;
            }
        }
    } else {
        state = 0;
    }

    loop {
        if cmd < 16 {
            if state == 0 {
                let mut length = cmd as usize;
                if length == 0 {
                    length = 15 + read_vle(src, &mut ip, max_vle)?;
                }
                length = length.checked_add(3).ok_or(LzoError::OutputOverflow)?;
                copy_literals(src, &mut ip, dst, &mut op, length)?;
                cmd = read_byte(src, &mut ip)?;
                if cmd < 16 {
                    let dist =
                        ((cmd >> 2) as usize) + ((read_byte(src, &mut ip)? as usize) << 2) + 2049;
                    copy_match(dst, op, dist, 3)?;
                    op += 3;
                    state = (cmd & 3) as usize;
                    if state > 0 {
                        copy_literals(src, &mut ip, dst, &mut op, state)?;
                    }
                    cmd = read_byte(src, &mut ip)?;
                    continue;
                }
            } else {
                let dist = ((cmd >> 2) as usize) + ((read_byte(src, &mut ip)? as usize) << 2) + 1;
                copy_match(dst, op, dist, 2)?;
                op += 2;
                state = (cmd & 3) as usize;
                if state > 0 {
                    copy_literals(src, &mut ip, dst, &mut op, state)?;
                }
                cmd = read_byte(src, &mut ip)?;
                continue;
            }
        }

        let (match_len, dist): (usize, usize);

        if cmd >= 64 {
            let len_part = (cmd >> 5) as usize;
            let dist_lo = ((cmd >> 2) & 7) as usize;
            let dist_hi = read_byte(src, &mut ip)? as usize;
            dist = (dist_hi << 3) + dist_lo + 1;
            match_len = len_part + 1;
        } else if cmd >= 32 {
            let mut length = (cmd & 31) as usize;
            if length == 0 {
                length = 31 + read_vle(src, &mut ip, max_vle)?;
            }
            match_len = length.checked_add(2).ok_or(LzoError::OutputOverflow)?;
            let word = read_u16_le(src, &mut ip)?;
            dist = ((word >> 2) as usize) + 1;
            state = (word & 3) as usize;
            copy_match(dst, op, dist, match_len)?;
            op += match_len;
            if state > 0 {
                copy_literals(src, &mut ip, dst, &mut op, state)?;
            }
            cmd = read_byte(src, &mut ip)?;
            continue;
        } else {
            let mut length = (cmd & 7) as usize;
            if length == 0 {
                length = 7 + read_vle(src, &mut ip, max_vle)?;
            }
            match_len = length.checked_add(2).ok_or(LzoError::OutputOverflow)?;
            let high_dist = ((cmd as usize) & 8) << 11;
            let word = read_u16_le(src, &mut ip)?;
            let low_dist = (word >> 2) as usize;
            if high_dist == 0 && low_dist == 0 {
                return Ok(op);
            }
            dist = high_dist + low_dist + 16384;
            state = (word & 3) as usize;
            copy_match(dst, op, dist, match_len)?;
            op += match_len;
            if state > 0 {
                copy_literals(src, &mut ip, dst, &mut op, state)?;
            }
            cmd = read_byte(src, &mut ip)?;
            continue;
        }

        state = (cmd & 3) as usize;
        copy_match(dst, op, dist, match_len)?;
        op += match_len;
        if state > 0 {
            copy_literals(src, &mut ip, dst, &mut op, state)?;
        }
        cmd = read_byte(src, &mut ip)?;
    }
}

fn decompress_lzo_chunks(data: &[u8], maximum_output: usize) -> Result<Vec<u8>, LzoError> {
    let mut output: Vec<u8> = Vec::new();
    let mut pos: usize = 0;

    while pos + 4 <= data.len() {
        let src_len = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        let dst_len = u16::from_le_bytes([data[pos + 2], data[pos + 3]]) as usize;
        pos += 4;

        if src_len == 0 && dst_len == 0 {
            break;
        }
        if pos + src_len > data.len() {
            return Err(LzoError::InputTruncated);
        }

        let start = output.len();
        let end = start
            .checked_add(dst_len)
            .filter(|&end| end <= maximum_output)
            .ok_or(LzoError::OutputOverflow)?;
        output
            .try_reserve_exact(dst_len)
            .map_err(|_| LzoError::OutputOverflow)?;
        output.resize(end, 0);
        let written = lzo1x_decompress(&data[pos..pos + src_len], &mut output[start..end])?;
        output.truncate(start + written);
        pos += src_len;
    }

    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn make_png_thumbnail_downscales_and_preserves_aspect_ratio() {
        // Create a 1200x800 gradient RGB image and encode as full PNG.
        let (w, h) = (1200u32, 800u32);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                rgb.push(((x * 255) / w) as u8);
                rgb.push(((y * 255) / h) as u8);
                rgb.push(96);
            }
        }
        let full_png = encode_rgb_png(w, h, &rgb).unwrap();
        let thumb_png = make_png_thumbnail(&full_png, THUMB_MAX_WIDTH, THUMB_MAX_HEIGHT).unwrap();

        let decoder = png::Decoder::new(Cursor::new(&thumb_png));
        let reader = decoder.read_info().unwrap();
        let info = reader.info();
        assert_eq!(info.width, 520);
        assert_eq!(info.height, 347);
        assert!(thumb_png.len() < full_png.len());
    }

    #[test]
    fn decode_map_preview_pack_decodes_valid_lzo_pack_and_rejects_corrupt_input() {
        // 2x2 RGB pixels: 12 bytes
        let rgb: [u8; 12] = [
            255, 0, 0, // red
            0, 255, 0, // green
            0, 0, 255, // blue
            200, 200, 50, // yellow
        ];
        // LZO1X single literal-run stream: cmd = 17 + 12 = 29, 12 literal bytes, EOS = [0x11, 0x00, 0x00]
        let mut lzo_stream = Vec::new();
        lzo_stream.push(17 + 12);
        lzo_stream.extend_from_slice(&rgb);
        lzo_stream.extend_from_slice(&[0x11, 0x00, 0x00]);

        // Frame chunk: [u16 src_len][u16 dst_len][stream]
        let mut framed = Vec::new();
        framed.extend_from_slice(&(lzo_stream.len() as u16).to_le_bytes());
        framed.extend_from_slice(&(rgb.len() as u16).to_le_bytes());
        framed.extend_from_slice(&lzo_stream);

        let b64 = base64::engine::general_purpose::STANDARD.encode(&framed);
        let map_ini = format!(
            "[Basic]\nName=Mini Test\n[Preview]\nSize=0,0,2,2\n[PreviewPack]\n1={}\n2={}\n",
            &b64[..b64.len() / 2],
            &b64[b64.len() / 2..]
        );

        let png_bytes = decode_map_preview_pack_png(map_ini.as_bytes()).expect("should decode");
        let decoder = png::Decoder::new(Cursor::new(&png_bytes));
        let mut reader = decoder.read_info().unwrap();
        let mut out = vec![0u8; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut out).unwrap();
        assert_eq!(info.width, 2);
        assert_eq!(info.height, 2);
        assert_eq!(&out[..12], &rgb);

        // Corrupt/oversized/dummy 1x1 inputs must gracefully return None without panicking.
        assert!(decode_map_preview_pack_png(b"[Preview]\nSize=0,0,9999,9999\n[PreviewPack]\n1=AAAA\n").is_none());
        assert!(decode_map_preview_pack_png(b"[Preview]\nSize=0,0,1,1\n[PreviewPack]\n1=AAAA\n").is_none());
        assert!(decode_map_preview_pack_png(b"[Preview]\nSize=0,0,2,2\n[PreviewPack]\n1=!!!notbase64!!!\n").is_none());
        assert!(decode_map_preview_pack_png(b"[Basic]\nName=NoPreview\n").is_none());
    }

    #[test]
    fn make_png_thumbnail_rejects_oversized_png_dimensions_before_allocating() {
        // Build a tiny crafted PNG header declaring 65000x65000 RGB (would be ~12.6 GB uncompressed)
        let mut fake = Vec::new();
        fake.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]); // PNG signature
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(b"IHDR");
        ihdr.extend_from_slice(&65000u32.to_be_bytes());
        ihdr.extend_from_slice(&65000u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
        let crc = crc32_ieee(&ihdr);
        fake.extend_from_slice(&13u32.to_be_bytes());
        fake.extend_from_slice(&ihdr);
        fake.extend_from_slice(&crc.to_be_bytes());
        // Include an empty IDAT chunk so `png::Decoder::read_info` completes header parsing
        // and exercises our pre-allocation dimension/buffer ceiling check.
        let idat_crc = crc32_ieee(b"IDAT");
        fake.extend_from_slice(&0u32.to_be_bytes());
        fake.extend_from_slice(b"IDAT");
        fake.extend_from_slice(&idat_crc.to_be_bytes());
        let err = make_png_thumbnail(&fake, THUMB_MAX_WIDTH, THUMB_MAX_HEIGHT).unwrap_err();
        assert!(
            err.contains("exceed thumbnail bounds") || err.contains("safety ceiling"),
            "unexpected error: {err}"
        );
    }

    fn crc32_ieee(bytes: &[u8]) -> u32 {
        let mut crc: u32 = 0xffff_ffff;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
}
