---
layout: default
title: "Optionale Schwerkraft des Phobos-Projektils"
lang: de
---

# Optionale Schwerkraft des Phobos-Projektils <a id="optional-phobos-projectile-gravity"></a>

[English](../phobos-projectile-gravity.md) · [简体中文](../zh-CN/phobos-projectile-gravity.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Bauen Sie mit `--features phobos`, um einem Projektil seine eigene ballistische Schwerkraft anstelle der globalen zu verleihen.

```ini
[SOMEPROJECTILE]              ; a [Projectiles] entry
Gravity=                      ; double, defaults to [General] Gravity= (retail 6)
```

Der Schlüssel ist ein Phobos `Nullable<double>`: Ein leerer, `<default>` oder ungültiger Wert lässt ihn nicht gesetzt und das Projektil verwendet `[General] Gravity=`. Phobos' `BulletTypeExt::GetAdjustedGravity` halbiert den Wert, der für ein `Floater=yes` Projektil gilt.

## Native Websites <a id="native-sites"></a>

Retail lädt die Ganzzahl `[General] Gravity=` (`Rules+0x16B8`) überall dort, wo ein ballistisches Projektil sie benötigt, und `0x0048ACF0` gibt die Hälfte davon für einen Floater zurück. Die `ApplyGravity`-Hooks von Phobos laden stattdessen den angepassten Wert:

| Haken | Website | VERA20K |
| --- | --- | --- |
| `BulletClass_AI_ApplyGravity` | `0x004671B9`, der Flugschritt | `sim/projectile.rs` |
| `TechnoClass_Targeting_ApplyGravity` | `0x006F7481`, InRanges Lichtbogenreichweite | `sim/combat/in_range.rs` |
| `TechnoClass_FireAt_ApplyGravity` | `0x006FECB2`, der Start | `sim/combat/world_fire.rs` |
| `WeaponTypeClass_SetSpeed_ApplyGravity` | `0x00772A0A`, the rules-time `Speed` | `rules/native_processing.rs` |
| `WeaponTypeClass_GetSpeed_ApplyGravity` | `0x00773087`, die Feuerzeitgeschwindigkeit | `sim/projectile/launch.rs` |

Schrapnellkinder tragen den Wert ihres eigenen Projektils. Der Flight-Step-Hook ersetzt nur die Last bei `0x004671B9`: Eine Floater-Shell verwirft immer noch diesen Wert bei `0x004671C3` und ruft `0x0048ACF0` auf, sodass ein Floater im Flug mit der halben Schwerkraft der Regeln fällt, was auch immer sein `Gravity=` sagt. Die anderen Hooks ersetzen die gesamte Floater-Auswahl und verwenden die Hälfte des Typwerts.

Quelle: `src/Ext/BulletType/Body.cpp` und `src/Ext/Bullet/Hooks.cpp` (von secsome), mit den WeaponType-Hooks in `src/Ext/WeaponType/Hooks.cpp`.

## Reste <a id="residuals"></a>

- `TechnoClass_FireAngle_6FDA00_ApplyGravity` (`0x006FDAA6`): VERA20K portiert `TechnoClass` nicht virtuell `+0x2C8` (`0x006FDA00`), sodass diese Site keine eigene Schwerkraft behält.
- `BuildingClass_Mission_Missile_ApplyGravity` (`0x0044D074`, `0x0044D264`, `0x0044D2AE`): Diese sitzen im Nicht-Silo-Arm von Mission_Missile, den VERA20K nicht portiert (`sim/world/techno_ai/building_missile.rs`).
- Ein `Gravity=`, das durch die Float-Analyse unendlich gemacht wird (z. B. `1e39`), gilt als nicht gesetzt. Phobos würde die Unendlichkeit durch seine x87-Arithmetik übertragen.
