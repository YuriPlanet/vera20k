---
layout: default
title: "Phobos AlternateFLH-Feuerursprünge"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos AlternateFLH-Feuerursprünge

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieses Merkmal ist in jedem Build enthalten. Ein Spiel verwendet es, wenn seine Regeln oder Art-Einträge einen Phobos-AlternateFLH-Schlüssel enthalten oder `[General] Phobos=yes` Phobos einschaltet; mit ausgeschaltetem Phobos bleibt der ursprüngliche Feuerursprung erhalten, mit einer Ausnahme unter „Reste“. Die Schlüssel wählen, ob ein alternativer Feueroffset dem Turm oder dem Rumpf folgt, ob ein Unit-Passagier aus den Ports seines oben offenen Transporters feuern darf, einen optionalen sechsten Port und einen Extraturm-Offset pro Burst für Unit-Typen.

```ini
[General]                         ; rulesmd.ini
AlternateFLH.OnTurret=yes         ; Boolean, Standard yes
AlternateFLH.ApplyVehicle=no      ; Boolean, Standard no

[SOMETECHNO]                      ; ein TechnoType, Art-Abschnitt
AlternateFLH.OnTurret=            ; nullable Boolean, unset nutzt [General]
AlternateFLH.ApplyVehicle=        ; nullable Boolean, unset nutzt [General]
AlternateFLH5=100,20,0            ; optionaler sechster Port

[UNIT]                            ; ein VehicleType, Art-Abschnitt
ExtraTurretCount=2                ; Integer, Standard 0
ExtraTurretOffset0=0,40,0         ; CoordStruct, Standard 0,0,0
ExtraTurretOffset1=0,80,0
BurstPerTurret=2                  ; Integer, Standard 0
```

Beide Art-Schlüssel sind nullable. Ein ungesetzter oder leerer Wert übernimmt den `[General]`-Standard; `yes` und `no` setzen ihn für diesen Typ. Das Lesen irgendeines Schlüssels oben in einer der beiden Ebenen ist eine Phobos-Eingabe und schaltet Phobos für dieses Spiel ein. `[General] Phobos=no` hält dieses Merkmal aus, und die Starteinstellung ist die äußere Antwort. Ein Speicherstand, eine Wiedergabe und jeder Spieler in einem Online-Spiel tragen dieselben gelesenen Werte mit den Regeln.

## `AlternateFLH.OnTurret`

Der Schlüssel gilt für den alternativen Waffenzweig, den ein negativer Feuerindex auswählt. Bei `yes` verwendet der alternative Offset die Turmausrichtung und `TurretOffset=`; bei `no` bleibt er relativ zum Rumpf. Die Rumpf-Transformation überspringt `TurretOffset=` und die relative Turmdrehung und verwendet stattdessen die Körperausrichtung.

Der Typ besteht den Turmraum-Test, wenn er ein Gebäude ist oder `Turret=yes` hat. Ein Gebäude bleibt daher beim Standard `yes` im Turmraum und wechselt bei `no` in den Rumpfraum. Ein Gebäude hat keinen Locomotor; sein Rumpfraum-Punkt ist deshalb der rohe FLH auf Welt-X und keine zusätzliche Drehung nach der im Art angegebenen Körperausrichtung.

Unter Phobos ist `TurretOffset=` eine partielle dreiachsige Koordinate: `40` bedeutet `40,0,0`, während `100,20,30` X, Y und Z bewegt. Das ursprüngliche gamemd behält nur X. Feuerkoordinaten, Ziellinien und die Voxel-, SHP- und Gebäudeturm-Renderer verwenden alle drei Achsen, jeweils über ihre bestehende native Einheitenumrechnung.

Mit eingeschaltetem Phobos verwendet auch eine reguläre Waffe (nicht negativer Index) den Rumpfraum, wenn ihr Typ weder ein Gebäude noch `Turret=yes` ist. Das folgt aus Phobos' `TechnoClass_GetFLH`-Hook, der `allowOnTurret=true` übergibt, während `GetFLHAbsoluteCoords` weiterhin `Turret || !isFoot` prüft; kein dritter Schlüssel steuert dies. Mit ausgeschaltetem Phobos behält VERA die ursprüngliche Transformation.

## `AlternateFLH5`, der sechste Port

Der ursprüngliche Leser füllt `AlternateFLH0` bis `AlternateFLH4` für jeden Typ; jeder fehlende Eintrag verwendet die FLH der ersten Waffe, nicht null. `AlternateFLH5=` ist ein separater optionaler Eintrag: fehlt er, gibt es keinen sechsten Port; ein vorhandenes `0,0,0` ist ein echter sechster Port im Ursprung. Das Lesen des Schlüssels allein schaltet Phobos ein. Phobos liest danach `AlternateFLH6`, `AlternateFLH7` und weitere, bis ein Schlüssel fehlt; VERA hört bei `AlternateFLH5` auf (siehe Reste).

Ein oben offener Träger ordnet der Frachtposition `k` (einsbasiert vom Kopf aus) den Port `k-1` zu. Ein sechster Passagier fragt daher `AlternateFLH5`. In VERA bleibt eine Position nach dem sechsten bei der ursprünglichen Null-FLH; unter Phobos nimmt sie `AlternateFLH6` und weitere, wenn diese Schlüssel gelesen wurden. Der sechste Port folgt derselben Turm-/Rumpf-Prüfung wie die Ports null bis vier.

## `ExtraTurretCount`, `ExtraTurretOffsetN` und `BurstPerTurret`

Dies sind Art-Schlüssel eines `UnitType`, nicht eines Gebäudes oder einer Infanterie. `ExtraTurretCount` ist standardmäßig null; nur wenn er größer als null ist, liest Phobos die nummerierten `ExtraTurretOffset0..N-1` und `BurstPerTurret`. Jeder Offset ist ein vollständiges dreiachsiges `CoordStruct` und standardmäßig `0,0,0`.

Für eine Einheit mit `ExtraTurretCount > 0` und `BurstPerTurret > 0` wählt ein Schuss mit Burst-Index `b`:

```text
turIdx = (b / BurstPerTurret) % (ExtraTurretCount + 1) - 1
```

`turIdx < 0` ist der ursprüngliche Turm und verwendet `TurretOffset=`; `turIdx >= 0` verwendet stattdessen `ExtraTurretOffset[turIdx]`. Der Zyklus besucht daher den ursprünglichen Turm und jeden Extraturm je einmal, bevor er sich wiederholt. Der vollständige Burst-Index erreicht diese Berechnung; ein Aufrufer darf ihn nicht auf Gerade/Ungerade reduzieren, obwohl die ursprüngliche laterale Spiegelung weiterhin nur die Parität nutzt.

`ExtraTurretCount` ist nicht begrenzt. VERA speichert nur die nummerierten Offsets ungleich null, die Art tatsächlich liefert, nach Index sortiert; ein fehlender Slot liest sich als `0,0,0`, sodass eine große Anzahl keine große Tabelle reserviert. Die Anzahl selbst geht in den Simulations-Konfigurationshash ein, und die ausgewählten Offsets und `BurstPerTurret` folgen weiter der obigen Formel.

## `AlternateFLH.ApplyVehicle`

Der Schlüssel wird ausschließlich aus dem Art-Abschnitt des **Transporters** gelesen, nie aus dem des Passagiers. Für einen Unit-Passagier in einem oben offenen Transporter lässt `yes` ihn aus dem `AlternateFLH[k-1]` des Trägers feuern, wobei `k` seine einsbasierte Frachtposition vom Kopf aus ist. `no` (der Standard) fällt auf die eigene Waffen-FLH des Passagiers zurück.

Ein Infantry-Passagier behält den Trägerport unabhängig von `AlternateFLH.ApplyVehicle`; das `AlternateFLH.OnTurret` des Trägers entscheidet weiterhin, ob dieser Port im Turm- oder Rumpfraum transformiert wird. Ein Aircraft-Passagier behält seine eigene FLH, weil Phobos diese Überschreibung nur auf `UnitClass` installiert. Das eigene `AlternateFLH.ApplyVehicle` eines Passagiers wird ignoriert.

Ein Unit-Träger kann selbst Passagier eines oben offenen Transporters sein. Phobos ruft `pTransporter->GetFLH(-idx, ...)` auf, sodass die Suche über die eigene `UnitClass`-Überschreibung dieses Trägers weiterläuft. VERA folgt derselben Kette: zuerst der direkte Träger; wenn dieser ein Unit in einem anderen oben offenen Transporter ist und der äußere Träger `AlternateFLH.ApplyVehicle=yes` hat, geht sie zum äußeren Träger. Die Suche betritt nie einen äußeren Träger mit `no`, auch wenn ein Träger weiter außen `yes` hat. Port, Position, Transformation und Ausrichtung stammen vom zuletzt betretenen Träger; die Zielausrichtung des Passagiers bleibt die des Passagiers. Ein Infantry-Passagier rekursiert genauso, weil seine ursprüngliche GetFLH ebenfalls den Transporter fragt.

## Burst-Parität

Mit eingeschaltetem Phobos überspringen der alternative Zweig und ein oben offener Trägerport die ursprüngliche laterale Burst-Paritäts-Spiegelung; ihr lateraler Offset wechselt bei alternierenden Schüssen nicht das Vorzeichen. Reguläre Waffen behalten die ursprüngliche Spiegelung. Der vollständige Burst-Index bleibt für `BurstPerTurret` erhalten; nur die Spiegelung reduziert ihn auf die Parität.

## Native/Phobos-Stellen

- `Ext/Techno/Hooks.Firing.cpp` installiert die `UnitClass`-GetFLH-Überschreibung (vtable `0x7F5D20`) und liest `AlternateFLH.ApplyVehicle` des Trägers; die Erweiterung des Passagiers wird nicht befragt.
- Derselbe Hook liest den negativ indizierten `AlternateFLHs`-Eintrag, wendet `AlternateFLH.OnTurret` an, wählt `ExtraTurretOffsetN` über `turIdx` und überspringt die Burst-Parität. `TechnoClass_GetFLH` ist bei `0x6F3AEB` gehakt.
- `Ext/UnitType/Body.cpp` liest die nummerierten Offsets und `BurstPerTurret` nur bei `ExtraTurretCount > 0`; `ApplyTurretOffsetUnit` wählt zwischen `TurretOffset` und `ExtraTurretOffsets[turIdx]`.
- `Ext/TechnoType/Body.cpp` liest immer `AlternateFLH0` bis `AlternateFLH4`, jeweils standardmäßig mit der FLH der ersten Waffe, und liest dann `AlternateFLH5`, `AlternateFLH6` und weitere, bis ein Schlüssel fehlt. Der GetFLH-Hook verwendet jeden gelesenen Eintrag.
- `Ext/Techno/Body.Internal.cpp` ist `GetFLHAbsoluteCoords`: Die Turmmatrix wird nur bei `allowOnTurret && (pType->Turret || !isFoot)` angewendet, und der gewählte Multiturm-Offset wird vor dieser Transformation angewendet.
- `InfantryClass::GetFLH @ 0x00523250` und `CargoClass::IndexOf @ 0x00473500` liefern den ursprünglichen oben offenen Port und die Frachtposition.

## Zuständigkeit in VERA20K

- `rules/weapon_offsets.rs` — die erhaltenen nullable Art-Felder, der optionale sechste Port, die spärliche Extraturm-Tabelle und ihre Getter.
- `rules/object_type/queries.rs` — die TechnoType-Abfragen, einschließlich `alternate_fire_flh_five()`, `extra_turret_count()`, `extra_turret_offset()` und `burst_per_turret()`.
- `rules/native_processing/pass_techno.rs` — liest die Multiturm-Schlüssel nur für die Vehicle-Familie.
- `rules/ruleset/general.rs` — die `[General]`-Standards und das Lesen.
- `rules/ruleset/config_hash.rs` — die globalen und typspezifischen Werte im Phobos-Regeldigest.
- `util/flh_transform.rs` — die dreiachsige Turmoffset-Transformation, gemeinsam für ursprüngliche X-Offsets und Phobos-`CoordStruct`-Offsets.
- `sim/combat/fire_coord.rs` — Auswahl des alternativen Zweigs, Rumpfraum-Ausrichtung, sechster Port, Burst-/Turmauswahl, rekursiver oben offener Trägerport und die fokussierten Regressionstests.

## Reste

- VERA liest die alternativen Ports nur bis `AlternateFLH5`. Phobos liest außerdem `AlternateFLH6` und weitere, bis ein Schlüssel fehlt; unter Phobos feuert ein siebter oder späterer Passagier eines oben offenen Trägers, der den Trägerport nutzt (ein Infantry-Passagier oder ein Unit-Passagier, wenn der Träger `AlternateFLH.ApplyVehicle=yes` hat), daher aus diesen Ports, in VERA behält er die ursprüngliche Null-FLH.
- Mit ausgeschaltetem Phobos beantwortet VERA Port 5 weiterhin aus einem gesetzten `AlternateFLH5`, zum Beispiel für einen sechsten Infantry-Passagier eines oben offenen Trägers. Das ursprüngliche gamemd hat keinen sechsten Port und verwendet dort die Null-FLH. Das geschieht nur mit `[General] Phobos=no` oder ausgeschalteter Starteinstellung, da der Schlüssel Phobos sonst einschaltet.
