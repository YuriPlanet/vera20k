---
layout: default
title: "Ares GenericWarhead"
lang: de
---

# Ares GenericWarhead <a id="ares-genericwarhead"></a>

[English](../ares-generic-warhead.md) · [简体中文](../zh-CN/ares-generic-warhead.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Spiel, das `ares.mix` ausliefert, liest und spielt diese Tasten in jedem Build ([Ares](ares.md)); Andere Spiele behalten die ursprünglichen Superwaffen.

VERA unterstützt eine initiale, INI-selektierte `Type=GenericWarhead`-Implementierung. Es zündet einen vorhandenen Sprengkopf an der ausgewählten Zelle, ohne ein Projektil zu erzeugen. Standard-Superwaffentypen behalten ihr bestehendes Verhalten.

```ini
[SuperWeaponTypes]
; Use the next available list entry in your mod.
12=ExampleStrike

[ExampleStrike]
Type=GenericWarhead
SW.Warhead=ExamplePayload
SW.Damage=75
RechargeTime=3
IsPowered=yes
Action=Custom
SidebarImage=YOURICON
SW.AITargeting=Offensive

[ExamplePayload]
CellSpread=2
PercentAtMax=0.5
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%

[YOURBUILDING]
SuperWeapon=ExampleStrike
```

Das Gebäude muss außerdem ein normaler, registrierter BuildingType sein. Verwenden Sie seinen `SuperWeapon2`-Steckplatz, wenn der erste Steckplatz bereits eine andere Superwaffe bereitstellt. Stellen Sie die normalen Kunst-/Cameo-Assets für Ihren Mod bereit.

## Unterstütztes Verhalten <a id="supported-behavior"></a>

- `SW.Warhead` wird über die geordnete Regeltyp-Registrierung aufgelöst. Es kann der einzige Hinweis auf diesen Sprengkopf sein. Spätere Ebenen behalten eine ausgelassene Referenz und können diese mit `none` löschen.
- `SW.Damage` ist eine vorzeichenbehaftete Ganzzahl, deren Standardwert Null ist. Es gibt keine implizite Waffe oder einen standardmäßigen Sprengkopf. Ein fehlender/null Sprengkopf verweigert den Start, ohne dass die Ladung verbraucht wird.
- Der Schaden nutzt den vorhandenen Gebietsschadenseigentümer, einschließlich Versen, CellSpread, Schadensempfänger, Eigentumszuordnung und Zerstörungsfolgen. Der Aufprall findet im Zentrum der Zielzelle statt, auf dem Brückendeck, sofern vorhanden. Die Besitzer der gemeinsamen Schadensanimation und des Kampflichts laufen dem Schaden hinterher.
- Das erste lebende, funktionsfähige Gebäude im Bauauftrag des Eigentümers, das diese Superwaffe liefert und deren konfigurierte Reichweite erfüllt, ist die Schadensquelle. Sein `DamageSelf` kontrolliert, ob es sich selbst Schaden zufügen kann. Wenn kein geeignetes Gebäude vorhanden ist (z. B. eine Superwaffe, die einen Abzug gewährt), wird der Schaden dennoch durch das Schießhaus verursacht.
- Normale Gewährungen, Befehlsabwicklung, Aufladung, einmaliger Verbrauch und Speicherungen nutzen die vorhandene Superwaffeninstanz. Es wird kein paralleler Superwaffenstaat eingeführt. Wie die Aktion neuen Typs von Ares verwendet dieser Typ den Standard-Angriffscursor (`Action=Custom` wird akzeptiert); Benutzer-Tags `PreClick`, `PostClick` und `PreDependent` können daraus keine Zwei-Klick-Superwaffe machen.
- `SW.AITargeting=Offensive` ist die Handler-Standardeinstellung, die einmal beim ersten Regeldurchgang des Typs festgelegt wird, sodass ein Typ, der erst in einer späteren Ebene zu GenericWarhead wird, den Modus beibehält, in dem sein erster Handler von `Type` gespeichert ist. Targeting, Einschränkungen, manuelle/automatische Masken und Bereiche gehören zu den allgemeinen SWType-Metadaten, die mit `Type=UnitDelivery` und `Type=HunterSeeker` geteilt werden; Sie werden in der Nutzlast nicht dupliziert.
- `SW.UseAITargeting=yes` macht eine Linksklick-Warteschlange zur automatischen Auswahl, anstatt einen Zielcursor einzugeben. Das Ergebnis des Selektors wird nicht erneut mit verschiedenen manuellen Masken verglichen. Skriptstarts behalten ihre explizite Zelle.
- `SW.AutoFire=yes` aktiviert auch den Human-House-Strategie-Hook. `SW.ManualFire` schränkt den Cameo-Auftritt nur ein, wenn AutoFire aktiviert ist. Hintergrund-KI-Ausfälle führen nicht zu einer lokalen Ablehnungsmeldung.
- `SW.Designators`/`SW.Inhibitors` Lösen Sie vorhandene kategoriespezifische TechnoTypes in der Konstruktionsreihenfolge auf. `SW.AnyDesignator`/`SW.AnyInhibitor` verwenden denselben Kollektor. `DesignatorRange`/`InhibitorRange` sind nullfähige Ganzzahlüberschreibungen; Bei Auslassung wird die Sichtweite verwendet, und ungültige spätere Werte behalten eine frühere Überschreibung bei.
- `Message.InsufficientFunds` und `Message.CannotFire` verwenden die vorhandenen CSF-, Nachrichtenlisten-, Farb-, Ablauf- und Insert-Sound-Besitzer. `Message.FirerColor` und `Message.Color` wählen den Stil aus. Die Bereitschaft geht vor den Mitteln, dann vor den UseAI-Einschränkungen. Ein fehlgeschlagener UseAI-Selektor in der Warteschlange warnt auch seinen besitzenden Spieler.

Der gemeinsame Parser erkennt die 21 Modusnamen der installierten Ares-Tabelle. Dies bedeutet nicht, dass jeder Selektor implementiert ist: Stealth, Base, MultiMissile, EnemyBase und LightningRandom lehnen die Auswahl weiterhin ab. Der Secondary Defensive Preferred Cell Writer steht ebenfalls noch aus. Auf Lager umgeleitete Superwaffen behalten ihren bestehenden Einsatz, bis ihre Ares-Abhängigkeiten portiert werden. Der Produktionspfad konzentrierte sich auf die Berichterstattung über die PsychicDominator-Auswahl, einschließlich First-Maximum-Gleichständen, Bezeichnung/Hemmung und einer Ablehnung in der Warteschlange.

## Herkunft des Hafens <a id="port-provenance"></a>

Die ursprüngliche Implementierung und der gemeldete ra2-mono-Port stammen von **baixiong443**. Der Mitwirkende identifiziert die frühere Quelle als `src/Ra2.Logic/Domains/SupportSuperweapons/SuperweaponTargetPreflight.cs`, mit SHA-256 `CEF5E67CE6EE0B8D09CEB193D474A5C23F36CDBA619249D791DD262C99ECF4D7` beim ra2-mono-Commit `299548d1` und trägt diese Änderung unter VERAs GPLv3 bei. Dieses Spender-Repository war während der Überprüfung nicht verfügbar. Der Inhalt, der Hash und der Verlauf wurden nicht unabhängig überprüft. Die Zuordnung unten zeichnet die Namensnennung des Mitwirkenden auf. Für die Überprüfung wurden der eingereichte Rust, seine Produktionskonsumenten und die verfügbaren offiziellen Ares-Quellen verwendet.

| ra2-mono-Quelle | Rostanpassung |
| --- | --- |
| `TryParseTargetMask`, `TryParseHouseMask` | Ersetzt durch Ares' eigene Leser (`0x10034430`, `0x100341D0`): `TargetMask::read_ares`, `HouseMask::read_ares` |
| `Evaluate` und seine Eingabe-/Ergebnistypen | `evaluate_target`; gleiches geordnetes Gelände/Inhalt/Haus/Leichenwand/Reichstore, eingegebene Ablehnungsgründe |
| `ResolveSuperweaponLaunchSites` | VERAs gespeicherte Hausbauliste und gemeinsame Betriebszustandsabfrage; keine OOP/ECS-Brücke kopiert |
| `EvaluateSuperweaponTargetPreflight` | Nur-Lese-Belegungs-, Allianz- und Nebelbeobachtungen; das gleiche Tor dient Cursor, Befehl und KI |
| `TryQueueSupportWarheadSuperweapon` | Bestehender VERA-Synchron-Bereichsschadenseigentümer, Nutzlastvalidierung und Quellenangabe |
| GenericWarhead-Hausfilter-Regression | Gewöhnlicher HP-Schaden ersetzt die AttachEffect-Beobachtung von ra2-mono; Zielanforderungen ersetzen niemals Sprengkopffilter |

Beabsichtigte Grenzen/Anpassungen:

- Die gemeinsame Richtlinie wird für GenericWarhead, UnitDelivery und HunterSeeker ausgeführt. Automatische Anforderungen bleiben unabhängig von manuellen Anforderungen und übernehmen ihre Standardwerte aus dem ausgewählten nativen Targeting-Modus; Der Lagerversand bleibt getrennt.
- `SW.RequiresTarget`, `SW.RequiresHouse`, `SW.AIRequiresTarget`, `SW.AIRequiresHouse`, `SW.FireIntoShroud`, `SW.RangeMinimum` und `SW.RangeMaximum` werden unterstützt. Die vier Masken akzeptieren nur die durch Kommas getrennten Namen von Ares (`land`, `water`, `empty`, `infantry`, `units`, `buildings`, `all`, `none`; `owner`, `allies`, `enemies`, `team`, `trump`, `others`, `all`, `none`), ohne Leerzeichen um Kommas. Ein unbekannter Name behält den Wert früherer Regelebenen bei, wie in Ares. Bereichsgrenzen sind inklusive; Negative Grenzwerte sind deaktiviert. Fehlende/inaktive Trägerraketen können einen konfigurierten Bereich nicht abdecken.
- SWType-Metadaten verwenden die gemeinsam genutzten Ares-Werteleser und behalten Binär64-Bereiche und frühere Werte nach erfolglosen Lesevorgängen bei. Nicht endliche oder umgekehrte Bereiche werden abgelehnt. Eine Abfrage verwendet den isolierten Fallback-Status der nativen Zelle, sodass der autoritative gemeinsame Dummy durch Bewegen des Mauszeigers nicht geändert werden kann.
- Der reine Kernel behält Bereichsüberschreibungen pro Launcher aus der Quelle bei, GenericWarhead verfügt jedoch über keinen Override-Produzenten pro Launcher. EMPulse-Waffenreichweiten-Fallback, synthetische Testreichweitenwerfer und zusätzliche Ares-Verfügbarkeitsregeln werden nicht in diese PR übernommen. Startseiten nutzen den vorhandenen Anbieterbesitzer von VERA, einschließlich nativer `AuxBuilding`-Voraussetzungen.
- Der verzögerte Support-Effekt-Status und die benutzerdefinierten Erweiterungen von ra2-mono werden nicht kopiert: Dieser Start erfolgt synchron wie in Ares GenericWarhead. Die breitere Pipeline der Quelle ist keine Behauptung, dass VERA jetzt AttachEffect/EMP implementiert.

- Zielmasken akzeptieren jeden Bewohner, dessen Typ und Haus dafür geeignet sind. Dies unterscheidet sich von der singulären `Cell.GetContent()`-Auswahl von Ares in Zellen mit gemischten Bewohnern. Der Offensive-Selektor verwendet die Stable-Entity-Befehl von VERA; Die genaue Gleichstandsreihenfolge der Ares-Gebäude und die RNG-Auslosungsäquivalenz wurden nicht nachgewiesen.

## Kompatibilitätsgrenze <a id="compatibility-boundary"></a>

Dies ist keine allgemeine Ares-Kompatibilität und lädt keine Ares-DLL. Es ist nur das Gefechtskopfverhalten verfügbar, das bereits durch die gemeinsame Kampfpipeline von VERA repräsentiert wird. Ares-Sprengkopferweiterungen wie EMP, angehängte Effekte, Wellen, Eiserner-Vorhang-Effekte und permanente Gedankenkontrolle werden durch diese Funktion nicht hinzugefügt. Benutzerdefinierte Cursor, zusätzliche Auswahlstrategien und Ares-Umleitungen vom Aktientyp bleiben separate Arbeiten. Gemeinsame Startanimationen/Sounds verwenden den Präsentationseigentümer und nicht diese Nutzlast. Charge-Drain-Superwaffen werden hier weiterhin nicht unterstützt.

Implementierungsreferenzen:

- [Ares GenericWarhead documentation](https://ares-developers.github.io/Ares-docs/new/superweapons/types/genericwarhead.html)
- [Ares GenericWarhead activation](https://github.com/Ares-Developers/Ares/blob/master/src/Misc/SWTypes/GenericWarhead.cpp)
- [Ares automatic targeting](https://github.com/Ares-Developers/Ares/blob/master/src/Ext/SWType/Hooks.Targeting.cpp)

Die Implementierung kombiniert den vom Mitwirkenden zugeschriebenen Port, das Lesen verfügbarer Ares-Quellen und synthetische Rust-Regressionen; Es wird kein Vergleich nativer ausführbarer Dateien oder ein Einzelhandelsspieltest beansprucht.
