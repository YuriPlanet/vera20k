---
layout: default
title: "Baulimit-Gruppen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Baulimit-Gruppen

Diese Phobos-Funktion läuft in jedem Build und liest ihre Schlüssel nur, wenn
Phobos am Spiel teilnimmt. Mehrere TechnoTypes können sich ein gemeinsames
Baulimit teilen.

```ini
[General]
BuildLimitGroup.ContentIfAnyMatch=false            ; Wahrheitswert
BuildLimitGroup.NotBuildableIfQueueMatch=false     ; Wahrheitswert

[TechnoType]
BuildLimitGroup.Types=GI,ZEALOT                    ; TechnoTypes der Gruppe
BuildLimitGroup.Nums=10                            ; ein gemeinsames Limit oder je Typ eines
BuildLimitGroup.Factor=1                           ; belegter Platz pro Einheit
BuildLimitGroup.ContentIfAnyMatch=                 ; typweiser Ersatz für den Globalwert
BuildLimitGroup.NotBuildableIfQueueMatch=          ; typweiser Ersatz für den Globalwert
BuildLimitGroup.ExtraLimit.Types=FACTORY           ; eigene Typen, die Limits erhöhen
BuildLimitGroup.ExtraLimit.Nums=10                 ; Erhöhung je Zusatzeinheit
BuildLimitGroup.ExtraLimit.MaxCount=3              ; Zählobergrenze je Zusatztyp (0 = unbegrenzt)
BuildLimitGroup.ExtraLimit.MaxNum=100              ; Obergrenze jedes Limits (0 = unbegrenzt)
```

- `BuildLimitGroup.Types` nennt die gemeinsamen Typen, `BuildLimitGroup.Nums`
  die Limits. Geprüft wird mit den `BuildLimitGroup`-Schlüsseln des zu
  bauenden Typs; die Gruppe wirkt nur, wenn beide Listen nicht leer sind.
- Wie im Original deklariert `Types` nur die Mitglieder: Typen mit Limit
  brauchen zusätzlich `Nums`.
- Ein Wert in `Nums` ist ein gemeinsames Gesamtlimit (`Anzahl * Factor`
  aller Mitglieder); mehrere Werte entsprechen der Reihe nach `Types` und
  geben jedem Mitglied ein eigenes Limit.
- `Factor` ist standardmäßig 1 und gibt an, wie viel Platz eine eigene
  Einheit belegt (z. B. Infanterie 1, Zelot 2). Beim Zählen der Einheiten
  eines Mitglieds wird kein `DeploysInto`/`UndeploysInto`-Partner zusätzlich
  angerechnet.
- `ContentIfAnyMatch` ist standardmäßig false. Bei mehreren `Nums`-Werten
  gilt die Gruppe bei true als voll, sobald ein Mitglied mit
  `Anzahl * Factor` sein zugeordnetes Limit erreicht (beim Zieltyp zählt
  zusätzlich der Platz der neuen Einheit); bei false erst, wenn alle
  Mitglieder ihre jeweilige Bedingung erfüllen.
- `NotBuildableIfQueueMatch` ist standardmäßig false. Bei true zählen auch
  wartende Aufträge und werden bei erreichtem Limit entfernt; bei false werden
  wartende Aufträge ignoriert und nur vorhandene Einheiten (inklusive des
  aktiven Fabrikstücks) gezählt. Sie bleiben daher in der Warteschlange, bis
  die vorhandene Anzahl das Limit erreicht. Beide Wahrheitswerte lassen sich in
  `[General]` setzen und je TechnoType überschreiben.
- `ExtraLimit.Types` und `ExtraLimit.Nums` erhöhen die Limits je eigener
  Zusatzeinheit (`MaxCount` begrenzt die gezählten Einheiten je Typ, `MaxNum`
  jedes Ergebnislimit). Bei Gebäude-Upgrades zählt die installierte Anzahl.
- Die Warteschlangenbereinigung entfernt nur wartende Aufträge. Das aktive
  Fabrikstück und sein Fortschritt bleiben unangetastet; eine Änderung der
  Anzahl passender Fabriken setzt den Fortschritt daher nicht zurück.

Die Schlüssel schalten Phobos ein, sobald sie in den Spieldaten stehen. Mit
abgeschaltetem Phobos wirken sie nicht; ein Konfigurationsblock oder ein vom
Standard abweichender Globalwert geht über einen eigenen markierten
Abschnitt in den Mehrspieler-Regel-Digest ein.