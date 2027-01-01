//! The launcher's content decoder ([`DecoderModule`], `vera:decoder@1.0`) behind the engine's
//! [`content_crypt::Decoder`]: installed at start-up (or between idle browser/headless runs)
//! from the [`Handoff`] the launcher sends, before anything reads a mod or a map.
//!
//! If any guest call traps, exhausts its operation budget, or exceeds its wall-clock deadline,
//! the guest instance is discarded and all previously issued handles are invalidated; the next
//! `open` cleanly reloads a fresh instance from the saved handoff so corrupted guest memory or
//! globals can never poison subsequent decryptions.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use vera20k_wasm_ext::DecoderModule;

use crate::util::content_crypt::{self, Decoder, Handoff};

struct DecoderState {
    module: Option<DecoderModule>,
    /// Host-issued unique handles mapped to guest handles in the active
    /// `module`. Cleared whenever `module` is discarded after a fault so stale
    /// handles can never alias newly opened files on a reloaded instance.
    handles: HashMap<u32, u32>,
    next_handle: u32,
}

impl DecoderState {
    fn new(module: DecoderModule) -> Self {
        Self {
            module: Some(module),
            handles: HashMap::new(),
            next_handle: 1,
        }
    }

    fn alloc_handle(&mut self) -> Result<u32, String> {
        let start = self.next_handle;
        loop {
            let candidate = self.next_handle;
            self.next_handle = self.next_handle.wrapping_add(1);
            if self.next_handle == 0 {
                self.next_handle = 1;
            }
            if candidate != 0 && !self.handles.contains_key(&candidate) {
                return Ok(candidate);
            }
            if self.next_handle == start {
                return Err("too many open encrypted files".into());
            }
        }
    }

    fn ensure_module(&mut self, handoff: &Handoff) -> Result<&mut DecoderModule, String> {
        if self.module.is_none() {
            let reloaded = DecoderModule::load(&handoff.decoder, handoff.session.clone())
                .map_err(|error| format!("the launcher's content decoder could not reload: {error}"))?;
            self.module = Some(reloaded);
        }
        self.module
            .as_mut()
            .ok_or_else(|| "the content decoder is unavailable".to_owned())
    }

    fn finish_call(&mut self) {
        if let Some(module) = self.module.as_mut() {
            for line in module.take_log() {
                log::debug!("Content decoder: {line}");
            }
            if module.is_faulted() {
                log::warn!("Content decoder faulted; discarding instance for clean reload");
                self.module = None;
                self.handles.clear();
            }
        }
    }
}

struct WasmDecoder {
    handoff: Arc<Handoff>,
    state: Mutex<DecoderState>,
}

impl WasmDecoder {
    fn new(handoff: Arc<Handoff>) -> Result<Self, String> {
        let module = DecoderModule::load(&handoff.decoder, handoff.session.clone())
            .map_err(|error| format!("the launcher's content decoder does not load: {error}"))?;
        Ok(Self {
            handoff,
            state: Mutex::new(DecoderState::new(module)),
        })
    }
}

impl Decoder for WasmDecoder {
    fn open(&self, header: &[u8]) -> Result<u32, String> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "the content decoder failed earlier".to_owned())?;
        let module = state.ensure_module(&self.handoff)?;
        let result = module.open(header);
        state.finish_call();
        let guest_handle = result?;
        let host_handle = match state.alloc_handle() {
            Ok(handle) => handle,
            Err(error) => {
                if let Some(module) = state.module.as_mut() {
                    module.close(guest_handle);
                    state.finish_call();
                }
                return Err(error);
            }
        };
        state.handles.insert(host_handle, guest_handle);
        Ok(host_handle)
    }

    fn decrypt_block(
        &self,
        file: u32,
        index: u64,
        sealed: &[u8],
        plain: &mut [u8],
    ) -> Result<usize, String> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "the content decoder failed earlier".to_owned())?;
        let Some(&guest_handle) = state.handles.get(&file) else {
            return Err("the encrypted file handle is no longer valid".into());
        };
        let Some(module) = state.module.as_mut() else {
            return Err("the encrypted file handle is no longer valid".into());
        };
        let result = module.decrypt_block(guest_handle, index, sealed, plain);
        state.finish_call();
        result
    }

    fn close(&self, file: u32) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let Some(guest_handle) = state.handles.remove(&file) else {
            return;
        };
        if let Some(module) = state.module.as_mut() {
            module.close(guest_handle);
            state.finish_call();
        }
    }
}

/// Loads the decoder the launcher handed over and installs it once for this
/// process, refusing a second installation.
pub fn install_once(handoff: Handoff) -> Result<(), String> {
    if content_crypt::installed() {
        return Err("a content decoder is already installed".into());
    }
    let handoff = Arc::new(handoff);
    let decoder = WasmDecoder::new(Arc::clone(&handoff))?;
    content_crypt::install_once(Arc::new(decoder), handoff)?;
    log::info!("Content decoder installed");
    Ok(())
}

/// Loads the decoder the launcher handed over and installs it, replacing any
/// earlier decoder and clearing the decrypted block cache. Used at idle
/// boundaries between browser launches or Android headless commands.
pub fn install_replacing(handoff: Handoff) -> Result<(), String> {
    let handoff = Arc::new(handoff);
    let decoder = WasmDecoder::new(Arc::clone(&handoff))?;
    content_crypt::install_replacing(Arc::new(decoder), handoff);
    log::info!("Content decoder installed");
    Ok(())
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    /// Encodes a minimal valid `vera:decoder@1.0` module with mutable globals
    /// `$dirty`, `$next_handle`, `$closed_handle`:
    /// - `buffer(len)` -> `1024`
    /// - `open(ptr, len)` -> increments `$next_handle` and returns it (1, 2, ...)
    /// - `decrypt_block(h, idx, in_ptr, len, out_ptr)`:
    ///   - if `idx == 1`: sets `$dirty = 0x33` and traps (`unreachable`)
    ///   - if `h == $closed_handle`: returns `-1`
    ///   - else writes `mem[out_ptr] = mem[in_ptr] ^ $dirty ^ h` and returns `1`
    /// - `close(h)` -> sets `$closed_handle = h`
    fn trapping_decoder_wasm() -> Vec<u8> {
        fn push_section(out: &mut Vec<u8>, id: u8, payload: &[u8]) {
            out.push(id);
            push_u32_leb(out, payload.len() as u32);
            out.extend_from_slice(payload);
        }
        fn push_u32_leb(out: &mut Vec<u8>, mut v: u32) {
            loop {
                let mut byte = (v & 0x7f) as u8;
                v >>= 7;
                if v != 0 {
                    byte |= 0x80;
                }
                out.push(byte);
                if v == 0 {
                    break;
                }
            }
        }
        fn push_str(out: &mut Vec<u8>, s: &str) {
            push_u32_leb(out, s.len() as u32);
            out.extend_from_slice(s.as_bytes());
        }
        fn push_body(out: &mut Vec<u8>, code: &[u8]) {
            // 0 locals + code bytes
            push_u32_leb(out, (1 + code.len()) as u32);
            out.push(0x00);
            out.extend_from_slice(code);
        }

        let mut wasm = b"\0asm\x01\0\0\0".to_vec();

        // Type section (4 signatures)
        let mut types = Vec::new();
        types.push(4);
        types.extend_from_slice(&[0x60, 1, 0x7f, 1, 0x7f]); // 0: (i32) -> i32
        types.extend_from_slice(&[0x60, 2, 0x7f, 0x7f, 1, 0x7f]); // 1: (i32, i32) -> i32
        types.extend_from_slice(&[0x60, 5, 0x7f, 0x7e, 0x7f, 0x7f, 0x7f, 1, 0x7f]); // 2: decrypt_block
        types.extend_from_slice(&[0x60, 1, 0x7f, 0]); // 3: (i32) -> ()
        push_section(&mut wasm, 1, &types);

        // Function section (funcs 0..=3 -> types 0..=3)
        push_section(&mut wasm, 3, &[4, 0, 1, 2, 3]);

        // Memory section (1 memory, min 1 page)
        push_section(&mut wasm, 5, &[1, 0x00, 1]);

        // Global section: 3 mutable i32 globals initialized to 0
        let mut globals = vec![3];
        for _ in 0..3 {
            globals.extend_from_slice(&[0x7f, 0x01, 0x41, 0x00, 0x0b]);
        }
        push_section(&mut wasm, 6, &globals);

        // Export section
        let mut exports = vec![5];
        push_str(&mut exports, "memory");
        exports.extend_from_slice(&[0x02, 0]);
        for (name, idx) in [("buffer", 0), ("open", 1), ("decrypt_block", 2), ("close", 3)] {
            push_str(&mut exports, name);
            exports.extend_from_slice(&[0x00, idx]);
        }
        push_section(&mut wasm, 7, &exports);

        // Code section
        let mut code = vec![4];
        // func 0: buffer -> i32.const 1024; end
        push_body(&mut code, &[0x41, 0x80, 0x08, 0x0b]);
        // func 1: open -> $next_handle += 1; return $next_handle
        push_body(&mut code, &[0x23, 0x01, 0x41, 0x01, 0x6a, 0x24, 0x01, 0x23, 0x01, 0x0b]);
        // func 2: decrypt_block
        push_body(
            &mut code,
            &[
                // if idx == 1 { $dirty = 0x33; unreachable; }
                0x20, 0x01, 0x42, 0x01, 0x51, 0x04, 0x40, 0x41, 0x33, 0x24, 0x00, 0x00, 0x0b,
                // if h == $closed_handle { return -1; }
                0x20, 0x00, 0x23, 0x02, 0x46, 0x04, 0x40, 0x41, 0x7f, 0x0f, 0x0b,
                // mem[out_ptr] = mem[in_ptr] ^ $dirty ^ h; return 1
                0x20, 0x04, 0x20, 0x02, 0x2d, 0x00, 0x00, 0x23, 0x00, 0x73, 0x20, 0x00, 0x73,
                0x3a, 0x00, 0x00, 0x41, 0x01, 0x0b,
            ],
        );
        // func 3: close(h) -> $closed_handle = h
        push_body(&mut code, &[0x20, 0x00, 0x24, 0x02, 0x0b]);
        push_section(&mut wasm, 10, &code);

        wasm
    }

    #[test]
    fn trap_discards_corrupted_instance_reloads_cleanly_and_isolates_stale_handles() {
        let handoff = Arc::new(Handoff {
            decoder: trapping_decoder_wasm(),
            session: Vec::new(),
        });
        let decoder = WasmDecoder::new(handoff).unwrap();

        let h1 = decoder.open(b"hdr").unwrap();
        let mut out = [0u8; 1];
        assert_eq!(decoder.decrypt_block(h1, 0, &[0x10], &mut out).unwrap(), 1);
        assert_eq!(out, [0x10 ^ 1]);

        // Block 1 mutates `$dirty = 0x33` and traps; the corrupted instance is discarded.
        let err = decoder.decrypt_block(h1, 1, &[0x10], &mut out).unwrap_err();
        assert!(err.contains("unreachable"), "{err}");

        // Stale handle from before the trap is rejected rather than hitting a reloaded instance.
        assert!(decoder.decrypt_block(h1, 0, &[0x10], &mut out).is_err());

        // Next open reloads a fresh instance (`$dirty == 0`, guest handle 1 again, new host handle).
        let h2 = decoder.open(b"hdr").unwrap();
        assert_ne!(h1, h2);
        assert_eq!(decoder.decrypt_block(h2, 0, &[0x10], &mut out).unwrap(), 1);
        assert_eq!(out, [0x10 ^ 1], "reloaded instance must not retain pre-trap globals");

        // Closing the stale handle must not close `h2` even though both mapped to guest handle 1.
        decoder.close(h1);
        assert_eq!(decoder.decrypt_block(h2, 0, &[0x20], &mut out).unwrap(), 1);
        assert_eq!(out, [0x20 ^ 1]);

        // Closing `h2` itself invalidates it cleanly.
        decoder.close(h2);
        assert!(decoder.decrypt_block(h2, 0, &[0x20], &mut out).is_err());
    }
}
