---
layout: default
title: "Projektil-Schwerkraft"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional: Projektil-Schwerkraft (Phobos)

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im
Zweifel gilt das englische Original.*

Jeder VERA20K-Build enthält diese Erweiterung. Sie wirkt, wenn das Spiel als
Phobos-Spiel läuft (`RuleSet::phobos()`): `[General] Phobos=yes` schaltet sie
ein, ebenso jeder Phobos-Schlüssel — auch `Gravity=` selbst.

```ini
[SOMEPROJECTILE]              ; ein Eintrag in [Projectiles]
Gravity=12                    ; double; ohne Angabe gilt [AudioVisual] Gravity= (Retail 6)
```

`Gravity=` ist ein Phobos-`Nullable<double>`. Ein Dezimalwert wird über Phobos'
binäre32-Konvertierung gelesen und als exakte binäre64-Zahl behalten;
`<default>`, `none` und `<none>` löschen ihn; fehlt der Schlüssel, ist er leer
oder ungültig, bleibt er ungesetzt. Ungesetzt gilt das ganzzahlige
`[AudioVisual] Gravity=` (Retail 6; der Standard des `RulesClass`-Konstruktors
ist 3). Bei einem Projektil mit `Floater=yes` halbiert `GetAdjustedGravity` den
jeweils geltenden Wert; der Flugschritt verwirft dieses Ergebnis danach und
halbiert stattdessen den Regelwert (siehe unten).

## Native Stellen

Retail liest das ganzzahlige `[AudioVisual] Gravity=` (`Rules+0x16B8`) überall
dort, wo ein ballistisches Projektil Schwerkraft braucht; `0x0048ACF0` liefert
für einen Floater die Hälfte. Die `ApplyGravity`-Hooks von Phobos lesen
stattdessen den angepassten Wert:

| Hook | Stelle | VERA20K |
| --- | --- | --- |
| `BulletClass_AI_ApplyGravity` | `0x004671B9`, der Flugschritt | `sim/projectile.rs` |
| `TechnoClass_Targeting_ApplyGravity` | `0x006F7481`, die Bogenreichweite in InRange | `sim/combat/in_range.rs` |
| `TechnoClass_FireAt_ApplyGravity` | `0x006FECB2`, der Abschuss | `sim/combat/world_fire.rs`, `sim/projectile/launch.rs` |
| `WeaponTypeClass_SetSpeed_ApplyGravity` | `0x00772A0A`, `Speed` zur Regellaufzeit | `rules/native_processing/pass_families.rs` |
| `WeaponTypeClass_GetSpeed_ApplyGravity` | `0x00773087`, die Geschwindigkeit beim Feuern | `sim/projectile/launch.rs` |
| `BuildingClass_Mission_Missile_ApplyGravity` | `0x0044D074`, `0x0044D264`, `0x0044D2AE`, Startgeschwindigkeit und Bogenwinkel der EMP-Kanone | `sim/world/techno_ai/building_missile.rs` |

Der Flugschritt-Hook ersetzt nur das Laden bei `0x004671B9`: Ein
Floater-Projektil verwirft diesen Wert weiterhin bei `0x004671C3` und ruft
`0x0048ACF0` auf. Im Flug fällt ein Floater daher mit der halben Regel-Schwerkraft,
unabhängig von seinem `Gravity=`. Die anderen Hooks ersetzen die gesamte
Floater-Auswahl und verwenden die Hälfte des Typwerts.

Shrapnel-Geschosse tragen den Wert ihres eigenen Projektils; die
Airburst-/Splits-Pfade geben ihn an die erzeugten Projektile weiter. Eine
EMP-Kanone (`EMPulseCannon=yes`) nutzt den Projektilwert von Waffe 0 sowohl für
die Startgeschwindigkeit als auch für den Bogenwinkel; fehlen Waffe 0 oder das
Projektil, bleibt es beim Regelwert.

Quelle: `src/Ext/BulletType/Body.cpp` und `src/Ext/Bullet/Hooks.cpp` (von
secsome), die WeaponType-Hooks in `src/Ext/WeaponType/Hooks.cpp` und der
Mission_Missile-Hook ebenfalls in `src/Ext/Bullet/Hooks.cpp`.

## Konfigurationsidentität

`Gravity=` gehört auch bei ausgeschaltetem Phobos zur Mehrspieler-Regelidentität:
Die geschriebenen binären 64-Bit-Werte werden gehasht, sodass zwei Clients mit
verschiedenen Werten mit dem abweichenden Regelteil abgelehnt werden.

## Restabweichungen

- `TechnoClass_FireAngle_6FDA00_ApplyGravity` (`0x006FDAA6`): Die Basis-Virtuale
  `TechnoClass` `+0x2C8` (`0x006FDA00`) berechnet einen Rohr-Elevationswinkel für
  `FireAngle` eines Gebäudes; VERA20K führt diesen Darstellungspfad nicht aus,
  daher ist die gewöhnliche Gebäude-Rohrelevation über diesen `FireAngle` nicht
  modelliert. Die Rohrneigung der EMP-Kanone wird separat behandelt. Sie speist
  nicht das Projektil: Bogenwinkel und Geschwindigkeit des Schusses stammen aus
  `FireAt` (`0x006FECB2`) und nutzen
  die Typschwerkraft bereits. Einheitenrohre sind ebenfalls reine Darstellung und
  nicht Teil der Simulationskette dieser Funktion.
- Ein `Gravity=`, das die binäre32-Konvertierung unendlich macht (etwa `1e39`),
  bleibt im Konfigurationshash. VERA20K klemmt es in jedem Simulationspfad auf
  `i32::MAX` (`2147483647`, binary64 `0x41df_ffff_ffc0_0000`, für einen Floater
  halbiert), statt es als ungesetzt zu behandeln. Phobos würde die Unendlichkeit
  durch seine x87-Arithmetik tragen; die endliche x87-Teilmenge kann sie nicht
  speichern, daher hält die Klemmung den Autorwert endlich und deterministisch,
  statt einen nicht-endlichen Projektilzustand zu erzeugen. Das ist eine
  bewusste Zahlenpolitik, kein fehlender Leser.
