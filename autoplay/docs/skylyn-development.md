# SkyLyn Native development plan

## Scope and baseline

- Base: `2a6e549d9cff12babd8cd8c5e5704ba4a03692ce` (`autoplay-skylyn`).
- Source: the maintainer-tested native fork of AutoPlay v4, merged with the
  maintainer-selected upstream revision. Shallow history does not prove ancestry.
- Product boundaries: [spec.md](spec.md); responsibility/interface ownership:
  [architecture.md](architecture.md); actual feature inventory:
  [coverage.md](coverage.md).
- Design authorities: maintainer-provided SkyLyn v1.0 frozen ARCHITECTURE,
  CONTRACTS, INVARIANTS and CONFORMANCE; the L0/L3/L4 development specification
  and deep-research report provide engineering guidance. Historical WASM
  implementations and match records are research, not runtime dependencies.
- Native only. Retain portable contracts where useful; do not change the WASM
  host or wait for its SDK. Keep human delegation and full offline autonomy on
  the same policy. No third policy, no network enablement, no engine rule changes.
- Preserve established native behavior while introducing evidence-bearing
  interfaces. The maintainer runs Rust compilation, native tests and matches
  locally. Static inspection is not a passing native test.

## Work packages and acceptance

These are dependency/acceptance gates, not estimates or claims of completion.

| WP | Work | Concrete acceptance |
|---|---|---|
| 00 | Baseline and repeatable validation | Record exact source, rules, inputs, seed, build and controller; establish native test/benchmark baseline before gameplay comparisons. |
| 01 | Typed admission and feedback | No admitted effect is inferred from proposal; cooldown, scope, manual priority, budget, capacity, refusal and queue admission distinguished. Preserve compatibility while migrating each consumer. |
| 02 | Authority and identity | All affected own actors/resources checked; stale proposals denied on explicit scope/owner change; preserve in-flight effects and manual priority. |
| 03 | Legal observation | Seat-specific current and remembered facts; hidden-world paired fixtures; missing facts and incomplete results do not become absence or false. |
| 04 | Effective capabilities | Reuse processed rules; enumerate actual resolved slots, distinguish potential from selected weapons; test multiple slots, elite, passengers, deployment, unknown effects and MOD rule changes. |
| 05 | Knowledge queries | Describe/check/estimate/search/forecast; evidence, freshness, completeness and deterministic work limits; no resource assignment or command authority. |
| 06 | Persistent decisions and tasks | L1 purpose/fixed vs delegated parameters; L2 operations, exclusive actor tasks and commitments; no duplicate task identity or resurrection after withdrawal. |
| 07 | MCV and ready-building chain | Verified deploy/lineage and placement, blocked and stale candidates, denial and takeover; no new payment for the same ready product. |
| 08 | Production and accounting | Reserves, actual spending, in-progress and delivered facts separate; six of ten deliveries survive factory loss; replacement only within delegated bounds. |
| 09 | Work and scheduling | Measure/query/command separate from one another, deterministic bounded continuation, freshness and no indefinite starvation. Measure from WP00; introduce limits per slice. |
| 10 | Domain expansion | Defensive placement, mining, individual local combat, spy, regional engagement; validate each using real native effects, L0/L3/L4 spec and L2 support commitments. |
| 11 | Broader parity and improvement | Naval/air, combinations, special effects, MODs; compare with fresh v4 baseline on paired seeds, independent holdout and separate performance/architecture measures. |

## AP-021 implementation boundary

AP-021 extends the first house-intent migration in the native fork. The
following is a source inventory, **not** a conformance report; native
compilation, effects and gameplay have not yet been tested for this candidate.

| WP | Implemented in candidate | Remaining before acceptance |
|---|---|---|
| 00 | Existing candidate gate and paired benchmark retained; all-pair exclusion CSV and tests. | Fresh baseline and candidate binaries, run receipts and independent holdout. |
| 01 | House and actor order admission receipts; ready-building and regional production consumers. | Persistent native attempt IDs, definitive execution/effect receipts, full migration of legacy consumers. |
| 02 | Immediate explicit group-change notification, revoked task/dedup cleanup, released passenger authority checks. | Global grant generations, correlated cancellation and authority/effect tests across commands. |
| 03 | Seat-bound memory, legal current contact/fire and visible ore; paired-hidden-world fixture. | Audit remaining legacy observations and add broader cloak, disguise and MOD fixtures. |
| 04 | Processed base-slot and elite-mode enumeration; live gunner/weapon query with partial coverage. | Passenger combinations, deployment, special effects, spawned weapons and MOD conformance. |
| 05 | Read-only query port with stamps, evidence, coverage, budgets, paged site candidates, partial domain models. | Full model families, calibrated losses/routes/time forecasts, portable continuation across snapshots. |
| 06 | Persistent task IDs and rollback semantics in existing exclusive actor ledger. | General persistent operations, fixed/delegated parameters, cross-resource commitments. |
| 07 | Typed ready placement and task-bound queued MCV witness. | Exact native object lineage, terminal/cancellation correlation, native blocked/takeover scenarios. |
| 08 | Native economy quote, admission-correlated regional route and distinct delivery progress. | General batch production, reservations, exact debit/product attribution, multi-producer replacement policy. |
| 09 | Local query budgets and site cursor. | Global deterministic scheduler, cost measurement and starvation prevention. |
| 10 | Active consumers in placement, combat, spy, census and diagnostic intelligence; legal ore input. | Complete defensive/mining/combat/spy/regional vertical scenarios with native effects and policy tuning. |
| 11 | Existing native domain modules and parity/holdout tooling preserved. | Broader naval/air/combined/special/MOD migration and comparative evidence. |

The current query budgets count explicit operations, not CPU instructions.
The existing native inner predicates may still have their own variable cost.
Do not equate an observed building with verified native lineage or a unit
leaving its factory with a correlated execution receipt for every production
domain. Do not promote a partial model into automatic authorization.

AP-021 adds focused test names to `tools/autoplay_test_plan.json`. The local
candidate gate remains responsible for checking the actual native test
inventory. The paired benchmark's optional `compare --all-pairs-output FILE`
records excluded and missing pairs along with valid pairs; `--output FILE`
retains its existing valid-pairs-only contract. A nonzero compare exit still
signals incomplete or incompatible pairs. Keep logs and receipts even if the
candidate loses, crashes, times out or cannot be compiled.

## Cleanup and naming discipline

Cleanup is a continuous work track, not a one-shot deletion of old code.
Separate semantic changes from mechanically verified renames/removals wherever
possible. Use explicit domain names instead of historical round numbers for
new internal symbols. Preserve diagnostic/test names and public configuration
keys until each external caller has migrated. Keep raw match evidence elsewhere.

| Existing area | Classification / action |
|---|---|
| `src/sim/strategy/assist/` | Active default v4 Brain. Classify each pass by responsibility and consumers; migrate its behavior before removing legacy paths. |
| `autoplay/src/policy.rs`, manager/job/profile | Alternate v2 policy selectable in current UI and test harness. Not dead just because it is not default. Do not delete until an intentional retirement decision covers its callers and tests. |
| `src/bin/autoplay-match.rs`, `autoplay/src/bin/match.rs` | Two active package targets; compare flags, tooling and semantics before consolidating. Do not rename/delete an executable just because their names match. |
| `AUTOPLAY_*`, `VERA20K_BRAIN`, numbered audit flags/log fields | Some are still runtime inputs or parsed historical evidence. Trace source, tools, test fixtures, and documentation. Migrate config/report schemas with named aliases only as needed. |
| `src/sim/control/brain.rs` legacy callbacks | Compatibility boundary, not a second source of truth. Remove each only once migration and tests prove no consumers remain. |
| `SiteJob` placement proposal/settlement | Use evidence-specific names and states (proposal vs queued vs observed); remove the misleading assumption that placing a proposal in Outbox submits it. |
| `src/rules/capabilities.rs` fixed eight-slot scan | Confirmed static restriction, not a cleanup-only deletion. Modify in WP04 after checking every Tag consumer and the resolved slot representation; potential capabilities must not enable incorrect live actions. |
| `autoplay/docs/` | Link canonical contracts instead of duplicating or silently deleting history. Update inbound references together. |

AP-021 removes unused private assist helpers `able_for` and
`enemy_economy`, and the unused policy-local RNG field and draw helper
(the native match seed is unchanged). Two historical decision helpers are
now compiled only with their existing test feature. Public v2 selectors,
diagnostic fields and separate package executables are deliberately retained:
they are still reachable through supported callers.

Before deleting or renaming a symbol, list consumers (including conditional
features, scripts, diagnostics, UI, public API and tests), establish genuinely
unreachable or superseded behavior, preserve provenance if meaningful, and run
its relevant compiler/native checks. A grep result alone is not dead-code proof.
Never remove failed tests or suppress warnings as a substitute for migration.

## Testing and review

- T0 rules/types; T1 deterministic model and task/contract fixtures; T2 actual
  native command/authorization/effect tests; T3 paired games and performance.
- For each package validate existing relevant tests and new positive/negative
  tests. Do not count queue acceptance as native effect proof.
- Record every run with inputs, revision, binary, rules, map, seed, controller,
  grant, limits, result and raw log. Separate crash, tick cap and wall-clock
  timeouts from decisions. Do not reuse historical equal hashes as independent
  trials or conflate historical wins with the fresh baseline.
- Preserve architecture guards; inspect dependency changes, authorization,
  effect attribution and practical behavioral regressions before merge.
- Maintain a concise current handoff outside this document, not an appended
  per-round status diary.

The current AP-022 candidate implementation and verification boundaries are
documented in [SkyLyn Native AP-022 candidate](skylyn-ap022-native.md).
