---
layout: default
title: "Optionale benutzerdefinierte Phobos-Strahlungsarten"
lang: de
---

# Optionale benutzerdefinierte Phobos-Strahlungsarten <a id="optional-phobos-custom-radiation-types"></a>

[English](../phobos-custom-radiation.md) · [简体中文](../zh-CN/phobos-custom-radiation.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos`, um `[RadiationTypes]` zu registrieren, binden Sie Objektwaffen mit `RadType=` und lesen Sie die Strahlungsschlüssel pro Typ. Standard-Builds behalten die ursprüngliche einzelne globale `[Radiation]`-Konfiguration bei.

Das `RadType=` jeder Waffe benennt einen `[RadiationTypes]` Eintrag; Ein fehlender, leerer oder unbekannter Name bindet den Standardeintrag `Radiation`, der den Vanilla-Abschnitt `[Radiation]` liest. Jeder Schlüssel ist nullbar: Ein ausgelassener Schlüssel greift auf den globalen Wert zurück, sodass eine spätere Regelebene, die einen Schlüssel weglässt, den Lesevorgang der früheren Ebene behält.

In `rulesmd.ini`:

```ini
[RadiationTypes]
0=SOMERADTYPE

[SOMEWEAPON]                       ; WeaponType
RadType=SOMERADTYPE                ; RadType to use instead of default of [Radiation]

[SOMERADTYPE]                      ; RadType
RadDurationMultiple=1              ; integer
RadApplicationDelay=16             ; integer
RadApplicationDelay.Building=0     ; integer
RadBuildingDamageMaxCount=-1       ; integer
RadLevelMax=500                    ; integer
RadLevelDelay=90                   ; integer
RadLightDelay=90                   ; integer
RadLevelFactor=0.2                 ; floating point value
RadLightFactor=0.1                 ; floating point value
RadTintFactor=1.0                  ; floating point value
RadColor=0,255,0                   ; integer - Red,Green,Blue
RadSiteWarhead=RadSite             ; WarheadType
RadSiteWarhead.Detonate=false      ; boolean
RadSiteWarhead.Detonate.Full=true  ; boolean
RadHasOwner=false                  ; boolean
RadHasInvoker=false                ; boolean

[Radiation]
UseGlobalRadApplicationDelay=true  ; boolean
RadApplicationDelay.Building=0     ; integer
RadBuildingDamageMaxCount=-1       ; integer
RadSiteWarhead.Detonate=false      ; boolean
RadSiteWarhead.Detonate.Full=true  ; boolean
RadHasOwner=false                  ; boolean
RadHasInvoker=false                ; boolean
```

Der gebundene Typ besitzt die Lebensdauer der Site (`RadDurationMultiple`), die Abklingfrequenz (`RadLevelDelay`), das Licht (`RadLightDelay`, `RadLightFactor`, `RadTintFactor`, `RadColor`), die Level-Klammer zur Erstellungszeit (`min(RadLevel, RadLevelMax)`) und den Schaden, den ein Fuß erleidet: Die Ebenen pro Zelle werden nach gebundenem Typ gruppiert, die Sites jedes Typs gelten `min(level, remaining share of RadLevelMax) x RadLevelFactor` durch die eigenen `RadSiteWarhead` des Typs. Wenn `UseGlobalRadApplicationDelay` falsch ist, steuert das eigene `RadApplicationDelay` jedes Typs seine Sites anstelle des gemeinsamen globalen Gates. Ein Typ, dessen Sprengkopf nicht verrechnet wird, verursacht keinen Schaden, wie dies beim Fehlen eines Sprengkopfs des Eingeborenen der Fall ist.

`RadColor` erreicht das Feld durch das Licht des Standorts und das Theater hat bei einem Phobos-Bau kein Mitspracherecht. Einzelhandel `RadSiteClass::Activate` ersetzt die roten und blauen Kanäle durch das Vorzeichen -128, wenn `Scenario+1258 == SNOW1` (`RadSite65B5EA..65B684`), sodass ein Einzelhandelsfeld seine Farbe vom Theater auf Schneekarten übernimmt. Phobos führt diesen Code nie aus: Er ersetzt die gesamte Aktivierung durch `RadSiteExt::CreateLight`, was sich allein auf die `RadColor` des gebundenen Typs bezieht – alle drei Kanäle, `min((1000 * channel / 255) * RadTintFactor, 2000)` – ohne Theatertest irgendwo in `Ext/RadSite`. Ein `RadColor=255,0,255`-Typ ist daher in jedem Szenario lila, Schnee eingeschlossen, und ein Build ohne diese Fähigkeit behält die Einzelhandelssubstitution bei.

Die beibehaltene Regelregistrierung ist Eigentümer des bestellten Katalogs. Der kanonische Name des Typs und die gebundenen Waffen-IDs werden in den Simulationskonfigurations-Hash eingegeben, und der Katalog überschreitet die Speichergrenze mit den beibehaltenen Regeldatensätzen. Bei einer Speicherung wird die Build-Fähigkeit aufgezeichnet und kann nicht im anderen Modus geladen werden.

`RadHasOwner` und `RadHasInvoker` weisen den Schaden einer Website zu. `RadSiteExt::CreateInstance` kopiert das Haus und den Abfeuerer des explodierenden Geschosses nur dann auf den Standort, wenn der gebundene Typ danach fragt, eine Zusammenführung behält die Kopien des vorhandenen Standorts bei und jeder Foot-Schadensaufruf übergibt sie an `ReceiveDamage` – das Haus als Quellhaus (einheimische Allianz- und Kreditregeln) und den Abfeuerer als Quellobjekt. Ein Typ ohne Flaggen behält keines von beiden, sodass seine Strahlung weiterhin jedes Haus neutral trifft.

Gebäude nehmen Strahlung in einem Phobos-Gebäude über `BuildingClass_AI_Radiation @ 0x0043FB23` auf, den Zweig, der der Betriebskantenprobe bei `0x0043FB20` folgt. Es läuft für jedes lebende Gebäude in jedem Frame über die Fundamentzellen des Gebäudes, gruppiert die Standorte jeder Zelle nach gebundenem Typ, klemmt das summierte Niveau jedes Typs auf seinen `RadLevelMax` und wendet sein `RadLevelFactor` durch seinen eigenen Sprengkopf auf das Gebäude an. Das gemeinsame Tor ist `RadApplicationDelay.Building`; Die Standardeinstellung `0` bedeutet „Überspringen“, sodass die Bestandsregeln Gebäude auch mit dieser Fähigkeit immun lassen und ein Mod sich dafür entscheidet, indem er eine Verzögerung einstellt. Immungebäude, Warp-out und temporäre Zustände überspringen den Zweig und die Sprengkopfversionen des Typs entscheiden immer noch über den Schaden. Der Hook von Phobos testet einen `RadBuildingDamageMaxCount`-Zähler pro Site, der nie erhöht wird, sodass dieser Schlüssel dort und hier keine beobachtbare Auswirkung hat.

`RadSiteWarhead.Detonate` verwandelt den Fußschaden einer Stelle in eine Sprengkopfdetonation am Ziel statt in einen direkten `ReceiveDamage` Aufruf, so dass die `CellSpread`, Verse und Effekte des Sprengkopfs um das Opfer herum gelten. `RadSiteWarhead.Detonate.Full` wählt die `WarheadTypeExt::DetonateAt`-Form aus, die dann die normale Detonationsanimation und den Blitz ausführt; Ohne sie führt die Site den Bare-Area-Aufruf durch, den `DamageAreaWithTarget` durchführt. Ein Standort, dessen Sprengkopf nicht verrechnet wird, verursacht keinen Schaden in irgendeiner Form, wie dies beim Fehlen eines Sprengkopfs des Eingeborenen der Fall ist.

Die Gebäudestrahlung nutzt derzeit den neutralen Direktempfänger. Diese Funktion lädt keine Phobos-DLLs und stellt keine vollständige Mod-Kompatibilität her.
