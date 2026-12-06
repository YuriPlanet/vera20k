//! AV1 video decoding for `.webm` movie replacements (`assets::webm_file`).
//!
//! VERA extension, no native counterpart. Decoder choice: `rav1d` (BSD-2,
//! the Rust port of VideoLAN's dav1d, maintained by Prossimo), built without
//! its `asm` feature: pure Rust, no C compiler, assembler or NASM for any
//! target, so the desktop and Android builds compile it alike. (The
//! crates.io 1.1.0 package also lacks `src/arm/asm-offsets.h`, so its
//! aarch64 assembly does not build.) Its only API is dav1d's C ABI, called
//! here directly. Single-threaded, a 800x600 movie decodes at about 150
//! frames a second on an Apple M-series core; retail movies run at 15.
//!
//! Each decoded picture is copied into a [`BinkFrame`], the YUV 4:2:0 frame
//! the movie surface already converts to RGBA. A wasm build has no
//! decoder: [`Av1Decoder::new`] refuses there, and `assets::movie_media`
//! never opens a replacement, so the Bink movie plays.

use crate::assets::bink_decode::BinkFrame;
use crate::assets::error::AssetError;

/// Maximum picture dimensions accepted (matching `BinkFile`).
const MAX_WIDTH: u32 = 7680;
const MAX_HEIGHT: u32 = 4800;

fn invalid(reason: impl Into<String>) -> AssetError {
    AssetError::WebmMovieError {
        reason: reason.into(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::mem::MaybeUninit;
    use std::ptr::NonNull;

    use rav1d::include::dav1d::data::Dav1dData;
    use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dLogger, Dav1dSettings};
    use rav1d::include::dav1d::headers::DAV1D_PIXEL_LAYOUT_I420;
    use rav1d::include::dav1d::picture::Dav1dPicture;
    use rav1d::src::lib::{
        dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_flush,
        dav1d_get_picture, dav1d_open, dav1d_picture_unref, dav1d_send_data,
    };

    use crate::assets::bink_decode::ColorRange;

    use super::{AssetError, BinkFrame, MAX_HEIGHT, MAX_WIDTH, invalid};

    /// An empty frame of the movie's size, black in limited range.
    fn black_frame(width: u32, height: u32) -> Result<BinkFrame, AssetError> {
        if width == 0 || height == 0 || width > MAX_WIDTH || height > MAX_HEIGHT {
            return Err(invalid(format!("unusable picture size {width}x{height}")));
        }
        let (w, h) = (width as usize, height as usize);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let y_len = w
            .checked_mul(h)
            .ok_or_else(|| invalid("picture size overflow"))?;
        let uv_len = cw
            .checked_mul(ch)
            .ok_or_else(|| invalid("picture size overflow"))?;
        Ok(BinkFrame {
            width,
            height,
            color_range: ColorRange::Mpeg,
            y: vec![16; y_len].into_boxed_slice(),
            stride_y: w,
            u: vec![128; uv_len].into_boxed_slice(),
            stride_uv: cw,
            v: vec![128; uv_len].into_boxed_slice(),
        })
    }

    /// dav1d's `DAV1D_ERR(EAGAIN)`: the call needs the other half first.
    fn is_again(code: i32) -> bool {
        code == -libc::EAGAIN
    }

    pub struct Av1Decoder {
        context: Option<Dav1dContext>,
        pub cur: BinkFrame,
    }

    // SAFETY: the context is used only through `&mut self` (one caller at a
    // time) and is single-threaded (`n_threads = 1`), so moving the owner to
    // another thread moves every use with it. rav1d's context is itself
    // `Send + Sync` behind the raw pointer.
    unsafe impl Send for Av1Decoder {}

    impl Av1Decoder {
        pub fn new(width: u32, height: u32) -> Result<Self, AssetError> {
            let cur = black_frame(width, height)?;
            let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
            let mut context: Option<Dav1dContext> = None;
            // SAFETY: `dav1d_default_settings` writes every field of the
            // settings; `dav1d_open` reads them and writes the context.
            let result = unsafe {
                dav1d_default_settings(NonNull::from(&mut settings).cast());
                let mut settings = settings.assume_init();
                settings.n_threads = 1;
                settings.max_frame_delay = 1;
                // Reject crafted bitstreams claiming huge dimensions before
                // rav1d allocates picture planes.
                settings.frame_size_limit = width.saturating_mul(height).max(1);
                settings.logger = Dav1dLogger::new(None, None);
                dav1d_open(NonNull::new(&mut context), NonNull::new(&mut settings))
            };
            if result.0 != 0 || context.is_none() {
                return Err(invalid(format!("AV1 decoder did not open ({})", result.0)));
            }
            Ok(Self { context, cur })
        }

        /// Decode one temporal unit; on success `cur` holds its picture.
        pub fn decode_frame(&mut self, packet: &[u8]) -> Result<&BinkFrame, AssetError> {
            if packet.is_empty() {
                return Err(invalid("empty AV1 packet"));
            }
            let mut data = Dav1dData::default();
            // SAFETY: `dav1d_data_create` returns a buffer of `packet.len()`
            // bytes owned by `data`, or null.
            let buffer = unsafe { dav1d_data_create(NonNull::new(&mut data), packet.len()) };
            if buffer.is_null() {
                return Err(invalid("AV1 packet allocation failed"));
            }
            // SAFETY: `buffer` holds `packet.len()` writable bytes.
            unsafe { std::ptr::copy_nonoverlapping(packet.as_ptr(), buffer, packet.len()) };
            let mut shown = false;
            let mut drained_once = false;
            let result = 'feed: loop {
                // SAFETY: the context is open; `data` is a valid dav1d buffer.
                let sent = unsafe { dav1d_send_data(self.context, NonNull::new(&mut data)) };
                if sent.0 != 0 && !is_again(sent.0) {
                    break Err(invalid(format!("AV1 packet rejected ({})", sent.0)));
                }
                let mut got_any = false;
                loop {
                    match self.take_picture() {
                        Ok(true) => {
                            got_any = true;
                            shown = true;
                        }
                        Ok(false) => break,
                        Err(err) => break 'feed Err(err),
                    }
                }
                if sent.0 == 0 {
                    break Ok(());
                }
                if got_any {
                    drained_once = false;
                } else if !drained_once {
                    // First `take_picture` after EAGAIN may have drained a
                    // trailing non-display OBU from an earlier packet; retry once.
                    drained_once = true;
                } else {
                    // Repeated EAGAIN with no picture or input drained would loop forever.
                    break Err(invalid("AV1 decoder stalled"));
                }
            };
            // SAFETY: `data` is a dav1d buffer, possibly already consumed.
            unsafe { dav1d_data_unref(NonNull::new(&mut data)) };
            result?;
            if shown {
                Ok(&self.cur)
            } else {
                Err(invalid("AV1 packet produced no picture"))
            }
        }

        /// Copy a ready picture into `cur`; false when none is ready.
        fn take_picture(&mut self) -> Result<bool, AssetError> {
            let mut picture = Dav1dPicture::default();
            // SAFETY: the context is open; `picture` is written on success.
            let got = unsafe { dav1d_get_picture(self.context, NonNull::new(&mut picture)) };
            if is_again(got.0) {
                return Ok(false);
            }
            if got.0 != 0 {
                return Err(invalid(format!("AV1 picture failed ({})", got.0)));
            }
            let copied = self.copy_picture(&picture);
            // SAFETY: `picture` came from `dav1d_get_picture`.
            unsafe { dav1d_picture_unref(NonNull::new(&mut picture)) };
            copied.map(|()| true)
        }

        fn copy_picture(&mut self, picture: &Dav1dPicture) -> Result<(), AssetError> {
            let frame = &mut self.cur;
            let p = &picture.p;
            if p.bpc != 8 || p.layout != DAV1D_PIXEL_LAYOUT_I420 {
                return Err(invalid("only 8-bit 4:2:0 AV1 is played"));
            }
            if p.w != frame.width as i32 || p.h != frame.height as i32 {
                return Err(invalid(format!(
                    "AV1 picture {}x{} differs from the track's {}x{}",
                    p.w, p.h, frame.width, frame.height
                )));
            }
            let (Some(y), Some(u), Some(v)) = (picture.data[0], picture.data[1], picture.data[2])
            else {
                return Err(invalid("AV1 picture without planes"));
            };
            if let Some(header) = picture.seq_hdr {
                // SAFETY: the sequence header lives as long as the picture.
                let full = unsafe { header.as_ref() }.color_range != 0;
                frame.color_range = if full {
                    ColorRange::Jpeg
                } else {
                    ColorRange::Mpeg
                };
            }
            let (w, h) = (frame.width as usize, frame.height as usize);
            let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
            // SAFETY: dav1d guarantees `h` rows of `stride[0]` bytes for luma
            // and `ch` rows of `stride[1]` bytes per chroma plane, each row at
            // least as wide as the picture.
            unsafe {
                copy_plane(
                    y.cast(),
                    picture.stride[0],
                    w,
                    h,
                    &mut frame.y,
                    frame.stride_y,
                );
                copy_plane(
                    u.cast(),
                    picture.stride[1],
                    cw,
                    ch,
                    &mut frame.u,
                    frame.stride_uv,
                );
                copy_plane(
                    v.cast(),
                    picture.stride[1],
                    cw,
                    ch,
                    &mut frame.v,
                    frame.stride_uv,
                );
            }
            Ok(())
        }

        /// Forget every reference frame before playing from the start again.
        pub fn flush(&mut self) {
            if let Some(context) = self.context {
                // SAFETY: the context is open until `drop`.
                unsafe { dav1d_flush(context) };
            }
        }
    }

    /// # Safety
    /// `source` must address `rows` rows of `stride` bytes, each at least
    /// `width` long.
    unsafe fn copy_plane(
        source: NonNull<u8>,
        stride: isize,
        width: usize,
        rows: usize,
        out: &mut [u8],
        out_stride: usize,
    ) {
        for row in 0..rows {
            // SAFETY: the caller guarantees the row lies inside the plane.
            let line = unsafe {
                std::slice::from_raw_parts(source.as_ptr().offset(row as isize * stride), width)
            };
            out[row * out_stride..row * out_stride + width].copy_from_slice(line);
        }
    }

    impl Drop for Av1Decoder {
        fn drop(&mut self) {
            // SAFETY: the context came from `dav1d_open` and is closed once.
            unsafe { dav1d_close(NonNull::new(&mut self.context)) };
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::Av1Decoder;

/// A wasm build carries no AV1 decoder; its movies play from Bink.
#[cfg(target_arch = "wasm32")]
pub struct Av1Decoder {
    pub cur: BinkFrame,
}

#[cfg(target_arch = "wasm32")]
impl Av1Decoder {
    pub fn new(_width: u32, _height: u32) -> Result<Self, AssetError> {
        Err(invalid("this build has no AV1 decoder"))
    }

    pub fn decode_frame(&mut self, _packet: &[u8]) -> Result<&BinkFrame, AssetError> {
        Err(invalid("this build has no AV1 decoder"))
    }

    pub fn flush(&mut self) {}
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn a_new_decoder_shows_black_until_its_first_picture() {
        let decoder = Av1Decoder::new(6, 4).unwrap();
        assert_eq!((decoder.cur.width, decoder.cur.height), (6, 4));
        assert!(decoder.cur.y.iter().all(|&y| y == 16));
        assert_eq!(decoder.cur.u.len(), 3 * 2);
    }

    #[test]
    fn garbage_is_refused_without_a_panic() {
        let mut decoder = Av1Decoder::new(16, 16).unwrap();
        assert!(decoder.decode_frame(&[0xFF; 32]).is_err());
        assert!(decoder.decode_frame(&[]).is_err());
    }
}
