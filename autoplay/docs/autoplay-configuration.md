# AutoPlay configuration reference

## Frozen defaults

The merge baseline is the Integration build (`integration_v1`, recovery
`preflight_v1`, economy `finite_lease_v2`). The recorded original-Hard 120-case
run used unset values for the policy variables listed in its `performance_env`.
It recorded 90 wins, 25 losses and 5 unfinished games. The two latest P3
experiments were **unset**, not enabled. Keep the environment clean for normal
play; do not turn on every switch to obtain the frozen behavior.

Most process policy readers are cached with `OnceLock`. Set variables before
starting a fresh process; changing an environment variable while the match is
running is not a supported configuration interface. AutoPlay is a command
producer, not a native simulation rule override. Native admission, manual
authority, observation boundaries and safety checks remain in force.

### Value conventions

- **Default-on:** unset or `1` enables the established policy; exact `0`
  disables it. Existing readers also treat any other value as enabled.
- **Opt-in:** only exact `1` enables the feature. Unset, `0`, or any other value
  disables it.
- **Three-state:** unset disables both experiment and its optional sampling;
  `0` is the instrumented control arm; `1` is the experimental arm. Invalid
  values behave like unset in native readers. Use only unset, `0`, or `1`.
- **Presence trace:** any set value, including `0` or an empty value, enables
  a presence-tested diagnostic. Remove the variable to disable it.
- The above readers do not trim or parse `true`/`false` aliases. The historical
  `AUTOPLAY_HONEST` reader is an exception: it trims whitespace before testing
  for `0`. Preserve this distinction. The benchmark CLI rejects invalid
  explicit P3 policy values rather than silently collecting mislabeled results.

## Established P3 policies (default-on)

| Variable | Effect of enabled policy | Rollback boundary |
|---|---|---|
| `AUTOPLAY_P3_STANDOFF` | Retain safe, currently ready long-range shots at visible mobile controllers | Legacy counter/safety behavior, not immunity |
| `AUTOPLAY_P3_CONTINUITY` | Honor finite retreat and native override settlement; protect ready fire against soft ordinary orders | Legacy continuity |
| `AUTOPLAY_P3_CORE` | Production-core protection, repair/budget and local counter response | Existing core policy only; not the later unmerged CoreSurvival candidate |
| `AUTOPLAY_P3_ASSET` | Observed capture/pack/transport/home redeployment lifecycle | Legacy asset handling |
| `AUTOPLAY_P3_ENDGAME` | Cross-region demand and bounded funding/production | Legacy endgame policy |
| `AUTOPLAY_P3_TRANSPORT` | Receipt-owned specialist transport and handoff | Legacy transport policy |
| `AUTOPLAY_P3_ECONOMY` | Finite mine-danger leases, observation-based reopening, ordinary expansion deployment debounce | Existing optional economy policy off; **not** restoration of p29's retired permanent quarantine |

The original seven P3 policy receipts are emitted at brain initialization.
`p3_economy_revision version=finite_lease_v2` and
`p3_recovery_revision version=preflight_v1` identify implementation revisions.
A request is not native acceptance; admission is not damage, arrival, capture
or successful deployment. Use matching observations and receipts.

## Deferred P3 experiments (three-state, default unset)

| Variable | Experimental change (`1`) | Evidence |
|---|---|---|
| `AUTOPLAY_P3_FRONT_RETRY` | Allow a bounded alternate target after a failed nearby front probe; keep accepted-front separation, minimum strength and safety checks | `p33_front_retry` samples |
| `AUTOPLAY_P3_COUNTER_ROUTE` | Check known control envelopes and current native route prefix before reusing a counter mission; reject self-moves and stale destination/target pointers | `p34_counter_route` samples |

Both are retained as separately reversible, **unaccepted experiments**. Their
enabled behavior is not certified by the 90/120 run. Never enable them by default
in the merge. `p35_integration_policy revision=integration_v1 front_retry=unset
counter_route=unset` identifies the frozen run. Explicit `0` is an instrumented
control, not byte-for-byte identical logging to unset. If both are set to `1`,
the resulting policy interaction is an experiment, not a certified release.

## Existing performance and policy inputs

The following settings are retained to preserve the historical diagnostic and
A/B interfaces. They are not a list of recommended features to enable.

| Variable | Convention / default | Purpose |
|---|---|---|
| `AUTOPLAY_UCA` | Default-on | Existing local combat assessment and target/slow-fire ranking |
| `AUTOPLAY_SBE` | Default-on | Existing SBE policy; retain legacy rollback and receipt |
| `AUTOPLAY_BARRACKS_FIRST` | Opt-in / off | Existing barracks-first opening experiment |
| `AUTOPLAY_HONEST` | On; trimmed `0` disables | Observation-limited play; `0` is the legacy comparison path, not the normal competitive configuration |
| `AUTOPLAY_INTELLIGENCE_SHADOW` | Opt-in / off | Existing intelligence shadow mode |
| `AUTOPLAY_MOD_KNOWLEDGE` | Unset; optional file path | Knowledge input read only with shadow enabled; candidate gate records content hash |
| `AUTOPLAY_U13_CACHE` | Default-on; `0` bypasses | Existing observation memoization |
| `AUTOPLAY_U13_PROFILE` | Opt-in / off | U13 timing diagnostics |
| `AUTOPLAY_P1_SHOT_CACHE` | Opt-in / off | Shot snapshot cache |
| `AUTOPLAY_P1_PERIMETER_CACHE` | Opt-in / off | Shared footprint perimeter rows |
| `AUTOPLAY_P1_SPATIAL_RANGE` | Opt-in / off | Spatial range traversal |
| `AUTOPLAY_P1_ROUTE_MEMO` | Opt-in / off | Search-local route predicate memo |
| `AUTOPLAY_P1_ORDER_INDEX` | Opt-in / off | Issued-order/duplicate-actor index |
| `AUTOPLAY_P1_PRODUCTION_TRACE` | Opt-in / off | Read-only production boundary trace |
| `AUTOPLAY_P1_TASK_RECEIPT` | Opt-in / off | Task lifecycle audit |
| `AUTOPLAY_P1_CAPABILITY_RECEIPT` | Opt-in / off | Capability audit |
| `AUTOPLAY_P1_SUPPLY_CREDIT` | Three-state / unset | Experimental supply credit and investment strategy |
| `AUTOPLAY_P1_RESUME_INDEX` | Three-state / unset | Sparse resume traversal |
| `AUTOPLAY_P1_MISSION_CONTINUITY` | Three-state / unset | Mission-continuity policy (distinct from P3 continuity) |
| `AUTOPLAY_P2_KNOWN_ENEMY_RANGE` | Three-state / unset | Known-enemy roster spatial projection |
| `AUTOPLAY_P2_TASK_TARGET_INDEX` | Three-state / unset | Task target reservation-count projection |
| `AUTOPLAY_P2_SQUAD_SELECTION` | Three-state / unset | Cached rank and bounded squad selection |
| `AUTOPLAY_P2_FRONT_DISTANCE` | Three-state / unset | Exact per-plan nearest-distance projection |

Traversal/cache equivalence must be demonstrated with native digest tests.
Strategy experiments can change commands and outcomes. Never treat a successful
profile receipt or a Python test as proof of gameplay equivalence.

## Diagnostics and execution environment

| Variable | Value / default | Notes |
|---|---|---|
| `AUTOPLAY_TRACE` | Unset; actor ID (`u64`) or `list` | Actor-specific tracing; whitespace trimmed; `list` case-insensitive |
| `AUTOPLAY_TRACE_COMPOSITION` | Presence / unset | Composition sampling |
| `AUTOPLAY_TRACE_ORE` | Presence / unset | Ore/economy diagnostics |
| `AUTOPLAY_TRACE_PUSH` | Presence / unset | Advance/push diagnostics |
| `AUTOPLAY_TRACE_REFUSE` | Presence / unset | Refusal diagnostics |
| `AUTOPLAY_TRACE_SKIP` | Presence / unset | Advance skip diagnostics |
| `AUTOPLAY_V56_TRACE` | Presence / unset | Detailed legacy field/task diagnostics |
| `AUTOPLAY_TRACE_BUILD` | Keep unset | Existing gate-recorded trace input; reader outside this supplied source subset was not audited |
| `AUTOPLAY_TRACE_SITE` | Keep unset | Existing gate-recorded trace input; reader outside this supplied source subset was not audited |
| `VERA20K_TRACE` | Presence / unset | Match runner trace level; benchmark runner removes it for measured runs |
| `RA2_DIR` | Retail directory path | Match CLI also accepts `--ra2-dir`; benchmark checks retail fingerprints |
| `VERA20K_BRAIN` | Keep unset for frozen comparison | Existing engine brain selection; full reader not in supplied source subset |
| `VERA20K_IDLE_SLEEP` | Keep unset for frozen comparison | Native idle-sleep diagnostic/configuration; full reader not audited here |
| `RAYON_NUM_THREADS` | Keep unset for frozen comparison | Execution thread-count input |
| `RUST_LOG` | Benchmark forces `info` | Preserve protocol records |
| `RUSTFLAGS`, `CARGO_ENCODED_RUSTFLAGS` | Build-environment inputs | Recorded by native candidate gate |

The build gate's `POLICY_ENV` and the benchmark's `performance_env` are explicit
allowlists, not a complete inventory of an arbitrary checkout or environment.
The build gate additionally records the optional MOD knowledge file hash.
The benchmark records the two new experiment values and verifies their native
startup pair. Some legacy trace/shadow inputs are only captured by the build
gate, so keep them unset for performance comparisons. Do not infer that an
undocumented reader outside this audited source subset is unused.

## PowerShell examples

```powershell
# Default freeze: remove experiment variables, rather than assigning "0".
Remove-Item Env:AUTOPLAY_P3_FRONT_RETRY, Env:AUTOPLAY_P3_COUNTER_ROUTE -ErrorAction SilentlyContinue

# Explicit instrumented control for a separate experiment process.
$env:AUTOPLAY_P3_FRONT_RETRY = "0"
$env:AUTOPLAY_P3_COUNTER_ROUTE = "0"
```

Start a new native process after setting values. For a benchmark, also clear
unrelated debug/experimental variables, retain identical inputs, and record the
exact binary, source, manifest, configuration, assets and policy values.
See [maintenance and validation](autoplay-maintenance.md).
