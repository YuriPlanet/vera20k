//! `rules.wasm` of the house-control demo (RFC 0001 0.3.0): the client
//! panel's toggles arrive as one-byte messages and switch the sender
//! house's production controls on and off. Every switch runs on the
//! simulation side, so the change goes through the command stream and plays
//! the same in a network match and its replay.
//!
//! | Message | Toggle | API |
//! | --- | --- | --- |
//! | 1 | Instant production, every factory kind | house property `InstantProduction` |
//! | 2 | Prerequisites, tech level and country off | house property `IgnorePrerequisites` |
//! | 3 | Build times ×0.25 | a house `BuildTimeMultiplier` modifier (group 7) |
//! | 4 | `[General] BuildSpeed=` 0.05, for everyone | `rules_set` during the match |
//! | 5 | The Kirov (`ZEP`) for this house whatever its side | `ProductionAllowed` answer 2 |
//!
//! The house's switches are the bits of its `HouseControl.State` variable,
//! the world's BuildSpeed is `HouseControl.FastWorld`; the client panel
//! reads both. Build with `cargo build --release` in
//! `sdk/examples/house-control`, then copy
//! `target/wasm32-unknown-unknown/release/house_control_rules.wasm` to the
//! mod folder as `rules.wasm` (README).
#![no_std]

use core::sync::atomic::{AtomicU64, Ordering};

use vera20k_sdk::prelude::*;
use vera20k_sdk::set;

vera20k_sdk::vars! {
    // Private: only the house's own player reads its switches.
    pub static STATE: HouseVar = ("HouseControl.State", Private, 0);
    pub static FAST_WORLD: GlobalVar = ("HouseControl.FastWorld", Public, 0);
}

const INSTANT: i64 = 1;
const PREREQUISITES: i64 = 2;
const QUICK: i64 = 4;
const GRANT: i64 = 8;

/// Every factory kind's bit (`Factory.<Kind>` order).
const ALL_KINDS: i64 = 0b11_1111;
/// The exclusion group of the build-time modifier: adding again replaces it.
const QUICK_GROUP: i32 = 7;
/// The `decide_sync` key of the `ProductionAllowed` trigger.
const GRANT_KEY: i32 = 1;
const GRANTED_TYPE: &str = "ZEP";
const FAST_BUILD_SPEED: &str = "0.05";
/// Retail `[General] BuildSpeed=`, when the rules text cannot be read back.
const RETAIL_BUILD_SPEED: &str = ".7";

/// The houses (array index < 64) the Kirov is granted to. Module memory is
/// saved and hashed, and the decision handler may read it.
static GRANTED: AtomicU64 = AtomicU64::new(0);
/// `[General] BuildSpeed=` as the scenario loaded it, as text.
static mut BUILD_SPEED: [u8; 32] = [0; 32];
static mut BUILD_SPEED_LEN: usize = 0;

fn start() {
    // The ProductionAllowed decision for the Kirov alone: bound to its type,
    // the engine asks once per frame per house for it and no other type.
    let Ok(zep) = TypeRef::techno_type(GRANTED_TYPE) else {
        log("house-control: no ZEP");
        return;
    };
    match Trigger::on(Event::PRODUCTION_ALLOWED).decide_sync(GRANT_KEY) {
        Ok(trigger) => {
            if trigger.bind(zep).is_err() {
                log("house-control: binding the grant failed");
            }
        }
        Err(_) => log("house-control: the grant trigger was refused"),
    }
    let mut buf = [0u8; 32];
    if let Ok(text) = Rules::get("General", "BuildSpeed", &mut buf) {
        let len = text.len().min(32);
        // SAFETY: one thread; set once at scenario start.
        unsafe {
            BUILD_SPEED[..len].copy_from_slice(&text.as_bytes()[..len]);
            BUILD_SPEED_LEN = len;
        }
    }
}

fn loaded_build_speed() -> &'static str {
    // SAFETY: one thread; written only in `start`.
    let (bytes, len) = unsafe { (&*core::ptr::addr_of!(BUILD_SPEED), BUILD_SPEED_LEN) };
    match core::str::from_utf8(&bytes[..len]) {
        Ok(text) if !text.is_empty() => text,
        _ => RETAIL_BUILD_SPEED,
    }
}

/// A house's array index from its reference.
fn index(house: House) -> u32 {
    (house.0 & ((1 << 47) - 1)) as u32
}

/// One message from this mod's client module. `sender` is the house the
/// engine put on the command; the byte is untrusted.
fn handle_message(sender: House, data: &[u8]) {
    let [op] = data else {
        return;
    };
    let state = STATE.get(sender).unwrap_or(0);
    let toggled = match op {
        1 => {
            let on = state & INSTANT == 0;
            set(
                sender,
                Prop::InstantProduction,
                if on { ALL_KINDS } else { 0 },
            )
            .map(|()| INSTANT)
        }
        2 => {
            let on = state & PREREQUISITES == 0;
            set(sender, Prop::IgnorePrerequisites, i64::from(on)).map(|()| PREREQUISITES)
        }
        3 => {
            if state & QUICK == 0 {
                Action::modify(
                    sender,
                    Prop::BuildTimeMultiplier,
                    ModifierOp::Multiply,
                    fixed(0.25),
                    -1,
                    QUICK_GROUP,
                )
                .map(|_| QUICK)
            } else {
                Action::remove_modifiers(sender, QUICK_GROUP, Some(Prop::BuildTimeMultiplier))
                    .map(|()| QUICK)
            }
        }
        4 => {
            let fast = FAST_WORLD.get().unwrap_or(0) == 0;
            let value = if fast {
                FAST_BUILD_SPEED
            } else {
                loaded_build_speed()
            };
            if Rules::set("General", "BuildSpeed", value).is_ok() {
                let _ = FAST_WORLD.set(i64::from(fast));
            } else {
                log("house-control: BuildSpeed was refused");
            }
            return;
        }
        5 => {
            let bit = 1u64.checked_shl(index(sender)).unwrap_or(0);
            if bit == 0 {
                return;
            }
            GRANTED.fetch_xor(bit, Ordering::Relaxed);
            Ok(GRANT)
        }
        _ => return,
    };
    match toggled {
        Ok(bit) => {
            let _ = STATE.set(sender, state ^ bit);
        }
        Err(status) => log(match status {
            Status::Refused => "house-control: refused",
            _ => "house-control: the toggle failed",
        }),
    }
}

/// `ProductionAllowed` for the Kirov: 2 for a granted house lets it past
/// its prerequisites and side; otherwise the previous answer stands.
fn grant(mut decision: ProductionAllowedDecision) {
    let bit = 1u64.checked_shl(index(decision.house())).unwrap_or(0);
    if GRANTED.load(Ordering::Relaxed) & bit != 0 {
        decision.set_result(2);
    }
}

vera20k_sdk::on_scenario_start!(start);
vera20k_sdk::on_decide!(GRANT_KEY => grant);
vera20k_sdk::on_message!(shared_delivery: handle_message);
