// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The eight-player Arctic Circle variant is built from the installed YR
//! scenario. Only the five ice sheets and their immediate banks are authored
//! here. The starts, bridges, resources and objects come from the local map.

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

const ICE_RULES: &str = "\
[Basic]
Name=[8] Arctic Circle - Ice Crossings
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

pub(super) fn from_install(assets: &AssetManager) -> Result<Option<Vec<u8>>> {
    let Some(original) = assets.local_ref_bounded(ORIGINAL, 512 * 1024)? else {
        return Ok(None);
    };
    if assets.from_encrypted_file(ORIGINAL) || sha256_hex(original.bytes) != ORIGINAL_SHA256 {
        return Ok(None);
    }
    let mut map = MapFile::from_bytes(original.bytes)?;
    let mut preview =
        decode_preview_image_from_ini(&map.ini)?.context("missing Arctic Circle preview")?;
    let mut edits = BTreeMap::new();
    for &(x, y, row) in tiles::RUNS {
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
    map.ini
        .merge_source_sections(&IniFile::from_str(ICE_RULES), true);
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
        [151, 178, 211]
    } else if cell.tile_index == 713 {
        [181, 195, 212]
    } else {
        [87, 122, 164]
    };
    image.rgba[offset..offset + 3].copy_from_slice(&rgb);
}
