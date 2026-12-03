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

该导出忽略 SSA 定义身份和块边缘。重复的 `(space, offset, size, merge_group)` 值可能描述不同的定义；不要把它们当作同一个值全局合并。分支方向还要靠原生指令和 C：在 `0x740E2B`，导出的 `INT_NOTEQUAL`/`CBRANCH` 目标相对原始 `JE` 和匹配的 C 方向相反。只看谓词和目标，无法确定执行哪个分支。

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

自 2026-10-01 起，以下结构体的每个字段都在代码中对照构造函数、ReadINI、其他方法以及经其类型指针的读取检查过：

- `BuildingTypeClass`（0x1798 字节）：基类之后 195 个字段。`BuildingClass` +0x520 是 `BuildingTypeClass *pType`。
- `TechnoTypeClass`（0xDF8 字节）：基类之后 318 个字段，因此 BuildingClass 的反编译显示 `pType->base_TechnoTypeClass.nTechLevel`。`g_TechnoTypeClass_Array` 是 `TechnoTypeClass **`。
- `UnitTypeClass`（0xE78 字节）：基类之后 34 个字段。`UnitClass` +0x6C4 是 `UnitTypeClass *pType`，`g_UnitTypeClass_Array` 是 `UnitTypeClass **`。TechnoType 和 BuildingType 中保存单位类型的字段（`pUndeploysInto`、`pPowersUnit`、`pUnloadingClass`、`pFreeUnit`、`pSecretUnit`）是 `UnitTypeClass *`。
- `InfantryTypeClass`（0xED0 字节）：基类之后 38 个字段。`pSequence` 指向 `SequenceStruct`：42 个 0x24 字节的 `SubSequenceStruct` 条目，每个 DoType 一个。`InfantryClass` +0x6C0 是 `InfantryTypeClass *pType`，`g_InfantryTypeClass_Array` 是 `InfantryTypeClass **`。`pEnslaves`（TechnoType）和 `pSecretInfantry`（BuildingType）是 `InfantryTypeClass *`。
- `AircraftTypeClass`（0xE10 字节）：基类之后 11 个字段。`AircraftClass` +0x6C4 是 `AircraftTypeClass *pType`，与 UnitClass 同一偏移；`g_AircraftTypeClass_Array` 是 `AircraftTypeClass **`。`pAirstrikeTeamType`、`pEliteAirstrikeTeamType` 和 `pSpawns`（TechnoType）是 `AircraftTypeClass *`。AircraftClass +0x6C0 存放 IFlyControl 接口，因此 `AircraftClass__Is_Fighter` 等 IFlyControl 方法把类型读作 `[this+4]`。
- `TechnoClass` 链，+0x0..+0x520：`AbstractClass`（0x24，新增）、`ObjectClass`（0xAC）、`MissionClass`（0xD4）、`RadioClass`（0xF0，新增）和 `TechnoClass`（0x520）中共 224 个字段，并新增成员结构 `FacingClass`（`PrimaryFacing` +0x388）、`StageClass`、`TransitionTimer` 和 `RecoilData`。扁平结构保留旧字段的旧形状，因此同一成员可能出现两次：ObjectClass 和 TechnoClass 里的 `Location_X/_Y/_Z` 整数，在 RadioClass 里是 `CoordStruct`；MissionClass 的 `nDispatchStartFrame`/`nDispatchDelayFrames`，在 TechnoClass 里是 `CDTimerClass DispatchTimer`。对象字段没有 INI 键：名字取现有名、代码证实的 YRpp 名、从代码取得的名，或 `Unknown_0xNNN`。TechnoClass +0x2AC/+0x2B0 是 `pLocomotorTarget`/`pLocomotorSource`（原名 `DeployedFrom` 和 `pDeployedInto`），CDTimerClass +4 是 `dwClockPad`（原名 `nAccumTime`；没有定时器读取它）。
- `FootClass`（0x6C0 字节）与 TechnoClass 一样从 +0 起扁平：先复制 TechnoClass 的 +0..+0x520 行，再放 66 个自有字段。服务器的命名策略给副本中的 28 个旧名加了前缀（那里的 `Health` 成了 `nHealth`），所以改链字段时要同时改两个结构。`UnitClass`、`InfantryClass` 和 `AircraftClass` 在 +0 处内嵌 `FootClass base_FootClass`。已更正的名称包括 `NavQueue` +0x5AC（原名 `EnterQueue`）、攻击移动命令 +0x5C4..+0x5D1（`MegaMission`、`pMegaDestination`、`pMegaTarget`、`fHaveAttackMoveTarget`；原名 `TarCom_*`）、路径方向 +0x5E0（一个 int[24] 曾被拆成 `nPathDirections` 和 `aPathDirections_1`）、`cTubeIndex` +0x684、`fIsInitiated` +0x689（原名 `bConvoyArrived`）、`fIsFiring` +0x68D（原名 `bHasReachedDock`）和 `fShouldEnterOccupiable` +0x690（原名 `bIsDockingToBuilding`）。
- `BuildingClass`（0x720 字节）同样从 +0 起扁平：TechnoClass 的 +0..+0x520 行，再放 94 个自有字段，因此链字段现在在 TechnoClass、FootClass 和 BuildingClass 三处都已统一。驻守步兵是 `Occupants` +0x684，压制步兵是 `Overpowerers` +0x66C，两者都是 `DynamicVectorClass<InfantryClass *>`，展开为七个成员。代码与 YRpp 矛盾之处：+0x6CA/+0x6CB 是 `[Structures]` 映射字段 8 和 15（`AIRebuildable`、`AIRepairable`；YRpp 作 BeingProduced 和 ShouldRebuild），+0x6EB 为隐身发生器保存 +1 或 -1（`CloakGeneratorState`；YRpp 作 HasCloakingData），+0x53C、+0x6C9 和 +0x6DE 保持 `Unknown_0xNNN`（YRpp 作 OwnerCountryIndex、ShowRealName 和 NeedsRepairs；代码未显示这些角色）。`PrismTargetCoords` +0x708 在延迟开火第 1 阶段保存武器索引，第 2 阶段才保存坐标。

读法说明：

- **字段名。** 从 INI 键读取的字段保留确切键名。服务器严格的命名策略在前面加匈牙利类型前缀：`fPowered`、`nX`、`aBuildupFile`、`pToOverlay`。命名文件的键存放在 `<Key>File`，由它构建的对象取该键：`aCameoFile` 和 `pCameo`。
- **仍是占位符。** `ObjectTypeClass`（0x294 字节）只标了 `pVtable` 的类型。`AircraftClass`（0x6D8 字节）只有 FootClass 基类和 `pType`，没有自有字段。
- **接收器。** 自 2026-10-01 起，`AbstractClass`、`ObjectClass`、`MissionClass`、`RadioClass`、`TechnoClass`、`FootClass`、`UnitClass`、`InfantryClass`、`AircraftClass` 和 `BuildingClass` 的方法都有了类型化接收器。1,079 个带这些名称前缀的函数中，928 个在其类命名空间里是 `__thiscall`，因此反编译读到 `TechnoClass::TechnoClass__IronCurtain(TechnoClass *this, ...)` 和 `this->IronCurtainTimer`。每个原型声明其 RET 弹出的栈字节；没人核对过的参数是 `undefined4`。标有 `[receivers 2026-10-01]` 的板块记录了 12 个更正过的原型，其中包括 FootClass 和 InfantryClass 的两个 `GetCursorForCell`，它们不取栈参数。现在对 TechnoClass 和 ObjectClass `ReceiveDamage` 的每次直接调用都显示其七个参数，对 `BuildingClass__CreateAnimForSlot` 的 70 次调用显示其五个。板块还说明 151 个函数为何保持无类型：
  - COM 方法（主 vtable 槽 0–7）从栈上取 `this`（`__stdcall`）。
  - 辅助接口的方法接收接口指针，而不是对象。IUnknown 调整 thunk（`_adjustor<N>`）把它平移到栈上再跳转。`What_Am_I`、`Fetch_ID` 和 `Create_ID`（+4）以及 AircraftClass 的 IFlyControl 方法（+0x6C0）把它作为第一个栈参数。INoticeSink 覆盖（+8）从 ECX 读取它，即对象 + 8。接口名是 YRpp 线索。
  - 蹦床经 vtable 尾跳，有些直接函数没有可用的调用者证据。有些根本不是方法：`BuildingClass__ReadFromINI` 0x44F820 运行时 ECX 中是场景 INI。

  另有六个没有类前缀的 vtable 方法不在两次遍历内，且无类型：0x4D9C60、0x4E0150、0x6FDD50、0x709A90、0x70A990 和 0x70AA60。类型类的方法尚未定类型，因此其反编译仍显示原始偏移。
- **签名。** 自 2026-10-01 起，每个锁定原型都声明其 RET 弹出的栈字节。标有 `[signatures 2026-10-01]` 的板块记录了 27 个更正，其中包括 `WeaponTypeClass__ReadINI`（曾有一个名为 `this` 的栈参数，且返回 bool）和 `TechnoClass__ImbueLocomotor`（`FootClass * victim, CLSID locomotor`）。十七个无法返回的函数被标为不返回：
  - CRT 退出：`CRT__exit`（C 的 `exit`）、`__amsg_exit`、abort、terminate、`_fptrap`、入口点和两个内部点；
  - C++ 与 COM 抛出器 `__CxxThrowException@8`、`_com_raise_error` 和 0x7DC72E；
  - `FUN_006bec50`，它带着 ECX 中的代码退出；以及 `FUN_0054a8c0`，它先打印再调用前者；
  - 两个代表元素比较的死循环及其两个包装。

  `_com_issue_error` 也不能返回，但保持未标记、未定类型；其板块说明原因。所有 switch 表的每个 case 都有对应流。2026-10-12，2,742 个无原型且 RET 一致的函数获得了存储清除；仍未获得的就是没有 RET 的。
- **栈地址输入。** 2026-10-01 遍历为 923 个函数分配了 ECX 输入：735 个为 `__thiscall`，188 个为 `__fastcall`，因为它们也先读 EDX。`this` 为 `void *`，每个原型声明其 RET 弹出的栈字节。这些签名和 `[stack objects 2026-10-01]` 标签记录传入的存储，不确立对象身份；到原始函数体和调用者中检查被指对象。对栈对象情形，反编译器此前漏掉传入对象，保留最后存入的值：一个 COM 智能指针折叠成 NULL，测试它的分支随之消失（FootClass__ChronoWarpTo 0x4DF7F0、SuperClass__Launch 0x6CC390）。在 ECX 中传入栈地址的 10,674 个调用中，有 9,407 个现在到达已定类型的函数。标有 `[stack objects 2026-10-01]` 的板块说明每个函数为何取 ECX：它先读 ECX，或原样传给会读的函数。80 个这样的被调者仍无类型；stack-objects 研究文件夹（见 `LOCAL.md`）在 `apply/left.json` 中给出各自原因。
  - 这类对象的地址到达已定类型函数时，反编译器不再折叠该对象的 vtable，因此经它的调用显示为槽调用：`DynamicVectorClass<MSAnim*>__SetCapacity(n + 10, 0)` 读作 `(*(code *)vt[2])(n + growth, 0)`。
  - `__alloca_probe`（0x7CA650）的板块说明它是 MSVC 的 `_chkstk`。FUN_005271c0 和 FUN_005271e0 的板块说明它们是一个函数拆成的两半。

标有 `[2026-10-01 BuildingTypeClass layout]`、`[2026-10-01 TechnoTypeClass layout]`、`[2026-10-01 UnitTypeClass layout]`、`[2026-10-01 InfantryTypeClass layout]`、`[2026-10-01 AircraftTypeClass layout]`、`[2026-10-01 TechnoClass layout]`、`[2026-10-01 FootClass layout]` 和 `[2026-10-01 BuildingClass layout]` 的板块记录 YRpp 错在哪里，以及移植必须保留的原生怪癖。例如：

- AddOccupy 与 RemoveOccupy 在 YRpp 中互换了。
- `TurretControl` 是 0x14 字节，且没有任何东西初始化 WeaponCount。
- PitchAngle 按度读取，却按弧度存储。
- 未设置的 BurstDelay 从场景 RNG 抽取 3..5 帧延迟。
- ReadPip 不保留缺失的 Pip：默认值 1 返回成 2。
- 缺少 EliteAirstrikeTeamType 时，取同一遍读取的 AirstrikeTeamType。
- 带 Trailer 的飞机上，SpawnDelay 为 0 会出错（它做帧计数器除法）。
- TechnoClass 构造函数从场景 RNG 抽取一次（+0x3C8），TechnoClass::Fire 为每次连发抽取首个喷射偏移（+0x2A0）。
- 磁控释放只对 vt+0x1C8() 大于 0 的步兵目标设置 BeingManipulatedBy。
- 秘密实验室以抽到的数字本身作索引抽取奖励，因此两个实验室可能得到同一类型（`Assign_Secret_Lab_Production` 0x68C050）。

UnitTypeClass 遍历还更正了两个错名：LandType 名称转换器 0x48DFD0 和 0x48DF80，原名 `MovementZone_*`，现为 `LandType__ToName` 和 `LandType__FromName`。InfantryTypeClass 遍历发现，名为 `BuildingClass__AddGarrisonOccupant` 的 0x522910 运行时以进入的步兵为 `this`；其板块有证据。AircraftTypeClass 遍历发现 `HouseClass__CheckBuildLimit` 经其类型参数读取 AirportBound，而扫描 AircraftClass +0x6C4 的读取看不到这一点；其板块有该规则。TechnoClass 遍历重命名了九个函数，因为代码与其 `this` 或用途矛盾：0x4D0EF0 `FoggedObjectClass__Constructor_Building`、0x6B7D80 `SpawnManagerClass__CountLaunchingSpawns`、0x4C2BD0 `EBolt__SetOwner`、0x56DC20 `MapClass__Find_Nearby_Passable_Cell`、0x720440 `ThemeControl__Constructor`，以及铁幕和空袭着色函数 0x70E380、0x70E4B0、0x70E5A0 和 0x70E920（原名取自时间、扭曲和间隙效果）。FootClass 遍历重命名了 0x4DFCB0 `FootClass__EnterBattleBunker`（原名 `Find_Nearest_Dock`）和 0x457CE0 `BuildingClass__CanBeOccupiedBy`（原名 `CanDock`；它测试 CanBeOccupied、Occupier 和 Assaulter，与对接无关）。BuildingClass 遍历命名了 0x459840 `BuildingClass__GetSecretProduction` 和 0x68C050 `Assign_Secret_Lab_Production`，并更正了 HasTurret 0x4527D0 的板块（其循环遍历升级，而非占用者）。每个板块都给出证据。逐字段台账、检查和演练在 `LOCAL.md` 所列研究文件夹中。以上事实由阅读确立。没有执行任何东西，因此移植时用原生 oracle 钉住这些转换。

## 保留发现而不污染共享分析

在获授权的逆向工程中，用聚焦的标签、注释和缺失的引用保留已证实的身份和有用证据。只读请求或 `--no-sync-ghidra-labels` 会关闭这些写入；`--sync-ghidra-labels` 明确请求写入。串行工作和委派工作适用同一策略。简明结论足够时，不需要另设候选台账。

身份不确定就保持无名。引用需要已解码的端点、操作数和引用类型；检查是否重复。类型、原型或边界修复属于获授权的分析修复任务，且先前的定义可恢复。该范围一经授予，不必为每次编辑请求许可。结构修复后立即读回，包括布局/偏移和受影响的反编译。字节补丁、批量重分析和无关的数据库改动需要各自的任务范围。

数据库存在多个副本。把一次遍历记录为 [`ApplyGhidraPass.java`](../../tools/ghidra_pass.md) 的台账，让其他副本回放而不是重做。

每个共享程序只用一个写入者，并协调会影响他人证据的改动。允许小而连贯的注释批次。逐项检查结果，显式保存目标程序，并在做无关工作或移交之前读回改动。已提交的分析事务不等于磁盘保存。超时后先查实际状态再重试；如实报告部分完成或未保存的工作。

静默窗口检查和冻结的本地文件不能保证数据库证据是最新的。未保存的签名、调用约定、栈清除或存储改动可能让项目文件哈希保持不变；名称/函数体哈希也忽略这些属性。备份或任何等待之后，在最终写入前的边界重新读取受影响的函数元数据和完整 C/P-Code。其间发生改动或批次后，该准入失效。

标签/类型改动影响分析，不影响可执行字节。相关时查看当前分析器设置；不要假定历史设置仍生效，也不要无证据地把漂移归咎于分析器。

工具行为于 2026-09-04 对照已安装的 GhidraMCP 5.14.2 桥（`connect_instance`、`check_tools`）和插件（`CommentService`、`ProgramScriptService.saveCurrentProgram`）检查过。当时没有可用的连接实例做实时持久性测试；对着实例工作时重做能力检查。

2026-09-30 对照无头 GhidraMCP 5.14.2 服务器检查：

- `get_plate_comment` 和 `set_plate_comment` 只对函数有效。数据地址的板块用 `audit_global`（`plate_comment`）读，用 `batch_set_comments` 写；后者拒绝少于四个词的首行。
- `rename_data` 拒绝没有 `g_` 前缀的全局名；`rename_or_label` 接受每次调用的 `strict_mode`（`enforce`、`warn`、`off`）。
- `can_rename_at_address` 在未定义地址处不给出当前名；`audit_global` 会报告。
- thunk 在获得自己的名字之前显示目标名，因此重命名目标会改掉 thunk 的显示名。先重命名 thunk，再改目标。
- thunk 也继承目标的返回值和参数，因此写给 thunk 的原型会改写目标的原型：写给 thunk 0x44B760（`jmp 0x5B2E50`）的原型使 MissionClass__Mission_Capture 得到 `int` 返回值（暂存，2026-10-12）。要给目标定类型，不要给 thunk。
- `rename_function_by_address` 配上函数自己的默认名（`FUN_` 加地址）会把名字恢复成默认符号。它拒绝空名。
- `create_label` 在已有标签的地址再加一个标签；第一个仍是主标签。`audit_global` 只报告主标签；`list_globals` 配合 `name_substring` 能找到其余的。
- `set_global` 按 `NamingConventions.java` 检查名称：`g_` 之后需要可识别的匈牙利前缀（`p`、`n`、`dw`、`sz`、`ab`……），服务器把前缀映射到类型时，类型还必须匹配。没有哪个前缀代表结构体，所以 2026-10-07 它拒绝了 `g_MouseCursorTimer`（CDTimerClass）和 `g_aMouseCursors`（结构体数组）。只有没有类型映射的前缀（如 `ab`）能通过，但它会错误描述类型。`apply_data_type` 给全局变量定类型并保留其标签；默认的 `DAT_` 标签随后显示为类型加地址（`CDTimerClass_00abf2a0`）。
- `set_global` 还按前缀检查类型文本。`pp` 名里需要 `**`：`VocClass **` 能过，读回拼写 `VocClass * *` 被拒。`f` 名需要以 `bool`、`byte` 或 `BOOL` 开头的文本，但类型解析器（见下）会把裸 `BOOL` 变成 1 字节 `bool`，而 `WinDef.h/BOOL` 又过不了文本检查。对 4 字节标志，先用 `apply_data_type`（`WinDef.h/BOOL`）给全局定类型，再用空 `type_name` 调 `set_global`：此时检查读取全局已有的类型（2026-10-08 核对）。
- `set_global` 接受另一个全局已用的名字：2026-10-08，0xB0B468 和 0xB0FA70 都是 `g_pSIDE1_SHP`。给全局命名前，用 `name_substring` 搜 `list_globals`。
- 结构体类型全局变量内部的标签不再显示在反编译里。g_DisplaySingleton（0x87F7E8）定为 MouseClass 后，CreditsClass__AI 对 0x884B90 的写入读作 `...base_SidebarClass.fCreditsChanged = true`，而不是该地址的标签 `g_SidebarNeedsRedraw`（2026-10-07 核对）。名称搜索仍能找到这类标签，因此给全局定类型时，要按它落入的字段逐个检查。
- `find_code_gaps` 的记录带有相邻函数名；跨重命名比较间隙位置和大小，不要比较文本。
- 更长的名字可能让调用者 C 重新换行，而基本 P-Code 不变（2026-10-06 在 Ghidra 12.1.2/MCP 5.14.2 中核对：0x4144B0 对 0x4DB0D0 的调用）。只查重命名时，只允许已确认的标识符替换，再比较 C 词法单元。保留字面内容和运算符边界；注释、警告和 P-Code 分别比较。
- 反编译器把板块文本导出在块注释里。`/*ECX*/` 或 `/*bridge*/` 这类内部注释会提前关闭导出的注释，可能让完整函数体读取器拒绝完好的函数代码。板块文本里用普通圆括号。修分隔符时保留失败的原始导出；语法修复不能确立注释的主张，也不能让之前的比较通过。
- 多个脚本目录里同名的 Java 已保存副本读取器，可能无视给定脚本路径而分派旧副本。给修改过的私有读取器唯一文件名和匹配的公共类名。对照固定的读取器源码检查实际 `SCRIPT:` 路径和输出标记；早先后置脚本成功，不能证明最终读取器运行过。

检查 2026-10-01，结构工具：

- `create_struct` 和 `recreate_struct` 的 `fields` 要以 JSON 字符串发送。放进 JSON 数组时，每个偏移到达解析器会变成 Gson 双精度（`3589.0`），`Integer.parseInt` 拒绝它。字段于是被追加，布局就排紧了。
- `create_struct` 在结构体存在之前解析每个字段类型，因此指向正在创建的结构体（列表链接）的字段会被写成 `void *` 而不报错（2026-10-08 核对）。先建成 `void *`，再用 `modify_struct_field`（`new_type` 和 `new_name`）改类型。
- 项目没有 `.ghidra-mcp/conventions.json` 时默认严格命名。它在创建、`add_struct_field` 和 `modify_struct_field` 时给结构体字段名加匈牙利类型前缀，每次调用的 `strict_mode` 改变不了这一点。结构体类型、`sbyte` 和普通 `pointer` 类型保留给定名称。`uint` 字段得到 `dw`，`char *` 字段得到 `p`：`pszFilename` 读回为 `pPszFilename`。读回把 `unsigned char` 拼作 `uchar`，把指向指针的指针拼作 `T * *`，因此与读回比对时计划必须用这些拼写。
- 改类型会清掉字段名。把 `new_name` 传给 `modify_struct_field`；`modify_struct_field_type` 总会丢掉名字。
- 没有结构工具能原地清除字段。`remove_struct_field` 删除该成员并把后面每个字段下移（暂存副本上 FootClass 从 0x6C0 缩到 0x6BC 字节）。`add_struct_field` 拒绝覆盖已定义字段（“Not enough undefined bytes”），`modify_struct_field` 拒绝 `undefined`（“New data type not found”）。只能通过填充未定义字节并原地改类型或改名来改现有布局；改成更小的类型会释放尾部字节。

接收器工具，在暂存副本上检查：

- 传入的 ECX 值不确立对象接收器。类名前缀、约定生成的 auto `this`、`lea ecx, [esp + ...]` 都不能证明其指向对象的身份。在赋予对象 `this` 或类命名空间之前，确认该输入在原始函数体中的用途及调用者处的生产者；区分完整对象与偏移过的接口指针。`BuildingTypeClass__FindIndexByName`（`0x45E7B0`）和 `BuildingTypeClass__FindOrAllocate`（`0x4653C0`）消耗 ECX 中的名称字节（包括调用者本地文本缓冲区），并与 BuildingType ID 比较。它们兼容的单寄存器 `__fastcall` 视图把 `char *pName` 显式放在 `ECX:4`，并使用全局命名空间。它只模拟已核对的参数存储，不确立原始 C++ 静态/成员声明。
- 从不读 ECX 的函数体仍可能是 `__thiscall` 成员。若每个调用者都在调用前加载 ECX，且没有别处使用该加载，ECX 就是接收器：DisplayClass__UpdateCellLighting（0x4AE4C0）的两个调用者都加载屏幕单例 0x87F7E8 并在调用后再次加载，而函数体直接命名该单例。它的类仍需其他证据（这里是它在 DisplayClass 成员中的位置）。
- `set_function_this_type` 先要求 `__thiscall` 或 `__fastcall` 约定。它把函数移进以结构体命名的类命名空间，auto `this` 随后取该结构体类型。它会留下一个显式自定义存储的 `this` 及其旧类型。`set_function_prototype` 会应用动态存储，所以先运行它。没有端点能把函数移回全局命名空间。
- 在已安装的无头 GhidraMCP 5.14.2 中，`set_variable_storage` 打印当前/请求的存储和手动说明后报告 `success=true`；它并不改存储。这是 2026-10-03 对照源码和已安装字节码核对的。与存储有关的写入之后，读取 `get_function_variables` 并核对每个寄存器和栈槽。原型使用约定派生的动态存储；它无法表达所有自定义 ABI。无法表示的原生约定要注明，而不是把其输入分配给不支持的寄存器或臆造对象接收器。
- `get_function_variables` 把存储的元数据与反编译器提示混在一起。局部 `name`、`type`、`storage` 来自数据库；`is_phantom` 取决于当前反编译是否暴露该局部名，并控制 `needs_type`、`needs_rename` 和建议的类型/前缀。被调者签名变化可能改变这些提示，而每个已存局部元组保持不变（2026-10-04 在 5.14.2 中核对）。保留原始回复，单独比较已存元组，并在接受提示变化前检查变化调用者的 C 与原生操作数流。
- `get_function_by_address` 经 `getSignature()` 呈现有效签名；已保存的富读取器和 `SignatureCensus` 用 `getPrototypeString(true, false)` 作为正式签名。因此自动参数和约定文本可能不同。对无参数的 DEFAULT 签名，HTTP 呈现 `(void)`，已保存读取器可呈现 `()`。HTTP 名称不带限定；普查名称包含命名空间。2026-10-04 在 Ghidra 12.1.2/MCP 5.14.2 中核对。保留每种字面视图，并与同一生产者的前后结果比较；分别核对存储和标志。这些格式差异不确立原生 ABI 或源码声明。
- `__thiscall` 原型声明的栈字节数必须等于函数 RET 弹出的字节数。`ret 0xC` 函数上的 `(void)` 会破坏其调用者的栈分析。只声明 `this` 的自定义原型会让每个直接调用者的反编译丢掉参数。
- Ghidra 把 8 字节栈参数（`double`、`longlong`、`undefined8`）放在从第一个栈参数起算的 8 字节边界上（入口 ESP+4、+0xC、+0x14……），而 MSVC 把它压在下一个双字。原生偏移为 0 mod 8 的参数上移 4 字节，并移动其后每个参数：ProgressMeterClass__SetPercent（0x643C50）在 ESP+8 读取其 double，那里的 `double` 变成 Stack[0xC]（暂存，2026-10-12）。这类参数要定成数据库里的 `double_align4`，即含一个 Ghidra 不做 8 对齐的 double 的结构体。位于 4 mod 8 的可以保持 `double`。
- Ghidra 的 `__fastcall` 按顺序把前两个不超过 4 字节的参数给 ECX 和 EDX。一个取 ECX 和栈参数、但不取 EDX 的函数不能写成 `__fastcall`：它的第一个栈参数会落进 EDX。没有自定义存储时（见上面的 `set_variable_storage`），保留 `__thiscall` 和 `void * this`，并在板块上说明 ECX 携带什么（0x5BF260 的电影索引，0x6AE6E0 的 HWND）。只有 ECX、没有栈参数的 `__fastcall` 则没问题。
- 低字节读取不确立字节大小的参数。缩小类型之前，跟踪全字复制以及同一入口栈槽的后续复用。Team 类的 `Script_Move_To_Own_Building` 在 `0x6EE5C3` 把入口 ESP+8 按字节读取，随后又把该槽当作有符号双字和打包单元格对使用（`0x6EE5FB..0x6EE6F3`）。`bool` 形参让 Ghidra 造出一个加宽的 `_NewStep` 别名。源码声明未证实时保留 `undefined4` 存储，并在板块中限定传入的低字节标志。演练中既查加宽别名，也查 `in_stack_` 警告。
- 按值传递的结构体会被复制到 ESP 下方的传出参数区。当接收调用未定类型时，给在那里构建它的复制构造函数定类型可能破坏调用者：MPCooperative__vt_entry_A8（0x5C42D0）中，为无类型虚调用在 0x5C4437..0x5C4441 构建的 DynamicVectorClass 副本（0x5C4449，被调者弹出 0x28），在 0x5C4F30 定类型后让五个更早的无类型调用丢掉了参数。调用覆盖和被调者的 40 字节原型都没能恢复，因此在这些调用定类型之前，该构造函数保持无原型。
- 给被调者定类型可能让反编译器折叠栈上构建对象的 vtable。它随后经该对象把虚调用解析到槽函数，并显示为直接调用。若该函数没有原型，调用会丢掉 `this` 和参数，对象字段保留此前存入的值。2026-10-08 的 CRT 遍历给 strtok 和 atoi 定类型后，UnitClass__Read_INI（0x743270）在 0x74355F 调用 `DynamicVectorClass<int>__SetCapacity`（0x477E10）时不带参数，并把本地向量的 Items 当成 0；给 0x477E10 定类型后调用恢复。一次遍历后，要比较那些为槽调用构建对象、而槽调用已变成直接调用的调用者，并给它们现在到达的函数定类型。
- 锁定的 8 字节返回可能让反编译器在调用者处失败。StreamPlayer__GetEndTime（0x408140）返回 EDX:EAX（`mov eax, [ecx+0x20]; mov edx, [ecx+0x24]`）。在任何约定下定为 `ulonglong`、`longlong` 或 `undefined8`，都会让它唯一的调用者 VoxClass__PlayNextQueued（0x752760，用 ADC 相加两半，并把无符号和与另一次调用的 64 位结果比较）以 `Free varnode has multiple descendants` 失败（[Varnode::addDescend](https://github.com/NationalSecurityAgency/ghidra/blob/c0f584bf229fffba61b36431f3ce30c0c3e4e682/Ghidra/Features/Decompiler/src/decompile/cpp/varnode.cc#L330-L340)）。4 字节返回则把高半部分显示为 `extraout_EDX`。默认 `undefined` 返回把大小留给反编译器，它推断出那里的 64 位值（暂存，2026-10-12）。给 64 位返回定类型后要反编译调用者。
- 函数体把寄存器 `bool` 整体转发（`mov ebx, ecx`，随后 `push ebx`）时，转发处会把其高位显示为 `in_register_`，例如 ScenarioClass__Post_Map_Init（0x68692A）中的 `CONCAT31(in_register_00000005, fOfficial)`。调用者只设置 CL，因此 `bool` 保留；一条 PRE 注释解释该转发。用 `BOOL` 会把这个痕迹带进每个调用者。
- 对函数体是裸 RET 的 printf 风格接收器（Stub__DebugLog 0x4068E0），`void __cdecl (char * pszFormat, ...)` 能让每次调用的参数留在其调用者的反编译里。
- 新的 `Type propagation algorithm not settling` 警告需要同时检查原生生产者/消费者和痕迹/帧比较。Ghidra 12.1.2 的 [seven-round guard](https://github.com/NationalSecurityAgency/ghidra/blob/c0f584bf229fffba61b36431f3ce30c0c3e4e682/Ghidra/Features/Decompiler/src/decompile/cpp/coreaction.cc#L5425-L5467) 可能在检查下一轮是否会改变任何东西之前就停止推断。只去掉警告后，`0x574600` 的匹配私有回放收敛到相同的最终 P-Code 和 C；该结果只覆盖这一个候选。其他调用者在 8 和 12 字节之间反复交替推断坐标位置。这些推断宽度不确立原生写入跨度：`0x4C93D0` 和 `0x565660` 都向输出缓冲区写一个 DWORD。在每个告警函数中检查实际字节偏移、结果使用者和分支输入，并记录未解析的虚目标或生命周期。保持已确立的原生接收器、参数和返回约定；为消除警告而改它们可能掩盖底层分析问题。在屏幕类遍历（2026-10-07）中，警告随基类链深度出现。`TabClass__RemoveCommandBarButtons` 只经 vtable 调用，在 `this` 定为 TabClass 时告警，而它的 `pVtable` 在六个基类之下。把它定为 SidebarClass 或 PowerClass 时反编译干净，压平基类也没有帮助。把屏幕单例定为 MouseClass，只给它 1,082 个读取者中的 9 个带来该警告，别无其他。
- `set_function_prototype` 先按函数旧约定应用参数，再设置新约定。Ghidra 只为没有栈清除的函数存储清除，并从第一步计算它。因此，对一个没有已存清除的函数写 `__fastcall` 原型，也会为每个寄存器参数计 4 字节，调用者在每次调用后把栈多读那么多字节（ECX 和 EDX 共 8 字节）。先只带栈参数写 `__stdcall`，再写 `__fastcall` 原型。没有端点读取清除；暂存副本的签名普查会读。也没有端点写入清除或调用修复，且按修复目标（`__alloca_probe`）给函数命名不会安装修复：只有分析会安装。这两者都需要在共享服务器停止时运行 `analyzeHeadless` 脚本，调用的签名覆盖也一样；签名研究文件夹（见 `LOCAL.md`）里有 `SetPurge.java`、`SetCallFixup.java` 和 `SetCallOverride.java`。对清除未知、由调用者清理的 `__cdecl` 助手，在完整 `__cdecl` 原型之前先用零参数 `__stdcall` 前奏。2026-10-03，直接给比较器 `0x52B6A0`/`0x52B720` 定类型后存了 8，尽管它们的原生 RET 是裸的；签名和参数读回看起来正确。用普查检查已存清除。后续原型写入会保留已有效的清除，因此这个前奏修不了现有的错误存储值。
- `set_function_prototype` 在应用 `calling_convention` 之前就提交已解析的签名。第二步失败时，回复以 `Failed to set function prototype` 开头，但新签名仍以旧约定保留。服务器只提供 `__stdcall`、`__cdecl`、`__fastcall` 和 `__thiscall`，也没有端点把函数退回从未定类型的 `unknown` 约定：0x4093B0 在尝试恢复后仍保留 `__cdecl`（暂存，2026-10-12）。原型实验要在暂存副本上做。
- 服务器按位置给名为 `param_N` 的参数重新编号。
- `set_function_prototype` 会把仍有默认 `FUN_` 名的函数改成原型文本中的名字，尽管工具说明称该名字只被解析。在原型里写想用的名字，或事后重命名。
- `set_function_prototype` 写入指向找不到的类型名的指针时，会不报错地写成 `void *`。写入前确认每个具名类型存在，并读回签名。
- `create_function_signature` 不存调用约定和参数名，也没有东西读回其参数；通过调用者的反编译检查类型。
- PRE 注释只在语句的指令保留其 P-Code 时显示在反编译中该语句上方。放在被反编译器折叠掉的寄存器复制上不会出现；要放在该语句的调用、存储或转换上。
- 只写返回类型可以通过元数据读回，却让反编译不可用。2026-10-03 的 INI 演练中，`undefined1` 让八个推断的完整 EAX 返回保持不变；具体的 `byte` 随后锁定了它们仍未知的签名，并删掉了推断的 ECX/栈输入。锁定签名前先确立完整的原生输入和返回存储，然后检查新的 C、高层 P-Code 以及已存参数和清除。
- 中性的 `undefined` 可以用 Ghidra 的 `DefaultDataType`；其长度 1 不确立一字节原生结果或 `AL:1` 存储。在 Ghidra 12.1.2 上，`0x5687F0` 在核对过的 `__thiscall` 接收器写入前后都保留 `<UNASSIGNED>`，没有返回变量节点。检查已保存的返回数据类型和存储，并从其生产者和消费者确立原生结果。
- 中性的 `undefined4` 返回仍可能强制 `EAX:4`。当原生出口只定义 `AL` 时，工厂 AI `0x004C9B20` 得到了使用 `in_EAX` 的 `CONCAT31` 表达式，EAX 高位保持不变。分配宽度前检查每个出口和使用结果的调用者；尚未确立共同返回约定时，保留未分配的元数据。调用者丢弃结果不能证明声明为 `void`。
- 通过 Ghidra 的 Java API 检查已存存储时，`VariableStorage.toString()` 对自动参数包含 ` (auto)`，如 `ECX:4 (auto)`。把字面存储和 `isAutoParameter()` 放在一起比较。只从期望字符串里删掉标记，会把正确存储的自动 `this` 判为错误。
- 栈清理总数不确立每个参数的物理存储。研究助手 `protos.slot` 把宽度舍入到四字节位置，因此 `Stack[0x4]:1` 和 `Stack[0x4]:4` 的 `stack_end` 相同；重复位置也不会改变该最大值。对照原生约定检查每个已存数据类型、存储变量节点宽度、序号、自动参数标志和不同位置。四字节数据类型显示加上匹配的 `RET` 清理，不能接纳被缩窄的原生四字节参数。
- 结构体、数据和变量端点（`create_struct`、`add_struct_field`、`modify_struct_field`、`apply_data_type`、`set_global`、`create_function_signature` 和变量类型设置器）按以下顺序解析类型名（`ServiceUtils.resolveDataType`，GhidraMCP 5.14.2）：
  1. 固定的 C 名称表，忽略大小写匹配，因此 `BOOL` 是 1 字节 `bool`；
  2. 根类别，先按给定形式，再按小写；
  3. 每个类别，取名称忽略大小写匹配的第一个类型；
  4. 数组和指针语法。

  2026-10-08，一个定为 `char[260]` 的结构体字段读回成 WinNT.h 的 `CHAR[260]`：在读取数组语法之前就匹配到了现有类型。4 字节 BOOL 要写成 `WinDef.h/BOOL`，并把每次读回与服务器选中的类型比较。`set_function_prototype` 改为解析 C。
- `delete_data_type` 取任意类别中该名称的第一个类型，匹配忽略大小写；Ghidra 会删除仍在使用的类型（`DataTypeManager.remove`：结构体或联合字段保留名称和长度，变成 `BadDataType`；函数定义得到 `undefined`）。删除前确认只有一种类型用该名称，且无人使用：2026-10-12，过时的 `/RA2/AbstractType`（原以为未使用）仍在给 `CellClass__FindOccupierByRTTI`（0x47C4D0）的参数定类型。签名研究文件夹（见 `LOCAL.md`）有 `TypeUses.java`，列出类型的每处使用。
- 类型大小查找成功或 `validate_function_prototype` 回复成功，不表示签名解析器能解析该数据类型。验证器只查格式和约定，不解析类型。2026-10-02，两个 `GUID` 条目让暂存的 `GUID *` 原型以 `Can't resolve datatype: GUID *` 失败，尽管大小查找返回 16 字节、预验证返回 `valid: true`。`search_data_types` 暴露了两个名字；`get_struct_layout` 检查了唯一具名、现有的 16 字节 `_GUID` 视图，其指针解析成功。检查兼容的唯一类型并演练实际写入；保留有歧义的别名，不要删除或重建。`validate_data_type_exists` 在 2026-10-08 对现有类型回答 false；用 `search_data_types` 测存在性（`pattern=`、较大的 `limit`、名称完全匹配）。`get_type_size` 忽略大小写匹配名称，并用找到的类型作答：2026-10-08，`point2d` 给出 `Type: Point2D`，`bool`、`byte` 和 `uint` 给出 Windows typedef `BOOL`、`BYTE` 和 `UINT`。`Type:` 回复只有在完全重复该名称时才确认它。
- `set_function_no_return` 让反编译器在每个调用者的路径于调用处结束（`/* WARNING: Subroutine does not return */`），并删除只在其后到达的块。它还会删掉反编译器错误地把错误分支折叠为始终采用而留下的实时代码。函数把栈对象地址放在 ECX 传给无原型的被调者时就会这样：反编译不显示被调者写入该对象。这样标记 `_com_issue_error` 让它的 12 个调用者丢了代码。原型也能造成同样结果：只给 `_com_issue_error` 定类型，调用之后的栈会被跟踪，两个调用者丢了块。在暂存副本上，标记没有改变服务器解析到该函数的间接调用。写入前先比较副本上调用者的反编译。
