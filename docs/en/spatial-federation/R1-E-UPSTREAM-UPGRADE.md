# R1-E — pinned upstream upgrade rehearsal and acceptance workflow

ADR-001 remains binding. The R1-C/D reference tree is
`9b64fb721d8cd8b3550d086e53a87ca803f75584`. P1-J remains the last
locally Rust-accepted reference. This increment changes tools and documentation,
not gameplay, native execution, or Cargo dependencies.

## Scope and acceptance boundary

`tools.spatial_federation.upgrade` reconstructs the old candidate from the
three-layer manifest, checks SHA-256 and exact Git tree identity, and replays
its patch delta onto a distinct descendant of the pinned upstream. A real
candidate must match a fetched remote-tracking ref; the operator is responsible
for fetching the genuine upstream repository. It compares the full upstream
and Spatial path inventories, including overlapping paths and categories. It
uses a temporary Git index; no main checkout, branch ref or staged/uncommitted
source is changed by planning. Git object writes are intentional. No fetch or
publish is performed by the planner. Every candidate must still be reviewed.

On an application failure, the planner retains the report and Git diagnostics,
and emits no candidate unless the operator explicitly supplies a reviewed
resolution tree. `conflict_paths` lists unmerged index entries only; a direct
application error (such as an add/add collision) may leave that list empty,
so inspect `replay_exit`, `overlap_paths`, and `replay.log`. Do not treat a
nonzero replay result as success even if the conflict list is empty. For manual
resolution, unexpected nonoverlap changes or lost edits are reported separately.
After clean replay or explicit resolution, the candidate patch is reapplied to
an independent index to verify its target tree, and a new classified patch
series is exported with static dependency checks. Static-audit failures are not
valid candidates. Rehearsals are explicitly labelled and cannot enter the real
upgrade validation command.

Validation requires a detached candidate worktree at the exact new upstream
commit, with the exact candidate tree staged, no extra tracked changes, and no
untracked nonignored files. It calls the existing cumulative verifier, now also
including Python tools and the Node gateway/lockstep gates. It records the
candidate tree, actual exit status, log checksum, generated server lock checksum
and whether the source tree stayed unchanged. Only a newly generated untracked
`spatial/Cargo.lock` is permitted after the run; retain and review that lock.
Ignored build outputs and machine-local files are not included in the source
identity. Without explicit legal retail assets the report remains partial even
if other gates pass. With assets, named native tests and retail smoke must pass;
this still yields `gates_passed_pending_review`, not automatic release approval.
Review changed rule dependencies, Classic behavior, the lock, and remaining
integration patch debt before adopting the revision. A complete end-to-end
player session and performance goals remain separate gates.

## Local workflow (PowerShell, from the patched Spatial repository)

First verify R1-C/D plus this increment on the original pinned engine, before
attributing any errors to an upstream update:

```powershell
python -m tools.spatial_federation.verify --repo . --log ../spatial-r1e-baseline.log --retail-dir 'D:\Games\RA2'
```

Use the included current `upstream-series` directory, not an earlier checkpoint's
manifest. Keep it outside the candidate worktree. The original base is retained
for rollback. Fetch the official main into a distinct remote-tracking ref; this
command does not merge, update or switch the local main branch. If the shallow
history cannot prove ancestry, obtain sufficient history from the official repo.
Do not substitute the local Spatial fork's `origin` for the actual upstream.

```powershell
git fetch https://github.com/YuriPlanet/vera20k.git refs/heads/main:refs/remotes/spatial-upstream/main
$new = git rev-parse refs/remotes/spatial-upstream/main
python -m tools.spatial_federation.upgrade plan --repo . --series ../r1e-package/upstream-series --new $new --upstream-ref refs/remotes/spatial-upstream/main --out ../r1e-plan
```

Paths are examples, replace them with the unpacked series and new output path.
The output directory must not exist. Use the exact full SHA. Read `report.json`
(upstream changes, overlaps, static audit, old/new patch debt) and `replay.log`.
A `candidate_ready_for_review` status is necessary but not sufficient for
validation. Review actual rule changes and the candidate patch, even for clean
three-way applications.

For clean replay, after review:

```powershell
git worktree add --detach ../vera20k-r1e-candidate $new
git -C ../vera20k-r1e-candidate apply --index ../r1e-plan/candidate.patch
```

`git -C` changes the base for relative paths; use an absolute patch path if
these directories do not share a parent. Run the original reviewed tool with
the candidate checkout as `--repo`, keeping logs outside it:

```powershell
python -m tools.spatial_federation.upgrade validate --repo ../vera20k-r1e-candidate --report ../r1e-plan/report.json --log ../r1e-upgrade.log --retail-dir 'D:\Games\RA2'
```

Send `report.json`, `replay.log`, `r1e-upgrade.log`, `r1e-upgrade.log.json` and
reviewed `spatial/Cargo.lock` (if created). Do not send retail assets or personal
settings. If fetch or replay fails, the error and report are sufficient for the
next engineering step; provide the exact new upstream Git revision and source
with history when conflict resolution requires it.

## If a conflict needs manual resolution

Keep the original candidate and upstream untouched. In a disposable worktree
at `$new`, create a temporary patch commit from the old target tree with the
old upstream as its parent (both identities in the report). Cherry-pick it
without committing; manually resolve the integration seams and stage only
reviewed files. Do not blindly pick all of either side, especially for native
rule or lockfile changes. The temporary commit is not a main-branch update.

```powershell
$r = Get-Content ../r1e-plan/report.json -Raw | ConvertFrom-Json
$oldPatch = git commit-tree $r.old_spatial_tree -p $r.base_revision -m 'Spatial integration reference for local upgrade'
git worktree add --detach ../vera20k-r1e-candidate $new
git -C ../vera20k-r1e-candidate cherry-pick --no-commit $oldPatch
# Resolve conflicts and stage reviewed files in the candidate worktree.
$resolved = git -C ../vera20k-r1e-candidate write-tree
python -m tools.spatial_federation.upgrade plan --repo . --series ../r1e-package/upstream-series --new $new --upstream-ref refs/remotes/spatial-upstream/main --out ../r1e-resolved --resolved-tree $resolved --resolution-note 'Describe the reviewed fixes and retained upstream rules'
```

`write-tree` fails for unresolved index conflicts. Review `nonoverlap_review_paths`
(if present), which are paths with unexpected divergence outside the overlap
set, and the complete resulting patch. If the cherry-pick operation is still
in progress, use `git cherry-pick --quit` only after saving the resolved staged
tree; do not abort and discard the resolution. Validate with the new report
against that exact staged tree. A passing run is evidence for a subsequent
explicit baseline adoption decision. Preserve the old upstream + patch series,
lock and accepted binary; after review, pin the new SHA and use the re-exported
series for future upgrades. Never auto-push or auto-merge main.

## This checkpoint's actual evidence

The supplied source is a shallow clone at the old upstream base, with only
Spatial development commits above it. The remote points at a Windows local
repository unavailable here. A read-only attempt to query the official GitHub
main failed at DNS resolution. No actual new upstream commit was obtained, no
Rust toolchain is installed, and no real server binary or retail run is claimed.

Synthetic descendants of the real upstream source exercised the whole
patch series: a disjoint README change and a nonconflicting edit in an
overlapping native source file replayed and preserved both sides, including
static dependency checks and patch reconstruction; a colliding addition at
the native spatial compute file was refused with a nonzero Git result and no
candidate. These are deliberately synthetic, not real upstream
updates. Unit fixtures test disjoint and overlapping edits, conflict refusal,
manifest tampering, invalid pins, manual resolutions, fetched ref checks and
partial-gate handling. R1-E tooling has a source implementation; R1-E actual
upstream upgrade acceptance is still blocked. R1-C residual native integration
seams and R1-D actual independent build remain open. No claim of reduced
maintenance cost, F2 completion or performance uplift is made.
