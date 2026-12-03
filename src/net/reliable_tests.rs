use super::*;
use std::net::Ipv4Addr;

fn endpoint(last_octet: u8) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, last_octet), 1234)
}

fn timing() -> RetryTiming {
    RetryTiming {
        retry_delta: 30,
        max_retries: u32::MAX,
        timeout: 600,
    }
}

fn connections(config: LanConnectionConfig, peers: &[i32]) -> LanConnections {
    let mut result = LanConnections::new(config, timing());
    for &id in peers {
        result.add_peer(id, endpoint(id as u8)).unwrap();
    }
    result
}

fn frame(kind: u8, seq: u32, data: &[u8]) -> Vec<u8> {
    connection_frame(0xaa04, kind, seq, data)
}

fn native_controls() -> serde_json::Value {
    serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/lan_udp_checksum.json",
    ))
    .unwrap()
}

#[test]
fn lan_start_timing_matches_original_arithmetic_and_conditional_response_reads() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/lan_messages.json",
    ))
    .unwrap();
    for case in corpus["start_timings"].as_array().unwrap() {
        let responses: Vec<_> = case["responses"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap() as u32)
            .collect();
        let mut reads = responses.iter();
        let actual = RetryTiming::lan_start(
            case["host"].as_bool().unwrap(),
            case["completed"].as_bool().unwrap(),
            || *reads.next().expect("unexpected ResponseTime read"),
        );
        let expected = RetryTiming {
            retry_delta: case["retry_delta"].as_u64().unwrap() as u32,
            max_retries: case["max_retries"].as_u64().unwrap() as u32,
            timeout: case["timeout"].as_u64().unwrap() as u32,
        };
        assert_eq!(actual, expected, "{}", case["name"]);
        assert_eq!(
            responses.len() - reads.len(),
            case["reads"].as_u64().unwrap() as usize,
            "{}",
            case["name"]
        );
        assert!(reads.next().is_none(), "{}", case["name"]);
    }
}

#[test]
fn lan_handoff_timings_match_native_outputs_and_ordered_global_reads() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/lan_manager_timing.json",
    ))
    .unwrap();
    for case in corpus["timing"].as_array().unwrap() {
        let observations = case["input_responses"].as_array().unwrap();
        let mut observations = observations.iter();
        let mut read = || {
            observations
                .next()
                .expect("unexpected native response observation")
                .as_u64()
                .unwrap() as u32
        };
        let (private, global) = if case["role"] == "prepare" {
            RetryTiming::lan_gameplay(&mut read)
        } else {
            (
                RetryTiming::lan_start(false, true, &mut read),
                RetryTiming::LAN_GUEST_COMPLETED_GLOBAL,
            )
        };
        let tuple = |timing: RetryTiming| {
            serde_json::json!([timing.retry_delta, timing.max_retries, timing.timeout])
        };
        assert_eq!(tuple(private), case["private"], "{}", case["name"]);
        assert_eq!(tuple(global), case["global_timing"], "{}", case["name"]);
        assert!(
            observations.next().is_none(),
            "{} did not consume every native read",
            case["name"]
        );
    }
}

#[test]
fn response_history_reset_matches_native_clear_preserve_and_empty_controls() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/lan_manager_timing.json",
    ))
    .unwrap();
    for case in corpus["reset"].as_array().unwrap() {
        for (index, &role) in ["global", "private0", "private1"].iter().enumerate() {
            let mut response = ResponseTime::default();
            for elapsed in case["input_samples"][index].as_array().unwrap() {
                response.record(elapsed.as_u64().unwrap() as u32);
            }
            let state = |response: &ResponseTime| [response.total, response.samples, response.mean];
            let expected = |field: &str| {
                std::array::from_fn::<_, 3, _>(|i| case[field][role][i].as_u64().unwrap() as u32)
            };
            assert_eq!(
                state(&response),
                expected("before"),
                "{} {role}",
                case["name"]
            );
            if index == 0 {
                response.reset(true);
            } else {
                response.reset(case["clear"].as_bool().unwrap());
            }
            assert_eq!(
                state(&response),
                expected("after"),
                "{} {role}",
                case["name"]
            );
        }
    }
}

#[test]
fn rolling_checksum_matches_original_udp_send_for_all_tail_lengths() {
    let corpus = native_controls();
    for case in corpus["cases"].as_array().unwrap() {
        let hex = case["payload"].as_str().unwrap();
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|offset| u8::from_str_radix(&hex[offset..offset + 2], 16).unwrap())
            .collect();
        assert_eq!(
            u64::from(udp_checksum(&bytes)),
            case["checksum"].as_u64().unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn unreliable_bypasses_reliable_gap_without_ack_or_deduplication() {
    let mut receiver = connections(LanConnectionConfig::default(), &[1]);
    receiver
        .receive(endpoint(1), &frame(0, 1, b"later move"), &mut |_, _| {})
        .unwrap();
    for _ in 0..2 {
        receiver
            .receive(endpoint(1), &frame(1, 0, b"frame info"), &mut |_, _| {
                panic!("unreliable ACK")
            })
            .unwrap();
        assert_eq!(receiver.pop_received().unwrap().payload, b"frame info");
    }
    assert!(receiver.pop_received().is_none());
    receiver
        .receive(endpoint(1), &frame(0, 0, b"first move"), &mut |_, _| {})
        .unwrap();
    assert_eq!(receiver.pop_received().unwrap().payload, b"first move");
    assert_eq!(receiver.pop_received().unwrap().payload, b"later move");
}

#[test]
fn unreliable_is_sent_once_with_its_own_sequence_counter() {
    let mut sender = connections(LanConnectionConfig::default(), &[1]);
    sender.broadcast(b"move", Delivery::Reliable);
    sender.broadcast(b"frame", Delivery::Unreliable);
    sender.broadcast(b"next frame", Delivery::Unreliable);
    let mut sent = Vec::new();
    sender.service(31, &mut |_, data| sent.push(data.to_vec()));
    assert_eq!(
        sent.iter()
            .map(|data| (data[2], sequence(data)))
            .collect::<Vec<_>>(),
        [(0, 0), (1, 0), (1, 1)]
    );
    sent.clear();
    sender.service(62, &mut |_, data| sent.push(data.to_vec()));
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0][2], 0);
}

#[test]
fn source_identity_and_bad_headers_cannot_reach_delivery() {
    let mut receiver = connections(LanConnectionConfig::default(), &[1]);
    let mut no_ack = |_, _: &[u8]| panic!("rejected input acknowledged");
    assert_eq!(
        receiver.receive(endpoint(2), &frame(0, 0, &[]), &mut no_ack),
        Err(ReceiveError::UnknownPeer(endpoint(2)))
    );
    assert_eq!(
        receiver.receive(endpoint(1), &[0; 13], &mut no_ack),
        Err(ReceiveError::ShortHeader)
    );
    let mut wrong_product = frame(0, 0, &[]);
    wrong_product[0] ^= 1;
    assert!(matches!(
        receiver.receive(endpoint(1), &wrong_product, &mut no_ack),
        Err(ReceiveError::WrongProduct { .. })
    ));
    assert_eq!(
        receiver.receive(endpoint(1), &frame(3, 0, &[]), &mut no_ack),
        Err(ReceiveError::UnknownKind(3))
    );
    assert_eq!(
        receiver.receive(endpoint(1), &frame(0, 0, &[0; 559]), &mut no_ack),
        Err(ReceiveError::PayloadTooLong)
    );
    assert!(receiver.pop_received().is_none());
}
