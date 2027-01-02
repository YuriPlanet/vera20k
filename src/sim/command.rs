//! Deterministic simulation command model.
//!
//! All gameplay inputs are translated into explicit commands that can be
//! scheduled by tick, logged, replayed, and sent over lockstep transport.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::sim::intern::InternedId;
use crate::sim::production::ProductionCategory;
use crate::util::read_helpers::array_at;

/// Fixed byte width of one synchronized command record.
pub const COMMAND_RECORD_LEN: usize = 0x6f;
/// Byte width available to opcode-specific command data.
pub const COMMAND_RECORD_PAYLOAD_LEN: usize = COMMAND_RECORD_LEN - COMMAND_RECORD_PAYLOAD_OFFSET;

const COMMAND_RECORD_OPCODE_OFFSET: usize = 0;
const COMMAND_RECORD_FLAGS_OFFSET: usize = 1;
const COMMAND_RECORD_HOUSE_OFFSET: usize = 2;
const COMMAND_RECORD_FRAME_OFFSET: usize = 3;
const COMMAND_RECORD_PAYLOAD_OFFSET: usize = 7;
const COMMAND_RECORD_PROCESSED_FLAG: u8 = 0x01;

/// Native `EventClass` opcode for selling one wall-overlay cell.
pub const SELL_WALL_AT_CELL_OPCODE: u8 = 0x17;
/// Native `EventClass` opcode for leaving the active scenario.
pub const EXIT_OPCODE: u8 = 0x13;
/// Native header-only DESTRUCT event: `EventClass::Execute`'s type-8 entry
/// (`0x004C7BDF`) calls `HouseClass::Flag_To_Die 0x004FC980` on the header
/// House, ungated.
pub const DESTRUCT_OPCODE: u8 = 0x08;
/// EVENT_REMOVEPLAYER: `EventClass(house, 0x23, index)` (`0x004C6720`)
/// carries the removed House's index as its dword payload. DestroyConnection
/// queues it for a lost connection mid-match (`0x005DA898`).
pub const REMOVE_PLAYER_OPCODE: u8 = 0x23;
/// EVENT_ALLY: `EventClass(house, 3, index)` (`0x004C6720`) carries the
/// other House's index as its dword payload. The Diplomacy Allies box
/// (`Ally 0x00731840`) and the ToggleAlliance hotkey (`0x007318F0`) queue it.
pub const ALLY_OPCODE: u8 = 0x03;
/// House-wide Cheer, issued by AllToCheer730F30.
pub const CHEER_OPCODE: u8 = 0x2d;
/// Native `EventClass` opcode for a MegaMission order envelope.
pub const MEGAMISSION_OPCODE: u8 = 0x04;
/// Per-House capacity of Execute_DoList's secondary MegaMission ring.
pub const MEGAMISSION_STAGE_CAPACITY: usize = 0x100;

/// Stage one already-admitted MegaMission for the current House.
///
/// Native `Execute_DoList 0x0064C380`, `0x0064C739..0x0064C7B1`, copies
/// only the first 256 opcode-4 events into its secondary ring. Overflow is
/// consumed by the caller without execution (`0x0064CAA8`); it is not deferred
/// to another frame. Each House drains its stage before the next House starts
/// (`0x0064CBF4..0x0064CC3D`). `DoList::dispatch` stages native and semantic
/// entries alike through this owner. Local OutList admission is a separate
/// boundary. Source: original gamemd.exe instructions.
pub fn stage_megamission<T: Clone>(
    stage: &mut Vec<T>,
    command: &T,
    capacity: usize,
) -> bool {
    if stage.len() >= capacity {
        return false;
    }
    stage.push(command.clone());
    true
}

/// Native selected-object Scatter event.
pub const SCATTER_OPCODE: u8 = 0x07;
/// DETONATE, a player's click on its own bomb's lone selected carrier
/// (`FootClass::ClickedAction_Object` action 0x37, `0x004D7616`).
pub const DETONATE_OPCODE: u8 = 0x0a;
/// IDLE6, issued by StopCommand730EA0 through ClickedEvent6FFE00.
pub const IDLE_OPCODE: u8 = 0x06;
/// Selected-object DEPLOY, issued by the D key through ClickedEvent6FFE00.
pub const DEPLOY_OPCODE: u8 = 0x09;
/// Building443860/44363C: retain an object or prepared Cell as ArchiveTarget.
pub const ARCHIVE_OPCODE: u8 = 0x1e;
/// Display BandBox_LeftUp4AC0E7: toggle the clicked building's repair.
pub const REPAIR_OPCODE: u8 = 0x15;
pub const PLACE_OPCODE: u8 = 0x0b;
pub const PRODUCE_OPCODE: u8 = 0x0e;
pub const SUSPEND_OPCODE: u8 = 0x0f;
pub const ABANDON_OPCODE: u8 = 0x10;
pub const ABANDON_ALL_OPCODE: u8 = 0x2e;
/// Native `EventClass` opcode 0x0D, the GAMESPEED event. `EventClass::Execute`
/// type 13 (`0x004C794B`) writes the payload dword at Event+7 into the
/// GameSpeed setting `0x00A8EB60`, then posts `TXT_PLAYER_CHANGED_SPEED` when
/// the sender is not the local player. Offline Options uses `SetGameSpeed`.
pub const GAME_SPEED_OPCODE: u8 = 0x0d;
pub const OPTIONS_OPCODE: u8 = 0x0c;
pub const LATENCY_FUDGE_OPCODE: u8 = 0x24;
/// ProcessNetwork647E7B / EventClass4C800C: synchronized network timing.
pub const TIMING_OPCODE: u8 = 0x20;
/// ProcessNetwork647767 / EventClass4C80B1: a source's mean frame cost.
pub const PROCESS_TIME_OPCODE: u8 = 0x21;
// Native names from EventClass's name table at `0x0082091C`. FRAMEINFO
// (0x1C) is `command_queue::FRAMEINFO_EVENT_OPCODE`, beside its layout.
pub const EMPTY_OPCODE: u8 = 0x00;
pub const FRAME_SYNC_OPCODE: u8 = 0x19;
pub const MESSAGE_OPCODE: u8 = 0x1a;
pub const RESPONSE_TIME_OPCODE: u8 = 0x1b;
pub const ADD_PLAYER_OPCODE: u8 = 0x1f;
pub const PAGE_USER_OPCODE: u8 = 0x22;

/// The five-byte EVENT_TIMING payload. A zero send rate cannot be produced by
/// ProcessNetwork and would divide by zero in native; reject it on decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimingRecord {
    pub house_id: i8,
    pub frame: i32,
    pub frames_per_second: u16,
    pub max_ahead: u16,
    pub frame_send_rate: std::num::NonZeroU8,
}

impl TimingRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let mut payload = [0; 5];
        payload[..2].copy_from_slice(&self.frames_per_second.to_le_bytes());
        payload[2..4].copy_from_slice(&self.max_ahead.to_le_bytes());
        payload[4] = self.frame_send_rate.get();
        CommandRecord::encode(
            TIMING_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &payload,
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == TIMING_OPCODE).then_some(())?;
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            frames_per_second: u16::from_le_bytes(record.payload()[..2].try_into().ok()?),
            max_ahead: u16::from_le_bytes(record.payload()[2..4].try_into().ok()?),
            frame_send_rate: std::num::NonZeroU8::new(record.payload()[4])?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessTimeRecord {
    pub house_id: i8,
    pub frame: i32,
    pub milliseconds: u16,
}

impl ProcessTimeRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        CommandRecord::encode(
            PROCESS_TIME_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &self.milliseconds.to_le_bytes(),
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == PROCESS_TIME_OPCODE).then_some(())?;
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            milliseconds: u16::from_le_bytes(record.payload()[..2].try_into().ok()?),
        })
    }
}

/// Payload of the native GAMESPEED event (opcode `0x0D`, type 13 at
/// `0x004C794B`): the setting dword at Event+7; the sender rides the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameSpeedRecord {
    pub house_id: i8,
    pub frame: i32,
    pub speed: i32,
}

impl GameSpeedRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let mut payload = [0u8; 4];
        payload.copy_from_slice(&self.speed.to_le_bytes());
        CommandRecord::encode(
            GAME_SPEED_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &payload,
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != GAME_SPEED_OPCODE {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            speed: i32::from_le_bytes(record.payload()[..4].try_into().ok()?),
        })
    }
}

/// Native `EventClass` opcodes 0x01 / 0x02 (Building On Line / Off Line).
/// Both dispatch branches (`0x004C6CF0` / `0x004C6D4D`) read the target as the
/// Abstract token at payload `[0..4]` with kind `0x34` at `[4]` and hand the
/// resolved object to GoOnline `0x00452260` / GoOffline `0x00452360`; the
/// direction is the opcode, never a payload byte. EVA strings
/// `EVA_BuildingOnLine` / `EVA_BuildingOffLine` name the pair.
pub const BUILDING_ON_LINE_OPCODE: u8 = 0x01;
pub const BUILDING_OFF_LINE_OPCODE: u8 = 0x02;

/// Typed view of native opcodes 0x01 / 0x02 (Building On Line / Off Line).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildingOnLineRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
    /// The opcode's direction: `0x01` On Line, `0x02` Off Line.
    pub on: bool,
}

impl BuildingOnLineRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let opcode = if self.on {
            BUILDING_ON_LINE_OPCODE
        } else {
            BUILDING_OFF_LINE_OPCODE
        };
        let mut payload = [0u8; 5];
        let (value, kind) = MegaMissionTarget::Object { id: self.entity_id }
            .token()
            .expect("an Object token encodes a 0x34 Abstract");
        payload[..4].copy_from_slice(&value.to_le_bytes());
        payload[4] = kind;
        CommandRecord::encode(opcode, i32::from(self.house_id), self.frame, &payload)
    }

    /// Decode either direction. A non-`0x34` kind byte decodes to nothing:
    /// the native resolver `0x006E7A80` compares `[token+4]` against `0x34`
    /// first and answers null for anything else, which the dispatch drops.
    pub fn decode(record: &CommandRecord) -> Option<Self> {
        let on = match record.opcode() {
            BUILDING_ON_LINE_OPCODE => true,
            BUILDING_OFF_LINE_OPCODE => false,
            _ => return None,
        };
        let value = i32::from_le_bytes(record.payload()[..4].try_into().ok()?);
        let MegaMissionTarget::Object { id } =
            MegaMissionTarget::from_token(value, record.payload()[4])?
        else {
            return None;
        };
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: id,
            on,
        })
    }
}

// MEGAMISSION payload layout. Each TargetClass token is a value DWORD and
// then its kind byte.
pub const MEGAMISSION_SOURCE_VALUE_OFFSET: usize = 0;
pub const MEGAMISSION_SOURCE_KIND_OFFSET: usize = 4;
pub const MEGAMISSION_ACTION_OFFSET: usize = 5;
pub const MEGAMISSION_SECONDARY_VALUE_OFFSET: usize = 7;
pub const MEGAMISSION_SECONDARY_KIND_OFFSET: usize = 11;
pub const MEGAMISSION_DESTINATION_VALUE_OFFSET: usize = 12;
pub const MEGAMISSION_DESTINATION_KIND_OFFSET: usize = 16;
pub const MEGAMISSION_AUXILIARY_VALUE_OFFSET: usize = 17;
pub const MEGAMISSION_AUXILIARY_KIND_OFFSET: usize = 21;
/// PlanMgr's flag: 0 an ordinary order, 1 a plan append, 2 a plan dispatch.
pub const MEGAMISSION_PLANNING_OFFSET: usize = 22;
pub const MEGAMISSION_OWNED_PAYLOAD_LEN: usize = 23;

pub const ABSTRACT_OBJECT_TARGET_KIND: u8 = 0x34;
pub const CELL_TARGET_KIND: u8 = 0x0b;
/// VERA orders v1. The kind distinguishes two cell words from every
/// retail token, including noncanonical signed values in old recordings.
pub const EXTENDED_CELL_TARGET_KIND_V1: u8 = 0x8b;
/// Only MOVE may use this secondary token. The destination remains a native
/// (or extended) cell, leaving the planning auxiliary token independent.
pub const DECK_LEVEL_KIND_V1: u8 = 0x8c;
pub const NULL_TARGET_KIND: u8 = 0;
const MOVE_ACTION: u8 = 2;
const AREA_GUARD_ACTION: u8 = 11;
const CELL_TOKEN_ROW_STRIDE: i32 = 1000;

/// A malformed fixed-width synchronized command record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CommandRecordError {
    #[error("command record must be exactly {expected} bytes, got {actual}")]
    InvalidLength { expected: usize, actual: usize },
    #[error("command payload can contain at most {max} bytes, got {actual}")]
    PayloadTooLong { max: usize, actual: usize },
}

/// A cell which cannot make the native `x + y * 1000` round trip exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("cell ({x}, {y}) is not exactly decodable from its native target token")]
pub struct MegaMissionCellTokenError {
    pub x: i16,
    pub y: i16,
}

/// Native-width synchronized command envelope.
///
/// The header is seven bytes: opcode, flags, signed house id, and a signed
/// little-endian frame stamp. The remaining 104 bytes are an opcode-specific
/// payload. Keeping the payload opaque here lets the admission boundary
/// preserve every byte without coupling transport to command dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRecord {
    bytes: [u8; COMMAND_RECORD_LEN],
}

impl Serialize for CommandRecord {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeTuple;

        let mut record = serializer.serialize_tuple(COMMAND_RECORD_LEN)?;
        for byte in &self.bytes {
            record.serialize_element(byte)?;
        }
        record.end()
    }
}

impl<'de> Deserialize<'de> for CommandRecord {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct CommandRecordVisitor;

        impl<'de> serde::de::Visitor<'de> for CommandRecordVisitor {
            type Value = CommandRecord;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(
                    formatter,
                    "an exact {COMMAND_RECORD_LEN}-byte command record"
                )
            }

            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                let mut bytes = [0; COMMAND_RECORD_LEN];
                for (index, byte) in bytes.iter_mut().enumerate() {
                    *byte = sequence
                        .next_element()?
                        .ok_or_else(|| serde::de::Error::invalid_length(index, &self))?;
                }
                Ok(CommandRecord { bytes })
            }
        }

        deserializer.deserialize_tuple(COMMAND_RECORD_LEN, CommandRecordVisitor)
    }
}

impl CommandRecord {
    /// Encode a freshly issued command with deterministic zeroed padding.
    ///
    /// A negative house id produces the native null-event header: opcode zero
    /// and house `-1`. The frame stamp is still written and the payload is not
    /// admitted.
    pub fn encode(
        opcode: u8,
        house_id: i32,
        frame_stamp: i32,
        payload: &[u8],
    ) -> Result<Self, CommandRecordError> {
        if payload.len() > COMMAND_RECORD_PAYLOAD_LEN {
            return Err(CommandRecordError::PayloadTooLong {
                max: COMMAND_RECORD_PAYLOAD_LEN,
                actual: payload.len(),
            });
        }

        let mut record = Self {
            bytes: [0; COMMAND_RECORD_LEN],
        };
        record.set_issue_header(opcode, house_id, frame_stamp);
        if house_id >= 0 {
            record.payload_mut()[..payload.len()].copy_from_slice(payload);
        }
        Ok(record)
    }

    /// Decode one record without applying queue-admission mutations.
    pub fn decode_exact(bytes: &[u8]) -> Result<Self, CommandRecordError> {
        let bytes = <[u8; COMMAND_RECORD_LEN]>::try_from(bytes).map_err(|_| {
            CommandRecordError::InvalidLength {
                expected: COMMAND_RECORD_LEN,
                actual: bytes.len(),
            }
        })?;
        Ok(Self { bytes })
    }

    /// Admit one wire/replay record into the synchronized command queue.
    ///
    /// Admission is intentionally structural: any opcode, house byte, frame,
    /// and payload are preserved. Only the processed marker is cleared.
    pub fn admit_exact(bytes: &[u8]) -> Result<Self, CommandRecordError> {
        let mut record = Self::decode_exact(bytes)?;
        record.clear_processed();
        Ok(record)
    }

    #[inline]
    pub fn opcode(&self) -> u8 {
        self.bytes[COMMAND_RECORD_OPCODE_OFFSET]
    }

    #[inline]
    pub fn flags(&self) -> u8 {
        self.bytes[COMMAND_RECORD_FLAGS_OFFSET]
    }

    #[inline]
    pub fn house_id(&self) -> i8 {
        self.bytes[COMMAND_RECORD_HOUSE_OFFSET] as i8
    }

    #[inline]
    pub fn frame_stamp(&self) -> i32 {
        i32::from_le_bytes(array_at::<COMMAND_RECORD_FRAME_OFFSET, 4, _>(&self.bytes))
    }

    #[inline]
    pub fn payload(&self) -> &[u8] {
        &self.bytes[COMMAND_RECORD_PAYLOAD_OFFSET..]
    }

    /// The `N` payload bytes at `AT`. A field that would run past the
    /// payload fails the build, as [`array_at`] does.
    #[inline]
    pub fn payload_field<const AT: usize, const N: usize>(&self) -> [u8; N] {
        const {
            assert!(
                AT + N <= COMMAND_RECORD_PAYLOAD_LEN,
                "a field past the payload"
            )
        };
        std::array::from_fn(|index| self.bytes[COMMAND_RECORD_PAYLOAD_OFFSET + AT + index])
    }

    #[inline]
    pub fn payload_mut(&mut self) -> &mut [u8] {
        &mut self.bytes[COMMAND_RECORD_PAYLOAD_OFFSET..]
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8; COMMAND_RECORD_LEN] {
        &self.bytes
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn into_bytes(self) -> [u8; COMMAND_RECORD_LEN] {
        self.bytes
    }

    /// Apply the header writes made when a local command is issued.
    ///
    /// Flags and payload remain untouched, including for a null event.
    pub fn set_issue_header(&mut self, opcode: u8, house_id: i32, frame_stamp: i32) {
        if house_id < 0 {
            self.bytes[COMMAND_RECORD_OPCODE_OFFSET] = 0;
            self.bytes[COMMAND_RECORD_HOUSE_OFFSET] = u8::MAX;
        } else {
            self.bytes[COMMAND_RECORD_OPCODE_OFFSET] = opcode;
            self.bytes[COMMAND_RECORD_HOUSE_OFFSET] = house_id as u8;
        }
        self.set_frame_stamp(frame_stamp);
    }

    #[inline]
    pub fn set_frame_stamp(&mut self, frame_stamp: i32) {
        self.bytes[COMMAND_RECORD_FRAME_OFFSET..COMMAND_RECORD_PAYLOAD_OFFSET]
            .copy_from_slice(&frame_stamp.to_le_bytes());
    }

    #[inline]
    pub fn set_house_id(&mut self, house_id: i8) {
        self.bytes[COMMAND_RECORD_HOUSE_OFFSET] = house_id as u8;
    }

    #[inline]
    pub fn is_processed(&self) -> bool {
        self.flags() & COMMAND_RECORD_PROCESSED_FLAG != 0
    }

    #[inline]
    pub fn mark_processed(&mut self) {
        self.bytes[COMMAND_RECORD_FLAGS_OFFSET] |= COMMAND_RECORD_PROCESSED_FLAG;
    }

    #[inline]
    pub fn clear_processed(&mut self) {
        self.bytes[COMMAND_RECORD_FLAGS_OFFSET] &= !COMMAND_RECORD_PROCESSED_FLAG;
    }

    /// EventClass constructor4C65E0, shared by IDLE6, SCATTER7, DEPLOY9 and
    /// Display REPAIR15. Target6E6AB0 supplies the identifier and kind0x34;
    /// the constructor writes only the header and this five-byte token.
    /// Source: original gamemd.exe instructions4C6608..4C663D.
    fn write_object_target(&mut self, opcode: u8, house_id: i8, frame: i32, entity_id: i32) {
        self.set_issue_header(opcode, i32::from(house_id), frame);
        if house_id < 0 {
            return;
        }
        let (value, kind) = MegaMissionTarget::Object { id: entity_id }
            .token()
            .expect("an Abstract token has no Cell conversion");
        self.payload_mut()[..4].copy_from_slice(&value.to_le_bytes());
        self.payload_mut()[4] = kind;
    }

    /// Target6E6F20 resolves only the object-token kind0x34. Decoding the
    /// identifier here leaves object liveness to the execution boundary.
    fn object_target_id(&self) -> Option<i32> {
        let value = i32::from_le_bytes(self.payload()[..4].try_into().ok()?);
        match MegaMissionTarget::from_token(value, self.payload()[4])? {
            MegaMissionTarget::Object { id } => Some(id),
            _ => None,
        }
    }
}

/// TargetClass events share constructor4C65E0's five-byte object token.
/// SELL is Event16 (4C6F12), Primary is Event11 (4C718C). Bunker eject is a
/// VERA-only token, kept on the wire so old recordings decode; its decoded
/// command routes through the tank's Unload mission, not a direct release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectAction {
    Sell,
    Primary,
    EjectBunker,
}

pub const VERA_EJECT_BUNKER_OPCODE: u8 = 0x31;
pub const VERA_PAID_SUPER_OPCODE: u8 = 0x30;
pub const VERA_CYCLE_PRODUCER_OPCODE: u8 = 0x32;
pub const VERA_PAID_SUPER_PAYLOAD_LEN: u8 = 21;
pub const TARGET_HOUSE_OPCODE: u8 = 0x33;
pub const TARGET_HOUSE_PAYLOAD_LEN: u8 = 2 + VERA_PAID_SUPER_PAYLOAD_LEN;
/// `CycleProducerRecord`'s one category byte.
pub const VERA_CYCLE_PRODUCER_PAYLOAD_LEN: u8 = 1;
/// VERA-only: a Wasm client module's message (RFC 0001 section 10,
/// [`ModuleMessageRecord`]).
pub const VERA_MODULE_MESSAGE_OPCODE: u8 = 0x34;
/// Its fixed body: source, length, then [`MODULE_MESSAGE_BYTES`] bytes.
pub const VERA_MODULE_MESSAGE_PAYLOAD_LEN: u8 = 2 + MODULE_MESSAGE_BYTES as u8;
/// VERA-only: one House's dropship candidate indices, issued once at start.
/// 0x36 is Move Together and 0x37 the planning batch, so this record sits after them.
pub const VERA_DROPSHIP_LOADOUT_OPCODE: u8 = 0x38;
/// The picks, then the picks they were changed from: each a count followed by
/// up to fifteen indices, with zero padding.
pub const VERA_DROPSHIP_LOADOUT_PAYLOAD_LEN: u8 = 2 * DROPSHIP_PICKS_LEN as u8;
/// One pick list in a 0x38 or 0x39 body.
const DROPSHIP_PICKS_LEN: usize = 16;
/// VERA-only: one House's dropship picks so far while it still chooses. It
/// moves no money: the countdown's end accepts the last one, and observers,
/// live watchers and replays show it. Same body as 0x38.
pub const VERA_DROPSHIP_DRAFT_OPCODE: u8 = 0x39;
/// The largest message (RFC 0001 15.4).
pub const MODULE_MESSAGE_BYTES: usize = crate::sim::MAX_MESSAGE_BYTES;
/// VERA-only: `SPECIAL_PLACE` scoped to a specific provider building id for
/// `SuperWeaponPerBuilding=yes` silos (`[`SuperBuildingPlaceRecord`]`).
pub const VERA_SILO_SUPER_OPCODE: u8 = 0x35;
/// Layout: `type_index:i32, building_id:i32, cell:i16x2` (12 bytes).
pub const VERA_SILO_SUPER_PAYLOAD_LEN: u8 = 12;
/// VERA-only: who plays a House from now on ([`HandOverRecord`]).
pub const VERA_HAND_OVER_OPCODE: u8 = 0x3A;
/// Layout: `house_index:i32, controller:u8` (5 bytes).
pub const VERA_HAND_OVER_PAYLOAD_LEN: u8 = 5;
/// VERA-only: whether the sending player is here ([`PresenceRecord`]).
pub const VERA_PRESENCE_OPCODE: u8 = 0x3B;
/// Layout: `here:u8, reached:u32` (5 bytes).
pub const VERA_PRESENCE_PAYLOAD_LEN: u8 = 5;

#[path = "planning_batch.rs"]
pub mod planning_batch;

/// A single member of a Move Together ground order. The shared number
/// identifies a click on the issuing side. It grants no control over any
/// other member. Each move still has its own actor and destination.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MoveTogetherRecord {
    pub house_id: i8,
    pub frame: i32,
    pub actor: u32,
    pub group: u32,
    pub destination: (u16, u16),
}

impl MoveTogetherRecord {
    pub const OPCODE: u8 = 0x36;
    pub const LEN: u8 = 12;

    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let mut bytes = [0; Self::LEN as usize];
        bytes[..4].copy_from_slice(&self.actor.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.group.to_le_bytes());
        bytes[8..10].copy_from_slice(&self.destination.0.to_le_bytes());
        bytes[10..].copy_from_slice(&self.destination.1.to_le_bytes());
        CommandRecord::encode(Self::OPCODE, i32::from(self.house_id), self.frame, &bytes)
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != Self::OPCODE || record.house_id() < 0 {
            return None;
        }
        let actor = u32::from_le_bytes(record.payload_field::<0, 4>());
        if actor > i32::MAX as u32 {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            actor,
            group: u32::from_le_bytes(record.payload_field::<4, 4>()),
            destination: (
                u16::from_le_bytes(record.payload_field::<8, 2>()),
                u16::from_le_bytes(record.payload_field::<10, 2>()),
            ),
        })
    }

    /// Convert only plain cell moves after the usual click has been
    /// resolved and authorized. Object, attack and plan orders stay intact.
    pub fn from_move(record: &CommandRecord, group: u32) -> Option<CommandRecord> {
        let movement = MegaMissionRecord::decode(record)?;
        let MegaMissionOrder::Move { target_x, target_y } = movement.order else {
            return None;
        };
        if movement.auxiliary != MegaMissionTarget::Null {
            return None;
        }
        Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            actor: u32::try_from(movement.source_id).ok()?,
            group,
            destination: (target_x as u16, target_y as u16),
        }
        .encode()
        .ok()
    }

    pub fn assign(record: &mut CommandRecord, destination: (i16, i16)) {
        debug_assert_eq!(record.opcode(), Self::OPCODE);
        let payload = record.payload_mut();
        payload[8..10].copy_from_slice(&destination.0.to_le_bytes());
        payload[10..12].copy_from_slice(&destination.1.to_le_bytes());
    }
}

/// Original byte table8208EC, indexed by the 47 Event opcodes (0..2E).
/// RESPONSE_TIME1B starts at Event+0D; ADDPLAYER1F carries external storage.
const NATIVE_EVENT_BODY_LENGTHS: [u8; 47] = [
    0, 5, 5, 4, 23, 24, 5, 5, 0, 5, 5, 16, 0, 4, 12, 12, 12, 5, 8, 0, 16, 5, 5, 4, 4, 0, 0, 1, 7,
    0, 10, 4, 5, 2, 0, 4, 4, 104, 64, 0, 4, 5, 10, 0, 5, 4, 12,
];

/// The payload bytes an Event carries on the wire: its8208EC row, or a VERA
/// or Ares record's fixed length; `None` for an opcode nothing defines. The
/// packet codec (`net::event_packet`) and `TargetHouseRecord` both size a
/// body from here.
pub fn event_body_len(opcode: u8) -> Option<u8> {
    match opcode {
        MoveTogetherRecord::OPCODE => Some(MoveTogetherRecord::LEN),
        planning_batch::OPCODE => Some(COMMAND_RECORD_PAYLOAD_LEN as u8),
        VERA_PAID_SUPER_OPCODE => Some(VERA_PAID_SUPER_PAYLOAD_LEN),
        // Constructor4C65E0's object token, as SELL carries.
        VERA_EJECT_BUNKER_OPCODE => event_body_len(ObjectAction::Sell.opcode()),
        VERA_CYCLE_PRODUCER_OPCODE => Some(VERA_CYCLE_PRODUCER_PAYLOAD_LEN),
        TARGET_HOUSE_OPCODE => Some(TARGET_HOUSE_PAYLOAD_LEN),
        VERA_MODULE_MESSAGE_OPCODE => Some(VERA_MODULE_MESSAGE_PAYLOAD_LEN),
        VERA_SILO_SUPER_OPCODE => Some(VERA_SILO_SUPER_PAYLOAD_LEN),
        VERA_DROPSHIP_LOADOUT_OPCODE | VERA_DROPSHIP_DRAFT_OPCODE => {
            Some(VERA_DROPSHIP_LOADOUT_PAYLOAD_LEN)
        }
        VERA_HAND_OVER_OPCODE => Some(VERA_HAND_OVER_PAYLOAD_LEN),
        VERA_PRESENCE_OPCODE => Some(VERA_PRESENCE_PAYLOAD_LEN),
        // Ares 3.0 1006A130: TrenchRedirectClick (0x60) carries 10 bytes. Only
        // a game Ares plays in raises one (`context_order`'s trench Enter).
        ARES_TRENCH_REDIRECT_OPCODE => Some(ARES_TRENCH_REDIRECT_PAYLOAD_LEN),
        _ => NATIVE_EVENT_BODY_LENGTHS.get(usize::from(opcode)).copied(),
    }
}

/// An explicit third-party House for a VERA economic event. The enclosing
/// record retains the issuing source in its native header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetHouseRecord {
    pub target_house: u8,
    pub command: CommandRecord,
}

impl TargetHouseRecord {
    /// The economic events that may name a third-party House, each with its
    /// own body length.
    fn inner_payload_len(opcode: u8) -> Option<usize> {
        matches!(
            opcode,
            PRODUCE_OPCODE
                | SUSPEND_OPCODE
                | ABANDON_OPCODE
                | ABANDON_ALL_OPCODE
                | PLACE_OPCODE
                | SpecialPlaceRecord::OPCODE
                | VERA_PAID_SUPER_OPCODE
                | VERA_SILO_SUPER_OPCODE
                | VERA_CYCLE_PRODUCER_OPCODE
        )
        .then(|| event_body_len(opcode))
        .flatten()
        .map(usize::from)
    }

    pub fn encode(target_house: u8, command: &CommandRecord) -> Option<CommandRecord> {
        if command.house_id() < 0 {
            return None;
        }
        let length = Self::inner_payload_len(command.opcode())?;
        let mut payload = [0; TARGET_HOUSE_PAYLOAD_LEN as usize];
        payload[0] = target_house;
        payload[1] = command.opcode();
        payload[2..2 + length].copy_from_slice(&command.payload()[..length]);
        CommandRecord::encode(
            TARGET_HOUSE_OPCODE,
            i32::from(command.house_id()),
            command.frame_stamp(),
            &payload,
        )
        .ok()
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != TARGET_HOUSE_OPCODE || record.house_id() < 0 {
            return None;
        }
        // Local mirrors retain the fixed record tail beyond the transmitted body.
        let payload = &record.payload()[..usize::from(TARGET_HOUSE_PAYLOAD_LEN)];
        let opcode = payload[1];
        let length = Self::inner_payload_len(opcode)?;
        if payload[2 + length..].iter().any(|&byte| byte != 0) {
            return None;
        }
        let command = CommandRecord::encode(
            opcode,
            i32::from(record.house_id()),
            record.frame_stamp(),
            &payload[2..2 + length],
        )
        .ok()?;
        Some(Self {
            target_house: payload[0],
            command,
        })
    }
}

impl ObjectAction {
    pub const fn opcode(self) -> u8 {
        match self {
            Self::Sell => 0x16,
            Self::Primary => 0x11,
            Self::EjectBunker => VERA_EJECT_BUNKER_OPCODE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectActionRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
    pub action: ObjectAction,
}

impl ObjectActionRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(
            self.action.opcode(),
            self.house_id,
            self.frame,
            self.entity_id,
        );
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        let action = match record.opcode() {
            0x16 => ObjectAction::Sell,
            0x11 => ObjectAction::Primary,
            VERA_EJECT_BUNKER_OPCODE => ObjectAction::EjectBunker,
            _ => return None,
        };
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
            action,
        })
    }
}

/// SPECIAL_PLACE constructor4C6B60 stores the SuperWeaponTypes index at+7,
/// then CellStruct at+B/+D. Execute4C78D6 passes both to House::Fire_SW4FAE50.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpecialPlaceRecord {
    pub house_id: i8,
    pub frame: i32,
    pub type_index: i32,
    pub cell: (i16, i16),
}
impl SpecialPlaceRecord {
    pub const OPCODE: u8 = 0x12;
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let mut payload = [0; 8];
        payload[..4].copy_from_slice(&self.type_index.to_le_bytes());
        payload[4..6].copy_from_slice(&self.cell.0.to_le_bytes());
        payload[6..8].copy_from_slice(&self.cell.1.to_le_bytes());
        CommandRecord::encode(Self::OPCODE, i32::from(self.house_id), self.frame, &payload)
    }
    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == Self::OPCODE).then(|| Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            type_index: i32::from_le_bytes(record.payload_field::<0, 4>()),
            cell: (
                i16::from_le_bytes(record.payload_field::<4, 2>()),
                i16::from_le_bytes(record.payload_field::<6, 2>()),
            ),
        })
    }
}

/// VERA per-building `SPECIAL_PLACE` transport (`VERA_SILO_SUPER_OPCODE` 0x35).
/// Names a specific provider building so multi-silo `SuperWeaponPerBuilding=yes`
/// clicks fire and recharge the exact silo the player selected.
/// Layout: `type_index:i32, building_id:i32, cell:i16x2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuperBuildingPlaceRecord {
    pub house_id: i8,
    pub frame: i32,
    pub type_index: i32,
    pub building_id: i32,
    pub cell: (i16, i16),
}
impl SuperBuildingPlaceRecord {
    pub const OPCODE: u8 = VERA_SILO_SUPER_OPCODE;
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let mut payload = [0; VERA_SILO_SUPER_PAYLOAD_LEN as usize];
        payload[0..4].copy_from_slice(&self.type_index.to_le_bytes());
        payload[4..8].copy_from_slice(&self.building_id.to_le_bytes());
        payload[8..10].copy_from_slice(&self.cell.0.to_le_bytes());
        payload[10..12].copy_from_slice(&self.cell.1.to_le_bytes());
        CommandRecord::encode(Self::OPCODE, i32::from(self.house_id), self.frame, &payload)
    }
    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == Self::OPCODE).then(|| Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            type_index: i32::from_le_bytes(record.payload_field::<0, 4>()),
            building_id: i32::from_le_bytes(record.payload_field::<4, 4>()),
            cell: (
                i16::from_le_bytes(record.payload_field::<8, 2>()),
                i16::from_le_bytes(record.payload_field::<10, 2>()),
            ),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaidSuperAction {
    Begin,
    Complete,
    Cancel,
}

/// VERA paid-power ticket transport. Rule-array indices are portable across
/// clients whose interners differ; the one-use sequence remains a full u64.
/// Layout: action:u8, source:i32, destination:i32, sequence:u64, cell:i16x2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaidSuperRecord {
    pub house_id: i8,
    pub frame: i32,
    pub action: PaidSuperAction,
    pub source: i32,
    pub destination: i32,
    pub sequence: u64,
    pub cell: (i16, i16),
}
impl PaidSuperRecord {
    fn canonical(self) -> bool {
        self.house_id >= 0
            && self.source >= 0
            && self.destination >= 0
            && self.source != self.destination
            && self.sequence != 0
            && if self.action == PaidSuperAction::Cancel {
                self.cell == (0, 0)
            } else {
                (0..crate::sim::MAX_CELL_SIDE as i16).contains(&self.cell.0)
                    && (0..crate::sim::MAX_CELL_SIDE as i16).contains(&self.cell.1)
            }
    }
    pub fn encode(self) -> Option<CommandRecord> {
        if !self.canonical() {
            return None;
        }
        let mut payload = [0; VERA_PAID_SUPER_PAYLOAD_LEN as usize];
        payload[0] = match self.action {
            PaidSuperAction::Begin => 0,
            PaidSuperAction::Complete => 1,
            PaidSuperAction::Cancel => 2,
        };
        payload[1..5].copy_from_slice(&self.source.to_le_bytes());
        payload[5..9].copy_from_slice(&self.destination.to_le_bytes());
        payload[9..17].copy_from_slice(&self.sequence.to_le_bytes());
        payload[17..19].copy_from_slice(&self.cell.0.to_le_bytes());
        payload[19..21].copy_from_slice(&self.cell.1.to_le_bytes());
        CommandRecord::encode(
            VERA_PAID_SUPER_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &payload,
        )
        .ok()
    }
    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != VERA_PAID_SUPER_OPCODE {
            return None;
        }
        let payload = record.payload();
        let value = Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            action: match payload[0] {
                0 => PaidSuperAction::Begin,
                1 => PaidSuperAction::Complete,
                2 => PaidSuperAction::Cancel,
                _ => return None,
            },
            source: i32::from_le_bytes(payload[1..5].try_into().ok()?),
            destination: i32::from_le_bytes(payload[5..9].try_into().ok()?),
            sequence: u64::from_le_bytes(payload[9..17].try_into().ok()?),
            cell: (
                i16::from_le_bytes(payload[17..19].try_into().ok()?),
                i16::from_le_bytes(payload[19..21].try_into().ok()?),
            ),
        };
        value.canonical().then_some(value)
    }
}

/// VERA sidebar cycling resolves the next primary at execution, preserving
/// the order of multiple queued cycles through the existing production owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CycleProducerRecord {
    pub house_id: i8,
    pub frame: i32,
    pub category: ProductionCategory,
}
impl CycleProducerRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let category = match self.category {
            ProductionCategory::Building => 0,
            ProductionCategory::Defense => 1,
            ProductionCategory::Infantry => 2,
            ProductionCategory::Vehicle => 3,
            ProductionCategory::Aircraft => 4,
            ProductionCategory::Ship => 5,
        };
        CommandRecord::encode(
            VERA_CYCLE_PRODUCER_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &[category],
        )
    }
    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != VERA_CYCLE_PRODUCER_OPCODE {
            return None;
        }
        let category = match record.payload()[0] {
            0 => ProductionCategory::Building,
            1 => ProductionCategory::Defense,
            2 => ProductionCategory::Infantry,
            3 => ProductionCategory::Vehicle,
            4 => ProductionCategory::Aircraft,
            5 => ProductionCategory::Ship,
            _ => return None,
        };
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            category,
        })
    }
}

/// A Wasm client module's message for the same source's simulation module
/// (`client_send_message`, RFC 0001 section 10): VERA opcode 0x34 with a
/// fixed body of the source (0 mod, 1 map), the length, and the bytes
/// zero-padded to [`MODULE_MESSAGE_BYTES`]. The header's sender is the
/// sending player, which the engine fills: a module cannot name another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleMessageRecord {
    pub house_id: i8,
    pub frame: i32,
    pub source: u8,
    pub data: Vec<u8>,
}

/// Reserved wire band for stacked Multi-Mod `ui.wasm` -> `rules.wasm` messages
/// (`128 + k` <-> `ModuleSource::ModLayer(k)`).
pub const MODULE_MESSAGE_MOD_LAYER_BASE: u8 = 128;

impl ModuleMessageRecord {
    /// `None` for an unknown source or a message longer than
    /// [`MODULE_MESSAGE_BYTES`].
    pub fn encode(&self) -> Option<CommandRecord> {
        let valid_source = self.source <= 1
            || (MODULE_MESSAGE_MOD_LAYER_BASE..MODULE_MESSAGE_MOD_LAYER_BASE + 32)
                .contains(&self.source);
        if !valid_source || self.data.len() > MODULE_MESSAGE_BYTES {
            return None;
        }
        let mut payload = [0u8; VERA_MODULE_MESSAGE_PAYLOAD_LEN as usize];
        payload[0] = self.source;
        payload[1] = self.data.len() as u8;
        payload[2..2 + self.data.len()].copy_from_slice(&self.data);
        CommandRecord::encode(
            VERA_MODULE_MESSAGE_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &payload,
        )
        .ok()
    }

    /// `None` for another opcode, an unknown source, a length past
    /// [`MODULE_MESSAGE_BYTES`] or padding that is not zero.
    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != VERA_MODULE_MESSAGE_OPCODE {
            return None;
        }
        let payload = &record.payload()[..usize::from(VERA_MODULE_MESSAGE_PAYLOAD_LEN)];
        let (source, len) = (payload[0], usize::from(payload[1]));
        let valid_source =
            source <= 1 || (MODULE_MESSAGE_MOD_LAYER_BASE..MODULE_MESSAGE_MOD_LAYER_BASE + 32).contains(&source);
        if !valid_source || len > MODULE_MESSAGE_BYTES || payload[2 + len..].iter().any(|&b| b != 0)
        {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            source,
            data: payload[2..2 + len].to_vec(),
        })
    }
}

/// One player's dropship picks, indexed into their agreed candidate list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropshipLoadoutRecord {
    pub house_id: i8,
    pub frame: i32,
    pub picks: Vec<u8>,
    /// The picks the player changed them from. Players who share a House
    /// choose at once, so only what differs is applied to the House's picks.
    pub base: Vec<u8>,
}

impl DropshipLoadoutRecord {
    pub fn encode(&self) -> Option<CommandRecord> {
        self.encode_as(VERA_DROPSHIP_LOADOUT_OPCODE)
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        Self::decode_as(record, VERA_DROPSHIP_LOADOUT_OPCODE)
    }

    /// The same picks as a 0x39 draft preview.
    pub fn encode_draft(&self) -> Option<CommandRecord> {
        self.encode_as(VERA_DROPSHIP_DRAFT_OPCODE)
    }

    pub fn decode_draft(record: &CommandRecord) -> Option<Self> {
        Self::decode_as(record, VERA_DROPSHIP_DRAFT_OPCODE)
    }

    fn encode_as(&self, opcode: u8) -> Option<CommandRecord> {
        let mut payload = [0u8; VERA_DROPSHIP_LOADOUT_PAYLOAD_LEN as usize];
        for (list, body) in [&self.picks, &self.base]
            .into_iter()
            .zip(payload.chunks_exact_mut(DROPSHIP_PICKS_LEN))
        {
            let (count, slots) = body.split_first_mut()?;
            slots.get_mut(..list.len())?.copy_from_slice(list);
            *count = list.len() as u8;
        }
        CommandRecord::encode(opcode, i32::from(self.house_id), self.frame, &payload).ok()
    }

    fn decode_as(record: &CommandRecord, opcode: u8) -> Option<Self> {
        if record.opcode() != opcode {
            return None;
        }
        let payload = record
            .payload()
            .get(..usize::from(VERA_DROPSHIP_LOADOUT_PAYLOAD_LEN))?;
        let (picks, base) = payload.split_at_checked(DROPSHIP_PICKS_LEN)?;
        let list = |body: &[u8]| {
            let (&count, slots) = body.split_first()?;
            let (list, padding) = slots.split_at_checked(usize::from(count))?;
            padding.iter().all(|&byte| byte == 0).then(|| list.to_vec())
        };
        let (picks, base) = (list(picks)?, list(base)?);
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            picks,
            base,
        })
    }
}

/// Who plays a House after [`Command::HandOver`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HouseController {
    /// The player who gives the order.
    Player,
    /// The computer, at a computer slot's level: the code a launch's seats
    /// carry (`skirmish_launch::AiDifficulty::seat_code`).
    Computer { level: u8 },
}

/// VERA-only: `house_index`'s House is played by `controller` from now on
/// ([`Command::HandOver`]). It names the House rather than taking the
/// sender's, so the same event can seat a player at a House they do not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandOverRecord {
    pub house_id: i8,
    pub frame: i32,
    pub house_index: i32,
    pub controller: HouseController,
}

impl HandOverRecord {
    /// The controller byte of a House its player takes back.
    const PLAYER: u8 = u8::MAX;

    /// `None` for a sender no event header can carry, or a level that is no
    /// computer's.
    pub fn encode(self) -> Option<CommandRecord> {
        let controller = match self.controller {
            HouseController::Player => Self::PLAYER,
            HouseController::Computer { level } => (level != Self::PLAYER).then_some(level)?,
        };
        let [a, b, c, d] = self.house_index.to_le_bytes();
        CommandRecord::encode(
            VERA_HAND_OVER_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &[a, b, c, d, controller],
        )
        .ok()
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != VERA_HAND_OVER_OPCODE || record.house_id() < 0 {
            return None;
        }
        let [controller] = record.payload_field::<4, 1>();
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            house_index: i32::from_le_bytes(record.payload_field::<0, 4>()),
            controller: match controller {
                Self::PLAYER => HouseController::Player,
                level => HouseController::Computer { level },
            },
        })
    }
}

/// VERA-only: the sender's own game says that its player is here, or that
/// they leave for now ([`Command::Presence`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresenceRecord {
    pub house_id: i8,
    pub frame: i32,
    pub here: bool,
    /// The match frame the sender's game had reached. The header's frame is
    /// where the record joins the match, which a game that is still catching
    /// up may be far behind.
    pub reached: u32,
}

impl PresenceRecord {
    /// `None` for a sender no event header can carry.
    pub fn encode(self) -> Option<CommandRecord> {
        let mut payload = [0; VERA_PRESENCE_PAYLOAD_LEN as usize];
        payload[0] = u8::from(self.here);
        payload[1..].copy_from_slice(&self.reached.to_le_bytes());
        CommandRecord::encode(
            VERA_PRESENCE_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &payload,
        )
        .ok()
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != VERA_PRESENCE_OPCODE || record.house_id() < 0 {
            return None;
        }
        let here = match record.payload_field::<0, 1>() {
            [0] => false,
            [1] => true,
            _ => return None,
        };
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            here,
            reached: u32::from_le_bytes(record.payload_field::<1, 4>()),
        })
    }
}

/// Ares 3.0 `AresNetEvent::Events::TrenchRedirectClick`: a selected
/// trench's occupants move into the trench on the clicked Cell.
pub const ARES_TRENCH_REDIRECT_OPCODE: u8 = 0x60;
/// Its payload length (Ares.dll `1006A130` answers 10 for 0x60).
pub const ARES_TRENCH_REDIRECT_PAYLOAD_LEN: u8 = 10;

/// Typed view of the Ares TrenchRedirectClick event (0x60): the target
/// Cell's five-byte TargetClass token, then the source Building's
/// (RaiseTrenchRedirectClick `1006A170`). The Cell token is
/// `x + y * 1000`, kind `0x0B` unless the value is 0, which leaves kind 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AresTrenchRedirectRecord {
    pub house_id: i8,
    pub frame: i32,
    pub target: MegaMissionTarget,
    pub source: MegaMissionTarget,
}

impl AresTrenchRedirectRecord {
    /// `cell` is the clicked building's Cell, `source_id` the selected
    /// building's ID.
    pub fn encode_cell(
        house_id: i8,
        frame: i32,
        (x, y): (i16, i16),
        source_id: i32,
    ) -> Result<CommandRecord, CommandRecordError> {
        let value = i32::from(x) + i32::from(y) * CELL_TOKEN_ROW_STRIDE;
        let kind = if value != 0 { CELL_TARGET_KIND } else { 0 };
        let mut payload = [0u8; ARES_TRENCH_REDIRECT_PAYLOAD_LEN as usize];
        payload[..4].copy_from_slice(&value.to_le_bytes());
        payload[4] = kind;
        payload[5..9].copy_from_slice(&source_id.to_le_bytes());
        payload[9] = ABSTRACT_OBJECT_TARGET_KIND;
        CommandRecord::encode(
            ARES_TRENCH_REDIRECT_OPCODE,
            i32::from(house_id),
            frame,
            &payload,
        )
    }

    /// A token that resolves to no Cell or no object decodes to
    /// [`MegaMissionTarget::Null`], which the handler drops as
    /// `TargetClass::As_Cell`/`As_Building` answering null does.
    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != ARES_TRENCH_REDIRECT_OPCODE {
            return None;
        }
        let payload = record.payload();
        let token = |at: usize| {
            let value = i32::from_le_bytes(payload[at..at + 4].try_into().ok()?);
            Some(
                MegaMissionTarget::from_token(value, payload[at + 4])
                    .unwrap_or(MegaMissionTarget::Null),
            )
        };
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            target: token(0)?,
            source: token(5)?,
        })
    }
}

/// Typed view of native opcode `0x17`'s fixed record fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SellWallAtCellRecord {
    pub house_id: i8,
    pub frame: u32,
    pub x: i16,
    pub y: i16,
}

impl SellWallAtCellRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let mut payload = [0u8; 4];
        payload[..2].copy_from_slice(&self.x.to_le_bytes());
        payload[2..].copy_from_slice(&self.y.to_le_bytes());
        CommandRecord::encode(
            SELL_WALL_AT_CELL_OPCODE,
            i32::from(self.house_id),
            self.frame as i32,
            &payload,
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != SELL_WALL_AT_CELL_OPCODE {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp() as u32,
            x: i16::from_le_bytes(record.payload()[..2].try_into().ok()?),
            y: i16::from_le_bytes(record.payload()[2..4].try_into().ok()?),
        })
    }
}

/// Typed view of native opcode `0x13`'s header-only EXIT event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitRecord {
    pub house_id: i8,
    pub frame: u32,
}

impl ExitRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        CommandRecord::encode(
            EXIT_OPCODE,
            i32::from(self.house_id),
            self.frame as i32,
            &[],
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == EXIT_OPCODE).then(|| Self {
            house_id: record.house_id(),
            frame: record.frame_stamp() as u32,
        })
    }
}

/// Target event used by Scatter. Original `EventClass` constructor4C65E0
/// writes the Abstract token at Event+7..11, preserving flags and unused tail.
/// Its signed house check uses the existing null-header owner, including
/// negative-house/positive-UID and positive-house/negative-UID controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScatterRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
}

impl ScatterRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(SCATTER_OPCODE, self.house_id, self.frame, self.entity_id);
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != SCATTER_OPCODE {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
        })
    }
}

/// DETONATE10 carries the carrier's object token, as SCATTER7
/// (`EventClass` constructor `0x004C65E0`, called at `0x004D762E`). Its
/// house byte is the bomb's house (`+0x28`), not the clicking player's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetonateRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
}

impl DetonateRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(DETONATE_OPCODE, self.house_id, self.frame, self.entity_id);
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != DETONATE_OPCODE {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
        })
    }
}

/// IDLE6 carries the same object token as SCATTER7. StopCommand730EE7
/// selects opcode6; EventClass's jump table4C8128 reaches Stop4C74CB.
/// Source: original gamemd.exe instructions, including6FFE0F..6FFE34.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
}

impl StopRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(IDLE_OPCODE, self.house_id, self.frame, self.entity_id);
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != IDLE_OPCODE {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
        })
    }
}

/// Event09's object token. The D key730D15 calls ClickedEvent6FFE00;
/// self-click action4 instead sends a MegaMission Unload through4D75ED.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeployRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
}

impl DeployRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(DEPLOY_OPCODE, self.house_id, self.frame, self.entity_id);
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == DEPLOY_OPCODE).then_some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
        })
    }
}

/// REPAIR15 uses the shared object-token constructor4C65E0. The current
/// player's House is captured by Display4AC0EE, independently of its target.
/// Source: original gamemd.exe instructions4AC0D3..4AC198.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepairRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
}

impl RepairRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(REPAIR_OPCODE, self.house_id, self.frame, self.entity_id);
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == REPAIR_OPCODE).then_some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
        })
    }
}

/// EventClass constructor4C6780 writes two five-byte TargetClass tokens
/// at+7/+C. Building4439C5 supplies the actor's House, independently of
/// the network sender's later header rewrite. Source: original gamemd.exe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
    pub target: MegaMissionTarget,
}

impl ArchiveRecord {
    pub fn write_into(self, record: &mut CommandRecord) -> Result<(), MegaMissionCellTokenError> {
        //4C67AC..4C67D4 shares the header/source writes with4C65E0;
        // only the second token is additional. Flags and tail stay untouched.
        record.write_object_target(ARCHIVE_OPCODE, self.house_id, self.frame, self.entity_id);
        if self.house_id >= 0 {
            let (value, kind) = self.target.order_token()?;
            record.payload_mut()[5..9].copy_from_slice(&value.to_le_bytes());
            record.payload_mut()[9] = kind;
        }
        Ok(())
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != ARCHIVE_OPCODE {
            return None;
        }
        let value = i32::from_le_bytes(record.payload()[5..9].try_into().ok()?);
        // Target6E6E20's unrecognized/NULL kind returns NULL (6E6F0F),
        // which ARCHIVE stores. Object existence is resolved only at dispatch.
        let target = match record.payload()[9] {
            CELL_TARGET_KIND | EXTENDED_CELL_TARGET_KIND_V1 | ABSTRACT_OBJECT_TARGET_KIND => {
                MegaMissionTarget::from_order_token(value, record.payload()[9])?
            }
            _ => MegaMissionTarget::Null,
        };
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
            target,
        })
    }
}

/// The four events sharing EventClass constructor4C6970 and three DWORDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProductionEvent {
    Produce,
    Suspend,
    Abandon,
    AbandonAll,
}

impl ProductionEvent {
    pub const fn opcode(self) -> u8 {
        match self {
            Self::Produce => PRODUCE_OPCODE,
            Self::Suspend => SUSPEND_OPCODE,
            Self::Abandon => ABANDON_OPCODE,
            Self::AbandonAll => ABANDON_ALL_OPCODE,
        }
    }

    fn from_opcode(opcode: u8) -> Option<Self> {
        match opcode {
            PRODUCE_OPCODE => Some(Self::Produce),
            SUSPEND_OPCODE => Some(Self::Suspend),
            ABANDON_OPCODE => Some(Self::Abandon),
            ABANDON_ALL_OPCODE => Some(Self::AbandonAll),
            _ => None,
        }
    }
}

/// Byte-preserving view of EventClass4C6970: RTTI+7, type-array index+B,
/// Naval DWORD+F. Execute4C711B..4C718A alone normalizes Naval to a bool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductionRecord {
    pub house_id: i8,
    pub frame: i32,
    pub event: ProductionEvent,
    pub rtti: i32,
    pub type_index: i32,
    pub naval: u32,
}

impl ProductionRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.set_issue_header(self.event.opcode(), i32::from(self.house_id), self.frame);
        if self.house_id >= 0 {
            write_production_fields(record, self.rtti, self.type_index, self.naval);
        }
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        let event = ProductionEvent::from_opcode(record.opcode())?;
        let (rtti, type_index, naval) = read_production_fields(record);
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            event,
            rtti,
            type_index,
            naval,
        })
    }
}

/// Active PLACE constructor4C6AE0 appends signed Cell words+13/+15 to
/// the same production selector. Manual building placement4ABB55 supplies
/// object RTTI6; automatic mobile placement6A8EE8 supplies RTTI1/2/15 and -1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceRecord {
    pub house_id: i8,
    pub frame: i32,
    pub rtti: i32,
    pub type_index: i32,
    pub naval: u32,
    pub x: i16,
    pub y: i16,
}

impl PlaceRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.set_issue_header(PLACE_OPCODE, i32::from(self.house_id), self.frame);
        if self.house_id >= 0 {
            write_production_fields(record, self.rtti, self.type_index, self.naval);
            record.payload_mut()[12..14].copy_from_slice(&self.x.to_le_bytes());
            record.payload_mut()[14..16].copy_from_slice(&self.y.to_le_bytes());
        }
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != PLACE_OPCODE {
            return None;
        }
        let (rtti, type_index, naval) = read_production_fields(record);
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            rtti,
            type_index,
            naval,
            x: i16::from_le_bytes(record.payload()[12..14].try_into().ok()?),
            y: i16::from_le_bytes(record.payload()[14..16].try_into().ok()?),
        })
    }
}

fn write_production_fields(record: &mut CommandRecord, rtti: i32, index: i32, naval: u32) {
    let payload = record.payload_mut();
    payload[..4].copy_from_slice(&rtti.to_le_bytes());
    payload[4..8].copy_from_slice(&index.to_le_bytes());
    payload[8..12].copy_from_slice(&naval.to_le_bytes());
}

fn read_production_fields(record: &CommandRecord) -> (i32, i32, u32) {
    (
        i32::from_le_bytes(record.payload_field::<0, 4>()),
        i32::from_le_bytes(record.payload_field::<4, 4>()),
        u32::from_le_bytes(record.payload_field::<8, 4>()),
    )
}

/// The represented ordinary orders of native MegaMission opcode `0x04`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MegaMissionOrder {
    Attack {
        target: MegaMissionTarget,
    },
    AttackMove {
        target: MegaMissionTarget,
        destination: MegaMissionTarget,
    },
    Move {
        target_x: i16,
        target_y: i16,
    },
    MoveToDeck {
        target_x: i16,
        target_y: i16,
        level: i16,
    },
    /// Move with an object as its destination token, which the object
    /// receiver `0x004D74E0` sends (`0x004D7C76`).
    MoveToObject {
        id: i32,
    },
    AreaGuard {
        post: MegaMissionTarget,
    },
    /// FootClicked4D76F6..4D77A8 and4D7E8E send Enter/Capture/Eaten,
    /// Sabotage and Harvest with a NULL target and a destination token.
    /// Player_Send_Command6FFC23..6FFCA9 preserves them in Planning Mode.
    /// Building443509 also sends Unload with self as Target; mobile
    /// self-click4D75E1 sends Unload with both tokens NULL.
    Mission {
        mission: crate::sim::mission::MissionType,
        target: MegaMissionTarget,
        destination: MegaMissionTarget,
    },
}

/// A TargetClass token used by an ordinary Move or Area Guard order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MegaMissionTarget {
    Null,
    Cell { x: i16, y: i16 },
    Object { id: i32 },
}

fn extended_order_cell(x: i16, y: i16) -> bool {
    // Only the last columns can overflow the decimal row. Row zero
    // lies outside every allocated map diamond.
    let side = crate::sim::MAX_CELL_SIDE as i16;
    (CELL_TOKEN_ROW_STRIDE as i16..side).contains(&x) && (1..side).contains(&y)
}

impl MegaMissionTarget {
    /// The retail token, also used by compatibility interfaces.
    pub fn token(self) -> Result<(i32, u8), MegaMissionCellTokenError> {
        match self {
            Self::Null => Ok((0, NULL_TARGET_KIND)),
            Self::Cell { x, y } => Ok((encode_megamission_cell_token(x, y)?, CELL_TARGET_KIND)),
            Self::Object { id } => Ok((id, ABSTRACT_OBJECT_TARGET_KIND)),
        }
    }

    /// Orders and waypoints use the retail bytes wherever possible. On
    /// larger maps the remaining columns use X in the low word and Y in
    /// the high word, keeping the same five-byte record field.
    pub fn order_token(self) -> Result<(i32, u8), MegaMissionCellTokenError> {
        match self.token() {
            Err(MegaMissionCellTokenError { x, y }) if extended_order_cell(x, y) => {
                let value = (i32::from(y) << 16) | i32::from(x);
                Ok((value, EXTENDED_CELL_TARGET_KIND_V1))
            }
            result => result,
        }
    }

    pub fn from_order_token(value: i32, kind: u8) -> Option<Self> {
        if kind == EXTENDED_CELL_TARGET_KIND_V1 {
            let (x, y) = (value as i16, (value >> 16) as i16);
            return extended_order_cell(x, y).then_some(Self::Cell { x, y });
        }
        Self::from_token(value, kind)
    }

    pub fn from_token(value: i32, kind: u8) -> Option<Self> {
        match kind {
            NULL_TARGET_KIND if value == 0 => Some(Self::Null),
            CELL_TARGET_KIND => {
                let (x, y) = decode_megamission_cell_token(value);
                Some(Self::Cell { x, y })
            }
            ABSTRACT_OBJECT_TARGET_KIND => Some(Self::Object { id: value }),
            _ => None,
        }
    }
}

/// Typed view of the ordinary Move and Area Guard MegaMission records.
///
/// `EventClass__BuildMegaMissionEnvelope` at `gamemd.exe` `0x004C6860`
/// writes a byte mission, leaving Event+0D padding untouched. It also leaves
/// the processed flag and payload tail untouched. The original constructor
/// comparisons in `tools/input_oracle/area_guard.json` cover both orders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MegaMissionRecord {
    pub house_id: i8,
    pub frame: i32,
    pub source_id: i32,
    pub order: MegaMissionOrder,
    pub auxiliary: MegaMissionTarget,
}

impl MegaMissionRecord {
    /// Write the active-YR ordinary order fields into an existing record.
    ///
    /// The native null-issuer arm writes only opcode zero, house `-1`, and the
    /// frame. It returns before validating or touching any MegaMission payload.
    pub fn write_into(self, record: &mut CommandRecord) -> Result<(), MegaMissionCellTokenError> {
        record.set_issue_header(MEGAMISSION_OPCODE, i32::from(self.house_id), self.frame);
        if self.house_id < 0 {
            return Ok(());
        }

        // Player_Send_Command6FFBE0 ->646E90 places a Guard post in the
        // first token. Move places its cell in the second token instead.
        let (action, target, destination) = match self.order {
            MegaMissionOrder::Attack { target } => (1, target, MegaMissionTarget::Null),
            MegaMissionOrder::AttackMove {
                target,
                destination,
            } => (29, target, destination),
            MegaMissionOrder::Move { target_x, target_y }
            | MegaMissionOrder::MoveToDeck {
                target_x, target_y, ..
            } => (
                MOVE_ACTION,
                MegaMissionTarget::Null,
                MegaMissionTarget::Cell {
                    x: target_x,
                    y: target_y,
                },
            ),
            MegaMissionOrder::MoveToObject { id } => (
                MOVE_ACTION,
                MegaMissionTarget::Null,
                MegaMissionTarget::Object { id },
            ),
            MegaMissionOrder::AreaGuard { post } => {
                (AREA_GUARD_ACTION, post, MegaMissionTarget::Null)
            }
            MegaMissionOrder::Mission {
                mission,
                target,
                destination,
            } => (mission as u8, target, destination),
        };
        let (target_value, target_kind) = match self.order {
            MegaMissionOrder::MoveToDeck { level, .. } => (i32::from(level), DECK_LEVEL_KIND_V1),
            _ => target.order_token()?,
        };
        let (destination_value, destination_kind) = destination.order_token()?;
        let (auxiliary_value, auxiliary_kind) = match self.auxiliary {
            MegaMissionTarget::Null => (self.source_id, NULL_TARGET_KIND),
            auxiliary => auxiliary.order_token()?,
        };
        let payload = &mut record.payload_mut()[..MEGAMISSION_OWNED_PAYLOAD_LEN];
        payload[MEGAMISSION_SOURCE_VALUE_OFFSET..MEGAMISSION_SOURCE_KIND_OFFSET]
            .copy_from_slice(&self.source_id.to_le_bytes());
        payload[MEGAMISSION_SOURCE_KIND_OFFSET] = ABSTRACT_OBJECT_TARGET_KIND;
        payload[MEGAMISSION_ACTION_OFFSET] = action;
        payload[MEGAMISSION_SECONDARY_VALUE_OFFSET..MEGAMISSION_SECONDARY_KIND_OFFSET]
            .copy_from_slice(&target_value.to_le_bytes());
        payload[MEGAMISSION_SECONDARY_KIND_OFFSET] = target_kind;
        payload[MEGAMISSION_DESTINATION_VALUE_OFFSET..MEGAMISSION_DESTINATION_KIND_OFFSET]
            .copy_from_slice(&destination_value.to_le_bytes());
        payload[MEGAMISSION_DESTINATION_KIND_OFFSET] = destination_kind;
        payload[MEGAMISSION_AUXILIARY_VALUE_OFFSET..MEGAMISSION_AUXILIARY_KIND_OFFSET]
            .copy_from_slice(&auxiliary_value.to_le_bytes());
        payload[MEGAMISSION_AUXILIARY_KIND_OFFSET] = auxiliary_kind;
        payload[MEGAMISSION_PLANNING_OFFSET] = 0;
        Ok(())
    }

    /// Decode represented ordinary movement, combat and special mission
    /// forms. Planning flags are dispatched by the PlanMgr owner.
    pub fn decode(record: &CommandRecord) -> Option<Self> {
        Self::decode_planned(record)
            .filter(|(_, flag)| *flag == 0)
            .map(|(order, _)| order)
    }

    /// A MEGAMISSION record's planning flag.
    pub fn planning_flag(record: &CommandRecord) -> Option<u8> {
        (record.opcode() == MEGAMISSION_OPCODE)
            .then(|| record.payload()[MEGAMISSION_PLANNING_OFFSET])
    }

    /// [`Self::decode`] that also reads a PlanMgr order, beside the record's
    /// planning flag.
    pub fn decode_planned(record: &CommandRecord) -> Option<(Self, u8)> {
        if record.opcode() != MEGAMISSION_OPCODE || record.house_id() < 0 {
            return None;
        }
        let payload = record.payload();
        let source_id = i32::from_le_bytes(
            payload[MEGAMISSION_SOURCE_VALUE_OFFSET..MEGAMISSION_SOURCE_KIND_OFFSET]
                .try_into()
                .ok()?,
        );
        let action = payload[MEGAMISSION_ACTION_OFFSET];
        let secondary = i32::from_le_bytes(
            payload[MEGAMISSION_SECONDARY_VALUE_OFFSET..MEGAMISSION_SECONDARY_KIND_OFFSET]
                .try_into()
                .ok()?,
        );
        let destination = i32::from_le_bytes(
            payload[MEGAMISSION_DESTINATION_VALUE_OFFSET..MEGAMISSION_DESTINATION_KIND_OFFSET]
                .try_into()
                .ok()?,
        );
        if payload[MEGAMISSION_SOURCE_KIND_OFFSET] != ABSTRACT_OBJECT_TARGET_KIND {
            return None;
        }
        let secondary_kind = payload[MEGAMISSION_SECONDARY_KIND_OFFSET];
        let deck = secondary_kind == DECK_LEVEL_KIND_V1;
        let target = if deck {
            if action != MOVE_ACTION || !(4..=127).contains(&secondary) {
                return None;
            }
            MegaMissionTarget::Null
        } else {
            MegaMissionTarget::from_order_token(secondary, secondary_kind)?
        };
        let destination = MegaMissionTarget::from_order_token(
            destination,
            payload[MEGAMISSION_DESTINATION_KIND_OFFSET],
        )?;
        // EventClass::Execute 0x004C74A2..0x004C74BA resolves this token
        // separately, after the class destination setter. A NULL kind ignores
        // its DWORD (Connect63684F retains the template source there).
        let auxiliary = if payload[MEGAMISSION_AUXILIARY_KIND_OFFSET] == NULL_TARGET_KIND {
            MegaMissionTarget::Null
        } else {
            MegaMissionTarget::from_order_token(
                i32::from_le_bytes(
                    payload[MEGAMISSION_AUXILIARY_VALUE_OFFSET..MEGAMISSION_AUXILIARY_KIND_OFFSET]
                        .try_into()
                        .ok()?,
                ),
                payload[MEGAMISSION_AUXILIARY_KIND_OFFSET],
            )?
        };
        let order = match (action, target, destination) {
            (1, target, MegaMissionTarget::Null) => MegaMissionOrder::Attack { target },
            (29, target, destination) => MegaMissionOrder::AttackMove {
                target,
                destination,
            },
            (MOVE_ACTION, _, MegaMissionTarget::Cell { x, y }) if deck => {
                MegaMissionOrder::MoveToDeck {
                    target_x: x,
                    target_y: y,
                    level: secondary as i16,
                }
            }
            _ if deck => return None,
            (MOVE_ACTION, MegaMissionTarget::Null, MegaMissionTarget::Cell { x, y }) => {
                MegaMissionOrder::Move {
                    target_x: x,
                    target_y: y,
                }
            }
            (MOVE_ACTION, MegaMissionTarget::Null, MegaMissionTarget::Object { id }) => {
                MegaMissionOrder::MoveToObject { id }
            }
            (AREA_GUARD_ACTION, post, MegaMissionTarget::Null) => {
                MegaMissionOrder::AreaGuard { post }
            }
            // Event4C71F6 also accepts Repair20, preserving it through
            // Foot4DF0E0 before the destination setter at Event4C74BA.
            (mission @ (7..=10 | 16 | 17 | 20 | 25), target, destination) => {
                MegaMissionOrder::Mission {
                    mission: crate::sim::mission::MissionType::from_id(mission)?,
                    target,
                    destination,
                }
            }
            _ => return None,
        };
        Some((
            Self {
                house_id: record.house_id(),
                frame: record.frame_stamp(),
                source_id,
                order,
                auxiliary,
            },
            payload[MEGAMISSION_PLANNING_OFFSET],
        ))
    }
}

fn encode_megamission_cell_token(x: i16, y: i16) -> Result<i32, MegaMissionCellTokenError> {
    let token = i32::from(x) + i32::from(y) * CELL_TOKEN_ROW_STRIDE;
    if decode_megamission_cell_token(token) == (x, y) {
        Ok(token)
    } else {
        Err(MegaMissionCellTokenError { x, y })
    }
}

fn decode_megamission_cell_token(token: i32) -> (i16, i16) {
    // TargetClass::As_Abstract6E6E20,6E6ED4..6E6F05: signed / and %1000,
    // then WORD stores, including a quotient outside i16. The typed writer's
    // exact-roundtrip check is separate from this native getter projection.
    // Source: original gamemd.exe instructions. Raw queue bytes stay intact.
    (
        (token % CELL_TOKEN_ROW_STRIDE) as i16,
        (token / CELL_TOKEN_ROW_STRIDE) as i16,
    )
}

impl AsRef<[u8]> for CommandRecord {
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl TryFrom<&[u8]> for CommandRecord {
    type Error = CommandRecordError;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        Self::decode_exact(bytes)
    }
}

/// Who sent a command the receiver
/// ([`crate::sim::world::Simulation::apply_command_with_overlays`]) executes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandSender {
    /// A player's command (or a module write acting as a player's click):
    /// the network source of its DoList entry, if it has one.
    Player(Option<i8>),
    /// A house's own order for a house no player controls: VERA AI's
    /// commander's, accepted as that house's own sender whatever the control
    /// grants.
    HouseOrder,
    /// A Wasm module's order for a house no player controls (RFC 0001 6g):
    /// a [`Self::HouseOrder`] that also stands for the house's player where
    /// a module claims the decision (RFC 0001 6i), as a Construction Yard's
    /// pack-up does under `Production`
    /// (`world_commands::admission::command_delegates_yard_redeploy`).
    ModuleOrder,
}

/// Why the command receiver refused a command: the VERA-only reason a Wasm
/// module's `OrderRefused` carries (`RefuseReason`, RFC 0001 appendix 8.3
/// enum 26; the discriminants are its values). gamemd's receiver
/// (`EventClass::Execute @ 0x004C6CB0`) refuses silently; the reason changes
/// nothing the receiver does. `CannotAfford` has no refusal here: no receiver
/// refuses for credits, a short wallet stalls a build instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandRefusal {
    Other = 0,
    /// The acting object is gone, dead or in limbo.
    Gone = 1,
    /// The acting object holds a module's `IgnoreOrders` modifier.
    IgnoresOrders = 2,
    /// The target object is gone, dead or in limbo.
    IllegalTarget = 3,
    /// No factory may build the type, or the house lacks its prerequisites
    /// or the superweapon.
    Prerequisite = 4,
    /// The factory queue is full, the type is at its build limit, or a
    /// building factory is busy.
    QueueFull = 6,
    /// The building cannot be placed there, or the product cannot leave its
    /// factory.
    CannotPlace = 7,
    /// No finished product waits, or the superweapon is not charged.
    NotReady = 8,
    /// A module's `CommandAllowed` or `ProductionQueued` refused it.
    Vetoed = 9,
}

impl CommandRefusal {
    /// `Ok` when the receiver applied the command, else this refusal.
    pub fn unless(self, applied: bool) -> Result<(), Self> {
        if applied { Ok(()) } else { Err(self) }
    }
}

/// One gameplay command payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// PlanMgr637E00/638120 keeps native command records while editing.
    /// The same record travels through transport, replay and snapshot storage.
    PlanningRecord { record: CommandRecord },
    /// Complete local selection snapshot, committed through ObjectSelect
    /// admission before live Logic. Kept as a command for replay/persistence.
    Select {
        entity_ids: Vec<u64>,
        additive: bool,
    },
    /// Move one entity to a target cell: the class setter (vt+0x480) takes
    /// the cell.
    Move {
        entity_id: u64,
        target_rx: u16,
        target_ry: u16,
    },
    /// Move one entity onto an object, the destination a Move click over an
    /// object keeps (`Simulation::object_move_click`): the class setter
    /// (vt+0x480) takes the object.
    MoveToObject { entity_id: u64, target_id: u64 },
    /// Stop movement/combat intent on one entity.
    Stop { entity_id: u64 },
    /// The Attack event onto an object: a plain or Ctrl click, and the
    /// friendly repair, defuse and Ivan actions. Native encodes them alike.
    Attack { attacker_id: u64, target_id: u64 },
    /// Attack-move: the MEGAMISSION event with mission 29 that ClickedMission
    /// (`0x006FFBE0`) promotes a Move or Attack click to. Its tokens are the
    /// click's: an attack click's object as `target` (`0x004D76B1..0x004D76C1`),
    /// an Attack on a Cell's Cell as `target` with no destination (Foot
    /// ClickedAction_Cell `0x004D80E9..0x004D80FF`), and a Move click's Cell or
    /// object as `destination` (`0x004D7C76`).
    /// `Assign_Target_Command` stores them as MegaTarget and MegaDestination.
    AttackMove {
        entity_id: u64,
        target: Option<crate::sim::combat::TargetKind>,
        destination: Option<crate::sim::combat::TargetKind>,
    },
    /// Area Guard with the first MegaMission token as its destination/post.
    /// A null post is retained until the Foot handler chooses its own cell.
    Guard {
        entity_id: u64,
        target: Option<crate::sim::combat::TargetKind>,
    },
    /// Unit DEPLOY event: convert an MCV or toggle a SimpleDeployer.
    /// The existing wire spelling is retained for saved commands/replays.
    DeployMcv { entity_id: u64 },
    /// Undeploy a structure back into its mobile unit (e.g. ConYard → MCV).
    /// Reads UndeploysInto from rules.ini to determine the spawned unit type.
    UndeployBuilding { entity_id: u64 },
    /// Accepted ARCHIVE cell events for the selected factories. Input checks
    /// ownership before issue; dispatch retains the actor through capture.
    SetRally {
        rx: u16,
        ry: u16,
        producer_ids: Vec<u64>,
    },
    // The production commands act on the envelope's house, as a native
    // production event acts on its header's house id (`EventClass::Execute
    // 0x004C6CB0` reads it at `0x004C6CC4`); none names another.
    /// PRODUCE (`EventClass::Execute` type 14 → `HouseClass::Begin_Production
    /// @ 0x004FA350`): start, queue or resume a build of this type.
    QueueProduction { type_id: InternedId },
    /// SUSPEND (type 15 → `HouseClass::Suspend_Production @ 0x004FA910`):
    /// put the category's running build on hold.
    SuspendProduction { category: ProductionCategory },
    /// Cycle the active producer facility of one category.
    CycleProducerFocus { category: ProductionCategory },
    /// Place one completed building that is waiting for placement.
    PlaceReadyBuilding {
        type_id: InternedId,
        rx: u16,
        ry: u16,
    },
    /// ABANDON (type 16) or, with `all`, ABANDON_ALL (type 46) →
    /// `HouseClass::Abandon_Production @ 0x004FAA10`: cancel a queued copy, or
    /// every copy, of this type and then the active build of it.
    CancelProductionByType { type_id: InternedId, all: bool },
    /// Sell a building, refunding a percentage of its cost and despawning it.
    SellBuilding { entity_id: u64 },
    /// Toggle repair mode on a building (spend credits to heal over time).
    ToggleRepair { entity_id: u64 },
    /// VERA-only opcode 0x31, retained so older recordings still decode.
    /// No player input sends it. Its handler resolves the bunker's occupant
    /// and issues the tank's Unload mission (`0x0073D66D`) through Event9's
    /// DEPLOY owner; `bunker_link::release_normal` then runs in that Unit's
    /// Logic update, never at command time (#3675).
    EjectBunker { bunker_id: u64 },
    /// Order a transport or garrison to unload: the Unload mission of its class.
    UnloadPassengers { transport_id: u64 },
    /// The Capture click (action 9) of an Engineer, spy or occupier on a building:
    /// the infantryman walks in, and on arrival `InfantryClass::PerCellProcess`
    /// captures, repairs, infiltrates or garrisons it (`sim::movement::per_cell`).
    CaptureBuilding {
        /// Historical field name: the Capture actor, including a GI/Conscript.
        engineer_id: u64,
        target_building_id: u64,
    },
    /// Order a C4 infantryman (Navy SEAL, Tanya, Psi-Corps Trooper) to
    /// sabotage an enemy building: Sabotage, with the building as its
    /// destination. On arrival `InfantryClass::Per_Cell_Process` plants the
    /// charge (`sim::c4_plant`), and `C4Delay` later the building takes its
    /// full health as `C4Warhead=` damage. Gating happens in `world_commands`:
    /// the attacker must be `C4=yes`, and the target a `CanC4=yes` building
    /// that is not invisible in game, Iron Curtained or fogged.
    PlantC4 {
        attacker_id: u64,
        target_building_id: u64,
    },
    /// Fire a superweapon at a target cell: the SPECIAL_PLACE event, which
    /// runs `HouseClass::Fire_SW` (`Simulation::fire_super_weapon`; its
    /// ClickFire admits the Super).
    LaunchSuperWeapon {
        sw_type_id: InternedId,
        target_rx: u16,
        target_ry: u16,
    },
    /// Toggle an infantry unit's deploy-fire state.
    ///
    /// Three transitions:
    /// - `None → Deploying` (start deploy animation)
    /// - `Deployed → Undeploying` (start undeploy animation)
    /// - mid-transition (Deploying / Undeploying) → no-op (matches gamemd)
    ///
    /// Silently no-op if the entity's type is not `DeployFire=yes`.
    ToggleInfantryDeploy { entity_id: u64 },
    /// The Attack event with a Cell target (Ctrl + left-click on the
    /// ground). The input orders it only for a receiver whose What_Action
    /// answers Attack there, so never for an unarmed unit; the event itself
    /// does not test the weapon.
    ForceAttackCell {
        attacker_id: u64,
        target_rx: u16,
        target_ry: u16,
    },
    /// Sell the wall overlay at one native signed `CellStruct` coordinate.
    /// The command envelope names the receiver, not necessarily the wall owner.
    SellWallAtCell { x: i16, y: i16 },
    /// Execute the local player's native EXIT event and end the active scenario.
    ExitMatch,
    /// Apply an offline in-game Options speed transition before the next logic
    /// frame. The dialog emits 0..=6 or VERA's 90-tick preset 8; live network opcode
    /// 0x0D keeps its separate EventClass-tail timing when networking is added.
    SetGameSpeed { speed: u8 },
    /// Strip6A8EB8's mobile PLACE event. House4FB0E0 resolves the category's
    /// current completed head at execution; native carries type_index=-1,
    /// with no product identity or nonce. Appended to preserve saved indices.
    PlaceProducedMobile { category: ProductionCategory },
    /// Event7: Scatter(NULL, forced=true, no_kidding=false). Appended so
    /// existing saved/replayed command variant indices remain unchanged.
    Scatter { entity_id: u64 },
    /// PRIMARY17: toggle the named live Building's retained primary flag
    /// (`EventClass4C718C` -> `Building448160`). A normal self-click emits it
    /// only for a nonprimary factory; a queued duplicate can toggle it off.
    /// Appended to preserve existing saved/replayed command variant indices.
    TogglePrimaryFactory { entity_id: u64 },
    /// Event2D: execute House50C8C0. Input rate admission is local, not replayed.
    Cheer,
    /// Decoded special MEGAMISSION. The shared Event4C72xx
    /// receiver owns admission and class setters; input capability checks
    /// have already run. Also used by committed Planning Mode records.
    /// Appended to preserve existing serialized command variant indices.
    MegaMission {
        entity_id: u64,
        mission: crate::sim::mission::MissionType,
        target: Option<crate::sim::combat::TargetKind>,
        destination: Option<crate::sim::combat::TargetKind>,
    },
    /// EVENT_DESTRUCT for the command House: the in-game abort's Leave and
    /// Observe results 3/4 (`0x0048CA34`, `0x0048CAB2`) queue it for the
    /// local House. Appended to preserve existing serialized variant indices.
    Destruct,
    /// EVENT_REMOVEPLAYER for the lost network source `source`, its House's
    /// registration index unless players share Houses
    /// (`EventClass::Execute 0x004C7B73`): Flag_To_Die when it is human.
    /// Appended to preserve existing serialized variant indices.
    RemovePlayer { source: i32 },
    /// The MoveFlash a Move click on a Cell spawns there
    /// (`FootClass::ClickedAction_Cell`, `0x004D7EB5..0x004D8065`). Native
    /// constructs it at the click, outside the event queue; VERA carries it
    /// as a command so the anim stays a product of the input stream.
    /// Appended to preserve existing serialized variant indices.
    MoveFlash { rx: u16, ry: u16 },
    /// EVENT_ALLY toward the House at registration index `house_index`
    /// (`EventClass::Execute 0x004C6DEE`): the command House breaks an
    /// alliance it holds, else offers one, announced. Appended to preserve
    /// existing serialized variant indices.
    Ally { house_index: i32 },
    /// VERA extension: the saved one-use source selection, not native
    /// SPECIAL_PLACE. Appended to preserve existing command discriminants.
    CompletePaidSuperWeapon {
        selection: crate::sim::superweapon::PaidSuperWeaponSelection,
        target_rx: u16,
        target_ry: u16,
    },
    CancelPaidSuperWeapon {
        selection: crate::sim::superweapon::PaidSuperWeaponSelection,
    },
    BeginPaidSuperWeapon {
        selection: crate::sim::superweapon::PaidSuperWeaponSelection,
        target_rx: u16,
        target_ry: u16,
    },
    /// The live GAMESPEED event (native opcode 0x0D, `EventClass::Execute`
    /// type 13 at `0x004C794B`): store the new GameSpeed setting
    /// (`0x00A8EB60`), and name a remote sender in `TXT_PLAYER_CHANGED_SPEED`
    /// (`SimSoundEvent::GameSpeedChanged`). Unlike offline `SetGameSpeed` it
    /// applies at the EventClass tail. A relay match reads it from the
    /// relay's Speed entries, not from batches. Residual: native stores the
    /// dword unclamped, while `apply_in_game_speed` refuses values above the
    /// Options range (only a crafted record carries one). Appended to
    /// preserve existing serialized variant indices.
    LiveGameSpeed { speed: u8 },
    /// Toggle one Building's On/Off Line latch (native opcodes 0x01/0x02,
    /// `EventClass::Execute` branches `0x004C6CF0`/`0x004C6D4D` -> GoOnline
    /// `0x00452260` / GoOffline `0x00452360`). The direction rides `on`.
    /// Native admits only a live (`+0x90`), non-limbo (`+0x81`) object whose
    /// TYPE's `+0x16C0` byte is clear: the branch reads `[target+0x520]+0x16C0`
    /// (`+0x520` is `BuildingClass::pType`, so the byte is the
    /// `BuildingTypeClass+0x16C0` `FirestormWall=` flag, `ObjectType.firestorm_wall`).
    /// Appended to preserve existing serialized variant indices.
    SetBuildingOnLine { entity_id: u64, on: bool },
    /// ARCHIVE (native opcode 0x1E) naming an object: a non-factory
    /// building's Move click over an object (`BuildingClass::ClickedAction
    /// @ 0x00443410`, `0x0044363C..0x00443688`) archives that object.
    /// `EventClass::Execute` (`0x004C6DAA..0x004C6DDE`) runs
    /// `Set_ArchiveTarget @ 0x0070C610` on a live (`+0x90`) Techno; a
    /// target gone by then resolves to null and clears the archive.
    /// Appended to preserve existing serialized variant indices.
    ArchiveObject { entity_id: u64, target_id: u64 },
    /// OPTIONS0C: only the current sender opens GameState1 at due dispatch;
    /// remote and replay copies are consumed without opening a menu.
    OpenOptions,
    /// LATENCYFUDGE24 writes its signed payload unchanged. The network session
    /// remains the owner; dispatch publishes the write at the frame boundary.
    SetLatencyFudge { value: i32 },
    /// Transport-only carrier for a native event. Queue admission
    /// unwraps it into its native storage before gameplay dispatch. The
    /// enclosing CommandEnvelope's owner and execute_tick are diagnostic
    /// metadata only; the record header owns House, frame and processed state.
    SynchronizedRecord { record: CommandRecord },
    /// Local TeamAssign731060; TeamClear7310D0 is the same eligible clear
    /// with no selected IDs. Appended to preserve existing variant indices.
    /// Native hotkey535CC0/Tab6D07FE write directly, without an EventClass
    /// record or RNG; retain through local frame ingress for saves/replay.
    /// No peer sees the write, so a network game stores it in the local
    /// player's slot (`GameEntity::control_group`), not the +214 that
    /// Recruit6EAA90 and WakeupGroup6E03B0 (trigger action 84) read: there a
    /// player's regrouping no longer changes what that player's own teams
    /// recruit or which group an action 84 wakes.
    AssignControlGroup { group: i32, entity_ids: Vec<u64> },
    /// VERA extension: a Wasm client module's message for the simulation
    /// module of the same `source` (0 mod, 1 map), from the command's house
    /// (RFC 0001 section 10, `client_send_message`). It travels as
    /// [`ModuleMessageRecord`]; the receiver checks the sender, the size and
    /// the rate (`sim::ext_modules::messages`) and queues it for that
    /// module's next `on_message`. Appended to preserve existing serialized
    /// variant indices.
    ModuleMessage { source: u8, data: Vec<u8> },
    /// VERA experimental `PerFactoryQueues=yes`: order `type_id` for the
    /// factories in `scope_buildings` (the selected ones; empty = any, ALL).
    /// `repeat` marks a Ctrl+click build repeat top-up, refused without a
    /// sound. This and the two below are appended to preserve existing
    /// serialized variant indices.
    QueueProductionAtFactory {
        type_id: InternedId,
        #[serde(default)]
        scope_buildings: Vec<u64>,
        #[serde(default)]
        repeat: bool,
    },
    /// Experimental `PerFactoryQueues=yes`: cancel a waiting order or build of
    /// `type_id` (every one with `all`) that `scope_buildings` shows.
    CancelProductionAtFactory {
        type_id: InternedId,
        #[serde(default)]
        scope_buildings: Vec<u64>,
        all: bool,
    },
    /// Experimental `PerFactoryQueues=yes`: hold the running builds of
    /// `category` (of `type_id` when given) at the factories in
    /// `scope_buildings`, or at all of the house's when it is empty.
    SuspendProductionAtFactory {
        category: ProductionCategory,
        #[serde(default)]
        scope_buildings: Vec<u64>,
        type_id: Option<InternedId>,
    },
    /// A class-sensitive sidebar order for a specific group of factories.
    /// Appended so earlier replays and saved pending commands retain their tags.
    CameoAtFactory {
        type_id: InternedId,
        category: ProductionCategory,
        event: ProductionEvent,
        scope_buildings: Vec<u64>,
        repeat: bool,
    },
    /// Preserve the original contacts for local selections that can run
    /// callbacks. Keep the older snapshot variant and its saved index.
    SelectGesture {
        mutation: SelectionMutation,
        planning: bool,
    },
    /// One ordered loadout event from the header's issuing House: its picks,
    /// and the ones they were changed from.
    DropshipLoadout { picks: Vec<u8>, base: Vec<u8> },
    /// The issuing House's picks while it still chooses (0x39), shown to
    /// observers, watchers and replays, and accepted when the time runs out.
    DropshipDraft { picks: Vec<u8>, base: Vec<u8> },
    /// VERA extension: the House at registration index `house_index` is
    /// played by `controller` from now on (0x3A, `sim::stand_in`): the
    /// computer in its player's place, or that player again.
    HandOver {
        house_index: i32,
        controller: HouseController,
    },
    /// VERA extension: the issuing player is `here`, or leaves for now
    /// (0x3B, `sim::stand_in`), and their game has `reached` this frame of
    /// the match. It says so by itself every few seconds, for the computer
    /// plays on for a player the others stop hearing.
    Presence { here: bool, reached: u32 },
    /// A tactical click on an authored bridge. (cell, level) uniquely
    /// identifies a deck, even when its section subsequently disappears.
    MoveToDeck {
        entity_id: u64,
        target_rx: u16,
        target_ry: u16,
        level: i16,
    },
}

/// A local selection clears first, removes individual members, then
/// attempts each contact in encounter order. The client owns group order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionMutation {
    pub clear: bool,
    pub deselect: Vec<u64>,
    pub select: Vec<u64>,
    pub kind: SelectionKind,
}

/// Contact rules that need the membership or ownership at commit time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectionKind {
    #[default]
    Direct,
    Band,
    Team,
    /// Later type groups start at these offsets in the encounter list.
    TypeBand {
        starts: Vec<u32>,
    },
    Toggle,
    /// Centering keeps the selection only when its live leader is a
    /// mobile member of this team. Preserve the client's priority order.
    CenterTeam {
        group: i32,
        order: Vec<u64>,
    },
}

impl Command {
    pub fn uses_frame_ingress(&self) -> bool {
        matches!(
            self,
            Self::Select { .. }
                | Self::SelectGesture { .. }
                | Self::SetGameSpeed { .. }
                | Self::AssignControlGroup { .. }
        )
    }

    /// Every interned type id the payload names. VERA's JSON replay boundary
    /// (`ReplayPlayback::advance`) checks them against the interner before
    /// playback, since `StringInterner::resolve` panics on an unknown id.
    /// No `_` arm: a new variant that carries an id must be listed here.
    pub fn interned_ids(&self) -> impl Iterator<Item = InternedId> {
        let ids = match self {
            Self::QueueProduction { type_id }
            | Self::CameoAtFactory { type_id, .. }
            | Self::QueueProductionAtFactory { type_id, .. }
            | Self::PlaceReadyBuilding { type_id, .. }
            | Self::CancelProductionByType { type_id, .. }
            | Self::CancelProductionAtFactory { type_id, .. } => [Some(*type_id), None],
            Self::LaunchSuperWeapon { sw_type_id, .. } => [Some(*sw_type_id), None],
            Self::CompletePaidSuperWeapon { selection, .. }
            | Self::CancelPaidSuperWeapon { selection }
            | Self::BeginPaidSuperWeapon { selection, .. } => {
                [Some(selection.source), Some(selection.destination)]
            }
            Self::PlanningRecord { .. }
            | Self::Select { .. }
            | Self::SelectGesture { .. }
            | Self::Move { .. }
            | Self::MoveToDeck { .. }
            | Self::MoveToObject { .. }
            | Self::Stop { .. }
            | Self::Attack { .. }
            | Self::AttackMove { .. }
            | Self::Guard { .. }
            | Self::DeployMcv { .. }
            | Self::UndeployBuilding { .. }
            | Self::SetRally { .. }
            | Self::SuspendProduction { .. }
            | Self::SuspendProductionAtFactory { .. }
            | Self::CycleProducerFocus { .. }
            | Self::SellBuilding { .. }
            | Self::ToggleRepair { .. }
            | Self::EjectBunker { .. }
            | Self::UnloadPassengers { .. }
            | Self::CaptureBuilding { .. }
            | Self::PlantC4 { .. }
            | Self::ToggleInfantryDeploy { .. }
            | Self::ForceAttackCell { .. }
            | Self::SellWallAtCell { .. }
            | Self::ExitMatch
            | Self::SetGameSpeed { .. }
            | Self::PlaceProducedMobile { .. }
            | Self::Scatter { .. }
            | Self::TogglePrimaryFactory { .. }
            | Self::Cheer
            | Self::MegaMission { .. }
            | Self::Destruct
            | Self::RemovePlayer { .. }
            | Self::MoveFlash { .. }
            | Self::Ally { .. }
            | Self::LiveGameSpeed { .. }
            | Self::SetBuildingOnLine { .. }
            | Self::ArchiveObject { .. }
            | Self::OpenOptions
            | Self::SetLatencyFudge { .. }
            | Self::SynchronizedRecord { .. }
            | Self::AssignControlGroup { .. }
            | Self::ModuleMessage { .. }
            | Self::DropshipLoadout { .. }
            | Self::DropshipDraft { .. }
            | Self::HandOver { .. }
            | Self::Presence { .. } => [None, None],
        };
        ids.into_iter().flatten()
    }

    /// Classify local issue, not already-admitted replay/network input. The
    /// semantic paid source/destination commands consume a slot. The normal
    /// UI serializes all three paid actions, including cancellation, before
    /// this boundary; each serialized carrier consumes an event slot.
    pub fn consumes_native_outlist_slot(&self) -> bool {
        match self {
            Self::Select { .. }
            | Self::SelectGesture { .. }
            | Self::AssignControlGroup { .. }
            | Self::SetGameSpeed { .. }
            | Self::MoveFlash { .. }
            | Self::CancelPaidSuperWeapon { .. } => false,
            Self::PlanningRecord { .. }
            | Self::Move { .. }
            | Self::MoveToDeck { .. }
            | Self::MoveToObject { .. }
            | Self::Stop { .. }
            | Self::Attack { .. }
            | Self::AttackMove { .. }
            | Self::Guard { .. }
            | Self::DeployMcv { .. }
            | Self::UndeployBuilding { .. }
            | Self::SetRally { .. }
            | Self::QueueProduction { .. }
            | Self::CameoAtFactory { .. }
            | Self::QueueProductionAtFactory { .. }
            | Self::SuspendProduction { .. }
            | Self::SuspendProductionAtFactory { .. }
            | Self::PlaceReadyBuilding { .. }
            | Self::CancelProductionByType { .. }
            | Self::CancelProductionAtFactory { .. }
            | Self::SellBuilding { .. }
            | Self::ToggleRepair { .. }
            | Self::EjectBunker { .. }
            | Self::UnloadPassengers { .. }
            | Self::CaptureBuilding { .. }
            | Self::PlantC4 { .. }
            | Self::LaunchSuperWeapon { .. }
            | Self::ToggleInfantryDeploy { .. }
            | Self::ForceAttackCell { .. }
            | Self::SellWallAtCell { .. }
            | Self::ExitMatch
            | Self::PlaceProducedMobile { .. }
            | Self::Scatter { .. }
            | Self::TogglePrimaryFactory { .. }
            | Self::CycleProducerFocus { .. }
            | Self::Cheer
            | Self::MegaMission { .. }
            | Self::Destruct
            | Self::RemovePlayer { .. }
            | Self::Ally { .. }
            | Self::CompletePaidSuperWeapon { .. }
            | Self::BeginPaidSuperWeapon { .. }
            | Self::LiveGameSpeed { .. }
            | Self::SetBuildingOnLine { .. }
            | Self::ArchiveObject { .. }
            | Self::OpenOptions
            | Self::SetLatencyFudge { .. }
            | Self::SynchronizedRecord { .. }
            | Self::ModuleMessage { .. }
            | Self::DropshipLoadout { .. }
            | Self::DropshipDraft { .. }
            | Self::HandOver { .. }
            | Self::Presence { .. } => true,
        }
    }

    /// The MEGAMISSION `FootClass::ClickedAction` sends with no Target and
    /// `destination` as its Destination: Enter or Eaten on a clicked object
    /// (`0x004D74E0`; a depot, refinery, bunker, transport or Grinder) and
    /// Harvest on a clicked ore cell (`0x004D7D50` case 6).
    pub fn clicked_mission(
        entity_id: u64,
        mission: crate::sim::mission::MissionType,
        destination: crate::sim::combat::TargetKind,
    ) -> Self {
        Self::MegaMission {
            entity_id,
            mission,
            target: None,
            destination: Some(destination),
        }
    }

    /// Actor of an ordinary MegaMission DTO. Scheduling and PlanningMode
    /// cancellation share this classification; internal mission changes do not
    /// pass through it. Event4C72xx clears planning tokens before retasking.
    pub fn megamission_actor(&self) -> Option<u64> {
        match self {
            Self::Move { entity_id, .. }
            | Self::MoveToDeck { entity_id, .. }
            | Self::MoveToObject { entity_id, .. }
            | Self::AttackMove { entity_id, .. }
            | Self::Guard { entity_id, .. }
            | Self::MegaMission { entity_id, .. }
            | Self::ToggleInfantryDeploy { entity_id } => Some(*entity_id),
            Self::Attack { attacker_id, .. }
            | Self::ForceAttackCell { attacker_id, .. }
            | Self::PlantC4 { attacker_id, .. } => Some(*attacker_id),
            Self::EjectBunker { bunker_id } => Some(*bunker_id),
            Self::UnloadPassengers { transport_id } => Some(*transport_id),
            Self::CaptureBuilding { engineer_id, .. } => Some(*engineer_id),
            _ => None,
        }
    }

    /// The one object the command orders, if it orders one: a rally point
    /// names a list, a record is decoded first.
    pub fn ordered_object(&self) -> Option<u64> {
        match self {
            Self::Stop { entity_id }
            | Self::Scatter { entity_id }
            | Self::DeployMcv { entity_id }
            | Self::UndeployBuilding { entity_id }
            | Self::ToggleRepair { entity_id }
            | Self::SellBuilding { entity_id }
            | Self::SetBuildingOnLine { entity_id, .. }
            | Self::ArchiveObject { entity_id, .. } => Some(*entity_id),
            _ => self.megamission_actor(),
        }
    }
}

/// Command with deterministic execution metadata. For SynchronizedRecord,
/// owner and execute_tick are inert transport metadata; native queue admission
/// must unwrap the record before interpreting its authoritative header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandEnvelope {
    pub owner: InternedId,
    pub execute_tick: u64,
    pub payload: Command,
}

impl crate::sim::command_queue::LocalCommandEvent for CommandEnvelope {
    fn consumes_native_outlist_slot(&self) -> bool {
        self.payload.consumes_native_outlist_slot()
    }
}

impl CommandEnvelope {
    pub fn new(owner: InternedId, execute_tick: u64, payload: Command) -> Self {
        Self {
            owner,
            execute_tick,
            payload,
        }
    }

    /// Carry native bytes through a diagnostic/replay interface. The outer
    /// owner is an inert placeholder, not an interned House. Admission must
    /// unwrap SynchronizedRecord before all owner or execution-tick checks;
    /// only the record header controls native execution.
    pub fn synchronized(record: CommandRecord, diagnostic_issue_tick: u64) -> Self {
        Self {
            owner: InternedId::from_index(0),
            execute_tick: diagnostic_issue_tick,
            payload: Command::SynchronizedRecord { record },
        }
    }
}

#[cfg(all(test, tests_sim_command))]
#[path = "command_battle_opening_tests.rs"]
mod battle_opening_tests;

#[cfg(all(test, tests_sim_command))]
mod tests {
    use super::{
        ArchiveRecord, COMMAND_RECORD_LEN, COMMAND_RECORD_PAYLOAD_LEN, CommandRecord,
        CommandRecordError, MegaMissionCellTokenError, MegaMissionOrder, MegaMissionRecord,
        MegaMissionTarget, SELL_WALL_AT_CELL_OPCODE, SellWallAtCellRecord,
    };

    fn native_record(value: &serde_json::Value) -> CommandRecord {
        let hex = value.as_str().unwrap();
        assert!(hex.is_ascii());
        assert_eq!(hex.len(), COMMAND_RECORD_LEN * 2);
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        CommandRecord::decode_exact(&bytes).unwrap()
    }

    #[test]
    fn archive_constructor_matches_the_existing_native_rally_record() {
        let native = crate::test_fixture::json("tools/procedural_drawing_oracle/rally_input.json");
        let row = native["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "ordinary_clear")
            .unwrap();
        let event = &row["constructed_events"][0];
        let cell = &row["nearby"][0]["result"];
        let typed = ArchiveRecord {
            house_id: event["house"].as_i64().unwrap() as i8,
            frame: row["binary_frame"].as_i64().unwrap() as i32,
            entity_id: event["source_id"].as_i64().unwrap() as i32,
            target: MegaMissionTarget::Cell {
                x: cell[0].as_i64().unwrap() as i16,
                y: cell[1].as_i64().unwrap() as i16,
            },
        };
        let mut record =
            CommandRecord::encode(0, 0, 0, &[0xa5; COMMAND_RECORD_PAYLOAD_LEN]).unwrap();
        typed.write_into(&mut record).unwrap();
        let hex = row["queue"]["event_header_and_targets_hex"]
            .as_str()
            .unwrap();
        let expected: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        assert_eq!(&record.as_bytes()[..expected.len()], expected);
        assert!(record.payload()[10..].iter().all(|byte| *byte == 0xa5));
        assert_eq!(ArchiveRecord::decode(&record), Some(typed));
        let before = record.clone();
        ArchiveRecord {
            house_id: -1,
            ..typed
        }
        .write_into(&mut record)
        .unwrap();
        assert_eq!(record.opcode(), 0);
        assert_eq!(record.house_id(), -1);
        assert_eq!(record.payload(), before.payload());
    }

    #[test]
    fn synchronized_carrier_roundtrip_preserves_opaque_native_bytes() {
        use super::{Command, CommandEnvelope};
        let record = CommandRecord::decode_exact(&[0xa5; COMMAND_RECORD_LEN]).unwrap();
        let carrier = CommandEnvelope::synchronized(record.clone(), u64::MAX);
        assert!(carrier.payload.consumes_native_outlist_slot());
        assert!(!carrier.payload.uses_frame_ingress());
        let bytes = crate::util::save_codec::serialize(&carrier).unwrap();
        let restored: CommandEnvelope = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(restored, carrier);
        assert_eq!(
            restored.owner,
            crate::sim::intern::InternedId::from_index(0)
        );
        assert_eq!(restored.execute_tick, u64::MAX);
        assert!(
            matches!(restored.payload, Command::SynchronizedRecord { record: restored_record } if restored_record == record)
        );
    }

    #[test]
    fn destination_missions_preserve_native_constructor_and_planning_fields() {
        let controls =
            crate::test_fixture::json("tools/spatial_oracle/planning_mission_events.json");
        for row in controls.as_array().unwrap() {
            let original = native_record(&row["constructed"]);
            let planned = native_record(&row["planned"]);
            assert_eq!(original.payload()[22], 0);
            assert_eq!(planned.payload()[22], 1);
            assert!(MegaMissionRecord::decode(&planned).is_none());
            let decoded = MegaMissionRecord::decode(&original).expect("native client mission");
            assert_eq!(
                (decoded.house_id, decoded.source_id, decoded.frame),
                (3, 101, 55)
            );
            let mission = row["mission"].as_u64().unwrap() as u8;
            if matches!(mission, 7..=10 | 16 | 17 | 25) {
                let destination = match row["destination"][1].as_u64().unwrap() {
                    0 => MegaMissionTarget::Null,
                    11 => MegaMissionTarget::Cell { x: 5, y: 6 },
                    0x34 => MegaMissionTarget::Object { id: 202 },
                    _ => unreachable!(),
                };
                assert_eq!(
                    decoded.order,
                    MegaMissionOrder::Mission {
                        mission: crate::sim::mission::MissionType::from_id(mission).unwrap(),
                        target: if row["target"][1].as_u64().unwrap() == 0 {
                            MegaMissionTarget::Null
                        } else {
                            MegaMissionTarget::Object {
                                id: row["target"][0].as_i64().unwrap() as i32,
                            }
                        },
                        destination,
                    }
                );
            }
            let mut written = original.clone();
            decoded.write_into(&mut written).unwrap();
            assert_eq!(&written.as_bytes()[..24], &original.as_bytes()[..24]);
            // A NULL auxiliary token ignores its numeric value. The existing
            // codec retains a source-template UID there (Connect63684F);
            // this original control supplies0. Compare kind/flag/tail too.
            assert_eq!(&written.as_bytes()[28..], &original.as_bytes()[28..]);
        }
    }

    #[test]
    fn area_guard_native_constructor_matches_ordinary_bytes_and_null_issuer() {
        // Executed original EventClass constructor 4C6860. The before/after
        // records preserve all 111 bytes, including mission padding at +0D.
        // Raw large-Cell controls remain outside the ordinary typed codec.
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/input_oracle/area_guard.json",
        ))
        .unwrap();
        let rows = corpus["constructor_rows"].as_array().unwrap();
        let record = native_record;
        let mut seen = std::collections::BTreeSet::new();
        let mut ordinary = 0;
        let mut negative = 0;
        let mut excluded = 0;
        for row in rows {
            let name = row["name"].as_str().unwrap();
            assert!(seen.insert(name), "duplicate native constructor row {name}");
            assert_eq!(row["returned_receiver"], true, "{name}");
            let before = record(&row["before"]);
            let native = record(&row["after"]);
            assert_ne!(before.as_bytes()[0x0d], 0, "nonzero padding control");
            assert_eq!(
                native.as_bytes()[0x0d],
                before.as_bytes()[0x0d],
                "{name}: original +0D padding"
            );
            let args: [u32; 10] = serde_json::from_value(row["args"].clone()).unwrap();
            let order = match name {
                "move" | "guard" => {
                    // Getter6E6E20 projects every raw Cell to WORD coordinates.
                    // That lossy execution view cannot reconstruct these raw
                    // constructor bytes; preserve the original record instead.
                    if name == "guard" {
                        assert!(
                            matches!(
                                MegaMissionRecord::decode(&native),
                                Some(MegaMissionRecord {
                                    order: MegaMissionOrder::AreaGuard {
                                        post: MegaMissionTarget::Cell { .. }
                                    },
                                    ..
                                })
                            ),
                            "{name}"
                        );
                    } else {
                        // This supplied Move has TargetCell/DestinationNULL,
                        // unlike the ordinary Move execution view represented here.
                        assert_eq!(MegaMissionRecord::decode(&native), None, "{name}");
                    }
                    excluded += 1;
                    continue;
                }
                // The ordinary corpus declares Cell token50087, i.e.87,50.
                // Expected wire bytes always come from native execution.
                "ordinary_move" => MegaMissionOrder::Move {
                    target_x: 87,
                    target_y: 50,
                },
                "ordinary_guard_cell" => MegaMissionOrder::AreaGuard {
                    post: MegaMissionTarget::Cell { x: 87, y: 50 },
                },
                "ordinary_guard_object" => MegaMissionOrder::AreaGuard {
                    post: MegaMissionTarget::Object {
                        id: i32::from_le_bytes(args[4].to_le_bytes()),
                    },
                },
                "ordinary_guard_null" => MegaMissionOrder::AreaGuard {
                    post: MegaMissionTarget::Null,
                },
                // Negative issuers return before reading the raw tokens. This
                // compares that early-return record only; deliberately invalid
                // typed coordinates also guard against premature validation.
                "move_null_house" => MegaMissionOrder::Move {
                    target_x: i16::MAX,
                    target_y: i16::MIN,
                },
                "guard_null_house" => MegaMissionOrder::AreaGuard {
                    post: MegaMissionTarget::Cell {
                        x: i16::MAX,
                        y: i16::MIN,
                    },
                },
                _ => panic!("uncovered native constructor row {name}"),
            };
            let typed = MegaMissionRecord {
                auxiliary: MegaMissionTarget::Null,
                house_id: i8::try_from(i32::from_le_bytes(args[0].to_le_bytes())).unwrap(),
                frame: i32::try_from(row["frame"].as_i64().unwrap()).unwrap(),
                source_id: i32::from_le_bytes(args[1].to_le_bytes()),
                order,
            };
            let mut actual = before.clone();
            typed.write_into(&mut actual).unwrap();
            assert_eq!(
                actual.as_bytes(),
                native.as_bytes(),
                "{name}: full native record"
            );
            if typed.house_id < 0 {
                assert_eq!(native.payload(), before.payload(), "{name}: opaque payload");
                assert_eq!(MegaMissionRecord::decode(&native), None, "{name}");
                negative += 1;
            } else {
                assert_eq!(MegaMissionRecord::decode(&native), Some(typed), "{name}");
                ordinary += 1;
            }
        }
        assert_eq!((seen.len(), ordinary, negative, excluded), (8, 4, 2, 2));
    }

    #[test]
    fn gsi_16_01_signed_cell_tokens_require_an_exact_native_roundtrip() {
        for (x, y) in [(999, i16::MAX), (-999, i16::MIN), (-999, 0), (0, 0)] {
            let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).unwrap();
            let typed = MegaMissionRecord {
                auxiliary: MegaMissionTarget::Null,
                house_id: 0,
                frame: 1,
                source_id: 7,
                order: MegaMissionOrder::Move {
                    target_x: x,
                    target_y: y,
                },
            };
            typed.write_into(&mut record).unwrap();
            assert_eq!(MegaMissionRecord::decode(&record), Some(typed));
        }

        let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).unwrap();
        assert_eq!(
            MegaMissionRecord {
                auxiliary: MegaMissionTarget::Null,
                house_id: 0,
                frame: 1,
                source_id: 7,
                order: MegaMissionOrder::Move {
                    target_x: 1000,
                    target_y: 0
                },
            }
            .write_into(&mut record),
            Err(MegaMissionCellTokenError { x: 1000, y: 0 })
        );
    }

    #[test]
    fn megamission_repair_preserves_its_destination() {
        let mut record = CommandRecord::decode_exact(&[0xcc; COMMAND_RECORD_LEN]).unwrap();
        let typed = MegaMissionRecord {
            auxiliary: MegaMissionTarget::Null,
            house_id: 1,
            frame: 9,
            source_id: 7,
            order: MegaMissionOrder::Mission {
                mission: crate::sim::mission::MissionType::Repair,
                target: MegaMissionTarget::Null,
                destination: MegaMissionTarget::Object { id: 23 },
            },
        };
        typed.write_into(&mut record).unwrap();
        assert_eq!(record.payload()[5], 20);
        assert_eq!(MegaMissionRecord::decode(&record), Some(typed));
    }

    #[test]
    fn gsi_04_07_wall_sell_raw_record_golden_and_signed_roundtrip() {
        let typed = SellWallAtCellRecord {
            house_id: 3,
            frame: 0x89ab_cdef,
            x: -2,
            y: 0x1234,
        };
        let record = typed.encode().expect("wall-sale record");
        let bytes = record.as_bytes();
        assert_eq!(bytes[0], SELL_WALL_AT_CELL_OPCODE);
        assert_eq!(bytes[1], 0);
        assert_eq!(bytes[2], 3);
        assert_eq!(&bytes[3..7], &0x89ab_cdef_u32.to_le_bytes());
        assert_eq!(&bytes[7..9], &(-2_i16).to_le_bytes());
        assert_eq!(&bytes[9..11], &0x1234_i16.to_le_bytes());
        assert!(bytes[11..].iter().all(|&byte| byte == 0));
        assert_eq!(SellWallAtCellRecord::decode(&record), Some(typed));

        let other = CommandRecord::encode(0x16, 3, 1, &[]).unwrap();
        assert_eq!(SellWallAtCellRecord::decode(&other), None);
    }

    #[test]
    fn command_record_bincode_roundtrip_preserves_all_fixed_bytes() {
        let mut bytes = [0; COMMAND_RECORD_LEN];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = index as u8;
        }
        let record = CommandRecord::decode_exact(&bytes).unwrap();

        let encoded = crate::util::save_codec::serialize(&record).unwrap();
        assert_eq!(encoded.as_slice(), bytes.as_slice());
        assert_eq!(
            crate::util::save_codec::deserialize::<CommandRecord>(&encoded).unwrap(),
            record
        );
    }

    #[test]
    fn record_and_payload_widths_are_enforced_exactly() {
        assert_eq!(
            CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN - 1]),
            Err(CommandRecordError::InvalidLength {
                expected: COMMAND_RECORD_LEN,
                actual: COMMAND_RECORD_LEN - 1,
            })
        );
        assert_eq!(
            CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN + 1]),
            Err(CommandRecordError::InvalidLength {
                expected: COMMAND_RECORD_LEN,
                actual: COMMAND_RECORD_LEN + 1,
            })
        );
        assert_eq!(
            CommandRecord::encode(4, 0, 0, &[0; COMMAND_RECORD_PAYLOAD_LEN + 1]),
            Err(CommandRecordError::PayloadTooLong {
                max: COMMAND_RECORD_PAYLOAD_LEN,
                actual: COMMAND_RECORD_PAYLOAD_LEN + 1,
            })
        );
    }

    #[test]
    fn colossal_orders_cover_the_playable_edge_without_changing_retail_tokens() {
        use super::{CELL_TARGET_KIND, EXTENDED_CELL_TARGET_KIND_V1};
        use vera20k_map::map::playfield::{PlayfieldBounds, size_diamond_contains};

        let field = PlayfieldBounds::from_raw_local_size(504, 512, [2, 5, 500, 500]);
        let cell = |x, y| MegaMissionTarget::Cell { x, y };
        assert_eq!(cell(999, 510).order_token(), Ok((510999, CELL_TARGET_KIND)));
        assert_eq!(
            MegaMissionTarget::from_order_token(511000, CELL_TARGET_KIND),
            Some(cell(0, 511))
        );
        let wide = EXTENDED_CELL_TARGET_KIND_V1;
        assert_eq!(
            cell(1000, 510).order_token(),
            Ok(((510 << 16) | 1000, wide))
        );
        for (level, expected) in [(0, 72), (4, 110), (8, 156)] {
            let mut covered = 0;
            for x in 1000..1024 {
                for y in 1..1024 {
                    if size_diamond_contains(504, 512, (x, y))
                        && field.contains_height_aware_packed(x.into(), y.into(), level, 0)
                    {
                        let (value, kind) = cell(x, y).order_token().unwrap();
                        assert_eq!(kind, wide);
                        assert_eq!(
                            MegaMissionTarget::from_order_token(value, kind),
                            Some(cell(x, y))
                        );
                        covered += 1;
                    }
                }
            }
            assert_eq!(covered, expected);
        }
        for (x, y) in [(999, 510), (1000, 0), (1024, 510), (1000, -1), (1000, 1024)] {
            let value = (i32::from(y) << 16) | i32::from(x);
            assert_eq!(MegaMissionTarget::from_order_token(value, wide), None);
            if x >= 1000 {
                assert!(cell(x, y).order_token().is_err());
            }
        }
        let mut record = CommandRecord::encode(0, 0, 0, &[]).unwrap();
        let rally = ArchiveRecord {
            house_id: 1,
            frame: 1,
            entity_id: 7,
            target: cell(1000, 510),
        };
        rally.write_into(&mut record).unwrap();
        assert_eq!(ArchiveRecord::decode(&record), Some(rally));
    }
}
