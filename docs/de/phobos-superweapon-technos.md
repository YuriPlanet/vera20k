---
layout: default
title: "Superwaffen-Techno-Tore"
lang: de
---

# Superwaffen-Techno-Tore <a id="superweapon-techno-gates"></a>

[English](../phobos-superweapon-technos.md) · [简体中文](../zh-CN/phobos-superweapon-technos.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Phobos fügt jedem `[SuperWeaponTypes]`-Eintrag drei Verfügbarkeitsschlüssel hinzu. Sie entscheiden darüber, ob ein Haus überhaupt über die Superwaffe verfügen darf – die Seitenleistenbewilligung, die Ladung, das Kommando und den eigenen Einsatz der KI – und nicht darüber, welche Wirkung sie nach dem Abfeuern hat.

```ini
[SOMESW]                    ; SuperWeaponType
SW.TechLevel=0              ; integer
SW.AuxTechnos=              ; List of TechnoTypes
SW.NegTechnos=              ; List of TechnoTypes
```

- `SW.AuxTechnos` – das Haus muss mindestens einen gelisteten Techno besitzen. Eine leere Liste fügt kein Gate hinzu.
- `SW.NegTechnos` — das Haus darf keinen der aufgeführten Technos besitzen.
- `SW.TechLevel` – der TechLevel des Hauses muss diesen Wert erreichen. Es ist ein einfaches Minimum; `-1` ist nichts Besonderes. Beschränken Sie stattdessen eine Waffe auf KI-Spieler mit `SW.AllowPlayer`/`SW.AllowAI`.

„Besessen“ ist `HouseExt::CountOwnedPresentAndLimboed`: die native aktive Anzahl plus die separate Limbo-Anzahl von Phobos. Der Bau allein zählt nicht, auch wenn das Fabrikprodukt bereits einen Eigentümer hat. Ein platzierter Techno zählt auch nach dem Betreten eines Transporters oder einer Garnison noch. Limbo-Tracking schließt `Insignificant` und `DontScore` aus; Die aktiven Schalter behalten ihre eigenen lokalen Einlassregeln bei, so dass ein vorhandener `Insignificant=yes` Techno zählen kann. Die Zähler behalten den signierten Ereignisverlauf durch Erfassung, UnInit und Speichern/Laden bei.

## Einheimische Identität <a id="native-identity"></a>

`SWTypeExt::IsAvailable` (`src/Ext/SWType/SWHelpers.cpp`) ist die gesamte Kette, in dieser Befehl:

```
TechLevel → Shots → AllowPlayer/AllowAI → RequiredHouses/ForbiddenHouses
→ AuxBuilding → Aux/NegBuildings → Aux/NegTechnos
```

Phobos installiert es über Ares‘ `SuperWeaponTypeClass::IsAvailable` (`src/Misc/Hooks.Ares.cpp`), sodass die Ares-Tore an Ort und Stelle bleiben und die Phobos-Tore sie umhüllen. Die Techno-Vektoren sind `ValueableVector<TechnoTypeClass*>`: Jeder Token wird über jede Techno-Familie hinweg aufgelöst (`TechnoTypeClass::Find`), unbekannte Namen werden übersprungen, eine erreichte Liste ersetzt den beibehaltenen und ein fehlender Schlüssel behält ihn. Die denkmalgeschützten Gebäudetore – Einzelhandel `AuxBuilding=` und Ares `SW.AuxBuildings`/`SW.NegBuildings` – verbleiben bei ihren derzeitigen Eigentümern.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/native_processing.rs` liest die drei Schlüssel im gleichen geordneten Per-Pass-Körper wie die Ares-Schlüssel, sodass eine spätere INI-Ebene, die die Superwaffe benennt, ihre Listen erneut ersetzt und die Ebene beibehält, wenn der Schlüssel fehlt.
- `rules/ruleset.rs` projiziert ein `PhobosSuperWeaponAvailability` pro registrierter Definition, gehasht unter `phobos-super-availability-v1` – die Projektion deckt Typen ab, deren Effektkörper VERA20K noch nicht implementiert.
- `sim/superweapon/mod.rs::super_weapon_available` ist der einzelne Verbraucher. Es wendet zuerst den TechLevel-Test und zuletzt die Techno-Listen rund um die Aktien- (oder Ares-)Tore an, und sowohl der Grant Pass als auch die KI teilen ihn.
- `sim/house_tracking/phobos.rs` besitzt die Limbo-Zähler und den Platzierungsverlauf. Die Unlimbo-, Limbo-, Capture- und UnInit-Hooks des Lebenszyklus aktualisieren sie; Karte lädt Samen vorhandener Limbo-Fußobjekte nach den verfassten Lesern. Sowohl die Zähler als auch der Platzierungsverlauf werden gespeichert und gehasht.

Ein Build ohne diese Funktion liest keinen der Schlüssel und behält das Standard-`AuxBuilding`-Gate bei.
