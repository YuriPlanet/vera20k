---
layout: default
title: "存档压缩"
lang: zh-CN
---

# 存档压缩

[English](../en/save-compression.md) | [简体中文](save-compression.md)

VERA 功能；原版游戏写入的是未压缩存档。默认关闭。

在选项文件（`VERA.INI`）中设置：

```ini
[VERA]
SaveCompression=yes   ; 默认 no
```

新写入的存档保持文件头不压缩——读取页直接从文件读取该文件头——其余快照用 zlib（DEFLATE 级别 1）压缩。一个 50 MB 的存档可在不到一秒内压缩到约 3.3 MB。

- 关闭该选项时写入的存档与以前逐字节相同。
- 旧版本生成的存档，以及其他玩家的未压缩存档，无论是否开启该选项都能读取。
- 关闭该选项后，之后写入的存档恢复为未压缩；已有的压缩存档不会被重写。
