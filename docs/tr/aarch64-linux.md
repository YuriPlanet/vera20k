---
layout: default
title: aarch64 Linux üzerinde derleme ve çalıştırma
lang: tr
---

# aarch64 Linux üzerinde derleme ve çalıştırma

VERA20K, mobil cihazlardan türetilmiş GPU'lara sahip ARM dizüstü bilgisayarlar ve tek kart bilgisayarlar dahil olmak üzere 64 bit ARM Linux ana makinelerinde derlenir ve çalışır. Bu sayfa, bu ana makinelerin README'deki genel Linux talimatlarına ek olarak neye ihtiyaç duyduğunu anlatır.

## Derleme

```sh
sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config
cp config.toml.example config.toml    # çalıştırmadan önce ra2_dir ayarlayın
cargo build --release --bin vera20k
```

Derlemede mimariye özgü hiçbir şey yoktur; `cargo build --release` x86-64'te olduğu gibi çalışır. Aşağıdaki iki ayar yalnızca derleme süresini kare süresiyle takas eder.

### Ana makine CPU'suna göre ayar

`-C target-cpu`, LLVM'nin ana makinenin gerçekten sahip olduğu komut kümesini kullanmasını sağlar (LSE atomikleri, CRC, nokta çarpımı). Cortex-A78/A76 sınıfındaki bir çekirdekte:

```sh
RUSTFLAGS="-C target-cpu=neoverse-n1" cargo build --release --bin vera20k
```

`-C target-cpu=native` yalnızca kendisini derleyen makinede çalışacak bir derleme için de geçerlidir. Bu bayrakların ikisini de başka ARM ana makineleri için hazırlanan bir ikiliye koymayın: daha eski çekirdekler (Cortex-A72 ve altı) bu özelliklerin bir kısmından yoksundur.

### Bağlantı zamanı iyileştirmesi

Kare başına CPU bütçesi, tüm programın derlenmesinden yarar. `Cargo.toml` içinde release profiline ait bir geçersiz kılma yoktur; isterseniz yerel olarak ekleyin:

```toml
[profile.release]
lto = "thin"
codegen-units = 1
```

Thin LTO birkaç dakika derleme süresi ekler (ölçüldü: 4 çekirdekli bir A78 ana makinesinde tam `vera20k` ikilisi için 4–5 dk → 9–10 dk) ve çalışma zamanı davranışını değiştirmez.

## Çalıştırma

İkilinin çalışan bir Vulkan (veya GL) WSI'ye ihtiyacı vardır. Motoru suçlamadan önce sürücünün hangi yüzeyleri sunduğuna bakın:

```sh
vulkaninfo | grep -iE "surface"
```

### X11 ve Wayland

VERA20K normal bir winit uygulamasıdır ve sürücü `VK_KHR_wayland_surface` eklentisini doğru uyguladığında Wayland üzerinde yerel olarak çalışır. Mobil kökenli bazı Vulkan sürücüleri bu eklentiyi duyurur ancak gerçek bir Wayland yüzeyinde `vkGetPhysicalDeviceSurfaceCapabilitiesKHR` çağrısında başarısız olur; wgpu bunu `vulkan not compatible with provided surface` olarak bildirir. Böyle bir ana makinede oyunu XWayland üzerinden çalıştırın — ya bir X11 oturumundan başlatın ya da X11 arka ucunu zorlayın:

```sh
env -u WAYLAND_DISPLAY DISPLAY=:0 ./target/release/vera20k
```

`EGL_PLATFORM=x11`, bu sürücülerde hiç Wayland platformu olmayan GL arka ucu için gereklidir.

### Yüksek DPI ekranlar

Pencereyi ölçekleyen bir kompozitör (1'in üzerinde ölçek faktörlü KDE, HiDPI panelde GNOME) motorun fiziksel piksel sayısıyla işlemesine yol açar; küçük bir tümleşik GPU'da baskın GPU maliyeti budur. Bundan kaçınmanın iki yolu:

- kareyi motor yerine kompozitörün ölçeklemesine izin verin:
  `WINIT_X11_SCALE_FACTOR=1` (winit değişkeni) ve seçeceğiniz pencere boyutu — görüntü biraz yumuşar, GPU maliyeti ölçek faktörünün karesiyle düşer;
- oyunu daha düşük çözünürlüklü bir pencerede çalıştırıp kompozitörün büyütmesine izin verin.

## Ölçüm

`perf` aarch64'te her zamanki gibi çalışır:

```sh
perf record -F 499 -p "$(pgrep -x vera20k)" -- sleep 10
perf report --stdio --sort symbol
```

Kare temposunu motorun kendi performans panelinden okumak daha kolaydır (**Ctrl+Alt+F**). Fansız bir ARM dizüstünde CPU governor ayarını da izleyin: `ondemand` ile maçın ilk saniyeleri kararlı durumdan daha düşük saat hızında çalışır.

## Bilinen ana makine sorunları

- Wayland WSI'si başarısız olan bir Vulkan sürücüsü (yukarıya bakın) XWayland'i tek seçenek olarak bırakır; bu bir sürücü hatasıdır, motor sınırlaması değildir.
- Bazı kompozitörler XWayland arabellek yolunu işlem hattında tutar, bu yüzden görüntü yerel bir Wayland istemcisinin bir yenileme gerisinde kalabilir. Dikey eşitlemeyi kapatmak (Seçenekler → Ekran) olası yırtılma pahasına en düşük giriş gecikmesini verir.
