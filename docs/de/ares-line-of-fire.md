---
layout: default
title: "Optionale Ares-Schusslinie, solide Gebäude und Projektilstreuung"
lang: de
---

# Optionale Ares-Schusslinie, solide Gebäude und Projektilstreuung <a id="optional-ares-line-of-fire-solid-buildings-and-projectile-scatter"></a>

[English](../ares-line-of-fire.md) · [简体中文](../zh-CN/ares-line-of-fire.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Wenn ein Spiel Ares ([Ares](ares.md)) spielt, ersetzt jeder Build den gesamten Schussliniengang (`0x4CC100`, `0x4CC310`, `0x4CC360`) durch Ares‘ `AresTrajectoryHelper` und lässt ein Projektil an Gebäuden stoppen. Andere Spiele behalten den ursprünglichen Gang mit seinem Geometrieschwanz bei (`combat::line_of_fire`) und ignorieren jede Taste unten.

```ini
[GAPILL]                        ; rulesmd.ini BuildingType
SolidHeight=2                   ; levels of 256 leptons over the cell floor
                                ;   that stop shots; 0 (default) never,
                                ;   negative: the type's art Height=
SolidLevel=1                    ; the projectile SolidLevel= that pierces it

[GAPILLART]                     ; artmd.ini, the type's Image=
SolidHeight=2                   ; the Ares <= 0.9 place; rules wins

[Cannon]                        ; projectile
SubjectToBuildings=yes          ; buildings on the line block the shot
SolidLevel=1                    ; pierces enemy buildings up to this level
BallisticScatter.Min=0.5        ; cells; FireAt's scatter magnitude bounds
BallisticScatter.Max=1.5        ;   (Inaccurate=yes Arcing=yes)

[CombatDamage]
AlliedSolidTransparency=yes     ; buildings let their owner's allies through
```

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ares_bullet_type.rs`: BulletTypeExt `SubjectToBuildings`, `SolidLevel`, `SubjectToTrenches`, `BallisticScatter.Min/.Max` (`100193C0`, Konstruktor `100192C0`), mit dem Projektil lesen. `rules/ares_building_type.rs`: `SolidHeight` (Kunst, dann Regeln) und `SolidLevel` (`1000DD40`) und RulesExt `AlliedSolidTransparency` (`1002AB60`).
- `sim/combat/line_of_fire.rs`, der einzige Besitzer des Spaziergangs, hat den Ares-Zweig jedes einheimischen Körpers: `GetObstacle 1006E540` (Klippen- und Wandtests auf nicht signierten Ebenen, ein fehlender Feuerschütze ist kein Wandverbündeter, der Gebäudetest, kein Geometrieschwanz), `FindFirstObstacle 1006E2B0` (derselbe ganzzahlige Schritt, Zielzelle wird vor der Quelle gesucht) und `FindFirstImpenetrableObstacle 1006E1F0` (eine zerbrechliche Wand wie zuvor; andernfalls ist der Zellbau eines Hauses, mit dem der Feuerschütze nicht verbündet ist wird durchbohrt, wenn sein `SolidLevel` höchstens dem des Projektils entspricht). Der Gebäudetest (`CellClass::GetBuilding 0x47C520`) überspringt den Schützen und sein Ziel, einen Verbündeten unter `AlliedSolidTransparency` und ein offenes Tor (`0x4525F0`) und vergleicht das Z der Probe mit `SolidHeight * 256` über `MapClass::GetCellFloorHeight 0x578080`.
- `sim/combat/in_range.rs`: InRanges Haken `0x6F7511`/`0x6F7631` (`1004D120`) passieren den Schützen und sein Ziel. Jeder InRange-Anrufer übergibt die Live-Gebäude in `LineOfFireInputs::buildings`.
- `sim/world/projectile_collision.rs`: `BulletClass_ShouldDetonate_Obstacle 1001AB10` (Hook `0x468BE2`): Das Gate der gemeinsamen Sonde fügt `SubjectToBuildings` hinzu (in der Kollisionsrichtlinie des Geschosses enthalten, gespeichert und gehasht) und übergibt den Besitzer und das Ziel des Geschosses.
- `sim/combat/projectile_delivery.rs`: `BulletClass_SetMovement_Obstacle 1001A940` (Haken `0x4688BD`): Ein `Inviso=`-Geschoss steht auf dem ersten Hindernis zwischen seinem Abschuss und seiner Platzierung in der Mitte dieser Zelle, sowohl für FireAt- als auch Schrapnell-Geschosse. Ohne Ares wird das Ergebnis des ursprünglichen Spaziergangs überschrieben. Sein Feuersturmarm, der zuerst läuft, befindet sich in [ares-firestorm.md](ares-firestorm.md).
- `sim/combat/shrapnel.rs`: `BulletClass_Shrapnel_WeaponType1/2` (`1001ABF0`, Haken `0x46A5B2`/`0x46AA27`) geben jedem Splitterfragment seine Waffe, deren Detonation lautet (`RadLevel=`, Ivan-Bomben) und die die Feuerplatzierung eines `FlakScatter=` Inviso-Fragments durch (`Simulation::ares_shrapnel_flak_placement`) teilt.
- `sim/combat/world_fire.rs`: `TechnoClass_Fire_BallisticScatter1/2` (`10019930`, `10019980`, Hooks `0x6FE709`/`0x6FE7FE`) übernehmen die Grenzen des Scatter Draws von `BallisticScatter.Min/.Max`.

Die wiederhergestellte Quelle führt den Weg mit `(target - source) * (1.0 / steps)`; Die 3.0-DLL dividiert ganze Zahlen (`IDIV` durch `1006E411..1006E42B`), denen VERA folgt. Die drei `0x4CC1xx`/`0x4CC3xx` Hooks selbst haben in einem Spiel, in dem Ares gespielt wird, keinen Caller: Ihre einzigen Caller sitzen innerhalb des Codes, den die Hooks oben überspringen.

`AnimLength` und Ares' eigene Blendenumwandlung eines rotierenden Geschosses, `0x3FFF - ftol(angle * 65535/2pi)`, das eine benachbarte Blende an Schaufelkanten auswählen kann (`projectile_shp_frame`, `1001A840`, Haken `468000`): mit `AnimLength` über einer verfügt jede Blende über so viele Frames, alle `AnimRate` Frames abgestuft; `AnimRate=0` würde in der DLL durch Null dividieren, VERA behält den ersten Frame der Blende.

## Nicht abgedeckt <a id="not-covered"></a>

- Die anderen BulletTypeExt-Schlüssel: `Parachuted` (`46867F`) und `AttachedSystem` (`5F4FE7`). Beides ist nicht durch Einzelhandelsregeln festgelegt; Das einzige im Einzelhandel erhältliche `Airburst=` Projektil (`V3AirburstP`) wird von keiner Waffe abgefeuert. Die Split-Keys und das Airburst-Heck sind in [ares-combat-sim-hooks.md](ares-combat-sim-hooks.md), die Animationspalette (`468379`) in [ares-anim-particles.md](ares-anim-particles.md).
- Die Oracle-Vektoren der ursprünglichen gemeinsamen Sonde (`shared_collision_vectors.json`, die Ankerbit-Klippen enthalten) decken nur den ursprünglichen Spaziergang ab; Die Ares-Körper werden durch eigene Tests abgedeckt.
