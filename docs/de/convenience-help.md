---
layout: default
title: "Komforthilfe"
lang: de
---

# Komforthilfe

Die Komforthilfe ist eine **Informationserweiterung**, keine Gameplay-Funktion. Sie sammelt schnelle Statuszeilen, die zuvor fehlten oder vergraben waren, und zeigt sie über Einheiten und Gebäuden an, sodass der Spieler den Zustand auf einen Blick erkennt. Der Simulationszustand wird nie geändert – die Zeilen dienen allein der Darstellung und werden aus eingefrorenen Fakten pro Frame abgeleitet.

## Was heute enthalten ist

- **Detaillierter EVA-Text** – ausführlichere EVA-Meldungen für gehörlose und schwerhörige Spieler, gesteuert durch die eigene Option `Detailed EVA Text`.
- **Reparatur- und Nachlade-Countdowns** – Restzeit bis zur Bereitschaft für befreundete Einheiten in Reparatur und für Gebäude, die ihre Waffe nachladen.

Die beiden Countdown-Zeilen sind auf eigene und verbündete Objekte des Spielers gefiltert; gegnerische Zeiten werden nie angezeigt.

## Umschalten und Persistenz

- Unter Optionen → Oberfläche → **Komforthilfe**.
- Tastenkombination **Strg+Alt+H** (VeraX-registrierter Schlüssel `ConvenienceHelp`, neu belegbar).
- Gespeichert als `[VERA] ConvenienceHelp=` in `VERA.INI`; der Spiegel im Match wird zu Beginn des Matches aus dem Profil geladen.

## Zukünftiger Geltungsbereich

Dieser Schalter ist der Rahmen für schnelle Statuszeilen. Mit der Zeit kommen weitere Informationszeilen hinzu; jede neue Zeile bleibt reine Darstellung und behält die Filterregel für eigene und verbündete Objekte bei. Es ist eine wachsende Oberfläche, kein fester Satz.
