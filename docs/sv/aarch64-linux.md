---
layout: default
title: Bygga och köra på aarch64 Linux
lang: sv
---

# Bygga och köra på aarch64 Linux

VERA20K byggs och körs på 64-bitars ARM Linux-värdar, inklusive ARM-baserade bärbara datorer och enkortsdatorer med en GPU med mobilt ursprung. Den här sidan beskriver vad dessa värdar behöver utöver de allmänna Linux-instruktionerna i README.

## Bygge

```sh
sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config
cp config.toml.example config.toml    # ange ra2_dir före start
cargo build --release --bin vera20k
```

Inget i bygget är arkitekturspecifikt; `cargo build --release` fungerar som på x86-64. De två inställningarna nedan byter bara byggtid mot frame-tid.

### Anpassa för värdens CPU

`-C target-cpu` låter LLVM använda den instruktionsuppsättning som värden faktiskt har (LSE-atomoperationer, CRC, dot-product). På en kärna av Cortex-A78/A76-klass:

```sh
RUSTFLAGS="-C target-cpu=neoverse-n1" cargo build --release --bin vera20k
```

`-C target-cpu=native` är också giltigt för ett bygge som bara ska köras på maskinen som kompilerade det. Skicka inte med någon av flaggorna i en binärfil för andra ARM-värdar: äldre kärnor (Cortex-A72 och lägre) saknar några av funktionerna.

### Länktidsoptimering

CPU-budgeten per frame tjänar på ett bygge av hela programmet. `Cargo.toml` har ingen överstyrning av release-profilen, så lägg till en sådan lokalt om du vill:

```toml
[profile.release]
lto = "thin"
codegen-units = 1
```

Thin LTO kostar flera minuters byggtid (uppmätt: 4–5 min → 9–10 min för den fullständiga `vera20k`-binärfilen på en 4-kärnig A78-värd) och ändrar inte körtidsbeteendet.

## Körning

Binärfilen behöver en fungerande Vulkan- (eller GL-)WSI. Kontrollera vilka ytor drivrutinen erbjuder innan du skyller på motorn:

```sh
vulkaninfo | grep -iE "surface"
```

### X11 och Wayland

VERA20K är ett vanligt winit-program och körs nativt på Wayland när drivrutinen implementerar `VK_KHR_wayland_surface` korrekt. Vissa Vulkan-drivrutiner med mobilt ursprung annonserar tillägget men misslyckas med `vkGetPhysicalDeviceSurfaceCapabilitiesKHR` på en riktig Wayland-yta, vilket wgpu rapporterar som `vulkan not compatible with provided surface`. På en sådan värd kör du spelet via XWayland i stället – antingen från en X11-session eller med X11-backenden påtvingad:

```sh
env -u WAYLAND_DISPLAY DISPLAY=:0 ./target/release/vera20k
```

`EGL_PLATFORM=x11` behövs för GL-backenden, som på dessa drivrutiner inte har någon Wayland-plattform alls.

### Skärmar med hög DPI

En compositor som skalar fönstret (KDE med skalfaktor över 1, GNOME på en HiDPI-panel) får motorn att rendera med det fysiska antalet pixlar, vilket är den dominerande GPU-kostnaden på en liten integrerad GPU. Två sätt att undvika det:

- låt compositorn skala bilden i stället för motorn:
  `WINIT_X11_SCALE_FACTOR=1` (winit-variabel) plus en fönsterstorlek du väljer — bilden blir något mjukare, GPU-kostnaden sjunker med kvadraten på skalfaktorn;
- kör spelet i ett fönster med lägre upplösning och låt compositorn skala upp det.

## Mätning

`perf` fungerar som vanligt på aarch64:

```sh
perf record -F 499 -p "$(pgrep -x vera20k)" -- sleep 10
perf report --stdio --sort symbol
```

Frame pacing är lättare att läsa från motorns egen prestandapanel (**Ctrl+Alt+F**). På en fläktlös ARM-bärbar dator bör du också hålla koll på CPU-governorn: med `ondemand` går de första sekunderna av en match på lägre klockfrekvens än jämviktsläget.

## Kända värdproblem

- En Vulkan-drivrutin vars Wayland-WSI misslyckas (se ovan) lämnar XWayland som enda alternativ; det är en drivrutinsbugg, inte en begränsning i motorn.
- Vissa compositorer behåller XWayland-buffertvägen i pipelinen, så bilden kan ligga en uppdatering efter en nativ Wayland-klient. Avstängd vertikal synk (Alternativ → Bildskärm) ger lägsta inmatningsfördröjning till priset av möjlig tearing.
