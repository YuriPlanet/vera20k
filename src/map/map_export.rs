//! VERA extension: write a generated map as a multiplayer `.map` text
//! (`.map` on disk), in the sections [`crate::map::map_file::MapFile`]
//! parses back: `[Basic]`, `[Map]`, the map's own INI sections (lighting),
//! `[Waypoints]`, `[Terrain]`, the object lists, the three packs and an
//! optional `[Preview]` thumbnail.
//!
//! RESIDUAL: gamemd's own writer, `Save_Scenario_Map_File` 0x00687CE0 (its
//! one caller is `RandomMapSetupDialog__Proc` at 0x00596A8B), is not ported.
//! This writer emits the formats gamemd's readers take (`ReadIsoMapPack5`
//! 0x0056BB93, the overlay packs, `[Terrain]` and `[Waypoints]` at radix 1000).
//! Only columns beyond the decimal X range use VERA's marked cell format.
//! A map holding an overlay id above 254 is written with `NewINIFormat=5` and
//! the word-width `OverlayPack` that Phobos' reader expects.

use std::fmt::Write as _;

use crate::map::cell_text;
use crate::map::entities::{EntityCategory, MapEntity};
use crate::map::map_file::MapFile;
use crate::util::base64::base64_encode;

/// Uncompressed bytes per pack block, as the retail packs hold.
const PACK_BLOCK: usize = 8192;
/// Base64 characters per numbered pack line, as retail maps write.
const PACK_LINE: usize = 70;
/// The overlay byte of a cell without one.
const NO_OVERLAY: u8 = 0xFF;

/// A map thumbnail for `[Preview]` / `[PreviewPack]`: `width * height` RGBA
/// pixels, rows top down.
pub struct ExportPreview<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

/// The `.map` text of `map` as a standard multiplayer map named `name` for
/// `min_players..=max_players`, with `preview` as its Choose Map thumbnail
/// and `starts` as the `[Header]` the numbered start markers are drawn from.
pub fn multiplayer_map_text(
    map: &MapFile,
    name: &str,
    min_players: u32,
    max_players: u32,
    preview: Option<ExportPreview<'_>>,
    starts: Option<&crate::map::preview::PreviewSourceBounds>,
) -> String {
    let mut out = String::new();
    write_map_text(
        &mut out,
        map,
        name,
        min_players,
        max_players,
        preview,
        starts,
    )
    .expect("fmt::Write for String never fails");
    out
}

fn write_map_text(
    out: &mut String,
    map: &MapFile,
    name: &str,
    min_players: u32,
    max_players: u32,
    preview: Option<ExportPreview<'_>>,
    starts: Option<&crate::map::preview::PreviewSourceBounds>,
) -> std::fmt::Result {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && *c != ';')
        .collect();
    let header = &map.header;
    let wide_overlay_pack = map
        .overlays
        .iter()
        .any(|overlay| overlay.overlay_id > crate::rules::overlay_types::OverlayId::from(0xFEu8));
    let new_ini_format = if wide_overlay_pack { 5 } else { 4 };
    write!(
        out,
        "[Basic]\nName={name}\nNewINIFormat={new_ini_format}\nMultiplayerOnly=1\nOfficial=no\n\
         GameMode=standard\nMinPlayer={min_players}\nMaxPlayer={max_players}\n\
         MinPlayers={min_players}\nMaxPlayers={max_players}\n\n\
         [Map]\nTheater={}\nSize=0,0,{},{}\nLocalSize={},{},{},{}\n",
        header.theater,
        header.width,
        header.height,
        header.local_left,
        header.local_top,
        header.local_width,
        header.local_height,
    )?;

    if map
        .waypoints
        .values()
        .any(|w| cell_text::needs_wide(w.rx, w.ry))
        || map
            .terrain_objects
            .iter()
            .any(|t| cell_text::needs_wide(t.rx, t.ry))
    {
        writeln!(out, "{}={}", cell_text::FORMAT_KEY, cell_text::WIDE_VERSION)?;
    }
    out.push('\n');

    // The generated map's own extra sections (lighting, rules overrides).
    // Every caller exports a freshly generated map whose ini holds only those:
    // copying a *loaded* map's ini here would repeat `[Basic]`, `[Map]` and the
    // pack sections above, and the copied `NewINIFormat`/`[OverlayPack]` would
    // follow this writer's. Filter those before wiring a save-as-map.
    push_sections(out, &map.ini, &["VeraDerelicts"])?;

    // The start header the map list reads for its numbered markers
    // (`0x00689D64..0x00689E62`): the projected playfield and each start.
    if let Some(starts) = starts {
        write!(
            out,
            "[Header]\nStartX={}\nStartY={}\nWidth={}\nHeight={}\nNumberStartingPoints={}\n",
            starts.origin_x,
            starts.origin_y,
            starts.width,
            starts.height,
            starts.start_points.len(),
        )?;
        for (index, point) in starts.start_points.iter().enumerate() {
            writeln!(out, "Waypoint{}={},{}", index + 1, point.x, point.y)?;
        }
        out.push('\n');
    }

    if let Some(preview) = preview
        && preview.width > 0
        && preview.rgba.len() == preview.width as usize * preview.height as usize * 4
    {
        push_preview(out, preview)?;
    }

    let mut waypoints: Vec<_> = map.waypoints.iter().collect();
    waypoints.sort_by_key(|(index, _)| **index);
    out.push_str("[Waypoints]\n");
    for (index, waypoint) in waypoints {
        let cell = cell_text::encode(waypoint.rx, waypoint.ry);
        writeln!(out, "{index}={cell}")?;
    }
    out.push('\n');

    out.push_str("[Terrain]\n");
    for object in &map.terrain_objects {
        let cell = cell_text::encode(object.rx, object.ry);
        writeln!(out, "{cell}={}", object.name)?;
    }
    out.push('\n');

    for (section, category) in [
        ("Structures", EntityCategory::Structure),
        ("Units", EntityCategory::Unit),
        ("Infantry", EntityCategory::Infantry),
        ("Aircraft", EntityCategory::Aircraft),
    ] {
        let mut lines = map
            .entities
            .iter()
            .filter(|entity| entity.category == category)
            .peekable();
        if lines.peek().is_none() {
            continue;
        }
        writeln!(out, "[{section}]")?;
        for (index, entity) in lines.enumerate() {
            writeln!(out, "{index}={}", object_line(entity))?;
        }
        out.push('\n');
    }

    let mut derelicts = map
        .entities
        .iter()
        .filter(|entity| entity.category.is_structure())
        .enumerate()
        .filter(|(_, entity)| entity.structure_columns.derelict)
        .peekable();
    if derelicts.peek().is_some() {
        out.push_str("[VeraDerelicts]\n");
        for (index, _) in derelicts {
            writeln!(out, "{index}=yes")?;
        }
        out.push('\n');
    }

    // The overlay planes at the row width the reader takes from `Size`
    // (`MapHeader::cell_grid`): 512 bytes a row, 1024 on VERA's extended
    // sizes even when no overlay sits at 512 or beyond.
    let side = usize::from(header.cell_grid().side());
    let no_overlay = if wide_overlay_pack {
        usize::from(u16::MAX)
    } else {
        usize::from(NO_OVERLAY)
    };
    let mut ids = vec![no_overlay as u16; side * side];
    let mut frames = vec![0u8; side * side];
    for overlay in &map.overlays {
        let (rx, ry) = (usize::from(overlay.rx), usize::from(overlay.ry));
        if rx < side && ry < side {
            ids[ry * side + rx] = overlay.overlay_id;
            frames[ry * side + rx] = overlay.frame;
        }
    }
    if wide_overlay_pack {
        let mut identity_bytes = Vec::with_capacity(ids.len() * 2);
        for id in ids {
            identity_bytes.extend_from_slice(&id.to_le_bytes());
        }
        push_pack(
            out,
            "OverlayPack",
            &crate::util::lcw::compress_chunks(&identity_bytes, PACK_BLOCK),
        )?;
    } else {
        let narrow: Vec<u8> = ids.into_iter().map(|id| id as u8).collect();
        push_pack(
            out,
            "OverlayPack",
            &crate::util::lcw::compress_chunks(&narrow, PACK_BLOCK),
        )?;
    }
    push_pack(
        out,
        "OverlayDataPack",
        &crate::util::lcw::compress_chunks(&frames, PACK_BLOCK),
    )?;

    push_cells(out, &map.cells)
}

/// Keep the source order of the sections and keys that the caller is not rebuilding.
pub(super) fn push_sections(
    out: &mut String,
    ini: &crate::rules::ini_parser::IniFile,
    omit: &[&str],
) -> std::fmt::Result {
    for section_name in ini.section_names() {
        if omit
            .iter()
            .any(|name| section_name.eq_ignore_ascii_case(name))
        {
            continue;
        }
        let Some(section) = ini.section(section_name) else {
            continue;
        };
        writeln!(out, "[{section_name}]")?;
        for (key, value) in section.raw_entries() {
            writeln!(out, "{key}={value}")?;
        }
        out.push('\n');
    }
    Ok(())
}

pub(super) fn push_preview(out: &mut String, preview: ExportPreview<'_>) -> std::fmt::Result {
    writeln!(
        out,
        "[Preview]\nSize=0,0,{},{}\n",
        preview.width, preview.height
    )?;
    let rgb: Vec<u8> = preview
        .rgba
        .chunks_exact(4)
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect();
    push_pack(
        out,
        "PreviewPack",
        &crate::util::lzo::compress_chunks(&rgb, PACK_BLOCK),
    )
}

pub(super) fn push_cells(
    out: &mut String,
    terrain: &[crate::map::map_file::MapCell],
) -> std::fmt::Result {
    let mut cells = Vec::with_capacity(terrain.len() * 11);
    for cell in terrain {
        cells.extend_from_slice(&(cell.rx as i16).to_le_bytes());
        cells.extend_from_slice(&(cell.ry as i16).to_le_bytes());
        cells.extend_from_slice(&cell.tile_index.to_le_bytes());
        cells.extend_from_slice(&[cell.sub_tile, cell.z, cell.legacy_ice_byte]);
    }
    push_pack(
        out,
        "IsoMapPack5",
        &crate::util::lzo::compress_chunks(&cells, PACK_BLOCK),
    )
}

/// One object-list line in the column order the scenario readers take.
fn object_line(entity: &MapEntity) -> String {
    let MapEntity {
        owner,
        type_id,
        health,
        cell_x,
        cell_y,
        facing,
        sub_cell,
        ..
    } = entity;
    let high = u8::from(entity.high);
    let recruitable_a = u8::from(entity.recruitable_a);
    let recruitable_b = u8::from(entity.recruitable_b);
    let group = entity.group;
    let veterancy = entity.veterancy.unwrap_or(0);
    let base = format!("{owner},{type_id},{health},{cell_x},{cell_y}");
    match entity.category {
        // ...,Facing,Tag,AISellable,AIRebuildable,Powered,Upgrades,SpotLight,
        // Upgrade1..3,AIRepairable,Nominal
        EntityCategory::Structure => {
            let powered = i32::from(entity.structure_online);
            format!("{base},{facing},None,1,0,{powered},0,0,None,None,None,1,0")
        }
        // ...,SubCell,Mission,Facing,Tag,Veterancy,Group,High,Recruitable A/B
        EntityCategory::Infantry => {
            format!(
                "{base},{sub_cell},None,{facing},None,{veterancy},{group},{high},{recruitable_a},{recruitable_b}"
            )
        }
        // ...,Facing,Mission,Tag,Veterancy,Group,High,FollowsIndex,Recruitable A/B
        EntityCategory::Unit => {
            format!(
                "{base},{facing},None,None,{veterancy},{group},{high},-1,{recruitable_a},{recruitable_b}"
            )
        }
        // ...,Facing,Mission,Tag,Veterancy,Group,Recruitable A/B
        EntityCategory::Aircraft => {
            format!("{base},{facing},None,None,{veterancy},{group},1,0")
        }
    }
}

/// A pack section: the base64 of `bytes` over numbered lines.
fn push_pack(out: &mut String, section: &str, bytes: &[u8]) -> std::fmt::Result {
    let encoded = base64_encode(bytes);
    writeln!(out, "[{section}]")?;
    for (index, line) in encoded.as_bytes().chunks(PACK_LINE).enumerate() {
        write!(out, "{}=", index + 1)?;
        // Base64 is ASCII, so each byte is one character.
        out.extend(line.iter().copied().map(char::from));
        out.push('\n');
    }
    out.push('\n');
    Ok(())
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::overlay::{OverlayEntry, TerrainObject};
    use crate::map::waypoints::Waypoint;

    fn colossal_map() -> MapFile {
        let mut map = crate::map::rmg::emit::empty_map_file(&Default::default(), 500, 500);
        map.cells.push(crate::map::map_file::MapCell {
            rx: 1000,
            ry: 510,
            tile_index: 0,
            sub_tile: 0,
            z: 0,
            legacy_ice_byte: 0,
        });
        map
    }

    #[test]
    fn colossal_starts_and_trees_round_trip_including_colliding_decimal_keys() {
        use crate::map::playfield::{PlayfieldBounds, size_diamond_contains};

        let mut map = colossal_map();
        let field = PlayfieldBounds::from_map_header(&map.header);
        for (index, rx, ry) in [
            (0, 999, 510),
            (1, 1000, 510),
            (2, 1007, 509),
            (702, 1006, 508),
        ] {
            assert!(size_diamond_contains(504, 512, (rx as i16, ry as i16)));
            assert!(field.contains_geometry_packed(rx.into(), ry.into()));
            map.waypoints.insert(index, Waypoint { index, rx, ry });
            map.terrain_objects.push(TerrainObject {
                rx,
                ry,
                name: "TREE01".into(),
            });
        }
        // An unrelated raw entry occupies the old alias of (1000,510).
        map.terrain_objects.insert(
            2,
            TerrainObject {
                rx: 0,
                ry: 511,
                name: "TREE02".into(),
            },
        );
        let text = multiplayer_map_text(&map, "Colossal", 2, 3, None, None);
        assert!(text.contains("VeraCellFormat=1\n"));
        assert!(text.contains("[Waypoints]\n0=510999\n1=105101000\n2=105091007\n"));
        assert!(text.contains("[Terrain]\n510999=TREE01\n105101000=TREE01\n511000=TREE02\n"));
        let loaded = MapFile::from_bytes(text.as_bytes()).unwrap();
        assert_eq!(loaded.waypoints, map.waypoints);
        let terrain = |map: &MapFile| {
            map.terrain_objects
                .iter()
                .map(|t| (t.rx, t.ry, t.name.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(terrain(&loaded), terrain(&map));
        let menu = crate::map::scenario_menu::read_map_menu_entry_from_ini(&loaded.ini, "edge.map");
        assert_eq!(menu.player_capacity, 3);
        assert_eq!(
            menu.multiplayer_start_waypoints,
            [map.waypoints[&0], map.waypoints[&1], map.waypoints[&2]]
        );
    }

    #[test]
    fn only_wide_text_sections_require_the_cell_marker() {
        let mut map = colossal_map();
        map.waypoints.insert(
            0,
            Waypoint {
                index: 0,
                rx: 999,
                ry: 510,
            },
        );
        map.terrain_objects.push(TerrainObject {
            rx: 999,
            ry: 510,
            name: "TREE01".into(),
        });
        let export = |map: &MapFile| multiplayer_map_text(map, "Ordinary", 2, 2, None, None);
        let ordinary = export(&map);
        assert!(!ordinary.contains("VeraCellFormat"));
        assert!(ordinary.contains(
            "LocalSize=2,5,500,500\n\n[Waypoints]\n0=510999\n\n[Terrain]\n510999=TREE01\n\n"
        ));
        map.terrain_objects[0].rx = 1000;
        let trees = MapFile::from_bytes(export(&map).as_bytes()).unwrap();
        assert_eq!(trees.terrain_objects[0].rx, 1000);
        assert_eq!(trees.waypoints[&0].rx, 999);
        map.terrain_objects[0].rx = 999;
        map.waypoints.get_mut(&0).unwrap().rx = 1000;
        let starts = MapFile::from_bytes(export(&map).as_bytes()).unwrap();
        assert_eq!(starts.terrain_objects[0].rx, 999);
        assert_eq!(starts.waypoints[&0].rx, 1000);
    }

    /// The overlay planes take the row width the map reader uses for this
    /// `Size`, even when no overlay itself sits at 512 or beyond.
    #[test]
    fn overlays_of_a_wide_map_load_back_where_they_were_placed() {
        let mut map = MapFile::from_bytes(
            b"[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
              [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n",
        )
        .unwrap();
        // A generated map keeps only its own extra sections (lighting).
        map.ini = crate::rules::ini_parser::IniFile::from_str("");
        // 300 + 300 is past the retail 512 sum; the ore sits under 512.
        (map.header.width, map.header.height) = (300, 300);
        map.overlays = vec![OverlayEntry {
            rx: 300,
            ry: 200,
            overlay_id: 5,
            frame: 3,
        }];
        let text = multiplayer_map_text(&map, "Wide", 2, 2, None, None);
        let read = MapFile::from_bytes(text.as_bytes()).unwrap();
        let placed: Vec<_> = read
            .overlays
            .iter()
            .map(|o| (o.rx, o.ry, o.overlay_id, o.frame))
            .collect();
        assert_eq!(placed, [(300, 200, 5, 3)]);
    }

    /// A placed type above 254 needs the word pack, and the export says so in
    /// `[Basic] NewINIFormat` so the reader takes words back.
    #[test]
    fn an_overlay_above_the_byte_range_exports_the_word_pack() {
        let mut map = MapFile::from_bytes(
            b"[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
              [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n",
        )
        .unwrap();
        map.ini = crate::rules::ini_parser::IniFile::from_str("");
        map.overlays = vec![OverlayEntry {
            rx: 3,
            ry: 1,
            overlay_id: 300,
            frame: 7,
        }];
        let text = multiplayer_map_text(&map, "WordPack", 2, 2, None, None);
        assert!(
            text.contains("NewINIFormat=5\n"),
            "a type above 254 must export the word pack"
        );

        let read = MapFile::from_bytes(text.as_bytes()).unwrap();
        let placed: Vec<_> = read
            .overlays
            .iter()
            .map(|o| (o.rx, o.ry, o.overlay_id, o.frame))
            .collect();
        assert_eq!(placed, [(3, 1, 300, 7)]);
    }

    #[test]
    fn generated_neutral_defenders_keep_both_recruitment_flags_on_export() {
        use crate::map::rmg::{
            MapGeometry, RmgGrid, RmgOptions, emit, phases::urban_areas::UrbanObject,
        };

        let options = RmgOptions::default();
        let geometry = MapGeometry::from_options(&options);
        let mut map = emit::empty_map_from_geometry(&options, geometry);
        emit::populate(&mut map, &RmgGrid::from_geometry(geometry), &[], &[], &[]);
        let guards = [
            ("SREF", EntityCategory::Unit, (44, 50)),
            ("VIRUS", EntityCategory::Infantry, (43, 52)),
        ]
        .map(|(name, category, cell)| UrbanObject {
            name: name.into(),
            category,
            cell,
            facing: 64,
            derelict: false,
        });
        emit::populate_urban(&mut map, &guards);

        // A base defense call needs both permissions. Check asymmetric
        // pairs as well to catch swapped columns or a fixed pair of ones.
        assert!(
            map.entities
                .iter()
                .all(|e| e.recruitable_a && e.recruitable_b)
        );
        for flags in [(true, true), (false, true), (true, false), (false, false)] {
            for guard in &mut map.entities {
                (guard.recruitable_a, guard.recruitable_b) = flags;
            }
            let text = multiplayer_map_text(&map, "Defenders", 2, 2, None, None);
            let read = MapFile::from_bytes(text.as_bytes()).unwrap();
            assert_eq!(read.entities.len(), guards.len());
            for guard in &guards {
                let e = read
                    .entities
                    .iter()
                    .find(|e| e.type_id == guard.name)
                    .unwrap();
                assert_eq!(e.category, guard.category);
                assert_eq!((e.recruitable_a, e.recruitable_b), flags, "{}", guard.name);
            }
        }
    }

    /// VERA extension: a derelict's unpowered flag survives export, where the
    /// original writer always marked every structure powered.
    #[test]
    fn derelict_structures_keep_their_power_state_in_the_export() {
        let mut map = MapFile::from_bytes(
            b"[Basic]\nNewINIFormat=4\n\
              [Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
              [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
              [Structures]\n\
              0=Neutral,GARAD,48,1,1,0,None,1,0,0,0,0,None,None,None,1,0\n\
              1=Neutral,CAPOWR,256,1,0,0,None,1,0,1,0,0,None,None,None,1,0\n",
        )
        .unwrap();
        map.entities[0].structure_columns.derelict = true;
        map.ini = crate::rules::ini_parser::IniFile::from_str("");
        let text = multiplayer_map_text(&map, "Derelicts", 2, 2, None, None);
        let read = MapFile::from_bytes(text.as_bytes()).unwrap();
        assert!(read.entities[0].structure_columns.derelict);
        assert!(!read.entities[1].structure_columns.derelict);
        let powers: Vec<_> = read
            .entities
            .iter()
            .map(|e| (e.type_id.clone(), e.health, e.structure_online))
            .collect();
        assert_eq!(
            powers,
            [("GARAD".into(), 48, false), ("CAPOWR".into(), 256, true),]
        );
    }
}
