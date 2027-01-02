# Phobos 步兵与载具扩展

本页列出本批移植的 Phobos 步兵与载具键。经 `phobos_read` 读取的键在未启用
Phobos 时保持关闭。

## 步兵

- `Slaved.OwnerWhenMasterKilled=`（`suicide`、`master`、`killer`、`neutral`，默认
  `killer`）决定主人死亡后奴隶的去向。`suicide` 通过忽略防御的 C4 弹头路径杀死
  奴隶；`master` 保留原所属；`neutral` 归中立所属（不存在时回退原逻辑）；
  `killer` 保持原生击杀者/回退逻辑。
- `SlavesFreeSound=` 为该类型的奴隶指定独立的解放音效；`none` 表示静音，未设时
  回退 `[AudioVisual] SlavesFreeSound=`。
- `NotHuman.RandomDeathSequence=`（可空，未设回退 `[General]`，全局默认
  `false`）让 `NotHuman=yes` 的死亡在 Die1..Die5 中经场景 RNG 随机选择。
- `OnlyUseLandSequences=` 位于 ART 的 Image 段。为真，或未设且
  `[General] OnlyUseLandSequences=true` 时，水中动作保留陆地动作序列，跳过全部
  水中重映射（包括 `SecondaryFireSequenceLandOnly`）。
- `PronePrimaryFireFLH=`、`ProneSecondaryFireFLH=`、
  `DeployedPrimaryFireFLH=`、`DeployedSecondaryFireFLH=` 覆盖匍匐与部署状态的
  开火坐标。`GetBurstFLH` 优先读取 `Prone`/`Deployed` 的 Burst 表；状态表即使
  没有条目也会取代普通 `Burst.FLH` 表，缺条目时依次回退状态简单 FLH 与武器
  FLH。多武器/多炮塔步兵使用 `ProneWeapon%dFLH.BurstN` 与
  `DeployedWeapon%dFLH.BurstN`，其余步兵使用 `PronePrimaryFireFLH.BurstN` 等
  主/副武器键；`Elite` 前缀保留精英表。Burst 表按 `Burst0`、`Burst1`… 连续
  读取，遇到基础与精英键都缺失的索引即停止；仅写精英键时对应基础槽位为零坐标。
- `Convert.Deploy=` / `Convert.Undeploy=` 让部署者在 Deploy/Undeploy 动作序列
  完成后变形。`Deployer=yes` 且拥有 `Convert.Deploy=`、但 Deploy 序列为空时，
  Mission_Unload 会立即变形并结束任务。

## 载具

- `AmphibiousEnter=` / `AmphibiousUnload=`（类型优先，回退 `[General]`，默认
  `false`）允许单位在水面进入或离开运输载具。启用 `AmphibiousUnload` 时，
  卸载按当前运输格地形对首位乘客 `SpeedType` 的地面代价判断；乘客无法通过
  当前格时，载具按该乘客的 `SpeedType` 与 `MovementZone` 寻找可通行格，并对
  每位剩余乘客重新判断。寻岸失败时走无法卸载分支，不再写入空坐标。
- `Ammo.AutoDeployMinimumAmount=`、`Ammo.AutoDeployMaximumAmount=`、
  `Ammo.DeployUnlockMinimumAmount=`、`Ammo.DeployUnlockMaximumAmount=`
  （默认 `-1` 禁用）按剩余弹药限制自动部署与部署准入；单位 AI 据此排入或
  取消 `Unload`，取消空中简单部署载具的着陆时会把 Jumpjet 恢复为升空状态。
- `Ammo.AddOnDeploy=` 继续沿用现有简单部署的弹药增减。
- `Image.ConditionYellow=` / `Image.ConditionRed=` 与
  `WaterImage.ConditionYellow=` / `WaterImage.ConditionRed=` 指定受损与水中
  受损时使用的类型名。只接受已注册的载具类型，且本地玩家必须清楚看到真实
  单位才会切换；SHP 目标没有已加载图像时保留原图。
- `JumpjetTilt=` 及 `JumpjetTilt.ForwardAccelFactor=`、
  `JumpjetTilt.ForwardSpeedFactor=`、`JumpjetTilt.SidewaysRotationFactor=`、
  `JumpjetTilt.SidewaysSpeedFactor=` 未设时回退 `[AudioVisual]`（默认关闭，
  系数 `1.0`）。启用后，存活、未被其他运动器控制（如磁电吸引/超时空）且原生
  倾斜角小于 `0.005` 的空中 Jumpjet VXL 载具在速度大于 0 时按速度与加速度
  计算前倾、按转向差计算侧倾，叠加原生倾斜角后经 `DirStruct` 量化到 7 位朝向，
  再依次绕 X/Y 轴旋转绘制矩阵；原生倾斜角达到阈值时沿用原生倾斜矩阵。阴影按
  Phobos `Hooks.MatrixOp.cpp` 的阴影分支使用未量化的原始计算角度，只有任一
  角度绝对值达到 `0.005` 时才依次绕 X/Y 轴旋转阴影矩阵，并按该角度重建含
  车身遮罩与高清覆盖的阴影模板；低于阈值时保留未旋转的静态阴影。
- `TurretResponse=` 决定载具失去目标后炮塔是否复位。未设时沿用 Phobos
  `FootExt::CannotMove` 判定：`Speed=0`、驾驶员死亡或 `MovementRestrictedTo`
  不符时不复位；被 `LocomotorSource` 举起、以及非 Jumpjet 单位位于 `Tunnel`
  地形时允许复位，水面/海滩桥面按 `Road` 比较；设为 `true` 可覆盖判定使其
  复位，`false` 则始终不复位。
- `FireUp=`、`FireUp.ResetInRetarget=`（ART，默认 `-1`、`true`）为无炮塔 SHP
  载具控制开火动作：开火前启动原生开火帧计数并等待动画到达 `FireUp` 帧再发射；
  非 `OpportunityFire` 单位移动中取消开火动作；指定非空目标时，若开启
  `FireUp.ResetInRetarget`，或新目标超出所选武器射程，则取消动画；目标清空
  本身不会取消。该重置检查适用于所有无炮塔单位，不要求设置 `FireUp=`。
- `Deploy.SkipPassengerUnload=`、`Deploy.NoPassenger=`、`Deploy.NoTiberium=`
  允许搭载乘客的部署型载具跳过乘客卸载执行部署动作；`Deploy.NoPassenger` 仅在
  空载且处理器状态为 0 时跳过；`Deploy.NoTiberium` 阻止载有矿石的矿车部署：
  `Mission_Unload` 对已有无线电联系、正在倒矿或载矿且启用该键的矿车/采石车
  优先留在矿车分支，不再落入部署/乘客分支，空载时可正常部署。
- `HoverDrownable=`（类型优先，回退 `[General]`，默认 `true`）决定悬浮单位在
  水面瘫痪后是否沉没。
- `DefaultMirageDisguises=` 替换该载具的幻影伪装池，未设时使用 `[General]`。
  未知地形名会在场景随机抽取前被丢弃；有效地形为空时不换伪装且不消耗 RNG。
- `ExtraTurretCount=`、`ExtraTurretOffsetN=`、`BurstPerTurret=` 用于多炮塔开火
  几何与表现。每个附加炮塔与炮管槽都有独立的后坐分量
  （`Ext/Unit/Body.cpp:423-460`）：每发按 `BurstPerTurret` 选择炮塔分量，按
  连发序号对 `(ExtraBarrelCount+1)*(ExtraTurretCount+1)` 取模选择炮管分量，
  选中的原生或附加分量先将行程归零再启动。附加后坐仅属表现层，不写入存档；
  在开火途中存档再读档，附加分量会从静止状态继续。标准 VXL 绘制按各附加炮塔
  偏移（缺省 `(0,0,0)`）绘制炮塔副本，按高度、投影屏幕 Y、屏幕 X 排序；
  多根炮管按 `BarrelOffset`/`ExtraBarrelOffsetN` 在炮塔坐标系中侧移，遵循
  `BarrelOverTurret` 的遮挡顺序，并在自身炮管后坐之外继承所属炮塔的后坐位移。
  `Model=` GLB 单位通过 `ModelUnitCopy` 绘制同样的炮塔/炮管副本，支持分组偏移、
  独立后坐与炮管顺序；这些副本还会一并压平进模型阴影遮罩，与基础部件一起投射
  阴影。
  HD 体素图片的炮塔/炮管合并图会按各附加炮塔偏移重复绘制，支持
  `ExtraTurretCount=` 与 `BurstPerTurret=` 对应的多炮塔外观；若 HD 资源包同时
  提供独立的炮塔与炮管图片，则 `ExtraBarrelCount=`、`BarrelOffset=`、
  `BarrelOverTurret=` 的炮管布局、排序与独立后坐在 HD 下也按 VXL 路径绘制。
  只有合并图时，带炮管拆分键的单位仍回退到 VXL 或 `Model=` 绘制路径。

## 武器

- 武器键 `Burst.Delays=` 与 `Burst.FireWithinSequence=`（仅 Phobos）：
  `Burst.Delays` 按连发序号给出连发间隔（第 0 发无间隔，越界沿用末项，条目
  缺失时按原生随机 3..5 帧，索引大于 0 的间隔至少 1 帧），用于连发中的
  `GetROF` 与开火帧累计；`Burst.FireWithinSequence` 让无炮塔 SHP 单位的
  `FireUp` 开火帧按累计连发间隔后移，若下一发的预计帧超出开火动作总帧数则
  本次射击后强制完整重装并清零连发序号。
- 有炮塔 SHP 载具的独立 `<Image>tur.shp` 炮塔文件会在图集中最多加载 64 帧：
  0..31 为 32 向炮塔帧，存在时 32..63 为对应的 32 帧阴影。只有 64 帧文件才
  绘制独立炮塔阴影；32 帧文件不绘制额外炮塔阴影，也不会把炮塔帧当作阴影。
  文件缺失时回退车体 SHP 内的炮塔区段。
