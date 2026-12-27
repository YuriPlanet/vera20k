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
`IsCloseEnoughToEnter`-Prüfung (XY-Abstand und Z `< 104`) innerhalb von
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
wegen einer bestehenden Prioritätsverknüpfung ab, werden Ziel und beidseitige
Funkkontakte dieser Verknüpfung gelöscht und sie wird unter den Bedingungen von
`0x6F4C50` mit `Move` zur Transporterzelle geschickt. Ein Absorber mit
`Grinding=yes` wird nicht vom Einsteigen ohne Warteschlange ausgeschlossen: Wenn
sein `CAN_LOAD` ein `Eaten`-Fahrzeug zulässt, steigt es ein, statt gemahlen zu
werden. Solange der Passagier noch Planungsknoten hat, lässt das Einsteigen sein
Ziel unverändert, wie `DoEnterNow`.

Bekannte Restpunkte: `FrozenStill`, `SetSpeedPercentage(0)` und
`ResetLocomotor` haben keine VERA-Entsprechung; die dauerhafte Geschwindigkeit
des eingestiegenen Passagiers wird daher nicht auf null gesetzt.
`AmphibiousEnter`/`AmphibiousUnload` sind nicht portiert und gelten als
false. Nach erfolgreichem schnellem Einsteigen beendet VERA den Post-Move-Tail
des Objekts für diesen Tick, damit Rand-Sound, Streuen, Piggyback und
Waffen-Tails nicht auf einem frisch in Limbo gesetzten Objekt laufen; Phobos
kehrt in den nativen Foot-Tail zurück. `[General] Phobos=no` oder eine
deaktivierte Phobos-Einstellung des Spielers behält das Originalverhalten.

Native Hooks: `0x4DA8A0` (schnelles Einsteigen), `0x6F4C50` (Ziel beim
Unlink), `0x73DC1E`/`0x73DC9C` (Aussteigeschleife und Streuen),
`0x51EE36`/`0x740375` (Klickaktion), `0x4DFC83` (Bioreaktor-Suche),
`0x44DCB1` (Gebäude-Aussteigeverzögerung), `0x519776`/`0x739FA2`
(Zelleinsteigen), `0x73F63F` (Zellbelegung) und `0x6FFD4C` (Einsteigestimme).