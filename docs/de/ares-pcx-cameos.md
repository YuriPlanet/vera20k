---
layout: default
title: "Optionale Ares PCX-Seitenleistensymbole"
lang: de
---

# Optionale Ares PCX-Seitenleistensymbole <a id="optional-ares-pcx-sidebar-icons"></a>

[English](../ares-pcx-cameos.md) · [简体中文](../zh-CN/ares-pcx-cameos.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Spiel, das [Ares](ares.md) spielt, zeichnet ART `CameoPCX` und `AltCameoPCX` sowie den SuperWeaponType-Regelschlüssel `SidebarPCX` in jedem Build auf. Andere Spiele ignorieren diese Tasten. Dateinamen enthalten ihre Erweiterung. Normale und heraufgestufte Schlüssel werden nur aus dem Regelabschnitt `Image` ART des Typs gelesen; Die eigene `Image`-Umleitung dieses Abschnitts leitet diese Lesevorgänge nicht um. Ein aktueller Name wird in Kleinbuchstaben geschrieben und ist auf 31 Bytes begrenzt. `none` und `<none>` sind wörtlich versuchte Dateinamen, keine klaren Token.

Der vorhandene Asset-Manager und PCX-Decoder liefern indizierte Pixel und ihre eingebettete Palette. Mit `--features phobos` lädt auch ein 3-Ebenen-24-Bit-PCX, dessen Farben wie gespeichert verwendet werden: Phobos `RGB_PCX_Loader` (`0x6B9D9C`) behält die Decoderpakete des 16-Bit-Oberflächen-Gamemds davon fern. Ohne Phobos verstümmelt die Palettenkonvertierung von gamemd eine solche Datei und VERA behält stattdessen den SHP-Fallback bei. Ein hochgestufter geladener PCX hat Vorrang vor dem normalen PCX; Das normale PCX hat Vorrang vor einem hochgestuften SHP. Bei einem fehlgeschlagenen PCX-Ladevorgang wird auf den vorhandenen SHP-Pfad zurückgegriffen. Erfolgreich geladene transparente PCXs bleiben ausgewählt. RGB565-gepacktes Magenta ist transparent; Schwarz ist undurchsichtig. Die Ziel-Leinwand ist 60 x 48 groß, während die Quellpixelausdehnung ohne Dehnung beibehalten wird.

Haken: StripClass_Draw_DrawPCX (`0x6A9A43`, Ares.dll `1005E300`) schneidet das geladene PCX über die Cameo-Zelle (`render::sidebar_cameo_atlas`) und TechnoTypeClass_GetCameo (`0x712045`, `1005E480`) wählt das beworbene Bild aus, wenn CameoIsElite (`1003D800`) für den Spieler (`app::presentation::sidebar_render::shows_alt_cameo`) antwortet.

Der Atlas ist abgeleiteter Präsentationsstand. Objekt-, beworbene und Superwaffeneinträge haben separate Namensräume, die nach Typidentität verschlüsselt sind. Zwei Superwaffen, die sich einen fehlenden PCX teilen, können daher unterschiedliche SHP-Fallbacks beibehalten, und eine Superwaffe kann bei einer ID-Kollision nicht das hochgestufte Symbol eines Objekts erben. Durch diese Funktion wird kein neuer Simulations- oder Snapshot-Status eingeführt.

Das [23-control original-instruction corpus](../tools/sidebar_oracle/pcx_cameos.md) ermöglicht das begrenzte Lesen von Dateinamen, die Auswahl, das Packen von Paletten und die Worttransparenz. Renderer-Regressionen verbrauchen diese Goldens und leiten synthetische PCX-Dateien durch den Produktionsdecoder und -kollektor. Die Steuerelemente stellen einige Laufzeitdienste bereit; Sie führen nicht den gesamten nativen Dateidecoder, die GPU-Präsentation oder den DLL-Start aus. Der 24-Bit-Pfad stammt aus dem Lesen des Decoders, der Cache-Last und der Phobos-Quelle, nicht aus diesem Korpus. Die visuelle Parität des gesamten Mods ist nicht hergestellt. Bestehende erratene SHP-Fallback-Dateinamen bleiben eine separate, bereits bestehende Einschränkung. Es sind keine Mod-Assets oder Ressourcenadapter enthalten.
