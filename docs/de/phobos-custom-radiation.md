---
layout: default
title: "Optionale benutzerdefinierte Phobos-Strahlungsarten"
lang: de
---

# Optionale benutzerdefinierte Phobos-Strahlungsarten

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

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

Eine Zusammenführung addiert `min(RadLevel, RadLevelMax - Restwert der Site)`, sodass ein Schuss in ein abgeklungenes Feld es bis zur Obergrenze auffrischt. Ein aufgestellter Desolator feuert erst wieder, wenn sein Feld verschwunden ist, nicht wie im Original unterhalb eines Drittels des `RadLevel` seiner Waffe. Ist auch Ares eingeschaltet, hält ihn jeder Restwert auf seinem Feld zurück; mit Phobos allein gilt das nicht für ein Feld, das schon unter diesem Drittel begonnen hat.

`RadColor` erreicht das Feld durch das Licht des Standorts und das Theater hat bei aktiviertem Phobos-Schalter kein Mitspracherecht. Retail `RadSiteClass::Activate` ersetzt bei `Scenario+1258 == SNOW1` (`RadSite65B5EA..65B684`) das Vorzeichen -128 für die roten und blauen Kanäle, sodass ein Retail-Feld seine Farbe vom Theater auf Schneekarten übernimmt. Phobos führt diesen Code nie aus: Er ersetzt die gesamte Aktivierung durch `RadSiteExt::CreateLight`, was allein aus dem `RadColor` des gebundenen Typs stammt – allen drei Kanälen, `min((1000 * channel / 255) * RadTintFactor, 2000)` – ohne Theatertest irgendwo in `Ext/RadSite`. Ein `RadColor=255,0,255`-Typ ist daher in jedem Szenario lila, Schnee eingeschlossen, und ein Spiel mit ausgeschaltetem Schalter behält die Retail-Substitution bei.

Die beibehaltene Regelregistrierung ist Eigentümer des bestellten Katalogs. Der kanonische Name des Typs, alle globalen Strahlungswerte, die das Spielgeschehen ändern, Waffen-`RadType=` und `RadLevel=` sowie die gebundenen Waffen-IDs werden in den Simulationskonfigurations-Hash eingegeben, und der Katalog überschreitet die Speichergrenze mit den beibehaltenen Regeldatensätzen. Eine vor diesem Writer gespeicherte Welt hält die zentrierten Sites von Retail und erhält beim Laden Identitäten; eine Phobos-Speicherung hält die identitätsindizierten Sites und Zellbeiträge direkt. Beide Formen laden in dieselbe Welt.

`RadHasOwner` und `RadHasInvoker` weisen den Schaden einer Site zu. `RadSiteExt::CreateInstance` kopiert das Haus und den Abfeuerer des Sprenggeschosses nur dann auf den Standort, wenn der gebundene Typ danach fragt, eine Zusammenführung behält die Kopien des vorhandenen Standorts bei und jeder Fußschadensaufruf übergibt sie an `ReceiveDamage` – das Haus als Quellhaus (native Allianz- und Kreditregeln) und den Abfeuerer als Quellobjekt. Ein Typ ohne Flaggen behält keines von beiden, sodass seine Strahlung weiterhin jedes Haus neutral trifft.

Gebäude nehmen Strahlung bei aktiviertem Phobos-Schalter über `BuildingClass_AI_Radiation @ 0x0043FB23` auf, den Zweig, der dem Betriebsrandmuster bei `0x0043FB20` folgt. Es läuft für jedes lebende Gebäude in jedem Frame über die Fundamentzellen des Gebäudes, gruppiert die Standorte jeder Zelle nach gebundenem Typ, klemmt die summierte Ebene jedes Typs auf seinen `RadLevelMax` und wendet seinen `RadLevelFactor` durch seinen eigenen Sprengkopf auf das Gebäude an. Das gemeinsame Tor ist `RadApplicationDelay.Building`; die Standardeinstellung `0` bedeutet „Überspringen“, sodass die Retail-regeln Gebäude auch bei aktiviertem Schalter immun lassen und ein Mod sich dafür entscheidet, indem er eine Verzögerung einstellt. Immungebäude, Warp-out und temporäre Zustände überspringen den Zweig und die Sprengkopfversionen des Typs entscheiden immer noch über den Schaden. `RadBuildingDamageMaxCount` begrenzt, wie viele angenommene Treffer ein Standort dem Gebäude in einem Gebäude-KI-Durchlauf zufügen darf; alle Fundamentzellen teilen sich diesen Zähler, der Standardwert `-1` ist unbegrenzt und der Zähler beginnt in jedem Durchlauf neu. Der aktuelle Phobos-Hook prüft diesen Zähler, erhöht ihn aber nie; VERA setzt das dokumentierte Limit um.

Tötet ein direkter Strahlungstreffer eine Einheit, bewegt sie sich in diesem Frame nicht mehr, es sei denn, sie sank bereits oder stürzte ab, ohne von einem Magnetron gehalten zu werden. Kampfhunde und andere Infanterie mit `NotHuman=yes` können während ihrer Todesanimation aktiv bleiben. Tötet sie eine Explosion mit `RadSiteWarhead.Detonate=yes`, machen sie diesen Schritt noch, auch wenn sie im selben Frame zuvor einen direkten Treffer überlebt haben.

`RadSiteWarhead.Detonate` verwandelt den Fußschaden eines Standorts in eine Sprengkopfdetonation am Ziel statt in einen direkten `ReceiveDamage` Aufruf, sodass die `CellSpread`, Verse und Effekte des Sprengkopfs um das Opfer herum wirksam werden. `RadSiteWarhead.Detonate.Full` wählt die Form `WarheadTypeExt::DetonateAt` aus,
die `BulletExt::Detonate` erreicht und die normale Detonationsanimation und den
Blitz ausführt; ihre Animation nutzt dieselbe Phobos-Auswahl von
`AnimList`/`SplashList`, dasselbe `Conventional.IgnoreUnits`-Gate und denselben
`CreateAll`-, `Scatter*`-, `CreationInterval`-, `PlayAnimAboveSurface`/
`PlayAnimUnderground`- und `AnimZAdjust`-Tail wie ein abgefeuertes
Nicht-`Inviso`-Geschoss, mit den Opferkoordinaten als Einschlag und dem
wirkenden Haus als Aufrufer. Ohne sie führt die Site den Bare-Area-Aufruf durch,
den `DamageAreaWithTarget` durchführt; das beabsichtigte Ziel bleibt auch bei
`CellSpread=0` erhalten, indem es als direkter Empfänger ergänzt wird, wenn der
gewöhnliche Scan es auslässt, und die zielbezogenen `DetonateOnOneUnit`-Effekte
(Crit und AttachEffect) laufen weiterhin. Ein nicht gelisteter `RadSiteWarhead`
löst den Konstruktor-Standardsprengkopf auf, nicht den echten
`[Radiation]`-Sprengkopf.

Fehlerhafte Daten können die Lebensdauer eines Standorts auf null setzen; auch ein gültiger kurzlebiger Standort, dessen Lebensdauer kürzer als ein `RadLevelDelay` ist, kann null Pegelschritte haben. VERA verhindert, dass externe Daten das Spiel anhalten: Ein Standort mit Null-Lebensdauer veröffentlicht kein Licht und läuft im nächsten Tick ab, und ein Abkling-Schritt mit null Pegelschritten leert die Zelle ohne Division. Im nativen Code teilt das Lichtausblenden bei Null-Lebensdauer durch null mit einer vorzeichenbehafteten IDIV, während der Pegelschritt-Abkling von Phobos `LevelSteps` in Gleitkomma teilt.

Phobos' `CellExt::RadLevels` ist ein `std::vector<RadLevel>`, an den jeder Standort beim Aktivieren angehängt wird; daher entstehen die Typgruppen einer Zelle in Reihenfolge der Standorterstellung. VERA speichert die Standorte jeder Zelle in einer sortierten Abbildung nach stabiler Standort-ID, die in Erstellungsreihenfolge vergeben wird, sodass die Gruppen in derselben Reihenfolge wirken; Ebenenbegrenzung und Schaden pro Standort bleiben unverändert.

Diese Funktion lädt keine Phobos-DLLs und stellt keine vollständige Mod-Kompatibilität her.
