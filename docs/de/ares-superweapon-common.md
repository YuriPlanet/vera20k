---
layout: default
title: "Optionale allgemeine Ares-Superwaffenschlüssel, Batterie, Schutz und SonarPulse"
lang: de
---

# Optionale allgemeine Ares-Superwaffenschlüssel, Batterie, Schutz und SonarPulse <a id="optional-ares-superweapon-common-keys-battery-protect-and-sonarpulse"></a>

[English](../ares-superweapon-common.md) · [简体中文](../zh-CN/ares-superweapon-common.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Spiel, das `ares.mix` ausliefert, liest und spielt diese Tasten in jedem Build ([Ares](ares.md)); Andere Spiele behalten die ursprünglichen Superwaffen.

```ini
[SuperWeaponTypes]
0=PowerCell
1=TeamShield

[PowerCell]
Type=Battery
RechargeTime=2
Battery.Power=150
Battery.KeepOnline=GAPOWR
SW.ChargeToDrainRatio=0.5
Money.DrainAmount=-25
Money.DrainDelay=60
SW.Unstoppable=yes
SW.AlwaysGranted=yes

[TeamShield]
Type=Protect
RechargeTime=3
Protect.Duration=450
Protect.PowerOutage=300
SW.Range=5,5
SW.AffectsHouse=team
Message.Launch=MSG:ShieldUp
Text.Ready=TXT_RELEASE
```

Die Ports folgen den installierten Ares 3.0-Komponenten, die neben dem Rust (`SWTypeExt` Reader `0x10033370` und seinen Hooks aufgeführt sind); Es ist keine Ares-DLL geladen.

## Allgemeine SWTypeExt-Schlüssel <a id="common-swtypeext-keys"></a>

- `SW.ChargeToDrainRatio` ersetzt `[General] ChargeToDrainRatio=` für den Typ im Charge-Drain-ClickFire (`0x10035130`) und im Cameo-AnimStage (`0x10035420`). Ares-Spiele bezwingen ebenfalls die Bühne mit 54 (`0x100354C0`) und lassen Computerhäuser einen Abfluss wie menschliche Häuser umschalten.
- `Money.DrainAmount` / `Money.DrainDelay` Transaktionen werden durchgeführt, während ein Drain ausgeführt wird, alle `DrainDelay` Frames, die auf seinem Timer verbleiben; eine unerschwingliche Menge beendet den Abfluss (`0x100358A0`). Ein menschliches Haus hört `EVA.InsufficientFunds` und sieht `Message.InsufficientFunds` auf jedem Client.
- `SW.Unstoppable` lehnt einen Seitenleistenklick auf einen Entleerungstyp ab (`0x10034DA0`).
- `SW.AlwaysGranted` gewährt einen verfügbaren Typ ohne Anbietergebäude (`0x10038F10`); Die Verfügbarkeitstore gelten weiterhin. Zuschüsse bei geringer Leistung gelten nur für `IsPowered=yes`-Typen.
- Der Haus-Super-Pass gehört Ares (Hook `0x50AF10`, `0x10039450`): Ein Anbieter betreibt seine Supers nur online, nicht unter EMP und betrieben, und berechnet sie nur, wenn sie auch nicht verzogen sind und nicht aufgebaut oder verkauft werden (`0x10038F10`). Ein `IsPowered=yes`-Typ wird ohne Stromversorgung oder mit geringem Stromverbrauch gehalten, jeder andere Typ ohne Ladegerät, was im Aktienpass niemals der Fall ist.
- `SW.CreateRadarEvent` fügt das Radarereignis vom Typ 13 zum Start eines neuen Typs hinzu (`0x10032ED0`).
- `SW.Group` wählt die Typen aus. Ares' Skriptaktion 55 löst (`0x10039EF0`) aus: den ersten `SW.AITargeting=IronCurtain` Typ, dessen Gruppe dem Argument entspricht.
- `EVA.Impatient` spielt beim Drücken eines Cameo-Auftritts, der nicht ausgelöst werden kann; `EVA.SelectTarget` ersetzt die Aktien-Targeting-Zeile.
- `Message.Detected`, `.Ready`, `.Launch`, `.Activate` werden an den Erkennungs-, Bereitschafts-, Start- und UnitDelivery-Ankunftshaken in den Ares-Farbregeln gedruckt.
- `Text.Preparing`, `.Hold`, `.Ready`, `.Charging`, `.Active` ersetzen die Cameo-Statusbezeichnungen aller Typen (`0x100356A0`); Ein leeres Etikett zeigt „Keine“ an.
- `SidebarPalette` benennt die Palette, mit der das SHP-Cameo des Typs zeichnet; Eine Datei, die nicht geladen wird, behält CAMEO.PAL (Hooks `6A9948`/`6A9A2A`). Die Theatersubstitution `~~~` wird nicht angewendet.

## Batterie, Protect und SonarPulse <a id="battery-protect-and-sonarpulse"></a>

`Type=Battery` ist eine Ladungsabzugsleistung ohne Ziel (`Action=None` und `UseChargeDrain` sind erzwungen). Beim Entleeren zählt sein Haus `Battery.Power` als Hilfsenergie, seine Gebäudetypen `Battery.KeepOnline` funktionieren ohne Strom und seine Gebäudetypen `Battery.Overpower` sind überlastet; Jede aktive Batterie sorgt dafür, dass Radargebäude mit geringer Leistung arbeiten. Durch Ausklicken, Auslaufen des Abflusses, Halten oder Verlust wird es deaktiviert.

`Type=Protect` ist ein Eiserner Vorhang mit eigener Dauer, einem `SW.Range` Rechteck oder Radius (Standard 3x3), `SW.AffectsHouse`/`SW.AffectsTarget` Filtern, dem Typ `StartSound=`, einem `SpecialSound=` Fade (`Protect.PlayFadeSoundTime`) und einem optionalen `Protect.PowerOutage` Blackout seines Besitzers.

`Type=SonarPulse` startet den Sonar-Timer des betroffenen Technos mit der längeren verbleibenden Zeit und `SonarPulse.Delay` (Standard 60) neu und beginnt mit der Enttarnung aller getarnten Technos; Während der Timer läuft, können sie sich nicht tarnen. Es erreicht den `SW.Range`-Bereich (Standardradius 10) oder jeden Techno mit negativer Reichweite, der ebenfalls kein Ziel benötigt. Standardmäßig betrifft es nur Feinde auf dem Wasser.

## Nicht im Lieferumfang enthalten <a id="not-included"></a>

`Type=DropPod` (benötigt den DropPod-Lokomotor), `NoCursor`/`Cursor` (Ares `[MouseCursors]` Cursor-Typen), `Light.*`, `Message.Abort` und die Weiterleitungen vom Einzelhandelstyp (`IronCurtain`/`ForceShield` durch Protect und die anderen Stock-Handler) bleiben außerhalb dieses Ports, ebenso wie die Stealth- und IronCurtain-Zielauswahl der KI (Ein Computerhaus feuert SonarPulse oder Protect nicht alleine ab). Die bei der Aktivierung und Deaktivierung ausgelösten Triggerereignisse liegen in [ares-triggers.md](ares-triggers.md).
