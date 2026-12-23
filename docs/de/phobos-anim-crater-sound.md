---
layout: default
title: "Phobos Krater-Erzzerstörung und unabhängiger Animationsbericht"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos Krater-Erzzerstörung und unabhängiger Animationsbericht

Jeder VERA20K-Build enthält diese Phobos-Funktionen. Jeder der folgenden
Schlüssel oder `[General] Phobos=yes` schaltet den Phobos-Schalter des Spiels
ein. Bei ausgeschaltetem Schalter leeren `Crater=`-Animationen weiterhin das Erz
auf ihrer Zelle, und `DetachedReport=` wird ignoriert.

```ini
[General]                          ; rulesmd.ini
AnimCraterDestroyTiberium=true     ; Boolean; Standard ja

[Animation]                        ; artmd.ini, beliebiger AnimType
Crater.DestroyTiberium=            ; nullable Boolean; Standard [General] AnimCraterDestroyTiberium
DetachedReport=                    ; VocClass-Soundname; Standard keiner
```

`AnimCraterDestroyTiberium` und `Crater.DestroyTiberium` steuern den
Krater-Erzabbaublock in `AnimClass::Middle`: Phobos hakt `0x004250E1` ein
(6 Bytes, ersetzt `mov ecx,[esp+0x1C]; push 6`) und springt bei false nach
`0x004250EC`, wodurch `CellClass::Reduce_Tiberium @ 0x00480A80` übersprungen
wird. Bei false bleibt das Erz der Zelle erhalten, und die übrige
Middle-Arbeit (Krater-Schmutzplatzierung und Großkrater-Wurf) läuft
unverändert weiter. `Crater.DestroyTiberium` ist ein `Nullable<bool>`, das den
globalen Wert nur für diese Animation überschreibt. Bei aktivem Phobos gehen
ein auf false gesetzter globaler Schalter oder jede Pro-Animation-Überschreibung
in den Simulations-Konfigurationsdigest ein; Standardwerte und Spiele ohne
Phobos fügen keine Digest-Bytes hinzu.

`DetachedReport` wird als Phobos `ValueableIdx<VocClass>` gelesen: Der Name
wird ohne Beachtung der Groß-/Kleinschreibung im Soundkatalog gefunden. Ein
registrierter Name setzt den Sound; `none` und `<none>` löschen ihn, sofern der
Katalog diesen Namen nicht wörtlich registriert; fehlende, leere und unbekannte
nicht-leere Namen behalten den bisherigen Wert (beim ersten Lesen weiterhin
ungesetzt). Phobos hakt
`AnimClass::Start` bei `0x00424CF1` ein (6 Bytes, ersetzt
`mov al,[esi+0x198]`). Vor der Stumm-/`NoEffects`-Prüfung und vor dem
gebundenen `StartSound`/`Report`-Ereignis spielt ein gesetztes
`DetachedReport` über `VocClass::PlayAt @ 0x007509E0` an den Koordinaten der
Animation mit leerem Sound-Handle. Damit ist es ein unabhängiges einmaliges
`VocAt`-Ereignis: Es nutzt und aktualisiert das `StartSound`-Handle der
Animation nicht, spielt auch bei stummgeschalteten Effekten und wird nicht mit
dem gebundenen Bericht gestoppt oder neu gestartet; der gebundene
`StartSound`/`Report` folgt danach dem bisherigen Handle-Ablauf. Da es nur Audio
betrifft, bleibt `DetachedReport` aus dem Simulations-Konfigurationsdigest
heraus.