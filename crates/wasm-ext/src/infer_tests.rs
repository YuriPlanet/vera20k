//! The inference imports (RFC 0003 section 1): one test per row of the
//! status table, the exact charges, the per-frame limits and the queue.

use std::sync::Arc;

use vera20k_int_infer::{Dtype, Embedding, Linear, Model, Op, Package, Requant, Value};

use crate::{
    Export, Fault, FindPage, INFER_FRAME_WORK, InferState, Invalid, Limits, Query, SimHost,
    SimModule, Status,
};

/// The test's world: the frame, and variables the module reads its
/// arguments from (`var_get(0, i)`).
#[derive(Default)]
struct Host {
    frame: i32,
    args: Vec<i64>,
}

impl SimHost for Host {
    fn frame(&mut self) -> i32 {
        self.frame
    }
    fn random(&mut self, lo: i32, _hi: i32) -> i32 {
        lo
    }
    fn log(&mut self, _line: &str) {}
    fn has_kind(&mut self, _table: i32, _id: i32) -> bool {
        false
    }
    fn lookup(&mut self, _kind: i32, _name: &str) -> Result<(i32, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }
    fn name_of(&mut self, _kind: i32, _id: i32) -> Result<(String, Status), Invalid> {
        Ok((String::new(), Status::Unsupported))
    }
    fn get(&mut self, _reference: i64, _prop: i32) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Gone))
    }
    fn set(&mut self, _reference: i64, _prop: i32, _value: i64) -> Result<Status, Invalid> {
        Ok(Status::Refused)
    }
    fn find(&mut self, _query: &Query, _cap: usize) -> Result<(FindPage, Status), Invalid> {
        Ok((FindPage::default(), Status::Ok))
    }
    fn var_get(&mut self, _scope: i64, var: i32) -> Result<(i64, Status), Invalid> {
        Ok((
            self.args.get(var as usize).copied().unwrap_or(0),
            Status::Ok,
        ))
    }
    fn var_set(&mut self, _scope: i64, _var: i32, _value: i64) -> Result<Status, Invalid> {
        Ok(Status::Ok)
    }
    fn action(
        &mut self,
        _kind: i32,
        _target: i64,
        _params: &crate::ActionParams,
        _text: &str,
    ) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }
}

/// Where the module keeps the request rows, and where results go.
const INPUT: i64 = 1024;
const OUT: i64 = 2 << 16;
const MEMORY_PAGES: u32 = 4;

const INFO: i64 = 1;
const RUN: i64 = 2;
const SUBMIT: i64 = 3;
const TAKE: i64 = 4;

const IDENTITY: Requant = Requant { m: 32_768, n: 15 };

fn relu(len: usize) -> Arc<Package> {
    let values = vec![Value::new(Dtype::I8, len), Value::new(Dtype::I8, len)];
    package(values, vec![Op::Relu { src: 0, dst: 1 }])
}

/// `K = C = 256`: 65,536 work per row, 256 bytes in and out.
fn linear() -> Arc<Package> {
    let values = vec![Value::new(Dtype::I8, 256), Value::new(Dtype::I8, 256)];
    package(
        values,
        vec![Op::Linear(Linear {
            src: 0,
            dst: 1,
            weights: (0..256 * 256).map(|i| (i % 5) as i8 - 2).collect(),
            bias: vec![3; 256],
            segment: 0,
            requant: vec![IDENTITY; 256],
            scales: vec![0x3c00_0000],
        })],
    )
}

/// Column 0 picks one of 4 rows of 2.
fn embedding() -> Arc<Package> {
    let values = vec![Value::new(Dtype::I8, 2), Value::new(Dtype::I8, 2)];
    package(
        values,
        vec![Op::Embedding(Embedding {
            column: 0,
            dst: 1,
            table: vec![1, 2, 3, 4, 5, 6, 7, 8],
        })],
    )
}

fn package(values: Vec<Value>, ops: Vec<Op>) -> Arc<Package> {
    let model = Model::new(values, ops, vec![1]).expect("test model loads");
    Arc::new(Package {
        names: vec![String::new(); model.ops().len()],
        model,
    })
}

/// A `vera.models` entry for `package`.
fn entry(name: &str, package: &Package, optional: bool) -> Vec<u8> {
    let model = &package.model;
    let mut bytes = (name.len() as u16).to_le_bytes().to_vec();
    bytes.extend_from_slice(name.as_bytes());
    bytes.extend_from_slice(&[1, 0, 1, 0, optional as u8]);
    let input = model.input();
    bytes.push(input.dtype.bits());
    bytes.extend_from_slice(&(input.len as u32).to_le_bytes());
    bytes.extend_from_slice(&(model.outputs().len() as u16).to_le_bytes());
    for o in model.outputs() {
        let value = model.values()[*o];
        bytes.push(value.dtype.bits());
        bytes.extend_from_slice(&(value.len as u32).to_le_bytes());
    }
    bytes
}

fn escape(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("\\{b:02x}")).collect()
}

/// A module that declares `packages` (the last one optional when
/// `optional`), binds them, except the optional one when `bind_optional`
/// is false, and holds `input` at [`INPUT`]. `on_frame` runs the import
/// `var_get(0, 0)` names with arguments `var_get(0, 1..)` and stores the
/// status at 0; `vera_init` and `on_rules` call `infer_run(0, 1, INPUT,
/// row, OUT, 4096)` and `infer_info(0, OUT, 64, 8)` and store the statuses
/// at 8 and 12.
fn module(
    packages: &[Arc<Package>],
    optional: bool,
    bind_optional: bool,
    input: &[u8],
) -> SimModule {
    let mut section = vec![1];
    section.extend_from_slice(&(packages.len() as u32).to_le_bytes());
    for (i, p) in packages.iter().enumerate() {
        let last = i + 1 == packages.len();
        section.extend(entry(&format!("m{i}"), p, optional && last));
    }
    let row = packages[0].model.input_row_bytes();
    let wat = format!(
        r#"(module
  (import "vera:sim@1.2" "var_get" (func $var_get (param i64 i32 i32) (result i32)))
  (import "vera:sim@1.2" "infer_info" (func $info (param i32 i32 i32 i32) (result i32)))
  (import "vera:sim@1.2" "infer_run" (func $run (param i32 i32 i32 i32 i32 i32) (result i32)))
  (import "vera:sim@1.2" "infer_submit" (func $submit (param i32 i32 i32 i32 i32) (result i32)))
  (import "vera:sim@1.2" "infer_submit_at" (func $at (param i32 i32 i32 i32 i32 i32) (result i32)))
  (import "vera:sim@1.2" "infer_take" (func $take (param i32 i32 i32) (result i32)))
  (@custom "vera.models" "{section}")
  (memory (export "memory") {MEMORY_PAGES})
  (data (i32.const {INPUT}) "{data}")
  (func $p (param i32) (result i32)
    (drop (call $var_get (i64.const 0) (local.get 0) (i32.const 16)))
    (i32.wrap_i64 (i64.load (i32.const 16))))
  (func (export "on_frame") (local $op i32) (local $status i32)
    (local.set $op (call $p (i32.const 0)))
    (if (i32.eq (local.get $op) (i32.const {INFO}))
      (then (local.set $status (call $info (call $p (i32.const 1)) (call $p (i32.const 2))
        (call $p (i32.const 3)) (call $p (i32.const 4))))))
    (if (i32.eq (local.get $op) (i32.const {RUN}))
      (then (local.set $status (call $run (call $p (i32.const 1)) (call $p (i32.const 2))
        (call $p (i32.const 3)) (call $p (i32.const 4)) (call $p (i32.const 5))
        (call $p (i32.const 6))))))
    (if (i32.eq (local.get $op) (i32.const {SUBMIT}))
      (then (local.set $status (call $submit (call $p (i32.const 1)) (call $p (i32.const 2))
        (call $p (i32.const 3)) (call $p (i32.const 4)) (call $p (i32.const 5))))))
    (if (i32.eq (local.get $op) (i32.const 5))
      (then (local.set $status (call $at (call $p (i32.const 1)) (call $p (i32.const 2))
        (call $p (i32.const 3)) (call $p (i32.const 4)) (call $p (i32.const 5)) (call $p (i32.const 6))))))
    (if (i32.eq (local.get $op) (i32.const {TAKE}))
      (then (local.set $status (call $take (call $p (i32.const 1)) (call $p (i32.const 2))
        (call $p (i32.const 3))))))
    (i32.store (i32.const 0) (local.get $status)))
  (func $fixed (param $at i32)
    (i32.store (local.get $at)
      (call $run (i32.const 0) (i32.const 1) (i32.const {INPUT}) (i32.const {row})
        (i32.const {OUT}) (i32.const 4096)))
    (i32.store (i32.add (local.get $at) (i32.const 4))
      (call $info (i32.const 0) (i32.const {OUT}) (i32.const 64) (i32.const 24))))
  (func (export "vera_init") (call $fixed (i32.const 8)))
  (func (export "on_rules") (call $fixed (i32.const 32))))"#,
        section = escape(&section),
        data = escape(input),
    );
    let bytes = wat::parse_str(wat).expect("test WAT parses");
    let mut module = SimModule::load(&bytes, Limits::BOT).expect("module loads");
    let mut bound: Vec<_> = packages.iter().cloned().map(Some).collect();
    if optional && !bind_optional {
        *bound.last_mut().expect("a package") = None;
    }
    module.bind_models(bound).expect("models bind");
    module
}

/// Runs `on_frame` in `frame` with `args`: the status and the operations used.
fn call(module: &mut SimModule, frame: i32, args: &[i64]) -> Result<(i32, u64), Fault> {
    let mut host = Host {
        frame,
        args: args.to_vec(),
    };
    let used = module.call(Export::Frame, 10_000_000, &mut host)?;
    Ok((read_i32(module, 0), used))
}

fn read_i32(module: &SimModule, at: usize) -> i32 {
    let mut b = [0; 4];
    assert!(module.read_memory(at, &mut b));
    i32::from_le_bytes(b)
}

fn read_bytes(module: &SimModule, at: i64, len: usize) -> Vec<u8> {
    let mut b = vec![0; len];
    assert!(module.read_memory(at as usize, &mut b));
    b
}

fn rows_of(pattern: impl Fn(usize) -> u8, len: usize) -> Vec<u8> {
    (0..len).map(pattern).collect()
}

fn expected(package: &Package, input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    package.model.run(input, &mut out).expect("rows evaluate");
    out
}

const OK: i32 = Status::Ok as i32;
const GONE: i32 = Status::Gone as i32;
const NOT_FOUND: i32 = Status::NotFound as i32;
const REFUSED: i32 = Status::Refused as i32;
const UNSUPPORTED: i32 = Status::Unsupported as i32;

fn invalid(result: Result<(i32, u64), Fault>, why: &str) {
    match result {
        Err(Fault::Invalid(text)) => assert!(text.contains(why), "{text}"),
        other => panic!("expected an invalid argument ({why}), got {other:?}"),
    }
}

#[test]
fn infer_run_writes_what_the_model_computes() {
    let p = linear();
    let input = rows_of(|i| (i * 37 % 251) as u8, 4 * 256);
    let mut m = module(std::slice::from_ref(&p), false, true, &input);
    let (status, _) = call(&mut m, 5, &[RUN, 0, 4, INPUT, 1024, OUT, 1024]).unwrap();
    assert_eq!(status, OK);
    assert_eq!(read_bytes(&m, OUT, 1024), expected(&p, &input));
}

#[test]
fn infer_info_writes_the_record() {
    let p = relu(3);
    let mut m = module(std::slice::from_ref(&p), false, true, &[0; 3]);
    let (status, _) = call(&mut m, 1, &[INFO, 0, OUT, 64, 8]).unwrap();
    assert_eq!(status, OK);
    assert_eq!(read_i32(&m, 8), 44);
    let mut want = vec![1, 0, 1, 0, 8, 0, 1, 0, 3, 0, 0, 0, 0, 0, 0, 0];
    want.extend_from_slice(&p.model.static_work().to_le_bytes());
    want.extend_from_slice(&[64, 0, 0, 0, 0, 0, 0, 0]);
    want.extend_from_slice(&[8, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(read_bytes(&m, OUT, 44), want);
    // A short buffer gets only the length.
    let mut m = module(&[p], false, true, &[0; 3]);
    let (status, _) = call(&mut m, 1, &[INFO, 0, OUT, 43, 8]).unwrap();
    assert_eq!((status, read_i32(&m, 8)), (REFUSED, 44));
    assert_eq!(read_bytes(&m, OUT, 44), vec![0; 44]);
}

#[test]
fn an_unbound_optional_model_is_not_found() {
    let (a, b) = (relu(2), relu(4));
    let mut m = module(&[a, b], true, false, &[0; 64]);
    assert_eq!(
        call(&mut m, 1, &[INFO, 1, OUT, 64, 8]).unwrap().0,
        NOT_FOUND
    );
    assert_eq!(
        call(&mut m, 1, &[RUN, 1, 1, INPUT, 4, OUT, 64]).unwrap().0,
        NOT_FOUND
    );
    assert_eq!(
        call(&mut m, 1, &[SUBMIT, 1, 1, INPUT, 4, 8]).unwrap().0,
        NOT_FOUND
    );
    assert_eq!(
        call(&mut m, 1, &[RUN, 0, 1, INPUT, 2, OUT, 64]).unwrap().0,
        OK
    );
}

#[test]
fn bad_rows_lengths_and_capacities_are_refused() {
    let p = relu(2);
    let mut m = module(&[p], false, true, &[0; 256]);
    for args in [
        [RUN, 0, 0, INPUT, 0, OUT, 256],
        [RUN, 0, 65, INPUT, 130, OUT, 256],
        [RUN, 0, -1, INPUT, 2, OUT, 256],
        [RUN, 0, 2, INPUT, 3, OUT, 256],
        [RUN, 0, 2, INPUT, 4, OUT, 3],
        [SUBMIT, 0, 0, INPUT, 0, 8, 0],
        [SUBMIT, 0, 2, INPUT, 2, 8, 0],
    ] {
        assert_eq!(call(&mut m, 1, &args).unwrap().0, REFUSED, "{args:?}");
    }
    assert_eq!(
        call(&mut m, 1, &[RUN, 0, 64, INPUT, 128, OUT, 128])
            .unwrap()
            .0,
        OK
    );
}

#[test]
fn an_embedding_index_outside_its_table_is_refused_after_the_copy() {
    let p = embedding();
    // Row 0 picks 3 (the last row), row 1 picks 4.
    let mut m = module(std::slice::from_ref(&p), false, true, &[3, 0, 4, 0]);
    let (status, refused) = call(&mut m, 1, &[RUN, 0, 2, INPUT, 4, OUT, 4]).unwrap();
    assert_eq!(status, REFUSED);
    let (status, ok) = call(&mut m, 1, &[RUN, 0, 1, INPUT, 2, OUT, 4]).unwrap();
    assert_eq!(status, OK);
    assert_eq!(read_bytes(&m, OUT, 2), vec![7, 8]);
    // The refused call paid its copy (4 bytes against 2) and nothing else;
    // the other paid its copy, ceil(work / 4096) and the output.
    let work = p.model.static_work().div_ceil(4096);
    assert_eq!(ok + 4, refused + 2 + work + 2);
}

#[test]
fn a_model_index_past_the_section_stops_the_module() {
    let mut m = module(&[relu(2)], false, true, &[0; 4]);
    invalid(
        call(&mut m, 1, &[INFO, 1, OUT, 64, 8]),
        "model 1, the module declares 1",
    );
    let mut m = module(&[relu(2)], false, true, &[0; 4]);
    invalid(
        call(&mut m, 1, &[RUN, -1, 1, INPUT, 2, OUT, 64]),
        "model -1",
    );
}

#[test]
fn a_buffer_outside_memory_stops_the_module() {
    let end = i64::from(MEMORY_PAGES) << 16;
    let cases: [&[i64]; 5] = [
        &[INFO, 0, end - 8, 64, 8],
        &[INFO, 0, OUT, 64, end - 2],
        &[RUN, 0, 1, end - 1, 2, OUT, 64],
        &[RUN, 0, 1, INPUT, 2, end - 1, 64],
        &[SUBMIT, 0, 1, INPUT, 2, end - 2],
    ];
    for args in cases {
        let mut m = module(&[relu(2)], false, true, &[0; 4]);
        invalid(call(&mut m, 1, args), "outside module memory");
    }
    let mut m = module(&[relu(2)], false, true, &[0; 4]);
    invalid(
        call(&mut m, 1, &[TAKE, 1, end - 1, 64]),
        "outside module memory",
    );
    let mut m = module(&[relu(2)], false, true, &[0; 4]);
    invalid(
        call(&mut m, 1, &[RUN, 0, 1, INPUT, 2, OUT, -1]),
        "negative capacity",
    );
}

#[test]
fn a_submitted_request_is_taken_once_in_the_next_frame() {
    let p = linear();
    let input = rows_of(|i| (i * 91 % 256) as u8, 3 * 256);
    let mut m = module(std::slice::from_ref(&p), false, true, &input);
    assert_eq!(
        call(&mut m, 10, &[SUBMIT, 0, 3, INPUT, 768, 8]).unwrap().0,
        OK
    );
    assert_eq!(read_i32(&m, 8), 1);
    assert_eq!(
        call(&mut m, 10, &[SUBMIT, 0, 1, INPUT, 256, 8]).unwrap().0,
        OK
    );
    assert_eq!(read_i32(&m, 8), 2);
    assert_eq!(m.inference().next_ticket, 3);
    // Not in the frame of the submit.
    assert_eq!(call(&mut m, 10, &[TAKE, 1, OUT, 768]).unwrap().0, REFUSED);
    // Too small a buffer keeps the ticket.
    assert_eq!(call(&mut m, 11, &[TAKE, 1, OUT, 767]).unwrap().0, REFUSED);
    assert_eq!(call(&mut m, 11, &[TAKE, 1, OUT, 768]).unwrap().0, OK);
    assert_eq!(read_bytes(&m, OUT, 768), expected(&p, &input));
    assert_eq!(call(&mut m, 11, &[TAKE, 1, OUT, 768]).unwrap().0, GONE);
    assert_eq!(call(&mut m, 11, &[TAKE, 9, OUT, 768]).unwrap().0, GONE);
    assert_eq!(call(&mut m, 11, &[TAKE, 0, OUT, 768]).unwrap().0, GONE);
    // A request not taken in the next frame is gone, also before the
    // discard at the end of the frame drops it.
    assert_eq!(call(&mut m, 12, &[TAKE, 2, OUT, 768]).unwrap().0, GONE);
    assert_eq!(m.inference().pending.len(), 1);
    m.discard_inference_before(11);
    assert!(m.inference().pending.is_empty());
}

#[test]
fn a_result_does_not_depend_on_how_it_was_requested() {
    let p = linear();
    let input = rows_of(|i| (i * 13 % 256) as u8, 64 * 256);
    let mut m = module(std::slice::from_ref(&p), false, true, &input);
    let mut direct = Vec::new();
    for row in 0..64 {
        // One row per frame, under the infer_run work limit.
        let at = INPUT + row * 256;
        let frame = 20 + row as i32;
        assert_eq!(
            call(&mut m, frame, &[RUN, 0, 1, at, 256, OUT, 256])
                .unwrap()
                .0,
            OK
        );
        direct.extend(read_bytes(&m, OUT, 256));
    }
    assert_eq!(direct, expected(&p, &input));
    // 64 rows in one submit (4,194,304 work, 32 KiB in and out).
    assert_eq!(
        call(&mut m, 100, &[SUBMIT, 0, 64, INPUT, 16_384, 8])
            .unwrap()
            .0,
        OK
    );
    assert_eq!(call(&mut m, 101, &[TAKE, 1, OUT, 16_384]).unwrap().0, OK);
    assert_eq!(read_bytes(&m, OUT, 16_384), direct);
}

#[test]
fn the_charges_are_exact() {
    let p = relu(100);
    let input = rows_of(|i| i as u8, 64 * 100);
    let mut m = module(std::slice::from_ref(&p), false, true, &input);
    // Same code path, different rows: the difference is the host's charge.
    let used = |m: &mut SimModule, op: &[i64]| call(m, 1, op).unwrap();
    let (s0, refused) = used(&mut m, &[RUN, 0, 0, INPUT, 0, OUT, 6400]);
    assert_eq!(s0, REFUSED);
    for rows in [1i64, 7, 41, 64] {
        let (s, ops) = used(&mut m, &[RUN, 0, rows, INPUT, rows * 100, OUT, 6400]);
        assert_eq!(s, OK);
        let work = rows as u64 * p.model.static_work();
        assert_eq!(
            ops - refused,
            2 * rows as u64 * 100 + work.div_ceil(4096),
            "{rows} rows"
        );
    }
    // A submit pays its copy and the evaluation; the take pays its copy.
    let (_, submit) = used(&mut m, &[SUBMIT, 0, 41, INPUT, 4100, 8]);
    let (_, refused_submit) = used(&mut m, &[SUBMIT, 0, 0, INPUT, 0, 8]);
    assert_eq!(submit - refused_submit, 4100 + (41 * 100u64).div_ceil(4096));
    let mut host = Host {
        frame: 2,
        args: vec![TAKE, 1, OUT, 6400],
    };
    let take = m.call(Export::Frame, 10_000_000, &mut host).unwrap();
    host.args = vec![TAKE, 1, OUT, 6400];
    let gone = m.call(Export::Frame, 10_000_000, &mut host).unwrap();
    assert_eq!(read_i32(&m, 0), GONE);
    assert_eq!(take - gone, 4100);
    // `infer_info` pays for the record also when it does not fit.
    let (_, info) = used(&mut m, &[INFO, 0, OUT, 64, 8]);
    let (_, short) = used(&mut m, &[INFO, 0, OUT, 0, 8]);
    assert_eq!(info, short);
}

#[test]
fn infer_run_work_is_limited_per_frame() {
    let p = linear();
    let input = vec![1; 16 * 256];
    let mut m = module(&[p], false, true, &input);
    // 16 rows are 1,048,576 work: over 1,000,000.
    assert_eq!(
        call(&mut m, 1, &[RUN, 0, 16, INPUT, 4096, OUT, 4096])
            .unwrap()
            .0,
        REFUSED
    );
    assert_eq!(
        call(&mut m, 1, &[RUN, 0, 15, INPUT, 3840, OUT, 4096])
            .unwrap()
            .0,
        OK
    );
    assert_eq!(
        call(&mut m, 1, &[RUN, 0, 1, INPUT, 256, OUT, 4096])
            .unwrap()
            .0,
        REFUSED
    );
    // A submit still fits under the frame's total.
    assert_eq!(
        call(&mut m, 1, &[SUBMIT, 0, 1, INPUT, 256, 8]).unwrap().0,
        OK
    );
    // The next frame starts again.
    assert_eq!(
        call(&mut m, 2, &[RUN, 0, 15, INPUT, 3840, OUT, 4096])
            .unwrap()
            .0,
        OK
    );
}

#[test]
fn all_work_is_limited_per_frame() {
    let p = linear();
    let input = vec![1; 64 * 256];
    let mut m = module(&[p], false, true, &input);
    // 64 rows are 4,194,304 work; a second 64 would pass 8,000,000.
    assert_eq!(
        call(&mut m, 1, &[SUBMIT, 0, 64, INPUT, 16_384, 8])
            .unwrap()
            .0,
        OK
    );
    assert_eq!(
        call(&mut m, 1, &[SUBMIT, 0, 64, INPUT, 16_384, 8])
            .unwrap()
            .0,
        REFUSED
    );
    let left = (INFER_FRAME_WORK - 64 * 65_536) / 65_536;
    assert_eq!(left, 58);
    assert_eq!(
        call(&mut m, 1, &[SUBMIT, 0, 58, INPUT, 58 * 256, 8])
            .unwrap()
            .0,
        OK
    );
    assert_eq!(
        call(&mut m, 1, &[SUBMIT, 0, 1, INPUT, 256, 8]).unwrap().0,
        REFUSED
    );
}

#[test]
fn bytes_are_limited_per_frame_and_while_waiting() {
    let p = relu(1024);
    let input = vec![5; 32 * 1024];
    let mut m = module(&[p], false, true, &input);
    // 32 rows move 64 KiB: the frame's whole allowance.
    assert_eq!(
        call(&mut m, 1, &[RUN, 0, 32, INPUT, 32_768, OUT, 32_768])
            .unwrap()
            .0,
        OK
    );
    assert_eq!(
        call(&mut m, 1, &[RUN, 0, 1, INPUT, 1024, OUT, 1024])
            .unwrap()
            .0,
        REFUSED
    );
    // 32 KiB wait per frame; the fifth frame passes 128 KiB.
    for frame in 2..6 {
        assert_eq!(
            call(&mut m, frame, &[SUBMIT, 0, 32, INPUT, 32_768, 8])
                .unwrap()
                .0,
            OK
        );
    }
    assert_eq!(m.inference().pending_bytes(), 128 << 10);
    assert_eq!(
        call(&mut m, 6, &[SUBMIT, 0, 1, INPUT, 1024, 8]).unwrap().0,
        REFUSED
    );
    // Only the request of frame 5 can be taken in frame 6; the others
    // would have been discarded.
    assert_eq!(call(&mut m, 6, &[TAKE, 1, OUT, 32_768]).unwrap().0, GONE);
    assert_eq!(call(&mut m, 6, &[TAKE, 4, OUT, 32_768]).unwrap().0, OK);
    assert_eq!(
        call(&mut m, 6, &[SUBMIT, 0, 1, INPUT, 1024, 8]).unwrap().0,
        OK
    );
}

#[test]
fn init_and_rules_have_no_evaluation() {
    let mut m = module(&[relu(2)], false, true, &[1, 2]);
    let mut host = Host::default();
    let init = m.call(Export::Init, 1_000_000, &mut host).unwrap();
    assert_eq!((read_i32(&m, 8), read_i32(&m, 12)), (UNSUPPORTED, OK));
    let rules = m.call(Export::Rules, 1_000_000, &mut host).unwrap();
    assert_eq!(
        (read_i32(&m, 32), read_i32(&m, 36)),
        (UNSUPPORTED, UNSUPPORTED)
    );
    // Every call costs its 50 operations, also where it is unavailable;
    // `infer_info` in `vera_init` also copies its 44-byte record. The
    // module's own instructions are the same in both and fewer than 50.
    let calls = 2 * crate::HOST_CALL_COST;
    assert!((calls..calls + 50).contains(&rules), "{rules}");
    assert_eq!(init, rules + 44);
}

#[test]
fn binding_checks_the_declared_interface() {
    let p = relu(2);
    let bytes = {
        let mut section = vec![1, 1, 0, 0, 0];
        section.extend(entry("a", &p, false));
        let wat = format!(
            r#"(module (import "vera:sim@1.2" "infer_info" (func (param i32 i32 i32 i32) (result i32)))
              (@custom "vera.models" "{}") (memory (export "memory") 1))"#,
            escape(&section)
        );
        wat::parse_str(wat).unwrap()
    };
    let mut m = SimModule::load(&bytes, Limits::BOT).unwrap();
    assert!(
        m.bind_models(vec![])
            .unwrap_err()
            .contains("0 models bound")
    );
    assert!(
        m.bind_models(vec![None])
            .unwrap_err()
            .contains("required model a")
    );
    let err = m.bind_models(vec![Some(relu(3))]).unwrap_err();
    assert!(err.contains("declares input (8, 2)"), "{err}");
    m.bind_models(vec![Some(p)]).unwrap();
}

#[test]
fn the_queue_survives_a_restore() {
    let p = relu(4);
    let input = rows_of(|i| i as u8 * 3, 4 * 4);
    let mut m = module(std::slice::from_ref(&p), false, true, &input);
    assert_eq!(
        call(&mut m, 7, &[SUBMIT, 0, 4, INPUT, 16, 8]).unwrap().0,
        OK
    );
    let saved: InferState = m.inference().clone();
    let state = m.state();
    let mut restored = SimModule::restore(m.bytes(), Limits::BOT, &state).unwrap();
    restored.bind_models(vec![Some(p.clone())]).unwrap();
    restored.restore_inference(saved.clone()).unwrap();
    assert_eq!(restored.inference(), &saved);
    assert_eq!(call(&mut restored, 8, &[TAKE, 1, OUT, 16]).unwrap().0, OK);
    assert_eq!(read_bytes(&restored, OUT, 16), expected(&p, &input));
    // A save is checked as the imports check a request.
    let request = |ticket: u32, rows: u32, frame: i32| crate::InferRequest {
        ticket,
        model: 0,
        rows,
        frame,
        delay_minus_one: 0,
        input: vec![1; rows as usize * 4],
    };
    let with = |next_ticket: u32, pending: Vec<crate::InferRequest>| InferState {
        next_ticket,
        pending,
    };
    let mut short = request(1, 1, 7);
    short.input.pop();
    let mut other_model = request(1, 1, 7);
    other_model.model = 1;
    for (bad, why) in [
        (with(1, vec![short]), "holds 3 bytes for 1 rows"),
        (with(0, vec![]), "next ticket is 0"),
        (with(2, vec![request(0, 1, 7)]), "ticket 0 is 0 or repeated"),
        (
            with(3, vec![request(1, 1, 7), request(1, 1, 7)]),
            "ticket 1 is 0 or repeated",
        ),
        (with(2, vec![request(1, 0, 7)]), "for 0 rows"),
        (with(2, vec![request(1, 65, 7)]), "for 65 rows"),
        (with(2, vec![other_model]), "names model 1"),
        (
            with(3, vec![request(1, 1, 7), request(2, 1, 8)]),
            "ticket 1 has an invalid deadline",
        ),
        (
            with(
                200,
                (1..=129).map(|ticket| request(ticket, 64, 7)).collect(),
            ),
            "the requests of one frame need",
        ),
    ] {
        let mut other = SimModule::restore(m.bytes(), Limits::BOT, &state).unwrap();
        other.bind_models(vec![Some(p.clone())]).unwrap();
        let error = other.restore_inference(bad).unwrap_err();
        assert!(error.contains(why), "{error}");
    }
    // An index outside its table, which evaluating would refuse.
    let e = embedding();
    let m = module(std::slice::from_ref(&e), false, true, &[3, 0]);
    let state = m.state();
    let mut restored = SimModule::restore(m.bytes(), Limits::BOT, &state).unwrap();
    restored.bind_models(vec![Some(e)]).unwrap();
    let mut outside = request(1, 1, 7);
    outside.input = vec![4, 0];
    let error = restored
        .restore_inference(with(2, vec![outside]))
        .unwrap_err();
    assert!(error.contains("outside its model's tables"), "{error}");
}

const SUBMIT_AT: i64 = 5;

#[test]
fn delayed_tickets_restore_and_expire_on_their_own_frames() {
    let p = relu(4);
    let mut m = module(std::slice::from_ref(&p), false, true, &[1, 2, 3, 4]);
    let submit =
        |m: &mut SimModule, f, k| call(m, f, &[SUBMIT_AT, 0, 1, INPUT, 4, k, 8]).unwrap().0;
    for k in [-1, 0, 61] {
        assert_eq!(submit(&mut m, 7, k), REFUSED);
    }
    assert_eq!(submit(&mut m, 7, 60), OK);
    m.discard_inference_before(7);
    assert_eq!(submit(&mut m, 8, 2), OK);
    assert_eq!(submit(&mut m, 8, 3), REFUSED);
    m.discard_inference_before(8);
    let saved = m.inference().clone();
    let mut restored = SimModule::restore(m.bytes(), Limits::BOT, &m.state()).unwrap();
    restored.bind_models(vec![Some(p)]).unwrap();
    let mut bad = saved.clone();
    bad.pending[0].delay_minus_one = 60;
    assert!(restored.restore_inference(bad).is_err());
    restored.restore_inference(saved).unwrap();
    let take = |m: &mut SimModule, f, t| call(m, f, &[TAKE, t, OUT, 4]).unwrap().0;
    assert_eq!(take(&mut restored, 9, 2), REFUSED);
    assert_eq!(take(&mut restored, 10, 2), OK);
    assert_eq!(take(&mut restored, 10, 2), GONE);
    restored.discard_inference_before(66);
    assert_eq!(take(&mut restored, 66, 1), REFUSED);
    assert_eq!(take(&mut restored, 67, 1), OK);
    assert_eq!(read_bytes(&restored, OUT, 4), [1, 2, 3, 4]);
    assert_eq!(submit(&mut restored, 68, 1), OK);
    restored.discard_inference_before(69);
    assert_eq!(take(&mut restored, 70, 3), GONE);
    assert_eq!(submit(&mut restored, i32::MAX, 1), REFUSED);
}

#[test]
fn deadlines_limit_work_and_bytes_across_submission_frames() {
    for (p, rows, len) in [(linear(), 64, 16384), (relu(1024), 32, 32768)] {
        let mut m = module(&[p], false, true, &vec![1; len as usize]);
        let submit = |m: &mut SimModule, f, k| {
            call(m, f, &[SUBMIT_AT, 0, rows, INPUT, len, k, 8])
                .unwrap()
                .0
        };
        assert_eq!(submit(&mut m, 1, 4), OK);
        assert_eq!(submit(&mut m, 2, 3), REFUSED);
        assert_eq!(submit(&mut m, 2, 4), OK);
        let mut bad = m.inference().clone();
        bad.pending[1].delay_minus_one = 2;
        assert!(m.restore_inference(bad).is_err());
    }
}

#[test]
fn total_pending_work_is_bounded_across_distinct_deadlines() {
    let mut m = module(&[linear()], false, true, &vec![1; 64 * 256]);
    let submit = |m: &mut SimModule, f, rows, k| {
        call(m, f, &[SUBMIT_AT, 0, rows, INPUT, rows * 256, k, 8])
            .unwrap()
            .0
    };
    assert_eq!(submit(&mut m, 1, 64, 60), OK);
    assert_eq!(submit(&mut m, 2, 64, 60), OK);
    assert_eq!(submit(&mut m, 3, 64, 1), OK);
    // 244 rows fit 16M. The last deadline has room for 122 rows.
    assert_eq!(submit(&mut m, 3, 52, 1), OK);
    assert_eq!(submit(&mut m, 3, 1, 1), REFUSED);
    let mut bad = m.inference().clone();
    bad.pending[3].rows += 1;
    bad.pending[3].input.extend([1; 256]);
    assert!(
        m.restore_inference(bad)
            .unwrap_err()
            .contains("pending inference limit")
    );
    m.discard_inference_before(4);
    assert_eq!(submit(&mut m, 5, 1, 1), OK);
    m.clear_inference();
    assert!(m.inference().pending.is_empty());
}
