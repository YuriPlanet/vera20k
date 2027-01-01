---
layout: default
title: Harekât serileri
lang: tr
---

# Harekât serileri

Bir seri `campaigns/<seri>/campaign.ini` dosyasında bulunur. Her görev bir harita belirtir ve kuralları, rolleri, güzergâhları ve sonraki göreve aktarılacak durumu ayarlayabilir. Oyuncular aynı tarafı birlikte yönetebilir veya farklı roller üstlenebilir.

`asset campaign-check` ile oda açmadan bir görevi çalıştırabilirsiniz. Birlikte oynamak için LAN odası açın. İnternet odaları ayrıca lobi desteği gerektirir. Olağan **Harekât** menüsü, oyunun `battlemd.ini` harekât listesini kullanır.

[Anahtar başvurusu](campaign-manifest-keys.md) her bölüm için kabul edilen değerleri, varsayılanları ve okuma noktalarını listeler.

## Tek görevle başlayın

Bu seri düzeniyle başlayın.

```text
campaigns/broken-line/
  campaign.ini
  maps/opening.map
```

```ini
[Stage Opening]
Map=maps/opening.map
```

Varsayılan olarak odadaki tüm oyuncular haritanın `[Basic] Player` ayarında belirtilen tarafı yönetir. Birimler, binalar ve bütçe ortaktır. Yerel denetim görevi tek oyuncuyla çalıştırır.

Haritayı değiştirmeniz gerekmez. İki ila dört oyuncu için `[Stage Opening]` bölümüne `MinPlayers=2` ve `MaxPlayers=4` ekleyin. Tek oyunculu görevler için `MaxPlayers=1` kullanın.

`campaign.ini` dosyasını UTF-8 olarak kaydedin ve 64 KiB sınırında tutun. Noktalı virgül yorum başlatır. Bölüm adları, anahtarlar, görev, rol ve güzergâh kimlikleri ASCII büyük-küçük harf duyarsız karşılaştırılır. Kimlikler ASCII harfleri, rakamları, alt çizgi ve tire kullanır. Harita yolu seri klasörüne göredir ve eğik çizgi kullanır. Hem bildirim hem de haritaları seri içinde çözümlenmelidir. Sürücü harfi, üst klasör bölümü veya `CON` ve `COM1` gibi ayrılmış Windows aygıt adları olmadan sıradan dosya adları kullanın.

Başlık araması tam yerel ayarı, ardından temel dili, ardından `Title` değerini kullanır. Örneğin `Title.zh-CN`, `Title.zh` öncesinde gelir. Kurulumdaki listeler çözümlenen başlığa göre sıralanır. Tüm çevirileri içeren tek bir bildirim gönderin. Bildirim özeti yorumları ve satır sonlarını kapsar; oda bunu haritanın tam SHA-256 değeri ve eklemeler açıldıktan sonraki harita özetiyle birlikte karşılaştırır.

## Yazar denetimini çalıştırın

```text
asset campaign-check campaigns/broken-line/campaign.ini Opening 120 --ra2-dir "/path/to/Yuri's Revenge"
```

Görev kimliğini ve pozitif bir kare sayısını kullanın. Araç hazırlanmış haritayı yükler ve başvurulan her fraksiyonu denetler. Görevi Normal zorlukta sabit tohumla çalıştırır, tanılama kaydından yeniden kurar ve istenen her kareyi denetler. Sonuç `stage`, `manifest_sha256`, `map_sha256`, `checked_frames` ve `final_state_hash` içeren JSON'dur. Denetimi, görevin ulaşabileceği bir kare sayısıyla her hedef için çalıştırın.

Bildirim hatası dosyayı, bölümü, anahtarı, satır numarasını ve önerilen düzeltmeyi verir. **Bildirilmemiş bir rolü adlandıran yetki** hatasında noktadan önceki bölümü `[Roles <id>]` ile karşılaştırın. Bilinmeyen bir fraksiyon için haritanın gerçek `[Houses]` kimliklerini denetleyin. Odada dosya uyuşmazlığı varsa iki özeti karşılaştırın ve eklenen harita INI dosyalarını denetleyin. Gerçek rol seçimini, ara sahneleri ve güzergâh oylamalarını denetlemek için bir LAN oturumu çalıştırın.

## Rol ve ikinci görev ekleyin

Bu örnekteki açılış ve final haritaları `[Houses]` içinde `Americans` ve `Russians` gerektirir. Her iki görev de iki oyuncu alır. Bu oyuncuların ulaşabileceği her hedefe uygun rolleri ekleyin.

```ini
[Campaign]
Title=Broken Line
Title.zh-CN=断线

[Stage Opening]
Map=maps/opening.map
Title=Breakthrough
Title.zh-CN=突破
MinPlayers=2
MaxPlayers=2

[Roles Opening]
Lead=Americans
Support=Americans

[Grants Opening]
Lead.Russians=FullControl
Support.Russians=UnitsOnly

[Rules Opening]
NetworkDiplomacyBriefing=Yes

[Routes Opening]
Coast=Finale

[CarryOver Opening]
Globals=Yes
Countdown=Yes
House.Americans=Credits,Difficulty
House.Russians=Credits

[Stage Finale]
Map=maps/finale.map
MinPlayers=2
MaxPlayers=2

[Roles Finale]
Lead=Americans
Support=Americans
```

`Lead` ve `Support`, ana fraksiyonları `Americans` üzerinde tam yetkiye sahiptir. `Lead` ayrıca taktik emirler ve `Russians` üzerinde tam denetim gerektiren komutlar verebilir. `Support`, `Russians` için taktik emir verebilir. Ek yetki o görev için rolüne aittir. Rol orada da gerekiyorsa finalde yeniden bildirin.

Sonuç ekranı her dalı hedef görevin başlığıyla etiketler. Yerleşik **Yeniden dene** geçerli görevi ve gelen aktarımını kullanır. Yeniden dene adı geçerli görev için ayrılmıştır. Yerleşik eylemi kullanmak için adı atlayın. **Devam** altında gösterilen bir güzergâh için farklı bir dal kimliği kullanın. Kapalı bir döngü bir görevi yeniden ziyaret edip giden kaydı uygulayabilir.

`Globals`, `Countdown` ve `MapStage` mantıksal değerler alır ve varsayılanı `No`dur. `House.<id>` virgülle ayrılmış liste olarak `Credits`, `Difficulty` veya ikisini alır. Her alıcı harita aktarılan fraksiyon kimliklerini içermelidir. Haritanın `[Basic] CarryOverMoney` değeri kredi eklemesini ölçekler, `CarryOverCap` ise sınırlar. Aktarılan tutarın tamamını alıcı fraksiyonun bütçesine eklemek için `CarryOverMoney=100%` ve `CarryOverCap=-1` kullanın. Kaydedilmiş bir geri sayımı kabul etmek için alıcı haritada `TimerInherit=Yes` ayarlayın.

### Kural geçersiz kılmaları

Görevi ve salt okunur rol ile yetki özetini **Diplomasi** altında göstermek için `NetworkDiplomacyBriefing=Yes` ayarlayın. Brifingi `[Basic] Briefing` içine veya senaryonun brifingini `MISSIONMD.INI` içine koyun. Harita metninde satır sonu için `@` kullanın.

## Kurun ve oda açın

Seriyi oyun klasöründe veya etkin modda `campaigns/<seri>/` altına koyun. Her oyuncu aynı oyun derlemesine, kurallara ve harekât dosyalarına ihtiyaç duyar. Haritaların eklediği dosyalar dahil klasör düzenini koruyun. İki konumda da aynı adlı seri varsa etkin mod sağlar.

1. Bir LAN odası açın. Mod listesinde kurulu harekâtlar ve özel seriler bulunur. Haritayı arşivden çıkarmadan ve `campaign.ini` oluşturmadan kurulu harekâtı ve haritayı doğrudan seçebilirsiniz.
2. Görevi ve zorluk seviyesini seçin. **Ortak taraf** seçiliyken herkes `[Basic] Player` ile belirtilen tarafı yönetir. Aynı rolü birden fazla oyuncuya vererek tarafı ve yetkileri paylaşmalarını sağlayabilirsiniz. `+` işareti alınmış rolleri gösterir. Önce boş roller dağıtılır, sonra ek oyunculara ilk rol verilir. Başlamadan önce dağılımı kontrol edin.
3. Oda hazır olduğunda başlatın. Eksik rol, uyuşmayan dosyalar veya görev sınırları dışındaki oyuncu sayısı maçın başlamasını engeller. Başlatma, görev başlamadan iptal olursa, örneğin bir bilgisayar görevi yükleyemezse, oda aynı görev, aynı zorluk seviyesi ve aktarılan durumla geri gelir. Sunucu görevi yeniden başlatabilir.

İnternet odaları, `campaign_rooms` duyuran ve harekât seçeneklerini kabulde, başlangıçta ve izleyicilere ileten bir WOL lobisi gerektirir. İnternet lobisi harekât odalarının kullanılamadığını bildirirse LAN kullanın. [Ağ başvurusu](../en/Networking.md#multiplayer-campaign-rooms)

Bir rol, diğer fraksiyonlar üzerinde taktik yetki kazanabilir. Yazar, oyundaki **Diplomasi** düğmesine salt okunur bir brifing ve rol özeti ekleyebilir. **Rol** sütunu oyuncular içindir. Bağlantı düzeyindeki izleyicilerin rolü yoktur ve görev kapasitesine sayılmaz. Sunucu olağan lobi satırlarına seyirci yerleştirdiyse harekâtı başlatmadan önce bu satırları temizleyin. Lobide varsa **İzle** eylemini kullanın.

Oyun içi bir ara sahne, oyuncular aynı noktaya ulaşana kadar maçı tutabilir. Çevrimiçi maçta bağlantısı kopan bir oyuncu yaklaşık yarım dakika beklenir, sonra diğerleri devam eder; o oyuncu dönünce arayı kapatır. Sonuç ekranında **Yeniden dene** görevi giriş kaydından başlatır. **Diğer güzergâh** kullanılabilir hedefler arasında geçiş yapar. **Devam** gösterilen hedefe oy verir ve giden görevin seçili durumunu aktarır. Sonuç oylamasındaki her oyuncu aynı eylemi seçmelidir; çevrimiçi maçta bağlantısı kopan oyuncu beklenmez. İzleyiciler oylama sırasında ayrılabilir.

## Oynanmış bir görevi yeniden oynatın

Kayıtla eşleşen oyun derlemesini ve varlıkları kullanın. Haritayı `campaigns/<seri>/` altında kaydedildiği yolda tutun. Tanılama kaydı, kabul edilen rolleri, yetkileri ve aktarımı ve ara sahne beklemelerinde kullanılan simülasyon girdilerini içerir.

```text
vera20k --replay replays/session.json --ra2-dir "/path/to/Yuri's Revenge"
vera20k --replay-verify replays/session.json --ra2-dir "/path/to/Yuri's Revenge"
```

İlk komut oynatmayı açar. İkincisi, pencere veya lobi bağlantısı olmadan doğrular ve son durum özetini yazdırır. Başsız doğrulayıcı orijinal oyunun kurallarını kullanır. Oyun uyumsuz bir sürüm bildirirse yeni bir tanılama kaydı oluşturun. [Tanılama oynatma biçimi](../en/Networking.md#diagnostic-replays)
