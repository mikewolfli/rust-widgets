# BLUE35 — 各平台与控件体验测试补齐计划

> **目标**：仿照 BLUE32 的分层、螺旋式结构，按当前 `src/platform/`、`Platform` trait、
> 设备 profile、构建 feature 与已有本地平台门禁，制定覆盖平台契约、交叉编译、
> 原生运行、宿主集成、真实设备，以及控件外观与布局协作的可执行测试计划。
>
> **适用范围**：本文件定义测试设计、执行方法、结果判据和验收要求，并根据
> [执行日志](../log/log-20261225-1.md) 及 [2026-12-31 执行日志](../log/log-20261231-1.md)
> 标记已完成及部分完成的工作。
> 详细命令、输出、失败与环境条件仍以日志为准；本文件不替代测试报告。
> 平台方法、后端和能力范围以
> `docs/plans/platform_facts_matrix.md`、`docs/plans/platform_capability_matrix.md`
> 与实际实现为测试输入，矩阵由其生成器维护。

---

## 目录

- §1 目标、原则与扫描边界
- §2 平台测试目标与可复用测试资产
- §3 常见覆盖盲区与风险
- §4 通用测试契约与证据等级
- §4.4 控件外观、布局与三类体验测试
- §4.5 按 OS、后端和 profile 分列的执行计划与进度
- §4.6 mini 与 LVGL 的对标测试
- §5 共享测试任务与原始验收要求 P0–P8
- §6 平台 × 能力验证矩阵
- §7 本地测试、门禁与工具改造要求
- §8 缺陷闭环纪律
- §9 结果判定与文档边界
- §10 测试指南维护条件
- §11 测试 × OS/profile 完成情况矩阵

---

## §1 目标、原则与扫描边界

### 1.1 目标

本计划指导测试如何证明以下事实，而不是要求把每个 trait 方法在每个 OS 上机械重复一遍：

1. 每个支持的目标能选择正确后端，不会静默落入错误后端或 stub。
2. `Platform` 统一契约在各后端真实兑现；能力旗标、默认值和实际行为一致。
3. 纯逻辑、状态后端、目标编译、原生运行、设备/模拟器与真实系统服务各有对应证据。
4. 平台差异被诚实表达；不支持的能力不会伪报成功，降级路径可见且有测试。
5. 新后端、新 trait 方法、新 feature、新 target 都能自动进入验证矩阵，减少手工矩阵漂移。
6. 除控件功能测试外，验证每个控件的外观状态、组合布局适配和实际宿主体验，并分别衡量用户、
   开发者和 AI agent 的体验质量。

### 1.2 范围

| 纳入层 | 代表范围 | 测试目标 |
|---|---|---|
| 统一契约 | `src/platform/types/traits.rs`、`values.rs`、`contract_tests.rs` | 生命周期、ID、能力缺省、未知 ID、错误与退化行为 |
| 共享运行时 | `runtime.rs`、`state.rs`、`state_impl.rs`、`stub.rs`、`portable/` | 后端选择、状态一致性、surface/window/frame 协作 |
| 桌面后端 | Windows、macOS Cocoa、macOS objc2、Linux GTK/X11、Wayland、Redox | 原生窗口、显示、输入、剪贴板、绘制/呈现等实际接线 |
| 移动端与设备端 | Android、iOS/UIKit、Harmony、Embedded/Mini | JNI/UIKit/ArkUI 接口、surface 生命周期、设备 capability 与 profile |
| 浏览器端 | WASM/Web APIs | 浏览器运行时、事件/Canvas/剪贴板能力边界与降级 |
| 横切能力 | IME、clipboard、accessibility、DPI/displays、system environment、printing、GPU/presentation、menus、文件选择、DnD、main-thread、lifecycle | 逐项核实 capability 与真实实现 |
| 集成工程 | C ABI/JNI、测试 APK/应用、examples、本地平台门禁 | 构建产物与运行时接口端到端一致 |
| 控件体验 | 全部已注册控件的外观基线、关键状态、布局容器协作与真实宿主组合 | 在功能断言之外验证视觉清晰度、布局适配、可组合性与机器可发现性 |

不把“所有控件在所有平台都应有原生控件”作为要求。控件体验测试验证控件实际渲染与布局引擎、
主题及平台承载面的协作；不要求为每个 OS 建立重复控件实现。平台独有的视觉差异需有明确依据，
不能用平台差异掩盖溢出、遮挡、不可读或交互命中区错位。

### 1.3 强制原则

- 遵守 `docs/plans/principle.md`，尤其是平台隔离、真实 capability、profile 命令、
  超时、host-limited SKIP、独立修复证据与不得静默失败等原则。
- 操作系统相关断言只能位于平台后端测试或明确的 host integration test；上层共同行为用
  `StubPlatform`/测试平台，不靠 `cfg(target_os)` 复制业务逻辑。
- 所有测试和门禁均在本地执行，不使用 GitHub Actions 或其他远程自动化；按当前宿主及
  已具备的 SDK、target、显示服务、模拟器或设备选择平台相关测试。
- 与 OS 无关的共享逻辑和契约测试在一次验证中只执行一次；平台相关测试独立执行，
  不等待其他系统完成，也不因其他系统缺失阻塞共享测试或后续阶段。
- 测试运行输出必须区分 `PASS`、`FAIL`、`SKIP(host-limited)` 与 `NOT-RUN`；
  计划中的状态须注明适用范围，并能追溯到日志中的实际运行结果。
- “源码编译成功”只证明可编译；“状态对象测试通过”只证明状态实现；二者都不能标为
  原生运行通过。
- 不支持是合法结果，但必须是稳定、可查询、与实现一致的明确结果。
- 新增测试先复用 `Platform` trait、现有 contract tests、backend private instance、
  `with_platform` 和现存平台应用/门禁，不创建第二套平台测试框架。
- 计划信息不足时，结合现有实现、契约与跨平台影响仔细分析并比较方案，说明依据后
  选择最佳完整方案，实施、接线并验证；不得因追求最简而省略必要能力或以未验证
  结果宣称闭环。

---

## §2 平台测试目标与可复用测试资产

### 2.1 平台后端与目标族

平台实现和编译选择以 `src/platform/mod.rs`、`runtime.rs` 与 build feature 为准；
测试设计应覆盖以下实际存在的后端/运行环境：

| 平台/后端族 | 测试目标 |
|---|---|
| Windows | `src/platform/windows/`；具备 Windows 环境时运行 desktop lib tests，有交叉工具链时执行 Windows cross-check |
| macOS Cocoa 与 objc2 | `src/platform/macos/`、`src/platform/macos_objc2/`；具备 Apple 环境时分别测两后端和 iOS Simulator |
| Linux GTK/X11 | `src/platform/linux/`；具备 GTK 依赖与显示环境时执行相关 check、clippy、tests 与重复运行 |
| Wayland | `src/platform/wayland/`；有 compositor 运行脚本、剪贴板外部粘贴测试和交叉编译路径 |
| Android | `src/platform/android/`、`android_jni.rs`；Android ABI 构建、JNI/APK 校验、emulator e2e |
| iOS/UIKit | `src/platform/ios/`；iOS device target 编译与 Simulator app e2e |
| Harmony | `src/platform/harmony/`；专门 SDK/target cross-check 和 backend tests |
| WASM | `src/platform/wasm/`；wasm target 编译、Node 逻辑运行测试 |
| Redox | `src/platform/redox/`；单独 cross-target 检查，运行时受目标环境限制 |
| Stub / Portable / Mobile extension | `stub.rs`、`portable/`、`mobile.rs` 及 trait 默认实现；支撑共享契约和降级行为 |

Apple Cocoa 与 objc2 是两个不同后端，不得以一方的测试替代另一方；
Wayland 与 GTK/X11 也分别验证。Android 的不同 ABI、iOS device 与 Simulator target
属于不同测试目标，不以其中一格替代其他格。

### 2.2 已有测试与工具（优先复用）

| 可复用资产 | 测试用途 |
|---|---|
| `src/platform/contract_tests.rs`、`teardown_tests.rs`、`tests.rs` | 公共 trait 契约、未知 ID、创建/销毁、状态与能力一致性 |
| 后端局部测试 | `linux/tests.rs`、`windows/tests.rs`、`macos/tests.rs`、`macos_objc2/tests.rs`、`wayland/tests.rs`、`harmony/tests.rs`；Android/iOS 部分测试位于 `platform_impl.rs` |
| backend 事实矩阵 | `tools/generate_platform_facts_matrix.py` / `check_platform_facts_matrix.sh`：从 trait 与实现生成各方法覆盖矩阵 |
| capability 矩阵 | `tools/generate_platform_capability_matrix.py` / `check_platform_capability_matrix.sh`：控件与平台 capability 文档一致性 |
| 后端选择 | `tools/check_target_backend_selection.sh`：检查 target 到具体 backend 的选择 arm |
| 实现分类/创建覆盖 | `check_platform_impl_matrix.sh`、`check_platform_create_coverage.sh` |
| profile 与 target | `check_profiles.sh`、`check_profile_target_matrix.sh`、`check_platform_impl_matrix.sh` 及独立 cross scripts |
| Linux/Wayland 运行 | 本地 GTK 和 Wayland 测试；具备 compositor 时测系统剪贴板 |
| Apple 运行 | 本地 Apple 环境中验证两种 macOS backend、UIKit Simulator app 和可用 Apple target |
| Android 运行 | 本地具备 SDK 和模拟器/设备时验证 APK/JNI 与 Android e2e |
| Harmony/Windows/Redox/WASM | 各自 cross check；Windows 原生测试、WASM Node 测试；Harmony/Redox 运行时仍需各自环境 |
| 运行时证据 | `check_present_matrix.sh`、`run_present_macos.sh`、Android/iOS/Wayland test-app scripts |

执行时先确认每项资产实际覆盖的断言和运行级别；不得仅凭文件或脚本存在推断测试覆盖。
BLUE35 的重点是区分命令实际证明的内容、静态/交叉编译与真实运行的边界，并复用可本地运行的资产。

### 2.2.1 测试组合输入与矩阵名称

测试格由目标三元组、一个或零个 device profile、feature 的依赖闭包、选中的 backend 和
运行级别共同标识。profile 分别使用 `--no-default-features --features <profile>`；
无 profile 是独立格，不能与 `mini` 或 `embedded` 混同。feature 组合必须满足 Cargo
依赖及目标约束；不兼容组合单独验证预期失败或能力缺失，不推定任意 feature 的笛卡尔积均合法。
每格先核对 `build.rs` 的 cfg 别名和 `src/platform/runtime.rs` 的构造条件，再核对
该格的断言与预期；运行级别不足时不得以其他格代替。

`mini` 的目标是面向 MCU、裸机与 RTOS 的低内存核心，GTK/Wayland 仅是可选宿主；
`embedded` 则保留 `std` 和现有 runtime，不能将两者互相替代。当前 hosted mini 仍
链接 `std`，真实裸机编译尚未通过；host profile 的通过结果不证明裸机或 RTOS 支持。
声称 RAM 优于 LVGL 前，须在相同硬件、界面功能、像素格式和刷新率下，实测静态
RAM、峰值堆和栈以及帧缓冲；不得以局部临时缓冲大小代替完整应用内存。

下表中 OS backend 行均指非 `mini`、非 `embedded` 的配置；还须满足相应构造函数
对 `harmony` feature 和目标环境的选择条件。

| 目标及选择条件（feature 组合须先验证） | 预期选择或边界 | 要区分的证据 |
|---|---|---|
| `embedded` profile | `embedded-runtime-stub`；不是目标 OS 的原生 backend | profile 编译、stub contract |
| `mini` profile | `alloc_frugal`；不使用普通 platform singleton | profile 编译及该 profile 的测试 |
| Windows，非裁剪 profile | `WindowsPlatform` | cross 与 Windows native 分开 |
| macOS，`macos` feature | objc2；`objc2-macos` 是启用 `macos` 的别名 | cross 与 objc2 native 分开 |
| macOS，无 `macos` 且有 `cocoa-legacy` | Cocoa；`desktop` 的依赖闭包包含 `cocoa-legacy` | cross 与 Cocoa native 分开 |
| macOS，无上述两个 feature | 明确的 macOS stub fallback | 编译/contract，不标为 native |
| Unix desktop，`wayland-native` 且会话被识别为 Wayland | `WaylandPlatform` | 后端选择、live compositor 与外部服务分别验证 |
| Unix desktop，未选中 Wayland | `LinuxPlatform`；`gtk-native` 决定相关 GTK 路径是否编译 | state、GTK compile 和 GTK live 分开 |
| Android | `AndroidPlatform`，包括启用 `harmony` feature 的配置；`android-jni` 的 bridge 另测 | 各 ABI cross、bridge、emulator/device 分开 |
| Apple UIKit target | `IosMobilePlatform`；`ios-uikit-ffi` 的 bridge 另测 | device target、simulator target 和 simulator runtime 分开 |
| OpenHarmony target 或适用的 `harmony` preview feature | `HarmonyPlatform` | cross、preview state 和设备 runtime 分开 |
| Redox | `OrbitalPlatform` | cross 与 Orbital runtime 分开 |
| wasm32 且启用 `wasm`、未启用 `harmony` | `WasmPlatform` | cross、Node 纯逻辑与浏览器 runtime 分开 |
| 不匹配已选择 backend 的目标 | `unknown-runtime-stub`，以构造条件为准 | fallback contract，不标为 native |

同一 profile 的 feature 闭包仍可能改变 backend；例如 Wayland 会话选择与
`wayland-native` 同时有关，Apple 两个 backend 的选择与 feature 优先级有关。
组合格可由 `check_profile_target_matrix.sh` 的具名格、对应 cross script 和本地运行入口
推导；这些入口没有列出的目标或 feature 不因脚本通过而自动获得证据。

不能从单个选择条件推定 feature 任意组合均有效。Android 上的 `harmony` feature
不替换 Android backend；非 Android 的 `harmony` preview 优先于 `wasm` backend。
两种组合分别编译并在对应运行环境核对实际构造结果，不能仅凭源码条件记为运行通过；
其他不兼容组合仍须按 P2-05 检查。

`check_profile_target_matrix.sh` 的基本输入如下；每格均是 `cargo check`，预期仅为
指定配置编译通过，不能推断链接或 runtime 通过。profile 字段为 `—` 的格不启用
device profile；feature 列是传给 Cargo 的入口，实际闭包由 `Cargo.toml` 决定。

| 格 | target | profile | 显式 feature |
|---|---|---|---|
| host profiles | rustc 报告的 host | desktop、tablet、mobile、embedded、mini 各一格 | 对应 profile |
| registryless | rustc 报告的 host | — | `android` |
| desktop@windows | `x86_64-pc-windows-msvc` | — | `windows,controls-custom,controls-native` |
| embedded@windows、mini@windows、tablet@windows | `x86_64-pc-windows-msvc` | 分别为 embedded、mini、tablet | 对应 profile |
| desktop@linux-gnu | `x86_64-unknown-linux-gnu` | — | `wayland-native` |
| ios@ios | `aarch64-apple-ios` | mobile | `ios-uikit-ffi,mobile,controls-custom,controls-native,serde,serde_json` |
| android@android | `x86_64-linux-android` | mobile | `android-jni,jni,mobile,controls-custom,controls-native,serde,serde_json` |
| harmony-preview@android | `x86_64-linux-android` | — | `android,harmony` |
| harmony@ohos | `aarch64-unknown-linux-ohos` | — | `harmony` |
| wasm@wasm | `wasm32-unknown-unknown` | — | `wasm` |
| harmony-preview@wasm | `wasm32-unknown-unknown` | — | `wasm,harmony` |

mini 裸机另须覆盖具备 32 位 CAS 的 `thumbv7em-none-eabihf` 和缺少 CAS 的
`thumbv6m-none-eabi`；后者还须接入并验证适用于具体板卡或 RTOS 的临界区
实现。裸机编译通过不等于链接、任务切换、中断安全或硬件输入输出通过。
上述两格目前不在该脚本的基本输入中，须独立执行并如实记录。

两个生成矩阵的列不能直接当作一一对应的运行证据：

| capability matrix 旧列 | 测试设计中需分别核对的事实矩阵/后端目标 |
|---|---|
| Windows | Windows |
| Linux/X11 | GTK/X11；并核对是否实际启用 GTK |
| macOS | macOS cocoa、macOS objc2 |
| Wayland | Wayland；另核对 live compositor |
| Mobile | Android、iOS；分别核对 JNI/UIKit 与运行条件 |
| Harmony | Harmony；区分 preview 和目标设备 |
| Embedded/Stub | embedded profile 与 stub；`mini` 单独按其 profile 验证 |

旧表未单列 WASM、Redox；应使用 facts matrix 和各自入口单独验证，不能从上述列推断
其运行结果。capability matrix 是控件路由描述，不是 backend 服务能力或设备实测矩阵；
facts matrix 的 override 分类也不是行为测试证据。

测试入口按实际断言分类：`check_platform_facts_matrix.sh` 检查生成结果同步，
`check_platform_capability_matrix.sh` 检查控件矩阵和生成结果，
`check_target_backend_selection.sh` 检查源码中的构造形状；它们均不证明实际构造类型或
native 行为。`check_profile_target_matrix.sh` 和各 cross script 的成功格仅证明所执行的
构建；`check_linux_gtk_check.sh` 仅证明指定 GTK 配置编译。后端单测须区分 state 与
实际 OS 路径，模拟器、compositor、浏览器或设备须确认启动和目标分支执行。
需要 SDK、target、显示服务或设备的入口，执行前检查对应条件，缺失时给出
`SKIP(host-limited)`、缺失项及复跑方式；尚未探测或运行的格标 `NOT-RUN`。

下列入口按实际调用及其可证明范围分类；它们不是自动运行清单，也不替代各阶段要求的
新测试。带内部超时的脚本直接运行，不再套外层 `timeout`。

| 入口与本地复跑命令 | 共享/专属与证据等级 | 前置条件、断言边界 |
|---|---|---|
| `. tools/lib_timeout.sh; rw_run_bounded 600 cargo test --offline --lib --no-default-features --features embedded platform::contract_tests::` | 共享 `contract` | 本地依赖已缓存；只验证被选中的 embedded/stub 公共契约，不证明系统服务 |
| `bash tools/check_platform_facts_matrix.sh`、`bash tools/check_platform_capability_matrix.sh`、`bash tools/check_target_backend_selection.sh` | 共享静态检查，非 runtime | 依赖仓库工具及生成器；分别检查事实表、控件 capability 表和构造形状，不证明运行时构造类型或服务行为 |
| `bash tools/check_platform_impl_matrix.sh`、`bash tools/check_platform_create_coverage.sh` | 共享静态检查，非 runtime | 分别分类平台工厂实现和核对工厂名称到 capability/别名的可解析性；不证明控件真实呈现 |
| `bash tools/check_platform_probe.sh`、`bash tools/check_platform_docs_truthfulness.sh` | 共享静态检查，非 runtime | 分别核对诊断入口的声明/调用形状及少量明确列出的文档声明，不证明诊断已经运行或覆盖全部文档 |
| `bash tools/check_profile_target_matrix.sh` | 各 profile/target 的 host check 或 `cross` | 对每格探测 Rust target；缺失格记录及安装提示不能当作编译通过 |
| `bash tools/check_profiles.sh` | 共享 profile 构建和定名测试，含部分 `cross` | 各步分别限定 profile 与 target，定名测试要求非零测试数；构建和所运行的测试分别计证据 |
| `bash tools/check_profile_builds.sh`、`bash tools/check_profile_behaviour_matrix.sh`、`bash tools/check_view_platform_gate.sh` | 共享 profile 构建/测试或静态检查 | profile 构建和执行、控件名称矩阵静态一致性、view 的编译可见性分别计证据；不证明 OS 服务 |
| `bash tools/check_android_cross.sh`、`bash tools/check_ios_cross.sh`、`bash tools/check_macos_cross.sh`、`bash tools/check_bsd_cross.sh` | 平台专属 `cross` | 安装输出所列 Rust target 及对应工具链依赖；部分缺失须保留缺格记录；编译不证明设备运行 |
| `bash tools/check_harmony_cross.sh`、`bash tools/check_redox_cross.sh` | 平台专属 `cross` | Harmony 需要 OpenHarmony SDK、`cargo-ohos` 和相应 target；Redox 需要 nightly 及 `rust-src`；缺失时按入口提示补齐后复跑 |
| `bash tools/check_linux_gtk_check.sh`、`bash tools/check_macos_backends_clippy.sh` | GTK 编译 / macOS 后端 Clippy，非 native | 分别需要 GTK 开发文件或 Apple Rust target；检查所选构建，不代表有显示会话或已运行系统服务 |
| `src/platform/contract_tests.rs`、`teardown_tests.rs` 与 `src/platform/<backend>/` 的局部测试 | 公共 `contract` 或平台专属 state/native | 依据编译配置及各测试真实分支分类；state 实例不能当作真实 OS 服务，native 路径需对应宿主和显示会话 |
| `tests/blue9_r6_platform_capability_test.rs` | 集成测试：文档结构与宿主 `contract` | `capability_matrix_*` 用例检查文档结构；`platform_contract_negotiation_works` 测当前构建的契约协商。运行 native 服务须另有相应 host 测试 |
| `tests/control_backend_named_creation_test.rs`、`tests/control_backend_routing_test.rs` | 共享控件创建/路由集成测试 | 受 profile 条件约束；创建与路由断言不等同真实窗口呈现，测试中提前返回的路径不能计为该路径通过 |
| `src/platform/darwin_probes_tests.rs` | Darwin 专属 `native` 系统探测 | 在适用 Darwin 宿主检查内存、电源和进程探测；不证明 AppKit 后端或界面运行 |
| `src/platform/docs_paths_tests.rs` | 共享文档 API 与控件行为测试 | 需要 `full_widgets`；只覆盖文档路径及相应控件行为，不证明 native 平台服务 |
| `bash tools/check_android_runtime.sh` | Android 专属 `simulator`/`device` | 需要 Android SDK、JDK、可用 AVD 或已连接设备；仅证明应用实际执行的 JNI probe |
| `bash tools/check_apple_native.sh` | 静态 FFI 检查与 iOS `simulator` | 需要 macOS、Xcode 和可用 iOS Simulator；显式跳过 iOS 不证明模拟器运行，也不证明两个 macOS backend 的 native 测试 |
| `bash tools/run_ios_clipboard_probe.sh` | iOS `simulator` 系统剪贴板 | 创建并删除本次专用模拟器；默认测 `mobile`，设置 `IOS_CLIPBOARD_PROFILE=mini` 测 mini。同应用验证 HTML、纯文本回退、自定义类型及拒绝路径，不替代跨应用粘贴、隐私授权或真机测试 |
| `bash tools/run_harmony_testapp.sh` | Harmony `device`/模拟目标的 embedded 程序 | 需要 SDK、`cargo-ohos`、`hdc` 和已连接目标；该 ELF 是 embedded profile，不证明 ArkUI/XComponent 呈现 |
| `bash tools/run_wayland_compositor_tests.sh` | Wayland 专属 compositor | 需要可执行的 Weston 及其依赖；脚本的获取模式可能安装或下载软件，执行前先核对环境与模式；常规测试后显式运行 ignored 的 live 绑定测试，缺少 live 日志或单项通过结果均为失败；无 compositor 负向测试在隔离子进程中执行 |
| `bash tools/run_wayland_clipboard_paste.sh` | Wayland compositor 与外部 clipboard | 需要 `cage`、`wl-copy` 和具有键盘的 seat；默认 X11 后端需可用显示，可用 `xvfb-run -a bash tools/run_wayland_clipboard_paste.sh` 隔离运行；纯 headless 无键盘时不满足前置条件。验证外部来源的首次粘贴，不替代全部 IME 或输入测试 |
| Wayland 外部剪贴板定点测试 | Wayland compositor 与跨进程 clipboard | 在隔离 compositor 设置 `RW_WL_COPY`、`RW_WL_PASTE`，使用 `cargo test --lib --no-default-features --features wayland-native platform::wayland::tests:: -- --ignored --test-threads=1`；默认测试将其标为 ignored，不计作通过 |
| Wayland 真实 IME 定点测试 | 隔离 compositor、输入法和虚拟键盘 | 在提供 text-input-v3 的隔离 Sway、私有 D-Bus 和私有 Fcitx5 拼音配置下设置 `RW_WTYPE`，运行 `cargo test --offline --no-default-features --features desktop,wayland-native --lib platform::wayland::ime::tests::live_ -- --ignored --test-threads=1 --nocapture`；验证已聚焦控件的输入法进入与拼音预编辑/提交，不替代其他输入法、控件或周边删除测试 |
| Wayland mini 窗口事件定点测试 | 隔离 Sway、虚拟键盘和 Sway IPC | 设置 `RW_SWAYMSG`、`RW_WTYPE` 和隔离会话的 `SWAYSOCK`，运行 `cargo test --offline --no-default-features --features mini,wayland-native --lib platform::wayland::platform_impl::mini_tests::live_compositor_events_reach_the_mini_host -- --exact --ignored --nocapture`；检查实际焦点、指定尺寸和关闭请求。mini 由宿主直接持有后端，在会话所属线程运行事件泵并通过 `poll_window_event` 消费窗口事件，关闭请求由宿主决定 |
| Wayland mini 并发窗口定点测试 | 隔离 compositor 和 `wl_shm` | 运行 `cargo test --offline --no-default-features --features mini,wayland-native --lib platform::wayland::platform_impl::mini_tests::live_ -- --ignored --test-threads=1` 中的并发建窗、运行中建窗与销毁、会话借出或加锁期间销毁测试；同一过滤器还包含上述真实窗口事件和 IME 用例，须满足其各自前置条件 |
| Wayland mini 真实 IME 定点测试 | 隔离 Sway、Fcitx5、D-Bus 和虚拟键盘 | 设置 `RW_WTYPE`，运行 `cargo test --offline --no-default-features --features mini,wayland-native --lib platform::wayland::platform_impl::mini_tests::live_mini_ime_reaches_host_owned_line_edit -- --exact --ignored --nocapture`；宿主注册处理器并将事件交付其直接持有的控件。验证拼音预编辑和提交，不替代周边删除、隐藏光标或其他控件的测试 |
| GTK 显示/无显示定点测试 | GTK native 或 state | 分别在具备 seat 的隔离显示和无显示环境运行 `platform::linux::tests::gtk_native_backend_lifecycle` 或 `gtk_state_backend_without_display`，均需 `-- --exact --ignored`；无 seat 的隔离显示另运行 `gtk_clipboard_without_seat_reports_unavailable`；默认测试将其标为 ignored |
| `bash tools/run_private_gtk_sway_tests.sh COMMAND ...` | GTK 隔离 Sway / D-Bus 宿主 | 设置 `RW_SWAY_ROOT` 指向含 Sway、swaymsg、wtype 的目录及所需动态库路径；`RW_TEST_KEYBOARD=1` 保持虚拟键盘连接。测试须显式选择 profile 和 ignored 用例；此环境的 GTK 信号测试不代替真实输入法 |
| GTK mini 真实 Fcitx5 定点测试 | 隔离 Sway、Fcitx5、D-Bus、GTK 模块和虚拟键盘 | 在上述驱动中设置 `RW_TEST_KEYBOARD=1 RW_TEST_FCITX5=1`，运行 `cargo test --offline --locked --no-default-features --features mini,gtk-native --lib platform::linux::mini::tests::live_fcitx_ime_reaches_a_mini_owned_line_edit -- --exact --ignored --test-threads=1`；键盘须在窗口创建和聚焦前注册，同一私有会话内连续运行两次，验证窗口重建、handler 注册前后能力状态及移除时撤销，并验证宿主直接持有的 LineEdit 收到拼音预编辑和提交；不替代输入期间键盘热插拔或其他输入法、控件、设备验证 |
| GTK mini 无显示 IME 定点测试 | 独立进程，无 X11、Wayland 和 session D-Bus | `env -u DISPLAY -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DBUS_SESSION_BUS_ADDRESS cargo test --offline --locked --no-default-features --features mini,gtk-native --lib platform::linux::mini::tests::mini_ime_handler_alone_does_not_claim_a_display -- --exact --ignored --test-threads=1`；确认仅有 handler 不会声称输入法能力 |
| GTK mini 无 seat IME 定点测试 | 私有 headless Weston，无 X11 和 session D-Bus | 设置 `XDG_RUNTIME_DIR` 为私有短路径、启动 `weston --backend=headless-backend.so --shell=kiosk-shell.so --socket=wayland-private --idle-time=0 --no-config`，在该 socket 上以 `GDK_BACKEND=wayland` 运行 `cargo test --offline --locked --no-default-features --features mini,gtk-native --lib platform::linux::mini::tests::mini_ime_handler_alone_does_not_claim_a_seat -- --exact --ignored --test-threads=1`；测试须先断言实际没有 seat |
| GTK mini IME 状态撤销定点测试 | 私有 GTK 显示和一个 seat | 分别运行 `platform::linux::mini::tests::mini_ime_capability_is_revoked_when_display_closes`、`platform::linux::mini::tests::mini_ime_capability_tracks_seat_signals`、`platform::linux::mini::tests::mini_ime_rejects_retained_bridge_after_seat_removal` 和 `platform::linux::mini::tests::mini_ime_seat_removal_defers_if_key_dispatch_is_busy`，各使用 `cargo test --offline --locked --no-default-features --features mini,gtk-native --lib` 及 `-- --exact --ignored --test-threads=1`，每项独立进程；忙碌用例还需在借用期间嵌套派发主循环并确认释放后清理。后面三项使用合成的 seat 信号，不替代真实 seat 热插拔 |
| GTK mini IME 失焦定点测试 | 私有 GTK 显示和键盘 | 使用上一行的 cargo 参数，独立运行 `platform::linux::mini::tests::mini_ime_focus_out_immediately_clears_gtk_context` 和 `platform::linux::mini::tests::mini_ime_focus_out_defers_if_key_dispatch_is_busy`；分别核对窗口失焦时立即关闭旧 GTK 输入上下文，以及上下文正被借用时延后安全清理 |
| GTK mini 帧更新重入定点测试 | 私有 GTK 显示 | 分别运行 `cargo test --offline --locked --no-default-features --features mini,gtk-native --lib platform::linux::mini::tests::mini_frame_update_rejects_reentrancy_and_window_destruction -- --exact --ignored --test-threads=1` 和同参数的 `platform::linux::mini::tests::mini_frame_update_allows_reentrant_gtk_draw`；验证销毁后不报成功、重入 draw 不跨 FFI panic，且后续 draw 能输出像素 |
| GTK DPI 定点测试 | GTK native 显示比例 | 在有认证的隔离显示中，分别设置 `GDK_SCALE=1 GDK_DPI_SCALE=1` 与 `GDK_SCALE=2 GDK_DPI_SCALE=1.5`，运行 `cargo test --lib --no-default-features --features desktop,gtk-native platform::linux::tests::gtk_dpi_scale_tracks_live_monitor -- --exact --ignored --nocapture`；要求监视器实际比例匹配整数设置，并核对测量值，不替代真实多显示器测试 |
| GTK 窗口重绘定点测试 | GTK native drawing | 在隔离显示环境运行 `cargo test --lib --no-default-features --features gtk-native platform::linux::tests::gtk_native_window_damage -- --exact --ignored`，单独验证窗口坐标，不要求剪贴板可用 |
| GTK 文件选择器定点测试 | GTK native chooser | 在隔离显示环境运行 `cargo test --lib --no-default-features --features gtk-native platform::linux::tests::gtk_native_path_picker_cancels -- --exact --ignored`；自动取消三种用途，不替代真实用户选择路径的测试 |
| GTK 文件选择器选中路径测试 | GTK native chooser | 在有认证的隔离显示中设置 `RW_TEST_GTK_PICKER_DIR` 为本次专用空目录，运行 `cargo test --lib --no-default-features --features desktop,gtk-native platform::linux::tests::gtk_native_path_picker_returns_selected_paths -- --exact --ignored`；程序化选择打开文件、保存路径与目录并核对返回值，不替代人工交互 |
| GTK IME 回调定点测试 | GTK native commit 接线 | 在有 seat 的隔离显示运行 `cargo test --lib --no-default-features --features gtk-native platform::linux::canvas::tests::gtk_ime_commit_reaches_a_focused_text_widget -- --exact --ignored`；程序化发出 `commit` 信号，不替代真实输入法和组合文本测试 |
| GTK IME 窗口归属定点测试 | 隔离 GTK 显示和 seat | 运行 `cargo test --offline --lib --no-default-features --features desktop,wayland-native platform::linux::canvas::tests::gtk_ime_stale_window_commit_does_not_reach_new_focus -- --exact --ignored`，核对旧窗口的提交及预编辑信号不会进入新窗口；另运行 `gtk_ime_resolves_a_field_inside_a_mounted_surface` 验证 surface 归属解析。这些程序化信号不证明同一窗口内输入法信号的焦点世代隔离 |
| GTK Fcitx5 组合输入定点测试 | 隔离 Sway、Fcitx5、D-Bus、GTK 模块和虚拟键盘 | 在私有会话中设置 `GTK_IM_MODULE=fcitx5`、`GDK_BACKEND=wayland` 和 `RW_WTYPE`，以 `desktop,wayland-native`、`embedded,gtk-native` 或 `embedded,gtk-native,wayland-native` 运行 `cargo test --offline --lib --no-default-features --features <features> platform::linux::canvas::tests::gtk_live_fcitx_pinyin_preedit_and_commit_reach_line_edit -- --exact --ignored --nocapture`；等待输入上下文就绪后由同一虚拟键盘输入拼音和空格，核对预编辑及唯一一次提交。embedded 测试直接实例化 LinuxPlatform，不改变默认 stub 选择；不替代其他输入法、显示后端或 IBus 桥真实引擎接线 |
| IBus 连接与输入能力定点测试 | 无 GTK 显示的隔离 D-Bus 契约 | 使用 `env -u DISPLAY -u WAYLAND_DISPLAY -u WAYLAND_SOCKET dbus-run-session --config-file=tests/fixtures/private-dbus.conf -- cargo test --lib --no-default-features --features embedded,linux-a11y platform::linux::platform_impl::tests::ibus_connection_alone_does_not_claim_host_input -- --exact --ignored`；模拟服务验证宿主主动提交、离线时保留已暴露的桥及失焦后的恢复，不替代真实 IBus 引擎和组合输入 |
| IBus 生命周期与焦点定点测试 | 私有 D-Bus 模拟服务 | 使用 `dbus-run-session --config-file=tests/fixtures/private-dbus.conf -- cargo test --offline --no-default-features --features embedded,linux-a11y --lib platform::ime_linux::tests::ibus_focus_notifications_follow_the_latest_focus -- --exact --ignored`；覆盖服务退出、名称释放、重启、延迟启动、客户端连接关闭与焦点及候选框状态恢复，不替代真实引擎输入测试。状态由工作线程定期探测，不保证 owner 变化后立即更新 |
| IBus 总线延迟启动及重启定点测试 | `dbus-daemon` 与私有 Unix socket | 运行 `cargo test --offline --no-default-features --features embedded,linux-a11y --lib platform::ime_linux::tests::ibus_recovers_after_session_bus_starts -- --exact --ignored`；测试自行创建并停止私有总线，验证配置的总线地址在桥创建时不可用、随后启动及重启的恢复，不访问用户会话 |
| IBus 排队按键超时定点测试 | 私有 D-Bus 模拟服务 | 运行 `dbus-run-session --config-file=tests/fixtures/private-dbus.conf -- cargo test --offline --no-default-features --features embedded,linux-a11y --lib platform::ime_linux::tests::ibus_expired_queued_key_is_not_delivered -- --exact --ignored`；验证已在队列中过期的按键不会随后发给输入法；不覆盖已发出但回复超时的按键 |
| Linux 无障碍对象导出定点测试 | 隔离 D-Bus 对象 | 使用 `dbus-run-session` 运行 `cargo test --lib --no-default-features --features embedded,linux-a11y platform::accessibility::linux::tests::exported_node_ -- --ignored --test-threads=1`；验证对象查询、更新、路径冲突、注销，以及所测属性、状态和信号的 wire 签名，不替代屏幕阅读器实测 |
| Linux 无障碍总线地址定点测试 | 隔离 D-Bus 地址 | 在私有 `dbus-run-session` 中分别设置 `AT_SPI_BUS_ADDRESS` 或既有 `AT_SPI_BUS`，并将会话总线地址设为不可用后运行相应的 `*_atspi_bus_address_exports_nodes_without_a_session_bus -- --exact --ignored`；再以无效地址运行 `invalid_explicit_atspi_bus_address_does_not_claim_export -- --exact --ignored`，不替代 registry 注册和屏幕阅读器实测 |
| Linux 无障碍总线发现定点测试 | 两条隔离 D-Bus 总线 | 以私有会话总线上的 `org.a11y.Bus` 测试服务返回另一条私有总线地址，运行 `session_bus_discovers_and_uses_the_accessibility_bus -- --exact --ignored`；以不可达地址另运行 `invalid_discovered_bus_does_not_claim_a_registry -- --exact --ignored`；测试服务不代替真实桌面服务 |
| Linux 无障碍真实 registry 定点测试 | 私有 D-Bus 与真实 registry | 在隔离的 `dbus-run-session` 中启动系统 `at-spi2-registryd`，设置 `AT_SPI_BUS_ADDRESS` 指向私有总线，运行 `platform::accessibility::linux::tests::real_registry_ -- --ignored --test-threads=1`；验证应用注册、树查询与销毁，不替代真实屏幕阅读器交互 |
| Linux 无障碍客户端定点测试 | 私有 D-Bus、registry 与 pyatspi | 以 `tests/fixtures/private-dbus.conf` 启动私有 `dbus-run-session`，设置 `AT_SPI_BUS_ADDRESS`、`AT_SPI_BUS` 为私有总线地址，`RW_TEST_PRIVATE_ATSPI=1`，`RW_TEST_PYATSPI_PYTHON` 为可导入 pyatspi 的 Python；以 `--exact --ignored` 运行 `isolated_pyatspi_discovers_application_and_nodes`，核对真实客户端树、父节点、索引、应用和角色。客户端诊断不可忽略，测试不替代屏幕阅读器语音交互 |
| Linux 无障碍缓存定点测试 | 私有 D-Bus 与测试自行启动的 registry | 同样配置私有总线和 `RW_TEST_PRIVATE_ATSPI=1`，以 `--exact --ignored` 运行 `isolated_cache_tracks_exported_node_lifecycle` 和 `isolated_cache_snapshot_stays_consistent_during_updates`，核对标准快照、并发更新及节点增删信号；再设置 `RW_TEST_PYATSPI_PYTHON` 并运行 `isolated_pyatspi_cache_tracks_dynamic_nodes`，显式启用客户端缓存，验证属性、重父、饱和和线程恢复。总线重启另运行总线重启测试；不替代真实屏幕阅读器交互 |
| Linux 已挂载按钮名称更新定点测试 | 私有 D-Bus 与测试自行启动的 registry | 同样配置私有总线和 `RW_TEST_PRIVATE_ATSPI=1`，使用 `desktop,linux-a11y` 以 `--exact --ignored` 运行 `mounted_button_name_change_reaches_atspi`；核对控件文本变更后的实际名称属性与事件。其他基础控件及 tooltip 另运行 `widget::a11y_submit::tests::`；不代表所有控件均已覆盖 |
| Linux 已挂载数值更新定点测试 | 私有 D-Bus 与测试自行启动的 registry | 同样配置私有总线和 `RW_TEST_PRIVATE_ATSPI=1`，使用 `desktop,linux-a11y` 以 `--exact --ignored` 分别运行 `mounted_progress_value_change_reaches_atspi`、`linked_numeric_value_changes_reach_atspi`，核对实际事件与桥快照；另运行 `widget::a11y_submit::tests::` 核对单向、双向、精度和延迟通知。事件不证明 AT-SPI `Value` 接口可查询或所有数值控件已覆盖 |
| Linux 无障碍事件队列定点测试 | 隔离 D-Bus 与按用例自行启动的 registry | 在禁用自动启动的私有 `dbus-run-session` 中设置 `AT_SPI_BUS_ADDRESS`、`AT_SPI_BUS` 及 `RW_TEST_PRIVATE_ATSPI=1`，运行 `queued_ -- --ignored --test-threads=1` 和 `stopped_event_worker_is_restarted -- --exact --ignored`；另运行 `overflow_coalesces_by_generation_in_last_update_order -- --exact` 与 `recovery_snapshot_replays_values_for_exported_nodes -- --exact`。重启测试核对停机期间更新的值事件；饱和时仅保留同节点代数和事件类型的最新状态，不证明逐事件恰好一次投递 |
| Linux 无障碍 registry 生命周期定点测试 | 私有 D-Bus 与测试自行启动的 registry | 在无现有 registry 的 `dbus-run-session` 中将 `AT_SPI_BUS`、`AT_SPI_BUS_ADDRESS` 指向该私有总线，设置 `RW_TEST_PRIVATE_ATSPI=1`；分别以 `--exact --ignored` 运行 `registry_restart_updates_capability_and_reregisters_application`、`registry_started_after_bridge_registers_existing_nodes` 和 `registry_started_after_widget_mount_exposes_the_mounted_widget`；测试只停止自行启动的 registry，不证明总线重连或屏幕阅读器交互。拒绝注册与退避另运行 `rejected_registry_registration_remains_unavailable_and_retries_with_backoff` |
| Linux 无障碍总线重启定点测试 | 测试自行启动的私有 D-Bus 和 registry | 创建仅本次使用的空临时目录，将 `RW_TEST_PRIVATE_ATSPI_BUS_PATH` 设为其中尚不存在的 `bus` 路径，将 `AT_SPI_BUS`、`AT_SPI_BUS_ADDRESS`、`DBUS_SESSION_BUS_ADDRESS` 均设为该路径对应的 `unix:path=` 地址；分别以 `--exact --ignored` 运行 `bus_start_and_restart_reexport_existing_nodes` 和 `bus_restart_restores_mounted_platform_widgets`。测试只停止自行启动的进程，验证节点与事件恢复，不替代真实屏幕阅读器交互 |
| Linux 无障碍延迟发现定点测试 | 禁止服务自动启动的两条私有 D-Bus | 两层 `dbus-run-session` 均使用 `tests/fixtures/private-dbus.conf`；外层地址传入 `RW_TEST_A11Y_BUS_ADDRESS`，内层设置 `RW_TEST_PRIVATE_ATSPI=1` 并清除 `AT_SPI_BUS` 与 `AT_SPI_BUS_ADDRESS`，运行 `late_bus_discovery_migrates_existing_nodes -- --exact --ignored`。验证无效发现地址不丢失旧节点、有效地址出现后迁移节点并清理旧对象，不替代真实桌面服务 |
| Linux / Wayland 外部打开定点测试 | 隔离处理器交接 | 在相应 feature 下运行 `platform::contract_tests::external_handler_handoff_and_missing_program_are_isolated`；子进程只使用临时 `PATH` 中的测试处理器或空目录，不调用用户桌面应用 |
| `bash tools/check_macos_canvas_lifecycle.sh` | macOS 专属 `native` 与 bitmap 单测 | 需要 macOS 和 AppKit 会话；Cocoa/objc2 生命周期、真实窗口上的程序注入触发器队列、通过 AppKit 程序设置内容尺寸触发的 resize 回调、跨线程 host-ID resize 路由与销毁清理、挂载画布无障碍属性探针与无窗口 bitmap 运算分别计证据；程序设置尺寸不代替手动拖拽，属性查询不代替 VoiceOver 测试 |
| `bash tools/check_present_matrix.sh` | macOS 专属 `native` 呈现；其余按输出 | macOS 须有可呈现的 AppKit 会话；Android/Harmony 设备枚举仅是可用性探测，不是呈现测试；零 probe 运行不能记为通过 |
| WASM target 的 `cargo check`、`tests/wasm_logic_suites_test.rs` 与浏览器测试 | 分别为 `cross`、Node 纯逻辑与浏览器 runtime | Node 入口为 `wasm-pack test --node --no-default-features --features wasm`，只测所列纯逻辑；交叉编译和 Node 均不能证明浏览器权限、事件或 Canvas；缺少实际运行入口/证据的格保持 `NOT-RUN` |

补充预检与复跑边界：

- Wayland 可先用 `command -v weston` 确认现成程序，再显式设置
  `WESTON_MODE=system WESTON_BIN=<已确认的程序路径>` 运行 compositor 脚本；不要因
  `auto` 模式可能获取软件而把未执行算作通过。外部剪贴板可在独立 Xvfb 中复跑。
- WASM Node 测试前分别检查 `command -v node`、`command -v wasm-pack` 和
  `rustup target list --installed` 中的 `wasm32-unknown-unknown`；缺失时记录原因，
  补齐对应工具后复跑上表命令。浏览器测试没有实际运行入口时保持 `NOT-RUN`。
- macOS、iOS、Android 和 Harmony 的运行结果必须包含各自实际 probe 输出；发现宿主、
  SDK、目标或显示条件不足时保留入口给出的缺失项及复跑命令，不把其他平台的结果代替。
  macOS 检测到 Darwin 仅说明 OS 条件，不证明存在可用 AppKit 图形会话。

### 2.3 测试结果判据

测试运行器或独立测试报告可使用以下结果标签。此表定义判据；执行状态另见 §4.5 和 §11：

| 结果 | 含义 | 能证明的范围 |
|---|---|---|
| `PASS(contract)` | 与 OS 无关的统一契约/状态逻辑通过 | 仅该契约 |
| `PASS(cross)` | 指定 target/profile/feature 真实编译通过 | 仅该编译格 |
| `PASS(native)` | 在对应本地 OS 环境运行后端测试通过 | 该环境中的已测行为 |
| `PASS(simulator)` | 模拟器/合成器实际启动且测试确实执行 | 指定模拟器能力 |
| `PASS(device)` | 真实设备/系统服务实测通过 | 仅标明的设备与能力 |
| `SKIP(host-limited)` | 前置探测缺少 SDK/设备/服务/显示会话 | 不证明目标行为 |
| `FAIL` | 测试已执行且断言/构建失败 | 证明该次测试未通过，需按 §8 处理 |
| `NOT-RUN` | 没运行或无证据 | 不得包装为 SKIP 或 PASS |

---

## §3 常见覆盖盲区与风险

### 3.1 设计测试时必须区分的边界

| 风险 ID | 容易产生的错误结论 | 计划落点 |
|---|---|---|
| P35-F01 | 跨编译不能证明 OS API 真正运行；状态 backend 通过也不能证明 native window/input/clipboard 工作 | P3、P4 |
| P35-F02 | Wayland 与 GTK 测试可能因 compositor/display 不可用而退回 state-only 或提前结束；默认通过不得掩盖没有执行 live 分支 | P4、P7 |
| P35-F03 | 平台矩阵中能力和方法维度都很宽；若每个 trait 方法变更仅更新静态表而没有行为测试，仍可能出现 capability 假报 | P1、P2 |
| P35-F04 | backend 选择、profile、target、optional feature 是正交维度，单独跑默认 desktop 会漏掉条件编译分支 | P2 |
| P35-F05 | 不同平台的运行测试可能分布不对称；存在真机/模拟器路径不表示输入法、显示变化、无障碍、打印等每项均已验证 | P4–P6 |
| P35-F06 | 缺少前置探测或明确的测试运行器结果时，环境不具备条件可能被误读为测试通过 | P7 |
| P35-F07 | generated matrix 可保持字节同步但语义列/后端维度仍可能过时或混并 | P1、P7 |
| P35-F08 | 原生事件循环、主线程、窗口销毁、surface resize、DPI/monitor change、剪贴板外部来源具有时序/资源生命周期风险 | P3–P5 |
| P35-F09 | GPU/present 的硬件能力、软件回退、真实窗口可呈现三个维度不能互相代替 | P5、P6 |
| P35-F10 | 公开绑定、JNI 导出和本地 API 的编译通过不等于 APK/App 真正调用到了 backend | P6 |

### 3.2 需要范围盘点而非预设结论的主题

每项以实际实现、已有 contract 和 capability 表为依据，确定“实现并测 / 明确不支持 /
受宿主限制 / 仅有统一默认”：

- 窗口创建、单/多窗口约束、窗口属性、关闭/销毁与重复销毁；
- surface mount/resize/unmount、窗口尺寸、重绘/局部失效、隐藏恢复；
- DPI、显示器枚举、窗口归属、display generation、safe area/text scale；
- 键盘、指针、滚轮、触摸/笔、DnD、菜单快捷键、主线程与事件循环；
- clipboard 本地 round-trip 与外部应用读写；IME composition/commit/cancel；
- 文件/颜色/字体对话框、打印、系统字体、locale/theme/accent/reduce-motion；
- accessibility capability 与真实 platform bridge；
- raw window/display handles、frame pacing/vsync、GPU adapter ladder/presentation；
- mobile Activity/View 生命周期、权限/配置变化、surface 丢失与恢复；
- WASM 浏览器安全模型、用户手势限制、异步 API 与不支持的系统服务。

---

## §4 通用测试契约与证据等级

### 4.1 公共 backend contract

共享契约在本地用 state backend 或 stub 执行一次；以下属性中涉及具体 backend 的部分，
仅在该 backend 的本地运行条件具备时独立验证：

1. `backend_name` 非空，family 与选择结果一致；能力声明与相应 method 的真实路径吻合。
2. 创建返回的 ID 非零且唯一；未知 ID 不会伪装成有效窗口/控件；销毁幂等且不会复用旧 ID。
3. 明确不支持的 method 返回诚实 absence/false/error；不会 panic、假造数据或静默表示成功。
4. 支持的窗口/surface 生命周期执行 create → mount → resize → invalidate → unmount → destroy，
   顺序错误有定义且资源最终释放。
5. 可选能力 default、显式 override 与 capability flag 一致；新加 trait method 必须有默认策略、
   适用后端清单、至少一个正向和一个不支持/错误路径验证。
6. 同一 backend 的测试使用 private/fresh instance；只有线程/进程全局资源必须串行时才用
   共享 guard，避免测试顺序决定结果。
7. 平台环境变量、runtime mode、语言区域和 display state 测试要恢复输入状态；不依赖系统当前时间、
   活跃窗口或用户剪贴板作为隐式 fixture。

后端之间允许的差异由能力矩阵声明，不允许测试通过“所有 backend 一律相同”掩盖合法差异。

### 4.2 主断言形状

每个平台能力至少选择适用的断言：

- **正向**：调用成功且可观察到副作用（返回对象、窗口状态变化、事件入队、文件/像素变化）。
- **反向**：未知 ID、缺失服务、不支持能力、被销毁对象、权限拒绝、错误输入不能伪装成功。
- **往返**：set/get、序列化/反序列化、surface 尺寸、clipboard payload、状态保存/恢复。
- **时序**：事件顺序、main-thread dispatch、cancel/quit、重建/恢复、并发交错。
- **跨实现**：共享纯逻辑契约只测一次；不同 backend 的实现差异只在相应本地环境检验。
- **视觉/帧**：不以“进程退出码 0”代替可见输出；有条件时比较像素/命令/实际 present 计数。

### 4.3 负向与失效注入

至少覆盖以下故障注入：空/未知/重复 ID、失效 surface、尺寸为零或极端、系统 clipboard 不可读、
无 display、无 IME bridge、无法创建 GPU adapter、线程不匹配、重复退出/销毁、权限拒绝、
外部服务未安装。每类测试必须验证明确的结果和资源收尾，而不只是 `catch_unwind` 未 panic。

### 4.4 控件外观、布局与三类体验测试

控件功能测试仍需证明输入、状态变化、事件和属性读写正确；它不能替代外观与布局测试。
每个已注册控件至少要有可复核的外观基线（复用现有 SVG snapshot / rendering census），
布局组合测试按控件族、布局容器和高风险边界覆盖；不要求对全部控件做所有状态、主题、
尺寸的笛卡尔积。矩阵必须能追溯到真实 `WidgetKind` 和可执行用例，新增控件自动进入盘点。

| 体验面 | 权重 | 分项与验证内容 |
|---|---:|---|
| 用户体验（UX） | **40%** | 外观与信息层级 15%：视觉状态清楚、图标/文字对齐、语义色与对比度可辨；布局与可读性 15%：不同尺寸、长内容、缩放下无裁切/重叠/错位，文本层级和间距稳定；交互与可达性 10%：焦点、禁用、选中、错误等适用状态可辨，命中区与可见控件一致，键盘/触摸路径可用 |
| 开发体验（DX） | **30%** | 组合与布局可预测 12%：控件可嵌入 Box/Grid/Flex/Flow 等适用容器，约束/尺寸提示行为一致；样式与主题一致 10%：公共样式、间距、密度、语义 token 有效且跨主题一致；文档与调试 8%：属性、限制、状态和布局行为有可复现说明，错误/不支持路径明确 |
| AI agents 体验 | **30%** | 机器可发现 12%：kind、属性、事件、命令、布局能力在 capability/schema/索引中准确可查；契约与实现一致 10%：生成器、设计器、运行时与文档的名称/类型/取值一致，负向情况不产生假成功；可生成且可验证 8%：有最小可运行示例、稳定 fixture/快照或自动断言，agent 可从公开元数据推导合法组合并通过本地检查 |

测试报告中的每个分项按 **0–5** 评分，并附可执行命令/用例、目标控件/组合和结果证据。统一评分锚点：
`0` 无实现或证据显示不可用；`1` 有实现但主要路径失效；`2` 可用但有重大体验缺陷；
`3` 基本可用、仍有明确缺口；`4` 表现良好且边界覆盖充分；`5` 表现一致、证据覆盖完整。
环境缺失记 `SKIP(host-limited)`，不得改记 0 或折算成高分。加权总分为
`Σ(适用分项权重 × 分项得分 ÷ 5) ÷ Σ(适用分项权重) × 100`，范围 0–100；
所有分项适用时即为按表中 UX 40%、DX 30%、AI agents 30% 计算。测试报告应保留控件级分项分数和失败证据，
再汇总控件族及总体分数，不得只报平均数而隐藏单控件缺陷。不能适用的能力写明理由并从该对象的分母归一化，
不得记作满分。评分结果属于测试报告，不回写到本计划。

评分是体验质量的补充视图，不改变 `PASS/FAIL/SKIP(host-limited)/NOT-RUN` 语义，也不替代功能测试、
快照门禁或最终验收：缺少必需外观基线、发现溢出/遮挡/不可读、功能回归或验证未运行，都不能凭加权总分判为通过。
本计划仅规定评分方法，不保存任一控件或控件族的实际得分。

**外观与布局最低覆盖面**：

- 默认、深/浅主题及控件实际支持的 hover、focus、pressed、selected、disabled、error、loading、
  empty 等状态；只对语义上适用的状态建用例，并注明其余状态不适用的原因。
- 同一控件在独立使用与嵌入适用布局容器时的尺寸/对齐；最小、常规和受限空间；长文本、
  空数据、极端数值、缩放/DPI、RTL（控件支持时）等易破坏布局的内容。
- 可复现的 SVG/帧或截图基线用于差异检测；同时以人工可复核清单评估层级、间距、密度、
  色彩对比与视觉一致性。仅“snapshot 字节相同”不证明美观、可读或可用；平台合成器差异也不能
  作为像素完全一致的判据。
- 组合体验的断言覆盖无裁切/重叠、内容与控件边界一致、布局变化后焦点/命中区域正确、
  隐藏/禁用不占用错误空间、尺寸变化后可访问文本及状态仍可辨。

---

### 4.5 按 OS、后端和 profile 分列的执行计划与进度

以 [日志](../log/log-20261225-1.md) 末尾已有记录为进度基线，2026-12-31 轮的 Linux
GTK/Wayland 记录见 [日志](../log/log-20261231-1.md)；较早的失败若日志随后明确
修复并复测，以后续证据为准，未复测或未闭合的问题不得抹去。各段只列该目标的差异、
当前证据和待办；§5 保留各原始 ID 的完整要求，§2.2.1 保留具体命令和前置条件。
涉及多个目标的原始条目仍是**一个执行批次**，按目标分别记录结果，不增加编号子批次；
共享测试一次执行，不因各 OS/profile 重复运行。缺设备不阻塞其他目标。

状态：**已完成**仅指写明范围内的任务已经验收；**部分完成**表示已有证据但仍有未闭合
要求；**待执行**表示该项没有足够证据。下述结果不是当前机器的实时状态，也不是将
交叉编译、预览状态或模拟器结果升级为真机通过。

#### 4.5.1 共享测试（不按 OS 重跑）

- **已完成**：B35-P0-01–P0-04 的测试输入、矩阵映射、证据等级与入口盘点；
  B35-P1-01 的 Stub window/surface 契约；B35-P1-02 的 trait 方法静态分类。
- **部分完成**：B35-P1-03 capability 双向契约仍有后端及设备缺口；B35-P1-04 的
  共享触发队列、本机适用项通过，但原生队列未全覆盖。B35-P1-05 的 trait/capability
  反向注入与本机静态门禁通过；B35-P1-06 的 Stub/Portable 缺失语义和 CPU fallback
  的本机检查通过，均不能替代其他目标行为。
- **已完成（共享范围）**：B35-P3-01 的队列会话/退出契约及其本机验证；各 OS 原生退出
  仍须分别验证。B35-P3-02 的共享 surface/repaint 契约及本机 hide/show 测试完成；
  各 OS native surface 另测。
- **部分完成**：B35-P3-03–P3-12 已有日志所列共享或本机验证，未覆盖的系统服务、
  设备、输入和用户交互仍按对应目标保留；B35-P5-09 和 P6-07 的全控件外观、布局与
  UX/DX/AI agent 评分验收尚未完成。
- **待执行**：B35-P7-01–P7-07 和 P8-01–P8-06 的完整稳定性、门禁及最终验收。
  全部原始验收条件仍见 §5，不因本节仅列摘要而减少。

#### 4.5.2 Windows

- **任务**：B35-P2-01、P2-03–P2-06；P3-01–P3-11 的适用系统服务；
  P4-01；P5-01–P5-09；P6-01、P6-04、P6-07；P7–P8。
- **部分完成**：日志第 89–90 批有 Windows 原生窗口、surface、键盘/快捷键及集成
  测试通过；Windows 多 profile 构建和后续交叉检查通过。此后剪贴板写入所有者、
  失败路径及 IME COM 守卫有修改，日志明确这些后续改动尚未做 Windows 原生验证，
  不以旧版通过结果覆盖。
- **待执行/未闭合**：在隔离环境复测当前剪贴板所有者、真实跨进程往返和失败路径、
  IME COM 生命周期、GPU/present 及 P4-01 其余原生要求；P3-01 后续退出接线未在
  Windows 原生运行验证。

#### 4.5.3 macOS — Cocoa

- **任务**：B35-P2-01、P2-04、P2-06；P3-01–P3-11；P4-02；
  P5-01–P5-09；P6-01、P6-04、P6-07；P7–P8。
- **部分完成**：日志第 214 批及后续 P3 续批记录真实 AppKit surface/resize、跨线程
  quit、单显示器及短时 present smoke；状态契约、字体和无障碍画布属性也有相应证据。
  P3-02 共享项完成，P3-03–P3-11 仅所列本机可验证范围通过。
- **待执行/未闭合**：混合 DPI 迁移与显示拓扑变化、系统剪贴板及跨应用交互、真实
  IME/键盘与菜单、原生设置通知、打印、VoiceOver 和人工拖拽等；不得用状态测试代替。

#### 4.5.4 macOS — objc2

- **任务**：B35-P2-01、P2-04、P2-06；P3-01–P3-11；P4-03；
  P5-01–P5-09；P6-01、P6-04、P6-07；P7–P8。与 Cocoa 独立验收。
- **部分完成**：日志记录独立的 AppKit surface/resize、跨线程 quit、单显示器、
  无障碍画布属性及短时 present smoke。第 139–141 批的空闲多帧失败和遮挡
  跳过原因尚未确定；后续短时通过不等于已解释或覆盖原来的 60 秒失败。
- **待执行/未闭合**：混合 DPI、拓扑变化、原生系统剪贴板、真实 IME/输入、
  系统设置通知、打印及 VoiceOver；完整呈现稳定性单独复验。

#### 4.5.5 Linux — GTK/X11

- **任务**：B35-P2-01、P2-03–P2-06；P3-01–P3-11；P4-04；
  P5-01–P5-09；P6-01、P6-04、P6-07；P7–P8。
- **部分完成**：日志有隔离 Xvfb/Weston 的生命周期、chooser、DPI、剪贴板和
  Fcitx5 定点结果，Linux AT-SPI 另有私有 registry/client 测试；部分环境使用
  GDK Wayland，不能记为 X11 原生验证。2026-12-31 轮在私有 headless Weston 的
  专用认证 Xwayland（不使用既有 `:0` 会话）中分别对 desktop 与 mini 配置执行
  P4-04 的原生项：窗口/surface 生命周期与重绘、display ID 与 DPI、chooser、
  剪贴板格式/外部 RTF/空文本与清空区分/watch 世代、真实 `run()` + 工作线程
  `quit()` + 重启（desktop 与 mini），各原生用例 `1 passed; 0 failed`；
  `check_linux_gtk_check.sh` 与严格 Clippy（无 lint 例外）通过，详见
  [2026-12-31 日志](../log/log-20261231-1.md)。
- **待执行/未闭合**：真实 IBus 引擎按键/preedit/commit（本机无 IBus daemon）、
  同窗口焦点世代、屏幕阅读器交互及 P2-01 逐 target/feature 运行选择矩阵；
  无 seat 环境的 GTK `gdk_seat_get_keyboard` critical 仍记录在日志中，不记为无告警。
  真实输入法 live 用例需隔离 Sway/Fcitx5/`RW_WTYPE`，本机不具备。阶段尚未验收。

#### 4.5.6 Linux — Wayland

- **任务**：B35-P2-01、P2-03–P2-06；P3-01–P3-11；P4-05；
  P5-01–P5-09；P6-01、P6-04、P6-07；P7–P8。
- **部分完成**：日志第 146–158、161、163 批记录 desktop、embedded、mini 的
  私有 Sway 原生窗口、外部剪贴板和 Fcitx5 测试；并发建窗及 mini 窗口事件的
  旧失败已有后续修复和复测。2026-12-31 轮在私有 headless Weston 13（kiosk shell）
  中运行 desktop/mini/embedded 三配置：非 ignored 套件（desktop/embedded
  `84 passed; 0 failed`，mini `61 passed; 0 failed`）、窗口/session/wl_shm 的
  ignored live 用例、外部剪贴板 4 项（隔离 Xwayland 嵌套 Cage），以及
  `run_wayland_compositor_tests.sh` 门禁通过；共享控件预编辑绘制断言
  `preedit_remains_visible_during_the_hidden_caret_phase` 3 项通过。证据只适用于
  所列 compositor、profile 和场景。
- **待执行/未闭合**：text-input-v3 非零周边删除和隐藏预编辑光标（计划未定义共享
  事件与 mini 宿主接口的表示，实现与协议同步尚未完成）；本批私有 Weston 未公告
  text-input-v3（`live_text_input_enters_a_previously_focused_widget` 实测失败于
  `text-input-v3 must be bound`），Cage 亦未公告该 manager，IME 正向与
  Sway/Fcitx5/`RW_WTYPE` 用例未运行；其他 compositor 与完整多显示器；
  Weston kiosk 并发崩溃内部原因仍未确定，不能因其他 shell 通过而关闭。

#### 4.5.7 Android

- **任务**：B35-P2-01、P2-03–P2-06；P3-04、P3-05、P3-12；
  P4-06；P5 中适用输入、呈现和时序；P6-02、P6-06、P6-07；P7–P8。
- **部分完成**：日志第 220 批四个 ABI cross 通过；JNI/IME 和生命周期已有宿主
  模拟测试，mini 的 Android 目标有链接证据。它们不证明设备上的 JNI、系统键盘
  或 Activity 生命周期。
- **待执行/未闭合**：连接并授权设备后，采用不覆盖既有应用与日志的方式验证 APK
  `.so` 装载、窗口/surface、输入/IME、剪贴板和前后台；日志中设备未连接时的
  `SKIP(host-limited)` 不算通过。

#### 4.5.8 iOS / UIKit

- **任务**：B35-P2-01、P2-03–P2-06；P3-03–P3-05、P3-12；
  P4-07；P5 中适用项；P6-03、P6-06、P6-07；P7–P8。
- **部分完成**：device 与 Simulator target cross 通过；日志第 128–132、221 批
  有 Simulator 应用探针、同应用剪贴板、DPI 与合成宿主回调证据。mini 的单独
  Simulator 测试不能代替 mobile 或真机。
- **待执行/未闭合**：真实键盘/IME、跨应用剪贴板和授权、触摸、suspend/resume、
  一帧真实呈现及真机验证。日志记录用户对无真机系统输入验证的跳过授权；
  该跳过不是通过，Simulator 证据仍保留。

#### 4.5.9 Harmony / OpenHarmony

- **任务**：B35-P2-01、P2-03–P2-06；P3-04、P3-05、P3-12；
  P4-08；P5 中适用项；P6-06、P6-07；P7–P8。
- **部分完成**：日志第 220 批三个 OHOS 架构 XComponent SDK 链接及符号检查通过，
  同次完整脚本因 Clippy 失败而未通过；第 223 批的 aarch64 对应 cross Clippy
  后续通过，不等同整脚本重跑通过。宿主回调和 lifecycle 为 preview 测试。
- **待执行/未闭合**：ArkUI/XComponent 的实际 surface、输入、剪贴板和设备生命周期；
  embedded ELF 不能冒充 ArkUI 呈现。无真机系统输入按日志中的授权跳过，不记为通过。

#### 4.5.10 WASM / 浏览器

- **任务**：B35-P2-01、P2-03–P2-06；P3 中浏览器适用的能力和异步退出；
  P4-09；P5 中适用项；P6-05、P6-07；P7–P8。
- **部分完成**：wasm target cross 和 Node 逻辑测试有证据；P3-01 的 Chrome
  headless RAF 退出/重启测试实际通过。Node 不证明浏览器权限、Canvas 或事件。
- **待执行/未闭合**：真实浏览器的 Canvas/ResizeObserver、pointer/touch、用户手势
  剪贴板、页面隐藏/恢复，以及 P6-05 的完整浏览器场景。

#### 4.5.11 Redox

- **任务**：B35-P2-01、P2-03、P2-05–P2-06；P4-10；适用的 P3、P5、P6、P7–P8。
- **部分完成**：日志第 220 批 x86_64 和 aarch64 Redox target type-check 通过。
- **待执行/未闭合**：Orbital 原生窗口、事件和生命周期；没有运行环境时保持
  `NOT-RUN`，cross 不替代 runtime。

#### 4.5.12 desktop profile

- **任务**：B35-P2-02、P2-04–P2-06，以及 §5 中适用的共享契约、控件、体验、
  构建和门禁；涉及 OS 的执行放在对应 OS 段。
- **部分完成**：日志第 219、223 批完成 macOS host profile 测试及适用构建/Clippy；
  P3 续批完成所列共享测试。2026-12-31 轮在 Linux host 对 desktop 配置分别以
  `desktop,gtk-native`（X11）与 `desktop,wayland-native`（私有 Weston/Cage）
  运行非 ignored 套件（Wayland `84 passed; 0 failed`）、GTK 原生用例与 Wayland
  live 用例，并完成相应严格 Clippy；其他 OS 的 desktop 环境独立按其证据判断。

#### 4.5.13 tablet profile

- **任务**：B35-P2-02、P2-04–P2-06；适用的共享控件/触摸、P5-09、P6-07 和 P7–P8。
- **部分完成**：日志第 219 批 macOS host profile 测试通过；第 171 批在隔离
  Linux 会话有 GTK/Fcitx5 定点通过。不同宿主结果分别计证据，不代表完整平台验收。

#### 4.5.14 mobile profile

- **任务**：B35-P2-02–P2-06；P3-12；适用的 P5、P6-06、P6-07 和 P7–P8。
- **部分完成**：日志第 219 批 macOS host 测试通过；iOS Simulator 和移动 target
  的具体证据见各 OS 段。host profile 测试不证明移动设备运行。

#### 4.5.15 embedded profile

**B35-PROFILE-EMBEDDED：部分完成。** 这是一个独立的完整 profile 测试批次，覆盖
B35-P2-02–P2-06、适用的 P3–P8 及下列范围。`embedded` 保留 `std` 与现有 runtime，默认选择
`embedded-runtime-stub`；直接实例化的 GTK/Wayland 后端不改变默认选择，也不是裸机保证。

| 测试范围 | 具体测试与验收 | 日志进度 |
|---|---|---|
| 构建和配置 | 使用 `--no-default-features --features embedded` 构建并运行实际选中的非零测试；核对依赖闭包、互斥 profile 和合法可选 feature；不支持的组合须明确报错，不靠全量 feature 代替 | **部分完成**：第 219 批 macOS host 的 profile 测试通过；第 217 批的 `embedded,advanced-widgets` 构建失败，兼容性仍须核对 |
| 契约与能力 | 检查默认 Stub 选择、window/surface、未知 ID、销毁、缺失服务、错误传播及 capability 不冒报；验证无 GPU 时软件回退而非伪造 GPU | **部分完成**：第 193 批 embedded contract `15 passed`；第 217 批 no-GPU fallback 定点通过；不证明系统服务 |
| 软件渲染与内存 surface | 验证创建、resize、局部失效、帧像素、边界尺寸、分配失败及销毁；失败保留旧帧，绘制记录不能冒充已呈现到设备 | **部分完成**：第 182 批 portable surface 测试 `8 passed`；真实目标显示输出及其余场景仍待验 |
| 输入与控件 | 分别验证键盘、触控/手势、焦点、禁用/只读、布局、控件状态和无效输入；实际宿主输入与 state 测试分开记录 | **部分完成**：第 177–178 批 event queue `16 passed`、`embedded,touch` 手势 `62 passed`；不证明触控硬件 |
| 宿主和系统服务 | 单独验证直接实例化的 GTK、Wayland 及所需 feature；检查窗口、绘制、剪贴板、IME、无障碍、销毁与错误路径，并核对实际后端 | **部分完成**：第 158、162、172–174 批记录隔离 Wayland、AT-SPI 和 GTK/Fcitx 定点结果；2026-12-31 轮 `embedded,wayland-native` 非 ignored `84 passed; 0 failed; 17 ignored`，私有 Weston 的 live 窗口/session/wl_shm 用例与嵌套 Cage 的外部剪贴板 4 项各 `1 passed; 0 failed`；真实屏幕阅读器、IME 正向及其他系统服务未闭合 |
| 绑定、时序与稳定性 | 验证裁剪配置的 C ABI/JNI 不支持语义、事件顺序、销毁竞态、长时间创建/释放与资源回收；明确测试所属宿主与设备 | **部分完成**：第 134 批裁剪 ABI 回归通过；完整原生生命周期与稳定性仍待验证 |
| 性能与资源 | 测量完整应用的内存占用、帧时间、刷新率及输入响应，记录环境、工作负载、采样与资源释放结果 | **未完成**：尚无完整应用性能与资源验收证据 |

优先复用日志中已执行的定点入口：`cargo test --offline --locked --no-default-features
--features embedded --lib platform::contract_tests:: -- --test-threads=1`、
相同配置的 `platform::portable::surface::tests`，以及按需启用 `embedded,touch`、
`embedded,wayland-native` 或 `embedded,gtk-native` 的对应测试。GTK live 测试须显式
满足显示、seat 和输入法前提；命令实际运行的 case 和结果以日志为准。

**出口**：表中适用场景的测试、负向路径、构建/门禁和真实宿主证据齐备，缺失环境
如实保留；不得仅因 host 单测通过，就宣布整个 profile 已完成。

#### 4.5.16 mini profile

**B35-PROFILE-MINI：部分完成。** 这是独立的完整 profile 测试批次，覆盖
B35-P2-02–P2-06、适用的 P3–P8 及下列范围；LVGL 对标只是其中一项。`mini` 面向
MCU、RTOS 和裸机的低内存核心是目标；当前 hosted mini 仍链接 `std`，GTK/Wayland
仅为可选 Linux 宿主，不是 mini 核心或设备运行的替代。

| 测试范围 | 具体测试与验收 | 日志进度 |
|---|---|---|
| hosted 构建和配置 | 使用 `--no-default-features --features mini` 构建并运行非零测试；分别核验 `touch`、可选 GTK/Wayland 和移动 bridge 等合法闭包与互斥配置 | **部分完成**：第 219 批 macOS host profile 测试通过；第 181 批 mini/touch/GTK/Wayland 组合检查通过；2026-12-31 轮 Linux host 分别构建并运行 `mini,gtk-native` 与 `mini,wayland-native`，后者非 ignored `61 passed; 0 failed`；不代表 MCU 构建 |
| 精简契约和资源失败 | 验证 Stub/Portable 缺失能力、未知 ID、事件队列关闭、分配失败、缓存和资源销毁；失败不得假报成功或丢失已有数据 | **部分完成**：第 177、182 批 mini event queue `15 passed`、portable surface `8 passed`；其余组合和并发边界待验 |
| 直接持有控件与输入 | 验证宿主直接持有的控件、事件顺序、触摸/手势、焦点、只读/禁用、IME 提交和拒绝路径；实际触控和软件注入分开计证据 | **部分完成**：第 178 批 `mini,touch` 手势 `62 passed`；2026-12-31 轮隔离 X11 执行 mini GTK 的座位信号/seats 移除/焦点丢失/显示关闭与 IME 能力断言，以及真实 `run()`/工作线程 `quit()`/重启，各 `1 passed; 0 failed`；未证明物理触控 |
| 帧缓冲与显示交付 | 验证像素、stride、裁剪、脏区域合并、重复 resize、分配失败、帧交付和关闭后清理；内存 surface 测试不冒充物理显示 | **部分完成**：第 182 批脏区域与帧缓冲定点通过；2026-12-31 轮 mini GTK 的 `mini_frame_update_*` 两项与 `gtk_native_window_damage` 在隔离 X11 实际通过；设备交付待验 |
| 可选 Linux 宿主 | 分别测试 GTK 与 Wayland 的窗口事件泵、焦点、尺寸、关闭、帧、IME、剪贴板、销毁及并发；确认宿主线程和实际 compositor | **部分完成**：第 161、183–189 批有隔离 Wayland/GTK 结果；2026-12-31 轮补齐 mini GTK 无显示 state-only 窗口回退、IME 能力前置条件与退出/重启，mini Wayland 的 live 窗口/session/wl_shm 用例及嵌套 Cage 外部剪贴板 4 项各 `1 passed; 0 failed`；第 199 批 GTK 虚拟键盘热插拔拼音回归仍失败（需 Sway/`RW_WTYPE`，本机不具备），异步普通按键跨会话隔离未闭合 |
| 裸机 target 与运行时 | 分别构建、链接并运行具备 CAS 和不具备 CAS 的实际目标；验证 allocator、时钟、阻塞/唤醒、任务隔离与无 `std` 依赖，禁止用 hosted 结果替代 | **未完成**：`thumbv7em-none-eabihf` 裸机编译仍失败；`thumbv6m-none-eabi` 因 `require-cas` 缺 CAS 失败 |
| 同步、中断与设备 | 先为具体板卡/RTOS 接入并验证适当临界区，再测试任务/中断交错、原子访问、输入与显示驱动、失败恢复及资源上界 | **未完成**：没有 critical-section 后端；现有 32 位 fallback 可能在中断重入时死锁，不宣称中断安全、RTOS 或裸机支持 |
| 完整应用内存与对标 | 实测静态 RAM、峰值堆和栈、帧缓冲及完整应用；按 §4.6 的 B35-LVGL-MINI 独立完成 LVGL 等条件对标 | **未完成**：第 181 批只是宿主对象静态大小，不是设备总 RAM 或 LVGL 实测 |

优先复用日志已有入口：`cargo test --offline --locked --no-default-features --features
mini --lib event::event_queue::tests -- --test-threads=1`、同配置的
`platform::portable::surface::tests`，以及 `mini,touch` 的 `gesture::` 测试；
可选宿主分别使用 `mini,wayland-native` 和 `mini,gtk-native` 的定点测试。裸机重新检查
`thumbv7em-none-eabihf` 和 `thumbv6m-none-eabi` 时须保留各自的真实编译结果。

**出口**：hosted 及适用设备的功能、负向、帧和资源测试分别通过，裸机/RTOS 与
中断安全仅在目标条件、接线及实测全部满足时声明；任何缺失或失败均不能由其他环境
或 LVGL 对标结果覆盖。

#### 4.5.17 无 device profile

- **任务**：B35-P2-01、P2-02、P2-05 及该配置下适用的共享 P3/P7/P8；
  无 profile 是独立配置，不等同 mini 或 embedded。
- **部分完成**：日志记录合法 `android` feature 配置和部分 backend/fallback 构造
  断言；其他适用 target 与 feature 组合仍须分别核验。

#### 4.5.18 Stub 后备

- **任务**：B35-P1-01、P1-06、P2-01 及适用共享 P3/P7/P8；验证缺失服务、窗口和
  surface 契约，不将 Stub 结果标为 OS 原生服务通过。
- **部分完成**：日志记录本机 Stub 生命周期和缺失能力测试；其他 target 下的适用
  fallback 构造与行为仍须验证。

#### 4.5.19 Portable 内存 surface

- **任务**：B35-P1-06 及适用共享 P3/P5/P7/P8；验证内存 surface 生命周期、
  重绘记录及能力缺失。
- **部分完成**：日志记录 portable 测试、缺失句柄及能力、CPU fallback 的本机证据；
  内存 surface 不等于像素交付设备或原生呈现。

### 4.6 mini 与 LVGL 的对标测试

目的不仅是比较单个结构体大小，还要在相同设备和同等界面功能下比较**完整应用**
的内存、行为与渲染。本对标仅适用于 `mini`，不把 hosted 结果当成 MCU、裸机或 RTOS
结果。执行时复用本计划的构建和测试入口；
目前没有已确认可直接运行的 LVGL 对标脚本，须先实现并记录可复跑的基准应用、驱动、
构建命令和采集方法，不能仅凭本节宣称存在门禁。

#### B35-LVGL-MINI — mini 与 LVGL

**状态：未完成。** 日志第 176–184 批记录了裸机编译失败及宿主对象静态大小；第 190 批
再次记录裸机失败。它们没有完整设备内存、相同工作负载或 LVGL 实测结果，不是对标通过。

1. 在具备等价运行条件的目标上分别构建 `mini` 与 LVGL 对照应用。先完成当前目标的编译、
   链接、启动与正确性测试，再进行测量；缺编译支持、板卡、分配器、驱动或安全的中断
   同步时，记录实际 `FAIL` 或 `SKIP(host-limited)` 及复跑条件，不以 hosted 代替。
2. 在同一硬件上执行下列共同工作负载：空闲基线；创建并展示相同数量的文本、按钮、
   滑块及进度控件；触摸或等价输入触发状态变化；连续局部刷新；销毁并重建界面。
   场景须固定控件数、文本、字体、图像资源、布局尺寸、状态序列、刷新区域及迭代次数。
   某功能一方不支持时单独标记差异，不能删掉该能力后声称完整场景等价。
3. 按下文统一口径分别实测完整应用的静态 RAM、峰值堆、各任务峰值栈、帧缓冲及
   去重后的 RAM 总量；另测 Flash/代码大小、启动时间、帧时间、实际刷新率和输入响应。
   可选测 CPU、功耗，须注明工具与采样方法。
4. 在相同场景、帧缓冲和可靠性条件下，逐档调整可用 RAM 预算，分别寻找能够完成全程
   工作负载的最小成功预算；记录失败档位、步长、布局、复测次数及失败原因。只报告
   测过的最小成功预算，不把它当作理论最小值，也不假设结果随预算严格单调。
5. **验收**：发布两份构建配置、测量数据、原始结果和复现命令；每个必要场景均通过
   行为与可见输出断言。仅当相同条件下的去重总 RAM 峰值**和**实测最小成功预算均
   小于 LVGL，才可对该硬件、场景和配置声称 mini 超越 LVGL 的 RAM 约束；否则如实
   报告差距，不改变这是设计目标而非当前能力的表述。不得用失败的目标编译冒充对标。

#### 统一对标口径和结果判定

- **锁定条件**：同一硬件、时钟、电源模式、显示与输入设备、操作系统/RTOS（若有）、
  编译目标和优化级别；记录编译器及两库版本/提交、feature、裁剪项、构建命令、
  链接脚本、内存布局、后端、分配器、日志和诊断配置。每次固定分辨率、像素格式、
  单/双缓冲策略、刷新区域策略和目标刷新率，并实测实际刷新率；无法统一之处必须
  单列差异，不得称完全等价。
- **正确性先于性能**：固定相同输入轨迹与期望状态，检查控件事件、文本、布局边界、
  更新和销毁；保存可复核的实际帧/截图。字体栅格化或抗锯齿差异须说明并设定预先
  记录的比较方法，不能以只启动或只退出码为零代替显示与行为通过。
- **RAM 计量**：静态 RAM 用链接 map/段和实际保留区域核对；堆跟踪分配器及其高水位、
  元数据和失败；各任务栈用高水位或等效测量，含中断栈并说明未覆盖范围；帧缓冲记录
  个数、格式、stride、容量及其所在内存区域。按实际地址区间和占用时序去重，已计入
  静态或堆的帧缓冲、预留堆/栈不得再次相加。能采集同步高水位时报告真实总峰值；
  否则报告各项高水位及保守上界，不把非同时峰值之和称为实测同时峰值。
- **性能与可复现性**：每项先预热并记录预热、采样时长与次数，至少独立冷启动 3 次；
  输入路径至少执行 100 次确定性操作，报告计数、帧时间及输入响应的中位数、P95、
  最差值和丢帧/错误数，并记录计时器精度和测量开销。刷新率以实际完成的帧数和
  计时区间计算，不以配置的目标 FPS 替代实测 FPS。比较中必须保留每次结果和失败。
- **阶段划分**：可先在同一 hosted 环境验证夹具及计量，但需标为 host-only；真正
  的设备结论只能来自对应设备上实际执行的完整比较。记录 `PASS`、`FAIL`、
  `SKIP(host-limited)` 或 `NOT-RUN`，包含缺失条件；无法测量的维度不能记为零或通过。
- **证据产物**：在测试报告中保存两方源码版本、配置、构建命令、硬件信息、每次
  原始采样、汇总表、内存 map/计量方法、场景输出、差异与限制；计划矩阵只汇总状态
  并链接报告。历史 [BLUE13](archive/blue13.md) 的预估不是本次测量基线。

---

## §5 共享测试任务与原始验收要求 P0–P8

> 每层设入口、交付项和出口；发现缺陷按 §8 修复后回到 P0 冒烟。层内先做小而敏感的测试，
> 仅在阶段出口执行当前环境适用的门禁组合，最后执行本地最终验证。
> 下图是各类工作的组织顺序，不是跨平台执行屏障：某平台缺少条件时按测试结果判据处理，
> 共享测试及后续阶段不等待所有平台测试完成。

```mermaid
flowchart TD
    P0[P0 清点与基线] --> P1[P1 trait 契约]
    P1 --> P2[P2 target/profile/feature]
    P2 --> P3[P3 平台服务单项]
    P3 --> P4[P4 native backend 集成]
    P4 --> P5[P5 图形/窗口/输入时序]
    P5 --> P6[P6 bindings 与应用端到端]
    P6 --> P7[P7 稳定性/host-limited/本地门禁]
    P7 --> P8[P8 文档/追踪/最终验收]
    P8 --> REVIEW[检查测试设计与断言完整性]
    REVIEW --> P0
```

### P0 — 平台事实与测试入口盘点

| ID | 范围 | 验收 |
|---|---|---|
| B35-P0-01 | 从 backend 构造、target 选择、profile/feature 入口与测试入口推导测试组合 | 定义“backend × target × profile × feature × 运行级别”的测试输入及各组合的预期行为；执行状态与证据分别见 §4.5、§11 和日志 |
| B35-P0-02 | 核对 `platform_facts_matrix.md` 和 capability matrix 的列名与真实后端 | 测试设计将 Cocoa/objc2、GTK/X11/Wayland、Android/iOS/Harmony/WASM/Redox/Stub 等分别作为目标；旧别名有映射说明 |
| B35-P0-03 | 定义测试证据类型 | 本地 scripts / unit & integration tests 按 `contract/cross/native/simulator/device` 分类，并区分共享与平台专属测试 |
| B35-P0-04 | 对平台门禁定义“证明什么/不证明什么” | 每种测试等级有明确断言边界；host-limited 测试有前置探测和可复跑指引 |

**出口**：测试组合和运行级别可从代码及测试入口推导，预期结果定义清楚且不会把缺失证据误判为通过。

### P1 — 统一 trait 与状态后端契约

| ID | 范围 | 验收 |
|---|---|---|
| B35-P1-01 | 扩展公共 contract tests 到 window/surface 生命周期与错误路径 | 创建、挂载、resize、绘制失效、卸载、销毁和未知对象路径均有可观察断言 |
| B35-P1-02 | 逐方法核对 capability/default/override | 使用生成的 facts matrix 作为清单；每个 method 按“默认/共享宏/手写 override”分类，缺失分类为零 |
| B35-P1-03 | 建立 capability ↔ 行为双向契约 | capability=true 必须有可执行正向行为；false 必须在调用时如实拒绝/absence；至少一个反向注入测试 |
| B35-P1-04 | 事件/菜单/窗口触发队列一致性 | enqueue → poll/pop → exactly-once、顺序、未知 window、销毁期间事件及兼容 API 不重复投递 |
| B35-P1-05 | 对 trait 新增/删除方法建立反向注入守门 | 临时向 `Platform` trait 注入尚未写入生成矩阵的方法时，facts-matrix `--check` 必须失败；注入无对应方法的 `true` capability 时 capability 门禁必须失败；按原则 #106 验证断言锚定生产代码形状而非测试/注释 token |
| B35-P1-06 | 独立检查 Stub/Portable truthful fallback | 检查 display/native handles（含可选 raw-window-handle）/IME/a11y/vsync 与硬件测量的缺失语义；无 GPU 检测时明确走 CPU 软件渲染，不误报 Integrated，未测 VRAM 保持 `None`；Portable 的内存 surface 记录不冒充原生呈现，不输出固定假数据或虚报支持 |

**推进规则**：B35-P1-03 的全平台闭合不是继续后续条目的必要条件。本机适用的相关验证
执行完毕并如实记录结果后，可按顺序继续 B35-P1-04 及后续条目；其他机器、设备或环境
才能验证的事项保留待验证，已发现但未修复的问题保留未闭合状态。继续后续工作不等于
B35-P1-03 或 P1 出口验收通过，条件具备时仍须补测并闭合。

`clipboard=false` 指没有宿主剪贴板服务，不否定进程内剪贴板；测试应验证宿主能力未被
冒报，同时保留并验证现有进程内读写语义，不把进程内往返记作宿主服务成功。

Wayland 的 `ime=false` 表示没有可用的 text-input 协议，或 mini 宿主尚未注册
事件投递处理器；不要求移除保留焦点状态的
IME 桥；应验证无协议时桥不报告活动连接，且焦点记录与清理仍可用。桥对象存在不等于
宿主 IME 可用，也不作为正向运行证据。
验证 Wayland clipboard/IME 在检测到底层连接错误时撤销 capability；使用私有 socket
覆盖读写错误和重新接入，并验证 registry 的 seat、IME 和 clipboard global
移除及重新绑定。定点测试不代替真实 compositor 的事件序列或窗口断线重建验证。
外部 clipboard 测试应覆盖首次粘贴、延迟发布、RTF 和选择替换；只有公告并实际
执行 text-input-v3 的 compositor 才能提供该协议的 IME 正向证据。

验证 Wayland 和 GTK 的多字节 preedit 光标对应控件事件，并另外运行真实输入法测试。
按 P3-05、P4-05 和 P5-06 验证 Wayland text-input-v3 的 `done` 事件批处理、
删除、离开时清理及隐藏光标状态，不以单项测试代替完整 IME 路径验证。

**出口**：contract 测试与现有 `check_platform_facts_matrix.sh`、`check_platform_capability_matrix.sh`
全绿；新增的门禁至少通过一次反向注入。

`check_capability_flags_match_their_methods.sh` 同时核对显式声明、直接继承默认值
和经 `default_capabilities_for` 结构体更新继承的声明；其反向测试包含缺少 typed
trigger 方法的两种继承路径，并限制声明和方法均来自同一后端的 `Platform` 实现。
该静态检查不证明方法体或目标设备的运行行为。

### P2 — target、profile、backend 选择和 feature 组合

| ID | 范围 | 验收 |
|---|---|---|
| B35-P2-01 | target → backend 选择矩阵 | 覆盖 Windows、macOS 两 backend 选择、Linux GTK/X11、Wayland、Android、iOS/UIKit、Harmony、WASM、Redox 与明确 stub fallback；由 `runtime::create_native_platform` 的类型断言核实当前 target/feature 实际构造类型，逐格验证适用组合，不以 grep backend 名称替代运行证据 |
| B35-P2-02 | host profile 编译/测试矩阵 | desktop/tablet/mobile/embedded/mini 采用 `--no-default-features --features <profile>`；另测无 device profile 的合法配置，互斥 profile 不组合 |
| B35-P2-03 | 目标 × profile 的高风险组合 | Windows、Android ABI、Apple device/simulator、OHOS、WASM、Wayland/Linux-gnu、Redox 按本地条件执行适用 cross check；测试运行输出区分 RUN/PASS/FAIL/SKIP/NOT-RUN |
| B35-P2-04 | optional backend 和 service feature | gtk-native、wayland-native、android-jni、ios-uikit-ffi、macOS backend、WASM、GPU、print、PDF、video/audio 等按依赖闭包及本地条件验证；共享 feature 不按 OS 重跑，禁止只靠 `--all-features` |
| B35-P2-05 | target 兼容/不兼容 feature 明确化 | 每个不支持组合有 feature gate 或清晰 build error，并测试禁止组合；不允许“勉强编过但 runtime stub” |
| B35-P2-06 | `cargo check --all-targets` 与 test/clippy 对齐 | 执行测试时至少编译生产代码、tests、examples 中适用目标；命令可复跑，所有长命令显式超时 |

**出口**：适用组合的预期行为和运行方式明确；不支持组合有稳定可读的失败或 capability 缺失判据；
host 缺 target 时测试运行器输出 SKIP，未探测/未运行时不得宣称通过。

### P3 — 平台服务单项行为

以共享逻辑测试为主，后端专属测试补真实边界。

| ID | 服务域 | 最低验证面 |
|---|---|---|
| B35-P3-01 | Window / lifecycle / main-thread | 创建/销毁、单窗口后端的第二窗口拒绝、退出/重复退出、主线程要求、跨线程请求排队与取消 |
| B35-P3-02 | Surface / repaint | mount/resize/unmount、未知 surface、重复 resize、零尺寸、局部失效、隐藏/恢复、销毁 race |
| B35-P3-03 | Displays / DPI / safe area | list 与 window association、display generation 变更、DPI 缩放、混合 DPI 窗口移动、insets 未知 vs 零值 |
| B35-P3-04 | Clipboard | empty text vs unavailable、文本/多格式、外部来源、owner 退出、读取失败/权限拒绝 |
| B35-P3-05 | IME / keyboard / pointer | composition/update/commit/cancel、disabled/read-only、光标坐标、键位修饰符、触摸与鼠标去重 |
| B35-P3-06 | DnD / menus / shortcuts | 拒绝/接受 target、payload 一次投递、取消清理、快捷键显示与实际激活、菜单队列 exactly-once |
| B35-P3-07 | System environment | locale、theme、accent、high contrast、reduce motion/transparency、generation 通知与缓存更新 |
| B35-P3-08 | Accessibility | capability 诚实性、role/name/value/actions、树生命周期、标识和更新事件；OS bridge 留到 P4/P6 |
| B35-P3-09 | File/color/font dialogs & fonts | 用户取消、路径/过滤器、无桌面服务、字体枚举空集、fallback、资源释放 |
| B35-P3-10 | Printing / process / host facts | spawn 不等于成功、退出码语义、超时/中止、资源事实缺失与错误传播 |
| B35-P3-11 | GPU / frame presentation | pin backend、降级阶梯、adapter 不可用、per-window support、intent 被消费/未消费、present/repaint 计数 |
| B35-P3-12 | Mobile lifecycle | Activity/View 失效、配置变化、surface 重建、暂停/恢复、权限/上下文缺失与 callback 顺序 |

**P3-01 退出与队列契约**：共享调度队列以会话代数区分任务。后端确认接受退出后，
在同一队列锁内切换代数并取走尚未开始的旧任务；已开始的回调允许完成，回调和
被取消任务均在锁外执行或销毁。退出后排入的任务属于下一会话，旧循环不得执行；
重复退出不得取消新任务，拒绝退出不得取消任务。各内置后端在接受退出后接入共享
入口；异步 WASM 不能以 `run()` 返回作为退出判据。公开 `Platform` 签名保持不变；
自定义后端直接调用自身 `quit` 需主动接入共享退出入口，不能假称框架能拦截。
测试使用确定性交错覆盖直接退出、跨线程排队、重复退出、退出后重新排队、
回调重入和 WASM 异步循环，按实际宿主分别记录运行与交叉编译证据。

**出口**：测试报告能够指出实际覆盖的 backend 与未覆盖的 OS 层；统一契约断言覆盖完整，不支持路径没有假阳性。

### P4 — 原生 backend 集成验证

| ID | 平台 | 运行级验收 |
|---|---|---|
| B35-P4-01 | Windows | 本地原生环境创建/销毁窗口，窗口状态、DPI/display、clipboard、键盘/快捷键、surface resize 与异常窗口句柄 |
| B35-P4-02 | macOS Cocoa | 主线程/非主线程限制、AppKit window lifecycle、display/DPI、clipboard、menu shortcut、system theme 与 modal/关闭语义 |
| B35-P4-03 | macOS objc2 | 与 Cocoa 共享契约但独立运行；同一组 window/clipboard/display/capability 核心案例，避免只由另一 backend 托底 |
| B35-P4-04 | Linux GTK/X11 | GTK 初始化/主线程、GDK display/window、clipboard、display info、quit/unwind；区分无 display 时 state-only fallback |
| B35-P4-05 | Wayland | 真实 compositor session、surface configure/resize/close、clipboard 外部 copy→paste、IME protocol、菜单/触发事件和无 compositor fallback |
| B35-P4-06 | Android | emulator/设备上 Activity、JNI、窗口/surface 创建与重建、clipboard/IME/input、前后台和 APK 中真实 `.so` 装载 |
| B35-P4-07 | iOS/UIKit | Simulator 中 app 启动、UIView/surface 生命周期、触摸输入、safe area、键盘/IME 可用路径和 app suspend/resume |
| B35-P4-08 | Harmony | 有 SDK/模拟器时验证 XComponent/surface、ArkUI bridge、生命周期、输入/剪贴板与 capability；无 runtime 时如实保留 cross-only |
| B35-P4-09 | WASM | 浏览器实际启动而非只 Node：Canvas/ResizeObserver、pointer/touch、async clipboard 的 user-gesture 限制、页面隐藏/恢复 |
| B35-P4-10 | Redox | 支持时运行 Orbital backend 最小窗口/生命周期探针；没有可运行宿主就只记 cross，不能宣称 native runtime |

每个平台的原生覆盖目标至少包含一个**确定在执行 native 分支**的测试，仅在本地条件具备时运行。
探测失败时测试运行器返回 SKIP 并输出缺失依赖，不阻塞其他测试或后续阶段；若检测成功但 native
初始化/断言失败则 FAIL，不允许 catch 后退回状态测试再 PASS。

### P5 — 绘制、呈现、输入和时序系统测试

| ID | 范围 | 验收 |
|---|---|---|
| B35-P5-01 | 多窗口与窗口迁移 | 支持多窗口的平台测试隔离；单窗口平台准确拒绝；移动窗口跨显示器后 DPI/display association 更新 |
| B35-P5-02 | 重绘与尺寸风暴 | resize/invalidations 连续合并正确，无丢帧/旧 surface 使用；关闭或隐藏后不无限提交 |
| B35-P5-03 | Present 三路径 | Default/Exact/Smooth 分别确认是否支持、是否真的消费 intent、帧字节/区域和呈现计数；降级状态可观测 |
| B35-P5-04 | GPU 阶梯 | pinned backend 必须尊重；primary/GL/software 顺序；适配器移除、设备丢失、无 adapter 的错误与回退；软件回退不冒充真实 GPU |
| B35-P5-05 | 输入时序 | pointer press/move/release、双击、滚轮嵌套让位、触摸/笔、多点手势、键盘焦点与菜单快捷键端到端 |
| B35-P5-06 | IME 时序 | preedit 多次更新、commit/cancel、窗口切换、焦点丢失、控件禁用/只读；确认 composition 不残留 |
| B35-P5-07 | 拖放与剪贴板外部交互 | 两个独立进程/应用间传输；成功、拒绝、取消、目标关闭期间拖动、剪贴板 owner 消失 |
| B35-P5-08 | Thread/race stress | 多线程请求 quit/dispatch、native callback 与销毁交错、重复启动/停止；限定迭代，测试失败时能输出最小复现 |
| B35-P5-09 | 控件外观与布局协作 | 运行 `check_control_rendering.sh`、`check_control_has_tests.sh`、`check_svg_snapshots.sh` 核对注册控件覆盖；每个已注册控件有可追溯外观基线。按控件族覆盖主题/关键状态及 Box/Grid/Flex/Flow 等适用布局组合，加入窄尺寸、长内容、缩放等边界；断言无裁切/重叠/错位且视觉状态清晰，并按 §4.4 生成体验测试结果 |

**出口**：确定性状态测试无时序 sleep 猜测；native 测试有有界 wait、明确条件和 teardown；
不以运行一次“没有崩溃”替代语义断言。外观快照和布局组合结果可按控件追溯，视觉审查不以功能测试通过代替。

### P6 — 语言绑定、应用和真实使用链

| ID | 范围 | 验收 |
|---|---|---|
| B35-P6-01 | C ABI 平台调用 | C consumer 编译并运行 create/window/surface/event/error/destroy 最小链；所有目标平台的导出/头文件一致 |
| B35-P6-02 | Android JNI/APK | 编译的 Java declarations、Rust symbols、实际 `.so` exports 对齐；APK 启动并执行窗口/输入 probe |
| B35-P6-03 | iOS app bundle | Simulator app 使用 public API 建窗/挂 surface/呈现至少一帧；不是仅运行 Rust unit test |
| B35-P6-04 | 桌面最小宿主 | Windows/macOS/Linux GTK/Wayland 各至少一个可运行 smoke app，检查错误日志、退出状态和资源关闭 |
| B35-P6-05 | WASM host | 在本地可用的 Chromium/Firefox/WebKit 中至少运行一套真实浏览器场景；Node 测试只覆盖纯逻辑 |
| B35-P6-06 | 扩展验证 | 可选 `mobile-services`、GTK/Wayland host 和语言绑定单独以 manifest/feature 验证，根 crate 测试不得代替嵌套包测试 |
| B35-P6-07 | UX/DX/AI agent 端到端体验 | 从 capability/schema 选择控件、使用公开属性与布局生成最小宿主并运行；核对生成结果、文档和实际样式/布局一致，开发者能定位无效组合，AI agent 不依赖私有实现猜测；测试报告按 §4.4 计算三类权重分项分数 |

### P7 — 稳定性与门禁可信度

| ID | 范围 | 验收 |
|---|---|---|
| B35-P7-01 | 重复稳定性 | GTK/Wayland/Apple/Windows/Android native suites 对线程敏感测试重复执行；报告每次结果，禁止 flaky 自动重试掩盖 |
| B35-P7-02 | 资源与退出 | 窗口、surface、JNI refs、clipboard ownership、timer/frame callback teardown；循环创建/销毁后资源数量回到基线或有界 |
| B35-P7-03 | SKIP 行为 | 每个需要外部设备/SDK/显示服务的脚本先探测；缺失时快速退出 `unsupported host`/规定 skip code 并输出安装/启动指引 |
| B35-P7-04 | 隐藏失败检查 | 测试运行器输出 RUN/PASS/FAIL/SKIP/NOT-RUN；无测试 case 运行、native 分支未进入或矩阵格缺行时不得报告该项通过 |
| B35-P7-05 | 门禁反向注入 | 每个新/修改的扫描门禁分别注入“缺 backend arm / 错 capability / 缺 override / 假 native run / 隐藏 skip”，确认会失败 |
| B35-P7-06 | 成本/超时控制 | 依原则 #58/#59：每个测试、脚本、交叉构建有界；最小历史易坏格先测；不用外层 timeout 包裹带内部 timeout 的脚本 |
| B35-P7-07 | 失败工件 | native/crash 测试收集系统版本、backend/profile、target、日志、截图/帧摘要、失败测试名；不得上传用户隐私或原始 clipboard 数据 |

### P8 — 测试说明与最终验收准则

| ID | 范围 | 验收 |
|---|---|---|
| B35-P8-01 | 平台矩阵和生成器测试要求 | 测试设计区分 compile/runtime/simulator/device；自动校验文档与代码一致，实测证据由测试报告提供 |
| B35-P8-02 | Platform trait 变更测试要求 | trait 变更时测试覆盖默认行为、方法矩阵、能力矩阵、正向/负向断言与相关 host test |
| B35-P8-03 | 开发者复跑说明 | 每个 tier 给出可复制的本地命令、前置依赖、探测行为及共享/平台专属分类 |
| B35-P8-04 | 最终验证方法 | 根 crate、nested crate、profile/feature 共享测试各运行一次；适用的平台相关 target、native 测试和 gates 独立验证，命令和预期证据明确 |
| B35-P8-05 | 测试结果分类 | 测试运行器区分 PASS、SKIP(host-limited)、不支持、延期或 NOT-RUN；不得用预计结果代替实际测试结果 |
| B35-P8-06 | 三类体验加权验收方法 | 测试报告按控件/控件族计算 UX 40%、DX 30%、AI agents 30% 的分项 0–5 分和加权总分；失败/未运行/host-limited 不可由总分抵消 |

**最终验收准则**：测试设计能区分平台/运行级别及功能、外观、布局和体验维度；结果判据、
环境限制和加权评分均有明确规则。计划应标记完成范围并链接实际执行证据；详细输出与
控件评分由测试工具或独立报告承载。

---

## §6 平台 × 能力验证矩阵

### 6.1 证据级别速查

共享的 contract/state 测试在一次验证中只运行一次，不按平台重复执行。
下表为各平台专属测试目标，而非每次运行的必跑清单：只运行本地具备条件的测试；
缺条件或未执行时，由测试运行器按 §2.3 输出对应结果，不阻塞其他测试或后续阶段。

| 平台 | 平台专属 contract/state | cross build | native runtime | simulator/compositor | 真机/外部服务重点 |
|---|---:|---:|---:|---:|---|
| Windows | 必须 | 必须 | 必须 | — | DPI、多显示器、快捷键、clipboard、文件选择、GPU/present |
| macOS Cocoa | 必须 | 必须 | 必须 | — | AppKit 主线程、menu/modal、display link、clipboard、a11y |
| macOS objc2 | 必须 | 必须 | 必须 | — | 与 Cocoa 独立验证 window/surface/presentation/clipboard |
| Linux GTK/X11 | 必须 | 必须 | 必须 | 有 display/Xvfb 可执行 | GTK main thread、GDK clipboard/monitor、退出清理 |
| Wayland | 必须 | 必须 | 必须 | 必须有 live compositor | configure、clipboard external source、IME、seat/input |
| Android | 必须 | 必须（至少发布 ABI） | bridge/unit | 必须有 emulator 或 device | Activity、JNI `.so`、surface 重建、触摸、IME、lifecycle |
| iOS/UIKit | 必须 | 必须（device + simulator target） | bridge/unit | iOS Simulator | UIView/surface、safe area、触摸、app lifecycle |
| Harmony | 必须 | 必须（可用 SDK target） | bridge/unit | SDK/emulator/device 可用时 | XComponent、ArkUI lifecycle、输入/权限 |
| WASM | 必须 | 必须 | Node 仅纯逻辑 | 本地浏览器 | DOM/canvas/resize、async clipboard、page visibility |
| Redox | 必须 | 目标可用时 | 有运行环境才计 | — | Orbital 窗口/事件；无环境保持 cross-only |
| Embedded/Mini | 必须 | host + 已支持 targets | 无桌面 native 语义 | — | software backend、内存约束、no_std profile |
| Stub/Portable | 按实现差异 | host profiles | state/contract | — | 共享契约只运行一次；capability 缺失与错误路径不伪造 OS 服务 |

### 6.2 所有平台共同能力清单

| 能力组 | 共通合同 | 平台专属补充 |
|---|---|---|
| window/surface | lifecycle、ID、尺寸、resize、销毁、错误路径 | OS event loop、window attributes、窗口数量 |
| events/input | queue 顺序、消费/冒泡、重复/未知窗口 | native key mapping、touch/pointer/seat、modifier |
| display/geometry | generation、scale、insets、缺失值语义 | 多显示器、DPI 变更、safe area、window-to-display |
| environment | generation/通知与状态刷新 | locale/theme/accent/high contrast/reduced motion 来源 |
| clipboard/IME | 输入输出 payload、取消、不可用/失败 | 外部 app、protocol、IME candidate/composition |
| accessibility | capability 与树契约 | 系统 accessibility API、announcement/action/update |
| dialogs/printing | cancel/error/success distinction | chooser、spooler、系统打印 UI、权限 |
| graphics/present | capability/intent/degrade report | raw handles、GPU adapter、vsync、实际可见帧 |
| lifecycle/threading | shutdown、callback invalidation、resource cleanup | main-thread dispatch、activity/app suspend-resume |

---

## §7 本地测试、门禁与工具改造要求

### 7.1 本地执行与平台隔离

复用可本地运行的测试与脚本，按以下方式组织：

1. 将共享逻辑与平台专属测试分开，标注测试等级、依赖和 case；共享测试每次验证只运行一次。
2. 先探测当前本地环境；只运行满足宿主、SDK、target、显示服务及设备条件的平台相关测试。
3. Apple 两个后端、GTK 和 Wayland、Android ABIs、iOS device/Simulator 按各自语义分别测试；
   测试运行器按 §2.3 显示条件不具备或尚未运行，不等待其他系统。
4. 每个平台入口只运行该平台独有的编译、运行或集成验证，不重复执行共享测试；
   native 测试须确认实际进入 native 分支。
5. 共享测试和其他具备条件的测试可继续执行；平台专属测试仅在相应运行条件具备时执行，
   不以其他平台结果替代。
6. 控件外观基线、布局组合和三类体验评分按 §4.4 测试；平台截图/帧只说明被测平台与运行等级，
   不替代逐控件外观基线或 UX/DX/AI agents 测试。

### 7.2 门禁职责

| 门禁/资产 | 保留职责 | 计划改进 |
|---|---|---|
| platform facts matrix | trait 方法与实现覆盖情况 | 为每个 method 设计实际行为断言；不能用 override 当作测试证据 |
| capability matrix | 平台/控件 capability 描述 | 将平台 alias、实际 backend、运行级证据拆开；旧符号文档不宣称 device-tested |
| target backend selection | target arm 有对应 backend | 使用编译/单测证明选择结果类型；注释和文档不能满足代码选择断言 |
| profile/target matrix | feature-target 构建 | 显式列稳定 cell 名称及预期；运行器区分目标缺失、未运行和构建通过 |
| native run scripts | OS 服务、真实窗口、应用桥 | 前置探测、失败保留错误、无测试执行不可退出 0 |
| present/GPU tests | backend 选择与帧呈现 | 区分 adapter 选择、命令消费、实际 surface present 三种证明 |
| Android/iOS applications | JNI/UIKit app side integration | 断言 app 真正启动、Rust 调用和可观察结果，保存日志与启动失败摘要 |

### 7.3 新门禁最低规范

- 锚定实现语法/配置结构，而非只 grep 文档注释或单个旧名字（原则 #106）。
- 测试运行器输出涉及的 backend/target、被测分支和未运行原因；共享测试只执行一次。
- 每个门禁编写一次反向注入测试并记录于 `tools/gates_reverse_injection.md`。
- 门禁退出码明确区分 failure 与 unsupported host；不通过 `|| true`、宽泛 `catch` 或忽略错误伪装绿色。
- 大矩阵优先生成 cell 清单，脚本每格打印进度并设预算/超时；不将所有 target 放进不可定位的单条命令。

---

## §8 缺陷闭环纪律

### 8.1 问题处理流程

1. 定位失败属于源代码、测试错误、环境不可用或矩阵配置错误；用实际输出证明分类。
2. 修根因并扫描同类 backend/相同 trait method/相似 feature gate，不能只修第一处。
3. 严格遵循计划顺序，将同一能力族或同一问题链的多个相关条目合并为一批执行；先完成该批
   分析、修复和接线，再集中运行相关定点测试，不按单个小条目逐一停下复测。当前环境适用的
   完整验证只在阶段/计划最终出口执行。
4. 每条修复新增可观察断言；必要时反向注入证明测试能抓住缺陷。
5. 修复涉及平台矩阵或本地运行说明时同步更新；原有 public API 变更遵循兼容/迁移要求。

### 8.2 Host-limited 和不支持项

- 脚本先检测本地环境条件（SDK、target、display、compositor、emulator、device、GPU），缺失时快速输出
  `unsupported host`/`SKIP(host-limited)` 和恢复方式。
- 不允许在运行测试后吞掉初始化错误、自动退回 state test 并照常报告 PASS。
- 本地暂不可用的设备由测试运行器说明缺失条件和复跑方式；条件具备后再执行对应测试。
- “不支持”必须由 feature/capability/文档和负向测试共同确认；“未运行”不等于不支持。

### 8.3 不允许的验收替代

| 不足以证明测试通过 | 必须补充的测试 |
|---|---|
| `cargo check --target` 通过 | 指定 target 的 native/simulator behavior，或清楚标记 cross-only |
| backend 源码有 override | 有测试实际调用 override 并验证结果 |
| capability matrix 列 ✅/支持 | 正向调用产生可观察副作用，且负向格诚实拒绝 |
| emulator/APK build 成功 | 应用实际启动并完成 native bridge 调用 |
| Node/WASM 测试通过 | 浏览器专属行为另有真实 browser run |
| compositor 安装成功 | compositor session 存在且测试确认 live path 已运行 |
| 测试进程 exit 0 | 非零测试数、目标分支命中和关键输出断言 |
| 控件功能用例通过 | 该控件适用状态的外观基线与布局协作测试，以及 UX/DX/AI agents 分项评分 |
| snapshot/golden 未变化 | 可读性、层级、布局边界和对比度审查；稳定快照不等于设计质量合格 |
| UX/DX/AI agents 加权总分 | 每项必需证据均运行且通过；总分不得抵消具体失败或未运行项目 |

---

## §9 结果判定与文档边界

- 本计划可记录按 OS/profile 划分的完成、部分完成、失败或未运行状态及证据范围；
  原始命令、输出、环境和失败细节以 [日志](../log/log-20261225-1.md) 与
  [2026-12-31 日志](../log/log-20261231-1.md) 为准。
- 单条测试通过不等于原始 Plan 条目或整个平台完成；`SKIP(host-limited)` 不等于
  `PASS`，无证据保持 `NOT-RUN`。不以其他 OS 或较低运行级别替代。
- 控件级 UX/DX/AI agents 实际分数和完整测试输出仍由测试报告保存；阶段编号和
  条目 ID 保持稳定，完成范围以 §4.5 和 §11 的明确标记为准。

---

## §10 测试指南维护条件

测试设计在下列架构或工具变化时需要重新核对；同步更新测试目标、方法及相关状态，并链接
对应日志证据：

1. 新增/删除 `Platform` 方法、backend、target、profile 或 OS feature。
2. 后端从共享状态实现切换为原生调用，或原生实现退化为 stub/default。
3. 新增 clipboard/IME/accessibility/display/window/GPU/frame/lifecycle 等平台服务。
4. 可用宿主类型、SDK、仿真器、compositor 或测试入口发生变化。
5. 矩阵生成器新增/删除列，生成结果与实际 backend 选择不一致。
6. 测试实现暴露出意外 state-only pass、无测试执行、被吞错或重复 flake 等判据/覆盖缺口。
7. 平台支持条件或测试运行方式发生变化。

**指南质量判据**：测试目标能从源码/trait 与生成矩阵追溯到可执行测试入口；
每个测试说明输入条件、断言和运行等级；新增/修改门禁有反向注入验证方法。
本节只规定测试指南的完整性；执行状态汇总见 §11。

---

## §11 测试 × OS/profile 完成情况矩阵

基线：[2026-12-25 执行日志](../log/log-20261225-1.md)，包含其后追加的各批记录；
2026-12-31 轮的 Linux GTK/Wayland（desktop/mini/embedded）证据见
[2026-12-31 执行日志](../log/log-20261231-1.md)。
每格仅汇总日志中**已经记录的范围**，不是当前环境的探测结果。

- **✓**：该行明确定义的测试在该列已执行并通过；不自动代表整个原始条目完成。
- **△**：该行有部分通过证据，但有未执行、失败或未闭合要求；到 §4.5 对应段及日志查看边界。
- **○**：日志没有该行足够的通过证据，或该范围明确未运行；包括尚未探测，不等于不支持。
- **—**：该行不适用；不将无证据记作不适用。

### 11.1 测试 × OS / 后端

| 测试与最低完成范围 | Windows | macOS Cocoa | macOS objc2 | Linux GTK/X11 | Linux Wayland | Android | iOS | Harmony | WASM | Redox |
|---|---|---|---|---|---|---|---|---|---|---|
| B35-P2 目标编译：适用 target/profile/feature | △ | △ | △ | △ | △ | △ | △ | △ | △ | △ |
| B35-P2-01 实际 runtime 后端选择矩阵 | △ | △ | △ | ○ | ○ | ○ | ○ | △ | ○ | ○ |
| B35-P3-01/P4 窗口生命周期与退出：native | △ | △ | △ | △ | △ | ○ | △ | ○ | △ | ○ |
| B35-P3-02/P4 surface、resize、repaint：native | △ | △ | △ | △ | △ | ○ | △ | ○ | ○ | ○ |
| B35-P3-03 显示、DPI、safe area：native | △ | △ | △ | △ | △ | ○ | △ | ○ | ○ | ○ |
| B35-P3-04 剪贴板：系统及跨进程/跨应用 | △ | ○ | ○ | △ | △ | ○ | △ | ○ | ○ | ○ |
| B35-P3-05/P5-06 系统 IME 与实际输入 | △ | ○ | ○ | ✓ | ✓ | ○ | ○ | ○ | ○ | ○ |
| B35-P3-06/P5-07 原生 DnD、菜单和快捷键 | △ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ |
| B35-P3-07 系统设置变化及通知：native | △ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ |
| B35-P3-08/P4 无障碍：原生桥与辅助技术 | △ | △ | △ | △ | △ | ○ | ○ | △ | ○ | ○ |
| B35-P3-09 原生 chooser 与字体 | ○ | △ | △ | △ | △ | ○ | ○ | ○ | ○ | ○ |
| B35-P3-10 实际系统打印 | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ |
| B35-P3-11/P5 实际窗口帧与呈现 | ○ | △ | △ | ○ | ○ | ○ | ○ | ○ | ○ | ○ |
| B35-P3-12/P4 移动系统生命周期 | — | — | — | — | — | ○ | △ | ○ | — | — |
| B35-P6 应用/语言绑定端到端 | ○ | △ | △ | ○ | ○ | ○ | △ | ○ | △ | ○ |
| B35-P7/P8 平台完整稳定性及最终验收 | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ |

矩阵中的关键限定：

- **目标编译**：Windows 有多个目标/profile；Android 四 ABI；iOS device 与 Simulator；
  OHOS 多架构 SDK 链接；Redox 两个 target；WASM 和 Linux GNU 有所列 cross 检查。
  2026-12-31 轮在 Linux host 构建并测试了 desktop/mini 的 gtk-native 与
  wayland-native、embedded 的 wayland-native 配置；仍不是所有合法组合或 native
  运行完成。Harmony 第 220 批完整脚本因 Clippy 失败；第 223 批只补过相应
  aarch64 cross Clippy。
- **后端选择**：日志第 218 批验证 macOS 上的 Cocoa、objc2、fallback 和 Harmony
  preview；Windows 的历史原生测试不能替代 P2-01 所要求的完整目标选择矩阵；
  2026-12-31 轮未单独执行 P2-01 的逐 target/feature 类型断言矩阵，故 Linux 两列
  仍为 `○`。
- **生命周期/显示**：Windows 是日志第 89–90 批的历史原生结果；iOS 是所列 Simulator
  probe；WASM 是 Chrome RAF 退出/重启。2026-12-31 轮在隔离 X11（私有 headless
  Weston 的专用 Xwayland + `metacity`）对 GTK desktop/mini 执行了真实窗口/surface
  生命周期、display ID 与 DPI、真实 `run()`/工作线程 `quit()`/重启；在私有
  headless Weston 13 上执行了 Wayland desktop/mini/embedded 的 live 窗口/session/
  wl_shm 用例与 `live_display_facts_survive_session_checkout`（单虚拟输出）。
  重复退出、多显示器/混合 DPI 与其余 lifecycle 情况未验，列仍为 `△`。
- **剪贴板/IME**：iOS 仅 Simulator 同应用剪贴板；2026-12-31 轮 GTK/X11 执行了
  自定义格式、零字节与清空区分、watch 世代与独立进程 `application/rtf` 读取，
  Wayland 在嵌套 Cage 中执行了首次粘贴、首个 serial 前写入、外部 RTF 与外部选择
  替换四项；仍不代表所有格式/owner 退出/权限拒绝场景。GTK 的 Fcitx5 结果须区分
  X11 和 GDK Wayland，真实 IME 未执行；本批 Weston 未公告 text-input-v3（对应 live
  用例实际失败于 `text-input-v3 must be bound`），Cage 亦未公告，不能记为 IME 通过。
  Windows 旧原生结果不能证明之后修改的剪贴板路径；macOS 系统剪贴板及真实 IME
  未在 P3 续批执行。2026-12-31 续批在协议层/共享控件层验证了 Wayland text-input-v3 的
  `done` 顺序、非零 `delete_surrounding_text`、隐藏预编辑光标与离开清理（desktop/mini/
  embedded 各自的可运行范围）；随后在私有 Xwayland+metacity+fcitx5 会话中运行 GTK/X11
  Fcitx5 拼音 live preedit/commit 用例通过（1 passed）；真实 text-input-v3 compositor/Fcitx5
  live IME（Sway 1.9 + Fcitx5 + wtype，preedit/commit 与 mini Wayland live）、GTK Fcitx5
  live、IBus 私有 D-Bus 生命周期/焦点/超时用例均已通过，Linux GTK/X11 与 Linux Wayland
  两列升级为 `✓`；真实 IBus 引擎输入、拼音以外输入法与 mini GTK `RW_SWAYMSG` 热插拔用例
  仍未运行（见 2026-12-31 日志）。
- **无障碍**：macOS 仅原生属性/调用探针，不证明 VoiceOver；Linux 的 AT-SPI
  是私有总线、真实 registry 与客户端的所列场景，不证明屏幕阅读器交互；
  Harmony 仅 host/链接层，非设备屏幕阅读器。
- **呈现**：两套 macOS 的 1 秒 idle 真窗 smoke 通过；objc2 此前 60 秒失败和遮挡
  跳过未闭合。应用/绑定列的 `△` 不表示该 OS 的 P6 端到端已完整通过。
- 某次运行被明确记录为 `SKIP(host-limited)` 时保留日志中的缺失条件与复跑方法；
  `○` 不把所有未执行项都假定为已探测过的 SKIP。

### 11.2 测试 × device profile

| 测试与最低完成范围 | desktop | tablet | mobile | embedded | mini | 无 profile |
|---|---|---|---|---|---|---|
| B35-P2-02 host profile 构建与测试 / 无 profile 定点（第 219 批，macOS host） | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| B35-P2-03 适用 target × profile cross | △ | △ | △ | △ | △ | △ |
| B35-P2-04 可选 backend / service feature 闭包 | △ | △ | △ | △ | △ | △ |
| B35-P2-05 互斥 profile 拒绝及反向注入 | ✓ | ✓ | ✓ | ✓ | ✓ | — |
| B35-P2-06 本机 all-targets / 适用 Clippy | △ | △ | △ | △ | △ | △ |
| B35-P1/P3 共享 contract、surface 与事件 | △ | △ | △ | △ | △ | △ |
| B35-P4/P5 实际宿主窗口、输入与呈现 | △ | △ | △ | △ | △ | ○ |
| B35-P5-09/P6-07 全控件外观、布局与体验 | ○ | ○ | ○ | ○ | ○ | ○ |
| embedded：Stub 契约、软件渲染与内存 surface（§4.5.15） | — | — | — | △ | — | — |
| embedded：输入、控件与可选宿主服务（§4.5.15） | — | — | — | △ | — | — |
| embedded：完整应用性能、资源及稳定性（§4.5.15） | — | — | — | ○ | — | — |
| mini：hosted 契约、事件与内存 surface（§4.5.16） | — | — | — | — | △ | — |
| mini：控件、触控与可选 Linux 宿主（§4.5.16） | — | — | — | — | △ | — |
| mini：设备显示、运行时、同步和中断（§4.5.16） | — | — | — | — | ○ | — |
| mini：完整应用资源及稳定性（§4.5.16） | — | — | — | — | ○ | — |
| B35-LVGL-MINI 设备完整应用与 LVGL 对标（§4.6） | — | — | — | — | ○ | — |
| B35-P7/P8 完整稳定性及最终验收 | ○ | ○ | ○ | ○ | ○ | ○ |
| mini 裸机编译、临界区及设备运行 | — | — | — | — | ○ | — |

P2-02 的无 profile `✓` 仅指日志中合法 `android` feature 的本机选择定点测试，
不是完整无 profile 测试套件。P2-05 的 `✓` 仅指五个互斥 profile 的 10 对组合及
默认 desktop 与 embedded 的拒绝和反向注入；其他 target/feature 禁止组合仍待核验。
2026-12-31 轮在 Linux host 验证了 desktop、embedded 的 Wayland 宿主与 mini 的
GTK/Wayland 宿主（见 [日志](../log/log-20261231-1.md)）；其中
- P2-06：`mini,gtk-native`、`desktop,gtk-native`、`desktop,wayland-native`、
  `desktop,gtk-native,linux-a11y`、`mini,gtk-native,linux-a11y` 的严格 Clippy 通过；
  `mini,gtk-native --all-targets` 修齐探针示例门控后通过；`embedded,gtk-native
  --all-targets` 仍有既有示例导入错误，故本行仍为 `△`。
- embedded：2026-12-31 轮 `embedded,wayland-native` 非 ignored `84 passed; 0 failed`，
  私有 Weston live 窗口/session/wl_shm 用例与嵌套 Cage 外部剪贴板 4 项均
  `1 passed; 0 failed`；只是 hosted Linux 宿主，不证明硬件或屏幕阅读器。
- mini：“hosted 契约、事件与内存 surface”与“控件、触控与可选 Linux 宿主”
  两行新增 2026-12-31 的 mini GTK（无显示 state-only 窗口回退、IME 能力前置
  条件、真实 `run()`/工作线程 `quit()`/重启、隔离 X11 原生套件）与 mini Wayland
  （非 ignored `61 passed; 0 failed`、live 窗口/session/wl_shm 与外部剪贴板）证据；
  两者仍为 `△`，裸机、设备与物理触控未验。
mini 裸机项为 `○`，其中 `thumbv7em-none-eabihf` 与无 CAS 的 `thumbv6m-none-eabi`
已有明确失败证据，不能误读为尚未尝试。

### 11.3 原始条目进度

| 原始条目 | 当前状态及范围 |
|---|---|
| B35-P0-01–P0-04 | **已完成**：测试设计与入口盘点；不代表平台运行通过。 |
| B35-P1-01–P1-02 | **已完成**：Stub 契约及 trait 静态方法分类。 |
| B35-P1-03–P1-04 | **部分完成**：已有共享和部分平台证据；全平台出口未闭合。 |
| B35-P1-05–P1-06 | **部分完成**：本机适用静态/反向注入及 fallback 检查通过；不扩展为其他目标通过。 |
| B35-P2-01–P2-06 | **部分完成**：本机、profile 互斥和已列 cross 格有证据；其他 OS 运行、其余组合和完整门禁仍待验证。 |
| B35-P3-01 | **已完成（共享范围）**：会话取消与退出契约；2026-12-31 轮补上 Linux GTK（desktop/mini）真实 `run()`/工作线程 `quit()`/重启与 Wayland live 窗口/session 证据；其他 OS 原生路径与重复退出按上表另验。 |
| B35-P3-02 | **已完成（共享范围）**：surface/repaint 契约及本机 hide/show；2026-12-31 轮补上 GTK/X11 的挂载/缩放/失效/draw 与 Wayland 的 live wl_shm/销毁竞态证据；其他 OS native 另验。 |
| B35-P3-03–P3-12 | **部分完成**：日志所列共享、本机或 Simulator 路径通过；2026-12-31 轮补上 GTK/X11 display ID 与 DPI、chooser、剪贴板格式/空文本与清空区分/watch 世代/跨进程 RTF，以及 Wayland 单虚拟输出显示与嵌套 Cage 外部剪贴板；真实 IME（本机无 IBus daemon、compositor 无 text-input-v3）、屏幕阅读器、打印、GPU 呈现与其余 native/设备缺口仍见各 OS。 |
| B35-P4-01–P4-10 | **部分完成**：部分平台已有定点证据；2026-12-31 轮 P4-04 的 Linux GTK 原生项（desktop/mini 生命周期、显示/DPI、chooser、剪贴板、重绘、退出/重启）、P4-05 的 Wayland live（desktop/mini/embedded，含外部剪贴板与 compositor 门禁）及 P4-06 的 x86_64 Android 模拟器 APK/JNI 探针（窗口/display/DPI/safe-area/自定义 MIME 写/IME 桥，RESULT: PASS）已有日志；P4-04 真实 IBus/屏幕阅读器、P4-05 text-input-v3 IME/多显示器、P4-06 真实键盘输入/跨应用剪贴板/前后台与 aarch64 设备及其他平台运行仍未闭合。 |
| B35-P5-01–P5-09 | **未完成**：已有部分定点测试；2026-12-31 轮执行了共享控件预编辑绘制断言 3 项；完整系统时序及逐控件外观/布局验收未闭合。 |
| B35-P6-01–P6-07 | **未完成**：已有部分应用探针；完整绑定、真实宿主和体验验收未闭合。 |
| B35-PROFILE-EMBEDDED | **部分完成**：host 和 Stub 定点已有证据；2026-12-31 轮新增 `embedded,wayland-native` 非 ignored 套件与 Wayland live/外部剪贴板证据（hosted Linux）；完整宿主、性能与稳定性验收未闭合。 |
| B35-PROFILE-MINI | **部分完成**：hosted 定点已有证据；2026-12-31 轮新增 mini GTK（state-only 窗口回退、IME 能力前置条件、真实退出/重启）与 mini Wayland（live 窗口/session 与外部剪贴板）证据；裸机、设备运行和完整资源验收未闭合。 |
| B35-LVGL-MINI | **未完成**：尚无符合 §4.6 的设备完整应用等条件对标；裸机编译仍失败。 |
| B35-P7-01–P7-07、P8-01–P8-06 | **未完成**：部分门禁及重复测试已有证据，阶段出口与最终验收未完成。 |

---

## §12 嵌套包、绑定与横切资产测试补齐矩阵 [追加 2026-12-31]

本节来自对仓库全部资产层的范围盘点：§1–§11 覆盖根 crate 的平台层与已注册控件，但下列
资产在 §4.5 没有对应段、§11 没有对应行，也没有原始条目 ID。按 §1.3 的范围盘点要求与
P6-06“根 crate 测试不得代替嵌套包测试”补齐。补齐不改变 §1–§11 的任何状态；本节全部
条目初始状态为 `○`（尚无日志证据），只有按 §2.3 判据写入日志后才可升级为 `✓`/`△`。
嵌套包与横切资产测试和平台测试相互独立，不互相阻塞，也不以一方结果替代另一方。

### 12.1 范围盘点结论

| 资产层 | 已核实的测试资产（优先复用） | 原计划覆盖 | 缺口 |
|---|---|---|---|
| `crates/rust-widgets-suites`（form/webview/finance/project/maps/media-playback/touch/devtools） | 包内单测与 `wiring_tests.rs`；各组 `capability.rs`；`tools/check_suite_snapshots.sh`、`check_suites_conventions.sh`、`check_suite_control_count.sh` | 无段无行 | 嵌套包测试未纳入；suite 控件因需要可选 feature 组不在根 plain-build 快照集（`snapshots/suite-svg/` 独立维护），§4.4/P5-09 的根口径不含它们 |
| `crates/rust-widgets-plots`（charts/interact/polar/meter/figure/spatial3d/export-png/export-pdf） | 包内单测与 `tests/`（chart_engine、spatial3d、items_snapshot、figure_export、uat_headless、uat_journey 等）；`tools/check_plots_snapshots.sh`（`snapshots/plots-svg/`） | 无段无行 | 同上；`desktop/tablet/mobile` 转发格与 `required-features` 示例格未列 |
| `crates/rust-widgets-icons` | `tests/integrity.rs`；`check_icon_data_is_opt_in.sh`、`check_icon_licenses.sh`、`check_icon_entry_contract.sh`、`check_icons_not_symbol_glyphs.sh`、`check_node_icon_contract.sh` | 无 | 数据完整性、许可、按需编译契约未纳入 |
| `crates/rust-widgets-font` | `tests/integrity.rs`；`check_font_data_is_opt_in.sh`、`check_font_licenses.sh`、`check_generated_font_table_integrity.sh`、`check_runtime_fonts_is_opt_in.sh` | 无 | 分片完整性、许可、按需编译契约未纳入 |
| `crates/rust-widgets-cli`（`rwui`） | `tests/`（cli_check、cli_create、cli_create_compiles、css_cascade、rust2json）；`check_cli_create_output_compiles.sh` | 无 | 设计器 bundle 校验与 Rust 生成链路未纳入；它是 P6-07“可生成且可验证”的工具面 |
| `crates/mobile-services` | 包内单测（android/ios/harmony/unsupported/types） | 仅 P6-06 一句提及 | 无逐平台服务行为行 |
| `bindings/`（python、nodejs、java、cpp、android、ios） | `tools/check_binding_symbol_coverage.sh`（静态 + `bindings/python/test_abi_contract.py` 运行时）；`bindings/nodejs/verify_icon_contract.js` | P6-01/P6-02 仅 C ABI 与 JNI | python/nodejs/java/cpp 绑定无行 |
| `demo/`（control、finance、code_editor、wasm_gallery、atlas_console、chart_examples，`preview_common` 共享件） | `tools/check_demo_crates.sh`、`tools/smoke_demos.sh`、`tools/check_embedded_demo_schema.sh` | P6-04 未点名 demo/ | demo 独立 crate 编译与 smoke 无行 |
| `cookbook/`（en、zh-CN、zh-TW） | `tools/check_cookbook.sh`、`cookbook_api_scan.py`、`tests/cookbook_embedded_paths_test.rs` | 无 | 文档-API 一致性未纳入 |
| `language/` | `tools/check_i18n_catalogue.sh`、`tests/i18n_dual_language_snapshot_test.rs` | 无 | i18n 目录与注册表一致性未纳入 |
| `themes/` | `tools/check_theme_fixtures.sh`（fixture 存在、round-trip、token 字段）、`audit_theme_tokens.py`、`audit_control_theme_reach.py` | §4.4 仅把主题作为控件测试维度 | 主题 fixture 资产本身未纳入 |
| `benches/` | 9 个 criterion bench、`benches/run_benchmarks.sh`、`tools/bench_baseline.txt` | §4.6 仅 mini/LVGL 对标 | 常规 bench 回归无行 |
| 发布面 | `tools/check_declared_targets_ship.sh`（Cargo 声明 target 随包发布，10 MiB 上限） | 无 | 声明 target 发布一致性未纳入 |
| 全量门禁批量 | `tools/run_all_gates.sh`（磁盘枚举全部 `check_*.sh`；`TIMEOUT`/`NOT-RUN` 单列不计通过） | §2.2 只列平台相关门禁 | 非平台门禁的批量汇总入口未纳入 |

### 12.2 嵌套包测试矩阵

**B35-PKG-00 — 嵌套包测试资产盘点**：对每个嵌套包核对 inline 测试、`tests/` 集成测试、
`[[example]]`/`required-features` 与专用门禁的实际断言范围，登记“证明什么/不证明什么”；
新增或删除嵌套包时先更新本节再执行测试。盘点结果即 §12.1 的表格。

**B35-PKG-01 — rust-widgets-suites**

| 测试范围 | 入口与复跑命令 | 证据等级 | 断言边界 |
|---|---|---|---|
| 包构建与非零测试 | `cargo test --manifest-path crates/rust-widgets-suites/Cargo.toml --no-default-features`（form 关闭格）与 default（form） | `PASS(contract)` | 证明包内逻辑；不证明控件真实呈现 |
| 逐组 feature（webview、finance、project、maps、media-playback、touch、devtools） | 同一命令加 `--features <组>`；组间组合按依赖闭包核对，不推定任意笛卡尔积合法 | `PASS(contract)` | 每组单独计格；feature 组编译不等于该组控件行为已验 |
| 事件接线 | 包内 `wiring_tests.rs` 过滤用例 | `PASS(contract)` | 只证明接线契约 |
| 外观基线 | `bash tools/check_suite_snapshots.sh`（`snapshots/suite-svg/` 深/浅成对、再生字节一致、两外观不同） | 外观基线（§4.4 口径） | 不证明美观/可读；评分按 §4.4 另行报告 |
| 约定与控件数 | `bash tools/check_suites_conventions.sh`、`bash tools/check_suite_control_count.sh` | 静态检查 | 不证明运行时行为 |

**B35-PKG-02 — rust-widgets-plots**

| 测试范围 | 入口与复跑命令 | 证据等级 | 断言边界 |
|---|---|---|---|
| 默认格（desktop,charts,interact） | `cargo test --manifest-path crates/rust-widgets-plots/Cargo.toml` | `PASS(contract)` | 含包内单测与 `tests/` 集成测试 |
| 逐 feature 格 | 同一命令加 `--no-default-features --features <polar\|meter\|figure\|spatial3d\|export-png\|export-pdf>`；`spatial3d` 依赖 gpu/3d，`export-pdf` 依赖 pdf | `PASS(cross/contract)` | `required-features` 示例按各自格编译 |
| profile 转发格 | `--no-default-features --features tablet`、`--features mobile`；`--no-default-features`（关 desktop） | `PASS(cross)` | 只证明编译与选择转发，不证明目标运行 |
| 外观基线 | `bash tools/check_plots_snapshots.sh`（`snapshots/plots-svg/`） | 外观基线（§4.4 口径） | 与 P5-09 同边界 |
| UAT 场景 | `tests/uat_headless/` 与 `uat_journey_chart_test` | `PASS(contract)` | headless 场景不证明真实窗口呈现 |

**B35-PKG-03 — rust-widgets-icons**：运行
`cargo test --manifest-path crates/rust-widgets-icons/Cargo.toml`（integrity）
加五个 icon 门禁（data opt-in、licenses、entry contract、not-symbol-glyphs、
node contract）。证据等级 `PASS(contract)`/静态检查；证明数据、许可与按需
编译契约，不证明控件绘制正确。

**B35-PKG-04 — rust-widgets-font**：运行
`cargo test --manifest-path crates/rust-widgets-font/Cargo.toml`（integrity）
加四个 font 门禁（data opt-in、licenses、generated table integrity、
runtime fonts opt-in）。证据等级 `PASS(contract)`/静态检查；证明分片与许可
契约，不证明渲染字形质量。

**B35-PKG-05 — rust-widgets-cli（rwui）**：运行
`cargo test --manifest-path crates/rust-widgets-cli/Cargo.toml`
（cli_check、cli_create、cli_create_compiles、css_cascade、rust2json）加
`bash tools/check_cli_create_output_compiles.sh`。生成的 Rust 输出能编译属
`PASS(cross)` 级证据；该入口同时服务 P6-07 的“可生成且可验证”。

**B35-PKG-06 — mobile-services**：运行
`cargo test --manifest-path crates/mobile-services/Cargo.toml`。证明
android/ios/harmony/unsupported 的 bridge 与类型契约；设备上的真实服务行为
（keep-awake、haptics、permissions、notifications、share、deep links）归
§4.5.7–§4.5.9 与 P6-06 的设备级验证，不以包内单测替代。

**B35-PKG-07 — suite/plot 控件纳入 §4.4 口径**：把 `snapshots/suite-svg/` 与
`snapshots/plots-svg/` 覆盖的控件补进 §4.4 的外观基线、布局组合与 UX/DX/AI 评分对象
集合，评分按 §4.4 在测试报告中保存；当前 `○`，不得因包内快照门禁通过而直接记为
体验验收通过。

### 12.3 语言绑定矩阵

| ID | 范围 | 入口与复跑命令 | 证据等级 | 断言边界 |
|---|---|---|---|---|
| B35-BIND-01 | 全部直接 FFI 绑定的静态符号覆盖（`rw_*`、`RW_VALUE_*`） | `bash tools/check_binding_symbol_coverage.sh` | 静态检查 | 证明符号可命名，不证明运行时类型正确 |
| B35-BIND-02 | Python 运行时 ABI（`bindings/python/test_abi_contract.py`） | 由上一门禁的运行时半段执行；需已构建的库 | `PASS(native)`（宿主 FFI） | 证明调用穿过 FFI 且 argtypes/restype 正确；不证明 GUI 呈现 |
| B35-BIND-03 | Node 绑定 icon 契约 | `bash tools/check_node_icon_contract.sh`（含 `bindings/nodejs/verify_icon_contract.js`） | 静态 + Node 逻辑 | 不证明浏览器或 GUI |
| B35-BIND-04 | Java/C++/Android/iOS 声明面与 P6-01/P6-02 导出一致性 | `bindings/java/`、`bindings/cpp/rust_widgets.hpp`、`bindings/android/`、`bindings/ios/` 对照 P6-01/P6-02 的导出/头文件检查 | 静态检查 | 声明一致不证明 JNI/UIKit 运行；设备行为归对应 OS 段 |

### 12.4 应用、文档与资产矩阵

| ID | 范围 | 入口与复跑命令 | 证据等级 | 断言边界 |
|---|---|---|---|---|
| B35-ASSET-01 | demo 独立 crate 编译（control、finance、code_editor、wasm_gallery、atlas_console、chart_examples） | `bash tools/check_demo_crates.sh` | `PASS(cross)` | 编译不证明 demo 运行或视觉正确 |
| B35-ASSET-02 | demo smoke 与 embedded schema | `bash tools/smoke_demos.sh`、`bash tools/check_embedded_demo_schema.sh` | `PASS(contract)` | smoke 只证明关键控件创建/渲染生命周期与 embedded schema，不证明真实窗口呈现 |
| B35-ASSET-03 | cookbook 三语构建与 API 存在性 | `bash tools/check_cookbook.sh`、`cargo test --test cookbook_embedded_paths_test`（以文件头声明的编译前提为准） | 静态检查 + `PASS(contract)` | 文档-代码一致不证明行为 |
| B35-ASSET-04 | i18n 目录一致性 | `bash tools/check_i18n_catalogue.sh`、`cargo test --test i18n_dual_language_snapshot_test`（以文件头声明的编译前提为准） | 静态检查 + `PASS(contract)` | 目录齐备不证明翻译质量 |
| B35-ASSET-05 | 主题 fixture 与 token | `bash tools/check_theme_fixtures.sh`（内部调用 `audit_theme_tokens.py`/`audit_control_theme_reach.py`） | 静态检查 + `PASS(contract)` | fixture 可加载不证明美观；§4.4 评分另计 |
| B35-ASSET-06 | benches 回归 | `bash benches/run_benchmarks.sh`（quick 档）对照 `tools/bench_baseline.txt` | 测量证据 | 测量不证明功能正确；显著回退按 §8 闭环 |
| B35-ASSET-07 | 发布面 | `bash tools/check_declared_targets_ship.sh` | 静态检查 | 只证明声明 target 的路径随包发布 |
| B35-ASSET-08 | 全量门禁批量 | `bash tools/run_all_gates.sh --summary` | 批量汇总 | `TIMEOUT`/`NOT-RUN` 单列不计通过；host-limited 门禁按脚本探测输出，不因批量通过而升级 |

### 12.5 完成情况矩阵

| 条目 | 状态 | 证据等级 | 备注 |
|---|---|---|---|
| B35-PKG-00 盘点 | ✓ | 盘点 | §12.1 资产表已登记；PKG-01~06 执行与边界已记入 2026-12-31 日志 |
| B35-PKG-01 suites | ✓ | contract/外观基线 | 2026-12-31 日志：default 及 7 组 feature + no-default 测试通过，快照/约定/控件数门禁 PASS；不证明真实呈现 |
| B35-PKG-02 plots | ✓ | contract/cross/外观基线 | 2026-12-31 日志：default、各 feature 与 tablet/mobile 转发格测试通过，快照门禁 PASS；不证明其它 OS 运行 |
| B35-PKG-03 icons | ✓ | contract/静态 | 2026-12-31 日志：integrity 5/6 passed、5 项 icon 门禁全部 PASS（安装 node 依赖后 `check_node_icon_contract` PASS） |
| B35-PKG-04 font | ✓ | contract/静态 | 2026-12-31 日志：全 font feature 下 integrity 9 passed，4 项门禁 PASS；不代表字形渲染质量 |
| B35-PKG-05 cli | ✓ | contract/cross | 2026-12-31 日志：包内/集成 83 passed、1 ignored（需门禁）；`check_cli_create_output_compiles.sh` 五 profile 编译 PASS |
| B35-PKG-06 mobile-services | ✓ | contract | 2026-12-31 日志：12 passed；仅 bridge/类型契约，设备行为仍按对应 OS 段 |
| B35-PKG-07 suite/plot 控件体验口径 | ○ | 外观基线/评分 | 依赖 §4.4 执行到位 |
| B35-BIND-01–02 绑定静态/运行时 | ✓ | 静态/native（FFI） | 2026-12-31 日志：153 符号覆盖与 Python 运行时 ABI 契约 PASS；不证明 GUI 呈现 |
| B35-BIND-03 Node icon 契约 | ✓ | 静态 + Node 逻辑 | 2026-12-31 日志：安装 node 依赖后 `check_node_icon_contract` PASS；不证明浏览器或 GUI |
| B35-BIND-04 Java/C++/Android/iOS 声明面 | ✓ | 静态检查 | 2026-12-31 日志：JNI 57/57 与 19/19、ABI 头文件/version/符号数、rw_ 前缀门禁 PASS；不证明设备运行 |
| B35-ASSET-01–02 demo | ✓ | cross/contract | 2026-12-31 日志：6 个 demo crate 编译 PASS（清理磁盘后复跑）；smoke 与 embedded schema PASS；不证明真实窗口 |
| B35-ASSET-03–05 文档与主题/i18n | ✓ | 静态/contract | 2026-12-31 日志：cookbook 三语与控件图 PASS、cookbook 测试 10 passed；i18n 目录与双语言测试 1 passed；主题 fixture 同步 PASS |
| B35-ASSET-06 benches | ✓ | 测量 | 2026-12-31 日志：脚本修复后完整 quick 重跑 9/9 passed；baseline 为 macOS 非门禁记录，未作跨主机阈值对比 |
| B35-ASSET-07 发布面 | ✓ | 静态 | 2026-12-31 日志：39 个声明 target 均随包发布 |
| B35-ASSET-08 门禁批量 | ○ | 批量汇总 | 按用户规则未跑全量门禁，记为 NOT-RUN |

`○` 表示本计划尚无该范围的日志证据；执行后按 §2.3 判据与 §11 符号升级，
`SKIP(host-limited)` 保留缺失条件与复跑命令。

### 12.6 原始条目进度

| 原始条目 | 当前状态及范围 |
|---|---|
| B35-PKG-00 | **待执行**：初版盘点已写入 §12.1；逐包断言边界登记未闭合。 |
| B35-PKG-01–P06 | **待执行**：各嵌套包测试与门禁未按本节逐格记入日志。 |
| B35-PKG-07 | **待执行**：suite/plot 控件未进入 §4.4 评分对象集合。 |
| B35-BIND-01–04 | **待执行**：绑定符号与运行时契约未按本节记入日志。 |
| B35-ASSET-01–08 | **待执行**：demo、cookbook、i18n、主题、bench、发布面与门禁批量未按本节记入日志。 |

### 12.7 维护联动

- §10 的触发条件补充：新增/删除嵌套包、绑定、demo、bench、语言目录或主题 fixture 时，
  本节矩阵同步增删行；嵌套包 feature 组或 `required-features` 变化时重核 §12.2 的格。
- 新增 `tools/check_*.sh` 自动进入 `run_all_gates.sh` 的磁盘枚举，无需登记即可被批量
  执行；但对应资产行（§12.2–§12.4）须在新增资产时补充。
- 本节条目与 §5 的 P0–P8 并列执行，不改变阶段顺序；嵌套包与横切资产测试不阻塞
  平台测试，也不被平台测试阻塞。证据等级与结果判据沿用 §2.3。
