# F1d emitter round 1 — partial, not GUI acceptance

Base: e941d2030003841f4590005a9cbe9eb20576a383.

This patch implements stages 1–5, plus a bounded supplementary accepted-view
observation. Stages 6–8 are intentionally NOT emitted. In particular, an
accepted view that omits the MCV does not prove a deployment or a rendering.

Opt-in: set `VERA20K_SPATIAL_TRACE_SESSION` to the same unique, non-secret run ID
in the native gateway and GUI process environments before starting a fresh host
and attachment. Leave it unset for ordinary operation. This is an evidence-run
correlation ID, not a server-issued match identity or an accepted MatchCorrelationId.
The -SPAWN legacy route can lack an accepted L0 receipt. Keep the real launch
identity and build hashes in the run manifest. Enable INFO logging for the GUI.

The actual window input hook is `handler/window_events.rs::window_event_input`,
not handler.rs's Escape forwarding path. The hook brackets native left-button
and non-repeat/non-synthetic D events; shared input handlers alone cannot
mint this provenance. Stages 1–2 are retained in bounded memory and emitted
retrospectively with the correlated deploy. The two command ingress paths
converge after semantic wire translation in SimHost::submit_spatial_order.
This is window-event provenance, not proof of a physical pointer.

Traced requests use a private `traced_deploy` native CLI request internally;
it calls the same Session::queue admission code and allocates a diagnostic
native admission ticket only on success. The external HTTP response remains
`queued { tick, sequence }`; the gateway logs the correlated native ticket.
The ticket currently identifies the exact successful enqueue call, not an
execution envelope persisted through DoList/receiver/lifecycle. The next
native patch must carry the ticket through that actual execution path.

Extract and check (PowerShell 7 syntax):
```
node tools/spatial_federation/f1d_trace_extract.mjs gui.log host.log > trace.ndjson
node tools/spatial_federation/f1d_trace_check.mjs RUN TRACE trace.ndjson
```
Expected for a successful round-1 window deploy: INCOMPLETE (exit 2), missing
native_order_executed, verified_replica_applied, presentation_actor_observed.
No stage 6/7/8 may be inferred from `spatial_f1d_view_observed`.
Fixture HTTP tests use evidence_mode=fixture and prove wire structure only; they are not GUI evidence. A direct authorized protocol probe must use evidence_mode=protocol. The gateway validates the run label but does not authenticate GUI provenance.

The new trace scope and sink are diagnostic; no authority, retry, local tick,
RNG or simulation hash changes are intended. This is not a full trace storage
or security protocol. Keep input logs private and never use a token as a run ID.
