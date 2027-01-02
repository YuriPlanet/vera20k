---
layout: default
title: "Optionale Phobos-Reparaturschrittkosten"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Reparaturschrittkosten

Diese Portierung teilt bei eingeschaltetem Schlüssel die Kosten eines
Reparaturschritts auf die gebrochene `Strength / RepairStep`-Schrittzahl statt
auf die abgeschnittene ganzzahlige Zahl des Originals, sodass die Gebühr der
tatsächlich reparierten Gesundheit folgt.

```ini
[General]
FixRepairStepCost=          ; boolean, Standard false (der ganzzahlige Anteil des Hooks)
```

Das Original `TechnoTypeClass::GetRepairStepCost @ 0x007120D0` teilt
`Strength` bei `0x007120EC` per IDIV durch `RepairStep`, schneidet die
Schrittzahl ab, teilt `GetCost()` dadurch und multipliziert bei `0x00712101`
mit `RepairPercent=`. Ein Typ, dessen Strength kein Vielfaches von RepairStep
ist, zahlt daher für ganze Schritte, die er nie repariert: 29 Gesundheit bei
`RepairStep=10` zahlt den Anteil von zwei Schritten. Phobos' Hook bei
`0x007120DD` teilt stattdessen in Gleitkomma
(`cost / max(Strength / (double)RepairStep, 1.0)`), multipliziert dann den
Prozentsatz und schneidet wie zuvor ab. `RepairStep=0` und eine Strength
unter RepairStep behalten den Ein-Schritt-Mindestpreis.

Der Hook übernimmt den Rumpf auch bei ausgeschaltetem Schlüssel: Sein
ganzzahliger Zweig behält die Schrittzahl des Originals, multipliziert
`RepairPercent=` aber im binary64-Build von Phobos, sodass ein Anteil an einer
Rundungsgrenze vom x87-Wort des Originals abweichen kann. Bei
`[General] Phobos=no` gilt der Originalcode.

Quelle: `TechnoTypeClass_GetRepairStepCost` bei `0x007120DD`
(`src/Misc/Hooks.BugFixes.cpp`, Hakenlänge 6, Sprung nach `0x71210C`) und die
`RulesExt`-Lesung `[General] FixRepairStepCost` in
`src/Ext/Rules/Body.cpp`. Der Schlüssel allein schaltet Phobos für sein Spiel
ein; `[General] Phobos=no` behält die Original-Lesung.

## Wo VERA20K es besitzt

- `rules/ruleset/general.rs` — der `[General]`-Schlüssel, Standard false.
- `rules/ruleset/country_side.rs` — `fix_repair_step_cost`, bleibt aus, bis
  `[General] Phobos=` (oder der Schlüssel selbst) Phobos einschaltet.
- `sim/production/production_repair.rs` — `repair_step_cost` mit dem
  x87-Anteil des Originals, dem binary64-Rückfall des Hooks und dem korrigierten
  binary64-Anteil.

## Kompatibilitätshinweise

- Nur die Kosten sind konfigurierbar. Die Gesundheit, die ein Reparaturschritt
  hinzufügt, kommt weiterhin aus `RepairStep` (vt+0xB4, `0x00712120`).
- Der Originalcode und ein Phobos-Build ohne SSE2 halten das Produkt in einem
  x87-Wort; der SSE2-Build von Phobos (und diese Portierung) rechnet in
  binary64. Ein Anteil an einer Rundungsgrenze kann daher um einen Credit
  abweichen: 20 x 15% ist hier 3 und im Originalwort 2, 100 x 15% ist hier 15
  und im Originalzweig bei einer Strength unter RepairStep 14. Solange Phobos
  spielt, geht die eingeschaltete Korrektur in den Konfigurationsdigest ein,
  sodass ein Peer mit anderem Schalterwert abgelehnt wird.
