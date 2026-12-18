//! Encrypted content: map and mod files a distributor ships encrypted, which the game reads
//! through a decoder the launcher hands it at start-up.
//!
//! An encrypted file keeps its name and starts with [`MAGIC`]. A fixed header ([`Header`]) and
//! the decoder's own header come first, then the blocks: `block_size` bytes of plaintext each
//! (the last one shorter), each sealed and followed by a `tag_len`-byte tag. The game knows no
//! algorithm: it hands the whole header and one sealed block at a time to the [`Decoder`]
//! installed at start-up ([`install_once`], or [`install_replacing`] at idle host boundaries; a
//! Wasm module, `vera:decoder@1.0`, see `vera20k_wasm_ext`) and
//! keeps the plaintext only in memory. Blocks are read as a reader asks for them, so an archive
//! is never decrypted whole; a few recent blocks are kept ([`CACHE_BLOCKS`], [`CACHE_MAX_BYTES`]). Without a decoder
//! such a file does not open ([`is_missing_decoder`]).
//!
//! Every player of a match holds the same encrypted bytes, so whatever identifies a file by its
//! bytes on disk (a map's SHA-256, the mod file digest) hashes them as they are.
//!
//! The launcher hands the decoder over as a [`Handoff`]: on the desktop on standard input with
//! [`STDIN_FLAG`], which a process the game starts again is passed in turn ([`pass_to_child`]).

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

/// The first bytes of an encrypted file.
pub const MAGIC: [u8; 8] = *b"VERAENC1";
/// The fixed header: magic, header length (u32), block size (u32), tag length (u16), two
/// reserved bytes, plaintext length (u64), length of the decoder's header (u32); little-endian.
pub const FIXED_LEN: usize = 32;
const MAX_HEADER: u64 = 64 << 10;
const MAX_BLOCK: u32 = 16 << 20;
const MAX_TAG: u16 = 64;
/// Decrypted blocks kept across files, the most recently used ones: an
/// archive's neighbouring entries, read one after another while a match loads, share a block.
pub const CACHE_BLOCKS: usize = 8;
/// Total decrypted plaintext bytes kept in the block cache across all open files
/// (enough for two maximum-sized blocks without thrashing on alternating reads).
pub const CACHE_MAX_BYTES: usize = 32 << 20;

/// The command-line switch that hands the decoder over on standard input.
pub const STDIN_FLAG: &str = "--content-decoder-stdin";
/// Maximum time to wait for a piped content decoder handoff on standard input.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub const STDIN_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const HANDOFF_MAGIC: [u8; 4] = *b"VDEC";
const MAX_HANDOFF_PART: usize = 16 << 20;

/// Whether `prefix`, a file's first bytes, marks it encrypted.
pub fn is_encrypted(prefix: &[u8]) -> bool {
    prefix.starts_with(&MAGIC)
}

/// What the game asks of the launcher's decoder. Calls may come from any thread; an
/// implementation serializes them itself.
pub trait Decoder: Send + Sync {
    /// Opens the file whose whole header is `header`: the decoder's handle for it.
    fn open(&self, header: &[u8]) -> Result<u32, String>;
    /// Block `index`'s plaintext into `plain`, from its sealed bytes (the block, then its tag);
    /// the plaintext's length.
    fn decrypt_block(&self, file: u32, index: u64, sealed: &[u8], plain: &mut [u8]) -> Result<usize, String>;
    fn close(&self, file: u32);
}

#[derive(Clone)]
struct InstalledDecoder {
    decoder: Arc<dyn Decoder>,
    handoff: Arc<Handoff>,
}

struct DecoderSlot {
    inner: RwLock<Option<InstalledDecoder>>,
}

impl DecoderSlot {
    const fn new() -> Self {
        Self {
            inner: RwLock::new(None),
        }
    }

    fn install_once(
        &self,
        decoder: Arc<dyn Decoder>,
        handoff: Arc<Handoff>,
        cache: &Mutex<BlockCache>,
    ) -> Result<(), String> {
        let mut slot = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_some() {
            return Err("a content decoder is already installed".into());
        }
        *slot = Some(InstalledDecoder { decoder, handoff });
        cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        Ok(())
    }

    fn install_replacing(
        &self,
        decoder: Arc<dyn Decoder>,
        handoff: Arc<Handoff>,
        cache: &Mutex<BlockCache>,
    ) {
        let mut slot = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *slot = Some(InstalledDecoder { decoder, handoff });
        cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    fn installed(&self) -> bool {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    fn decoder(&self) -> io::Result<Arc<dyn Decoder>> {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|installed| Arc::clone(&installed.decoder))
            .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, MissingDecoder))
    }

    fn handoff(&self) -> Option<Arc<Handoff>> {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|installed| Arc::clone(&installed.handoff))
    }
}

static INSTALLED: DecoderSlot = DecoderSlot::new();

/// Installs `decoder` and its `handoff` once for this process; refuses a
/// second installation so a running desktop or Android game cannot swap its
/// decoder mid-process.
pub fn install_once(decoder: Arc<dyn Decoder>, handoff: Arc<Handoff>) -> Result<(), String> {
    INSTALLED.install_once(decoder, handoff, &CACHE)
}

/// Installs `decoder` and its `handoff`, replacing any earlier decoder and
/// clearing the decrypted block cache so blocks from an earlier session are
/// never reused. Intended for idle boundaries between runs (browser host and
/// Android headless probes).
pub fn install_replacing(decoder: Arc<dyn Decoder>, handoff: Arc<Handoff>) {
    INSTALLED.install_replacing(decoder, handoff, &CACHE);
}

/// Whether a decoder is installed.
pub fn installed() -> bool {
    INSTALLED.installed()
}

/// Whether the file at `path` is encrypted; false when it cannot be read.
pub fn file_is_encrypted(path: &Path) -> bool {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        let mut prefix = [0u8; MAGIC.len()];
        std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut prefix)).is_ok() && is_encrypted(&prefix)
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        crate::util::file_system::read_range(path, 0, MAGIC.len()).is_ok_and(|head| is_encrypted(&head))
    }
}

/// Reads an open file as a reader sees it, bounding plaintext (or raw bytes
/// when unencrypted) to `limit` bytes without reopening the path.
/// Returns [`io::ErrorKind::FileTooLarge`] when the plaintext exceeds `limit`.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn read_file_bounded(mut file: std::fs::File, limit: u64) -> io::Result<Vec<u8>> {
    use std::io::{Seek, SeekFrom};

    #[cfg(all(any(unix, windows), not(target_os = "horizon")))]
    {
        if let Some(sealed) = EncryptedFile::open_file(&file)? {
            if sealed.len() > limit {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "file larger than the limit",
                ));
            }
            return sealed.read_all();
        }
        // Rewind explicitly before reading sequentially: on Windows, `try_clone()`
        // shares the kernel file position and `seek_read` advances it past the magic.
        file.seek(SeekFrom::Start(0))?;
    }
    #[cfg(any(target_os = "wasi", target_os = "horizon"))]
    {
        let mut prefix = [0u8; MAGIC.len()];
        let mut got = 0usize;
        while got < prefix.len() {
            match file.read(&mut prefix[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        file.seek(SeekFrom::Start(0))?;
        if got == prefix.len() && is_encrypted(&prefix) {
            let sealed = EncryptedFile::open(Sealed::Seekable(Mutex::new(file)))?;
            if sealed.len() > limit {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "file larger than the limit",
                ));
            }
            return sealed.read_all();
        }
    }
    let meta = file.metadata()?;
    if meta.is_file() && meta.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "file larger than the limit",
        ));
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if is_encrypted(&bytes) {
        return decode(bytes, Some(limit));
    }
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "file larger than the limit",
        ));
    }
    Ok(bytes)
}

/// Reads the file at `path` as a reader sees it, bounding its plaintext (or
/// raw bytes when unencrypted) to `limit` bytes.
/// Returns [`io::ErrorKind::FileTooLarge`] when the plaintext exceeds `limit`.
pub fn read_bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        read_file_bounded(std::fs::File::open(path)?, limit)
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        if let Some(sealed) = EncryptedFile::open_path(path)? {
            if sealed.len() > limit {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "file larger than the limit",
                ));
            }
            return sealed.read_all();
        }
        let take = usize::try_from(limit.saturating_add(1)).unwrap_or(usize::MAX);
        let bytes = crate::util::file_system::read_range(path, 0, take)?;
        if bytes.len() as u64 > limit {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "file larger than the limit",
            ));
        }
        Ok(bytes)
    }
}

/// The error an encrypted file gives when no decoder is installed.
#[derive(Debug)]
pub struct MissingDecoder;

impl std::fmt::Display for MissingDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("an encrypted file, and no decoder to read it: start the game from the launcher")
    }
}

impl std::error::Error for MissingDecoder {}

/// Whether `error` is an encrypted file's without a decoder.
pub fn is_missing_decoder(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<MissingDecoder>())
}

fn decoder() -> io::Result<Arc<dyn Decoder>> {
    INSTALLED.decoder()
}

fn invalid(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.into())
}

/// An encrypted file's fixed header, checked against the file's length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Where the first block starts: the fixed header and the decoder's.
    pub header_len: u64,
    pub block_size: u32,
    pub tag_len: u16,
    pub plain_len: u64,
}

impl Header {
    /// The header in `fixed` (at least [`FIXED_LEN`] bytes) of a file `file_len` bytes long.
    pub fn parse(fixed: &[u8], file_len: u64) -> io::Result<Header> {
        let field = |at: usize, len: usize| fixed.get(at..at + len).ok_or_else(|| invalid("encrypted file header cut short"));
        if !is_encrypted(fixed) {
            return Err(invalid("not an encrypted file"));
        }
        let u32_at = |at| field(at, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let header_len = u64::from(u32_at(8)?);
        let block_size = u32_at(12)?;
        let tag_len = field(16, 2).map(|b| u16::from_le_bytes([b[0], b[1]]))?;
        let plain_len = field(20, 8).map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))?;
        let opaque_len = u64::from(u32_at(28)?);
        let header = Header { header_len, block_size, tag_len, plain_len };
        if header_len < FIXED_LEN as u64 + opaque_len || header_len > MAX_HEADER {
            return Err(invalid(format!("encrypted file header of {header_len} bytes")));
        }
        if block_size == 0 || block_size > MAX_BLOCK || tag_len > MAX_TAG {
            return Err(invalid(format!("encrypted file blocks of {block_size} bytes, tags of {tag_len}")));
        }
        let sealed = header
            .blocks()
            .checked_mul(u64::from(tag_len))
            .and_then(|tags| tags.checked_add(plain_len)?.checked_add(header_len));
        if sealed != Some(file_len) {
            return Err(invalid(format!("encrypted file of {file_len} bytes, its header says otherwise")));
        }
        Ok(header)
    }

    pub fn blocks(&self) -> u64 {
        self.plain_len.div_ceil(u64::from(self.block_size))
    }

    /// Where block `index` lies sealed, and its plaintext length.
    fn block(&self, index: u64) -> (u64, usize) {
        let stride = u64::from(self.block_size) + u64::from(self.tag_len);
        let start = index * u64::from(self.block_size);
        let plain = (self.plain_len - start).min(u64::from(self.block_size)) as usize;
        (self.header_len + index * stride, plain)
    }
}

/// Where an encrypted file's sealed bytes are.
pub enum Sealed {
    /// In memory (the browser keeps a mod's files there).
    Bytes(Arc<[u8]>),
    /// On disk, read a range at a time.
    #[cfg(all(any(unix, windows), not(target_os = "horizon")))]
    File(std::fs::File),
    /// Targets without positional reads share one cursor under a lock.
    #[cfg(any(target_os = "wasi", target_os = "horizon"))]
    Seekable(Mutex<std::fs::File>),
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    Page(crate::util::file_system::ExternalFile),
}

impl Sealed {
    fn read_at(&self, offset: u64, into: &mut [u8]) -> io::Result<()> {
        match self {
            Sealed::Bytes(bytes) => {
                let start = usize::try_from(offset).map_err(|_| invalid("offset past the file"))?;
                let src = bytes
                    .get(start..start.saturating_add(into.len()))
                    .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "read past the end of the file"))?;
                into.copy_from_slice(src);
                Ok(())
            }
            #[cfg(any(target_os = "wasi", target_os = "horizon"))]
            Sealed::Seekable(file) => {
                use std::io::{Seek, SeekFrom};
                let mut file = file.lock().map_err(|_| invalid("file cursor unavailable"))?;
                file.seek(SeekFrom::Start(offset))?;
                file.read_exact(into)
            }
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            Sealed::Page(file) => file.read_at(offset, into),
            #[cfg(all(unix, not(target_os = "horizon")))]
            Sealed::File(file) => std::os::unix::fs::FileExt::read_exact_at(file, into, offset),
            #[cfg(windows)]
            Sealed::File(file) => {
                let mut done = 0;
                while done < into.len() {
                    let n = std::os::windows::fs::FileExt::seek_read(file, &mut into[done..], offset + done as u64)?;
                    if n == 0 {
                        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "read past the end of the file"));
                    }
                    done += n;
                }
                Ok(())
            }
        }
    }

    fn len(&self) -> io::Result<u64> {
        match self {
            Sealed::Bytes(bytes) => Ok(bytes.len() as u64),
            #[cfg(all(any(unix, windows), not(target_os = "horizon")))]
            Sealed::File(file) => Ok(file.metadata()?.len()),
            #[cfg(any(target_os = "wasi", target_os = "horizon"))]
            Sealed::Seekable(file) => {
                let file = file.lock().map_err(|_| invalid("file cursor unavailable"))?;
                Ok(file.metadata()?.len())
            }
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            Sealed::Page(file) => Ok(file.len()),
        }
    }
}

/// Recently decrypted blocks, by file and block, bounded by both block count
/// and total plaintext bytes (least recently used at the front).
struct BlockCache {
    blocks: VecDeque<((u64, u64), Arc<[u8]>)>,
    bytes: usize,
    max_blocks: usize,
    max_bytes: usize,
}

impl BlockCache {
    const fn new(max_blocks: usize, max_bytes: usize) -> Self {
        Self {
            blocks: VecDeque::new(),
            bytes: 0,
            max_blocks,
            max_bytes,
        }
    }

    fn get(&mut self, key: (u64, u64)) -> Option<Arc<[u8]>> {
        let pos = self.blocks.iter().position(|(k, _)| *k == key)?;
        let entry = self.blocks.remove(pos)?;
        let block = Arc::clone(&entry.1);
        self.blocks.push_back(entry);
        Some(block)
    }

    fn insert(&mut self, key: (u64, u64), block: Arc<[u8]>) {
        if self.max_blocks == 0 || block.len() > self.max_bytes {
            return;
        }
        // Deduplicate concurrent misses on the same key and refresh recency.
        if let Some(pos) = self.blocks.iter().position(|(k, _)| *k == key)
            && let Some((_, old)) = self.blocks.remove(pos)
        {
            self.bytes = self.bytes.saturating_sub(old.len());
        }
        while self.blocks.len() >= self.max_blocks
            || self.bytes.saturating_add(block.len()) > self.max_bytes
        {
            let Some((_, evicted)) = self.blocks.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(evicted.len());
        }
        self.bytes = self.bytes.saturating_add(block.len());
        self.blocks.push_back((key, block));
    }

    fn remove_file(&mut self, file_id: u64) {
        self.blocks.retain(|((file, _), block)| {
            if *file == file_id {
                self.bytes = self.bytes.saturating_sub(block.len());
                false
            } else {
                true
            }
        });
    }

    fn clear(&mut self) {
        self.blocks.clear();
        self.bytes = 0;
    }
}

static CACHE: Mutex<BlockCache> = Mutex::new(BlockCache::new(CACHE_BLOCKS, CACHE_MAX_BYTES));
static NEXT_FILE: AtomicU64 = AtomicU64::new(1);

/// An encrypted file open for reading: its plaintext, decrypted a block at a time as asked for.
pub struct EncryptedFile {
    sealed: Sealed,
    header: Header,
    decoder: Arc<dyn Decoder>,
    handle: u32,
    /// Its key in the block cache.
    id: u64,
}

impl std::fmt::Debug for EncryptedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncryptedFile").field("header", &self.header).finish_non_exhaustive()
    }
}

impl EncryptedFile {
    /// Opens `sealed` with the installed decoder.
    pub fn open(sealed: Sealed) -> io::Result<EncryptedFile> {
        let file_len = sealed.len()?;
        let mut fixed = [0u8; FIXED_LEN];
        sealed.read_at(0, &mut fixed)?;
        let header = Header::parse(&fixed, file_len)?;
        let mut whole = vec![0u8; header.header_len as usize];
        sealed.read_at(0, &mut whole)?;
        let decoder = decoder()?;
        let handle = decoder.open(&whole).map_err(|why| invalid(format!("the decoder refuses the file: {why}")))?;
        Ok(EncryptedFile { sealed, header, decoder, handle, id: NEXT_FILE.fetch_add(1, Ordering::Relaxed) })
    }

    /// The file at `path` opened, when it is encrypted; none when it is not.
    pub fn open_path(path: &Path) -> io::Result<Option<EncryptedFile>> {
        #[cfg(all(any(unix, windows), not(target_os = "horizon")))]
        {
            Self::open_if_sealed(Sealed::File(std::fs::File::open(path)?))
        }
        #[cfg(any(target_os = "wasi", target_os = "horizon"))]
        {
            Self::open_if_sealed(Sealed::Seekable(Mutex::new(std::fs::File::open(path)?)))
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            use crate::util::file_system;
            if let Some(file) = file_system::external_file(path) {
                Self::open_if_sealed(Sealed::Page(file))
            } else {
                Self::open_if_sealed(Sealed::Bytes(file_system::read_shared(path)?))
            }
        }
    }

    /// [`Self::open_path`] for a file a reader has open: its first bytes read
    /// where they lie, the file itself left to the reader at its original cursor.
    #[cfg(all(any(unix, windows), not(target_os = "horizon")))]
    pub fn open_file(file: &std::fs::File) -> io::Result<Option<EncryptedFile>> {
        let cloned = file.try_clone()?;
        // On Windows, `try_clone()` duplicates a handle sharing the kernel file
        // position and `FileExt::seek_read` advances it; save and restore it so
        // callers reading an unencrypted file afterwards never lose the first bytes.
        #[cfg(windows)]
        let saved_pos = {
            use std::io::Seek;
            let mut cursor = file;
            cursor.stream_position()?
        };
        let result = Self::open_if_sealed(Sealed::File(cloned));
        #[cfg(windows)]
        match &result {
            Ok(None) => {
                use std::io::{Seek, SeekFrom};
                let mut cursor = file;
                cursor.seek(SeekFrom::Start(saved_pos))?;
            }
            Err(_) => {
                use std::io::{Seek, SeekFrom};
                let mut cursor = file;
                let _ = cursor.seek(SeekFrom::Start(saved_pos));
            }
            Ok(Some(_)) => {}
        }
        result
    }

    fn open_if_sealed(sealed: Sealed) -> io::Result<Option<EncryptedFile>> {
        let mut prefix = [0u8; MAGIC.len()];
        if sealed.len()? < MAGIC.len() as u64 {
            return Ok(None);
        }
        sealed.read_at(0, &mut prefix)?;
        if !is_encrypted(&prefix) {
            return Ok(None);
        }
        EncryptedFile::open(sealed).map(Some)
    }

    /// The plaintext's length.
    pub fn len(&self) -> u64 {
        self.header.plain_len
    }

    pub fn is_empty(&self) -> bool {
        self.header.plain_len == 0
    }

    fn decrypt(&self, index: u64) -> io::Result<Arc<[u8]>> {
        let (at, plain_len) = self.header.block(index);
        let mut sealed = vec![0u8; plain_len + usize::from(self.header.tag_len)];
        self.sealed.read_at(at, &mut sealed)?;
        let mut plain = vec![0u8; plain_len];
        let n = self
            .decoder
            .decrypt_block(self.handle, index, &sealed, &mut plain)
            .map_err(|why| invalid(format!("block {index} does not decrypt: {why}")))?;
        if n != plain_len {
            return Err(invalid(format!("block {index} decrypts to {n} bytes, not {plain_len}")));
        }
        Ok(plain.into())
    }

    fn block(&self, index: u64) -> io::Result<Arc<[u8]>> {
        let key = (self.id, index);
        if let Some(block) = CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
        {
            return Ok(block);
        }
        let block = self.decrypt(index)?;
        CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key, Arc::clone(&block));
        Ok(block)
    }

    /// Fills `into` with the plaintext from `offset`.
    pub fn read_at(&self, offset: u64, into: &mut [u8]) -> io::Result<()> {
        let end = offset
            .checked_add(into.len() as u64)
            .filter(|&end| end <= self.header.plain_len)
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "read past the end of the file"))?;
        let block_size = u64::from(self.header.block_size);
        let mut at = offset;
        while at < end {
            let index = at / block_size;
            let block = self.block(index)?;
            let from = (at - index * block_size) as usize;
            let take = ((end - at) as usize).min(block.len() - from);
            let done = (at - offset) as usize;
            into[done..done + take].copy_from_slice(&block[from..from + take]);
            at += take as u64;
        }
        Ok(())
    }

    /// `len` bytes of plaintext from `offset`.
    pub fn read_vec(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0u8; len];
        self.read_at(offset, &mut bytes)?;
        Ok(bytes)
    }

    /// The whole plaintext, decrypted block by block past the cache.
    pub fn read_all(&self) -> io::Result<Vec<u8>> {
        let len = usize::try_from(self.header.plain_len).map_err(|_| invalid("encrypted file too large"))?;
        let mut out = Vec::with_capacity(len);
        for index in 0..self.header.blocks() {
            out.extend_from_slice(&self.decrypt(index)?);
        }
        Ok(out)
    }
}

impl Drop for EncryptedFile {
    fn drop(&mut self) {
        self.decoder.close(self.handle);
        CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove_file(self.id);
    }
}

/// `bytes` as a reader of them sees them: decrypted when they are an encrypted file, else
/// unchanged. `limit` bounds the plaintext.
pub fn decode(bytes: Vec<u8>, limit: Option<u64>) -> io::Result<Vec<u8>> {
    if !is_encrypted(&bytes) {
        return Ok(bytes);
    }
    let file = EncryptedFile::open(Sealed::Bytes(bytes.into()))?;
    if limit.is_some_and(|limit| file.len() > limit) {
        return Err(io::Error::new(io::ErrorKind::FileTooLarge, "file larger than the limit"));
    }
    file.read_all()
}

/// The file at `path` as a reader sees it: decrypted when it is encrypted.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    decode(crate::util::file_system::read(path)?, None)
}

/// [`read`] as text.
pub fn read_to_string(path: &Path) -> io::Result<String> {
    String::from_utf8(read(path)?).map_err(|_| invalid("not UTF-8 text"))
}

/// The decoder and the keys the launcher hands the game: the decoder's Wasm module and the
/// session blob it reads its keys from.
pub struct Handoff {
    pub decoder: Vec<u8>,
    pub session: Vec<u8>,
}

impl Handoff {
    /// Reads one from `input`: [`HANDOFF_MAGIC`], then the module and the blob, each after its
    /// length (u32 LE).
    pub fn read_from(input: &mut impl Read) -> io::Result<Handoff> {
        let mut magic = [0u8; 4];
        input.read_exact(&mut magic)?;
        if magic != HANDOFF_MAGIC {
            return Err(invalid("not a decoder handoff"));
        }
        let mut part = || -> io::Result<Vec<u8>> {
            let mut len = [0u8; 4];
            input.read_exact(&mut len)?;
            let len = u32::from_le_bytes(len) as usize;
            if len > MAX_HANDOFF_PART {
                return Err(invalid("decoder handoff too large"));
            }
            let mut bytes = vec![0u8; len];
            input.read_exact(&mut bytes)?;
            Ok(bytes)
        };
        Ok(Handoff { decoder: part()?, session: part()? })
    }

    /// Reads a handoff from `input` on a helper thread, failing with
    /// [`io::ErrorKind::TimedOut`] if it does not finish within `timeout`.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn read_from_with_timeout(
        mut input: impl Read + Send + 'static,
        timeout: std::time::Duration,
    ) -> io::Result<Handoff> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("decoder-handoff-in".into())
            .spawn(move || {
                let _ = tx.send(Handoff::read_from(&mut input));
            })?;
        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "timed out waiting for the decoder handoff",
            )),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::other(
                "decoder handoff reader stopped unexpectedly",
            )),
        }
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn read_from_guarded(
        is_terminal: bool,
        input: impl Read + Send + 'static,
        timeout: std::time::Duration,
    ) -> io::Result<Handoff> {
        if is_terminal {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "standard input is a terminal; expected a piped decoder handoff",
            ));
        }
        Self::read_from_with_timeout(input, timeout)
    }

    /// Reads a handoff from standard input, failing fast when stdin is a
    /// terminal and timing out after `timeout` if the pipe stalls.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn read_from_stdin(timeout: std::time::Duration) -> io::Result<Handoff> {
        use std::io::IsTerminal;
        let stdin = std::io::stdin();
        let is_terminal = stdin.is_terminal();
        Self::read_from_guarded(is_terminal, stdin, timeout)
    }

    pub fn write_to(&self, out: &mut impl Write) -> io::Result<()> {
        out.write_all(&HANDOFF_MAGIC)?;
        for part in [&self.decoder, &self.session] {
            let len = u32::try_from(part.len()).map_err(|_| invalid("decoder handoff too large"))?;
            out.write_all(&len.to_le_bytes())?;
            out.write_all(part)?;
        }
        Ok(())
    }
}

/// Hands the installed decoder on to a game process about to start: adds [`STDIN_FLAG`] and
/// pipes its standard input. Call [`finish_pass_to_child`] once it has started. False, and
/// nothing changed, when no decoder is installed.
pub fn pass_to_child(command: &mut std::process::Command) -> bool {
    if cfg!(all(target_arch = "wasm32", target_os = "unknown")) || !INSTALLED.installed() {
        return false;
    }
    command.arg(STDIN_FLAG).stdin(std::process::Stdio::piped());
    true
}

/// Writes the handoff to a child [`pass_to_child`] prepared, on a thread of its own so a child
/// that never reads cannot block the caller. A parent about to exit can wait for completion.
pub fn finish_pass_to_child(
    child: &mut std::process::Child,
) -> io::Result<std::sync::mpsc::Receiver<io::Result<()>>> {
    let mut stdin = child.stdin.take().ok_or_else(|| invalid("missing child input"))?;
    let handoff = INSTALLED
        .handoff()
        .ok_or_else(|| invalid("missing decoder handoff"))?;
    let (done, completion) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("decoder-handoff".into()).spawn(move || {
        let result = handoff.write_to(&mut stdin);
        drop(stdin);
        if let Err(error) = &result {
            log::warn!("Cannot hand the content decoder to a child process: {error}");
        }
        let _ = done.send(result);
    })?;
    Ok(completion)
}

/// A test decoder and its files, for tests across crates: each block XORed with the key byte the
/// file's header ends with and the block's index, then the tag `ok`.
#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use super::*;

    pub struct XorDecoder;

    impl Decoder for XorDecoder {
        fn open(&self, header: &[u8]) -> Result<u32, String> {
            header.last().map(|&key| u32::from(key)).ok_or_else(|| "no key".into())
        }
        fn decrypt_block(&self, file: u32, index: u64, sealed: &[u8], plain: &mut [u8]) -> Result<usize, String> {
            let (body, tag) = sealed.split_at(sealed.len().saturating_sub(2));
            if tag != b"ok" {
                return Err("bad tag".into());
            }
            for (out, byte) in plain.iter_mut().zip(body) {
                *out = byte ^ file as u8 ^ index as u8;
            }
            Ok(body.len())
        }
        fn close(&self, _: u32) {}
    }

    /// Installs [`XorDecoder`].
    pub fn install_xor() {
        install_replacing(
            Arc::new(XorDecoder),
            Arc::new(Handoff {
                decoder: vec![],
                session: vec![],
            }),
        );
    }

    /// `plain` encrypted for [`XorDecoder`] in blocks of `block` bytes under `key`.
    pub fn seal(plain: &[u8], block: u32, key: u8) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&33u32.to_le_bytes());
        out.extend_from_slice(&block.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&(plain.len() as u64).to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.push(key);
        for (index, chunk) in plain.chunks(block as usize).enumerate() {
            out.extend(chunk.iter().map(|b| b ^ key ^ index as u8));
            out.extend_from_slice(b"ok");
        }
        out
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    use super::testing::{install_xor, seal};

    #[test]
    fn encrypted_bytes_read_whole_and_in_ranges() {
        install_xor();
        let plain: Vec<u8> = (0..1000u32).map(|i| (i * 7) as u8).collect();
        let sealed = seal(&plain, 64, 0x5a);
        assert_eq!(decode(sealed.clone(), None).unwrap(), plain);
        let file = EncryptedFile::open(Sealed::Bytes(sealed.clone().into())).unwrap();
        assert_eq!(file.len(), 1000);
        assert_eq!(file.read_vec(60, 200).unwrap(), &plain[60..260]);
        assert_eq!(file.read_vec(990, 10).unwrap(), &plain[990..]);
        assert!(file.read_vec(995, 10).is_err());
        assert!(decode(sealed, Some(999)).is_err());
        assert_eq!(decode(b"[Basic]".to_vec(), None).unwrap(), b"[Basic]");
    }

    #[test]
    fn a_damaged_or_cut_file_does_not_open() {
        install_xor();
        let sealed = seal(&[1; 300], 128, 3);
        let mut cut = sealed.clone();
        cut.pop();
        assert!(decode(cut, None).is_err());
        let mut tag = sealed.clone();
        let last = tag.len() - 1;
        tag[last] = b'x';
        assert!(decode(tag, None).is_err());
    }

    #[test]
    fn a_handoff_round_trips() {
        let handoff = Handoff { decoder: b"\0asm".to_vec(), session: vec![9; 70] };
        let mut bytes = Vec::new();
        handoff.write_to(&mut bytes).unwrap();
        let read = Handoff::read_from(&mut bytes.as_slice()).unwrap();
        assert_eq!((read.decoder, read.session), (handoff.decoder, handoff.session));
        assert!(Handoff::read_from(&mut &b"nope"[..]).is_err());
    }

    #[test]
    fn block_cache_enforces_lru_byte_cap_and_deduplication() {
        assert!(CACHE_MAX_BYTES >= 2 * MAX_BLOCK as usize);
        let mut cache = BlockCache::new(4, 10);
        let mk = |len: usize, fill: u8| -> Arc<[u8]> { vec![fill; len].into() };

        // Insert 3 blocks totalling 9 bytes (within count=4, bytes=10).
        cache.insert((1, 0), mk(3, 0));
        cache.insert((1, 1), mk(3, 1));
        cache.insert((1, 2), mk(3, 2));
        assert_eq!((cache.blocks.len(), cache.bytes), (3, 9));

        // Touch (1, 0) so (1, 1) becomes least recently used.
        assert_eq!(cache.get((1, 0)).as_deref(), Some(&[0, 0, 0][..]));

        // Inserting a 4-byte block needs 9 + 4 > 10, evicting LRU (1, 1) -> 6 + 4 = 10.
        cache.insert((1, 3), mk(4, 3));
        assert!(cache.get((1, 1)).is_none());
        assert!(cache.get((1, 0)).is_some());
        assert!(cache.get((1, 2)).is_some());
        assert!(cache.get((1, 3)).is_some());
        assert_eq!((cache.blocks.len(), cache.bytes), (3, 10));

        // Duplicate insert for an existing key replaces it without duplicating or leaking bytes.
        cache.insert((1, 3), mk(4, 33));
        assert_eq!((cache.blocks.len(), cache.bytes), (3, 10));
        assert_eq!(cache.get((1, 3)).as_deref(), Some(&[33, 33, 33, 33][..]));

        // Oversized single block (> max_bytes) is skipped without evicting existing entries.
        cache.insert((1, 9), mk(11, 9));
        assert!(cache.get((1, 9)).is_none());
        assert_eq!((cache.blocks.len(), cache.bytes), (3, 10));

        // Dropping a file removes only its blocks and updates byte accounting.
        cache.insert((2, 0), mk(2, 20));
        cache.remove_file(1);
        assert_eq!((cache.blocks.len(), cache.bytes), (1, 2));
        assert!(cache.get((2, 0)).is_some());

        cache.clear();
        assert_eq!((cache.blocks.len(), cache.bytes), (0, 0));
    }

    #[test]
    fn decoder_slot_pairs_decoder_and_handoff_and_enforces_write_once() {
        let slot = DecoderSlot::new();
        let cache = Mutex::new(BlockCache::new(4, 1024));
        cache.lock().unwrap().insert((7, 0), vec![1, 2, 3].into());

        let first_handoff = Arc::new(Handoff {
            decoder: vec![1],
            session: vec![10],
        });
        let second_handoff = Arc::new(Handoff {
            decoder: vec![2],
            session: vec![20],
        });

        assert!(
            slot.install_once(Arc::new(testing::XorDecoder), Arc::clone(&first_handoff), &cache)
                .is_ok()
        );
        assert!(slot.installed());
        assert_eq!(slot.handoff().unwrap().session, vec![10]);
        assert_eq!(cache.lock().unwrap().blocks.len(), 0);

        // Second install_once is rejected and leaves the original handoff intact.
        let err = slot
            .install_once(Arc::new(testing::XorDecoder), Arc::clone(&second_handoff), &cache)
            .unwrap_err();
        assert!(err.contains("already installed"), "{err}");
        assert_eq!(slot.handoff().unwrap().session, vec![10]);

        // install_replacing swaps atomically and clears any cached blocks from the previous decoder.
        cache.lock().unwrap().insert((8, 0), vec![4, 5, 6].into());
        assert_eq!(cache.lock().unwrap().blocks.len(), 1);
        slot.install_replacing(Arc::new(testing::XorDecoder), second_handoff, &cache);
        assert_eq!(slot.handoff().unwrap().session, vec![20]);
        assert_eq!(cache.lock().unwrap().blocks.len(), 0);
        assert_eq!(cache.lock().unwrap().bytes, 0);
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn handoff_stdin_guard_rejects_tty_and_times_out_stalled_pipe() {
        let handoff = Handoff {
            decoder: b"\0asm".to_vec(),
            session: vec![42; 8],
        };
        let mut wire = Vec::new();
        handoff.write_to(&mut wire).unwrap();

        // TTY fails fast before reading.
        let err = Handoff::read_from_guarded(
            true,
            std::io::Cursor::new(wire.clone()),
            std::time::Duration::from_secs(1),
        )
        .err()
        .expect("TTY stdin must be rejected");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

        // Non-TTY valid stream completes cleanly within timeout.
        let got = Handoff::read_from_guarded(
            false,
            std::io::Cursor::new(wire),
            std::time::Duration::from_secs(1),
        )
        .unwrap();
        assert_eq!((got.decoder, got.session), (handoff.decoder, handoff.session));

        // Stalled reader times out cleanly instead of hanging startup.
        struct BlockingReader(std::sync::mpsc::Receiver<()>);
        impl Read for BlockingReader {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                let _ = self.0.recv();
                Ok(0)
            }
        }
        let (release, wait) = std::sync::mpsc::channel();
        let err = Handoff::read_from_with_timeout(
            BlockingReader(wait),
            std::time::Duration::from_millis(50),
        )
        .err()
        .expect("stalled stdin must time out");
        let _ = release.send(());
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn read_bounded_checks_plaintext_length_for_encrypted_files() {
        install_xor();
        let dir = tempfile::tempdir().unwrap();
        let plain = vec![0xABu8; 256];
        let sealed = seal(&plain, 64, 0x33);
        assert!(sealed.len() > plain.len());

        let enc_path = dir.path().join("sealed.bin");
        std::fs::write(&enc_path, &sealed).unwrap();

        // Raw sealed file exceeds 256 bytes, yet plaintext is exactly 256 bytes -> accepted.
        assert_eq!(read_bounded(&enc_path, 256).unwrap(), plain);
        // Plaintext exceeding limit is rejected with FileTooLarge.
        let err = read_bounded(&enc_path, 255).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::FileTooLarge);

        let plain_path = dir.path().join("plain.bin");
        std::fs::write(&plain_path, &plain).unwrap();
        assert_eq!(read_bounded(&plain_path, 256).unwrap(), plain);
        let err = read_bounded(&plain_path, 255).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::FileTooLarge);
    }

    #[cfg(all(any(unix, windows), not(target_os = "horizon")))]
    #[test]
    fn open_file_and_read_file_bounded_preserve_full_unencrypted_bytes_from_offset_zero() {
        use std::io::{Seek, SeekFrom};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unencrypted.txt");
        let expected = b"0123456789abcdefghijklmnopqrstuvwxyz";
        std::fs::write(&path, expected).unwrap();

        // Probing an unencrypted file via `open_file` must leave its cursor intact.
        let mut file = std::fs::File::open(&path).unwrap();
        assert!(EncryptedFile::open_file(&file).unwrap().is_none());
        let mut read_back = Vec::new();
        file.read_to_end(&mut read_back).unwrap();
        assert_eq!(read_back, expected);

        // `read_file_bounded` must read from byte 0 even if the handle cursor was non-zero.
        let mut shifted = std::fs::File::open(&path).unwrap();
        shifted.seek(SeekFrom::Start(8)).unwrap();
        assert_eq!(
            read_file_bounded(shifted, expected.len() as u64).unwrap(),
            expected
        );
    }
}
