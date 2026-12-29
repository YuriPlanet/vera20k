# F1e v2c.1: product-bound native foundation preview wire

Baseline c1b1c53342de63e10627ffe0859cc1d3c9e4843d.

New additive placement_held read-only query carries exact canonical positive
decimal product ID, canonical type name and foundation origin. The current
native held product must match before evaluation. The response echoes the
identity and native committed tick. It carries actual native per-cell level,
slope and validity, along with the original aggregate gates and reason.
Only a bounded (at most 256 rectangle cells), currently visible foundation
with visible unique native cells is disclosed; otherwise preview is null.
No hidden cell occupancy, wall filler or invented local validity is sent.
The MatchClock validates the tick and echo and does not allocate a command
admission sequence. Ordinary placement and v2b guarded order are unchanged.

This is the server/wire slice, NOT a GUI hover implementation. Next: typed
client validation against matching local foundation identity and map bounds;
one bounded nonblocking hover operation; coalesce cursor movement, discard
responses for a changed product/origin/generation, invalidate on a new
replica tick; ensure view polling and explicit click cannot starve. Null or
stale preview must not paint a legal foundation. Click still queries and
admission/receiver recheck the actual product. No local gameplay prediction.
