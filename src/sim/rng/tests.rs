use super::MainRng;
use super::SimRng;

/// `same_state_as` answers as comparing [`SimRng::state`] does: alike
/// streams, a draw, the disabled byte, a cursor or a table word apart,
/// no turn against a running one, and two turns' generators.
#[test]
fn same_state_as_answers_as_comparing_state() {
    let base = || {
        let mut rng = SimRng::new(0x5EED);
        for _ in 0..40 {
            let _ = rng.next_u32();
        }
        rng
    };
    let same = |a: &SimRng, b: &SimRng| {
        let hashed = a.state() == b.state();
        assert_eq!(a.same_state_as(b), hashed);
        assert_eq!(b.same_state_as(a), hashed);
        hashed
    };
    let plain = base();
    assert!(same(&plain, &base()));
    let mut drawn = base();
    let _ = drawn.next_u32();
    assert!(!same(&plain, &drawn));
    let mut disabled = base();
    disabled.disabled = 1;
    assert!(!same(&plain, &disabled));
    let mut cursor = base();
    cursor.index_b = cursor.index_b.wrapping_add(1);
    assert!(!same(&plain, &cursor));
    let mut table = base();
    table.state[7] ^= 1;
    assert!(!same(&plain, &table));

    let mut keyed = base();
    keyed.begin_turn_streams(3);
    let mut twin = keyed.clone();
    assert!(same(&keyed, &twin));
    keyed.enter_turn(11);
    assert!(!same(&keyed, &twin), "a running turn against none");
    twin.enter_turn(11);
    assert!(same(&keyed, &twin), "one object's turn");
    let _ = keyed.next_u32();
    assert!(!same(&keyed, &twin), "a turn that drew");
    let _ = twin.next_u32();
    assert!(same(&keyed, &twin));
    twin.leave_turn(11);
    twin.enter_turn(12);
    assert!(!same(&keyed, &twin), "two objects' turns");
    twin.leave_turn(12);
    twin.enter_turn_phase(11, 1);
    assert!(!same(&keyed, &twin), "one object's turn in another phase");
}

#[test]
fn retained_mapgen_transport_preserves_all_logical_fields() {
    for disabled in [0, 7] {
        let mut resident = SimRng::new(0xC041_52FC);
        for _ in 0..353 {
            let _ = resident.next_u32();
        }
        resident.disabled = disabled;
        let before = resident.logical_state();
        let mut resumed = SimRng::from_mapgen_continuation(resident.mapgen_continuation());

        assert_eq!(resumed.logical_state(), before);
        assert_eq!(resident.logical_state(), before, "snapshot cannot draw");
        assert_eq!(resumed.next_u32(), resident.next_u32());
        assert_eq!(resumed.logical_state(), resident.logical_state());
    }
}

#[test]
fn cloned_main_capabilities_interleave_callback_and_owner_draws() {
    let owner = MainRng::new(1);
    let local = owner.draws();
    let callback = local.clone();
    let (requests, pending) = std::sync::mpsc::sync_channel::<()>(0);
    let (answers, completed) = std::sync::mpsc::sync_channel(0);
    let worker = std::thread::spawn(move || {
        while pending.recv().is_ok() {
            answers
                .send((callback.next_u32(), callback.ranged(0, 4)))
                .unwrap();
        }
    });
    let mut reference = SimRng::new(1);
    for _ in 0..32 {
        let frozen = owner.logical_state();
        let before = reference.logical_state();
        assert_eq!(owner.next_u32(), reference.next_u32());
        requests.send(()).unwrap();
        let (raw, ranged) = completed.recv().unwrap();
        assert_eq!(raw, reference.next_u32());
        assert_eq!(ranged, reference.next_range_i32_inclusive(0, 4));
        assert_eq!(local.next_u32(), reference.next_u32());
        assert_eq!(owner.logical_state(), reference.logical_state());
        assert_eq!(
            frozen, before,
            "owned evidence survives later callback draws"
        );
    }
    drop(requests);
    worker.join().unwrap();
}

#[test]
fn high_two_bits_match_original_mapgen_range_and_all_retained_words() {
    fn retained(hex: &str) -> SimRng {
        let bytes: Vec<_> = hex
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(bytes.len(), 0x3f4);
        let word = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        SimRng {
            disabled: bytes[0],
            index_a: word(4) as i32,
            index_b: word(8) as i32,
            state: std::array::from_fn(|i| word(12 + i * 4)),
            turns: Default::default(),
        }
    }
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/mapgen_range.json",
    ))
    .unwrap();
    let mut compared = 0;
    for row in corpus["cases"].as_array().unwrap() {
        for call in row["calls"].as_array().unwrap() {
            // The generic native helper's other ranges and disturbed
            // incoming precision/rounding are deliberate negative controls,
            // outside the operation exposed by this Rust API.
            if call["low"] != 0
                || call["high"] != 3
                || call["before_control"]["fpcw"].as_u64().unwrap() & 0xf00 != 0xe00
            {
                continue;
            }
            let mut rng = retained(call["before_state_hex"].as_str().unwrap());
            let after = retained(call["after_state_hex"].as_str().unwrap());
            assert_eq!(
                u64::from(rng.next_high_two_bits()),
                call["result"].as_u64().unwrap(),
                "{}",
                row["input"]["name"]
            );
            assert_eq!(
                rng.logical_state(),
                after.logical_state(),
                "{}",
                row["input"]["name"]
            );
            assert_eq!(call["raw_draw_count"], 1);
            assert_eq!(call["state_advance_count"], u64::from(rng.disabled == 0));
            compared += 1;
        }
    }
    assert_eq!(compared, 72, "all startup-mode bridge range requests");
}

#[test]
fn seed_zero_logical_state_matches_native_fixture_edges() {
    let state = SimRng::new(0).logical_state();
    assert_eq!(
        &state.words[..4],
        &[0xAD2E_AA18, 0x6670_51BB, 0xBEB8_385D, 0x1293_A6D6]
    );
    assert_eq!(
        &state.words[246..],
        &[0x62FD_BE0F, 0x2034_06B3, 0xAD5E_A053, 0xD72E_1536]
    );
}

#[test]
fn test_gamemd_raw_sequence_seed_one() {
    let mut rng = SimRng::new(1);
    assert_eq!(rng.next_u32(), 0x78B7_6ED5);
    assert_eq!(rng.next_u32(), 0x275D_74AE);
    assert_eq!(rng.next_u32(), 0xDA63_B931);
}

#[test]
fn raw_modulo_zero_n_returns_zero_and_consumes_no_draw() {
    // n == 0 guard: both helpers return 0 without advancing the cursor
    // (callers guard with .max(1); the helper must not divide-by-zero).
    let mut rng = SimRng::new(1);
    let before = rng.state();
    assert_eq!(rng.next_raw_abs_modulo(0), 0);
    assert_eq!(rng.next_raw_modulo_signed(0), 0);
    assert_eq!(rng.state(), before);
}

/// Original Random65C780 / RandomRanged65C7E0 histories execute raw and
/// signed ranged calls across rejection and cursor-wrap boundaries.
#[test]
fn ranged_and_raw_calls_match_native_values_draws_and_complete_state() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/rmg_oracle/vectors/rng.json",
    ))
    .unwrap();
    let mut compared = 0;
    for history in native["ranged_cases"].as_array().unwrap() {
        let label = history["id"].as_str().unwrap();
        let mut random = SimRng::new(history["seed"].as_u64().unwrap());
        for _ in 0..history["advance_raw"].as_u64().unwrap() {
            let _ = random.next_u32();
        }
        assert_eq!(
            random.native_state_hex(),
            history["initial_state_hex"].as_str().unwrap(),
            "{label}"
        );
        for (index, step) in history["steps"].as_array().unwrap().iter().enumerate() {
            assert_eq!(
                random.native_state_hex(),
                step["before_state_hex"].as_str().unwrap(),
                "{label}/{index}"
            );
            let (actual, trace) = super::trace_draws(|| match step["kind"].as_str().unwrap() {
                "raw" => i64::from(random.next_u32()),
                "ranged" => i64::from(random.next_range_i32_inclusive(
                    step["low"].as_i64().unwrap() as i32,
                    step["high"].as_i64().unwrap() as i32,
                )),
                kind => panic!("unhandled native draw {kind}"),
            });
            assert_eq!(actual, step["result"].as_i64().unwrap(), "{label}/{index}");
            assert_eq!(
                trace.len() as u64,
                step["raw_draw_count"].as_u64().unwrap(),
                "trace {label}/{index}"
            );
            assert_eq!(
                trace
                    .iter()
                    .map(|draw| draw["value"].clone())
                    .collect::<Vec<_>>(),
                *step["raw_draws"].as_array().unwrap(),
                "raw trace {label}/{index}",
            );
            assert_eq!(
                random.native_state_hex(),
                step["after_state_hex"].as_str().unwrap(),
                "{label}/{index}"
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 98);
}

/// The table as it was saved while it was a `Vec<u32>`, under the same
/// serde names, so its bytes, traced layout and hash are the old ones.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename = "SimRng")]
struct VecTableRng {
    disabled: u8,
    index_a: i32,
    index_b: i32,
    state: Vec<u32>,
}

#[test]
fn the_inline_table_keeps_the_vec_bytes_layout_and_hash() {
    use crate::util::save_codec;
    use std::hash::Hasher;

    let mut rng = SimRng::new(0x5EED);
    for _ in 0..77 {
        rng.next_u32();
    }
    let old = VecTableRng {
        disabled: rng.disabled,
        index_a: rng.index_a,
        index_b: rng.index_b,
        state: rng.state.to_vec(),
    };
    let old_bytes = save_codec::serialize(&old).unwrap();
    assert_eq!(save_codec::serialize(&rng).unwrap(), old_bytes);
    let loaded: SimRng = save_codec::deserialize(&old_bytes).unwrap();
    assert_eq!(loaded.logical_state(), rng.logical_state());
    assert_eq!(
        save_codec::layout::describe::<SimRng>().unwrap(),
        save_codec::layout::describe::<VecTableRng>().unwrap()
    );

    let mut new_hash = std::collections::hash_map::DefaultHasher::new();
    rng.hash_state(&mut new_hash);
    let mut old_hash = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&old.disabled, &mut old_hash);
    std::hash::Hash::hash(&old.index_a, &mut old_hash);
    std::hash::Hash::hash(&old.index_b, &mut old_hash);
    std::hash::Hash::hash(&old.state, &mut old_hash);
    assert_eq!(new_hash.finish(), old_hash.finish());
}

/// Object 42's and 43's first words in the pass of frame 7 whose table
/// draw is `0x12345678`: Vigna's reference `splitmix64.c` `next()` from
/// `0x0000000712345678 ^ id`, each output's high half.
const TURN_42: [u32; 4] = [0x06bb_4e99, 0x418a_7724, 0x2ebb_1fb7, 0x680b_647a];
const TURN_43: [u32; 4] = [0xd00a_e455, 0xbba2_2da9, 0xf625_cf44, 0x91a8_58a7];

/// A turn draws SplitMix64 from the pass's key and its object's id alone:
/// another table that gives the pass the same word and frame gives the
/// turn the same words, entering again starts them again, and the table
/// draws on after the turns as if they had drawn nothing.
#[test]
fn a_turn_draws_its_own_stream_from_the_pass_key_and_its_object() {
    let turn = |rng: &mut SimRng, object| {
        rng.enter_turn(object);
        let words: Vec<u32> = (0..4).map(|_| rng.next_u32()).collect();
        rng.leave_turn(object);
        words
    };
    let mut rng = SimRng::with_next_draws_for_test(&[0x1234_5678, 0xAAAA_0001, 0xAAAA_0002]);
    rng.begin_turn_streams(7);
    assert_eq!(turn(&mut rng, 42), TURN_42);
    assert_eq!(turn(&mut rng, 43), TURN_43);
    assert_eq!(turn(&mut rng, 42), TURN_42);
    assert_eq!(rng.next_u32(), 0xAAAA_0001, "a draw outside a turn");
    rng.end_turn_streams();
    assert_eq!(rng.next_u32(), 0xAAAA_0002);

    let mut other = SimRng::with_next_draws_for_test(&[5, 6, 0x1234_5678]);
    let _ = (other.next_u32(), other.next_u32());
    other.begin_turn_streams(7);
    assert_eq!(turn(&mut other, 43), TURN_43);
}
