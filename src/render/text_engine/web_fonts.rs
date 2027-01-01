//! The bundled fonts the browser build leaves out of its binary
//! ([`super::fonts`]). Each is fetched from the package's `pkg/fonts/`, next
//! to the engine's own files, the first time text needs a character that it
//! is the first bundled font to draw and GAME.FNT lacks; every
//! [`super::TextEngine`] then registers it in its place in the fallback order
//! and lays its text out again, so the text ends up as the desktop build
//! draws it. Until then such a character draws as the desktop build would
//! draw it without that font, usually GAME.FNT's missing-glyph box.
//!
//! Which font draws a character comes from the fonts' character maps, which
//! src/render_build.rs reads (`font_coverage.rs`): fallback picks the first font in the
//! order that maps it.
//!
//! Noto Sans and Unifont's CJK table draw GAME.FNT's missing letters, which
//! are made when its font loads, so the browser build fetches those two
//! before the game starts instead ([`preload`]): the host awaits
//! `fonts_ready()` (the client's `web`) first.
//!
//! An installer's build leaves the same fonts out, but for Noto Sans and
//! Unifont's table, and fetches them from the languages folder
//! ([`crate::i18n::installed_language_dir`]): at once, so the text that asks
//! for a font draws from it. Android also loads synchronously, from a
//! compressed frame in the library. Neither needs a network connection.
#![cfg_attr(
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
    expect(dead_code, reason = "only the browser build fetches fonts")
)]

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};

use parley::fontique::Blob;

use super::fonts;

mod coverage {
    include!(concat!(env!("OUT_DIR"), "/font_coverage.rs"));
}

/// Each bundled font's URL version and code point ranges, in fallback order.
static BUNDLED: LazyLock<Vec<(&str, &[(u32, u32)])>> = LazyLock::new(|| {
    fonts::bundled()
        .iter()
        .map(|font| {
            coverage::FONTS
                .iter()
                .find(|(file, ..)| *file == font.file)
                .map(|&(_, version, ranges)| (version, ranges))
                .expect("build.rs reads every bundled font")
        })
        .collect()
});

/// The place in [`fonts::bundled`] of the first font that maps `c`.
pub(super) fn owner(c: char) -> Option<usize> {
    let cp = c as u32;
    BUNDLED.iter().position(|(_, ranges)| {
        ranges
            .binary_search_by(|&(start, end)| {
                if end < cp {
                    std::cmp::Ordering::Less
                } else if start > cp {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
    })
}

enum Fetch {
    Pending,
    Fetched(Blob<u8>),
    Failed,
}

/// Every font asked for, by its place in [`fonts::bundled`]. A font is asked
/// for once a session; one that fails stays out.
///
/// Process-wide because every [`super::TextEngine`] (shell, loading, match)
/// registers the same fetched fonts, and a browser fetch completes in a
/// promise continuation that holds none of them; a `static` must be `Sync`,
/// hence this lock and [`ARRIVALS`]'s atomic.
static FETCHES: Mutex<Vec<(usize, Fetch)>> = Mutex::new(Vec::new());
/// Fonts fetched so far: an engine that saw fewer looks for new ones.
static ARRIVALS: AtomicUsize = AtomicUsize::new(0);

pub(super) fn arrivals() -> usize {
    ARRIVALS.load(Ordering::Acquire)
}

/// Bundled font `place`, once fetched.
pub(super) fn fetched(place: usize) -> Option<Blob<u8>> {
    let fetches = FETCHES.lock().unwrap_or_else(PoisonError::into_inner);
    fetches.iter().find_map(|(known, fetch)| match fetch {
        Fetch::Fetched(blob) if *known == place => Some(blob.clone()),
        _ => None,
    })
}

/// On Android each compressed font is shared across text engines. Finish
/// decoding under the lock so a concurrent first layout sees the font too.
#[cfg(packed_fonts)]
pub(super) fn fetch(place: usize, _folder: Option<&Path>) {
    let mut fetches = FETCHES.lock().unwrap_or_else(PoisonError::into_inner);
    if !fetches.iter().any(|&(known, _)| known == place) {
        let data = fonts::unpack(fonts::bundled()[place].file);
        fetches.push((place, Fetch::Fetched(Blob::new(Arc::new(data)))));
        ARRIVALS.fetch_add(1, Ordering::Release);
    }
}

#[cfg(not(packed_fonts))]
/// Fetch bundled font `place`, unless it was asked for already: from the
/// browser package, or elsewhere from `folder`.
#[cfg_attr(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    expect(
        unused_variables,
        reason = "the browser build fetches from its package"
    )
)]
pub(super) fn fetch(place: usize, folder: Option<&Path>) {
    {
        let mut fetches = FETCHES.lock().unwrap_or_else(PoisonError::into_inner);
        if fetches.iter().any(|&(known, _)| known == place) {
            return;
        }
        fetches.push((place, Fetch::Pending));
    }
    let file = fonts::bundled()[place].file;
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    browser::fetch(place, file, BUNDLED[place].0);
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        let bytes = folder.and_then(|folder| std::fs::read(folder.join(file)).ok());
        if bytes.is_none() {
            log::warn!(
                "The font {file} is not in the languages folder; its characters stay undrawn"
            );
        }
        arrive(place, file, bytes);
    }
}

/// Bundled font `place`'s bytes have come, or `None` if fetching it failed.
fn arrive(place: usize, file: &str, bytes: Option<Vec<u8>>) {
    let fetch = match bytes {
        Some(bytes) if swash::FontRef::from_index(&bytes, 0).is_some() => {
            log::info!("Fetched the font {file} ({} bytes)", bytes.len());
            Fetch::Fetched(Blob::new(Arc::new(bytes)))
        }
        Some(_) => {
            log::warn!("The fetched {file} is not a font; its characters stay undrawn");
            Fetch::Failed
        }
        None => Fetch::Failed,
    };
    let fetched = matches!(fetch, Fetch::Fetched(_));
    let mut fetches = FETCHES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, known)) = fetches.iter_mut().find(|(known, _)| *known == place) {
        *known = fetch;
    }
    if fetched {
        ARRIVALS.fetch_add(1, Ordering::Release);
    }
}

/// The files fetched before the game starts, with their bytes once fetched.
static PRELOADS: [(&str, OnceLock<&'static [u8]>); 2] = [
    (fonts::NOTO_SANS_FILE, OnceLock::new()),
    (super::fnt_fill::UNIFONT_CJK_FILE, OnceLock::new()),
];

/// A file [`preload`] fetched. The game starts only once both have come
/// ([`preloads_arrived`]), so the text drawn in it always finds them.
pub(super) fn preloaded(file: &str) -> &'static [u8] {
    PRELOADS
        .iter()
        .find(|(known, _)| *known == file)
        .and_then(|(_, bytes)| bytes.get().copied())
        .unwrap_or_else(|| panic!("{file} is drawn from before fonts_ready() resolved"))
}

/// Whether every file [`preload`] fetches has come.
pub fn preloads_arrived() -> bool {
    PRELOADS.iter().all(|(_, bytes)| bytes.get().is_some())
}

/// The URL version of `file`: the start of its SHA-256, from build.rs.
fn version(file: &str) -> &'static str {
    coverage::FONTS
        .iter()
        .map(|&(known, version, _)| (known, version))
        .chain(coverage::TABLES.iter().copied())
        .find(|(known, _)| *known == file)
        .map(|(_, version)| version)
        .expect("build.rs versions every file in src/render/fonts")
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub use browser::preload;

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
mod browser {
    use wasm_bindgen::prelude::*;

    /// Start both font requests immediately so they load alongside the ice
    /// terrain. The startup promise in the client's `web::fonts_ready` runs this once.
    pub fn preload() -> impl Future<Output = Result<JsValue, JsValue>> {
        let requests: Vec<_> = super::PRELOADS
            .iter()
            .map(|(file, slot)| {
                let path = format!("fonts/{file}?v={}", super::version(file));
                let response = wasm_bindgen_futures::JsFuture::from(
                    crate::render::web_host::fetch_package_file(&path, false),
                );
                (*file, slot, response)
            })
            .collect();
        async move {
            for (file, slot, response) in requests {
                let data = response.await.map_err(|error| {
                    JsValue::from_str(&format!("Could not fetch {file}: {error:?}"))
                })?;
                let bytes = data.unchecked_into::<js_sys::Uint8Array>().to_vec();
                if file == super::fonts::NOTO_SANS_FILE
                    && swash::FontRef::from_index(&bytes, 0).is_none()
                {
                    return Err(JsValue::from_str(&format!(
                        "The fetched {file} is not a font"
                    )));
                }
                log::info!("Fetched {file} ({} bytes)", bytes.len());
                let _ = slot.set(Vec::leak(bytes));
            }
            Ok(JsValue::UNDEFINED)
        }
    }

    /// Fetch `file`, versioned so that a browser keeps it until it changes.
    pub(super) fn fetch(place: usize, file: &'static str, version: &str) {
        let request = crate::render::web_host::fetch_package_file(
            &format!("fonts/{file}?v={version}"),
            false,
        );
        wasm_bindgen_futures::spawn_local(async move {
            let bytes = match wasm_bindgen_futures::JsFuture::from(request).await {
                Ok(bytes) => Some(js_sys::Uint8Array::new(&bytes).to_vec()),
                Err(error) => {
                    log::warn!("Could not fetch the font {file}: {error:?}");
                    None
                }
            };
            super::arrive(place, file, bytes);
        });
    }
}

#[cfg(test)]
pub(super) fn arrive_for_test(place: usize, bytes: Vec<u8>) {
    arrive(place, fonts::bundled()[place].file, Some(bytes));
}

#[cfg(test)]
pub(super) fn asked_for(place: usize) -> bool {
    let fetches = FETCHES.lock().unwrap_or_else(PoisonError::into_inner);
    fetches.iter().any(|&(known, _)| known == place)
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[cfg(packed_fonts)]
    #[test]
    fn offline_fonts_match_the_originals_on_first_use() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts");
        for (place, font) in fonts::bundled().iter().enumerate() {
            let original = std::fs::read(dir.join(font.file)).unwrap();
            if place == 0 {
                assert!(font.data.unwrap() == original);
            } else {
                assert!(font.data.is_none());
                fetch(place, None);
                assert!(fetched(place).unwrap().data() == original, "{}", font.file);
            }
        }
        let table = super::super::fnt_fill::UNIFONT_CJK_FILE;
        assert!(fonts::unpack(table) == std::fs::read(dir.join(table)).unwrap());
    }

    /// build.rs reads each bundled font's character map as swash, which draws
    /// the glyphs, does.
    #[test]
    fn coverage_matches_each_fonts_character_map() {
        for (font, (_, ranges)) in fonts::bundled().iter().zip(BUNDLED.iter()) {
            #[cfg(packed_fonts)]
            let unpacked = fonts::unpack(font.file);
            #[cfg(packed_fonts)]
            let data = unpacked.as_slice();
            #[cfg(not(packed_fonts))]
            let data = font.data.expect("native builds embed every font");
            let font_ref = swash::FontRef::from_index(data, 0).expect("bundled font parses");
            let mut mapped = BTreeSet::new();
            font_ref.charmap().enumerate(|cp, glyph| {
                if glyph != 0 {
                    mapped.insert(cp);
                }
            });
            let read: BTreeSet<u32> = ranges
                .iter()
                .flat_map(|&(start, end)| start..=end)
                .collect();
            assert_eq!(read, mapped, "{}", font.file);
        }
    }

    /// The browser build fetches each preloaded file by its URL version;
    /// build.rs gives the glyph table one beside the fonts'.
    #[test]
    fn every_preloaded_file_has_a_url_version() {
        for (file, _) in &PRELOADS {
            assert_eq!(version(file).len(), 16, "{file}");
        }
    }
}
