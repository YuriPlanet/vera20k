# F1d trace checker v1 (proposed evidence contract)

This additive offline tool does not implement runtime trace emitters and does not
release F1d. The eight stages are a proposed contract, to be reconciled with the
current F1D-TRACE-GAPS document before wiring. No token or full request body in logs.

Each line is a JSON object: schema `vera20k.spatial.f1d.trace.v1`, `session_id`,
`trace_id`, `evidence_mode` (`native_gui`, `fixture`, `protocol`), `event`,
`source`, and original MCV `actor_id`. One trace per selection/deploy attempt.
IDs and counters representing u64 values are canonical decimal strings.
Session/trace/input/ticket/frame IDs are bounded opaque identifiers.
See the test fixture for all stage-specific fields.

- `native_input_received`: actual selection input at normal GUI ingress.
- `selection_changed`: actual selection commit, linked to that input.
- `native_command_generated`: D/self-click through normal native gameplay handler;
  distinct deploy input ID linked to original selection.
- `spatial_order_submitted`: accepted by client transport, not just attempted.
- `server_order_queued`: validated native receipt with gateway sequence and
  native ticket (diagnostic correlation to exact native queued envelope).
- `native_order_executed`: actual native receiver + successful conversion
  lifecycle, emitted after the resulting frame commits; exact result actor ID.
  No inference from proximity, type, or queued receipt.
- `verified_replica_applied`: actual verified client replica containing that ID.
- `presentation_actor_observed`: real presentation of that same revision/actor,
  not merely an installed draw substrate; attached local simulation tick is zero.

For v1 the conversion creates a distinct result actor ID. If the native lifecycle
legitimately preserves identity, revise the contract using actual lifecycle evidence;
do not invent a new ID. The checker does not assume numeric equality of gateway
sequence and native ticket. It does not compare cross-process wall clocks.

Run:
`node tools/spatial_federation/f1d_trace_check.mjs SESSION TRACE gui.ndjson host.ndjson native.ndjson`

Exit 0 TRACE_COMPLETE (structural evidence only), 1 INVALID, 2 INCOMPLETE,
3 NON_GUI_COMPLETE. Use dedicated trace-only NDJSON streams, not generic logs.
A complete trace does not authenticate its producer, prove physical mouse input,
prove screenshots or substitute for F1d acceptance. Retain build identity,
map/rules identity, logs and actual before/after GUI capture separately.
