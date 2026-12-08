//! Hidden replay-to-video run: replay a recorded match through the ordinary
//! playback cursor, read the composed game frames back off the GPU and stream
//! them into ffmpeg. Nothing here changes simulation or replay ownership.

#[cfg(feature = "video")]
pub(crate) mod audio;
pub(crate) mod encoder;
pub(crate) mod session;
pub(crate) mod watermark;
