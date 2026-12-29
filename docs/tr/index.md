---
layout: default
title: VERA20k Motoru
lang: tr
---

# VERA20k

[English](../en/) · [简体中文](../zh-CN/) · [Deutsch](../de/) · [العربية](../ar/) · [Русский](../ru/) · [Svenska](../sv/) · [ไทย](../th/) · **Türkçe**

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
- `net/` — LAN ve çevrimiçi UDP taşıması, güvenilir teslim ve eşzamanlı komut alışverişi. LAN ve çevrimiçi oyunun nasıl işlediğini [Networking.md](../en/Networking.md) anlatır.
- `rules/` — orijinal oyunun INI dosyaları ve katmanları.
- `map/` — haritalar, ortamlar (theaters), arazi, tetikleyiciler ve rastgele harita oluşturucu.
- `assets/` — orijinal dosya biçimleri için ayrıştırıcılar (`.mix`, `.shp`, `.vxl`, `.pal`, Bink videoları ve daha fazlası).
- `util/`, `asset_tools/` ve `bin/` — ortak yardımcılar, varlık inceleme araçları ve ek programlar.

## Parçalar nasıl birleşiyor

Değişebilen oyun durumunun sahibi `Simulation` (`src/sim/world/mod.rs`)'dır. `SimRuntime` onu maç kaynaklarına bağlar; `SimRuntime::advance_frame()` karenin deterministik aşamalarını yürütür.

Uygulama, oyuncu girdisini simülasyon için komutlara dönüştürür. Her kareden sonra yeni durumu render motoruna verir ve o karenin ürettiği sesleri çalar. Render işlemi yalnızca simülasyon durumunu okur; `sim/` ise hiçbir zaman `render/`, `ui/`, `audio/` veya `net/` modüllerine bağımlı değildir.

![Uygulama simülasyona komut gönderir ve dünya durumunu alır; görüntülemeye çizim verilerini gönderir.](../images/architecture.tr.png)

## Determinizm

Aynı durum, girdiler ve rastgele tohum her platformda ve her işlemcide aynı sonucu vermelidir.

- Simülasyon matematiği, kayan noktalı sayılar yerine sabit noktalı `SimFixed` türünü tercih eder.
- Üç rastgele sayı akışı, orijinaldeki üç üretece karşılık gelir. Yanlış akıştan yapılan bir çekiliş, sonraki tüm çekilişleri değiştirir.
- Nesneler, orijinaldeki aktif nesne sırasına göre sırayla hareket eder.

Normal oyun, tanılama amaçlı tekrar kaydı için tüm durumun hash'ini 15 karede bir alır; testler ve kıyaslamalar bunu her karede alabilir. Çok oyunculu oyun kare başına ayrı bir eşitleme sağlama toplamı kullanır; hesaplama, alışveriş ve karşılaştırma simülasyon, oturum ve ağ komut sahiplerince yapılır.

## Özellik belgeleri

- [Tekrarı videoya aktarma](../en/replay-video.md): kaydedilmiş bir maçı gerçek işleyici ve ffmpeg ile MP4'e işleyin.
- [Harekât bildirimleri](campaign-manifest.md) — aşamalar, roller, aktarılan durum, yerel denetimler ve oda kurulumu.
- [Otomatik onarım](../en/auto-repair.md): Seçenekler'de işaretleyin, hasarlı binalarınız kendi kendine onarılsın.
- [Kampanya oyun hızı](../en/campaign-game-speed.md): Oyun Denetimleri her kampanya görevinde Oyun Hızı'nı gösterir; Yeniden Başlat ve sonraki görev, oynadığınız hızı korur.
- [Otomatik kayıt](../en/autosave.md): `[VERA] AutosaveMinutes=` çevrimdışı bir maçı birkaç dakikada bir kaydeder.
- [Kayıt sıkıştırma](../en/save-compression.md): `[VERA] SaveCompression=` yeni kayıtları sıkıştırır, Yükle sayfası yine de başlıklarını okur.
- [Film altyazıları](../en/movie-subtitles.md): düzeltilen CJK glif kırpılması, `[VERA] MovieSubtitleOutline=` seçeneği ve çevrimdışı `subtitle-preview` işleyicisi.
- [Renk görüşü filtresi](../en/color-vision-config.md): tüm görünüm alanını daltonize eden `[VERA] ColorVisionMode=` istemci seçeneği.
- [Geniş ekran resimleri](../en/widescreen.md): bir modun ya da oyuncunun `[VERA] WideMainMenu=` menüleri, puan sayfaları ve yükleme ekranları için kendi resimleri.
- [HD görseller](../en/hd-art.md): `[VERA] HdArtWithPack=` anahtarı, tekerlekle yakınlaştırılan savaş alanının üzerinde yapay zekâyla büyütülmüş görseller ve HD yan panel (Page Up değiştirir).
- [Opus sesleri ve müziği](../en/opus-audio.md): bir ses, müzik parçası ya da alay yerine `<name>.opus` dosyası çalınır.
- [Oyun sonu ekranları](../en/ini-end-game-screens.md): sonuç kartı, teması ve puan ekranının kendi görselleri.
- [Feribot emri](../en/ferry.md): J'ye basıp bir bırakma noktasına tıklayın; taşıyıcı birimleri oraya götürsün ve daha fazlası için geri dönsün.
- [Düzen çizgisi](../en/formation-line.md): F'yi basılı tutup sol düğmeyle sürükleyin, grup çizilen çizgi boyunca dizilsin.
- [Sağlık çubuğu kipleri](../en/health-bars.md): `[VERA] HealthBars=` istemci seçeneği.
- [RA2 kipi](../en/ra2-mode.md): Seçenekler'de işaretleyin, bir sonraki açılıştan itibaren özgün Red Alert 2 oynansın.
- [Lobide oyuncu renkleri](../en/skirmish-colors.md): lobinin listelediği otuz renk ve bir modun kendi renkleri için `[SkirmishColors]`.
- [Arayüz düzeni](../en/interface-layout.md): `veraui.ini`, bir modun yan panel, komut çubuğu ve yan panel parçaları için kendi yerleri.
- [Bilgisayar oyuncuları en yakın düşmanı seçer](../en/ai-nearest-enemy.md): herkesin herkese karşı olduğu oyunda bilgisayar oyuncularının insanı düşman seçmesini engelleyen `[General] AINearestEnemy=` kural anahtarı.
- [Jetpack'ler dolu karenin yanına iner](../en/jumpjet-land-nearby.md): iniş karesi reddedilen bir Nighthawk'ı en yakın boş kareye gönderen `[JumpjetControls] LandNearby=` kural anahtarı.
- [Yumuşak jetpack yönelimi](../en/jumpjet-smooth-facing.md): Nighthawk gövdesinin kalkışta ve indirmede sıçramasını önleyen `[JumpjetControls] SmoothFacing=` kural anahtarı.
- [Yüksek köprü güverteleri](../en/level-bridge-decks.md): yüksek bir köprü tek bir güverte yüksekliği tutar, böylece bir harita onu bir vadi ya da yamaç üzerinden geçirebilir.
- [Mini harita işaretleri](../en/minimap-beacons.md): Seçenekler'de işaretleyin, B'ye basıp mini haritaya tıklayarak uzakta bir işaret koyun.
- [Menü başvurusu](../en/menu-reference.md): bir oyuncunun maç içinde ve dışında açabildiği her sayfa ve menü, her ayarın nerede saklandığıyla birlikte.
- [Harita biçimi](../en/map-format.md): daha büyük haritalar ve 30 oyuncuya kadar haritalar; harita düzenleyicileri ve araçları yazanlar için.
- [Birincil fabrika rotasyonu](../en/primary-rotation.md): birkaç fabrika seçip I'ye basın, sırayla birincil olsunlar.
- [Rastgele harita ekleri](../en/random-map-extras.md): üretilen haritaya ekleme yapan paylaşım kodları, ön ayarlar ve seçimler, bir modun kendileri için `RMGMD.INI [Extras]`.
- [Dış başlatmalar](../en/spawn.md): bir başlatıcının `-SPAWN` maçından önce çalıştırdığı `vera20k --probe` ve `--generate-map`, tarayıcının `probe()` ve `generate_map()` işlevleri.
- [İlişki renkleri](../en/relation-colours.md): Alt+A'ya basın; kendi tarafınız mavi, müttefikleriniz yeşil, düşmanlarınız kırmızı çizilsin.
- [SHP bina kuleleri](../en/ini-shp-turret-anims.md): 32 karelik animasyon olarak çizilen bina kulesi için kural anahtarları.
- [Yan panel yapı listesi sütunları](../en/sidebar-columns.md): Seçenekler'deki, yan panelin kendi genişliği içinde üç ile beş yapı resmini bir satıra yerleştiren liste.
- [Skirmish hile kodları](../en/skirmish-cheats.md) çevrimdışı bir maçta kredi verir, haritayı açar ve araç oluşturur.
- [Arazi deformasyonu](../en/terrain-deformation.md): skirmish oyun seçeneklerindeki, patlamaların zemini çökertmesini ve nükleer saldırıların krater bırakmasını sağlayan kutu.
- [Süper silah sınırı](../en/superweapon-limit.md): skirmish oyun seçeneklerindeki, her süper silahtan 20'ye kadar izin veren ve her birinin kendi atışını doldurduğu kaydırıcı ile `SuperWeaponPerBuilding=` anahtarı.
- [Biçerdöverlere otomatik saldırı yok](../en/no-harvester-auto-attack.md): birimlerin biçerdöverleri kendiliğinden hedef seçmesini durduran Oyun Seçenekleri kutusu; biçerdöverler yine de hasar alır.
- [Tiberian Sun buzu](../en/ts-ice.md): Ice Lake, kar haritaları için paketlenmiş buz döşemeleri ve Firestorm'un buz mekaniği.
- [Retail'in kapalı bıraktığı stok kuralları](../en/dormant-stock-rules.md): `Assaulter=`, `CanDetonateTimeBomb=` ve yalnızca bir modun ya da haritanın açtığı diğer gamemd anahtarları.
- [Tiberian Sun iyon topu](../en/ts-ion-cannon.md): `Type=IonCannon`, bir kareye iyon patlaması atan Tiberian Sun süper silahı; bir mod ya da harita bunu listeye ekleyerek açar.
- [Eşzamanlı yıldırım fırtınaları](../en/lightning-storm-concurrency.md): `[General] LightningStormMaxConcurrent=` bir modun ya da haritanın aynı anda birkaç fırtına çalıştırmasını sağlar; bu olmadan orijinal tek fırtınalı oyun sürer.
- [Tiberian Sun limpetleri](../en/ts-limpets.md): `LimpetFactor=`, `AV=`, `IsLimpetMine=` ve `IsLimpetDrone=`, bir aracı yavaşlatan ve saldırganın onun içinden görmesini sağlayan Firestorm limpet mayınları.
- [Tiberian Sun enkaz sesleri](../en/ts-anim-sounds.md): Yuri's Revenge'in kaldırdığı `BounceSound=` ve `ExpireSound=` anahtarları; zıplayan enkaz ve `[VoxelAnims]` için.
- [Tiberian Sun ağları](../en/ts-webs.md): piyadeyi yerine çivileyen Firestorm'un `Webby=` savaş başlıkları, `IsWebImmune=` ve `Struggle` dizisiyle.
