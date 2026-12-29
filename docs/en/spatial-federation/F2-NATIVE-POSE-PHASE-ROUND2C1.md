# F2.2c.1: native movement pose-only regional commit

Baseline 9b50ddd6613b939ac48228bad94ce9247995fdcf.

The original MovementScratch local pose publication now has a shared helper
used by both ordinary immediate commits and the regional pose-only phase.
The regional phase accepts the same real native planner's actions, and
binds the original candidate sequence, native frame and exact ownership
directory, then preflights the entire workset before executing. Only
Action::Local is supported. Ordered, unmark, wait, deferred, rejected or
rest-accounting plans refuse before the first write. Every mutation rebinds
stable actor identity to its current regional store slot; it never reuses a
source store's EntitySlot.

Tests create two actual infantry movers in separate regions, use the actual
native movement planner (not manually constructed updates), require nonzero
movement, and compare original commit with physical-owner publication. A
mixed local / ordered crossing plan must refuse without partial mutation.
The split consumes the unchanged planning source. The comparison rejoin
checks full serialized actor storage and world hash, but no frame advances
after rejoin. No claim of independent native planning, global occupancy
partition, cross-owner receiver, concurrent workers, or committed-frame
equivalence is made. The next integration must move planner read views and
global slot/index consumers to owner-qualified addresses, then route actual
ordered cell and lifecycle receivers rather than rejecting them.
