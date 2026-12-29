# F1d eight-stage trace: gaps and next-GUI capture plan

Status 2026-12-27: **gap/plan only; no new trace fields are implemented** on top of
`1c719c0fcd`. F1d's native GUI input loop remains **BLOCKED-CUA**: no GUI action was
retried and no acceptance checkbox is earned here. The existing server-side
Deploy evidence and the `f1d_acceptance.mjs` capture/check path stay valid for
what they already prove (state/view result and admission), not for pointer or
keyboard provenance.

## What exists at 1c719c0f

The GUI log today has useful but disconnected facts:

- `spatial first view request: (x, y) WxH; local map MWxMH` — emitted by the
  spatial connection; it is a first-view diagnostic, not tied to an input;
- `spatial native preview received first verified view: server tick N, actors N,
  local tick remains 0` (`sim_host.rs:417`) — no actor identity or trace;
- `spatial order submitted: client_order_id N, observed tick T, order {...}`
  (`SimHost::submit_spatial_order`, `sim_host.rs:311`) — the order JSON carries
  the MCV id, and `client_order_id` is the only command correlation today;
- `spatial order admitted: client_order_id N, observed tick T, admission tick A,
  sequence S; execution awaits a verified view` (`service_spatial_preview`,
  `sim_host.rs:431-433`) — the receipt is for that client order.

`spatial_gateway_rejected` / `spatial preview start failed` / `spatial preview stopped`
and the order refusal lines are failure diagnostics, not eight-stage events.

## Eight-stage matrix

| # | stage | evidence at 1c719c0f | gap / candidate hook |
|---|---|---|---|
| 1 | native_input_received | none | Add a trace allocation at the **native window event arm** (`app/handler.rs:718` mouse, `:1344` key), before the shared handlers, and only when `spatial_preview_active()`. Do not put this in `input_driver::handle_mouse_input` / `in_game_key_edge` alone: capture/replay callers (`app/frame.rs`, shell capture, live/battle) enter the same functions but are not native GUI input. Record input kind/button/edge/cursor or physical key; the native arm is the provenance boundary. |
| 2 | selection_changed | none; selection is local presentation state | In `input::dispatch::selection::apply_selection_mutation_with_beacon_policy` at the spatial branch (`selection.rs:455`, `set_spatial_selection`) log the ordered selected actor ids and selected boolean. That branch is tested by `spatial_selection_mutation_is_presentation_only`. Needs the same action context; no command is generated if selection only clears. |
| 3 | native_command_generated | none (only warn on unsupported) | At `input::context_order::finish_order` after the single queued semantic command is established and before `sim_host.submit_spatial_order` (`context_order/orders.rs:732` onward); also cover `CommandBus::schedule` (`input/commands.rs:1402`) for paths that do not go through `finish_order`, e.g. the D-key `SynchronizedRecord` path. Log the canonical payload (`deploy`, actor id), command owner and trace id. Should be emitted once per accepted generated command, not per mouse movement. |
| 4 | spatial_order_submitted | existing `sim_host.rs:311` | Extend with `trace`, `session`, `actor_id`, `client_order_id` (the order JSON already exists). The trace is allocated in stage 1 and must travel in `SpatialOrderRecord`, not be inferred from wall-clock order. |
| 5 | server_order_queued | existing receipt log `sim_host.rs:431-433` (client log of server reply) | Add trace/actor/session to that line and keep server seq + admission tick. The receipt is authoritative for the server queue reply, but the server itself never sees `trace` or `client_order_id`; if an independent server log is wanted, the wire must gain an opaque trace field. Otherwise label this as receipt-on-client, not a server log. |
| 6 | native_order_executed | **no direct log**. `OrderReply::Queued` explicitly says execution awaits a verified view (`sim_host.rs:265-269, 427-433`). | Do not invent an acknowledgement. Either (a) log a derived `native_order_executed` only when the next accepted view shows the old actor absent and a new owned construction yard from the native state, with the source tick, or (b) name it `native_outcome_inferred_from_view` until a server execute hook exists. It must not be confused with queued receipt. |
| 7 | verified_replica_applied | only first-view log (`sim_host.rs:417`); update path `service_spatial_preview` `sim_host.rs:394-419` | Log after the view is accepted and draw actors/fog applied: view tick, actor deltas (old id gone, new yard id), baseline/revision if available. Carry the accepted ticket's trace while the order is pending. The current first-view log is not a per-update applied log. |
| 8 | presentation_actor_observed | **none** | Add a presentation-layer observer on the first rendered frame that actually consumed the replicated actor (not just after installing draw actors into Simulation). It needs the actual drawn actor id(s) and frame/tick; if this requires a new render callback, state that as a remaining gap. A view, screenshot or simulation draw-actor list alone is not this stage. |

## Proposed unified correlation (minimal design)

Use one **per-input action token** plus existing authoritative ids, not a new
gameplay authority:

```
spatial trace stage=<stage> trace=<trace> session=<match_correlation>
  actor=<stable id or -> command=<client_order_id or ->
  sequence=<server sequence or -> tick=<view/admission/after tick> ...
```

- `session`: expose the accepted `MatchCorrelationId::get()` (the value already
  owned by startup admission, `match_bootstrap.rs:14-20`) via a read-only
  accessor. Do not label an unrelated attachment number as the session.
- `trace`: allocate once on the native event entry while a spatial preview is
  active, e.g. `<match_correlation>:<per-attachment action ordinal>`. Keep it in
  a small app-owned `SpatialTraceState` (in `MatchState` / `SimHost`) through
  submission and the next view, then clear it. It must span the async order
  reply and view completion, so thread-local or stack context is not enough.
- `actor`: the stable server id (normally the clicked MCV, later the new yard
  and/or the old MCV being removed); pre-selection input may leave it `-`.
- `command`: the existing `SpatialOrderTicket.client_order_id`. It is allocated
  only at submit; stages 1-3 carry `trace` and leave command empty. The trace
  record should retain the ticket so later stages can name it.
- `sequence`: the server receipt's `sequence`, only present from admitted onward.
- `tick`: the last verified view tick (`observed_tick`) before submit, the
  admission tick from the receipt, the accepted view tick after; never invent a
  local gameplay tick in spatial mode (`local tick remains 0`).

Log field values need stable identifiers and null placeholders. Do not print
bearer tokens or the private preview token. RUST_LOG must keep INFO for
`vera20k` but the trace lines are deliberately constant strings so parsing does
not depend on module formatting.

## Minimal implementation units (what is missing, in order)

1. **Context ownership + field plumbing** — add `SpatialTraceState` / action
   token, session accessor, retain trace in `SpatialOrderRecord`; thread it
   through submit → queued → accepted view → presentation.
2. **Four boundary logs** — native window ingress, selection change, command
   generation (both `finish_order` and `CommandBus::schedule` paths), and
   accepted-view apply; extend the existing submitted/admitted logs with trace.
3. **Inference vs direct evidence** — decide whether stage 6 is an explicitly
   named derived observation. A view diff may support `native_order_executed`
   only with that qualifier; a server execute hook does not exist.
4. **Presentation observer** — the renderer must acknowledge the replicated
   actor actually used, otherwise stage 8 is a gap. Do not mark it from
   `replace_spatial_draw_actors` alone.
5. Add a trace parser/checker after the above fields exist: require the same
   `trace` and matching `actor` / `client_order_id` across stages 2→7, sequence
   and tick monotonicity, exactly one submitted deploy, and no gap between
   queued and view-applied ticks. Until then keep using the existing
   `f1d_acceptance.mjs` for what it checks; the trace adds provenance, not a
   substitute for the state/view checks.

## Next legal GUI operation: capture package (after the fields exist)

This is a procedure for the next authorized CUA run or locally operated real
window. No CUA call is made now. Before the run, rebuild `vera20k.exe` from the
instrumented commit; a log from an uninstrumented binary cannot supply stages
1, 2, 3, 6-derived, or 8.

Use a fresh temporary evidence directory, e.g.
`...\starqi-spatial-f1\f1d-gui-trace-<timestamp>\`, with GUI working directory
set there so screenshots and logs stay together.

1. Start a fresh same-map Arctic host (map 490x490, seed 24301, one hard
   opponent, port 0) and keep its stdout/stderr plus its private token file
   outside the shared evidence summary. Never publish the token.
2. **Before any GUI attaches**, save the state/view baseline:
   `node tools/spatial_federation/f1d_acceptance.mjs capture before.json`.
   Check it reports the viewer `Player` owned `AMCV` inside the 64x64 rectangle.
3. Start `vera20k.exe -SPAWN` with the same map/seed and private preview env;
   redirect stdout+stderr to `gui-ra2.log` (do not overwrite it on retry), and
   wait for the `spatial first view request` / first verified view / `local tick
   remains 0` lines. Capture screenshot **S0** (window before selection).
4. With the authorized pointer: left-click the visible owned MCV (not Shift).
   Confirm selection in the frame (selection indicator) and save screenshot
   **S1**. This is the stage 1→2 trace; it is the native input proof.
5. Press `D` (or use the native self-click/deploy action; record exactly
   which chord). Save screenshot **S2** after the action. This must be the
   mechanism that produces stage 3→4; no `/request` / direct submit fallback.
6. Wait for host `/state` to change the MCV to `GACNST` and wait until the GUI
   has consumed the verified view. Capture screenshot **S3** showing the yard
   in the native client. Do not call `/view` while the GUI is still polling.
7. Close the GUI. Using the same host and `--from before.json`, run
   `f1d_acceptance.mjs capture after.json --from before.json`, then
   `f1d_acceptance.mjs check before.json after.json gui-ra2.log report.json`.
8. Keep alongside `report.json`: `gui-ra2.log`, host stdout/stderr (private),
   `before.json`, `after.json`, the CUA/window screenshots S0-S3, and a short
   note with timestamp, build hash, the controlled click coordinate and key.
   In-game `ScreenCapture` (if bound in settings) writes `SCRN%04d.pcx` into
   the process cwd and logs `Saved screenshot <path>`; it has no verified
   shipped default chord, so do not assume a default key. An authorized CUA
   window screenshot is the reliable primary screenshot; its file is the
   actual image evidence. `f1d_acceptance.mjs` does not inspect screenshots.

Success for the later review: the same `trace` / actor / client-order flow is
present in all eight stages, the operation came from the real native event
arm, and the state/view/screenshot outcomes agree. Until that run exists, the
trace is only a plan and F1d remains blocked by CUA, not passed.