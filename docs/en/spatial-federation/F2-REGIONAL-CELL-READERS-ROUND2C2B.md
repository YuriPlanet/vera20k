# F2.2c.2b: owner-qualified native Cell list readers

Baseline 2612019e81ed4ee0d7997f4c186c97f48ef21686.

The new RegionalCellLists consumes the coordinator's actual OccupancyGrid
and validates its stable-ID list references against the two physical owners.
It explicitly retires all old ordinary slot hints and invalidates entry
dirty/target-grid publications, without changing native list membership or
order. It exposes the existing native mixed cell list and typed category
selection through owner-qualified addresses (epoch, region, actor, slot).
The original native first_category_on_layer and membership validator use
the same extracted traversal, not a separate regional selection algorithm.
Strict address resolution rejects wrong epoch, owner or actual local slot.

The attached Cell lists retain their ownership across actual native mixed
walk publication. A test queries the two physical stores before and after
the real ordered cell crossing; original source stores stay empty and no
rejoin is used. Another test injects an orphan membership and requires
atomic refusal with the original source slot hint preserved.

This is a detached reference with a central occupancy owner, not a full
regional Simulation. Existing raw world slot/entry/fog/path/fire consumers
remain unconverted. The original mixed-walk reference remains internal and
is not a production routing path. No contested reservation, raw occupation
transfer, actor migration, receiver dependency, or complete frame is
certified here. Next: use owner-resolved lookups in actual entry/target
planning and ordered receivers; maintain persistent owner state through
complete native phases, not repeated detach/rejoin.
