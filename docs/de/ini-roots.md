---
layout: default
title: "INI-Roots und Archivnamen"
lang: de
---

# INI-Roots und Archivnamen <a id="ini-roots-and-archive-names"></a>

[English](../ini-roots.md) · [简体中文](../zh-CN/ini-roots.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Mod kann seine Regeln, Kunst, KI und Kataloge in `mod.ini` benennen. Das Spiel liest diese Namen über die vorhandenen Loose-File- und MIX-Loader. Archivnamen sind getrennt: Durch die Änderung eines INI-Namens wird nicht geändert, welche Archive gemountet werden. Es gibt keine integrierten benannten Mod-Profile oder Vermutungen, die auf dem Namen eines Ordners basieren.

## Die Dateien eines Mods <a id="a-mods-files"></a>

Platziere `mod.ini` direkt im Ordner des Mods und [select the mod](modding.md#pick-a-mod). Zum Beispiel:

```ini
[Mod]
Name=Example Mod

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

Jeder Abschnitt ist optional. Ein Mod ohne Ladedeklarationen kann seine herkömmlichen Dateien wie unten beschrieben verwenden. Bei `[Files]` verwenden ausgelassene Einträge die unten aufgeführten Standardnamen, unabhängig von den benutzerdefinierten Namen des Hosts. Regeln, Kunst und KI müssen dann alle in nicht leere, lesbare Dateien aufgelöst werden, bevor der Ladevorgang fortgesetzt wird.

| `[Files]` Schlüssel | Standard | Gelesen von |
| --- | --- | --- |
| `Rules` | `rulesmd.ini` | Geordnetes Szenario Regeln werden geladen |
| `Art` | `artmd.ini` | Feste Kunstdefinitionen |
| `AI` | `aimd.ini` | KI-Definitionen, erweitert um die Karte |
| `Sound` | `soundmd.ini` | Ungeschichtete Klangdefinitionen |
| `Eva` | `evamd.ini` | Ungeschichtete EVA-Definitionen |
| `TheaterSuffix` | `md` | Theatersteuerungs-INIs, wie z. B. `snowmd.ini` |
| `Theme` | `thememd.ini` | Themenkatalog |
| `Battle` | `BATTLEMD.INI` | Kampagnenkatalog |
| `Mission` | `MISSIONMD.INI` | Missionsmetadaten |
| `MapSelect` | `MAPSELMD.INI` | Phasen der Kampagnenkartenauswahl |
| `Modes` | `MPModesMD.ini` | Scharmützel- und Netzwerkmodus-Liste |
| `MapCatalog` | `missionsmd.pkt` | Der erste Multiplayer-Kartenkatalog |

Dies sind einfache Basisnamen: keine Verzeichnispfade oder Platzhalter. `MapCatalog` erfordert einen `.pkt` Namen; die anderen Dateieinträge erfordern `.ini`. `TheaterSuffix` akzeptiert nur Buchstaben und Ziffern. Es ersetzt das `MD` in den INI-Namen der Theatersteuerung, nicht die MIX-Namen des Theaters. Wenn die ausgewählte Theater-INI nicht vorhanden ist, versucht der vorhandene Loader den Standardnamen.

Die Katalogformate bleiben gleich. `Modes` liest die nativen MPModes-Abschnitte und -Zeilen; `MapCatalog` liest die `[MultiMaps]` PKT-Abschnitte und die Abschnitte pro Karte. Durch die Benennung der unabhängigen Einstellungsdatei eines Launchers wird deren Format nicht konvertiert. Loose Skirmish überprüft nach dem ersten Katalog lose PKT-Kataloge, YRO-Archive und Multiplayer-Karten.

Optionale Kataloge behalten ihr bestehendes Verhalten bei fehlenden Dateien bei. Sound und EVA können leere Kataloge erzeugen; Fehlende Kampagnen- oder Missionsdateien werden nicht zu Standardkampagnendaten. Durch die Auswahl eines anderen Stammverzeichnisses wird keine Unterstützung für einen nicht implementierten Gameplay-Schlüssel hinzugefügt.

## Klassische Red Alert 2-Ordner-Mods <a id="classic-red-alert-2-folder-mods"></a>

Für einen ausgewählten Mod ohne Ladedeklarationen oder einen CnCNet-Client-Katalog sucht VERA im Mod selbst nach `rules.ini`, `art.ini`, `ai.ini` oder `mpmodes.ini`, einschließlich standardmäßig nummerierter `expandNN.mix`-Archive. Die RA2-Familie wird nur dann ausgewählt, wenn das Paket keine entsprechenden Yuri’s Revenge-Wurzeln oder nummerierten YR-Erweiterungsarchive enthält. Ein explizites benutzerdefiniertes INI-Profil hat Vorrang.

In dieser Familie werden `rules.ini`, `art.ini` und `ai.ini` durch die normale Mod- und Installationssuche aufgelöst. `mpmodes.ini` benennt die eigentlichen Modus-INIs und Skirmish verwendet `missions.pkt` und `multi.mix` für den klassischen Kartenkatalog. Wenn Sie **Kein Mod** auswählen, kehren Sie zu den konfigurierten Installationsstandardwerten zurück.

## Archivnamen <a id="archive-names"></a>

`[Archives]` ändert Namen in den vorhandenen Startup-Slots:

| Schlüssel | Standard | Ausgewählte Dateien |
| --- | --- | --- |
| `ExpansionPrefix` | `expandmd` | Präfix plus `99.mix` bis `00.mix` |
| `MapPrefix` | `mapsmd` | Nummerierte Kartenmedien oder die `*.mix`-Dateien des Präfixes im CD-Modus |
| `Multiplayer` | `multimd.mix` | Multiplayer-Archiv |
| `Theme` | `thememd.mix` | Erweiterungsthemenarchiv |
| `MoviePrefix` | `movmd` | Nummerierte Filmmedien oder die `*.mix`-Dateien des Präfixes im CD-Modus |

Präfixe akzeptieren ASCII-Buchstaben, Ziffern, `_` und `-`. Die beiden Dateinamen verwenden dieselben Zeichen, gefolgt von `.mix`, und können keine Windows-Geräte benennen. Pfade, leere Namen und Platzhalter werden abgelehnt.

Die Mount-Befehl und die Fallback-Regeln ändern sich nicht. Erweiterungen werden weiterhin in absteigender numerischer Befehl bereitgestellt. Die Native-Language-, Master-, Cache-, Local-, Audio-, Conquer- und Cameo-Slots behalten ihre Namen. Ares behält seine eigenen Archivordnungsregeln bei. Nummerierte Karten- und Filmmedien behalten ihre Basis-Fallbacks `mapsNN.mix` und `moviesNN.mix` und VERA fügt nach dem ausgewählten Erweiterungsthemenarchiv weiterhin `theme.mix` hinzu. Es wird kein verzeichnisweiter Archivscan hinzugefügt.

`[Extensions] Ares=yes` deklariert eine Anforderung, bevor der Start eine Spiel-INI liest. Wenn die Ares-Einstellung des Spielers auf „Auto“ eingestellt ist, wird für diesen Start der Ares-Wert verwendet. Off lehnt den Mod ab und erklärt, wie man ihn aktiviert. Die gespeicherte Player-Einstellung bleibt unverändert. Siehe [Ares](ares.md#the-ares-setting). Eine Deklaration lädt keine DLL und stellt keine fehlenden Dateien bereit. Ares ist derzeit die unterstützte Deklaration. Jede andere als erforderlich markierte Erweiterung wird abgelehnt, anstatt stillschweigend ignoriert zu werden.

Der Prozess-Asset-Eigentümer friert die ausgewählten Dateien und Archivnamen ein. Die Wiederherstellung nutzt dieselbe Auswahl, anstatt ein geändertes Manifest erneut zu lesen oder anhand neu verfügbarer Dateien zu raten. Starten Sie neu, nachdem Sie die Definition eines Mods geändert haben.

## Host-Konfiguration <a id="host-configuration"></a>

Ohne die `[Files]`-Deklaration eines Mods kann `config.toml` INI-Roots auswählen:

```toml
[ini]
profile = "custom"
rules = "example-rules.ini"
art = "example-art.ini"
ai = "example-ai.ini"
sound = "example-sound.ini"
eva = "example-eva.ini"
theater_suffix = "example"
theme = "example-theme.ini"
battle = "example-battle.ini"
mission = "example-mission.ini"
mapsel = "example-mapselect.ini"
modes = "example-modes.ini"
map_catalog = "example-maps.pkt"
```

`yr` ist das Standardprofil und verwendet das Standard-Triplett. `custom` erfordert alle drei Regel-/Art-/KI-Namen. `auto` validiert das Stammtriplett; Es wird kein Mod entdeckt. Die optionalen Einträge verwenden dieselben Standardeinstellungen und dieselben Validierungen wie `[Files]`. Host-`[ini]`-Einstellungen wählen keine Archivnamen aus.

## Inspektion <a id="inspection"></a>

Verwenden Sie dieselbe Definition mit dem Asset-Tool:

```text
asset ini-roots --ra2-dir <game directory> --mod-dir <mod directory>
asset ini-get TEST Voxel --domain art --reader bool --default false --ra2-dir <game directory> --mod-dir <mod directory>
```

`--mod-dir` liest das `mod.ini` dieses Ordners, überlagert seine Dateien und wendet seine Erweiterungsanforderung an. Der ausgewählte Mod des Desktops wird nicht verwendet. Ohne sie verwenden INI-Befehle die `[ini]`-Einstellungen des Hosts, es sei denn, `--ini-profile yr|auto|custom` ersetzt sie als Einheit. Ein benutzerdefiniertes CLI-Profil muss `--rules-ini`, `--art-ini` und `--ai-ini` zusammen bereitstellen.

`ini-roots --all-mixes` bleibt eine explizite, nur auf Tools beschränkte, umfassendere Suche, nicht die Bereitstellungsrichtlinie des Spiels. Quellnamen und Hashes beschreiben verbrauchte Eingaben; Sie stellen keine Kompatibilität mit einem ganzen Mod her.

## Quelle und Umfang <a id="source-and-scope"></a>

baixiong443 hat die Root-Auswahl aus den ra2-Mono-Dateien `Ra2.Shared/GameConfig.cs`, `Ra2.IO/GameIniLoader.cs` und `Ra2.IO/IniMerger.cs` angepasst. VERA behält eine Wurzel pro Familie. Der Autor hat die Adaption unter VERAs GPLv3 beigesteuert. [Original contribution](https://github.com/YuriPlanet/vera20k/commit/abe98da40b836f73de99902bc109f1aa43ce14af)

[Include and inheritance](ini-directives.md) wird an der ausgewählten Quellgrenze ausgeführt, wenn das Spiel [Ares way](ares.md) liest, oder in einem `phobos` Build. Für die Ressourcenauswahl selbst ist keine Erweiterungserstellungsfunktion erforderlich. Das native Archiv und die Layer-Befehl bleiben Eigentum der vorhandenen Loader.
