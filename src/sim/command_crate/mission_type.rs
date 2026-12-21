//! Mission selector vocabulary shared by command records and rules.
//!
//! The native 32-name table is read by scenario MISSION lookup and mission
//! control-section parsing. Command order records carry `MissionType` without
//! pulling the rules crate and its asset layers into the network leaf.

/// Number of dispatched mission ids (0..=31). The `None` sentinel is outside
/// this range and is never iterated by [`MissionType::all`].
pub const MISSION_COUNT: usize = 32;

/// The canonical mission selector. Discriminants 0..=31 equal the wire mission
/// id; `None = 0xFF` is the idle sentinel. `repr(u16)` so the discriminant folds
/// stably into the state hash in later slices.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[repr(u16)]
pub enum MissionType {
    /// No committed mission (idle). Sentinel discriminant `0xFF`; the `Default`.
    #[default]
    None = 0xFF,
    Sleep = 0,
    Attack = 1,
    Move = 2,
    /// Index 3, `"QMove"`. **Dormant in stock YR, proven — do not write a
    /// handler for it.** The dispatcher has no case for it (it falls through
    /// the jump table's `default` arm to the same 450-frame base stub `Sleep(0)`
    /// uses), and a whole-image sweep of the mission-assign, mission-queue and
    /// player-order call sites found no writer and no reader of the id
    /// anywhere: the client's own order verb emits only
    /// {Attack, Move, Enter, Capture, Eaten, Harvest, Area Guard, Unload,
    /// Sabotage, Patrol}. Stock YR's queued/deferred movement is **Planning
    /// Mode** — a separate bindable command class that commits over its own
    /// network events and parks each unit on `Deliberate`(28, `"Wait"` in the
    /// INI table) plus a planning-token route. `[QMove] Rate=.016` is parsed and
    /// never consumed, exactly as in the original. Round-trips for map-INI name
    /// fidelity only.
    QMove = 3,
    Retreat = 4,
    Guard = 5,
    Sticky = 6,
    Enter = 7,
    Capture = 8,
    /// Grinder approach. Script60 queues this mission; PerCell consumes the
    /// arriving Foot (4DFA70, Infantry51973C).
    Eaten = 9,
    Harvest = 10,
    AreaGuard = 11,
    Return = 12,
    Stop = 13,
    /// Dead stub in YR (no live assigner). Round-trips for map-INI name
    /// fidelity. Its dispatch slot is a *distinct* base stub from Sleep's —
    /// the return value coincides (450 frames, do nothing) but a subclass
    /// could override one without the other.
    Ambush = 14,
    Hunt = 15,
    Unload = 16,
    Sabotage = 17,
    Construction = 18,
    Selling = 19,
    Repair = 20,
    /// Live AI-only behavior: idle teammates are tasked to converge on an
    /// attacker. A real handler is required; it is never player-assigned.
    Rescue = 21,
    Missile = 22,
    Harmless = 23,
    Open = 24,
    Patrol = 25,
    ParadropApproach = 26,
    ParadropOverfly = 27,
    /// Index 28. Named "Wait" in the INI mission-name table and "Deliberate"
    /// in unit reports — one mission. The guard-protected interrupt mission.
    Deliberate = 28,
    /// Index 29. The dispatcher has no *case* for it: like `QMove(3)` and
    /// every out-of-range id, it falls through the jump table's `default` arm
    /// to the same base handler `Sleep(0)` uses, which re-arms the dispatch
    /// timer with a flat 450 frames. VERA resolves attack-move upstream as a
    /// standing order and never commits this selector, so the arm is dead
    /// either way — but the dispatcher does NOT skip it.
    AttackMove = 29,
    SpyplaneApproach = 30,
    SpyplaneOverfly = 31,
}

impl MissionType {
    /// The wire mission id (0..=31; `0xFF` for `None`).
    #[inline]
    pub fn id(self) -> u8 {
        self as u8
    }

    /// Alias of `MissionType::id` for dispatch call sites.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn dispatch_id(self) -> u8 {
        self as u8
    }

    /// Map a wire id to its mission. Explicit match (no transmute) so a
    /// malformed map byte `>= 32` yields `None` rather than UB — lockstep-safe.
    pub fn from_id(id: u8) -> Option<Self> {
        Some(match id {
            0 => Self::Sleep,
            1 => Self::Attack,
            2 => Self::Move,
            3 => Self::QMove,
            4 => Self::Retreat,
            5 => Self::Guard,
            6 => Self::Sticky,
            7 => Self::Enter,
            8 => Self::Capture,
            9 => Self::Eaten,
            10 => Self::Harvest,
            11 => Self::AreaGuard,
            12 => Self::Return,
            13 => Self::Stop,
            14 => Self::Ambush,
            15 => Self::Hunt,
            16 => Self::Unload,
            17 => Self::Sabotage,
            18 => Self::Construction,
            19 => Self::Selling,
            20 => Self::Repair,
            21 => Self::Rescue,
            22 => Self::Missile,
            23 => Self::Harmless,
            24 => Self::Open,
            25 => Self::Patrol,
            26 => Self::ParadropApproach,
            27 => Self::ParadropOverfly,
            28 => Self::Deliberate,
            29 => Self::AttackMove,
            30 => Self::SpyplaneApproach,
            31 => Self::SpyplaneOverfly,
            _ => return None,
        })
    }

    /// The `[<MissionName>]` INI section header for this mission's control entry.
    ///
    /// These are the literal strings from the original's mission-name pointer
    /// table, which is what its `MissionControl` reader hands to the section
    /// lookup. Six of the 32 contain a space — `Area Guard`, `Paradrop
    /// Approach`, `Paradrop Overfly`, `Attack Move`, `Spyplane Approach`,
    /// `Spyplane Overfly` — and must be spelled with it or a mod/map INI
    /// declaring one is silently ignored.
    pub fn ini_section(self) -> &'static str {
        match self {
            Self::Sleep => "Sleep",
            Self::Attack => "Attack",
            Self::Move => "Move",
            Self::QMove => "QMove",
            Self::Retreat => "Retreat",
            Self::Guard => "Guard",
            Self::Sticky => "Sticky",
            Self::Enter => "Enter",
            Self::Capture => "Capture",
            Self::Eaten => "Eaten",
            Self::Harvest => "Harvest",
            Self::AreaGuard => "Area Guard",
            Self::Return => "Return",
            Self::Stop => "Stop",
            Self::Ambush => "Ambush",
            Self::Hunt => "Hunt",
            Self::Unload => "Unload",
            Self::Sabotage => "Sabotage",
            Self::Construction => "Construction",
            Self::Selling => "Selling",
            Self::Repair => "Repair",
            Self::Rescue => "Rescue",
            Self::Missile => "Missile",
            Self::Harmless => "Harmless",
            Self::Open => "Open",
            Self::Patrol => "Patrol",
            Self::ParadropApproach => "Paradrop Approach",
            Self::ParadropOverfly => "Paradrop Overfly",
            Self::Deliberate => "Wait",
            Self::AttackMove => "Attack Move",
            Self::SpyplaneApproach => "Spyplane Approach",
            Self::SpyplaneOverfly => "Spyplane Overfly",
            Self::None => "None",
        }
    }

    /// Iterate all 32 dispatched missions in id order (table builds, round-trip).
    pub fn all() -> impl Iterator<Item = MissionType> {
        (0u8..MISSION_COUNT as u8).filter_map(MissionType::from_id)
    }

    /// Resolve a map-INI `MISSION=` name, the way the original's
    /// `Mission_From_Name` does: a linear, **case-insensitive**, ASCII-only
    /// scan of the same 32-entry name table in id order, first match wins,
    /// and no match (or an absent field) yields the `-1` idle sentinel —
    /// which is a *distinct* selector from `Sleep(0)`, even though both run
    /// the same base handler.
    ///
    /// The table is [`MissionType::ini_section`]: the original hands the very
    /// same pointer table to both its map-name lookup and its
    /// `[<MissionName>]` control-section lookup. Five of those names carry a
    /// space (`Area Guard`, `Paradrop Approach`, `Paradrop Overfly`,
    /// `Attack Move`, `Spyplane Approach`/`Spyplane Overfly`) and index 28 is
    /// spelled `Wait`; a name table that loses those silently resolves the
    /// affected map lines to the sentinel.
    pub fn from_map_name(name: &str) -> Option<MissionType> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        MissionType::all().find(|mission| mission.ini_section().eq_ignore_ascii_case(name))
    }
}
