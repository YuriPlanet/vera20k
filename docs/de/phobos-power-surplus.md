---
layout: default
title: "Optionaler Phobos AI-Ersatzstrom"
lang: de
---

# Optionaler Phobos AI-Ersatzstrom

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Mit diesen Schlüsseln kann ein Computerhaus bei der Planung seiner Basis etwas Energie sparen. Sie funktionieren in jedem Build: Entweder durch Eingabe von Phobos in den Regeln, im Modus oder auf der Karte wird Phobos für das Spiel eingeschaltet ([the Phobos switch](phobos.md#the-phobos-switch)), und ohne Phobos auf einem Computer bleibt wie im Original kein Strom übrig.

```ini
[AI]
EnablePowerSurplus=false          ; boolean
PowerSurplus=50                   ; integer, the original's own key
PowerSurplus.ScaleToDrainAmount=0 ; integer
```

Bevor ein Computerhaus etwas baut, das Strom verbraucht, prüft es, ob seine Leistung den Stromverbrauch und den des neuen Gebäudes deckt. Ist dies nicht der Fall, baut es zunächst ein Kraftwerk. Das Original zieht in diesem Prüfung einen überschüssigen Betrag von der Ausgabe ab, belässt ihn jedoch auf Null und verwendet niemals sein eigenes `[AI] PowerSurplus=` (Retail setzt 50). Bei `EnablePowerSurplus=yes` beträgt die Reservemenge `PowerSurplus`, sodass das Haus früher Pflanzen baut und seltener der Strom ausgeht.

Wenn `PowerSurplus.ScaleToDrainAmount` über Null liegt, beträgt die Reservemenge stattdessen das `PowerSurplus`-fache des über diesem Betrag liegenden Abflusses des Hauses, berechnet mit doppelter Genauigkeit und auf eine ganze Zahl reduziert: Ein Haus, das die doppelte Menge abfließt, behält zweimal `PowerSurplus` Reserve. Der Abfluss ist derjenige, den das Haus zuletzt von seinen Gebäuden aus gezählt hat, und bei einem neuen Haus ist er Null.

Quelle: `RulesExt` liest `src/Ext/Rules/Body.cpp` (`LoadBeforeTypeData`, Hook 0x679A15) und `HouseExt::CalculatePowerSurplus` in `src/Ext/House/Body.cpp` ein, was der House-Konstruktor-Hook (0x4F6532, gleiche Datei) und `HouseClass_UpdatePower_AfterBuildings` (0x508D8D, `src/Ext/House/Hooks.cpp`) ausführen. Es schreibt in das Hausfeld (+0x160B4), dass das `AI_Choose_Building` des Originals die Ausgabe bei 0x4FE6FC..0x4FE71D abnimmt.

## Wo VERA20K es besitzt

- `rules/ruleset.rs` – die drei `[AI]` Lesevorgänge und ihr Konfigurations-Hash.
- `rules/phobos_switch.rs` – ob Phobos spielt (`RuleSet::phobos`).
- `sim/power_system.rs` — `PowerState::power_surplus` (Haus+0x160B4) und der Abfluss, von dem es ausgeht, werden bei jeder Zählung der Gebäude des Hauses aufbewahrt.
- `sim/ai_base_building.rs` – der Kraftwerkscheck.

## Reste

- Die `AI.Power`-Tasten von Phobos werden nicht portiert. Ohne sie zählt Phobos den Abfluss des Originals und führt den Prüfung des Originals durch, so wie es VERA tut. Der Einheitenstromverbrauch ist davon getrennt und steht in [Einheitenstromversorgung](phobos-unit-power.md).
- Verlässt ein Spieler ein Modemspiel, übernimmt der Computer des Originals seine Basis und liest die Reservemenge noch einmal. Dieser Schritt sucht ein Gebäude mit negativem Verbrauch und findet deshalb nie eines. VERAs eigene Übernahme ([Computer Takeover](../en/computer-takeover.md)) lässt ihn weg.
