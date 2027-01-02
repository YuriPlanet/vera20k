---
layout: default
title: "Optionale Phobos-Landeanimationen und CrashSpin-Multiplikator"
lang: de
---

# Optionale Phobos-Landeanimationen und CrashSpin-Multiplikator

Beide Verhalten gelten nur für Technos mit `Locomotor=Fly`. Wie `FlyNoWobbles` sind sie in jedem Build vorhanden und werden durch die folgenden Schlüssel eingeschaltet; `[General] Phobos=` und die Spielereinstellung bleiben der Hauptschalter, und ohne ihn gilt wieder das Originalverhalten.

```ini
[AudioVisual]
DefaultLandingAnim=              ; allgemeine Landeanimation, standardmäßig keine
DefaultLandingAnim.Dropship=     ; Animation für IsDropship=yes, Standard DROPLAND
DefaultLandingAnim.Carryall=     ; Animation für Carryall=yes, Standard CARYLAND

[AIRCRAFT]                       ; AircraftType
LandingAnim=                     ; explizite Animation, hat Vorrang vor den drei Zeilen
CrashSpin.Multiplier=1.0         ; Multiplikator der sichtbaren Drehrate, Standard 1.0
```

## Landeanimationen

Im Original spielt der Lande-Callback von Fly nur zwei fest eingebaute Namen: `DROPLAND` bei `IsDropship=yes`, sonst `CARYLAND` für `Aircraft`-Typen mit `Carryall=yes`, sonst nichts. Die Auflösung lautet jetzt:

1. `LandingAnim` des AircraftType;
2. bei `IsDropship=yes` `[AudioVisual] DefaultLandingAnim.Dropship`;
3. bei `Aircraft` mit `Carryall=yes` `[AudioVisual] DefaultLandingAnim.Carryall`;
4. sonst `[AudioVisual] DefaultLandingAnim`, oder keine Animation, wenn nichts gesetzt ist.

Der Name muss in `[Animations]`/ART existieren. Ein Name, den der Katalog nicht enthält, gilt als nicht gesetzt und fällt auf `DROPLAND`/`CARYLAND` zurück; er unterdrückt die Rückfallkette nicht. `<default>` und `none`/`<none>` leeren den jeweiligen Schlüssel; ein leerer Wert behält den Nicht-gesetzt-Zustand der API. Ist Phobos aus, nehmen weder der Typ-Schlüssel noch die drei globalen Werte teil; das Original `DROPLAND`/`CARYLAND`/nichts bleibt.

## CrashSpin-Multiplikator

`CrashSpin.Multiplier` skaliert nur die beiden sichtbaren Winkelgeschwindigkeiten, die `FootClass::Crash` schreibt. Der Phobos-Hook `0x4DECBB` multipliziert den Multiplikator bei positivem Wert in das Double-Produkt vor der f32-Speicherkürzung; diese Portierung tut dasselbe in `spin_rate` vor dem Store. Über `1.0` dreht es schneller, unter `1.0` langsamer, ohne zusätzliche Obergrenze.

Bei einem Wert `<= 0` ersetzt Phobos den gesamten Drehblock durch `SkipGameCode`: Weder die drei Scenario-Ziehungen noch `RockingState` finden statt. Diese Portierung folgt dem, daher ist null oder negativ nicht nur „Drehung stoppen“, sondern verändert den späteren Zufallsstrom. Das ist Phobos' Verhalten und lässt sich nicht mit „nur visuell, ohne Änderung des Zufallsstroms“ kombinieren.

Ares `CrashSpin=no` hat weiterhin Vorrang: Unterdrückt es die Drehung, entstehen diese beiden Raten nicht, und der Multiplikator hat nichts zu skalieren. Der Multiplikator gilt nur, solange der aktuelle `Locomotor` des Objekts `Fly` ist; `Crashable=`-Fahrzeuge und andere Absturzpfade bleiben original.

## Zuständigkeit in VERA20K

- `rules/object_type.rs`, `rules/object_type/reader.rs` — `LandingAnim` pro AircraftType und `CrashSpin.Multiplier` pro Nicht-Gebäude-TechnoType.
- `rules/ruleset/general.rs` — die drei `[AudioVisual]`-Landevorgaben.
- `rules/ruleset/country_side.rs` — `landing_anim_for` / `crash_spin_multiplier_for`; ohne Phobos das Original, mit Prüfung gegen den Animationskatalog.
- `sim/world/fly_landing.rs` — der Lande-Callback verwendet den aufgelösten Animationsnamen.
- `sim/world/crash.rs` — wendet den Multiplikator in der Double-Stufe an; `<=0` überspringt den ganzen Drehblock und die drei Ziehungen.

## Kompatibilitätshinweise

- Unbekannte Animationsnamen fallen jetzt mit Phobos' `AnimTypeClass::Find`-Semantik zurück, statt nur im Debug-Log zu landen.
- Ein positiver Multiplikator lässt den Zufallsstrom von Crash unverändert; `<=0` überspringt die drei Ziehungen und verändert spätere Ziehungen und den State-Hash, wie Phobos. Dieselben Regeln spielen weiterhin konsistent ab; unterschiedliche Phobos-Einstellungen trennt die Regeldatei/der Schalter.
- Diese Schlüssel fügen keine eigene Markierung für den Konfigurations-Hash hinzu; Mehrspieler vergleicht weiterhin die ganze Regeldatei, und ein einzelner Schlüssel schaltet Phobos für diese Partie ein.
