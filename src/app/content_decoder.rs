//! The launcher's content decoder ([`DecoderModule`], `vera:decoder@1.0`) behind the engine's
//! [`content_crypt::Decoder`]: installed once at start-up from the [`Handoff`] the launcher
//! sends, before anything reads a mod or a map.

use std::sync::{Arc, Mutex};

use vera20k_wasm_ext::DecoderModule;

use crate::util::content_crypt::{self, Decoder, Handoff};

struct WasmDecoder(Mutex<DecoderModule>);

impl WasmDecoder {
    fn with<T>(&self, f: impl FnOnce(&mut DecoderModule) -> Result<T, String>) -> Result<T, String> {
        let mut module = self.0.lock().map_err(|_| "the content decoder failed earlier".to_owned())?;
        let result = f(&mut module);
        for line in module.take_log() {
            log::debug!("Content decoder: {line}");
        }
        result
    }
}

impl Decoder for WasmDecoder {
    fn open(&self, header: &[u8]) -> Result<u32, String> {
        self.with(|module| module.open(header))
    }

    fn decrypt_block(&self, file: u32, index: u64, sealed: &[u8], plain: &mut [u8]) -> Result<usize, String> {
        self.with(|module| module.decrypt_block(file, index, sealed, plain))
    }

    fn close(&self, file: u32) {
        let _ = self.with(|module| {
            module.close(file);
            Ok(())
        });
    }
}

/// Loads the decoder the launcher handed over and makes every encrypted file open with it.
pub fn install(handoff: Handoff) -> Result<(), String> {
    let module = DecoderModule::load(&handoff.decoder, handoff.session.clone())
        .map_err(|error| format!("the launcher's content decoder does not load: {error}"))?;
    content_crypt::install(Arc::new(WasmDecoder(Mutex::new(module))), handoff);
    log::info!("Content decoder installed");
    Ok(())
}
