# F1d trace emitter round 2 (implementation candidate)

Baseline: d840dba0e652b46df95a7b456ab00bbb1f9fbad6.

The native ticket is diagnostic metadata of the actual admitted local native
queue entry, not a second command queue. It is armed only for an accepted
MCV Deploy receiver with no existing pending conversion. The actual Unload
queue write and promotion carry provenance; replacement and override clear it.
Direct conversion from that Unload mission reports the real replacement ID.
The native pending-raise site also tags the actual pending continuation:
phase 0 with a nonzero ticket means a witnessed native raise; the all-zero
word still means no trace. Per_Cell_Process's McvDeploy follow-up consumes
that tag only when the actual pending flag is live and the same Unload
mission still owns it. Ordinary/competing raises and mission replacement
cannot inherit it; retasked native pending intent remains executable but
is deliberately not certified. The native event's via_per_cell flag records
which real conversion entry was used. No native flag clear, retry, facing,
placement, RNG, or frame authority rule changes.

Only a successfully committed frame with an applied receiver and live owned
replacement publishes a bounded result. No result is inferred from actor
differences.

The gateway joins the committed result with the admitted ticket and original
trace, publishes stage 6 once, and carries the correlated result in the view.
The GUI only considers a valid applied replica containing that exact owned
structure, with the original actor absent and local tick zero. Stage 7 is
reported for the accepted revision actually used by the stage 8 witness.
The rendering witness follows a real SHP building Body draw and successful
frame handoff; it is not a claim of physical screen visibility. Keep actual
GUI screenshots and native input evidence for final acceptance.

Diagnostic metadata is not saved or included in semantic equality.
The packed mission tag is u16, with 14 ticket bits and two phase bits;
MissionCom must remain 36 bytes / alignment 4 and HotRow must remain <=224
bytes. Tickets n1..n16383 are allocated monotonically for one CLI session.
Exhaustion refuses traced admission before queue mutation; ordinary orders
are unaffected. Do not reuse evicted tickets. Verify state hashes against
an identical untraced native match. The ignored retail
test is an explicit coverage test, not proof that assets were available.
The standalone native protocol probe sends one real Deploy; use it only on a
fresh isolated host, with no GUI or prior orders. Set
VERA20K_SPATIAL_TRACE_SESSION to the same value in host and probe processes,
and use the existing loopback address and private bearer token. Protocol
evidence cannot become GUI acceptance evidence.

The source archive omitted the two mission implementation files and the
gateway/tool directory. The mission supplement is based on fd956c6712; tool
sources are reconstructed from the previous slice and the applied round-1
patch. Verify the exact patch contexts locally. Rust build, retail execution,
and actual GUI presentation are not verified by the patch author.
