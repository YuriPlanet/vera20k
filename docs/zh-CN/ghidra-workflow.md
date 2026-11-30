---
layout: default
title: "Ghidra 工作笔记"
lang: zh-CN
---

# Ghidra 工作笔记 <a id="ghidra-working-notes"></a>

[English](../ghidra-workflow.md) · **简体中文** · [Deutsch](../de/ghidra-workflow.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


[AGENTS.md](../AGENTS.md) 定义证据和交付。这些注释涵盖了工具行为和反复出现的解释错误；自行选择调查方法。

对于可重复的静态字节读取、反汇编、直接调用者候选者和 Ghidra 旁边的字段扫描，请使用 [the shared native inspection tool](../tools/native_inspect.md)。它通过 oracle 所有者映射所选可执行文件的文件支持的 PE 范围。它的线性扫描不会建立指令边界、可达性或详尽的别名；在调查结果中保留这些限制。

加载的 PE 映像可以包含零填充的虚拟尾部，没有原始文件字节。不要将空字符串或零读取记录为可执行文字。例如，零售 `0x889F64` 没有文件支持：检查工具拒绝一字节读取。保留该地址作为指针引导，直到建立其生产者或运行时内容。使用 `native_oracle.file_span` 验证文字范围；从加载的图像中读取零并不会建立可变数据的当前内容。

对于反编译工件、已知调用者和原生与 P-Code 堆栈帧的只读之前/演练比较，请使用 [`python -m tools.ghidra_compare`](../tools/ghidra_compare.md)。提供明确的程序和普查路径。不完整的读取无法通过；研究结果仍然需要指令级解释而不是自动接受。

## 连接到预期的程序 <a id="connect-to-the-intended-program"></a>

在依赖地址之前发现实例并确认程序路径、二进制身份和镜像库。当工具公开它们时，使用显式程序选择器；另一个会话可以更改共享的当前程序。

安装的网桥在连接后注册分析工具。 `check_tools` 在连接之前检查注册表，而不是端点运行状况：`not_found` 不会确定操作不受支持。连接后，检查当前架构，如果使用延迟加载，则加载所需的组，并尝试相关读取。工具名称、参数和可用性来自该模式，而不是旧的命令列表。

空结果并不能证明 Ghidra 已被阻止。重新启动之前检查进程和配置的连接；如果可用，请使用机器本地`ghidra-up`。重用分析后的程序。重新导入或启用分析不是例行的重新连接。

GhidraMCP 5.14.2 headless 可以在发送标头之前放弃大型 P-Code 回复。在`0x675210`，完全导出在 Gson 序列化中耗尽了其 2 GB Java 堆；当客户端等待时，替换的 HTTP 工作线程处于空闲状态。仅超时并不能确定反编译或服务器已停止。 `granularity=basic` 返回完整的 248,735 个操作图，同时导出每个操作一次。在这个安装的 Ghidra 12.1.2 路径中，两种模式都会获得一个新的`HighFunction`；它的 AST 解码器将每个解码操作链接到一个块中。这些块操作保留反编译的 SSA 视图。拒绝导出错误和不完整的块，并保留所有操作和变量节点宽度。这种等价特定于未更改的解码图：一般编辑的 `PcodeSyntaxTree` 也可能在其块之外包含死操作。比较工具使用块导出，仍然需要完整读取和原生帧检查。

该导出忽略了 SSA 定义标识和块边缘。重复的`(space, offset, size, merge_group)`值可以描述不同的定义；不要将它们作为一种价值观加入到全球范围内。分支方向还需要原生指令和 C：在 `0x740E2B` 处，导出的 `INT_NOTEQUAL`/`CBRANCH` 目标相对于原始 `JE` 和匹配的 C 出现反转。谓词和目标单独无法确定执行哪个分支。

原始元组也可以在一条指令中重复使用。在`0x6F188A`处，地址输入与后面的`LOAD`输出具有相同的唯一元组。在该指令中每次使用之前仅解析定义；稍后的输出无法建立输入。保持条目值不透明，除非原始指令和连接的 C 确立了它们的角色。

导出操作的 `seq.address` 并不证明其原生操作数角色。 Ghidra 12.1.2 可以插入带有前驱块最后地址标记的 phi-edge `COPY`。在`0x41028C`处，原生指令读取入口堆栈`+4`处的接收器，而来自堆栈`+8`的高层 P-Code`COPY`在`0x410290`处播种GUID比较循环。按该地址对操作数进行分组会报告错误的帧不匹配。在对移位进行分类之前检查原始指令和操作的块/操作数角色；保留原始诊断并单独检查原生接收器和呼叫输入。

仓库的`NativeFrames.code` 在函数入口处跳过内存操作数。在`0x465380`处，原始`MOV EAX,[ESP+8]` (`8B 44 24 08`)读取四字节堆栈输入，而映射器报告该主体没有堆栈操作数。分别检查C语言和高层 P-Code 中的入口指令及其输入/输出；空帧地图并不能证明他们的缺席或生存。

在安装了 GhidraMCP 5.14.2 和 Ghidra 12.1.2 中，`clone_data_type` 可以重命名存储的函数定义，而不是创建独立的副本。处理程序调用`source.clone(current_manager)`，然后调用`setName`； `FunctionDefinitionDB` 和 `FunctionDefinitionDataType` 在克隆到它们自己的管理器中时都返回原始对象。不要使用此路由来派生回调类型。

## 解释证据 <a id="interpret-evidence"></a>

- 名称、签名和伪代码都是解释。解决字节/指令、接收者/参数流和实际调用者的间接歧义。附近的标签或有吸引力的反编译并不是身份证明。
- 根据原生读取器和调度程序检查枚举值。 YRpp `8468aab5` 声明 `BehavesLike::Smoke = 0` 和 `Gas = 1`，但 ParticleTypeClass 的 INI 读取器在 `0x8370BC` 处使用 `Gas, Smoke, Fire, Spark, Railgun` 并将该表索引存储在类型 `+0x314` (`0x6453D7..0x6453FF`) 处。 ParticleClass 的调度程序读取相同的字段并打开它 (`0x62CE43..0x62CE54`)，因此这两个标头值会错误识别原生粒子处理程序。
- 检查指针类型：`int *p; p[0xac]` 在此 32 位目标上寻址字节偏移 `0x2b0`。整数地址的加法使用字节偏移量。
- 对于虚拟调用，建立表/子对象所有者，读取实际槽，遵循接收器调整重击并检查调用者。检查周围的说明是否有可疑的界限；编译器生命周期管道可以类似于游戏玩法。
- HTTP 外部参照类型反映了 Ghidra 流覆盖。在`0x70DC6A`处，原始字节`E9 11 9C 00 00`跳转到`0x717880`，而`/get_xrefs_to`报告`UNCONDITIONAL_CALL`。在从该标签派生参数存储或调用者的堆栈效果之前解码原始指令；尾部跳转不推送返回地址。
- 查找状态编写器和初始化。可以在运行时填充零填充的图像数据。确认有效的 YR 门和零售投入；单独继承的 TS 代码并不能确定功能的适用性。
- 没有找到绝对指针或直接分支到地址的扫描并不能确定它永远不会运行。计算指针和间接调度不在该扫描范围内。记录其覆盖范围；无法到达的声明需要断点或从flag-to-leaf的证据。
- 寄存器跟踪扫描中丢失的字段并不能证明它未被使用。检查编译器帮助程序中的索引操作数和接收器保留。 `_chkstk`将ECX保存在`0x7CA650`并在`0x7CA678`恢复；将该调用视为普通的易失性寄存器调用会隐藏 `Find_Path` 在 `0x4D3936` 处的接收器保存及其在 `0x4D3E98` (`this+index*4+0x5E0`) 处的索引路径缓冲区访问。
- Ghidra 12.1.2 默认忽略附加到浮动比较的 NaN 测试。在移植等式之前先阅读原始的 x87 状态测试：`0x5B38E5` 执行 `FCOMP`、`FNSTSW AX`，然后用 `TEST AH,0x40` 测试 C3；它的相等分支也接受无序操作数。反编译仅显示 INI 键入过程两侧的相等性。显示的 `NAN(...)` 是 P-Code 谓词，而不是原生函数调用的证明；检查指令和高层 P-Code。
- 当参数或本地看起来放错位置时（`unaff_retaddr`、`in_stack_`、推入另一个参数的参数），根据代码检查反编译的堆栈偏移量。对于不知道堆栈更改的调用，反编译器假定该调用不会弹出任何内容，除非满足固定值的路径。这涵盖了每个没有签名覆盖的虚拟或 COM 调用 ([Virtual-call references](#virtual-call-references))，以及对没有存储清除的函数的每个直接调用（自 2026 年 10 月 12 日起，只有没有 RET 的函数才会缺少 RET）。弹出其参数的调用然后将该路径的其余部分留下这些字节。 `__alloca_probe` (0x7CA650) 是MSVC 的`_chkstk`。自 2026 年 10 月 12 日起，它就具有 Ghidra 的 `alloca_probe` 调用修复，因此反编译对探针进行建模并标记每个调用 `replaced with injection: alloca_probe`。当 CRT 字符串助手探测运行时计算的大小时，ESP 之后没有常量偏移量，并且反编译器会发出警告 `Unable to track spacebase fully for stack`。仓库的 [`ghidra_compare frames`](../tools/ghidra_compare.md#stack-frames-against-the-native-instructions) 命令将反编译器的偏移量与从代码计算出的 ESP 进行比较。输入函数指针不会更改弹出窗口：反编译器仅在堆栈分析之后应用指针的原型（`ActionDeindirect`）。有类型的槽位的成本可能比它们显示的要高。使用 Surface 的 38 个 vtable 槽作为函数定义类型，144 个表面反编译中的 5 个命中`Exceeded maximum restarts with more pending`，其他人从错误的帧中获得值。保留槽类型之前进行比较； Surface 的插槽保留`void *` 字段，仅命名调用。用户 `CALL_OVERRIDE_UNCONDITIONAL` 对调用的引用会执行以下操作：然后反编译会显示对目标原型和 pop 的直接调用。仅在目标被证明是单个函数的情况下添加一个 ([Virtual-call references](#virtual-call-references))。覆盖仅作为操作数的主要引用才生效。在分析传播 vtable 的情况下，操作数已经持有 vtable 槽的主`READ`；在它旁边添加的覆盖将被忽略，并且随后删除 `READ` 不会提升它。删除操作数上的所有引用，然后单独添加覆盖（`add_memory_reference` 然后报告`is_primary: true`）。四个 Load 函数（`0x41B534`、`0x521A5A`、`0x71CEB6`、`0x74456A`）的第二次 Fetch_ID 调用时的覆盖位于此类 `READ` 旁边，并且没有任何更改，直到 2026 年 10 月 7 日重做为止。
- 在使用接口视图（`<Class>_ILocomotionView`，从 +4 处的接口指针看到的对象）键入的方法中，`this[-1].<last view field>`（无论有或没有 `&`）都是 `this - 4`，即对象本身。所有者键入 `FootClass *`（这是一个 AircraftClass），将 AircraftClass 字段显示为 `pLinkedTo[1].<field>`，偏移超过 FootClass 的大小。
- 在堆栈上获取`this` 的方法（COM 接口方法、视图方法）可以在`this` 的槽中存储另一个值。从那里开始，反编译显示该值为`this`。在信任后来的 `this` 之前检查对条目堆栈 +4 的写入。任何堆栈参数都可以通过这种方式重用：CounterClass__Load 将其条目计数读取到 `pStm` 的槽 (0x49FC22) 中，因此后面的 `pStm` 和循环边界就是该计数。
- 派生类的析构函数不添加清理编译到其基类代码中：它自己的 vptr 存储已失效并被删除，因此主体仅显示基类 vtable。 `~DynamicVectorClass<T>` 和`~TypeList<T>` 是`~VectorClass<T>` 的主体，而CounterClass 的析构函数(0x49F9D0) 是`~VectorClass<int>` 的析构函数。根据其调用者销毁的对象来命名此类析构函数。
- 具有析构函数的元素类型的 `new[]` 将元素计数存储在元素之前的 4 个字节中，也在调用者提供的缓冲区中，因此元素指针是块 + 4。因此，这样的向量构造函数的项目指针不是分配本身。
- MSVC 的 `_ftol` (`Math__ftol`, 0x7C5F00) 在 ST0 中获取输入，这是通过 HTTP 设置的原型无法表达的。它的调用者显示`Math__ftol()`，反编译器删除计算输入的x87表达式。仅在那里使用的参数看起来未使用：Rocket 的 FUN_006620f0 读取`pRocketRules` +0x28（0x662100，`fimul` at 0x66218E）。
- 类型化堆栈聚合可以更改显示的基址，而无需移动代码使用的地址。遵循高层 P-Code 中的完整常量指针表达式，包括成员偏移量：`0x425713` 处的原生 LEA 地址入口堆栈`-24`；输入坐标后，Ghidra 将其表示为基 `-28` 加上成员偏移量 `4`。仅比较第一个 `PTRSUB` 报告错误的堆栈移位。将此检查保留在连接的表达式中；在另一条指令中重用的唯一变量节点不是地址证明。
- 在原生堆栈写入时，比较高层 P-Code 目标。进位源可能与正确地址重叠，而目标错误：`0x4B3493` 写入入口堆栈`-72`，但其较早的高层 P-Code 将 `-72` 中的值复制到 `-76` 中。将两者都算作候选地址错误地证明了写入。输入 split 成员删除了源别名后，相同的错误目标看起来像是一个新的回归。将无人代表的目的地保留为未通过检查，而不是将其从覆盖范围中删除；匹配的源或未更改的呼叫计数证明没有目的地。

充分跟踪生产消费者以确定所声称的结果。视觉/音频工作包括合成、活动标志、选定的资产/帧、计时和输出；加载的资产或工作助手并不能证明最终结果。将地址、经过验证的角色和可重复的证据放在一起，诚实地指出不确定性。

## 名称及其来源 <a id="names-and-their-sources"></a>

对于记录的名称/评论传递，请使用[annotation replay runner](../tools/ghidra_pass.md)。保存后检查`pending=0` 和`conflict=0`：非原子传递可以跳过冲突，同时达到零挂起操作。现有的名字和评论仍然是证据线索；传输它们不会建立类布局或接收器类型。 GhidraMCP 的 `get_plate_comment` 和 `set_plate_comment` 地址函数头。对于开关数据上的铭牌，读取`audit_global.plate_comment`，附加到现有文本，仅写入`batch_set_comments.plate_comment`，然后读回。不要将纯函数读取错误视为空数据注释。

批量传递将一个注明日期的、带标签的段落附加到他们接触的每个板块上（数据标签在数据地址上有一个板块）。标签说明了名称的来源以及检查的内容：

- `[2026-09-30 vtable functions]`：在没有 RTTI vtable 目标的情况下创建的函数；它的范围是 Ghidra 从该条目的反汇编。
- `[2026-09-30 RTTI names]`：从其槽命名的虚拟方法。类前缀是槽的所有者，它是 MSVC RTTI 层次结构中的第一个类，其 vtable 在该槽中保存此主体。该板命名插槽（包括辅助子对象的接口 vtable）和方法名称的来源：COM 接口声明、该插槽的其他命名覆盖、YRpp 的虚拟声明顺序（其长度与 RTTI vtable（前导）匹配）或删除析构函数体（标志测试，`this`、`RET 4` 上的 `operator delete` 0x7C8B3D）。 `vt_entry_<hex>`表示该方法未识别，并给出槽的字节偏移量； `_adjustor<N>` 标记一个将 `this` 移动 N 并跳转到实现的 thunk。接口槽名称、析构函数槽上错误的类前缀和构造函数名称均已更正，并且该板记录了较早的名称。当槽的方法无法识别时，更正后的前缀会保留较早的方法名称；当该早期名称的类与槽所有者无关时，该名称将被保留。如果较旧的方法名称仅与插槽不一致，则保留该名称，并且铭牌会记录该插槽的方法；其中大部分是同义词。 YRpp 为同一类别的另一个插槽提供的七个旧名称已根据其主体进行了检查并进行了更正（例如`UnitClass__DrawExtras` 0x73CEC0，现在为`UnitClass__DrawIt`）。
- `[2026-09-30 YRpp names]`：从 YRpp 地址绑定命名的非虚拟函数或全局函数。该板说明主体的 `RET` 是否与 YRpp 声明的参数相匹配。这个名字仍然领先。一个已经有自己名字的全局保留了它；它的铭牌记录了YRpp的绑定。当 YRpp 在该槽中声明方法时，稍后的传递还会替换 YRpp 绑定地址处的 `vt_entry` 占位符，并跳过 YRpp 名称本身就是占位符的绑定（`func_3C`、`sub_53E3C0`）。一些 YRpp 地址是错误的：一些位于指令中间，有些则偏离了几个字节。所涉及的功能板块说明了这一点。

这些通行证读取Ares时代的 YRpp 副本 (29d74e92)。对固定 Phobos 分叉（`reference/YRpp` at 8468aab5）的刷新，其段落引用了它，在分叉绑定地址上命名了 597 个以上函数、43 个 `vt_entry` 插槽和 4 个所有者绘制窗口过程，并标记了 185 个全局变量。每个名字都通过了`RET`检查；具有 RTTI vtable 的类的构造函数和析构函数也必须存储其类的 vtable。从他们的身体判断，随机抽取了 40 个名字和 10 个标签，其中 48 个匹配，1 个矛盾（未应用），1 个无法分辨。如果叉子在旧副本命名的地址上绑定了另一个名字，则该名字会保留下来，并且铭牌会记录叉子的绑定。分叉重命名了旧命令中的 20 个插槽名称（插槽 +0x114 为 `DrawIt`、+0x42C `GetAttackCoordinates`、+0x2A8 `TurretFacing`），并且它们被重命名。插槽 +0x104 是 `DrawIfVisible`：它测试可见性，然后调用 +0x114，因此纠正了 `ObjectClass__DrawIt` 0x5F4B10 和以错误插槽命名的两个覆盖。
- 触发操作：`TActionClass__Execute` 0x6DD8B0（前叉的`TActionClass::Execute`）打开操作类型。在 fork 绑定的 131 个处理程序中，它从 case 中调用了 47 个其枚举名称。其余84个静态图像扫描没有发现调用、跳转或指针；仅凭这一点并不能证明他们从未跑步。叉子指出，执行内联大多数处理程序。从其执行案例移植操作并在那里建立活动路径。
- `[2026-09-30 destructor audit]`：旧版本名为`__Constructor` 的析构函数，带有字节证据。
- `[2026-09-30 duplicate names]`：多个函数共享的名称，或者不是该构造函数的函数上的`__Constructor`名称，从主体中更正。
  - 函数存储其类的姓氏的 vtable。构造函数首先调用其基类并返回`this`；析构函数首先存储自己的虚函数表并且不返回任何内容。旧版本已将存储 X 的 vtable `X__Constructor` 的每个函数命名为 `X__Constructor`。
  - `_NoInit` 是保存游戏构造函数：`X__Load` 或派生的 NoInit 构造函数调用它，它弹出一个参数并设置 vtable。 `AbstractClass__Constructor_VtablesOnly` 是 AbstractClass 的。
  - `_Default` 是不带参数的构造函数。通常只有`TClassFactory<X>__CreateInstance`调用它。
  - `_Copy`、`_StringObj` 和 `_FromSurface` 标记其他重载；盘子上写着每个人需要什么。
  - 如果函数不是其名称所声明的构造函数，并且其身份未经证明，则返回到其默认的 `FUN_` 名称。它的铭牌上保留着证据和早期的名字。例如 0x4CD600（`FlyLocomotionClass__Process` 0x4CCB40 每帧都会调用）和 0x718B70（仅 `TeleportLocomotionClass__Move_To` 调用）。
  - 十一个名字仍然属于多个职能。它们是显示目标名称、`CellClass` 和`SuperClass` 的两个`What_Am_I` 插槽以及两个`VXL_Sort_Rasterize` 变体的重击。
- `vtable__<Class>` 和 `vtable__<Class>__secondary_<offset>`（十进制偏移量）标记每个具有 RTTI 完整对象定位器的 vtable。如果存在较旧的标签，则较旧的标签保持为主，列表和反编译会显示它：`vtable_BuildingClass`、`vtable_MapClass` 和其他地图和侧边栏图层，以及机车的 `<Class>__ILocomotion_vtable`、`__IUnknown_vtable` 和 `__IPiggyback_vtable`。
- `[2026-10-04 VERA-cited names]`：Rust 代码引用为 `0x…` 或 `FUN_…` 地址的函数，仍然具有默认的 `FUN_` 名称，根据其指令、调用者和接收者命名；该铭牌提供了证据和引用的 Rust 文件。 191 个函数被命名。对于其中的 11 个，唯一的匹配是 `bink_data.rs` 中 FFmpeg 表正文中的数字，而不是引用；它们仅根据其代码命名。十一个匹配的函数在图像中的任何地方都没有调用、跳转或存储指针；他们保留`FUN_`，他们的铭牌说明了身体的作用。扫描错过了没有`0x`编写的引用（例如`comparison410A40`），因此一些引用的函数仍然是`FUN_`。 Rust 代码引用的开关表有一个铭牌，列出了它们的情况。没有接收器的函数上的前缀（静态初始化器和帮助器，例如 `Shell__`、`Rmg__` 和 `Planning__`）是模块标签，而不是类声明。该通行证被记录为[`2026-10-04-vera-cited-names.json`](../tools/ghidra_pass/passes/2026-10-04-vera-cited-names.json)，以便在数据库的其他副本上回放。
- `[2026-11-04 trigger-class audit]`：在 `TechnoClass__ChangeOwner` 0x7014A0、`TechnoClass__RecordKill` 0x702D40 和 `NotifyBridgeSpanCollapse` 0x575EE0 上，对 VERA 笔记已过时的板进行更正（称为未移植的代码已移植）。记录为[`2026-11-04-trigger-audit-notes.json`](../tools/ghidra_pass/passes/2026-11-04-trigger-audit-notes.json)。
- `[2026-11-05 lighting audit]`：照明审核中的十个重命名以及纠正陈旧照明板的段落。曾经以nuke flash命名的计时屏幕功能为`ChronoScreenEffect__Start` 0x53B460、`__Update` 0x53B560和`__RenderDistortion` 0x53BBA0； `Init_Bulk_Data` 0x531680（一次`Show_Loading_Screen`）什么也不绘制； `BulletClass__DrawVoxel` 0x46B0C0 是`VoxelAnim__Draw`。光掩模 0x83E1AC 和 0x829C20 获得了板。记录为[`2026-11-05-lighting-audit.json`](../tools/ghidra_pass/passes/2026-11-05-lighting-audit.json)。

析构函数和 COM 接口方法名称取决于字节。对于从 YRpp 声明顺序中获取的 2,356 个方法名称，将每个主体的 `ret N` 与 YRpp 声明的参数进行比较：没有一个显示移位槽，并且一槽移位会更改其中大约 60% 的弹出字节。槽 +0x2F4 的两个主体（`GetLastFlightMapCoords`，以前的`GetSomeCellStruct`）弹出一个指针：fork 声明它们返回的 CellStruct 的隐藏返回缓冲区。来自 YRpp 顺序、YRpp 地址绑定和较早覆盖的 40 个名称的随机样本均与它们的主体相匹配； 10 是通过槽的其他覆盖来判断的琐碎物体。

没有注明日期的段落的名称早于这些通行证；以自己的盘来判断或者重新推导。 2026-09-30 阶段的脚本、计划和结果位于 `LOCAL.md` 中列出的计算机本地研究文件夹中。

## 功能边界 <a id="function-boundaries"></a>

离线传递于2026年9月30日更改了功能范围。他们的车牌上列出了所检查的内容：

- `[2026-09-30 DB repair]`：与实际指令重叠的错误解码字节被清除。该函数被创建或它的主体被扩展，并且该板给出了旧的和新的指令计数。
- `[2026-09-30 recovered functions]`：在真实代码没有的地方创建的函数。该铭牌将证据命名为：
  - 启动或退出初始化表的条目（静态初始化器，设置全局的启动值）；
  - 跟注或尾跳；
  - 作为回调存储的地址，例如主窗口过程0x7775C0和对话框过程；
  - 或者根本没有参考。此类函数可能是死代码：在移植之前显示该函数已运行。
  
三个功能从吸收它们的身体中分离出来，其中包括`AircraftClass__Mission_Move`尾部跳转到的功能。

这些函数都是离线拆解的，没有分析。内存操作数有引用，但立即地址没有：FUN_0072c340 中的 `mov edx, 0xB0FD20` 没有引用，而 FUN_0072c240 中的同一指令有一个引用。 2026 年 10 月 8 日，6,341 个恢复函数中保存图像地址的 3,931 个立即操作数中有 2,011 个没有引用，而其他 600 个函数中有 1,267 个操作数中有 1 个没有引用。所以`get_xrefs_to` 错过了全局变量、字符串和回调的使用。要查找地址的每次使用，还需在映像中搜索其 4 个小端字节。
- `[2026-09-30 boundary repair]`：这些变化之一。
  - 一个提前停止的函数体就完成了。
  - 一个片段被合并回其功能中。
  - 开关有桌子和箱子。
  - 跳转到另一个函数的条目被标记为尾调用。
  - 指向指令中间的引用已被删除。
  - 省略了自己的指令字节的主体得到了它们（11 个函数）。
  - `FUN_00435b70` 在另一条指令中开始，在其真正的开始位置 0x435B50 处变为 `BuildingLightClass__Destructor`。
  - 创建了四个存储 vtable 的函数，其中字节从未被解码或没有函数，例如 `LightConvertClass__Destructor` 0x556510。
  - 三个名为 `__Destructor` 的标量删除析构函数被重命名为 `__ScalarDeletingDestructor`，就像 AbstractClass 析构函数槽 (+0x20) 中的所有其他函数一样。 `X__Destructor` 命名普通析构函数。

反编译器遵循函数体的控制流，因此完成的函数体会更改列表、交叉引用和调用图，但很少会进行反编译。反编译器无法恢复的开关是例外。它的反编译警告“无法恢复跳转表”和“将间接跳转视为调用”，并忽略了所有情况。 `BuildingClass__Mission_Attack` 遇到这个问题，直到添加了跳转表覆盖。

反编译器还显示一个简单的跳转到另一个函数的条目作为该函数的代码，内联。现在，每个此类跳转都带有流覆盖 `CALL_RETURN`，因此它显示为调用。因此，`_adjustor<N>` thunks 反编译为对其目标的裸调用，因为目标没有原型。 `this` 移位为 N。

大约800条指令仍然属于无功能。它们是看似合理的代码，没有任何引用，因此，在该代码被证明可以运行之前，来自其中之一（“无功能”的读者或编写者）的引用并不是证据。数据表中的一些数字曾经作为指针输入到代码中。在检查其源之前，对函数中间的数据引用并不是代码指针的证明。

解码为代码的未解码字节并不总是错过的功能。某些函数以修补的 `ret` 或 `mov al,1; ret` 开头，其原始主体后面是从未运行的未解码字节：例如 0x49F5C0、0x49F740、0x49F7A0 和 0x49F8B0。每个存根到达其 `ret` 后的代码弹出的字节数比推送的多 4 到 16 个字节，只有被覆盖的序言才能提供​​。在 0x4E60EB 处，条件跳转被修补到 `jmp`，它会跳过其后的代码。

## 虚拟呼叫参考 <a id="virtual-call-references"></a>

自 2026 年 9 月 30 日起，已建立接收器类的 `call [reg+disp]` 站点具有对 RTTI vtable 可以放入该槽中的每个函数的用户定义的 `COMPUTED_CALL` 引用。调用者列表、交叉引用和调用图包括这些虚拟调用；反编译不会改变。 18,872 个此类网站中有 6,296 个拥有此类网站。分析和添加的参考文献列表位于 `LOCAL.md` 中列出的研究文件夹中。

- 接收者的类来自字节：虚拟方法的`this`（其类和每个子类）、每个调用者传递已知对象的函数的`this`、全局对象、刚刚构建的构造函数的对象或函数存储的虚函数表。
- 它们是可能调用的边缘：通过基类的调用列出了每个覆盖，包括站点永远不会到达的覆盖。
- 通过从字段、参数或容器加载的对象进行的调用没有。没有调用者的方法仍然可以被虚拟地调用。
- `get_bulk_function_hashes` 哈希值覆盖了引用，因此当天发生更改的函数的哈希值。

自 2026 年 10 月 6 日起，其目标被证明是单个函数的运动调用改为携带用户定义的 `CALL_OVERRIDE_UNCONDITIONAL` 引用（`add_memory_reference`，操作数 0），并且它们的反编译显示具有正确堆栈弹出的直接调用：

- 通过对象自己的 vtable 进行调用（没有运动类派生自另一个类）；
- 通过槽位中所有者的 vtable 进行调用，UnitClass、InfantryClass、AircraftClass 和 FootClass 都填充有相同的函数；
- 通过地图的单元格获取器返回的单元格进行调用（CellClass 没有子类）。

每个功能的面板都列出了其覆盖范围；证据位于同一个研究文件夹中。其他虚拟调用让反编译器猜测它们不会弹出任何内容，除非它们携带 Ghidra 的每次调用签名覆盖（反编译器在堆栈分析之前读取该签名）。自 2026 年 10 月 12 日以来，反编译的 281 个移植会话函数中的 2,502 个虚拟和 COM 调用都有一个。每个弹出原生代码弹出的内容：帧检查的 walker 解决的内容，或者，对于它无法一一解决的调用（已知深度之间的两个未知调用），虚拟调用映射的目标、导入、接收器的类及其 RTTI 子类、IUnknown 插槽或类型化指针给出的内容，这些都不会与 walker 解决的调用不一致。当对象位于 ECX 中时，每个都是 `__thiscall`；当对象最后推送 (COM) 时，每个都是 `__stdcall`，其中插槽实现或目标的类型是已知的。覆盖是函数 `override` 命名空间中 `/auto_proto` 中函数定义旁边的标签。 GhidraMCP 的 `create_label` 仅写入全局标签，因此它们是在共享服务器停止时由 `analyzeHeadless` 脚本 (`SetCallOverride.java`) 写入的。调用这些解决方法中的任何一个都不会在反编译中弹出任何内容，并且在其之后读取的堆栈可以显示为已保存的寄存器（`unaff_`）。

覆盖函数的某些调用可能会导致其他调用失去其原型。类型化函数指针（IStream::Read 通过 `IStreamVtbl` 成员）或反编译器解析为常量目标的调用仅在反编译器重新启动其分析时才到达其调用，并且覆盖其他调用可以删除触发重新启动的内容；然后，该调用将再次弹出任何内容（2026 年 10 月 12 日排练中的 BuildingClass__Load 0x453E20 和 MPGameOptions__SelectScenario 0x5E7BF0）。使用反编译显示的原型以及弹出已知的函数的其他调用来覆盖这些调用。

## 班级布局 <a id="class-layouts"></a>

自 2026 年 10 月 1 日起，这些结构体的每个字段都会根据构造函数、ReadINI、其他方法以及通过其类型指针进行读取来检查代码：

- `BuildingTypeClass`（0x1798 字节）：其基数之后的 195 个字段。 `BuildingClass` +0x520 是`BuildingTypeClass *pType`。
- `TechnoTypeClass`（0xDF8字节）：其基数之后有318个字段，因此BuildingClass反编译显示`pType->base_TechnoTypeClass.nTechLevel`。 `g_TechnoTypeClass_Array`是`TechnoTypeClass **`。
- `UnitTypeClass`（0xE78 字节）：其基数之后的 34 个字段。 `UnitClass` +0x6C4 是`UnitTypeClass *pType`，`g_UnitTypeClass_Array` 是`UnitTypeClass **`。保存单元类型（`pUndeploysInto`、`pPowersUnit`、`pUnloadingClass`、`pFreeUnit`、`pSecretUnit`）的 TechnoType 和 BuildingType 字段是 `UnitTypeClass *`。
- `InfantryTypeClass`（0xED0 字节）：其基数之后的 38 个字段。 `pSequence` 指向 `SequenceStruct`：42 个 0x24 字节的 `SubSequenceStruct` 条目，每个 DoType 一个。 `InfantryClass` +0x6C0 是`InfantryTypeClass *pType`，`g_InfantryTypeClass_Array` 是`InfantryTypeClass **`。 `pEnslaves`（技术类型）和`pSecretInfantry`（建筑类型）是`InfantryTypeClass *`。
- `AircraftTypeClass`（0xE10 字节）：其基数之后的 11 个字段。 `AircraftClass` +0x6C4 是`AircraftTypeClass *pType`，UnitClass 使用相同的偏移量，`g_AircraftTypeClass_Array` 是`AircraftTypeClass **`。 `pAirstrikeTeamType`、`pEliteAirstrikeTeamType` 和`pSpawns`（TechnoType）是`AircraftTypeClass *`。 AircraftClass +0x6C0 持有 IFlyControl 接口，因此`AircraftClass__Is_Fighter` 等 IFlyControl 方法将类型读取为`[this+4]`。
- `TechnoClass`链，+0x0..+0x520：`AbstractClass`（0x24，新），`ObjectClass`（0xAC），`MissionClass`（0xD4），`RadioClass`（0xF0，新）和`TechnoClass`（0x520）中的224个字段，具有新成员结构，例如`FacingClass` (`PrimaryFacing` +0x388)、`StageClass`、`TransitionTimer` 和 `RecoilData`。平面结构将其旧字段保持为旧形状，因此同一个成员可以出现两次：ObjectClass 和 TechnoClass 中的 `Location_X/_Y/_Z` 整数是 RadioClass 中的 `CoordStruct`，MissionClass `nDispatchStartFrame`/`nDispatchDelayFrames` 是 TechnoClass 中的 `CDTimerClass DispatchTimer`。对象字段没有 INI 键：名称是现有名称、代码证实的 YRpp、从代码中获取的名称或 `Unknown_0xNNN`。 TechnoClass +0x2AC/+0x2B0 是`pLocomotorTarget`/`pLocomotorSource`（一次`DeployedFrom` 和`pDeployedInto`），CDTimerClass +4 是`dwClockPad`（一次`nAccumTime`；没有定时器读取它）。
- `FootClass`（0x6C0 字节）与 TechnoClass 一样从 +0 开始平坦：TechnoClass 行 +0..+0x520 被复制进去，然后是 66 个自己的字段。服务器的命名策略在副本中以 28 个旧名称为前缀（`Health` 是 `nHealth`），因此请修复两个结构中的链字段。 `UnitClass`、`InfantryClass` 和`AircraftClass` 在+0 处嵌入`FootClass base_FootClass`。更正的名称包括`NavQueue` +0x5AC（一次`EnterQueue`），攻击移动顺序+0x5C4..+0x5D1（`MegaMission`，`pMegaDestination`，`pMegaTarget`，`fHaveAttackMoveTarget`；一次`TarCom_*`），路径方向+0x5E0（一个int[24]保留为`nPathDirections` 和`aPathDirections_1`)、`cTubeIndex` +0x684、`fIsInitiated` +0x689（一次`bConvoyArrived`）、`fIsFiring` +0x68D（一次`bHasReachedDock`）和`fShouldEnterOccupiable` +0x690（一次`bIsDockingToBuilding`）。
- `BuildingClass`（0x720 字节）以同样的方式从 +0 开始平坦：TechnoClass 行 +0..+0x520，然后是 94 个自己的字段，因此链字段现在固定在 TechnoClass、FootClass 和 BuildingClass 中。驻军是`Occupants` +0x684，压倒性的步兵`Overpowerers` +0x66C，每个`DynamicVectorClass<InfantryClass *>`拼写为七名成员。其中代码与 YRpp 相矛盾：+0x6CA/+0x6CB 是 `[Structures]` 映射字段 8 和 15（`AIRebuildable`、`AIRepairable`；YRpp BeingProduced 和 ShouldRebuild），+0x6EB 为斗篷生成器保留 +1 或 -1（`CloakGeneratorState`；YRpp HasCloakingData），以及 +0x53C， +0x6C9 和 +0x6DE 保留`Unknown_0xNNN`（YRpp OwnerCountryIndex、ShowRealName 和 NeedsRepairs；代码未显示这些角色）。 `PrismTargetCoords` +0x708 保存延迟射击阶段 1 的武器索引，仅保存阶段 2 的坐标。

读者须知：

- **字段名称。** 从 INI 键读取的字段带有确切的键。服务器严格的命名策略将匈牙利类型前缀放在前面：`fPowered`、`nX`、`aBuildupFile`、`pToOverlay`。命名文件的密钥存储在`<Key>File`中，并且从它构建的对象采用该密钥：`aCameoFile`和`pCameo`。
- **仍然是占位符。** `ObjectTypeClass`（0x294 字节）仅输入了`pVtable`。 `AircraftClass`（0x6D8 字节）有其 FootClass 基类和 `pType`，没有自己的字段。
- **接收器。** 自 2026 年 10 月 1 日起，`AbstractClass`、`ObjectClass`、`MissionClass`、`RadioClass`、`TechnoClass`、`FootClass`、`UnitClass`、`InfantryClass`、`AircraftClass` 和 `BuildingClass` 的方法已键入接收器。具有这些名称前缀的 1,079 个函数中有 928 个在其类命名空间中为 `__thiscall`，因此反编译会读取 `TechnoClass::TechnoClass__IronCurtain(TechnoClass *this, ...)` 和 `this->IronCurtainTimer`。每个原型都声明其 RET 弹出的堆栈字节；没有人检查过的参数是`undefined4`。标有`[receivers 2026-10-01]`的板记录了十二个校正原型，其中FootClass和InfantryClass的两个`GetCursorForCell`，它们不带堆栈参数。现在，对 TechnoClass 和 ObjectClass `ReceiveDamage` 的每次直接调用都显示其七个参数，对 `BuildingClass__CreateAnimForSlot` 的 70 次调用显示其五个参数。这些图板还说明了为什么 151 个函数保持未类型化：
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
- 磁控管释放仅在 vt+0x1C8() 大于 0 的脚部目标上设置 BeingManipulatedBy。
- 秘密实验室以抽取的数字本身作为索引来抽取奖励，因此两个实验室可以获得相同的类型（`Assign_Secret_Lab_Production` 0x68C050）。

UnitTypeClass 过程还纠正了两个错误的名称：LandType 名称转换器 0x48DFD0 和 0x48DF80，曾经命名为 `MovementZone_*`，现在是 `LandType__ToName` 和 `LandType__FromName`。 InfantryTypeClass pass发现0x522910，名为`BuildingClass__AddGarrisonOccupant`，与进入的步兵一起运行为`this`；它的铭牌上有证据。 AircraftTypeClass 传递发现 `HouseClass__CheckBuildLimit` 通过其类型参数读取 AirportBound，其中通过 AircraftClass +0x6C4 读取的扫描无法看到它；其盘有其规矩。 TechnoClass pass 重命名了 `this` 或代码与目的相矛盾的九个函数：0x4D0EF0 `FoggedObjectClass__Constructor_Building`、0x6B7D80 `SpawnManagerClass__CountLaunchingSpawns`、0x4C2BD0 `EBolt__SetOwner`、0x56DC20 `MapClass__Find_Nearby_Passable_Cell`、0x720440 `ThemeControl__Constructor` 和铁幕和空袭色调函数 0x70E380、0x70E4B0、0x70E5A0 和 0x70E920（曾经以时间、扭曲和间隙效果命名）。 FootClass pass 重命名为 0x4DFCB0 `FootClass__EnterBattleBunker`（一次 `Find_Nearest_Dock`）和 0x457CE0 `BuildingClass__CanBeOccupiedBy`（一次 `CanDock`；它测试 CanBeOccupied、Occupier 和 Assaulter，而不是对接）。 BuildingClass 通道名为 0x459840 `BuildingClass__GetSecretProduction` 和 0x68C050 `Assign_Secret_Lab_Production`，并更正了 HasTurret 0x4527D0 板（其循环遍历升级，而不是占用者）。每个板块都给出了证据。每个领域的分类账、检查和排练都在 `LOCAL.md` 中列出的研究文件夹中。阅读证实了这些事实。没有执行任何操作，因此端口将转换与原生预言机固定在一起。

## 保留结果而不污染共享分析 <a id="preserve-findings-without-polluting-shared-analysis"></a>

在授权的逆向工程过程中，通过重点标签、评论和缺失的参考来保留经过验证的身份和有用的证据。只读请求或`--no-sync-ghidra-labels`禁用这些写入； `--sync-ghidra-labels` 明确请求它们。此策略对于串行工作和委派工作是相同的。当简明的发现就足够时，不需要单独的候选人分类账。

对不确定的身份保持匿名。引用需要解码端点、操作数和引用类型；检查是否有重复项。类型、原型或边界修复属于授权的分析修复任务，可以恢复先前的定义。一旦授予该范围，就不必为每次编辑都请求许可。立即回读结构修复，包括布局/偏移和受影响的反编译。字节补丁、批量重新分析和不相关的数据库更改需要自己的任务范围。

存在数据库的多个副本。将通行证记录为[`ApplyGhidraPass.java`](../tools/ghidra_pass.md) 的分类帐，以便其他副本可以回放它而不是重做它。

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
- 结构类型全局内的标签在反编译中停止显示。一旦输入 g_DisplaySingleton (0x87F7E8) MouseClass，CreditsClass__AI 对 0x884B90 的写入将读取 `...base_SidebarClass.fCreditsChanged = true`，而不是该地址处的标签 `g_SidebarNeedsRedraw`（已检查 2026-10-07）。名称搜索仍然可以找到此类标签​​，因此在输入全局名称时，请根据其所在的字段检查每个标签。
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
- 低字节读取不会建立字节大小的参数。在缩小其类型之前，跟踪全字副本并稍后重用同一条目堆栈槽。团队的 `Script_Move_To_Own_Building` 将条目 ESP+8 作为字节读取 `0x6EE5C3`，然后使用该槽作为带符号的双字和打包单元对 (`0x6EE5FB..0x6EE6F3`)。 `bool` 正式使得 Ghidra 发明了一个扩大的 `_NewStep` 别名。当源声明未经证实时，保留`undefined4`存储，并限定板中传入的低字节标志。检查排练中扩大的别名以及`in_stack_` 警告。
- 按值传递的结构被复制到 ESP 下面的传出参数区域。当接收调用为非类型化时，键入构建它的复制构造函数可能会破坏调用者：在 MPCooperative__vt_entry_A8 (0x5C42D0) 中，在 0x5C4437..0x5C4441 处为非类型化虚拟调用构建的 DynamicVectorClass 副本（0x5C4449，被调用者弹出 0x28）使 5 个早期非类型化调用丢失一次参数输入了 0x5C4F30。调用覆盖和被调用者的 40 字节原型不会恢复它们，因此构造函数在键入这些调用之前一直没有原型。
- 输入被调用者可以让反编译器折叠构建在堆栈上的对象的 vtable。然后，它通过该对象解析对插槽函数的虚拟调用，并显示直接调用。如果该函数没有原型，则调用会丢失 `this` 及其参数，并且对象的字段保留之前存储的值。一旦 2026-10-08 CRT 通过输入 strtok 和 atoi，UnitClass__Read_INI (0x743270) 在 0x74355F 处调用 `DynamicVectorClass<int>__SetCapacity` (0x477E10)，不带任何参数，并将其本地向量的 Items 设为 0；输入 0x477E10 恢复通话。通过后，比较为成为直接调用的槽调用构建此类对象的调用者，并键入它们现在到达的函数。
- 锁定的 8 字节返回可以停止调用者的反编译器。 StreamPlayer__GetEndTime (0x408140) 返回 EDX:EAX (`mov eax, [ecx+0x20]; mov edx, [ecx+0x24]`)。在任何约定下键入 `ulonglong`、`longlong` 或 `undefined8`，它都会使其唯一的调用者 VoxClass__PlayNextQueued（0x752760，它用 ADC 添加一半，并将无符号总和与另一个调用的 64 位结果进行比较）失败，并显示 `Free varnode has multiple descendants` ([Varnode::addDescend](https://github.com/NationalSecurityAgency/ghidra/blob/c0f584bf229fffba61b36431f3ce30c0c3e4e682/Ghidra/Features/Decompiler/src/decompile/cpp/varnode.cc#L330-L340))。 4 字节返回显示高半部分为`extraout_EDX`。默认的 `undefined` 返回将大小留给反编译器，反编译器推断出其中的 64 位值（暂存​​，2026 年 10 月 12 日）。输入 64 位返回值后反编译调用者。
- 主体作为整个寄存器转发的寄存器`bool`（`mov ebx, ecx`，后来的`push ebx`）在转发时将其高字节显示为`in_register_`，例如`CONCAT31(in_register_00000005, fOfficial)` 在 ScenarioClass__Post_Map_Init (0x68692A) 中。调用者仅设置 CL，因此 `bool` 保留； PRE 评论解释了转发。 `BOOL` 会将工件移至每个调用者中。
- 对于主体是裸 RET (Stub__DebugLog 0x4068E0) 的 printf 样式接收器，`void __cdecl (char * pszFormat, ...)` 将每个调用的参数保留在其调用者的反编译中。
- 新的 `Type propagation algorithm not settling` 警告需要本地生产者和消费者检查以及工件和帧比较。 Ghidra 12.1.2 的 [seven-round guard](https://github.com/NationalSecurityAgency/ghidra/blob/c0f584bf229fffba61b36431f3ce30c0c3e4e682/Ghidra/Features/Decompiler/src/decompile/cpp/coreaction.cc#L5425-L5467) 可以在检查下一轮是否改变任何内容之前停止推理。仅删除警告后，`0x574600` 的匹配私有回放与相同的最终 P-Code 和 C 收敛；该结果仅涵盖该候选人。其他调用者反复在 8 和 12 字节之间交替推断的坐标位置。这些推断的宽度不会建立原生写入跨度：`0x4C93D0` 和 `0x565660` 各自将一个 DWORD 写入其输出缓冲区。检查每个警告函数中的实际字节偏移量、结果使用者和分支输入，并记录未解析的虚拟目标或生命周期。保持既定的本地接收者、争论和返回契约；更改它们以消除警告可以隐藏潜在的分析问题。在屏幕级通行证（2026-10-07）中，警告遵循基础链的深度。 `TabClass__RemoveCommandBarButtons`，它只通过vtable调用，用`this`类型的TabClass发出警告，其`pVtable`向下六个碱基。它反编译干净类型的 SidebarClass 或 PowerClass，并且展平基础没有帮助。键入屏幕单例 MouseClass 会向 1,082 个读者中的 9 个发出警告，但没有其他任何信息。
- `set_function_prototype` 根据函数的旧约定应用参数，然后设置新约定。 Ghidra 仅存储没有堆栈清除的函数，并从第一步开始计算它。因此，没有存储清除的函数上的 `__fastcall` 原型也会为每个寄存器参数计算 4 个字节，并且调用者在每次调用后读取堆栈那么多字节（ECX 和 EDX 为 8 个字节）。首先仅使用堆栈参数编写`__stdcall`，然后编写`__fastcall` 原型。没有端点读取清除；暂存副本的签名普查确实如此。也没有端点写入清除或调用修复程序，并且在修复程序的目标（`__alloca_probe`）之后命名函数不会安装修复程序：只有分析会安装。两者都需要 `analyzeHeadless` 脚本并停止共享服务器，调用的签名覆盖也是如此；签名研究文件夹（参见`LOCAL.md`）有`SetPurge.java`、`SetCallFixup.java` 和`SetCallOverride.java`。对于清除未知的原生调用者清理 `__cdecl` 帮助程序，请在完整 `__cdecl` 原型之前使用零参数 `__stdcall` 前奏。 2026 年 10 月 3 日，直接输入比较器 `0x52B6A0`/`0x52B720` 存储了 8，尽管它们是裸露的原生 RET；签名和参数读回看起来正确。通过普查检查存储的清除。进一步的原型写入保留了已经有效的清除，因此此前奏无法修复现有的不正确的存储值。
- `set_function_prototype` 在应用 `calling_convention` 之前提交已解析的签名。当第二步失败时，回复以 `Failed to set function prototype` 开头，但新签名仍保留在旧约定下。服务器仅提供 `__stdcall`、`__cdecl`、`__fastcall` 和 `__thiscall`，并且没有端点返回从未键入的 `unknown` 约定的函数：0x4093B0 在尝试恢复后保留了 `__cdecl`（暂存，2026 年 10 月 12 日）。在临时副本上尝试原型实验。
- 服务器按位置对名为`param_N` 的参数重新编号。
- `set_function_prototype` 将仍然具有默认 `FUN_` 名称的函数重命名为原型文本中的名称，尽管工具说明说该名称仅被解析。在原型中使用预期的名称，或稍后重命名。
- `set_function_prototype` 写入 `void *` 时不会出现指向找不到类型名称的指针的错误。在写入之前检查每个命名类型是否存在，并读回签名。
- `create_function_signature` 不存储任何调用约定和参数名称，也不会读回其参数；通过调用者的反编译来检查类型。
- PRE 注释仅在反编译中显示其指令保留其 P-Code 的语句上方。反编译器折叠起来的寄存器副本上的一个不会出现；将其放在语句的调用、存储或转换中。
- 仅返回类型的写入可以传递元数据读回，同时使反编译无法使用。在 2026 年 10 月 3 日的 INI 排练中，`undefined1` 留下 8 个推断的完整 EAX 返回不变；具体的 `byte` 然后锁定了它们仍然未知的签名并删除了推断的 ECX/堆栈输入。在锁定签名之前建立完整的原生输入和返回存储，然后检查新的 C 和高层 P-Code 以及存储的参数并清除。
- 中性`undefined`可以使用Ghidra的`DefaultDataType`；它的长度为 1 不会建立一字节原生结果或 `AL:1` 存储。在 Ghidra 12.1.2 上，`0x5687F0` 保留了 `<UNASSIGNED>`，在检查的 `__thiscall` 接收器写入之前和之后没有返回变量节点。检查保存的返回数据类型和存储，并建立来自其生产者和消费者的任何原生结果。
- 中立的`undefined4`返回仍然可以强制`EAX:4`。当原生出口仅定义 `AL` 时，工厂 AI `0x004C9B20` 使用 `in_EAX` 获得了 `CONCAT31` 表达式，而高 EAX 位保持不变。在分配宽度之前检查每个出口和使用结果的调用者；当没有建立公共退货合同时，保留未分配的元数据。调用者丢弃结果并不能证明 `void` 声明。
- 通过 Ghidra 的 Java API 检查保存的存储时，`VariableStorage.toString()` 包含 ` (auto)` 作为自动参数，例如 `ECX:4 (auto)`。将文字存储和 `isAutoParameter()` 放在一起比较。仅从预期字符串中删除标记会拒绝正确存储的自动`this`。
- 堆栈清理总数不会建立每个参数的物理存储。研究助手`protos.slot` 将宽度舍入为四字节起始位，因此`Stack[0x4]:1` 和`Stack[0x4]:4` 具有相同的`stack_end`；重复的房屋也使该上限保持不变。根据原生合约检查每个保存的数据类型、存储变量节点宽度、序数、自动参数标志和不同的主目录。四字节数据类型显示和匹配的 `RET` 清理不能接受缩小的原生四字节参数。
- 结构体、数据和变量端点（`create_struct`、`add_struct_field`、`modify_struct_field`、`apply_data_type`、`set_global`、`create_function_signature` 和变量类型设置器）按此顺序解析类型名称（`ServiceUtils.resolveDataType`、GhidraMCP 5.14.2）：
  1. 固定的 C 名称列表，匹配时忽略大小写，因此 `BOOL` 是 1 字节 `bool`；
  2. 根类别，如给定，然后为小写；
  3. 每个类别，取名称匹配的第一个类型，忽略大小写；
  4. 数组和指针语法。

类型为 `char[260]` 的结构字段于 2026 年 10 月 8 日作为 WinNT.h 的 `CHAR[260]` 返回：在读取数组语法之前匹配的现有类型。给出一个 4 字节的 BOOL 作为`WinDef.h/BOOL`，并将每个读回与服务器选择的类型进行比较。 `set_function_prototype` 改为解析 C。
- `delete_data_type` 采用任何类别中该名称的第一个类型，匹配忽略大小写，Ghidra 删除仍在使用的类型（`DataTypeManager.remove`：结构或联合字段将其名称和长度保留为 `BadDataType`，函数定义获取 `undefined`）。删除之前，请检查是否只有一种类型具有该名称，并且没有任何内容使用它：在 2026 年 10 月 12 日，过时的 `/RA2/AbstractType`（被认为未使用）仍然输入了参数 `CellClass__FindOccupierByRTTI` (0x47C4D0)。签名研究文件夹（请参阅`LOCAL.md`）有`TypeUses.java`，其中列出了类型的每个使用。
- 成功的类型大小查找或 `validate_function_prototype` 回复并不表明签名解析器可以解析数据类型。验证器检查格式和约定，而不解析类型。 2026 年 10 月 2 日，两个 `GUID` 条目导致暂存的 `GUID *` 原型因 `Can't resolve datatype: GUID *` 而失败，尽管大小查找返回了 16 个字节并且预验证返回了 `valid: true`。 `search_data_types`暴露了两个名字； `get_struct_layout` 检查了唯一命名的现有 16 字节 `_GUID` 视图，其指针解析成功。检查兼容的唯一类型并排练实际写入；保留不明确的别名，而不是删除或重新创建它们。 `validate_data_type_exists` 在 2026 年 10 月 8 日对现有类型回答为 false；使用`search_data_types` 测试是否存在（`pattern=`，一个大`limit`，名称完全匹配）。 `get_type_size` 不区分大小写地匹配名称，并用它找到的类型进行答案：在 2026-10-08 `point2d` 给出了 `Type: Point2D`，`bool`、`byte` 和 `uint` 给出了 Windows typedefs `BOOL`、`BYTE` 和 `UINT`。 `Type:` 回复仅在完全重复该名称时才确认该名称。
- `set_function_no_return` 使反编译器在调用 (`/* WARNING: Subroutine does not return */`) 处结束每个调用者的路径，并删除仅在其之后到达的块。它还删除了反编译器错误地将错误分支折叠为始终采用的实时代码。当函数将 ECX 中的堆栈对象地址传递给没有原型的被调用者时，就会发生这种情况：反编译不会显示被调用者写入该对象。以这种方式标记 `_com_issue_error` 会花费 12 个调用者代码。原型可以做同样的事情：只需输入`_com_issue_error`，调用之后的堆栈就会被跟踪，并且两个调用者会丢失块。在暂存副本上，标记不会更改服务器解析到该函数的间接调用。在写入之前比较调用者对副本的反编译。
