# Wave 3: native frame-boundary relocation and owner-qualified HP commits

Baseline `b35d0654b674ad8de05cad7dcd10717947724d7f` on
`feature/spatial-federation`. No upstream merge, new AI policy, remote
client, alternate simulation, new game rule, or saved-state schema.

## Implementation

The new `VERA20K_SPATIAL_STORAGE=migrating` / launcher `--storage migrating`
is explicit opt-in with serial or parallel compute. The prior `dense`
and sticky `regional` modes are retained. Fresh offline Skirmish is the
supported product path. Scoped test overrides preserve Wave 1/2 scenarios.

- The actual master-frame completion tail invokes relocation only when
  `frame_committed`, after native ordered effects, pending deletes, and
  animations, before the published state hash. Neither a suspended frame
  nor a worker decides migration.
- Move the existing GameEntity and all five authoritative hot columns
  (core, aux, event, mission, selection), using physical bucket
  swap-remove and append with logical-address repair. No replacement
  constructor, UnInit, reinsert, clone, synthetic damage, expiry, cell
  unmark/remark or per-frame dense rejoin.
- The global native slot, stable actor ID and canonical iteration order
  do not change during relocation. Global side registries retain the
  same keys and state: occupancy, raw occupation, path/target references,
  Logic/Display order, factories, timers, passengers, mining, managers,
  teams and global session/House authority. Side registries are NOT
  transferred into isolated local stores by this implementation.
- Only live active in-playfield nonlimbo nonwarped rows inside the
  resolved terrain are eligible. The already-admitted native cell
  selects destination. Held/dead/off-map/warped rows stay where they
  are until eligible. A full footprint may span tiles; its single
  actor owner is not a proof of an independent local dependency set.
- A conservative regional address epoch retires all previously issued
  physical capabilities on install, native insert/replacement/delete,
  compaction, relocation and clone. The process-wide monotonic identity
  is transient, nonserialized and unhashed. It never controls game
  rules. Global native logical slots remain valid across relocation.
  Native existing reads still resolve the shared global slot facade.
- At actual ObjectClass HP publication, after native admission and
  extension decisions, capture the current target owner-qualified
  address and validate it before granting the exact existing HP kernel
  its short mutable Health borrow. Stale capabilities cannot invoke
  this corridor. Native wake and pass invalidation remain unchanged.
  Native synchronous receiver tails, callbacks, recursive effects,
  projectile flight, collision and detonation remain the original
  global native path. There is no queued remote damage or new effect rule.
- A represented native Bullet is correlated to the actual HP kernel
  using the existing nested ModuleShot context's source and warhead
  match. Expired/unknown sources are not guessed to have another
  owner. The diagnostics distinguish actual cross-owner commits, HP
  changes/losses and matching projectile HP losses. The owner means
  current physical actor owner, not launch-time source tile.
- Logs `spatial_regional_transfer ... frame_boundary=true actual_rows=true`
  and `spatial_regional_receiver ... native_object_health=true` reflect
  the real mutation corridors. The launcher requires actual relocation
  evidence for migrating mode. It does not certify a complete match,
  cross-tile flight, or full isolated receiver execution from these
  records alone.

## Verification

1. Store relocation lifecycle: actual source row and all hot columns
   move, exact canonical bytes, global slot unchanged; round trip
   invalidates old capabilities; clone/replace/delete retire addresses;
   limbo retention and pass-boundary refusal before write.
2. Real native ordered crossing fixture: existing native planner and
   commit produce cell crossing; physical relocation preserves actual
   occupancy and canonical continuation without lifecycle calls.
3. Real native Attack with persistent non-Inviso projectile in three
   worlds. Observe the same real Bullet on both sides of seam, compare
   actual live trajectories, then observe native retirement and the
   same target's HP 500->490; regional HP receipt must carry that exact
   Bullet ID. Every committed frame must be equal. Existing lethal duel
   additionally requires actual cross-owner HP loss in the native corridor.
4. Real retail three-way driver: keep existing production chain and
   native Move; migrating mode uses tile 8 and explicitly chooses a
   visible clear target in another tile. Wait for the produced infantry
   to enter a different tile, verify same stable ID and current physical
   owner. Every committed frame hashes equal; compare complete canonical
   entity bytes too. Verify active eligible rows follow admitted cell
   owners. No direct position edits in the retail test.
5. Keep all Wave 1/2 gates, full native/app regression, both fast
   builds, dry-run and actual native desktop play.

The arena/retail new gates may expose native setup or actual behavior
problems; retain NOT_COVERED or failed logs, never replace them with
fabricated effects or hand-inserted projectile motion.

## Scope and remaining work

Proposed accepted status after local gates:
`COMMITTED_BOUNDARY_NATIVE_RELOCATION_VERIFIED`,
`OWNER_QUALIFIED_NATIVE_HP_RECEIVER_VERIFIED`, and, only if actual
flight/retirement/HP correlation passes,
`CROSS_REGION_NATIVE_PROJECTILE_EFFECT_VERIFIED`.

This batch implements physical actor continuation relocation and one
owner-qualified synchronous HP corridor. It does NOT implement isolated
full regional receiver stacks, regional projectile ownership/migration,
region-local cell/path side registries, halos, parallel independent full
frames, cargo-specific dependency closure, migration of a projectile's
target during the same flight, save/restart owner continuity, or adaptive
cohorts. Do not claim full F2/F3 or final 120-seat federation. These are
next implementation requirements, not reasons to block independent
native desktop acceptance. The original native global receiver stack is
retained deliberately until its real dependencies are integrated.
