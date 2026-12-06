//! The retail files the page keeps in its origin private file system, read
//! on demand (`mount_retail`, docs/en/wasm.md "Game files"). The reader is the
//! snippet beside this file: its worker holds the files open, and a read
//! blocks the calling thread for the few milliseconds it takes, as a read of
//! a memory-mapped page does on the desktop. `util::file_system` mounts each
//! file as an [`ExternalFile`] and `MixArchive` reads an archive's index when
//! it opens and each entry when first asked for, so wasm memory holds what the
//! game uses, not the files.

use std::cell::Cell;
use std::path::PathBuf;

use wasm_bindgen::prelude::*;

use crate::util::file_system::{self, ExternalFile};

#[wasm_bindgen(module = "/src/web/retail_reader.js")]
extern "C" {
    #[wasm_bindgen(js_name = veraMountRetail)]
    fn open_files(files: &js_sys::Array, first: u32) -> js_sys::Promise;
    #[wasm_bindgen(js_name = veraReadRetail, catch)]
    fn read_file(id: u32, offset: f64, into: &mut [u8]) -> Result<(), JsValue>;
}

thread_local! {
    /// The id of the next file mounted. Ids are never reused, so an archive
    /// opened before a new mount reads nothing rather than another file.
    static NEXT_ID: Cell<u32> = const { Cell::new(0) };
    /// Mounts not yet resolved: no game starts on files half open.
    static MOUNTING: Cell<u32> = const { Cell::new(0) };
}

/// Whether a `mount_retail` is still opening its files.
pub(crate) fn mounting() -> bool {
    MOUNTING.with(Cell::get) > 0
}

/// Mount `handles` (OPFS `FileSystemFileHandle`s) at `paths`, in place of the
/// files mounted before. Resolves once the reader has opened them all.
pub(crate) fn mount(paths: Vec<PathBuf>, handles: js_sys::Array) -> js_sys::Promise {
    use wasm_bindgen_futures::JsFuture;
    file_system::set_external_reader(read_at);
    // The reader closes the files mounted before as it opens these.
    file_system::forget_external();
    let count = u32::try_from(paths.len()).unwrap_or(u32::MAX);
    let first = NEXT_ID.with(|next| {
        let first = next.get();
        next.set(first.saturating_add(count));
        first
    });
    MOUNTING.with(|mounting| mounting.set(mounting.get() + 1));
    let opened = JsFuture::from(open_files(&handles, first));
    wasm_bindgen_futures::future_to_promise(async move {
        let sizes = opened.await;
        MOUNTING.with(|mounting| mounting.set(mounting.get() - 1));
        let sizes: js_sys::Array = sizes?.dyn_into()?;
        let mut total = 0;
        let files: Vec<_> = paths
            .into_iter()
            .zip(sizes.iter())
            .enumerate()
            .map(|(index, (path, size))| {
                let len = size.as_f64().unwrap_or_default() as u64;
                total += len;
                (path, ExternalFile::new(first + index as u32, len))
            })
            .collect();
        log::info!(
            "Mounted {} game files ({} MiB), read as the game asks",
            files.len(),
            total >> 20
        );
        file_system::mount_external(files);
        Ok(JsValue::UNDEFINED)
    })
}

/// `file_system`'s reader: fill `into` from `offset` of file `id`.
fn read_at(id: u32, offset: u64, into: &mut [u8]) -> std::io::Result<()> {
    read_file(id, offset as f64, into).map_err(|error| {
        let message = error
            .dyn_ref::<js_sys::Error>()
            .map(|error| String::from(error.message()))
            .or_else(|| error.as_string())
            .unwrap_or_else(|| format!("{error:?}"));
        std::io::Error::other(message)
    })
}
