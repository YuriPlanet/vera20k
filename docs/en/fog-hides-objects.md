# Fog hides objects

With Fog of War enabled, skirmish, LAN and online matches already hide unseen
enemies and use translucent fog. To keep that visibility rule with the original
shroud shading, put the following setting in VERA.INI.

~~~ini
[VERA]
FogHidesObjects=yes
~~~

The option is off by default. In other modes it enables object concealment
when Fog of War is on. It has no effect without Fog of War. An explicit
`TranslucentFog=yes` takes precedence if both settings are enabled.

The same visibility checks apply to objects, projectiles, effects, picking
and radar. Allied objects, sensors, remembered buildings and superweapon
effects keep their existing rules. These preferences are local and leave
simulation state and the multiplayer rules digest unchanged.
