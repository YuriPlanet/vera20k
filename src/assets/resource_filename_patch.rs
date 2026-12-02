//! Import complete filename declarations from a PE32 DLL's .patch section:
//! records of a 32-bit address, a 32-bit length and that many bytes.

use super::asset_manager::MediaArchiveMode;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum ResourceSlot {
    Rules,
    Art,
    Ai,
    Sound,
    Eva,
    Theme,
    Battle,
    Mission,
    MapSelect,
    Modes,
    MapCatalog,
    TheaterSuffix,
    ExpansionPrefix,
    MapPrefix,
    MultiplayerMix,
    ThemeMix,
    MoviePrefix,
    CdMapWildcard,
    CdMovie(CdMovieLiteral),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum CdMovieLiteral {
    RootWildcard,
    SubdirWildcard,
    Root01,
    Subdir01,
    Root03,
    Subdir03,
}

use crate::util::archive_names::{plain_stem, reserved_device};
use crate::util::ini_roots::validate_basename;
use crate::util::read_helpers::{read_u16_le, read_u32_le};

type Names = BTreeMap<ResourceSlot, Option<String>>;

// Retail string VAs, verified against the file-backed gamemd image. Each has
// exactly enough zero padding to reach the next four-byte boundary.
use ResourceSlot::*;
const SITES: &[(u32, &str, ResourceSlot)] = &[
    // Init_Mix_Files (0x00530460): numbered media and the two direct MIXes.
    (0x0081c210, "MOVMD%02d.MIX", MoviePrefix),
    (0x0081c24c, "THEMEMD.MIX", ThemeMix),
    (0x0081c284, "MULTIMD.MIX", MultiplayerMix),
    (0x0081c2ec, "MAPSMD%02d.MIX", MapPrefix),
    // Init_Game opens THEMEMD at 0x0052C8B9, EVAMD at 0x0052C7AF and
    // SOUNDMD at 0x0052C6DF. Load_Campaigns opens BATTLEMD at 0x0052CC4E.
    (0x00825d94, "THEMEMD.INI", Theme),
    (0x00825df0, "EVAMD.INI", Eva),
    (0x00825e50, "SOUNDMD.INI", Sound),
    (0x00826198, "BATTLEMD.INI", Battle),
    // Load_Game_Rules (0x0052CD70), including its fixed art reader.
    (0x0082621c, "AIMD.INI", Ai),
    (0x00826254, "ARTMD.INI", Art),
    (0x00826260, "RULESMD.INI", Rules),
    // Init_Base_Mix_Files (0x005301A0) formats the expansion series.
    (0x0082668c, "EXPANDMD%02d.MIX", ExpansionPrefix),
    // Init_Mix_Files (0x00530460): -CD uses independent literals for
    // raw file probes and the selected wildcard in each directory.
    (
        0x008266a0,
        "MIXFILES\\MOVMD03.MIX",
        CdMovie(CdMovieLiteral::Subdir03),
    ),
    (0x008266b8, "MOVMD03.MIX", CdMovie(CdMovieLiteral::Root03)),
    (
        0x008266c4,
        "MIXFILES\\MOVMD*.MIX",
        CdMovie(CdMovieLiteral::SubdirWildcard),
    ),
    (
        0x008266d8,
        "MIXFILES\\MOVMD01.MIX",
        CdMovie(CdMovieLiteral::Subdir01),
    ),
    (0x008266f0, "MOVMD01.MIX", CdMovie(CdMovieLiteral::Root01)),
    (
        0x00826748,
        "MOVMD*.MIX",
        CdMovie(CdMovieLiteral::RootWildcard),
    ),
    (0x0082679c, "MAPSMD*.MIX", CdMapWildcard),
    // Read_Theater_TileSets_INI (0x00545150), MapSelect__LoadStagesFromINI
    // (0x005CEF62), skirmish mode loader (0x005D7590), mission reader
    // (0x00686D46), and multiplayer packet reader (0x006999D9).
    (0x008295e8, "%sMD.INI", TheaterSuffix),
    (0x00830370, "MAPSELMD.INI", MapSelect),
    (0x00830a18, "MPModesMD.ini", Modes),
    (0x00839724, "MISSIONMD.INI", Mission),
    (0x0083f520, "MISSIONSMD.PKT", MapCatalog),
];

fn resource_name<'a>(slot: ResourceSlot, stock: &str, name: &'a str) -> Option<&'a str> {
    if !name.is_ascii() {
        return None;
    }
    let (stem, ext) = name.rsplit_once('.')?;
    let (stock_stem, stock_ext) = stock.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case(stock_ext) {
        return None;
    }
    let value = match slot {
        TheaterSuffix => {
            let suffix = stem.strip_prefix("%s")?;
            (!suffix.is_empty() && suffix.bytes().all(|ch| ch.is_ascii_alphanumeric()))
                .then_some(suffix)?
        }
        ExpansionPrefix | MapPrefix | MoviePrefix => {
            let prefix = stem.strip_suffix("%02d")?;
            plain_stem(prefix).then_some(prefix)?
        }
        CdMapWildcard | CdMovie(_) => {
            let stem = if stock_stem.starts_with("MIXFILES\\") {
                let (dir, base) = stem.split_once('\\')?;
                dir.eq_ignore_ascii_case("MIXFILES").then_some(base)?
            } else {
                stem
            };
            let suffix = ["*", "01", "03"]
                .into_iter()
                .find(|&suffix| stock_stem.ends_with(suffix))?;
            let prefix = stem.strip_suffix(suffix)?;
            plain_stem(prefix).then_some(prefix)?
        }
        MultiplayerMix | ThemeMix => {
            (plain_stem(stem) && !reserved_device(stem)).then_some(name)?
        }
        _ => {
            let extension = if slot == MapCatalog { ".pkt" } else { ".ini" };
            validate_basename("patch", name, extension).ok()?;
            let device_stem = stem.split('.').next()?.trim_end();
            (!reserved_device(device_stem) && !name.bytes().any(|ch| ch.is_ascii_control()))
                .then_some(name)?
        }
    };
    Some(value)
}

fn replacement(slot: ResourceSlot, stock: &str, offset: usize, bytes: &[u8]) -> Option<String> {
    let mut text = [0u8; 24]; // largest aligned retail slot in SITES
    let end = offset.checked_add(bytes.len())?;
    if offset > stock.len() {
        return None;
    }
    let name_end = if let Some(nul) = bytes.iter().position(|&ch| ch == 0) {
        if bytes[nul..].iter().any(|&ch| ch != 0) {
            return None;
        }
        offset + nul
    } else {
        // Accept a suffix ending at the original NUL, or a fixed-width edit
        // of stem characters. Never guess where an incomplete filename ends.
        if end != stock.len() {
            let (stem, _) = stock.rsplit_once('.')?;
            if !plain_stem(stem.get(offset..end)?) || !plain_stem(std::str::from_utf8(bytes).ok()?)
            {
                return None;
            }
        }
        stock.len()
    };
    text.get_mut(..stock.len())?
        .copy_from_slice(stock.as_bytes());
    text.get_mut(offset..end)?.copy_from_slice(bytes);
    let name = std::str::from_utf8(text.get(..name_end)?).ok()?;
    resource_name(slot, stock, name).map(str::to_ascii_lowercase)
}

/// Keep the field indeterminate when any contributing file declares a
/// different value or an unsupported write overlaps the same retail slot.
pub(crate) fn merge_name(names: &mut Names, slot: ResourceSlot, value: Option<String>) {
    match names.entry(slot) {
        std::collections::btree_map::Entry::Vacant(entry) => {
            entry.insert(value);
        }
        std::collections::btree_map::Entry::Occupied(mut entry) => {
            if entry.get() != &value {
                *entry.get_mut() = None;
            }
        }
    }
}

pub(crate) fn finish_names(names: &mut Names, mode: MediaArchiveMode) -> Result<(), String> {
    if mode == MediaArchiveMode::CdWildcard {
        names.remove(&MapPrefix);
        if let Some(cd_maps) = names.remove(&CdMapWildcard) {
            names.insert(MapPrefix, cd_maps);
        }
        names.remove(&MoviePrefix);
        if names.keys().any(|slot| matches!(slot, CdMovie(_))) {
            // One VERA prefix supplies both wildcards and all four raw-file
            // probes in mount_startup_movie_media. An untouched literal still
            // selects its retail family when that probe wins.
            for &(_, original, slot) in SITES {
                if matches!(slot, CdMovie(_)) {
                    let value = names.remove(&slot).unwrap_or_else(|| {
                        resource_name(slot, original, original).map(str::to_ascii_lowercase)
                    });
                    merge_name(names, MoviePrefix, value);
                }
            }
            if names.get(&MoviePrefix) == Some(&None) {
                return Err("The mod's CD movie filenames do not form one archive family. Set [Archives] MoviePrefix in mod.ini to the family to mount.".into());
            }
        }
    }
    // An explicit stock rewrite can disagree with another DLL's declaration.
    // After merging all files a stock-only result leaves host defaults alone.
    names.retain(|&slot, name| {
        if matches!(slot, CdMapWildcard | CdMovie(_)) {
            return false;
        }
        let Some(name) = name else {
            return true;
        };
        let stock = SITES
            .iter()
            .find(|(_, _, id)| *id == slot)
            .and_then(|(_, original, _)| resource_name(slot, original, original));
        !stock.is_some_and(|stock| stock.eq_ignore_ascii_case(name))
    });
    Ok(())
}

// Microsoft PE/COFF section headers distinguish bytes on disk from virtual
// zero-fill and raw alignment padding. Only initialized bytes in the named
// section can declare anything.
// https://learn.microsoft.com/en-us/windows/win32/debug/pe-format#section-table-section-headers
struct Section<'a> {
    name: &'a [u8],
    rva: u32,
    data: &'a [u8],
    virtual_size: usize,
    // PointerToRawData and SizeOfRawData, as Syringe's VirtualToRaw uses them.
    raw_start: usize,
    raw_size: usize,
}

struct Dll<'a> {
    sections: Vec<Section<'a>>,
    image_base: u32,
    file_size: usize,
}

/// Return the next required prefix size when an initial header read is short.
pub(crate) fn patch_header(prefix: &[u8]) -> Result<bool, usize> {
    Ok(pe_headers(prefix)?.is_some_and(|(_, _, table)| {
        table
            .chunks_exact(40)
            .any(|header| header.get(..8) == Some(b".patch\0\0"))
    }))
}

type Headers<'a> = (u32, usize, &'a [u8]);

fn pe_headers(image: &[u8]) -> Result<Option<Headers<'_>>, usize> {
    if image.get(..2).ok_or(64usize)? != b"MZ" {
        return Ok(None);
    }
    let pe_offset = read_u32_le(image, 0x3c).ok_or(64usize)? as usize;
    let coff_end = pe_offset.saturating_add(24);
    let pe = image
        .get(pe_offset..)
        .filter(|pe| pe.len() >= 24)
        .ok_or(coff_end)?;
    let count = usize::from(read_u16_le(pe, 6).ok_or(coff_end)?);
    let optional_size = usize::from(read_u16_le(pe, 20).ok_or(coff_end)?);
    if pe.get(..4) != Some(b"PE\0\0")
        || read_u16_le(pe, 4) != Some(0x14c)
        || read_u16_le(pe, 22).ok_or(coff_end)? & 0x2000 == 0
        || !(1..=96).contains(&count)
        || optional_size < 96
    {
        return Ok(None);
    }

    let table_start = 24 + optional_size;
    let table_offset = pe_offset.saturating_add(table_start);
    let table_end = table_offset.saturating_add(count * 40);
    let table = image.get(table_offset..table_end).ok_or(table_end)?;
    if read_u16_le(pe, 24) != Some(0x10b) {
        return Ok(None);
    }
    let image_base = read_u32_le(pe, 24 + 28).ok_or(table_end)?;
    let headers_end = read_u32_le(pe, 24 + 60).ok_or(table_end)? as usize;
    if headers_end < table_end {
        return Ok(None);
    }
    Ok(Some((image_base, headers_end, table)))
}

impl<'a> Dll<'a> {
    fn parse(image: &'a [u8]) -> Option<Self> {
        let (image_base, headers_end, table) = pe_headers(image).ok()??;
        if headers_end > image.len() {
            return None;
        }
        let mut sections = Vec::with_capacity(table.len() / 40);
        let mut previous_raw_end = headers_end;
        let mut previous_virtual_end = headers_end as u64;
        for header in table.chunks_exact(40) {
            let virtual_size = read_u32_le(header, 8)? as usize;
            let rva = read_u32_le(header, 12)?;
            let raw_size = read_u32_le(header, 16)? as usize;
            let start = read_u32_le(header, 20)? as usize;
            if u64::from(rva) < previous_virtual_end || (raw_size != 0 && start < previous_raw_end)
            {
                return None;
            }
            previous_virtual_end = u64::from(rva) + virtual_size as u64;
            if previous_virtual_end > 1u64 << 32 {
                return None;
            }
            if raw_size != 0 {
                previous_raw_end = start.checked_add(raw_size)?;
            }
            let raw = image.get(start..)?.get(..raw_size)?;
            sections.push(Section {
                name: &header[..8],
                rva,
                virtual_size,
                data: &raw[..virtual_size.min(raw.len())],
                raw_start: start,
                raw_size,
            });
        }
        Some(Self {
            sections,
            image_base,
            file_size: image.len(),
        })
    }

    fn named(&self, name: &[u8; 8]) -> Option<Option<&Section<'a>>> {
        let mut matches = self.sections.iter().filter(|s| s.name == name);
        let first = matches.next();
        matches.next().is_none().then_some(first)
    }

    fn c_string(&self, va: u32) -> Option<&'a [u8]> {
        let rva = va.checked_sub(self.image_base)?;
        let past = self.sections.partition_point(|section| section.rva <= rva);
        let section = self.sections.get(past.checked_sub(1)?)?;
        let bytes = section.data.get((rva - section.rva) as usize..)?;
        let end = bytes.iter().take(256).position(|&ch| ch == 0)?;
        (end != 0).then_some(&bytes[..end])
    }

    // Syringe's ParseHooksSection adds a hook for each 16-byte row with a
    // non-zero name pointer whose name ReadCString reads: 256 bytes from the
    // pointer's file offset. A pointer outside the DLL reads "MZ..." at offset
    // 0, so a patch-only DLL whose only row holds text in place of the
    // pointer still loads; Syringe logs the failed GetProcAddress and goes on.
    fn declares_hook(&self, hooks: &Section<'_>) -> bool {
        hooks.data.len() <= 1024 * 1024
            && hooks.data.chunks_exact(16).any(|row| {
                read_u32_le(row, 8).is_some_and(|va| {
                    va != 0 && self.raw_offset(va).saturating_add(256) <= self.file_size
                })
            })
    }

    // Syringe's VirtualToRaw: the offset in the first section whose raw data
    // holds the address, else 0.
    fn raw_offset(&self, va: u32) -> usize {
        let rva = va.wrapping_sub(self.image_base);
        self.sections
            .iter()
            .find_map(|section| {
                let into = rva.wrapping_sub(section.rva) as usize;
                (into < section.raw_size).then(|| section.raw_start + into)
            })
            .unwrap_or(0)
    }

    // Syringe's CanHostDLL uses the name pointer in a 16-byte descriptor.
    // Read the static names only, bounded by the image.
    fn declares(
        &self,
        section: &Section<'_>,
        offset: usize,
        mut accepts: impl FnMut(&[u8]) -> bool,
    ) -> bool {
        section.data.len() <= 1024 * 1024
            && section.data.chunks_exact(16).any(|row| {
                read_u32_le(row, offset)
                    .and_then(|va| self.c_string(va))
                    .is_some_and(&mut accepts)
            })
    }

    fn records(&self, external_hooks: impl FnOnce() -> bool, host: &str) -> Option<&'a [u8]> {
        let patch = self.named(b".patch\0\0")??;
        if patch.virtual_size != patch.data.len() || patch.data.len() > 4 * 1024 * 1024 {
            return None;
        }
        let eligible = match self.named(b".syhks00")? {
            Some(section) => self.declares_hook(section),
            None => external_hooks(),
        };
        if !eligible {
            return None;
        }
        if let Some(hosts) = self.named(b".syexe00")? {
            let (stem, ext) = host.rsplit_once('.')?;
            if !ext.eq_ignore_ascii_case("exe")
                || !self.declares(hosts, 4, |s| s.eq_ignore_ascii_case(stem.as_bytes()))
            {
                return None;
            }
        }
        Some(patch.data)
    }
}

/// Read the declared portion of one eligible DLL's .patch section as data.
/// Any malformed framing invalidates the whole stream. No target VA is ever
/// dereferenced. A zero address ends the record stream.
pub(crate) fn read(
    image: &[u8],
    external_hooks: impl FnOnce() -> bool,
    host: &str,
) -> Option<Names> {
    let dll = Dll::parse(image)?;
    let mut data = dll.records(external_hooks, host)?;
    let mut names = Names::new();
    let mut count = 0;
    while !data.is_empty() {
        let start = read_u32_le(data, 0)?;
        if start == 0 {
            break;
        }
        count += 1;
        if count > 65_536 {
            return None;
        }
        let length = read_u32_le(data, 4)?;
        let end = u64::from(start) + u64::from(length);
        if end > 1u64 << 32 {
            return None;
        }
        let (payload, rest) = data.get(8..)?.split_at_checked(length as usize)?;
        data = rest;
        if length == 0 {
            continue;
        }
        let before_end = SITES.partition_point(|&(va, _, _)| u64::from(va) < end);
        for &(va, stock, slot) in SITES[..before_end].iter().rev() {
            let size = (stock.len() + 1).next_multiple_of(4);
            if u64::from(va) + size as u64 <= u64::from(start) {
                break;
            }
            let value = start
                .checked_sub(va)
                .filter(|_| end <= u64::from(va) + size as u64)
                .and_then(|offset| replacement(slot, stock, offset as usize, payload));
            merge_name(&mut names, slot, value);
        }
    }
    Some(names)
}

#[cfg(test)]
pub(crate) fn fixture(records: &[(u32, &[u8])]) -> Vec<u8> {
    let mut patch = Vec::new();
    for &(address, data) in records {
        patch.extend(address.to_le_bytes());
        patch.extend((data.len() as u32).to_le_bytes());
        patch.extend(data);
    }

    // A PE32 DLL with two file-backed sections. The hook descriptor names
    // a synthetic symbol in its own section. The table contains only test data.
    let mut image = vec![0u8; 0x400 + patch.len().next_multiple_of(0x200)];
    image[..2].copy_from_slice(b"MZ");
    image[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    let pe = &mut image[0x80..];
    pe[..4].copy_from_slice(b"PE\0\0");
    pe[4..6].copy_from_slice(&0x14cu16.to_le_bytes());
    pe[6..8].copy_from_slice(&2u16.to_le_bytes());
    pe[20..22].copy_from_slice(&224u16.to_le_bytes());
    pe[22..24].copy_from_slice(&0x2102u16.to_le_bytes());
    pe[24..26].copy_from_slice(&0x10bu16.to_le_bytes());
    pe[52..56].copy_from_slice(&0x10000000u32.to_le_bytes());
    pe[56..60].copy_from_slice(&0x1000u32.to_le_bytes());
    pe[60..64].copy_from_slice(&0x200u32.to_le_bytes());
    pe[80..84].copy_from_slice(&0x3000u32.to_le_bytes());
    pe[84..88].copy_from_slice(&0x200u32.to_le_bytes());
    for (i, (name, size, addr, offset)) in [
        (b".syhks00", 21usize, 0x1000u32, 0x200u32),
        (b".patch\0\0", patch.len(), 0x2000u32, 0x400u32),
    ]
    .into_iter()
    .enumerate()
    {
        let header = &mut pe[248 + i * 40..][..40];
        header[..8].copy_from_slice(name);
        header[8..12].copy_from_slice(&(size as u32).to_le_bytes());
        header[12..16].copy_from_slice(&addr.to_le_bytes());
        header[16..20].copy_from_slice(&(size.next_multiple_of(0x200) as u32).to_le_bytes());
        header[20..24].copy_from_slice(&offset.to_le_bytes());
        header[36..40].copy_from_slice(&0x40000040u32.to_le_bytes());
    }
    image[0x208..0x20c].copy_from_slice(&0x10001010u32.to_le_bytes());
    image[0x210..0x215].copy_from_slice(b"demo\0");
    image[0x400..][..patch.len()].copy_from_slice(&patch);
    image
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn bounded_records_are_the_only_source_of_filenames() {
        let image = fixture(&[
            (0x00826260, b"myrules.ini\0"),
            (0x00102030, b"other.ini\0"),
            (0x00825e55, b"YR"),
            (0x008295ea, b"DX.INI\0"),
            (0x00826254, b"artmd.ini\0"),
            (0x0082668c, b"addon%02d.MIX\0"),
            (0, b""),
            (0x00826260, b"after.ini\0"),
        ]);
        let mut names = read(&image, || false, "gamemd.exe").expect("eligible PE32 fixture");
        finish_names(&mut names, MediaArchiveMode::STOCK_DIGITAL).unwrap();
        assert_eq!(
            names,
            BTreeMap::from([
                (ResourceSlot::Rules, Some("myrules.ini".into())),
                (ResourceSlot::Sound, Some("soundyr.ini".into())),
                (ResourceSlot::TheaterSuffix, Some("dx".into())),
                (ResourceSlot::ExpansionPrefix, Some("addon".into())),
            ])
        );
    }

    #[test]
    fn conflicting_and_partial_records_cannot_redefine_a_slot() {
        let image = fixture(&[
            (0x00826260, b"config.ini\0"),
            (0x00826261, b"x"),
            (0x00826254, b"x.ini"),
            (0x0082621c, b"../ai.ini\0"),
            (0x0081c284, b"mod.mix\0"),
            (0x0081c284, b"MOD.MIX\0"),
            (0x0081c2ec, b"map%02d.mix\0"),
            (0x0081c2ec, b"other%02d.MIX\0"),
        ]);
        let mut names = read(&image, || false, "gamemd.exe").expect("eligible PE32 fixture");
        finish_names(&mut names, MediaArchiveMode::STOCK_DIGITAL).unwrap();
        for slot in [
            ResourceSlot::Rules,
            ResourceSlot::Art,
            ResourceSlot::Ai,
            ResourceSlot::MapPrefix,
        ] {
            assert_eq!(names.get(&slot), Some(&None), "{slot:?}");
        }
        assert_eq!(
            names.get(&ResourceSlot::MultiplayerMix),
            Some(&Some("mod.mix".into()))
        );
    }

    fn media_names(records: &[(u32, &[u8])], mode: MediaArchiveMode) -> Result<Names, String> {
        let mut names = read(&fixture(records), || false, "gamemd.exe").expect("synthetic DLL");
        finish_names(&mut names, mode)?;
        Ok(names)
    }

    #[test]
    fn numbered_filenames_do_not_change_cd_media() {
        let records: &[(u32, &[u8])] = &[
            (0x0081c2ec, b"mapsalt%02d.MIX\0"),
            (0x0081c210, b"clips%02d.MIX\0"),
        ];
        assert_eq!(
            media_names(records, MediaArchiveMode::STOCK_DIGITAL).unwrap(),
            BTreeMap::from([
                (MapPrefix, Some("mapsalt".into())),
                (MoviePrefix, Some("clips".into()))
            ])
        );
        assert!(
            media_names(records, MediaArchiveMode::CdWildcard)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn cd_filenames_use_the_map_wildcard_and_cd_movie_literals() {
        let records: &[(u32, &[u8])] = &[
            (0x0082679c, b"disc*.MIX\0"),
            (0x00826748, b"clips*.MIX\0"),
            (0x008266c4, b"MIXFILES\\clips*.MIX\0"),
            (0x008266f0, b"clips01.MIX\0"),
            (0x008266d8, b"MIXFILES\\clips01.MIX\0"),
            (0x008266b8, b"clips03.MIX\0"),
            (0x008266a0, b"MIXFILES\\clips03.MIX\0"),
        ];
        assert_eq!(
            media_names(records, MediaArchiveMode::CdWildcard).unwrap(),
            BTreeMap::from([
                (MapPrefix, Some("disc".into())),
                (MoviePrefix, Some("clips".into()))
            ])
        );
        assert!(
            media_names(records, MediaArchiveMode::STOCK_DIGITAL)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn cd_movie_rename_disagreeing_with_an_untouched_probe_names_the_manifest_setting() {
        let unchanged: &[(u32, &[u8])] = &[(0x00826748, b"movmd*.mix\0")];
        assert!(
            media_names(unchanged, MediaArchiveMode::CdWildcard)
                .unwrap()
                .is_empty()
        );
        let records: &[(u32, &[u8])] = &[(0x00826748, b"clips*.MIX\0")];
        let error = media_names(records, MediaArchiveMode::CdWildcard).unwrap_err();
        assert!(
            error.contains("MoviePrefix") && error.contains("mod.ini"),
            "{error}"
        );
        assert!(
            media_names(records, MediaArchiveMode::STOCK_DIGITAL)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn malformed_section_or_record_never_yields_an_earlier_name() {
        let image = fixture(&[(0x00826260, b"config.ini\0"), (0x00826254, b"art.ini\0")]);
        assert_eq!(patch_header(&[]), Err(64));
        assert_eq!(patch_header(&image[..0x200]), Ok(true));
        assert_eq!(patch_header(&image[..0x190]), Err(0x1c8));
        let mut truncated = image.clone();
        truncated[0x417..0x41b].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read(&truncated, || false, "gamemd.exe").is_none());
        let mut other_dll = image.clone();
        other_dll[0x178..0x180].copy_from_slice(b".data\0\0\0");
        assert!(read(&other_dll, || false, "gamemd.exe").is_none());
        assert!(read(&other_dll, || true, "gamemd.exe").is_some());
        assert!(read(&image[..0x405], || false, "gamemd.exe").is_none());
        other_dll[0x178..0x180].copy_from_slice(b".syexe00");
        other_dll[0x204..0x208].copy_from_slice(&0x10001010u32.to_le_bytes());
        assert!(read(&other_dll, || true, "gamemd.exe").is_none());
        assert!(read(&other_dll, || true, "DEMO.EXE").is_some());
    }

    #[test]
    fn a_hook_row_counts_when_syringe_can_read_its_name() {
        let mut image = fixture(&[(0x00826260, b"config.ini\0")]);
        // The fixture's .patch section runs to the end of the file.
        let end = 0x10002000 + (image.len() as u32 - 0x400);
        let mut hook = |name_pointer: [u8; 4]| {
            image[0x208..0x20c].copy_from_slice(&name_pointer);
            read(&image, || false, "gamemd.exe").is_some()
        };
        // Text where the pointer goes misses every section: offset 0, "MZ".
        assert!(hook(*b"stub"));
        assert!(!hook([0; 4]));
        // ReadCString reads 256 bytes.
        assert!(hook((end - 256).to_le_bytes()));
        assert!(!hook((end - 255).to_le_bytes()));
    }
}
