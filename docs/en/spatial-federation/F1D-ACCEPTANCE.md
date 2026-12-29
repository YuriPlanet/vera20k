# F1d acceptance: native MCV Deploy vertical slice

Status 2026-12-27: **NOT PASSED**. CUA access to the native GUI is not approved
yet. This page is the precise evidence contract and the procedure for the
remaining real-mouse gate. It does not turn the completed non-GUI pieces
into F1d acceptance.

## Required real input

1. Start a fresh Arctic host with the same map, seed, opponents, and difficulty
   as the native client. Use the exact map file (not `tests/maps/match.map`).
2. Before the GUI attaches, capture a pre-deploy `/state` and a full `/view`:
   `node tools/spatial_federation/f1d_acceptance.mjs capture before.json`.
   This helper is read-only; it sends no order and never starts a GUI. It
   chooses a 64x64 rectangle around the owned AMCV from `/state` if none is given.
   Use `--rect x,y,width,height` or `--from previous-capture.json` when needed.
3. Start the native `vera20k.exe -SPAWN` client with the same map and seed and
   the private preview address/token in its process environment. Wait for
   `spatial native preview received first verified view` and `local tick remains 0`.
4. Through the real native GUI (CUA mouse + keyboard), select the viewer-owned
   MCV and issue Deploy (D key, and/or the native self-click action). Capture a
   screenshot of the resulting frame. Do not use a developer button or a direct
   HTTP order for this step.
5. Wait until host `/state` no longer lists that MCV and lists an owned
   construction yard. Close the GUI before calling `/view` again: one
   acknowledged view baseline exists per local host and concurrent polls are
   refused. Do not run `/view` while the GUI is still polling.
6. With the GUI closed, capture the post-deploy pair using the same rectangle:
   `node tools/spatial_federation/f1d_acceptance.mjs capture after.json --from before.json`.
7. Evaluate the captures and the GUI log:
   `node tools/spatial_federation/f1d_acceptance.mjs check before.json after.json ra2.log report.json`.
   Exit 0 means the structural checks passed; exit 1 is a failed check; exit 2
   is a usage/capture error. The operator still has to review the screenshot.

The capture rectangle is a diagnostic rectangle, not the GUI camera rectangle.
On the clean 2026-12-27 run the GUI first requested `(265,131) 64x64`; choosing
the same centre with 64x64 in the helper gives `(262,130) 64x64`. Both are valid.
The check compares map identity and dimensions, not those two rectangles.

## Expected `/view` and `/state` fields

On the fresh 490x490 Arctic map with seed 24301, the saved first-view evidence
showed 14 actors in the rectangle (13 owned) plus the viewer house `Player`.
These exact IDs are observations from that run, not constants to hard-code:
read the before capture on every run.

- before: `/state.observation.house.name` is `Player`; `.units` has exactly one
  owned `AMCV`, id `15109`, at `(294,162)`, health 1000. `/view.actors.upsert`
  contains the same id with `owned:true`, `type_name:"AMCV"`, `category:"Unit"`.
  `build_options` is empty in this starting state.
- after: that MCV id must be absent from both `/state.observation.units` and
  `/view.actors.upsert`. Both must contain the same new owned construction yard
  id: in the protocol probe below it was `15385`,
  `type_name:"GACNST"`, `category:"Structure"`, `owner:"Player"`, `x:293,y:161`,
  `health:1000` in `/view`, and the same id/owner/type in `/state`.
  `build_options` must contain `GAPOWR` (the yard is operational and offers the
  power plant cameo). Do not infer this from a nearby building: require the old
  MCV id gone, the new yard id present in both state and view, and the single
  submitted Deploy ticket naming that old MCV id.
- The two full captures keep the same 490x490 dimensions,
  `map_source_sha256`, `rules_hash`, and rectangle. `baseline` is null because
  `capture` requests a fresh snapshot after the GUI is closed.

`/view` has no per-object lineage field. The check therefore combines the
before/after roster, the single submitted ticket, the admission receipt, the
common tick ordering, and the state/view agreement. It does not claim a
separate native lifecycle callback or a resulting-object provenance field.

## Expected native GUI log fields

A fresh `ra2.log` from the build at `29036d2cb2` or later must include:

- `spatial first view request: (265, 131) 64x64; local map 490x490`
- `spatial native preview received first verified view: server tick 723, actors 14, local tick remains 0`
- `spatial order submitted: client_order_id <n>, observed tick <n>, order {"action":"deploy","unit":"15109"}`
- `spatial order admitted: client_order_id <n>, observed tick <n>, admission tick <n>, sequence <n>; execution awaits a verified view`

The first two lines identify the bounded GUI view and zero local tick. The
searchable order lines give the client ticket, the last view tick it used, the
wire order with the old MCV id, and the server's queued receipt. The submitted
line exists only after the `spatial order submitted` log addition in this
follow-up, so rebuild the GUI from the committed source before using it.
`observed tick` is the view tick before submission; `admission tick` must be at
least that value and the post-deploy `/view.tick` must be at least the admission
tick. The check also rejects any `spatial preview stopped`, start failure,
`spatial order refused`, `spatial order was not submitted`, or unsupported-order
diagnostic in the same log.

If the GUI log is from before the new submitted-line logging, the evidence is
incomplete for this checker: rerun after rebuilding, do not hand-copy fields.

## Non-GUI protocol probe (reference only, not F1d acceptance)

To validate the expected field shapes without a GUI, an isolated same-map host
was driven only by diagnostic HTTP (never by a mouse or keyboard):

- before `/view` at tick 180, rect `(262,130) 64x64`: 14 actors; owned AMCV
  `15109` at `(294,162)`, health 1000; empty `build_options`.
- POST `/request` `{cmd:"order",order:{action:"deploy",unit:"15109"}}` returned
  HTTP 200 `{event:"queued",tick:321,sequence:1}`.
- `/state` at ticks 330 and 342 still had the AMCV; at tick 351 it had no AMCV
  and one `GACNST` id 15385, owner Player, cell (293,161), health 1000.
- post `/view` at tick 453 and the saved after capture at tick 663 showed no
  actor id 15109; one owned `GACNST` id 15385; `build_options` = [GAPOWR].

Evidence: `C:\Users\haojun0823\AppData\Local\Temp\starqi-spatial-f1\f1d-protocol-probe\`
(`before.capture.json`, `after.capture.json`, `deploy-receipt.json`). The
probe did not start a GUI and its Deploy came from the diagnostic API, so it
does not satisfy this page's required native-mouse gate. It only confirms the
server-side effect and the field shape the real GUI evidence will use.

## Checker coverage

`tools/spatial_federation/f1d_acceptance.test.mjs` covers a complete passing
fixture, queued-without-yard, preview/order failure text, wrong MCV id in the
ticket, state/view yard-id mismatch, missing admission receipt, and exact log
parsing. The checker does not prove that a mouse was used; that remains a
human/CUA observation with a screenshot.

Validation on 2026-12-27: 8 acceptance-checker tests passed; all 41 spatial and
dedicated Node tests passed; app-match 165 passed (1 ignored) and app-input
302 passed (11 ignored) with their focused feature sets. These are offline and
unit/regression results only. Not one of them is native CUA acceptance.