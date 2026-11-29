---
layout: default
title: "Optionaler Phobos AI-Ersatzstrom"
lang: de
---

# Optionaler Phobos AI-Ersatzstrom <a id="optional-phobos-ai-spare-power"></a>

[English](../phobos-power-surplus.md) · [简体中文](../zh-CN/phobos-power-surplus.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Mit diesen Schlüsseln kann ein Computerhaus bei der Planung seiner Basis etwas Energie sparen. Sie funktionieren in jedem Build: Entweder durch Eingabe von Phobos in den Regeln, im Modus oder auf der Karte wird Phobos für das Spiel eingeschaltet ([the Phobos switch](phobos.md#the-phobos-switch)), und ohne Phobos auf einem Computer bleibt wie im Original kein Strom übrig.

```ini
[AI]
EnablePowerSurplus=false          ; boolean
PowerSurplus=50                   ; integer, the original's own key
PowerSurplus.ScaleToDrainAmount=0 ; integer
```

Bevor ein Computerhaus etwas baut, das Strom verbraucht, prüft es, ob seine Leistung den Stromverbrauch und den des neuen Gebäudes deckt. Ist dies nicht der Fall, baut es zunächst ein Kraftwerk. Das Original zieht in diesem Scheck einen überschüssigen Betrag von der Ausgabe ab, belässt ihn jedoch auf Null und verwendet niemals sein eigenes `[AI] PowerSurplus=` (Einzelhandel setzt 50). Bei `EnablePowerSurplus=yes` beträgt die Reservemenge `PowerSurplus`, sodass das Haus schneller Anlagen baut und seltener der Strom ausgeht.

Wenn `PowerSurplus.ScaleToDrainAmount` über Null liegt, beträgt die Reservemenge stattdessen das `PowerSurplus`-fache des über diesem Betrag liegenden Abflusses des Hauses, berechnet mit doppelter Genauigkeit und auf eine ganze Zahl reduziert: Ein Haus, das die doppelte Menge abfließt, behält zweimal `PowerSurplus` Reserve. Der Abfluss ist derjenige, den das Haus zuletzt von seinen Gebäuden aus gezählt hat, und bei einem neuen Haus ist er Null.

Quelle: Das `RulesExt` liest `src/Ext/Rules/Body.cpp` (`LoadBeforeTypeData`, Hook 0x679A15) und `HouseExt::CalculatePowerSurplus` in `src/Ext/House/Body.cpp` ein, was der House-Konstruktor-Hook (0x4F6532, gleiche Datei) und `HouseClass_UpdatePower_AfterBuildings` (0x508D8D, `src/Ext/House/Hooks.cpp`) ausführen. Es schreibt in das Hausfeld (+0x160B4), dass das `AI_Choose_Building` des Originals die Ausgabe bei 0x4FE6FC..0x4FE71D abnimmt.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ruleset.rs` – die drei `[AI]` Lesevorgänge und ihr Konfigurations-Hash.
- `rules/phobos_switch.rs` – ob Phobos spielt (`RuleSet::phobos`).
- `sim/power_system.rs` – `PowerState::power_surplus` (Haus+0x160B4) und der Abfluss, von dem aus es skaliert, werden bei jeder Zählung der Gebäude des Hauses aufbewahrt.
- `sim/ai_base_building.rs` – der Kraftwerkscheck.

## Reste <a id="residuals"></a>

- Die `AI.Power`-Tasten von Phobos und der Stromverbrauch der Einheit (`UnitPowerDrain`) werden nicht portiert. Ohne sie zählt Phobos den Abfluss des Originals und führt den Scheck des Originals durch, so wie es VERA tut.
- `HouseClass::ComputerTakeover` (0x50A5C0) liest auch die Reservemenge. Nur die Nullmodem-Trennung des Originals ruft es auf (0x5F031A), und VERA hat keinen Port davon.
