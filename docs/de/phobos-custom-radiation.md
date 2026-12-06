---
layout: default
title: "Optionale benutzerdefinierte Phobos-Strahlungsarten"
lang: de
---

# Optionale benutzerdefinierte Phobos-Strahlungsarten

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Mit aktivem Phobos-Schalter registriert das Spiel `[RadiationTypes]`, bindet Objektwaffen über `RadType=` und liest die Strahlungsschlüssel pro Typ. Ohne den Schalter bleibt die ursprüngliche einzelne globale `[Radiation]`-Konfiguration erhalten.

Das `RadType=` jeder Waffe benennt einen `[RadiationTypes]`-Eintrag; ein fehlender, leerer oder unbekannter Name bindet den Standardeintrag `Radiation`, der den Original-Abschnitt `[Radiation]` liest. Jeder Schlüssel ist nullbar: Ein ausgelassener Schlüssel greift auf den globalen Wert zurück, sodass eine spätere Regelebene, die einen Schlüssel weglässt, den Lesevorgang der früheren Ebene behält.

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

Der gebundene Typ besitzt die Lebensdauer der Site (`RadDurationMultiple`), die Abklingfrequenz (`RadLevelDelay`), das Licht (`RadLightDelay`, `RadLightFactor`, `RadTintFactor`, `RadColor`), die Level-Klammer zur Erstellungszeit (`min(RadLevel, RadLevelMax)`) und den Schaden, den ein Fuß erleidet: Die Ebenen pro Zelle werden nach gebundenem Typ gruppiert, die Sites jedes Typs gelten `min(level, remaining share of RadLevelMax) x RadLevelFactor` durch die eigene des Typs `RadSiteWarhead`. Wenn `UseGlobalRadApplicationDelay` falsch ist, steuert das eigene `RadApplicationDelay` jedes Typs seine Standorte anstelle des gemeinsamen globalen Gates. Ein Typ, dessen Sprengkopf nicht verrechnet wird, verursacht keinen Schaden, wie dies beim Fehlen eines Sprengkopfs des nativen Codes der Fall ist.

Eine zweite Detonation wird nur dann in eine bestehende Site zusammengeführt, wenn Zentrum, Ausdehnung, gebundener Typ und Auslöser übereinstimmen; andernfalls entsteht auch am selben Zentrum eine unabhängige Site. Jede Zelle behält einen ganzzahligen Beitrag pro Site, sodass mehrere Quellen desselben Typs an einer Zelle dort summieren, während verschiedene Typen getrennt Schaden nehmen. Das weicht von Retail ab: Dort fließen alle Detonationen eines Zentrums in eine Site und der Zellwert läuft einmal durch den globalen `RadLevelFactor`; Mods, die darauf bauen, müssen ihre Zahlen möglicherweise neu abstimmen. Die Beiträge pro Site gehen in den Simulationszustands-Hash und die Speicherung ein.

`RadColor` erreicht das Feld durch das Licht des Standorts und das Theater hat bei einem Phobos-Build kein Mitspracherecht. Retail `RadSiteClass::Activate` ersetzt bei `Scenario+1258 == SNOW1` (`RadSite65B5EA..65B684`) das Vorzeichen -128 für die roten und blauen Kanäle, sodass ein Retail-Feld seine Farbe vom Theater auf Schneekarten übernimmt. Phobos führt diesen Code nie aus: Er ersetzt die gesamte Aktivierung durch `RadSiteExt::CreateLight`, was allein aus dem `RadColor` des gebundenen Typs stammt – allen drei Kanälen, `min((1000 * channel / 255) * RadTintFactor, 2000)` – ohne Theatertest irgendwo in `Ext/RadSite`. Ein `RadColor=255,0,255`-Typ ist daher in jedem Szenario lila, Schnee eingeschlossen, und ein Build ohne diese Fähigkeit behält die Retail-Substitution bei.

Die beibehaltene Regelregistrierung ist Eigentümer des bestellten Katalogs. Der kanonische Name des Typs und die gebundenen Waffen-IDs werden in den Simulationskonfigurations-Hash eingegeben, und der Katalog überschreitet die Speichergrenze mit den beibehaltenen Regeldatensätzen. Eine vor diesem Writer gespeicherte Welt hält die zentrierten Sites von Retail und erhält beim Laden Identitäten; eine Phobos-Speicherung hält die identitätsindizierten Sites und Zellbeiträge direkt. Beide Formen laden in dieselbe Welt.

`RadHasOwner` und `RadHasInvoker` weisen den Schaden einer Site zu. `RadSiteExt::CreateInstance` kopiert das Haus und den Abfeuerer des Sprenggeschosses nur dann auf den Standort, wenn der gebundene Typ danach fragt, eine Zusammenführung behält die Kopien des vorhandenen Standorts bei und jeder Fußschadensaufruf übergibt sie an `ReceiveDamage` – das Haus als Quellhaus (native Allianz- und Kreditregeln) und den Abfeuerer als Quellobjekt. Ein Typ ohne Flaggen behält keines von beiden, sodass seine Strahlung weiterhin jedes Haus neutral trifft.

Gebäude nehmen Strahlung in einem Phobos-Gebäude über `BuildingClass_AI_Radiation @ 0x0043FB23` auf, den Zweig, der dem Betriebsrandmuster bei `0x0043FB20` folgt. Es läuft für jedes lebende Gebäude in jedem Frame über die Fundamentzellen des Gebäudes, gruppiert die Standorte jeder Zelle nach gebundenem Typ, klemmt die summierte Ebene jedes Typs auf seinen `RadLevelMax` und wendet seinen `RadLevelFactor` durch seinen eigenen Sprengkopf auf das Gebäude an. Das gemeinsame Tor ist `RadApplicationDelay.Building`; die Standardeinstellung `0` bedeutet „Überspringen“, sodass die Retail-regeln Gebäude auch mit dieser Fähigkeit immun lassen und ein Mod sich dafür entscheidet, indem er eine Verzögerung einstellt. Immungebäude, Warp-out und temporäre Zustände überspringen den Zweig und die Sprengkopfversionen des Typs entscheiden immer noch über den Schaden. Der Hook von Phobos testet einen `RadBuildingDamageMaxCount`-Zähler pro Site, der nie erhöht wird, sodass dieser Schlüssel dort und hier keine beobachtbare Auswirkung hat.

`RadSiteWarhead.Detonate` verwandelt den Fußschaden eines Standorts in eine Sprengkopfdetonation am Ziel statt in einen direkten `ReceiveDamage` Aufruf, sodass die `CellSpread`, Verse und Effekte des Sprengkopfs um das Opfer herum wirksam werden. `RadSiteWarhead.Detonate.Full` wählt die Form `WarheadTypeExt::DetonateAt` aus, die dann die normale Detonationsanimation und den Blitz ausführt; ohne sie führt die Site den Bare-Area-Aufruf durch, den `DamageAreaWithTarget` durchführt. Ein Standort, dessen Sprengkopf nicht verrechnet wird, verursacht keinen Schaden in irgendeiner Form, wie dies beim Fehlen eines Sprengkopfs des nativen Codes der Fall ist.

## Residuals

`RadSiteWarhead.Detonate.Full` führt derzeit den Retail-Detonationsschwanz mit einer Animation aus. Die zusätzliche `AnimList`/`SplashList`-Auswahl von Phobos, sein `Conventional.IgnoreUnits`-Gate und die `phobos_anim`-Konfiguration bleiben außerhalb dieser Kette. Der `RadBuildingDamageMaxCount`-Hook prüft einen Zähler, den Phobos nie erhöht; der Schlüssel hat daher in beiden Builds keine beobachtbare Wirkung. Diese Funktion lädt keine Phobos-DLLs und stellt keine vollständige Mod-Kompatibilität her.
