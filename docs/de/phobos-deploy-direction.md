---
layout: default
title: "Phobos: Ausrichtungs- und Animationssteuerung beim Entfalten"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Ausrichtungs- und Animationssteuerung beim Entfalten

Diese Schlüssel lassen Fahrzeuge ihre Entfaltungsrichtung wählen, gerichtete
Entfaltungsanimationen abspielen und die Einheit währenddessen sichtbar halten:

```ini
[AudioVisual]
DeployDir=64                       ; globale Standardrichtung, 1/8 Drehung

[VehicleTypes]
0=MCV
[MCV]
IsSimpleDeployer=yes
DeployDir=1                        ; 0-7, -1 hebt die Einschränkung auf
DeployingAnim.KeepUnitVisible=no   ; Standard nein
DeployingAnim.ReverseForUndeploy=yes ; Standard ja
DeployingAnim.UseUnitDrawer=yes    ; Standard ja
DeployingAnims=DEPL1,DEPL2,DEPL3   ; ersetzt DeployingAnim=
IsSimpleDeployer.ConsiderPathfinding=no
IsSimpleDeployer.DisallowedLandTypes=water,beach
```

`DeployDir=` ist die Achteldrehungs-Richtung, in die sich ein einfacher
Entfalter vor dem Entfalten dreht. `-1` schaltet die Einschränkung ab. Ein
Fahrzeug mit `DeployingAnim=` oder `DeployingAnims=` erbt
`[AudioVisual] DeployDir=`, wenn der Typ den Schlüssel weglässt; ohne
Entfaltungsanimation gilt keine Standardeinschränkung.
`DeployingAnim.AllowAnyDirection=yes` hebt die durch die Animation erzwungene
Richtung auf und gilt für Bodeneinheiten.

`DeployingAnims=` ersetzt das einzelne `DeployingAnim=`. Die Zahl der
Richtungsplätze ist die größte Zweierpotenz, die nicht größer als die
Listenlänge ist (20 Einträge nutzen 16, 40 nutzen 32); unter acht Einträgen
läuft immer die erste Animation.

`DeployingAnim.KeepUnitVisible=yes` zeichnet den Einheitenkörper weiter,
während die Entfaltungsanimation läuft. `DeployingAnim.ReverseForUndeploy=no`
spielt die Animation beim Abbau vorwärts. `DeployingAnim.UseUnitDrawer=no`
zeichnet die Animation mit ihrer eigenen Palette statt mit den Einheitsfarben.

`IsSimpleDeployer.DisallowedLandTypes=` verbietet das Entfalten auf den
gelisteten Geländetypen. Ohne Schlüssel gilt für einen `DeployToLand=`-Lander
`water,beach`, für andere Fahrzeuge `none`.

## Quelle

Phobos `UnitTypeExt` (`DeployDir`, `DeployingAnims`, `DeployingAnim.*`,
`IsSimpleDeployer.*`) und die Hooks `UnitClass_SimpleDeployer_Deploy` /
`UnitClass_SimpleDeployer_Undeploy` (`0x739AC0`, `0x739CD0`);
`UnitClass_Draw_It_KeepUnitVisible` (`0x73CF46`).

## Zuständigkeit in VERA20K

Regeln werden in `src/rules/native_processing/pass_techno.rs` gelesen und auf
`ObjectType` projiziert. Richtung, Animationswahl und Rückwärtslauf liegen in
`src/sim/unit_simple_deploy.rs`. Die Körpersichtbarkeit liegt in
`src/app/presentation/instances/shp.rs`, der Palettenzugriff in
`src/app/presentation/instances/overlays.rs`.

## Restpunkte

`IsSimpleDeployer.ConsiderPathfinding=yes` führt derzeit nur die
Geländetyp-Prüfung aus; der `IsClearToMove`-Passierbarkeitstest fehlt.
