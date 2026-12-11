---
layout: default
title: "Optionales Phobos: eigene Fallschirm-Missionen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionales Phobos: eigene Fallschirm-Missionen

Dieses Phobos-Merkmal ist in jedem Build enthalten. Es wählt die Mission, die
ein abgesetzter Infanterist oder ein Fahrzeug nach `SpawnParachuted` beginnt:
Guard für ein von einem Menschen gesteuertes Haus, Hunt für ein KI-Haus, sofern
die Regeln nichts anderes sagen. Ein Original-Spiel oder `[General] Phobos=no`
behält die ursprüngliche Aufteilung: `InfantryClass::SpawnParachuted` reiht
selbst Guard/Hunt ein, während `ObjectClass::Paradrop` eines Fahrzeugs es nur
absetzt und seine aktuelle Mission (normalerweise Guard) unverändert lässt.

In `rulesmd.ini`:

```ini
[General]
ParadropMission=Guard             ; Mission, menschliche Häuser
AIParadropMission=Hunt            ; Mission, KI-Häuser

[MTNK]                            ; jeder TechnoType
ParadropMission=                  ; Mission oder none; fehlt = [General]
AIParadropMission=               ; Mission oder none; fehlt = [General]
```

Beide globalen Schlüssel sind Phobos-Eingaben: jeder einzelne schaltet Phobos
für dieses Spiel ein, ebenso wie `[General] Phobos=yes`; die Typ-Schlüssel tun
das ebenfalls. Ein Name wird über dieselbe 32-Einträge-Tabelle wie
Kartenmissionsnamen aufgelöst, daher werden auch `Area Guard`, `Wait`,
`Paradrop Approach` und andere Namen mit Leerzeichen ohne Rücksicht auf
Groß-/Kleinschreibung erkannt. Die globalen Werte sind `Valueable<Mission>`:
fehlend, leer oder unbekannt behält Guard/Hunt. Die Typ-Felder sind
`Nullable<Mission>`: `<default>`, `none` oder `<none>` löschen die Abweichung
und erben den globalen Wert; ein unbekannter Name behält den bisherigen Wert.

Der Phobos-Hook `FootClass_Paradrop` ersetzt die `SpawnParachuted`-Slots für
Infanterie und Fahrzeuge (`0x7EB140`, `0x7F5D58`). Nach erfolgreichem
`ObjectClass::SpawnParachuted` liest er `Owner->IsControlledByHuman()`, reiht
für eine Infanterie- oder Fahrzeugeinheit die Mission des Typs ein und fällt
sonst auf den globalen Wert zurück; nur Infanterie spielt anschließend ihre
Paradrop-Sequenz. VERA
führt denselben Zweig in `spawn_parachuted` nur aus, solange
`RuleSet::phobos()` wahr ist; mit ausgeschaltetem Phobos bleiben die
ursprünglichen Infanterie- und Fahrzeugpfade unverändert. Der Ares-Pfad für
Nicht-Infanterie erreicht dieselbe Funktion, daher nimmt auch ein von
`AircraftClass_Paradrop_Units` abgesetztes Fahrzeug seine konfigurierte Mission
an.

Eine eingereihte Mission verändert Entscheidungen im Spiel, deshalb gehen die
globalen Werte und jede gesetzte Typ-Abweichung unter
`phobos-paradrop-mission-v1` in `RuleSet::simulation_config_hash` ein.
Standardwerte fügen kein Tag hinzu.

## Restpunkte

Der Hook setzt außerdem `TechnoExt::OnParachuted`; dieses transiente Merkmal
gehört zum separaten Fallschaden-Merkmal und wird hier nicht verändert. Da
dieser Port es nicht setzt, fehlt einem abgesetzten Infanteristen oder Fahrzeug
die Ausnahme vom Fallschaden, sobald Phobos' Fallschaden-Merkmal portiert ist;
derzeit hat das Merkmal hier noch keinen Verbraucher. Ein Name außerhalb der
Tabelle wird bei den globalen Werten ignoriert und behält bei einem Typ die
bisherige Abweichung; nur eigene Daten erreichen diesen Fall.

VERA startet die Infanterie-Sequenz über den vorhandenen
`infantry_do_action(DO_PARADROP, force)`-Einstieg statt über einen wörtlichen
`PlayAnim(Sequence::Paradrop)`-Aufruf. Das bildet die Aktion im VERA-Aktionsmodell
ab, ist aber kein instruktionsgenauer Port des Phobos-Aufrufs.

Dieses Merkmal lädt keine Phobos-DLL und stellt keine vollständige
Mod-Kompatibilität her.
