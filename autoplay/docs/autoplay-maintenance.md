# AutoPlay maintenance and merge validation

## Scope and status

Freeze the Integration default policy. Stop adding tactics until upstream merge
review and regression acceptance are complete. Preserve native admission,
manual control, observation-limited planning, existing architecture guards,
and the proven economy recovery. Deferred FrontAllocation and CounterContinuity
experiments remain default-unset; the separate CoreSurvival candidate is not part
of this source archive.

The recorded Integration run (`integration-original-ai-20261208`) has source commit
`d7a22c407a835f9ef0d6a771513346d19db4d41f` and binary SHA-256
`d002029b7e74664b84f9d60d2d78f04dabab6267d043b10a9a446665cf379f5d`. This identifies the **tested historical build**,
not a proof that a reconstructed or subsequently cleaned checkout is identical.
The result archive reports an empty tracked diff. The full checkout, untracked
files and native build receipt are not present in this review.

| Original Hard AI, 120 cases | Wins | Losses | Wall-clock cap | Logic cap |
|---|---:|---:|---:|---:|
| R5f | 94 | 18 | 7 | 1 |
| p29 | 75 | 27 | 10 | 8 |
| p31 Recovery | 90 | 25 | 3 | 2 |
| Integration (both experiments unset) | 90 | 25 | 3 | 2 |

The p31 and Integration results agree on all 120 outcome classifications,
and all 117 non-wall-clock terminal ticks. Three wall-clock-capped matches
have different final sampled ticks. The recorded maps, sides and rules
hashes match across all 120 pairs; all 240 raw log SHA-256 values were
verified against their result receipts. This supports the observed default
behavior, not equivalence of every native command or enabled experiment.
Earlier non-explicit-AI batches are historical evidence only; do not pool
them with explicit Original-Hard comparisons.

Historical manifest SHA-256:
`e012c60198f66ae3560ba929fd58cc722b6757015209b50b7cc19978a6991d10`.
Historical configuration: 200000 logic ticks, 512 per frame, 1800-tick
progress interval, Hard, one opponent, 10000 initial credits, zero starting
units, 3600-second wall limit; configured jobs=32. Compare wall time only
under comparable worker load and machine conditions.

## Documentation ownership

- [Configuration reference](autoplay-configuration.md): switch semantics,
  defaults, supported use and experimental boundaries.
- `spec.md`: existing architecture/design contract. Keep it; this review
  does not have its contents.
- `benchmark-v42.1.md`, `autoplay/benchmarks/v41.json`, and the existing
  specialized benchmark manifests: keep the existing protocol and reproducible
  case inputs. These are not disposable notes.
- `ap010-tests.json`: machine-readable native acceptance plan; do not delete
  or replace with a prose checklist.
- Historical per-patch READMEs, test-first notes, launcher variants, native
  receipts, benchmark logs and original-source copies belong in external
  release/experiment archives, not the new merge package. Do not copy the
  old package wrappers into the repository.

This review has the cumulative overlay, not a complete repository inventory.
No existing repository document is deleted by guessing from its name.
Review remaining documentation with `git ls-files` and `git grep` in the
actual checkout. Remove obsolete files only after checking links, scripts,
and ownership. The new package intentionally excludes historical wrapper
documents; the original archives remain available as evidence.

## Acceptance commands

From the actual repository root:

```powershell
python -m unittest discover -s tools/tests -v
python -m tools.autoplay_candidate_check --build-fast --out target/autoplay-validation/merge-freeze
```

The Python suite uses temporary synthetic manifests for mocked profile
CLI cases, so it does not require retail assets or a historical benchmark
file. It never writes a fake `v41.json`. Native performance/match execution
still requires the **real** manifest, retail data, Cargo toolchain and full
source tree. The candidate gate requires all 172
registered Rust tests (170 prior + two configuration tests), the existing
six architecture guards, and a successful native build. The focused Rust
suite may run additional tests beyond the mandatory plan. Do not waive a
missing/ignored test or edit the guard list to make a build pass.

Use the resulting `receipt.json` and binary SHA-256 as the build record.
Set both P3 experiments to unset for a normal frozen-default test. Confirm
the native startup markers and original Hard profile. An example short
default-policy probe from a Windows repository, with the actual retail path:

```powershell
Remove-Item Env:AUTOPLAY_P3_FRONT_RETRY, Env:AUTOPLAY_P3_COUNTER_ROUTE -ErrorAction SilentlyContinue
$bin = "target/autoplay-validation/merge-freeze/native-target/fast/autoplay-match.exe"
& $bin --ra2-dir $env:RA2_DIR --map Bermuda.mmx --country yuri --opponent yuri --seed 20759 --ticks 1800 --per-frame 512 --progress 1800 --difficulty hard --opponents 1 --credits 10000 --units 0 --profile-receipt --original-ai 1
```

Keep historical policy/debug environment inputs unset. Verify the expected
opening, terminal output, profile/rules receipt and both-unset integration
marker in the log. A short probe is a smoke check, not match-strength proof.
If a full regression is necessary, reuse the existing benchmark CLI and
original manifest with a fresh output directory; use selected seeds first
(`--stage-seeds`) and never automatically launch 120 matches. The previously
recorded 120-match result is sufficient evidence for a freeze proposal,
not native certification of this cleanup patch.

## Merge checklist

- Review the squashed diff for configuration, tests and docs; no intentional
  tactical threshold, economy, purchase, or native rule changes in this cleanup.
- Preserve default values and established revision/log markers.
- Ensure no generated binary, log, old patch series, temporary fixture,
  local retail file or build output enters the merge.
- Run the native gate and inspect the recorded source and binary hashes.
- Any actual default-behavior regression blocks the merge; isolate it before
  enabling a deferred feature. Re-run the representative seeds as needed.
- Keep future behavioral experiments in separate changesets after the freeze.
