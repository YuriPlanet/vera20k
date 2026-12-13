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

[SOMETECHNO]                     ; TechnoType
LandingAnim=                     ; explizite Animation, hat Vorrang vor den drei Zeilen
CrashSpin.Multiplier=1.0         ; Multiplikator der sichtbaren Drehrate, Standard 1.0
```

## Landeanimationen

Im Original spielt der Lande-Callback von Fly nur zwei fest eingebaute Namen: `DROPLAND` bei `IsDropship=yes`, sonst `CARYLAND` für `Aircraft`-Typen mit `Carryall=yes`, sonst nichts. Die Auflösung lautet jetzt:

1. `LandingAnim` des Typs;
2. bei `IsDropship=yes` `[AudioVisual] DefaultLandingAnim.Dropship`;
3. bei `Aircraft` mit `Carryall=yes` `[AudioVisual] DefaultLandingAnim.Carryall`;
4. sonst `[AudioVisual] DefaultLandingAnim`, oder keine Animation, wenn nichts gesetzt ist.

Ist Phobos aus, nehmen weder der Typ-Schlüssel noch die drei globalen Werte teil; das Original `DROPLAND`/`CARYLAND`/nichts bleibt. Der INI-Speicher behält keine leeren Werte, daher entspricht `LandingAnim=` dem Fehlen des Schlüssels und fällt auf die nächste Vorgabe zurück.

## CrashSpin-Multiplikator

`CrashSpin.Multiplier` skaliert nur die beiden sichtbaren Winkelgeschwindigkeiten, die `FootClass::Crash` schreibt; er ändert weder den Sturzpfad noch die Absturzentscheidung oder die drei Scenario-Ziehungen. Über `1.0` dreht es schneller, unter `1.0` langsamer, `0` stoppt die Drehung, ein negativer Wert wird auf `0` und ein Wert über `4` auf `4` begrenzt, damit eine fehlerhafte Konfiguration den Simulationswert nicht aus dem Bereich schiebt. Ares `CrashSpin=no` hat weiterhin Vorrang: Unterdrückt es die Drehung, entstehen diese beiden Raten nicht, und der Multiplikator hat nichts zu skalieren. Der Multiplikator gilt nur, solange der aktuelle `Locomotor` des Objekts `Fly` ist; `Crashable=`-Fahrzeuge und andere Absturzpfade bleiben original.

## Zuständigkeit in VERA20K

- `rules/object_type.rs`, `rules/object_type/reader.rs` — `LandingAnim` und `CrashSpin.Multiplier` pro Typ.
- `rules/ruleset/general.rs` — die drei `[AudioVisual]`-Landevorgaben.
- `rules/ruleset/country_side.rs` — `landing_anim_for` / `crash_spin_multiplier_for`; ohne Phobos das Original.
- `sim/world/fly_landing.rs` — der Lande-Callback verwendet den aufgelösten Animationsnamen.
- `sim/world/crash.rs` — wendet den Multiplikator nach den drei Ziehungen und vor dem Schreiben von `RockingState` an.

## Restpunkte

- Der Animationsname muss weiterhin in `[Animations]`/ART existieren; ein unbekannter Name wird nur im Debug-Log gemeldet und blockiert die Landung nicht.
- Der Multiplikator ändert die sichtbaren Winkelgeschwindigkeiten, nicht den Zufallsstrom von Crash, und beeinflusst daher weder Mehrspieler-Synchronität noch Replays.
- Diese Schlüssel fügen keine eigene Markierung für den Konfigurations-Hash hinzu; Mehrspieler vergleicht weiterhin die ganze Regeldatei, und ein einzelner Schlüssel schaltet Phobos für diese Partie ein.
