---
layout: default
title: "Optionale benutzerdefinierte Phobos-Strahlungsarten"
lang: de
---

# Optionale benutzerdefinierte Phobos-Strahlungsarten

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

> **Unterstützungsstatus: implementiert, optional.** „Optional“ bedeutet, dass die Funktion zur Laufzeit über den Phobos-Schalter abgeschaltet werden kann; es bedeutet nicht, dass sie nicht portiert wurde.

Mit aktivem Phobos-Schalter registriert das Spiel `[RadiationTypes]`, bindet Objektwaffen über `RadType=` und liest die Strahlungsschlüssel pro Typ. Ohne den Schalter bleibt die ursprüngliche einzelne globale `[Radiation]`-Konfiguration erhalten.

Das `RadType=` jeder Waffe benennt einen `[RadiationTypes]`-Eintrag; ein fehlender oder leerer Name bindet den Standardeintrag `Radiation`, der den Original-Abschnitt `[Radiation]` liest. Ein nicht gelisteter Name wird als eigener Typ mit den globalen Parametern angelegt, wie es der `FindOrAllocate`-Lesevorgang von Phobos tut; ein Waffen-`RadType=` tritt außerdem vor den Lesevorgängen pro Typ dem Katalog bei, sodass sein eigener `[Name]`-Abschnitt auch dann gilt, wenn `[RadiationTypes]` ihn nie aufführt. Ein Name, der länger als die 31-Byte-Nutzlast `Name[32]` von Phobos ist, behält seine vollständige Schreibweise als Standortidentität und bleibt daher ein anderer Typ als ein gelisteter Name, der die Nutzlast ausfüllt, selbst wenn die Präfixe übereinstimmen. Jeder Schlüssel ist nullbar: Ein ausgelassener Schlüssel greift auf den globalen Wert zurück, sodass eine spätere Regelebene, die einen Schlüssel weglässt, den Lesevorgang der früheren Ebene behält.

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

Der gebundene Typ besitzt die Lebensdauer der Site (`RadDurationMultiple`), die Abklingfrequenz (`RadLevelDelay`), das Licht (`RadLightDelay`, `RadLightFactor`, `RadTintFactor`, `RadColor`), die Level-Klammer zur Erstellungszeit (`min(RadLevel, RadLevelMax)`) und den Schaden, den ein Fuß erleidet: Die Ebenen pro Zelle werden nach gebundenem Typ gruppiert, die Sites jedes Typs gelten `min(level, remaining share of RadLevelMax) x RadLevelFactor` durch die eigene des Typs `RadSiteWarhead`. Wenn `UseGlobalRadApplicationDelay` falsch ist, steuert das eigene `RadApplicationDelay` jedes Typs seine Standorte anstelle des gemeinsamen globalen Gates. Ein nicht gelisteter `RadSiteWarhead` wird als Konstruktor-Standardsprengkopf von Phobos (`Damage=0`, keine Effekte) angelegt, sodass ein Tippfehler niemals den echten `[Radiation]`-Sprengkopf erbt und die Site trotzdem einen gültigen Typ-Handle auflöst.

Eine zweite Detonation wird nur dann in eine bestehende Site zusammengeführt, wenn Zentrum, Ausdehnung, gebundener Typ und Auslöser übereinstimmen; andernfalls entsteht auch am selben Zentrum eine unabhängige Site. Jede Zelle behält einen ganzzahligen Beitrag pro Site, sodass mehrere Quellen desselben Typs an einer Zelle dort summieren, während verschiedene Typen getrennt Schaden nehmen. Das weicht von Retail ab: Dort fließen alle Detonationen eines Zentrums in eine Site und der Zellwert läuft einmal durch den globalen `RadLevelFactor`; Mods, die darauf bauen, müssen ihre Zahlen möglicherweise neu abstimmen. Die Beiträge pro Site gehen in den Simulationszustands-Hash und die Speicherung ein. Eine Detonation, deren Zentrum außerhalb der Karte liegt, erzeugt keine Site und verbraucht keine Site-ID, entsprechend `MapClass::IsWithinUsableArea` / `TryGetCellAt` vor der nativen Site-Erstellung.

`RadColor` erreicht das Feld durch das Licht des Standorts und das Theater hat bei aktiviertem Phobos-Schalter kein Mitspracherecht. Retail `RadSiteClass::Activate` ersetzt bei `Scenario+1258 == SNOW1` (`RadSite65B5EA..65B684`) das Vorzeichen -128 für die roten und blauen Kanäle, sodass ein Retail-Feld seine Farbe vom Theater auf Schneekarten übernimmt. Phobos führt diesen Code nie aus: Er ersetzt die gesamte Aktivierung durch `RadSiteExt::CreateLight`, was allein aus dem `RadColor` des gebundenen Typs stammt – allen drei Kanälen, `min((1000 * channel / 255) * RadTintFactor, 2000)` – ohne Theatertest irgendwo in `Ext/RadSite`. Ein `RadColor=255,0,255`-Typ ist daher in jedem Szenario lila, Schnee eingeschlossen, und ein Spiel mit ausgeschaltetem Schalter behält die Retail-Substitution bei.

Die beibehaltene Regelregistrierung ist Eigentümer des bestellten Katalogs. Der kanonische Name des Typs, alle globalen Strahlungswerte, die das Spielgeschehen ändern, Waffen-`RadType=` und `RadLevel=` sowie die gebundenen Waffen-IDs werden in den Simulationskonfigurations-Hash eingegeben, und der Katalog überschreitet die Speichergrenze mit den beibehaltenen Regeldatensätzen. Eine vor diesem Writer gespeicherte Welt hält die zentrierten Sites von Retail und erhält beim Laden Identitäten; eine Phobos-Speicherung hält die identitätsindizierten Sites und Zellbeiträge direkt. Beide Formen laden in dieselbe Welt.

`RadHasOwner` und `RadHasInvoker` weisen den Schaden einer Site zu. `RadSiteExt::CreateInstance` kopiert das Haus und den Abfeuerer des Sprenggeschosses nur dann auf den Standort, wenn der gebundene Typ danach fragt, eine Zusammenführung behält die Kopien des vorhandenen Standorts bei und jeder Fußschadensaufruf übergibt sie an `ReceiveDamage` – das Haus als Quellhaus (native Allianz- und Kreditregeln) und den Abfeuerer als Quellobjekt. Ein Typ ohne Flaggen behält keines von beiden, sodass seine Strahlung weiterhin jedes Haus neutral trifft.

Gebäude nehmen Strahlung bei aktiviertem Phobos-Schalter über `BuildingClass_AI_Radiation @ 0x0043FB23` auf, den Zweig, der dem Betriebsrandmuster bei `0x0043FB20` folgt. Es läuft für jedes lebende Gebäude in jedem Frame über die Fundamentzellen des Gebäudes, gruppiert die Standorte jeder Zelle nach gebundenem Typ, klemmt die summierte Ebene jedes Typs auf seinen `RadLevelMax` und wendet seinen `RadLevelFactor` durch seinen eigenen Sprengkopf auf das Gebäude an. Das gemeinsame Tor ist `RadApplicationDelay.Building`; die Standardeinstellung `0` bedeutet „Überspringen“, sodass die Retail-regeln Gebäude auch bei aktiviertem Schalter immun lassen und ein Mod sich dafür entscheidet, indem er eine Verzögerung einstellt. Immungebäude, Warp-out und temporäre Zustände überspringen den Zweig und die Sprengkopfversionen des Typs entscheiden immer noch über den Schaden. Der Hook von Phobos testet einen `RadBuildingDamageMaxCount`-Zähler pro Site, der nie erhöht wird, sodass dieser Schlüssel dort und hier keine beobachtbare Auswirkung hat.

`RadSiteWarhead.Detonate` verwandelt den Fußschaden eines Standorts in eine Sprengkopfdetonation am Ziel statt in einen direkten `ReceiveDamage` Aufruf, sodass die `CellSpread`, Verse und Effekte des Sprengkopfs um das Opfer herum wirksam werden. `RadSiteWarhead.Detonate.Full` wählt die Form `WarheadTypeExt::DetonateAt` aus, die dann die normale Detonationsanimation und den Blitz ausführt; ohne sie führt die Site den Bare-Area-Aufruf durch, den `DamageAreaWithTarget` durchführt. Ein nicht gelisteter `RadSiteWarhead` löst den Konstruktor-Standardsprengkopf auf, nicht den echten `[Radiation]`-Sprengkopf.

## Residuals

`RadSiteWarhead.Detonate.Full` führt derzeit den Retail-Detonationsschwanz mit einer Animation aus. Die zusätzliche `AnimList`/`SplashList`-Auswahl von Phobos, sein `Conventional.IgnoreUnits`-Gate und die `phobos_anim`-Konfiguration bleiben außerhalb dieser Kette. Der `RadBuildingDamageMaxCount`-Hook prüft einen Zähler, den Phobos nie erhöht; der Schlüssel hat daher bei ein- oder ausgeschaltetem Schalter keine beobachtbare Wirkung. Ein fehlerhafter Typ kann die Lebensdauer eines Standorts oder die Anzahl der Pegelschritte auf null setzen; VERA liefert dann eine schwarze Tönung oder einen Zerfall von null statt des nativen Divisionsfehlers, weil externe Daten das Spiel nicht anhalten dürfen.

Bei `RadSiteWarhead.Detonate=yes` mit `.Full=no` und einem `RadSiteWarhead` mit `CellSpread=0` bleibt das beabsichtigte Ziel erhalten: Der Bare-Area-Aufruf sammelt ein exakt am Punkt stehendes Objekt nicht immer ein, daher fügt VERA dieses Ziel als direkten Empfänger hinzu, wenn der gewöhnliche Scan es ausgelassen hat. Die zusätzlichen zielbezogenen `DetonateOnOneUnit`-Effekte von Phobos (Crit und AttachEffect) bleiben außerhalb dieses Pfads; der Schaden der Site selbst wird angewendet.

Phobos durchläuft beim Aufbau der Typgruppen `CellExt::RadLevels` (eine `unordered_map`); VERA durchläuft die stabilen Standort-IDs. Bei einer Zelle mit Standorten verschiedener Typen kann sich die Reihenfolge der Gruppen daher unterscheiden, während die Ebenenbegrenzung und der Schaden pro Standort unverändert bleiben.

Diese Funktion lädt keine Phobos-DLLs und stellt keine vollständige Mod-Kompatibilität her.
