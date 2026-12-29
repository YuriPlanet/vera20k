# Spatial Federation: native backend development harness (F1a / F1b-native-preview)

See [roadmap](../../docs/en/spatial-federation/README.md) and [checkpoint](../../docs/en/spatial-federation/CHECKPOINT.md). This is an optional **local diagnostic adapter**, not yet a graphical game client, a regional simulation, or a production server. It uses the actual upstream `vera20k-play` native skirmish CLI; it does not implement any game rules in JS. No existing relay or normal game startup is modified.

The host owns a single native child and advances it autonomously in batches of three ticks, targeting 45 TPS without catch-up bursts. Commands are serialized with ticks in a bounded queue (64 pending, at most 8 per batch); clients cannot issue tick/quit. A queued receipt means native admission, not proof that gameplay took effect. Polling returns the last committed observation, never advances the match. On fault the adapter stops and retains the last known observation. There is no same-match recovery, public deployment or durable command journal. This one-match diagnostic host ends on operator shutdown; after natural finish it retains the final state until shutdown. Startup/fault validation is bounded; the adapter preserves unsafe native numeric object IDs as exact decimal text using Node 22’s JSON reviver source, and rejects other unsafe numbers. New orders may send decimal string IDs.

## Native run (local Windows example; not yet executed in the delivery environment)

Use the real retail installation; do not distribute game assets. Build from this branch:

```powershell
python -m tools.cargo_run -- build --profile fast -p vera20k-core --bin vera20k-play
$play = python -m tools.cargo_run --resolve vera20k-play --profile fast
node tools/spatial_federation/main.mjs --play-bin $play --ra2-dir G:\YR --map tests/maps/match.map --seed 24301 --opponents 1 --difficulty hard
```

Use a valid two-start map available in your checkout. A successful startup prints a JSON object with a private loopback URL and a random bearer token. In another terminal, copy them locally:

```powershell
$url = 'http://127.0.0.1:REPLACE_PORT'
$headers = @{ Authorization = 'Bearer REPLACE_TOKEN' }
$s = Invoke-RestMethod "$url/state" -Headers $headers
$s.observation | Select-Object tick, state_hash, house, units
# Select the actual MCV from the observation (do not assume an ID).
$mcv = $s.observation.units | Where-Object type_name -eq 'AMCV' | Select-Object -First 1
if ($mcv) {
  $body = @{cmd='order'; order=@{action='deploy'; unit=$mcv.id}} | ConvertTo-Json -Depth 5 -Compress
  Invoke-RestMethod "$url/request" -Method Post -Headers $headers -ContentType 'application/json' -Body $body
}
Invoke-RestMethod "$url/request" -Method Post -Headers $headers -ContentType 'application/json' -Body '{"cmd":"build_options"}'
```

`GET /state` returns `phase` (starting/running/finished/faulted/stopped), optional error or finish reason, and the latest native observation. `POST /request` accepts the native `order`, `build_options`, `placement`, and `cell` requests documented in [play CLI](../../src/play_cli/README.md). The initial schema/map/seed are checked against the worker's ready event, but this is not a map-content digest handshake. This is trusted operator diagnostics only: the underlying contacts projection has known fog/disguise limitations. No CORS, no public bind; keep the token private. A slow or absent client does not gate the simulation, but worker observation serialization is on the critical path; do not use this adapter to measure federation speed or as the final GUI protocol.

## F1b-view: bounded native presentation (implementation, pending Rust validation)

The new `view` request reads native actor positions (including sub-cell leptons and elevation), facing, health, ownership, cell fog, visible overlays, House, factories and build options at one committed tick. `map_source_sha256` identifies the exact loaded map source bytes and `rules_hash` identifies the native rules compatibility hash. The latter is not a complete asset or Mod digest. No game rules are run by this query. It is separate from the old `state` response. Rectangles use native `rx/ry` coordinates, not the old sliced-map coordinates. Maximum 4096 cells and 4096 actors; oversize queries are refused, not silently truncated. Invalid terrain cells are omitted. Buildings are currently selected by their anchor cell, not complete footprint.

With the same loopback token, `POST /view` accepts:

```json
{"rect":{"x":0,"y":0,"width":64,"height":64},"baseline":null}
```

Reply contains a monotonically increasing `revision`, `baseline`, native `tick`, map/rules identities and rectangle, latest House/factory/build-option fields, plus `actors` and `cells` collections of `{upsert, remove}`. Actor removals are decimal ID strings; cell removals are `x,y` strings. A `null` baseline requires replacing the complete view. A client supplies its last successfully applied revision to receive a delta. An unknown baseline or changed rectangle gives a fresh picture. There is one acknowledged baseline per trusted local session; overlapping polls are refused. A lost response can be repaired with `baseline:null`. Entity removals mean departure from the view, not necessarily death. The client must compare map/rules identities before rendering and clear all cached rows on a fresh picture. Example deploy: `{"cmd":"order","order":{"action":"deploy","unit":"18446744073709551615"}}` (illustrative ID only; use the server's actual ID).

**Not a GUI or public-player protocol yet.** Contacts still have the native CLI's fog/disguise limitation, and the view is not a full presentation frame: no animation/effect/audio events, precise building footprint interest, memory of last-seen overlays or sidebar per-factory projection yet. No client tick gate or native renderer hookup. Each native view still scans the actor store and calculates build options; the older tick path also hashes/serializes observations, so this is not a performance implementation. The gateway only sends changed actor/cell rows to its consumer; the native child still returns the bounded full view. Do not expose publicly. Native code is not yet compiled in this environment.

## F1b-receiver: client-side Rust contract (not GUI attachment)

`src/app/match_runtime/spatial_replica.rs` is the client match-layer receiver. `ExpectedWorld` must come from independently loaded local map/rules, not the server's own claim. `Replica::apply` validates all upserts/removals, identity, requested rectangle, revision and baseline before mutation. `ActorId` is a native u64 represented by canonical decimal text on the wire. `spatial_connection.rs` (desktop only) provides bounded blocking loopback HTTP polling and order submission for a future I/O worker; do not call from the GUI/sim thread. It refuses commands before a successful verified poll, and never retries an ambiguous order response. Queued receipts are not execution; poll subsequent committed state for the outcome. The first supported order vocabulary includes deploy, move, attack, stop, build, place and place_mobile. No GUI caller is installed yet, no server-side exactly-once command protocol or session resume, no secure public transport. `gateway.test.mjs` uses the actual HTTP handler and a fixture child that mimics a later deployment state transition, not real native gameplay.

## Focused tests

```sh
node --test tools/spatial_federation/*.test.mjs tools/dedicated_lockstep/match.test.mjs tools/dedicated_lockstep/host.test.mjs
```

The backend tests spawn a protocol fixture, not the native binary; view tests also exercise delta and identity validation directly. They establish process lifecycle, independent ticking, ordering, queue bounds, failure and exact JSON numeric safety only. The Rust receiver and transport tests require a Rust toolchain; the next increment must compile the native code and connect the real presentation/input owners. No GUI claim yet.

## F1b-native-preview (uncompiled developer experiment; not playable)

The first app-loop hookup is opt-in on a fresh native offline skirmish. After starting the loopback host above, a developer can set `VERA20K_SPATIAL_PREVIEW_ADDR` to `127.0.0.1:PORT` (no HTTP scheme) and `VERA20K_SPATIAL_PREVIEW_TOKEN` to the private 64-hex token before launching the modified desktop GUI. Load the same authored map, rules, and matching local house roster in a fresh offline skirmish; generated maps and an already-advanced runtime are refused. The map/rules handshake is independent of the server's claimed values. Do not set these variables for normal play. Clear both after closing the client.

This developer mode replaces bootstrap actors with bounded draw-only rows, preserves their exact native stable IDs and uses the existing native art capture path. It never admits a local simulation tick, gameplay write, or save. If attachment fails it logs the error and remains frozen until the scenario is removed; no local fallback. Initial scope is actor bodies, pose and bounded fog. No actual player selection, orders, sidebar authority, dynamic terrain/overlay updates, effects or complete client scene. The existing local scene is not an authoritative world. Rust compilation and real graphical behavior have **not been validated**. This is not a F1/F2 gameplay acceptance candidate and is not a request for the user to test now.

### Diagnose a blank preview

Close the GUI to avoid interfering with its single acknowledged view baseline. Keep the host running. In a terminal with the same two preview environment variables set, run:

```powershell
node tools/spatial_federation/diagnose.mjs
# Optional: use the exact x y width height from the client first-view log
node tools/spatial_federation/diagnose.mjs 0 0 64 64
```

The probe reports host phase/tick/native dimensions and a bounded view result or the actual HTTP rejection. It sends no gameplay orders and does not print the bearer token. Share its output and the host's `spatial_gateway_rejected` line, if present. The client now preserves the bounded server error and reports a developer dialog in interactive launches. A rejected attachment still freezes local gameplay; this diagnostic change does not fix an unidentified native failure or establish playability.

**The host and GUI must load the same map.** The GUI logs its local dimensions as `local map WxH`; compare them with `/state`'s `map_width`/`map_height`. A 2026-12-25 attempt had the host on `tests/maps/match.map` (160x160) while the GUI loaded Arctic Circle (490x490); the first camera rectangle was outside the host map and was rejected with HTTP 400 before map/rules identity was checked. The rejection now names the out-of-map rectangle and native map size (64x64 = 4096 cells is allowed). Restart the host with the map actually loaded by the client; never bypass the bounds or identity checks.

## F1d Deploy acceptance contract (prepared, not passed)

The native-mouse MCV Deploy gate is still unpassed (CUA authorization is pending).
The offline checker is `tools/spatial_federation/f1d_acceptance.mjs`; its tests are
`tools/spatial_federation/f1d_acceptance.test.mjs`. It validates captured `/state`
and `/view` pairs plus the GUI log, and never sends an order. Run `capture` before
the GUI attaches, close the GUI after the native Deploy, then `capture --from` the
same rectangle and `check`. Never call `/view` while the GUI is still polling.
See [docs/en/spatial-federation/F1D-ACCEPTANCE.md](../../docs/en/spatial-federation/F1D-ACCEPTANCE.md)
for the exact steps, expected `AMCV` -> `GACNST`/`GAPOWR` fields, the required
`spatial order submitted` / `spatial order admitted` log fields, and the non-GUI
protocol-probe reference (not acceptance).

## NEXT-01 source-only additions (not native acceptance)

- `spatial/crates/core/src/{ownership_atlas,access,halo,transaction,terrain_snapshot,migration,runtime,topology}.rs`: pure std contracts for ownership epochs/tile coverage, access stamps and one-shot grants, guarded immutable halos, transaction poison, terrain shape/world identity, migration side-state preflight, commit barriers and hard/soft topology policy. These have internal Rust unit tests only and are **not yet wired into native Simulation**; Rust tests are not_run until explicit Cargo approval.
- `upgrade.py`: plan report now records `input_series_manifest_sha256` and `output_series_manifest_sha256` separately while keeping legacy `series_manifest_sha256` as the input-series hash; validate checks the actual HEAD tree and replays exported series and candidate.patch in temporary indexes. `upgrade_test` covers input/output manifest bytes, forged self-consistent reports and wrong pins.
- `accept_all.py` + `acceptance_plan.json` + `acceptance-runbook.zh.md`: source/unified acceptance orchestrator. Default never starts Cargo/GUI/perf; run from a clean staged candidate tree with a fresh external `--out`. It enforces tree/upstream/no-untracked preflight and postflight, exact expected observed test names (no 0/ignored/tamper), DAG fail propagation, and explicit NOT_RUN/PARTIAL reasons. Only gates marked ready (static/patch-rebuild/Python/Node in the current plan) can pass without explicit approvals; Cargo/GUI/scale/perf gates remain not_run.
- `bench.py` + `bench-schema.md` + `bench_test.py`: offline `vera20k.bench.v1` profile parser/statistics/matched comparator (3 repeats, 3000 committed frames/60s policy; p50/p95/p99, overrun, wall/compute TPS; anti-padding activity checks; 45 TPS / >=1.25x gate reporting). It does not collect profiles or run performance; no performance data exists yet.
- Blockers and audits (outside the checkout, `handoff/NEXT-01/artifacts/`): `phase-ledger.csv`, `receiver-ledger.csv`, `authority-fields.csv`, `migration-side-state.csv`, `topology-ledger.csv`, `seat-limit-ledger.csv`, C3/C4/C5/C6/F7 blocker/audit reports. Native F2/F5/F6/F7 remain blocked/not_run.
- Validation: Python/Node static unit tests only; Rust syntax via `rustfmt --emit stdout` and `tools.group_tests check`; no Cargo/rustc, native GUI, retail or performance run. Status is `BLOCKED_WITH_PARTIAL_DELIVERY / NATIVE_VALIDATION_PENDING`, not acceptance.
