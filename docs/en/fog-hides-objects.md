# Fog Hides Objects

`[VERA] FogHidesObjects=yes` in `VERA.INI` makes the client hide enemy objects
it cannot currently see while the match has Fog of War on. It is off by
default, so a normal game keeps gamemd's `MapClass::IsLocationFogged @
0x005865E0` stub behavior.

With Fog of War on, an enemy unit outside the local player's current sight, an
enemy wall, projectile, trail or tactical effect over such a cell, and the
matching radar dot are hidden. Own and allied objects, gap-generator and
sensor rules follow the same visibility as the tactical view; frozen building
pictures and superweapon effect animations remain visible. The option changes
only presentation, picking and radar; the simulation and multiplayer rules
digest do not change.

`[VERA] FogHidesObjects=yes` keeps the original `FOG.SHP` shroud look.
`[VERA] TranslucentFog=yes` enables the same concealment and also lifts the
shroud's darkening so terrain shows through. Each option can be enabled on
its own; with Fog of War off, the ordinary shroud concealment is unchanged.