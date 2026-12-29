# Wave4E P1-E — Cargo member and AircraftTracker receiver ownership

Continuation of P1-A/B/C/D in the single native world. Source candidate;
no Rust toolchain or native execution in this handoff environment.

## Cargo leaf and actual regional worker rows

The live passenger::add_cargo_members path now attempts a closed carrier
and member workset after the caller's Limbo/admission. Validate the
current generational/epoch-qualified carrier and all member addresses,
unique identities (including no carrier alias), and actual reversible
cold-column slot/local-row placement before any dirty write. Ordinary
native oddities (missing/duplicate/self members) continue through the
ordered native lane, not a changed Cargo rule.

The carrier alone prepends the original head-first chain and exact native
ordered Size recount. In native member issue order, emit the original
full get_mut access/wake/blocker/name-expiry journals. Publish the narrow
inverse carrier-link kernel on the live, disjoint physical cold rows.
Already-boarded riders preserve their independent Transporter and
OpenTopped flag; no capacity, placement, radio, gunner or House policy
is invented. No observer runs between the carrier and inverse rows.

Foot::SetLocation's actual open-topped follow tail likewise validates the
current head sequence, full physical receiver union and current carrier
coordinate before writing. The same Position copy runs on unique physical
rider rows. No recursive move or Cell registration is called from the
worker. Existing recursive parasite/location call precedes the tail
unchanged. A single region directly addresses its bucket (no full actor
or region scan); multi-owner batches use real independent worker buckets.
The recorded receipt measures actual row visits including unchanged
native hand-outs, physical owner count and actual worker timing/threads.
No assertion that tiny groups necessarily overlap.

Raw cargo-role borrow is owner-qualified on the original ordered path:
attach/retry, pop with exact recorded size, named removal, actual
departure/retry (Vehicle/LandedAircraft/Paradrop/Absorber/Hospital/
Carryall/DeathEscape), Carryall radio cargo delivery, airborne retreat,
absorber ejection, recursive KillPassengers and deletion. Each original
caller still completes one head's callbacks, placement, restore or
destruction before visiting the next. Multi-field PointerExpired and
recursive lifecycle stacks remain native ordered. Only disjoint inverse
and position rows are parallel; the raw hold has exactly one owner.

## Ordered AircraftTracker grant

Actual AircraftTracker Add/Update/Remove native entrypoints preflight
the live Foot physical actor address, old retained Cell, retained bucket
and enter order, and the single global next-order counter. Add validates
its current source coordinate and untracked membership; no-op repeated
Add unchanged. Validate the complete plan again before the first dirty
write; retired epoch, changed retained Cell, or changed counter refuses.

Original Foot get_mut callback and global EntityStore::set_air_membership
kernels are the only mutations. Add allocates its order before the Foot
callback, Update only on bucket change after the callback, Remove never
allocates. Untracked Update appends; repeated Remove preserves original
hand-outs and clear values. Within-bucket updates retain enter order and
only publish the Foot Cell. Global ordered index stays global, including
canonical ties and saturating order counter; no speculative per-region
counter or new saved state. AirSlot cache/release is independent. The
restore-time compatibility reindex still uses its original ordered path.

## Dependency observations (not grants)

Read actual retained AircraftTracker index bucket owners and connect
each shared bucket's physical owner set with a deterministic star rather
than an all-pairs edge explosion. Count shared buckets and owner links,
in addition to the independently retained tracker Cell and AirSlot
observations. Observe actual radio contacts, parasite eater/victim,
Temporal head/target/prev/next, and MindControl controller names even
without an attack/nav target. Missing referenced actor remains unresolved.
These links do NOT close arbitrary recursive effects, future dependencies
or query scope. No independent full regional frame.

## Directed gates added (native code not executed here)

* Existing real cross-owner native boarding test now requires actual
  Cargo inverse publication. A two-member native add_passenger chain
  fixture (tail already concealed, head native Limbo) exercises actual
  inverse worker rows in two physical owners, prior open-top/Transporter
  flag preserved, exact ordered size. Real Foot::SetLocation leaf copies
  coordinates to both members; compare ordinary vs regional serial and
  parallel hash, entity/Cell/raw saves, generation, blocker and expiry
  journal. Refused placement injected at actual native departure receiver
  must restore head and recorded size; subsequent raw pops keep original
  order and caller-owned member carrier relation. Not full live unloading
  or recursive death gameplay coverage.
* Duplicate/self/stale Cargo worksets, wrong owner and changed Cargo head
  order refuse before native hand-outs or state mutation.
* Real native tracker Add (duplicate no-op), same-bucket Update,
  different bucket append, cross-physical-owner retained Cell, repeated
  Remove and untracked Update: compare complete bytes/hash, actual index
  order, counter and independent AirSlot. Stale counter, stale Cell with
  same counter, wrong owner and retired epoch refuse before writes.
* Actual retained tracker bucket shared by two physical owners; explicit
  retained recursive-reference fixture (not a live chain execution):
  verify links and full-frame admission refusal.

## Local validation

The cumulative verify.py now includes tests-sim-world-p-s (previous
handoff filtered this group out, including earlier spatial native
reference tests). Require explicit P1-D and P1-E test names to appear;
positive total test count alone is insufficient. Default gates are
synthetic native tests, optional retail flight/three-world chains still
require legal local assets. Use repository shared Cargo runner:

```
python -m tools.group_tests check
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features test-focus,tests-sim-movement,tests-sim-c-g,tests-sim-world-c-o,tests-sim-world-p-s spatial_ -- --nocapture
python -m tools.cargo_run -- test -p vera20k-play-cli --lib --features test-focus,tests-play-cli trace_ticket_budget_tests -- --nocapture
```

Pending: complete recursive effect scope, conflicting native receiver
resolution, terrain/bridge and global house/logic/RNG closure, future
path admission, dynamic regional ownership and independent frame proofs.
No performance claim, F2 pass, or speedup assertion.
