# Windows 原生桌面版验证记录

对应[任务台账](../tasks/windows-desktop.md)。Windows 11 x64 构建 26300 与 WSL2 采用隔离工作树，以下各阶段分别记录实际覆盖范围。

## D01

2026-12-27，R08 原程序使用新用例在无主根 setup 返回 1。原版用例清空 PATH 后仍能识别已注册桌面包，改用不可运行的隔离入口验证探测失败。

| 条件 | 结果和证据 |
| --- | --- |
| 启动和兼容 | PASS。Windows MSVC 1.97，`cargo build --offline --locked -j 1` 与 `python -X utf8 tests/windows_setup.py target/debug/jmux.exe` 通过。覆盖无主根绑定回环端口、重复配置、环境覆盖、旧单根与附加根、无效值不落盘 |
| 权限和能力 | PASS。`cargo test --offline --locked -j 1 --bin jmux -- workspace::windows windows_contract windows_account_contract desktop_auto_policy desktop_fallback --test-threads=1` 9/9，覆盖未登录、非所有者、旧客户端 409、无历史授权及控制端探测。隔离请求显式使用测试 HTTPS Origin |
| 兼容回归 | PASS。Web 构建修订 `a6be5677` 与 R08 一致，Vite 有大分块提示。WSL2 Rust 1.99.1 格式与严格 Clippy 通过，67 项测试通过。Windows 有原有未使用代码警告。未修改日常桌面或真实代理 |

## D02

2026-12-27，Windows 原生 `cargo test --offline --locked -j 2 --bin jmux -- workspace::windows windows_account_contract windows_contract --test-threads=2` 通过 10/10（30.77 秒），格式和差异检查通过。

| 条件 | 结果与证据 |
| --- | --- |
| 慢盘不阻塞、替换拒绝 | PASS。`slow_disk_does_not_block_others` 在模拟 30 秒挂起期间从另一盘获得结果，旧响应不覆盖。`account_drives` 在真实临时目录重命名和同名重建后收到 409，伪造旧卷也收到 409 |
| 边界与兼容 | PASS。`windows_account_contract` 经鉴权路由列盘；授权根保持空。`account_drives` 覆盖盘根、中文、敏感目录、错误输入与受限拒绝，原分页和联接测试通过。`volume_policy_and_mapping_identity` 用模拟卷类型和不同映射目标核对身份 |

Windows 增量缓存完成时出现系统错误 5 提示，测试进程退出 0。实物 USB 和网络盘单列 D12，不以模拟结果替代。

## D03

Windows 11，2026-12-27。使用官方本机 Codex 控制端、临时账号和本地模型桩，未连接日常任务。

| 条件 | 结果与证据 |
| --- | --- |
| 持久化与隔离 | PASS。`python -X utf8 tests/windows_tasks.py` 8 个隔离场景通过。账号用例用真实目录接口建立新任务，重新打开同一数据库后找回新线程，同目录已有线程不可见，其他用户无法登记。`tests/windows_history.py` 两种存储状态通过 |
| 失败与去重 | PASS。失效根和目录返回 409，目录外引用 404，同一请求只生成一个登记。原生账号契约、目录组 5 项与 `node web/tests/windows-files.mjs` 均通过。无控制台的 Claude 测试先返回 PTY_START_FAILED，改用独立 Windows 控制台执行 `claude_binding_contract` 退出 0 |
| 兼容 | PASS。WSL2 格式、严格 Clippy 与 67 项测试通过。实际可移动盘、网络盘及手机联调留给 D12–D14 |

## D04

2026-12-27。`npm run build` 通过，保留现有大分块提示。用 Chromium 逐个执行 web/tests 下的 windows-account、windows-workspaces、windows-remote-new、windows-terminal、windows-tasks、windows-remote-parity、launch-projects、windows-remote 和 windows-files，共 9 组通过。

| 条件 | 结果与证据 |
| --- | --- |
| 新建交互 | PASS。`windows-account.mjs` 验证刷新、脱机重试、主目录、输入跨盘路径、盘根、隐藏和搜索、取消、迟到响应与 409 保留表单。393×852 与 R07 盘符面板对照，320×640 路径未横溢，844×390 可滚动至确认键 |
| 平台兼容 | PASS。旧静态根、同名主机、远程必填首条消息、不可越权与 Linux 回归通过。长项目名原受 truncate 影响，限定项目列表恢复正常换行，320、390、768 宽度均通过 |

本地合成截图在 `target/windows-desktop/d04/`，使用 `JMUX_CAPTURE_DIR` 与 `JMUX_PROJECT_PREVIEW` 可重建。触屏真机与实际软键盘留 D13。

## D05

2026-12-27，Windows 11 x64 原生调试版。

| 条件 | 结果与证据 |
| --- | --- |
| 窗口与互斥 | PASS。`python -X utf8 tests/windows_tray.py target/debug/jmux.exe` 验证静默启动、重复启动只唤回原窗口、关闭隐藏、模拟 TaskbarCreated 后恢复、Tab 顺序、同数据库手动控制台排斥。`target/windows-desktop/d05/tray.png` 为合成窗口客户区截图，816×496，无文字截断 |
| 终端与自启 | PASS。原生独立控制台执行 `native_sessions tray_startup_owns_only_its_value desktop_auto_policy windows_account_contract --test-threads=1` 退出 0，覆盖 16 个终端、取消后原 PID 与输入、退出回收、启动项归属与静默策略。实际注销、双系统登录及设备键盘另验 |
| 回归 | PASS。WSL2 格式、严格 Clippy、67 项测试通过。Windows 原有未使用代码提示仍在。 |

## D06

2026-12-27。Win11 的 `tests/windows_wizard.py` 使用独立临时目录、短期 localhost 证书、Chrome 与虚拟 WebAuthn。

| 条件 | 结果与证据 |
| --- | --- |
| 首次配置与代理前置条件 | PASS（分层）。原生调试程序完成 RP ID 推导、端口冲突拒绝、损坏数据库触发配置回退、无工作区保存及自动重启。合成窗口截图 `target/windows-desktop/d06/wizard.png`。测试代理分别验证不受信任的证书、错误启动标识及 /ws、/shell 返回异常，不生成二维码 |
| 配对生命周期 | PASS（隔离）。使用同版测试 exe 的 `tray_fixture`，Python 本机 TLS 夹具与正式 Axum 路由、Win32 配对页和 Chrome 完成注册。刷新、取消、模拟锁屏均清除旧码，`tray_cancel_and_consume` 验证过期、挑战撤销及重复消费拒绝 |

原生程序独立端口的回环访问超时，直接网络链路未通过。未修改防火墙。隔离测试通过内存转发请求，非正式 exe 的 TCP 验收。此项必须在 D11 独立 exe 校验与 D13 真机重新验证。

## D07

2026-12-27。

| 条件 | 结果及证据 |
| --- | --- |
| 原生端点 | PASS。`tests/windows_desktop.py` 通过内置 CLI、重复启动、非桌面管道拒绝，`desktop_` 过滤组退出 0。未接管当前用户桌面或在途轮次 |
| 远端和授权 | PASS。`tests/windows_remote_control.py` 用官方本机控制服务和隔离代理通过追加、中断、审批、提问和历史续写四组，含撤权及过期拒绝。`project_permissions_are_explicit` 和 `codex::remote` 过滤组退出 0。`tests/windows_tray.py` 区分同名目录，取消后配置未变 |
| Web | PASS。windows-projects、windows-remote-control、windows-remote-parity 和 windows-remote 均通过。合成窗口见 `target/windows-desktop/d07/`。未连接真实 SSH，实测留 D14 |

## D08

2026-12-27。

| 条件 | 结果及证据 |
| --- | --- |
| 暂停及恢复 | PASS。独立控制台 `shell_contract` 建立实际事件与 Shell 两种 Upgrade 连接。暂停后均关闭，业务请求 503、健康 200；恢复后旧凭据 401，重新认证接回原终端并回显。`tests/windows_remote_control.py` 四组含远程视图暂停和过期拒绝通过 |
| 撤销与导出 | PASS。`tray_pause_and_revoke`、`tray_download_revocation` 验证双设备、独立版本、未用配对、票据及撤销范围。`tests/windows_tray.py` 解析导出 JSON 并核对字段白名单。按钮截图在 `target/windows-desktop/d08/` |
| 回归 | PASS。WSL2 格式、严格 Clippy 和 67 项测试通过。未对真实设备和服务执行暂停或撤销 |

## D09

Win11 原生 debug 下 tests/windows_tray.py 核对已有 HTTPS 模式、未勾选、空密码、默认端口、返回和单例。合成图保留在本地 target/windows-desktop/d09/{tray,network}.png。managed_credentials 随机测试项的创建、读回、删除及复查通过。tests/windows_tunnel.py 用隔离的 C# 进程切换冲突、离线退出、再次冲突及运行状态，检查参数和环境、拒绝无关文件、清理同实例遗留模板、任务取消释放 Job、同名外部进程仍运行。模板无明文，仅向本次子进程提供令牌。沿用 D06 每次配对前核验，未连接真实 frps，网络切换与外部兼容性留 D13。WSL2 fmt、严格 Clippy、67 项测试通过。

## T01

Win11 构建机已检测系统 WebView2。WSL2 在 web/ 使用 npm ci --offline --no-audit --no-fund、npm run build、npm run build:desktop 通过。手机资源修订仍为 a0b8879fc53c0505e8b8c90b1cd5317a694d35faafdb820fd77185462c3f8304。node tests/windows-desktop.mjs 以隔离桥接夹具跑六页、主题、暂停恢复、Escape 取消、失败配对、单设备撤销、授权确认、离线盘、跨盘粘贴、目录身份复核以及 1090×758、900×640、700×550 布局。node tests/windows-workspaces.mjs 回归通过。浅深首页、工作区、配对失败图保留于 target/windows-desktop/t01。对照批准稿，仅展示可证实的绑定时间、驱动器路径和运行中专用终端。未检查代理时不宣称公网可用。正式包不含夹具。Windows 真实窗口在 T03 验收。

## T02

在 Windows 11 x64 26300 用 MSVC Rust 1.97、系统 WebView2、Tauri 2.13.1、独立 Cargo 缓存离线构建。Windows 测试程序按 windows_tray:: 筛选并在独立控制台运行成功，含本机来源白名单与非法操作拒绝。使用独立用户目录和临时端口，原生 Tauri 窗口实际显示概览与空终端列表，空配置进入首次向导，辅助功能接口读回，正常退出。调试端口探测未连通，改用系统 UI Automation 和仅测试窗口的 PrintWindow。WSL2 格式、严格 Clippy 与 67 项测试通过。手机路由无管理命令，网络访问仍由原服务鉴权，不提供远程 Tauri 调用权限。

## T03

Win11 26300、175% 缩放、WebView2 142.0.3595.94。MSVC debug 版运行 python.exe -X utf8 tests/windows_tauri.py target/debug/jmux.exe。辅助功能接口按本次 PID 与 Tauri 窗口句柄定位。实际完成空目录首次配置入口、隔离配置重开、六页、切换主题、当前账号 C 和 D 盘列表、导出诊断字段检查、取消退出、关闭收起、重复启动唤回、取消在途配对、暂停和恢复、正常退出。合成截图在 target/windows-desktop/t03/tauri-{overview,dark,drives}.png。对照原稿 1090×758 逻辑尺寸，空数据时无虚构在线状态。tests/windows_tray.py 显式验证兼容窗口和控制台互斥。cargo fmt --check 通过，单独检查已有 include 测试文件发现旧行格式差异，按范围仅对齐本次修改。旧证书向导夹具已指定兼容模式，未重跑真实扫码，真实代理和双设备仍留 D13。

## D10

2026-12-27，Win11 x64 26300、175% 缩放、32 个逻辑处理器，MSVC Rust 1.97，Tauri 2.13.1，WebView2 142.0.3595.94。候选源自 11a9087 加本阶段软件渲染改动，具体提交回填台账。手机修订与 T01 一致，执行 npm run build 和 npm run build:desktop 后使用 cargo build --offline --release --locked -j 2，fat LTO、单代码生成单元、strip。独立程序 22,749,696 字节（21.70 MiB），SHA-256 为 `0ee3524a77a5dc473391913147227c63e8163ac85826aabf8deb2833424863b1`。

运行 [采样脚本](../../tests/windows_resources.py)，相同隔离配置、全局只读、空终端、无真实手机和外部代理。每轮新建私有目录，预热 60 秒，在初次静默托盘、偏好设置可见状态分别每秒采样一次，各 300 秒。只在空闲测量期间将本次设置窗口置于底层、停用其输入，采样后恢复并核对页面。此前有一次 PID 更换、一次结束时无法确认设置页，两轮作废。进程句柄及创建时间核对，控制台宿主不计入。R08 试用程序为 16.57 MiB，仅作相同配置的控制台参考，其编译参数不保证一致。5 分钟私有工作集为 2.42 / 2.46 MiB，CPU 计数无增量。原 Win32 管理窗口未做正式三轮，不能据此比较两套 GUI。

下表每对数字为私有工作集中位数 / P95，单位 MiB。CPU 为同秒采到的主进程及 WebView2 子树累计时间增量除以实际墙钟和逻辑处理器数。总量先按秒相加再计算分位数。详见[逐轮统计摘要](windows-desktop-resources.json)。

| 轮次 | 静默托盘 | 设置主进程 | 设置 WebView2 | 设置合计 | 空闲 CPU 托盘 / 设置 | 退出后数据总增量 |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 3.35 / 3.39 | 5.40 / 5.46 | 113.18 / 118.58 | 118.58 / 124.04 | 0 / 0.0568% | 20.12 MiB |
| 2 | 3.36 / 3.39 | 31.30 / 31.41 | 109.62 / 115.77 | 140.54 / 142.45 | 0 / 0.0758% | 8.12 MiB |
| 3 | 3.38 / 3.42 | 5.51 / 5.61 | 151.13 / 155.64 | 156.62 / 161.25 | 0 / 0.1403% | 12.54 MiB |

- 每轮 30 次开关、取消配对检查、暂停和恢复，每 10 次冷却 20 秒。只有一个管理进程，WebView2 子进程均已退出。第 10、20、30 次句柄分别为 697/696/692、696/692/692、699/698/694，末次线程数为 49、48、50，GDI 对象均为 189，USER 对象均为 85。末次主程序为 32.49、32.39、32.31 MiB，均高于 20 MiB 的托盘目标。独立去掉辅助功能驱动、业务交互，仅用托盘唤回和 WM_CLOSE 连续开关 40 次，句柄 383/388/390/388，GDI 19，最后额外冷却 45 秒维持 6.14 MiB。提示控件辅助功能与交互初始化可能影响常驻，下一轮用内存跟踪区分各自贡献。上述范围未确认持续资源泄漏。
- 35 MiB 设置页目标超出。主要开销为浏览器运行时，隔离 debug 短测 WebView2 约 679 MiB，软件渲染约 119 MiB，现仅对管理页采用软件渲染。第三轮 CPU 超过 0.1%，其中 0.1385% 来自 WebView2。后续评估按事件更新和降低未聚焦页面的刷新频率，并对照新版运行时。程序超过 20 MiB，增加 Tauri 依赖和桌面资源，后续比较体积优化和压缩构建。共享系统运行时安装成本另计。
- 各轮末次冷却的 WebView2 文件为 18.67、6.68、11.07 MiB。第一轮最后十次有 1 个运行时转储，另外两轮、40 次仅开关对照均为 0。应用未退出，后续操作可用，未保留转储内容，原因未定位。须在独立测试机复核反复创建销毁与运行时版本相关性，避免把此测试当作长期稳定性保证。
- 软件渲染版重跑实际窗口测试通过。快速重建后一次旧 UIA 驱动读取不到页面，另一个独立 UIA 客户端和同窗口截图确认页面存在。驱动仅重试只读查找，不重放点击。WebView2 异步文件解锁采用有限等待，异常退出后的本次测试实例和临时数据已核对并清理。
