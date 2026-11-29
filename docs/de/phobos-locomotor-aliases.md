---
layout: default
title: "Optionale semantische Aliase für den Bewegungsapparat von Phobos"
lang: de
---

# Optionale semantische Aliase für den Bewegungsapparat von Phobos <a id="optional-phobos-semantic-locomotor-aliases"></a>

[English](../phobos-locomotor-aliases.md) · [简体中文](../zh-CN/phobos-locomotor-aliases.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos`, damit `Locomotor=` eine Bewegungsklasse in Worten statt in einer geschweiften CLSID benennen kann.

```ini
[TANK]                         ; rulesmd.ini / artmd.ini type sections
Locomotor=Drive                ; instead of {4A58CF27-E899-11EC-B909-0800200C9A66}
```

Der Alias ​​ist ein Wert ohne führendes `{`, der ohne Berücksichtigung der Groß- und Kleinschreibung in ASCII im gemeinsamen Resolver abgeglichen wird, den jeder TechnoType- und WarheadType-Lesevorgang verwendet (Phobos `Utilities/TemplateDef.h`, `read<CLSID>`):

| Alias ​​| Bewegungsklasse |
| --- | --- |
| `Drive` | Standard-Bodenfahrzeuge (die Grundlinie der Bodenbewegungsfahrzeuge) |
| `Mech` | Bodenbewegung mit allmählicher Drehung und Schritten in der Zellmitte |
| `Walk` | Infanterie-Bodenbewegung |
| `Hover` | schwebende Fahrzeuge (Robot Tank, Hover MLRS) |
| `Rocket` | erzeugte Raketen (V3, Dreadnought) |
| `Fly` | echte Flugzeuge (Harrier) |
| `Teleport` | Chronowerk (sofortige Verschiebung) |
| `Jumpjet` | Jumpjet-Schwebeflug (Rocketeer, Kirov), nicht `Fly` |
| `Ship` | Marineschiffe |
| `Tunnel` | unterirdische Bewegung (`TunnelLocomotionClass`, [ares-subterranean.md](ares-subterranean.md)) |

CLSIDs in geschweiften Klammern funktionieren weiterhin unverändert und ein Wert in geschweiften Klammern wird niemals als Alias ​​behandelt. DropPod hat keine VERA-Bewegungsart, daher werden sein Alias ​​und seine CLSID beide in nichts aufgelöst. `Chrono` ist kein Alias; Es behält den Teleport-Konstruktor-Seed.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/locomotor_type.rs`: `kind_from_clsid` versucht zuerst die CLSID-Tabelle, dann `kind_from_alias` unter der Funktion `phobos`. TechnoType- und Warhead-Lesevorgänge teilen sich diesen Resolver, sodass beide Seiten die gleichen Schreibweisen akzeptieren.

Ein Build ohne diese Funktion liest nur die CLSID-Tabelle, genau wie zuvor.
