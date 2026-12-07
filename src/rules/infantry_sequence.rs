//! Infantry animation sequence definitions read from fixed ARTMD.INI.
//!
//! RA2 art.ini assigns each infantry type a `Sequence=` key (e.g., `Sequence=ConSequence`)
//! pointing to a `[ConSequence]` section that defines the SHP frame layout for every
//! animation: stand, walk, fire, idle, die, crawl, prone, etc.
//!
//! Format per key: `Walk=8,6,6` means start=8, count=6, facing stride=6.
//! An optional 4th field is a facing direction hint: `Idle1=56,15,0,S` (face South).
//!
//! Each InfantryType owns 42 signed action records. Sequence section names are
//! arbitrary, and partial reads retain fields from an earlier rules pass.
//!
//! ## Dependency rules
//! - Part of rules/ — depends only on rules/ini_parser.
//! - Does NOT depend on sim/, render/, ui/, or any game module.

use std::collections::HashMap;

use crate::rules::animation_sequence::{
    FacingSlots, LoopMode, SequenceDef, SequenceKind, SequenceSet,
};
use crate::rules::ini_parser::{IniFile, IniSection};

/// Bytes 0 and 3 of gamemd's 42 four-byte infantry action records at
/// 0x007EAF7C (re-read from the binary 2026-09-15; all 42 rows match).
/// Mission readiness, Scatter and DoAction have distinct caller bypasses;
/// they share these records without borrowing each other's admission policy.
#[derive(Debug, Clone, Copy)]
pub(crate) struct InfantryActionRecord {
    pub(crate) interruptible: bool,
    pub(crate) frame_delay: u8,
}

const INFANTRY_ACTIONS: [InfantryActionRecord; 42] = [
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 0,
    }, // 0
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 0,
    }, // 1
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 6,
    }, // 2
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    }, // 3
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 4
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 5
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 6
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 7
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 8
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    }, // 9
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    }, // 10
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 11
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 12
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 13
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 14
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 15
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    }, // 16
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 17
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    }, // 18
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    }, // 19
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 20
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 21
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 22
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 2,
    }, // 23
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 24
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 25
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 26
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 27
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 28
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 29
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 30
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 31
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 3,
    }, // 32
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 33
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 3,
    }, // 34
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    }, // 35
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 3,
    }, // 36
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 4,
    }, // 37
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 6,
    }, // 38
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    }, // 39
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 40
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    }, // 41
];

/// VERA's Doing for Tiberian Sun Firestorm's Struggle (Firestorm DoType 20),
/// numbered after gamemd's 42 actions: a webbed infantryman plays it
/// (`docs/en/ts-webs.md`).
pub const DO_STRUGGLE: i32 = 42;

/// Firestorm 2.0 `MasterDoControls[20]` at `0x006D20F4`, bytes `00 00 01 03`:
/// not interruptible and rate 3. The interrupt byte's readers are `Do_Action`
/// (`0x004D65CD`), `Can_Fire` (`0x004D5A9B`), `Scatter` (vt+0x144
/// `0x004D6020`, at `0x004D6096`) and `Ready_To_Commence` (vt+0x1AC
/// `0x004D9490`, at `0x004D9522`), the gate `InfantryClass::AI` asks before
/// Commence (`0x004D4E5A`..`0x004D4E8B`). VERA's readiness reads the same
/// record, so a webbed man's next mission waits for the web as there. Its
/// IsMobile and RandomStart bytes (`0x006D20A5`, `0x006D20A6`) have no
/// reader.
const STRUGGLE_ACTION: InfantryActionRecord = InfantryActionRecord {
    interruptible: false,
    frame_delay: 3,
};

pub(crate) fn action_record(action: i32) -> Option<&'static InfantryActionRecord> {
    if action == DO_STRUGGLE {
        return Some(&STRUGGLE_ACTION);
    }
    usize::try_from(action)
        .ok()
        .and_then(|index| INFANTRY_ACTIONS.get(index))
}

const NORMALIZED_ACTIONS: [u8; 6] = [0x09, 0x0A, 0x12, 0x13, 0x17, 0x20];

/// Compass direction applied when this action completes. The constructor's
/// native default is -1; the optional fourth INI token replaces it with 0..=7.
/// Retail provenance: `InfantryTypeClass` constructor @ `0x005236A0` and
/// `ReadSequenceData` @ `0x00523D00`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum FacingHint {
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
    NW,
}

/// One animation entry parsed from an INI value like `"8,6,6"` or `"56,15,0,S"`.
/// `Default` is the InfantryType constructor52392C..523970, all42 records.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub struct InfantrySequenceEntry {
    /// First SHP frame index for this animation.
    pub start_frame: i32,
    /// Number of animation frames per facing direction.
    pub frames_per_facing: i32,
    /// Native signed frame stride between facing slots (not a facing count).
    pub facings: i32,
    /// Optional facing direction hint for non-directional animations.
    pub facing_hint: Option<FacingHint>,
}

/// InfantryType's one 42-record bank. Constructor52392C..52396E initializes
/// the signed frame fields/facing and empty sound slots; ReadSequenceData523D00
/// mutates this bank in place. Save524C3C/Load524B10 retain it without an ART read.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct InfantrySequenceBank {
    records: Vec<InfantrySequenceEntry>,
    sounds: Vec<Vec<SequenceSoundIndex>>,
    /// Firestorm's `Struggle=` record ([`DO_STRUGGLE`]), which gamemd's bank
    /// lacks. The default (no frames) is a type without it.
    struggle: InfantrySequenceEntry,
}

// The Struggle record enters the hash only when an ART pass gave it frames,
// so a game without it hashes as before Firestorm's webs.
impl std::hash::Hash for InfantrySequenceBank {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.records.hash(state);
        self.sounds.hash(state);
        if self.struggle != InfantrySequenceEntry::default() {
            self.struggle.hash(state);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct SequenceSoundIndex {
    frame: i32,
    index: i32,
}

impl Default for InfantrySequenceBank {
    fn default() -> Self {
        Self {
            records: vec![InfantrySequenceEntry::default(); 42],
            sounds: vec![Vec::new(); 42],
            struggle: InfantrySequenceEntry::default(),
        }
    }
}

impl InfantrySequenceBank {
    pub(crate) fn read_pass(
        &mut self,
        art: &IniFile,
        image: &str,
        sounds: &crate::rules::sound_ini::SoundRegistry,
    ) {
        let name = art
            .section_or_empty(image)
            .read_string("Sequence", "", 0x20);
        if name.is_empty() {
            return;
        }
        let section = art.section_or_empty(&name);
        for (action, key) in NATIVE_SEQUENCE_NAMES.iter().enumerate() {
            self.records[action] = read_sequence(section, key, self.records[action]);
            // 523FB9..524079: ReadString32, strtok(" ,\t"), atoi and fixed
            // VocFind7514D0. Unknown pairs take no slot; valid pairs append
            // until this record has two. No read clears a prior sound slot.
            let value = section.read_string(&format!("{key}Sounds"), "", 0x20);
            let mut tokens = crate::rules::ini_value::strtok(&value, &[' ', ',', '\t']);
            while let Some(frame) = tokens.next() {
                let Some(name) = tokens.next() else { break };
                let frame = crate::rules::ini_value::crt_atoi(frame);
                if let Some(index) = sounds.index_of(name)
                    && self.sounds[action].len() < 2
                {
                    self.sounds[action].push(SequenceSoundIndex { frame, index });
                }
            }
        }
        // Firestorm 2.0 reads `Struggle=` with the other DoType names (table
        // `0x006FD5CC`, entry 20) through the same record parser; it has no
        // sound key.
        self.struggle = read_sequence(section, "Struggle", self.struggle);
    }

    pub(crate) fn sequence_set(&self) -> SequenceSet {
        let records: std::borrow::Cow<'_, [InfantrySequenceEntry]> =
            if self.struggle == InfantrySequenceEntry::default() {
                self.records.as_slice().into()
            } else {
                // Struggle is record [`DO_STRUGGLE`], after gamemd's 42; a type
                // without it keeps the 42-record bank it always had.
                let mut records = self.records.clone();
                records.push(self.struggle);
                records.into()
            };
        if records
            .iter()
            .all(|record| *record == InfantrySequenceEntry::default())
        {
            // Retain the existing generic SHP presentation fallback. It still
            // carries all-zero signed records, so it cannot grant a DoAction.
            return crate::rules::animation_sequence::default_infantry_sequences();
        }
        build_sequence_set_from_records(&records)
    }

    /// Presentation names are a derived view of saved fixed-catalog ordinals.
    /// Rebinding after load never repeats the INI read or sound-slot admission.
    pub(crate) fn bound_sounds(
        &self,
        catalog: &crate::rules::sound_ini::SoundRegistry,
    ) -> Vec<SequenceSound> {
        self.sounds
            .iter()
            .enumerate()
            .flat_map(|(action, slots)| {
                slots.iter().filter_map(move |slot| {
                    Some(SequenceSound {
                        action: action as u8,
                        frame: slot.frame,
                        sound_id: catalog.entry_by_index(slot.index)?.id.clone(),
                    })
                })
            })
            .collect()
    }

    pub(crate) fn valid_saved_state(&self) -> bool {
        self.records.len() == 42
            && self.sounds.len() == 42
            && self
                .sounds
                .iter()
                .all(|slots| slots.len() <= 2 && slots.iter().all(|slot| slot.index >= 0))
    }
}

/// Original action-name table8255C8..825670. Guard is its own action1.
pub(crate) const NATIVE_SEQUENCE_NAMES: [&str; 42] = [
    "Ready",
    "Guard",
    "Prone",
    "Walk",
    "FireUp",
    "Down",
    "Crawl",
    "Up",
    "FireProne",
    "Idle1",
    "Idle2",
    "Die1",
    "Die2",
    "Die3",
    "Die4",
    "Die5",
    "Tread",
    "Swim",
    "WetIdle1",
    "WetIdle2",
    "WetDie1",
    "WetDie2",
    "WetAttack",
    "Hover",
    "Fly",
    "Tumble",
    "FireFly",
    "Deploy",
    "Deployed",
    "DeployedFire",
    "DeployedIdle",
    "Undeploy",
    "Cheer",
    "Paradrop",
    "AirDeathStart",
    "AirDeathFalling",
    "AirDeathFinish",
    "Panic",
    "Shovel",
    "Carry",
    "SecondaryFire",
    "SecondaryProne",
];

/// All animation entries from one section, keyed by INI key name (uppercase).
#[derive(Debug, Clone)]
pub struct InfantrySequenceDef {
    /// Animation entries keyed by uppercase INI key (e.g., "WALK", "FIREUP", "IDLE1").
    pub entries: HashMap<String, InfantrySequenceEntry>,
}

/// Registry of all parsed sequence sections, keyed by uppercase section name.
pub type InfantrySequenceRegistry = HashMap<String, InfantrySequenceDef>;

/// Parse a single sequence value string like `"8,6,6"` or `"56,15,0,S"`.
///
/// Returns `None` for an empty ReadString result. Partial conversions retain
/// constructor values; malformed nonempty input still returns that record.
#[cfg(any(test, feature = "test-support"))]
pub fn parse_sequence_value(value: &str) -> Option<InfantrySequenceEntry> {
    let mut section = IniSection::new(String::new());
    section.set("K", value);
    section.read_name("K", 0x20)?;
    Some(read_sequence(
        &section,
        "K",
        InfantrySequenceEntry::default(),
    ))
}

/// Original523D00: ReadString into `char[32]` (the 31-byte cut precedes the
/// trim), then a partial `sscanf("%d,%d,%d,%s")` over `record` that retains
/// every field whose conversion fails. Literal commas skip no whitespace. An
/// absent key keeps `record`. Corpus: tools/spatial_oracle/infantry_sequence_rules.
pub(crate) fn read_sequence(
    section: &IniSection,
    key: &str,
    record: InfantrySequenceEntry,
) -> InfantrySequenceEntry {
    section.read_string_with(key, 0x20, record, |mut record, value| {
        let mut bytes = value.as_bytes();
        let slots = [
            &mut record.start_frame,
            &mut record.frames_per_facing,
            &mut record.facings,
        ];
        let scanned = slots.into_iter().all(|slot| {
            let Some(value) = crate::rules::ini_value::scan_decimal_i32(&mut bytes) else {
                return false;
            };
            *slot = value;
            let comma = bytes.first() == Some(&b',');
            if comma {
                bytes = &bytes[1..];
            }
            comma
        });
        if !scanned {
            return record;
        }
        let token = bytes
            .split(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 11 | 12))
            .find(|token| !token.is_empty())
            .unwrap_or_default();
        if let Ok(token) = std::str::from_utf8(token)
            && let Some(hint) = parse_facing_hint(token)
        {
            record.facing_hint = Some(hint);
        }
        record
    })
}

/// One bound sequence sound: record `+0x14 + 8k` (frame) and `+0x18 + 8k`
/// (Voc index, here its canonical ID) of the DoType's record.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SequenceSound {
    pub action: u8,
    pub frame: i32,
    pub sound_id: String,
}

/// Parse a facing direction hint string (e.g., "S", "NE", "W").
fn parse_facing_hint(s: &str) -> Option<FacingHint> {
    match s {
        "N" => Some(FacingHint::N),
        "NE" => Some(FacingHint::NE),
        "E" => Some(FacingHint::E),
        "SE" => Some(FacingHint::SE),
        "S" => Some(FacingHint::S),
        "SW" => Some(FacingHint::SW),
        "W" => Some(FacingHint::W),
        "NW" => Some(FacingHint::NW),
        _ => None,
    }
}

pub(crate) fn completion_facing(hint: Option<FacingHint>) -> Option<u8> {
    match hint {
        Some(FacingHint::N) => Some(0),
        Some(FacingHint::NE) => Some(32),
        Some(FacingHint::E) => Some(64),
        Some(FacingHint::SE) => Some(96),
        Some(FacingHint::S) => Some(128),
        Some(FacingHint::SW) => Some(160),
        Some(FacingHint::W) => Some(192),
        Some(FacingHint::NW) => Some(224),
        None => None,
    }
}

/// Parse all infantry sequence definition sections from art.ini.
///
/// Section names are arbitrary. Only references bound by an Infantry type's
/// Sequence key become type data; the table reads exactly42 named actions.
pub fn parse_infantry_sequence_registry(ini: &IniFile) -> InfantrySequenceRegistry {
    let mut registry: InfantrySequenceRegistry = HashMap::new();

    for section_name in ini.section_names() {
        let section = match ini.section(section_name) {
            Some(s) => s,
            None => continue,
        };

        let mut entries: HashMap<String, InfantrySequenceEntry> = HashMap::new();

        for key in NATIVE_SEQUENCE_NAMES {
            if !section.is_present(key) {
                continue;
            }
            let entry = read_sequence(section, key, InfantrySequenceEntry::default());
            entries.insert(key.to_ascii_uppercase(), entry);
        }

        if !entries.is_empty() {
            registry.insert(section_name.to_uppercase(), InfantrySequenceDef { entries });
        }
    }

    log::info!(
        "InfantrySequenceRegistry: {} sequence definitions loaded from art.ini",
        registry.len()
    );
    registry
}

/// Map an INI key name (e.g., "Ready", "Walk", "FireUp") to the engine's SequenceKind.
///
/// Returns None for keys the engine doesn't yet support (Fly, Swim, Deploy, etc.).
pub fn sequence_kind_from_ini_key(key: &str) -> Option<SequenceKind> {
    match key.to_uppercase().as_str() {
        "READY" | "GUARD" => Some(SequenceKind::Stand),
        "WALK" => Some(SequenceKind::Walk),
        "PRONE" => Some(SequenceKind::Prone),
        "CRAWL" => Some(SequenceKind::Crawl),
        "FIREUP" => Some(SequenceKind::Attack),
        "FIREPRONE" => Some(SequenceKind::FireProne),
        "DOWN" => Some(SequenceKind::Down),
        "UP" => Some(SequenceKind::Up),
        "IDLE1" => Some(SequenceKind::Idle1),
        "IDLE2" => Some(SequenceKind::Idle2),
        "DIE1" => Some(SequenceKind::Die1),
        "DIE2" => Some(SequenceKind::Die2),
        "DIE3" => Some(SequenceKind::Die3),
        "DIE4" => Some(SequenceKind::Die4),
        "DIE5" => Some(SequenceKind::Die5),
        "CHEER" => Some(SequenceKind::Cheer),
        "PARADROP" => Some(SequenceKind::Paradrop),
        "PANIC" => Some(SequenceKind::Panic),
        "DEPLOY" => Some(SequenceKind::Deploy),
        "UNDEPLOY" => Some(SequenceKind::Undeploy),
        "DEPLOYED" => Some(SequenceKind::Deployed),
        "DEPLOYEDFIRE" => Some(SequenceKind::DeployedFire),
        "DEPLOYEDIDLE" => Some(SequenceKind::DeployedIdle),
        "SECONDARYFIRE" => Some(SequenceKind::SecondaryFire),
        "SECONDARYPRONE" => Some(SequenceKind::SecondaryProne),
        "SWIM" => Some(SequenceKind::Swim),
        "FLY" => Some(SequenceKind::Fly),
        "FIREFLY" => Some(SequenceKind::FireFly),
        "HOVER" => Some(SequenceKind::Hover),
        "TREAD" => Some(SequenceKind::Tread),
        "WETATTACK" => Some(SequenceKind::WetAttack),
        "WETIDLE1" => Some(SequenceKind::WetIdle1),
        "WETIDLE2" => Some(SequenceKind::WetIdle2),
        "SHOVEL" => Some(SequenceKind::Shovel),
        "AIRDEATHSTART" => Some(SequenceKind::AirDeathStart),
        "AIRDEATHFALLING" => Some(SequenceKind::AirDeathFalling),
        "AIRDEATHFINISH" => Some(SequenceKind::AirDeathFinish),
        _ => None,
    }
}

/// Native action id for a sequence, i.e. its slot in the 42-entry action table.
///
/// The ids are the index order of the engine's own sequence-name array, not the
/// alphabetical or INI order. They are only meaningful as indices into
/// `INFANTRY_ACTIONS` / `NORMALIZED_ACTIONS`, so an id that is off by even one
/// hands the sequence another action's playback speed. That is exactly what the
/// water, flight, deploy-adjacent and secondary-weapon rows did before this
/// table was walked out of the binary: `SecondaryFire` in particular ran three
/// times slower than retail, and because an infantryman discharges his weapon on
/// a specific frame of the fire sequence rather than at its start, that slowed
/// the Brute's building-smash rate to a third.
///
/// Ids 20/21 (WetDie1/WetDie2), 25 (Tumble) and 39 (Carry) have no
/// `SequenceKind` yet and so are absent below.
pub(crate) fn action_id(kind: SequenceKind) -> u8 {
    match kind {
        SequenceKind::Stand => 0,
        SequenceKind::Prone => 2,
        SequenceKind::Walk => 3,
        SequenceKind::Attack => 4,
        SequenceKind::Down => 5,
        SequenceKind::Crawl => 6,
        SequenceKind::Up => 7,
        SequenceKind::FireProne => 8,
        SequenceKind::Idle1 => 9,
        SequenceKind::Idle2 => 10,
        SequenceKind::Die1 => 11,
        SequenceKind::Die2 => 12,
        SequenceKind::Die3 => 13,
        SequenceKind::Die4 => 14,
        SequenceKind::Die5 => 15,
        SequenceKind::Tread => 16,
        SequenceKind::Swim => 17,
        SequenceKind::WetIdle1 => 18,
        SequenceKind::WetIdle2 => 19,
        SequenceKind::WetAttack => 22,
        SequenceKind::Hover => 23,
        SequenceKind::Fly => 24,
        SequenceKind::FireFly => 26,
        SequenceKind::Deploy => 27,
        SequenceKind::Deployed => 28,
        SequenceKind::DeployedFire => 29,
        SequenceKind::DeployedIdle => 30,
        SequenceKind::Undeploy => 31,
        SequenceKind::Cheer => 32,
        SequenceKind::Paradrop => 33,
        SequenceKind::Panic => 37,
        SequenceKind::Shovel => 38,
        SequenceKind::AirDeathStart => 34,
        SequenceKind::AirDeathFalling => 35,
        SequenceKind::AirDeathFinish => 36,
        SequenceKind::SecondaryFire => 40,
        SequenceKind::SecondaryProne => 41,
    }
}

/// The sequence a native action id plays: the inverse of [`action_id`], for
/// the ids that have a `SequenceKind`.
pub(crate) fn action_kind(action: i32) -> Option<SequenceKind> {
    Some(match action {
        0 => SequenceKind::Stand,
        2 => SequenceKind::Prone,
        3 => SequenceKind::Walk,
        4 => SequenceKind::Attack,
        5 => SequenceKind::Down,
        6 => SequenceKind::Crawl,
        7 => SequenceKind::Up,
        8 => SequenceKind::FireProne,
        9 => SequenceKind::Idle1,
        10 => SequenceKind::Idle2,
        11 => SequenceKind::Die1,
        12 => SequenceKind::Die2,
        13 => SequenceKind::Die3,
        14 => SequenceKind::Die4,
        15 => SequenceKind::Die5,
        16 => SequenceKind::Tread,
        17 => SequenceKind::Swim,
        18 => SequenceKind::WetIdle1,
        19 => SequenceKind::WetIdle2,
        22 => SequenceKind::WetAttack,
        23 => SequenceKind::Hover,
        24 => SequenceKind::Fly,
        26 => SequenceKind::FireFly,
        27 => SequenceKind::Deploy,
        28 => SequenceKind::Deployed,
        29 => SequenceKind::DeployedFire,
        30 => SequenceKind::DeployedIdle,
        31 => SequenceKind::Undeploy,
        32 => SequenceKind::Cheer,
        33 => SequenceKind::Paradrop,
        37 => SequenceKind::Panic,
        34 => SequenceKind::AirDeathStart,
        35 => SequenceKind::AirDeathFalling,
        36 => SequenceKind::AirDeathFinish,
        38 => SequenceKind::Shovel,
        40 => SequenceKind::SecondaryFire,
        41 => SequenceKind::SecondaryProne,
        _ => return None,
    })
}

fn action_timing(kind: SequenceKind) -> (u16, bool) {
    let id = action_id(kind);
    (
        u16::from(INFANTRY_ACTIONS[id as usize].frame_delay),
        NORMALIZED_ACTIONS.contains(&id),
    )
}

/// Get the default LoopMode for a given SequenceKind.
fn default_loop_mode(kind: SequenceKind) -> LoopMode {
    match kind {
        SequenceKind::Stand
        | SequenceKind::Walk
        | SequenceKind::Crawl
        | SequenceKind::Prone
        | SequenceKind::Deployed
        | SequenceKind::Panic
        | SequenceKind::Swim
        | SequenceKind::Fly
        | SequenceKind::Hover
        | SequenceKind::Tread
        | SequenceKind::Shovel => LoopMode::Loop,
        SequenceKind::Die1
        | SequenceKind::Die2
        | SequenceKind::Die3
        | SequenceKind::Die4
        | SequenceKind::Die5
        | SequenceKind::Paradrop => LoopMode::HoldLast,
        SequenceKind::Attack
        | SequenceKind::FireProne
        | SequenceKind::SecondaryFire
        | SequenceKind::SecondaryProne => LoopMode::TransitionTo(SequenceKind::Stand),
        SequenceKind::DeployedFire => LoopMode::TransitionTo(SequenceKind::Deployed),
        SequenceKind::FireFly => LoopMode::TransitionTo(SequenceKind::Fly),
        SequenceKind::WetAttack => LoopMode::TransitionTo(SequenceKind::Swim),
        SequenceKind::Idle1 | SequenceKind::Idle2 | SequenceKind::Cheer => {
            LoopMode::TransitionTo(SequenceKind::Stand)
        }
        SequenceKind::DeployedIdle => LoopMode::TransitionTo(SequenceKind::Deployed),
        SequenceKind::WetIdle1 | SequenceKind::WetIdle2 => {
            LoopMode::TransitionTo(SequenceKind::Swim)
        }
        SequenceKind::Down => LoopMode::TransitionTo(SequenceKind::Prone),
        SequenceKind::Up | SequenceKind::Undeploy => LoopMode::TransitionTo(SequenceKind::Stand),
        SequenceKind::Deploy => LoopMode::TransitionTo(SequenceKind::Deployed),
        // Their ends belong to the sequencer of the infantryman whose Doing
        // owns its sequence (`sim::movement::infantry_action`).
        SequenceKind::AirDeathStart
        | SequenceKind::AirDeathFalling
        | SequenceKind::AirDeathFinish => LoopMode::HoldLast,
    }
}

/// Standard number of facing directions for infantry.
const INFANTRY_FACINGS: u8 = 8;

/// Convert a parsed INI sequence definition into the engine's SequenceSet.
///
/// Maps known INI keys (Ready, Walk, FireUp, etc.) to SequenceKind variants.
/// Unknown keys are silently skipped — they can be added to SequenceKind later
/// when the engine supports those gameplay systems.
///
/// The INI 3rd field is the FacingMultiplier (stride between facings), NOT the
/// facing count. For directional sequences the actual facing count is always 8
/// (standard infantry). For non-directional sequences (multiplier=0), facings=1.
pub fn build_sequence_set(def: &InfantrySequenceDef) -> SequenceSet {
    let records: Vec<_> = NATIVE_SEQUENCE_NAMES
        .iter()
        .map(|name| {
            def.entries
                .get(&name.to_ascii_uppercase())
                .copied()
                .unwrap_or_default()
        })
        .collect();
    build_sequence_set_from_records(&records)
}

fn build_sequence_set_from_records(records: &[InfantrySequenceEntry]) -> SequenceSet {
    let mut set: SequenceSet = SequenceSet::new();
    // One signed bank supplies gameplay admission/completion. The generic
    // SequenceDef map below is a derived projection for existing SHP consumers.
    set.set_infantry_actions(records.to_vec());
    for (key, entry) in NATIVE_SEQUENCE_NAMES.iter().zip(records) {
        // Stand projects Ready0. Guard1 remains independent in the signed bank.
        if *key == "Guard" {
            continue;
        }
        let kind: SequenceKind = match sequence_kind_from_ini_key(key) {
            Some(k) => k,
            None => continue,
        };

        // Any future aliases use stable lexical precedence.
        if set.get(&kind).is_some() {
            continue;
        }

        // INI 3rd field is FacingMultiplier (stride), not facing count.
        // Multiplier=0 → non-directional (facings=1).
        // Multiplier>0 → directional with 8 infantry facings.
        // The existing generic SHP interface represents u16 asset indices.
        // It must never narrow the signed bank used by gameplay. Wider/negative
        // native drawing reads the signed bank directly through the shared
        // frame resolver; this generic map is only a compatibility projection.
        let (Ok(start_frame), Ok(frame_count), Ok(stride)) = (
            u16::try_from(entry.start_frame),
            u16::try_from(entry.frames_per_facing),
            u16::try_from(entry.facings),
        ) else {
            continue;
        };
        let (facings, facing_multiplier): (u8, u16) = if entry.facings == 0 {
            (1, 0)
        } else {
            (INFANTRY_FACINGS, stride)
        };

        let (frame_delay, normalized) = action_timing(kind);
        set.insert(
            kind,
            SequenceDef {
                start_frame,
                frame_count,
                facings,
                facing_multiplier,
                frame_delay,
                normalized,
                completion_facing: completion_facing(entry.facing_hint),
                loop_mode: default_loop_mode(kind),
                facing_slots: FacingSlots::InfantryTable,
            },
        );
    }

    set
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "infantry_sequence_tests.rs"]
mod tests;

/// Infantry Scatter 0x51D1AA..0x51D1C3 reads byte 0 of the 42 Doing records
/// at 0x007EAF7C. The -1 and 0x1F bypasses precede that lookup.
/// This is only the immutable permission leaf; each caller owns Doing's producer.
pub(crate) fn scatter_allowed_by_doing(doing: i32) -> Option<bool> {
    if doing == -1 || doing == 31 {
        return Some(true);
    }
    action_record(doing).map(|record| record.interruptible)
}
