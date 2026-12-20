//! `vera:sim@1.1` and the `vera.models` section (RFC 0003 section 3): which
//! modules load, and what the section must hold.

use crate::{Limits, LoadError, ModelDecl, ModelTensor, SimModule};

/// One `vera.models` entry of format and contract 1; `input` and
/// `outputs` are `(bits, len)`.
fn entry(name: &str, input: (u8, u32), outputs: &[(u8, u32)], optional: u8) -> Vec<u8> {
    let mut bytes = (name.len() as u16).to_le_bytes().to_vec();
    bytes.extend_from_slice(name.as_bytes());
    bytes.extend_from_slice(&[1, 0, 1, 0, optional, input.0]);
    bytes.extend_from_slice(&input.1.to_le_bytes());
    bytes.extend_from_slice(&(outputs.len() as u16).to_le_bytes());
    for (bits, len) in outputs {
        bytes.push(*bits);
        bytes.extend_from_slice(&len.to_le_bytes());
    }
    bytes
}

fn section(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = vec![1];
    bytes.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for entry in entries {
        bytes.extend_from_slice(entry);
    }
    bytes
}

fn policy() -> Vec<u8> {
    entry("policy", (8, 24), &[(32, 4)], 0)
}

fn escape(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("\\{b:02x}")).collect()
}

/// A module importing `imports` (`(module name, function, signature)`)
/// with one custom section named `vera.models` per entry of `sections`.
fn module(imports: &[(&str, &str, &str)], sections: &[Vec<u8>]) -> Result<SimModule, LoadError> {
    let imports: String = imports
        .iter()
        .map(|(module, name, ty)| format!(r#"(import "{module}" "{name}" (func {ty}))"#))
        .collect();
    let sections: String = sections
        .iter()
        .map(|bytes| format!(r#"(@custom "vera.models" "{}")"#, escape(bytes)))
        .collect();
    let wat = format!(r#"(module {imports} {sections} (memory (export "memory") 1))"#);
    SimModule::load(&wat::parse_str(wat).expect("test WAT parses"), Limits::BOT)
}

const V10: &str = "vera:sim@1.0";
const V11: &str = "vera:sim@1.1";
const FRAME: (&str, &str) = ("frame", "(result i32)");
const INFO: (&str, &str) = ("infer_info", "(param i32 i32 i32 i32) (result i32)");
const RUN: (&str, &str) = ("infer_run", "(param i32 i32 i32 i32 i32 i32) (result i32)");
const SUBMIT: (&str, &str) = ("infer_submit", "(param i32 i32 i32 i32 i32) (result i32)");
const TAKE: (&str, &str) = ("infer_take", "(param i32 i32 i32) (result i32)");

fn err(result: Result<SimModule, LoadError>) -> String {
    match result {
        Ok(_) => panic!("the module loaded"),
        Err(LoadError::Invalid(why)) => why,
    }
}

#[test]
fn version_1_0_modules_load_as_before() {
    assert!(module(&[(V10, FRAME.0, FRAME.1)], &[]).is_ok());
    // A 1.0 module may still carry the section; it has no imports to use it.
    assert!(module(&[(V10, FRAME.0, FRAME.1)], &[section(&[policy()])]).is_ok());
}

#[test]
fn version_1_1_modules_load_with_their_models() {
    let imports: Vec<(&str, &str, &str)> = [FRAME, INFO, RUN, SUBMIT, TAKE]
        .iter()
        .map(|(name, ty)| (V11, *name, *ty))
        .collect();
    let optional = entry("value", (16, 8), &[(16, 1), (8, 3)], 1);
    let loaded = module(&imports, &[section(&[policy(), optional])]).expect("loads");
    assert_eq!(
        loaded.models(),
        &[
            ModelDecl {
                name: "policy".into(),
                package_format: 1,
                contract: 1,
                input: ModelTensor { bits: 8, len: 24 },
                outputs: vec![ModelTensor { bits: 32, len: 4 }],
                optional: false,
            },
            ModelDecl {
                name: "value".into(),
                package_format: 1,
                contract: 1,
                input: ModelTensor { bits: 16, len: 8 },
                outputs: vec![
                    ModelTensor { bits: 16, len: 1 },
                    ModelTensor { bits: 8, len: 3 },
                ],
                optional: true,
            },
        ]
    );
    // 1.1 without inference imports needs no section.
    assert!(module(&[(V11, FRAME.0, FRAME.1)], &[]).is_ok());
}

#[test]
fn inference_imports_need_version_1_1_and_the_section() {
    let why = err(module(&[(V10, INFO.0, INFO.1)], &[section(&[policy()])]));
    assert!(why.contains("imports unknown function infer_info"), "{why}");
    let why = err(module(&[(V11, TAKE.0, TAKE.1)], &[]));
    assert!(why.contains("without declaring vera.models"), "{why}");
    let why = err(module(
        &[(V10, FRAME.0, FRAME.1), (V11, INFO.0, INFO.1)],
        &[section(&[policy()])],
    ));
    assert!(why.contains("imports from both"), "{why}");
    let why = err(module(&[("vera:sim@1.3", FRAME.0, FRAME.1)], &[]));
    assert!(
        why.contains("only vera:sim@1.0, vera:sim@1.1 or vera:sim@1.2"),
        "{why}"
    );
}

#[test]
fn the_section_layout_is_checked() {
    let load = |sections: &[Vec<u8>]| err(module(&[(V11, INFO.0, INFO.1)], sections));
    let one = section(&[policy()]);
    assert!(load(&[one.clone(), one.clone()]).contains("appears twice"));
    let mut trailing = one.clone();
    trailing.push(0);
    assert!(load(&[trailing]).contains("trailing"));
    let mut format = one.clone();
    format[0] = 2;
    assert!(load(&[format]).contains("unknown format 2"));
    let nine: Vec<Vec<u8>> = (0..9)
        .map(|i| entry(&format!("m{i}"), (8, 1), &[(8, 1)], 0))
        .collect();
    assert!(load(&[section(&nine)]).contains("limit 8"));
    let dup = section(&[policy(), entry("POLICY", (8, 1), &[(8, 1)], 0)]);
    assert!(load(&[dup]).contains("duplicate name"));
    let bad = |input, outputs: &[(u8, u32)], optional| {
        load(&[section(&[entry("a", input, outputs, optional)])])
    };
    assert!(bad((32, 1), &[(8, 1)], 0).contains("1 × 32 bits"));
    assert!(bad((8, 1), &[(12, 1)], 0).contains("1 × 12 bits"));
    assert!(bad((8, 0), &[(8, 1)], 0).contains("0 × 8 bits"));
    assert!(bad((8, 1), &[(8, 0)], 0).contains("0 × 8 bits"));
    assert!(bad((8, 1), &[], 0).contains("0 outputs"));
    assert!(bad((8, 1), &[(8, 1)], 2).contains("optional byte"));
    let named = |name: &str| load(&[section(&[entry(name, (8, 1), &[(8, 1)], 0)])]);
    assert!(named("").contains("a name of 0 bytes"));
    assert!(named(&"m".repeat(65)).contains("a name of 65 bytes, must be 1 to 64"));
    let longest = section(&[entry(&"m".repeat(64), (8, 1), &[(8, 1)], 0)]);
    assert!(module(&[(V11, INFO.0, INFO.1)], &[longest]).is_ok());
    assert!(load(&[one[..one.len() - 1].to_vec()]).contains("truncated"));
}

#[test]
fn delayed_submit_requires_version_1_2() {
    let why = err(module(
        &[(
            V11,
            "infer_submit_at",
            "(param i32 i32 i32 i32 i32 i32) (result i32)",
        )],
        &[],
    ));
    assert!(why.contains("unknown function infer_submit_at"), "{why}");
}
