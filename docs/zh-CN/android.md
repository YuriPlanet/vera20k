---
layout: default
title: "Android 构建"
lang: zh-CN
---

# Android 构建

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

**状态：初始 Android 支持。** 贡献者报告称，一个调试 APK 能在 Android 16 arm64 平板（OnePlus Pad 2 Pro）上播放开场影片、进入主菜单并导入零售版安装。审查修复尚未在 Android 硬件上构建或测试；下面那些早期结果并不能验证它们。页末的未决项说明它离正式发布还有距离。

## 目录结构

所有 Android 专有内容都在 `android/` 下：它既是 `vera20k-android` Cargo 包，也是 Gradle 项目根目录。

| 路径 | 内容 |
|---|---|
| `android/Cargo.toml`、`android/src/lib.rs` | `vera20k-android` cdylib：`android_main`、工作目录修正，以及移交 `vera20k::entry::run_with_loop`。文件主体是 `#![cfg(target_os = "android")]`，所以桌面构建会把它编译为空。 |
| `android/app/` | 唯一的 Gradle 模块：`VeraActivity`、`hasCode="true"`。 |
| `android/app/src/main/java/org/vera20k/VeraActivity.kt` | 启动系统文件夹选择器，并通过 Android 的 `ContentResolver` 读取所选目录树。 |
| `android/app/src/main/java/org/vera20k/AssetImportJob.kt` | 负责导入准入、取消、安全的目标路径，以及完整副本的原子发布。其文件系统测试在 JVM 上运行。 |
| `android/app/src/main/jniLibs/` | `cargo ndk -o` 写入 `libvera20k_android.so` 的位置。生成产物，已被 git 忽略。 |
| `src/entry.rs` | 与桌面二进制共用的启动流程：日志、panic 钩子、横幅、事件循环、退出状态。`main.rs` 现在只剩 CLI 开关与对它的调用。 |

库名必须保持一致：crate 是 `vera20k-android`，因此产物是 `libvera20k_android.so`，清单里的 `android.app.lib_name` 是 `vera20k_android`。

## 构建

前置条件：`platforms;android-36`、`build-tools;36.1.0`、`ndk;28.2.13676358`、`cargo-ndk`，以及 `JAVA_HOME` 与 `PATH` 指向同一个 JDK 17+。Gradle 包装器已提交，无需单独安装 Gradle——首次运行 `gradlew` 会下载它固定的发行版。

下面的命令都在仓库根目录执行。

```powershell
# 0. 每个检出执行一次。AGP 只会在 %USERPROFILE%\.android 自动生成调试密钥库，
#    而 build.gradle.kts 把它指向检出目录，所以必须在这里创建。
#    android/.android/ 已被 git 忽略。
New-Item -ItemType Directory -Force android\.android | Out-Null
keytool -genkeypair -keystore android\.android\debug.keystore ` -storepass android -alias androiddebugkey -keypass android `
  -keyalg RSA -keysize 2048 -validity 10000 ` -dname "CN=Android Debug,O=Android,C=US"
rustup target add aarch64-linux-android

# 1. 单个 ABI 的原生库。发布版会剥离符号：未剥离的 Rust .so 通常有 100 MB 以上。
#    --platform 26 是必需项，不是装饰：cpal 的 AAudio 后端要链接 -laaudio，
#    而 NDK sysroot 从 API 26 起才有它；否则 cargo-ndk 按默认级别（21）链接，
#    并报 "ld.lld: error: unable to find library -laaudio"。
$env:CARGO_PROFILE_SHIPPING_STRIP = "symbols"
cargo ndk -t arm64-v8a --platform 26 -o android\app\src\main\jniLibs build ` --profile shipping -p vera20k-android --no-default-features

# 2. 打包。先让 android\local.properties 指向 SDK：
#    sdk.dir=D\:\\Programming\\android-sdk
android\gradlew.bat -p android :app:assembleDebug
```

`x86_64` 仅供模拟器；需要时用 `rustup` 安装 `x86_64-linux-android` 并加上 `-t x86_64`，发布时去掉它。在 macOS/Linux 上改用 `mkdir -p android/.android`、正斜杠路径、以 shell 环境变量赋值设置 `CARGO_PROFILE_SHIPPING_STRIP`，以及 `./android/gradlew -p android :app:assembleDebug`。

## 启动器图标

桌面版在运行时选择窗口图标（`src/app/window_icon.rs`）：从玩家的 `GAME.EXE` 读出零售红星，或在选项页勾选 VERA 图标框时使用 VERA 的美术。启动器图标必须是编译进包的资源，所以 Android 改为同时携带两种：

- `res/mipmap-*/ic_launcher_retail.png`，来自 `.github/release/icon.png`，即发布包已经在用的红星——默认项，对应 `[VERA] VeraIcon=false`。
- `res/mipmap-*/ic_launcher_vera.png`，来自 `src/app/vera_icon.png`，即 VERA 图标框选中的美术。

红星是游戏美术，不属于我们：《命令与征服》《红色警戒》与《尤里的复仇》是 Electronic Arts Inc. 的商标，程序图标是《红色警戒 2》的红星，归 Electronic Arts 所有。VERA20k 与 Electronic Arts 无隶属关系，也未获其认可。`.github/release/README.txt.in` 与 Windows 版本资源对发布包给出同样的说明。

每个密度还有一张 `*_foreground.png`，画布 108 dp，美术置于 72 dp 安全区内；`res/mipmap-anydpi-v26/ic_launcher_<name>.xml` 把它与中间色背景配对，使每种启动器蒙版都能正确裁剪图标。`res/values/ic_launcher_backgrounds.xml` 保存这些颜色。

同一份美术也是 Android 12+ 的启动画面图标：每个条目的主题（`Theme.Vera20k.RetailSplash` / `Theme.Vera20k.VeraSplash`，按别名声明）各自指定前景，因此启动窗口与玩家点按的图标一致。Android 12 之前，启动窗口是共享的 `splash_background` 美术，两个条目都用它。

任一源图变化后重新生成：

```powershell
python android/tools/make_launcher_icons.py
```

选项页的 VERA 图标框（`[VERA] VeraIcon`）在运行时于两者之间切换。启动器图标是编译进包的资源，因此清单声明两个 `activity-alias` 条目——`org.vera20k.LauncherRetail`（启用）与 `org.vera20k.LauncherVera`——由 `VeraActivity.applyAppIcon` 通过 `PackageManager` 加 `DONT_KILL_APP` 启用一个、禁用另一个。Rust 在启动时与每次切换时通过 `vera20k::util::app_icon` 调用它，Android crate 在 `android_main` 中挂接。

有两种预期行为。其一，改动该框会**关闭游戏**：禁用启动本任务的别名会移除该任务，而一个进程无法服务第二个任务（winit 每进程只建一个事件循环），所以活动会主动结束，而不是留下一个无头进程。请从新图标重新打开游戏。自动重启尝试过并已放弃：它需要后台启动活动，而进程一旦不在前台 Android 就会拒绝。其二，主屏幕要等启动器下次重载列表才会换成新图标，切换前固定的快捷方式保留旧组件的图标（固定快捷方式归启动器所有，不归应用）。应用切换器的条目会依据任务描述立即更新。

<a id="lan-play-on-android"></a>
## Android 上的局域网对战

设备间局域网对战需要以下全部条件，缺任何一条看起来都像发现机制的 bug：

- 两端在同一子网、同一接入点，且接入点的客户端隔离已关闭；
- 路由器把 2.4 GHz 与 5 GHz 分到不同子网时，两端处于同一频段；
- 桌面对端的防火墙允许 UDP 1234 入站。

局域网大厅打开期间会把应用绑定到 Wi-Fi（`ConnectivityManager.bindProcessToNetwork`、`util::lan_network`），因此即使蜂窝网络已开或 Wi-Fi 没有互联网，广播也从 Wi-Fi 发出。大厅列表显示期间 Wi-Fi 发生变化，会在新网络上重开大厅套接字；房间内或对局中变化则等回到大厅。

还有两个条件来自游戏本身：

- **同一构建、同一功能集**（[构建检查](Networking.md#build-check)）。APK 以 `--no-default-features` 构建，桌面对端也必须如此。主机的对局会出现在列表里，但主机会拒绝加入：访客看到“请求被拒绝”与“VERA20k 构建或启用的玩法功能不同”。
- **玩家名就是局域网身份**，重名看起来就像“对方玩家不存在”。玩家会丢弃名称与自己相同的广播，所以两台都停在默认 `[New Player]` 的对端永远看不到彼此的对局。Android 还没有文本输入，因此活动会追加 Android ID 的最后三个十六进制位：全新安装以 `[New Player]-1A2` 进入大厅（`util::device_identity`）。该 ID 在重装与清除应用数据后仍然保留，只有恢复出厂设置才会改变。其他平台都保留原版名称。

访客还需要在自己的地图库中拥有主机的游戏地图。

## 有意的取舍

- **用 `NativeActivity`，不用 `GameActivity`。** 这是最小的 M0。它没有输入法，因此在 P6 做出选择之前，文本输入（玩家名、聊天、密码）都无法使用：把 winit 切到 `android-game-activity`，或叠加一个 Java `EditText` 并加 JNI。
- **仅 Vulkan。** 清单要求 `android.hardware.vulkan.level 0`；只支持 GLES 的设备无法安装。是否把现有的 `webgl` 回退改为运行时能力检查，由 P4 决定。
- **`configChanges` 覆盖 winit 处理的所有项**，因此旋转与分屏以调整尺寸的形式到达，而不是重建活动。同一进程中的第二个活动无法工作——winit 每进程只建一个事件循环——所以 `android_main` 会结束进程，而不是把新活动留在启动画面上。
- **系统文件夹选择器。** 导入器只请求所选目录树的读取权限，且只写入应用私有存储，不需要全文件权限。
- **先导入，再切换安装。** 每次复制都进入新的应用私有目录。只有复制成功才会通过 Rust 配置所有者更新游戏路径，同时保留其他设置与先前的安装。取消会等工作线程停止并清理，之后才能开始下一次尝试。

导入回归测试用 `./android/gradlew -p android :app:testDebugUnitTest` 运行（Windows 上为 `android\\gradlew.bat -p android :app:testDebugUnitTest`）。

## 仍未完成的事项

1. **发布验证。** 配方使用 `--profile shipping` 并剥离符号，但贡献者早期的设备结果来自调试 APK。请重建当前代码，检查 ELF/APK 对齐与签名，并重新做设备测试，再把它当作发布版。
2. **实时导入进度。** 对话框会显示复制的步骤与落点文件夹，复制在动任何东西之前也会拒绝没有 `ra2md.mix`/`ra2.mix` 的文件夹；但字节计数器只接了线、从未跑通：复制每 16 MB 报告一次，而卡片只有在两次报告之间恰好绘制一帧时才会渲染 `Copying: N MB`，本地快速复制可能完全跳过。
3. **竖屏，而非横屏。** 清单请求 `sensorLandscape`，但 Android 16 在大屏上忽略清单方向：表面以竖屏 2400x3392 出现（日志见下）。旋转与支持竖屏的布局属于 P4/P6 的工作，不是改清单就能解决。
4. **设备上没有错误提示界面。** `system_dialog` 没有 Android 分支，因此这里的致命启动错误只能在 `files/logs/ra2.log` 里看到。通过 JNI 弹 `Toast`/`AlertDialog` 仍然待办。
5. **一个进程，一个游戏。** 从菜单退出会故意结束进程：winit 无法建第二个事件循环，缓存进程只会让启动器下一次点按得到一片启动画面。未来的多活动设计必须围绕这一约束重做入口。

## 审查修复前贡献者报告的结果

以下是原贡献者的结果，作为历史背景保留；尚未针对当前代码独立复现。

- `cargo check -p vera20k -p vera20k-core -p vera20k-android`（宿主）：通过。
- `cargo ndk -t arm64-v8a --platform 26 ... build` 链接 `libvera20k_android.so`：ELF64 AArch64，导出 `android_main`，所有 LOAD 段按 0x4000 对齐，因此 NDK r28 已满足 Android 15 的 16 KB 页要求。
- `gradlew :app:assembleDebug` 生成可安装的 APK：`org.vera20k`、versionCode 207、versionName 0.2.7（读自 `Cargo.toml`）、minSdk 26、targetSdk 36、原生代码 `arm64-v8a`。`zipalign -c -P 16` 报告打包的 `.so` 按 16384 字节对齐，`apksigner verify` 通过。
- **在真机上**（OnePlus/OPPO OPD2413，Android 16，API 36，Adreno 830）：`adb install` 加启动后到达 `Initialization complete`，`Vulkan` 适配器为 `Adreno (TM) 830`，表面 `3392x2400 Rgba8UnormSrgb`，AAudio 为 512 帧/44100 Hz，日志位于 `/data/user/0/org.vera20k/files/logs/ra2.log`——说明数据目录、设置、日志、Vulkan 与音频路径在 Android 上都能工作。
- **开场影片能播放，触摸可跳过。** 在影片中点击会记录 `Touch skipped the movie` 并落到外壳（`Loaded ra2ts_l.bik for main menu`，音乐 `Drok`），随后正常绘制。
- **窗口在整个进程生命周期内持有 `KEEP_SCREEN_ON`**，因此影片无需合成输入也能保持亮屏。
- **离开与返回双向都可行**：息屏再唤醒、HOME 再进入，都会记录 `Application resumed — surface rebuilt` 并重新绘制菜单；从菜单退出再点图标则是冷启动。
- **成功导入已实测。** 无安装时卡片提供“导入游戏文件”；选择文件夹会打开系统选择器，所选目录树被复制到 `files/ra2`，写入 `files/config.toml`，卡片显示该副本路径（`Game files: /data/user/0/org.vera20k/files/ra2`），下次启动即可游玩。没有 `ra2md.mix`/`ra2.mix` 的文件夹在复制前被拒绝。失败与取消的复制还需要用更新后的导入流程做设备测试。
- 任何要在设备上运行的东西，都用 `--profile fast`（或 `shipping`）构建原生侧：`dev` 配置慢到开场影片会饿死主线程，Android 会以 ANR 杀掉应用。
- 使用的工具链：cmdline-tools 23.0、platforms/android-36、build-tools 36.1.0、NDK 28.2.13676358、AGP 8.11.1、Gradle 8.13、JDK 19。

## Windows 本地构建的坑

- 在开发人员 PowerShell 中运行 Cargo。缺少 `INCLUDE`/`LIB` 时，`ring` 的 C 构建会以 `D8050: cannot execute 'c1.dll'` 失败。
- 把 `TMP`/`TEMP` 指向检出目录内的某个目录。否则在 `ring` 并行汇编时，Android Clang 驱动会报 `unable to make temporary file: Permission denied`。
- 当 `%USERPROFILE%\.gradle` 不可写时，把 `GRADLE_USER_HOME` 指向检出目录内：否则 Gradle 会失败并报 `Could not initialize native services … Failed to load native library 'native-platform.dll'`。

## 待办

存档/地图文件导入导出、触摸 UI、音频焦点、局域网锁、CI。
