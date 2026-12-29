# F1e.1–F1e.2: stock remote production sidebar

Baseline: 533b27e111a633584ca2d287111a4cd43b461649.
Implementation candidate; GUI and Rust compilation require local validation.

The verified replica header owns displayed credits, power, build options,
factory state, queue and progress. No local economy/factory simulation is
advanced. The native sidebar's retained strips and art hydrate the server's
type identities; the remote branch does not reconcile local Factory links
or run local production prediction. Economy-only updates wake presentation.

The first ordinary left click on an available type in an idle stock
category submits one named Build via the existing single-operation worker.
The native server retains admission and actual execution authority. Busy,
unverified, ambiguous, unsupported, and occupied-slot requests do not fall
back to local gameplay. A queued reply is not a completed build.

Scope: stock House factories only; no placement cursor or ready placement,
repeat/queue/cancel, superweapon, per-factory production, economy audio or
all gameplay input paths. Build progress / Ready is drawn from the accepted
header. Unsupported active types can be shown without claiming availability.
Art hydration requires matching local rules/type identities.

Run the ignored retail power-plant test with RA2_DIR and
VERA20K_REQUIRE_RETAIL_ASSETS=1. It explicitly deploys the starting MCV,
queues GAPOWR, observes intermediate progress, real spend and a ready held
product. It does not certify GUI clicks or building placement.
