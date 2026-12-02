---
layout: default
title: VERA20k Motoru
lang: tr
---

# VERA20k

[English](../) · [简体中文](../zh-CN/) · [Deutsch](../de/) · [العربية](../ar/) · [Русский](../ru/) · [Svenska](../sv/) · [ไทย](../th/) · **Türkçe**

[Harekât bildirimleri](campaign-manifest.md)

Red Alert 2: Yuri's Revenge — Rust ile sıfırdan yeniden yazıldı.

Bu sayfa kodun kısa bir haritasıdır. Kodla çelişirse doğru olan koddur. Her modülün başındaki `//!` yorumu, modülün ne yaptığını ve nelere bağımlı olabileceğini açıklar.

## Kod

Aşağıdaki yollar `src/` altındadır. Çalışma alanında iki crate var:

- `vera20k-core` (`src/Cargo.toml`): varlıklar, kurallar, haritalar, simülasyon, ağ, ortak yardımcılar ve headless ile skirmish giriş noktaları.
- `vera20k` (`Cargo.toml`): uygulama, render, arayüz, ses, varlık araçları ve oyun çalıştırılabilir dosyası. Çekirdeğin modüllerini yeniden dışa aktarır.

- `sim/` — tüm oyun durumu ve deterministik oyun mantığı.
- `render/` — wgpu tabanlı render motoru.
- `app/` — pencere, girdi, yükleme ve kaydetme; sim, render, ui, audio ve net'i birbirine bağlar.
- `ui/` — menüler, iletişim kutuları, oyun içi ekranlar ve yan panel.
- `audio/` — ses efektleri ve müzik.
- `net/` — LAN ve çevrimiçi UDP taşıması, güvenilir teslim ve eşzamanlı komut alışverişi.
- `rules/` — orijinal oyunun INI dosyaları ve katmanları.
- `map/` — haritalar, ortamlar (theaters), arazi, tetikleyiciler ve rastgele harita oluşturucu.
- `assets/` — orijinal dosya biçimleri için ayrıştırıcılar (`.mix`, `.shp`, `.vxl`, `.pal`, Bink videoları ve daha fazlası).
- `util/`, `asset_tools/` ve `bin/` — ortak yardımcılar, varlık inceleme araçları ve ek programlar.

## Parçalar nasıl birleşiyor

Değişebilen tüm oyun durumu tek bir yapıda tutulur: `Simulation` (`src/sim/world/mod.rs`). `SimRuntime::advance_frame()` bir kareyi orijinal oyunun kare sırasıyla çalıştırır.

Uygulama, oyuncu girdisini simülasyon için komutlara dönüştürür. Her kareden sonra yeni durumu render motoruna verir ve o karenin ürettiği sesleri çalar. Render işlemi yalnızca simülasyon durumunu okur; `sim/` ise hiçbir zaman `render/`, `ui/`, `audio/` veya `net/` modüllerine bağımlı değildir.

![Uygulama simülasyona komut gönderir ve dünya durumunu alır; görüntülemeye çizim verilerini gönderir.](../images/architecture.tr.png)

## Determinizm

Aynı durum, girdiler ve rastgele tohum her platformda ve her işlemcide aynı sonucu vermelidir.

- Simülasyon matematiği, kayan noktalı sayılar yerine sabit noktalı `SimFixed` türünü tercih eder.
- Üç rastgele sayı akışı, orijinaldeki üç üretece karşılık gelir. Yanlış akıştan yapılan bir çekiliş, sonraki tüm çekilişleri değiştirir.
- Nesneler, orijinaldeki aktif nesne sırasına göre sırayla hareket eder.

Normal oyun, tanılama amaçlı tekrar kaydı için tüm durumun hash'ini 15 karede bir alır; testler ve kıyaslamalar bunu her karede alabilir. Çok oyunculu oyun kare başına ayrı bir eşitleme sağlama toplamı kullanır; hesaplama, alışveriş ve karşılaştırma simülasyon, oturum ve ağ komut sahiplerince yapılır.
