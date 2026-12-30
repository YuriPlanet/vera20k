---
layout: default
title: "Externe Starts"
lang: de
---

# Externe Starts

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Ein Launcher außerhalb des Spiels startet ein Match mit `-SPAWN` und einem `spawn.ini`. Zuvor beantworten Headless-Befehle, was dieser Start benötigt: Die Version gibt an, um welchen Build es sich handelt, die Probe sagt, gegen was ein Start in dieser Installation geprüft wird, und der Befehl random-map erstellt die Datei eines Random-Map-Raums. Die Probe und der Befehl random-map werden in einem Ordner ausgeführt, dessen `VERA.INI` den Spielordner benennt; die Version benötigt keine. Jeder öffnet kein Fenster, druckt eine JSON-Zeile auf stdout und beendet 0; bei einem Fehler wird der Wert ungleich Null mit dem Grund auf stderr beendet. Das Browserpaket exportiert sie als Funktionen ([Wasm guide](wasm.md)).

## Version <a id="version"></a>

```sh
vera20k --version
vera20k --probe --version
```

Beide drucken `version` und `build_identity` (unten) der Probe und sonst nichts, ohne Spielordner, Retail-Dateien oder Regeln:

```json
{"version":"0.3.9:<network build>","build_identity":{"package_version":"0.3.9","network_build":"<sha-256>","phobos":false,"npatch":true,"target":"macos","commit":"00f524cc8…"}}
```

Bei `package_version` handelt es sich um `Cargo.toml`, die eine Veröffentlichung direkt nach ihrer Erstellung auslöst, sodass ein Entwicklungs-Build die Veröffentlichung benennt, zu der er führt. `commit` ist der Commit, den der Builder beim Erstellen in `VERA20K_COMMIT` benannt hat (der Release-Workflow tut dies), oder `null`. Weder `commit` noch `target` entscheiden, wer zusammenspielt; `version` tut es.

Ein Build vor diesem Befehl behandelt `--version` als unbekanntes Startargument und startet das Spiel, während er `--probe --version` mit einem Verwendungsfehler ablehnt. Ein Launcher, der einen solchen Build erfüllen kann, fragt mit `--probe --version` und behandelt einen Fehler als „Dieser Build kann nicht sagen“. Im Browser gibt `version()` denselben JSON-Text zurück; es benötigt keine importierten Dateien und einem Paket ohne es fehlt der Export.

<a id="probe"></a>
## Probe

```sh
vera20k --probe [--ra2-dir <dir>] [--map <map-file>] [--mod <folder> | --no-mod] [--ares Auto|On|Off] [--phobos Auto|On|Off] [--room <room-file> [--service-url <lobby>]]
```

Es meldet den Mehrspielermodus `version` (`[Settings] ExpectedVersion`) und seine Teile (`build_identity`, wie [Version](#version) ihn ausgibt). Dazu kommen der `rules_digest` des Standardmodus (`ExpectedRulesDigest`) und der Digest jedes geladenen Modus in `game_modes`. Angegeben werden außerdem die übergebene `map` (`file`, `byte_length`, `source_sha256` für `ExpectedMapDigest`, `effective_digest`) samt ihren `max_start_waypoints`, die `Side=`-Werte (`countries`), die `Color=`-Werte (`colors`) und die `campaigns`, die ein Einzelspieler-Start beginnen kann. Der Eintrag `generate_map` steht auf `true`, wenn der Build den unten beschriebenen Random-Map-Befehl kennt. Einem Build ohne es fehlt das Feld und würde das Spiel für `--generate-map` starten, also überprüfen Sie es zuerst. Bei `max_offline_houses` handelt es sich um die meisten Häuser eines Starts mit einem Menschen und ohne `[Relay]` Sektionssitze, 120, wie bei Offline-Skirmish: `AIPlayers` bis zu 119, KI-Reihen `Multi2` bis `Multi120`, Starts (`[SpawnLocations]`) und `[HouseTeams]` Nummern 0 bis 119. Jeder zweite Start bietet höchstens 30 Häusern Platz, mit Starts und Teams 0 auf 29. Ein Build, dem das Feld fehlt, bietet bei jedem Start 30 Sitzplätze. `"shared_starts": true` sagt, dass der Build [shared starts](#shared-starts) lautet; einem Build ohne es fehlt das Feld und er verweigert einen gemeinsamen Start. `"cooperative_shared_starts": true` sagt, dass er sie auch in Cooperative liest; ein Build ohne dieses Feld verweigert dort einen. Der Spielordner kommt von `VERA.INI`, es sei denn, `--ra2-dir` benennt einen, der Mod von `VERA.INI`, es sei denn, `--mod` oder `--no-mod` wählt, die Ares- und Phobos-Einstellungen von VERA.INI, es sei denn, `--ares` oder `--phobos` benennt die, die `[Settings] Ares=` oder `[Settings] Phobos=` von `spawn.ini` benennt, und [RA2 Mode](ra2-mode.md) von VERA.INI oder `-ra2`, je nach Spiel; `--generate-map` verwendet den RA2-Modus auf die gleiche Weise. Im Browser gibt `probe(map_name)` denselben JSON-Text zurück. Mit `--room` meldet die Probe zusätzlich `room`: was das Spiel einem [Online-Raum](#online-rooms) melden wird.

Der Moduskatalog ist standardmäßig `[Files] Modes` oder `MPModesMD.ini` des ausgewählten Mods. Der Standardwert des Probe ist der Lademodus 1, wenn seine Klasse Skirmish unterstützt, andernfalls der zuerst geladene Skirmish-Modus. Für einen Start, bei dem ein anderes `GameMode` ausgewählt wird, verwenden Sie den Digest dieser Zeile von `game_modes`. Benutzerdefinierte IDs werden ebenfalls gemeldet. Wenn der Katalog keinen Modus 1 hat, muss der Launcher seine gewählte ID explizit in `spawn.ini` benennen.

Für ein Offline-Gefecht (ein menschlicher Spieler, kein Abschnitt `[Relay]`) übernimmt der Launcher `offline_rules_digest` aus der gewählten Zeile in `game_modes` als `ExpectedRulesDigest`. Dieser Wert berücksichtigt auch die persönlichen Einstellungen für Produktionswarteschlangen, Original-KI und einzelne Superwaffen. Fehlt das Feld bei einer älteren Engine, lässt der Launcher `ExpectedRulesDigest` für das Offline-Gefecht weg. Netzwerkspiele verwenden weiter `rules_digest` aus dem gewählten Modus oder dem Raum.

<a id="rules-parts"></a>
### Regelteile

`rules_parts`, neben `rules_digest` und in jeder `game_modes` Zeile, ist dieser Digest in Teilen, sodass ein Launcher sagen kann, was sich unterscheidet, wenn die Digests zweier Spieler dies tun. Ein Build, dem die Feldberichte fehlen, enthält nur die Zusammenfassung. Die Teile entscheiden nie über ein Spiel: Spiele spielen zusammen, wenn ihre `rules_digest`s einverstanden sind.

```json
{"v":2,"digest":"<16 hex>",
 "files":[{"id":"rules","name":"rulesmd.ini","digest":"<16 hex>","source":"retail","changed":false},
          {"id":"art","name":"artmd.ini","digest":"<16 hex>","source":"loose","changed":true,
           "sections":["General","NUKE"],"sections_more":0}],
 "settings":{"terrain_deformation":false,"superweapon_limit":0,"ares":"auto","ares_mix":false,
             "ini_roots_stock":true,"mod":null,
             "ini":{"VERA":{"Ares":"Auto","Kratos":"Auto","NPatch":"Auto","Phobos":"Auto",
                            "RA2Mode":"no","SuperweaponLimit":"0",
                            "TerrainDeformation":"no","WasmBudget":"0"}}},
 "mod_check":null}
```

`v` ist 2: Die vereinbarte INI nennt immer `VERA.Phobos`, auch wenn Phobos aus ist.
Ein Launcher, der die Felder liest, benötigt keine Änderung; dies ist eine spätere
Form, keine neue Entscheidung.

- `digest`: die ersten 16 Hex-Ziffern des SHA-256 des Objekts als kompaktes JSON ohne `digest`, Schlüssel in der angezeigten Reihenfolge. Die gleichen Teile ergeben auf jeder Plattform den gleichen Überblick.
- `files`: ein Teil pro Komponente von `rules_digest`, in dessen Reihenfolge. Zuerst `rules` (der Regelstamm ohne die Optionsschalter, die `settings` benennen), dann `langrule` (nur beim Lesen), `art`, `ai` und `mode` (die INI des Modus; keine für einen Modus ohne eine). Es folgen `theater:<ini name>` für die INI jedes Theaters und `tiles` (die Theaterkacheln, die der Spielordner ändert). Mit einem Mod kommen `mod_files` (sein Ordner) und `map_additions` (falls vorhanden) hinzu. Ohne Mod sind die Theaterteile die Kopien, die eine Retail-Installation mit sich bringt (`source` `retail`, unverändert) und `tiles` ist `absent`: Das Originalspiel hinterlässt die Geländedateien seines Ordners bei jedem Spiel ([Networking](Networking.md)), also sind sie in keinem Teil enthalten. `name` ist der Dateiname, niemals ein Pfad; `digest` die ersten 16 Hexadezimalstellen des Digests des Teils oder `absent`; `source` `retail` (die Originalarchive), `loose` (eine Datei im Spielordner), `mix:<archive>` (ein anderes Archiv mit seinem kleingeschriebenen Namen, z. B. `expandmd99.mix`), `mod` oder `unknown`; `changed` ob es sich vom Verkaufsexemplar unterscheidet. Eine geänderte INI benennt in `sections` die Abschnitte, die sich von der Verkaufskopie unterscheiden (hinzugefügt, entfernt oder geändert), sortiert, höchstens 20, und zählt den Rest in `sections_more`. Der Teil `ai` und `rules_digest` benennen die AI INI des Spielordners. Ein Netzwerkspiel, bei dem kein Computer Platz findet, liest stattdessen die Verkaufskopie ([Networking](Networking.md)), sodass zwei Spiele, die sich nur in `ai` unterscheiden, ein solches Spiel zusammen spielen würden, obwohl ihre Digests unterschiedlich sind: Ein Launcher, der `rules_digest` vergleicht, hält sie wie zuvor getrennt.
- `settings`: Die Optionen, die das Spiel ausführt (`terrain_deformation`, `superweapon_limit`, `building_production_queue`, das nur im Einzelspielermodus bei aktivierter Option erscheint). Hinzu kommt die Ares-Einstellung, soweit der Digest sie zählt (`on` oder `off`, wenn sie entscheidet, welches Spiel geöffnet wird; `auto` für Auto und für eine Einstellung, die dasselbe Spiel öffnet wie Auto, etwa Aus ohne Mod). Außerdem: ob `ares.mix` eingebunden ist, `kratos: true`, wenn die Startregeln Kratos aktivieren, `npatch: true`, wenn irgendeine NPatch-Funktion oder -Korrektur spielt, `npatch_fixes: true`, wenn ihre Korrekturketten spielen, `phobos: true`, wenn die Startregeln Phobos spielen (jeweils im ausgeschalteten Zustand weggelassen), ob die unter `resources` genannten INI-Wurzeln und das Theatersuffix alle zu YR gehören (`ini_roots_stock`), `ra2: true`, wenn [RA2 Mode](ra2-mode.md) an ist (im ausgeschalteten Zustand weggelassen), sowie der Mod (`title` und `version` aus seiner `mod.ini`, sonst der Name seines Ordners; `version` bleibt ohne Angabe leer). Wenn ein Mod Ares erfordert oder das Spiel einen dieser INI-Roots oder -Archive unter einem anderen Namen als YR liest, benennt `resources` sie, während der Digest sie vergleicht, in Kleinbuchstaben: `requires_ares`, `roots` (Regeln, Kunst, KI, Modus und Kartenkatalog) und `archives` (Erweiterungs- und Kartenpräfixe, Multiplayer- und Themenarchive, Filmpräfix); andernfalls wird es weggelassen. Die Sound-, EVA-, Thema-, Kampagnen-, Missions- und Kartenauswahl-Wurzeln sind in keinem Teil enthalten: Der Digest vergleicht ihre Namen nicht. Eine Datei, die aus der statischen Patchtabelle eines Mods gelesen wird, trägt denselben Ressourcennamen und Digestbeitrag wie die entsprechende Deklaration in `mod.ini`. Wenn der Host Automatisierung erlaubt, enthalten die Regelteile `settings.automation_allowed: true`. Die Spielerbezeichnung lautet „Allow automation“. Bei ausgeschaltetem Schalter entfällt das Feld. `settings.ini` listet die effektiven Starteinstellungen in VERA.INI-Form auf, einschließlich der Standardwerte. Die `[VERA]`-Schlüssel sind `Ares`, `Kratos`, `NPatch`, `Phobos`, `RA2Mode`, `TerrainDeformation`, `SuperweaponLimit` und `WasmBudget`. Ein Launcher kann einen Unterschied nach Abschnitt und Schlüssel anzeigen. Um die Einstellungen des Hosts zu übernehmen, ermittelt die Probe des Spielers, welche Abschnitts-/Schlüsselpaare geschrieben werden dürfen. Unbekannte Paare werden ignoriert. Akzeptiert werden nur einzeilige skalare Zeichenketten im Format, das das Spiel für diesen Schlüssel schreibt; jeder Wert wird über einen INI-Writer zugewiesen. Danach erneut prüfen und `rules_digest` vor dem Start vergleichen. Beim Verlassen des Raums die ursprünglichen Dateieinträge des Spielers wiederherstellen und ursprünglich fehlende Schlüssel entfernen. Ein neuer Build kann einen weiteren Schlüssel über seine eigene Probe anbieten. Einstellungen aus dem Spielordner (`ares_mix`) oder aus VERA.INI (`ini_roots_stock` und `resources`) werden separat gemeldet.
- `mod_check`: mit einem Mod, der ein `mod-files.txt` trägt, wobei seine Dateien aus dieser Liste stammen (`changed`, `missing`, `extra`, jeweils höchstens 20 Pfade); andernfalls null. Es kann eine Datei benennen, die der Teil `mod_files` weglässt: eine, die nur etwas zeigt, abspielt oder erzählt, wie zum Beispiel ein `.csf` ([Networking](Networking.md)).

Das Objekt ist maximal 8192 Bytes groß: Längere Listen werden zuerst gekürzt, dann freier Text (Dateinamen, Quellen, Titel und Version des Mods, die `resources` Namen) auf 64 Zeichen, und zuletzt werden die Dateien abgeschnitten; `digest` ist immer das Objekt, wie es gesendet wurde.

Ein `-SPAWN`-Start, dessen `ExpectedRulesDigest` sich unterscheidet, schlägt wie zuvor mit dem Grund fehl, und sein `spawn_result.json` (im Browser der `spawn:finished:`-Bericht) fügt `"failure": "rules_mismatch"` und das `rules_parts` dieses Spiels für den gestarteten Modus hinzu. Ein Netzwerk-Match protokolliert sein `Rules parts:`, wenn es beginnt. Wenn die Übereinstimmung eines Launchers zu Beginn abgelehnt wird, wird auf der Verpackung des Spiels angegeben, welche Änderungen dieses Spiel gegenüber dem Originalspiel aufweist, und der Launcher zeigt die Details an.

## Gemeinsame Starts <a id="shared-starts"></a>

In jedem Modus, auch in Cooperative, können zwei oder mehr spielende Menschen denselben expliziten `[SpawnLocations] MultiN` Start schreiben. Sie kontrollieren dann gemeinsam ein Haus, wie es Spieler tun, die in VERAs eigenen Räumen den gleichen Start wählen ([Networking](Networking.md)). Der Mensch mit dem niedrigsten `SourceIndex` bei diesem Start führt es an: Das Haus spielt die `Side`, `Color` und das Team des Anführers, und die der anderen Spieler werden ignoriert. Das Haus zählt einmal, wo auch immer Häuser gezählt werden: die Starts der Karte, die unterschiedlichen Farben von bis zu acht Häusern, die zwei spielenden Teilnehmer, die ein Mehrspieler-Start erfordert (außer in Cooperative, wo beide Partner zählen), und die Teams, die der Modus zulässt. In Cooperative steht das Haus auch für den menschlichen Start, den der zweite Partner frei lässt, sodass die Einheiten und Verstärkungen der Mission für diesen Spieler trotzdem beim Paar ankommen. Jeder Spieler behält sein eigenes `SourceIndex`, Relay-Gewährung und `ResumePings` Eintritt, sodass `PlayerCount` und das 30-Teilnehmer-Limit weiterhin jeden Menschen zählen. In `spawn.ini` teilt eine KI niemals einen Start, weder mit einem Menschen noch mit einer anderen KI. Ein Zuschauer hat immer noch keinen. Überprüfen Sie zuerst `shared_starts` der Probe und für Cooperative ihr `cooperative_shared_starts`. Eine [Raumdatei](#online-rooms) setzt stattdessen alle so, wie ihr Raum sie setzt: Dort führt die Person auf der niedrigsten Zeile des Raums einen gemeinsamen Start an, mit dem Land, der Farbe und dem Team, die der Raum ihr gibt, und ein Computerspieler darf auf dem Start einer Person stehen.

<a id="random-maps"></a>
## Zufällige Karten

Ein Raum mit zufälliger Karte enthält keine Kartendatei. Es trägt den Freigabecode der Zufallskarte (`VR1-…`, das Dialogfeld „Karte generieren“ [Share Code](random-map-extras.md#tools)) und den SHA-256 der Datei, die der Host daraus erstellt hat. Jeder Spieler erstellt die Datei aus dem Code, überprüft den Digest und spielt die Datei als gewöhnliche Karte ab, mit diesem Digest als `ExpectedMapDigest`.

```sh
vera20k --generate-map (--code <VR1-…> | --sed <file>) --output <map-file> [--mod <folder> | --no-mod]
```

Die Eingabe ist in beiden Fällen ein Freigabecode oder eine `.SED`-Datei, deren Abschnitt `[RandomMap]` die folgenden Optionen enthält:

| Schlüssel | Werte |
| --- | --- |
| `Width`, `Height` | den gleichen Wert: 0 bis 3 für klein bis sehr groß, 4 bis 7 für 160, 250, 350 und 500 Zellen |
| `NumPlayers` | 2 bis 120; eine Karte für mehr als 30 Offline-Spiele |
| `Seed` | 0 bis 65535; erforderlich |
| `MapType` | 0 Archipel, 1 Kontinent, 2 Teamkontinent, 3 Binnenland, 4 Gebirgsland |
| `Theater` | 0 gemäßigt, 1 Schnee, 2 Stadt, 3 Wüste |
| `VeraFair` | `yes` für Fair Starts |
| `Ruggedness`, `WaterAmount`, `Tiberium`, `TiberiumLayout`, `Vegetation`, `Resources`, `Time`, `Accessibility`, `RegionSize` | optional, da die Schieberegler des Dialogs |
| `VeraUrban`, `UrbanPresence` | `yes` und 0 bis 100 für Urban Presence (der Schieberegler „Gebäude“) |
| `VeraTechBuildings`, `VeraDerelicts`, `VeraDamage`, `VeraCivilians`, `VeraAnimals`, `VeraWild` | optional, 0 bis 100, da die Schieberegler der Registerkarte „Neutral“ |
| `VeraOreVariant`, `VeraTownVariant`, `VeraTownStyle`, `VeraCountryside`, `VeraLandmark`, `VeraFences`, `VeraRoads`, `VeraRuins`, `VeraBaseRoom`, `VeraSeaAccess`, `VeraFairTech`, `VeraCentreGems`, `VeraMood` | optional, da die [Extras](random-map-extras.md); weggelassen oder 0 ist aus oder Original |

Außerhalb des Bereichs liegende Zahlen werden geklemmt, während der Dialog sie klemmt. Ein Theater außerhalb von 0 bis 3 und eine Karte, auf der nicht jeder Spieler platziert werden kann, werden abgelehnt. Jede Option und jedes Extra, das der Dialog „Karte generieren“ bietet, wird mit der Bedeutung des Dialogs angenommen; das Urban-Areas-Kästchen von Ares wird nicht gelesen, da die Optionen ohne Ares aus dem Code stammen. Die Generierung verwendet denselben Standardmodus und seine Regeln wie das Probe. Wenn dieser Modus keine zufälligen Zuordnungen zulässt, meldet die Generierung die Modus-ID und lehnt die Anfrage ab.

Es schreibt die Karte in `--output` und ersetzt diese Datei erst, wenn die neue vollständig ist: eine Multiplayer-Karte namens `Random Map <seed>` mit Vorschau und Startheader. Dann wird gedruckt

```json
{"code":"VR1-…","sha256":"<64 hex digits>","byte_length":123456,"seed":4242,"players":2}
```

`code` ist der Code der Optionen, wie dieser Build ihn schreibt, `sha256` der Digest der Datei in Kleinbuchstaben hexadezimal, `seed` der Startwert der Optionen (Fair Starts hat die Karte möglicherweise aus einer späteren Karte erstellt) und `players` die Starts, die die Karte enthält, also die Spieleranzahl der Optionen.

Die Datei hängt nur von den Optionen, dem Generator dieses Builds und den Dateien des Spiels ab, sodass dieselbe Eingabe unter Windows, macOS, Linux und im Browser dieselben Bytes erzeugt. Die Dateien eines Mods würden es ändern: Räume passieren `--no-mod`. Die Ares-Einstellung und Optionsschalter von VERA.INI werden nicht gelesen. Eine andere VERA-Version erstellt möglicherweise eine andere Karte aus demselben Code, die dann von der Digest-Prüfung gemeldet wird.

Im Browser nimmt `generate_map(input)` den Code oder den Text `.SED` und gibt eine Zusicherung von `{ report, bytes }` zurück: `report` ist die JSON-Zeile oben und `bytes` die Datei. Es liest die mit `import_file` importierten Retail-Dateien, niemals einen Mod, und weist mit einem `Error` zurück und sagt, was falsch sei. Nennen Sie es vor einem Start oder zwischen Starts als `probe`. Sobald der Host auf dem Thread-Paket auf `initThreadPool` gewartet hat, wird es auf einem Pool-Worker ausgeführt und der Thread der Seite wird fortgesetzt. Andernfalls läuft es im Thread der Seite, den es hält, bis die Karte erstellt wird.

## Online-Räume <a id="online-rooms"></a>

Ein Launcher kann Spieler in einen Raum der Online-Lobby von VERA20k setzen ([lobby protocol](lobby-protocol.md)), neben Spieler, die ihm im Spiel beigetreten sind. Er hält die Sitzung des Raums und übergibt sie beim Start des Matches dem Spiel in `[Relay]` (`ServiceUrl`, `Token`), wie bei jedem Relay-Match. Zwei optionale Schlüssel lassen das Spiel den Raum so spielen, wie es das Spiel eines Spielers aus der Lobby des Spiels tut:

```ini
[Relay]
Room=room.json   ; the room's options, in spawn.ini's folder
Cursor=4096      ; where the launcher stopped reading the session's events
```

`Room` nennt eine Datei im Ordner von spawn.ini (ein Name ohne Ordner, höchstens 256 KiB) mit `official_ruleset` und `options` des Raums, wie die Lobby sie zuletzt gesendet hat:

```json
{"official_ruleset": {"version": "…", "source_sha256": "…", "byte_length": 0, "files": […]},
 "options": {"launch": {…}}}
```

Andere Felder werden ignoriert. Der Start wird gelesen, wie ein Spieler aus der Lobby des Spiels ihn liest, daher wird ein Raum abgelehnt, den dieser Build nicht spielen kann. Ebenso ein Kampagnenraum (eine erstellte Kampagne oder Co-op), dessen Kampagne `spawn.ini` nicht verlangen kann. Mit der Datei

- spielt das Spiel den `GameMode` des Raums mit dessen Moduseinstellungen und lehnt ein `spawn.ini` ab, das einen anderen Modus nennt;
- spielt es die Optionen des Raums vollständig, wie die Spiele der Spieler aus der Lobby des Spiels, statt dessen, was die Optionsschlüssel von `spawn.ini` sagen (sie müssen trotzdem gültig sein), denn die Welt jedes Spielers hasht sie. Dazu gehören die [Host-Regeln](Networking.md#room-rules), Verbote, No Harvester Auto-Attack und die Teams-Einstellung des Raums, für die `spawn.ini` keine Schlüssel hat, statt der eigenen Regeln des Spielers. Die Spielgeschwindigkeit des Raums muss der Uhr des Relays entsprechen;
- setzt es alle so, wie der Raum sie setzt, statt der Spieler, Computerspieler, Zuschauer und Teams aus `spawn.ini`: auf die Zeilen und Starts, die der Host des Raums ihnen gab und an die die Startprüfung jedes Spielers sie bindet, und mit der eigenen Farbe der Zuschauer, nach der jedes Spiel die Häuser ordnet. Ein Computerspieler, den der Raum auf den Start einer Person setzt, erhält diesen Start, und die Person startet auf einem anderen, in einem Raum mit gesetzten Teams neben ihm, wie in den Spielen der Spieler aus der Lobby des Spiels. Die Menschen aus `spawn.ini`, Zuschauer eingeschlossen, müssen die des Raums in `SourceIndex`-Reihenfolge sein (der Reihenfolge von `game_started` der Lobby), und nur `SourceIndex` bestimmt den Platz des lokalen Spielers; die eigenen Plätze aus `spawn.ini` müssen trotzdem gültig sein. Ein Raum, dessen Host ein zufälliges Land oder eine zufällige Farbe offen ließ, wird abgelehnt, und die Meldung nennt den Platz: Hosts legen sie vor dem Start fest;
- benennt es die Karte wie der Raum (`selected_map_file`), weil die Welt jedes Spielers diesen Namen hasht, außer in einem Random-Map-Raum (unten);
- lädt es den [offiziellen Regelsatz](../en/lobby-protocol.md#official-online-rulesets), den die Lobby festgelegt hat: aus dem Spielordner, wenn dessen Dateien dazu passen, sonst aus dem Ordner `OfficialRules/` des Profils, in dem die Lobby des Spiels und die Probe Downloads ablegen. Das Spiel selbst lädt nichts herunter: Ohne die Dateien lehnt es den Start ab und sagt das;
- prüft es danach `ExpectedRulesDigest` gegen die Regeln, die es spielt.

Ohne `Room` spielt das Relay-Match eines Launchers wie bisher die eigenen Regeln jedes Spielers. Ein Spiel, das ein abgestürztes ersetzt (`ResumeCursor`), und ein [Beobachter](#watching) des Matches des Raums brauchen dasselbe `Room`, denn auch ihre Welten spielen die Regeln des Raums.

`Cursor` ist das letzte Lobby-Ereignis, das der Launcher in der Sitzung gelesen hat. Das Spiel liest danach weiter, spielt also weder die Ereignisse des Launchers erneut ab noch fragt es nach solchen, die die Lobby nicht mehr hält. Fehlt er, ist er wie bisher 0; zusammen mit `ResumeCursor`, nach dem ein zurückkehrendes Spiel stattdessen liest, wird er abgelehnt.

Beendet ein anderer Spieler das Match, während dieses Spiel es lädt, sagt das Spiel es seinem Spieler in einem Fenster. Nach dem OK, spätestens nach 15 Sekunden, sendet es `finish` und beendet sich mit dem Ergebnis `disconnected`. Ein Spiel, das fertig geladen hat und auf die anderen wartet, sagt es im Fenster des Matches selbst und wartet auf das OK.

Die Lobby-Befehle des Spiels tragen `request_id`s unter einem Präfix, das es zufällig zieht, sodass sie nie die des Launchers oder eines anderen Spiels derselben Sitzung wiederholen (die Lobby beantwortet eine wiederholte ID, ohne zu handeln, oder lehnt sie ab). Hat die Lobby den Ereignisverlauf der Sitzung verloren, verwendet das Spiel die Sitzung nicht mehr und überlässt sie dem Launcher, statt sie abzumelden. Mit `Room` trägt sein `finish` den [`network_quality`](lobby-protocol.md)-Bericht eines gespielten Matches, denselben wie in `spawn_result.json`. Ohne `Room`, für den eigenen Spieldienst eines Launchers, sagt `finish` stattdessen, ob alle Gegner gegangen waren (`opponents_left`); ein Dienst, der dieses Feld ablehnt, erhält dasselbe `finish` noch einmal ohne es.

Die Probe eines Raums sagt, was das Spiel ihm melden wird:

```sh
vera20k --probe [--map <map-file>] --room <room-file> [--service-url <lobby>]
```

Der Bericht enthält dann zusätzlich

```json
"room": {"rules_digest": "<64 hex digits>", "official_rules_version": "…", "official_rules_digest": "<64 hex digits>"}
```

`rules_digest` ist der Regel-Digest unter dem offiziellen Regelsatz und den Host-Regeln des Raums. Schreiben Sie ihn als `ExpectedRulesDigest` und senden Sie ihn mit `official_rules_version` und `official_rules_digest` in `ready`, `map_status` und `start` des Raums, wie es die Lobby des Spiels tut: Die Lobby startet das Match nur, wenn diese Werte zu ihrer Festlegung passen und der `rules_digest` jedes Spielers übereinstimmt. Führen Sie die Probe erneut aus, sobald sich die Optionen oder die Festlegung des Raums ändern. Liegen die festgelegten Dateien weder im Spielordner noch in `OfficialRules/`, nennt `--service-url` die Lobby, von der sie geholt werden (ein `https://`-Origin oder `http://` auf diesem Computer); die Probe prüft sie und legt sie für das Spiel in `OfficialRules/` ab, oder schlägt fehl, wenn sie das nicht kann. Ohne die Option schlägt die Probe fehl und sagt das. Die `probe` des Browsers nimmt keinen Raum.

In einem Random-Map-Raum hashen die Spieler aus der Lobby des Spiels die Zufallskarten-Auswahl des Raums, während das Spiel eines Launchers die erzeugte Datei unter ihrem eigenen Namen spielt. Ihre Digests unterscheiden sich, daher startet die Lobby keinen Random-Map-Raum, der beide mischt; einer, dessen Spieler alle einen Launcher verwenden, spielt.

## Aufpassen <a id="watching"></a>

Ein Launcher kann ein Spiel starten, das ein Spiel vom ersten Frame an beobachtet, ohne daran teilzunehmen. Sein `spawn.ini` ist derjenige, den der Mensch mit dem niedrigsten `SourceIndex` (Quelle 0) erhält, mit den gleichen `[Settings]`, `[OtherK]`, KI-Reihen, `[IsSpectator]` und Teams und `PlayerCount`, wobei jeder Mensch gezählt wird, einschließlich der Zuschauer. Nur `[Relay]` unterscheidet sich:

```ini
[Relay]
Address=203.0.113.5:5000
MatchId=<the match's UUID>
PlayerId=<the watcher's UUID>
Ticket=<a version 3 watch ticket, base64url>
PacketKey=<base64url>
PayloadKey=<the match's payload key>
OrderingCertificate=<the match's certificate>
ServiceUrl=https://match.example.com
Token=<the watcher's watch token>
GatewayUrl=wss://gateway.example.com   ; optional
AdmissionTimeout=60                     ; optional
```

Das Ticket allein macht das Spiel zu einem Beobachter (Relay README „Watchers“): Das Ticket eines Spielers startet einen Spieler, Byte für Byte wie zuvor. `ResumePings`, `ResumeCursor` und `Federation` werden mit einem Beobachtungsticket abgelehnt: Ein Beobachter schließt sich einem Relay an und niemand kehrt zurück. Das Ticket und das Zertifikat müssen `MatchId` sein und das Zertifikat muss alle `PlayerCount` Menschen nennen.

Ein Kampf zwischen einem Menschen und einer KI ist nur sichtbar, wenn das Relay dies anordnet: Ihr Zertifikat muss ein `VO2C` sein, das als „Alleine bestellt“ markiert ist (`OrderingCertificate::ordered_alone`, Flags Bit 1, siehe [Watching](Networking.md#watching)). Ohne die Markierung führt das Spiel des Spielers seinen Befehle lokal aus, das Relay startet das Spiel nie und der Start eines Beobachters schlägt fehl, sobald seine Zulassungswartezeit abgelaufen ist. Damit spielt der Spieler wie in jedem Relay-Spiel über das Relay, und sein Beobachter, dessen Verbindungen keine andere Quelle enthalten, nimmt wie immer den Platz der Quelle 0 ein.

Die Welt des Beobachters steht auf dem Platz von Quelle 0, weil eine Welt ein aktuelles Haus braucht, der Beobachter aber keiner der Spieler ist: Sie beginnt in der Seitenleiste des Beobachters, die jeden Spieler auflistet und die gesamte Karte sieht, und Tab verschiebt sie in die Ansicht jedes Spielers und zurück, wie es [online lobby's watcher](Networking.md#watching) tut. Es kontrolliert nichts: seinen Befehle werden verworfen und es sendet nichts in die Uhr des Spiels (`SequencedSession`). In der Seitenleiste des Beobachters ist kein Urteil des Hauses zu hören. Sein Relay lässt ihn herein, sobald das Spiel begonnen hat, und wird protokolliert. Bis dahin bleibt der Handshake unbeantwortet und das Spiel versucht es erneut für bis zu 240 Sekunden (oder `AdmissionTimeout`, falls länger), dann schlägt der Start fehl. Anschließend liest es das Spiel vom ersten Frame an mit hoher Geschwindigkeit, bis es aufgeholt hat, und spielt mit den Spielern weiter.

`Token` dient nur zur Erneuerung des Watch-Tickets, das, wie das eines Spielers, höchstens 300 Sekunden gültig ist: Sobald das Relay den Beobachter hereingelassen hat, dann 150 Sekunden nach jeder Gewährung und alle 10 Sekunden, bis einer kommt, fragt das Spiel `GET {ServiceUrl}/v1/events?after=<cursor>` nach, was mit einem `watch_renewed`-Ereignis, `{"match_id": "…", "relay": {"address", "ticket", "packet_key", "payload_key", "ordering_certificate"}}`, antwortet. Ein Beobachter sendet nichts anderes an den Match-Dienst: keinen Befehl, keinen Bericht, `finish`, `leave` oder `logout`, und er ignoriert jedes andere Ereignis. Eine Ablehnung (401, 403, 409 `unknown_match` sobald das Spiel beendet ist, alle 4xx außer 408 und 429) stoppt die Polls endgültig; bei einem Netzwerkfehler wird 408, 429 oder 5xx erneut versucht.

Das Spiel endet von selbst, ohne Punkteseite, sobald das Spiel entschieden ist oder jeder Spieler es verlassen hat oder wenn der Beobachter es schließt (Esc). Sein `spawn_result.json` sagt `"watch": true`, mit `result` immer `quit` und nicht `source_index`. Das Protokoll nennt den Start `Relay spawn: … watch=true`, sagt `External launch: match on screen at frame N`, sobald das Spiel auf dem Bildschirm zu sehen ist, und dann `External launch: frame N` alle 900 Frames, die ein Beobachter schnell passiert, während er aufholt.

`tools/spawn/run.sh relay` mit `WATCHERS=N` startet N solcher Beobachter neben seinen Spielern, sobald das Spiel von p0 auf dem Bildschirm angezeigt wird ([tools/spawn/README.md](../../tools/spawn/README.md)).
