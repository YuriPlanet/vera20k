# Wave4E: unified native movement publication (P0)

Baseline: `6a7d49221ad8ad9e74fe8a8e00dd219ce5b78022`.

The existing live Track corridor now also accepts ordered WalkCrossCell
and packed UnmarkLocal in the same phase. The original Walk-only corridor
remains the first choice; original Track-only statistics remain separate.
No new simulation rules, region storage mode, or save encoding.

All actual actor addresses and slots, current cells, walking destinations,
Track head/handoff/corner/clear cells and UnmarkLocal clear cells are checked
before writes. A single coordinate claim table rejects different actors
touching the same cell, even across different native planes. Actual crossing
lists and raw recipient sets are validated by the existing physical stores.
Unsupported or conflicting phases fall back to the original ordered lane.

UnmarkLocal uses the native packed GroundUpdate kernel and clears only
its named raw planes, without consuming the retained Ares alternate plane.
Its original Foot suspension precedes movement staging; ordered Track
suspension remains after the movement hand-out. The shared regional writer
preserves both sequences. Actual Actor, Raw and Cell barriers complete
within the same native phase, without intermediate callbacks.

New diagnostics count mixed batches, ordered walking crossings, ordered
tracks, packed unmarks, actual row writes and measured worker overlap.
Existing Walk-only and Track-only evidence is not added to these counts.

Tests require two actual planner TrackStart actions plus one actual planner
WalkCrossCell in the same phase, ordinary/serial/parallel canonical bytes
and journals. Explicit native receiver fixture tests two packed UnmarkLocal
actions plus one walking crossing, including retained alternate plane and
Foot suspension. Actual competing native TrackStart actions in a mixed
phase must preserve original first claimant priority. An explicitly
modified post-plan walking destination tests cross-kind Cell/Raw conflict
refusal before any mutation; this is not claimed as planner-generated
competition. Retail logs report actual coverage, including zero.

P1 remains ordered: batched path install claims the ready answer and can
reorder the native occupancy list; aircraft slot claim notifies Foot and
may clear its previous slot (including same-owner self-clear). Neither is
safe to admit by merely adding a new action variant. These require actual
queue and notification closure, not a synthetic parallel slot map.
No independent full region frame, adaptive cohort or performance claim.
