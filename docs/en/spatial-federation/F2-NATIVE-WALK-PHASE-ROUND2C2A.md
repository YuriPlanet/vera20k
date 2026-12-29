# F2.2c.2a: ordered native clean walking cell crossing

Baseline 4c752084a8e75cf9cf63cef6c3333ba5bac93b3d.

The existing WalkCrossCell receiver is shared by ordinary commit and a
regional mixed Local / Ordered reference. The latter preflights exact
candidate offsets, ownership, distinct crossing cells, the actual old
actor membership and an empty destination. It rebinds the actor slot
locally and runs the original pose/layer/subcell receiver and native
global occupancy remove/add in original order. New global occupancy
entries have no regional slot hint. Old global hints are retired by
contract, not globally invalidated in this slice: no slot-based reader
may use the grid until all such consumers have been rebound.

The original pose-only API continues refusing mixed plans; the new
explicit mixed API is separate. The native planner fixture must produce
one local and one ordered clean crossing, and compare actual physical
stores and coordinator occupancy with ordinary native commit. Missing
source occupancy refuses before any mutation. Rejoin is comparison
only, not a frame execution strategy. This is an intra-owner cell
crossing, not migration across a regional seam or a cross-owner
Per_Cell_Process. No contested cell, vehicle track reservation, path
wait, arrival callback, persistent regional read view or full frame
coverage is asserted.

Next slice needs the actual current occupancy*.rs and global entry
readers to retire/rebind slot caches and introduce owner-qualified
addresses. It must handle native ordered callbacks and dependencies
before a complete independent regional frame is claimed.
