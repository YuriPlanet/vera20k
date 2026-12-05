---
layout: default
title: "Optionale Phobos AlternateFLH-Raumwahl"
lang: de
---

# Optionale Phobos AlternateFLH-Raumwahl

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieses Merkmal ist in jedem Build enthalten. Ein Spiel verwendet es, wenn seine Regeln oder Art-Einträge `AlternateFLH.OnTurret=` oder `AlternateFLH.ApplyVehicle=` enthalten oder `[General] Phobos=yes` Phobos einschaltet; mit ausgeschaltetem Phobos bleibt der ursprüngliche Feuerursprung erhalten. Die beiden Schlüssel wählen, ob ein alternativer Feueroffset dem Turm oder dem Rumpf folgt und ob ein Unit-Passagier aus den Ports seines oben offenen Transporters feuern darf.

```ini
[General]                         ; rulesmd.ini
AlternateFLH.OnTurret=yes         ; Boolean, Standard yes
AlternateFLH.ApplyVehicle=no      ; Boolean, Standard no

[SOMETECHNO]                      ; ein TechnoType, Art-Abschnitt
AlternateFLH.OnTurret=            ; nullable Boolean, unset nutzt [General]
AlternateFLH.ApplyVehicle=        ; nullable Boolean, unset nutzt [General]
```

Beide Art-Schlüssel sind nullable. Ein ungesetzter oder leerer Wert übernimmt den `[General]`-Standard; `yes` und `no` setzen ihn für diesen Typ. Das Lesen eines der beiden Schlüssel in einer der beiden Ebenen ist eine Phobos-Eingabe und schaltet Phobos für dieses Spiel ein. `[General] Phobos=no` hält dieses Merkmal aus, und die Starteinstellung ist die äußere Antwort. Ein Speicherstand, eine Wiedergabe und jeder Spieler in einem Online-Spiel tragen dieselben gelesenen Werte mit den Regeln.

## `AlternateFLH.OnTurret`

Der Schlüssel gilt für den alternativen Waffenzweig, den ein negativer Feuerindex auswählt. Bei `yes` verwendet der alternative Offset die Turmausrichtung und `TurretOffset=`; bei `no` bleibt er relativ zum Rumpf. Die Rumpf-Transformation überspringt `TurretOffset=` und die relative Turmdrehung und verwendet stattdessen die Körperausrichtung.

Der Typ besteht den Turmraum-Test, wenn er ein Gebäude ist oder `Turret=yes` hat. Ein Gebäude bleibt daher beim Standard `yes` im Turmraum und wechselt bei `no` in den Rumpfraum. Ein Gebäude hat keinen Locomotor; sein Rumpfraum-Punkt ist deshalb der rohe FLH auf Welt-X und keine zusätzliche Drehung nach der im Art angegebenen Körperausrichtung.

Mit eingeschaltetem Phobos verwendet auch eine reguläre Waffe (nicht negativer Index) den Rumpfraum, wenn ihr Typ weder ein Gebäude noch `Turret=yes` ist. Das folgt aus Phobos' `TechnoClass_GetFLH`-Hook, der im regulären Zweig immer `allowOnTurret=true` übergibt, während `GetFLHAbsoluteCoords` weiterhin `Turret || !isFoot` prüft; kein dritter Schlüssel steuert dies. Mit ausgeschaltetem Phobos behält VERA die ursprüngliche Transformation.

## `AlternateFLH.ApplyVehicle`

Der Schlüssel wird ausschließlich aus dem Art-Abschnitt des **Transporters** gelesen, nie aus dem des Passagiers. Für einen Unit-Passagier in einem oben offenen Transporter lässt `yes` ihn aus dem `AlternateFLH[k-1]` des Trägers feuern, wobei `k` seine einsbasierte Frachtposition vom Kopf aus ist. `no` (der Standard) fällt auf die eigene Waffen-FLH des Passagiers zurück.

Ein Infantry-Passagier behält den Trägerport unabhängig von `AlternateFLH.ApplyVehicle`; das `AlternateFLH.OnTurret` des Trägers entscheidet weiterhin, ob dieser Port im Turm- oder Rumpfraum transformiert wird. Ein Aircraft-Passagier behält seine eigene FLH, weil Phobos diese Überschreibung nur auf `UnitClass` installiert. Das eigene `AlternateFLH.ApplyVehicle` eines Passagiers wird ignoriert.

Das `AlternateFLH.OnTurret` des Trägers entscheidet außerdem, ob sein Port im Turmraum oder im Rumpfraum transformiert wird. Für einen oben offenen Port muss der Trägertyp ein Gebäude sein oder `Turret=yes` haben, damit Turmraum verwendet wird.

## Burst-Parität

Mit eingeschaltetem Phobos überspringen der alternative Zweig und ein oben offener Trägerport die ursprüngliche laterale Burst-Paritäts-Spiegelung; ihr lateraler Offset wechselt bei alternierenden Schüssen nicht das Vorzeichen. Reguläre Waffen behalten die ursprüngliche Spiegelung.

## Umfang

Diese Kette liest die fünf ursprünglichen alternativen Ports `AlternateFLH0` bis `AlternateFLH4`. Phobos' optionaler sechster Eintrag `AlternateFLH5` ist eine separate Lesung und nicht Teil dieser Kette. Eine Frachtposition jenseits der fünften verwendet eine Null-FLH.

## Native Websites

- `Ext/Techno/Hooks.Firing.cpp:1004-1028` installiert die `UnitClass`-GetFLH-Überschreibung (Vtable `0x7F5D20`). Zeile 1012 liest `AlternateFLH.ApplyVehicle` des Trägers; die Erweiterung des Passagiers wird nicht befragt.
- `Ext/Techno/Hooks.Firing.cpp:1062-1071` liest den negativ indizierten `AlternateFLHs`-Eintrag, wendet `AlternateFLH.OnTurret` an und überspringt die Burst-Parität. `TechnoClass_GetFLH` ist bei `0x6F3AEB` gehakt.
- `Ext/Techno/Body.Internal.cpp:48-66` ist `GetFLHAbsoluteCoords`: Die Turmmatrix wird nur bei `allowOnTurret && (pType->Turret || !isFoot)` angewendet.
- `Ext/TechnoType/Body.cpp:1365-1366` liest die beiden Art-Schlüssel als `Nullable<bool>`.
- `InfantryClass::GetFLH @ 0x00523250` und `CargoClass::IndexOf @ 0x00473500` liefern den ursprünglichen oben offenen Port und die Frachtposition.

## Wo VERA20K es besitzt

- `rules/weapon_offsets.rs` — die gespeicherten nullable Art-Felder, ihr `phobos_read`-Durchlauf und ihre Getter.
- `rules/object_type/queries.rs` — die beiden TechnoType-Abfragen.
- `rules/ruleset/general.rs` — die `[General]`-Standards und -Lesungen.
- `rules/ruleset/config_hash.rs` — die globalen und typbezogenen Werte im Phobos-Regelwerk-Digest.
- `sim/combat/fire_coord.rs` — die Wahl des alternativen Zweigs, die Rumpfraum-Ausrichtungen, der oben offene Trägerport, das Überspringen der Burst-Parität und die drei Regressionstests.
