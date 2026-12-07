---
layout: default
title: "在 aarch64 Linux 上构建和运行"
lang: zh-CN
---

# 在 aarch64 Linux 上构建和运行

VERA20K 可在 64 位 ARM Linux 主机上构建和运行，包括使用源自移动端的 GPU 的 ARM 笔记本和单板机。本页记录这些主机在 README 的通用 Linux 说明之外还需要什么。

## 构建

```sh
sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config
cp config.toml.example config.toml    # 运行前设置 ra2_dir
cargo build --release --bin vera20k
```

构建过程没有架构相关的内容；`cargo build --release` 与在 x86-64 上一样可用。下面两个开关只是用构建时间换帧时间。

### 针对主机 CPU 调优

`-C target-cpu` 让 LLVM 使用主机实际具备的指令集（LSE 原子操作、CRC、点积指令）。在 Cortex-A78/A76 级别的核心上：

```sh
RUSTFLAGS="-C target-cpu=neoverse-n1" cargo build --release --bin vera20k
```

`-C target-cpu=native` 也适用于只在编译它的机器上运行的构建。不要把这两个标志放进要发给其他 ARM 主机的二进制：较旧的核心（Cortex-A72 及以下）缺少其中一些特性。

### 链接时优化

每帧的 CPU 预算受益于全程序构建。`Cargo.toml` 没有覆盖 release 配置，所以需要的话可在本地添加：

```toml
[profile.release]
lto = "thin"
codegen-units = 1
```

Thin LTO 会增加几分钟构建时间（实测：在 4 核 A78 主机上，完整的 `vera20k` 二进制从 4–5 分钟变为 9–10 分钟），运行行为不变。

## 运行

二进制需要可用的 Vulkan（或 GL）WSI。先检查驱动提供哪些 surface，再怀疑引擎：

```sh
vulkaninfo | grep -iE "surface"
```

### X11 与 Wayland

VERA20K 是普通的 winit 应用；当驱动正确实现 `VK_KHR_wayland_surface` 时，它可在 Wayland 上原生运行。有些源自移动端的 Vulkan 驱动会声明该扩展，但在真实 Wayland surface 上调用 `vkGetPhysicalDeviceSurfaceCapabilitiesKHR` 时会失败，wgpu 会报告 `vulkan not compatible with provided surface`。在这种主机上改用 XWayland 运行游戏——从 X11 会话启动，或强制使用 X11 后端：

```sh
env -u WAYLAND_DISPLAY DISPLAY=:0 ./target/release/vera20k
```

GL 后端需要 `EGL_PLATFORM=x11`；在这些驱动上，GL 后端根本没有 Wayland 平台。

### 高 DPI 显示器

合成器缩放窗口时（KDE 缩放系数大于 1、GNOME 在高 DPI 面板上），引擎会按物理像素数渲染，这是小型集成 GPU 上的主要 GPU 开销。有两种避开方式：

- 让合成器缩放画面而不是让引擎缩放：
  `WINIT_X11_SCALE_FACTOR=1`（winit 变量）加上自行选择的窗口尺寸——画面会略软，GPU 开销按缩放系数的平方下降；
- 以较低分辨率窗口运行游戏，再让合成器放大。

## 测量

`perf` 在 aarch64 上照常可用：

```sh
perf record -F 499 -p "$(pgrep -x vera20k)" -- sleep 10
perf report --stdio --sort symbol
```

帧节奏从引擎自己的性能面板（**Ctrl+Alt+F**）读取更方便。在无风扇 ARM 笔记本上还要留意 CPU governor：使用 `ondemand` 时，对局最初几秒的时钟频率低于稳定状态。

## 已知主机问题

- Vulkan 驱动的 Wayland WSI 失败时（见上），只剩 XWayland 可用；这是驱动缺陷，不是引擎限制。
- 有些合成器会把 XWayland 缓冲路径留在管线里，因此画面可能比原生 Wayland 客户端晚一个刷新周期。关闭垂直同步（选项 → 显示）可获得最低输入延迟，代价是可能撕裂。
