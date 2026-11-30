---
layout: default
title: "安卓构建"
lang: zh-CN
---

# 安卓构建 <a id="android-build"></a>

[English](../android.md) · **简体中文** · [Deutsch](../de/android.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


**状态：初始 Android 支持。** 贡献者报告了一个调试 APK，该 APK 播放介绍电影、到达主菜单，并在 Android 16 arm64 平板电脑（OnePlus Pad 2 Pro）上导入零售安装。审核修复尚未在 Android 硬件上构建或测试；下面的早期结果并没有验证它们。底部的未解决项目仍然将其与版本分开。

## 布局 <a id="layout"></a>

Android 特定的所有内容都位于 `android/` 中：它既是 `vera20k-android` Cargo 包，又是 Gradle 项目根目录。

|路径|它是什么 |
|---|---|
| `android/Cargo.toml`, `android/src/lib.rs` | The `vera20k-android` cdylib: `android_main`, the working-directory fix, and the hand-off to `vera20k::entry::run_with_loop`. Body is `#![cfg(target_os = "android")]`, so desktop builds compile it empty. |
| `android/app/` | 唯一的 Gradle 模块：`VeraActivity`、`hasCode="true"`。 |
| `android/app/src/main/java/org/vera20k/VeraActivity.kt` | 启动系统文件夹选择器并通过Android的`ContentResolver`读取选定的树。 |
| `android/app/src/main/java/org/vera20k/AssetImportJob.kt` | 拥有进口准入、取消、安全目的地路径和完整副本的原子发布。其文件系统测试在 JVM 上运行。 |
| `android/app/src/main/jniLibs/` | 其中`cargo ndk -o` 写为`libvera20k_android.so`。已生成，git 忽略。 |
| `src/entry.rs` | 启动与桌面二进制文件共享：日志记录、恐慌挂钩、横幅、事件循环、退出状态。 `main.rs` 现在只是 CLI 开关加上对其的调用。 |

库名称必须保持同步：板条箱是`vera20k-android`，因此工件是`libvera20k_android.so`，清单的`android.app.lib_name` 是`vera20k_android`。

## 建筑 <a id="building"></a>

先决条件：`platforms;android-36`、`build-tools;36.1.0`、`ndk;28.2.13676358`、`cargo-ndk`、`JAVA_HOME` 和`PATH` 同意的 JDK 17+。 Gradle 包装器已提交，因此不需要单独的 Gradle 安装 - 第一次 `gradlew` 运行会下载它所固定的发行版。

从存储库根目录运行下面的每个命令。

```powershell
# 0. Once per checkout. AGP only auto-generates a debug keystore at
#    %USERPROFILE%\.android, and build.gradle.kts points it into the checkout
#    instead, so it has to be created here. android/.android/ is git-ignored.
New-Item -ItemType Directory -Force android\.android | Out-Null
keytool -genkeypair -keystore android\.android\debug.keystore `
  -storepass android -alias androiddebugkey -keypass android `
  -keyalg RSA -keysize 2048 -validity 10000 `
  -dname "CN=Android Debug,O=Android,C=US"
rustup target add aarch64-linux-android

# 1. Native library for one ABI. Shipping strips symbols: an unstripped Rust
#    .so is commonly 100 MB+.
#    --platform 26 is required, not cosmetic: cpal's AAudio backend links
#    -laaudio, which only exists in the NDK sysroot from API 26, and
#    cargo-ndk otherwise links at its default level (21) and fails with
#    "ld.lld: error: unable to find library -laaudio".
$env:CARGO_PROFILE_SHIPPING_STRIP = "symbols"
cargo ndk -t arm64-v8a --platform 26 -o android\app\src\main\jniLibs build `
  --profile shipping -p vera20k-android --no-default-features

# 2. Package. Point android\local.properties at the SDK first:
#    sdk.dir=D\:\\Programming\\android-sdk
android\gradlew.bat -p android :app:assembleDebug
```

`x86_64`仅适用于模拟器；安装`x86_64-linux-android` 和`rustup` 并在需要时添加`-t x86_64`。删除它以进行发布。在 macOS/Linux 上，使用 `mkdir -p android/.android`、正斜杠路径、`CARGO_PROFILE_SHIPPING_STRIP` 和 `./android/gradlew -p android :app:assembleDebug` 的 shell 环境分配。

## 启动器图标 <a id="launcher-icon"></a>

桌面在运行时选择其窗口图标 (`src/app/window_icon.rs`)：当勾选选项页面的 VERA 图标框时，零售红星会从播放器的 `GAME.EXE` 或 VERA 的艺术作品中读出。启动器图标必须是编译到包中的资源，因此 Android 会同时携带这两种资源：

- 来自`.github/release/icon.png`的`res/mipmap-*/ic_launcher_retail.png`，发布包已经发布的红星——默认，匹配`[VERA] VeraIcon=false`。
- `res/mipmap-*/ic_launcher_vera.png` 来自 `src/app/vera_icon.png`，VERA 图标框选择的艺术品。

红星是游戏艺术，不是我们的：《命令与征服》、《红色警戒》和《尤里的复仇》是艺电公司的商标，程序图标是《红色警戒 2》的红星，归艺电公司所有。 VERA20k 不隶属于艺电公司，也不受艺电公司认可。 `.github/release/README.txt.in` 和 Windows 版本资源对发布包的说法相同。

每个密度还在 108 dp 画布上有一个`*_foreground.png`，其图稿位于 72 dp 安全区域内，`res/mipmap-anydpi-v26/ic_launcher_<name>.xml` 将其与中间颜色背景配对，因此每个启动器蒙版都会正确裁剪图标。 `res/values/ic_launcher_backgrounds.xml` 拥有这些颜色。

同样的艺术作品是 Android 12+ 启动图标：每个条目的主题（`Theme.Vera20k.RetailSplash` / `Theme.Vera20k.VeraSplash`，按别名声明）命名其自己的前景，因此启动窗口与玩家点击的图标相匹配。在 Android 12 之前，启动窗口是共享的`splash_background` 图稿，两个条目都使用该图稿。

在任一源图像更改后重新生成：

```powershell
python android/tools/make_launcher_icons.py
```

选项页面的 VERA 图标框 (`[VERA] VeraIcon`) 在运行时在它们之间进行选择。启动器图标是一种已编译的资源，因此清单声明了两个 `activity-alias` 条目 — `org.vera20k.LauncherRetail`（启用）和 `org.vera20k.LauncherVera` — 并且 `VeraActivity.applyAppIcon` 通过 `PackageManager` 和 `DONT_KILL_APP` 启用一个并禁用另一个。 Rust 在启动时和每次切换时通过 `vera20k::util::app_icon` 调用它，Android crate 挂在 `android_main` 中。

两种预期行为。首先，更改框**关闭游戏**：禁用启动任务的别名会删除该任务，并且一个进程无法服务第二个进程（winit 为每个进程构建一个事件循环），因此活动会故意结束，而不是留下一个无头进程。从新图标重新打开游戏。自动重新启动它被尝试并放弃：它需要一个后台活动启动，一旦进程不再位于前面，Android就会拒绝启动。其次，当启动器下次重新加载其列表时，主屏幕会选择新图标，并且在切换之前固定的快捷方式会保留旧组件的图标（启动器拥有固定的快捷方式，而不是应用程序）。应用程序切换器的条目会根据任务描述立即更新。

## Android 上的局域网游戏 <a id="lan-play-on-android"></a>

设备之间的 LAN 播放需要满足以下所有条件，缺少一个看起来就像发现错误：

- 同一子网和一个接入点上的两个对等点，且接入点的客户端隔离关闭；
- 当路由器提供 2.4 和 5 GHz 不同的子网时，两者位于同一频段；
- 桌面对等方的防火墙允许 UDP 1234 入站。

LAN 大厅在打开时将应用程序绑定到 Wi-Fi（`ConnectivityManager.bindProcessToNetwork`、`util::lan_network`），因此即使蜂窝网络已启动或 Wi-Fi 没有互联网，其广播也会通过 Wi-Fi 离开。当大厅列表显示时 Wi-Fi 发生变化，会在新网络上重新打开大厅的插座；房间或比赛期间的变更等待大厅。

游戏中还有两个条件：

- **一种构建，一种功能集** ([build check](Networking.md#build-check))。 APK 是使用 `--no-default-features` 构建的，因此桌面对等点也必须如此。主机的游戏显示在列表中，但主机拒绝加入：访客看到请求被拒绝和“VERA20k 构建或启用的游戏功能不同”。
- **玩家名称是局域网身份**，冲突看起来就像“其他玩家不存在”。玩家会丢弃名称与自己匹配的广告，因此保留在默认`[New Player]` 的两个玩家永远不会看到彼此的游戏。 Android 还没有文本输入，因此该活动会附​​加 Android ID 的最后三个十六进制数字：全新安装以 `[New Player]-1A2` (`util::device_identity`) 形式进入大厅。该 ID 在重新安装和应用程序数据清除后仍然存在，并且仅在恢复出厂设置时更改。其他所有平台都保留股票名称。

客人还需要在自己的地图库中保存主人的地图。

## 深思熟虑的选择 <a id="deliberate-choices"></a>

- **`NativeActivity`，不是`GameActivity`。** 最小的 M0。它没有 IME，因此文本输入（玩家姓名、聊天、密码）无法使用，直到 P6 选择：将 winit 切换到 `android-game-activity`，或覆盖 Java `EditText` 并添加 JNI。
- **仅限 Vulkan。** 清单需要 `android.hardware.vulkan.level 0`；无法安装仅限 GLES 的设备。是否将现有的 `webgl` 回退移植到运行时功能检查是 P4 的决定。
- **`configChanges` 涵盖了 winit 处理的所有内容**，因此旋转和分屏是作为调整大小而不是活动重建而实现的。同一进程中的第二个活动无法工作 - winit 为每个进程构建一个事件循环 - 因此 `android_main` 结束进程而不是将新活动留在其初始状态。
- **系统文件夹选择器。** 导入器请求对所选树的读取访问权限，并且仅写入应用程序专用存储。它不需要所有文件权限。
- **切换安装之前导入。** 每个副本都会进入一个新的应用程序专用目录。只有成功的副本才会通过 Rust 配置所有者更新游戏路径，保留其他设置和之前的安装。取消等待工作人员停止并清理，然后才能开始另一次尝试。

使用`./android/gradlew -p android :app:testDebugUnitTest`（Windows 上为`android\\gradlew.bat -p android :app:testDebugUnitTest`）运行导入回归测试。

## 什么还开放 <a id="what-is-still-open"></a>

1. **发布验证。** 该配方使用 `--profile shipping` 并删除符号，但贡献者早期的设备结果来自调试 APK。重建当前代码，检查 ELF/APK 对齐和签名，并在将其视为发布之前重复设备测试。
2. **实时导入进度。** 该对话框显示副本的步骤及其所在的文件夹，并且副本在接触任何内容之前会拒绝没有 `ra2md.mix`/`ra2.mix` 的文件夹，但字节计数器是有线且未执行的：副本每 16 MB 报告一次，并且仅当在两个报告之间绘制帧时，卡才会渲染 `Copying: N MB`，快速本地副本可以完全跳过。
3. **纵向，而不是横向。** 清单要求 `sensorLandscape`，但 Android 16 忽略大屏幕上的清单方向：表面以纵向显示为 2400x3392（日志如下）。旋转和纵向布局是 P4/P6 的工作，而不是明显的修复。
4. **没有设备上错误表面。** `system_dialog` 没有 Android 分支，因此这里的致命启动错误仅在 `files/logs/ra2.log` 中可见。通过 JNI 的 `Toast`/`AlertDialog` 仍然打开。
5. **一个进程，一个游戏。** 从菜单中退出会故意结束该进程：winit 无法构建第二个事件循环，因此缓存的进程只会为启动器的下一次点击提供服务，除了启动之外什么也没有。未来的多活动设计必须围绕该约束重新设计条目。

## 审核修复之前贡献者报告的结果 <a id="contributor-reported-results-before-review-fixes"></a>

这些是原始贡献者的结果，作为历史背景保留。它们尚未针对当前代码独立复制。

- `cargo check -p vera20k -p vera20k-core -p vera20k-android`（主持人）：通过。
- `cargo ndk -t arm64-v8a --platform 26 ... build`链接`libvera20k_android.so`：ELF64 AArch64，`android_main`导出，所有LOAD段0x4000对齐，因此NDK r28已经满足Android 15的16 KB页面。
- `gradlew :app:assembleDebug` 生成可安装的 APK：`org.vera20k`、versionCode 207、versionName 0.2.7（从 `Cargo.toml` 读取）、minSdk 26、targetSdk 36、本机代码 `arm64-v8a`。 `zipalign -c -P 16` 报告以 16384 字节对齐方式打包的 `.so` 和 `apksigner verify` 通过。
- **在硬件上**（OnePlus/OPPO OPD2413、Android 16、API 36、Adreno 830）：`adb install` + 启动通过 `Vulkan` 适配器 `Adreno (TM) 830` 到达 `Initialization complete`，表面 `3392x2400 Rgba8UnormSrgb`，512 帧/44100 Hz 的 AAudio，以及`/data/user/0/org.vera20k/files/logs/ra2.log` 处的日志 — 因此数据目录，设置、日志记录、Vulkan 和音频路径都适用于 Android。
- **播放介绍电影，触摸会跳过它。** 在电影播放过程中点击会记录`Touch skipped the movie`并落在外壳上（`Loaded ra2ts_l.bik for main menu`，音乐`Drok`），然后进行绘制。
- **窗口在进程生命周期内携带`KEEP_SCREEN_ON`**，因此影片无需合成输入即可保持显示。
- **离开和返回都是双向的**：关闭屏幕然后唤醒，然后HOME然后重新进入，都登录`Application resumed — surface rebuilt`并再次绘制菜单；从菜单退出然后点击图标是冷启动。
- **已成功导入。** 无需安装，该卡即可提供导入游戏文件；选择文件夹打开系统选择器，将所选的树复制到`files/ra2`，写入`files/config.toml`，复制的卡名称（`Game files: /data/user/0/org.vera20k/files/ra2`），然后开始播放。没有`ra2md.mix`/`ra2.mix` 的文件夹在复制前被拒绝。失败和取消的副本需要使用更新的导入流程进行设备测试。
- 使用`--profile fast`（或`shipping`）为您在设备上运行的任何内容构建本机端：`dev` 配置文件足够慢，以至于介绍电影会导致主线程饥饿，并且 Android 会因 ANR 而终止应用程序。
- 使用的工具链：cmdline-tools 23.0、platforms/android-36、build-tools 36.1.0、NDK 28.2.13676358、AGP 8.11.1、Gradle 8.13、JDK 19。

## Windows 本地构建陷阱 <a id="windows-local-build-gotchas"></a>

- 从开发人员 PowerShell 运行 Cargo。如果没有 `INCLUDE`/`LIB`，`ring` 的 C 版本会因 `D8050: cannot execute 'c1.dll'` 而死亡。
- 将 `TMP`/`TEMP` 指向结帐内的目录。否则，Android Clang 驱动程序会在 `ring` 并行构建其程序集时失败 `unable to make temporary file: Permission denied`。
- 当 `%USERPROFILE%\.gradle` 不可写时，在结帐内指向 `GRADLE_USER_HOME`：否则 Gradle 将失败并显示 `Could not initialize native services … Failed to load native library 'native-platform.dll'`。

## 待办事项 <a id="todo"></a>

保存/映射文件导入/导出、触摸 UI、音频焦点、LAN 锁、CI。
