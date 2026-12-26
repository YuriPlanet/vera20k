//! A small seat-filtered detached observation, not a cloned Simulation.
//! A simulation owner captures it at a safe point and may pass an Arc to
//! a reader. The reader never acquires a world lock or holds world pointers.
//! The synchronous guest import serializes one capture into guest memory.

use std::sync::Arc;
use vera20k_wasm_ext::{Invalid, Status, property_id};
use vera20k_wasm_ext_abi::snapshot_v1 as wire;

use super::{house_ref, standard_reads::StandardSeatView};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

/// A zero value with Ok is distinct from refused, gone or unsupported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObservationValue {
    pub value: i64,
    pub status: Status,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectObservation {
    pub reference: i64,
    pub fields: [ObservationValue; wire::OBJECT_FIELDS.len()],
}

/// Detached observation. Private fields prevent mutation of a published
/// image except by replacing it with a newly captured image.
#[derive(Debug, PartialEq, Eq)]
pub struct SeatSnapshot {
    frame: u32,
    seat: i64,
    house: [ObservationValue; wire::HOUSE_FIELDS.len()],
    objects: Vec<ObjectObservation>,
    // Optional owner-local intent view, not part of snapshot_v1 encoding.
    intent_bytes:Option<Vec<u8>>,
    grant_generation:u64,
    bridge_extra:Option<Vec<u8>>,
}

impl SeatSnapshot {
    pub fn frame(&self) -> u32 { self.frame }
    pub(super) fn grant_generation(&self)->u64 { self.grant_generation }
    pub(super) fn intent_bytes(&self)->Option<&[u8]> { self.intent_bytes.as_deref() }
    /// Only the simulation owner, before publishing the Arc.
    pub(super) fn attach_intents(image:&mut Arc<Self>,generation:u64,bytes:Vec<u8>)->Result<(),Invalid> {
        let image=Arc::get_mut(image).ok_or_else(||Invalid("intent image already shared".into()))?;
        if generation==0 || bytes.len()>vera20k_wasm_ext_abi::copilot_intents_v1::MAX_BYTES {
            return Err(Invalid("invalid Copilot intent image".into()));
        }
        image.grant_generation=generation;
        image.intent_bytes=Some(bytes);
        Ok(())
    }
    /// Optional explicit cheat view. Only owner creates it, and only before
    /// publishing this image. Never changes standard snapshot encoding.
    pub(super) fn bridge_extra(&self)->Option<&[u8]> {self.bridge_extra.as_deref()}
    pub(super) fn attach_bridge_extra(image:&mut Arc<Self>,sim:&Simulation)->Result<(),Invalid> {
        let image=Arc::get_mut(image).ok_or_else(||Invalid("bridge image already shared".into()))?;
        // Hidden active entity ID and cell only, no actual owner/type/private
        // attributes or hidden projectiles. Bounded, sorted, never truncated.
        let mut rows=Vec::new();
        for (id,entity,status) in sim.entities().iter_with_status() {
            if status.is_active() && image.object(id as i64).is_none() {
                if rows.len()==4096 {return Ok(());} // unavailable, not partial
                rows.push((id,entity.position.rx(),entity.position.ry()));
            }
        }
        rows.sort_unstable_by_key(|row|row.0);
        let mut bytes=Vec::with_capacity(8+12*rows.len());
        bytes.extend(1u32.to_le_bytes());
        bytes.extend((rows.len() as u32).to_le_bytes());
        for (id,x,y) in rows {bytes.extend(id.to_le_bytes());bytes.extend(x.to_le_bytes());bytes.extend(y.to_le_bytes());}
        image.bridge_extra=Some(bytes);
        Ok(())
    }
    pub fn seat(&self) -> i64 { self.seat }
    pub fn house_fields(&self) -> &[ObservationValue; wire::HOUSE_FIELDS.len()] { &self.house }
    pub fn objects(&self) -> &[ObjectObservation] { &self.objects }
    pub fn object(&self, reference: i64) -> Option<&ObjectObservation> {
        self.objects.binary_search_by_key(&reference, |row| row.reference)
            .ok().map(|index| &self.objects[index])
    }
    /// Offset paging on this exact image, not a live-world cursor.
    pub fn page(&self, offset: usize, capacity: usize) -> Option<&[ObjectObservation]> {
        let rows = self.objects.get(offset..)?;
        Some(&rows[..rows.len().min(capacity)])
    }
    /// Bytes owned by the detached rows (not total RSS or allocator overhead).
    pub fn retained_row_bytes(&self) -> usize {
        self.objects.capacity() * std::mem::size_of::<ObjectObservation>()
    }
    pub fn wire_bytes(&self) -> usize {
        wire::HEADER_BYTES + self.objects.len() * wire::ROW_BYTES
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.wire_bytes());
        bytes.extend_from_slice(&wire::VERSION.to_le_bytes());
        bytes.extend_from_slice(&self.frame.to_le_bytes());
        bytes.extend_from_slice(&self.seat.to_le_bytes());
        bytes.extend_from_slice(&(self.objects.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let append = |bytes: &mut Vec<u8>, value: &ObservationValue| {
            bytes.extend_from_slice(&value.value.to_le_bytes());
            bytes.extend_from_slice(&(value.status as i32).to_le_bytes());
        };
        for value in &self.house { append(&mut bytes, value); }
        for row in &self.objects {
            bytes.extend_from_slice(&row.reference.to_le_bytes());
            for value in &row.fields { append(&mut bytes, value); }
        }
        debug_assert_eq!(bytes.len(), self.wire_bytes());
        bytes
    }
}

fn values<const N: usize>(
    view: &StandardSeatView<'_>,
    reference: i64,
    props: &[i32; N],
) -> Result<[ObservationValue; N], Invalid> {
    let mut fields = [ObservationValue { value: 0, status: Status::Unsupported }; N];
    for (field, &prop) in fields.iter_mut().zip(props) {
        let (value, status) = view.get(reference, prop)?;
        *field = ObservationValue { value: if status == Status::Ok { value } else { 0 }, status };
    }
    Ok(fields)
}

fn property_ids<const N: usize>(names: [&str; N]) -> Result<[i32; N], Invalid> {
    let mut ids = [0; N];
    for (id, name) in ids.iter_mut().zip(names) {
        *id = property_id(name).ok_or_else(|| Invalid(format!("snapshot v1 property {name} missing")))?;
    }
    Ok(ids)
}

/// Trusted simulation-owner entry. A guest never supplies `seat`; the
/// host selects it from its authenticated ModuleSource. Calling native code
/// must similarly use its trusted controller assignment. No raw world data
/// leaves this function. Future async publication must also revoke access
/// on grant changes; historical images cannot be retroactively rewritten.
pub fn capture_standard_snapshot(
    sim: &Simulation,
    rules: &RuleSet,
    seat: u8,
) -> Result<Result<Arc<SeatSnapshot>, Status>, Invalid> {
    let claims = sim.ext_modules().claims();
    if !claims.bot_policy_of_seat(seat).is_some_and(
        crate::skirmish_launch::BotSeatPolicy::is_standard_player,
    ) {
        return Ok(Err(Status::Unsupported));
    }
    let Some(index) = claims.bot_house(seat) else { return Ok(Err(Status::Gone)); };
    capture_house_snapshot(sim, rules, index)
}

/// Internal owner-only projection. Bot callers authenticate through claims;
/// player proxies authenticate their local native input source first.
pub(super) fn capture_house_snapshot(
    sim: &Simulation,
    rules: &RuleSet,
    index: usize,
) -> Result<Result<Arc<SeatSnapshot>, Status>, Invalid> {
    let Some(view) = StandardSeatView::new(sim, rules, index) else { return Ok(Err(Status::Gone)); };
    let seat = house_ref(index);
    let house = values(&view, seat, &property_ids(wire::HOUSE_FIELDS)?)?;
    let props = property_ids(wire::OBJECT_FIELDS)?;
    let mut objects = Vec::new();
    // No count, cursor or capacity is derived from hidden candidates.
    for (id, _, _) in sim.entities().iter_with_status() {
        let reference = id as i64;
        if !view.sees_object(reference) { continue; }
        if objects.len() == wire::MAX_VISIBLE_ROWS { return Ok(Err(Status::Refused)); }
        objects.push(ObjectObservation { reference, fields: values(&view, reference, &props)? });
    }
    // Stable order regardless of underlying store layout.
    objects.sort_unstable_by_key(|row| row.reference);
    Ok(Ok(Arc::new(SeatSnapshot { frame: sim.session().binary_frame(), seat, house, objects, intent_bytes:None, grant_generation:0, bridge_extra:None })))
}
