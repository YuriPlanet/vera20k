//! The `vera:sim@1.1` inference imports (RFC 0003 section 1). A module
//! reaches them only through `vera:sim@1.1`; `model` is an index into its
//! `vera.models` section, and an index past it is an invalid argument.

use crate::host::Guest;
use crate::host::{R, charge, fail};
use crate::{HOST_CALL_COST, Invalid, Status};

/// The declared model `model`, or an invalid argument.
fn declared(g: &mut dyn Guest, model: i32) -> R<usize> {
    let count = g.ctx().sections.models.len();
    match usize::try_from(model).ok().filter(|m| *m < count) {
        Some(model) => Ok(model),
        None => Err(fail(
            g,
            Invalid(format!("model {model}, the module declares {count}")),
        )),
    }
}

pub(crate) fn infer_info(
    g: &mut dyn Guest,
    model: i32,
    _out: i32,
    _cap: i32,
    _len_out: i32,
) -> R<i32> {
    declared(g, model)?;
    charge(g, HOST_CALL_COST)?;
    Ok(Status::Unsupported as i32)
}

pub(crate) fn infer_run(
    g: &mut dyn Guest,
    model: i32,
    _rows: i32,
    _input: i32,
    _in_len: i32,
    _out: i32,
    _cap: i32,
) -> R<i32> {
    declared(g, model)?;
    charge(g, HOST_CALL_COST)?;
    Ok(Status::Unsupported as i32)
}

pub(crate) fn infer_submit(
    g: &mut dyn Guest,
    model: i32,
    _rows: i32,
    _input: i32,
    _in_len: i32,
    _ticket_out: i32,
) -> R<i32> {
    declared(g, model)?;
    charge(g, HOST_CALL_COST)?;
    Ok(Status::Unsupported as i32)
}

pub(crate) fn infer_take(g: &mut dyn Guest, _ticket: i32, _out: i32, _cap: i32) -> R<i32> {
    charge(g, HOST_CALL_COST)?;
    Ok(Status::Unsupported as i32)
}
