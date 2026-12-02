---
layout: default
title: "Ghidra 工作笔记"
lang: zh-CN
---

# Ghidra 工作笔记

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

[AGENTS.md](../../AGENTS.md) 定义证据与交付标准。本页记录工具行为和反复出现的解读错误；调查方法自行选择。

需要可重复的静态字节读取、反汇编、直接调用者候选和 Ghidra 旁的字段扫描时，用[共享的原生检查工具](../../tools/native_inspect.md)。它经 oracle 所有者映射所选可执行文件中由文件支撑的 PE 范围。线性扫描不建立指令边界、可达性或穷尽别名；结论中保留这些限制。

加载后的 PE 映像可能带零填充的虚拟尾部，没有原始文件字节。不要把那里读到的空串或零记成可执行字面量。例如原版 `0x889F64` 没有文件支撑：检查工具拒绝一字节读取。在该地址的生产者或运行时内容确立之前，只把它当作指针线索。用 `native_oracle.file_span` 校验字面量范围；从已加载映像读到零，不能确立可变数据的当前内容。

要只读比较反编译产物、已知调用者以及原生与 P-Code 栈帧的前后/演练结果，用 [`python -m tools.ghidra_compare`](../../tools/ghidra_compare.md)。明确给出程序和普查路径。不完整的读取不能通过；结论仍须逐指令解释，不能自动接受。

## 连接到目标程序

依赖地址之前，先发现实例，确认程序路径、二进制身份和映像基址。工具提供显式程序选择器时就用它；另一个会话可能改掉共享的当前程序。

已安装的桥接在连接后注册分析工具。`check_tools` 查的是注册表，不是端点健康：连接前的 `not_found` 不能证明某操作不受支持。连接后查看当前模式，使用延迟加载时加载所需分组，再做一次相关读取。工具名、参数和可用性以该模式为准，不要照旧命令列表。

发现结果为空，不能证明 Ghidra 已停。重启前先查进程和配置的连接；有机器本地的 `ghidra-up` 就用它。复用已分析的程序。重新导入或启用分析不是例行重连。

GhidraMCP 5.14.2 headless 会在发出标头前放弃大型 P-Code 回复。在 `0x675210`，完整导出在 Gson 序列化中耗尽 2 GB Java 堆；客户端等待时，替换的 HTTP 工作线程处于空闲。仅凭超时不能断定反编译或服务器已停。`granularity=basic` 返回完整的 248,735 个操作图，且每个操作只导出一次。在这个已安装的 Ghidra 12.1.2 路径中，两种模式都会取得新的 `HighFunction`；其 AST 解码器把每个已解码操作链接进一个块。这些块操作保留反编译的 SSA 视图。拒绝导出错误和不完整的块，并保留所有操作和变量节点宽度。这种等价只适用于未改动的解码图：经过一般编辑的 `PcodeSyntaxTree` 也可能在块外含死操作。比较工具使用块导出，仍需完整读取和原生帧检查。

该导出忽略 SSA 定义身份和块边缘。重复的 `(space, offset, size, merge_group)` 值可能描述不同的定义；不要把它们当作同一个值全局合并。分支方向还要靠原生指令和 C：在 `0x740E2B`，导出的 `INT_NOTEQUAL`/`CBRANCH` 目标相对原始 `JE` 和匹配的 C 是反的。只看谓词和目标，无法确定执行哪个分支。

原始元组也能在一条指令内复用。在 `0x6F188A`，一个地址输入与后面某个 `LOAD` 输出具有相同的唯一元组。在该指令内，每次使用前只解析此前的定义；靠后的输出不能确立该输入。除非原始指令和相连的 C 确立了入口值的角色，否则保持其不透明。

导出操作的 `seq.address` 不能证明其原生操作数角色。Ghidra 12.1.2 可能插入一个 phi 边 `COPY`，标记为前驱块的最后地址。在 `0x41028C`，原生指令读取入口栈 `+4` 处的接收器，而来自栈 `+8` 的高层 P-Code `COPY` 在 `0x410290` 播种 GUID 比较循环。按该地址给操作数分组会报告错误的帧不匹配。判定移位之前，先查原始指令和操作所属的块/操作数角色；保留原始诊断，并分别检查原生接收器和调用输入。

仓库的 `NativeFrames.code` 跳过函数入口处的内存操作数。在 `0x465380`，原始 `MOV EAX,[ESP+8]`（`8B 44 24 08`）读取一个四字节栈输入，而映射器报告该函数体没有栈操作数。分别检查 C 和高层 P-Code 中的入口指令及其输入/输出；帧图为空，不能证明它们不存在或未存活。

在已安装的 GhidraMCP 5.14.2 与 Ghidra 12.1.2 中，`clone_data_type` 可能重命名已存储的函数定义，而不是创建独立副本。处理程序调用 `source.clone(current_manager)`，再调 `setName`；`FunctionDefinitionDB` 和 `FunctionDefinitionDataType` 克隆到自己的管理器时都返回原对象。不要用这条路径派生回调类型。

## 解读证据

- 名称、签名和伪代码都是解释。影响结论的歧义，用字节/指令、接收器/参数流和实际调用者解决。附近的标签或好看的反编译不能证明身份。
- 枚举值要对照原生读取器和调度器。YRpp `8468aab5` 声明 `BehavesLike::Smoke = 0`、`Gas = 1`，但 ParticleTypeClass 的 INI 读取器在 `0x8370BC` 用 `Gas, Smoke, Fire, Spark, Railgun`，并把该表索引存到类型 `+0x314`（`0x6453D7..0x6453FF`）。ParticleClass 的调度器读取同一字段并据此分支（`0x62CE43..0x62CE54`），所以那两个头文件值会错误标识原生粒子处理程序。
- 检查指针类型：`int *p; p[0xac]` 在这个 32 位目标上寻址字节偏移 `0x2b0`。整数地址相加按字节偏移。
- 对虚调用，先确立表/子对象所有者，读取实际槽，跟踪调整接收器的 thunk，并检查调用者。查看周边指令判断边界是否可疑；编译器的生命周期管道可能看起来像游戏逻辑。
- HTTP 外部参照类型反映的是 Ghidra 的流覆盖。在 `0x70DC6A`，原始字节 `E9 11 9C 00 00` 跳转到 `0x717880`，而 `/get_xrefs_to` 报告 `UNCONDITIONAL_CALL`。从该标签推导参数存储或调用者栈效果之前，先解码原始指令；尾跳不压返回地址。
- 找到状态写入者和初始化。零填充的映像数据可能在运行时填充。确认有效的 YR 门和原版输入；仅凭继承的 TS 代码不能确立某功能适用。
- 扫描没找到指向某地址的绝对指针或直接分支，不能证明它永不运行。计算指针和间接调度不在该扫描范围内。记录扫描覆盖范围；不可达的结论需要断点或从标志到叶子的证据。
- 寄存器跟踪扫描漏掉的字段，不能证明它未被使用。检查编译器辅助函数中的索引操作数和接收器保存。`_chkstk` 在 `0x7CA650` 保存 ECX，在 `0x7CA678` 恢复；把该调用当作普通易失寄存器调用，会掩盖 `Find_Path` 在 `0x4D3936` 的接收器保存及其在 `0x4D3E98` 的索引路径缓冲区访问（`this+index*4+0x5E0`）。
- Ghidra 12.1.2 默认忽略附加在浮点比较上的 NaN 测试。移植相等判断前，先读原始 x87 状态测试：`0x5B38E5` 执行 `FCOMP`、`FNSTSW AX`，再用 `TEST AH,0x40` 测 C3；其相等分支也接纳无序操作数。反编译在 INI 类型化过程两侧都只显示相等。显示的 `NAN(...)` 是 P-Code 谓词，不是原生函数调用的证明；检查指令和高层 P-Code。
- 参数或局部变量看起来错位时（`unaff_retaddr`、`in_stack_`、把某个参数推到另一个参数的位置），拿反编译的栈偏移对照代码。对于栈变化未知的调用，反编译器假定该调用不弹出任何东西，除非汇合路径钉住了该值。这涵盖每个没有签名覆盖的虚调用或 COM 调用（[虚调用引用](#virtual-call-references)），以及对没有存储清除的函数的每个直接调用（自 2026-10-12 起，只有没有 RET 的函数才缺清除）。弹出参数的调用会让该路径余下部分偏移这些字节。`__alloca_probe`（0x7CA650）是 MSVC 的 `_chkstk`。自 2026-10-12 起它带有 Ghidra 的 `alloca_probe` 调用修复，因此反编译会对探针建模，并在每次调用处标记 `replaced with injection: alloca_probe`。CRT 字符串助手探测运行时计算的大小时，ESP 之后没有常量偏移，反编译器会警告 `Unable to track spacebase fully for stack`。仓库的 [`ghidra_compare frames`](../../tools/ghidra_compare.md#stack-frames-against-the-native-instructions) 命令把反编译器的偏移与由代码算出的 ESP 比较。给函数指针定类型不会改变弹出：反编译器只在栈分析之后应用指针的原型（`ActionDeindirect`）。有类型的槽可能得不偿失。把 Surface 的 38 个 vtable 槽定为函数定义类型后，144 次 surface 反编译中有 5 次命中 `Exceeded maximum restarts with more pending`，其余则从错误的帧取值。保留槽类型前先做比较；Surface 的槽保持 `void *` 字段，只用来给调用命名。用户 `CALL_OVERRIDE_UNCONDITIONAL` 引用加在调用上才有效：反编译随后显示带目标原型和弹出的直接调用。只在目标被证明是单个函数时添加（[虚调用引用](#virtual-call-references)）。覆盖只有作为操作数的主引用才生效。分析已传播 vtable 时，操作数已持有该 vtable 槽的主 `READ`；在旁边加的覆盖会被忽略，事后删掉 `READ` 也不会把它提升为主引用。删掉操作数上的所有引用，再单独加覆盖（`add_memory_reference` 随后报告 `is_primary: true`）。四个 Load 函数（`0x41B534`、`0x521A5A`、`0x71CEB6`、`0x74456A`）第二次 `Fetch_ID` 调用处的覆盖就挨着这种 `READ`，直到 2026-10-07 重做才生效。
- 用接口视图（`<Class>_ILocomotionView`，即从 +4 的接口指针看到的对象）定类型的方法中，`this[-1].<last view field>`（带不带 `&` 都一样）是 `this - 4`，也就是对象本身。把所有者定成 `FootClass *`、实际却是 AircraftClass 时，AircraftClass 字段会显示为 `pLinkedTo[1].<field>`，偏移超出 FootClass 的大小。
- 从栈上取得 `this` 的方法（COM 接口方法、视图方法）可能在 `this` 的槽里存入另一个值。此后反编译就把该值当作 `this`。信任后面的 `this` 之前，先查对入口栈 +4 的写入。任何栈参数都可能这样被复用：CounterClass__Load 把入口计数读进 `pStm` 的槽（0x49FC22），于是后面的 `pStm` 和循环上界就是该计数。
- 派生类析构函数若不添加清理，编译结果就是基类的代码：它自己的 vptr 存储是死代码，被丢弃，函数体只显示基类 vtable。`~DynamicVectorClass<T>` 和 `~TypeList<T>` 就是 `~VectorClass<T>` 的函数体，CounterClass 的析构函数（0x49F9D0）就是 `~VectorClass<int>` 的。按调用者销毁的对象来命名这类析构函数。
- 元素类型有析构函数时，`new[]` 把元素计数存在元素前 4 字节，调用者提供的缓冲区里也一样，因此元素指针是块 + 4。这种向量构造函数的 items 指针因此不是分配本身。
- MSVC 的 `_ftol`（`Math__ftol`，0x7C5F00）从 ST0 取输入，通过 HTTP 设置的原型无法表达这一点。其调用者显示 `Math__ftol()`，反编译器会丢掉计算输入的 x87 表达式。只在那里用到的参数看起来就像没用到：Rocket 的 FUN_006620f0 读取 `pRocketRules` +0x28（0x662100，`fimul` 在 0x66218E）。
- 有类型的栈聚合可以改变显示的基址，却不移动代码实际使用的地址。在高层 P-Code 中跟踪完整的常量指针表达式，包括成员偏移：`0x425713` 的原生 LEA 寻址入口栈 `-24`；给坐标定类型后，Ghidra 把它表示成基址 `-28` 加成员偏移 `4`。只比较第一个 `PTRSUB` 会报告错误的栈移位。把这项检查放在相连的表达式内；在另一条指令复用的唯一变量节点不能作为地址证明。
- 原生栈写入处，比较高层的 P-Code 目标。携带的来源可能与正确地址重叠，而目标却是错的：`0x4B3493` 写入入口栈 `-72`，但其较早的高层 P-Code 把 `-72` 的值复制到了 `-76`。把两者都当作候选地址，会错误地为该写入背书。给拆分的成员定类型、去掉那个来源别名后，同一个错误目标看起来就像新回归。无法表示的目标要记为检查失败，而不是从覆盖范围里删掉；匹配的来源或未变的调用次数才能证明没有目标。

跟踪生产消费者到足以确立所声称结果的程度。视觉/音频工作包括合成、活动标志、选定的资产/帧、时序和输出；加载了资产或辅助函数可用，不能证明最终结果。把地址、已验证的角色和可复现证据放在一起，如实说明不确定之处。

## 名称及其来源

记录名称/注释的遍历用[注释回放运行器](../../tools/ghidra_pass.md)。保存后检查 `pending=0` 和 `conflict=0`：非原子遍历可能在达到零挂起操作的同时跳过冲突。已有的名称和注释仍是证据线索；把它们搬过来，不能确立类布局或接收器类型。GhidraMCP 的 `get_plate_comment` 和 `set_plate_comment` 针对函数头。开关数据上的板块注释，先读 `audit_global.plate_comment`，追加到现有文本，只经 `batch_set_comments.plate_comment` 写入，再读回。不要把仅限函数的读取错误当成数据注释为空。

批量遍历会在触及的每个板块上追加一段带日期和标签的文字（数据标签的板块挂在数据地址上）。标签说明名称来源和检查了什么：

- `[2026-09-30 vtable functions]`：在原本没有函数的 RTTI vtable 目标处创建的函数；其范围是 Ghidra 从该入口开始的反汇编。
- `[2026-09-30 RTTI names]`：按槽命名的虚方法。类前缀是该槽的所有者，即 MSVC RTTI 层次中第一个在该槽存放此函数体的类。板块记下槽位（包括辅助子对象的接口 vtable）和方法名的来源：COM 接口声明、该槽的其他具名覆盖、YRpp 的虚声明顺序（长度与 RTTI vtable 相符时，仅作线索），或删除析构函数体（标志测试、`this` 上的 `operator delete` 0x7C8B3D、`RET 4`）。`vt_entry_<hex>` 表示方法未识别，并给出槽的字节偏移；`_adjustor<N>` 标记把 `this` 平移 N 后跳到实现的 thunk。接口槽名、析构槽上错误的类前缀和构造函数名都已更正，板块记录旧名。槽的方法未识别时，更正后的前缀保留旧方法名；旧名的类与该槽所有者无关时，保留旧名。旧方法名只与槽不符时，保留该名，板块记下该槽的方法；其中多数是同义词。YRpp 给同一类另一个槽的七个旧名，已对照函数体检查并更正（例如 `UnitClass__DrawExtras` 0x73CEC0，现为 `UnitClass__DrawIt`）。
- `[2026-09-30 YRpp names]`：按 YRpp 地址绑定命名的非虚函数或全局变量。板块说明函数体的 `RET` 是否与 YRpp 声明的参数相符。名字仍只是线索。已有自己名字的全局变量保留原名，板块记录 YRpp 的绑定。若 YRpp 在该槽声明了方法，后续遍历还会替换 YRpp 绑定地址上的 `vt_entry` 占位符，并跳过 YRpp 名本身就是占位符的绑定（`func_3C`、`sub_53E3C0`）。有些 YRpp 地址是错的：少数落在指令中间，有些偏几个字节。相关函数的板块会说明是哪种。

  这些遍历读取 Ares 时代的 YRpp 副本（29d74e92）。针对固定 Phobos 分叉的刷新（`reference/YRpp`，8468aab5，其段落引用了它）在分叉绑定地址上命名了 597 个函数、43 个 `vt_entry` 槽和 4 个所有者绘制窗口过程，并标注了 185 个全局变量。每个名字都通过了 `RET` 检查；带 RTTI vtable 的类的构造函数和析构函数还必须存入本类的 vtable。从函数体判断的随机样本为 40 个名字和 10 个标签：48 个相符，1 个矛盾（未应用），1 个无法判断。分叉在旧副本命名的地址上绑定了另一个名字时，保留原名，板块记录分叉的绑定。分叉重命名了取自旧顺序的 20 个槽名（槽 +0x114 为 `DrawIt`，+0x42C 为 `GetAttackCoordinates`，+0x2A8 为 `TurretFacing`），这些也已改名。槽 +0x104 是 `DrawIfVisible`：它先测可见性，再调 +0x114，因此更正了 `ObjectClass__DrawIt` 0x5F4B10 和两个按错误槽命名的覆盖。
- 触发动作：`TActionClass__Execute` 0x6DD8B0（分叉中的 `TActionClass::Execute`）按动作类型分支。分叉绑定的 131 个处理程序中，它从枚举名对应的 case 调用了 47 个。其余 84 个在静态映像扫描中没有调用、跳转或指针；仅凭这一点不能证明它们从不运行。分叉指出 Execute 内联了多数处理程序。移植某个动作时，从它的 Execute case 入手，并在那里确立活动路径。
- `[2026-09-30 destructor audit]`：旧遍历命名为 `__Constructor` 的析构函数，附带字节证据。
- `[2026-09-30 duplicate names]`：多个函数共用的名字，或并非该构造函数的函数上的 `__Constructor` 名，已按函数体更正。
  - 函数最后存入的 vtable 决定其类名。构造函数先调用基类并返回 `this`；析构函数先存入自己的 vtable，不返回值。旧遍历把所有存入 X vtable 的函数都命名为 `X__Constructor`。
  - `_NoInit` 是存档构造函数：`X__Load` 或派生的 NoInit 构造函数调用它，它弹出一个参数并设置 vtable。`AbstractClass__Constructor_VtablesOnly` 是 AbstractClass 的。
  - `_Default` 是无参构造函数。通常只有 `TClassFactory<X>__CreateInstance` 调用它。
  - `_Copy`、`_StringObj` 和 `_FromSurface` 标记其他重载；板块说明各自接收什么。
  - 函数若不是其名字所称的构造函数，且身份未证实，就退回默认的 `FUN_` 名。板块保留证据和旧名。例如 0x4CD600（`FlyLocomotionClass__Process` 0x4CCB40 每帧调用）和 0x718B70（只有 `TeleportLocomotionClass__Move_To` 调用）。
  - 仍有十一个名字属于多个函数。它们是显示目标名的 thunk、`CellClass` 与 `SuperClass` 的两个 `What_Am_I` 槽，以及两个 `VXL_Sort_Rasterize` 变体。
- `vtable__<Class>` 和 `vtable__<Class>__secondary_<offset>`（十进制偏移）标记每个带 RTTI 完整对象定位器的 vtable。已有旧标签时，旧标签保持为主，列表和反编译都显示它：`vtable_BuildingClass`、`vtable_MapClass` 及其他地图和侧边栏层，以及 Locomotor 的 `<Class>__ILocomotion_vtable`、`__IUnknown_vtable` 和 `__IPiggyback_vtable`。
- `[2026-10-04 VERA-cited names]`：Rust 代码以 `0x…` 或 `FUN_…` 地址引用、仍用默认 `FUN_` 名的函数，按其指令、调用者和接收器命名；板块给出证据和引用它的 Rust 文件。共命名 191 个函数。其中 11 个的唯一匹配是 `bink_data.rs` 中 FFmpeg 表函数体里的数字，并非引用，只按代码命名。另有 11 个匹配函数在映像中没有任何调用、跳转或存储指针；它们保留 `FUN_`，板块说明函数体做什么。扫描漏掉了不带 `0x` 的引用（如 `comparison410A40`），所以有些被引用的函数仍是 `FUN_`。Rust 代码引用的开关表也有板块，列出其 case。无接收器的函数前缀（静态初始化器和辅助函数，如 `Shell__`、`Rmg__`、`Planning__`）是模块标签，不是类声明。该遍历记录为 [`2026-10-04-vera-cited-names.json`](../../tools/ghidra_pass/passes/2026-10-04-vera-cited-names.json)，可在数据库其他副本上回放。
- `[2026-11-04 trigger-class audit]`：在 `TechnoClass__ChangeOwner` 0x7014A0、`TechnoClass__RecordKill` 0x702D40 和 `NotifyBridgeSpanCollapse` 0x575EE0 的板块上追加更正，原因是其 VERA 注记已过时（它称为未移植的代码现已移植）。记录为 [`2026-11-04-trigger-audit-notes.json`](../../tools/ghidra_pass/passes/2026-11-04-trigger-audit-notes.json)。
- `[2026-11-05 lighting audit]`：照明审计的十处改名，以及更正过时照明板块的段落。曾按核爆闪光命名的计时屏幕函数为 `ChronoScreenEffect__Start` 0x53B460、`__Update` 0x53B560 和 `__RenderDistortion` 0x53BBA0；`Init_Bulk_Data` 0x531680（曾为 `Show_Loading_Screen`）不绘制任何东西；`BulletClass__DrawVoxel` 0x46B0C0 原为 `VoxelAnim__Draw`。光罩 0x83E1AC 和 0x829C20 得到了板块。记录为 [`2026-11-05-lighting-audit.json`](../../tools/ghidra_pass/passes/2026-11-05-lighting-audit.json)。

析构函数和 COM 接口方法名取决于字节。对取自 YRpp 声明顺序的 2,356 个方法名，逐个比较函数体的 `ret N` 与 YRpp 声明的参数：没有一个显示槽位偏移，而错一个槽会让其中约 60% 的弹出字节改变。槽 +0x2F4 的两个函数体（`GetLastFlightMapCoords`，原名 `GetSomeCellStruct`）弹出一个指针：即分叉声明它们返回的 CellStruct 的隐藏返回缓冲区。从 YRpp 顺序、YRpp 地址绑定和旧覆盖中随机抽取 40 个名字，全部与函数体相符；其中 10 个是经由该槽其他覆盖判断的简单函数体。

没有日期段落的名称早于这些遍历；按它自己的板块判断，或重新推导。2026-09-30 遍历的脚本、计划和结果在 `LOCAL.md` 所列的机器本地研究文件夹中。

## 函数边界

2026-09-30 的离线遍历改变了函数范围。其板块记录检查了什么：

- `[2026-09-30 DB repair]`：与真实指令重叠的错误解码字节被清除。函数被创建或函数体被延长，板块给出新旧指令数。
- `[2026-09-30 recovered functions]`：在真实代码本没有函数处创建的函数。板块列出证据：
  - 启动或退出初始化表的条目（静态初始化器，设置全局变量的启动值）；
  - 一次调用或尾跳；
  - 作为回调存储的地址，例如主窗口过程 0x7775C0 和对话框过程；
  - 或完全没有引用。这类函数多半是死代码：移植前先证明它确实运行。
  
  有三个函数是从吞并它们的函数体中拆出来的，其中一个由 `AircraftClass__Mission_Move` 尾跳进入。

  这些函数是离线反汇编的，没有经过分析。内存操作数有引用，立即地址却没有：FUN_0072c340 中的 `mov edx, 0xB0FD20` 没有引用，而 FUN_0072c240 中的同一条指令有。2026-10-08，6,341 个恢复函数中持有映像地址的 3,931 个立即操作数里，2,011 个没有引用；另外 600 个函数的 1,267 个操作数中只有 1 个没有。因此 `get_xrefs_to` 会漏掉全局变量、字符串和回调的这些使用。要找出某个地址的每一处使用，还要在映像中搜索它的 4 个小端字节。
- `[2026-09-30 boundary repair]`：这些改动之一。
  - 提前结束的函数体被补全。
  - 一个片段被并回所属函数。
  - 一个 switch 补回了跳转表和 case 分支。
  - 跳到另一函数入口的跳转被标为尾调用。
  - 指向指令中间的引用被删除。
  - 漏掉自身指令字节的函数体补回了字节（11 个函数）。
  - `FUN_00435b70` 原本从另一条指令中间开始，在其真正起点 0x435B50 处成为 `BuildingLightClass__Destructor`。
  - 在字节从未解码或不属于任何函数处，创建了四个存储 vtable 的函数，例如 `LightConvertClass__Destructor` 0x556510。
  - 三个名为 `__Destructor` 的标量删除析构函数改名为 `__ScalarDeletingDestructor`，与 AbstractClass 析构槽（+0x20）中的其他函数一致。`X__Destructor` 命名普通析构函数。

反编译器会沿控制流越过函数体，因此补全函数体会改变列表、交叉引用和调用图，却很少改变反编译结果。反编译器无法恢复的 switch 是例外。其反编译警告 “Could not recover jumptable” 和 “Treating indirect jump as call”，并漏掉所有 case。`BuildingClass__Mission_Attack` 在添加跳转表覆盖之前一直如此。

反编译器还会把跳到另一函数入口的普通跳转内联显示为该函数的代码。现在每个这类跳转都带有流覆盖 `CALL_RETURN`，因此显示为调用。`_adjustor<N>` thunk 因此反编译为对目标的裸调用，因为目标没有原型。`this` 的平移量是 N。

约 800 条指令仍不属于任何函数。它们是看似合理、无人引用的代码，因此来自其中某处（“不属于任何函数”的读或写）的引用，在该代码被证明会运行之前不算证据。数据表里有些数字曾被当作指向代码的指针。指向函数中间的数据引用，在查清来源之前不能证明是代码指针。

能解码为代码的未解码字节，不总是漏掉的函数。有些函数以补过的 `ret` 或 `mov al,1; ret` 开头，原函数体作为永不运行的未解码字节跟在后面：例如 0x49F5C0、0x49F740、0x49F7A0 和 0x49F8B0。每个存根之后的代码到达其 `ret` 时，弹出的字节比压入的多 4 到 16 个，只有被覆盖的序言能提供这些字节。在 0x4E60EB，条件跳转被补成 `jmp`，跳过了其后的代码。

## 虚调用引用 <a id="virtual-call-references"></a>

自 2026-09-30 起，接收器类已确立的 `call [reg+disp]` 站点，带有指向 RTTI vtable 可能放入该槽的每个函数的用户定义 `COMPUTED_CALL` 引用。调用者列表、交叉引用和调用图都包含这些虚调用；反编译结果不变。18,872 个此类站点中有 6,296 个带引用。分析和所加引用列表在 `LOCAL.md` 所列的研究文件夹中。

- 接收器的类来自字节：虚方法的 `this`（其类及每个子类）、每个调用者都传入已知对象的函数的 `this`、全局对象、构造函数刚建立的对象，或函数存入的 vtable。
- 它们是可能调用的边：经基类的调用列出每个覆盖，包括该站点永远到不了的覆盖。
- 经字段、参数或容器加载的对象所做的调用没有引用。没有调用者的方法仍可能被虚调用。
- `get_bulk_function_hashes` 的哈希覆盖引用，因此当天获得引用的函数哈希会变。

自 2026-10-06 起，目标被证明是单个函数的 locomotor 调用改带用户定义 `CALL_OVERRIDE_UNCONDITIONAL` 引用（`add_memory_reference`，操作数 0），其反编译显示带正确栈弹出的直接调用：

- 经对象自身 vtable 的调用（没有 locomotor 类派生自另一个类）；
- 经所有者 vtable 中由 UnitClass、InfantryClass、AircraftClass 和 FootClass 填入同一函数的槽的调用；
- 经地图单元格 getter 返回的单元格的调用（CellClass 没有子类）。

每个函数的板块列出其覆盖；证据在同一研究文件夹。其他虚调用仍让反编译器猜测它们不弹出任何东西，除非带有 Ghidra 的每次调用签名覆盖（反编译器在栈分析之前读取它）。自 2026-10-12 起，移植会话反编译过的 281 个函数中的 2,502 个虚调用和 COM 调用带有该覆盖。每个都弹出原生代码弹出的内容：帧检查 walker 能解出的部分，或对无法逐一解出的调用（已知深度之间的两个未知调用），由虚调用映射的目标、导入、接收器类及其 RTTI 子类、IUnknown 槽或类型化指针给出，且这些都与 walker 在其能解出的调用上不矛盾。对象在 ECX 中时为 `__thiscall`，对象最后压栈（COM）时为 `__stdcall`，并尽量采用槽实现或目标的已知类型。覆盖是函数 `override` 命名空间中、`/auto_proto` 里函数定义旁的标签。GhidraMCP 的 `create_label` 只写全局标签，因此由 `analyzeHeadless` 脚本（`SetCallOverride.java`）在共享服务器停止时写入。以上都定不下来的调用，在反编译中仍不弹出任何东西，其后的栈读取可能显示为保存的寄存器（`unaff_`）。

覆盖某函数的某些调用，可能让它的其他调用失去原型。类型化函数指针（经 `IStreamVtbl` 成员的 IStream::Read）或反编译器解析为常量目标的调用，只有在反编译器重启分析时才到达其调用点，而覆盖其他调用可能删掉触发重启的东西；该调用于是又变成不弹出任何东西（2026-10-12 演练中的 BuildingClass__Load 0x453E20 和 MPGameOptions__SelectScenario 0x5E7BF0）。用反编译显示的原型覆盖这些调用，连同该函数其他已知弹出的调用一起处理。

## 类布局

自 2026 年 10 月 1 日起，这些结构体的每个字段都会根据构造函数、ReadINI、其他方法以及通过其类型指针进行读取来检查代码：

- `BuildingTypeClass`（0x1798 字节）：其基数之后的 195 个字段。 `BuildingClass` +0x520 是`BuildingTypeClass *pType`。
- `TechnoTypeClass`（0xDF8字节）：其基数之后有318个字段，因此BuildingClass反编译显示`pType->base_TechnoTypeClass.nTechLevel`。 `g_TechnoTypeClass_Array`是`TechnoTypeClass **`。
- `UnitTypeClass`（0xE78 字节）：其基数之后的 34 个字段。 `UnitClass` +0x6C4 是`UnitTypeClass *pType`，`g_UnitTypeClass_Array` 是`UnitTypeClass **`。保存单位类型（`pUndeploysInto`、`pPowersUnit`、`pUnloadingClass`、`pFreeUnit`、`pSecretUnit`）的 TechnoType 和 BuildingType 字段是 `UnitTypeClass *`。
- `InfantryTypeClass`（0xED0 字节）：其基数之后的 38 个字段。 `pSequence` 指向 `SequenceStruct`：42 个 0x24 字节的 `SubSequenceStruct` 条目，每个 DoType 一个。 `InfantryClass` +0x6C0 是`InfantryTypeClass *pType`，`g_InfantryTypeClass_Array` 是`InfantryTypeClass **`。 `pEnslaves`（TechnoType）和`pSecretInfantry`（建筑类型）是`InfantryTypeClass *`。
- `AircraftTypeClass`（0xE10 字节）：其基数之后的 11 个字段。 `AircraftClass` +0x6C4 是`AircraftTypeClass *pType`，UnitClass 使用相同的偏移量，`g_AircraftTypeClass_Array` 是`AircraftTypeClass **`。 `pAirstrikeTeamType`、`pEliteAirstrikeTeamType` 和`pSpawns`（TechnoType）是`AircraftTypeClass *`。 AircraftClass +0x6C0 持有 IFlyControl 接口，因此`AircraftClass__Is_Fighter` 等 IFlyControl 方法将类型读取为`[this+4]`。
- `TechnoClass`链，+0x0..+0x520：`AbstractClass`（0x24，新），`ObjectClass`（0xAC），`MissionClass`（0xD4），`RadioClass`（0xF0，新）和`TechnoClass`（0x520）中的224个字段，具有新成员结构，例如`FacingClass` (`PrimaryFacing` +0x388)、`StageClass`、`TransitionTimer` 和 `RecoilData`。平面结构将其旧字段保持为旧形状，因此同一个成员可以出现两次：ObjectClass 和 TechnoClass 中的 `Location_X/_Y/_Z` 整数是 RadioClass 中的 `CoordStruct`，MissionClass `nDispatchStartFrame`/`nDispatchDelayFrames` 是 TechnoClass 中的 `CDTimerClass DispatchTimer`。对象字段没有 INI 键：名称是现有名称、代码证实的 YRpp、从代码中获取的名称或 `Unknown_0xNNN`。 TechnoClass +0x2AC/+0x2B0 是`pLocomotorTarget`/`pLocomotorSource`（一次`DeployedFrom` 和`pDeployedInto`），CDTimerClass +4 是`dwClockPad`（一次`nAccumTime`；没有定时器读取它）。
- `FootClass`（0x6C0 字节）与 TechnoClass 一样从 +0 开始平坦：TechnoClass 行 +0..+0x520 被复制进去，然后是 66 个自己的字段。服务器的命名策略在副本中以 28 个旧名称为前缀（`Health` 是 `nHealth`），因此请修复两个结构中的链字段。 `UnitClass`、`InfantryClass` 和`AircraftClass` 在+0 处嵌入`FootClass base_FootClass`。更正的名称包括`NavQueue` +0x5AC（一次`EnterQueue`），攻击移动顺序+0x5C4..+0x5D1（`MegaMission`，`pMegaDestination`，`pMegaTarget`，`fHaveAttackMoveTarget`；一次`TarCom_*`），路径方向+0x5E0（一个int[24]保留为`nPathDirections` 和`aPathDirections_1`)、`cTubeIndex` +0x684、`fIsInitiated` +0x689（一次`bConvoyArrived`）、`fIsFiring` +0x68D（一次`bHasReachedDock`）和`fShouldEnterOccupiable` +0x690（一次`bIsDockingToBuilding`）。
- `BuildingClass`（0x720 字节）以同样的方式从 +0 开始平坦：TechnoClass 行 +0..+0x520，然后是 94 个自己的字段，因此链字段现在固定在 TechnoClass、FootClass 和 BuildingClass 中。驻军是`Occupants` +0x684，压倒性的步兵`Overpowerers` +0x66C，每个`DynamicVectorClass<InfantryClass *>`拼写为七名成员。其中代码与 YRpp 相矛盾：+0x6CA/+0x6CB 是 `[Structures]` 映射字段 8 和 15（`AIRebuildable`、`AIRepairable`；YRpp BeingProduced 和 ShouldRebuild），+0x6EB 为隐身生成器保留 +1 或 -1（`CloakGeneratorState`；YRpp HasCloakingData），以及 +0x53C， +0x6C9 和 +0x6DE 保留`Unknown_0xNNN`（YRpp OwnerCountryIndex、ShowRealName 和 NeedsRepairs；代码未显示这些角色）。 `PrismTargetCoords` +0x708 保存延迟射击阶段 1 的武器索引，仅保存阶段 2 的坐标。

读者须知：

- **字段名称。** 从 INI 键读取的字段带有确切的键。服务器严格的命名策略将匈牙利类型前缀放在前面：`fPowered`、`nX`、`aBuildupFile`、`pToOverlay`。命名文件的键存储在`<Key>File`中，并且从它构建的对象采用该键：`aCameoFile`和`pCameo`。
- **仍然是占位符。** `ObjectTypeClass`（0x294 字节）仅输入了`pVtable`。 `AircraftClass`（0x6D8 字节）有其 FootClass 基类和 `pType`，没有自己的字段。
- **接收器。** 自 2026 年 10 月 1 日起，`AbstractClass`、`ObjectClass`、`MissionClass`、`RadioClass`、`TechnoClass`、`FootClass`、`UnitClass`、`InfantryClass`、`AircraftClass` 和 `BuildingClass` 的方法已键入接收器。具有这些名称前缀的 1,079 个函数中有 928 个在其类命名空间中为 `__thiscall`，因此反编译会读取 `TechnoClass::TechnoClass__IronCurtain(TechnoClass *this, ...)` 和 `this->IronCurtainTimer`。每个原型都声明其 RET 弹出的堆栈字节；没有人检查过的参数是`undefined4`。标有`[receivers 2026-10-01]`的板记录了十二个校正原型，其中 FootClass和InfantryClass的两个`GetCursorForCell`，它们不带堆栈参数。现在，对 TechnoClass 和 ObjectClass `ReceiveDamage` 的每次直接调用都显示其七个参数，对 `BuildingClass__CreateAnimForSlot` 的 70 次调用显示其五个参数。这些图板还说明了为什么 151 个函数保持未类型化：
  - COM 方法（主 vtable 插槽 0–7）在堆栈 (`__stdcall`) 上采用 `this`。
  - 辅助接口的方法接收接口指针，而不是对象。 IUnknown 调整器 thunks (`_adjustor<N>`) 将其转移到堆栈上并跳转。 `What_Am_I`、`Fetch_ID` 和 `Create_ID` (+4) 以及 AircraftClass 的 IFlyControl 方法 (+0x6C0) 将其作为第一个堆栈参数。 INoticeSink 覆盖 (+8) 从 ECX 读取它，这是对象 + 8。接口名称是 YRpp 引线。
  - 蹦床尾部跳转通过 vtable，并且某些直接函数没有可用的调用者证据。有些不是方法： `BuildingClass__ReadFromINI` 0x44F820 在 ECX 中与场景 INI 一起运行。

六个没有类前缀的 vtable 方法在两次传递之外并且是非类型化的：0x4D9C60、0x4E0150、0x6FDD50、0x709A90、0x70A990 和 0x70AA60。类型类方法尚未键入，因此它们的反编译仍然显示原始偏移量。
- **签名。** 自 2026 年 10 月 1 日起，每个锁定原型都声明其 RET 弹出的堆栈字节。标记`[signatures 2026-10-01]`的板记录了27个更正的，其中`WeaponTypeClass__ReadINI`（它有一个名为`this`的堆栈参数，它返回一个布尔值）和`TechnoClass__ImbueLocomotor`（`FootClass * victim, CLSID locomotor`）。十七个不能返回的函数被标记为不返回：
  - CRT 退出：`CRT__exit`（C `exit`）、`__amsg_exit`、中止、终止、`_fptrap`、入口点和两个内部点；
  - C++ 和 COM 抛出器 `__CxxThrowException@8`、`_com_raise_error` 和 0x7DC72E；
  - `FUN_006bec50`，它以 ECX 中的代码退出，以及 `FUN_0054a8c0`，它打印然后调用它；
  - 两个代表元素比较的无限循环及其两个包装器。

`_com_issue_error` 也不能返回，但它保持未标记和未键入的状态；它的铭牌说明了原因。没有交换机表具有流所缺少的情况。 2026 年 10 月 12 日，2,742 个没有原型且 RET 同意的函数已被存储清除；那些仍然没有的没有RET。
- **堆栈地址输入。** 2026-10-01 阶段为 923 个函数分配了 ECX 输入：735 个为 `__thiscall`，188 个为 `__fastcall`，因为它们也首先读取 EDX。 `this` 是`void *`，每个原型都声明了其 RET 弹出的堆栈字节。这些签名和`[stack objects 2026-10-01]`标签记录传入存储，不建立对象身份；检查原始正文中的受指点和调用者。对于堆栈对象的情况，反编译器之前错过了传递的对象并保留了最后存储的值：COM 智能指针折叠为 NULL，并且测试它的分支消失了（FootClass__ChronoWarpTo 0x4DF7F0、SuperClass__Launch 0x6CC390）。在 ECX 中传递堆栈地址的 10,674 个调用中，有 9,407 个现在到达类型化函数。标记为 `[stack objects 2026-10-01]` 的板说明了为什么每个都采用 ECX：它首先读取它，或者将其原封不动地传递给执行此操作的函数。 80 个这样的被调用者保持无类型； stack-objects 研究文件夹（参见`LOCAL.md`）在`apply/left.json` 中给出了每个人的原因。
  - 当此类对象的地址到达类型化函数时，反编译器不再折叠该对象的 vtable，因此通过它的调用显示为槽调用：`DynamicVectorClass<MSAnim*>__SetCapacity(n + 10, 0)` 读取 `(*(code *)vt[2])(n + growth, 0)`。
  - `__alloca_probe` (0x7CA650) 的车牌显示它是 MSVC 的`_chkstk`。 FUN_005271c0 和 FUN_005271e0 的板表示它们是一个一分为二的功能。

标有 `[2026-10-01 BuildingTypeClass layout]`、`[2026-10-01 TechnoTypeClass layout]`、`[2026-10-01 UnitTypeClass layout]`、`[2026-10-01 InfantryTypeClass layout]`、`[2026-10-01 AircraftTypeClass layout]`、`[2026-10-01 TechnoClass layout]`、`[2026-10-01 FootClass layout]` 和 `[2026-10-01 BuildingClass layout]` 的板记录了 YRpp 错误的位置以及端口必须保留的原生怪癖。示例：

- AddOccupy 和RemoveOccupy 在YRpp 中交换。
- `TurretControl` 是 0x14 字节，并且没有任何东西初始化 WeaponCount。
- PitchAngle 以度为单位读取，但以弧度存储。
- 未设置的 BurstDelay 会从场景 RNG 中得出 3..5 帧延迟。
- ReadPip 不会保留缺失的 Pip：默认 1 返回为 2。
- 缺少的 EliteAirstrikeTeamType 采用在同一通道上读取的 AirstrikeTeamType。
- 带有拖车的飞机上的 SpawnDelay 为 0 错误（它划分帧计数器）。
- TechnoClass 构造函数从场景 RNG (+0x3C8) 中绘制一次，而 TechnoClass::Fire 绘制每次爆发的第一个喷射偏移量 (+0x2A0)。
- 磁控管释放仅在 vt+0x1C8() 大于 0 的 Foot 目标上设置 BeingManipulatedBy。
- 秘密实验室以抽取的数字本身作为索引来抽取奖励，因此两个实验室可以获得相同的类型（`Assign_Secret_Lab_Production` 0x68C050）。

UnitTypeClass 过程还纠正了两个错误的名称：LandType 名称转换器 0x48DFD0 和 0x48DF80，曾经命名为 `MovementZone_*`，现在是 `LandType__ToName` 和 `LandType__FromName`。 InfantryTypeClass pass发现0x522910，名为`BuildingClass__AddGarrisonOccupant`，与进入的步兵一起运行为`this`；它的铭牌上有证据。 AircraftTypeClass 传递发现 `HouseClass__CheckBuildLimit` 通过其类型参数读取 AirportBound，其中通过 AircraftClass +0x6C4 读取的扫描无法看到它；其盘有其规矩。 TechnoClass pass 重命名了 `this` 或代码与目的相矛盾的九个函数：0x4D0EF0 `FoggedObjectClass__Constructor_Building`、0x6B7D80 `SpawnManagerClass__CountLaunchingSpawns`、0x4C2BD0 `EBolt__SetOwner`、0x56DC20 `MapClass__Find_Nearby_Passable_Cell`、0x720440 `ThemeControl__Constructor` 和铁幕和空袭色调函数 0x70E380、0x70E4B0、0x70E5A0 和 0x70E920（曾经以时间、扭曲和间隙效果命名）。 FootClass pass 重命名为 0x4DFCB0 `FootClass__EnterBattleBunker`（一次 `Find_Nearest_Dock`）和 0x457CE0 `BuildingClass__CanBeOccupiedBy`（一次 `CanDock`；它测试 CanBeOccupied、Occupier 和 Assaulter，而不是对接）。 BuildingClass 通道名为 0x459840 `BuildingClass__GetSecretProduction` 和 0x68C050 `Assign_Secret_Lab_Production`，并更正了 HasTurret 0x4527D0 板（其循环遍历升级，而不是占用者）。每个板块都给出了证据。每个领域的分类账、检查和排练都在 `LOCAL.md` 中列出的研究文件夹中。阅读证实了这些事实。没有执行任何操作，因此端口将转换与原生预言机固定在一起。

## 保留发现而不污染共享分析

在授权的逆向工程过程中，通过重点标签、评论和缺失的参考来保留经过验证的身份和有用的证据。只读请求或`--no-sync-ghidra-labels`禁用这些写入； `--sync-ghidra-labels` 明确请求它们。此策略对于串行工作和委派工作是相同的。当简明的发现就足够时，不需要单独的候选人分类账。

对不确定的身份保持匿名。引用需要解码端点、操作数和引用类型；检查是否有重复项。类型、原型或边界修复属于授权的分析修复任务，可以恢复先前的定义。一旦授予该范围，就不必为每次编辑都请求许可。立即回读结构修复，包括布局/偏移和受影响的反编译。字节补丁、批量重新分析和不相关的数据库更改需要自己的任务范围。

存在数据库的多个副本。将遍历记录为[`ApplyGhidraPass.java`](../../tools/ghidra_pass.md) 的分类帐，以便其他副本可以回放它而不是重做它。

每个共享程序使用一名编写者并协调影响其他工作人员证据的更改。允许小的连贯注释批次。检查每个项目的结果，显式保存预期的程序，并在不相关的工作或移交之前读回更改。提交的分析事务不是磁盘保存。超时后，在重试之前检查实际状态；准确报告部分或未保存的工作。

静默窗口检查和冻结本地文件不会使数据库证据保持最新状态。未保存的签名、调用约定、清除或存储更改可能会使项目文件哈希值保持不变；名称/正文哈希也忽略了这些属性。备份或任何等待后，在最终预写边界处重新读取受影响的函数元数据和完整的 C/P-Code。在干预更改或批次后使该准入无效。

标签/类型更改影响分析，而不影响可执行字节。相关时检查当前分析仪设置；不要假设历史设置仍然有效，也不要在没有证据的情况下将漂移归咎于分析仪。

于 2026 年 9 月 4 日根据已安装的 GhidraMCP 5.14.2 桥（`connect_instance`、`check_tools`）和插件（`CommentService`、`ProgramScriptService.saveCurrentProgram`）检查了工具行为。没有可用于实时持久性测试的连接实例；在对抗时重复能力检查。

2026 年 9 月 30 日针对无头 GhidraMCP 5.14.2 服务器进行了检查：

- `get_plate_comment` 和 `set_plate_comment` 仅适用于函数。对于数据地址，用`audit_global` (`plate_comment`)读取板并用`batch_set_comments`写入，这会拒绝短于四个字的第一行。
- `rename_data` 拒绝没有 `g_` 前缀的全局名称； `rename_or_label` 接受每次调用`strict_mode`（`enforce`、`warn`、`off`）。
- `can_rename_at_address` 在未定义的地址处省略当前名称； `audit_global` 报告了这一情况。
- thunk 会显示其目标的名称，直到它获得自己的名称，因此重命名目标会重命名 thunk 的显示名称。在目标之前重命名 thunk。
- thunk 还获取其目标的返回值和参数，因此写入 thunk 的原型会重写目标的原型：写入 thunk 0x44B760 (`jmp 0x5B2E50`) 的原型为 MissionClass__Mission_Capture 提供了 `int` 返回值（暂存，2026 年 10 月 12 日）。输入目标，而不是它的重击声。
- `rename_function_by_address` 加上函数自己的默认名称（`FUN_` 及其地址）会将名称恢复为默认符号。它拒绝空名称。
- `create_label` 在已有标签的地址添加第二个标签；第一个仍然是主要的。 `audit_global` 仅报告主标签； `list_globals` 和`name_substring` 找到其他的。
- `set_global` 对照 `NamingConventions.java` 检查名称：在 `g_` 之后，它需要一个可识别的匈牙利语前缀（`p`、`n`、`dw`、`sz`、`ab`，...），并且服务器将前缀映射到类型时，类型必须适合。没有前缀代表结构，因此它在 2026-10-07 拒绝了`g_MouseCursorTimer`（CDTimerClass）和`g_aMouseCursors`（结构数组）。只有没有类型映射的前缀（例如`ab`）才能通过，并且它错误地描述了类型。 `apply_data_type` 输入一个全局变量并保留其标签；默认`DAT_` 标签将显示为类型和地址 (`CDTimerClass_00abf2a0`)。
- `set_global` 还会根据前缀检查类型文本。 `pp` 名称中需要`**`：`VocClass **` 通过，并且读回拼写`VocClass * *` 被拒绝。 `f` 名称需要以 `bool`、`byte` 或 `BOOL` 开头的文本，但类型解析器（如下）将裸露的 `BOOL` 转换为 1 字节 `bool`，而 `WinDef.h/BOOL` 无法通过文本检查。对于 4 字节标志，首先使用 `apply_data_type` (`WinDef.h/BOOL`) 键入全局，然后使用空 `type_name` 调用 `set_global`：然后检查读取全局已有的类型（已检查 2026-10-08）。
- `set_global` 接受另一个全局已有的名称：在 2026 年 10 月 8 日，0xB0B468 和 0xB0FA70 都是`g_pSIDE1_SHP`。在命名全局之前，使用`name_substring` 搜索`list_globals`。
- 结构类型全局内的标签在反编译中停止显示。一旦输入 g_DisplaySingleton (0x87F7E8) MouseClass，CreditsClass__AI 对 0x884B90 的写入将读取 `...base_SidebarClass.fCreditsChanged = true`，而不是该地址处的标签 `g_SidebarNeedsRedraw`（已检查 2026-10-07）。名称搜索仍然可以找到此类标签，因此在输入全局名称时，请根据其所在的字段检查每个标签。
- `find_code_gaps`记录携带相邻的函数名称；在重命名过程中比较间隙位置和大小，而不是文本。
- 较长的名称可以重新包装调用者 C，而基本 P-Code 保持不变（在 2026 年 10 月 6 日的 Ghidra 12.1.2/MCP 5.14.2 中检查：0x4144B0 对 0x4DB0D0 的调用）。对于仅重命名检查，将 C 令牌与仅承认的标识符替换进行比较。保留文字内容和运算符边界；分别比较注释、警告和 P-Code。
- 反编译器导出块注释内的板文本。内部注释（例如`/*ECX*/`或`/*bridge*/`）会提前关闭导出的注释，并且可以使完整的读者拒绝完整的函数代码。在板文本中使用普通括号。修复分隔符时保留失败的原始导出；语法修复不会建立注释的声明或通过之前的比较。
- 尽管提供了脚本路径，但在多个脚本目录中具有相同 Java 文件名的已保存副本读取器仍可以分派较旧的副本。为修改后的私有读取器提供唯一的文件名和匹配的公共类名。根据固定的读卡器源检查实际的 `SCRIPT:` 路径和输出标记；早期成功的后记脚本并不能确定最终读者是否已运行。

检查2026-10-01，结构工具：

- 以 JSON 字符串形式发送 `create_struct` 和 `recreate_struct` `fields`。在 JSON 数组中，每个偏移量作为 Gson 双精度 (`3589.0`) 到达解析器，`Integer.parseInt` 会拒绝。然后该字段会被附加，因此布局会打包。
- `create_struct` 在结构存在之前解析每个字段类型，因此指向正在创建的结构（列表链接）的字段被写入 `void *` 而不会出现错误（已检查 2026-10-08）。将其创建为`void *`，然后使用`modify_struct_field`（`new_type` 和`new_name`）重新输入。
- 当项目没有`.ghidra-mcp/conventions.json`时，默认为严格命名。它在创建时在结构字段名称上添加匈牙利类型前缀，`add_struct_field` 和`modify_struct_field`，并且每次调用`strict_mode` 不会改变这一点。结构类型、`sbyte` 和普通`pointer` 类型保留给定的名称。 `uint` 字段获取`dw`，`char *` 字段`p`: `pszFilename` 返回为`pPszFilename`。读回将 `unsigned char` 拼写为 `uchar`，将指向指针的指针拼写为 `T * *`，因此与读回相比的计划必须使用这些拼写。
- 重新输入会清除字段名称。将`new_name`传递给`modify_struct_field`； `modify_struct_field_type` 总是删除名字。
- 没有结构工具可以清除适当的字段。 `remove_struct_field` 删除该组件并将后面的每个字段向下移动（暂存副本上的 FootClass 从 0x6C0 缩小到 0x6BC 字节）。 `add_struct_field` 拒绝覆盖已定义的字段（“没有足够的未定义字节”），`modify_struct_field` 拒绝 `undefined`（“未找到新数据类型”）。仅通过填充未定义的字节并就地重新键入或重命名来更改实时布局；重新类型为较小的类型会释放尾部字节。

接收器工具，在暂存副本上检查：

- 传入的 ECX 值不会建立对象接收器。类名前缀、约定生成的 auto `this` 和 `lea ecx, [esp + ...]` 都不能证明其指针身份。在分配对象 `this` 或类命名空间之前，确认输入在原始主体中的使用及其在调用者处的生成者；区分完整对象和有偏差的接口指针。 `BuildingTypeClass__FindIndexByName` (`0x45E7B0`) 和 `BuildingTypeClass__FindOrAllocate` (`0x4653C0`) 消耗 ECX 中的名称字节，包括调用者本地文本缓冲区，并将它们与 BuildingType ID 进行比较。它们兼容的单寄存器`__fastcall`视图使`char *pName`在`ECX:4`中显式保留并使用全局命名空间。它对检查的参数存储进行建模，并且不建立原始的 C++ 静态/成员声明。
- 从不读取 ECX 的主体仍然可以是 `__thiscall` 成员。当每个调用者在调用之前加载 ECX 并且没有其他东西使用该加载时，ECX 是接收者： DisplayClass__UpdateCellLighting (0x4AE4C0) 的两个调用者都加载屏幕单例 0x87F7E8 并在调用后再次加载它，而主体直接命名该单例。它的类仍然需要其他证据（这里是它在 DisplayClass 成员中的位置）。
- `set_function_this_type` 首先需要`__thiscall` 或`__fastcall` 约定。它将函数移动到以结构命名的类命名空间中，然后 auto `this` 获取该结构。它留下了一个显式的自定义存储 `this` 及其旧类型。 `set_function_prototype`应用动态存储，所以先运行它。没有端点将函数移回全局命名空间。
- 在已安装的无头 GhidraMCP 5.14.2 中，`set_variable_storage` 在打印当前/请求的存储和手动说明后报告`success=true`；它不会改变存储。这是根据源代码进行检查的，并于 2026 年 10 月 3 日安装了字节码。在存储相关的写入之后读取`get_function_variables`并验证每个寄存器和堆栈槽。原型使用约定派生的动态存储；它无法表达每个自定义 ABI。保持不可表示的原生合约合格，而不是将其输入分配给不受支持的寄存器或发明对象接收器。
- `get_function_variables` 将存储的元数据与反编译器提示混合在一起。本地`name`、`type`和`storage`来自数据库； `is_phantom` 取决于当前反编译是否公开该本地名称，并控制 `needs_type`、`needs_rename` 和建议的类型/前缀。被调用方签名更改可以更改这些提示，同时每个存储的本地元组保持相同（在 2026 年 10 月 4 日在 5.14.2 中检查）。保留原始回复，分别比较存储的元组，并在接受提示更改之前检查更改的调用者的 C 和原生操作数流。
- `get_function_by_address`通过`getSignature()`呈现有效签名；保存的富读者和`SignatureCensus`使用`getPrototypeString(true, false)`作为正式签名。因此，自动参数和约定文本可能有所不同。对于不带参数的 DEFAULT 签名，HTTP 呈现`(void)`，而保存的阅读器可以呈现`()`。 HTTP 名称不合格；普查名称包括命名空间。于 2026 年 10 月 4 日签入 Ghidra 12.1.2/MCP 5.14.2。保留每个字面视图并将其与之前/之后的相同生产者进行比较；分别验证存储和标志。这些格式差异不会建立原生 ABI 或源声明。
- `__thiscall` 原型必须声明与函数的 RET 弹出一样多的堆栈字节。 `ret 0xC` 函数上的 `(void)` 会破坏其调用者的堆栈分析。仅声明 `this` 的自定义原型使每个直接调用者的反编译都会删除参数。
- Ghidra 将 8 字节堆栈参数（`double`、`longlong`、`undefined8`）放置在从第一个堆栈参数（条目 ESP+4、+0xC、+0x14 ...）开始计数的 8 字节边界上，而 MSVC 将其打包在下一个双字中。原生偏移量为 0 mod 8 的一个向上移动 4 个字节并移动后面的每个参数：ProgressMeterClass__SetPercent (0x643C50) 在 ESP+8 处读取其双精度值，`double` 变为 Stack[0xC]（暂存，2026 年 10 月 12 日）。输入数据库的 `double_align4` 这样的参数，这是一个包含 Ghidra 不进行 8 对齐的双精度型的结构。一位 4 mod 8 可以入住`double`。
- Ghidra的`__fastcall`将前两个4字节或更少的参数按顺序提供给ECX和EDX。接受 ECX 和堆栈参数但不接受 EDX 的函数不能写为`__fastcall`：它的第一个堆栈参数位于 EDX 中。如果没有自定义存储（请参见上面的`set_variable_storage`），请保留`__thiscall`和`void * this`，并在盘上说出ECX携带的内容（0x5BF260的电影索引，0x6AE6E0的HWND）。单独使用 ECX 并且没有堆栈参数的 `__fastcall` 就可以了。
- 低字节读取不会建立字节大小的参数。在缩小其类型之前，跟踪全字副本并稍后重用同一条目堆栈槽。团队的 `Script_Move_To_Own_Building` 将条目 ESP+8 作为字节读取 `0x6EE5C3`，然后使用该槽作为带符号的双字和打包单位对 (`0x6EE5FB..0x6EE6F3`)。 `bool` 正式使得 Ghidra 发明了一个扩大的 `_NewStep` 别名。当源声明未经证实时，保留`undefined4`存储，并限定板中传入的低字节标志。检查排练中扩大的别名以及`in_stack_` 警告。
- 按值传递的结构被复制到 ESP 下面的传出参数区域。当接收调用为非类型化时，键入构建它的复制构造函数可能会破坏调用者：在 MPCooperative__vt_entry_A8 (0x5C42D0) 中，在 0x5C4437..0x5C4441 处为非类型化虚拟调用构建的 DynamicVectorClass 副本（0x5C4449，被调用者弹出 0x28）使 5 个早期非类型化调用丢失一次参数输入了 0x5C4F30。调用覆盖和被调用者的 40 字节原型不会恢复它们，因此构造函数在键入这些调用之前一直没有原型。
- 输入被调用者可以让反编译器折叠构建在堆栈上的对象的 vtable。然后，它通过该对象解析对插槽函数的虚拟调用，并显示直接调用。如果该函数没有原型，则调用会丢失 `this` 及其参数，并且对象的字段保留之前存储的值。一旦 2026-10-08 CRT 通过输入 strtok 和 atoi，UnitClass__Read_INI (0x743270) 在 0x74355F 处调用 `DynamicVectorClass<int>__SetCapacity` (0x477E10)，不带任何参数，并将其本地向量的 Items 设为 0；输入 0x477E10 恢复通话。通过后，比较为成为直接调用的槽调用构建此类对象的调用者，并键入它们现在到达的函数。
- 锁定的 8 字节返回可以停止调用者的反编译器。 StreamPlayer__GetEndTime (0x408140) 返回 EDX:EAX (`mov eax, [ecx+0x20]; mov edx, [ecx+0x24]`)。在任何约定下键入 `ulonglong`、`longlong` 或 `undefined8`，它都会使其唯一的调用者 VoxClass__PlayNextQueued（0x752760，它用 ADC 添加一半，并将无符号总和与另一个调用的 64 位结果进行比较）失败，并显示 `Free varnode has multiple descendants` ([Varnode::addDescend](https://github.com/NationalSecurityAgency/ghidra/blob/c0f584bf229fffba61b36431f3ce30c0c3e4e682/Ghidra/Features/Decompiler/src/decompile/cpp/varnode.cc#L330-L340))。 4 字节返回显示高半部分为`extraout_EDX`。默认的 `undefined` 返回将大小留给反编译器，反编译器推断出其中的 64 位值（暂存，2026 年 10 月 12 日）。输入 64 位返回值后反编译调用者。
- 主体作为整个寄存器转发的寄存器`bool`（`mov ebx, ecx`，后来的`push ebx`）在转发时将其高字节显示为`in_register_`，例如`CONCAT31(in_register_00000005, fOfficial)` 在 ScenarioClass__Post_Map_Init (0x68692A) 中。调用者仅设置 CL，因此 `bool` 保留； PRE 评论解释了转发。 `BOOL` 会将工件移至每个调用者中。
- 对于主体是裸 RET (Stub__DebugLog 0x4068E0) 的 printf 样式接收器，`void __cdecl (char * pszFormat, ...)` 将每个调用的参数保留在其调用者的反编译中。
- 新的 `Type propagation algorithm not settling` 警告需要本地生产者和消费者检查以及工件和帧比较。 Ghidra 12.1.2 的 [seven-round guard](https://github.com/NationalSecurityAgency/ghidra/blob/c0f584bf229fffba61b36431f3ce30c0c3e4e682/Ghidra/Features/Decompiler/src/decompile/cpp/coreaction.cc#L5425-L5467) 可以在检查下一轮是否改变任何内容之前停止推理。仅删除警告后，`0x574600` 的匹配私有回放与相同的最终 P-Code 和 C 收敛；该结果仅涵盖该候选人。其他调用者反复在 8 和 12 字节之间交替推断的坐标位置。这些推断的宽度不会建立原生写入跨度：`0x4C93D0` 和 `0x565660` 各自将一个 DWORD 写入其输出缓冲区。检查每个警告函数中的实际字节偏移量、结果使用者和分支输入，并记录未解析的虚拟目标或生命周期。保持既定的本地接收者、争论和返回契约；更改它们以消除警告可以隐藏潜在的分析问题。在屏幕级遍历（2026-10-07）中，警告遵循基础链的深度。 `TabClass__RemoveCommandBarButtons`，它只通过vtable调用，用`this`类型的TabClass发出警告，其`pVtable`向下六个碱基。它反编译干净类型的 SidebarClass 或 PowerClass，并且展平基础没有帮助。键入屏幕单例 MouseClass 会向 1,082 个读者中的 9 个发出警告，但没有其他任何信息。
- `set_function_prototype` 根据函数的旧约定应用参数，然后设置新约定。 Ghidra 仅存储没有堆栈清除的函数，并从第一步开始计算它。因此，没有存储清除的函数上的 `__fastcall` 原型也会为每个寄存器参数计算 4 个字节，并且调用者在每次调用后读取堆栈那么多字节（ECX 和 EDX 为 8 个字节）。首先仅使用堆栈参数编写`__stdcall`，然后编写`__fastcall` 原型。没有端点读取清除；暂存副本的签名普查确实如此。也没有端点写入清除或调用修复程序，并且在修复程序的目标（`__alloca_probe`）之后命名函数不会安装修复程序：只有分析会安装。两者都需要 `analyzeHeadless` 脚本并停止共享服务器，调用的签名覆盖也是如此；签名研究文件夹（参见`LOCAL.md`）有`SetPurge.java`、`SetCallFixup.java` 和`SetCallOverride.java`。对于清除未知的原生调用者清理 `__cdecl` 帮助程序，请在完整 `__cdecl` 原型之前使用零参数 `__stdcall` 前奏。 2026 年 10 月 3 日，直接输入比较器 `0x52B6A0`/`0x52B720` 存储了 8，尽管它们是裸露的原生 RET；签名和参数读回看起来正确。通过普查检查存储的清除。进一步的原型写入保留了已经有效的清除，因此此前奏无法修复现有的不正确的存储值。
- `set_function_prototype` 在应用 `calling_convention` 之前提交已解析的签名。当第二步失败时，回复以 `Failed to set function prototype` 开头，但新签名仍保留在旧约定下。服务器仅提供 `__stdcall`、`__cdecl`、`__fastcall` 和 `__thiscall`，并且没有端点返回从未键入的 `unknown` 约定的函数：0x4093B0 在尝试恢复后保留了 `__cdecl`（暂存，2026 年 10 月 12 日）。在临时副本上尝试原型实验。
- 服务器按位置对名为`param_N` 的参数重新编号。
- `set_function_prototype` 将仍然具有默认 `FUN_` 名称的函数重命名为原型文本中的名称，尽管工具说明说该名称仅被解析。在原型中使用预期的名称，或稍后重命名。
- `set_function_prototype` 写入 `void *` 时不会出现指向找不到类型名称的指针的错误。在写入之前检查每个命名类型是否存在，并读回签名。
- `create_function_signature` 不存储任何调用约定和参数名称，也不会读回其参数；通过调用者的反编译来检查类型。
- PRE 注释仅在反编译中显示其指令保留其 P-Code 的语句上方。反编译器折叠起来的寄存器副本上的一个不会出现；将其放在语句的调用、存储或转换中。
- 仅返回类型的写入可以传递元数据读回，同时使反编译无法使用。在 2026 年 10 月 3 日的 INI 排练中，`undefined1` 留下 8 个推断的完整 EAX 返回不变；具体的 `byte` 然后锁定了它们仍然未知的签名并删除了推断的 ECX/堆栈输入。在锁定签名之前建立完整的原生输入和返回存储，然后检查新的 C 和高层 P-Code 以及存储的参数并清除。
- 中性`undefined`可以使用Ghidra的`DefaultDataType`；它的长度为 1 不会建立一字节原生结果或 `AL:1` 存储。在 Ghidra 12.1.2 上，`0x5687F0` 保留了 `<UNASSIGNED>`，在检查的 `__thiscall` 接收器写入之前和之后没有返回变量节点。检查保存的返回数据类型和存储，并建立来自其生产者和消费者的任何原生结果。
- 中立的`undefined4`返回仍然可以强制`EAX:4`。当原生出口仅定义 `AL` 时，工厂 AI `0x004C9B20` 使用 `in_EAX` 获得了 `CONCAT31` 表达式，而高 EAX 位保持不变。在分配宽度之前检查每个出口和使用结果的调用者；当尚未建立共同返回约定时，保留未分配的元数据。调用者丢弃结果并不能证明 `void` 声明。
- 通过 Ghidra 的 Java API 检查保存的存储时，`VariableStorage.toString()` 包含 ` (auto)` 作为自动参数，例如 `ECX:4 (auto)`。将文字存储和 `isAutoParameter()` 放在一起比较。仅从预期字符串中删除标记会拒绝正确存储的自动`this`。
- 堆栈清理总数不会建立每个参数的物理存储。研究助手`protos.slot` 将宽度舍入为四字节起始位，因此`Stack[0x4]:1` 和`Stack[0x4]:4` 具有相同的`stack_end`；重复的阵营也使该上限保持不变。根据原生合约检查每个保存的数据类型、存储变量节点宽度、序数、自动参数标志和不同的主目录。四字节数据类型显示和匹配的 `RET` 清理不能接受缩小的原生四字节参数。
- 结构体、数据和变量端点（`create_struct`、`add_struct_field`、`modify_struct_field`、`apply_data_type`、`set_global`、`create_function_signature` 和变量类型设置器）按此顺序解析类型名称（`ServiceUtils.resolveDataType`、GhidraMCP 5.14.2）：
  1. 固定的 C 名称列表，匹配时忽略大小写，因此 `BOOL` 是 1 字节 `bool`；
  2. 根类别，如给定，然后为小写；
  3. 每个类别，取名称匹配的第一个类型，忽略大小写；
  4. 数组和指针语法。

类型为 `char[260]` 的结构字段于 2026 年 10 月 8 日作为 WinNT.h 的 `CHAR[260]` 返回：在读取数组语法之前匹配的现有类型。给出一个 4 字节的 BOOL 作为`WinDef.h/BOOL`，并将每个读回与服务器选择的类型进行比较。 `set_function_prototype` 改为解析 C。
- `delete_data_type` 采用任何类别中该名称的第一个类型，匹配忽略大小写，Ghidra 删除仍在使用的类型（`DataTypeManager.remove`：结构或联合字段将其名称和长度保留为 `BadDataType`，函数定义获取 `undefined`）。删除之前，请检查是否只有一种类型具有该名称，并且没有任何内容使用它：在 2026 年 10 月 12 日，过时的 `/RA2/AbstractType`（被认为未使用）仍然输入了参数 `CellClass__FindOccupierByRTTI` (0x47C4D0)。签名研究文件夹（请参阅`LOCAL.md`）有`TypeUses.java`，其中列出了类型的每个使用。
- 成功的类型大小查找或 `validate_function_prototype` 回复并不表明签名解析器可以解析数据类型。验证器检查格式和约定，而不解析类型。 2026 年 10 月 2 日，两个 `GUID` 条目导致暂存的 `GUID *` 原型因 `Can't resolve datatype: GUID *` 而失败，尽管大小查找返回了 16 个字节并且预验证返回了 `valid: true`。 `search_data_types`暴露了两个名字； `get_struct_layout` 检查了唯一命名的现有 16 字节 `_GUID` 视图，其指针解析成功。检查兼容的唯一类型并排练实际写入；保留不明确的别名，而不是删除或重新创建它们。 `validate_data_type_exists` 在 2026 年 10 月 8 日对现有类型回答为 false；使用`search_data_types` 测试是否存在（`pattern=`，一个大`limit`，名称完全匹配）。 `get_type_size` 不区分大小写地匹配名称，并用它找到的类型进行答案：在 2026-10-08 `point2d` 给出了 `Type: Point2D`，`bool`、`byte` 和 `uint` 给出了 Windows typedefs `BOOL`、`BYTE` 和 `UINT`。 `Type:` 回复仅在完全重复该名称时才确认该名称。
- `set_function_no_return` 使反编译器在调用 (`/* WARNING: Subroutine does not return */`) 处结束每个调用者的路径，并删除仅在其之后到达的块。它还删除了反编译器错误地将错误分支折叠为始终采用的实时代码。当函数将 ECX 中的堆栈对象地址传递给没有原型的被调用者时，就会发生这种情况：反编译不会显示被调用者写入该对象。以这种方式标记 `_com_issue_error` 会花费 12 个调用者代码。原型可以做同样的事情：只需输入`_com_issue_error`，调用之后的堆栈就会被跟踪，并且两个调用者会丢失块。在暂存副本上，标记不会更改服务器解析到该函数的间接调用。在写入之前比较调用者对副本的反编译。
