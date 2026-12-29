# F1e.3–4 round 2A: actual held product identity and native placement

Baseline: 859fa995a6cd5bea95430f9a858840886db6fcfb.

The stock primary Factory projection now optionally publishes a decimal
ready_product_id, sourced from its completed native building object. Only a
living owned limbo Structure is exported, not a synthetic client actor.
PerFactoryQueues is excluded. Older views without this field remain readable
but do not supply a placement identity. The replica rejects noncanonical,
zero, duplicate, wrong-state and live-map-colliding held IDs atomically.

The ignored retail placement test reuses the verified production fixture.
It finds a native placement origin through bounded read-only Placement queries,
checks an out-of-map refusal, verifies unchanged hash/tick/credits, and checks
the held ID in the native View header. It queues one ordinary native PLACE and
requires the exact held object to appear in the committed map View, its held
slot to clear, no second production charge, and positive power publication.

This is the native/wire prerequisite, not a GUI placement implementation.
No changes to native PLACE execution or input authority. Native PLACE uses
the selected factory category's complete object, not a requested-product
identity check. Do not treat a matching client header or successful query as
a reservation or execution guard. The next slice must design explicit
product-bound admission and receiver-side correlation (or reject stale
transactions without certifying them), and route nonblocking cursor queries
without consulting local economy/factory state. Existing ordinary PLACE
semantics are preserved. T5 stays separately BLOCKED-CUA if no desktop exists.
