use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};

use serde_json::{Value, json};

use super::http::CheatRpcServer;
use super::protocol::*;
use crate::app::cheat_panel::CheatPanelAction;
use crate::sim::skirmish_cheats::MAX_SPAWN_COUNT;

fn addr() -> SocketAddr {
    "127.0.0.1:0".parse().unwrap()
}

#[test]
fn parses_well_formed_jsonrpc_request() {
    let request =
        br#"{"jsonrpc":"2.0","id":7,"method":"cheat.add_credits","params":{"amount":5000}}"#;
    let (id, method, params) = parse_request(request).unwrap();
    assert!(matches!(id, RpcId::Number(7)));
    assert_eq!(method, RpcMethod::CheatAddCredits);
    assert_eq!(params["amount"], 5000);
}

#[test]
fn rejects_malformed_and_unknown_requests() {
    assert_eq!(parse_request(b"{not json").unwrap_err().code, PARSE_ERROR);
    assert_eq!(
        parse_request(br#"{"jsonrpc":"1.0","id":1,"method":"rpc.capabilities"}"#)
            .unwrap_err()
            .code,
        INVALID_REQUEST
    );
    assert_eq!(
        parse_request(br#"{"jsonrpc":"2.0","id":1,"method":"nope"}"#)
            .unwrap_err()
            .code,
        METHOD_NOT_FOUND
    );
    assert_eq!(
        parse_request(br#"{"jsonrpc":"2.0","id":1,"method":"rpc.capabilities","params":[]}"#)
            .unwrap_err()
            .code,
        INVALID_PARAMS
    );
}

#[test]
fn formats_result_and_error_responses() {
    let id = RpcId::String("abc".into());
    let ok: Value = serde_json::from_str(&format_response(&id, Ok(json!({"tick": 42})))).unwrap();
    assert_eq!(ok["jsonrpc"], "2.0");
    assert_eq!(ok["id"], "abc");
    assert_eq!(ok["result"]["tick"], 42);
    let err: Value = serde_json::from_str(&format_response(
        &RpcId::Null,
        Err(RpcError::new(SERVER_ERROR, "denied")),
    ))
    .unwrap();
    assert_eq!(err["error"]["code"], SERVER_ERROR);
    assert_eq!(err["error"]["message"], "denied");
}

#[test]
fn translates_write_methods_to_panel_actions() {
    match translate_action(RpcMethod::CheatAddCredits, &json!({"amount": 2500})).unwrap() {
        CheatPanelAction::AddCredits(amount) => assert_eq!(amount, 2500),
        other => panic!("unexpected action: {other:?}"),
    }
    match translate_action(
        RpcMethod::CheatSpawn,
        &json!({"type_id": "GAPOWR", "count": 4}),
    )
    .unwrap()
    {
        CheatPanelAction::SpawnAtBase { type_id, count, .. } => {
            assert_eq!(type_id, "GAPOWR");
            assert_eq!(count, 4);
        }
        other => panic!("unexpected action: {other:?}"),
    }
    assert!(
        translate_action(
            RpcMethod::CheatSpawn,
            &json!({"type_id": "GAPOWR", "count": 0}),
        )
        .is_err()
    );
    assert_eq!(
        spawn_cell(&json!({"x": 10})).unwrap_err().code,
        INVALID_PARAMS
    );
    assert_eq!(
        spawn_cell(&json!({"x": 10, "y": 20})).unwrap(),
        Some((10, 20))
    );
    assert_eq!(
        translate_action(
            RpcMethod::CheatSetFlag,
            &json!({"toggle": "infinite_money", "on": "yes"}),
        )
        .unwrap_err()
        .code,
        INVALID_PARAMS
    );
    let capabilities = RpcMethod::capabilities();
    let spawn = capabilities["methods"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "cheat.spawn")
        .unwrap();
    assert_eq!(spawn["params"]["count"], format!("1..={MAX_SPAWN_COUNT}"));
}

#[test]
fn error_responses_echo_the_request_id() {
    let (id, parsed) = parse_request_with_id(br#"{"jsonrpc":"2.0","id":8,"method":"nope"}"#);
    assert_eq!(id, RpcId::Number(8));
    let response: Value =
        serde_json::from_str(&format_response(&id, Err(parsed.unwrap_err()))).unwrap();
    assert_eq!(response["id"], 8);
    assert_eq!(response["error"]["code"], METHOD_NOT_FOUND);
    let (id, parsed) = parse_request_with_id(b"{not json");
    assert_eq!(id, RpcId::Null);
    assert_eq!(parsed.unwrap_err().code, PARSE_ERROR);
}

fn post(server: &CheatRpcServer, path: &str, authorization: Option<&str>, body: &str) -> String {
    let authority = server.addr();
    let header = authorization
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {authority}\r\n{header}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = TcpStream::connect(server.addr()).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(6)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn timed_out_calls_are_cancelled_and_removed_from_the_queue() {
    let server = CheatRpcServer::start(addr()).unwrap();
    let body = r#"{"jsonrpc":"2.0","id":9,"method":"cheat.add_credits","params":{"amount":500}}"#;
    let response = post(&server, "/rpc", Some(&server.token()), body);
    assert!(response.starts_with("HTTP/1.1 200 OK"));
    let payload: Value = serde_json::from_str(response.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(payload["error"]["code"], SERVER_ERROR);
    assert!(
        server.drain_calls().is_empty(),
        "timed-out call must not run later"
    );
}

#[test]
fn server_requires_loopback_and_a_bearer_header() {
    assert!(CheatRpcServer::start("0.0.0.0:0".parse().unwrap()).is_err());
    let server = CheatRpcServer::start(addr()).unwrap();
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"rpc.capabilities"}"#;
    assert!(post(&server, "/rpc", None, body).starts_with("HTTP/1.1 403"));
    assert!(post(&server, "/rpc", Some("invalid"), body).starts_with("HTTP/1.1 403"));
    assert!(
        post(&server, "/rpc?token=unused", Some(&server.token()), body).starts_with("HTTP/1.1 404")
    );
    assert!(server.drain_calls().is_empty());

    std::thread::scope(|scope| {
        let client = scope.spawn(|| post(&server, "/rpc", Some(&server.token()), body));
        while !client.is_finished() {
            for call in server.drain_calls() {
                let result = Ok(RpcMethod::capabilities());
                let _ = call.reply.send(format_response(&call.id, result));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let response = client.join().unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        let payload = response.split("\r\n\r\n").nth(1).unwrap();
        let json: Value = serde_json::from_str(payload).unwrap();
        assert_eq!(json["id"], 1);
        assert_eq!(json["result"]["protocol"], "jsonrpc-2.0");
    });
}

#[test]
fn an_exited_listener_retires_its_address_until_a_manual_restart() {
    if !super::SUPPORTED {
        return;
    }
    let mut owner = super::CheatRpcOwner::default();
    owner.start().unwrap();
    assert!(!owner.retire_exited_listener());
    owner.request_token_copy();
    // End just the underlying listener, leaving its owner on the game thread.
    owner.server.as_mut().unwrap().stop();
    assert!(owner.retire_exited_listener());
    assert!(!owner.is_running());
    assert!(owner.endpoint().is_none());
    assert!(owner.auto_start_disabled());
    assert!(!owner.retire_exited_listener());
    owner.start().unwrap();
    assert!(owner.is_running());
    assert!(
        owner
            .copy_token_if_requested(|_| panic!("stale copy"))
            .is_none()
    );
}

#[test]
fn only_an_explicit_copy_returns_the_current_listeners_token() {
    if !super::SUPPORTED {
        return;
    }
    let mut owner = super::CheatRpcOwner::default();
    owner.start().unwrap();
    assert!(
        owner
            .copy_token_if_requested(|_| panic!("unexpected copy"))
            .is_none()
    );
    let mut previous = String::new();
    owner.request_token_copy();
    assert_eq!(
        owner.copy_token_if_requested(|token| {
            previous.push_str(token);
            true
        }),
        Some(true)
    );
    assert_eq!(previous.len(), 64);
    owner.request_token_copy();
    owner.stop();
    owner.start().unwrap();
    assert!(
        owner
            .copy_token_if_requested(|_| panic!("stale copy"))
            .is_none()
    );
    let server = owner.server.as_ref().unwrap();
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"rpc.capabilities"}"#;
    assert!(post(server, "/rpc", Some(&previous), body).starts_with("HTTP/1.1 403"));
    owner.request_token_copy();
    assert_eq!(
        owner.copy_token_if_requested(|token| token != previous),
        Some(true)
    );
}
