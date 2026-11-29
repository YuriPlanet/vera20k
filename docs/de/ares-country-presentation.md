---
layout: default
title: "Ares-Länderpräsentation"
lang: de
---

# Ares-Länderpräsentation <a id="ares-country-presentation"></a>

[English](../ares-country-presentation.md) · [简体中文](../zh-CN/ares-country-presentation.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Jeder Build verwendet diese, wenn das Spiel im Ares-Stil ([Ares](ares.md)) gelesen wird, da ein ausgewählter Mod, der `ares.mix` liefert, es schafft. Dies umfasst die Ares 3.0-Länderschlüssel, die die Shell, der Ladebildschirm und der Taunt-Stream verbrauchen. Die zehn Aktien-Länder-IDs (`Americans` … `YuriCountry`) behalten ihre Aktienpräsentation, wo auch immer sie in `[Countries]` sitzen; Jede andere ID verwendet die Standardeinstellungen für unbekannte Länder der installierten DLL.

## Schlüssel <a id="keys"></a>

| Schlüssel | Wirkung |
| --- | --- |
| `File.Flag=` | Insignienoberfläche für jeden `Game_GetFlagSurface` (`0x1001DCE0`, Patch-Site `0x4E3562`, 5 Bytes) Verbraucher: die Scharmützel-/LAN-/WOL-Spieler- und Gegnerreihen, der Koop-Ergebnisbildschirm, die Diplomatiereihen und die Ladefortschrittsreihen. Lager-IDs behalten `usai.pcx` … `yrii.pcx` und andere IDs `rani.pcx`. Der Name wird in Kleinbuchstaben geschrieben und auf 31 Bytes gekürzt; Ein leerer Wert behält die aktuelle Datei und `none`/`<none>` löscht sie, was den Nullflächenzweig des Hooks bei `0x4E3567` beantwortet, sodass in der Zeile `rani.pcx` angezeigt wird. Ein Länderindex außerhalb des HouseType-Arrays (ein Beobachter oder eine Zufallszeile) hält die Aktienauswahlkette bei `0x4E3579`. |
| `MenuText.Status=` | Status-Hilfe-CSF-Schlüssel im Länder-Dropdown. Lager-IDs behalten `STT:PlayerSide*`; andere IDs behalten `GUI:Unknown`. |
| `File.Taunt=` | Verspottungspfad (31 Byte; `none` löscht ihn), wobei `~~` (Ares-Dokumente) oder `%02i` (Standardeinstellungen) durch die zweistellige Verspottungsnummer ersetzt wird. |
| `ListIndex=` | Dropdown-Position; Krawatten halten `[Countries]` Ordnung. Ein negativer Wert verbirgt die Zeile. Standard 100. |
| `RandomSelectionWeight=` | Menschliches „zufälliges“ Ländergewicht. Standard 1. |
| `AIRandomSelectionWeight=` | AI „Zufälliges“ Ländergewicht. Optional: Bis ein Lesevorgang es festlegt, verwenden AI-Zeilen `RandomSelectionWeight`. `ParentCountry` kopiert es nicht. |
| `File.ObserverFlag=`, `File.ObserverBackground=`, `File.ObserverFlagAltPalette=` | Behaltene Beobachterstreifenkunst. Seine einzigen Verbraucher sind `StripClass_Draw_DrawObserverBackground @ 0x6AA0CA` und `StripClass_Draw_DrawObserverFlag @ 0x6AA164`; VERAs Beobachterstreifen (`app::presentation::observer_strip`) liest es noch nicht. |

`ParentCountry=` führt eine einmalige Kopie aus (`0x1001BDC0`), nachdem der primäre Regelblock (`0x1001C770`) die Schlüssel `File.*` und `MenuText.Status` des Kindes gelesen hat, sodass die Flagge, der Status, die Verspottung und die Beobachtergrafik des Elternteils diese überschreiben. Nur die nach dem Kopieren gelesenen gemeinsamen Schlüssel (`RandomSelectionWeight`, `AIRandomSelectionWeight`, `ListIndex`) überschreiben es; `ListIndex` wird zum übergeordneten Element + 1, es sei denn, das untergeordnete Element legt es fest. Die gleiche Kopie gilt für die Ladebildschirmfelder.

Die standardmäßigen und unbekannten Standardwerte sind die Initialisierungstabelle der 3.0-DLL unter `HouseTypeExt::Initialize` (`0x1001C0F0`), die vom Erweiterungskonstruktor aufgerufen und durch die gespeicherte Länder-ID verschlüsselt wird; VERA hält es in der gemeinsamen Tabelle `country_loading`. Sein unbekannter Zweig bei `0x1001C413` ist `rani.pcx`, `GUI:Unknown`, `taunts\tauam%02i.wav`, `ls%sobs.shp` und `mplsobs.pal`. Der Länder-Dropdown-Hook ist `hWnd_PopulateWithCountryNames @ 0x4E3A6A` (Ares-Funktion hinter dem `.inj`-Eintrag): Er filtert `Multiplay=yes` + nicht leeres `UIName`, löscht negatives `ListIndex`, sortiert nach `ListIndex` und dann nach `ArrayIndex2` und fügt zuerst `GUI:Random` ein.

Bei der zufälligen Länderauswahl wird der Ares-Pool von `Multiplay=yes` Ländern mit positivem Gewicht verwendet. Eine begrenzte Szenario-Ziehung über die kumulativen Gewichte wählt ein Land aus; AI-Zeilen verwenden `AIRandomSelectionWeight`. Versteckte Zeilen sind weiterhin zulässig, solange ihre Gewichtung positiv bleibt, wie in der Ares-Dokumentation beschrieben.

## Verbraucher <a id="consumers"></a>

- `RuleSet::country_flag`, `country_status_key`, `country_taunt_pattern`, `country_list_index`, `country_random_weight`, `country_ai_random_weight` projizieren die beibehaltenen CountryExt-Werte.
- `ui::skirmish_shell::country_choices` sortiert/versteckt; `CountryMenuCatalog` trägt neben jedem sichtbaren Land die Flagge und den Status.
- `SkirmishShellChromeAtlas` lädt die Standardflags sowie alle benutzerdefinierten `File.Flag` aus den Startregeln vor; In den Scharmützel-/Koop-Reihen werden die Katalognamen verwendet.
- `app::loading::pump::loading_row_insignia` löst jede Ladefortschrittszeile aus ihrem eigenen HouseType-Index auf und `render::loading_screen_chrome` dekodiert diesen Namen in den Atlas des Versuchs. Eine Zeile für ein Land nach Index 9 zeichnet jetzt eine eigene Flagge, wenn die Aktienkette keinen Eintrag hatte; Eine Beobachterzeile behält `obsi.pcx`.
- `app::input::taunt` und `SfxPlayer::play_taunt` ersetzen die Taunt-Nummer in das Ländermuster; Ein fehlendes benutzerdefiniertes Muster greift nur für die Indizes 0..9 auf die Standardbyte-Zuordnung zurück.

## Reste <a id="residuals"></a>

- **Observer-Kunst** (`File.ObserverFlag`, `File.ObserverBackground`, `File.ObserverFlagAltPalette`) wird analysiert, standardmäßig eingestellt und geerbt, aber kein Renderer konsumiert es. Die installierte DLL bindet die beiden Zeichenseiten in `StripClass::Draw` ein: `0x6AA0CA` (6 Bytes) ersetzt den Beobachter-Hintergrund-SHP des Landes oder fügt das PCX in die Seitenleiste am Zeilenursprung mit der Größe 121x96 ein; `0x6AA164` (6 Bytes) ersetzt das Beobachter-Flag SHP durch den Palettenindex 9, wenn `File.ObserverFlagAltPalette` gesetzt ist, andernfalls 0, oder blittet den PCX 45x21 am Zeilenursprung + (70, 70). Der Beobachterstreifen von VERA zeichnet die Stockfotos (`render::sidebar_chrome` `ObserverArt`) für jedes Land; Das eigene SHP oder PCX eines Landes und seine Palettenauswahl benötigen neben diesem Atlas eine länderspezifische Bildladung. Nur ein Ares-Mod, der diese Schlüssel in einem LAN- oder Online-Spiel mit einem Beobachter festlegt, sieht den Unterschied.
- Ein `File.Flag`, dessen PCX fehlt oder nicht analysierbar ist, verlässt die Zeile ohne Insignia in VERA. Ares löscht den Namen, wenn das Laden fehlschlägt (`0x1001C7CA..0x1001C7E5`), sodass gamemd eine Nulloberfläche sieht und den Zweig `0x4E3567` `rani.pcx` beantwortet. Nur ein `none`-Schlüssel erreicht diesen Zweig hier.
- Die eigenen Peer-Zeilen der LAN-Lobby behalten `side_icon: None` bei, sodass die drei verbleibenden `Game_GetFlagSurface`-Aufrufstellen in diesen Zeilenfunktionen (`0x5DB239`, `0x5EA41C`, `0x5EA697`) kein VERA-Gegenstück zum Überschreiben haben.
- Der Ladezeilenmessaufruf reserviert weiterhin die Symbolgröße des Index 0 (`insignia_measure_size`); native Routen, die über denselben Hook aufrufen, also misst ein Mod, der Amerikas `File.Flag` löscht, stattdessen `rani.pcx`. Eine Beschriftungsverschiebung von höchstens 1–2 Pixel.
- `ParentCountry` wird in die Registrierungsreihenfolge `[Countries]` kopiert. Ein vor seinem übergeordneten Element aufgeführtes untergeordnetes Element erbt die Konstruktor-/Standardwerte des übergeordneten Elements, nicht die später im selben Durchgang gelesenen Werte. Ares liest Länder ebenfalls in Array-Befehl.
- Bei der gewichteten Auswahl wird ein begrenzter Zug über kumulative Gewichte verwendet. Der installierte `DiscreteDistributionClass`-Körper wurde in dieser Kette nicht separat ausgeführt; Der Produktionspfad implementiert die dokumentierte Gewichts-/Summenwahrscheinlichkeit und die Ares-Pool-Gates.
- Ein negatives `RandomSelectionWeight`/`AIRandomSelectionWeight` wird als nicht förderfähig behandelt. Ares wandelt das signierte Feld in seiner Verteilung in ein unsigniertes Feld um, was eher einen Erstellungsfehler als einen verwendbaren Ausschluss darstellt (0 verwenden).
- Der Länderpräsentationsstatus ist der Prozess-/GUI-Status und nicht Teil des Simulations-CRC. Es wird vom Besitzer der Live-Regeln beibehalten und bei einem Neustart mit demselben Country-Reader neu erstellt.
