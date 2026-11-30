---
layout: default
title: "Optionale Phobos-Kompatibilität"
lang: de
---

# Optionale Phobos-Kompatibilität <a id="optional-phobos-compatibility"></a>

[English](../phobos.md) · [简体中文](../zh-CN/phobos.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


VERA20K kann teilweise Rust-native Unterstützung für einige Phobos-Erweiterungen einbauen. Es lädt nicht die Phobos-DLL und bietet keine allgemeine Mod-Unterstützung.

## Der Phobos-Schalter <a id="the-phobos-switch"></a>

Vier dieser Erweiterungen sind in jedem Build enthalten, auch im Release-Build, und spielen in einem Spiel, dessen Regeln, Modus oder Karte einen ihrer Schlüssel enthalten. Ein solcher Schlüssel schaltet Phobos für dieses Spiel ein, wie es das Laden von Phobos.dll tun würde, und das Protokoll des Spiels benennt es, z. B. `Phobos plays in this game: [GlobalControls] ForbidParallelAIQueues.Building is a Phobos key`. `AllowParallelAIQueues`, das auch Ares liest, schaltet keine der Erweiterungen ein. Einzelhandelsdaten enthalten keinen solchen Schlüssel, daher wird ein Einzelhandelsspiel wie das Original abgespielt. Ein Speichern, eine Wiedergabe und jeder Spieler in einem Online-Spiel erreicht die gleiche Antwort mit den gleichen Regeln, dem gleichen Modus und der gleichen Karte ([Networking](Networking.md)). Die vier sind:

- [Parallel AI queue limits](phobos-parallel-ai-queues.md)
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md)
- [AI spare power](phobos-power-surplus.md)
- [Target zone scan](phobos-target-zone.md)

Der Rest benötigt einen Build mit der `phobos`-Funktion, die Phobos in jedem Spiel spielt:

```sh
cargo run --release --bin vera20k --features phobos
```

Die Funktion ist unabhängig von Ares und NPatch: Ein Phobos-Build benötigt keines von beiden. Jeder Build enthält Ares, das durch die Daten eines Spiels aktiviert wird ([Ares](ares.md)), und Phobos wird mit NPatch als `--features phobos,npatch` kombiniert. Jede implementierte Phobos-Kette muss weiterhin funktionieren, wenn Ares abgespielt wird oder die anderen Funktionen einkompiliert werden – die Kompatibilitätsregel und das Muster für zwei Erweiterungen, die eine native Site berühren, sind in [NPatch placeholder](npatch.md#cross-extension-compatibility).

Phobos-Builds identifizieren sich im Fenstertitel, im Startprotokoll und in der Build-Beschreibung oben rechts in der taktischen Ansicht während eines Spiels. Diese Beschreibung ist der eigene Text von Phobos: Der Produktname, die Version und die Build-Typ-Warnung werden genau so abgeleitet, wie `Phobos.version.h` sie ableitet, sodass ein Phobos-Build gedruckt wird

```
Phobos v0.5.0.0-alpha1. Please test the build before shipping.
```

in Rot auf Schwarz, zehn Pixel vom rechten Rand der Ansicht entfernt – dieselbe Zeichenfolge, dieselbe Stelle und dieselben Farben wie der `GScreenClass::DrawText`-Hook von Phobos. Speicherungen behalten die Build-Fähigkeit und können nicht im anderen Modus geladen werden, selbst mit identischen Einzelhandels-INIs.

Unterstützte Erweiterungen:

- [Custom radiation types](phobos-custom-radiation.md)
- [Shields](phobos-shields.md) (Schadensabsorption, Schildleiste, Schildtönung, Bruch, Respawn und Selbstheilung)
- [Custom ore spawners](phobos-ore-spawners.md)
- [Custom gather animations](phobos-harvester-gather-animations.md)
- [Ore-stage animation hiding](phobos-hide-if-no-ore-threshold.md)
- [Superweapon techno gates](phobos-superweapon-technos.md)
- [Digital display](phobos-digital-display.md) (numerische Werte für Gesundheit/Munition/Ladung/Timer in der Nähe der Gesundheitsleiste)
- [Placement preview](phobos-placement-preview.md) (Aufbau von Kunstwerken und Rastertransluzenz beim Platzieren)
- [Sidebar positions](phobos-sidebar-gdi.md) (GDI/NOD-Seitenleistenkoordinaten pro Seite)
- [Infantry auto deploy](phobos-infantry-auto-deploy.md) (`InfantryAutoDeploy` für KI-GI-ähnliche Infanterie)
- [Fly wobble switch](phobos-fly-no-wobbles.md) (`FlyNoWobbles` für `Locomotor=Fly`, pro Typ und global)
- [Centred pause-menu background](phobos-center-pause-menu.md) (`uimd.ini [Sidebar] CenterPauseMenuBackground`)
- [Building production queue](phobos-building-queue.md) (Gebäude in die Warteschlange stellen und nach der Platzierung mit dem nächsten beginnen)
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md) (Sale/Hunt-Wechsel der letzten Legislative und MCV-Deployment-Neugruppierung)
- [Parallel AI queue limits](phobos-parallel-ai-queues.md) (KI-Klon pro Kategorie und pro Typ verbietet)
- [AI spare power](phobos-power-surplus.md) (`[AI] EnablePowerSurplus` hält `PowerSurplus` Stromreserve in der KI-Basisplanung)
- [Target zone scan](phobos-target-zone.md) (`TargetZoneScanType` lässt Jagdeinheiten Ziele außerhalb ihrer Bewegungszone auswählen)
- [Unlimited skirmish colours](phobos-skirmish-unlimited-colors.md) (Spawner-Farbindizes adressieren jeden `[Colors]`-Eintrag)
- [Superweapon sidebar](phobos-superweapon-sidebar.md) (Superwaffen-Cameos am linken Rand, Umschalt- und Positions-Hotkeys)
- [Prone movement speed](phobos-prone-speed.md) (`ProneSpeed` für kriechende und nicht kriechende Infanterie)
- [Type select for buildings](phobos-building-type-selectable.md) (`BuildingTypeSelectable` für jeden Gebäudetyp)
- [Timer blink colour](phobos-timer-blink-color.md) (`[AudioVisual] TimerBlinkColorScheme=` benennt einen `[Colors]` Eintrag)
- [Missing cameo](phobos-missing-cameo.md) (`[AudioVisual] MissingCameo=` für Typen ohne Cameo-Grafik)
- [Power plant enhancers](phobos-power-plant-enhancer.md) (`PowerPlantEnhancer.*` Ausgangsverstärkungen, `PowerPlant.DamageFactor` und Platzierungsbereichsringe)
- [Warhead self-damage](phobos-allow-damage-on-self.md) (`AllowDamageOnSelf` pro Gefechtskopf und global, und die luftgestützte `DamageSelf` Lösung)
- [Projectile gravity](phobos-projectile-gravity.md) (`[Projectile] Gravity=` pro Projektiltyp)
- [Warhead decloaking](phobos-decloak-damaged-targets.md) (`DecloakDamagedTargets` pro Sprengkopf und weltweit)
- [Airstrike flare](phobos-airstrike-flare.md) (`LaserTargetColor` und `AirstrikeLineColor` pro TechnoType und die Zeilentiefenkorrektur)
- [AttachEffect](phobos-attach-effect.md) (`[AttachEffectTypes]` Katalog, Sprengkopf- und TechnoType-Anhängelisten, Stat-Multiplikatoren, Tönung, Ablegebedingungen, Waffen ablaufen/vergelten/reflektieren und die waffenseitigen Tore)
- [Critical hits](phobos-critical-hit.md) (pro Sprengkopf `Crit.*` Chance, zusätzlicher Schaden, zweiter Sprengkopf und Animationen, `ImmuneToCrit`, Rangfähigkeiten)
- [Selection flash](phobos-selection-flash.md) (`[AudioVisual] SelectionFlashDuration` hinter `[Phobos] ShowFlashOnSelecting`)
- [Semantic locomotor aliases](phobos-locomotor-aliases.md) (`Locomotor=Drive` und Freunde neben den verklammerten CLSIDs)
- [Airstrike target eligibility](phobos-airstrike-targets.md) (`AllowAirstrike` pro TechnoType, `AirstrikeTargets` pro Sprengkopf und Objektziele für Nicht-Gebäude)

## Originalprojekt und Autoren <a id="original-project-and-authors"></a>

VERA20K implementiert das Verhalten in Rust. Es lädt weder `Phobos.dll` noch importiert es den Phobos C++-Quellcode und verteilt keine Phobos-Binärdateien weiter. Die auf diesen Seiten zitierten einheimischen Identitäten sind die auf jeder Seite genannten Phobos-Quellen.

Dieses Produkt enthält von den Phobos-Entwicklern entwickelte Software.

Phobos wurde 2020 von **Belonit** (Gluk-v48) und **Kerbiter** (Metadorius) gegründet und wird von [Phobos Developers](https://github.com/Phobos-developers/Phobos#credits) entwickelt:

- Betreuer: **Kerbiter** (Leitung), **Starkku** (Co-Leitung), **CrimRecya**, **ZivDero**, **Ollerus**, **NetsuNegi**, **TaranDahl** und **Noble_Fish** (auch Dokumentation und Triage).
- Triage: **FlyStar** und **Fryone**.
- Inaktive Betreuer: **Belonit** (ehemaliger Leiter), **Uranusian** (auch chinesischer Community-Botschafter), **secsome**, **Otamaa**, **FS-21**, **Morton** und **Trsdy**.

Die hier portierten Funktionen stammen aus:

- Benutzerdefinierte Strahlungstypen – **Otamaa**, der den unvollendeten RadTypes-Code der **Ares-Entwickler** portiert und korrigiert hat.
- Schilde – **Uranusian**, **secsome**, **Belonit**; Schildgefechtskopfmodifikationen **Starkku**; Absorption/Passthrough **Morton**; Respawn-Animation und Waffe **Ollerus**.
- Benutzerdefinierte Erz-Spawner – **Kerbiter**.
- Benutzerdefinierte Sammelanimationen – **secsome**, **Uranusian**.
- Animation im Erzstadium versteckt (`HideIfNoOre` Schwelle) – **Otamaa**.
- Superwaffen-Techno-Tore (`SW.AuxTechnos`, `SW.NegTechnos`, `SW.TechLevel`) – **NetsuNegi**; ihre Gebäude-Upgrade-Zähler – **NetsuNegi**, **Ollerus**.
- Digitalanzeige – **ststl**, **FlyStar**, **NaotoYuuki**, **Saigyouji**, **JunJacobYoung**, **CrimRecya**.
- Platzierungsvorschau – **Otamaa**, **Belonit**.
- GDI/NOD-Positionen in der Seitenleiste – **Belonit**.
- Automatischer Einsatz der Infanterie – **TaranDahl**.
- Fliegen-Wobble-Schalter (`FlyNoWobbles`) – **Noble_Fish**.
- Zentrierter Pausenmenü-Hintergrund – **Starkku**.
- Nicht fest codiertes Timer-Blinkfarbschema – **Starkku**.
- Semantische Aliase für den Bewegungsapparat (`Locomotor=Drive` und dergleichen) – **Belonit**.
- Fehlender Cameo-Auftritt – **Uranusian**.
- Kraftwerksverstärker – **secsome**, **NetsuNegi** (Reihe), **Ollerus** (`MaxCount`), **Trsdy** (EMP).
- Kraftwerksschadensfaktor – **Otamaa**, **Ollerus**.
- Produktionswarteschlange erstellen – **CrimRecya**.
- INI `$Include` / `$Inherits` - **Morton**.
- Scharmützel-KI-Dehardcodierung (Verkauf/Jagd der letzten Beine, Neugruppierung des MCV-Einsatzes) – **TaranDahl**.
- Parallele KI-Warteschlange verbietet – **Trsdy**, **NetsuNegi** (nach Kategorie), **Starkku** (nach TechnoType).
- Zielbewertungskartenzonenprüfung (`TargetZoneScanType`) – **Starkku**.
- Unbegrenzte Gefechtsfarben – **Morton**.
- Superwaffen-Seitenleiste – **NetsuNegi**, **CrimRecya**.
- Anpassung der Liegegeschwindigkeit – **TaranDahl**.
- Typauswahl für Gebäude: **TaranDahl** (Code), **Ollerus** (Dokument).
- Blinkende Technos bei Auswahl – **Fryone**.
- Selbstschädigender Sprengkopf-Schalter (`AllowDamageOnSelf`) – **Starkku**; Es ist und `DamageSelf`s Luft-Fix – **NetsuNegi**.
- Benutzerdefinierte Schwerkraft für Projektile – **secsome**.
- Sprengkopf-Enttarnungsschalter (`DecloakDamagedTargets`) – **Starkku**.
- Visuelle Anpassungen und Korrekturen für Luftangriffsfackeln – **Starkku**.
- AttachEffect – **Starkku**, mit Zielfilterung **Flactine** und Attach-Event 606 **FS-21**.
- Kritische Treffer – **Starkku** (Logik), **AutoGavy** (Kritischer Sprengkopf) und **Trsdy** (Schild `ImmuneToCrit`).

## VERA20K-Portierungsguthaben <a id="vera20k-porting-credits"></a>

Bei den Rust-Ports handelt es sich um einzelne VERA20K-Beiträge; GitHub-Benutzernamen benennen die zusammengeführten Pull-Anfragen, die jede Kette trugen:

- **1372704087** – die hier genannten Phobos-Ketten: Schilde, benutzerdefinierte Strahlungstypen, die drei Erzketten, Superwaffen-Techno-Tore, digitale Anzeige, Platzierungsvorschau, GDI/NOD-Positionen in der Seitenleiste, automatische Infanteriebereitstellung, `FlyNoWobbles`, der Hintergrund des zentrierten Pausenmenüs, Gebäudeproduktionswarteschlange, Dehardcodierung der Gefechts-KI, Verbote der parallelen KI-Warteschlange, unbegrenzte Gefechtsfarben, die Superwaffe Seitenleiste, Liegendgeschwindigkeit, Typauswahl für Gebäude, Timer-Blinkfarbe, fehlender Cameo-Auftritt, Kraftwerksverstärker, semantische Aliase für den Bewegungsapparat, Auswahlblitz, `AllowDamageOnSelf`, `DecloakDamagedTargets`, Projektilschwerkraft, die Luftangriffs-Fackelfarben, AttachEffect mit der Kette für kritische Treffer und die nativen `$Include`/`$Inherits`-Hooks.
- **Krisztiaan** – der Fix für die Hakenreihenfolge bei Schildschaden/Wiederherstellung.
- **CCDawn** – die Beschreibung des Phobos-Builds oben rechts in der taktischen Ansicht.

Die vollständige Mitwirkendenliste des Projekts finden Sie unter [Phobos CREDITS.md](https://github.com/Phobos-developers/Phobos/blob/develop/CREDITS.md). VERAs Include- und Vererbungsdurchlauf passt auch `IniFile` von ra2-mono an; siehe [INI directives](ini-directives.md#source-mapping).

简体中文:[Erweiterungsunterstützung und ursprüngliche Autoren](zh-CN/credits.md).
