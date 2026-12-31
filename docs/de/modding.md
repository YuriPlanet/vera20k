---
layout: default
title: "Modding VERA20k"
lang: de
---

# Modding VERA20k

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

VERA20k ist eine neue Spiel-Engine, die dieselben Dateien wie Red Alert 2: Yuri's Revenge liest. Es ist kein Patch für `gamemd.exe`. Mods stellen Datendateien bereit; VERA20k implementiert das Verhalten, das sie liest. Die Kompatibilität eines Mods hängt von den Schlüsseln, Assets und Erweiterungsfunktionen ab, die VERA20k unterstützt.

## Wie es sich vom Original unterscheidet

| | Originalspiel | VERA20k |
| --- | --- | --- |
| Programm | `gamemd.exe`, für Windows | Eine neue Engine für Windows, macOS und Linux |
| Spieledateien | MIX, INI, SHP, VXL, CSF und Karten | Dieselben Dateien, in derselben Reihenfolge durchsucht |
| DLL-Mods und Exe-Patches | Im Spiel laufen | Kann nicht ausgeführt werden |
| Kartengröße | Breite plus Höhe bis 512 | Bis 1024 |
| Spieler | 8 | Bis zu 120 Spielerplätze im Offline-Skirmish und bis zu 30 in LAN- oder Online-Spielen, auf Karten mit genügend Starts |
| Spielerfarben | 8 | 30, und ein Mod kann [list its own](skirmish-colors.md) |
| Online spielen | Mit dem Originalspiel | Nur mit anderen VERA20k-Playern |

Die Reichweite von Waffen und Wachen kann sich über die gesamte Karte erstrecken. VERA20k begrenzt die Anzahl der Objekte, die ein einzelner Regeleintrag gleichzeitig erstellen kann. `Cluster`, `ShrapnelCount` (in der Größe) und die Anzahl der Trümmer ist auf 256 und `SpawnsNumber` auf 128 begrenzt. Das Spiel begrenzt `CrateMinimum` und `CrateMaximum` auf 512 und `[AI] AIBaseSpacing` auf −16 bis 16 Zellen.

## Was Sie können und was nicht

**Du kannst:**

- Ändert Kosten, Gesundheit, Schaden, Geschwindigkeit und andere Statistiken.
- Fügen Sie neue Einheiten, Gebäude und Waffen hinzu.
- Ersetzen Sie Bilder, Modelle, Töne und Musik.
- Ändere die KI, die Spielmodi und den Spieltext.
- Erstellt größere Karten mit bis zu 120 Startpositionen. Offline-Gefechte können alle 120 nutzen; LAN- und Online-Spiele bis zu 30.
- Spielen Sie Ihren Mod online, wenn alle die gleichen Dateien haben.

**Nur teilweise:**

- Menüs. Sie können ihre Bilder ersetzen, aber Sie können die Dinge nicht verschieben.
- Der Spielbildschirm. Sie können die Bilder ersetzen und mit einem [interface layout](interface-layout.md) die Seitenleiste an einer beliebigen Kante platzieren, der Befehlsleiste oben platzieren oder weglassen, die Teile der Seitenleiste verschieben, Teile weglassen, ihre Größe und ihre Spalten mit Build-Bildern ändern, Nachrichten, Timer, Banner und Tooltips platzieren und Schaltflächen, Text und weitere Raster mit Build-Bildern hinzufügen. Spieler können die Teile in einem Spiel ziehen und ihr eigenes Layout beibehalten. Sie können noch keine anderen Arten von Teilen hinzufügen.
- Ares und Phobos. Nur einige ihrer Schlüssel funktionieren. Ein Mod kann erklären, dass er Ares in `mod.ini` benötigt, bevor seine Dateien geladen werden. `ares.mix` eines ausgewählten Mods ermöglicht auch das Lesen von Ares mit der Standardeinstellung. Phobos braucht einen Build, den du selbst erstellen kannst. Siehe [More detail](#more-detail).
- Große Umbauten. Durch die Auswahl ihrer Daten wird nicht sichergestellt, dass alle Erweiterungsfunktionen unterstützt werden.

**Sie können nicht:**

- Lädt DLLs, Syringe oder ein gepatchtes `gamemd.exe`.
- Fügen Sie neues Verhalten mit einem Skript oder Plugin hinzu. VERA20k hat keines von beidem, daher muss der Code geändert werden.
- Spielen Sie ohne das Originalspiel.

## Wohin die Dinge gehen

VERA20k verwendet zwei Ordner: seinen eigenen Ordner und den Spieleordner. Ihre Mods werden im ersten Ordner abgelegt und der Spielordner wird nie geändert.

<a id="the-vera20k-folder"></a>
### Der VERA20k-Ordner

| System | Wo es ist |
| --- | --- |
| Windows | Der Ordner, in dem Sie VERA20k installiert haben, neben `vera20k.exe`. **VERA20K Mods** im Startmenü öffnet den Ordner `Mods`. |
| macOS | `~/Library/Application Support/VERA20k/` |
| Linux | `~/.local/share/VERA20k/` |

| Was Sie hier einfügen können | Was es tut |
| --- | --- |
| Ein Ordner für deinen Mod, innerhalb von `Mods` | Enthält die Dateien des Mods. Siehe [The Mods folder](#the-mods-folder). |
| Ein `Maps` Ordner mit `.yrm`, `.map` oder `.mpr` Dateien | Fügt Ihre Karten zu Skirmish hinzu. Mods mit ihrem eigenen Client-Katalog verwenden diesen Katalog. Erstellen Sie den Ordner, falls er nicht vorhanden ist. Hier finden Sie auch Karten, die Sie online herunterladen. |
| `vera20k.<language>.ini` | Fügt eine Sprache hinzu oder ändert den Text des Spiels. Siehe [translating](../../src/i18n/README.md). |

Hier speichert `VERA.INI` den Spielordner, die im Mods-Menü gewählte Mod, die Optionen und die Tastenkürzel.

Kunst, Sounds und Dateien wie `rulesmd.ini` haben direkt in diesem Ordner keine Wirkung. Sie landen im Ordner eines Mods. Geben Sie diesen Ordner nicht an Dritte weiter, da er Ihre Online-Anmeldung enthält.

### Der Mods-Ordner <a id="the-mods-folder"></a>

`Mods` enthält einen Ordner für jeden Mod. Das Spiel erstellt beim ersten Start `Mods` mit einem `README.txt` darin.

Öffnen Sie im Desktop-Spiel **Optionen → Mods → Mod hinzufügen**, um einen Download zu importieren. Wählen Sie alle ZIPs oder extrahierten Ordner für einen Mod aus, einschließlich aller Patches. Halten Sie unter macOS der Befehlstaste gedrückt, während Sie klicken, um mehrere Elemente auszuwählen. Verwenden Sie **Mehr hinzufügen**, um ein anderes Teil auszuwählen, oder legen Sie Teile auf dem Fenster auf Desktops ab, die dies unterstützen. Die Linux-Auswahl verwendet Zenity oder KDialog. Wählen Sie für einen extrahierten Mod den Ordner aus, der die Spieldateien des Mods enthält.

Die Vorschau beginnt in der Reihenfolge der Dateinamen, wobei die Groß-/Kleinschreibung und die ZIP-Erweiterung ignoriert werden. Wählen Sie eine Zeile aus und verwenden Sie **Nach oben** oder **Nach unten**, um der Installationsreihenfolge des Mods zu folgen. Spätere Teile ersetzen Dateien im gleichen Pfad.

**Install & Play** erstellt einen gebrauchsfertigen Ordner in `Mods` und startet ihn neu. **Nur installieren** fügt den Mod für später zur Liste hinzu. Beide behalten die Original-Downloads bei.

Sie können einen Mod auch manuell installieren.

1. Erstellen Sie einen Ordner in `Mods` und geben Sie ihm den Namen Ihres Mods, z. B. `Mods/MyMod`. Oder drücken Sie im Mods-Menü auf **Mod hinzufügen** und dort auf **Eigene erstellen**, um einen mit den Dateien des Originalspiels zu erstellen: siehe [Start a new mod](#start-a-new-mod).
2. Legen Sie die Dateien des Mods hinein. Behalten Sie die ursprünglichen Dateinamen bei oder deklarieren Sie andere Namen in [`mod.ini`](#modini).
3. [Pick the mod](#pick-a-mod).

Das Spiel liest dann die Dateien des Mods, als ob Sie sie oben in den Spielordner kopiert hätten. Ein Mod, der zum Kopieren in den Spielordner erstellt wurde, funktioniert in seinem eigenen Ordner genauso.

Ein klassischer Red Alert 2-Mod kann seine ursprünglichen Dateinamen behalten. Wenn der ausgewählte Mod die RA2-Regeln, Kunst-, KI- oder Mehrspielermodusdateien bereitstellt, verwendet VERA die RA2-Dateifamilie für Skirmish. Ein Mod kann nur einen Teil dieser Familie ersetzen. Beispielsweise kann jemand, der sein eigenes `rules.ini` und `mpmodes.ini` bereitstellt, das `ai.ini` des installierten Spiels verwenden. Siehe [how VERA chooses the files](ini-roots.md).

Wenn **Kein Mod** ausgewählt ist, wird ein `ares.mix`, das sich bereits im Spielordner befindet, ignoriert, es sei denn, [Ares setting](ares.md#the-ares-setting) ist aktiviert. auf Aus gesetzt, wird kein `ares.mix` verwendet. Ein ausgewählter Mod kann diese Kopie verwenden oder eine eigene bereitstellen, die Vorrang hat. Die optionale `langrule.ini`-Regelüberschreibung wird auch mit **Kein Mod** übersprungen, egal ob lose oder in einem Archiv. Ausgewählte Mods behalten diese Ebene aus der Installation oder dem Mod und ihre normale Digest-Prüfung bei. Dabei werden die für den übersetzten Text verwendeten `.csf`-Dateien nicht übersprungen. Andere geänderte Regeln und Geländedateien müssen weiterhin zwischen den Spielern übereinstimmen.

Ein Mod ist ein externes Datenpaket. VERA20k liest seine Dateien und führt niemals seine ausführbaren Dateien, DLLs oder Launcher aus. Ein Manifest wählt Ressourcen und unterstützte Erweiterungen aus; es wird kein neuer Engine-Code installiert.

Es gelten weiterhin die eigenen Bedingungen eines Mods. Einige Autoren erlauben ihren Mod nicht in anderen Engines: Überprüfen Sie die Bedingungen eines Mods, bevor Sie ihn hier verwenden. VERA20k unterstützt solche Mods nicht.

| Was Sie in den Ordner eines Mods legen können | Was es tut |
| --- | --- |
| Eine Datei mit dem gleichen Namen wie eine Spieledatei, z. B. `rulesmd.ini` oder `.shp` | Ersetzt die Kopie des Spiels. Es muss sich direkt im Ordner des Mods befinden, nicht in einem Unterordner. |
| Ein Archiv mit dem Namen `expandmd50.mix` | Ersetzt die Spielkopien der darin enthaltenen Dateien, mit Ausnahme derjenigen in `langmd.mix` und `language.mix`, die das Originalspiel zuerst liest. Ein Ares-Spiel liest auch die Erweiterungsarchive vor diesen beiden. Die Zahl kann zwischen 00 und 99 liegen, höhere Zahlen gewinnen. `[Archives]` kann ein anderes Erweiterungspräfix auswählen. Ein Archiv mit demselben Namen wie eines im Spielordner nimmt den Platz dieses Archivs ein. |
| `ares.mix` | Wenn die Ares-Einstellung auf „Auto“ steht, wird ein ausgewählter Mod, der diese Datei einbindet, zu einem [Ares](ares.md) Spiel. Es wird nach den Erweiterungsarchiven und vor den Archiven des Spiels bereitgestellt. Seine `ares.csf` und `ares_<language>.csf` fügen Text hinzu, ebenso wie `stringtable00.csf` bis `stringtable99.csf` im Mod, wobei spätere Dateien den früheren Text eines Labels ersetzen. Ein mit `NOSTR:text` geschriebener Text, bei dem das Spiel eine Bezeichnung wie `UIName=NOSTR:Heavy Tank` erwartet, wird als geschrieben angezeigt. Ein Mod kann auch eine Ares-Anforderung deklarieren, ohne dieses Archiv zu versenden. |
| Ein Archiv, dessen Name mit `ecache` oder `elocal` beginnt, z. B. `ecachemd01.mix` | Fügt die darin enthaltenen Dateien hinzu, wie es das Originalspiel tut. Alle `ecache`-Archive werden vor allen `elocal`-Archiven geladen, jede Gruppe nach Namen. Sie werden nach den `expandmd`-Archiven und den Haupt-, Cache- und lokalen Archiven des Spiels geladen, die einen gemeinsamen Dateinamen behalten, und vor den Kunst-, Cameo- und Theaterarchiven des Spiels, deren Kopien sie ersetzen. |
| Karten | Fügt sie der Kartenliste hinzu, während der Mod verwendet wird. |
| Nur INI-Dateien, die das Spiel nicht liest, z. B. eine von einem anderen Autor erstellte KI | Fügt sie der Karte jedes Scharmützels und Online-Spiels hinzu. Siehe [Add to every map](#add-to-every-map). |
| `veraui.ini` | Legt den Match-Bildschirm fest: Auf welcher Kante befinden sich die Seitenleiste und der Befehlsleiste, wo befinden sich die Teile der Seitenleiste, was hat sie und wie groß ist sie? Siehe [interface layout](interface-layout.md). |
| `mod.ini` | Bietet Anzeigeinformationen, Ressourcendateinamen und Erweiterungsanforderungen. Optional. |
| `mod-files.txt` | Listet die Dateien des Mods auf, damit andere erkennen, ob ihre Kopie vollständig ist: siehe [Die Dateiliste eines Mods](#a-mods-file-list). Optional. |

<a id="mods-distributed-in-parts"></a>
#### Mods in Teilen verteilt

Legen Sie im Desktop-Spiel die Downloads für einen Mod in einem `Mods`-Ordnereintrag ab. Jeder Teil kann ein ZIP-Archiv oder ein Ordner sein, der die Dateien aus diesem Archiv enthält. Verwenden Sie beispielsweise bei Postleitzahlen `Mods/My Mod/01 Base.zip` und `Mods/My Mod/02 Patch.zip`. Falls bereits extrahiert, verwenden Sie `Mods/My Mod/01 Base/` und `Mods/My Mod/02 Patch/`.

VERA sortiert die Teile nach Namen und ignoriert dabei die Groß-/Kleinschreibung und die Erweiterung `.zip`. Ein späterer Teil ersetzt Dateien an übereinstimmenden Pfaden. Behalten Sie die mitgelieferten Namen bei, wenn sie bereits in der Installationsreihenfolge sortiert sind, oder stellen Sie den Teilen `01`, `02` usw. voran. Wählen Sie wie gewohnt den enthaltenen Mod im Menü **Mods** aus. VERA stellt seine Dateien für den Start zusammen und hält die Downloads an Ort und Stelle.

#### mod.ini <a id="modini"></a>

```ini
[Mod]
Name=My Mod
Version=1.2
Author=Your name
About=A heavier Rhino tank and a new snow tank.
Terms=Free to share. Ask before you reuse the art.
Needs=0.2.11
```

Die Datei und ihre Abschnitte sind optional. Speichern Sie es als UTF-8, höchstens 64 KiB. Abschnitts- und Schlüsselnamen ignorieren die Groß-/Kleinschreibung. `;` beginnt mit einem Kommentar, also verwenden Sie ihn nicht in Ihrem Text. Anzeigewerte behalten ihre ersten 300 Zeichen; Stattdessen werden Ressourcennamen validiert.

- `Name` und `Version` nennt das Spiel den Mod. Ohne sie wird der Name des Ordners verwendet.
- `Author`, `About` und `Terms` werden im Mods-Menü angezeigt, wenn der Mod ausgewählt wird: Wer hat ihn erstellt, was ist in einer oder zwei Zeilen enthalten und was andere möglicherweise mit Ihrer Arbeit machen.
- `Needs` ist die älteste VERA20k-Version, die den Mod abspielen kann. Ein älteres Spiel sagt das und spielt ohne den Mod, und sein Mods-Menü zeigt, was der Mod braucht. Lassen Sie es weg, es sei denn, der Mod verwendet etwas, das in einer neueren Version hinzugefügt wurde.

Um andere Ressourcennamen zu verwenden, fügen Sie Ladedeklarationen hinzu. Diese fiktiven Namen zeigen das Format; der Mod muss die genannten Dateien liefern:

```ini
[Files]
Rules=example-rules.ini
Art=example-art.ini
AI=example-ai.ini
Modes=example-modes.ini
MapCatalog=example-maps.pkt

[Archives]
ExpansionPrefix=expand_example
MapPrefix=maps_example
Multiplayer=example-multiplayer.mix
Theme=example-music.mix
MoviePrefix=movies_example

[Extensions]
Ares=yes
```

- `[Files]` benennt die INI-Roots und -Kataloge. Seine Präsenz beginnt bei Lagerausfällen; Ausgelassene Schlüssel behalten diese Standardwerte bei, anstatt benutzerdefinierte Hostdateinamen zu erben. Ohne den Abschnitt erbt der Mod die `[INI]` Einstellungen des Hosts.
- `[Archives]` ersetzt Namen in vorhandenen Startup-Slots und behält deren Befehl und Fallback-Regeln bei. Ausgelassene Schlüssel behalten die Originalnamen bei. Es wird nicht nach anderen Archiven gesucht.
- `[Extensions] Kratos=yes` lässt diesen Start Kratos spielen, als ob der Mod es geliefert hätte. Wenn der Spieler Kratos auf „Aus“ stellt, lehnt VERA20k den Mod ab und sagt, wie man Kratos wieder einschaltet.
- `[Extensions] Phobos=yes` lässt diesen Start Phobos spielen, wenn die Phobos-Einstellung des Spielers auf „Auto“ steht. Bei „Aus“ lehnt VERA20k den Mod ab und sagt, wie man Phobos wieder einschaltet, ohne die gespeicherte Einstellung zu ändern.
- `[Extensions] Ares=yes` erfordert, dass Ares vom Start aus liest. Wenn die Ares-Einstellung des Spielers auf „Auto“ eingestellt ist, wird dieser Messwert für diesen Start aktiviert, ohne dass die gespeicherte Einstellung geändert werden muss. Bei Aus lehnt VERA20k den Mod ab und sagt dem Spieler, wie er ihn aktivieren kann. `Ares=no`, die Standardeinstellung, deklariert keine Anforderung; es zwingt Ares nicht dazu, wegzugehen.

Das [complete filename table](ini-roots.md#a-mods-files) umfasst Ton-, EVA-, Theater-, Themen- und Kampagnendateien. Namen sind einfache Basisnamen, keine Pfade oder Platzhalter. Modus- und Kartenkataloge verwenden weiterhin die nativen MPModes- und PKT-Formate. Diese Deklarationen führen weder eine DLL aus noch implementieren sie nicht unterstützte Erweiterungsschlüssel. Unbekannte Schlüssel werden ignoriert; Ungültige erkannte Ladewerte verweigern den Mod. Starten Sie neu, nachdem Sie sie geändert haben.

#### Wähle einen Mod <a id="pick-a-mod"></a>

Starten Sie das Spiel, öffnen Sie **Optionen** und drücken Sie **Mods**. Die Liste zeigt das Originalspiel als **Kein Mod**, dann Ihre Mixe und jeden Ordner in `Mods`. Wählen Sie einen Eintrag aus und klicken Sie auf **Spielen**. Das Spiel startet mit dem Mod neu und im Hauptmenü wird dann der Name des Mods angezeigt. Um zum ursprünglichen Spiel zurückzukehren, wählen Sie auf die gleiche Weise **Kein Mod** aus. **Mods-Ordner öffnen** öffnet `Mods`. **Löschen** fragt nach und löscht dann den Ordner des Mods endgültig.

Sie können auch mehrere Mods zusammen spielen: Drücken Sie **Mods mischen**, nehmen Sie die Mods in der Reihenfolge, in der sie geladen werden sollen, mit **In den Mix** auf, ändern Sie die Reihenfolge mit **Nach oben** und **Nach unten**, drücken Sie **Mix erstellen** und geben Sie dem Mix einen Namen. Um einen vorhandenen Mix zu ändern, wählen Sie ihn in der Liste aus und drücken Sie **Mix bearbeiten**; dieselbe Seite öffnet sich mit seinen Mods in ihrer Reihenfolge. Drücken Sie danach **Mix speichern**, um den Mix direkt zu aktualisieren. Er steht dann in der Liste und lässt sich dort wie ein Mod spielen und löschen; die Mods darin bleiben installiert. Wo zwei Mods dasselbe ändern, gilt der spätere. Mehr dazu auf Englisch: [Mix mods](../en/modding.md#mix-mods).

Im Desktop-Spiel steht unter **Mods → Mods holen** bei allem, was Sie schon haben, **Deinstallieren** statt **Herunterladen**. Es fragt nach und löscht dann die Dateien.

Ein Mod kann das Hauptmenü und seine anderen Filmseiten mit `ra2ts_l.bik` oder `ra2ts_s.bik` versehen. Legen Sie den Film direkt im Mod-Ordner oder in einem seiner geladenen MIX-Archive ab. Das Spiel probiert zuerst den Steckplatz für die aktuelle Fenstergröße aus und kann die andere Größe verwenden, wenn der Mod einen mitliefert. Der Film muss in den Bildbereich des Menüs passen, daher müssen Breite und Höhe innerhalb eines Faktors von zwei liegen. Bei der Suche nach Menügrafiken werden kurze, breite Launcher-Meldungen übersprungen.

Kompatible Mod-Grafiken werden vor dem Speichern im Startup-Splash, in der Setup-Shell, im Ladebildschirm, in der Spielsteuerung und im Punktebildschirm ausprobiert. Formersetzungen können ihre passende Palette verwenden. Liefern Sie eine lose Datei oder legen Sie sie in ein geladenes Mod-MIX-Archiv. Der eingebaute Stil bietet Fallbacks, bei denen der Mod keine verwendbare Grafik hat.

Skirmish speichert Ihre gespeicherten Entscheidungen dort, wo das ausgewählte Spiel sie unterstützt. Eine gespeicherte Fraktion, die die aktuellen Regeln nicht bieten, kommt als **Zufällig** zurück.

Der Ordnername ist nur die vom Menü gespeicherte Auswahl. Seine Laderegeln stammen von `mod.ini` oder den Dateien, die der Mod bereits versendet.

Ein extrahierter externer Client-Ordner kann direkt in `Mods` verschoben werden. Legen Sie den Ordner mit `Resources/ClientDefinitions.ini` und den Spielarchiven dort ab und wählen Sie ihn dann wie oben beschrieben aus. VERA verwendet seinen Katalog `MPMapsPath`. Ein Client, dessen Dateien andere Namen verwenden, deklariert sie in `mod.ini`; VERA errät sie nicht. Ein Ordner, der die Ares-DLL und ihre Injektionsliste versendet, verwendet VERAs eigenen Ares-Reader. VERA verwendet auch das Client-Theme `splashScreen.png` und den Scharmützel-Lobby-Hintergrund, sofern vorhanden. Es liest das konfigurierte `BackgroundTexture` von `SkirmishLobby.ini` oder sucht nach `gamelobbybg.png` und zeichnet seine Setup-Steuerelemente über das Bildmaterial.

Dieser Import öffnet Offline-Skirmish mit den unterstützten Karten und Modi. Es wendet deren Plain-Mode-INIs an und nutzt die Spieloptionen von VERA. Ein Modus kann mit `ForceNoTeams` Teams ausschließen und den Bau bei Verbündeten sowie Bündniswechsel im Spiel abschalten. Fehlt bei gemeinsamem Filter `standard` die INI für den Modus „Jeder gegen jeden“, verwendet VERA den teamlosen Client-Modus `Free for All` und dessen Karten, sofern vorhanden. Andere erzwungene Einstellungen, zufällige Karten, für den Client spezifische Kampagnen und Multiplayer über den importierten Katalog liegen nicht in diesem Pfad. Ein expliziter Ladeabschnitt in `mod.ini` hat Vorrang vor den Dateien des Client-Ordners.

Das Menü speichert Ihre Auswahl in `VERA.INI` als `mod`-Zeile unter `[Paths]` und erstellt die Datei neben dem Programm, falls noch keine vorhanden ist. Sie können die Zeile selbst schreiben:

```ini
[Paths]
GameDir=C:/Games/Red Alert 2
Mod=MyMod
```

Ein Schalter hinter dem Programmnamen wählt einen Mod für einen Start aus, egal, was `VERA.INI` sagt. Lege es auf eine Verknüpfung, um einen Mod mit einem Klick zu starten:

| Schalter | Was es tut |
| --- | --- |
| `--mod MyMod` | Spielt mit dem Mod in `Mods/MyMod`. |
| `--no-mod` | Spielt das Originalspiel. |

#### Einen neuen Mod starten <a id="start-a-new-mod"></a>

Drücken Sie im Mods-Menü auf **Mod hinzufügen** und dort auf **Eigene erstellen**. Ist in der Liste ein Mod ausgewählt, wählen Sie zuerst **Neue Mod**. Das Spiel erstellt in `Mods` einen Ordner namens `New Mod` (`New Mod 2` und weitere, falls dieser Name verwendet wird) und kopiert diese Dateien aus Ihrem Originalspiel hinein: `rulesmd.ini`, `artmd.ini`, `aimd.ini`, `soundmd.ini`, `evamd.ini` und `thememd.ini`. Es schreibt außerdem ein `mod.ini` und ein `veraui.ini`, wobei jede Zeile auskommentiert ist und von Ihnen eingegeben werden kann: Name und Hersteller des Mods, [match screen layout](interface-layout.md) und ein Beispiel zum Ausprobieren. Die Kopien sind das, was das Spiel ohne Mod spielt. Bis Sie sie ändern, spielt sich der neue Mod wie das Originalspiel.

1. Klicken Sie im daraufhin angezeigten Feld auf **Ordner öffnen** oder auf **Mods-Ordner öffnen**.
2. Benennen Sie den Ordner bei Bedarf um und ändern Sie die Dateien.
3. [Pick the mod](#pick-a-mod).

Um von vorne zu beginnen, löschen Sie den Ordner und drücken Sie erneut **Eigene erstellen**. Das Spiel schreibt dabei niemals in einen Ordner, der bereits vorhanden ist, und Ihr ursprüngliches Spiel wird nicht verändert.

#### Die Dateiliste eines Mods <a id="a-mods-file-list"></a>

Ein Mod kann eine Liste seiner Dateien enthalten, `mod-files.txt`, damit andere erkennen, ob ihre Kopie vollständig ist. Sie ist optional. VERA20k liest die Liste, schreibt aber keine. Lassen Sie sie von dem Skript erstellen, das Ihren Mod packt ([Beispiel](https://github.com/YuriPlanet/vera20k/blob/main/tools/bullion_vault/package.py)).

Die erste Zeile lautet `VERA20K mod files 1`. Jede weitere Zeile steht für eine Datei: `<sha256> <bytes> <path>`, mit `/` zwischen den Ordnern. Lassen Sie `mod.ini`, `veraui.ini`, `veraprofile.json`, `strings.ini`, `strings.<language>.ini`, `mod-files.txt` und `hd_art/` der obersten Ebene weg, ebenso Systemdateien wie `Thumbs.db`. Erstellen Sie die Liste nach jeder Änderung neu oder löschen Sie sie, auch eine, die eine ältere VERA20k-Version geschrieben hat. Sonst meldet das Protokoll Ihre eigenen Änderungen.

Öffnet ein Spieler mit dem Mod ein Mehrspielermenü, vergleicht VERA20k seine Kopie mit der Liste. Die Protokolldatei `logs/ra2.log` im VERA20k-Ordner nennt jede geänderte, fehlende oder nicht aufgeführte Datei, und ein Launcher kann dasselbe als `mod_check` anzeigen ([Rules parts](spawn.md#rules-parts)).

Online-Spiele vertrauen niemals der Liste: Das Spiel vergleicht immer noch die Dateien selbst, wie [Playing with others](#playing-with-others) sagt.

#### Wenn ein Mod nicht startet

- Wenn der Ordner nicht vorhanden ist oder der Mod eine neuere VERA20k benötigt, startet das Spiel ohne den Mod und sagt im Hauptmenü, warum. Um die Meldung zu stoppen, öffnen Sie Optionen, drücken Sie Mods, wählen Sie **Kein Mod** und drücken Sie **Spielen**.
- Wenn die Ladedeklarationen des Manifests ungültig sind, korrigieren Sie den benannten Eintrag und starten Sie neu. Wenn der Mod Ares erfordert, während die Einstellung auf „Aus“ steht, wählen Sie „Auto“ oder „Ein“ in den Spieloptionen, starten Sie neu und wählen Sie den Mod erneut aus. Durch die Ablehnung bleibt die gespeicherte Ares-Präferenz bestehen.
- Wenn das Spiel mit einem Mod nicht gestartet werden kann, erfolgt der nächste Start ohne, sodass Sie immer wieder zum Menü zurückkehren. Starten Sie das Spiel noch einmal, um den Mod erneut auszuprobieren.

<a id="the-game-folder"></a>
### Der Spielordner

Unter `[Paths]` in `VERA.INI` verweist `GameDir` auf den Spielordner mit den .mix-Dateien. Windows-Pfade dürfen einfache Rückstriche enthalten.

```ini
[Paths]
GameDir=C:/Games/Red Alert 2
```

Die macOS-App und das Linux-AppImage tragen `GameDir` beim Start selbst ein, solange dort kein Spiel ist. Ein Spiel, das Sie in den Ordner `ra2` im VERA20k-Ordner kopieren oder in einen Ordner darin, wird ohne Rückfrage verwendet (unter Linux ist das `~/.local/share/VERA20k/ra2`). Sonst suchen sie das Spiel und bieten den ersten gefundenen Ordner an oder öffnen eine Ordnerauswahl. Unter Linux brauchen diese Fragen Zenity oder KDialog. Ohne beide nimmt das AppImage den ersten gefundenen Ordner, außer `GameDir` nennt schon einen anderen Ordner; den behält es. Hat es kein Spiel, bittet der Fehlerbildschirm, das Spiel in diesen Ordner `ra2` zu kopieren, mit Knöpfen, die VERA20k neu starten und den Ordner öffnen.

Sie müssen nichts in diesen Ordner einfügen. Eine Datei, die Sie dort ablegen, wie Sie es für das Originalspiel tun würden, wird mit jedem Mod und ohne einen verwendet.

## Die Grundlagen

### Herausfinden, was geändert werden soll

Mods ändern die Einstellungen in den INI-Dateien des Spiels, also lesen Sie sie zunächst durch. Das meiste, was Sie brauchen, finden Sie in `rulesmd.ini` (Einheiten, Gebäude und Waffen) und `artmd.ini` (wie sie aussehen). [Eigene erstellen](#start-a-new-mod) kopiert diese und vier weitere für Sie in einen Mod-Ordner.

Sie sind in den `.mix`-Dateien des Spiels enthalten: `rulesmd.ini` befindet sich normalerweise in `expandmd01.mix` und `artmd.ini` befindet sich in `localmd.mix` innerhalb von `ra2md.mix`. Für andere Dateien:

- **Unter Windows** kann XCC Mixer diese öffnen und Dateien herauskopieren.
- **Unter macOS oder Linux** [build VERA20k](../../README.md#build-and-run) und dann `cargo run --release --bin extract-ini -- "<game folder>"` im Quellordner ausführen. Die Dateien landen in einem neuen Ordner `ini`.

Kopieren Sie diejenigen, die Sie ändern möchten, in den Ordner Ihres Mods.

[ModEnc](https://modenc.renegadeprojects.com/) erklärt, was die Tasten bewirken. Die Originalauswahl lautet `rulesmd.ini` und `artmd.ini`; Andere Root-Namen benötigen eine Deklaration in `mod.ini`.

### Eine Einheit ändern

Erstellen Sie einen Mod mit [Eigene erstellen](#start-a-new-mod), öffnen Sie dessen `rulesmd.ini` und suchen Sie den Abschnitt der Einheit, z. B. `[E1]` für den GI. Ändern Sie die gewünschten Schlüssel und lassen Sie den Rest unverändert. Dadurch wird der GI günstiger und robuster:

```ini
[E1]
Cost=100
Strength=200
```

Dann [pick the mod](#pick-a-mod). Wie im Originalspiel haben die eigenen Regeln einer Karte Vorrang vor denen des Mods.

### Kunst, Sounds, KI oder Hauptregeln ersetzen

Legen Sie Ihre Version unter demselben Namen im Ordner Ihres Mods ab, z. B. `rulesmd.ini` oder `aimd.ini`. Um neue Einheiten, Gebäude oder Waffen hinzuzufügen, fügen Sie sie wie im Original zu `rulesmd.ini` und `artmd.ini` hinzu und legen Sie ihre Grafiken im selben Ordner ab. Ein Mod, der andere Root-Namen verwendet, deklariert diese in `[Files]`.

### Zu jeder Karte hinzufügen <a id="add-to-every-map"></a>

Einige Dateien sind dafür gedacht, einer Karte hinzugefügt zu werden, beispielsweise die Teams und Auslöser einer KI. Legen Sie eine solche Datei, so wie sie vom Hersteller geliefert wird, in einem eigenen Ordner in `Mods` ab, z. B. `Mods/Stronger AI/Stronger AI.ini` und [pick that folder](#pick-a-mod). Das Spiel fügt die Datei dann der Karte jedes Scharmützels und Online-Spiels hinzu. Kampagnenmissionen, auch kooperative Missionen, und Zufallskarten können ohne sie gespielt werden.

Dies funktioniert nur, solange der Ordner nichts anderes enthält, was das Spiel liest. Neben INI-Dateien mit Namen, die das Spiel nicht verwendet, können darin Notizen und Bilder (z. B. `.txt`, `.md`, `.pdf` und `.png` oder `LICENSE`), Unterordner, `mod.ini`, `veraui.ini` und `mod-files.txt` enthalten sein. Namen, die auf `md.ini` enden, wie z. B. `rulesmd.ini` oder das `all04dmd.ini` einer Mission, gehören zum Spiel, ebenso wie die mit `[Files]` ausgewählten Dateien. Ein Ordner mit einer solchen Datei oder einer anderen, beispielsweise einem Archiv, ist ein gewöhnlicher Mod und fügt den Karten nichts hinzu. Im Protokoll des Spiels steht, welche Dateien hinzugefügt werden.

- Wenn die Karte und die Datei denselben Schlüssel festlegen, gewinnt der Wert der Datei, da Trägerraketen solche Dateien zusammenführen. Alles andere in der Datei wird hinzugefügt, Abschnitte und Schlüssel.
- Bei mehr als einer solchen Datei werden sie in der Reihenfolge ihres Namens hinzugefügt, sodass der Wert einer späteren Datei Vorrang hat.
- Eine Liste wie `[TeamTypes]` übernimmt die Einträge der Datei unter ihren eigenen Schlüsseln. Ein Eintrag unter einem Schlüssel, den die Karte bereits verwendet, ersetzt den der Karte, daher geben die zum Hinzufügen erstellten Dateien jedem Eintrag einen eigenen Schlüssel.
- Schlüssel, die nur Ares liest, funktionieren nur in einem [Ares](ares.md) Spiel.
- Das Spiel liest die Dateien einmal, wenn es startet: Starten Sie es neu, nachdem Sie eine geändert haben. Jeder in einem Online-Match benötigt die gleichen Dateien, wie bei jedem Mod.
- Wenn eine Datei nicht gelesen werden kann, benennt das Spiel sie, wenn ein Spiel beginnt. Repariere die Datei oder wähle einen anderen Mod.

<a id="add-a-map"></a>
### Eine Karte hinzufügen

Legen Sie Ihre `.yrm`-, `.map`- oder `.mpr`-Datei im Ordner `Maps` von VERA20k ab und starten Sie das Spiel neu, um sie in Skirmish zu finden. Skirmish findet auch lose Multiplayer-Dateien `.mpr` und `.yrm` direkt im Spielordner oder im Ordner des ausgewählten Mods. Legen Sie eine Karte, die einen bestimmten Mod benötigt, in den Ordner dieses Mods. Wie im Original kann eine Karte jede Regel für dieses Spiel ändern.

Neue Kartenexporte und -Downloads verwenden `.map`. Wenn Sie bereits über eine identische Kopie verfügen, verwendet VERA20k diese unter ihrem vorhandenen Namen wieder, einschließlich der Dateien `.yrm` und `.mpr`.

VERA20k unterstützt auch diese Karteneinstellungen:

- **Größere Karten:** unter `[Map]` können sich Breite und Höhe in `Size=` auf 1024 summieren.
- **Mehr Spieler:** Fügen Sie unter `[Basic]` `MaxPlayers=` mit einer Zahl von 9 bis 30 hinzu. Die Karte benötigt einen Startwegpunkt für jeden Spieler, nummeriert von 0.
- **Zerbrechliches Eis.** Setzen Sie `VeraIce=yes` unter `[Map]` auf einer Schneekarte und malen Sie dann die Kreuzung mit den gebündelten Eisplättchen. Spieler benötigen lediglich Ihre Kartendatei. Siehe [ice tile numbers, editor setup and Ice Lake](ts-ice.md#use-the-bundled-ice-in-a-map).

Wenn Sie einen Karteneditor oder ein Kartentool schreiben, enthält das [map format](map-format.md) die Details.

### Wenn eine Änderung nicht funktioniert

- Starten Sie das Spiel neu und starten Sie ein neues Spiel. Ein geladener Speicher behält die Regeln bei, mit denen er gespeichert wurde.
- Überprüfen Sie, ob das Spiel Ihren Mod verwendet. Das Hauptmenü zeigt seinen Namen und am Anfang von `logs/ra2.log` befindet sich eine Zeile, die mit `Mod in use:` beginnt.
- Überprüfen Sie Ihre Rechtschreibung. Ein falscher Name wird ohne Fehler ignoriert und Großbuchstaben zählen: `Cost=` funktioniert, `cost=` nicht.
- `;` startet einen Kommentar. `#` nicht.
- Schauen Sie in `logs/ra2.log` im VERA20k-Ordner nach.

## Mit anderen spielen <a id="playing-with-others"></a>

Ein Match beginnt nur, wenn alle die gleiche VERA20k-Version und den gleichen Build, die gleiche Karte und die gleichen ausgewählten Regeln, Grafiken und KI haben. **Geländeverformung**, das **Superwaffenlimit** und die **Gebäudeproduktionswarteschlange** müssen nicht übereinstimmen: Ein Raum spielt die seines Hosts, und ein Match, das ein Werfer startet, wird ohne die Warteschlange abgespielt. Wenn ein Mod verwendet wird, benötigt jeder auch die gleichen Theater-INIs (z. B. `snowmd.ini`) und Geländekacheln sowie die gleichen Dateien im Ordner des Mods. Jede Datei dort wird anhand ihres Namens und ihres Inhalts verglichen; ausgenommen sind `mod.ini`, `veraui.ini` und `mod-files.txt` sowie Dateien, die nur etwas anzeigen, abspielen oder mitteilen. Dazu zählen Text (`.csf`), Schriftarten (`.fnt`), Filme (`.bik`, `.vqa`), Bilder, die nur ein Bildschirm zeichnet (`.pcx`, `.png`, `.jpg`, `.jpeg`, `.bmp`, `.gif`, `.ico`, `mouse.sha`), und Dokumente (`.txt`, `.md`, `.pdf`, `.rtf`, `.htm`, `.html`, `.url`, `.log`). Ein Mod mit übersetztem Text spielt also mit dem Original. Sounds, Musik, Paletten und jedes `.mix` Archiv werden weiterhin verglichen. Der eigene Name des Ordners spielt keine Rolle, und ein Dateiname mit Buchstaben außerhalb des Klartextes zählt nur für den Inhalt der Datei. Geländeplättchen bestimmen, wie hoch der Boden ist und wohin Einheiten gehen können, daher werden Mods mit denen des Originalspiels verglichen. Ohne Mod werden Geländedateien, die Sie in den Spielordner selbst legen, wie z. B. `clear01.sno`, ein `isosnomd.mix` oder ein Kachelpaket in `expandmd06.mix`, bei einem Online-Spiel auf einer Karte, die nur die Kacheln des Originalspiels verwendet, nicht berücksichtigt: Das Spiel jedes Spielers liest dort das Originalgelände. Eine Karte, die andere Kacheln verwendet, erfordert, dass jeder über die gleichen Geländedateien verfügt, und das sagt das Spiel zu Beginn auch so. Andere Bilder und Töne werden dort nicht verglichen. Spieler, die Ihre Karte nicht haben, werden gefragt, ob sie sie herunterladen möchten, wenn sie Ihrem Online-Raum beitreten. Wenn ein Spiel nicht gestartet werden kann, weil sich die Dateien unterscheiden, wird im Spiel jedes Spielers angegeben, was es gegenüber dem Originalspiel ändert (seine Mod oder Dateien wie ein loses `rulesmd.ini`) oder dass das Original gespielt wird, sodass der Unterschied im Spiel eines anderen Spielers liegt.

Quick Match bringt Sie mit jemandem zusammen, der die gleiche VERA20k-Version verwendet, sodass das Originalspiel ohne Geländeverformung, Superwaffenlimit oder Gebäudeproduktionswarteschlange gespielt wird. Wenn ein Mod verwendet wird, werden Sie aufgefordert, zuerst **Kein Mod** im Mods-Menü auszuwählen. Es benennt auch alle Dateien im Spielordner, die die ursprünglichen Regeln ändern, z. B. ein loses `rulesmd.ini` oder ein `expandmd99.mix`, ein alter Mod, der dort zurückgeblieben ist. Die dortigen Geländedateien spielen keine Rolle: Ihre Übereinstimmungen lesen das ursprüngliche Gelände.

## Den eigenen Mod teilen

- Geben Sie den Leuten den Ordner Ihres Mods, der nur die Dateien enthält, die Sie erstellt oder geändert haben. Sie legen es in ihrem eigenen `Mods`-Ordner ab und wählen es im Mods-Menü aus.
- Sagen Sie in `mod.ini`s `Terms=`, was andere mit Ihrer Arbeit machen dürfen. Das Mods-Menü zeigt es.
- Wenn Sie möchten, legen Sie eine [Dateiliste](#a-mods-file-list) bei, damit andere erkennen, ob ihre Kopie vollständig ist.
- Jeder braucht sein eigenes Exemplar des Spiels. Teilen Sie VERA20k nicht zusammen mit den Spieldateien.
- Wenn Sie ein geändertes VERA20k-Programm teilen, müssen Sie auch seinen Quellcode teilen und ihm Ihren eigenen Namen geben. Siehe [legal notice](../../LEGAL.md).

## Mehr Details <a id="more-detail"></a>

- [INI roots and archive names](ini-roots.md): Wählen Sie Ihre eigenen Ressourcendateinamen aus.
- [Interface layout](interface-layout.md): Gestalten Sie den Spielbildschirm mit `veraui.ini`.
- [Ares](ares.md), [Phobos](phobos.md), [NPatch](npatch.md) und [Kratos](kratos.md): Was jede Erweiterung abdeckt und wie man sie einschaltet oder VERA20k damit erstellt. Die offiziellen Downloads enthalten das gesamte Ares, das die Daten eines Spiels aktiviert, und keines der anderen. Kratos ist in den ersten Zügen: der Wechsel pro Spiel und der Liegendschuss-Offset.

## Stimmt etwas nicht?

Die Kampagnen sind noch nicht abgeschlossen, also testen Sie Ihren Mod im Scharmützel. Wenn ein Mod, der nur Datendateien verändert, hier anders aussieht oder abspielt als im Original, ist das ein Fehler. Sagen Sie es uns unter [Discord](https://discord.gg/kmjRUn5m5F) oder [open an issue](https://github.com/YuriPlanet/vera20k/issues).
