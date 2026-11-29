---
layout: default
title: "Optionale Lieferung von Ares-Einheiten"
lang: de
---

# Optionale Lieferung von Ares-Einheiten <a id="optional-ares-unitdelivery"></a>

[English](../ares-unit-delivery.md) · [简体中文](../zh-CN/ares-unit-delivery.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Spiel, dessen Regeln auf die Ares-Art gelesen wurden (es wird mit `ares.mix` ausgeliefert), liest und spielt diese Tasten in jedem Build (`RuleSet::ares_form`, [Ares](ares.md)); Andere Spiele behalten die ursprünglichen Superwaffen.

```ini
[SuperWeaponTypes]
; Use the next unused list index in your mod.
0=ReinforcementSpecial

[ReinforcementSpecial]
Type=UnitDelivery
Action=Custom
IsPowered=no
RechargeTime=1
Deliver.Types=MTNK,MTNK
SW.Deferment=20
Deliver.Owner=invoker
Deliver.BaseNormal=yes
; SW.ActivationSound=SomeSound
```

Registrieren Sie Nutzlasten in den normalen Listen „InfantryTypes“, „VehicleTypes“, „AircraftTypes“ oder „BuildingTypes“. Ein Anbietergebäude oder ein normaler Auslöserzuschuss muss die beibehaltene Superwaffeninstanz versorgen. Diese Verlängerung gewährt sich nicht von selbst.

## Herkunft <a id="provenance"></a>

Ursprüngliche Implementierung von **baixiong443**, der die Lieferwarteschlange, den Platzierungsselektor und die Szenarien seiner früheren ra2-mono-Arbeit zuschreibt und diese Änderung unter VERAs GPLv3 beisteuert. Das Spender-Repository war während der Überprüfung nicht verfügbar. Seine Quelle und Geschichte wurden nicht unabhängig überprüft.

Die Implementierung nutzt die vorhandenen Status- und Lebenszyklusbesitzer von VERA. [Ares UnitDelivery documentation](https://ares-developers.github.io/Ares-docs/new/superweapons/types/unitdelivery.html) und [Ares activation source](https://github.com/Ares-Developers/Ares/blob/4f1d929920aca31924c6cd4d3dfa849daa65252a/src/Misc/SWTypes/UnitDelivery.cpp) stellen Kompatibilitätsreferenzen bereit. Es wird keine Ares-DLL oder C#-Simulation geladen.

## Unterstütztes Verhalten <a id="supported-behavior"></a>

- `Deliver.Types` behält Duplikate bei und löst vorhandene, kategoriespezifische Typen beim geordneten Lesen der Regeln auf. Ausgelassene oder leere Lesevorgänge behalten die vorherigen Werte bei; `none` löscht die Liste. Unbekannte oder mehrdeutige Namen werden übersprungen.
- `SW.Deferment` ist die gemeinsame Superwaffe, die alle Ares-Typen gemeinsam lesen (Ares' Integer-Parser, also ist `$30` 30). Text, der nicht analysiert werden kann, hinterlässt den Wert, den eine frühere Ebene gelesen hat. Nicht gesetzte und negative Werte warten 20 Frames (`SW_UnitDelivery::Activate`, `10075920`); Zero liefert sofort. Ausstehende Anfragen frieren die Nutzlast, den aufgelösten Besitzer, das Ziel, die Einstellungen und die Frist ein. Sie verwenden den Frame-Takt der Wrapping-Simulation und führen in der globalen Superwaffeneffektphase das Neueste zuerst aus.
- `Deliver.Owner` akzeptiert Anrufer, Neutrale, Besondere und Zivile. Diese lösen bestehende Häuser durch den gemeinsamen Hausbesitzer auf; Der Zivilist wählt das erste passende Haus in Hausreihenfolge aus. Ein fehlendes erforderliches Haus verweigert die Aufnahme.
- Infanterie, Fahrzeuge, Flugzeuge und Gebäude nutzen normale Konstrukteur-, Einstiegs- und Unlimbo-Besitzer. Die Platzierung in der Nähe ist durch die Kartenabmessungen begrenzt. Jede Nutzlast erhält einen Versuch, und eine erschöpfte Suche entsorgt ihren zurückgehaltenen Konstruktor über den normalen Bereinigungseigentümer. Gebäudesuchen zentrieren den Fußabdruck auf das Ziel.
- Kandidaten für Bodenflugzeuge bestehen auch die Überprüfung des gemeinsamen Bodengeländes/der Besetzung. Bei der Fußplatzierung bleiben die gewählte Brückenebene, die Deckskoordinate und die Belegung erhalten. Es gelten weiterhin die bestehenden klassenspezifischen Platzierungsregeln.
- Mobiltelefone im Besitz von Menschen erhalten AreaGuard; KI-eigene Mobiltelefone erhalten Hunt. Dies folgt dem veröffentlichten Ares 3.0/Spender-Verhalten; Die aktuelle Ares-Quelle verwendet Guard für Menschen. Gebäude enden auf Wache. Die Typen BalloonHover/JumpJet erhalten nach der Platzierung den gemeinsamen Scatter, sodass ihr normaler Flugbesitzer abheben kann.
- `Deliver.BaseNormal=no` ist ein Instanzflag, das von der allgemeinen Build-Area-Abfrage gelesen wird, einschließlich Ally-Build-Off. Es überlebt das Erfassen und Speichern/Laden und ändert den gemeinsam genutzten BuildingType nicht.
- `SW.ActivationSound` wird anhand des festen SOUNDMD-Katalogs aufgelöst. Unbekannte Namen behalten einen zuvor gültigen Hinweis; ein explizites `none` löscht es. Der Positionshinweis wird einmal vor der Nutzlastplatzierung ausgegeben, wenn die Anforderung fällig wird. Das normale Startereignis findet bei der Annahme statt, sodass die Ladungs- und Auswahlbereinigung nicht warten muss.

## Persistenz- und Kompatibilitätsgrenzen <a id="persistence-and-compatibility-limits"></a>

Die private ausstehende Warteschlange und das Flag pro Gebäude werden gespeichert und gehasht. Leere Warteschlangen/Standardflags fügen keine Bestands-Hash-Eingabe hinzu. Aufgelöste Erweiterungseinstellungen werden in den Regel-Hash eingetragen. Die geänderten Positionsregeln, Simulations- und Entitätsdatensätze ändern die Speicherlayout-ID, sodass ältere Speicherungen abgelehnt werden.

Leere Nutzlasten, ungültige Ziele, fehlende Besitzer und nicht unterstützte Ladungsentladung verweigern die Ladung oder Effekte. Der Typ bleibt auch dann ein Klick, wenn PreClick oder PostClick erstellt wird. Fehlende/benutzerdefinierte Aktionen werden für die Cameo-Zulassung einmal auf ParaDrop normalisiert. Der Cursor ist der SWTypeExt `Cursor` des behandelten Typs (standardmäßig Angriff, da `SW_UnitDelivery::Initialize` keinen setzt) ​​und `NoCursor` (nicht zulässig); siehe [ares-cursors.md](ares-cursors.md). Explizite andere Aktionen behalten ihre normale Bedeutung. Erweiterungsbezeichner können nicht in die Standard-EVA-Tabelle aufgenommen werden oder als nativer PreDependent-Typ dienen.

Die Verfügbarkeit richtet sich nach den gemeinsam genutzten Ein-/Ares-Gebäudetoren. Eine angenommene Anfrage bleibt eingefroren, wenn ein Anbieter später verloren geht. Ein gültiger Start ohne legale Platzierung verbraucht seine Ladung und hat keine Wiedergabeswarteschlange. Einmalige Zuschüsse werden bei Annahme verbraucht; Ihr Warteschlangeneffekt wird trotzdem einmal abgeschlossen.

Die Platzierung folgt PlaceUnits (`10075A60`): Jede Nutzlast fragt in der Befehl `Deliver.Types` einmal MapClass::NearByLocation (Find_Nearby_Passable_Cell `0x56DC20`) vom Ziel abzüglich der Hälfte seiner Ausdehnung ab. Ein Gebäude sucht mit seinem Fundament (Höhe mit seinem Sockel) als Spur/Normal mit dem Belegungstest (Ares' `buildable`) oder als Float ohne ihn; ein Fußtyp mit eigenem SpeedType und MovementZone, ein Flugzeug als Track/Normal, beide 1x1. Kein Zonen-, Overlay-, Höhen- oder Bautest, keine Brückenzelle und keine Zielzelle, daher ist die Auswahl das Frame-Counter-Modulo und zieht keinen RNG; Ein PlaceAnywhere-Gebäude übernimmt den Anker. One Put an der Koordinate der Zelle, mit Ares' DirType (GetCellIndex & 7) << 5 der Zelle, sodass die Ausrichtung ihrem X folgt; a verweigerte Put UnInits die Nutzlast. Konstrukteure, Infanterieplatzierung und Scatter behalten ihre eigenen Simulations-RNG-Ziehungen bei.

3.0 liest kein `Deliver.Buildups` (SW+0x4A8, Standardwert wahr): Ein Gebäude stellt die Konstruktion vor seinem Put in die Warteschlange und baut sich auf, wird von seinem Besitzer entdeckt und hat sein Bereitschaftsbyte (`+0x6DD`) gesetzt. Eine Nutzlast, die nicht mit Strom versorgt wird (IsPowered `100454F0`) oder einen abwesenden Operator benötigt (IsOperated `10045440`), wird deaktiviert und das Haus eines Gebäudes überprüft seinen Technologiebaum erneut.

Die gemeinsamen Eigentümer [money](ares-superweapon-money.md) und [targeting/presentation](ares-generic-warhead.md) bedienen auch UnitDelivery. Der standardmäßige automatische Modus bleibt ParaDrop. Die Mission, die eine Foot-Nutzlast annimmt, wird nach ihrem Put in die Warteschlange gestellt (AreaGuard für einen Menschen, Hunt für den Computer), während Ares Guard oder Hunt vor ihr in die Warteschlange stellt. Die Implementierungs- und synthetischen Regressionsszenen stellen keine Kompatibilität mit einem Ares-Mod oder einer ausführbaren Ares-Parität her.
