//! A reinforcement member's side of its arrival: the stores the placement
//! of a TeamType's reinforcements makes on the objects it constructed
//! (CreateMembers `0x0065DD30`, the Chrono placement `0x0065EC30..0x0065F29F`).
//! Which members arrive, where, and the team they fill stay with the team
//! scripts.
//!
//! ## Dependency rules
//! - Part of sim/: each store goes through the object's own owner.

use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::miner::CargoBale;
use crate::sim::mission::MissionId;
use crate::sim::mission::authority::MissionAuthorityError;
use crate::sim::movement::teleport_movement::ChronoWarp;
use crate::sim::world::Simulation;

/// A TeamType's `VeteranLevel=` on a constructed member: 2 is veteran,
/// 3 elite, 0 rookie; any other value leaves the member as constructed.
pub(crate) fn set_reinforcement_veteran_level(entities: &mut EntityStore, member: u64, level: i32) {
    let Some(entity) = entities.get_mut(member) else {
        return;
    };
    match level {
        0 => entity.veterancy.set_rookie(),
        2 => entity.veterancy.set_veteran(),
        3 => entity.veterancy.set_elite(),
        _ => {}
    }
}

/// Marks a constructed carrier so its mission is the only one it takes.
pub(crate) fn mark_mission_only(entities: &mut EntityStore, id: u64) {
    if let Some(entity) = entities.get_mut(id) {
        entity.seldom.mission_only.mark();
    }
}

/// The round a Chrono reinforcement member gives up before its landing
/// search. Panics for a member that was not constructed as a Foot.
pub(crate) fn chrono_reinforcement_spend_ammo(entities: &mut EntityStore, member: u64) {
    entities
        .get_mut(member)
        .expect("constructed member")
        .ammo_mut()
        .expect("concrete Foot constructor retains Ammo")
        .add(-1);
}

/// The placed member's Teleport piggyback, before its Move_To
/// ([`Simulation::teleport_move_to`]). Panics for a member that is not
/// placed.
pub(crate) fn chrono_reinforcement_begin(
    entities: &mut EntityStore,
    binary_frame: u32,
    member: u64,
) {
    entities
        .get_mut(member)
        .expect("placed reinforcement member")
        .locomotor
        .as_mut()
        .expect("a placed Foot has its constructed locomotor")
        .begin_piggyback(LocomotorKind::Teleport, binary_frame);
}

/// Arms the member's warp in to `coord` after its Move_To, with
/// `[General] ChronoReinfDelay=`. Panics unless
/// [`chrono_reinforcement_begin`] ran for it.
pub(crate) fn chrono_reinforcement_arm(
    entities: &mut EntityStore,
    binary_frame: u32,
    member: u64,
    coord: DriveCoord,
    rules: &RuleSet,
) {
    let entity = entities
        .get_mut(member)
        .expect("placed reinforcement member");
    entity
        .locomotor
        .as_mut()
        .expect("a placed Foot has its constructed locomotor")
        .teleport_runtime_mut()
        .expect("begin_piggyback installed the Teleport locomotor")
        .arm_chrono(ChronoWarp::reinforcement(coord, binary_frame));
    entity
        .seldom
        .chrono_warp_delay
        .store(rules.general.chrono_reinf_delay);
}

/// `0x0065F29F`: publishes pending state 3 on the member's armed warp,
/// after its Mark(0) and before it commences. Panics unless
/// [`chrono_reinforcement_arm`] ran for it.
pub(crate) fn chrono_reinforcement_publish(entities: &mut EntityStore, member: u64) {
    entities
        .get_mut(member)
        .expect("placed reinforcement member")
        .locomotor
        .as_mut()
        .expect("a placed Foot has its constructed locomotor")
        .teleport_runtime_mut()
        .expect("begin_piggyback installed the Teleport locomotor")
        .chrono_mut()
        .expect("arm_chrono armed the reinforcement warp")
        .set_pending_state(3);
}

/// The stores above, and the mission and storage owners' own, for code that
/// holds the whole world.
impl Simulation {
    /// [`crate::sim::world::ObjectSubstrate::mission_assign_exact`] over this
    /// world.
    pub fn mission_assign_exact(
        &mut self,
        receiver: u64,
        requested: MissionId,
        now: u32,
    ) -> Result<(), MissionAuthorityError> {
        self.substrate.mission_assign_exact(receiver, requested, now)
    }

    /// [`crate::sim::world::ObjectSubstrate::mission_commence_exact`] over
    /// this world.
    pub fn mission_commence_exact(
        &mut self,
        receiver: u64,
        now: u32,
    ) -> Result<bool, MissionAuthorityError> {
        self.substrate.mission_commence_exact(receiver, now)
    }

    /// StorageClass::AddAmount (`0x006C9690`) for a constructed member: the
    /// Full reinforcement fill (CreateMembers `0x0065DE7B`).
    pub fn add_storage_bales(&mut self, id: u64, bale: CargoBale, amount: u16) {
        self.substrate.add_storage_bales(id, bale, amount)
    }

    /// [`set_reinforcement_veteran_level`] over this world.
    pub fn set_reinforcement_veteran_level(&mut self, member: u64, level: i32) {
        set_reinforcement_veteran_level(&mut self.substrate.entities, member, level)
    }

    /// [`mark_mission_only`] over this world.
    pub fn mark_mission_only(&mut self, id: u64) {
        mark_mission_only(&mut self.substrate.entities, id)
    }

    /// [`chrono_reinforcement_spend_ammo`] over this world.
    pub fn chrono_reinforcement_spend_ammo(&mut self, member: u64) {
        chrono_reinforcement_spend_ammo(&mut self.substrate.entities, member)
    }

    /// [`chrono_reinforcement_begin`] over this world.
    pub fn chrono_reinforcement_begin(&mut self, member: u64) {
        chrono_reinforcement_begin(
            &mut self.substrate.entities,
            self.session.binary_frame(),
            member,
        )
    }

    /// [`chrono_reinforcement_arm`] over this world.
    pub fn chrono_reinforcement_arm(&mut self, member: u64, coord: DriveCoord, rules: &RuleSet) {
        chrono_reinforcement_arm(
            &mut self.substrate.entities,
            self.session.binary_frame(),
            member,
            coord,
            rules,
        )
    }

    /// [`chrono_reinforcement_publish`] over this world.
    pub fn chrono_reinforcement_publish(&mut self, member: u64) {
        chrono_reinforcement_publish(&mut self.substrate.entities, member)
    }
}
