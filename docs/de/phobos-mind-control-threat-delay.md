---
layout: default
title: "Verzögerte automatische Angriffe auf ferngesteuerte Einheiten"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Verzögerte automatische Angriffe auf ferngesteuerte Einheiten

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Funktion läuft in jedem Build. Sie liest die Schlüssel, wenn
Phobos im Spiel aktiv ist (`[General] Phobos=yes`, die Optionseinstellung oder
ein Phobos-Schlüssel in den Spieldaten). Ein Original-Spiel behält sofortiges
Zielen und sofortige Vergeltung.

In `rulesmd.ini`:

```ini
[General]
MindControl.ThreatDelay=0          ; integer, Spiel-Frames

[Warhead]                          ; WarheadType
MindControl.ThreatDelay=           ; integer, Spiel-Frames; fehlt der Wert, gilt [General]
```

`MindControl.ThreatDelay` wird aus `[General]` als einfache Ganzzahl mit
Standardwert `0` gelesen. Auf einem Warhead ist der Schlüssel nullable: Ein
expliziter Wert überschreibt den globalen Wert für diesen Warhead; fehlt der
Schlüssel oder steht `<default>`, gilt der globale Wert. Werte von 0 oder
darunter setzen keine Verzögerung.

Wenn ein Mind-Control-Warhead eine Einheit übernimmt, speichert das Opfer das
absolute Frame `Übernahme-Frame + Verzögerung`. Die Verzögerung wird nur bei
erfolgreicher Übernahme gesetzt und beim Freigeben des Opfers gelöscht. Es gibt
keinen Rückwärtszähler pro Frame; das gespeicherte Frame wird mit dem aktuellen
Frame verglichen.

Solange das Frame in der Zukunft liegt, ignoriert die ursprüngliche Seite des
Opfers — das Haus, dem es vor der Übernahme gehörte — das Opfer bei der
automatischen Zielsuche und bei Vergeltungsprüfungen. Die Prüfung gehört dem
Haus des suchenden bzw. vergeltenden Technos: Ein mit dieser ursprünglichen
Seite verbündetes Haus wartet bis zum Ablauf; andere Häuser sind nicht
betroffen. Die Prüfung umfasst automatische Scans (einschließlich KI-Angriffen)
und automatische Vergeltung, sodass auch diese verzögert wird.

Vom Spieler befohlene Angriffe und andere erzwungene Befehle umgehen die
Prüfung. Permanente Gedankenkontrolle (die nicht den Controller setzt) wird
nicht verzögert und kann sofort angegriffen werden, wie in Phobos.

Das gespeicherte Ablauf-Frame wird mit dem Mind-Control-Link serialisiert und
wirkt nach dem Laden weiter. Spielstände ohne dieses Feld beginnen bei Frame
`0`, sodass keine Verzögerung aussteht.

## Kompatibilitätshinweise

Die Verzögerung betrifft nur automatische Zielsuche und Vergeltung; sie ändert
weder manuelles Zielen noch Effekte ohne Zielauswahl. Ein Wert von 0 oder
darunter bedeutet keine Verzögerung.