---
layout: default
title: "Ares 钩子故意跳过"
lang: zh-CN
---

# Ares 钩子故意跳过 <a id="ares-hooks-skipped-on-purpose"></a>

[English](../ares-skipped-hooks.md) · **简体中文** · [Deutsch](../de/ares-skipped-hooks.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


这些 Ares 3.0 钩子故意没有 Rust 端口。每一项要么与 VERA20K 已有的功能相当，要么在引擎中没有对应的功能。链因自身原因而跳过的钩子列在该链的文档中，而不是此处。

## ExtData 生命周期（等效） <a id="extdata-lifecycle-equivalent"></a>

在其 gamemd 所有者旁边分配、释放、保存和加载 Ares ExtData 对象。 VERA20K 在类型或对象拥有的 Rust 结构中保持相同的状态，通过 serde 保存并折叠到世界哈希中，因此不需要挂钩。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x42784B` | `1000A740` | AnimTypeClass_CTOR | `Ext/AnimType/Body.cpp` |
| `0x428800` | `1000A920` | AnimTypeClass_SaveLoad_Prefix | `Ext/AnimType/Body.cpp` |
| `0x42892C` | `1000A790` | AnimTypeClass_Load_Suffix | `Ext/AnimType/Body.cpp` |
| `0x428958` | `1000A790` | AnimTypeClass_Load_Suffix | `Ext/AnimType/Body.cpp` |
| `0x428970` | `1000A920` | AnimTypeClass_SaveLoad_Prefix | `Ext/AnimType/Body.cpp` |
| `0x42898A` | `1000A960` | AnimTypeClass_Save_Suffix | `Ext/AnimType/Body.cpp` |
| `0x428EA8` | `1000A8C0` | AnimTypeClass_SDDTOR | `Ext/AnimType/Body.cpp` |
| `0x43C022` | `10013AC0` | BuildingClass_DTOR | `Ext/Building/Body.cpp` |
| `0x453E20` | `10013BA0` | BuildingClass_SaveLoad_Prefix | `Ext/Building/Body.cpp` |
| `0x45417E` | `10013B90` | BuildingClass_Load_Suffix | `Ext/Building/Body.cpp` |
| `0x454190` | `10013BA0` | BuildingClass_SaveLoad_Prefix | `Ext/Building/Body.cpp` |
| `0x454244` | `10013BE0` | BuildingClass_Save_Suffix | `Ext/Building/Body.cpp` |
| `0x45E50C` | `1000FD10` | BuildingTypeClass_CTOR | `Ext/BuildingType/Body.cpp` |
| `0x45E707` | `1000FD70` | BuildingTypeClass_DTOR | `Ext/BuildingType/Body.cpp` |
| `0x465010` | `1000FF10` | BuildingTypeClass_SaveLoad_Prefix | `Ext/BuildingType/Body.cpp` |
| `0x4652ED` | `1000FDE0` | BuildingTypeClass_Load_Suffix | `Ext/BuildingType/Body.cpp` |
| `0x465300` | `1000FF10` | BuildingTypeClass_SaveLoad_Prefix | `Ext/BuildingType/Body.cpp` |
| `0x46536A` | `1000FF50` | BuildingTypeClass_Save_Suffix | `Ext/BuildingType/Body.cpp` |
| `0x4664BA` | `10019D20` | BulletClass_CTOR | `Ext/Bullet/Body.cpp` |
| `0x4665E9` | `10019D80` | BulletClass_DTOR | `Ext/Bullet/Body.cpp` |
| `0x46AF97` | `10019DB0` | BulletClass_Load_Suffix | `Ext/Bullet/Body.cpp` |
| `0x46AF9E` | `10019DB0` | BulletClass_Load_Suffix | `Ext/Bullet/Body.cpp` |
| `0x46AFB0` | `10019EB0` | BulletClass_SaveLoad_Prefix | `Ext/Bullet/Body.cpp` |
| `0x46AFC4` | `10019EF0` | BulletClass_Save_Suffix | `Ext/Bullet/Body.cpp` |
| `0x46BDD9` | `10019820` | BulletTypeClass_CTOR | `Ext/BulletType/Body.cpp` |
| `0x46C722` | `10019870` | BulletTypeClass_Load_Suffix | `Ext/BulletType/Body.cpp` |
| `0x46C730` | `100198E0` | BulletTypeClass_SaveLoad_Prefix | `Ext/BulletType/Body.cpp` |
| `0x46C74A` | `10019920` | BulletTypeClass_Save_Suffix | `Ext/BulletType/Body.cpp` |
| `0x46C8B6` | `100198B0` | BulletTypeClass_SDDTOR | `Ext/BulletType/Body.cpp` |
| `0x46CC03` | `1001AFB0` | CampaignClass_CTOR | `Ext/Campaign/Body.cpp` |
| `0x46CC36` | `1001B020` | CampaignClass_DTOR | `Ext/Campaign/Body.cpp` |
| `0x46CF3D` | `1001AFB0` | CampaignClass_CTOR | `Ext/Campaign/Body.cpp` |
| `0x46D0B6` | `1001B020` | CampaignClass_DTOR | `Ext/Campaign/Body.cpp` |
| `0x511635` | `1001D0A0` | HouseTypeClass_CTOR_1 | `Ext/HouseType/Body.cpp` |
| `0x511643` | `1001D0A0` | HouseTypeClass_CTOR_2 | `Ext/HouseType/Body.cpp` |
| `0x512290` | `1001D210` | HouseTypeClass_SaveLoad_Prefix | `Ext/HouseType/Body.cpp` |
| `0x51246D` | `1001D130` | HouseTypeClass_Load_Suffix | `Ext/HouseType/Body.cpp` |
| `0x512480` | `1001D210` | HouseTypeClass_SaveLoad_Prefix | `Ext/HouseType/Body.cpp` |
| `0x51255C` | `1001D250` | HouseTypeClass_Save_Suffix | `Ext/HouseType/Body.cpp` |
| `0x5127CF` | `1001D0D0` | HouseTypeClass_DTOR | `Ext/HouseType/Body.cpp` |
| `0x62FF20` | `10028E80` | ParticleSystemClass_SaveLoad_Prefix | `Ext/ParticleSystem/Body.cpp` |
| `0x630088` | `10028D70` | ParticleSystemClass_Load_Suffix | `Ext/ParticleSystem/Body.cpp` |
| `0x6300F3` | `10028EC0` | ParticleSystemClass_Save_Suffix | `Ext/ParticleSystem/Body.cpp` |
| `0x644DBB` | `10029210` | ParticleTypeClass_CTOR | `Ext/ParticleType/Body.cpp` |
| `0x645660` | `100293A0` | ParticleTypeClass_SaveLoad_Prefix | `Ext/ParticleType/Body.cpp` |
| `0x64578C` | `10029260` | ParticleTypeClass_Load_Suffix | `Ext/ParticleType/Body.cpp` |
| `0x6457A0` | `100293A0` | ParticleTypeClass_SaveLoad_Prefix | `Ext/ParticleType/Body.cpp` |
| `0x64580A` | `100293E0` | ParticleTypeClass_Save_Suffix | `Ext/ParticleType/Body.cpp` |
| `0x645A3B` | `10029340` | ParticleTypeClass_SDDTOR | `Ext/ParticleType/Body.cpp` |
| `0x667A30` | `1002B6E0` | RulesClass_DTOR | `Ext/Rules/Body.cpp` |
| `0x674730` | `1002B780` | RulesClass_SaveLoad_Prefix | `Ext/Rules/Body.cpp` |
| `0x675205` | `1002B7A0` | RulesClass_Save_Suffix | `Ext/Rules/Body.cpp` |
| `0x678841` | `1002B700` | RulesClass_Load_Suffix | `Ext/Rules/Body.cpp` |
| `0x6CE6F6` | `10034550` | SuperWeaponTypeClass_CTOR | `Ext/SWType/Body.cpp` |
| `0x6CE800` | `10034720` | SuperWeaponTypeClass_SaveLoad_Prefix | `Ext/SWType/Body.cpp` |
| `0x6CE8BE` | `100345E0` | SuperWeaponTypeClass_Load_Suffix | `Ext/SWType/Body.cpp` |
| `0x6CE8D0` | `10034720` | SuperWeaponTypeClass_SaveLoad_Prefix | `Ext/SWType/Body.cpp` |
| `0x6CE8EA` | `10034760` | SuperWeaponTypeClass_Save_Suffix | `Ext/SWType/Body.cpp` |
| `0x6CEFE0` | `100346E0` | SuperWeaponTypeClass_SDDTOR | `Ext/SWType/Body.cpp` |
| `0x6A4780` | `1002F150` | SideClass_SaveLoad_Prefix | `Ext/Side/Body.cpp` |
| `0x6A488B` | `1002F010` | SideClass_Load_Suffix | `Ext/Side/Body.cpp` |
| `0x6A48A0` | `1002F150` | SideClass_SaveLoad_Prefix | `Ext/Side/Body.cpp` |
| `0x6A48FC` | `1002F190` | SideClass_Save_Suffix | `Ext/Side/Body.cpp` |
| `0x6A499F` | `1002F110` | SideClass_SDDTOR | `Ext/Side/Body.cpp` |
| `0x71E7F8` | `100500F0` | TEventClass_CTOR | `Ext/TEvent/Body.cpp` |
| `0x71F8C0` | `10050280` | TEventClass_SaveLoad_Prefix | `Ext/TEvent/Body.cpp` |
| `0x71F92B` | `10050150` | TEventClass_Load_Suffix | `Ext/TEvent/Body.cpp` |
| `0x71F930` | `10050280` | TEventClass_SaveLoad_Prefix | `Ext/TEvent/Body.cpp` |
| `0x71FAA6` | `10050250` | TEventClass_SDDTOR | `Ext/TEvent/Body.cpp` |
| `0x70C249` | `10047030` | TechnoClass_Load_Suffix | `Ext/Techno/Body.cpp` |
| `0x70C250` | `10047110` | TechnoClass_SaveLoad_Prefix | `Ext/Techno/Body.cpp` |
| `0x70C264` | `10047150` | TechnoClass_Save_Suffix | `Ext/Techno/Body.cpp` |
| `0x711835` | `10040D50` | TechnoTypeClass_CTOR | `Ext/TechnoType/Body.cpp` |
| `0x711AE0` | `10040DB0` | TechnoTypeClass_DTOR | `Ext/TechnoType/Body.cpp` |
| `0x716DAC` | `10040E20` | TechnoTypeClass_Load_Suffix | `Ext/TechnoType/Body.cpp` |
| `0x716DC0` | `10040F20` | TechnoTypeClass_SaveLoad_Prefix | `Ext/TechnoType/Body.cpp` |
| `0x717094` | `10040F60` | TechnoTypeClass_Save_Suffix | `Ext/TechnoType/Body.cpp` |
| `0x721876` | `100509C0` | TiberiumClass_CTOR | `Ext/Tiberium/Body.cpp` |
| `0x72193A` | `100509E0` | TiberiumClass_DTOR | `Ext/Tiberium/Body.cpp` |
| `0x72208C` | `10050A30` | TiberiumClass_Load_Suffix | `Ext/Tiberium/Body.cpp` |
| `0x7220D0` | `10050B70` | TiberiumClass_SaveLoad_Prefix | `Ext/Tiberium/Body.cpp` |
| `0x75D1A9` | `10052E60` | WarheadTypeClass_CTOR | `Ext/WarheadType/Body.cpp` |
| `0x75E0C0` | `100530D0` | WarheadTypeClass_SaveLoad_Prefix | `Ext/WarheadType/Body.cpp` |
| `0x75E2AE` | `10052EF0` | WarheadTypeClass_Load_Suffix | `Ext/WarheadType/Body.cpp` |
| `0x75E2C0` | `100530D0` | WarheadTypeClass_SaveLoad_Prefix | `Ext/WarheadType/Body.cpp` |
| `0x75E39C` | `10053110` | WarheadTypeClass_Save_Suffix | `Ext/WarheadType/Body.cpp` |
| `0x75E5C8` | `10052FF0` | WarheadTypeClass_SDDTOR | `Ext/WarheadType/Body.cpp` |
| `0x771EE9` | `10055D30` | WeaponTypeClass_CTOR | `Ext/WeaponType/Body.cpp` |
| `0x772CD0` | `10055FD0` | WeaponTypeClass_SaveLoad_Prefix | `Ext/WeaponType/Body.cpp` |
| `0x772EA6` | `10055DC0` | WeaponTypeClass_Load_Suffix | `Ext/WeaponType/Body.cpp` |
| `0x772EB0` | `10055FD0` | WeaponTypeClass_SaveLoad_Prefix | `Ext/WeaponType/Body.cpp` |
| `0x772F8C` | `10055EF0` | WeaponTypeClass_Save | `Ext/WeaponType/Body.cpp` |
| `0x77311D` | `10055EC0` | WeaponTypeClass_SDDTOR | `Ext/WeaponType/Body.cpp` |

## ExtData 读取器入口点（等效） <a id="extdata-reader-entry-points-equivalent"></a>

本机读取后运行 ExtData `LoadFromINI`。 VERA20K 在其类型传递的同一点运行匹配的 `src/rules/ares_*.rs` 阅读器；他们读取的每个键都被覆盖。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x46C41C` | `10019840` | BulletTypeClass_LoadFromINI | `Ext/BulletType/Body.cpp` |
| `0x46C429` | `10019840` | BulletTypeClass_LoadFromINI | `Ext/BulletType/Body.cpp` |
| `0x46CD56` | `1001B050` | CampaignClass_LoadFromINI | `Ext/Campaign/Body.cpp` |
| `0x6CEE50` | `100345B0` | SuperWeaponTypeClass_LoadFromINI | `Ext/SWType/Body.cpp` |
| `0x75DEAF` | `10052EC0` | WarheadTypeClass_LoadFromINI | `Ext/WarheadType/Body.cpp` |

## 扩展拆卸（等效） <a id="extension-teardown-equivalent"></a>

当其离子爆炸、闪电、炸弹或波被删除时，每个对象的自由Ares状态。 Rust 所有权会随其所有者一起放弃该状态。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x53CB91` | `10053EF0` | IonBlastClass_DTOR | `Ext/WarheadType/Hooks.Ion.cpp` |
| `0x53CC0D` | `10054190` | IonBlastClass_Update_DTOR | `Ext/WarheadType/Hooks.Ion.cpp` |
| `0x4C2951` | `10056130` | EBolt_DTOR | `Ext/WeaponType/Hooks.Bolt.cpp` |
| `0x4393F2` | `100569F0` | BombClass_SDDTOR | `Ext/WeaponType/Hooks.IvanBomb.cpp` |
| `0x763226` | `10056F40` | WaveClass_DTOR | `Ext/WeaponType/Hooks.Wave.cpp` |

## 侧面保存和加载（不适用） <a id="side-save-and-load-not-applicable"></a>

在 gamemd 的保存流周围写入并跳过 Ares 的 SideExt 矢量。 VERA20K 的保存格式是它自己的。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x67D315` | `1002F8B0` | SaveGame_EarlySaveSides | `Ext/Side/Hooks.cpp` |
| `0x67E09A` | `1002F8D0` | SaveGame_LateSkipSides | `Ext/Side/Hooks.cpp` |
| `0x67E74A` | `1002F7A0` | LoadGame_EarlyLoadSides | `Ext/Side/Hooks.cpp` |
| `0x67F281` | `1002F800` | LoadGame_LateSkipSides | `Ext/Side/Hooks.cpp` |

## 保存流和标头（等效） <a id="save-stream-and-header-equivalent"></a>

Ares 在 gamemd 的保存流之后写入自己的数据，将其读回，用 mod 和 Ares 版本标记保存头，并在加载对话框中隐藏来自另一个 mod 或 Ares 版本的保存（`0x559F48` 设置该行的其他版本标志）。 VERA20K 使用游戏的处理规则将 Ares 状态保存在其自己的快照 (serde) 中，并且其负载通过固定 ARTMD 哈希和 Ares 读取方式检查（`app::persistence::resource_load`、`rules::process_owner`）拒绝另一个游戏的保存。启动挂钩和日志行仅修复日志。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x67D300` | `1006AEF0` | SaveGame_Start | `Misc/Savegame.cpp` |
| `0x67E730` | `1006AE60` | LoadGame_Start | `Misc/Savegame.cpp` |
| `0x67E42E` | `1006AED0` | 保存游戏 | `Misc/Savegame.cpp` |
| `0x67F7C8` | `1006AE50` | LoadGame_End | `Misc/Savegame.cpp` |
| `0x67D04E` | `1006AE10` | Game_Save_SavegameInformation | `Misc/Savegame.cpp` |
| `0x559F31` | `1006AE70` | LoadOptionsClass_GetFileInfo | `Misc/Savegame.cpp` |
| `0x67CEFE` | `1006ADF0` | Game_Save_FixLog | `Misc/Savegame.cpp` |

## 校验和和同步日志（不适用） <a id="checksums-and-sync-logs-not-applicable"></a>

Ares 取代了 gamemd 的 Checksummer 加法器，在网络游戏启动时记录 INI 校验和，并在不同步时写入自己的同步日志。 VERA20K 在对等体之间比较其自己的世界哈希和规则摘要，并且从不使用 gamemd 的校验和。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x4A1C10` | `1005F550` | Checksummer_Add_BYTE | `Misc/Checksum.cpp` |
| `0x4A1CA0` | `1005F600` | Checksummer_Add_bool | `Misc/Checksum.cpp` |
| `0x4A1D30` | `1005F5E0` | Checksummer_Add_WORD | `Misc/Checksum.cpp` |
| `0x4A1D50` | `1005F5C0` | Checksummer_Add_DWORD | `Misc/Checksum.cpp` |
| `0x4A1D70` | `1005F660` | Checksummer_Add_float | `Misc/Checksum.cpp` |
| `0x4A1D90` | `1005F640` | Checksummer_Add_double | `Misc/Checksum.cpp` |
| `0x52E9AA` | `1005F680` | Frontend_WndProc_Checksum | `Misc/Checksum.cpp` |
| `0x6516F0` | `1005F720` | Multiplay_LogToSync_MPDEBUG | `Misc/Checksum.cpp` |

## 可执行启动、CD 和命令行（不适用） <a id="executable-start-cd-and-command-line-not-applicable"></a>

Ares 的启动和退出挂钩、其命令行开关（`-LOG`、`-CD`、`-NOLOGO`、`-STRICT`、`-AI-CONTROL`、`-LOG-CSF`、`-AFFINITY:`）、CD 文件查找和 `Ares.ini` `DirectX.Force` 设置。 VERA20K有自己的启动器，不读取CD并使用wgpu绘制。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x47AE36` | `10003B00` | CDFileClass_SetFileName | `Ares.cpp` |
| `0x47B026` | `10003B90` | 文件查找打开 | `Ares.cpp` |
| `0x52C5E0` | `10003AE0` | Ares_NoLogo | `Ares.cpp` |
| `0x52F639` | `10003C90` | YR_CmdLineParse | `Ares.cpp` |
| `0x7CD810` | `10003B40` | 执行运行 | `Ares.cpp` |
| `0x7CD8EF` | `10003B60` | 执行终止 | `Ares.cpp` |
| `0x6BC0CD` | `10005820` | 加载RA2MD | `Ares.GlobalControls.cpp` |

## 复制保护（同等） <a id="copy-protection-equivalent"></a>

Ares 回答 CD 和启动器检查已通过，并跳过了炸毁玩家基地的复制保护检查（`0x55CFDF` -> `0x55D059`）。 VERA20K 没有这些检查，因此它的播放方式与 Ares 相同。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x479110` | `1005F7F0` | CD_NeverAsk | `Misc/CopyProtection.cpp` |
| `0x49F5C0` | `1005F820` | CopyProtection_IsLauncherRunning | `Misc/CopyProtection.cpp` |
| `0x49F620` | `1005F830` | CopyProtection_NotifyLauncher | `Misc/CopyProtection.cpp` |
| `0x49F7A0` | `1005F810` | CopyProtection_CheckProtectedData | `Misc/CopyProtection.cpp` |
| `0x55CFDF` | `1005F7A0` | 吹爆我 | `Misc/CopyProtection.cpp` |

## 调试日志和崩溃报告（不适用） <a id="debug-log-and-crash-reports-not-applicable"></a>

Ares 的日志文件、异常对话框和处理程序，以及它提供的不同步报告（而不是重新连接错误）。 VERA20K 保留自己的日志、崩溃报告和异步处理。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x4068E0` | `100620D0` | Debug_Log | `Misc/Debug.cpp` |
| `0x4A4AC0` | `100620D0` | Debug_Log | `Misc/Debug.cpp` |
| `0x4C850B` | `10062120` | Exception_Dialog | `Misc/Debug.cpp` |
| `0x534A4D` | `10062140` | Theater_Init_ResetLogStatus | `Misc/Debug.cpp` |
| `0x687C56` | `10062130` | INIClass_ReadScenario_ResetLogStatus | `Misc/Debug.cpp` |
| `0x4C8FE0` | `100641A0` | Exception_Handler | `Misc/Exception.cpp` |
| `0x64CCBF` | `1006A280` | DoList_ReplaceReconMessage | `Misc/Network.cpp` |

## 保存指针混合（不适用） <a id="save-pointer-swizzling-not-applicable"></a>

Ares 替代了 gamemd 加载后的指针修复。 VERA20K 的保存保存的是 ID，而不是指针，因此不会混淆任何内容。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x6CF240` | `1006C5B0` | SwizzleManagerClass_Swizzle | `Misc/Swizzle.cpp` |
| `0x6CF2C0` | `1006C540` | SwizzleManagerClass_Here_I_Am | `Misc/Swizzle.cpp` |
| `0x6CF350` | `1006C440` | SwizzleManagerClass_ConvertNodes | `Misc/Swizzle.cpp` |

## Win32 前端（不适用） <a id="win32-front-end-not-applicable"></a>

主菜单、单人播放器和电影对话框按钮、uimd.ini 的所有者绘制控件颜色、对话框资源和副文本、电影列表和版本文本。 VERA20K 绘制自己的前端，并且没有这些 gamemd 对话框。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x52D713` | `10065DB0` | SinglePlayer_hDlg_SkirmishButtonClick | `Misc/Interface.Buttons.cpp` |
| `0x52D724` | `10065D80` | SinglePlayer_hDlg_CampaignButtonClick | `Misc/Interface.Buttons.cpp` |
| `0x52D7ED` | `10065D20` | MoviesAndCredits_hDlg_SneakPeeksButtonClick | `Misc/Interface.Buttons.cpp` |
| `0x52D7FB` | `10065CF0` | MoviesAndCredits_hDlg_PlayMoviesButtonClick | `Misc/Interface.Buttons.cpp` |
| `0x52D809` | `10065D50` | MoviesAndCredits_hDlg_ViewCreditsButtonClick | `Misc/Interface.Buttons.cpp` |
| `0x52DDBA` | `10065BD0` | Frontend_WndProc_MessageBox | `Misc/Interface.Buttons.cpp` |
| `0x52E446` | `10065BA0` | Frontend_WndProc_JustAfterAction | `Misc/Interface.Buttons.cpp` |
| `0x532051` | `10065C60` | Main_hDlg_NetworkButtonClick | `Misc/Interface.Buttons.cpp` |
| `0x53208D` | `10065C90` | Main_hDlg_SinglePlayerButtonClick | `Misc/Interface.Buttons.cpp` |
| `0x5320AE` | `10065C30` | Main_hDlg_MoviesAndCreditsButtonClick | `Misc/Interface.Buttons.cpp` |
| `0x5320C2` | `10065CC0` | Main_hDlg_WWOnlineButtonClick | `Misc/Interface.Buttons.cpp` |
| `0x60DDA6` | `10067480` | Handle_Combobox_Dropdown_Messages_SelectionA | `Misc/Interface.UIColors.cpp` |
| `0x60DDB6` | `100674A0` | Handle_Combobox_Dropdown_Messages_SelectionB | `Misc/Interface.UIColors.cpp` |
| `0x60FAD7` | `10067680` | Ownerdraw_PostProcessColors | `Misc/Interface.UIColors.cpp` |
| `0x612DA9` | `10067400` | Handle_Button_Messages_Color | `Misc/Interface.UIColors.cpp` |
| `0x614FF2` | `100675C0` | Handle_NewEdit_Messages_Color | `Misc/Interface.UIColors.cpp` |
| `0x615AB7` | `10067660` | Handle_Static_Messages_Disabled | `Misc/Interface.UIColors.cpp` |
| `0x615DF7` | `10067640` | Handle_Static_Messages_Color | `Misc/Interface.UIColors.cpp` |
| `0x61664C` | `10067440` | Handle_Checkbox_Messages_Color | `Misc/Interface.UIColors.cpp` |
| `0x616655` | `10067460` | Handle_Checkbox_Messages_Disabled | `Misc/Interface.UIColors.cpp` |
| `0x616AF0` | `100675E0` | Handle_RadioButton_Messages_Color | `Misc/Interface.UIColors.cpp` |
| `0x617A2B` | `100674C0` | Handle_Combobox_Messages_Color | `Misc/Interface.UIColors.cpp` |
| `0x617A57` | `100674E0` | Handle_Combobox_Messages_Disabled | `Misc/Interface.UIColors.cpp` |
| `0x619270` | `10067580` | Handle_Listbox_Messages_SelectionA | `Misc/Interface.UIColors.cpp` |
| `0x619288` | `100675A0` | Handle_Listbox_Messages_SelectionB | `Misc/Interface.UIColors.cpp` |
| `0x6198D3` | `10067540` | Handle_Listbox_Messages_DisabledA | `Misc/Interface.UIColors.cpp` |
| `0x619A4F` | `10067520` | Handle_Listbox_Messages_Color | `Misc/Interface.UIColors.cpp` |
| `0x619A5F` | `10067560` | Handle_Listbox_Messages_DisabledB | `Misc/Interface.UIColors.cpp` |
| `0x61E2A5` | `10067600` | Handle_Slider_Messages_Color | `Misc/Interface.UIColors.cpp` |
| `0x61E8A0` | `10067500` | Handle_GroupBox_Messages_Color | `Misc/Interface.UIColors.cpp` |
| `0x52C939` | `1006A0B0` | InitGame_MoviesList | `Misc/MoviesList.cpp` |
| `0x5FAFFB` | `1006A0C0` | Options_SaveToINI_MoviesList | `Misc/MoviesList.cpp` |
| `0x52CA37` | `1006B310` | InitGame_Delay | `Misc/Status.cpp` |
| `0x531413` | `1006B140` | Game_Start | `Misc/Status.cpp` |
| `0x532017` | `1006B0D0` | DlgProc_MainMenu_Version | `Misc/Status.cpp` |
| `0x74FAE0` | `1006B2D0` | 获取模块内部版本 | `Misc/Status.cpp` |
| `0x74FDC0` | `1006B2F0` | 获取模块版本 | `Misc/Status.cpp` |
| `0x4A3B4B` | `10075E70` | 获取资源 | `UI/Dialogs.cpp` |
| `0x60411B` | `10075EC0` | Game_DialogFunc_Subtext_Load | `UI/Dialogs.cpp` |
| `0x604136` | `10075F30` | Game_DialogFunc_Subtext_Propagate | `UI/Dialogs.cpp` |

## DirectDraw 曲面（不适用） <a id="directdraw-surfaces-not-applicable"></a>

表面创建、VRAM 和 WOL 分辨率检查以及位块传输缓冲区。 VERA20K 通过自己的 GPU 路径进行渲染。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x437CCC` | `1006BB70` | BSurface_DrawSHPFrame1_Buffer | `Misc/Surfaces.cpp` |
| `0x4BA61B` | `1006BBD0` | DSurface_CTOR_SkipVRAM | `Misc/Surfaces.cpp` |
| `0x78997B` | `1006C000` | sub_789960_RemoveWOLResolutionCheck | `Misc/Surfaces.cpp` |
| `0x7C89D4` | `1006BBE0` | DirectDraw创建 | `Misc/Surfaces.cpp` |

## Dropship装载（不适用） <a id="dropship-loadout-not-applicable"></a>

泰伯利亚之日的运输船装载屏幕；没有 YR 场景可以打开它。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x4B9A52` | `10006EF0` | DropshipLoadout_PrintArmor | `Enum/ArmorTypes.cpp` |
| `0x4B769B` | `1002CCA0` | ScenarioClass_GenerateDropshipLoadout | `Ext/Rules/Hooks.Dropships.cpp` |
| `0x4B93BD` | `1002CCC0` | ScenarioClass_GenerateDropshipLoadout_FreeAnims | `Ext/Rules/Hooks.Dropships.cpp` |
| `0x4B99A2` | `1002CA30` | DropshipLoadout_WriteUnit | `Ext/Rules/Hooks.Dropships.cpp` |

## EVA声表拆解（等效） <a id="eva-voice-table-teardown-equivalent"></a>

出口处免费赠送Ares额外的EVA语音台； VERA20K 的 EVA 表拥有 Rust 值。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x7531CF` | `100638D0` | VoxClass_DeleteAll | `Misc/EVAVoices.cpp` |
