---
layout: default
title: "Android 构建"
lang: zh-CN
---

# Android 构建

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

**状态：Android 初步支持，已在设备上验证。** 调试版 APK 能播放片头动画、进入外壳、导入原版安装，并在游戏所有可编辑处接收平台键盘的输入；局域网大厅与局域网房间各有自己的发送键，对局内聊天用长按打开。高清地图预览由服务托管的独立辅助进程绘制，地图列表因此能像桌面版一样填满图片，且渲染期间游戏继续运行。以上均在 Android 16 arm64 平板（OnePlus Pad 2 Pro）与 OnePlus 13 上跑过。文末的未完成事项仍把它与正式发布区分开。

## 目录结构

Android 移植分布在两个仓库。本仓库（引擎）只保留 Rust 一侧：`android/lib_main/` 与 `android/lib_mappic/` 两个原生库，以及它们写入的平台无关队列（`src/util/android_*`），后者位于共享 crate 中，桌面构建在不安装钩子的情况下即可正常编译。[Android 壳仓库](https://github.com/YuriPlanet/vera20k-shell)的 `android/` 是 Gradle 工程：原生代码调用的 Kotlin 运行时（`android/vera-activity/`）、独立 APK（`android/app/`）、资源与品牌素材，以及 APK 的构建与发布。下表及后文中 `android/vera-activity/`、`android/app/`、`android/tools/` 下的路径都在壳仓库里。

两边靠名字约定衔接：原生库导出绑定到 `org.vera20k.VeraActivity`、`MapPictureService`、`VeraHeadless` 的 JNI 方法，并按名字回调 Kotlin 方法。修改这座桥要先改本仓库，再改壳仓库，以及其他自带一份 Kotlin 运行时的应用（VERA20K 启动器的 Android 版就是这样）。

| 路径 | 是什么 |
|---|---|
| `android/lib_main/` | `vera20k-android` cdylib（`libvera20k_android.so`）：`android_main`、工作目录修正，以及交给 `vera20k::entry::run_with_loop` 的交接。它安装引擎通过静态量访问的钩子——文本输入桥（`util::android_ime`）、显示内边距、启动器图标、设备标识、Wi-Fi 绑定与地图图片启动——函数体是 `#![cfg(target_os = "android")]`，桌面构建编译为空。`build.rs` 链接 `-Wl,--wrap=pthread_create`，把游戏线程的栈抬到 8 MiB。 |
| `android/lib_mappic/` | `vera20k-mappic` cdylib（`libvera20k_mappic.so`）：`MapPictureService.nativeRun`，调用 `app::run_map_picture_helper` 绘制菜单写下的请求。它链接客户端时关掉 `ui-fonts`，因此不内嵌后备字体，并声明客户端 Android 胶水仍引用的 `android_main`/`__wrap_pthread_create` 符号。 |
| `android/vera-activity/` | 库模块（`com.android.library`，命名空间 `org.vera20k`）：包含 `VeraActivity`、触摸 HUD、辅助组件、资源与内置地图、带 `android:process="${veraGameProcess}"` 的活动清单项，以及 Rust 库落地的 `jniLibs/`。JVM 测试位于其 `src/test`。 |
| `android/app/` | 独立引擎 APK：位于 `:vera-activity` 之上的薄应用模块（`applicationId` 为 `org.vera20k`），负责启动器图标别名、版本号、签名与 ABI 列表，并将 `veraGameProcess` 设为自身进程以保持单进程运行。 |
| `android/vera-activity/src/main/java/org/vera20k/VeraActivity.kt` | 启动系统文件夹选择器，或针对 ZIP 的文件选择器，并通过 Android 的 `ContentResolver` 读取所选内容（[导入游戏文件](#importing-the-game-files)）；同时提供硬件指针、触控笔、Credential Manager 与虚拟 Autofill 的 JNI 方法。它还负责 BACK：预测式返回手势用 `OnBackPressedCallback`，`KEYCODE_BACK` 键用 `dispatchKeyEvent`——关闭侧滑跟手动画（预测式返回）的设备发的是后者。 |
| `android/vera-activity/src/main/java/org/vera20k/WolCredentials.kt` | WOL 登录使用的系统 Credential Manager 客户端：已存密码选择与创建密码保存。 |
| `android/vera-activity/src/main/java/org/vera20k/AutofillOverlayView.kt` | 覆盖在 GameActivity 表面上的透明 `View`，将 WOL 账号表单字段作为带屏幕矩形、提示类型与焦点的虚拟 `ViewStructure` 节点暴露给 Google 密码管理器。 |
| `android/vera-activity/src/main/java/org/vera20k/AssetImportJob.kt` | 负责导入准入、取消、安全目标路径、解包 ZIP、完成副本的原子发布，以及清理被杀死的导入留下的残留。其文件系统测试跑在 JVM 上。 |
| `android/vera-activity/src/main/jniLibs/` | `cargo ndk -o` 写出两个库的位置：`libvera20k_android.so` 与 `libvera20k_mappic.so`。生成物，已被 git 忽略。 |
| `src/app/input/android_back.rs` | BACK 的按键队列与对局内标志。按键会被存下、绝不丢弃，并通过其代理唤醒事件循环，空闲的外壳页也会在下一帧应答；该标志只决定活动是否让系统边缘手势通过。 |
| `src/app/handler.rs`（BACK 路由） | `App::android_back`：先弹框（VERA 对话框、网络房间的游戏选项、开始游戏的校验），再是外壳自己的消息框、对局内的 Escape 边缘，最后是当前页面的返回（`App::android_back_page`）。每个映射都走与屏幕上控件相同的所有者，BACK 与按钮因此不会走偏。 |
| `src/entry.rs` | 与桌面二进制共用的启动逻辑：日志、panic 钩子、横幅、事件循环、退出状态。`main.rs` 现在只剩 CLI 开关加一次调用。 |
| `src/util/display_insets.rs` | 屏幕左上角的挖孔与圆角内边距。活动按屏幕像素从窗口内边距量出两者；`frame_offset` 把它们换算成渲染帧单位，消息栏与性能面板据此内移。 |
| `src/util/android_credentials.rs` | `WolCredentials.kt` 与 WOL 外壳之间的平台无关队列；桌面构建不安装钩子。 |
| `src/util/android_autofill.rs` | 将 WOL 表单的 `EditableSnapshot` 发布到虚拟 Autofill 覆盖层，并接收回填文本。 |
| `src/util/android_editable.rs` | 共享的编辑框快照：id、屏幕矩形、文本、光标、组合区间、焦点、自动填充提示与输入类型；当前由 Autofill 消费，未来 IME 光标锚点亦可复用。 |

库名必须保持同步：crate 是 `vera20k-android`，产物就是 `libvera20k_android.so`。GameActivity 不带 `android.app.lib_name` 元数据，因此 `VeraActivity` 的伴生对象自己加载该库，`MapPictureService` 也以同样方式加载 `libvera20k_mappic.so`。

## 构建

本仓库只构建两个原生库，由 [Android 壳仓库](https://github.com/YuriPlanet/vera20k-shell)打包成 APK。完整步骤见壳仓库的 `android/README.md`；它的 **Android ARM64 APK** 工作流可针对引擎任意分支、标签或提交构建测试 APK，`android/scripts/build-native.sh` 会在 `VERA_ENGINE_DIR` 指定的引擎检出中执行下面两条命令。

前置条件：`ndk;28.2.13676358`、`cargo-ndk` 与 Rust 目标 `aarch64-linux-android`。在本仓库根目录执行，`ANDROID_NDK_HOME` 指向该 NDK，`<jniLibs>` 为库的输出目录（壳仓库的 `android/vera-activity/src/main/jniLibs`）：

```bash
# 1. The game's library for one ABI. Shipping strips symbols (an unstripped
#    Rust .so is commonly 100 MB+) and leaves the dev overlays out.
#    --platform 26 is required, not cosmetic: cpal's AAudio backend links
#    -laaudio, which only exists in the NDK sysroot from API 26, and
#    cargo-ndk otherwise links at its default level (21) and fails with
#    "ld.lld: error: unable to find library -laaudio".
CARGO_PROFILE_SHIPPING_STRIP=symbols cargo ndk -t arm64-v8a --platform 26 -o <jniLibs> \
  build --locked --profile shipping -p vera20k-android --no-default-features

# 2. The map-picture helper library, in a Cargo run of its own: in one with
#    the game's library it would get that library's 27 MB of fallback fonts.
cargo ndk -t arm64-v8a --platform 26 -o <jniLibs> \
  build --locked --profile shipping -p vera20k-mappic
```

本地迭代可改用 `--profile fast`（并保留默认 feature）。`cargo check` 不到一秒就打印 `Finished`，说明 Cargo 没看到改动——先 touch 文件再检查，然后才相信设备构建。`x86_64` 仅供模拟器；需要时用 `rustup` 安装 `x86_64-linux-android` 并加 `-t x86_64`。

### 跨检出的构建缓存

单个检出的 Rust 缓存很大（仅调试配置就可能超过 100 GB），第二个工作树又会得到自己的一份：`tools/cargo_run` 把每个检出的缓存放在主检出的 `target/owned-worktrees/<checkout-hash>` 下，目录共享而产物不共享。已经共享的是 `CARGO_HOME`（注册表、git 检出、crate）与 `GRADLE_USER_HOME`。

要在工作树之间共享已编译的 crate，把 `sccache` 放在 `rustc` 前面：

```powershell
cargo install sccache --locked        # once
$env:RUSTC_WRAPPER      = 'sccache'
$env:CARGO_INCREMENTAL  = '0'         # incremental output is never cached
$env:SCCACHE_DIR        = 'D:\Programming\cargo-cache\sccache'  # all worktrees
$env:SCCACHE_CACHE_SIZE = '20G'
sccache --show-stats                  # hits, misses, cache location
```

`sccache` 缓存库与依赖的编译，包括 `aarch64-linux-android` 与 `wasm32` 目标，因此第二个工作树的首次构建能复用它们。它从不缓存最终二进制或 cdylib（服务器记录 `CannotCache(crate-type, bin)`——无依赖的 crate 因此完全没有命中），也不缓存链接。

回收空间：删掉已退役检出的 `target/owned-worktrees/<hash>`、`target/aarch64-linux-android`（`cargo ndk` 的默认目标，下次原生构建会重建）与 `target/debug`；设备构建用的 `fast` 配置则保持很小。

## 导入游戏文件

<a id="importing-the-game-files"></a>

没有安装时，启动卡片提供 **导入游戏文件**（`ui::asset_import`）。其对话框以两种方式之一接收玩家从 PC 拷来的《尤里的复仇》文件夹：

- **选择文件夹** 打开 `ACTION_OPEN_DOCUMENT_TREE`（`VeraActivity.startFolderPicker`）。顶层没有 `ra2md.mix` 与 `ra2.mix` 的树会在复制任何内容前被拒绝。
- **选择 ZIP** 针对该文件夹的一个 ZIP 打开 `ACTION_OPEN_DOCUMENT`（`startZipPicker`）。文件可来自任何提供方，包括无法挑选文件夹树的 Google Drive，玩家因此不必先用文件管理器解压。`AssetImportJob.unzip` 把条目流式写入导入文件夹。绝对路径条目或带 `..` 步骤的条目会拒绝整个 ZIP；没有 ZIP UTF-8 标志的名称按 Latin-1 读取，以 Windows 代码页命名的文件夹因此不会卡住导入。游戏文件夹是离 ZIP 顶层最近、且含有档案的那个：可能是根，通常就是被压缩的文件夹本身。配置记录该文件夹，旁边的东西（macOS 的 `__MACOSX`）留在副本中不用。同一深度出现两个这样的文件夹会拒绝该 ZIP。流只有在结束时才到达 ZIP 自己的条目列表，因此档案要等所有条目取出后才校验，但仍早于任何发布。损坏或被截断的 ZIP 会带着读取器发现的问题被拒绝。未压缩且大小跟在其数据之后的条目也一样——某些流式压缩器会这样写，而 Java 的 `ZipInputStream` 读不了；玩家需重新压缩该文件夹。Google Drive 这类云提供方可能在第一个字节到达前先抓取整个 ZIP：卡片在此之前显示 0 MB，取消会把 `CancellationSignal` 传给提供方以停止抓取。

两条路径需要同样的可用空间，并复制进新的 `files/ra2-staging-*` 文件夹，同时旧安装保持选中（`AssetImportJob.run`）。卡片按 16 MB 步进统计已复制的兆字节；取消会等到部分副本被删除。只有完整副本才重命名为 `files/ra2-import-*`，随后写入 `VERA.INI`。导入中途被杀死的进程永不删除自己的暂存文件夹，因此每次导入先删掉任何 `ra2-staging-*` 文件夹（`removeAbandoned`），再检查可用空间；安装目录永远不会叫这个名字。旧版本下被杀死留下的文件夹命名得像安装目录，会保留下来，更早的安装也保留。所选文件夹或 ZIP 永不改动。活动通过 URI 区分两种答案（`DocumentsContract.isTreeUri`），两者都经同一个 `nativeOnFolderPicked` 调用返回。

<a id="hd-map-previews"></a>

## 高清地图预览

在所选地图更清晰的图片到达之前，预览框显示地图自身的缩略图；没有缩略图的地图则在图片将出现的位置显示黑色，与桌面版一致。在 Android 上，隐藏的 `--map-picture` 运行无法按桌面方式启动：`current_exe()` 是 `/system/bin/app_process64`，而裸 app_process 会以 `Error changing dalvik-cache ownership` 中止。因此该运行放在自己的进程里。

1. 菜单写入 `files/tmp/mappic-request`：桌面运行会收到的参数，一行一个，包括地图、其 SHA-256、PNG 路径、游戏的 mod 与 RA2 模式（`map_picture::start_helper`、`MapPictureRequest::run_args`）。只有上一个的进程结束后才会启动新的辅助进程，这释放了它对 `files/tmp/mappic.lock` 持有的锁（`map_picture::helper_ended`）：若启动时撞上仍在结束的进程，该运行会在那里执行并随它一起丢失。
2. `util::mappic::start` 到达 `VeraActivity.startMapPicture`，在 `:mappic` 进程中启动 `MapPictureService`。用服务而不是活动：启动活动会暂停游戏自己的活动，winit 会丢掉表面与音频，一张图片就会让菜单冻结数秒。
3. 服务加载 `libvera20k_mappic.so`；其 JNI 入口取服务的 files 目录，作为数据文件夹，日志写到 `files/logs/map-picture-<UTC>-<pid>.log`，并在 8 MiB 线程上调用 `app::run_map_picture_helper`。它像桌面运行接收参数那样接收请求的版本与 mod，在同样的时限后自行结束（`map_picture::watch_lifetime`），并把同一套会话——真实渲染器、地图自己的预览位置、起始标记——画进离屏 GPU 帧（`GpuContext::new_offscreen`、`PlatformWindow::headless`）而不是窗口，完成后进程被杀，下一张图片从干净的地图开始。
4. 菜单轮询 PNG（`app::map_picture::pictures::poll_helper`），图片落地后取代缩略图或黑色。辅助进程在拿到锁后删除请求（`map_picture::take_request_file`），因此没有出图就结束的会在下次轮询时被发现（`map_picture::helper_done_with_request`），挂起的则像桌面运行一样超时；两种情况都把该地图记为失败。对局开始或取消勾选高清地图预览时仍在绘制的辅助进程会在自己的进程里完成：菜单不再等它，下一个辅助进程在它结束后启动。请求进行中，预览框显示 `VERA:MapPictureRendering`（“正在渲染高清地图图片……”），用外壳的黄色写在半透明底板上。

辅助进程是客户端的第二份拷贝，因此通过 `ui-fonts` 特性省掉 Noto/Unifont 后备字体（27.3 MB）；其起始标记的数字来自原版 GAME.FNT。只有 Android 构建读取该特性：其他构建无论特性如何都有字体，而游戏库会打开它（`android/lib_main/Cargo.toml`）。它不进入联网构建检查。辅助进程保留 Wasm 引擎：该运行会像对局一样加载地图与 mod 的 Wasm 模块，没有它们就无法加载这类地图。

在 arm64 上用 `--profile fast` 测量，辅助进程还省掉 Wasm 引擎（12.2 MB）时：`libvera20k_android.so` 118.11 MB，`libvera20k_mappic.so` 77.00 MB，APK 149.32 MB。在 Pad 2 Pro 上，地图列表用图片填满了 `MapPreviews`（`Wrote the 1152x352 picture of XTerritor.MAP in 6.3s`），辅助进程以 `The map-picture helper finished` 退出，没有记录到 `.vera20k:mappic` 崩溃；渲染期间游戏保持音频、输入与自己的 mod UI。每张图片都要付一个新进程与一次完整规则加载，约每图 3–6 秒，因此菜单同时只保留一个在途请求。桌面版保留自己的路径：启动子进程，不显示等待行。

## Android 上的 Mods 页面

应用拥有自己的存储，没有文件管理器能打开 `files/Mods`。页面保留列表、Play Only This（或 Apply Order）、Enable Mod 与 Move Up，但放不下 Move Down；右栏其他行是 Android 自己的：

| 行 | 动作 |
|---|---|
| Add Mod | 选择 ZIP 与选择文件夹打开系统文件管理器（`VeraActivity.pickModZip`、`pickModFolder`）。活动把所选内容复制进 `files/tmp/mod-import-*/` 并保留名称，Add Mod 常规的预览与安装从那里取用（`app::shell_mod_import`）。导入结束、Add Mod 关闭以及下次启动时都会删除这些副本。Make Your Own 则改为新建一个 mod。 |
| Export Mod | 询问导出 ZIP 还是文件夹副本。ZIP 会打包进自己的缓存文件夹，使更早的分享仍可读。取消或返回会停止打包。结果在系统分享面板打开（`VeraActivity.exportModZip`，FileProvider）；文件夹副本走 `ACTION_OPEN_DOCUMENT_TREE`（`exportMod`）。 |
| Rename Mod | 询问新名称；重命名文件夹，并让已显示的 `mod.ini` `Name=` 与下次启动的选择保持同步。 |
| Delete Mod | 先询问，再删除文件夹及其主屏快捷方式。与桌面版不同，正在使用的 mod 也能删除。 |
| Add Desktop Entry | 为所选 mod 固定一个主屏快捷方式（`VeraActivity.pinMod`）。 |

Make Your Own 与 Rename Mod 在页面自己的对话框里询问名称（`ui::mods_shell::NAME_EDIT`），软键盘向其中输入（`app::input::ime`）。活动的 toast 用玩家语言说明导出或复制失败的结果；引擎通过 `util::mod_actions` 到达活动，只有 Android crate 安装这些钩子。

## 从快捷方式启动 mod

启动器快捷方式可让游戏以某个 mod 启动，而不改变玩家自己的选择。其 intent 携带 `org.vera20k.ENTRY` extra，活动只交接一次（`VeraActivity.takeLaunchEntry`）：`mod:<folder>` 给出选择，`--mod <folder>` 给出桌面式启动（`app::mods::launch_entry_switch`），该文件夹只在本次启动加载，`VERA.INI` 保留玩家的 `[Paths] Mod`。

Add Desktop Entry 固定的则是 `modid:<id>`。id 是文件夹 `.vera20k-mod-id` 中的十六进制字符串，在创建、导入或固定 mod 时写入；Android crate 把它转换成当前持有它的文件夹，重命名后的 mod 因此仍保有快捷方式。启动器拥有快捷方式的标签，标签保持固定时的名称。启动时活动会禁用 id 已无文件夹持有的固定快捷方式。

```powershell
adb shell am start -n org.vera20k/org.vera20k.VeraActivity `
  --es org.vera20k.ENTRY "mod:Winter War"
```

空 extra、未知前缀或缺失文件夹都不会选中任何东西，与从普通图标启动相同。

## 启动器图标

桌面版在运行时选择窗口图标（`src/app/window_icon.rs`）：从玩家的 `GAME.EXE` 读出的原版红星，或勾选选项页 VERA Icon 框时的 VERA 美术。启动器图标必须是编译进包的资源，因此 Android 两者都带：

- `res/mipmap-*/ic_launcher_vera*.png`：来自 macOS 标题栏标志的 VERA 徽标（`src/app/title_bar_logo@2x.png` 左侧 40 x 44 像素），衬在安静的雷达上。它是默认值，因为 `[VERA] VeraIcon` 仅在 Android 上默认开启，它也是设置里与固定 mod 快捷方式上的应用图标。
- `res/mipmap-*/ic_launcher_retail*.png`：来自 `.github/release/icon.png`，即发布包已带的红星，取消勾选 VERA Icon 框时选用。

生成的 `ic_launcher_vera*.png` 文件与 `res/drawable-nodpi/splash_hero.jpg` 属于独立的 VERA20K 品牌美术资源，保留所有权利（All Rights Reserved），不采用 GPLv3 授权（参见 [`LEGAL.md`](../../LEGAL.md#vera20k-branding)）。

红星是游戏美术，不是我们的：Command & Conquer、Red Alert 与 Yuri's Revenge 是 Electronic Arts Inc. 的商标，程序图标是 Red Alert 2 的红星，归 Electronic Arts 所有。VERA20k 与 Electronic Arts 无隶属关系，也未获其背书。`.github/release/README.txt.in` 与 Windows 版本资源对发布包作同样声明。

每个密度还有自适应图标 108 dp 画布上的 `*_foreground.png`，`res/mipmap-anydpi-v26/ic_launcher_<name>.xml` 把它与背景配对，任何启动器遮罩都能正确裁切。红星完整落在中间 72 dp 内、衬在其中位色上，该颜色由 `res/values/ic_launcher_backgrounds.xml` 保存。VERA 图标有两层绘制：暗色光晕上的徽标，以及覆盖整个 108 dp 的雷达（`ic_launcher_vera_background.png`），使启动器的动效在边缘也能找到雷达。

前景图就是 Android 12+ 的启动画面图标：每个条目的主题（`Theme.Vera20k.RetailSplash` / `Theme.Vera20k.VeraSplash`，按别名声明）各自指定，启动窗口因此与玩家点按的图标一致，VERA 的主题显示不带雷达的徽标。固定 mod 快捷方式打开时用的 `Theme.Vera20k` 指定 VERA 的。Android 12 之前启动窗口是共享的 `splash_background` 美术，两个条目都用它。

源图或脚本的雷达绘制改变后重新生成：

```powershell
python android/tools/make_launcher_icons.py
```

选项页的 VERA Icon 框（`[VERA] VeraIcon`）在运行时两者间选择。启动器图标是编译资源，因此清单声明两个 `activity-alias`——`org.vera20k.LauncherVera`（启用）与 `org.vera20k.LauncherRetail`——`VeraActivity.applyAppIcon` 通过 `PackageManager` 以 `DONT_KILL_APP` 启用一个、禁用另一个。Rust 在启动时以及每次切换时通过 `vera20k::util::app_icon` 调用它，Android crate 在 `android_main` 中挂钩。应用从未设置过的别名按清单声明计算，因此全新安装无需切换就落在 VERA 图标上。

有两种行为要有预期。第一，改变该框会**关闭游戏**：禁用启动该任务的别名会移除该任务，而一个进程无法服务第二个任务（winit 每进程只建一个事件循环），所以活动是故意结束而不是留下无头进程。请从新图标重新打开游戏。曾尝试自动重启并放弃：它需要后台活动启动，而进程一旦不在前台 Android 就拒绝。第二，主屏要等启动器下次重载列表才更新图标，切换前固定的快捷方式保留旧组件的图标（固定快捷方式归启动器所有，不归应用）。应用切换器中的条目会立刻按任务描述更新。

<a id="lan-play-on-android"></a>

## Android 上的局域网对战

设备间局域网对战需要以下全部条件，缺一个看起来就完全像发现 bug：

- 两端在同一子网、同一接入点，且接入点的客户端隔离关闭；
- 路由器给 2.4 与 5 GHz 不同子网时，两端在同一频段；
- 桌面端的防火墙允许 UDP 1234 入站。

局域网大厅打开时把应用绑定到 Wi-Fi（`ConnectivityManager.bindProcessToNetwork`、`util::lan_network`），因此即使蜂窝在线或 Wi-Fi 无互联网，其广播也从 Wi-Fi 出去。大厅列表显示期间 Wi-Fi 变化会在新网络上重开大厅套接字；房间或对局期间的变化则等回到大厅。

还有两个条件来自游戏：

- **同一构建、同一特性集**（[构建检查](Networking.md#build-check)）。APK 以 `--no-default-features` 构建，桌面端也必须如此。主机的游戏会出现在列表里，但主机会拒绝加入：客机看到 Request denied 与 “VERA20k build or enabled gameplay features differ.”。
- **玩家名就是局域网身份**，重名看起来像“另一名玩家不存在”。玩家会丢弃名称与自己相同的广播，因此都停留在默认 `[New Player]` 的两端永远看不到彼此的游戏。默认名在每个安装上都重复，所以活动追加 Android ID 的最后三位十六进制：全新安装以 `[New Player]-1A2` 进入大厅（`util::device_identity`），玩家可在大厅改名。该 ID 在重装与清除应用数据后仍保留，只在恢复出厂设置时改变。其他平台保留默认名。

客机还需要自己的地图库里有主机的地图。

## 有意的取舍

- **用 `GameActivity` 而非 `NativeActivity`。** NativeActivity 本是更小的第一个里程碑，但它没有 IME，文本输入（玩家名、聊天、密码）无法使用。GameActivity 携带引擎聊天编辑所需的文本输入；`VeraActivity` 继承它并自己加载 `libvera20k_android.so`，因为 GameActivity 没有 `android.app.lib_name` 元数据。其构建期胶水必须与 `androidx.games:games-activity` AAR 版本匹配（此处为 2.0.2）。
- **仅 Vulkan。** 清单要求 `android.hardware.vulkan.level 0`；只有 GLES 的设备无法安装。是否把现有 `webgl` 回退移植成运行时能力检查，由 P4 决定。
- **`configChanges` 覆盖 winit 处理的一切**，旋转与分屏因此以尺寸变化到达，而不是重建活动。同进程内的第二个活动无法工作——winit 每进程只建一个事件循环——所以 `android_main` 结束进程，而不是让新活动停在启动画面。
- **地图图片用服务，不用活动。** 隐藏运行需要实时 GPU 与引擎的资产管线，不能是裸可执行文件。活动会在运行时暂停游戏；服务不会，且该运行离屏渲染（`PlatformWindow::headless`、`GpuContext::new_offscreen`），不需要窗口。进程加载自己的库，即去掉它从不使用的外壳特性的客户端，菜单通过文件而不是 Intent extra 与它通信。
- **系统选择器。** 导入器只读玩家选中的树或 ZIP，只写应用私有存储，不需要全文件访问权限。
- **先导入再切换安装。** 每份副本进入新的应用私有目录。只有成功副本才通过 Rust 配置所有者更新游戏路径，保留其他设置与上一个安装。取消会等工作线程停止并清理后才允许再次尝试。被杀进程漏掉的清理发生在下次导入而非启动时：启动时清扫必须持有导入准入，而期间开始的导入反而无法启动。

在 Android 壳仓库中用 `./android/gradlew -p android :vera-activity:testDebugUnitTest` 跑导入回归测试（Windows 上为 `android\gradlew.bat -p android :vera-activity:testDebugUnitTest`）。

## 仍未完成的事项

1. **发布验证。** 配方使用 `--profile shipping` 并剥离符号，但贡献者早先的设备结果来自调试 APK。需重建当前代码、检查 ELF/APK 对齐与签名，并重复设备测试后才可当作发布。
2. **实时导入进度。** 对话框显示复制的步骤与落点文件夹，且副本在触碰任何东西前会拒绝没有 `ra2md.mix`/`ra2.mix` 的文件夹（ZIP 在解包后、发布前），但字节计数器已接线未演练：复制每 16 MB 报告一次，卡片只有在两次报告之间画了一帧时才渲染 `Copying: N MB`，而快速本地复制可能完全跳过。
3. **设备上的 ZIP 导入。** 选择 ZIP 的条目路径、档案检查与游戏文件夹有 JVM 测试，但该路径尚未在设备上跑过，无论来自本地存储还是 Google Drive。Drive 在收到取消信号时是否停止抓取也未测。
4. **竖屏而非横屏。** 清单要求 `sensorLandscape`，但 Android 16 在大屏上忽略清单方向：表面以竖屏 2400x3392 起来（日志见下）。旋转与支持竖屏的布局属于 P4/P6 工作，不是改清单能解决的。
5. **设备上没有错误出口。** `system_dialog` 没有 Android 分支，这里的致命启动错误只能从 `files/logs/ra2.log` 看到。经 JNI 弹 `Toast`/`AlertDialog` 仍待做。
6. **一个进程，一个游戏。** 从菜单退出会故意结束进程：winit 无法建第二个事件循环，缓存进程只会给启动器的下一次点按一个启动画面。未来的多活动设计必须围绕这一约束重做入口。`:mappic` 辅助进程是唯一例外：它有意独立进程，且画完一张就退出。

## 审查修复前贡献者报告的结果

以下是原贡献者的结果，作为历史背景保留。它们尚未针对当前代码独立复现。

- `cargo check -p vera20k -p vera20k-core -p vera20k-android`（宿主）：通过。
- `cargo ndk -t arm64-v8a --platform 26 ... build` 链接出 `libvera20k_android.so`：ELF64 AArch64，导出 `android_main`，所有 LOAD 段按 0x4000 对齐，NDK r28 已满足 Android 15 的 16 KB 页。
- `gradlew :app:assembleDebug` 产出可安装 APK：`org.vera20k`，versionCode 207，versionName 0.2.7（读自 `Cargo.toml`），minSdk 26，targetSdk 36，原生代码 `arm64-v8a`。`zipalign -c -P 16` 报告包内 `.so` 为 16384 字节对齐，`apksigner verify` 通过。
- **在硬件上**（OnePlus/OPPO OPD2413，Android 16，API 36，Adreno 830）：`adb install` 加启动即到达 `Initialization complete`，`Vulkan` 适配器 `Adreno (TM) 830`，表面 `3392x2400 Rgba8UnormSrgb`，AAudio 512 帧/44100 Hz，日志位于 `/data/user/0/org.vera20k/files/logs/ra2.log`——数据目录、设置、日志、Vulkan 与音频路径在 Android 上都能工作。
- **片头动画能播放，触摸可跳过。** 动画期间点按会记录 `Touch skipped the movie` 并落到外壳（`Loaded ra2ts_l.bik for main menu`，音乐 `Drok`），后者正常绘制。
- **窗口在整个进程生命周期持有 `KEEP_SCREEN_ON`**，动画无需合成输入即可保持屏幕。
- **离开与返回两个方向都可行**：熄屏再唤醒、HOME 再进入，都会记录 `Application resumed — surface rebuilt` 并重新绘制菜单；从菜单退出再点图标是冷启动。
- **成功导入已演练。** 没有安装时卡片提供导入游戏文件；选择文件夹打开系统选择器，所选树复制进 `files/ra2`，写入 `files/VERA.INI`，卡片显示该副本（`Game files: /data/user/0/org.vera20k/files/ra2`），下次启动即可游玩。没有 `ra2md.mix`/`ra2.mix` 的文件夹在复制前被拒绝。失败与取消的副本需要用更新后的导入流程做设备测试。
- 在设备上运行的一切都用 `--profile fast`（或 `shipping`）构建原生侧：`dev` 配置慢到片头动画会饿死主线程，Android 因 ANR 杀掉应用。
- 使用的工具链：cmdline-tools 23.0、platforms/android-36、build-tools 36.1.0、NDK 28.2.13676358、AGP 8.11.1、Gradle 8.13、JDK 19。

## 触控笔

`VeraActivity` 通过 `StylusInput.kt` 把触控笔与橡皮事件送往与硬件鼠标相同的 JNI 桥；winit 的 Android 后端会把它们当作普通触摸，丢掉压感、悬停与按键。对局中，归一化 `AXIS_PRESSURE` 达到或超过 `0.25` 的接触在移动 4 px 后成为框选拖拽，较轻的点按在抬起时点击，重按并保持不动则交给触摸映射器的 400 ms 长按来右键清除选择。阈值随力度建立而读取，不只看第一个采样：Wacom Intuos Pro 的笔尖在 `ACTION_DOWN` 上报 0.02–0.2，随后的移动才超过 0.25，其拖拽仍能开始。笔侧键像两指一样平移镜头。

标准的 `BUTTON_STYLUS_PRIMARY`/`SECONDARY` 位按 AOSP 报告的方式工作。ColorOS 手写笔（OPPO/OnePlus/Realme）把侧键作为来自其自有鼠标设备的滚轮脉冲上报，双击则是厂商广播 `com.oplus.ipemanager.action.PENCIL_DOUBLE_CLICK` 而非 MotionEvent 按键；这些脉冲会把下一次接触锁存为平移。模块是 `src/app/input/android_stylus.rs`；`android_mouse.rs` 保留鼠标与触控板转换。

## 返回键

BACK 永远交给游戏；活动绝不因它结束任务。对局把它当作 Escape 键：打开暂停菜单，在制作人员名单画面时充当该画面的 Escape。外壳页面把它当作页面自己的返回——侧边栏最后一行——主菜单打开退出的确认框，消息框以取消应答，计分页像其继续按钮那样离开（战役、遭遇战与结果卡片页皆然），合作结果则走其侧边栏的退出，启动器选项的子页先回到主选项页，网络房间的游戏选项走其取消，其更多选项页回到主选项页，WOL 大厅的返回把聊天视图退回游戏列表、再退回欢迎页，开始游戏的校验对话框取消开始，动画或制作人员名单走各自的 Escape。按键属于当帧，不会带入另一页。

`VeraActivity` 从 `OnBackPressedCallback` 调用 `nativeBackPressed()`：`app::input::android_back` 为下一帧排队一次按键，帧泵负责路由（`src/app/handler.rs` 中的 `App::android_back`）：先是弹框（`App::android_back_cancel_dialog`），再是外壳自己的消息框，对局中的 Escape 边缘（`App::android_back_in_game`），最后是页面的返回（`App::android_back_page`）。清单设置 `enableOnBackInvokedCallback`，因此同一回调也服务 Android 13+ 的预测式返回手势。关闭该设置（侧滑跟手动画）时系统改发 `KEYCODE_BACK` 键，由 `dispatchKeyEvent` 自行应答：否则 GameActivity 的表面会在 `onBackPressed` 之前消费它，BACK 完全无效。对局中活动让系统边缘手势离开游戏表面（`nativeInMatch`），沿边缘的掌触或笔划因此无法离开对局；菜单保留该手势。

对局中，鼠标、笔或触控板产生的 BACK 是该设备自己的按键，不是导航：Android 会为鼠标右键抬起一个，而指针桥已处理该键，因此 `dispatchKeyEvent` 丢弃它，而不是打开暂停菜单。在菜单里它像任何 BACK 一样是页面返回，所以鼠标的返回键仍会离开页面。

## WOL 凭据

在线登录表单通过 `WolCredentials.kt`（`androidx.credentials`）接入 Android 的 Credential Manager。它只需要 Activity 而无需真实的 `EditText`，因此可直接工作在 GameActivity 表面之上：打开表单时会向系统凭据提供方请求已保存的密码（离开表单或打开弹窗时通过 `CancellationSignal` 取消），并将结果回填到用户名/密码 `Edit` 节点。仅在大厅接受登录（`http::Response::Authenticated`）后才向系统提议保存密码，覆盖登录、注册与密码重置流程，同时对刚由凭据提供方填入的同一组凭据跳过重复保存提示。凭据仍由系统保管，现有的 `Account.json` 登录令牌则在无可用提供方（例如缺少 GMS 的构建）时作为回退保留。提供方缺失或报错都会被捕获并记录日志，不会导致崩溃，手动输入保持完整可用。

`src/util/android_credentials.rs` 是平台无关队列：Android crate 安装其 JNI 钩子（`request`、`cancel`、`save`），外壳在 `shell_wol::poll` 中消费结果，桌面构建则不安装钩子。

`src/util/android_editable.rs` 持有共享的 `EditableSnapshot`：字段 id、屏幕矩形、文本、光标、组合区间、焦点、自动填充提示与输入类型。当前由 Autofill 消费，未来 IME 光标锚点亦可直接复用该快照而无需重新遍历 GUI 表单。`login::sync_autofill` 根据 `WolAccountForm` 与 GUI 编辑框状态构建快照（跳过已记住令牌的 `********` 占位符，避免被上报为真实密码）；Android Autofill 覆盖层再把每个字段转换为 `ViewStructure` 子节点。

同一套表单还通过覆盖在 GameActivity 表面上的透明 View（`AutofillOverlayView.kt`）暴露虚拟 Autofill 节点。`login::sync_autofill` 发布每个账号字段的 id、提示（username、password、仅在注册/重置时使用的 `newPassword`、email）、输入类型、矩形和文本。在创建账号（`FormKind::Register`）时，邮箱行与密码行相互隔离：聚焦邮箱时仅暴露 `emailAddress`（确保 Google 自动填充给出已存邮箱而非之前保存的 `org.vera20k` 用户名），聚焦密码/确认密码时仅暴露 `newUsername` + `newPassword` 而不包含邮箱，聚焦用户名时在密码未填写前隐藏 Autofill（生成或填写密码后则保持凭据会话活跃但不弹窗，以便修改用户名时通过 `notifyValueChanged` 同步更新）。`AutofillVirtualState` 会将每次更新原子暂存至 `endFields`，在可见的 `(id, hint)` 结构变化时重启 Autofill 会话（在 `notifyViewEntered` 之前调用 `cancel()`），文本变化时仅发 `notifyValueChanged`，仅在焦点或屏幕位置变化时发 `notifyViewExited`/`notifyViewEntered`，`autofill()` 则通过单次原子 JNI 批处理（`nativeAutofillBatch`）回填整组数据。这样 Google 密码管理器就能在创建账号时提供强密码生成而不污染邮箱行，并在邮箱验证码校验步骤期间保持注册字段存活，直到 `connect_succeeded` 时提交会话（仅在退出或登录失败时取消）。每个子节点按虚拟 id 升序通过 `ViewStructure.setDimens`（API 名称为 `setDimens`，而非 `setDims`）设置相对父视图的边界，`AutofillManager.notifyViewEntered` 则叠加覆盖层的 `getLocationOnScreen` 偏移，确保多窗口与分屏模式下弹窗对齐。

切换表单或可见字段时，Android 会收到一组新的虚拟字段 ID。在同一表单中编辑文本时，ID 保持不变。这样即使自动填充结果延迟返回，也只会填入原来的表单。

## 触摸聊天

开启[触摸控制](#touch-controls)时，点 **Chat**、输入一行、点 **Send**。关闭时，长按消息栏打开其编辑框，点栏发送。该编辑框的文本经 `util::android_ime` 来自平台输入法：winit 0.30 的 Android 后端不投递 `WindowEvent::Ime`，因此桥每帧读取平台文本状态，用聚焦的编辑框播种，并把变化交给该屏幕自己的输入路径。正在进行的组合由 GUI 库绘制：`GuiStyle::ime`（默认 `true`）为页面聚焦的 `Edit` 绘制，涵盖选择器的搜索行与设置房间的聊天。只有对局内消息栏——GUI 树之外的唯一编辑框——仍自绘。库的 `ImeEvent`（`Preedit`/`Commit`/`Enabled`、`focus_rect`）已规定但引擎尚未使用，待其所有者接线后将取代本桥。

这些编辑框属于 GUI 库（`crates/gui/`、`docs/en/gui-library-api.md`）：每个外壳页面把自己的 `Edit` 节点保存在 `vera20k_gui` 树中——外壳唯一的 `DialogController`、WOL 大厅自己的树、设置页与已存种子浏览器、已存游戏浏览器——因此桥向当前页面拥有的树询问聚焦编辑框，并从中取用于播种平台缓冲的文本与光标、候选窗口所需的节点矩形，以及输入法密码标志所需的 `Prop::Password`。完成的文本与每次退格回到该屏幕自己的按键入口（`WolCall::Key`、`LanInput::Press`、`SetupInput::Press`、`choose_map_search_text`、已存游戏浏览器的），即桌面端键入字符所走的路径。没有屏幕自持 IME 状态；对局内消息栏是 GUI 树之外的唯一编辑框，保留它一直有的桥。

键盘为玩家点按的编辑框升起。落在 GUI `Edit` 上的按压会武装它（`util::android_ime::arm`，由外壳对话框控制器记录），因为页面打开时就给编辑框聚焦：没有这次点按，进入局域网大厅、设置房间或选择地图会把键盘压在页面上。WOL 大厅与存档命名提示无需点按就请求键盘。

桥把输入法的组合区间挡在这些提交之外，并用 IME 颜色绘制，拼音串只有在提交后才到达游戏。密码框自我报告（`TYPE_TEXT_VARIATION_PASSWORD`），键盘词典因此学不到它们；名称框仅限字节（`0x4D1(1)`）：`ui::lan_shell::name_input` 丢弃 `0x7F` 以上的每个字符——与 VERA 账号表单的规则相同，也是原生编辑框对 `0x100` 及以上单位的过滤——`app::shell_lan` 每帧在其 16 字节限制内对节点重新应用，因此无论文本从哪条路径到达，中文名都进不了单字节名单行。

编辑框拒绝输入时，游戏在组合结束后把已接受的文本与光标送回键盘。聊天可保留增补字符，包括 emoji。Android 以 UTF-16 单位计光标。

引擎在胶水的游戏线程上需要 8 MiB 栈；`android/lib_main/build.rs` 链接 `-Wl,--wrap=pthread_create`，包装器把较小的请求栈抬到 8 MiB（`util::thread_stack::android_stack`）。它从不降低：请求更多的线程保持原样，自带栈的调用者（`pthread_attr_setstack`）不受影响。`android-activity` 保持 crates.io 的 0.6.0 发行版。

### 局域网界面的发送键

局域网大厅与房间在桌面和 Android 上都显示发送键。两者把 VERA 的键放在在线房间表情键的位置，使用该键自己的方形美术：`atlas.wol_emote_images()` 的已发布帧（`wodact.pcx`，`Picture::Emote` 路径），26 x 23 作者像素，位于框右六像素、上移一像素。点按经屏幕自己的 `Enter` 路径（`LanInput::Press`、`SetupInput::Press`）发送，聊天、长度上限与前缀的表现与键入文本一致。在线房间保留其原生表情键。局域网键是宿主绘制而非 GUI 节点，因此需要 `!leaving`，否则会挂在下一页的滑动上；指针在其上时，状态行显示表情键的提示（`STT:EmoteButton`）。

房间的聊天框采用在线房间量得的几何：宽度为聊天记录减去该键与六像素间隙，其行保持在模板放置处。局域网大厅的行移到相同间距，位于其记录下方五作者像素，键跟随该行。

### 显示挖孔与圆角

Android 上战场填满窗口，因此屏幕的挖孔与圆角弧覆盖游戏绘制的左上角。`VeraActivity` 在 `updateDisplayInsets` 中记录挖孔的安全内边距与左上圆角半径；Android crate 经 JNI 读取（`android/lib_main/src/lib.rs::display_insets`），`util::display_insets::get` 以屏幕像素返回，`frame_offset` 通过窗口与渲染尺寸换算成渲染帧单位。消息栏据此内移，对局内性能面板从消息栏所在行开始（其 x 是战场局部坐标，因此随缩放），菜单与载入画面的面板使用外壳缩放加同样的内边距，一个面板在两处读起来尺寸一致。其他地方钩子不安装，内边距为零。

经典界面默认将战场其他位置的长按映射为右键（`app::input::touch`，400 ms），可以取消待放置的建筑。启用下文的增强手势后，右键改用双指轻点，强攻和建筑放置优先于聊天。此时想聊天，请先取消单位选择或退出建筑放置，再长按消息栏。离线遭遇战中，聊天以普通 Enter 所选的 `ChatTarget::Skirmish` 打开，从而取消待定的 `/…` 刷兵组（`docs/en/skirmish-cheats.md`）。点按栏即发送，如同 Enter。

残留：

- 触摸入口仅限 Android。浏览器构建已通过隐藏 textarea（`web::ime`）从平台取文本，但在触摸浏览器上对局内聊天无法打开：它仍需要 Enter 键。让入口平台中立（Android 与 wasm）在本地计划中记为单独改动。
- 可发现性：长按不可见，因此一个配置的首场网络对局会往栏里发一行（`VERA:TouchToChat`，五秒后出现，白色、无前缀、十秒后消失），并像消耗 `[Intro] Play` 那样消耗 `[Android] ChatHint=no`（`app::persistence::chat_hint`，按配置）。每场对局一次，之后一小时退避（`match_state.input.chat_hint_due`）；离线对局与开启触摸控制（有 Chat 按钮）的对局永不触发，之后的对局保持沉默直到全新安装。该键在所有随包语言文件中都有翻译。
- 软键盘没有被让开。手机上它盖住在线登录的编辑框，玩家看不见的是密码框的点；文本仍到达游戏，因为桥读的是平台缓冲而非屏幕。`android-activity` 通过 `MainEvent::InsetsChanged` 报告 IME 高度，而 winit 丢弃它，因此把页面抬到键盘之上是单独改动（IME 内边距）。
- 平板连接外接键盘时，ColorOS 的安全输入在点按后展开，而同一构建在手机上显示普通的全宽安全键盘。这是输入法对密码字段的大屏行为，不是应用的编辑器信息，因此保持现状；若其他输入法在平板上显示全宽安全键盘，此残留可去掉。

## 经典界面增强手势

在主菜单的 **选项 → 扩展** 里关闭 **触控操作**，再勾选 **经典界面增强手势**（`VERA.INI` 中的 `[VERA] ClassicTouch=yes`，默认关闭）。仅在 Android 经典对局界面生效。单指轻点和拖动框选照旧。对局中也可以在 **游戏控制 → 操作** 里切换手势、调整或重置偏移。

- 双指轻点模拟右键。要暂停或取消生产，只需一根手指落在图标上，另一根可以点在战场。按住图标后连续轻点可重复操作。若两指分别落在不同图标上，则忽略本次轻点。
- 双指同向滑动后保持不动，地图会持续滚动。离起点越远，滚动越快。回到起点或抬起一指即可停下。三指拖动让地图跟着手指走。
- 打开 **双指缩放** 后，可用双指捏合或张开缩放。识别为滚动或缩放后，双指手势保持该模式直到松手。
- 选中己方可控单位后，在战场按住 400 毫秒进入强制攻击瞄准，移动手指调整目标，松手执行一次。第二指落下即撤销瞄准。消息栏覆盖的地图区域也能直接长按瞄准、拖入准星和放置建筑。
- 可把已就绪的建筑从图标拖到战场，也可先点图标再按住战场。移动预览，松手放置。松手前用第二指轻点只取消放置，建筑仍保留。
- 强攻准星和建筑预览共用 **强攻与建筑水平偏移** 和 **强攻与建筑垂直偏移**。默认相对手指向左 24 dp、向上 32 dp（`PlacementOffsetX=-24`、`PlacementOffsetY=-32`），均可在 −64 到 64 dp 之间调整。两项设为 0 可对准指尖。
- 瞄准或放建筑时，手指在战场边缘停留 200 毫秒后，地图会缓慢滚动。上、左、右三边的触发范围为 48 dp，右边从建造栏左侧算起。下边从底部操作栏上方算起，范围为 20 dp。越靠边越快，方向和速度只看偏移前的手指位置。移出触发区、抬手或加入第二指即可停下。

## 触摸控制

<a id="touch-controls"></a>

选项页的 **触摸控制** 框（`VERA.INI` 中的 `[VERA] TouchControls=`，默认开启；控制页，或扩展下的 VERA20k 列表）用触摸按钮代替侧边栏与命令栏进行对战。游戏在每场战斗开始时读取该框（`loading::transitions::install_world_presentation` 调用 `touch_hud::set_enabled`），因此战斗中改动从下一场生效。关闭时，战斗保留原版侧边栏与命令栏以及上面的触摸映射器。覆盖层是活动之上的 `TouchHud.kt`；它显示什么、按钮做什么，由浏览器的触摸 HUD 决定（`app::mobile_hud`，[wasm.md](../en/wasm.md#touch-hud-experiment)）。

开启后战场填满窗口，雷达浮在角落。点 **Build** 打开或关闭生产抽屉。点卡片排队，按住则像右键那样暂停或取消。建筑或超武就绪时，点目标位置再点 **Confirm**。放置建筑或瞄准超级武器时，Confirm/Cancel 行会跟随目标，而不是停在底部：它位于目标 SHP 之上（超级武器则为其瞄准光标图标），高度取自该 SHP 的顶边，并避开小地图、角落按钮与目标本身。引擎在瞄准期间每 40 ms 把该矩形作为 `aimAt` 发布到覆盖层状态，覆盖层每 33 ms 轮询一次，因此快速拖动也能跟上；没有目标矩形时，该行仍在底部居中。

单指在战场上拖动框选，双击自己的某个单位选中同类型的可见单位，按住单位查看。双指拖动移图。**双指缩放** 独立于鼠标滚轮缩放，两种侧边栏均可使用。左下的 **镜头摇杆** 也能移动镜头且不改变选择，可在设置中关闭；关闭后单指拖动改为平移地图，长按空地开始框选。双指轻点相当于右键：取消选择；开启 **右键下令** 时则下达命令。它不会取消正在放置的建筑或正在瞄准的超级武器。打开 **Teams**：按住队伍编号分配当前选择，再点按召回。

**Orders** 提供攻击移动、强制攻击与其他键盘命令；按住攻击移动或强制攻击可让其保持待发。点 **Base** 或 **Alert** 图标居中地图。触摸控制在游戏内菜单前让位，鼠标与触控笔仍保留各自的战场输入。

在宽屏设备上（`smallestScreenWidthDp >= 600`，折叠屏展开合盖与分屏缩放时动态重算），底部分类栏左侧会显示拖动手柄（`⋮⋮`，`DockLayout.kt`）：长按 250 ms 即可以手柄中心为锚点拖动分类栏，松手在上半屏或下半屏时分别吸附到顶部信息栏下方或右下角默认位置（偏好保存在 `SharedPreferences`），分类栏贴靠顶部时生产抽屉同步下移至其下方。手机端保持底部固定并隐藏手柄；观战、回放与实时观战模式同样隐藏手柄，瞄准、菜单或手势取消会中止拖动。在 API 31+ 上，`TouchHud.kt` 会同时查询 `displayCutout` 与 `WindowInsets.getRoundedCorner`：宽屏避开四角圆角，手机端仅在左右避开圆角而垂直方向保持原挖孔内边距，避免圆角挤压抽屉行数。布局完成后，覆盖层以窗口比例上报打开的 `drawer`、`dock` 与完整 `safe` 安全区（`{"c":"drawer"}`、`{"c":"dock"}`、`{"c":"safe"}`，在菜单与回放期间照常放行、关闭触摸控制时清零），供 `app::presentation::super_timers` 将超武计时条保持在打开抽屉的左侧、底部分类栏的上方，或贴顶分类栏下方的安全区右下角；未上报矩形的覆盖层（如浏览器触摸 HUD）回退到 52 dp 底部抬升，紧凑计时条的折叠行数上限与各平台保持一致。

顶部栏、分类栏与 **Base**、**Alert** 按钮采用 44 dp 的 Material Symbols 矢量图标，建造抽屉的生产标签页则采用 44 dp 的 RA2 风格实心矢量图标（`ic_hud_*.xml`），全部随当前阵营配色板着色并保留本地化的无障碍标签（`contentDescription` 与 `tooltipText`）。资金与电力拆分为独立图标块（盟军用 `ic_hud_money`，苏军与尤里用 `ic_hud_ruble`，资金按区域格式显示；电力用 `ic_hud_power` 显示 `out / drain`，低电时切为警告色），**Repair** 与 **Sell** 也置于分类栏中各分类切换键旁。在回放播放与实时观战期间（`"replay"` / `"watching"`），**Chat**、分类栏与抽屉都会隐藏，右上角 **Menu** 图标切为 **Close**（`ic_hud_close`），命令过滤器仅放行 `Menu`、`CloseInfo`、`Pan`、`Base`、`Event` 及布局矩形上报；点按 **Close** 会在 `app::mobile_hud` 中记下 `LeaveRequest`（`Replay` 或 `Watching`），由 `frame.rs` 消费以返回回放列表（`ReturnToReplays`）或退出实时观战（`keep_running_for_exit`）。

当建筑、防御或在线超级武器就绪可放置或释放时，`app::mobile_hud` 会发布 `"factoryReady"` 与 `"superReady"`，`TouchHud.kt` 按固定 1.33 秒周期（亮 665 ms、暗 665 ms，基于 `SystemClock.uptimeMillis()`，不受模拟倍速影响）在 `PanelColor` 与 `ActiveColor` 之间闪烁对应控件。抽屉关闭时，分类栏中的建造（`ic_hud_factory`）或超武（`ic_hud_powers`）键闪烁；建造抽屉打开时，就绪的建筑/防御行闪烁自身背景框，若就绪项在另一标签页则对应未激活标签页闪烁；超武抽屉打开时，每个就绪的超武行闪烁。

| 区域 | 图标资源 | 对应功能 |
|---|---|---|
| 顶部栏 | `ic_hud_money.xml` | 盟军资金显示块（按当前语言区域格式化整数）。 |
| 顶部栏 | `ic_hud_ruble.xml` | 苏军与尤里资金显示块（按当前语言区域格式化整数）。 |
| 顶部栏 | `ic_hud_power.xml` | 电力显示块（`out / drain`，低电时切换警告色；无电力数据时隐藏）。 |
| 顶部栏 | `ic_hud_chat.xml` | 打开对局内聊天对话框（回放播放与实时观战期间隐藏）。 |
| 顶部栏 | `ic_hud_menu.xml` | 正常对局中打开暂停菜单（`{"c":"menu"}`）。 |
| 顶部栏 | `ic_hud_close.xml` | 在回放播放与实时观战期间替换 `ic_hud_menu.xml`，用于返回回放列表或退出实时观战。 |
| 地图工具 | `ic_hud_base.xml` | 将镜头居中到己方基地（`{"c":"base"}`）。 |
| 地图工具 | `ic_hud_alert.xml` | 将镜头居中到最近的雷达警报（`{"c":"event"}`）；仅在警报存在时显示。 |
| 分类栏 | `ic_hud_repair.xml` | 切换建筑维修模式（`{"c":"repair"}`，激活时高亮）。 |
| 分类栏 | `ic_hud_sell.xml` | 切换建筑变卖模式（`{"c":"sell"}`，激活时高亮）。 |
| 分类栏 | `ic_hud_factory.xml` | 打开/关闭 **Build** 生产抽屉；抽屉关闭且有建筑或防御就绪时闪烁。 |
| 分类栏 | `ic_hud_orders.xml` | 打开/关闭 **Orders** 命令抽屉（攻击移动、强制攻击、单位指令、维修/变卖及选中建筑操作）。 |
| 分类栏 | `ic_hud_teams.xml` | 打开/关闭 **Teams** 编队抽屉（长按分配 1–5 队，点按召回）。 |
| 分类栏 | `ic_hud_units.xml` | 打开/关闭 **Units** 单位抽屉（已选单位统计、按兵种选中作战单位、取消选择）。 |
| 分类栏 | `ic_hud_powers.xml` | 存在超级武器时打开/关闭 **Powers** 超武抽屉；抽屉关闭且有超武就绪时闪烁。 |
| 建造标签页 | `ic_hud_structures.xml` | 切换到建筑生产标签页（`tab: 0`）；未激活且有建筑就绪时闪烁。 |
| 建造标签页 | `ic_hud_defences.xml` | 切换到防御生产标签页（`tab: 1`）；未激活且有防御就绪时闪烁。 |
| 建造标签页 | `ic_hud_infantry.xml` | 切换到步兵生产标签页（`tab: 2`）。 |
| 建造标签页 | `ic_hud_vehicles.xml` | 切换到载具生产标签页（`tab: 3`；四栏模式下同时包含空军与海军，六栏模式下仅含载具）。 |
| 建造标签页 | `ic_hud_aircraft.xml` | 切换到飞行器生产标签页（`tab: 4`，六栏模式开启时显示）。 |
| 建造标签页 | `ic_hud_naval.xml` | 切换到海军生产标签页（`tab: 5`，六栏模式开启时显示）。 |

`DrawerWidth.kt`（`drawerWidthPx`）按本局已显示过的最宽行标题或详情测量抽屉宽度，四栏模式下限 184 dp（四个 44 dp 图标标签页加内边距），开启实验性六栏模式（`[VERA] ExperimentalMaster=` + `[VERA] SidebarSixTabs=`，建造抽屉在四栏与六栏间实时切换）时下限 272 dp，软上限 240 dp（随 `fontScale` 缩放且不超过可用安全宽度）。同页中的 **六栏模式非生产抽屉保持四栏宽**（`[VERA] TouchHudCompactDrawers=`，默认开启）可让命令、编队、单位与超武抽屉在六栏模式下继续沿用四栏宽度规则（184 dp 下限 / 240 dp 软上限，并与建造抽屉分开单调测量）以减少战场遮挡；取消勾选则全部抽屉保持统一的六栏宽度。宽度单调增长，翻页或解锁新项目时抽屉不会突然变窄，并在新对局、配置变化、标签数量/紧凑选项变化或语言切换时重置；较长的行标题最多折成两行（均衡换行并启用常规连字符），而不是突破软上限拉宽抽屉。全部 49 条触摸 HUD 字符串（`touch_hud.xml`）已提供 13 种语言本地化（`en`、`zh-CN`、`zh-TW`、`de`、`es`、`pt-BR`、`ru`、`ko`、`sv`、`tr`、`ar`、`th`、`vi`）。由于引擎所选语言可与 Android 系统语言不同且能在对局暂停菜单中实时切换，`app::mobile_hud` 会发布 `"lang"`（`i18n::selected_language()`），`TouchHud.kt` 据此构建本地化 `Context`（`createConfigurationContext`），无需重启即可即时刷新 `layoutDirection`（阿拉伯语切为 RTL）、所有按钮文本、图标说明、镜头摇杆标签、聊天对话框、资金数字格式与抽屉宽度。在 Android 上，于启动器选项页选择语言还会立即将选项配置落盘（`persist_options_profile`），外壳页面标题、缓存的选项标签、语言下拉项以及对局内游戏速度/音量标题也随之实时刷新（按返回键/Escape 会先关闭打开的启动器选项下拉列表）。

残留：

- 命令栏的信标、规划模式与欢呼按钮没有触摸按钮：开启触摸控制时需要键盘。
- 一根手指按住镜头摇杆时，第二根手指在战场上不起作用：窗口把触摸交给第一根手指落下的视图，以便捏合保留两指。

## Windows 本地构建的坑

- 在 Developer PowerShell 中运行 Cargo。缺少 `INCLUDE`/`LIB` 时，`ring` 的 C 构建会以 `D8050: cannot execute 'c1.dll'` 失败。
- 把 `TMP`/`TEMP` 指向检出内的目录。否则 Android Clang 驱动在 `ring` 并行构建汇编时会以 `unable to make temporary file: Permission denied` 失败。
- `%USERPROFILE%\.gradle` 不可写时，把 `GRADLE_USER_HOME` 指向检出内：否则 Gradle 以 `Could not initialize native services … Failed to load native library 'native-platform.dll'` 失败。

## 待办

存档/地图文件的导入导出、触摸 UI 的其余部分（外壳页面仍是鼠标尺寸）、音频焦点、局域网锁、CI，以及能把页面抬到键盘之上的软键盘内边距。
