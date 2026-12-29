# Wave 4B: native side-record ownership and ordered receiver scope

Baseline `196d503ae89cdc8e9e8a6a0236aa426a3353c43c`.

This increment extends the existing opt-in `regional-world` mode. It is
not a full-frame dependency-closure certificate or a new game topology.
Ordinary storage and the older `regional` / `migrating` options are
retained. No new game rules, delayed damage, AI policies or save schema.

## Actual integration

* MinerStore, SpawnManagerStore and SlaveManagerStore use physical
  region buckets in the opted-in world. The stable-ID index is a
  directory, not a second copy of the native payload. Canonical stable-ID
  iteration and original snapshot payloads remain unchanged. Existing
  values move at native frame boundaries to the current actor owner.
  Constructors may hold unbound records in the explicit ordered
  coordinator bucket; native update paths resolve/rebind the actual
  record before the original mutation. This rebind is ordered and
  synchronous, not a worker capability or a new lifecycle.
* Base reservation masks use actual regional CellMap values in the
  opted-in mode, with the original ordinary sparse map retained.
  Preserve native 128-bit per-house masks, raw OR/clear semantics,
  canonical 32-bit-group save encoding, and a single global dummy.
* Native ordered walk crossing resolves the current actor address and
  both physical cell owners before the first write. The narrow cell
  receivers reject a mismatched owner before touching the native list,
  generation and journals. The movement-only borrow rejects stale
  actor address/foreign owner before wake/dirty work. The actual original
  remove -> movement -> add and local-pose kernels are retained.
  The full recursive receiver stack and raw occupation, terrain, damage,
  transport and lifecycle callbacks still use the native coordinator.
* Observe current native NavCom, auxiliary/suspended targets, NavQueue,
  NavList and retained Foot path window, including conflicting owners of
  a potential common path cell. This is not admission of a future path,
  or an exhaustive claim of all cells a locomotor might use. Missing
  paths/targets are conservative unresolved observations.
* Read actual cargo/transport/garrison/pending dock and bunker links,
  capture-manager victims, spawn and slave manager names and miner
  refinery links. No invented owner for a missing actor. Record actual
  reservation cell count. Existing terrain/overlay/bridge publication
  remains synchronous in the coordinator. Debug diagnostics mark those
  original publication entrypoints; pending radar marks are presentation
  diagnostics, not authoritative terrain write receipts.
* `full_frame_eligibility` explicitly refuses independent full-frame
  admission: future paths, recursive callbacks, terrain/zone mutation,
  House/economy/diplomacy, global RNG/Logic and extension dependencies
  are not closed. The previously proved local pure-write worksets
  continue unchanged. Do not use graph components as scheduling permits.

## Validation

Retain all Wave4A tests and original thresholds. New directed gates:
real side-record move/replace/constructor lifecycle; native reservation
128-bit save and dummy; foreign cell receiver refusal before mutation;
actual native slave-manager cycle (three worlds / 21 committed frames);
actual admitted native boarding receiver (not GUI approach); explicit
retained native path-window conflict fixture (not a newly admitted route).
Strengthen the existing stale actor receiver test and the actual
2163-frame retail chain with exact side payloads and current owners.

The native bridge/terrain regression group is additional coverage of the
unchanged coordinator kernels. No claim of a full live three-way
cross-region bridge collapse or factory/cargo dependency closure.

Pending: full mutation scope for recursive receivers and all registry
paths, actual native path admission/vehicle/air claims and future route
closure, transport unloading/escape and manager lifecycle combinations,
terrain/bridge/overlay propagation, factory/team/script/global authority
closure, verified independent full regional execution. Do not declare F4
complete or enable Wave5 cohort scheduling from the current graph.
