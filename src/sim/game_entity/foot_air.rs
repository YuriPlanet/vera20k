//! Shared Foot air tracking and Cell AltObject notification authority.
//!
//! AircraftTracker Add4134A0/Remove4135D0/Update4138C0 retain Foot+560,
//! independently of Cell487D70's concrete Foot4E00B0 notification at+564.
//! Original executable controls: tools/spatial_oracle/jumpjet_states.py
//! (`stock_taken_state1_arrival`, `slot_claim_replacement_release`).

#[cfg(test)]
use super::GameEntity;
use crate::sim::occupancy::air_spatial_bucket_index;
use crate::sim::entity_store::{RegionalAddress,RegionKey};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use vera20k_sim_world::sim::game_entity::foot_air_state::NATIVE_NULL_CELL;
use vera20k_sim_world::sim::occupancy_buckets::migrated_air_bucket;

impl Simulation {
    /// Older saves used the entire allocation for air buckets. Re-index only
    /// changed memberships from the retained flight cell, which can differ
    /// from the current position. Keep the original entry order and counter.
    pub(crate) fn restore_air_tracker_buckets(&mut self) {
        let width = self.session.map_width();
        let height = self.session.map_height();
        let entities = &mut self.substrate.entities;
        let changes: Vec<_> = entities
            .airborne_ids()
            .filter_map(|id| {
                let entity = entities.get(id)?;
                let bucket = migrated_air_bucket(
                    entity.air_tracker_cell(),
                    entity.air_spatial_bucket()?,
                    width,
                    height,
                )?;
                Some((id, bucket, entity.air_spatial_enter_order()))
            })
            .collect();
        for (id, bucket, order) in changes {
            entities.set_air_membership(id, Some(bucket), order);
        }
    }

    /// AircraftTracker::Add4134A0 appends the current Cell's bucket and invokes
    /// Foot's virtual+2F8 callback41C160 at4134CA, retaining that Cell in+560.
    /// BeginTakeoff4CF9B9 and Jumpjet State0 call this for an untracked Foot.
    pub fn aircraft_tracker_add(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        id: u64,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        if entity.air_spatial_bucket().is_some() {
            return;
        }
        let cell = (entity.position.rx() as i16, entity.position.ry() as i16);
        let bucket = air_spatial_bucket_index(
            entity.position.rx(),
            entity.position.ry(),
            session.map_width(),
            session.map_height(),
        );
        if substrate.entities.regional_storage_enabled() {
            let plan = substrate.plan_regional_tracker(id, TrackerVisit::Add { cell, bucket })
                .expect("live regional tracker add");
            assert!(substrate.commit_regional_tracker(plan));
            return;
        }
        let order = substrate.next_air_tracker_order.next();
        let entities = &mut substrate.entities;
        entities.get_mut(id).unwrap().retain_air_tracker_cell(cell);
        entities.set_air_membership(id, Some(bucket), order);
    }

    /// AircraftTracker::Update4138C0 invokes41C160 at4138DA before its bucket
    /// comparison41399A. A within-bucket Cell crossing changes+560 while
    /// retaining the vector order; a bucket crossing appends at the new tail.
    pub(crate) fn aircraft_tracker_update_cell(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        id: u64,
        new_cell: (i16, i16),
    ) {
        let bucket = air_spatial_bucket_index(
            new_cell.0 as u16,
            new_cell.1 as u16,
            session.map_width(),
            session.map_height(),
        );
        if substrate.entities.regional_storage_enabled() {
            if let Some(plan) = substrate.plan_regional_tracker(id,
                TrackerVisit::Update { cell: new_cell, bucket }) {
                assert!(substrate.commit_regional_tracker(plan));
            }
            return;
        }
        let Some(entity) = substrate.entities.get_mut(id) else { return; };
        entity.retain_air_tracker_cell(new_cell);
        if entity.air_spatial_bucket() == Some(bucket) {
            return;
        }
        let order = substrate.next_air_tracker_order.next();
        substrate
            .entities
            .set_air_membership(id, Some(bucket), order);
    }
}

/// A short-lived, ordered tracker visit. The shared next-order counter
/// is part of the grant, not a per-region copy or delayed reservation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackerVisit {
    Add { cell: (i16, i16), bucket: u16 },
    Update { cell: (i16, i16), bucket: u16 },
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RegionalTrackerPlan {
    address: RegionalAddress,
    old: ((i16, i16), Option<u16>, u64),
    next_order: u64,
    visit: TrackerVisit,
}

impl ObjectSubstrate {
    fn plan_regional_tracker(&self, id: u64, visit: TrackerVisit) -> Option<RegionalTrackerPlan> {
        let address = self.entities.regional_address(id)?;
        let actor = self.entities.get(id)?;
        if let TrackerVisit::Add { cell, .. } = visit {
            if actor.air_spatial_bucket().is_some()
                || cell != (actor.position.rx() as i16, actor.position.ry() as i16) {
                return None;
            }
        }
        Some(RegionalTrackerPlan {
            address,
            old: (actor.air_tracker_cell(), actor.air_spatial_bucket(), actor.air_spatial_enter_order()),
            next_order: self.next_air_tracker_order.current(),
            visit,
        })
    }

    fn commit_regional_tracker(&mut self, plan: RegionalTrackerPlan) -> bool {
        if self.plan_regional_tracker(plan.address.actor(), plan.visit) != Some(plan) {
            return false;
        }
        let add = matches!(plan.visit, TrackerVisit::Add { .. });
        let remove = matches!(plan.visit, TrackerVisit::Remove);
        let (cell, bucket) = match plan.visit {
            TrackerVisit::Add { cell, bucket } | TrackerVisit::Update { cell, bucket } =>
                (cell, Some(bucket)),
            TrackerVisit::Remove => (NATIVE_NULL_CELL, None),
        };
        let allocate = !remove && (add || plan.old.1 != bucket);
        // Add allocates before the Foot callback. Update allocates after
        // the callback only when membership changes. Remove never allocates.
        let first_order = if add { Some(self.next_air_tracker_order.next()) } else { None };
        assert!(self.entities.set_regional_air_tracker_cell(plan.address, plan.address.region(),
            plan.old, cell));
        if allocate || remove {
            let order = if remove { 0 } else {
                first_order.unwrap_or_else(|| self.next_air_tracker_order.next())
            };
            assert!(self.entities.set_regional_air_tracker_membership(plan.address,
                plan.address.region(), (plan.old.1, plan.old.2), bucket, order));
        }
        self.entities.record_regional_air_tracker(plan.address, cell, add, remove, allocate);
        true
    }
}

/// A strictly synchronous grant: the live native receiver may touch the
/// destination cell, the Foot's cached cell, and at most one previous raw
/// slot. It is not a future flight reservation, and is never sent to a worker.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
struct RegionalAirSlotPlan {
    cell:(i16,i16),
    region:RegionKey,
    held:Option<u64>,
    requested:Option<u64>,
    foot:Option<RegionalAirFoot>,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
struct RegionalAirFoot {
    address:RegionalAddress,
    old:(i16,i16),
    new_cell:(i16,i16),
    clear_previous:Option<RegionKey>,
}

fn clears_previous_air_slot(id:u64,old:(i16,i16),new_cell:(i16,i16),
    holder_after_primary:Option<u64>)->bool {
    old!=NATIVE_NULL_CELL && new_cell!=NATIVE_NULL_CELL
        && holder_after_primary==Some(id)
}

impl crate::sim::world::ObjectSubstrate {
    /// Inspect the actual native recipients without handing out a mutable
    /// actor or modifying a slot. A missing/Structure holder still permits
    /// the original raw-only operation, but never invents a Foot receiver.
    fn plan_regional_air_slot(&self,cell:(i16,i16),requested:Option<u64>)
        ->Option<RegionalAirSlotPlan> {
        let region=self.air_slots.regional_cell_owner(cell)?;
        let held=self.air_slots.holder(cell.0 as u16,cell.1 as u16);
        if requested.is_some_and(|owner|held.is_some_and(|id|id!=owner)) {
            return None;
        }
        let mut foot=None;
        if let Some(id)=requested.or(held)
            && let Some(actor)=self.entities.get(id)
            && !actor.category().is_structure() {
            let address=self.entities.regional_address(id)?;
            let old=actor.air_slot_cell();
            let new_cell=if requested.is_some(){cell}else{NATIVE_NULL_CELL};
            // Claim writes the new slot BEFORE the notification. A
            // repeated same-owner claim therefore clears even an empty
            // remembered cell; this is the native self-clear behavior.
            let holder_after_primary=if requested.is_some() && old==cell {
                requested
            }else{self.air_slots.holder(old.0 as u16,old.1 as u16)};
            let clear_previous=if clears_previous_air_slot(id,old,new_cell,holder_after_primary) {
                Some(self.air_slots.regional_cell_owner(old)?)
            }else{None};
            foot=Some(RegionalAirFoot{address,old,new_cell,clear_previous});
        }
        Some(RegionalAirSlotPlan{cell,region,held,requested,foot})
    }

    /// Consume a still-current complete grant. Re-check every recipient
    /// before any write, including a competing holder or retired epoch.
    /// No arbitrary world receiver runs between these native operations.
    fn commit_regional_air_slot(&mut self,plan:RegionalAirSlotPlan)->bool {
        if self.plan_regional_air_slot(plan.cell,plan.requested)!=Some(plan) {return false;}
        if let Some(owner)=plan.requested {
            assert!(self.air_slots.set_holder_owned(plan.region,plan.cell,plan.held,Some(owner)),
                "preflighted regional air claim");
        }
        if let Some(foot)=plan.foot {
            if let Some(region)=foot.clear_previous {
                assert!(self.air_slots.set_holder_owned(region,foot.old,Some(foot.address.actor()),None),
                    "preflighted regional previous air slot");
            }
            if foot.old!=foot.new_cell {
                assert!(self.entities.set_regional_air_slot_cache(foot.address,foot.address.region(),
                    foot.old,foot.new_cell),"preflighted regional Foot cache");
            }
        }
        if plan.requested.is_none() {
            assert!(self.air_slots.set_holder_owned(plan.region,plan.cell,plan.held,None),
                "preflighted regional air release");
        }
        let previous_clear=plan.foot.is_some_and(|foot|foot.clear_previous.is_some());
        let cross_owner=plan.foot.is_some_and(|foot|
            foot.address.region()!=plan.region
            || foot.clear_previous.is_some_and(|region|region!=foot.address.region()));
        self.entities.record_regional_air_slot(plan.foot.is_some(),
            plan.foot.is_some_and(|foot|foot.old!=foot.new_cell),previous_clear,
            plan.foot.is_some_and(|foot|foot.old==plan.cell && foot.clear_previous.is_some()),
            cross_owner);
        true
    }

    /// AircraftTracker::Remove4135D0 removes membership and invokes41C160 at
    /// 413601 with NativeNull8B3D88. Slot notification+564 is independent.
    pub(crate) fn aircraft_tracker_remove(&mut self, id: u64) {
        if self.entities.regional_storage_enabled() {
            if let Some(plan) = self.plan_regional_tracker(id, TrackerVisit::Remove) {
                assert!(self.commit_regional_tracker(plan));
            }
            return;
        }
        let entities = &mut self.entities;
        if let Some(entity) = entities.get_mut(id) {
            entity.retain_air_tracker_cell(NATIVE_NULL_CELL);
            entities.set_air_membership(id, None, 0);
        }
    }
    /// CellClass::SetAltObject487D70. A foreign claim returns AL0 unchanged.
    /// A successful claim writes Cell+E0 at487DC8, then directly notifies the
    /// Foot at487DD9. Release notifies the prior Foot at487DA5 before clearing
    /// Cell+E0 at487DAA; an empty release performs no notification.
    pub fn set_cell_air_slot(&mut self, cell: (i16, i16), owner: Option<u64>) -> bool {
        if self.entities.regional_storage_enabled() && self.air_slots.regional_summary().is_some() {
            let Some(plan)=self.plan_regional_air_slot(cell,owner) else {return false;};
            return self.commit_regional_air_slot(plan);
        }
        let held = self.air_slots.holder(cell.0 as u16, cell.1 as u16);
        if let Some(owner) = owner {
            if held.is_some_and(|held| held != owner) {
                return false;
            }
            self.air_slots.set_holder(cell, Some(owner));
            self.notify_foot_air_slot(owner, cell);
        } else {
            if let Some(held) = held {
                self.notify_foot_air_slot(held, NATIVE_NULL_CELL);
            }
            self.air_slots.set_holder(cell, None);
        }
        true
    }
    /// Concrete Foot4E00B0, called only for the native Foot flag+14&4.
    /// Native old/new Cells are dwords, including NativeNull(0,0). For a
    /// non-null replacement4E00EC..4E0104 directly clears the old matching
    /// Cell+E0; it does not recurse through Cell487D70. Consequently a
    /// repeated same-owner claim clears its newly written slot and retains+564.
    fn notify_foot_air_slot(&mut self, id: u64, new_cell: (i16, i16)) {
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.category().is_structure() {
            return;
        }
        let old_cell = entity.air_slot_cell();
        if clears_previous_air_slot(id,old_cell,new_cell,
            self.air_slots.holder(old_cell.0 as u16,old_cell.1 as u16)) {
            self.air_slots.set_holder(old_cell, None);
        }
        if new_cell != old_cell {
            self.entities
                .get_mut(id)
                .unwrap()
                .foot_air_mut()
                .occupy_air_slot(new_cell);
        }
    }
    /// Foot destructor's selected cache block4D3632..4D366E, with EBX0 from
    /// original XOR4D3595. If the remembered non-null Cell still holds this
    /// Foot,4D3668 directly clears its+E0. Neither487D70/4E00B0 nor a+564
    /// write occurs. UnInit/Limbo retain this slot until physical destruction.
    /// Native corpus: jumpjet_states.json/unit_uninit_live_slot; this block's
    /// execution does not establish the whole destructor or deferred drain.
    pub(crate) fn clear_foot_air_slot_at_destruction(&mut self, id: u64) {
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.category().is_structure() {
            return;
        }
        let cell = entity.air_slot_cell();
        if cell != NATIVE_NULL_CELL
            && self.air_slots.holder(cell.0 as u16, cell.1 as u16) == Some(id)
        {
            if let Some(region)=self.air_slots.regional_cell_owner(cell) {
                assert!(self.air_slots.set_holder_owned(region,cell,Some(id),None),
                    "current native destruction air slot");
                self.entities.record_regional_air_slot_destruction();
            }else{
                self.air_slots.set_holder(cell, None);
            }
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    fn native_control_world() -> Simulation {
        let mut sim = Simulation::new();
        // A 40 by 40 tracking span plus storage for index zero.
        sim.session.set_map_width_for_test(41);
        sim.session.set_map_height_for_test(41);
        for (id, rx) in [(1, 10), (2, 12)] {
            sim.substrate.entities.insert(GameEntity::test_default(
                id,
                "SHAD",
                "Americans",
                rx,
                10,
            ));
            sim.add_entity_occupancy(id);
        }
        sim.interner = crate::sim::intern::test_interner();
        // The native fixture starts with the foreign Foot already tracked and
        // holding Cell12,10; both independent caches are retained at12,10.
        Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, 2);
        assert!(sim.substrate.set_cell_air_slot((12, 10), Some(2)));
        sim
    }

    /// Executed native r8: stock_taken_state1_arrival, process36/45/55/66/109.
    /// The cache changes within a bucket, a crossing appends behind the foreign
    /// object, and touchdown removes only the actor. No arithmetic golden is
    /// inferred from Rust; Cells and bucket identities are native observations.
    #[test]
    fn native_tracker_crossings_preserve_or_append_vector_order() {
        let mut sim = native_control_world();
        Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, 1);
        let actor_order = sim
            .substrate
            .entities
            .get(1)
            .unwrap()
            .air_spatial_enter_order();
        let foreign_order = sim
            .substrate
            .entities
            .get(2)
            .unwrap()
            .air_spatial_enter_order();
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_spatial_bucket(),
            Some(105)
        );
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().air_spatial_bucket(),
            Some(106)
        );

        Simulation::aircraft_tracker_update_cell(&sim.session, &mut sim.substrate, 1, (11, 10));
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(actor.air_tracker_cell(), (11, 10));
        assert_eq!(actor.air_spatial_enter_order(), actor_order);
        Simulation::aircraft_tracker_update_cell(&sim.session, &mut sim.substrate, 1, (12, 10));
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(actor.air_spatial_bucket(), Some(106));
        assert!(actor.air_spatial_enter_order() > foreign_order);
        let crossed_order = actor.air_spatial_enter_order();
        for cell in [(13, 10), (13, 11)] {
            Simulation::aircraft_tracker_update_cell(&sim.session, &mut sim.substrate, 1, cell);
            let actor = sim.substrate.entities.get(1).unwrap();
            assert_eq!(actor.air_tracker_cell(), cell);
            assert_eq!(actor.air_spatial_enter_order(), crossed_order);
        }
        sim.substrate.aircraft_tracker_remove(1);
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(actor.air_tracker_cell(), NATIVE_NULL_CELL);
        assert_eq!(actor.air_spatial_bucket(), None);
        assert_eq!(actor.air_spatial_enter_order(), 0);
        let foreign = sim.substrate.entities.get(2).unwrap();
        assert_eq!(foreign.air_spatial_bucket(), Some(106));
        assert_eq!(foreign.air_spatial_enter_order(), foreign_order);
    }

    /// Executed native r8: slot_claim_replacement_release. The same-owner
    /// write/notification clears its own raw slot, leaving a non-null+564;
    /// empty release does not manufacture a notification to clear that cache.
    #[test]
    fn native_slot_claim_refusal_replacement_same_owner_and_release() {
        let mut sim = native_control_world();
        Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, 1);
        assert!(!sim.substrate.set_cell_air_slot((12, 10), Some(1)));
        assert_eq!(sim.substrate.air_slots.holder(12, 10), Some(2));
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_slot_cell(),
            NATIVE_NULL_CELL
        );
        assert!(sim.substrate.set_cell_air_slot((10, 10), Some(1)));
        assert!(sim.substrate.set_cell_air_slot((11, 10), Some(1)));
        assert_eq!(sim.substrate.air_slots.holder(10, 10), None);
        assert_eq!(sim.substrate.air_slots.holder(11, 10), Some(1));
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_slot_cell(),
            (11, 10)
        );
        assert!(sim.substrate.set_cell_air_slot((11, 10), Some(1)));
        assert_eq!(sim.substrate.air_slots.holder(11, 10), None);
        assert!(sim.substrate.set_cell_air_slot((11, 10), None));
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_slot_cell(),
            (11, 10)
        );
        assert!(sim.substrate.set_cell_air_slot((12, 10), None));
        assert!(sim.substrate.set_cell_air_slot((12, 10), Some(1)));
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_slot_cell(),
            (12, 10)
        );
        assert!(sim.substrate.set_cell_air_slot((12, 10), None));
        assert_eq!(sim.substrate.air_slots.holder(12, 10), None);
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(actor.air_slot_cell(), NATIVE_NULL_CELL);
        assert_eq!(actor.air_tracker_cell(), (10, 10));
        assert_eq!(actor.air_spatial_bucket(), Some(105));
    }

    /// Actual active-game UnInit followed by the selected original destructor
    /// cache block, recorded in schema2 rather than a Rust-derived golden.
    #[test]
    fn native_uninit_retains_slot_until_destructor_cached_cell_clear() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/jumpjet_states.json",
        ))
        .unwrap();
        let control = native["composed_controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|control| control["name"] == "unit_uninit_live_slot")
            .unwrap();
        let output = &control["output"];
        let after = |label| {
            let step = output["steps"]
                .as_array()
                .unwrap()
                .iter()
                .find(|step| step["label"] == label)
                .unwrap();
            assert_eq!(step["draw_start"], step["draw_end"]);
            &output["boundaries"][step["after"].as_u64().unwrap() as usize]["state"]
        };
        let cell = |value: &serde_json::Value| {
            (
                value[0].as_i64().unwrap() as i16,
                value[1].as_i64().unwrap() as i16,
            )
        };
        let slot = |state: &serde_json::Value, xy: [i16; 2]| {
            state["cells"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["cell"] == serde_json::json!(xy))
                .unwrap()["slot"]
                .as_str()
                .unwrap()
                .to_owned()
        };

        let mut sim = native_control_world();
        Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, 1);
        assert!(sim.substrate.set_cell_air_slot((10, 10), Some(1)));
        sim.uninit(1);
        let retired = after("unit_uninit");
        let (actor, actor_status) = sim.substrate.entities.get_with_status(1).unwrap();
        assert_eq!(actor.air_tracker_cell(), cell(&retired["tracker_cell"]));
        assert_eq!(actor.air_slot_cell(), cell(&retired["slot_cell"]));
        assert_eq!(actor_status.is_object_alive(), retired["alive"] == 1);
        assert_eq!(actor_status.cell_marked(), retired["marked"] == 1);
        assert!(actor_status.in_limbo());
        assert_eq!(sim.substrate.pending_delete.object_ids(), vec![1]);
        assert_eq!(slot(retired, [10, 10]), "0x20000000");
        assert_eq!(sim.substrate.air_slots.holder(10, 10), Some(1));

        sim.substrate.clear_foot_air_slot_at_destruction(1);
        let destroyed = after("foot_destructor_slot_block");
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(actor.air_tracker_cell(), cell(&destroyed["tracker_cell"]));
        assert_eq!(actor.air_slot_cell(), cell(&destroyed["slot_cell"]));
        assert_eq!(slot(destroyed, [10, 10]), "0x0");
        assert_eq!(sim.substrate.air_slots.holder(10, 10), None);
        assert_eq!(slot(destroyed, [12, 10]), "0x28060000");
        assert_eq!(sim.substrate.air_slots.holder(12, 10), Some(2));
        assert_eq!(sim.substrate.pending_delete.object_ids(), vec![1]);
    }

    #[test]
    fn destructor_cached_cell_preserves_a_foreign_holder_and_stale_cache() {
        let mut sim = native_control_world();
        assert!(sim.substrate.set_cell_air_slot((10, 10), Some(1)));
        // Executed same-owner claim leaves the old+564 Cell with an empty E0;
        // another Foot can now claim it while the first keeps that stale Cell.
        assert!(sim.substrate.set_cell_air_slot((10, 10), Some(1)));
        assert!(sim.substrate.set_cell_air_slot((10, 10), Some(2)));
        sim.uninit(1);
        let foreign_before = sim.substrate.entities.get(2).unwrap().air_slot_cell();
        sim.substrate.clear_foot_air_slot_at_destruction(1);
        assert_eq!(sim.substrate.air_slots.holder(10, 10), Some(2));
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_slot_cell(),
            (10, 10)
        );
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().air_slot_cell(),
            foreign_before
        );
    }

    fn install_regional_air_receiver(sim:&mut Simulation,parallel:bool) {
        assert!(sim.substrate.entities.enable_regional_storage(8,parallel));
        assert!(sim.substrate.air_slots.enable_regional_storage(8));
    }

    fn air_receiver_bytes(sim:&Simulation)->(Vec<u8>,Vec<u8>,u64) {
        (crate::util::save_codec::serialize(&sim.substrate.entities).unwrap(),
         crate::util::save_codec::serialize(&sim.substrate.air_slots).unwrap(),
         sim.state_hash())
    }

    #[test]
    fn spatial_air_slot_receiver_native_claim_release_and_destruction() {
        for parallel in [false,true] {
            let mut ordinary=native_control_world();
            let mut regional=native_control_world();
            install_regional_air_receiver(&mut regional,parallel);
            let operations=[
                ((12,10),Some(1),false), // foreign refusal
                ((10,10),Some(1),true),
                ((17,10),Some(1),true), // cross-owner previous clear
                ((17,10),Some(1),true), // same-cell self-clear
                ((17,10),None,true), // empty release retains stale Foot cache
                ((17,10),Some(2),true), // foreign holder after self-clear
                ((17,10),None,true),
                ((25,10),Some(999),true), // native raw-only unknown Foot
                ((25,10),None,true),
                ((0,0),Some(1),true), // native null-cell representation
                ((0,0),None,true),
                ((24,10),Some(2),true),
            ];
            for (index,(cell,owner,accepted)) in operations.into_iter().enumerate() {
                assert_eq!(ordinary.substrate.set_cell_air_slot(cell,owner),accepted);
                assert_eq!(regional.substrate.set_cell_air_slot(cell,owner),accepted);
                assert_eq!(air_receiver_bytes(&ordinary),air_receiver_bytes(&regional),"operation {index}");
                if index==5 {
                    let deps=regional.regional_dependency_snapshot(8);
                    assert_eq!(deps.air_slot_links,1);
                    assert_eq!(deps.air_cache_links,2);
                    assert_eq!(deps.air_cache_mismatches,1);
                    assert!(deps.edges.contains(&((1,1),(2,1))));
                    assert!(!deps.full_frame_eligibility().independent_frame_eligible);
                }
                if index==7 {
                    let deps=regional.regional_dependency_snapshot(8);
                    assert!(deps.unresolved>0);
                }
            }
            ordinary.substrate.clear_foot_air_slot_at_destruction(2);
            regional.substrate.clear_foot_air_slot_at_destruction(2);
            assert_eq!(air_receiver_bytes(&ordinary),air_receiver_bytes(&regional));
            assert_eq!(regional.substrate.entities.get(2).unwrap().air_slot_cell(),(24,10));
            assert_eq!(regional.substrate.air_slots.holder(24,10),None);
            let stats=regional.substrate.entities.regional_air_slot_evidence();
            assert_eq!((stats.commits,stats.previous_clears,stats.same_cell_clears,stats.destruction_clears),
                (11,3,1,1));
            assert!(stats.cross_owner_commits>0);
            eprintln!("spatial_air_slot_receiver parallel={parallel} actual_native_receiver=true evidence={stats:?}");
        }
    }

    #[test]
    fn spatial_air_slot_receiver_stale_grant_refuses_before_writes() {
        let mut sim=native_control_world();
        install_regional_air_receiver(&mut sim,true);
        let stale=sim.substrate.plan_regional_air_slot((17,10),Some(1)).unwrap();
        assert!(sim.substrate.set_cell_air_slot((17,10),Some(2)));
        let bytes=air_receiver_bytes(&sim);
        let stats=sim.substrate.entities.regional_air_slot_evidence();
        assert!(!sim.substrate.commit_regional_air_slot(stale));
        assert!(!sim.substrate.air_slots.set_holder_owned((9,9),(17,10),Some(2),None));
        assert!(!sim.substrate.air_slots.set_holder_owned((2,1),(17,10),Some(1),None));
        assert_eq!(air_receiver_bytes(&sim),bytes);
        assert_eq!(sim.substrate.entities.regional_air_slot_evidence(),stats);

        let stale_epoch=sim.substrate.plan_regional_air_slot((18,10),Some(1)).unwrap();
        sim.substrate.entities.insert(GameEntity::test_default(3,"SHAD","Americans",20,10));
        assert!(!sim.substrate.entities.regional_address_current(stale_epoch.foot.unwrap().address));
        let bytes=air_receiver_bytes(&sim);
        assert!(!sim.substrate.commit_regional_air_slot(stale_epoch));
        assert_eq!(air_receiver_bytes(&sim),bytes);
        assert_eq!(sim.substrate.entities.regional_air_slot_evidence(),stats);
    }
    fn tracker_equal(dense: &Simulation, regional: &Simulation) {
        assert_eq!(air_receiver_bytes(dense), air_receiver_bytes(regional));
        assert_eq!(dense.substrate.next_air_tracker_order.current(),
            regional.substrate.next_air_tracker_order.current());
        assert_eq!(dense.substrate.entities.airborne_ids().collect::<Vec<_>>(),
            regional.substrate.entities.airborne_ids().collect::<Vec<_>>());
    }

    #[test]
    fn spatial_air_tracker_native_order_and_cross_owner_cell() {
        for parallel in [false, true] {
            let mut dense = native_control_world();
            let mut regional = native_control_world();
            install_regional_air_receiver(&mut regional, parallel);
            for sim in [&mut dense, &mut regional] {
                Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, 1);
                // Duplicate native Add is a complete no-op.
                Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, 1);
            }
            tracker_equal(&dense, &regional);
            let start = regional.substrate.entities.get(1).unwrap().air_spatial_enter_order();
            for (index, cell) in [(11,10), (12,10), (25,10), (25,11)].into_iter().enumerate() {
                for sim in [&mut dense, &mut regional] {
                    Simulation::aircraft_tracker_update_cell(&sim.session, &mut sim.substrate, 1, cell);
                }
                tracker_equal(&dense, &regional);
                let order = regional.substrate.entities.get(1).unwrap().air_spatial_enter_order();
                if index == 0 { assert_eq!(order, start); }
                if index == 1 {
                    assert_eq!(regional.substrate.entities.airborne_ids().collect::<Vec<_>>(), vec![2,1]);
                    assert!(order > start);
                }
            }
            for _ in 0..2 {
                for sim in [&mut dense, &mut regional] {
                    sim.substrate.aircraft_tracker_remove(1);
                }
                tracker_equal(&dense, &regional);
            }
            // Update of an untracked Foot appends, even without Add.
            for sim in [&mut dense, &mut regional] {
                Simulation::aircraft_tracker_update_cell(&sim.session, &mut sim.substrate, 1, (12,10));
            }
            tracker_equal(&dense, &regional);
            let stats = regional.substrate.entities.regional_air_tracker_evidence();
            assert_eq!((stats.adds,stats.updates,stats.removes,stats.membership_writes,
                stats.order_allocations,stats.within_bucket_updates),(1,5,2,6,4,2));
            assert_eq!(stats.cross_owner_cell_visits,2);
            // AltObject notification was never a tracker membership write.
            assert_eq!(regional.substrate.air_slots.holder(12,10),Some(2));
            eprintln!("spatial_air_tracker_receiver parallel={parallel} actual_native_visits=true ordered=true evidence={stats:?}");
        }
    }

    #[test]
    fn spatial_air_tracker_stale_counter_cell_and_epoch_refuse() {
        let mut sim = native_control_world();
        install_regional_air_receiver(&mut sim,true);
        let update = |cell: (i16,i16)| TrackerVisit::Update {
            cell, bucket: air_spatial_bucket_index(cell.0 as u16,cell.1 as u16,41,41),
        };
        let stale_order = sim.substrate.plan_regional_tracker(1,update((17,10))).unwrap();
        Simulation::aircraft_tracker_update_cell(&sim.session,&mut sim.substrate,2,(18,10));
        let stale_cell = sim.substrate.plan_regional_tracker(2,update((21,10))).unwrap();
        // Same tracker bucket, but a different retained Cell without a new order.
        let counter = sim.substrate.next_air_tracker_order.current();
        Simulation::aircraft_tracker_update_cell(&sim.session,&mut sim.substrate,2,(19,10));
        assert_eq!(sim.substrate.next_air_tracker_order.current(),counter);
        let before = air_receiver_bytes(&sim);
        let evidence = sim.substrate.entities.regional_air_tracker_evidence();
        let hand_outs = sim.substrate.entities.hand_outs();
        assert!(!sim.substrate.commit_regional_tracker(stale_order));
        assert!(!sim.substrate.commit_regional_tracker(stale_cell));
        let current = sim.substrate.plan_regional_tracker(2,update((21,10))).unwrap();
        assert!(!sim.substrate.entities.set_regional_air_tracker_cell(
            current.address,(9,9),current.old,(21,10)));
        assert_eq!(sim.substrate.entities.hand_outs(),hand_outs);
        assert_eq!(air_receiver_bytes(&sim),before);
        assert_eq!(sim.substrate.next_air_tracker_order.current(),counter);
        assert_eq!(sim.substrate.entities.regional_air_tracker_evidence(),evidence);
        let stale_epoch = sim.substrate.plan_regional_tracker(2,update((21,10))).unwrap();
        sim.substrate.entities.insert(GameEntity::test_default(3,"SHAD","Americans",20,10));
        let before = air_receiver_bytes(&sim);
        assert!(!sim.substrate.commit_regional_tracker(stale_epoch));
        assert_eq!(air_receiver_bytes(&sim),before);
    }

    #[test]
    fn spatial_air_tracker_shared_bucket_observes_physical_owners() {
        let mut sim = native_control_world();
        sim.substrate.entities.insert(GameEntity::test_default(3,"SHAD","Americans",17,10));
        install_regional_air_receiver(&mut sim,false);
        Simulation::aircraft_tracker_update_cell(&sim.session,&mut sim.substrate,3,(12,10));
        assert_eq!(sim.substrate.entities.regional_owner(2),Some((1,1)));
        assert_eq!(sim.substrate.entities.regional_owner(3),Some((2,1)));
        let deps = sim.regional_dependency_snapshot(8);
        assert_eq!(deps.air_tracker_shared_buckets,1);
        assert_eq!(deps.air_tracker_bucket_owner_links,1);
        assert!(deps.edges.contains(&((1,1),(2,1))));
        assert!(!deps.full_frame_eligibility().independent_frame_eligible);
    }

}
