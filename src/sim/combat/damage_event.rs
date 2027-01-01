//! Plain deferred damage event values shared across combat, effects, and
//! deferred call follow-ups.

use crate::sim::intern::InternedId;

/// Sentinel attacker id for sourceless damage (such as radiation). Stable
/// entity ids start at 1, so 0 never names a live attacker.
pub const RAD_NO_ATTACKER: u64 = 0;

/// Flags carried by one concrete damage receiver call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReceiverCallFlags {
    pub ignore_defenses: bool,
    pub arg6: bool,
}

/// Optional live field updated in-place when a damage call modifies its raw
/// damage amount before synchronous callbacks run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageWriteback {
    VoxelType(crate::rules::voxel_anim_type::VoxelAnimTypeId),
}

/// One ordered damage call record for an entity receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityDamageEvent {
    pub target_id: u64,
    pub damage: i32,
    pub attacker_id: u64,
    /// Source house captured when the detonation begins so it remains valid
    /// if the source object is destroyed by an earlier receiver record.
    pub source_house: Option<InternedId>,
    pub warhead_ref: InternedId,
    pub distance_leptons: i32,
    pub receiver_flags: ReceiverCallFlags,
    /// True when this record belongs to an area detonation with `CellSpread`
    /// at most 0.5, eligible for near-center Iron Curtain isolation.
    pub near_center_ic_isolation_eligible: bool,
    /// True when the ground collector captured this record from a spread cell
    /// beyond the primary cell.
    pub adjacent_ground_cell_record: bool,
    /// True when this packet is a `Suicide=` weapon firing's self-destruct.
    pub suicide_self: bool,
    pub damage_writeback: Option<DamageWriteback>,
}

impl EntityDamageEvent {
    pub fn with_damage_writeback(mut self, writeback: Option<DamageWriteback>) -> Self {
        self.damage_writeback = writeback;
        self
    }

    pub fn with_suicide_self(mut self, suicide_self: bool) -> Self {
        self.suicide_self = suicide_self;
        self
    }

    pub fn area(
        target_id: u64,
        raw_damage: i32,
        distance_leptons: i32,
        attacker_id: u64,
        source_house: Option<InternedId>,
        warhead_ref: InternedId,
    ) -> Self {
        Self {
            target_id,
            damage: raw_damage,
            attacker_id,
            source_house,
            warhead_ref,
            distance_leptons,
            receiver_flags: ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
            near_center_ic_isolation_eligible: false,
            adjacent_ground_cell_record: false,
            suicide_self: false,
            damage_writeback: None,
        }
    }

    pub fn direct_receiver(
        target_id: u64,
        raw_damage: i32,
        distance_leptons: i32,
        attacker_id: u64,
        source_house: Option<InternedId>,
        warhead_ref: InternedId,
        receiver_flags: ReceiverCallFlags,
    ) -> Self {
        Self {
            target_id,
            damage: raw_damage,
            attacker_id,
            source_house,
            warhead_ref,
            distance_leptons,
            receiver_flags,
            near_center_ic_isolation_eligible: false,
            adjacent_ground_cell_record: false,
            suicide_self: false,
            damage_writeback: None,
        }
    }

    /// Sets the receiver call's `ignore_defenses` argument.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ignore_defenses_for_test(&mut self, ignore_defenses: bool) {
        self.receiver_flags.ignore_defenses = ignore_defenses;
    }
}

/// One terrain object receiver: captured in a fixed area-damage transaction,
/// or called directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerrainDamageEvent {
    pub stable_id: u64,
    pub rx: u16,
    pub ry: u16,
    pub damage: i32,
    pub distance_leptons: i32,
    pub warhead_ref: InternedId,
    /// True when the parent AoE used native binary32 CellSpread <= 0.5.
    /// Terrain cannot arm IC isolation, but an armed transaction skips it.
    pub near_center_ic_isolation_eligible: bool,
    /// The receiver call's `ignore_defenses` argument. Native bridge fallout
    /// forces Object damage, while Terrain's Wood/Immune gate still applies;
    /// an area record never sets it.
    pub ignore_defenses: bool,
    pub damage_writeback: Option<DamageWriteback>,
}
