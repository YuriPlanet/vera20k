//! State that `game_entity::foot_air` owns.

/// Saved native Foot Cells and the ordered airborne-vector projection.
/// Bucket and order retain their serialized names and constructor values;
/// the entity store keeps the tracked entities in enter order beside them
/// (`EntityStore::airborne`), so they change only through the store.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FootAirState {
    air_spatial_bucket: Option<u16>,
    air_spatial_enter_order: u64,
    air_tracker_cell: (i16, i16),
    air_slot_cell: (i16, i16),
    /// Native FootClass `LastMapCoords`: the cell the Foot was last placed in.
    /// Phobos `CreateUnit=` writes it for a Jumpjet child
    /// (`Ext/TechnoType/Body.cpp:687`); readers compare it with the current
    /// map cell (alpha-image redraw, parasite miss recovery).
    #[serde(default)]
    last_map_coords: Option<(i16, i16)>,
}

impl FootAirState {
    /// `air_spatial_enter_order`.
    pub fn air_spatial_enter_order(&self) -> u64 {
        self.air_spatial_enter_order
    }

    /// `air_spatial_bucket`.
    pub fn air_spatial_bucket(&self) -> Option<u16> {
        self.air_spatial_bucket
    }

    /// `air_slot_cell`.
    pub fn air_slot_cell(&self) -> (i16, i16) {
        self.air_slot_cell
    }

    /// `air_tracker_cell`.
    pub fn air_tracker_cell(&self) -> (i16, i16) {
        self.air_tracker_cell
    }

    /// The entity store's airborne-vector projection: its bucket and enter
    /// order.
    pub fn track_airborne(&mut self, bucket: Option<u16>, enter_order: u64) {
        self.air_spatial_bucket = bucket;
        self.air_spatial_enter_order = enter_order;
    }

    /// Owner virtual+2F8 receiver41C160 retains its Cell (`+0x560`).
    pub fn retain_tracker_cell(&mut self, cell: (i16, i16)) {
        self.air_tracker_cell = cell;
    }

    /// The air slot Cell this object holds.
    pub fn occupy_air_slot(&mut self, cell: (i16, i16)) {
        self.air_slot_cell = cell;
    }

    /// FootClass `LastMapCoords`, when a placement has recorded it.
    pub fn last_map_coords(&self) -> Option<(i16, i16)> {
        self.last_map_coords
    }

    /// Records the Foot's `LastMapCoords` cell.
    pub fn set_last_map_coords(&mut self, cell: (i16, i16)) {
        self.last_map_coords = Some(cell);
    }

    pub fn new(stable_id: u64) -> Self {
        Self {
            air_spatial_enter_order: stable_id,
            ..Self::default()
        }
    }
}

pub const NATIVE_NULL_CELL: (i16, i16) = (0, 0);
