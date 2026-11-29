---
layout: default
title: "Schnittstellenlayout (`veraui.ini`)"
lang: de
---

# Schnittstellenlayout (`veraui.ini`) <a id="interface-layout-c0"></a>

[English](../interface-layout.md) · [简体中文](../zh-CN/interface-layout.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Mod kann den Spielbildschirm mit einer Datei namens `veraui.ini` gestalten: Platzieren Sie die Seitenleiste an einem beliebigen Rand des Bildschirms, platzieren Sie der Befehlsleiste oben oder lassen Sie sie weg, verschieben Sie die Teile der Seitenleiste, lassen Sie Teile weg, ändern Sie, wie viele Spalten mit Build-Bildern sie hat und wie groß sie ist, platzieren Sie die Nachrichten, die Timer, das Banner und die Tooltips und fügen Sie eigene Schaltflächen und Texte hinzu. Ohne die Datei sieht das Spiel genauso aus wie das Original.

Ein Spieler kann auch [drag the parts in the game](#a-players-own-layout) und dort behalten, wo er sie platziert hat, über dem Layout eines beliebigen Mods.

## Wohin die Datei geht <a id="where-the-file-goes"></a>

Fügen Sie `veraui.ini` in Ihr [mod's folder](modding.md#the-mods-folder) ein, neben die anderen Dateien oder in das `expandmdNN.mix` des Mods. Ein `veraui.ini` im [game folder](modding.md#the-game-folder) funktioniert auch, mit jedem Mod und ohne; Die eigene Datei des Mods gewinnt. Starten Sie das Spiel neu, nachdem Sie es geändert haben.

Die Datei ändert nur das, was Sie sehen. Online-Spieler benötigen nicht dieselbe Datei und es handelt sich nicht um eine der Dateien, mit denen ein Spiel verglichen wird. In einem Archiv verpackt, ist es Teil dieses Archivs, das bei einem Match wie jede andere Datei im Ordner eines Mods verglichen wird.

Ein älterer VERA20k liest die Datei nicht oder überspringt die Tasten, die er nicht kennt, und teilt dies dem Player mit. Wenn Ihr Mod ein Layout benötigt, geben Sie dies mit `Needs=` im [`mod.ini`](modding.md#modini) des Mods an.

Jedes Layout beginnt mit der Originalschnittstelle, die selbst ein in das Spiel integriertes `veraui.ini` ist: [`src/ui/veraui_default.ini`](../src/ui/veraui_default.ini). Es listet jeden Teil des Spielbildschirms mit Art, Ort, Bildern und Befehlen auf. Sein `GDI`-Layout ist die Schnittstelle der Alliierten, sein `Nod`-Layout das von den Sowjets und Juri verwendete, geschrieben als das, was es auf `GDI` ändert. Jeder Wert dort ist der Originalwert, der von Ihrer Datei überschrieben wird.

[`docs/examples/veraui.ini`](examples/veraui.ini) ist ein Beispiel, das Sie kopieren können. Es gibt drei Layouts, alle mit den Originalbildern:

- Die Verbündeten erhalten einen gespiegelten Bildschirm: die Seitenleiste links, der Befehlsleiste oben, Reparatur getauscht mit Verkaufen, Diplomatie mit Optionen und die Registerkarten von rechts nach links.
- Die Sowjets erhalten die Seitenleiste am unteren Bildschirmrand mit nebeneinander liegenden Feldern und den beiden eigenen Schaltflächen des Layouts, der Spieluhr und einem zweiten Raster mit Aufbaubildern, das immer die Infanterie zeigt.
- Yuri erhält eine breitere Seitenleiste mit drei Spalten mit Build-Bildern und ohne Schaltflächen oben, weshalb breitere eigene Bilder erforderlich sind, um fertig auszusehen. Seine Timer befinden sich oben rechts auf dem Schlachtfeld und seine Tooltips bleiben in einer Ecke des Bildschirms.

## Ein kleines Beispiel <a id="a-small-example"></a>

```ini
[Layouts]
GDI=Mine

[Mine.Radar]
Y=52

[Mine.Repair]
X=33
```

Dadurch wird das Radar der Alliierten um 4 Pixel nach unten verschoben und die Schaltfläche „Reparieren“ dorthin verschoben, wo die Sowjets sie haben. Alles andere bleibt wie es war.

## Aktualisieren eines älteren Layouts <a id="updating-an-older-layout"></a>

Das Spiel liest vorhandene Dateien, ohne sie zu konvertieren. Wenn Ihr Mod oder Ihre handbearbeitete Player-Datei die älteren Tasten verwendet, aktualisieren Sie die Abschnitte unter ihrem vorhandenen Layoutnamen. Die Beispiele hier verwenden `Mine`.

| In der älteren Datei | Was soll ich jetzt schreiben |
| --- | --- |
| `[Mine] Version=1` | Entfernen Sie `Version`. Um eine Spielversion für Ihren Mod zu benötigen, verwenden Sie `Needs=` in `mod.ini`. |
| `[Mine] Parts=Field,Side` | Verschieben Sie `Parts=Field,Side` nach `[Mine.Screen]`, um der Befehlsleiste ausgeblendet zu halten. |
| `[Mine.Radar] MapX`, `MapY`, `MapWidth`, `MapHeight` | Verschieben Sie diese Werte nach `X`, `Y`, `Width`, `Height` in `[Mine.Minimap]`. Behalten Sie die eigenen `X` und `Y` des Radarrahmens in `[Mine.Radar]` bei. |
| `[Mine.Tabs] Step` | Behalten Sie `X` und `Y` der Registerkartengruppe bei. Setzen Sie `X` in `Mine.Buildings`, `Mine.Defenses`, `Mine.Infantry` und `Mine.Vehicles` auf 0, einen Schritt, zwei Schritte und drei Schritte. Für `Step=-29` sind diese Werte `0`, `-29`, `-58` und `-87`. |
| `[Mine.Cameos] ScrollX`, `ScrollY`, `ScrollStep` | Setzen Sie in `[Mine.ScrollDown]` `X` auf `ScrollX`. Setzen Sie in `[Mine.ScrollUp]` `X` auf `ScrollX + ScrollStep`. Stellen Sie `Y` beider Tasten auf `ScrollY` ein. Die alten Standardwerte waren `ScrollX=39`, `ScrollY=7` und eine Schrittweite von 46 für alliierte Stellungen bzw. 45 für sowjetische und Juri-Stellungen. |
| `[Mine.Field] Parts` | Nehmen Sie `Tooltip` in eine explizite Liste auf. Für das frühere `Parts=None` verwenden Sie `Parts=Tooltip`. |
| Eine hinzugefügte Schaltfläche mit `Label=Stop` | Verwenden Sie `Label=GUI:Stop`, um das übersetzte Wort anzuzeigen. Ein Literal `Stop` ohne passenden String-Tabelleneintrag wird als `MISSING:'Stop'` angezeigt. |

Wenn Sie `Type` auf die Originalteile geschrieben haben, können Sie es weglassen und deren Typen übernehmen. Wenn ein von Ihnen hinzugefügtes Teil denselben Namen wie ein neu integriertes Teil hat, z. B. `Minimap` oder `Vehicles`, benennen Sie es sowohl in seinem Abschnitt als auch in der `Parts`-Liste seines übergeordneten Teils um.

Mit dem alten Befehl **Layout bearbeiten** gespeicherte Positionen lauten bereits `X` und `Y` unter dem Namen des Teils, zum Beispiel `[OwnGDI.Radar]`. Sie gelten weiterhin, wenn das Layout und das Teil ihre Namen behalten. Wenn ein Mod umbenannt wird, aktualisieren Sie diesen Abschnitt in Ihrer Player-Datei oder ziehen Sie den Teil erneut und speichern Sie ihn.

## Welche Seite bekommt welches Layout? <a id="which-side-gets-which-layout"></a>

`[Layouts]` hat eine Zeile für jede Seite: den Namen der Seite und dann den Namen, den Sie dem Layout geben.

```ini
[Layouts]
GDI=Mine
Nod=Mine
Default=Plain
```

- Nebennamen sind diejenigen unter `[Sides]` in `rulesmd.ini`. Im Originalspiel sind `GDI` die Alliierten, `Nod` die Sowjets und `ThirdSide` Yuri.
- `Default=` steht für jede Seite, die keine eigene Linie hat.
- Eine Seite ohne Linie und ohne `Default=` behält die ursprüngliche Schnittstelle bei.
- Mehrere Seiten können ein Layout verwenden.

## Ein Layout <a id="a-layout"></a>

Ein Layout ist ein Baum aus Teilen. Jeder Teil hat einen Abschnitt, der nach dem Layout und dem Teil benannt ist, mit einem Punkt dazwischen: `[Mine.Radar]`. Seine Schlüssel sind die Eigenschaften des Teils:

| Schlüssel | Bedeutung |
| --- | --- |
| `Type` | Die Art von Teil. Es entscheidet, welche anderen Schlüssel das Teil hat |
| `Parts` | Die darin enthaltenen Teile in der Befehl, in der sie gezeichnet werden |
| `X`, `Y` | Wo es in dem Teil sitzt, in dem es sich befindet |
| `Art`, `Frames`, `Palette`, `Color` | Seine Bilder und Farben. Siehe [Pictures and colours](#pictures-and-colours) |

Ein Layout beginnt als ursprüngliche Schnittstelle der Seite, die es verwendet. Sie schreiben nur das, was Sie ändern: Ein Schlüssel, den Sie schreiben, ersetzt diesen einen Schlüssel des Teils, und jeder andere Schlüssel bleibt erhalten.

Alle Zahlen sind Pixel der ursprünglichen Seitenleiste, die 168 breit ist. Die Option „Seitenleistengröße“ im Spiel vergrößert die gesamte Benutzeroberfläche, einschließlich Ihres Layouts.

### Ausgehend von einem anderen Layout oder Teil <a id="starting-from-another-layout-or-part"></a>

Der eigene Abschnitt des Layouts, `[Mine]`, enthält einen Schlüssel, `Base=`: das Layout, von dem aus es beginnt.

```ini
[Layouts]
GDI=Left
Nod=LeftLow

[Left.Side]
Hold=Left

[Left.Bar]
Hold=Top

[LeftLow]
Base=Left

[LeftLow.Radar]
Y=60
```

`LeftLow` ist `Left` mit dem Radar 12 Pixel tiefer. Ein Layout ohne `Base=` beginnt mit der ursprünglichen Schnittstelle der Seite, die es verwendet: `GDI` für die Alliierten, `Nod` für die Sowjets und Juri. Sie können diese beiden auch als `Base=` bezeichnen.

Ein Teil kann auch `Base=` haben: den Namen eines anderen Teils des Layouts. Jeder Schlüssel, den das Teil nicht schreibt, stammt von diesem Teil. Die Registerkarten und Schaltflächen des Originals verwenden es, daher ist `Options` `Diplomacy` mit eigenem Ort, Bild und Befehl.

### Eigene Bilder einer Seite <a id="a-sides-own-pictures"></a>

Ein Schlüssel mit `@` und den Bildern einer Seite nach ihrem Namen gilt nur für diese Seite: `Art@Yuri=radary.shp` ist der Radarrahmen für Yuri. Die drei sind `Allied`, `Soviet` und `Yuri`; ein Schlüssel ohne `@` gilt für jede Seite, die keine eigene Zeile hat.

### Bilder und Farben <a id="pictures-and-colours"></a>

Ein Originalteil trägt in der SHP-Datei seinen Bildschlüsselnamen. `Art=` ist das eigene Bild des Teils. Die Baubilder enthalten vier weitere: `RowArt=` hinter jeder Reihe, `EmptyRowArt=` hinter einer Reihe, in der es nichts zu bauen gibt, `EndArt=` unter der letzten Reihe und `FootArt=` darunter. Schreiben Sie stattdessen einen Schlüssel, um Ihre eigene Datei zu zeichnen:

```ini
[Layouts]
Default=Mine

[Mine.Repair]
Art=myrepair.shp

[Mine.Radar]
Art@Soviet=myradar.shp
Palette@Soviet=myradar.pal
```

- Die Datei kann lose im Spiel- oder Mod-Ordner oder in einem MIX liegen.
- Ein Bild wird mit der Palette der Seitenleiste gezeichnet (`sidebar.pal`). Ein Teil mit `Palette=` wird wie beim Radar mit dieser Palette gezeichnet.
- `Frames=` benennt die Frames, die das Teil verwendet, der Reihe nach. Die ursprüngliche Reparaturschaltfläche hat `Idle,On,Disabled,Flash,FlashOn`: Ihre Datei benötigt diese fünf. Ein Frame, der in der Datei fehlt, zeichnet Frame 0 oder nichts.
- Eine Datei, die das Spiel nicht finden kann, hinterlässt das Originalbild. Das Protokoll des Spiels nennt es.
- Ein Schlüssel, den die integrierte Datei für eine Seite schreibt, gilt für diese Seite über Ihrer ohne `@`. Das Radar ist `Art@Yuri=radary.shp` für Yuri, also schreiben Sie `Art@Yuri=`, um Yuris Radar zu ändern.
- Die Seitenleiste jeder Seite enthält Bilder des Seitenlayouts. Sie werden mit dem Match aus der Mod-Datei geladen: Die eigene Datei eines Spielers kann sie nicht ändern.

Farben haben Namen. Die integrierte Datei benennt die Textfarbe der Seite:

```ini
[Colors]
SideText=164,210,255
SideText@Soviet=255,255,0
SideText@Yuri=255,255,0
```

Ein Abschnitt `[Colors]` in Ihrer Datei ändert diese und fügt Ihre eigenen Namen hinzu. Eine Farbe ist `r,g,b` oder `r,g,b,a`, jeweils von 0 bis 255, und `@` mit einer Seite gilt nur für diese Seite. Der Farbschlüssel eines Teils benennt eine Farbe oder schreibt `r,g,b` selbst:

| Teil | Schlüssel | Was es färbt |
| --- | --- | --- |
| `Money` | `Color` | Das Geld, der Rahmen des Kartenbildes und der über dem Schlachtfeld hinzugefügte Text |
| `Cameos` | `LabelColor` | Die Beschriftungen der Build-Bilder und der Rahmen des Bildes unter der Maus sowie die Schaltflächen und der zur Seitenleiste hinzugefügte Text |

Beide sind `SideText` in der integrierten Datei, daher ändert sich durch Ändern von `SideText` beides:

```ini
[Colors]
SideText@Soviet=255,96,64

[Mine.Cameos]
LabelColor=255,255,255
```

### Knöpfe und das Geld <a id="buttons-and-the-money"></a>

Eine Originaltaste kann einen anderen Befehl geben: `Command=` auf `Diplomacy`, `Options`, `Repair`, `Sell`, `ScrollDown` oder `ScrollUp` nimmt einen beliebigen Namen von [Commands](#commands) an. Ein Klick gibt dann diesen Befehl anstelle des Befehls der Schaltfläche aus; Das Bild und die Art und Weise, wie es angezeigt wird, bleiben unverändert.

```ini
[Mine.Repair]
Command=StopObject
```

Die Geldzahl kann einen anderen Wert aufweisen und an einer anderen Stelle auf ihrem Schild stehen:

| Schlüssel | Bedeutung | Original |
| --- | --- | --- |
| `Value` | Was es zeigt: eines von [Values](#values) | `Credits`. Ein Beobachter zeigt, wie lange das Spiel schon läuft |
| `Align` | `Left`, `Center` oder `Right` auf dem Teller | `Center` |

Beide Schlüssel haben `@` und eine Seite, wie auf den Bildern. Ein Befehl oder ein Wert, den das Spiel nicht hat, behält das Original bei.

## Der Bildschirm <a id="the-screen"></a>

Der Bildschirm besteht aus drei großen Teilen:

| Teil | Was es ist |
| --- | --- |
| `Field` | Das Schlachtfeld |
| `Side` | Die Seitenleiste |
| `Bar` | Der Befehlsleiste: die Reihe von Schaltflächen am unteren Rand des Originalbildschirms |

Die Seitenleiste nimmt zuerst ihren Bildschirmrand ein. Der Befehlsleiste übernimmt den oberen bzw. unteren Teil des Rests und das Schlachtfeld übernimmt den Rest.

| Teil | Schlüssel | Bedeutung | Original |
| --- | --- | --- | --- |
| `Side` | `Hold` | Die Kante, auf der sich die Seitenleiste befindet: `Left`, `Right`, `Top` oder `Bottom` | `Right` |
| `Side` | `Width` | Wie breit eine Seitenleiste links oder rechts ist. 16 oder mehr | 168 |
| `Side` | `Height` | Wie hoch eine Seitenleiste oben oder unten ist? 16 oder mehr | 168 |
| `Side` | `Float` | `yes` legt die Seitenleiste über das Schlachtfeld: Das Schlachtfeld und der Befehlsleiste nutzen dann den gesamten Bildschirm darunter | `no` |
| `Bar` | `Hold` | Die Kante, auf der sich der Befehlsleiste befindet: `Top` oder `Bottom` | `Bottom` |

Dadurch wird die Seitenleiste links und der Befehlsleiste oben angezeigt:

```ini
[Mine.Side]
Hold=Left

[Mine.Bar]
Hold=Top
```

Der Bildschirm selbst ist das Teil `Screen`. Ein Bildschirm ohne Befehlsleiste lässt es aus `Screen`s `Parts=` aus:

```ini
[Mine.Screen]
Parts=Field,Side
```

Die Tasten sind dann weg, aber ihre Hotkeys funktionieren immer noch. `Field` und `Side` dürfen noch nicht weggelassen werden.

### Eine Seitenleiste oben oder unten <a id="a-sidebar-on-the-top-or-the-bottom"></a>

Links oder rechts ist die Seitenleiste so hoch wie der Bildschirm und `Width` breit. Oben oder unten ist es so breit wie der Bildschirm und `Height` hoch.

Seine Teile ordnen sich nicht von selbst neu. Jedes sitzt immer noch dort, wo es `X` und `Y` sagt, gemessen von der oberen linken Ecke der Seitenleiste, sodass eine Seitenleiste am unteren Rand neue Plätze für die Teile benötigt, die darunter hängen würden:

```ini
[Mine.Side]
Hold=Bottom
Height=160

[Mine.Middle]
X=168
Y=0

[Mine.Cameos]
X=336
Y=0

[Mine.Power]
X=336
Y=0
```

Das Geld, die oberen Tasten und das Radar bleiben in den ersten 168 Pixeln. Das Panel mit „Reparieren“, „Verkaufen“ und den Registerkarten bewegt sich daneben, und die Baubilder daneben. Die Seitenleiste zeigt so viele Zeilen mit Baubildern, wie in ihre Höhe passen: hier zwei.

Wo kein Teil gezeichnet wird, ist die Seitenleiste schwarz. Größere Bilder von Ihnen füllen es aus.

## Die Teile und wo sie sitzen <a id="the-parts-and-where-they-sit"></a>

`X` und `Y` geben an, wo sich die obere linke Ecke eines Teils befindet, gemessen von der oberen linken Ecke des Teils, in dem es sich befindet. Wenn Sie ein Teil verschieben, bewegen sich die darin enthaltenen Teile mit.

| Teil | Was es ist | Innen | Original `X`, `Y` (Alliierte) | Original `X`, `Y` (Sowjetisch, Juri) |
| --- | --- | --- | --- | --- |
| `Credits` | Das Schild hinter dem Geld (`credits.shp`) | `Side` | 0, 0 | 0, 0 |
| `Money` | Die Geldzahl. Sein `X` wird von der Mitte der Platte aus gemessen | `Credits` | 0, 2 | 0, 2 |
| `Top` | Der Streifen hinter den beiden oberen Knöpfen (`top.shp`) | `Side` | 0, 16 | 0, 16 |
| `Diplomacy` | Der Diplomatie-Button (`diplobtn.shp`) | `Top` | 11, 4 | 14, 5 |
| `Options` | Die Optionsschaltfläche (`optbtn.shp`) | `Top` | 83, 4 | 86, 5 |
| `Radar` | Der Rahmen des Radars (`radar.shp`) | `Side` | 0, 48 | 0, 48 |
| `Minimap` | Das Kartenbild im Rahmen | `Radar` | 16, 1 | 16, 1 |
| `Middle` | Das Panel hinter „Reparieren“, „Verkaufen“ und den Registerkarten (`side1.shp`) | `Side` | 0, 158 | 0, 158 |
| `Repair` | Der Reparaturknopf (`repair.shp`) | `Middle` | 20, 8 | 33, 7 |
| `Sell` | Der Verkauf-Button (`sell.shp`) | `Middle` | 84, 8 | 85, 7 |
| `Tabs` | Die vier Tabulatorschaltflächen | `Middle` | 26, 39 | 20, 39 |
| `Buildings`, `Defenses`, `Infantry`, `Vehicles` | Jeweils eine Tab-Schaltfläche (`tab00.shp` bis `tab03.shp`) | `Tabs` | 0, 29, 58, 87 quer, 0 runter | 0, 32, 64, 96 quer, 0 unten |
| `Cameos` | Die Baubilder, die Reihen dahinter (`side2.shp`) und das Teil darunter (`side3.shp`) | `Side` | 0, 227 | 0, 227 |
| `ScrollDown`, `ScrollUp` | Die beiden Bildlaufschaltflächen (`r-dn.shp`, `r-up.shp`), gemessen vom unteren Ende der letzten Zeile | `Cameos` | 39, 7 und 85, 7 | 39, 7 und 84, 7 |
| `Power` | Der Powerriegel. Es ist so hoch wie die Reihen der Baubilder | `Side` | 5, 227 | 0, 227 |

`Side` ist die Seitenleiste selbst.

Einige Teile haben mehr Tasten:

| Teil | Schlüssel | Bedeutung | Alliierte | Sowjet, Juri |
| --- | --- | --- | --- | --- |
| `Minimap` | `Width`, `Height` | Die Größe des Kartenbildes | 140, 108 | 140, 108 |
| `Cameos` | `Columns` | Wie viele Build-Bilder befinden sich in einer Reihe? 1 bis 8 | 2 | 2 |
| `Cameos` | `CellWidth`, `CellHeight` | Die Größe eines Build-Bildes | 60, 48 | 60, 48 |
| `Cameos` | `CellX`, `CellY` | Wo sich das erste Baubild befindet, gemessen von der oberen linken Ecke des Teils | 22, 1 | 22, 1 |
| `Cameos` | `ColumnWidth` | Vom linken Rand einer Spalte zum linken Rand der nächsten | 63 | 64 |
| `Cameos` | `RowHeight` | Vom oberen Ende einer Reihe zum oberen Ende der nächsten. Es entscheidet auch, wie viele Zeilen in die Seitenleiste passen. 16 oder mehr | 50 | 50 |
| `Cameos` | `Footer` | Die unter der letzten Zeile freigehaltene Höhe für die Scroll-Buttons | 33 | 25 |
| `Power` | `Step` | Die Höhe eines Stücks der Stange | 3 | 3 |

Jede Registerkarte und jede Bildlaufschaltfläche befindet sich dort, wo ihr eigenes `X` und `Y` steht. Dadurch werden die Tabs von rechts nach links durchlaufen:

```ini
[Mine.Buildings]
X=87

[Mine.Defenses]
X=58

[Mine.Infantry]
X=29

[Mine.Vehicles]
X=0
```

Größen, die aus Ihren Bildern stammen:

- Eine Schaltfläche oder ein Tab ist so groß wie sein Bild.
- Die Reihen hinter den Baubildern wiederholen sich auf der Höhe von `side2.shp`. Wenn Ihr Bild nicht 50 hoch ist, geben Sie `RowHeight` die gleiche Höhe ein.
- Ein Bild wird niemals gestreckt. Eine breitere Seitenleiste oder mehr Spalten benötigen breitere eigene Bilder dahinter.

## Teile weglassen <a id="leaving-parts-out"></a>

`Parts=` auf einem Teil, der andere Teile enthält, gibt an, welches davon es hat. Ein Teil, das nicht in der Liste enthalten ist, wird nicht gezeichnet und erfordert keine Klicks, und die darin enthaltenen Teile werden ebenfalls angezeigt. Die Originallisten sind:

```ini
[Mine.Side]
Parts=Credits,Top,Radar,Middle,Cameos,Power

[Mine.Credits]
Parts=Money

[Mine.Top]
Parts=Diplomacy,Options

[Mine.Middle]
Parts=Repair,Sell,Tabs
```

Dieses Layout hat keinen oberen Streifen und keine Schaltfläche „Verkaufen“:

```ini
[Mine.Side]
Parts=Credits,Radar,Middle,Cameos,Power

[Mine.Middle]
Parts=Repair,Tabs
```

- Der Befehl entspricht der Befehl, in der sie gezeichnet werden: Wo sich zwei Panels überlappen, liegt das spätere oben. Schaltflächen und Registerkarten befinden sich immer vor den Bedienfeldern.
- `Parts=None` behält einen Teil, leert ihn aber: `[Mine.Top]` mit `Parts=None` zeichnet den Streifen ohne seine Knöpfe.
- Eine Liste kann nur die Teile benennen, die im Original enthalten sind. `Sell` kann noch nicht von `Middle` zu `Top` wechseln.
- Wenn Sie einen Teil weglassen, wird er lediglich vom Bildschirm entfernt. Die Hotkeys für „Reparieren“, „Verkaufen“, die Registerkarten und Optionen funktionieren weiterhin und das Radar schaltet sich weiterhin mit seinen Tönen ein und aus.

## Auf dem Schlachtfeld <a id="on-the-battlefield"></a>

Das Schlachtfeld enthält vier eigene Teile:

| Teil | Was es ist | Wo es sitzt |
| --- | --- | --- |
| `Messages` | Die Textzeilen oben links: Chat-, EVA- und Missionstext | Beginnt in der oberen linken Ecke des Felds. Die Linien sind so breit wie die Box |
| `Timers` | Die Superwaffe und Missionstimer | Lässt sich von der unteren rechten Ecke der Box aus stapeln |
| `Banner` | Das Bild oder der Text, der besagt, dass Sie gewonnen oder verloren haben | In der Mitte seiner Box |
| `Powers` | [Phobos](phobos.md)'-Spalte mit Superwaffen-Schaltflächen, wenn ein Mod sie aktiviert | Am linken Rand des Schlachtfeldes |

`Messages`, `Timers` und `Banner` haben jeweils eine Kiste auf dem Schlachtfeld. Im Original ist die Box das gesamte Schlachtfeld. Diese Tasten bewegen und skalieren es:

| Schlüssel | Bedeutung | Original |
| --- | --- | --- |
| `Hold` | Die Ecke oder Kante des Schlachtfelds, von der aus die Box gemessen wird: `TopLeft`, `Top`, `TopRight`, `Left`, `Middle`, `Right`, `BottomLeft`, `Bottom` oder `BottomRight` | `TopLeft` |
| `X`, `Y` | Wie weit von dort entfernt beginnt die Box | 0, 0 |
| `Width`, `Height` | Die Größe der Box. `Rest` ist das, was vom Schlachtfeld übrig geblieben ist | `Rest` |

Bei diesen Zahlen handelt es sich um Bildschirmpixel. Die Option „Größe der Seitenleiste“ skaliert diese Teile nicht.

Dadurch erhalten die Timer ein Kästchen mit einer Höhe von 120 m oben auf dem Schlachtfeld und einer Tiefe von 8 Pixeln:

```ini
[Mine.Timers]
Hold=TopRight
Y=8
Height=120
```

Die Timer werden von der unteren rechten Ecke der Box aus gestapelt, sodass der erste 128 Pixel weiter unten am rechten Rand sitzt und die nächsten darüber liegen.

Dadurch werden die Nachrichten mit 180 Pixeln gestartet, frei von einer Seitenleiste, die auf der linken Seite schwebt:

```ini
[Mine.Messages]
X=180
```

`Powers` hat keine Box. Seine `X` und `Y` verschieben die Spalte von ihrer eigenen Position nach rechts und unten.

Das `Parts=` des Schlachtfelds sagt, welches der vier es hat, und die Tooltips:

```ini
[Mine.Field]
Parts=Messages,Timers,Banner,Powers,Tooltip
```

Ein Teil, das nicht in der Liste enthalten ist, wird nicht gezeichnet. Das Spiel spielt weiterhin seine Sounds ab und die Chat-Tasten funktionieren weiterhin.

### Tooltips <a id="tooltips"></a>

`Tooltip` ist das kleine Textfeld am Cursor. Es befindet sich auf der `Parts=` Liste des Schlachtfelds, darf aber noch nicht weggelassen werden.

| Schlüssel | Bedeutung | Original |
| --- | --- | --- |
| `Hold` | `Cursor` oder eine Ecke oder einen Rand des Bildschirms, um jeden Tooltip in den gleichen neun Wörtern wie oben zu speichern | `Cursor` |
| `X`, `Y` | Mit `Cursor`: wie weit rechts und unten vom Cursor entfernt. Mit einer Ecke: wie weit davon entfernt | 12, 16 |

```ini
[Mine.Tooltip]
Hold=BottomLeft
X=8
Y=8
```

## Schaltflächen und Text hinzufügen <a id="adding-buttons-and-text"></a>

Ein Layout kann zwei eigene Teile hinzufügen: eine Schaltfläche, die beim Klicken einen Befehl ausgibt, und einen Text, der einen Wert anzeigt.

Geben Sie dem neuen Teil einen Namen, geben Sie den Namen in `Parts=` von `Side` oder von `Field` ein und geben Sie ihm einen Abschnitt mit `Type=`:

```ini
[Mine.Side]
Parts=Credits,Top,Radar,Middle,Cameos,Power,StopAll

[Mine.StopAll]
Type=Button
Command=StopObject
Label=GUI:Stop
X=10
Y=300

[Mine.Field]
Parts=Messages,Timers,Banner,Powers,Tooltip,Clock

[Mine.Clock]
Type=Text
Value=Time
Hold=TopRight
X=6
Y=6
```

Dadurch wird eine Stopp-Schaltfläche in der Seitenleiste und die Spieluhr in der oberen rechten Ecke des Schlachtfelds angezeigt.

| Schlüssel | Bedeutung |
| --- | --- |
| `Type` | `Button` oder `Text`. `Row`, `Column` und `CameoGrid` sind unten |
| `Command` | Für eine Schaltfläche: Was ein Klick bewirkt. Siehe [Commands](#commands) |
| `Label` | Für einen Button ohne Bild: die Worte darauf. Es ist der Name einer Zeile in der String-Tabelle des Spiels, z. B. `GUI:Stop`, und zeigt den Text dieser Zeile an. Ein Name, den die Tabelle nicht hat, wird wie überall im Spiel als `MISSING:'name'` angezeigt (und der Name selbst, solange keine Tabelle geladen ist). Ohne `Label` ist die Beschriftung der Schaltfläche der Name ihres Befehls, der auf die gleiche Weise nachgeschlagen wird |
| `Art` | Für eine Schaltfläche: ihr Bild, eine SHP-Datei wie `mybutton.shp`. Frame 0 ist die Taste und Frame 1 die gedrückt gehaltene Taste. Es verwendet die Palette der Seitenleiste (`sidebar.pal`), ebenso wie die Schaltflächen der Befehlsleiste |
| `Value` | Für einen Text: was er zeigt. Siehe [Values](#values) |
| `Hold` | Die Ecke oder Kante von `Side` oder `Field` des Teils wird gemessen von: den neun Wörtern von [On the battlefield](#on-the-battlefield). `TopLeft` wenn Sie es weglassen |
| `X`, `Y` | Wie weit von dort entfernt sitzt das Teil |
| `Width`, `Height` | Die Größe des Teils. Wenn man es weglässt, ist es so groß wie seine Worte oder sein Bild. Ein Bild wird niemals gestreckt |

- In `Side` sind die Zahlen Seitenleisten-Pixel und der Teil wird mit der Option „Seitenleistengröße“ skaliert. In `Field` handelt es sich um Bildschirmpixel.
- Ein hinzugefügtes Teil wird über die ursprünglichen Teile gezeichnet. Die Wörter sind in der Farbe des Seitentextes. Ein Button ohne Bild ist ein gerahmtes Kästchen mit der Beschriftung darin, und ein Text auf dem Schlachtfeld steht auf Schwarz, genau wie die Timer.
- Legen Sie die Bilddatei einer Schaltfläche in den Ordner Ihres Mods oder benennen Sie eine eigene Datei des Spiels, z. B. `button06.shp`. Wenn die Datei nicht gefunden wird, zeigt die Schaltfläche stattdessen ihre Beschriftung an.
- Ein Teil mit einem Abschnitt, aber in keiner `Parts=` Liste wird nicht angezeigt.
- Ein neues Teil benötigt einen eigenen Namen: nicht `Money`, `Radar` oder einen anderen Originalteil.

### Zeilen und Spalten <a id="rows-and-columns"></a>

Ein `Row` oder ein `Column` hält Schaltflächen und Texte und platziert sie hintereinander, sodass sie kein eigenes `X` und `Y` benötigen:

```ini
[Mine.Field]
Parts=Messages,Timers,Banner,Powers,Tooltip,Orders

[Mine.Orders]
Type=Row
Hold=Bottom
Y=4
Gap=2
Parts=StopAll,GuardAll,Spread

[Mine.StopAll]
Type=Button
Command=Stop
Art=button08.shp

[Mine.GuardAll]
Type=Button
Command=Guard
Art=button06.shp

[Mine.Spread]
Type=Button
Command=ScatterObject
Label=TXT_SCATTER
```

Dadurch werden drei Knöpfe nebeneinander in der Mitte des unteren Randes des Schlachtfelds platziert.

| Schlüssel | Bedeutung |
| --- | --- |
| `Type` | `Row` platziert seine Teile von links nach rechts, `Column` von oben nach unten |
| `Parts` | Die enthaltenen Schaltflächen und Texte in der Befehl |
| `Gap` | Die Pixel zwischen einem Teil und dem nächsten. 0, wenn Sie es weglassen |
| `Hold`, `X`, `Y` | Wo sich die Zeile oder Spalte in `Side` oder `Field` befindet, wie bei einer Schaltfläche |
| `Width` in einer Zeile, `Height` in einer Spalte | Beginnt eine neue Zeile, wenn der nächste Teil sie passieren würde |

- Ein Teil kommt nur in eine Liste: die der Zeile oder Spalte, nicht auch die von `Side` oder `Field`.
- Innerhalb einer Zeile oder Spalte werden die eigenen `Hold`, `X` und `Y` eines Teils nicht verwendet. `Width` und `Height` dimensionieren es immer noch.
- Eine Zeile oder Spalte kann noch keine andere Zeile oder Spalte enthalten.

Mit einer Zeile können Sie eine eigene Befehlsleiste erstellen. Lassen Sie das Original mit `Parts=Field,Side` auf `Screen` weg und verwenden Sie die eigenen Bilder der Bar: `button00.shp` bis `button10.shp` sind `Team01`, `Team02`, `Team03`, `TypeSelect`, `Deploy`, `AttackMove`, `Guard`, `Beacon`, `Stop`, `PlanningMode` und `Cheer`.

### Weitere Raster mit Baubildern <a id="more-grids-of-build-pictures"></a>

Ein `CameoGrid` zeigt die Build-Bilder einer Registerkarte in der Seitenleiste neben dem eigenen Raster der Seitenleiste:

```ini
[Mine.Side]
Parts=Credits,Top,Radar,Middle,Cameos,Power,Troops

[Mine.Troops]
Type=CameoGrid
Tab=Infantry
Columns=3
Rows=2
X=336
Y=1
```

| Schlüssel | Bedeutung |
| --- | --- |
| `Tab` | Wessen Baubilder werden angezeigt: `Building`, `Defense`, `Infantry` oder `Vehicle` |
| `Columns` | Wie viele Bilder sind in einer Reihe, 1 bis 8. Die eigene Nummer der Seitenleiste, wenn Sie sie weglassen |
| `Rows` | Wie viele Zeilen werden angezeigt, 1 bis 60. 2, wenn Sie es weglassen |
| `Hold`, `X`, `Y` | Wo sich das erste Bild in `Side` befindet, wie bei einer Schaltfläche |

- Es funktioniert wie das eigene Raster der Seitenleiste: Klicken Sie zum Erstellen, Rechtsklick zum Anhalten oder Abbrechen und dieselben Tooltips, Uhren und Bereit-Beschriftungen.
- Das Mausrad über dem Raster scrollt es um eine Zeile um eine Stufe. Es gibt keine Scroll-Tasten.
- Es kommt nur in `Side` vor und hat keinen eigenen Hintergrund: Die Bilder überlagern alles, was da ist.
- Seine Bilder sind so groß und so weit auseinander, wie `Cameos` sagt (`CellWidth`, `CellHeight`, `ColumnWidth`, `RowHeight`).
- Um alle vier Registerkarten gleichzeitig anzuzeigen, fügen Sie für jede ein Raster hinzu. Sie können dann `Cameos` aus `Side` und `Tabs` aus `Middle` weglassen.

### Befehle <a id="commands"></a>

Eine Schaltfläche gibt einen Befehl aus, über den das Spiel bereits verfügt, als ob Sie die entsprechende Taste gedrückt hätten:

- Jeder Name, an den die Tastaturdatei (`keyboardmd.ini`) eine Taste bindet: `StopObject`, `GuardObject`, `DeployObject`, `ScatterObject`, `ToggleRepair`, `ToggleSell`, `CenterBase`, `Options`, `PlaceBeacon`, `TeamSelect_1` an `TeamSelect_10`, `TeamCreate_1` bis `TeamCreate_10`, `StructureTab`, `InfantryTab` und der Rest. Dies sind der Befehle auf der Seite mit den Tastaturoptionen des Spiels.
- Der Name einer Befehlsleistenschaltfläche von `uimd.ini`: `Team01`, `Team02`, `Team03`, `TypeSelect`, `Deploy`, `AttackMove`, `Guard`, `Beacon`, `Stop`, `PlanningMode` oder `Cheer`. Die Schaltfläche macht dann das, was die Leistenschaltfläche tut.

Befehle, die nur funktionieren, während eine Taste gedrückt gehalten wird, wie z. B. `CameraUp`, bewirken nichts über eine Taste.

### Werte <a id="values"></a>

| Wert | Was es zeigt |
| --- | --- |
| `Credits` | Ihr Geld, gezählt wie die Zahl in der Seitenleiste |
| `Power` | Die Kraft, die Ihre Basis erzeugt |
| `Drain` | Die Energie, die Ihre Basis verbraucht |
| `Name` | Dein Spielername |
| `Time` | Wie lange läuft das Spiel? |
| `Kills` | Wie viele Einheiten und Gebäude haben Sie zerstört |
| `Losses` | Wie viele haben Sie verloren |

## Das eigene Layout eines Spielers <a id="a-players-own-layout"></a>

Ein Spieler kann die Teile in einem Match verschieben, ohne eine Datei zu schreiben.

1. Drücken Sie in einer Übereinstimmung die Taste **Layout bearbeiten**: Strg+Alt+E (Strg+Wahl+E auf einem Mac), sofern Sie sie nicht auf der Seite mit den Tastaturoptionen geändert haben. Oder öffnen Sie das Menü, wählen Sie **Optionen**, dann **Schnittstelle** und klicken Sie dort auf **Layout bearbeiten**. Jedes Teil, das sich bewegen kann, erhält einen Umriss und seinen Namen, und in der Mitte des Schlachtfelds werden ein **Speichern**- und ein **Zurücksetzen**-Button angezeigt.
2. Ziehen Sie ein Teil mit der linken Maustaste. Es folgt dem Cursor.
3. Klicken Sie auf **Speichern**, um das zu behalten, was Sie verschoben haben. Bis dahin bewegt die Maus nur Teile.

- **Zurücksetzen** setzt die Teile deiner Seite dorthin zurück, wo der Mod sie hat oder wo das Originalspiel sie ohne Mod hat. Klicken Sie auf **Speichern**, um auch dies zu behalten.
- Durch erneutes Drücken der Taste oder Esc wird der Vorgang ohne Speichern beendet: Alles ist wieder so, wie es beim Start war.

Was gezogen werden kann: jeder Teil der Seitenleiste, der gezeichnet wird, von den Bedienfeldern bis zu den Schaltflächen, Registerkarten, Bildlaufschaltflächen und dem Kartenbild; das `Messages`, `Timers` und `Banner` auf dem Schlachtfeld, jeweils an einem kleinen Griff, wo es sitzt; und jeder Schaltfläche, jedem Text, jeder Zeile, jeder Spalte und jedem Raster von Build-Bildern wurde ein Layout hinzugefügt.

Das Spiel behält alles, was Sie bewegt haben, in einem eigenen `veraui.ini`, im [VERA20k folder](modding.md#the-vera20k-folder). Es handelt sich um die gleiche Dateiart wie bei einem Mod, Sie können sie also auch von Hand mit einem beliebigen Schlüssel auf dieser Seite schreiben.

- Ihre Datei wird über die Mods gelegt. Es ändert nur die Schlüssel, die es schreibt; Alles andere bleibt so, wie es der Mod vorgibt.
- Eine Seite, die der Mod einem Layout gibt, behält dieses Layout bei und Ihre Änderungen werden unter dem Namen dieses Layouts angezeigt: `[Low.Radar]` für ein Mod-Layout namens `Low`. Mit einem anderen Mod oder ohne, werden diese Änderungen einfach nicht verwendet.
- Eine Seite, die der Mod wie das Original belässt, erhält ein eigenes Layout mit dem Namen `Own` und die Seite: `[OwnGDI.Radar]`.
- Durch Zurücksetzen und Speichern wird das Layout Ihrer Seite aus Ihrer Datei übernommen: seine Abschnitte und die `[Layouts]` Zeilen, die es benennen, sodass auch eine andere Seite, die dasselbe Layout verwendet, zurückgesetzt wird. Wenn nichts mehr übrig ist, wird die Datei gelöscht. Sie können einen Abschnitt oder die gesamte Datei auch manuell löschen.
- Das Platzieren der Seitenleiste oder der Befehlsleiste an einer anderen Kante erfolgt nicht durch Ziehen: Schreiben Sie `Hold=` in Ihre Datei.

## Noch nicht <a id="not-yet"></a>

Die integrierte Datei schreibt diese Schlüssel für jedes Originalteil, diese Version kann sie jedoch noch nicht ändern. Sie können sie weglassen oder den Originalwert schreiben. Alle anderen Werte werden übersprungen und das Spiel teilt Ihnen dies mit.

| Schlüssel | Wofür es ist |
| --- | --- |
| `Type` auf einem Originalteil | Die Art des Teils: `Screen`, `Battlefield`, `Box`, `Tooltip`, `Panel`, `Image`, `Text`, `Button`, `Tab`, `Radar`, `Minimap`, `CameoGrid`, `PowerBar` oder `CommandBar`. Ein Layout kann nur ein `Button`, ein `Text`, ein `Row`, ein `Column` oder ein `CameoGrid` | hinzufügen
| `Parts` auf `Radar`, `Tabs`, `Cameos`, `Power` und `Bar` | Die darin enthaltenen Teile: das Kartenbild, die vier Registerkarten und die beiden Bildlaufschaltflächen bleiben dort, wo sie sind |
| `Hold`, `Width`, `Height` | Rand und Größe eines Teils für die eigenen Teile der Seitenleiste und `Field`. `Rest` bedeutet, was übrig bleibt |
| `Font` und `Align` auf einem hinzugefügten Text | Die Schriftart, in der ein Text gezeichnet wird, und die Position seiner Wörter in seinem Feld |
| `Frames`, `Palette`, `Color` auf einem hinzugefügten Teil | Das Bild einer hinzugefügten Schaltfläche nimmt immer die Frames 0 und 1 in der Palette der Seitenleiste ein; Die Farben der hinzugefügten Teile werden wie in [Pictures and colours](#pictures-and-colours) | festgelegt
| `Tab` auf einer Originalregisterkarte | Ein weiterer Streifen für eine Tabulatortaste |

Die drei großen Teile halten an ihren Rändern fest: Sie haben kein `X` oder `Y`. Der Befehlsleiste kann weder links noch rechts stehen und ihre Schaltflächen können hier noch nicht geändert werden. Ein Layout kann [buttons, text, rows, columns and grids of build pictures](#adding-buttons-and-text) hinzufügen, aber noch keinen anderen Teiltyp, und ein Abschnitt, der weder ein Originalteil noch einer dieser Teile ist, wird übersprungen.

## Wenn Sie einen Fehler machen <a id="if-you-make-a-mistake"></a>

Ein Fehler in der Datei stoppt das Spiel nie.

| In der Datei | Was das Spiel macht |
| --- | --- |
| Ein Schlüssel oder ein Teil, den es nicht kennt | Überspringt es |
| Ein Wert, der keine ganze Zahl ist | Überspringt es und behält das Original | bei
| Eine Zahl, die viel zu groß oder zu klein ist | Verwendet die nächste zulässige Zahl |
| Eine `Parts=` Liste mit einem Namen, der kein Teil ist oder an einem anderen Ort gespeichert ist | Überspringt diesen Namen und behält den Rest der Liste |
| Eine Schaltfläche mit einem `Command=`, die das Spiel nicht hat, oder ein Text mit einem `Value=`, der nicht angezeigt wird | Lässt diesen Teil weg |
| Ein in `[Layouts]` benanntes Layout, das die Datei nicht hat | Behält die ursprüngliche Schnittstelle für diese Seite |
| Ein `Base=`, das nichts benennt, oder `Base=` Zeilen, die in einer Schleife durchlaufen | Startet stattdessen von der ursprünglichen Schnittstelle der Seite |
| `@` und ein Wort, das nicht `Allied`, `Soviet` oder `Yuri` | ist Überspringt diesen Schlüssel |

Wenn ein Spiel beginnt, wird in einer Meldung die erste Zeile genannt, die übersprungen wurde. Alle sind in `logs/ra2.log` im [VERA20k folder](modding.md#the-vera20k-folder): Suchen Sie nach `VERAUI.INI`.

Großbuchstaben zählen in dieser Datei nicht: `rowheight=` funktioniert wie `RowHeight=`. In den anderen INI-Dateien des Spiels zählen sie.

## Mit Phobos <a id="with-phobos"></a>

In einem Build mit [Phobos](phobos.md) wählt die [`Sidebar.GDIPositions=`](phobos-sidebar-gdi.md) einer Seite immer noch aus, ob die Seite mit den alliierten oder den sowjetischen Zahlen beginnt. Die Nummern des Layouts stehen dann oben.

Phobos‘ eigene Spalte mit Superwaffenknöpfen befindet sich am linken Rand des Schlachtfelds, neben einer Seitenleiste auf der linken Seite. Ein Layout verschiebt es mit [`Powers`](#on-the-battlefield).
