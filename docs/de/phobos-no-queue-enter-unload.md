---
layout: default
title: "Ein- und Aussteigen ohne Warteschlange"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Ein- und Aussteigen ohne Warteschlange

Phobos erlaubt Infanterie und Fahrzeugen, ohne die originale Warteschlange in
einen Transporter einzusteigen oder ein absorbierendes Gebäude zu betreten
bzw. zu verlassen. Das gilt nur für das `Passenger`-System, nicht für
`Occupier`-Besatzungen; Ares-Tunnel behalten ihr Originalverhalten.

```ini
[General]
NoQueueUpToEnter=true          ; Boolean, Standard false
NoQueueUpToUnload=true         ; Boolean, Standard false
NoQueueUpToEnter.Buildings=    ; Boolean, Standard aus NoQueueUpToEnter
NoQueueUpToUnload.Buildings=   ; Boolean, Standard aus NoQueueUpToUnload
NoQueueUpToEnter.BoardDistance=384 ; Integer, Standard 384

[VehicleTypes]
NoQueueUpToEnter=              ; Boolean, Standard aus [General].NoQueueUpToEnter
NoQueueUpToUnload=             ; Boolean, Standard aus [General].NoQueueUpToUnload

[BuildingTypes]
NoQueueUpToEnter=              ; Boolean, Standard aus [General].NoQueueUpToEnter.Buildings
NoQueueUpToUnload=             ; Boolean, Standard aus [General].NoQueueUpToUnload.Buildings
NoQueueUpToEnter.BoardDistance= ; Integer, Standard aus [General].NoQueueUpToEnter.BoardDistance
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[General] NoQueueUpToEnter` | `false` | Aktiviert das Einsteigen ohne Warteschlange global |
| `[General] NoQueueUpToUnload` | `false` | Aktiviert das Aussteigen ohne Warteschlange global |
| `[General] NoQueueUpToEnter.Buildings` | erbt `NoQueueUpToEnter` | Globaler Gebäudeschalter |
| `[General] NoQueueUpToUnload.Buildings` | erbt `NoQueueUpToUnload` | Globaler Gebäudeschalter |
| `[General] NoQueueUpToEnter.BoardDistance` | `384` | Maximale XY-Entfernung (Leptons) für sofortiges Einsteigen |
| `[VehicleTypes] NoQueueUpToEnter` / `NoQueueUpToUnload` | erbt `[General]` | Übersteuerung je Fahrzeug |
| `[BuildingTypes] NoQueueUpToEnter` / `NoQueueUpToUnload` | erbt `[General].*.Buildings` | Übersteuerung je Gebäude |
| `[BuildingTypes] NoQueueUpToEnter.BoardDistance` | erbt `[General]` | Übersteuerung der Einsteigentfernung |

Ist die Funktion aktiv, steigt ein Passagier mit `Enter`-Mission und
Transporter oder Gebäude als Ziel im selben Tick ein, wenn die native
`IsCloseEnoughToEnter`-Prüfung (XY-Abstand und Z `< 208`) innerhalb von
`BoardDistance` liegt und `CanEnterNow` zustimmt. Andernfalls wird der
Passagier zu einer nahen Zelle mit `Move` geschickt, beim Aussteigen ohne
Warteschlange zur Zelle des Transporters. Das Aussteigen wirft alle
Passagiere in einem Aufruf heraus und behält die Regeln für Turm- und
Reserviertpassagiere; der erste Passagier wird vor der Wasserprüfung
ausgesetzt, und auf Wasser spielt der Transporter einmal seinen Ausstiegssound,
wechselt in den Pick-Exit-Zustand und versucht es später erneut. Hover-Aktion,
`LeaveTransportSound` einmal je Aussteigen, Streuen bei blockiertem Ausgang,
das `EnteredBy`-Ereignis und die `VoiceEnter`-Stimme beim Anklicken eines
entsprechenden Absorbers werden wie in Phobos abgebildet. Lehnt `CanEnterNow`
wegen einer bestehenden Prioritätsverknüpfung ab, wird deren Ziel zuerst mit
`SetDestination(nullptr, true)` gelöscht und danach per `NotifyUnlink` die
beidseitigen Funkkontakte entfernt. Die Bedingung `Destination == transport`
des Hooks `0x6F4C50` ist danach normalerweise falsch, sodass die Verknüpfung
nicht auf `Move` umgestellt wird; nur wenn das Ziel den Null-Setter überlebt
und die übrigen Hook-Bedingungen gelten, setzt er die Transporterzelle mit
`SetDestination(cell, false)` (Modus 0, NavQueue bleibt erhalten) und reiht
`Move` ein. Ein Gebäude mit `Grinding=yes` behält
den zellweisen Pfad für das Einsteigen ohne Warteschlange: Wenn ein
`Eaten`-Fahrzeug ankommt und sein `CAN_LOAD` es zulässt, steigt es ein, statt
gemahlen zu werden; die automatische `FindBioReactor`-Suche überspringt diesen
Kandidaten wie Phobos, siehe unten. Solange der Passagier noch Planungsknoten hat, lässt das Einsteigen sein
Ziel unverändert, wie `DoEnterNow`. Die tatsächliche `DoEnterNow`-Reihenfolge
ist: zuerst Limbo und OnBridge-Bereinigung beim Einsteigen, dann das Löschen
des Ziels ohne verbleibende Planungsknoten und von pending entry, danach
`AddPassenger`; daher sendet Limbo den BREAK zuerst an den Transporter. Ein
Klick auf einen Ares-Tunnel behält das ursprüngliche Betreten/Aktionsergebnis;
der Klick einer Einheit wird nicht fälschlich zu Mahlen. Die Cursor-Übersteuerung
für NoQueue-Gebäude ersetzt `Enter` nur dann durch `Grind` (Repair), wenn
`CAN_LOAD` `ROGER` meldet; `NEGATORY` liefert weiterhin `NoEnter`, und eine
fehlende Antwort (etwa `None` bei einem vollen Absorber) lässt die
Basisaktion stehen, statt `CAN_LOAD` zu umgehen.

Die Gebäudesuche in Phobos filtert Kandidaten ohne Warteschlange über
`0x4DFB28` (FindGrinder) und `0x4DFC39` (FindBioReactor): Ein
`NoQueueUpToEnter`-Kandidat wird von FindGrinder übersprungen, wenn sein Typ
`Passengers > 0` hat oder ein Ares-Tunnel ist, und von FindBioReactor, wenn
sein Typ `Grinding=yes` hat oder ein Ares-Tunnel ist. `CAN_LOAD` und die
Entfernungsberechnung laufen weiterhin für jeden Kandidaten; der Filter
entscheidet nur, ob der Kandidat an der endgültigen Auswahl teilnimmt.

Mit aktivem Phobos nutzt auch das gewöhnliche Aussteigen (ohne
`NoQueueUpToUnload`) die Hooks `0x73DC1E`/`0x73DC9C`: Nach erfolgreichem
Auswerfen spielt einmal `LeaveTransportSound`; sind noch Passagiere an Bord und
liegt der Transporter auf Wasser, kehrt er mit Verzögerung 1 in Pick-Exit
zurück. Bei einem Fehlschlag erhält der wieder an den Kopf gestellte Passagier
unabhängig von `NoQueueUpToUnload` das native `Undiscover`, und verbündete
Objekte auf den acht Nachbarzellen werden gestreut; der Ausstiegssound spielt
nur, wenn zuvor im selben Aufruf bereits ein Auswerfen gelungen ist.

Bekannte Restpunkte: `FrozenStill`, `SetSpeedPercentage(0)` und
`ResetLocomotor` haben keine VERA-Entsprechung; die dauerhafte Geschwindigkeit
des eingestiegenen Passagiers wird daher nicht auf null gesetzt.
`AmphibiousEnter`/`AmphibiousUnload` sind nicht portiert und gelten als
false, daher ist `CanUnloadNow` auf Wasser false und beide Ausstiegszweige
behandeln Wasser gleich. Nach erfolgreichem schnellem Einsteigen beendet VERA
den Post-Move-Tail des Objekts für diesen Tick, damit Rand-Sound, Streuen,
Piggyback und Waffen-Tails nicht auf einem frisch in Limbo gesetzten Objekt
laufen; Phobos kehrt in den nativen Foot-Tail zurück. `[General] Phobos=no`
oder eine deaktivierte Phobos-Einstellung des Spielers behält das
Originalverhalten.

Native Hooks: `0x4DA8A0` (schnelles Einsteigen), `0x6F4C50` (Ziel beim
Unlink), `0x73DC1E`/`0x73DC9C` (Aussteigeschleife, Sound und Streuen),
`0x51EE36`/`0x740375` (Klickaktion), `0x4DFB28`/`0x4DFC39`
(Gebäudekandidatenfilter), `0x4DFC83` (Bioreaktor-Suche), `0x44DCB1`
(Gebäude-Aussteigeverzögerung), `0x519776`/`0x739FA2` (Zelleinsteigen),
`0x73F63F` (Zellbelegung) und `0x6FFD4C` (Einsteigestimme).