# VERA20K Switch 玩家指南

[English](README.en.md)

这是面向支持自制软件的 Nintendo Switch 的非官方移植版，支持战役、遭遇战、音频、手柄、触摸和账号存档。

从 [Gitee 发布页](https://gitee.com/chumenzuoguai/vera20k-switch/releases)下载最新安装包。[GitHub 发布页](https://github.com/Fisheatingcats/vera20k-switch/releases)提供已同步的版本。可用同名 `.sha256` 校验下载文件。

[Switch 实机演示（B 站）](https://www.bilibili.com/video/BV1NA1RzfEdJ/)

[点击链接加入群聊【VERA20K-switch】](https://qm.qq.com/q/o0czdiF3TG)（群号 **1132025619**）

## 下载与安装

| 安装方式 | 使用哪个文件 | 如何启动 |
| --- | --- | --- |
| 独立 NSP | `ver20k-Yuris-Revenge-v<版本号>.nsp` | 用 NSP 安装器安装，回 HOME 选中游戏并选择用户。程序包含在 NSP 内。 |
| NRO + HOME 转发器 | `vera20k-client.nro` | 把 NRO 放到 `SD:/switch/vera20k/vera20k-client.nro`。从相册的 hbmenu 打开它，按 `A` 翻到安装页，再按 `A` 安装 HOME 图标。以后从 HOME 启动，转发器会读取这个固定路径的 NRO。 |

两种方式共用 Title ID `0100F52556454000` 和账号存档。选一种安装方式即可。相册入口用于安装转发器，完整游戏从 HOME 启动。

## 手动放置游戏资源

从自己的《红色警戒 2：尤里的复仇》安装目录复制游戏资源到 **SD 卡根目录的 `game/`**。`ra2.mix` 和 `ra2md.mix` 要直接放在 `game/` 下，文件名使用小写。语言、补丁和媒体归档也要一起复制，例如 `language.mix`、`langmd.mix`、`expandmd01.mix`、`theme.mix`、`thememd.mix`、`movies01.mix`、`movies02.mix`、`movmd03.mix`。如有 UTF-16LE 编码的 `subtitle.txt` 或 `subtitlemd.txt`，也放在 `game/`。NSP 和 NRO 均不附带零售游戏资源。

```text
SD:/
├── game/
│   ├── ra2.mix
│   ├── ra2md.mix
│   ├── language.mix
│   ├── langmd.mix
│   └── 其他游戏资源
└── switch/
    └── vera20k/
        └── vera20k-client.nro   （NRO + HOME 转发器方式）
```

如果旧 `SD:/switch/vera20k/config.toml` 里设置了 `[paths] ra2_dir`，客户端优先使用那个路径。可以把它改为 `ra2_dir = "sdmc:/game"`，或备份并移开旧配置以恢复默认路径。

## 升级与 HOME 版本

- 用 **独立 NSP** 升级时，先关闭游戏，再覆盖安装新版本的 NSP，最后从 HOME 打开。游戏内的更新器只替换 SD 卡上的 NRO。
- 用 **NRO + HOME 转发器** 升级时，关闭游戏后替换 `SD:/switch/vera20k/vera20k-client.nro`，文件名保持不变。有更高版本已发布时，也可以在游戏的 VERA 选项中用「检查更新」下载 NRO，再退出重开。同版本号重新打包时，手动替换 NRO 或覆盖安装 NSP。
- **HOME 仍显示旧版本**（如 `0.0.14`）时，可以先检查两处版本。HOME 显示已安装转发器的版本，游戏内显示实际运行的 NRO 版本。升级 NRO 后，若要同步 HOME 版本，必须从相册打开刚替换的 NRO，在安装页重新安装转发器。若验证安装失败，查看 `SD:/switch/vera20k/client.last-error.txt`。也可以覆盖安装独立 NSP，让 HOME 直接使用新包的版本。升级时保留 `game/`、配置和用户存档。

NRO 内置转发器的版本与该发布包一致。安装器会核对已安装的版本，并尝试刷新 HOME 菜单的版本显示。

## 性能与频率

下图是 Switch 真机上的一次高频测试。表格取截图中的「目标频率」。

| 项目 | 目标频率 |
| --- | ---: |
| CPU | 1683 MHz |
| GPU | 768 MHz |
| 内存 | 1600 MHz |

![Switch 真机性能监控截图，目标频率为 CPU 1683 MHz、GPU 768 MHz、内存 1600 MHz](../../docs/images/switch/clock-profile.jpg)

这些是截图所用机器的测试设置。实际频率和帧率随机型、供电模式、温度及对局负载变化。游戏可以使用主机默认频率。

## 日志与存档

- 配置、日志和录像在 `SD:/switch/vera20k/`，主日志为 `logs/client.log`，启动或安装错误写入 `client.last-error.txt`。
- 正式存档保存在所选 Switch 用户的系统 SaveData。首次导入 `SD:/switch/vera20k/saves/` 下的旧 `.bin` / `.sav` 时，会保留原件和账号下已有文件。

## 操作与帧率

- 左摇杆移动指针，右摇杆平移镜头。双指拖动也可以平移地图。
- 十字键左／上／右／下依次为选择同类、部署、警戒、按住规划。
- A／B 对应鼠标左／右键，X／Y 切换出售／维修模式。按住 L 加速光标，R+A／B 分别发 Ctrl+左键／右键，右键下令需在选项中开启，R+X／Y 散开／警戒。选中单位后用 ZL+A／B／X／Y 创建编队 1／2／3／4，用 ZR+A／B／X／Y 选取。按 +／− 分别触发 Escape／F10，按 + 可跳过剧情。
- USB 键盘支持底座模式，USB 鼠标可在掌机模式使用。选中文本框时会打开系统软键盘。
- 对局默认以 30 FPS 呈现。在「选项 → 显示」开启「对局高刷新率（High Refresh Rate in Battle）」可将呈现上限调到 60 FPS。

[源码构建与开发文档](DEVELOPMENT.md)
