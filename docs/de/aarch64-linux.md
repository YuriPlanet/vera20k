---
layout: default
title: "Bauen und Ausführen unter aarch64 Linux"
lang: de
---

# Bauen und Ausführen unter aarch64 Linux

VERA20K lässt sich auf 64-Bit-ARM-Linux-Hosts bauen und ausführen, darunter ARM-Laptops und Einplatinenrechner mit einer von Mobilgeräten abgeleiteten GPU. Diese Seite beschreibt, was diese Hosts über die allgemeinen Linux-Anweisungen in der README hinaus benötigen.

## Bauen

```sh
sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config
cp config.toml.example config.toml    # ra2_dir vor dem Start setzen
cargo build --release --bin vera20k
```

Nichts am Build ist architekturspezifisch; `cargo build --release` funktioniert wie auf x86-64. Die beiden folgenden Schalter tauschen nur Buildzeit gegen Frame-Zeit.

### Auf die CPU des Hosts abstimmen

`-C target-cpu` erlaubt LLVM, den Befehlssatz zu nutzen, den der Host tatsächlich hat (LSE-Atomics, CRC, Dot-Product). Auf einem Kern der Klasse Cortex-A78/A76:

```sh
RUSTFLAGS="-C target-cpu=neoverse-n1" cargo build --release --bin vera20k
```

`-C target-cpu=native` ist auch für einen Build gültig, der nur auf der Maschine läuft, die ihn kompiliert hat. Keines der beiden Flags gehört in eine Binärdatei für andere ARM-Hosts: Ältere Kerne (Cortex-A72 und darunter) besitzen einige dieser Merkmale nicht.

### Link-Time-Optimierung

Das CPU-Budget pro Frame profitiert von einem Build des gesamten Programms. `Cargo.toml` enthält keine Überschreibung des Release-Profils, daher lässt sich lokal eine ergänzen:

```toml
[profile.release]
lto = "thin"
codegen-units = 1
```

Thin LTO kostet mehrere Minuten Buildzeit (gemessen: 4–5 min → 9–10 min für die vollständige `vera20k`-Binärdatei auf einem 4-Kern-A78-Host) und ändert das Laufzeitverhalten nicht.

## Ausführen

Die Binärdatei braucht eine funktionierende Vulkan- (oder GL-)WSI. Bevor die Engine verdächtigt wird, lässt sich prüfen, welche Oberflächen der Treiber anbietet:

```sh
vulkaninfo | grep -iE "surface"
```

### X11 und Wayland

VERA20K ist eine normale winit-Anwendung und läuft nativ unter Wayland, wenn der Treiber `VK_KHR_wayland_surface` korrekt implementiert. Einige von Mobilgeräten abgeleitete Vulkan-Treiber melden die Erweiterung, lassen aber `vkGetPhysicalDeviceSurfaceCapabilitiesKHR` auf einer echten Wayland-Oberfläche scheitern; wgpu meldet dann `vulkan not compatible with provided surface`. Auf einem solchen Host läuft das Spiel über XWayland — entweder aus einer X11-Sitzung starten oder mit erzwungenem X11-Backend:

```sh
env -u WAYLAND_DISPLAY DISPLAY=:0 ./target/release/vera20k
```

Für das GL-Backend ist `EGL_PLATFORM=x11` nötig; bei diesen Treibern gibt es dort überhaupt keine Wayland-Plattform.

### Hochauflösende Displays

Ein Compositor, der das Fenster skaliert (KDE mit Skalierungsfaktor über 1, GNOME auf einem HiDPI-Panel), lässt die Engine mit der physischen Pixelzahl rendern; das ist der dominierende GPU-Aufwand auf einer kleinen integrierten GPU. Zwei Wege, das zu vermeiden:

- den Compositor das Bild statt die Engine skalieren lassen:
  `WINIT_X11_SCALE_FACTOR=1` (winit-Variable) plus eine Fenstergröße nach Wahl — das Bild wird etwas weicher, der GPU-Aufwand sinkt mit dem Quadrat des Skalierungsfaktors;
- das Spiel in einem Fenster mit niedrigerer Auflösung laufen lassen und den Compositor hochskalieren lassen.

## Messen

`perf` funktioniert unter aarch64 wie gewohnt:

```sh
perf record -F 499 -p "$(pgrep -x vera20k)" -- sleep 10
perf report --stdio --sort symbol
```

Das Frame-Timing lässt sich leichter im Performance-Panel der Engine ablesen (**Strg+Alt+F**). Auf einem lüfterlosen ARM-Laptop ist auch der CPU-Governor im Blick zu behalten: Mit `ondemand` laufen die ersten Sekunden einer Partie mit niedrigerem Takt als der Dauerzustand.

## Bekannte Host-Probleme

- Ein Vulkan-Treiber, dessen Wayland-WSI scheitert (siehe oben), lässt nur XWayland übrig; das ist ein Treiberfehler, keine Einschränkung der Engine.
- Manche Compositor-Implementierungen behalten den XWayland-Pufferpfad in der Pipeline, sodass das Bild einen Bildwiederholzyklus hinter einem nativen Wayland-Client liegen kann. Vertikale Synchronisierung aus (Optionen → Anzeige) ergibt die niedrigste Eingabelatenz auf Kosten möglichen Tearings.
