---
layout: default
title: "Liegend-Schussversatz"
lang: de
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Liegend-Schussversatz

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Kratos PP v0.2.4 ändert die Schnauze der Infanterie, deren endgültige Regeln `Fearless=no` verlassen. Verwenden Sie diese drei Tasten im ART-Bereich, der nach dem letzten `Image=` des Infanterietyps benannt ist. Jeder kann Auto aktivieren.

```ini
[GI]
PrimaryCrawlingFLH=20,0,20
ElitePrimaryCrawlingFLH=30,0,20
SecondaryCrawlingFLH=0,0,20
```

Die drei Zahlen sind Vorwärts-, Seiten- und Vertikalversätze in Leptonen. Im Stehen verwendet die Infanterie ihre benannte primäre oder sekundäre Feuerkoordinate. Im Liegen wird bei einer ausgelassenen Koordinate standardmäßig der entsprechende Stand-Offset mit der Höhe 20 verwendet. Der Elite-Rang wählt den Elite-Offset aus, selbst wenn die Einheit noch ihre normale Waffe verwendet.

Für die Elite-Sekundärwaffe lautet v0.2.4 `EliteSecondaryFireFLH` für beide Haltungen. Wenn Sie diesem Schlüssel eine explizite Höhe zuweisen, wird auch die Liegehöhe festgelegt. Wenn es weggelassen wird, verwendet der Liegend-Offset `SecondaryFireFLH` mit der Höhe 20. Das ähnlich benannte `EliteSecondaryCrawlingFLH` hat in dieser Version keine Auswirkung. Diese Regeln gelten nur für die Waffenplätze 0 und 1. [Upstream ART reader](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLHData.h#L19-L39)

VERA löst den Versatz für jeden Schützen bei der Berechnung seines Projektils, seiner Mündungsanimation und seines positionierten Meldetons auf. Infanterieeinheiten, die sich einen Typ teilen, können unabhängig voneinander stehen und kriechen. [Upstream stance and rank selection](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLH.cpp#L17-L90)
