//! Browser transport for the same chooser, parsing and download checks as desktop.
use super::*;
use js_sys::{Function, Uint8Array};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/map_library.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = readLibrary)]
    async fn read_library(
        key: &str,
        limit: usize,
        progress: Option<&Function>,
    ) -> Result<Uint8Array, JsValue>;
}

async fn read(key: &str, limit: usize, progress: Option<&Function>) -> Result<Vec<u8>> {
    let bytes = read_library(key, limit, progress)
        .await
        .map_err(|_| anyhow::anyhow!("could not download {key} from the map library"))?;
    Ok(bytes.to_vec())
}

/// Return to the frame loop immediately. The existing phases own retries and
/// deliver results on a later frame, just as they do for the native workers.
fn start<T: 'static>(
    work: impl Future<Output = Result<T>> + 'static,
) -> Option<Receiver<Result<T>>> {
    let (send, receive) = std::sync::mpsc::channel();
    wasm_bindgen_futures::spawn_local(async move {
        let _ = send.send(work.await);
    });
    Some(receive)
}

pub(super) fn catalog(
    config: &crate::app::config::Config,
) -> Option<Receiver<Result<Vec<OnlineMap>>>> {
    config.game_config()?;
    start(async { read_catalog(&read("catalog", CATALOG_LIMIT as usize, None).await?) })
}

pub(super) fn dimensions() -> Option<Receiver<Result<HashMap<String, [u16; 2]>>>> {
    start(async { fetch::parse_dimensions(&read("index", INDEX_LIMIT as usize, None).await?) })
}

pub(super) fn categories() -> Option<Receiver<Result<HashMap<String, Vec<String>>>>> {
    start(async {
        fetch::parse_categories(&read("categories", CATEGORY_LIMIT as usize, None).await?)
    })
}

pub(super) fn download(
    map: OnlineMap,
    cancel: Arc<AtomicBool>,
    received: Arc<AtomicUsize>,
) -> Option<Receiver<Result<Vec<u8>>>> {
    start(async move {
        let progress = Closure::<dyn Fn(usize) -> bool>::new(move |size| {
            received.store(size, Ordering::Relaxed);
            !cancel.load(Ordering::Relaxed)
        });
        let key = format!("maps/{}", map.sha256);
        let bytes = read(
            &key,
            map.byte_length,
            Some(progress.as_ref().unchecked_ref()),
        )
        .await?;
        fetch::verify_map(bytes, &map.sha256, map.byte_length)
    })
}
