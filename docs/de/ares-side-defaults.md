---
layout: default
title: "Ares fällt auf der vierten Seite aus"
lang: de
---

# Ares fällt auf der vierten Seite aus <a id="ares-fourth-side-defaults"></a>

[English](../ares-side-defaults.md) · [简体中文](../zh-CN/ares-side-defaults.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Spiel, das `ares.mix` ausliefert, liest diese Schlüssel in jedem Build ([Ares](ares.md)). Andere Spiele behalten ihr Drei-Seiten-Verhalten bei.

`[Sides]` registriert bereits eine beliebige Anzahl von Nebenidentitäten; Das `Side=` eines Landes wählt eines aus. Ares 3.0 fügt jeder zugewiesenen Seite ein `SideExt` hinzu. Für eine vierte oder spätere Seite fallen die Getter auf die alliierten Bestandswerte zurück, während die eigene Sektion einer Seite sie ersetzen kann:

| Schlüssel | Standard auf der vierten Seite (Ares 3.0) | Verbraucher |
| --- | --- | --- |
| `Crew` | `[General] AlliedCrew` | `sim::crew_survival` |
| `Engineer` | `[General] Engineer` | Bauingenieur |
| `Technician` | `[General] Technician` | Rolle eines bewaffneten Überlebenstechnikers |
| `DefaultDisguise` | `[General] AlliedDisguise` | Spionage-/Perma-Verkleidungskonstruktion, GetDisguise |
| `SurvivorDivisor` | `[General] AlliedSurvivorDivisor` | Anzahl der Gebäudeüberlebenden |
| `AI.BaseDefenses` | `[AI] AlliedBaseDefenses` | KI-Basisverteidigungskandidaten |
| `AI.BaseDefenseCounts` | `[General] AlliedBaseDefenseCounts` | BasePlan Neuberechnung/Preflight |
| `ParaDrop.Types` + `ParaDrop.Num` | `[General] AllyParaDropInf/Num` (beide Schlüssel erforderlich) | generischer Paradrop, hinter dem [country layer](ares-country-paradrop.md) |
| `ParaDrop.Aircraft` | `PDPLANE` wurde bei der SideExt-Initialisierung behoben; `none` fällt auf `PDPLANE` | zurück Paradrop-Flugzeug |
| `Parachute.Anim` | nicht gesetzt: der vorhandene `[General] Parachute=` / NPSE `VehicleParachute=` Besitzer; `none`: `PARACH` | angebrachtes Vordach |
| `ToolTipColor` | `164,210,255` | Tooltip-Text/Rahmen im Spiel |
| `GraphicalText.Image` + `GraphicalText.Palette` | nicht gesetzt: InitGames Literal `GRFXTXT.SHP` / `.PAL` | Sieg/Niederlage-Banner (`app::presentation::outcome_banner`) |
| `CampaignScore.Background` / `.Transition` / `.Animation` / `.Palette` | die Seitenreihe von `SideExt::initialize` (Alliierte `ASCRBKMD/ASCRTMD/ASCRAMD` + `ASCORE.PAL`, sowjetische `SSCRBKMD…` + `SSCORE.PAL`, Juri und spätere Seiten `SYCRBKMD…` + `YSCORE.PAL`) | Kampagne StandaloneScore-Kunst (`render::main_menu_shell_chrome::build_campaign_score_art`) |
| `MultiplayerScore.Background` / `.Palette` | `MPASCRNL.SHP` + `MPASCRN.PAL`, `MPSSCRNL.SHP` + `MPSSCRN.PAL`, `MPYSCRNL.SHP` + `MPYSCRN.PAL` | Bildschirmkunst für die Skirmish-Partitur (`build_score_art`) |
| `MultiplayerScore.Bars` | `mpascrnlbar~~.pcx` / `mpsscrnlbar~~.pcx` / `mpyscrnlbar~~.pcx` | die zehn Partiturbänder; das erste `~~` erhält die zweistellige Bandnummer |
| `CampaignScore.UnderParTheme` / `.OverParTheme` | `SCORE` | Thema: Der Kampagnendialog `0x103` beginnt bei `WM_INIT`, ausgewählt durch denselben `0x6C9231` Vergleich wie die Rangfolgen |
| `DialogBackground.Image` + `.Palette` | nicht gesetzt: der Bestand `PUDLGBGN/A/S/Y.SHP` mit `DIALOG(N/Y).PAL` daneben | Die drei Seitenschlitze des Shell-Dialogs Chrome |
| `MultiplayerScore.WinTheme` / `.LoseTheme` | `SCORE` | Thema: Der Scharmützel-Dialog `0x108` beginnt, ausgewählt auf der Flagge des lokalen Spielers `HouseClass+0x1F5` besiegt |
| `MessageTextColor` | Laufzeit ColorScheme 21 (`[Colors]` Eintrag 10) | Map-Aktion 11 Nachricht |
| `Sidebar.MixFileIndex` | 1 | Seitenleiste MIX |
| `Sidebar.YuriFileNames` | nein | Dateinamen der Seitenleiste |
| `EVA.Tag` | Index 0 (Alliierte) | EVA-Warteschlange |

Jeder Score-Name wird einzeln ersetzt, so wie `0x1002F270` jedes SideExt-Feld über den GameMD-Puffer kopiert, sodass ein Ares-Spiel niemals die 640-weiten `*SM.SHP`-Formen auswählt: `SideExt::initialize` enthält immer einen mittleren Namen. Der SideExt-Reader behält auch `HunterSeeker` bei, das beim Hunter Seeker-Start ([ares-hunter-seeker.md](ares-hunter-seeker.md)) lautet. `DialogBackground.*` speist den Shell-Dialog chrome: Der Hook bei `0x622223` (Körper `0x1002FB50`) ersetzt das Bild und die Palette der Seite durch die drei seitlich ausgewählten Hintergründe, während beide geladenen Slots nicht null sind, und wird bei `0x62226A` fortgesetzt; Der Zweig ohne Sitzung bei `0x62225F` bleibt `PUDLGBGN.SHP`, da der Hook ihn nicht patcht. Der Game-Load-Writer `0x1002ECC0` füllt jeden Slot nur, wenn sein Name festgelegt und die Datei geladen wird, sodass eine fehlende oder nicht ladbare Datei die Aktienauswahl beibehält. `GraphicalText.*` wird vom Sieges-/Niederlage-Banner verbraucht: `Game_LoadUI_LoadSideData` (`0x1002F4A0`) lädt die beiden Dateien der lokalen Seite über den Writer bei `0x1002ECC0` in die Overlay-Slots, und der Draw-Hook `0x1002FAD0` (Patch-Site `0x6D4E79`) liest jeden Slot über `0x1002DF00` / `0x1002DF10`, die auf das Literal von InitGame zurückgreifen `GRFXTXT` Oberfläche pro Schlitz.

## Lesersemantik <a id="reader-semantics"></a>

`SideExt::constructor @ 0x1002D9F0` belässt die Felder auf ihren Null-/`-1` Mitgliedsstandardwerten. `SideExt::initialize @ 0x1002E190` wendet die oben genannten ID-Standardwerte auf den ersten erreichten Durchgang an. Der Reader bei `0x1002E450..0x1002EA4C` liest dann die aktuelle INI in nativer Befehl:

`AI.BaseDefenseCounts`, `AI.BaseDefenses`, `Crew`, `Engineer`, `Technician`, `DefaultDisguise`, `EVA.Tag`, `Parachute.Anim`, `ParaDrop.Aircraft`, `ParaDrop.Types`, `ParaDrop.Num`, `Sidebar.MixFileIndex`, `Sidebar.YuriFileNames`, `ToolTipColor`, `SurvivorDivisor`, `MessageTextColor`, `HunterSeeker`, dann die Noten-/Grafik-/Dialogtasten.

Jeder Reader behält sein aktuelles Feld, wenn ReadString 0 zurückgibt, sodass ein fehlender oder leerer Schlüssel sowie ein unbekannter Typ- oder Schemaname erhalten bleiben. Nur `none`/`<none>` (`0x10003950`) speichert null: Eine Typreferenz wird explizit aufgehoben, ein Index (`ParaDrop.Aircraft`, `MessageTextColor`) wird zu -1 und eine feste Zeichenfolge 0x20 wird leer. Ein registrierter Typname legt das Feld fest. Vektoren folgen `NullableVector` (`0x1002EB00`/`0x1002EB60`): `<default>` kehrt zum Getter-Fallback zurück und jeder andere nicht leere Wert ersetzt den Vektor, wobei unbekannte Typnamen übersprungen werden. `ParaDrop.Types` behält nur die Identitäten InfantryType und UnitType bei. Feste Zeichenfolgen behalten ihre ersten 31 Bytes. `MessageTextColor` wird durch die gleiche Art-1-ColorScheme-Suche (`0x1001BB30`) aufgelöst, die der Länderfarbleser für jeden bisher beibehaltenen `[Colors]`-Eintrag verwendet.

## Beweis <a id="evidence"></a>

Native Spans, die aus der installierten Ares 3.0-DLL gelesen werden (der NPSE `Ares.dll`, der gleiche Build wie `tools/rules_oracle/ares_side_sidebar.py`):

- Standard-Getter: Besatzung `0x1002DE60`, Verkleidung `0x1002DEA0`, Ingenieur `0x1002DEE0`, SurvivorDivisor `0x1002E130`, Techniker `0x1002E170`, BaseDefenses `0x1002DDD0`, BaseDefenseCounts `0x1002DD40`, ParaDrop.Num `0x1002DFB0`, ParaDrop.Types `0x1002E060`, Parachute.Anim `0x1002E0F0`;
- Verbraucher: Anzahl der Bautrupps `0x1004C6E0`, Bautrupps `0x1004C650`, Techno-Truppen `0x1004C780`, Verkleidung `0x52267D`/`0x6F422F`, Basisverteidigungs-Picks `0x507BCA`/`0x507DBA`/`0x507FAA`, Paradrop-Flugzeug und Überdachung durch die Country-Getter `0x1001BCB0`/`0x1001BBC0`, Tooltip `0x72F440`, Nachrichtenfarbe `0x6DE0D3`, Auslöserseite `0x1002F2D0`;
- Der SideExt-Status wird auf dem vorhandenen `ProcessedType`-Besitzer (`src/rules/native_processing.rs`) beibehalten, einmal in `RuleSet` (`src/rules/ruleset.rs`) projiziert und von den oben genannten Verbrauchern geteilt.

## Reste <a id="residuals"></a>

- Der Name des Gefechtsthemas wird einmal aufgelöst, wenn das Punktemodell erstellt wird, während native das Feld der Seite bei jedem `0x5C9B75`-Aufruf neu liest; Ein lokaler Player, dessen `HouseClass+0x1F5` sich nach dem Terminal-Snapshot ändert, behält das Thema des bereits gestarteten Dialogs bei.
- Das Dialogpaar wird einmal pro Spielladevorgang aufgelöst: Der Shell Chrome Atlas behält die drei Seitenslots und wird gelöscht, wenn ein Ladevorgang ein anderes Paar auflöst, sodass eine Seite, die ihr `DialogBackground.*` zwischen Spielen ändert, beim nächsten Mal neu erstellt wird. Slot 0 (`PUDLGBGN`) ist Prozesskunst und wurde nie wieder aufgebaut.
- Ein benutzerdefinierter `AI.BaseDefenseCounts` Vektor, der kürzer als die Schwierigkeitszeile ist, wird vom Preflight als fehlender Schwierigkeitsgrad abgelehnt. Beim nativen Lesen über den Vektor hinaus handelt es sich um undefinierte Daten.
- Beim Speichern werden die neuen Felder gespeichert. Ein Speicherstand von einem älteren Build mit der eingestellten `ares`-Funktion wird nicht geladen.
- Wenn Ares spielt und NPatch kompiliert ist, hat `Parachute.Anim` Vorrang vor NPSE `VehicleParachute=` und dem Standard-Baldachin. Die Hook-Befehl der installierten DLL auf der freigegebenen `0x5F5ADD`-Site wird nicht separat nachgewiesen.
- Die Seitenleistengeometrie der vierten Seite verwendet das vorhandene (sowjetische) Layout ungleich Null, während ihre Dateien von `Sidebar.MixFileIndex` / `Sidebar.YuriFileNames` stammen. Ares fügt keine vierte Geometriefamilie hinzu.
- Eine Seite ohne eine beibehaltene Seitenleistenkonfiguration (ein Spiel, das Ares allein durch seine Tasten spielt, liest man auf die Standard-Art) zieht die drei Standard-Seitenleisten, anstatt den Match-Ladevorgang zu stoppen (`build_sidebar_chrome_set`).
