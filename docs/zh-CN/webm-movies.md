---
layout: default
title: "WebM 和 MP4 影片"
lang: zh-CN
---

# WebM 和 MP4 影片

*本页由机器翻译；术语、代码与路径保持原样，歧义以英文原文为准。*

对于名为 `NAME.BIK` 的全屏影片（片头、战役简报、预告）或雷达影片，
VERA 按以下顺序尝试播放。

1. 原生版本先尝试 `NAME.webm`（AV1 视频，可选 Opus 音频）。
2. 安装了 FFmpeg 的 Windows、macOS 和 Linux 版本接着尝试
   `NAME.mp4`（H.264 视频，可选 AAC 音频）。
3. 所有平台（包括浏览器）都可以播放 `NAME.BIK`。

## 命名与查找

将替代文件直接放入游戏目录、模组目录或已挂载的 MIX 归档。文件名不区分大小写。
若文件缺失、无法解析或第一帧无法解码，VERA 会尝试下一种格式。
所有格式都无法播放时会跳过该影片。仅使用原版文件时，播放方式不变。

保留原片的帧率和帧数，以便字幕按帧号同步。两种格式都沿用 Bink 的帧时钟，
支持跳过和循环。音频以 48 kHz 解码，最多领先画面 750 ms。

主菜单仍需 `ra2ts_l.bik` 或 `ra2ts_s.bik`。开启高清美术时，资源包可以通过
`interface/<hash>.webm` 或 `interface/<hash>.mp4` 提供
[无声高清版本](../en/hd-art.md#hd-interface)。

## WebM

使用一条 8-bit 4:2:0 的 `V_AV1` 视频轨，需包含帧时长。可选一条单声道或立体声
`A_OPUS` 音轨。数据块必须是非交织（unlaced），与 `ffmpeg -f webm`
写出的一致。原版 Bink 影片共 1,056 MB，转成 WebM 后为 270 MB。

AV1 由 `rav1d` 解码，它是 dav1d 的 Rust 移植，构建时不启用汇编。
在单核 Apple M 系列上对 800×600 影片约 150 帧/秒（原版影片以 15 帧/秒播放）。

```sh
ffmpeg -i A00_F00E.bik -map 0:v:0 -map '0:a:0?' -c:v libsvtav1 -preset 4 -crf 30 \
  -pix_fmt yuv420p -fps_mode passthrough -c:a libopus -b:a 96k -f webm A00_F00E.webm
```

## MP4

将支持 [fd 协议](https://ffmpeg.org/ffmpeg-protocols.html#fd) 的 `ffmpeg`
和 `ffprobe` 安装到同一目录，将其绝对路径加入游戏的 `PATH`。
VERA 跳过当前工作目录和相对路径。游戏会将压缩的 MP4 写入临时文件，
再用支持随机访问的文件描述符读取，因此索引可位于文件开头或结尾。

使用一条 8-bit 4:2:0 的 H.264 视频轨，宽高均为偶数，最大 4096×2160，
恒定帧率为每秒 1–120 帧，文件需记录帧数，且时长必须与帧数一致。支持 B 帧。
可选一条单声道或立体声 AAC 音轨，此时视频起始时间必须为零。
每部影片最长一小时，最大 512 MiB。高清界面文件另有 64 MiB 的限制。

```sh
ffmpeg -i A00_F00E.bik -map 0:v:0 -map '0:a:0?' -c:v libx264 -preset medium -crf 20 \
  -pix_fmt yuv420p -fps_mode passthrough -vf scale=out_range=tv -color_range tv \
  -c:a aac -ar 48000 -b:a 128k -movflags +faststart A00_F00E.mp4
```

VERA 使用 `-hwaccel auto` 请求硬件解码。若设备、驱动或视频规格不支持硬件加速，
FFmpeg 可改用 CPU。若首帧解码失败，VERA 会尝试软件解码，再失败则回退到 Bink。

## 转换归档

尤里的复仇和红色警戒 2 会在不同归档中保存同名但内容不同的影片。
例如 `movmd03.mix` 和 `MOVIES02.MIX` 中的 `S01_F00E.BIK` 就不同。
请在仓库根目录运行转换工具，使用独立的输出目录以保留这种区分。

```sh
python3 -m tools.movies_webm --game-dir /path/to/game --out /path/to/output --format mp4
```

省略 `--format mp4` 时默认输出 WebM。工具会重建找到的影片归档
（`movmd03.mix`、`MOVIES01.MIX` 和 `MOVIES02.MIX`），替换能识别名称的
Bink 条目并核对视频帧数。安装转换后的归档前请备份原件。只保留转换后的归档时，
浏览器和不支持所选格式的平台将没有可回退的 Bink 影片。

## 联机

文件名为 ASCII 的散装影片（`.webm`、`.mp4`、`.bik`）不参与
[模组比较](modding.md)。MIX 归档仍须一致。
