---
layout: default
title: "WebM 影片"
lang: zh-CN
---

# WebM 影片

*本页由机器翻译；术语、代码与路径保持原样，歧义以英文原文为准。*

VERA 可以用 WebM 文件（AV1 视频、Opus 音频）替代同名的 Bink 影片。gamemd 只
播放 Bink。整合包借此大幅缩小影片：原版影片归档共 1,056 MB 的 Bink，转成 WebM
后为 270 MB。

原版游戏没有 `.webm` 文件，因此使用原版数据时不会有任何变化。

## 命名与查找

`NAME.BIK` 的替代文件是 `NAME.webm`，查找位置与游戏查找其他文件相同：游戏目录
或模组目录中的散文件，或游戏挂载的任意 MIX 归档内。名称不区分大小写。先查找
替代文件；若缺失、无法解析，或第一帧画面无法解码（例如不是 8-bit 4:2:0 的
AV1），则播放 Bink 文件；若同名 Bink 也不存在，则跳过该影片。这覆盖全屏影片
（片头、战役简报、预告）和雷达影片。主菜单循环播放的
`ra2ts_l.bik`/`ra2ts_s.bik` 仍只从 Bink 播放。

尤里的复仇与红色警戒 2 在相同文件名下发行不同影片（`movmd03.mix` 中的
`S01_F00E.BIK` 并非 `MOVIES02.MIX` 中的那部），游戏按版本挂载其中一组影片
归档。因此要按归档转换：`tools/movies_webm.py` 会写出 `movmd03.mix`、
`MOVIES01.MIX` 和 `MOVIES02.MIX`，条目与原版相同，只是每个 `NAME.BIK` 换成
`NAME.webm`；把它们放到原文件位置即可。

## 文件

一条 `V_AV1` 视频轨，8-bit 4:2:0，带帧时长（由 ffmpeg 写入）；可选一条单声道
或立体声 `A_OPUS` 音轨。数据块必须是非交织（unlaced），与 `ffmpeg -f webm`
写出的一致。Bink 影片原有的行为都保留：按帧号显示字幕、帧时钟、跳过、循环和
影片结束。Opus 音频以 48 kHz 解码，最多领先画面 750 ms，约等于 Bink 文件交织
音频的提前量。

```
ffmpeg -i A00_F00E.bik -map 0:v:0 -map 0:a:0 -c:v libsvtav1 -preset 4 -crf 30 \
  -pix_fmt yuv420p -fps_mode passthrough -c:a libopus -b:a 96k -f webm A00_F00E.webm
```

`python3 -m tools.movies_webm` 会对游戏目录中的每部影片执行此转换（`--game-dir`、
`--out`）；详见其 docstring。

## 解码器

AV1 由 `rav1d` 解码，它是 dav1d 的 Rust 移植，构建时不启用汇编：所有平台都是
纯 Rust，在单核 Apple M 系列上对 800x600 影片约 150 帧/秒（影片以 15 帧/秒
播放）。浏览器构建没有 AV1 解码器：它从不打开 `.webm` 文件，而是播放 Bink
影片。因此，用 `tools/movies_webm.py` 转换过、归档中以 `.webm` 取代 `.BIK`
的安装，在浏览器中不会播放任何影片。

## 联机

影片只用于表现。模组的 `.webm` 文件与 `.bik` 文件一样，不参与玩家之间的模组
比较。
