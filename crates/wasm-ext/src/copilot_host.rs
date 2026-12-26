//! The `vera:copilot@1.0` imports: what a Copilot guest may call beside the
//! `vera:sim@1.0` reads and orders. They are a table of their own, so the
//! imports of `rules.wasm`, map modules and ordinary bots never change with
//! them. Each charges the same budget as every other host call.

use vera20k_wasm_ext_abi::{copilot_intents_v1, snapshot_v1};

use crate::host::{
    Guest, R, charge, check_buffer, count_arg, deny_in_decide, enter, fail, host, input_buffer,
    read, write,
};
use crate::{ENTRY_COST, HOST_CALL_COST, Invalid, Order, Status};

/// Every `vera:copilot@1.0` import; see [`crate::host::for_each_import`].
macro_rules! for_each_copilot_import {
    ($wrap:ident) => {
        $wrap!(copilot_host, "query_entry", query_entry(actor: i64, target: i64, out: i32) -> i32);
        $wrap!(copilot_host, "submit_entry", submit_entry(actor: i64, target: i64) -> i32);
        $wrap!(copilot_host, "query_factory", query_factory(holder: i64, scope: i32, category: i32, field: i32, out: i32) -> i32);
        $wrap!(copilot_host, "snapshot_capture", snapshot_capture(out: i32, cap: i32, len_out: i32) -> i32);
        $wrap!(copilot_host, "copilot_intents", copilot_intents(out: i32, cap: i32, len_out: i32) -> i32);
        $wrap!(copilot_host, "async_submit", async_submit(ptr: i32, len: i32, out: i32) -> i32);
        $wrap!(copilot_host, "async_receipt", async_receipt(ticket: i64, ack: i32, out: i32) -> i32);
        $wrap!(copilot_host, "order_at", order_at(frame: i32, ordinal: i32, ptr: i32, len: i32, out: i32) -> i32);
    };
}
pub(crate) use for_each_copilot_import;

const _: () = {
    let mut names = [""; vera20k_wasm_ext_abi::COPILOT_IMPORTS.len()];
    let mut idx = 0usize;
    macro_rules! record {
        ($mod:ident, $name:literal, $f:ident ( $($arg:ident : $ty:ty),* ) -> $ret:ty) => {
            assert!(
                idx < names.len(),
                "for_each_copilot_import! has more entries than abi::COPILOT_IMPORTS"
            );
            names[idx] = $name;
            idx += 1;
        };
    }
    for_each_copilot_import!(record);
    assert!(
        idx == names.len(),
        "for_each_copilot_import! has fewer entries than abi::COPILOT_IMPORTS"
    );
    crate::host::assert_import_names_match(vera20k_wasm_ext_abi::COPILOT_IMPORTS, &names);
};

/// Provisional simulation-only context read. No output on a non-Ok status.
pub(crate) fn query_entry(g: &mut dyn Guest, actor: i64, target: i64, out: i32) -> R<i32> {
    let result = enter(g, 0)?.query_entry(actor, target);
    let (value, status) = result.map_err(|error| fail(g, error))?;
    let value = if status == Status::Ok { value } else { 0 };
    write(g, out, &value.to_le_bytes())?;
    Ok(status as i32)
}

/// Mutating context ingress uses the same queue as order; never admitted
/// during a read-only decision callback.
pub(crate) fn submit_entry(g: &mut dyn Guest, actor: i64, target: i64) -> R<i32> {
    deny_in_decide(g, "submit_entry")?;
    let result = enter(g, 0)?.submit_entry(actor, target);
    Ok(result.map_err(|error| fail(g, error))? as i32)
}

pub(crate) fn query_factory(g: &mut dyn Guest, holder: i64, scope: i32, category: i32, field: i32, out: i32) -> R<i32> {
    let result = enter(g, 0)?.query_factory(holder, scope, category, field);
    let (value, status) = result.map_err(|error| fail(g, error))?;
    let value = if status == Status::Ok { value } else { 0 };
    write(g, out, &value.to_le_bytes())?;
    Ok(status as i32)
}

/// All-or-nothing copy. A short buffer receives needed length and no
/// snapshot bytes. The caller can retry in the same synchronous callback.
pub(crate) fn snapshot_capture(g: &mut dyn Guest, out: i32, cap: i32, len_out: i32) -> R<i32> {
    let cap = count_arg(cap, "snapshot capacity").map_err(|e| fail(g, e))?;
    let output = check_buffer(g, out, cap, 1).map_err(|e| fail(g, e))?;
    let length = check_buffer(g, len_out, 1, 4).map_err(|e| fail(g, e))?;
    if output.start < length.end && length.start < output.end {
        return Err(fail(g, Invalid("snapshot output and length overlap".into())));
    }
    let result = enter(g, 0)?.snapshot_capture();
    let (bytes, status) = result.map_err(|e| fail(g, e))?;
    if status != Status::Ok {
        write(g, len_out, &0i32.to_le_bytes())?;
        return Ok(status as i32);
    }
    if bytes.len() > snapshot_v1::MAX_BYTES {
        write(g, len_out, &0i32.to_le_bytes())?;
        return Ok(Status::Refused as i32);
    }
    write(g, len_out, &(bytes.len() as i32).to_le_bytes())?;
    // A bulk copy, charged as one. A picture the call cannot pay for is
    // refused, not a fault: its size is the battle's, not the guest's choice.
    let cost = bytes.len() as u64 / crate::instrument::BULK_BYTES_PER_OP as u64;
    if bytes.len() > cap || cost > g.meter() {
        return Ok(Status::Refused as i32);
    }
    charge(g, cost)?;
    write(g, out, &bytes)?;
    Ok(Status::Ok as i32)
}

pub(crate) fn copilot_intents(g: &mut dyn Guest, out: i32, cap: i32, len_out: i32) -> R<i32> {
    let cap = count_arg(cap, "intent capacity").map_err(|e| fail(g, e))?;
    let output = check_buffer(g, out, cap, 1).map_err(|e| fail(g, e))?;
    let length = check_buffer(g, len_out, 1, 4).map_err(|e| fail(g, e))?;
    if output.start < length.end && length.start < output.end {
        return Err(fail(g, Invalid("intent output and length overlap".into())));
    }
    let result = enter(g, 0)?.copilot_intents();
    let (bytes, status) = result.map_err(|e| fail(g, e))?;
    if status != Status::Ok {
        write(g, len_out, &0i32.to_le_bytes())?;
        return Ok(status as i32);
    }
    if bytes.len() > copilot_intents_v1::MAX_BYTES {
        write(g, len_out, &0i32.to_le_bytes())?;
        return Ok(Status::Refused as i32);
    }
    charge(g, bytes.len() as u64)?;
    write(g, len_out, &(bytes.len() as i32).to_le_bytes())?;
    if bytes.len() > cap {
        return Ok(Status::Refused as i32);
    }
    write(g, out, &bytes)?;
    Ok(Status::Ok as i32)
}

pub(crate) fn async_submit(g: &mut dyn Guest, ptr: i32, len: i32, out: i32) -> R<i32> {
    deny_in_decide(g, "async_submit")?;
    check_buffer(g, out, 1, 8).map_err(|e| fail(g, e))?;
    let range = input_buffer(g, ptr, len)?;
    if range.len() > Order::HEADER + Order::MAX_UNITS * 8 {
        write(g, out, &0i64.to_le_bytes())?;
        return Ok(Status::Refused as i32);
    }
    let unit_cost = (range.len().saturating_sub(Order::HEADER) / 8) as u64 * ENTRY_COST;
    charge(g, HOST_CALL_COST.saturating_add(unit_cost))?;
    let order = Order::parse(&read(g, range)).map_err(|e| fail(g, e))?;
    let result = host(g)?.async_submit(&order);
    let (value, status) = result.map_err(|e| fail(g, e))?;
    write(g, out, &(if status == Status::Ok { value } else { 0 }).to_le_bytes())?;
    Ok(status as i32)
}

pub(crate) fn async_receipt(g: &mut dyn Guest, ticket: i64, ack: i32, out: i32) -> R<i32> {
    deny_in_decide(g, "async_receipt")?;
    check_buffer(g, out, 1, 8).map_err(|e| fail(g, e))?;
    if ticket <= 0 || !matches!(ack, 0 | 1) {
        write(g, out, &0i64.to_le_bytes())?;
        return Ok(Status::Refused as i32);
    }
    charge(g, HOST_CALL_COST)?;
    let result = host(g)?.async_receipt(ticket, ack == 1);
    let (value, status) = result.map_err(|e| fail(g, e))?;
    write(g, out, &(if status == Status::Ok { value } else { 0 }).to_le_bytes())?;
    Ok(status as i32)
}

pub(crate) fn order_at(g: &mut dyn Guest, frame: i32, ordinal: i32, ptr: i32, len: i32, out: i32) -> R<i32> {
    deny_in_decide(g, "order_at")?;
    check_buffer(g, out, 1, 8).map_err(|e| fail(g, e))?;
    let range = input_buffer(g, ptr, len)?;
    if ordinal < 0 || range.len() > Order::HEADER + Order::MAX_UNITS * 8 {
        write(g, out, &0i64.to_le_bytes())?;
        return Ok(Status::Refused as i32);
    }
    let unit_cost = ((range.len().saturating_sub(Order::HEADER) / 8) as u64) * ENTRY_COST;
    charge(g, HOST_CALL_COST.saturating_add(unit_cost))?;
    let bytes = read(g, range);
    let order = Order::parse(&bytes).map_err(|e| fail(g, e))?;
    let result = host(g)?.order_at(frame as u32, ordinal as u32, &order);
    let (code, status) = result.map_err(|e| fail(g, e))?;
    write(g, out, &(if status == Status::Ok { code } else { 0 }).to_le_bytes())?;
    Ok(status as i32)
}
