---
layout: default
title: "Optionales Phobos: Abwurf-Intervalle im Fallschirmabwurf"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionales Phobos: Abwurf-Intervalle im Fallschirmabwurf

Dieses Phobos-Merkmal ist in jedem Build enthalten. Ein Fallschirmflugzeug
kehrt von jedem Overfly-Besuch nach `5` Frames zurück – dem Abstand, in dem
`Mission_ParadropOverfly` (`0x00415960`) zum nächsten Abwurf wiederkommt. Die
folgenden Schlüssel ändern diesen Abstand global oder pro `AircraftType`. Ein
Original-Spiel oder `[General] Phobos=no` behält fünf Frames bei beiden
Rückgaben.

In `rulesmd.ini`:

```ini
[General]
ParadropDelay=5                   ; Frames zwischen zwei Abwürfen
ParadropEndDelay=5                ; Frames nach dem Abwurf, der die Fracht leert

[PDPLANE]                         ; jeder AircraftType
ParadropDelay=                    ; Ganzzahl oder none; fehlt = [General]
ParadropEndDelay=                 ; Ganzzahl oder none; fehlt = [General]
```

Beide globalen Schlüssel sind Phobos-Eingaben: jeder einzelne schaltet Phobos
für dieses Spiel ein, ebenso wie `[General] Phobos=yes`; die Typ-Schlüssel tun
das ebenfalls. Die Globals sind `Valueable<int>`: ein fehlender, leerer oder
unlesbarer Wert behält `5`. Die Typfelder sind `Nullable<int>`: `<default>`,
`none` oder `<none>` löschen die Überschreibung und erben den Globalwert, ein
unlesbarer Wert lässt den bisherigen Wert stehen. Die Typschlüssel werden nur
aus `[AircraftType]`-Sektionen gelesen; dieselbe Schreibweise in einer
Fahrzeug- oder Infanteriesektion wird ignoriert und schaltet Phobos nicht ein.

Der Phobos-Hook ersetzt das `MOV EAX,5` bei `0x00415A00`, die Rückgabe des
Overfly-Besuchs, der gerade `Drop_Payload` (`0x004159FB`) ausgeführt hat. Er
liest `Passengers.NumPassengers` nach dem Abwurf: sind noch Passagiere an Bord,
antwortet er mit `ParadropDelay=` des Typs oder global; ist keiner mehr übrig,
mit `ParadropEndDelay=`, und bei einem negativen Wert mit `INT32_MAX`. Die
beiden anderen Rückgaben des Handlers (`0x004159BE` für den Besuch jenseits des
Radius und `0x00415A39` für das Aufgeben) behalten ihre fünf Frames, ein
Intervall folgt also immer einem Abwurf.

Ein negatives `ParadropEndDelay=` verhindert daher die Rückkehr der Mission
ganz: Das Flugzeug behält Overfly-Mission, eingerastete Richtung und Ziel und
fliegt geradeaus weiter. Phobos lässt außerdem die Randprüfung von
`FlyLocomotionClass` (`0x004CD510`) dieses Flugzeug annehmen: außerhalb des
Spielfelds gilt dort `CurrentMission == Retreat` als der Fall, der die
restlichen Passagiere aussteigen lässt und das Flugzeug per UnInit entfernt,
und ein zweiter Hook bei `0x004CD54C` erweitert diese Bedingung auf ein
Flugzeug in Overfly mit leerer Fracht und negativem Endintervall. Das Flugzeug
verlässt die Karte also dort, wo seine Gerade den Rand kreuzt, statt erneut
herumzukommen oder die Randregeln der Karte abzuwarten.

Bei eingeschaltetem `RuleSet::phobos()` beantwortet `overfly` den
Abwurf-Besuch über `drop_delay_frames`; mit ausgeschaltetem Phobos behält
der Besuch seine fünf Frames. Das Entfernen ist ein Zweig von
`remove_aircraft_off_map` (`paradrop_flies_off_map`), weil das Prädikat von
`AircraftClass::AI` (`0x0041B890`) beide Fallschirm-Missionen weiterhin
ablehnt und Phobos es unverändert ließ. Der Geradeausflug braucht keinen neuen
Bewegungscode: Jeder Overfly-Besuch setzt das Aktions-Latch des Flugzeugs, und
`FlyRuntime::write_target_speed` bremst ein Flugzeug mit gesetztem Latch nie für
sein Ziel ab, sodass eine nicht zurückkehrende Mission mit voller Geschwindigkeit
weiterfliegt und der obige Zweig sie entfernt.

Der Abstand eines Abwurfs entscheidet, wann Einheiten landen, daher gehen die
Globals und jede geschriebene Typ-Überschreibung unter
`phobos-paradrop-delay-v1` in `RuleSet::simulation_config_hash` ein.
Standardwerte fügen kein Tag hinzu.

## Kompatibilitätshinweise

VERA führt dieses Entfernen im Schritt `AircraftClass::AI` aus, nach dem
Mission-Dispatch des Objekts, während die Randprüfung des Locomotors nativ
früher im selben Besuch läuft. So oder so wird das Flugzeug beim ersten
KI-Besuch außerhalb des Spielfelds entfernt, kein sichtbarer Flugframe
unterscheidet sich.

Die native Randprüfung lässt außerdem die noch an Bord befindlichen Passagiere
vor dem UnInit aussteigen; Phobos' Bedingung verlangt eine leere Fracht, dieser
Zweig erreicht den Fall also nicht, und VERA bildet ihn hier nicht nach.

Dieses Merkmal lädt keine Phobos-DLLs und begründet keine vollständige
Mod-Kompatibilität.
