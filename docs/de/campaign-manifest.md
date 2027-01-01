---
layout: default
title: Kampagnenserien
lang: de
---

# Kampagnenserien

Eine Serie steht in `campaigns/<Serie>/campaign.ini`. Jede Mission nennt eine Karte und kann Regeln, Rollen, Routen und den in die nächste Mission zu übernehmenden Zustand festlegen. Die Spieler können eine Fraktion gemeinsam steuern oder verschiedene Rollen übernehmen.

Mit `asset campaign-check` prüfst du eine Mission, ohne einen Raum zu öffnen. Zum gemeinsamen Spielen erstellst du einen LAN-Raum. Interneträume brauchen zusätzlich Lobby-Unterstützung. Das gewöhnliche Menü **Kampagne** verwendet die Kampagnenliste aus der `battlemd.ini` des Spiels.

[Schlüsselverzeichnis](campaign-manifest-keys.md) listet die zulässigen Werte, Voreinstellungen und Lesestellen jedes Abschnitts.

## Mit einer Mission beginnen

Beginne mit diesem Serienaufbau.

```text
campaigns/broken-line/
  campaign.ini
  maps/opening.map
```

```ini
[Stage Opening]
Map=maps/opening.map
```

Alle Spieler im Raum steuern standardmäßig die Fraktion aus `[Basic] Player`. Sie teilen sich Einheiten, Gebäude und Guthaben. Die lokale Prüfung simuliert weiterhin einen Spieler.

Die Karte bleibt unverändert. Für zwei bis vier Spieler trägst du unter `[Stage Opening]` die Werte `MinPlayers=2` und `MaxPlayers=4` ein. Mit `MaxPlayers=1` bleibt die Mission für einen Spieler reserviert.

Speichere `campaign.ini` als UTF-8 und halte sie unter 64 KiB. Semikolons beginnen Kommentare. Abschnittsnamen, Schlüssel, Missions-, Rollen- und Routen-IDs sowie House-IDs/House-Verweise (in `[Roles]` und `[Grants]`) werden ohne Rücksicht auf ASCII-Groß- und Kleinschreibung verglichen. IDs verwenden ASCII-Buchstaben, Ziffern, Unterstriche und Bindestriche. Der Kartenpfad ist relativ zum Serienordner und verwendet Schrägstriche. Manifest und Karten müssen innerhalb der Serie auflösbar sein. Verwende gewöhnliche Dateinamen ohne Laufwerksbuchstaben, übergeordnete Pfadsegmente oder reservierte Windows-Gerätenamen wie `CON` und `COM1`.

Die Titelsuche verwendet die genaue Locale, dann die Basissprache, dann `Title`. Beispielsweise steht `Title.zh-CN` vor `Title.zh`. Die Listen im Setup sortieren nach dem aufgelösten Titel. Liefere ein Manifest mit allen Übersetzungen aus. Der Manifest-Digest umfasst Kommentare und Zeilenenden, und der Raum vergleicht ihn zusammen mit dem exakten SHA-256 der Karte und dem Digest der nach den Includes erweiterten Karte.

## Die Autorenprüfung ausführen

```text
asset campaign-check campaigns/broken-line/campaign.ini Opening 120 --ra2-dir "/path/to/Yuri's Revenge"
```

Verwende die Missions-ID und eine positive Bildzahl. Das Werkzeug lädt die ausgearbeitete Karte und prüft jede referenzierte Fraktion. Es führt die Mission auf Normal mit festem Startwert aus, baut sie aus der Diagnoseaufzeichnung neu auf und prüft jedes angeforderte Bild. Das Ergebnis ist JSON mit `stage`, `manifest_sha256`, `map_sha256`, `checked_frames` und `final_state_hash`. Führe die Prüfung für jedes Ziel aus, mit einer Bildzahl, die die Mission erreichen kann.

Ein Manifestfehler nennt Datei, Abschnitt, Schlüssel, Zeilennummer und einen Korrekturvorschlag. Bei **Grant-Namen für eine nicht deklarierte Rolle** prüfe den Teil vor dem Punkt gegen `[Roles <id>]`. Bei einer unbekannten Fraktion prüfe die tatsächlichen `[Houses]`-IDs der Karte. Bei einer Dateiabweichung im Raum vergleiche die beiden Digests und prüfe die eingebundenen Karten-INIs. Führe eine LAN-Sitzung aus, um tatsächliche Rollenwahl, Zwischensequenzen und Routenabstimmungen zu prüfen.

## Rollen und eine zweite Mission hinzufügen

Die Eröffnungs- und die Finale-Karte in diesem Beispiel brauchen jeweils `Americans` und `Russians` in `[Houses]`. Beide Missionen haben zwei Spielerplätze. Füge passende Rollen zu jedem Ziel hinzu, das diese Spieler erreichen können.

```ini
[Campaign]
Title=Broken Line
Title.zh-CN=断线

[Stage Opening]
Map=maps/opening.map
Title=Breakthrough
Title.zh-CN=突破
MinPlayers=2
MaxPlayers=2

[Roles Opening]
Lead=Americans
Support=Americans

[Grants Opening]
Lead.Russians=FullControl
Support.Russians=UnitsOnly

[Rules Opening]
NetworkDiplomacyBriefing=Yes

[Routes Opening]
Coast=Finale

[CarryOver Opening]
Globals=Yes
Countdown=Yes
House.Americans=Credits,Difficulty
House.Russians=Credits

[Stage Finale]
Map=maps/finale.map
MinPlayers=2
MaxPlayers=2

[Roles Finale]
Lead=Americans
Support=Americans
```

`Lead` und `Support` haben volle Befugnis über ihre Hauptfraktion `Americans`. `Lead` darf außerdem taktische Befehle erteilen und Befehle, die volle Kontrolle über `Russians` erfordern. `Support` darf taktische Befehle für `Russians` erteilen. Ein zusätzlicher Grant gehört für diese Mission zu seiner Rolle. Deklariere ihn im Finale erneut, wenn die Rolle ihn dort braucht.

Der Ergebnisbildschirm beschriftet jeden Zweig mit dem Titel der Zielmission. Das eingebaute **Wiederholen** verwendet die aktuelle Mission und ihre eingehende Übergabe. Der Name Wiederholen ist für die aktuelle Mission reserviert. Lass ihn weg, um die eingebaute Aktion zu verwenden. Verwende eine andere Routen-ID für eine Route, die unter **Fortsetzen** erscheint. Eine geschlossene Schleife kann eine Mission erneut besuchen und den ausgehenden Datensatz anwenden.

`Globals`, `Countdown` und `MapStage` akzeptieren boolesche Werte und sind standardmäßig `No`. `House.<id>` nimmt `Credits`, `Difficulty` oder beides als kommagetrennte Liste. Jede empfangende Karte muss die übernommenen Fraktions-IDs enthalten. Ihr `[Basic] CarryOverMoney` skaliert die Gutschrift, und `CarryOverCap` begrenzt sie. Mit `CarryOverMoney=100%` und `CarryOverCap=-1` wird der volle übernommene Betrag dem Budget der empfangenden Fraktion gutgeschrieben. Setze `TimerInherit=Yes` in der empfangenden Karte, um einen gespeicherten Countdown zu übernehmen.

### Regelüberschreibungen

Setze `NetworkDiplomacyBriefing=Yes`, um die Mission sowie die schreibgeschützte Rollen- und Befugnisübersicht unter **Diplomatie** anzuzeigen. Lege das Briefing in `[Basic] Briefing` oder das Briefing des Szenarios in `MISSIONMD.INI` ab. Verwende `@` für einen Zeilenumbruch in Kartentext.

## Installieren und einen Raum öffnen

Lege die Serie unter `campaigns/<Serie>/` im Spielordner oder im aktiven Mod ab. Alle Spieler brauchen denselben Spielbuild, dieselben Regeln und dieselben Kampagnendateien. Behalte den Ordneraufbau bei, einschließlich aller von den Karten eingebundenen Dateien. Enthalten beide Orte eine Serie mit demselben Namen, liefert der aktive Mod sie.

1. Erstelle einen LAN-Raum. Die Modusliste enthält installierte Kampagnen und eigene Serien. Wähle eine installierte Kampagne und Karte direkt aus. Dafür musst du weder Karten entpacken noch eine `campaign.ini` erstellen.
2. Wähle Mission und Schwierigkeitsgrad. Bei **Gemeinsame Fraktion** steuern alle die Fraktion aus `[Basic] Player`. Mehrere Spieler können sich eine Rolle samt Fraktion und Berechtigungen teilen. Ein `+` kennzeichnet belegte Rollen. Der Raum vergibt zuerst freie Rollen und weist weitere Spieler der ersten Rolle zu. Prüfe die Verteilung vor dem Start.
3. Starte, wenn der Raum bereit ist. Eine fehlende Rolle, abweichende Dateien oder eine Spielerzahl außerhalb der Missionsgrenzen verhindern den Start. Wird ein Start abgebrochen, bevor die Mission beginnt, etwa weil ein PC sie nicht laden konnte, kehrt der Raum mit derselben Mission, demselben Schwierigkeitsgrad und dem übernommenen Zustand zurück. Der Host kann sie dann erneut starten.

Interneträume brauchen eine WOL-Lobby, die `campaign_rooms` bewirbt und die Kampagnenoptionen bei der Aufnahme, beim Start und an Zuschauer weitergibt. Verwende LAN, wenn die Internetlobby meldet, dass Kampagnenräume nicht verfügbar sind. [Netzwerk-Referenz](../en/Networking.md#multiplayer-campaign-rooms)

Eine Rolle kann taktische Befugnis über andere Fraktionen erwerben. Ein Autor kann der Schaltfläche **Diplomatie** im Spiel ein schreibgeschütztes Briefing und eine Rollenübersicht hinzufügen. Die Spalte **Rolle** ist für Spieler. Zuschauer auf Verbindungsebene haben keine Rolle und zählen nicht gegen die Missionskapazität. Hat der Host Zuschauer in den normalen Lobbyzeilen platziert, räume diese Zeilen vor dem Start der Kampagne. Verwende die Aktion **Beobachten** der Lobby, wo sie verfügbar ist.

Eine Zwischensequenz im Spiel kann das Match anhalten, bis alle Spieler denselben Punkt erreichen. Online spielen die anderen nach etwa einer halben Minute ohne einen Spieler weiter, dessen Verbindung abgebrochen ist; er holt auf, sobald er zurück ist. Am Ergebnisbildschirm startet **Wiederholen** die Mission aus ihrem Eintrittsdatensatz. **Andere Route** wechselt durch die verfügbaren Ziele. **Fortsetzen** stimmt für das angezeigte Ziel und übernimmt den gewählten Zustand der ausgehenden Mission. Jeder Spieler bei der Ergebnisabstimmung muss dieselbe Aktion wählen; online wird auf einen Spieler ohne Verbindung nicht gewartet. Zuschauer dürfen während der Abstimmung gehen.

<a id="replay-a-played-stage"></a>
## Eine gespielte Mission wiedergeben

Verwende den Spielbuild und die Assets, die zur Aufzeichnung passen. Halte die Karte an ihrem aufgezeichneten Pfad unter `campaigns/<Serie>/`. Eine Diagnoseaufzeichnung enthält die aufgenommenen Rollen, Grants und Übergaben sowie die während der Zwischensequenz-Pausen verwendeten Simulationsparameter.

```text
vera20k --replay replays/session.json --ra2-dir "/path/to/Yuri's Revenge"
vera20k --replay-verify replays/session.json --ra2-dir "/path/to/Yuri's Revenge"
```

Der erste Befehl öffnet die Wiedergabe. Der zweite prüft sie ohne Fenster oder Lobbyverbindung und gibt den finalen Zustands-Hash aus. Der Headless-Prüfer verwendet Retail-Regeln. Lege eine neue Diagnoseaufzeichnung an, wenn das Spiel eine inkompatible Version meldet. [Diagnose-Wiedergabeformat](../en/Networking.md#diagnostic-replays)
