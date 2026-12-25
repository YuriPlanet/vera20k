// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Pure native replay binary codec, header format, and diagnostic log constants.

use std::num::NonZeroI32;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::sim::command::{COMMAND_RECORD_LEN, CommandRecord};

/// Value written by the legacy recorder at the start of a stream.
pub const NATIVE_REPLAY_VERSION: u32 = 10;
/// Exact byte width of the seven-field retail recording header.
pub const NATIVE_REPLAY_HEADER_LEN: usize = 0x1d0;
/// Fixed scenario-name buffer stored in the native header.
pub const NATIVE_REPLAY_SCENARIO_NAME_LEN: usize = 0x104;
/// Raw retail options block stored at the end of the native header.
pub const NATIVE_REPLAY_OPTIONS_LEN: usize = 0xb8;
/// Current JSON replay log format version.
/// Version 7 admits the per-building superweapon command
/// (`SuperBuildingPlaceRecord`, 0x35), which version 6 cannot run.
pub const REPLAY_VERSION: u32 = 7;

/// Malformed native recording data.
#[derive(Debug, Error)]
pub enum NativeReplayError {
    #[error("native replay header must be {expected} bytes, got {actual}")]
    HeaderLength { expected: usize, actual: usize },
    #[error("native replay ended at byte {offset} while reading {field}")]
    Truncated { offset: usize, field: &'static str },
    #[error("native replay {field} count does not fit in i32: {count}")]
    CountOverflow { field: &'static str, count: usize },
    #[error("native replay command record is malformed: {0}")]
    Command(#[from] crate::sim::command::CommandRecordError),
    #[error("native replay frame order does not allow {operation}")]
    FrameOrder { operation: &'static str },
}

/// Exact seven-field startup header used by retail recordings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeReplayHeader {
    pub version: u32,
    pub seed: u32,
    pub scenario_value: u32,
    scenario_name: [u8; NATIVE_REPLAY_SCENARIO_NAME_LEN],
    pub session_value: u32,
    pub special_flags: u32,
    options: [u8; NATIVE_REPLAY_OPTIONS_LEN],
}

impl Default for NativeReplayHeader {
    fn default() -> Self {
        Self {
            version: 0,
            seed: 0,
            scenario_value: 0,
            scenario_name: [0; NATIVE_REPLAY_SCENARIO_NAME_LEN],
            session_value: 0,
            special_flags: 0,
            options: [0; NATIVE_REPLAY_OPTIONS_LEN],
        }
    }
}

impl NativeReplayHeader {
    /// Build a recording header for a normally initialized scenario.
    pub fn new(seed: u32, scenario_name: &str) -> Self {
        let mut header = Self {
            version: NATIVE_REPLAY_VERSION,
            seed,
            scenario_value: 0,
            scenario_name: [0; NATIVE_REPLAY_SCENARIO_NAME_LEN],
            session_value: 0,
            special_flags: 0,
            options: [0; NATIVE_REPLAY_OPTIONS_LEN],
        };
        header.set_scenario_name(scenario_name);
        header
    }

    /// Decode the fixed native header without assigning meaning to opaque data.
    pub fn decode(bytes: &[u8]) -> std::result::Result<Self, NativeReplayError> {
        if bytes.len() != NATIVE_REPLAY_HEADER_LEN {
            return Err(NativeReplayError::HeaderLength {
                expected: NATIVE_REPLAY_HEADER_LEN,
                actual: bytes.len(),
            });
        }

        let cursor = &mut 0;
        Ok(Self {
            version: u32::from_le_bytes(take(bytes, cursor, "version")?),
            seed: u32::from_le_bytes(take(bytes, cursor, "seed")?),
            scenario_value: u32::from_le_bytes(take(bytes, cursor, "scenario value")?),
            scenario_name: take(bytes, cursor, "scenario name")?,
            session_value: u32::from_le_bytes(take(bytes, cursor, "session value")?),
            special_flags: u32::from_le_bytes(take(bytes, cursor, "special flags")?),
            options: take(bytes, cursor, "options")?,
        })
    }

    /// Encode the seven native writes as one contiguous header.
    pub fn encode(&self) -> [u8; NATIVE_REPLAY_HEADER_LEN] {
        let mut bytes = [0; NATIVE_REPLAY_HEADER_LEN];
        bytes[0x00..0x04].copy_from_slice(&self.version.to_le_bytes());
        bytes[0x04..0x08].copy_from_slice(&self.seed.to_le_bytes());
        bytes[0x08..0x0c].copy_from_slice(&self.scenario_value.to_le_bytes());
        bytes[0x0c..0x110].copy_from_slice(&self.scenario_name);
        bytes[0x110..0x114].copy_from_slice(&self.session_value.to_le_bytes());
        bytes[0x114..0x118].copy_from_slice(&self.special_flags.to_le_bytes());
        bytes[0x118..0x1d0].copy_from_slice(&self.options);
        bytes
    }

    /// Scenario file name up to the first NUL terminator.
    pub fn scenario_name(&self) -> String {
        let len = self
            .scenario_name
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(self.scenario_name.len());
        String::from_utf8_lossy(&self.scenario_name[..len]).into_owned()
    }

    /// Replace the C-string buffer, truncating to leave a NUL byte.
    pub fn set_scenario_name(&mut self, name: &str) {
        self.scenario_name.fill(0);
        let len = name.len().min(NATIVE_REPLAY_SCENARIO_NAME_LEN - 1);
        self.scenario_name[..len].copy_from_slice(&name.as_bytes()[..len]);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_options_bytes(&mut self, options: [u8; NATIVE_REPLAY_OPTIONS_LEN]) {
        self.options = options;
    }
}

/// Per-frame replay data read before the active-object pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeReplayPresentation {
    pub scenario_hash: [u8; 8],
    pub selection_checksum: u32,
    pub selected_objects: Vec<u32>,
    pub cursor: [u32; 2],
}

impl NativeReplayPresentation {
    pub fn new(scenario_hash: [u8; 8], selected_objects: Vec<u32>, cursor: [u32; 2]) -> Self {
        let selection_checksum = selection_checksum(&selected_objects);
        Self {
            scenario_hash,
            selection_checksum,
            selected_objects,
            cursor,
        }
    }

    pub fn record(
        scenario_hash: [u8; 8],
        selected_objects: Vec<u32>,
        live_cursor: &mut [u32; 2],
    ) -> Self {
        let cursor = *live_cursor;
        *live_cursor = [0; 2];
        Self::new(scenario_hash, selected_objects, cursor)
    }
}

/// One complete native recording frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeReplayFrame {
    pub presentation: NativeReplayPresentation,
    pub commands: Option<Vec<CommandRecord>>,
}

impl NativeReplayFrame {
    pub fn record<'a>(
        presentation: NativeReplayPresentation,
        current_frame: i32,
        write_command_batch: bool,
        do_list: impl IntoIterator<Item = &'a CommandRecord>,
    ) -> Self {
        let commands = write_command_batch.then(|| {
            do_list
                .into_iter()
                .filter(|record| record.frame_stamp() == current_frame && !record.is_processed())
                .cloned()
                .collect()
        });
        Self {
            presentation,
            commands,
        }
    }
}

/// Eager legacy-format document codec used by fixtures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeReplay {
    pub header: NativeReplayHeader,
    pub frames: Vec<NativeReplayFrame>,
}

impl NativeReplay {
    pub fn encode(&self) -> std::result::Result<Vec<u8>, NativeReplayError> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&self.header.encode());
        for frame in &self.frames {
            encode_frame(frame, &mut bytes)?;
        }
        Ok(bytes)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn decode_with_command_schedule(
        bytes: &[u8],
        mut has_command_batch: impl FnMut(usize, &NativeReplayPresentation) -> bool,
    ) -> std::result::Result<Self, NativeReplayError> {
        if bytes.len() < NATIVE_REPLAY_HEADER_LEN {
            return Err(NativeReplayError::HeaderLength {
                expected: NATIVE_REPLAY_HEADER_LEN,
                actual: bytes.len(),
            });
        }
        let header = NativeReplayHeader::decode(&bytes[..NATIVE_REPLAY_HEADER_LEN])?;
        let mut cursor = NATIVE_REPLAY_HEADER_LEN;
        let mut frames = Vec::new();
        while cursor < bytes.len() {
            let presentation = decode_presentation(bytes, &mut cursor)?;
            let commands = if has_command_batch(frames.len(), &presentation) {
                Some(decode_command_batch(bytes, &mut cursor)?)
            } else {
                None
            };
            frames.push(NativeReplayFrame {
                presentation,
                commands,
            });
        }
        Ok(Self { header, frames })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn initialize_playback<S, E>(
        &self,
        initialize_scenario: impl FnOnce(&NativeReplayHeader) -> std::result::Result<S, E>,
    ) -> std::result::Result<NativeReplayPlayback<'_, S>, E> {
        let state = initialize_scenario(&self.header)?;
        Ok(NativeReplayPlayback {
            state,
            frames: self.frames.iter(),
            pending_tail: None,
        })
    }
}

/// A normally reinitialized scenario consuming native frames in file order.
pub struct NativeReplayPlayback<'a, S> {
    pub state: S,
    frames: std::slice::Iter<'a, NativeReplayFrame>,
    pending_tail: Option<&'a NativeReplayFrame>,
}

impl<'a, S> NativeReplayPlayback<'a, S> {
    pub fn begin_frame(&mut self) -> Option<&'a NativeReplayPresentation> {
        assert!(
            self.pending_tail.is_none(),
            "native replay frame tail must be consumed before beginning another frame"
        );
        self.pending_tail = self.frames.next();
        self.pending_tail.map(|frame| &frame.presentation)
    }

    pub fn finish_frame(&mut self) -> Option<&'a [CommandRecord]> {
        self.pending_tail
            .take()
            .expect("native replay frame must begin before its tail is consumed")
            .commands
            .as_deref()
    }
}

/// Exact successful updates from the pre-object playback reads of one frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeReplayPresentationUpdate {
    pub view: Option<[u8; 8]>,
    pub selection_count: Option<i32>,
    pub selection_checksum: Option<u32>,
    pub selected_objects: Vec<u32>,
    pub cursor: [Option<u32>; 2],
}

/// Session-owned command-transfer cadence for attract playback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeReplayCadence {
    pub game_mode: i32,
    pub timing_mode: i32,
    pub frame_send_rate: NonZeroI32,
}

impl NativeReplayCadence {
    pub fn reads_command_batch(self, frame: i32) -> bool {
        if frame == 0 {
            return self.game_mode == 0;
        }
        if frame > 0 && self.game_mode != 0 && self.game_mode != 5 && self.timing_mode == 2 {
            return frame % self.frame_send_rate.get() == 0;
        }
        true
    }
}

/// On-demand active-retail playback cursor over one shared byte stream.
pub struct NativeReplayStream<'a, S> {
    pub state: S,
    header: NativeReplayHeader,
    bytes: &'a [u8],
    cursor: usize,
    frame_open: bool,
}

impl<'a, S> NativeReplayStream<'a, S> {
    pub fn initialize<E>(
        bytes: &'a [u8],
        mut header: NativeReplayHeader,
        initialize_scenario: impl FnOnce(&NativeReplayHeader) -> std::result::Result<S, E>,
    ) -> std::result::Result<Self, E> {
        let mut cursor = 0;
        read_stream_u32(bytes, &mut cursor, &mut header.version);
        read_stream_u32(bytes, &mut cursor, &mut header.seed);
        read_stream_u32(bytes, &mut cursor, &mut header.scenario_value);
        read_stream_into(bytes, &mut cursor, &mut header.scenario_name);
        read_stream_u32(bytes, &mut cursor, &mut header.session_value);
        read_stream_u32(bytes, &mut cursor, &mut header.special_flags);
        read_stream_into(bytes, &mut cursor, &mut header.options);

        let state = initialize_scenario(&header)?;
        Ok(Self {
            state,
            header,
            bytes,
            cursor,
            frame_open: false,
        })
    }

    pub fn header(&self) -> &NativeReplayHeader {
        &self.header
    }

    pub fn begin_frame(
        &mut self,
    ) -> std::result::Result<NativeReplayPresentationUpdate, NativeReplayError> {
        if self.frame_open {
            return Err(NativeReplayError::FrameOrder {
                operation: "begin_frame while the previous frame is open",
            });
        }
        self.frame_open = true;

        let view = self.read_best_effort::<8>();
        let selection_count = self.read_best_effort::<4>().map(i32::from_le_bytes);
        let mut selection_checksum = None;
        let mut selected_objects = Vec::new();
        if let Some(count) = selection_count {
            selection_checksum = self.read_best_effort::<4>().map(u32::from_le_bytes);
            if count > 0 {
                for _ in 0..count {
                    match self.read_best_effort::<4>() {
                        Some(token) => selected_objects.push(u32::from_le_bytes(token)),
                        None => break,
                    }
                }
            }
        }
        let cursor = [
            self.read_best_effort::<4>().map(u32::from_le_bytes),
            self.read_best_effort::<4>().map(u32::from_le_bytes),
        ];

        Ok(NativeReplayPresentationUpdate {
            view,
            selection_count,
            selection_checksum,
            selected_objects,
            cursor,
        })
    }

    pub fn finish_frame(
        &mut self,
        read_batch: bool,
    ) -> std::result::Result<Option<Vec<CommandRecord>>, NativeReplayError> {
        if !self.frame_open {
            return Err(NativeReplayError::FrameOrder {
                operation: "finish_frame before begin_frame",
            });
        }
        self.frame_open = false;
        if !read_batch {
            return Ok(None);
        }

        let command_count = i32::from_le_bytes(self.read_exact::<4>("command count")?);
        let mut commands = Vec::new();
        if command_count > 0 {
            for _ in 0..command_count {
                let record = self.read_exact::<COMMAND_RECORD_LEN>("command record")?;
                commands.push(CommandRecord::admit_exact(&record)?);
            }
        }
        Ok(Some(commands))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn finish_scheduled_frame(
        &mut self,
        frame: i32,
        cadence: NativeReplayCadence,
    ) -> std::result::Result<Option<Vec<CommandRecord>>, NativeReplayError> {
        self.finish_frame(cadence.reads_command_batch(frame))
    }

    fn read_best_effort<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut value = [0; N];
        read_stream_into(self.bytes, &mut self.cursor, &mut value).then_some(value)
    }

    fn read_exact<const N: usize>(
        &mut self,
        field: &'static str,
    ) -> std::result::Result<[u8; N], NativeReplayError> {
        let offset = self.cursor;
        self.read_best_effort::<N>()
            .ok_or(NativeReplayError::Truncated { offset, field })
    }
}

/// Wrapping selection checksum.
pub fn selection_checksum(selected_objects: &[u32]) -> u32 {
    selected_objects
        .iter()
        .fold(0_u32, |sum, packed| sum.wrapping_add(*packed))
}

#[cfg(any(test, feature = "test-support"))]
pub fn pack_selection_identity(kind: u8, raw_value: u32) -> u32 {
    if kind == 0 {
        u32::MAX
    } else {
        (u32::from(kind) << 24) | (raw_value & 0x00ff_ffff)
    }
}

fn encode_frame(
    frame: &NativeReplayFrame,
    bytes: &mut Vec<u8>,
) -> std::result::Result<(), NativeReplayError> {
    bytes.extend_from_slice(&frame.presentation.scenario_hash);
    let selection_count =
        i32::try_from(frame.presentation.selected_objects.len()).map_err(|_| {
            NativeReplayError::CountOverflow {
                field: "selection",
                count: frame.presentation.selected_objects.len(),
            }
        })?;
    bytes.extend_from_slice(&selection_count.to_le_bytes());
    bytes.extend_from_slice(&frame.presentation.selection_checksum.to_le_bytes());
    for selected in &frame.presentation.selected_objects {
        bytes.extend_from_slice(&selected.to_le_bytes());
    }
    for cursor_word in frame.presentation.cursor {
        bytes.extend_from_slice(&cursor_word.to_le_bytes());
    }

    if let Some(commands) = &frame.commands {
        let command_count =
            i32::try_from(commands.len()).map_err(|_| NativeReplayError::CountOverflow {
                field: "command",
                count: commands.len(),
            })?;
        bytes.extend_from_slice(&command_count.to_le_bytes());
        for command in commands {
            bytes.extend_from_slice(command.as_bytes());
        }
    }
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
fn decode_presentation(
    bytes: &[u8],
    cursor: &mut usize,
) -> std::result::Result<NativeReplayPresentation, NativeReplayError> {
    let scenario_hash = take::<8>(bytes, cursor, "scenario hash")?;
    let selection_count = i32::from_le_bytes(take::<4>(bytes, cursor, "selection count")?);
    let selection_count = usize::try_from(selection_count).unwrap_or(0);
    let selection_checksum = u32::from_le_bytes(take::<4>(bytes, cursor, "selection checksum")?);
    let mut selected_objects = Vec::with_capacity(selection_count);
    for _ in 0..selection_count {
        selected_objects.push(u32::from_le_bytes(take::<4>(
            bytes,
            cursor,
            "selected object",
        )?));
    }
    let cursor_words = [
        u32::from_le_bytes(take::<4>(bytes, cursor, "cursor x")?),
        u32::from_le_bytes(take::<4>(bytes, cursor, "cursor y")?),
    ];

    Ok(NativeReplayPresentation {
        scenario_hash,
        selection_checksum,
        selected_objects,
        cursor: cursor_words,
    })
}

#[cfg(any(test, feature = "test-support"))]
fn decode_command_batch(
    bytes: &[u8],
    cursor: &mut usize,
) -> std::result::Result<Vec<CommandRecord>, NativeReplayError> {
    let command_count = i32::from_le_bytes(take::<4>(bytes, cursor, "command count")?);
    let command_count = usize::try_from(command_count).unwrap_or(0);
    let mut commands = Vec::with_capacity(command_count);
    for _ in 0..command_count {
        let record = take::<COMMAND_RECORD_LEN>(bytes, cursor, "command record")?;
        commands.push(CommandRecord::admit_exact(&record)?);
    }
    Ok(commands)
}

fn take<const N: usize>(
    bytes: &[u8],
    cursor: &mut usize,
    field: &'static str,
) -> std::result::Result<[u8; N], NativeReplayError> {
    let value = *bytes
        .get(*cursor..)
        .and_then(<[u8]>::first_chunk::<N>)
        .ok_or(NativeReplayError::Truncated {
            offset: *cursor,
            field,
        })?;
    *cursor += N;
    Ok(value)
}

fn read_stream_u32(bytes: &[u8], cursor: &mut usize, destination: &mut u32) -> bool {
    let mut value = destination.to_le_bytes();
    let complete = read_stream_into(bytes, cursor, &mut value);
    *destination = u32::from_le_bytes(value);
    complete
}

fn read_stream_into(bytes: &[u8], cursor: &mut usize, destination: &mut [u8]) -> bool {
    let available = bytes.len().saturating_sub(*cursor).min(destination.len());
    let end = *cursor + available;
    destination[..available].copy_from_slice(&bytes[*cursor..end]);
    *cursor = end;
    available == destination.len()
}

/// Header for the Rust-only deterministic diagnostic log.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayHeader {
    #[serde(default)]
    pub pixel_conversion_bounds: crate::util::pixel_conversion::PixelConversionBounds,
    pub version: u32,
    pub tick_hz: u32,
    pub seed: u64,
    pub map_name: String,
    pub rules_hash: u64,
}

/// How often normal play's diagnostic log records the state hash.
pub const PLAY_HASH_INTERVAL: std::num::NonZeroU64 = std::num::NonZeroU64::new(15).unwrap();
