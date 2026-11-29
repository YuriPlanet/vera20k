---
layout: default
title: "Zufällige Karten-Extras"
lang: de
---

# Zufällige Karten-Extras <a id="random-map-extras"></a>

[English](../random-map-extras.md) · [简体中文](../zh-CN/random-map-extras.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Eine VERA-Funktion für Skirmish-, LAN- und Online-Räume; Das Originalspiel hat keine solche Ansicht.

Im Dialogfeld „Karte generieren“ wechselt die Schaltfläche „Erweitert“ von „Einfach“ zu „Erweitert“ und dann zu „Extras“. In der erweiterten Ansicht werden jeweils sieben Schieberegler angezeigt. Eine eigene vertikale Bildlaufleiste (Pfeile oder Ziehen) scrollt die restlichen sechs in die Ansicht. Die Extras-Ansicht verfügt über Werkzeuge zum Teilen einer Karte und Auswahlmöglichkeiten, die die vom Generator erstellte Karte ergänzen. Jede Auswahl beginnt bei „Original“ oder „Aus“, und eine Karte mit allen davon ist dieselbe Karte wie zuvor. In einem Raum reisen die Extras des Gastgebers mit den Optionen der zufälligen Karte, und das Spiel jedes Spielers erstellt daraus die gleiche Karte.

Nachdem Sie eine Karte erstellt haben, klicken Sie auf **Speichern** und geben Sie ihr einen Namen. Um es später abzuspielen, öffnen Sie **Karte auswählen → Zufällige Karten**, wählen Sie den Namen aus und klicken Sie auf **Karte verwenden**. VERA behält neue Speicherungen in `Maps/Random Maps/`. Der Ordner unter „Karte auswählen“ listet auch die von früheren Versionen gespeicherten Seeds auf.

## Fortgeschritten – Slider erstellen <a id="advanced-building-sliders"></a>

Drei VERA-Schieberegler öffnen den erweiterten Bildlaufbereich nach den ursprünglichen sieben. Alle sind 0..100 und standardmäßig 0, wodurch das Verhalten des ursprünglichen Generators unverändert bleibt:

| Schieberegler | Was es tut |
|---|---|
| Tech-Gebäude | 0 behält die ursprüngliche zufällige Anzahl neutraler Technologiegebäude bei; höhere Sitzplätze mehr, bis zu 40. |
| Verfallene | Stellt neutrale, stromlose Kampfgebäude – Bauhof, Kaserne, Kampflabor und Kriegsfabrik – auf offenem Gelände abseits der Starts dar, entnommen aus den `[AI]` Baulisten der aktiven Regeln. |
| Schaden | Beschädigt zufällig jedes neutrale Gebäude auf der gesamten Karte. Höhere Werte zerstören mehr Gebäude und bewirken eine schlechtere Gesundheit für eine vom Krieg zerrissene Stadt. |

Wrackteile sind immer stromlos und beschädigt. Schäden betreffen technische Gebäude, Städte, Bauernhöfe und verlassene Gebäude gleichermaßen; Wo es sich mit dem Kriegsschaden-Extra überschneidet, gewinnt die schlechtere Gesundheit. Alle drei werden im `.SED` (`VeraTechBuildings`, `VeraDerelicts`, `VeraDamage`) gespeichert und fahren im Freigabecode; Ein Code aus der Zeit vor ihrer Existenz liest zurück, wobei alle drei auf 0 stehen.

Der Schieberegler „Tech-Gebäude“ behält die ursprünglichen Platzierungen des Startwerts bei und fügt Gebäude auf offenem Gelände zur gewünschten Gesamtzahl hinzu. Auf einer überfüllten Karte passen möglicherweise weniger. Wracks werden abgeschaltet; Tech-Gebäude und -Städte behalten ihre gewohnte Energie.

## Fortgeschritten – neutrale Fußschieber <a id="advanced-neutral-foot-sliders"></a>

Drei weitere VERA-Schieberegler folgen den Gebäudeschiebereglern im erweiterten Bildlaufbereich. Alle sind 0..100 und der Standardwert ist 0, was nichts hinzufügt. Jeder verteilt fußgroße Einheiten über freies, offenes Gelände – und für die Typen, die laut Regeln nur auf Wasser stehen, über offenes Meer – weg von den Starts, auf dem **Neutral**-Haus, von einem zufälligen eigenen Fluss. Objekte teilen sich den verfügbaren Platz. Der Samen behält sein Terrain, Erz und beginnt.

| Schieberegler | Was es tut |
|---|---|
| Zivilisten | Fügt zivile Infanterie und zivile Fahrzeuge (`Civilian=yes` oder ein `TechLevel=-1` Fahrzeug hinzu, das nicht im Mehrspielermodus starten kann – die Busse, Taxis und Lastwagen, die eine Stadt bereits nutzt). 0 behält nur den ursprünglichen Fußgängerverkehr der Stadt bei. |
| Tiere | Verstreut die `Name=Animal …` Einheiten der Regel: Kühe, Bären, Affen, Kamele und die Dinosaurier. Arten, die nur im Wasser leben, wie der Bront (`MovementZone=Water`), gehen ins Meer. |
| Neutrale Verteidiger | Lässt vom Spieler baubare Einheiten neutral und feindselig zurück – die Infanterie, Panzer und die Marine, die ein Mensch bauen könnte (E1, GI, die Panzer, Zerstörer, U-Boote, …). Gut für bewachte Ruinen, umherziehende Patrouillen und ein umkämpftes Meer. |

Für die neutralen Verteidiger wird ein Typ von `TechLevel>=0` ausgewählt, ein Besitzer, eine Bauvoraussetzung und eine Waffe; Die Unterstützungs- und Transporttypen, die ein Spieler bauen kann, werden weggelassen (die Bergleute, der Ingenieur, der Spion, das MCV), ebenso wie die Hubschrauber, die einen Flugplatz benötigen. `AllowedToStartInMultiplayer` ist bewusst nicht der Test: Die Einzelhandelsregeln markieren dort 138 Typen `no` – jedes Marineschiff, den Guardian GI und die schwereren Verwandten der Panzer darunter – was den Schieberegler früher auf sechs Basis-Infanterie- und Panzertypen beschränkte. Marinerümpfe und andere Nur-Wasser-Rümpfe fahren auf dem Wasser, sodass ein erhöhter Schieber sowohl das Meer als auch das Land bemannt.

Die Typen werden aus den Regeln gelesen und nie fest codiert, sodass ein Mod seine eigenen Zivilisten, Tiere und baubaren Einheiten kostenlos erhält: Es können nur Typen erscheinen, die der Mod definiert. Infanterie behält ihre Infanteriekategorie und Fahrzeuge ihre Fahrzeugkategorie, genau so, wie sie im Typenregister des Spiels angegeben sind. Diese Schieberegler werden als `VeraCivilians`, `VeraAnimals` und `VeraWild` (0..100, nur geschrieben, wenn über 0) gespeichert und im Freigabecode gespeichert. Ein Code aus der Zeit vor ihrer Existenz liest zurück, wobei alle drei auf 0 stehen.

## Werkzeuge <a id="tools"></a>

- **Freigabecode:** kopiert einen Kurzcode der Optionen. Ein Freund, der es nutzt, erhält die gleiche Karte.
- **Verwenden Sie einen Code:** liest einen Code aus der Zwischenablage und erstellt diese Karte sofort.
- **Vorherige Karte:** geht zurück zur Karte, die vor dieser erstellt wurde.
- **Meine Voreinstellung:** behält die Optionen als eine von bis zu fünf eigenen Voreinstellungen bei, die dann über die Schaltfläche „Voreinstellungen“ angeboten werden.

## Auswahlmöglichkeiten <a id="choices"></a>

| Zeile | Werte | Was es tut |
|---|---|---|
| Erzfelder | Original, 1 bis 9 | Zeichnet andere Erzfelder auf demselben Land. |
| Städte | Original, 1 bis 9 | Zieht andere Städte auf demselben Land (mit Gebäuden über 0). |
| Basisraum | Aus, Ein | Löscht die Bäume rund um jede Basis und bevorzugt Karten, deren engste Basis mehr Platz bietet. |
| Zugang zum Meer | Aus, Ein | Bevorzugt Karten, auf denen jede Basis ungefähr das gleiche Wasser in der Nähe hat. |
| Faire Derricks | Aus, Ein | Gibt jeder Basis ein Technologiegebäude in der gleichen Entfernung: einen Ölbohrturm, es sei denn, `FairTech=` nennt ein anderes. |
| Edelsteine ​​in der Mitte | Aus, Klein, Groß | Legt ein Edelsteinfeld in die Mitte der Karte. |
| Straßen | Aus, Ein | Baut eine Straße von jeder Basis bis zur Mitte der Karte. |
| Stimmung | Original, Goldene Stunde, Rote Abenddämmerung, Mondlicht, Bewölkt, Giftiger Dunst | Beleuchtet die Karte in einer Stimmung statt im Licht ihrer Tageszeit. |
| Kriegsschäden | Aus, etwas, schwer | Stadt- und Wirtschaftsgebäude werden beschädigt. Technikgebäude bleiben intakt. |
| Landschaft | Aus, einige, viele | Verstreut Gehöfte über offenes Land, entfernt von den Stützpunkten. |
| Wahrzeichen | Aus, Ein | In der Mitte der Karte steht ein Denkmal. |
| Stadtzäune | Aus, Ein | Säumt die Seiten von Stadtgebäuden mit Zäunen; Die Straßen bleiben offen. |

Base Room und Sea Access suchen die Samen auf die Art und Weise, wie Fair Starts es tut. Die anderen Auswahlmöglichkeiten laufen, nachdem der Generator fertig ist, jeweils aus einem eigenen Zufallsstrom, sodass sie nie das verschieben, was der Startwert erzeugt hat.

## Für Modder <a id="for-modders"></a>

Ein Mod kann ändern, wo die Extras platziert sind und wie die Stimmungen eine Karte beleuchten, und zwar in einem `[Extras]` Abschnitt seines eigenen `RMGMD.INI`: einer Kopie der Spieldatei, die diese dann ersetzt (siehe [modding](modding.md)). Die eigene Kopie des Spiels hat kein `[Extras]`, daher gelten die folgenden Standardeinstellungen:

```ini
[Extras]
Farms=CAFARM01,CAFRMA,CABARN02,CATS01,CAFARM02,CAFRMB,CAWT01
Landmarks=CAWSH12,CAPARS11,CAEURO05,CASTL04,CAWASH19,CAWASH14,CAWASH15,CAMEX01
FairTech=CAOILD          ; one of [AI] NeutralTechBuildings=
; Derelicts defaults to the Rules' [AI] BuildConst, BuildBarracks, BuildTech
; and BuildWeapons lists. Set it here to override that derivation.
FarmFence=CAFNCW         ; an overlay
TownFence=CAFNCB         ; an overlay
GoldenHour=90,125,98,55  ; ambient light, red, green, blue, in percent
RedDusk=62,135,70,55
Moonlight=52,55,85,130
Overcast=68,88,92,98
ToxicHaze=70,80,120,60
```

- Listen werden durch Kommas getrennt und die Leerzeichen um einen Namen werden gelöscht.
- Ein Gebäude wird nur dort verwendet, wo es durch die Regeln definiert ist und seine Kunst auf dem Schauplatz der Karte vorhanden ist.
- Die `Farms=` Gebäude von mehr als einer Zelle sind die Bauernhäuser, um die herum ein Bauernhof gebaut ist; der Rest steht neben ihnen.
- `Derelicts=` sind die Gebäude, auf denen der Derelicts-Schieberegler steht. Fehlen sie, werden sie aus den Listen `[AI] BuildConst=`, `BuildBarracks=`, `BuildTech=` und `BuildWeapons=` der aktiven Regeln abgeleitet, sodass auch die eigenen Gebäude eines Mods bestehen bleiben. Wenn Sie es festlegen, wird die Ableitung außer Kraft gesetzt. Ein Gebäude wird nur dort genutzt, wo die Regeln es definieren und seine Theaterkunst vorhanden ist. Die abgeleitete Liste lässt absichtlich Folgendes weg:

  - Kraftwerke – das Spiel verfügt bereits über das Tech-Kraftwerk, daher ist ein stillgelegtes Kraftwerk überflüssig.
  - Radartürme – Strom aus einer stillgelegten Anlage würde ein Radar und auch den Eiffelturm versorgen, und ein angetriebener Eiffelturm greift jeden auf der Karte an. Keine verfallene Anlage, kein solches Problem.
  - Erzraffinerien – Yuris Raffinerie schießt auf alles, was in ihre Nähe kommt, was ein neutrales Gebäude nicht tun sollte.
  - Die Marinewerft und der Schleifer – eine Werft auf offenem Gelände sieht falsch aus, und ein Schleifer ist kein Kampfgebäude.
- Eine Stimmung besteht aus vier ganzen Zahlen, in den Prozentangaben geben `[General] TemperateAmbientLight=` und `TemperateAmbientRed=`, `TemperateAmbientGreen=` und `TemperateAmbientBlue=` eine Tageszeit an. Eine Stimmung mit weniger Zahlen behält ihre Standardeinstellung. Das ebene Licht bleibt die Tageszeit.

## Gespeicherte Karten und Codes <a id="saved-maps-and-codes"></a>

Eine gespeicherte Zufallszuordnung (`.SED`) behält jede Auswahl, die nicht ausgeschaltet ist, als eigenen Schlüssel in `[RandomMap]`: `VeraOreVariant=`, `VeraTownVariant=`, `VeraMood=`, `VeraRuins=`, `VeraCountryside=`, `VeraLandmark=`, `VeraFences=`, `VeraCentreGems=`, `VeraFairTech=`, `VeraRoads=`, `VeraBaseRoom=` und `VeraSeaAccess=`, jeweils eine Zahl ab 1. Die sechs erweiterten Schieberegler speichern als `VeraTechBuildings=`, `VeraDerelicts=`, `VeraDamage=`, `VeraCivilians=`, `VeraAnimals=` und `VeraWild=`, jeweils 0..100 und werden nur geschrieben, wenn sie über 0 liegen.

Ein Freigabecode ist `VR1-` und dann Gruppen von fünf Zeichen. Es enthält die VERA20k-Version, die es erstellt hat, jede Option, den Startwert und die Extras und endet mit einer Prüfung, sodass ein falsch eingegebener Code abgelehnt wird. Die Beschreibung der Karte wird weggelassen. Buchstaben können in beiden Fällen lauten und `I`, `L` und `O` als `1`, `1` und `0` gelesen werden. Ein Code aus einer anderen VERA20k-Version liest sich immer noch, aber der Dialog warnt davor, dass die Karte abweichen kann, da der Generator einer anderen Version eine andere Karte aus denselben Optionen erstellen kann. Neue Codes mit sechs Schiebereglern markieren explizit die Bevölkerungsfelder. Codes von vor dem Laden der Schieberegler, wobei alle sechs auf Null stehen. In einem frühen Entwicklungs-Build wurde die Flagge mit drei Schiebereglern für sechs Werte verwendet. Wenn die gleichen Bytes in beide Formate passen, liest VERA das ursprüngliche Drei-Slider-Layout.

## Code <a id="code"></a>

- `src/map/rmg/extras.rs`: die Auswahlmöglichkeiten und `[Extras]`.
- `src/map/rmg/embellish.rs`: Was die Auswahlmöglichkeiten, der Derelicts-Schieberegler und die drei Neutralfuß-Schieberegler einer Karte hinzufügen.
- `src/map/rmg/tech_catalog.rs`: Löst die Zivilisten, Tiere und baubaren Einheiten des Mods aus den Regeln in den Katalog auf, aus dem die Spawn-Schieberegler stammen.
- `src/map/rmg/build.rs` (`war_damage`, `apply_derelicts_and_damage`) und `src/map/rmg/settings.rs` (Stimmungen).
- `src/map/rmg/phases/tech_buildings.rs`: Original-Tech-Plätze. Der Schieberegler „Tech Buildings“ fügt sie in `embellish.rs` hinzu.
- `src/map/rmg/options.rs`: `.SED` Schlüssel und Freigabecodes.
- `src/ui/skirmish_shell/layout.rs` und `state/random_map_setup.rs`: die erweiterten Zeilen und ihre Bildlaufleiste.
- `src/ui/skirmish_shell/state/random_map_extras.rs`: die Extras-Ansicht.
- `src/app/os_clipboard.rs`: die Zwischenablage.
