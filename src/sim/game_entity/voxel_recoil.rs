//! History of the Techno turret/barrel recoil (+3D8/+3F8), copied from
//! type controls by InitManagers6F4277..6F42E3, armed after successful
//! FireAt6FF0B7, and advanced before ChargeTurret by Techno
//! AI6FA4D1..6FA4FB.
//!
//! Recoil changes drawing only: no RNG, clock timer, detach, targeting or
//! shot coordinate consumer. It is saved for visual continuity and
//! excluded from simulation hashes, as is the neighboring turret
//! animation frame. Use f32 presentation arithmetic; stock 8/3 travel
//! differs from native x87 chop by at most 0.00002 model units in the
//! pinned histories (recoil.json). State and countdown transitions
//! match exactly. No gameplay math reads these values.
//!
//! Ownership moved from `Attachments.voxel_recoil` to the slot-aligned
//! `Columns.voxel_recoil` in `entity_store::voxel_recoil` (E02): the
//! state type lives in `voxel_recoil_state`, construction stages the
//! value through `install_techno_components` into `put`, and the store
//! owns fire/Phobos/update. The six `GameEntity` methods formerly here
//! were deleted with that move.
