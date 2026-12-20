// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The sandbox for Wasm extension modules ([RFC 0001](../../../docs/en/rfcs/0001-wasm-extension-modules.md)).
//!
//! A simulation module (`rules.wasm`) is checked, compiled and called under
//! an operation budget, and reaches the game only through [`SimHost`]. It
//! covers `frame`, `budget_left`, `random`, `log`, `has_kind`, `lookup`, `name_of`, `get`,
//! `get_many`, `set`, `modify`, `unmodify`, `var_get`, `var_set`, `find`,
//! `action`, the four `trigger_*` imports, `rules_get`, `rules_set` and
//! `order`, `ini_register` and `send_notify`, calls `on_rules`, delivers
//! `on_events` batches ([`triggers`]) and client messages (`on_message`,
//! RFC 0001 section 10), asks `on_decide` for decisions ([`decide`]) and
//! reads the `vera.vars`, `vera.actions`, `vera.notify` and `vera.delivery`
//! sections ([`sections`]). A client module (`ui.wasm`, [`ClientModuleOn`])
//! runs under `vera:client@1.0` and reaches the game through [`ClientHost`]
//! ([`client`]). Desktop builds run modules with Wasmtime, WASI and Horizon with wasmi,
//! and the browser with its WebAssembly engine, all after the same rewrite.
//!
//! ABI deviation from RFC 0.0.14: an import that returns a value and a status
//! takes a trailing `out` pointer for the value and returns the status. Stable
//! Rust lowers a returned pair to a hidden result pointer and AssemblyScript
//! has no multi-value imports, so neither official SDK language could import
//! the RFC's `(value, status)` signatures. `frame` and `budget_left` cannot
//! fail and return their values directly. See [`IMPORTS`].

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod browser;
mod client_host;
mod client_module;
mod decoder_host;
mod decoder_module;
mod host;
mod infer_host;
mod instrument;
mod module;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod native;

pub use vera20k_wasm_ext_abi::{
    ATOMIC_ACTIONS, ActionParams, Area, CLAUSE_COST, Clause, ClauseSubject, ClientEvent,
    ClientEventRecord, ClientHost, DELIVERED_EVENTS, DOMAIN_ABILITIES, DOMAIN_ALL, DOMAIN_FORCES,
    DOMAIN_PRODUCTION, DOMAIN_SUPER_WEAPONS, DecideRecord, ENGAGE_ILLEGAL, ENGAGE_NO_DAMAGE,
    ENGAGE_OK, ENGAGE_OUT_OF_RANGE, ENTRY_COST, EventRecord, Export, FACTORY_KINDS,
    FIRST_ATOMIC_ACTION, FIRST_DELIVERED_EVENT, Fault, FindPage, HIGH_CLAUSE_COST,
    HIGH_COST_PROPERTIES, HOST_CALL_COST, IMPORTS, INFER_IMPORTS, INFER_IMPORTS_1_2, INI_EVENT,
    INI_KEY, INI_REGISTRY, INI_SECTIONS, Invalid, Limits, LoadError, MAX_INI_NAME,
    MAX_INI_REGISTRATIONS, MAX_MESSAGE_BYTES, MAX_MODEL_NAME, MAX_MODELS, MAX_NOTIFIES_PER_FRAME,
    MAX_NOTIFY_BYTES, MAX_SCAN, MESSAGE_WINDOW, MESSAGES_PER_FRAME, MESSAGES_PER_WINDOW, ModelDecl,
    ModelTensor, ModuleState, NAME_ACTION_KIND, NAME_ANIM, NAME_COUNTRY, NAME_HOTKEY, NAME_KINDS,
    NAME_MODULE_EVENT, NAME_NOTIFY, NAME_OVERLAY, NAME_PARTICLE_SYSTEM, NAME_PROJECTILE,
    NAME_PROPERTY, NAME_STRING, NAME_SUPER_WEAPON, NAME_TEAM_TYPE, NAME_TECHNO_TYPE, NAME_VARIABLE,
    NAME_VOXEL_ANIM, NAME_WARHEAD, NAME_WEAPON, NodeInit, Op, Order, PAGE_BYTES, PROPERTIES, Query,
    SCAN_COST, SCOPE_CELLS, SCOPE_HOUSES, SCOPE_MODIFIERS, SCOPE_OBJECTS, SCOPE_SUPER_WEAPONS,
    SCOPE_TYPES, SCOPES, SIM_IMPORT_MODULE, SIM_IMPORT_MODULE_1_1, SIM_IMPORT_MODULE_1_2,
    SKIPS_PER_OP, STOCK_ACTIONS, STOCK_EVENTS, SimHost, Source, Status, TABLE_ACTION,
    TABLE_NAME_KIND, TABLE_PROPERTY, TABLE_SCOPE, TriggerDef, VarDecl, VarScope, Visibility,
    action_kind_id, action_kind_name, client, command_issuer, decide, decoder, event_kind_id,
    ini_name_valid, notify_id, property_id, property_name, refuse_reason, routine_kind, triggers,
};

pub use vera20k_int_infer as int_infer;
pub use vera20k_wasm_ext_abi::{
    INFER_FRAME_BYTES, INFER_FRAME_WORK, INFER_INFO_BYTES, INFER_INFO_OUTPUT_BYTES,
    INFER_PENDING_BYTES, INFER_PENDING_WORK, INFER_RUN_WORK, INFER_WORK_PER_OP, InferRequest,
    InferState, MAX_INFER_DELAY, MAX_INFER_ROWS, MAX_SLOW_REQUESTS,
};

pub use client_module::ClientModuleOn;
pub use decoder_module::DecoderModuleOn;
pub use module::{MAX_BATCH, SimModuleOn};
pub mod sections;

/// A simulation module on this platform's runtime: Wasmtime on the
/// desktop, wasmi on WASI and Horizon, and the browser's own WebAssembly engine in the
/// browser. All run the same rewritten bytes ([`instrument`]) and give identical results.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub type SimModule = SimModuleOn<native::Embedded>;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub type SimModule = SimModuleOn<browser::Browser>;

/// A client module on this platform's runtime, as [`SimModule`] is.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub type ClientModule = ClientModuleOn<native::Embedded>;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub type ClientModule = ClientModuleOn<browser::Browser>;

/// A content decoder on this platform's runtime, as [`SimModule`] is.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub type DecoderModule = DecoderModuleOn<native::Embedded>;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub type DecoderModule = DecoderModuleOn<browser::Browser>;

#[cfg(test)]
mod decoder_tests;
#[cfg(test)]
mod sandbox_tests;

#[cfg(test)]
mod trigger_tests;

#[cfg(test)]
mod decide_tests;

#[cfg(test)]
mod rewrite_tests;

#[cfg(test)]
mod client_tests;

#[cfg(test)]
mod message_tests;

#[cfg(test)]
mod models_tests;

#[cfg(test)]
mod infer_tests;
