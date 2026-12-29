# F2.2b initial physical native entity storage

Baseline c1b1c53342de63e10627ffe0859cc1d3c9e4843d.

RegionEntityOwners consumes a quiescent native EntityStore, validates complete
stable-ID ownership before extracting any row, and moves each actual cold
GameEntity and full HotRow into its region's separate EntityStore. No clone,
serialization, native destruction or respawn is used. Unknown/missing actors
or unsupported lifecycle state refuse the entire split without losing the
original source. Old slot handles are invalid across stores/epochs. Derived
Rest marks, slot generations, write stamps, occupancy and reader caches are
NOT transferred. These stores cannot yet be installed into a running world.

The first owner-bound kernel uses the existing native per-actor visit/stage
clock, rejects foreign actor writes and compares actual row state to the
ordinary native store. A test-only detached recombination compares world
state_hash without advancing the reconstructed world. This is a physical
storage and local-kernel experiment, not committed-frame equality or
independent regional Simulation execution. No receipt fabricates the latter.

Next integration: actual native phase workset/owned slot rebinding; local
movement/turn kernels; global Logic ordering, occupancy, pointer expiry and
cross-owner receivers. Rebuild/invalidate all derived consumers before any
post-split native frame. Preserve the F2.2a same-frame death controls and
compare each committed frame once the independent region runners exist.
