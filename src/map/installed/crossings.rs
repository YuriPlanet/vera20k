// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The eight-player Arctic Circle variants use the installed YR scenario.
//! Only the five ice sheets and their immediate banks are authored
//! here. The starts, bridges, resources and objects come from the local map.

mod split;
mod tiles;

use crate::assets::asset_manager::AssetManager;
use crate::map::map_export::{self, ExportPreview};
use crate::map::map_file::{MapCell, MapFile, MapHeader};
use crate::map::preview::{DecodedPreview, decode_preview_image_from_ini};
use crate::rules::ini_parser::IniFile;
use crate::util::sha256::sha256_hex;
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

const ORIGINAL: &str = "XMP22S8.MAP";
// Coordinate edits are valid only for this layout. A mod or a different
// scenario under the same name must never receive them.
const ORIGINAL_SHA256: &str = "aa6c1300fc1eeec7e4e39157d7f064a59b7e209955125fe4045d1674f305f98e";

// The three flat colours written into generated Arctic Circle previews.
const ICE: [u8; 3] = [151, 178, 211];
const BANK: [u8; 3] = [181, 195, 212];
const EDGE: [u8; 3] = [87, 122, 164];

pub(super) enum Layout {
    Crossings,
    Split,
}

const CROSSINGS_NAME: &str = "[8] Arctic Circle - Ice Crossings";
const SPLIT_NAME: &str = "[8] Arctic Circle - Split Ice";

const ICE_RULES: &str = "\
Official=no
IceGrowthEnabled=yes
MinPlayer=2
MaxPlayer=8
MinPlayers=2
MaxPlayers=8
GameMode=standard

[Map]
VeraIce=yes

[General]
VeraIceRisk=yes
IceCrackingWeight=2.0
IceBreakingWeight=6.0

[AudioVisual]
IceGrowthRate=2.0825
IceSolidifyFrameTime=832
VeraThinIceFrames=625

[MTNK]
Weight=2.0
[HTNK]
Weight=4.0
[APOC]
Weight=5.0
";

pub(super) fn from_install(assets: &AssetManager, layout: Layout) -> Result<Option<Vec<u8>>> {
    let Some(original) = assets.local_ref_bounded(ORIGINAL, 512 * 1024)? else {
        return Ok(None);
    };
    if assets.from_encrypted_file(ORIGINAL) || sha256_hex(original.bytes) != ORIGINAL_SHA256 {
        return Ok(None);
    }
    let mut map = MapFile::from_bytes(original.bytes)?;
    let mut preview =
        decode_preview_image_from_ini(&map.ini)?.context("missing Arctic Circle preview")?;
    let (name, rows) = match layout {
        Layout::Crossings => (CROSSINGS_NAME, tiles::RUNS),
        Layout::Split => (SPLIT_NAME, split::RUNS),
    };
    let mut edits = BTreeMap::new();
    for &(x, y, row) in rows {
        for (dx, &tile) in row.iter().enumerate() {
            edits.insert((x + dx as u16, y), i32::from(tile));
        }
    }
    for cell in &mut map.cells {
        if let Some(tile) = edits.remove(&(cell.rx, cell.ry)) {
            cell.tile_index = tile;
            cell.sub_tile = 0;
            cell.legacy_ice_byte = u8::from(tile >= 4096 && tile % 64 < 16);
            paint_crossing(&mut preview, &map.header, cell);
        }
    }
    ensure!(edits.is_empty(), "Arctic Circle is missing crossing cells");
    let patch = IniFile::from_str(&format!("[Basic]\nName={name}\n{ICE_RULES}"));
    map.ini.merge_source_sections(&patch, true);
    let mut out = String::new();
    map_export::push_sections(
        &mut out,
        &map.ini,
        &["Digest", "IsoMapPack5", "Preview", "PreviewPack"],
    )?;
    map_export::push_cells(&mut out, &map.cells)?;
    map_export::push_preview(
        &mut out,
        ExportPreview {
            width: preview.width,
            height: preview.height,
            rgba: &preview.rgba,
        },
    )?;
    Ok(Some(out.into_bytes()))
}

/// The original preview interleaves two half-rows of the playable diamond
/// on each scan line. Recolour only the changed cells under the start markers.
fn paint_crossing(image: &mut DecodedPreview, map: &MapHeader, cell: &MapCell) {
    let (x, y) = (i32::from(cell.rx), i32::from(cell.ry));
    let col = x - y + map.width as i32 - 1 - 2 * map.local_left as i32;
    let row = (x + y - map.width as i32 - 1).div_euclid(2) - map.local_top as i32;
    if !(0..image.width as i32).contains(&col) || !(0..image.height as i32).contains(&row) {
        return;
    }
    let offset = 4 * (row as usize * image.width as usize + col as usize);
    let rgb = if cell.legacy_ice_byte != 0 {
        ICE
    } else if cell.tile_index == 713 {
        BANK
    } else {
        EDGE
    };
    image.rgba[offset..offset + 3].copy_from_slice(&rgb);
}

/// Shade the generated thumbnails on display, including earlier installed
/// copies. Other map artwork and the bytes stored in the map stay intact.
pub(crate) fn shade_preview(ini: &IniFile, image: &mut DecodedPreview) {
    if (image.width, image.height) != (300, 71) {
        return;
    }
    // Catalog headers can omit [Map]. Use the generated names and palette
    // so a custom snow map sharing these dimensions keeps its artwork.
    let name = ini.section_or_empty("Basic").read_name("Name", 64);
    if !matches!(name, Some(CROSSINGS_NAME | SPLIT_NAME)) {
        return;
    }
    let has = |rgb: [u8; 3]| image.rgba.chunks_exact(4).any(|p| p[..3] == rgb);
    if !has(ICE) || !has(BANK) || !has(EDGE) {
        return;
    }
    // The thumbnail has two half-rows per scan line. Let nearby snowy
    // banks soften the blue over several pixels, with a tighter water rim.
    let width = image.width as usize;
    let height = image.height as usize;
    let original = image.rgba.clone();
    for (i, pixel) in image.rgba.chunks_exact_mut(4).enumerate() {
        if pixel[..3] == EDGE {
            pixel[..3].copy_from_slice(&[53, 104, 149]);
        } else if pixel[..3] == ICE {
            let (x, y) = (i % width, i / width);
            let mut frost = 0.0_f32;
            for row in y.saturating_sub(2)..=(y + 2).min(height - 1) {
                for col in x.saturating_sub(4)..=(x + 4).min(width - 1) {
                    let offset = (row * width + col) * 4;
                    let nearby = &original[offset..offset + 3];
                    let distance = (x.abs_diff(col).pow(2) + 4 * y.abs_diff(row).pow(2)) as f32;
                    if nearby == BANK {
                        frost = frost.max(0.88 - distance * 0.044);
                    } else if nearby == EDGE {
                        frost = frost.max(0.85 - distance * 0.13);
                    }
                }
            }
            let (u, v) = (x as f32, y as f32);
            let deep = 0.26
                + 0.15 * libm::sinf(u * 0.19 + libm::sinf(v * 0.43))
                + 0.11 * libm::cosf(v * 0.67 - u * 0.14);
            let light = deep + (1.0 - deep) * frost;
            pixel[..3].copy_from_slice(&[
                (86.0 + 105.0 * light) as u8,
                (152.0 + 68.0 * light) as u8,
                (192.0 + 39.0 * light) as u8,
            ]);
        }
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn the_menu_frosts_ice_near_banks_only_in_generated_thumbnails() {
        let mut image = DecodedPreview {
            width: 300,
            height: 71,
            rgba: [0, 0, 0, 255].repeat(300 * 71),
        };
        for (index, color) in [(0, BANK), (1, ICE), (2, ICE), (299, EDGE)] {
            image.rgba[index * 4..index * 4 + 3].copy_from_slice(&color);
        }
        let original = image.rgba.clone();
        let custom = IniFile::from_str("[Basic]\nName=Custom\n[Map]\nTheater=SNOW\nVeraIce=yes\n");
        shade_preview(&custom, &mut image);
        assert_eq!(image.rgba, original);

        // The online catalog can omit [Map] from its preview header.
        let catalog = IniFile::from_str(&format!("[Basic]\nName={SPLIT_NAME}\n"));
        shade_preview(&catalog, &mut image);
        assert_eq!(image.rgba[..4], original[..4]);
        assert!(image.rgba[4] > image.rgba[8]);
        assert_eq!(image.rgba[7], 255);
        assert_eq!(&image.rgba[299 * 4..300 * 4], &[53, 104, 149, 255]);
        assert_eq!(image.rgba[300 * 4..], original[300 * 4..]);
    }
}
