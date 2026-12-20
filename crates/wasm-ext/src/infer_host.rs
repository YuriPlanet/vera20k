//! Inference imports for simulation API 1.1 and 1.2 (RFC 0003).
//! A ticket's frame and input are authoritative. Background evaluation
//! can save CPU time on the simulation thread without changing charges.

#[cfg(not(any(target_arch = "wasm32", target_os = "horizon", target_os = "wasi")))]
mod background;

use std::sync::Arc;

use vera20k_int_infer::Package;

use crate::host::{Guest, R, charge, check_buffer, count_arg, fail, host, read, write};
use crate::{
    Export, HOST_CALL_COST, INFER_FRAME_BYTES, INFER_FRAME_WORK, INFER_INFO_BYTES,
    INFER_INFO_OUTPUT_BYTES, INFER_PENDING_BYTES, INFER_RUN_WORK, INFER_WORK_PER_OP, InferRequest,
    InferState, Invalid, MAX_INFER_ROWS, ModelDecl, Status,
};

/// What a module's inference imports keep: the bound packages, the
/// requests waiting and this frame's use of the limits.
#[derive(Debug, Default)]
pub(crate) struct Inference {
    /// One per `vera.models` entry; `None` for an optional model the match
    /// does not bind.
    pub models: Vec<Option<Arc<Package>>>,
    pub state: InferState,
    #[cfg(not(any(target_arch = "wasm32", target_os = "horizon", target_os = "wasi")))]
    background: background::Background,
    /// The frame the counts below belong to. Saves resume at frame
    /// boundaries, so they are not saved.
    frame: Option<i32>,
    /// Static work of every call this frame, and of `infer_run` calls.
    work: u64,
    run_work: u64,
    /// Request and response bytes of this frame's calls.
    bytes: u64,
}

impl Inference {
    pub(crate) fn restore(&mut self, state: InferState) {
        self.clear();
        self.frame = None;
        for request in state.pending {
            self.enqueue(request);
        }
        self.state.next_ticket = state.next_ticket;
    }

    fn enqueue(&mut self, request: InferRequest) {
        #[cfg(not(any(target_arch = "wasm32", target_os = "horizon", target_os = "wasi")))]
        if let Some(package) = &self.models[request.model as usize] {
            self.background.submit(&request, package);
        }
        self.state.pending.push(request);
    }

    pub(crate) fn discard_through(&mut self, frame: i32) {
        self.state.pending.retain(|r| {
            if r.due() > i64::from(frame) {
                return true;
            }
            #[cfg(not(any(target_arch = "wasm32", target_os = "horizon", target_os = "wasi")))]
            self.background.discard(r.ticket);
            false
        });
    }

    pub(crate) fn clear(&mut self) {
        #[cfg(not(any(target_arch = "wasm32", target_os = "horizon", target_os = "wasi")))]
        self.background.clear();
        self.state.pending.clear();
    }

    fn result(&mut self, request: &InferRequest, package: &Package, out_len: usize) -> Vec<u8> {
        #[cfg(not(any(target_arch = "wasm32", target_os = "horizon", target_os = "wasi")))]
        if let Some(bytes) = self.background.take(request) {
            return bytes;
        }
        evaluate(package, &request.input, out_len)
    }

    fn roll_to(&mut self, frame: i32) {
        if self.frame != Some(frame) {
            self.frame = Some(frame);
            self.work = 0;
            self.run_work = 0;
            self.bytes = 0;
        }
    }
}

/// Whether `package` has the interface `decl` declares: format, contract,
/// request row and outputs.
pub(crate) fn matches(decl: &ModelDecl, package: &Package) -> Result<(), String> {
    use vera20k_int_infer::package::FORMAT;
    if (decl.package_format, decl.contract) != (FORMAT, package.contract()) {
        return Err(format!(
            "{} wants package format {} and contract {}, the package has {FORMAT} and {}",
            decl.name,
            decl.package_format,
            decl.contract,
            package.contract()
        ));
    }
    let model = &package.model;
    let tensor = |index: usize| {
        let value = model.values()[index];
        (value.dtype.bits(), value.len as u64)
    };
    let declared = |t: &crate::ModelTensor| (t.bits, u64::from(t.len));
    let outputs: Vec<_> = model.outputs().iter().map(|o| tensor(*o)).collect();
    let wanted: Vec<_> = decl.outputs.iter().map(declared).collect();
    if tensor(0) != declared(&decl.input) || outputs != wanted {
        return Err(format!(
            "{} declares input {:?} and outputs {wanted:?} (bits, length); the package has {:?} and {outputs:?}",
            decl.name,
            declared(&decl.input),
            tensor(0),
        ));
    }
    Ok(())
}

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

fn bound(g: &dyn Guest, model: usize) -> Option<Arc<Package>> {
    g.ctx().infer.models.get(model).cloned().flatten()
}

/// `on_rules` has no inference; `vera_init` only `infer_info`.
fn unavailable(g: &dyn Guest, in_init: bool) -> bool {
    match g.ctx().export {
        Some(Export::Rules) => true,
        Some(Export::Init) => in_init,
        _ => false,
    }
}

/// `submit` and `take` queue state, a write unavailable in `on_decide`.
fn deny_in_decide(g: &mut dyn Guest, import: &str) -> R<()> {
    if g.ctx().export == Some(Export::Decide) {
        return Err(fail(
            g,
            Invalid(format!("{import} is unavailable in on_decide")),
        ));
    }
    Ok(())
}

fn check(g: &mut dyn Guest, ptr: i32, len: usize) -> R<()> {
    check_buffer(g, ptr, len, 1).map_err(|e| fail(g, e))?;
    Ok(())
}

pub(crate) fn infer_info(
    g: &mut dyn Guest,
    model: i32,
    out: i32,
    cap: i32,
    len_out: i32,
) -> R<i32> {
    let cap = count_arg(cap, "capacity").map_err(|e| fail(g, e))?;
    check(g, out, cap)?;
    check(g, len_out, 4)?;
    let model = declared(g, model)?;
    charge(g, HOST_CALL_COST)?;
    if unavailable(g, false) {
        return Ok(Status::Unsupported as i32);
    }
    let Some(package) = bound(g, model) else {
        return Ok(Status::NotFound as i32);
    };
    let record = info_record(&package);
    charge(g, record.len() as u64)?;
    write(g, len_out, &(record.len() as i32).to_le_bytes())?;
    if record.len() > cap {
        return Ok(Status::Refused as i32);
    }
    write(g, out, &record)?;
    Ok(Status::Ok as i32)
}

/// `InferInfo` (appendix, "Inference layouts").
pub(crate) fn info_record(package: &Package) -> Vec<u8> {
    use vera20k_int_infer::package::FORMAT;
    let model = &package.model;
    let input = model.input();
    let outputs = model.outputs();
    let mut b = Vec::with_capacity(INFER_INFO_BYTES + outputs.len() * INFER_INFO_OUTPUT_BYTES);
    b.extend_from_slice(&FORMAT.to_le_bytes());
    b.extend_from_slice(&package.contract().to_le_bytes());
    b.extend_from_slice(&[input.dtype.bits(), 0]);
    b.extend_from_slice(&(outputs.len() as u16).to_le_bytes());
    b.extend_from_slice(&(input.len as u32).to_le_bytes());
    b.extend_from_slice(&input.scale.to_le_bytes());
    b.extend_from_slice(&model.static_work().to_le_bytes());
    b.extend_from_slice(&MAX_INFER_ROWS.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    for o in outputs {
        let value = model.values()[*o];
        b.extend_from_slice(&[value.dtype.bits(), 0, 0, 0]);
        b.extend_from_slice(&(value.len as u32).to_le_bytes());
        b.extend_from_slice(&value.scale.to_le_bytes());
    }
    b
}

/// A request that passed the checks every evaluation shares, with its
/// input copied and the evaluation charged.
struct Accepted {
    package: Arc<Package>,
    rows: u32,
    input: Vec<u8>,
    out_len: usize,
}

/// The common part of `infer_run` and `infer_submit`, after the argument
/// checks and the call's base cost: `Err(status)` refuses the call, which
/// keeps running.
fn accept(
    g: &mut dyn Guest,
    model: usize,
    rows: i32,
    input: i32,
    in_len: usize,
    cap: Option<usize>,
    delay: i32,
) -> R<Result<Accepted, Status>> {
    let Some(package) = bound(g, model) else {
        return Ok(Err(Status::NotFound));
    };
    let m = &package.model;
    let Some(rows) = u32::try_from(rows)
        .ok()
        .filter(|r| (1..=MAX_INFER_ROWS).contains(r))
    else {
        return Ok(Err(Status::Refused));
    };
    // Sizes in u64: a row may hold up to 2^31 − 1 bytes, which a 32-bit
    // `usize` cannot multiply by `rows`.
    let out_len = u64::from(rows) * m.output_row_bytes() as u64;
    if in_len as u64 != u64::from(rows) * m.input_row_bytes() as u64
        || cap.is_some_and(|cap| (cap as u64) < out_len)
    {
        return Ok(Err(Status::Refused));
    }
    // The frame's limits, before anything is copied.
    let frame = host(g)?.frame();
    let work = u64::from(rows).saturating_mul(m.static_work());
    let bytes = in_len as u64 + out_len;
    if work > INFER_FRAME_WORK {
        return Ok(Err(Status::Refused));
    }
    if cap.is_none() {
        let Some(due) = frame.checked_add(delay) else {
            return Ok(Err(Status::Refused));
        };
        let infer = &g.ctx().infer;
        let mut pending_work = work;
        let mut due_work = work;
        let mut due_bytes = bytes;
        let mut slow = usize::from(delay > 1);
        for r in &infer.state.pending {
            let Some(p) = infer.models[r.model as usize].as_ref() else {
                return Ok(Err(Status::Refused));
            };
            let cost = u64::from(r.rows) * p.model.static_work();
            pending_work += cost;
            slow += usize::from(r.delay_minus_one != 0);
            if r.due() == i64::from(due) {
                due_work += cost;
                due_bytes +=
                    r.input.len() as u64 + u64::from(r.rows) * p.model.output_row_bytes() as u64;
            }
        }
        if slow > crate::MAX_SLOW_REQUESTS
            || pending_work > crate::INFER_PENDING_WORK
            || due_work > INFER_FRAME_WORK
            || due_bytes > INFER_FRAME_BYTES
            || infer.state.pending_bytes() + in_len as u64 > INFER_PENDING_BYTES
        {
            return Ok(Err(Status::Refused));
        }
    }
    let infer = &mut g.ctx_mut().infer;
    infer.roll_to(frame);
    let run_work = if cap.is_some() { work } else { 0 };
    if infer.work + work > INFER_FRAME_WORK
        || infer.run_work + run_work > INFER_RUN_WORK
        || infer.bytes + bytes > INFER_FRAME_BYTES
    {
        return Ok(Err(Status::Refused));
    }
    charge(g, in_len as u64)?;
    let range = check_buffer(g, input, in_len, 1).map_err(|e| fail(g, e))?;
    let data = read(g, range);
    if m.check_input(&data).is_err() {
        return Ok(Err(Status::Refused));
    }
    charge(g, work.div_ceil(INFER_WORK_PER_OP))?;
    let infer = &mut g.ctx_mut().infer;
    infer.work += work;
    infer.run_work += run_work;
    infer.bytes += bytes;
    Ok(Ok(Accepted {
        package,
        rows,
        input: data,
        // Within the frame's byte limit.
        out_len: out_len as usize,
    }))
}

/// Evaluates checked rows.
fn evaluate(package: &Package, input: &[u8], out_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(out_len);
    // The input was checked when it was accepted or restored, and a
    // package does not change during a match.
    let result = package.model.run(input, &mut out);
    debug_assert!(result.is_ok(), "a checked request is refused: {result:?}");
    out
}

pub(crate) fn infer_run(
    g: &mut dyn Guest,
    model: i32,
    rows: i32,
    input: i32,
    in_len: i32,
    out: i32,
    cap: i32,
) -> R<i32> {
    let in_len = count_arg(in_len, "input length").map_err(|e| fail(g, e))?;
    let cap = count_arg(cap, "capacity").map_err(|e| fail(g, e))?;
    check(g, input, in_len)?;
    check(g, out, cap)?;
    let model = declared(g, model)?;
    charge(g, HOST_CALL_COST)?;
    if unavailable(g, true) {
        return Ok(Status::Unsupported as i32);
    }
    let accepted = match accept(g, model, rows, input, in_len, Some(cap), 0)? {
        Ok(accepted) => accepted,
        Err(status) => return Ok(status as i32),
    };
    let result = evaluate(&accepted.package, &accepted.input, accepted.out_len);
    charge(g, result.len() as u64)?;
    write(g, out, &result)?;
    Ok(Status::Ok as i32)
}

pub(crate) fn infer_submit(
    g: &mut dyn Guest,
    model: i32,
    rows: i32,
    input: i32,
    in_len: i32,
    ticket_out: i32,
) -> R<i32> {
    infer_submit_at(g, model, rows, input, in_len, 1, ticket_out)
}

pub(crate) fn infer_submit_at(
    g: &mut dyn Guest,
    model: i32,
    rows: i32,
    input: i32,
    in_len: i32,
    k: i32,
    ticket_out: i32,
) -> R<i32> {
    deny_in_decide(g, "infer_submit")?;
    let in_len = count_arg(in_len, "input length").map_err(|e| fail(g, e))?;
    check(g, input, in_len)?;
    check(g, ticket_out, 4)?;
    let model = declared(g, model)?;
    charge(g, HOST_CALL_COST)?;
    if unavailable(g, true) {
        return Ok(Status::Unsupported as i32);
    }
    if !(1..=crate::MAX_INFER_DELAY).contains(&k) {
        return Ok(Status::Refused as i32);
    }
    let accepted = match accept(g, model, rows, input, in_len, None, k)? {
        Ok(accepted) => accepted,
        Err(status) => return Ok(status as i32),
    };
    let frame = host(g)?.frame();
    let state = &mut g.ctx_mut().infer.state;
    let ticket = state.next_ticket;
    // Wraps past u32::MAX requests, skipping 0.
    state.next_ticket = ticket.checked_add(1).unwrap_or(1);
    while state.pending.iter().any(|r| r.ticket == state.next_ticket) {
        state.next_ticket = state.next_ticket.checked_add(1).unwrap_or(1);
    }
    g.ctx_mut().infer.enqueue(InferRequest {
        ticket,
        model: model as u32,
        rows: accepted.rows,
        frame,
        delay_minus_one: (k - 1) as u8,
        input: accepted.input,
    });
    write(g, ticket_out, &ticket.to_le_bytes())?;
    Ok(Status::Ok as i32)
}

pub(crate) fn infer_take(g: &mut dyn Guest, ticket: i32, out: i32, cap: i32) -> R<i32> {
    deny_in_decide(g, "infer_take")?;
    let cap = count_arg(cap, "capacity").map_err(|e| fail(g, e))?;
    check(g, out, cap)?;
    charge(g, HOST_CALL_COST)?;
    if unavailable(g, true) {
        return Ok(Status::Unsupported as i32);
    }
    let ticket = ticket as u32;
    let frame = host(g)?.frame();
    let infer = &g.ctx().infer;
    let Some(index) = infer.state.pending.iter().position(|r| r.ticket == ticket) else {
        return Ok(Status::Gone as i32);
    };
    let request = &infer.state.pending[index];
    if request.due() > i64::from(frame) {
        return Ok(Status::Refused as i32);
    }
    if request.due() < i64::from(frame) {
        return Ok(Status::Gone as i32);
    }
    let Some(package) = infer.models.get(request.model as usize).cloned().flatten() else {
        return Ok(Status::Gone as i32);
    };
    let out_len = u64::from(request.rows) * package.model.output_row_bytes() as u64;
    if (cap as u64) < out_len {
        return Ok(Status::Refused as i32);
    }
    // Within the byte limit of the submit's frame.
    let out_len = out_len as usize;
    let request = g.ctx_mut().infer.state.pending.remove(index);
    let result = g.ctx_mut().infer.result(&request, &package, out_len);
    charge(g, result.len() as u64)?;
    write(g, out, &result)?;
    Ok(Status::Ok as i32)
}
