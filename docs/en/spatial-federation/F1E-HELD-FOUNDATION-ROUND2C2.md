# F1e v2c.2: server-backed native hover input

Baseline 9b50ddd6613b939ac48228bad94ce9247995fdcf.

The native cursor resolves only geometry from the matching local content
handshake. The attached world never evaluates placement locally. A latest
desired mailbox captures exact held ID/type/origin, expected sparse foundation
shape and verified revision. At most one hover query is issued per revision
through the existing single outstanding I/O worker. An A-B-A cursor sequence
still changes generation. View polling has priority and a short service window
after a view permits new input. No event FIFO or background order retry.

The response must echo identity/origin, have tick no older than the request
view, and match the full expected native foundation shape, bounds and dimensions.
Null/refused/stale/malformed responses paint nothing. Valid replies feed the
existing BuildingPlacementPreview draw input with native cell level, slope
and validity, including blocked red cells. New verified views and submitted
orders invalidate the previous preview; moving/cancelling clears the desired
key. A query does not consume the verified-view permit for an explicit order.

This is asynchronous hover, not a reservation. Query latency limits the
visible preview rate; a busy worker still refuses clicks as in v2b and does
not auto-retry. No claim of compositor/desktop proof. Existing click-time
query and guarded native admission/receiver remain unchanged.

The renderer also suppresses saved local pending placement overlays in attach
mode. The retail query regression now requires a hidden map origin to return
null, with the existing unchanged-state checks.
