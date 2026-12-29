# F1e.5b: natural native mining and deposit witness

Baseline 2612019e81ed4ee0d7997f4c186c97f48ef21686.

This is a new real-retail integration gate, not a new mining algorithm.
It reuses native GAPOWR production and guarded refinery placement, then
issues no further commands. It observes the refinery's naturally created
single local miner and requires an empty hold, positive ore acquisition
while harvesting, loaded return, reciprocal native refinery contact,
actual travel from the harvest cell, unload state, and a same-frame
decrease in ore cargo with a positive matching stock payout. Spending
must remain unchanged. Existing miners, replacement miners, ambiguous
multiple sources, missing harvest/dock or payout are not certified.
No map/ore/cargo/mission/credits injection and no direct unload invocation.

The selected default XMP03T4 retail scenario and placement are inherited
from the existing chain. The gate is deliberately strict: if the native
map or refinery exit does not permit natural mining, preserve progress
and NOT_COVERED evidence before choosing another real map or correcting
the actual native path. A positive ore deposit is not proof of complete
unloading, departure, a second harvest cycle, vehicle production, or GUI.
The final GUI/economy-combat and full-match gates remain separate.

A second independent ignored retail gate extends the established stock
building chain through GAWEAP and MTNK. It requires actual intermediate
vehicle progress, retained product identity, automatic exit without
PlaceMobile, native cost and the owned actor in View. This gate uses a
fresh session and does not depend on the mining test or its result.
Vehicle automatic exit does not prove movement commands or combat.
