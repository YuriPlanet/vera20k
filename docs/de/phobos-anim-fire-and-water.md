---
layout: default
title: "Phobos Feuer-Kinderanimationen und Trümmer-Wasseraufprall"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos Feuer-Kinderanimationen und Trümmer-Wasseraufprall

Jeder VERA20K-Build enthält diese Phobos-Funktionen. Jeder der folgenden
Schlüssel oder `[General] Phobos=yes` schaltet den Phobos-Schalter des Spiels
ein. Ist er aus, erzeugen `Scorch=`/`Flamer=`-Animationen keine Feuerkinder, der
Original-Landeabschnitt für springende Animationen bleibt unverändert und
`ExtraShadow=`, `Warhead.Detonate=` sowie `ExplodeOnWater=` werden ignoriert.

```ini
[Animation]                                  ; artmd.ini, jeder AnimType
ConstrainFireAnimsToCellSpots=true           ; boolescher Wert
FireAnimDisallowedLandTypes=                 ; nullbare LandTypeFlags; Scorch-Standard: Water,Rock,Beach,Ice; sonst none
AttachFireAnimsToParent=                     ; nullbarer Boolescher Wert; Standard Scorch=
SmallFireCount=                              ; nullbare Ganzzahl; Standard 1 + Flamer
SmallFireAnims=                              ; AnimType-Liste; Standard [AudioVisual] SmallFire
SmallFireChances=                            ; Fließkommaliste; Flamer-Standard 0.5,1.0; Scorch-Standard 1.0,1.0
SmallFireDistances=                          ; Fließkommaliste in Zellen; Flamer-Standard 0.25,0.625; Scorch-Standard 0
LargeFireCount=1                             ; Ganzzahl; Standard 1
LargeFireAnims=                              ; AnimType-Liste; Standard [AudioVisual] LargeFire
LargeFireChances=0.5                         ; Fließkommaliste; Standard 0.5
LargeFireDistances=0.4375                    ; Fließkommaliste in Zellen; Standard 0.4375
ExplodeOnWater=false                         ; Boolescher Wert; Standard no
Warhead.Detonate=false                       ; Boolescher Wert; Standard no
WakeAnim=                                    ; AnimType-Liste; Standard [General] Wake
SplashAnims=                                 ; nullbare AnimType-Liste; Standard [CombatDamage] SplashList
SplashAnims.PickRandom=false                 ; Boolescher Wert; Standard no
ExtraShadow=true                             ; Boolescher Wert; Standard yes
```

Die Feuerschlüssel übernehmen Phobos' `SpawnFireAnims` in
`AnimClass::Middle` (`src/Ext/Anim/Body.cpp`, Hook `0x00425060`).
`FireAnimDisallowedLandTypes` akzeptiert `none` oder eine kommagetrennte Liste
aus `clear`, `road`, `water`, `rock`, `wall`, `tiberium`, `beach`, `rough`,
`ice`, `railroad`, `tunnel`, `weeds`; ein unbekanntes Wort behält den bisherigen
Wert. Eine `Scorch=yes`-Animation verbietet standardmäßig Wasser, Rock, Strand
und Eis, eine `Flamer=yes`-Animation verbietet nichts.

`SpawnFireAnims` kopiert den Scenario-RNG beim Eintritt per Wert: Wahrscheinlichkeit, Animationslisten-Wahl und Schleifenzahl der Kinder beider Gruppen ziehen aus dieser lokalen Kopie, die sich Flamer-SmallFire und -LargeFire teilen; `GetRandomCoordsNear`, die Konstruktion der Kinder und die zufällige Hauswahl in `SetAnimOwnerHouseKind` nutzen weiterhin den globalen Scenario-RNG.

Wenn eine Phobos-fähige Animation in `AnimClass::Middle` weniger als 30 Lepton
über dem Boden steht und der Landtyp der Zelle an ihrer absoluten Koordinate
nicht verboten ist:

- `Flamer=yes` führt zuerst die SmallFire-Gruppe und danach die LargeFire-Gruppe
  aus; eine reine `Scorch=yes`-Animation führt nur SmallFire aus.
- Die Gruppenzahl ist `SmallFireCount` (ohne Angabe `1 + Flamer`, also 2 für
  eine Flamme) bzw. `LargeFireCount` (Standard 1). VERA begrenzt beide auf
  0..64, damit fehlerhafte Werte kein Match blockieren.
- Jede Iteration zieht `RandomDouble()`, unabhängig davon, ob die Wahrscheinlichkeit
  aus der eigenen Liste oder dem Standard kommt; ein Kind entsteht bei
  `chance >= Zufallswert`. Fehlende Einträge in `Chances`/`Distances` wiederholen
  den letzten Listeneintrag. Die Entfernung wird in Zellen angegeben (mal 256
  Lepton); bei 0 entfallen sowohl die Streuungsziehung als auch
  `ConstrainFireAnimsToCellSpots=`, bei positivem Wert wird
  `MapClass::GetRandomCoordsNear` aufgerufen und bei aktivierter Begrenzung
  anschließend `PickInfantrySublocation(..., true)`.
- Namen in `SmallFireAnims`/`LargeFireAnims` ohne `[Animations]`-Eintrag werden
  verworfen; bleibt keiner übrig, greift `[AudioVisual] SmallFire=`/`LargeFire=`
  (eine einzelne Animation). Ist auch der globale Rückfall leer, entsteht nichts.
- Jedes Kind erhält die Zeichenflags `0x600`, die Schleifenzahl
  `RandomRanged(1, 2)`, das Haus der Elternanimation über
  `SetAnimOwnerHouseKind` sowie Kopien des Phobos-Invokers und der Invoker-Haus
  der Elternanimation. `AttachFireAnimsToParent` (Standard `Scorch=`) hängt das
  Kind an das Owner-Objekt der Elternanimation, sofern vorhanden.
  `SetAnimOwnerHouseKind` bestimmt das Haus nach den Regeln der Animation für
  `MakeInfantry`/`MakeInfantryOwner` oder `CreateUnit`/`CreateUnit.Owner` und
  wendet die Haus-Neuzuordnung an, sofern `CreateUnit.RemapAnim=no` nicht gesetzt ist.

Die Wasser- und Explosionsschlüssel gehören zu Phobos'
`AnimExt::HandleDebrisImpact` (Hook `0x00423CC7`) und zum Hook für den
zusätzlichen Bodenschatten (`0x00423365`), wenn eine springende Animation oder
ein Meteor landet:

- Bei einer Landung auf trockenem Boden oder oberhalb des Decks oder einer
  Wasserlandung mit `ExplodeOnWater=yes` wird der `Warhead=` der Animation an
  der gespeicherten `Location` mit `Damage=` als Flächenschaden ausgelöst. Mit
  `Warhead.Detonate=no` geschieht dies als einfacher Flächenschaden plus Blitz
  (`MapClass::DamageArea` und `MapClass::FlashbangWarheadAt`) mit dem Haus der
  landenden Animation als Quelle; mit `Warhead.Detonate=yes` erfolgt die volle
  Freisetzung über `WarheadTypeExt::DetonateAt`, unabhängig von `Bright=`.
  `DetonateAt` erhält kein Quellhaus (`nullptr`), daher können Ares-Prüfungen
  für `AffectsOwner`/`AffectsAllies` eigene oder verbündete Einheiten des
  Lande-Hauses nicht verschonen; beim Voxel-Trümmer-Pfad mit
  `Warhead.Detonate=yes` ist es genauso. Danach wird, falls gesetzt,
  `ExpireAnim=` mit den Zeichenflags `0x2600`, z-adjust 0 und einem aus dem
  Lande-Haus über `SetAnimOwnerHouseKind` bestimmten Haus erzeugt.
- Eine Wasserlandung ohne `ExplodeOnWater=` löst weder Sprengkopf noch
  `ExpireAnim` aus. Fehlt `SplashAnims` oder steht `<default>`, gilt
  `[CombatDamage] SplashList=`; jeder andere Wert — auch `<none>` oder eine
  Liste mit lauter unauflösbaren Namen — ersetzt die globale Liste durch die
  aufgelöste eigene Liste. `SplashAnims.PickRandom=yes` wählt einen zufälligen
  Index, sonst nimmt ein Meteor den letzten und alles andere den ersten Eintrag.
  Der Splash-Index wird vor der Wake-Auswahl gezogen.
- `WakeAnim` ist eine aufgelöste AnimType-Liste: eine nicht leere Liste wählt
  zufällig einen Eintrag, sonst spielt ein Nicht-Meteor `[General] Wake=` und ein
  Meteor spielt keinen Wake. Wake und Splash entstehen an der gespeicherten
  `Location` mit den Zeichenflags `0x600`, zuerst der Wake und dann der Splash,
  beide mit dem Haus der landenden Animation (`AnimExt::GetOwnerHouse`, mit
  Rückfall auf das Haus des Owner-Objekts, wenn `AnimClass::Owner` fehlt) als
  Quelle und anschließender Bestimmung über `SetAnimOwnerHouseKind`.
- `ExtraShadow=no` unterdrückt nur den `HasBounce`/`HasExtras`-Bodenschatten vor
  dem eigentlichen Animationskörper; der normale `Shadow=`-Durchgang bleibt
  unberührt. Bei ausgeschaltetem Phobos wird der Schatten immer gezeichnet.