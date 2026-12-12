---
layout: default
title: "Optionen für die Leuchtfeuerplatzierung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionen für die Leuchtfeuerplatzierung

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Jeder Build enthält diese beiden Phobos-Funktionen; sie werden über den
Phobos-Schalter aktiviert. Die erste erlaubt die Taste zum Platzieren von
Leuchtfeuern auch in Kampagnen- und Gefechtsspielen. Die zweite lässt einen
vierten Klick das älteste Leuchtfeuer ersetzen, statt wirkungslos zu bleiben.

```ini
[General]                             ; rulesmd.ini
AllowBeaconHotKeyInSinglePlayer=false  ; Boolean, Standard nein
AutoRemoveEarliestBeacon=no            ; Boolean, Standard nein
```

Vanilla prüft bei der Taste (`BeaconPlacementCommandClass::Execute`)
`GameMode != 0 && GameMode != 5`, daher erreichen Kampagnen- und
Gefechtsspieler den Modus nur über die Schaltfläche in der Seitenleiste. Diese
Schaltfläche ist nicht beschränkt, aber eine Offline-Platzierung bleibt stumm:
Das Darstellungsgate von `PlaceBeacon` zeigt in diesen beiden Modi nichts.

`AllowBeaconHotKeyInSinglePlayer=yes` überspringt die GameMode-Prüfung der
Taste, sodass sie offline genau wie online in den Platzierungsmodus führt.

`AutoRemoveEarliestBeacon=yes` greift, wenn ein House bereits alle drei
Einträge hält. Beim Eintritt in den Platzierungsmodus wird zuerst das älteste
Leuchtfeuer dieses House entfernt, wodurch der Klick einen freien Platz
bekommt. Taste und Schaltfläche teilen diese Regel, weil beide
`SetPlaceBeaconMode` erreichen. Das Entfernen ist ein normales `DeleteBeacon`:
Es löscht den Eintrag, zeichnet das Radar neu und überträgt im Online-Spiel
die Löschung, sodass andere Spieler das Leuchtfeuer gleichzeitig verlieren.

Das „älteste“ Leuchtfeuer bestimmt eine Platzierungsreihenfolge, die Phobos
neben den Plätzen führt: Ein neuer Eintrag erhält das Maximum plus eins, und
eine Löschung schließt die Lücke darüber. Nur das eigene House des lokalen
Spielers kann die Entfernung auslösen.

Solange Phobos spielt, entfällt auch beim Darstellungsgate von `PlaceBeacon`
die GameMode-Prüfung; eine Offline-Platzierung antwortet dann mit Hilfetext,
EVA-Zeile und Klang wie eine Online-Platzierung. Das hängt nicht an den beiden
Tasten, sondern am Phobos-Schalter, weil die Phobos-Binärdatei das Gate
bedingungslos patcht.

Das Lesen einer der beiden Tasten ist eine Phobos-Eingabe und schaltet Phobos
für dieses Spiel ein. `[General] Phobos=no` hält beide aus, auch wenn der
Abschnitt die Tasten enthält; die Starteinstellung ist die äußere Antwort.
Ein Speicherstand, eine Aufzeichnung und jeder Spieler in einem Online-Match
tragen dieselben ausgewerteten Werte mit den Regeln.

## Vanilla-Verhalten

Ohne Phobos oder mit `AllowBeaconHotKeyInSinglePlayer=no` tut die Taste in
Kampagnen- und Gefechtsspielen nichts. Die Schaltfläche der Seitenleiste
betritt den Modus dort weiterhin und platziert Leuchtfeuer, aber stumm: kein
Hilfetext, keine EVA-Zeile, kein Klang. Drei Leuchtfeuer pro House bleiben die
Obergrenze, und ein vierter Klick wird abgelehnt, ohne ein früheres
Leuchtfeuer zu verändern.

Mit `AutoRemoveEarliestBeacon=no` läuft die Entfernung nie, und ein volles
House behält die Vanilla-Ablehnung, auch wenn die andere Taste an ist.

## Native Stellen

- Die Taste: `BeaconPlacementCommandClass::Execute 0x005370A0` prüft den
  GameMode in den ersten fünf Bytes; Phobos `AllowBeaconHotKeyInSinglePlayer`
  kehrt nach `0x005370AE` zurück und überspringt die Prüfung. Danach erreicht
  die Taste `Enter_Beacon_Placement_Mode 0x00731A30`.
- Der Modus: `DisplayClass::SetPlaceBeaconMode 0x004AC960` kehrt früh zurück,
  wenn das gewünschte Byte bereits gilt oder eine Gebäudeplatzierung aussteht
  (`+0x11A8`), und ruft `CanPlaceBeacon 0x00430F30` bei `0x004AC9AD` nur auf,
  wenn der Modus eingeschaltet werden soll.
- Die Entfernung: Phobos `AutoRemoveEarliestBeacon` hängt an `0x004AC9B2`
  (als `MouseClass_ToggleBeaconMode_AllUsed` bezeichnet; die Adresse liegt in
  `SetPlaceBeaconMode`). Der Hook hebt die Auswahl auf, wählt den Eintrag mit
  Platzierungsreihenfolge 1 und ruft `DeleteBeacon(-1, -1)`; die Suche
  (`0x004311EF..0x0043121F`) überträgt die Löschung.
- Die Reihenfolge: `0x430C64` (eigenes House) und `0x430E5D` (empfangener
  Eintrag) schreiben `max + 1`, `0x43131B` löscht die Reihenfolge des
  entfernten Eintrags und verringert die darüber. Der Zweig, der das
  Leuchtfeuer eines Verbündeten verbirgt, kehrt vor `0x43131B` zurück, lässt
  die Reihenfolge also unverändert.
- Darstellung: Das Gate von `PlaceBeacon` liegt bei `0x00430CD4..0x00430CF3`;
  Phobos patcht `0x430CD4` mit `DEFINE_JUMP(LJMP, 0x430CD4, 0x430CEA)` direkt
  auf `0x430CEA`.

Quelle: `src/Ext/Beacon/Hooks.cpp` und `src/Ext/House/Hooks.cpp` (von
TaranDahl).

## Zuständigkeit in VERA20K

- `rules/phobos_globals.rs`: beide `[General]`-Tasten, gelesen über
  `phobos_switch::phobos_read`.
- `app/match_runtime/beacons.rs`: die Platzierungsreihenfolge neben den Plätzen
  jedes House (`HouseBeacons::order`), `earliest` und
  `remove_earliest_beacon`, das das gemeinsame `delete_beacon` nutzt, damit
  Paket und Radar einer manuellen Löschung entsprechen. `hotkey_allowed` ist
  die GameMode-Prüfung der Taste mit dem Schalter, `placement_feedback`
  übernimmt die Gate-Entfernung von Phobos.
- `app/input/beacon.rs`: `execute_command` liest die Hotkey-Taste,
  `set_place_beacon_mode` führt die Entfernung zwischen den frühen Rücksprüngen
  und den Byte-Schreibvorgängen aus, und `EarliestBeaconRemoval` trägt die
  Session, die die Übertragung braucht. Schaltfläche und Taste kommen beide
  über `enter_placement_mode`.
- `rules/ruleset/config_hash.rs`: Beide Tasten gehören zu `PhobosGlobals`,
  dessen von der Vorgabe abweichende Werte unter dem Tag `phobos-globals-v3`
  gehasht werden; ein Spiel mit einer der beiden Tasten trägt sie daher im
  Mehrspieler-Regeldigest.

## Restabweichungen

- Die Entfernung betrifft nur das House des lokalen Spielers, wie nativ
  `PlayerPtr`s House gelesen wird. Ein Zuschauer oder ein besiegter Spieler
  hat keine Entfernung.
- Der native Hook lässt das Modusbyte auch dann an, wenn kein Eintrag die
  Reihenfolge 1 trägt; das kann nur nach dem Ersetzen eines belegten Platzes
  passieren (praktische Ursache ist ein verlorenes Paket). VERA behält dann
  die Vanilla-Ablehnung, der Modus bleibt also aus, statt einen
  Platzierungsmodus zu zeigen, der nichts platzieren kann; auch das
  `Unselect_All` des Eintritts läuft nicht, eine bestehende Auswahl bleibt.
- `earliest` behandelt die Reihenfolge 1 nur dann als den ältesten Eintrag,
  wenn der Platz noch einen Eintrag hält; nativ wählt den genannten Platz ohne
  diese Prüfung, ein durch Paketverlust geleerter Platz hätte dort keinen
  Eintrag.
- Die Darstellungsänderung folgt `rules.phobos()`, nicht einer der beiden
  Tasten, weil Phobos das Gate bedingungslos patcht. Ein Phobos-Spiel ohne die
  Hotkey-Taste stellt eine Offline-Platzierung der Schaltfläche daher
  trotzdem dar.
- Die Reihenfolge ist clientlokaler Zustand neben den Leuchtfeuereinträgen:
  Sie wird nicht gespeichert, nicht geladen und nie gesendet. Ein Peer hört nur
  die gewöhnliche Löschung.
- Beide Tasten reisen in `PhobosGlobals`, dessen Digest-Tag jetzt
  `phobos-globals-v3` lautet. Ein vor dieser Änderung gebauter Stand berechnet
  für jedes Spiel mit einem Nicht-Standardwert in `PhobosGlobals` einen
  anderen Regeldigest, sodass die ältere Seite die Partie als Regelunterschied
  ablehnt.
- Nativ ruft vor dem Auswählen des ältesten Eintrags `MapClass::UnselectAll`
  auf. VERA löscht nur die Auswahlflags der Leuchtfeuer; bei einem normalen
  Eintritt räumt das `unselect_all` des Eintritts dann die Objektauswahl auf,
  sodass der Spieler dasselbe Ergebnis sieht.
