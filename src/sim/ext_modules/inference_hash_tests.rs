//! What the multiplayer checksum adds for a slot's models and inference
//! requests (RFC 0003 section 5).

use vera20k_wasm_ext::{InferRequest, InferState};

use super::inference_bytes;

fn request(ticket: u32, input: Vec<u8>) -> InferRequest {
    InferRequest {
        ticket,
        model: 0,
        rows: 1,
        frame: 7,
        delay_minus_one: 0,
        input,
    }
}

#[test]
fn a_slot_without_packages_or_requests_adds_nothing() {
    let initial = InferState::default();
    assert!(inference_bytes(&[], &initial).is_empty());
    assert!(inference_bytes(&[None, None], &initial).is_empty());
    assert!(!inference_bytes(&[None, Some([5; 32])], &initial).is_empty());
}

#[test]
fn every_part_of_the_state_changes_the_bytes() {
    let models = [Some([5; 32])];
    let state = |next_ticket, pending| InferState {
        next_ticket,
        pending,
    };
    let base = inference_bytes(&models, &InferState::default());
    // Only the next ticket differs, as after a request was taken.
    assert_ne!(base, inference_bytes(&models, &state(2, Vec::new())));
    // Which models are bound, not only their digests.
    assert_ne!(
        inference_bytes(&[Some([5; 32]), None], &InferState::default()),
        inference_bytes(&[None, Some([5; 32])], &InferState::default())
    );
    // Two requests, and one whose input holds the second one's fields.
    let second = request(2, vec![9]);
    let mut delayed = second.clone();
    delayed.delay_minus_one = 59;
    assert_ne!(
        inference_bytes(&models, &state(3, vec![second.clone()])),
        inference_bytes(&models, &state(3, vec![delayed]))
    );
    let mut embedded = vec![1];
    for field in [
        second.ticket,
        second.model,
        second.rows,
        second.frame as u32,
        1,
    ] {
        embedded.extend_from_slice(&field.to_le_bytes());
    }
    embedded.push(9);
    assert_ne!(
        inference_bytes(&models, &state(3, vec![request(1, vec![1]), second])),
        inference_bytes(&models, &state(3, vec![request(1, embedded)]))
    );
}

#[test]
fn saved_requests_keep_distinct_submission_and_due_frames() {
    use crate::util::save_codec;
    let mut first = request(1, vec![1, 2]);
    first.delay_minus_one = 59;
    let mut second = request(2, vec![3, 4]);
    second.frame = 9;
    let state = InferState {
        next_ticket: 3,
        pending: vec![first, second],
    };
    let bytes = save_codec::serialize(&state).unwrap();
    let restored: InferState = save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored, state);
    assert_eq!(restored.pending[0].due(), 67);
    assert_eq!(restored.pending[1].due(), 10);
}

#[test]
fn historical_tickets_resume_on_the_next_frame() {
    use crate::util::save_codec;
    let previous = save_codec::PreviousLayout {
        absent_fields: &[("InferRequest", &["delay_minus_one"])],
        common_absent_fields: &[],
        always_absent_fields: &[],
        absent_fills: &[],
        removed_fields: &[],
        absent_variants: &[],
    };
    let state = InferState {
        next_ticket: 3,
        pending: vec![request(1, vec![4, 5]), request(2, vec![6, 7])],
    };
    let old = save_codec::serialize_previous(&state, &previous).unwrap();
    let mut missing = Vec::new();
    let (restored, rest): (InferState, _) =
        save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
    assert!(rest.is_empty());
    assert_eq!(missing.len(), 2);
    assert_eq!(restored, state);
    assert!(restored.pending.iter().all(|r| r.due() == 8));
}
