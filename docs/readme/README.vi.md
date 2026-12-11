<img src="../images/new-conscirpt-hero-image.png" alt="Ảnh bìa VERA20K" width="100%">

<p align="center" dir="ltr">
  <strong>Tiếng Việt</strong> · <a href="README.sv.md" lang="sv">Svenska</a> · <a href="README.zh-CN.md" lang="zh-CN">简体中文</a> · <a href="README.zh-TW.md" lang="zh-TW">繁體中文</a> · <a href="README.de.md" lang="de">Deutsch</a> · <a href="README.ar.md" lang="ar" dir="rtl"><img src="../images/readme-arabic.svg" height="24" align="top" alt="العربية"></a> · <a href="README.es.md" lang="es">Español</a> · <a href="README.ko.md" lang="ko">한국어</a> · <a href="README.ru.md" lang="ru">Русский</a> · <a href="README.th.md" lang="th">ไทย</a> · <a href="README.tr.md" lang="tr">Türkçe</a> · <a href="../../README.md" lang="en">English</a>
</p>
<p align="center" dir="ltr">
  <a href="https://discord.gg/kmjRUn5m5F"><img src="https://img.shields.io/badge/dynamic/xml?url=https://badgen.net/discord/online-members/kmjRUn5m5F&amp;query=substring-after%28/%2A/%40aria-label%2C%20%27%3A%20%27%29&amp;label=VERA20K%20Discord&amp;style=flat&amp;color=5865F2&amp;logo=discord&amp;logoColor=white&amp;cacheSeconds=3600" alt="Tham gia Discord" height="23" align="middle"></a>
  <img src="https://img.shields.io/badge/VERA20K_QQ-1097193563-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="Nhóm QQ (VERA20K)" height="23" align="middle">
  <img src="https://img.shields.io/badge/RA20K.com_QQ-319832195-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="Nhóm QQ (RA20K.com)" height="23" align="middle">
  <a href="https://space.bilibili.com/3747591147752186"><img src="https://img.shields.io/badge/Bilibili-VERA20K-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="VERA20K trên Bilibili" height="23" align="middle"></a>
  <a href="https://space.bilibili.com/24957695"><img src="https://img.shields.io/badge/Bilibili-Rust%E7%BA%A2%E8%AD%A6-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="Rust红警 trên Bilibili" height="23" align="middle"></a>
</p>

# VERA20K

VERA20K là bản tái triển khai mã nguồn mở bằng Rust của engine Red Alert 2: Yuri's Revenge do cộng
đồng dẫn dắt. Hãy tự chuẩn bị bản trò chơi của riêng bạn để bắt đầu phát triển hoặc chơi game.

VERA20K do game thủ làm ra, dành cho game thủ, và game thủ có tiếng nói cuối cùng về hướng đi của
dự án.

<img src="../images/vera20k-screenshots.png" alt="VERA20K: màn hình thiết lập skirmish và cảnh trong trận" width="100%">

## Tải về và chơi

1. Cài Red Alert 2: Yuri's Revenge từ Steam hoặc ứng dụng EA.
2. Tải VERA20K cho hệ điều hành của bạn từ [trang phát hành](https://github.com/YuriPlanet/vera20k/releases).
3. Mở tệp bạn vừa tải về. Nó sẽ tìm trò chơi của bạn và cài VERA20K vào một thư mục riêng.

Gặp khó khăn? Xem [trang trợ giúp](https://vera20k.org/help) (tiếng Anh).

Chơi trên điện thoại hoặc máy tính bảng Android dùng chip ARM 64-bit? Từ v0.4.8, hãy tải APK từ [trang phát hành Android](https://github.com/YuriPlanet/vera20k-shell/releases).

Chơi trên Nintendo Switch? Hãy thử [bản homebrew không chính thức](https://gitee.com/chumenzuoguai/vera20k-switch/releases) của chumenzuoguai.

Chơi trên máy tính HarmonyOS? Hãy thử [bản HRA20K không chính thức](https://github.com/IChuJianI/HRA20K/releases) của IChuJianI.

## Tình trạng

Chế độ Skirmish và các trận qua LAN hoặc Internet đã chơi được. VERA20K còn có những tính năng mà bản gốc chưa từng có, như lệnh đội hình, biến dạng địa hình và chế độ RA2. Mod và bản đồ cũng có thể thêm mã riêng bằng [mô-đun Wasm](../en/wasm-modules/guide.md). Các chiến dịch vẫn chưa xong. Tiếp theo, chúng tôi muốn làm xong chúng, giúp các trận lớn chạy tốt trên máy tính cũ và thêm chế độ chơi và tính năng mới. Chúng tôi cũng muốn sửa lỗi, cải thiện trình tạo bản đồ ngẫu nhiên và làm giao diện tốt hơn, nhất là cho phần chơi nhiều người.

## Đóng góp

**Các PR được đánh giá cao** — tái cấu trúc mã, hiệu năng, tìm đường, UI/UX, trình tạo bản đồ ngẫu nhiên.

Người đóng góp có thể nhận phụ trách các phần của engine, với nhiều tự do để thực hiện những thay
đổi giúp VERA20K tiến lên.

Những người bảo trì sẽ hỗ trợ xem xét, tích hợp và sát nhập. Bạn vẫn được ghi công đầy đủ cho đóng góp
của mình. Xem [CONTRIBUTING.md](../../CONTRIBUTING.md) để biết điều khoản đóng góp.

Quản trị viên: [Halvor Nikolai Rusten](https://github.com/hrusten), [Randerion(HaoJun0823)](https://github.com/HaoJun0823), [libi](https://github.com/libi), [Norrapat Nimmanee](https://github.com/icharge)

Người bảo trì: [风雨声](https://github.com/996666925), [Kironix](https://github.com/EncoreAlpha), [zzzzzzzh321](https://github.com/zzzzzzzh321), [八音盒](https://github.com/1372704087), [hathlife](https://github.com/hathlife), [IronShock](https://github.com/IronShock)

Thảo luận diễn ra trên [Discord](https://discord.gg/kmjRUn5m5F) và trong nhóm QQ (1097193563).

## Kiến trúc

Engine có ba phần chính:

- **Mô phỏng (Simulation):** Nắm giữ trạng thái và nguyên lý của lối chơi.
- **Kết xuất (Rendering):** Dùng GPU để vẽ địa hình, đơn vị và công trình bằng đồ họa của trò chơi gốc.
- **Ứng dụng (Application):** Xử lý đầu vào, menu, âm thanh và tích hợp nền tảng, kết nối các hệ
  thống với nhau.

Sự tách biệt này giúp lối chơi mang tính tất định (deterministic).

Mũi tên thể hiện luồng dữ liệu:

![Ứng dụng gửi lệnh đến phần mô phỏng, phần mô phỏng trả về trạng thái thế giới; ứng dụng gửi dữ liệu vẽ đến phần kết xuất.](../images/architecture.png)

### Engine và các shell nền tảng

Kho mã này là engine. Với mỗi nền tảng, nó chỉ chứa điểm khởi đầu viết bằng Rust và nửa native của cầu nối với nền tảng, không chứa ứng dụng nền tảng. Shell nền tảng dựng ứng dụng quanh engine: dự án nền tảng, mã bằng ngôn ngữ của nền tảng mà engine gọi tới (Kotlin, Swift, ArkTS, v.v.), biểu tượng và tài nguyên ứng dụng khác, đóng gói, ký và phát hành ứng dụng.

- [vera20k-shell](https://github.com/YuriPlanet/vera20k-shell) chứa các shell chính thức: hiện có Android; iOS, HarmonyOS, Nintendo Switch và Linux trên ARM đang được lên kế hoạch.
- Các ứng dụng khác nhúng engine, như ứng dụng Android của trình khởi chạy VERA20K, là shell riêng và được build trực tiếp từ kho mã này.

Bộ cài đặt máy tính cho Windows, macOS và Linux vẫn được build tại đây.

## Build và chạy

<p dir="ltr">
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml?query=branch%3Amain" title="Lần chạy gần nhất của bài kiểm thử thư viện trên Linux (chạy thủ công)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml/badge.svg?branch=main" alt="Kiểm thử thư viện trên Linux" height="23" align="middle"></a>
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml?query=branch%3Amain" title="Lần chạy gần nhất của bài kiểm thử thư viện trên Windows (chạy thủ công)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml/badge.svg?branch=main" alt="Kiểm thử thư viện trên Windows" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/" title="Số dòng mã Rust"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-loc.svg" alt="Số dòng mã Rust" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#pillars" title="Điểm sức khỏe mã Rust (AI)"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-health.svg" alt="Điểm sức khỏe mã Rust (AI)" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#subsystems" title="Nợ kỹ thuật (AI)"><img src="https://yuriplanet.github.io/vera20k/stats/badges/tech-debt.svg" alt="Nợ kỹ thuật (AI)" height="23" align="middle"></a>
</p>

Bạn cần:

- **Rust và Git:** [Rust](https://rustup.rs/) 1.97 trở lên, cài bằng rustup, và
  [Git](https://git-scm.com/).
- **Công cụ build:** trên Windows là Visual Studio C++ build tools, mà trình cài Rust sẽ đề nghị
  cài; trên macOS là `xcode-select --install`; trên Debian và Ubuntu là
  `sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config`.

```sh
git clone https://github.com/YuriPlanet/vera20k.git
cd vera20k
cp config.toml.example config.toml
# Sửa config.toml và đặt ra2_dir thành thư mục trò chơi của bạn trước khi chạy:
cargo run --release --bin vera20k
```

Giờ thì trò chơi sẽ khởi động. Chúc bạn phát triển và thử nghiệm vui vẻ!

## Cách chúng tôi làm việc

Những người đóng góp xây dựng và duy trì VERA20K với sự hỗ trợ của các AI coding agent dưới sự định
hướng và xem xét của con người. Chúng tôi nghiên cứu cách trò chơi gốc vận hành, tái triển khai
các cơ chế và định dạng tệp tương thích bằng Rust, rồi kiểm chứng độ tương thích bằng
[công cụ so sánh](../../tools/native_oracle.md) và chơi thử. Các agent tuân theo [AGENTS.md](../../AGENTS.md).

<a href="https://yuriplanet.github.io/vera20k/stats/"><img src="https://yuriplanet.github.io/vera20k/stats/repo-stats.svg" alt="Thống kê kho mã VERA20K: số dòng mã Rust, chất lượng mã AI, nợ kỹ thuật và xu hướng 150 ngày" width="100%"></a>

## Tùy biến

Bạn có thể thêm mod, bản đồ, nhạc của riêng mình và nhiều thứ khác. Chúng được đặt trong thư mục
VERA20K: thư mục cài đặt trên Windows, `~/Library/Application Support/VERA20k` trên macOS và
`~/.local/share/VERA20k` trên Linux.

Mặc định, VERA20K dùng luật chơi của bản Yuri's Revenge gốc. Trong **Options**, bạn có thể chỉnh
âm thanh, đồ họa và cách điều khiển hoặc bật các tính năng của VERA. Trò chơi lưu các tùy chọn
trong `VERA.INI`. Các tùy chọn riêng của VERA nằm trong mục `[VERA]`.

- **Mod:** trong **Options → Mods**, **Add Mod** cài một mod bạn đã tải về, còn **New Mod** bắt đầu một mod của riêng bạn. Mỗi mod có thư mục riêng trong `Mods`.
- **Bản đồ:** đặt tệp `.map`, `.mpr` hoặc `.yrm` vào `Maps` để chơi trong Skirmish. Bản đồ bạn tải về khi chơi trực tuyến cũng được lưu ở đó.
- **Nhạc:** đặt tệp WAV hoặc AUD vào `musics` và thêm tệp `music.ini` vào đó với `enable=yes` trong mục `[Music]`. Nhạc của bạn sẽ phát trong trận cùng với nhạc của trò chơi; với `ExclusiveMode=yes`, chỉ nhạc của bạn được phát.
- **Đồ họa HD:** [gói đồ họa HD](../en/hd-art.md) được cài và chọn giống như một mod. Sau đó bật **HD art** trong **Options**.
- **Ngôn ngữ:** tệp `vera20k.<language>.ini` thêm một ngôn ngữ hoặc thay đổi chữ trong trò chơi. Xem [hướng dẫn dịch](../../src/i18n/README.md).

Thiết lập phòng chờ, mod và bản đồ có thể thay đổi luật chơi của từng trận. Mod và bản đồ có thể
dùng tệp INI để bật các tính năng của [Ares](../en/ares.md), [Phobos](../en/phobos.md) và [Kratos](../en/kratos.md) mà VERA20K
hỗ trợ. Mod cũng có thể bật Ares bằng cách kèm theo tệp `ares.mix`. Một số tính năng của Phobos
chưa có trong trò chơi vì vẫn chưa được chuyển sang.

Để tự làm mod, hãy bắt đầu với [hướng dẫn làm mod](../en/modding.md).

## Ủng hộ

<a href="https://paypal.me/vera20k"><img src="https://img.shields.io/badge/Donate_via_PayPal-FFC439?style=flat&amp;logo=paypal&amp;logoColor=003087" alt="Ủng hộ VERA20K qua PayPal" height="23"></a>

Toàn bộ tiền ủng hộ nhận được sẽ được chia cho những người đóng góp theo
[sổ đóng góp TIBTRE](https://github.com/YuriPlanet/tibtre-ledger).

Các hình thức chi trả cho người đóng góp:

<p><img src="https://img.shields.io/badge/PayPal-003087?style=flat&amp;logo=paypal&amp;logoColor=white" alt="PayPal" height="23"> <img src="https://img.shields.io/badge/China_UnionPay-E21836?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9Ii02IC02IDI2OCAxNzIiPjxwYXRoIGQ9Ik01MC4wNDE2MzEsMC4wMDA2Njc1NjMzMDUgTDExMy44MjAyMTEsMC4wMDA2Njc1NjMzMDUgQzEyMi43MjMxMjcsMC4wMDA2Njc1NjMzMDUgMTI4LjI2MDQzOCw3LjI1NzMxMzQ1IDEyNi4xODM1NTgsMTYuMTg5NzY1NyBMOTYuNDkwMDcxNSwxNDMuNjc1NDE2IEM5NC4zOTQ1MzY1LDE1Mi41NzY3NzcgODUuNDgwNzM5LDE1OS44Mzk2NDEgNzYuNTcxNjA1LDE1OS44Mzk2NDEgTDEyLjc5OTI0MzMsMTU5LjgzOTY0MSBDMy45MDg3NjQsMTU5LjgzOTY0MSAtMS42NDA5ODQ0NCwxNTIuNTc2Nzc3IDAuNDM1ODk2MjA4LDE0My42NzU0MTYgTDMwLjE0MTgxODYsMTYuMTg5NzY1NyBDMzIuMjE4Njk5Myw3LjI1NzMxMzQ1IDQxLjEyNzgzMzMsMC4wMDA2Njc1NjMzMDUgNTAuMDQxNjMxLDAuMDAwNjY3NTYzMzA1IiBmaWxsPSIjRTIxODM2IiBzdHJva2U9IiNmZmYiIHN0cm9rZS13aWR0aD0iOCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPjxwYXRoIGQ9Ik0xMDguNTEzMjgzLDAuMDAwNjY3NTYzMzA1IEwxODEuODU3MDE4LDAuMDAwNjY3NTYzMzA1IEMxOTAuNzU4Mzc4LDAuMDAwNjY3NTYzMzA1IDE4Ni43NDQ1MjcsNy4yNTczMTM0NSAxODQuNjUwNTQ2LDE2LjE4OTc2NTcgTDE1NC45NjE3MjQsMTQzLjY3NTQxNiBDMTUyLjg3ODYyNSwxNTIuNTc2Nzc3IDE1My41Mjg0MjcsMTU5LjgzOTY0MSAxNDQuNjA4NDExLDE1OS44Mzk2NDEgTDcxLjI2NDY3NzUsMTU5LjgzOTY0MSBDNjIuMzQ0NjYxNSwxNTkuODM5NjQxIDU2LjgyNDQ0OTUsMTUyLjU3Njc3NyA1OC45MTk5ODUsMTQzLjY3NTQxNiBMODguNjA3MjUyNSwxNi4xODk3NjU3IEM5MC43MTUyMjQsNy4yNTczMTM0NSA5OS42MDU3MDM1LDAuMDAwNjY3NTYzMzA1IDEwOC41MTMyODMsMC4wMDA2Njc1NjMzMDUiIGZpbGw9IiMwMDQ0N0MiIHN0cm9rZT0iI2ZmZiIgc3Ryb2tlLXdpZHRoPSI4IiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8%2BPHBhdGggZD0iTTE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSBMMjQyLjcyNjQwOSwwLjAwMDY2NzU2MzMwNSBDMjUxLjY0MTc2MiwwLjAwMDY2NzU2MzMwNSAyNTcuMTc5MDc0LDcuMjU3MzEzNDUgMjU1LjA4NTA5MywxNi4xODk3NjU3IEwyMjUuMzk2MjcxLDE0My42NzU0MTYgQzIyMy4zMDA3MzYsMTUyLjU3Njc3NyAyMTQuMzgwNzE5LDE1OS44Mzk2NDEgMjA1LjQ2NjkyMiwxNTkuODM5NjQxIEwxNDEuNzE3ODc5LDE1OS44Mzk2NDEgQzEzMi43OTc4NjMsMTU5LjgzOTY0MSAxMjcuMjY1MjE1LDE1Mi41NzY3NzcgMTI5LjM1NDUzMiwxNDMuNjc1NDE2IEwxNTkuMDQ4MDE3LDE2LjE4OTc2NTcgQzE2MS4xMjQ4OTksNy4yNTczMTM0NSAxNzAuMDI3ODE0LDAuMDAwNjY3NTYzMzA1IDE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSIgZmlsbD0iIzAwN0I4NCIgc3Ryb2tlPSIjZmZmIiBzdHJva2Utd2lkdGg9IjgiIHN0cm9rZS1saW5lam9pbj0icm91bmQiLz48L3N2Zz4%3D" alt="China UnionPay" height="23"> <img src="https://img.shields.io/badge/Alipay-1677FF?style=flat&amp;logo=alipay&amp;logoColor=white" alt="Alipay" height="23"> <img src="https://img.shields.io/badge/Vipps-FF5B24?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjQzLjUgMjEuNSAyNyAyNyI%2BPHBhdGggZD0iTTU3LjMsNDAuNmMzLjcsMCw1LjgtMS44LDcuOC00LjRjMS4xLTEuNCwyLjUtMS43LDMuNS0wLjlzMS4xLDIuMywwLDMuN2MtMi45LDMuOC02LjYsNi4xLTExLjMsNi4xIGMtNS4xLDAtOS42LTIuOC0xMi43LTcuN2MtMC45LTEuMy0wLjctMi43LDAuMy0zLjRzMi41LTAuNCwzLjQsMUM1MC41LDM4LjMsNTMuNSw0MC42LDU3LjMsNDAuNnogTTY0LjIsMjguM2MwLDEuOC0xLjQsMy0zLDMgcy0zLTEuMi0zLTNzMS40LTMsMy0zQzYyLjgsMjUuMyw2NC4yLDI2LjYsNjQuMiwyOC4zeiIgZmlsbD0iI2ZmZiIvPjwvc3ZnPg%3D%3D" alt="Vipps" height="23"> <img src="https://img.shields.io/badge/SEPA-2D4B9A?style=flat&amp;logo=sepa&amp;logoColor=white" alt="SEPA" height="23"> <img src="https://img.shields.io/badge/Bitcoin-F7931A?style=flat&amp;logo=bitcoin&amp;logoColor=white" alt="Bitcoin" height="23"></p>

## Truyền thông

<p>
  <img src="../images/cnc-vietnam.webp" width="64" height="64" align="left" alt="Command &amp; Conquer Vietnam (YouTube)">
  VERA20K được giới thiệu trên kênh Command &amp; Conquer Vietnam.<br>
  <a href="https://www.youtube.com/watch?v=njpQRCTZ_MY">1 đấu 29 AI độ khó Brutal trên Arctic Circle 30</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=7r_z_7w0InA&amp;t=1440s">Survival Fortress 5.0</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=wHDX_ixacF0&amp;t=329s">FlyingZ Elite Survival Map</a><br clear="all">
</p>

<p>
  <img src="../images/haojun0823.webp" width="64" height="64" align="left" alt="HaoJun0823">
  VERA20K được giới thiệu trên kênh HaoJun0823.<br>
  <a href="https://www.youtube.com/watch?v=ucz-EiMeW88">Red Alert 2 trên VERA20K 0.41</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=VSY0hmheC1Y">Hướng dẫn tải về, cài đặt và câu hỏi thường gặp</a><br clear="all">
</p>

## Trình chỉnh sửa bản đồ

<p>
  <a href="https://github.com/996666925/ra2-map-editor"><img src="https://ra2.diy/favicon.svg" width="64" height="64" align="left" alt="YR Map Editor"></a>
  <a href="https://github.com/996666925/ra2-map-editor">YR Map Editor</a><br>
  Tạo bản đồ cho Yuri’s Revenge rồi chơi thử trong VERA20K.<br clear="all">
</p>

<p>
  <a href="https://play.thaira2.com/fa2/"><img src="https://play.thaira2.com/fa2/assets/fa2/logo.png" width="64" height="64" align="left" alt="RA2:YR web map editor"></a>
  <a href="https://play.thaira2.com/fa2/">RA2:YR web map editor</a> của THAI RA2 LOVERS<br>
  Tạo bản đồ cho Yuri’s Revenge ngay trong trình duyệt bằng tệp game của bạn.<br clear="all">
</p>

<p>
  <a href="https://github.com/handama/FA2sp/releases"><img src="https://avatars.githubusercontent.com/u/55939089?s=128" width="64" height="64" align="left" alt="handama"></a>
  <a href="https://github.com/handama/FA2sp/releases">FA2sp HDM Edition</a> của handama<br>
  Tạo bản đồ cho Yuri’s Revenge trên Windows, với nhiều công cụ và bản sửa lỗi bổ sung.<br clear="all">
</p>

## Ghi công và pháp lý

Cảm ơn OpenRA, XCC Mixer, wiki ModEnc, Project Perfect Mod, bản phát hành mã nguồn GPL của
Command & Conquer và Red Alert từ EA, World-Altering Editor, Final Alert, YRpp, Ares, Phobos và
nhiều dự án khác.

Copyright © 2026 Halvor Nikolai Rusten và những người đóng góp cho VERA20K.
VERA20K là bản tái triển khai độc lập bằng Rust được xây dựng để tương thích với các tệp trò chơi
bản thương mại của Red Alert 2: Yuri's Revenge. Dự án không phân phối `gamemd.exe` hay các tệp
Yuri's Revenge bản thương mại khác. Mã nguồn của VERA20K được cấp phép theo [GPLv3](../../LICENSE-GPL)
kèm [các điều khoản bổ sung](../../LEGAL.md#additional-terms) trong phạm vi áp dụng (xem
[LEGAL.md](../../LEGAL.md)). Dự án cũng bao gồm các thành phần mã nguồn mở của bên thứ ba theo giấy phép
tương ứng của chúng, bao gồm các thành phần được ghi công bên dưới. Các tệp đồ họa thương hiệu độc
lập của VERA20K được bảo lưu mọi quyền (All Rights Reserved) và không được cấp phép theo GPLv3,
đồng thời GPLv3 không cấp bất kỳ quyền nhãn hiệu hay thương hiệu nào (xem
[LEGAL.md](../../LEGAL.md#vera20k-branding)).

Người chơi phải tự cung cấp tệp trò chơi từ bản Red Alert 2: Yuri's Revenge của mình. Command &
Conquer, Red Alert và Yuri's Revenge là thương hiệu của Electronic Arts Inc. Các tệp trò chơi bản thương mại vẫn
thuộc quyền sở hữu của Electronic Arts, còn ảnh chụp màn hình và biểu tượng ứng dụng (ngôi sao đỏ
của Red Alert 2) thể hiện hình ảnh trò chơi thuộc sở hữu của Electronic Arts. VERA20K không liên
kết với Electronic Arts và không được Electronic Arts chứng thực.

This product includes software developed by the [Ares Contributors](../../LICENSES/Ares.txt).

This product includes software developed by the [Phobos Developers](../en/phobos.md#original-project-and-authors).

This product includes software developed by the [Kratos Authors](../en/kratos.md#original-project-and-authors).

**Hãy đọc [thông báo pháp lý](../../LEGAL.md) trước khi chia sẻ, bán hoặc fork VERA20K.**

## Tài liệu

- [Bản đồ tài liệu](https://yuriplanet.github.io/vera20k/atlas/): duyệt toàn bộ tài liệu trong trình duyệt theo chủ đề: lối chơi, phần mở rộng, xây dựng, quy tắc, giao diện và nhiều người chơi.
- [Thống kê Engine & Sức khỏe mã Rust](https://yuriplanet.github.io/vera20k/stats/): quy mô mã nguồn, xu hướng 150 ngày cùng đánh giá chất lượng Rust và nợ kỹ thuật bằng AI.
- [Bản xem trước WebAssembly](../en/wasm.md): bản build một người chơi tùy chọn, chạy trong trình duyệt.
- [Hướng dẫn modding](../en/modding.md): mod làm được và không làm được gì, và VERA20K khác trò chơi gốc ra sao.
- [Hồ sơ INI](../en/ini-roots.md): chọn các tệp rules, art và AI.
- [Ares](../en/ares.md), [Phobos](../en/phobos.md), [Kratos](../en/kratos.md), [NPatch](../en/npatch.md) và [VeraX](../en/verax.md): hỗ trợ phần mở rộng và các giới hạn.
- [Tổng quan engine](../en/index.md): bố cục mã và cách các phần của engine kết hợp với nhau.
- [Công cụ cho nhà phát triển](../../tools/README.md): build, kiểm thử và xem tài nguyên.
- [Kiểm thử bản đồ](../../tools/map_observation.md): kịch bản dựng sẵn, ảnh chụp màn hình và quan sát trận đấu.
- [So sánh với bản gốc](../../tools/native_oracle.md): so sánh hành vi với trò chơi gốc.
