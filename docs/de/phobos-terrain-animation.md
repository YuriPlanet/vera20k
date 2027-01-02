---
layout: default
title: "Animiertes Gelände und Zerstörungseffekte"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Animiertes Gelände und Zerstörungseffekte

*Diese Seite ist eine maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, bei Mehrdeutigkeit gilt das englische Original.*

Dieses Phobos-Merkmal ist in jedem Build enthalten. `AnimationLength=`,
`DestroyAnim=` oder `DestroySound=` an einem `TerrainTypes`-Eintrag ist ein
Phobos-Lesen und schaltet den Phobos-Schalter dieser Partie ein. Ausgeschaltet
animiert nur ein Gelände mit `SpawnsTiberium=yes`; andere animierte Typen bleiben
auf dem ersten Frame.

Eingeschaltet animiert jeder Typ mit `IsAnimated=yes`. Ein Nicht-Spawner
durchläuft seine Frames, ohne Erz zu verteilen. In `rulesmd.ini`:

```ini
[TREE_ANIM]                        ; TerrainType
IsAnimated=yes                     ; ursprünglicher Animationsschalter
AnimationLength=17                 ; Ganzzahl, Frames; fehlt = Bild-Frames / 2
HasDamagedFrames=no                ; boolesch; bei yes ist der Default Frames / 4
DestroyAnim=DUST,EXPLOSION         ; AnimType-Liste; bei Zerstörung wird eins gezeichnet
DestroySound=TERRDIE               ; VocClass-Eintrag bei Zerstörung
```

`AnimationLength=` überschreibt die Zykluslänge. Ohne den Schlüssel ist sie halb
so lang wie die Bild-Frameszahl, bei `HasDamagedFrames=yes` ein Viertel. Der
Leser behält jedes Feld über jeden `TerrainTypeClass::ReadINI @ 0x0071DEA0`-Durchlauf
am Hook `0x0071E0A6`; eine spätere Rules-, Modus- oder Kartenschicht ändert nur
die genannten Schlüssel. `DestroyAnim=` ist eine Liste: jeder Durchlauf ersetzt
sie durch die genannten registrierten AnimTypes, unbekannte Namen werden
übersprungen. `DestroySound=` nutzt das lebende Voc-Register; `none` / `<none>`
löscht den Eintrag, ein unbekannter nichtleerer Name behält den vorherigen.

`TerrainClass_AI_Animated @ 0x0071C84D` ersetzt den ursprünglichen Rumpf bis
`0x0071C8D5`. Das Original erreicht seine Animation nur für einen Spawner;
Phobos tritt für jeden `IsAnimated`-Typ ein, setzt die Stufe bei
`AnimationLength` zurück und verteilt Erz nur bei `SpawnsTiberium=yes`. VERA
behält bei ausgeschaltetem Schalter den ursprünglichen Reset und bei
eingeschaltetem den Phobos-Zyklus. Ein Spawner nutzt weiterhin seine
`SpawnsTiberium.*`-Felder; ein normaler Baum wechselt nur die Frames.

Bei Zerstörung ruft der Standardpfad
`TerrainClass_TakeDamage_NowDead_Add @ 0x0071BB2C` `PlayDestroyEffects` auf:
zuerst `DestroySound=`, dann ein Listeneintrag über
`ScenarioClass::Random.RandomRanged(0, size - 1)`. Die Ziehung gehört damit zum
deterministischen RNG-Strom der Szene. Eine leere Liste zeichnet keine Animation.

## Kompatibilitätshinweise

- `HasDamagedFrames=yes` ändert nur die Standard-Zykluslänge. Der beschädigte
  Frame-Offset und der Zerfallsarm (`TerrainClass_Draw_PickFrame @ 0x0071C1FE`
  und `TerrainClass_AI_Crumbling @ 0x0071C812`) sind nicht portiert; VERA behält
  die ursprüngliche Frame-Wahl, daher kann ein beschädigtes animiertes Gelände
  die falsche Bildhälfte zeigen.
- `HasCrumblingFrames=` und `CrumblingSound=` werden von dieser Kette nicht
  gelesen.
- `AnimationLength=0` wird als Ganzzahl gelesen, bildet aber keinen nutzbaren
  Zyklus; solche benutzerdefinierten Daten gelten als nicht unterstützt.

Die Felder werden pro Typ im Rules-Prozess-Owner behalten, gehen nur bei
eingeschaltetem Phobos-Schalter in den Simulations-Konfigurationshash ein und
überqueren mit den behaltenen Rules-Datensätzen die Speichergrenze. Ein Spielstand
mit ausgeschaltetem Schalter spielt die ursprüngliche Animation exakt ab; einer
mit eingeschaltetem behält den benutzerdefinierten Zyklus und die
Zerstörungseffekte.

Dieses Merkmal lädt keine Phobos-DLL und stellt keine vollständige
Mod-Kompatibilität her.
