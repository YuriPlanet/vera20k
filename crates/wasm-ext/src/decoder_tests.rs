//! Content decoders (`vera:decoder@1.0`): load checks, the session blob, block calls and faults,
//! through decoders written in WAT.

use crate::{DecoderModule, LoadError};

/// A decoder that XORs each byte with its handle and the block's index; `open` reads the session
/// blob's first byte and returns it plus the header's length.
const XOR: &str = r#"(module
  (import "vera:decoder@1.0" "session_blob" (func $blob (param i32 i32) (result i32)))
  (import "vera:decoder@1.0" "log" (func $log (param i32 i32)))
  (memory (export "memory") 2)
  (data (i32.const 16) "opened")
  (func (export "buffer") (param $len i32) (result i32)
    (if (result i32) (i32.le_u (local.get $len) (i32.const 60000))
      (then (i32.const 1024)) (else (i32.const 0))))
  (func (export "open") (param $ptr i32) (param $len i32) (result i32)
    (drop (call $blob (i32.const 8) (i32.const 1)))
    (call $log (i32.const 16) (i32.const 6))
    (i32.add (i32.load8_u (i32.const 8)) (local.get $len)))
  (func (export "decrypt_block") (param $h i32) (param $idx i64) (param $in i32) (param $n i32) (param $out i32) (result i32)
    (local $i i32)
    (block $done (loop $next
      (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
      (i32.store8 (i32.add (local.get $out) (local.get $i))
        (i32.xor (i32.xor (i32.load8_u (i32.add (local.get $in) (local.get $i))) (local.get $h))
          (i32.wrap_i64 (local.get $idx))))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br $next)))
    (local.get $n))
  (func (export "close") (param i32)))"#;

fn load(wat: &str, session: &[u8]) -> Result<DecoderModule, LoadError> {
    DecoderModule::load(&wat::parse_str(wat).expect("valid WAT"), session.to_vec())
}

#[test]
fn a_decoder_opens_with_its_session_and_decrypts_blocks() {
    let mut decoder = load(XOR, &[7, 99]).unwrap();
    let handle = decoder.open(b"hdr").unwrap();
    assert_eq!(handle, 10);
    assert_eq!(decoder.take_log(), vec!["opened".to_owned()]);
    let sealed = [1u8, 2, 3, 200];
    let mut plain = [0u8; 4];
    assert_eq!(decoder.decrypt_block(handle, 2, &sealed, &mut plain).unwrap(), 4);
    assert_eq!(plain, [1 ^ 10 ^ 2, 2 ^ 10 ^ 2, 3 ^ 10 ^ 2, 200 ^ 10 ^ 2]);
    decoder.close(handle);
}

#[test]
fn a_block_the_decoder_has_no_room_for_fails_alone() {
    let mut decoder = load(XOR, &[1]).unwrap();
    let mut plain = vec![0u8; 40_000];
    assert!(decoder.decrypt_block(1, 0, &vec![0u8; 40_000], &mut plain).is_err());
    assert_eq!(decoder.decrypt_block(1, 0, &[5], &mut plain).unwrap(), 1);
}

#[test]
fn a_decoder_without_an_export_or_with_other_imports_does_not_load() {
    let no_close = XOR.replace(r#"(func (export "close") (param i32))"#, "");
    assert!(matches!(load(&no_close, &[]), Err(LoadError::Invalid(why)) if why.contains("close")));
    let sim_import = XOR.replace(r#""vera:decoder@1.0" "log""#, r#""vera:sim@1.0" "log""#);
    assert!(load(&sim_import, &[]).is_err());
    let start = XOR.replace("(memory (export \"memory\") 2)", "(memory (export \"memory\") 2) (func $s) (start $s)");
    assert!(load(&start, &[]).is_err());
}

#[test]
fn a_decoder_that_loops_runs_out_of_budget() {
    let looping = XOR.replace(
        "(local.get $n))\n  (func (export \"close\")",
        "(loop $forever (br $forever)) (local.get $n))\n  (func (export \"close\")",
    );
    let mut decoder = load(&looping, &[1]).unwrap();
    let err = decoder.decrypt_block(1, 0, &[1, 2], &mut [0u8; 2]).unwrap_err();
    assert!(err.contains("budget"), "{err}");
}

#[test]
fn an_oversized_decoder_log_is_rejected() {
    let noisy = XOR.replace("(i32.const 16) (i32.const 6)", "(i32.const 16) (i32.const 4097)");
    let mut decoder = load(&noisy, &[1]).unwrap();
    assert!(decoder.open(b"hdr").unwrap_err().contains("log line"));
    assert!(decoder.is_faulted());
    assert!(decoder.take_log().is_empty());
}

#[test]
fn normal_error_return_does_not_mark_decoder_faulted() {
    let mut decoder = load(XOR, &[1]).unwrap();
    let mut plain = vec![0u8; 40_000];
    assert!(decoder.decrypt_block(1, 0, &vec![0u8; 40_000], &mut plain).is_err());
    assert!(!decoder.is_faulted());
}

#[test]
fn oversized_table_declarations_are_rejected_at_load() {
    let small_table = XOR.replace("(memory (export \"memory\") 2)", "(memory (export \"memory\") 2) (table 64 funcref)");
    assert!(load(&small_table, &[1]).is_ok());

    let huge_initial = XOR.replace(
        "(memory (export \"memory\") 2)",
        "(memory (export \"memory\") 2) (table 100000 funcref)",
    );
    assert!(matches!(load(&huge_initial, &[1]), Err(LoadError::Invalid(why)) if why.contains("table")));

    let huge_maximum = XOR.replace(
        "(memory (export \"memory\") 2)",
        "(memory (export \"memory\") 2) (table 1 100000 funcref)",
    );
    assert!(matches!(load(&huge_maximum, &[1]), Err(LoadError::Invalid(why)) if why.contains("table")));
}

#[cfg(all(
    not(any(
        target_os = "wasi",
        target_os = "horizon",
        all(target_arch = "wasm32", target_os = "unknown")
    )),
    target_has_atomic = "64"
))]
#[test]
fn a_slow_decoder_is_interrupted_by_its_wall_clock_deadline() {
    // Give the block a large operation budget (~890M ops) and spin on an
    // expensive integer remainder loop under a tight 50ms deadline so the
    // epoch interrupt deterministically beats the operation budget.
    let slow = r#"(module
  (memory (export "memory") 80)
  (data (i32.const 8) "\61\00\00\00\00\00\00\00")
  (func (export "buffer") (param $len i32) (result i32)
    (if (result i32) (i32.le_u (local.get $len) (i32.const 4500000))
      (then (i32.const 1024)) (else (i32.const 0))))
  (func (export "open") (param i32 i32) (result i32) (i32.const 1))
  (func (export "decrypt_block") (param i32 i64 i32 i32 i32) (result i32)
    (local $x i64)
    (local.set $x (i64.const 123456789))
    (loop $forever
      (local.set $x
        (i64.add (i64.rem_u (local.get $x) (i64.load (i32.const 8))) (i64.const 123456789)))
      (i64.store (i32.const 0) (local.get $x))
      (br $forever))
    (i32.const 0))
  (func (export "close") (param i32)))"#;
    let mut decoder = load(slow, &[1]).unwrap();
    decoder.set_deadline(std::time::Duration::from_millis(50));
    let started = std::time::Instant::now();
    let sealed = vec![0u8; 2 << 20];
    let mut plain = vec![0u8; 2 << 20];
    let err = decoder.decrypt_block(1, 0, &sealed, &mut plain).unwrap_err();
    let elapsed = started.elapsed();
    assert!(
        err.contains("time limit"),
        "expected wall-clock deadline fault, got: {err}"
    );
    assert!(decoder.is_faulted());
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "deadline failed to stop slow decoder promptly: elapsed={elapsed:?}"
    );
}
