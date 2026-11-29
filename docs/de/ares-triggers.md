---
layout: default
title: "Optionale Ares lösen Ereignisse und Aktionen aus"
lang: de
---

# Optionale Ares lösen Ereignisse und Aktionen aus <a id="optional-ares-trigger-events-and-actions"></a>

[English](../ares-triggers.md) · [简体中文](../zh-CN/ares-triggers.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Jeder Build führt diese aus, wenn das Spiel Ares spielt ([Ares](ares.md)). Andere Spiele behalten die Standard-Triggerkörper bei: Eine Ereignisart außerhalb von 0..61 wird immer erfüllt und die Standard-TechTypeExists/DoesNotExist (60/61) bleiben unverändert.

```ini
[Events]
WARP=1,77,2,3,ChronoSphere   ; a ChronoSphere fired within 5 cells of waypoint 3
LOST=1,85,0,1                ; this object was destroyed by House 1
FEW=1,82,2,2,HTNK            ; the Trigger's House owns at most 2 HTNK
[Actions]
POWER=1,146,11,0,0,0,0,0,200 ; House 0 (Value) gains 200 power (token 8)
```

Die Ports folgen den neben dem Rust genannten installierten Ares 3.0-Körpern: TEventExt HasOccured `0x1004F7A0` (Hook `0x71E949`), GetFlags `0x1004F6A0` (Hook `0x71F683`), TActionExt Execute `0x100396C0` (Hook `0x6DD8D7`) und GetFlags `0x10039930` (Hook `0x6E3EE0`). Es ist keine Ares-DLL geladen.

## Veranstaltungen <a id="events"></a>

Ares beantwortet seine eigenen Fragen vor dem Aktienwechsel. Keiner schreibt das Persistenz-Flag oder die Latches: Der Bestand StateA (`0x71F950`) ist über 59 falsch, daher erreicht Ares‘ Persistable-Antwort (Hook `0x71F9C0`) nie einen Latch.

| Freundlich | Erfüllt, als | Aufgezogen von |
| --- | --- | --- |
| 60, 61 | Es existiert mindestens ein Wert (60) oder keiner (61) des genannten Typs | jede Logikumfrage |
| 62..65 | das Objekt ist (62, 63) oder steht nicht mehr (64, 65) unter EMP; 63/65 nach Hauswert | der EMP-Besitzer |
| 66 | immer | der Scan des Scheinwerfers, nach 35 |
| 67..70 | Fahrer getötet (67, 68) oder Fahrzeug gestohlen (69, 70); 68/70 nach Hauswert | KillDriver, Fahrzeugdiebstahl |
| 71, 72 | das Objekt wurde entführt; 72 von einem Techno von House Value | die Entführung, über den Entführten |
| 73, 74 | das Objekt hat etwas entführt; 74 des Hauswerts (der Vorbesitzer) | die Entführung, über den Entführer |
| 75, 76 | Eine Superwaffe vom Typ Indexwert wurde aktiviert (75) oder deaktiviert (76) | die Haus-Tags des Eigentümers |
| 77 | Die genannte Superwaffe wurde innerhalb von 5 Zellen um den Wegpunkt Wert | abgefeuert die Haus-Tags des Eigentümers |
| 78 | Das Trigger's House hat den genannten Typ rückentwickelt | House-Tag-Umfragen |
| 79, 80 | etwas (79) oder der benannte Typ (80) wurde rückentwickelt | die Mühle, auf ihrem Etikett |
| 81, 82 | Das Haus des Auslösers besitzt mindestens Wert (81) oder höchstens Wert (82) des genannten Typs | House-Tag-Umfragen |
| 83, 84 | das Objekt wurde angegriffen oder zerstört; 84 nach Hauswert | jeder Schaden, den das Objekt bisher überlebt hat |
| 85 | Das Objekt wurde von House Value | zerstört RecordKill |
| 86 | Es existieren höchstens Werte des genannten Typs | jede Logikumfrage |
| 87, 88 | House Value hat keine KeepAlive-Objekte (87) oder KeepAlive-Gebäude (88) | House-Tag-Umfragen |

Der Hauswert ist der Haus-Array-Index; 87/88 lösen es wie folgt. Typnamen stimmen ohne Groß- und Kleinschreibung überein (TechnoTypeClass::Find `0x10007EA0`); Ein signifikanter Typ wird anhand der verfolgten Anzahl jedes Hauses gezählt, ein unbedeutender oder DontScore-Typ anhand seiner eigenen Objekte. KeepAlive Buildings ist HouseExt `+0x1C`, wird vom House-Tracking-Eigentümer mit der KeepAlive-Zählung geführt, gespeichert und gehasht.

Der Schaden erhöht sich auch ohne Angreifer um 6 und 44, dann um 84 und 83, solange das Objekt lebt (Hook `0x5F57B5`). RecordKill erhöht 85 mit dem Haus des Zerstörers: für eine Einheit vor 7 (Hook `0x744745`), für andere Klassen nach dem Klassentest (Hook `0x702DD6`) und aus dem vom Haus stammenden Kill nach 4 für jede Klasse (Hook `0x7032B0`). Der Start eines neuen Superwaffentyps erhöht 77 und dann 75, sobald der gemeinsame Start abgeschlossen ist (SWTypeExt::Activate `0x10032020`); Deaktivieren (`0x100325D0`) erhöht 76 nach dem eigenen Deaktivieren des Typs.

GetFlags erstellt 62..74, 79, 80, 83 und 84 Ereignisse für angehängte Objekte, 75..78, 81, 82, 85, 87 und 88 Haus-Tag-Ereignisse und 86 ein Logik-Tag-Ereignis.

## Hausparameter <a id="house-parameters"></a>

HasOccureds Suchvorgänge nach dem Ereigniswert (Hooks `0x71ED01`, `0x71ED33`, `0x71F06C`, `0x71F1C9`, `0x71F1ED`) nehmen einen `<Player @ X>`-Selektor als Haus dieses Startslots und 8997 als kein Haus; andere Werte bleiben Länder. Die gemeinsame Suche, mit der die meisten Ereignisse enden, gibt für einen Player@X-Slot ohne Haus „false“ zurück (Standardwert: „true“). Von Haus angegriffen (44) verwandelt einen Player@X-Wert zuerst in den Index dieses Hauses (Hook `0x71EE79`).

## Aktionen <a id="actions"></a>

- 146: Die Hauswertnamen (der Standardhausselektor) erhalten die Hilfsenergie Wert2 (Token 8, Parametertyp 11).
- 147: Jeder Foot, dessen Tag diesen Trigger hält, lebendig, außerhalb des Limbo platziert, mit einem Live-Driver, den CanKillDriver(1.0) zulässt, verliert seinen Driver an die Hauswertnamen, sonst an `Special`; wahr, wenn sich ein Fuß qualifiziert hat.
- 148: Die Stimme des Ansagers erhält einen Wert (mindestens -1), wenn sie unter der Stimmenanzahl liegt (drei Stock-Tags plus `[EVATypes]`); Der Kunde wendet es an.
- 149: Das auslösende Objekt tritt, während es lebt, der Gruppe Value bei.
- 92/93 (Feuersturm aktivieren/deaktivieren) Erhöhen oder senken Sie den auslösenden Feuersturm des Hauses ([ares-firestorm.md](ares-firestorm.md)).
- 98 (einen Ton an einem zufälligen Wegpunkt abspielen) wählt zwischen allen definierten Wegpunkten, ohne die 400-Grenze, und zeichnet nichts, wenn keiner definiert ist (`0x10039B60`, Haken `0x6E1780`).

147 und 149 sind Aktionen für angehängte Objekte.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `sim/trigger_runtime_ares.rs`: HasOccured, TechTypeExists, die Ares erhöhen Einträge und die Aktionen; `sim/trigger_runtime.rs` ruft sie zuerst auf und besitzt GetFlags und die House-Parametersuche.
- Erhöhen Sie die Seiten: `sim/combat/object_health.rs`, `sim/combat/record_kill.rs`, `sim/world/spotlight.rs`, `sim/abduction.rs`, `sim/reverse_engineering.rs`, `sim/superweapon/fire.rs` und `sim/superweapon/mod.rs`.
- `sim/house_tracking.rs` (KeepAlive Buildings), `sim/power_system.rs` (AuxPower), `sim/vehicle_theft/driver_kill.rs` (KillDriver), `sim/world/object_sound.rs` (Aktion 98), `audio/vox.rs` (die Stimme).

## Nicht im Lieferumfang enthalten <a id="not-included"></a>

- 76 aus einem Drain Running Out oder einem Hold führt seine Trigger ohne die Soundgrenze und Overlay-Tabelle des Frames aus, die diese House-Pässe nicht erhalten.
- Die Parameterarten von PrepareSaveToINI (Hook `0x71F39B`) und die Aktionsschreibmodi (Hook `0x6E3B60`): VERA schreibt niemals Trigger-INIs.
