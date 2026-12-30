# Windows 桌面共享验证

2026-12-26，Windows 11 x64，Microsoft Store 桌面包 26.1218.6710.0，内置 Codex 0.180.0-alpha.5.1。结论仅适用于从新入口启动的窗口。没有把正在运行的私有桌面进程改成共享服务。

## 2026-12-30 候选 X

Windows 11 x64，官方桌面包 26.1218.14179.0，内置 Codex 0.180.0-alpha.5.1。Windows 程序 SHA-256 为 `a5a50d6af98155216937d8e251b13d6f7d95dbe07dbcb7e3c84d4f8444906a0d`。

- 旧版实测桌面向桥接传入代码执行和桌面工具开关，独立预启动的 App Server 没有这些参数。浏览器运行时配置的 CLI 指向 JMux。新版首次启动由桥接把官方参数及环境传给包内程序。已运行的服务保留原环境。
- 使用独立配置、临时目录与回环模型桩验证 `tray --native --autostart`。正式优化程序通过已注册的应用执行别名启动，系统返回 `OpenAI.Codex_2p2nqsd0c76g0!App`。确认共享响应、重复打开、退出联动，以及桌面传入的 `features.code_mode_host` 和 `codex-app-tools` 开关均到达实际服务。隔离桌面未传入日常客户端的 statsig 开关。没有登录真实账号测试网页检索、点击、组织策略和工具审批，也未实测系统重启、任务栏图标的像素尺寸或 Windows 10。
- Windows 原生筛选测试 30 项通过，另单独通过启动别名验证和 `windows_remote_control.py` 的 automatic 契约。官方代理替代 SSH，原工作树移走后仍能归档和确认删除。WSL 隔离会话实测原目录缺失时 `fs/getMetadata` 返回系统错误 2，按线程 ID 归档与删除均成功。没有对真实远程会话执行写入。Web 两套构建、windows-remote、windows-remote-archive、Linux 严格 Clippy 和 71 项单测通过。
- 临时副本初次监听成功但回环连接超时。经授权，仅对该副本和双端 127.0.0.1 临时允许 TCP，`binary.py` 校验 19 项资源及负例通过，规则已删除。Inno Setup 7.1.1 生成未签名的 `JMux-1.0.0-X-x64.exe`，SHA-256 为 `1eae393d95d870f7b79a60cce9c194d1e0fbbf1091320d5177062b2cabb58d88`。没有安装或覆盖日常程序。

## 原启动命令自动接入

2026-12-27，Windows 11。交互式 `jmux start`、`jmux start --interactive` 和无参数启动使用同一逻辑。无需输入下面的单独诊断命令。没有授权工作区、未安装官方桌面包或 `JMUX_CODEX_DESKTOP=0` 时保持原有服务模式。非交互进程可以在用户桌面会话中显式设置 `JMUX_CODEX_DESKTOP=1`。

先验证并复用已有本机端点，缺少端点时运行桌面包内置的 `app-server --listen unix://`，再为这一次启动的窗口指定共享适配器。端点存在但无法确认时不删除或替换。共享不可用时仍可使用普通桌面功能。程序不会自动退出已有桌面。关闭 JMux 时保留已有端点以及仍在用或无法判断是否空闲的服务。普通桌面图标不会自动转为共享入口。

- Windows 原生启动专项与平台契约共 5 项通过。控制、任务与交互三个驱动通过。正式构建运行 `tests/windows_desktop.py --auto --launcher target/release/jmux.exe`，在独立环境确认同一条 start 命令产生监听、私有端点和桌面启动进程。
- `--auto --gui` 首次未在等待窗口内找到输入控件，复测从真实隔离窗口向回环模型桩发送合成请求，JMux 实际任务路由接续同一轮，完成追问、中断、错轮与过期拒绝。按下文的隔离方式，在该调试副本中禁用了外部导入和 Windows 沙箱安装，未操作日常线程。
- 独立副本通过格式、严格 Clippy 和 67 项 WSL2 单测，以及 windows-live-status、windows-tasks、prompts 三组浏览器回归。原生构建保留既有未使用项告警，Web 构建保留大分块提示。
- 用户授权的 Windows 试用部署使用包含原有 P12、P15、P17 待验改动的整合构建，终端恢复仍关闭。程序 SHA-256 为 `b7bab94a79b768a60ccbb109095098de28b4edf1fb0384c87ba39961432cc79a`，19 项内嵌资源已核对。设备配对和两个授权工作区保留。原图形客户端关闭窗口后仍驻留托盘，复核没有运行中的轮次后通过菜单正常退出。由于服务此前已经启动，本次切换仅补用一次桌面启动入口，后续完整启动只需 `jmux start`。
- 实际进程链确认运行中的图形客户端调用本次 JMux 适配器，内置 CLI 代理连接同一私有套接字，独立托管守护进程未启动。模型目录可读。HTTPS 与本地启动标识相同，脚本摘要匹配，未登录状态和任务查询返回 401，两个未登录 Upgrade 检查通过。已登录手机的真实操作由用户复验，没有向真实线程代发消息。四环境交接仍然待验。

## 单独诊断与手动回退

1. 完成并保存当前工作，完全退出普通桌面应用。不要停止尚有任务的共享服务。
2. 若同一用户已有可用的本地 Codex 控制端点，直接复用。否则在 Windows Terminal 运行 `jmux.exe codex-desktop serve`，保留该前台进程。它从当前用户的 MSIX 包取出内置程序，调用 `app-server --listen unix://`。不注册服务，不覆盖现有端点。
3. 在另一终端运行 `jmux.exe codex-desktop`。它校验当前用户、端点身份和模型目录可读性。通过后仅为这次启动的桌面进程指定 CLI 适配器。未就绪时走普通桌面启动。原来的桌面图标、命令行、守护进程和全局环境变量保持原状。
4. JMux 手机服务仍用 `jmux.exe start`，沿用 HTTPS、配对、工作区、权限和版本要求。确保三个进程使用相同的 Windows 用户和 Codex 目录。在授权目录内新建会话，在手机上核对同一个会话和运行状态。启动进程 PID 不能证明已共享，已有窗口只会被唤起。若显示「外部运行中」，不要强行在另一控制端重复恢复。

仅在启动前选择兜底。运行期间不自动切换服务、重发任务或重新回答审批。控制端点更换后应核对正在执行的任务，再完全退出并重新启动桌面应用。回退时从原图标重开普通桌面应用即可。只有在确认相关任务全部结束后，才停止本次启动的前台服务。

## 实现与限制

桌面版的 `CODEX_CLI_PATH` 是本次验证过的客户端行为，未找到版本兼容承诺。启动器不向桌面程序传递 JMux 服务密钥。适配器在读取服务配置之前检查两条继承管道都属于同一用户的同一个官方桌面宿主，核对 MSIX 映像路径。启动配置和 OAuth 协商由内置 CLI 原样处理。常规 App Server 连接通过官方 `proxy --sock` 加入同代本机 Unix 套接字，双向转换 JSONL 与 WebSocket 消息。桌面专用启动参数不会重新配置已在运行的共享服务，插件、桌面工具、策略及账号切换须按版本另验。

没有新增公网或回环 RPC 监听。手机走原有受限任务接口，不能通过 HTTP 启动桌面或使用原始 RPC。已保存的对话可见并不代表取得实时轮次。尚未验证普通图标中的在途会话迁移，不能用此方法接管原来独立执行的轮次。

## 验证证据

| 检查 | 结果 |
| --- | --- |
| 探索 WebSocket 方式 | 隔离桌面通过有随机路径的临时本机验证器完成初始化及读写。换为 Windows 原生 Rust 监听后未收到连接，30 秒超时，原因未确定。候选已移除 TCP 方案，未开放防火墙。 |
| Windows 原生 `cargo test --locked --bin jmux -- desktop_ windows_contract` | 4 项通过，覆盖 JSONL 边界、启动协商分流、无端点选择和原有平台契约。 |
| `python -X utf8 tests/windows_desktop.py` | 独立用户目录、PATH 无独立 CLI。内置服务成功启动，重复服务与非桌面管道被拒绝。对未加测试探针的 release 程序用 `--launcher target/release/jmux.exe` 重测通过。另以空配置目录检查未就绪提示、普通桌面进程启动及无新增共享端点。 |
| `python -X utf8 tests/windows_desktop.py --gui` | Windows 可访问性接口仅操作当前测试进程的英文窗口。确认试验目录和模拟提供方后提交一条合成请求，回环模型桩保持首轮在途。真实窗口经桌面适配器调用初始化、模型和线程列表、创建线程、发起轮次。JMux 的实际 Axum HTTP 与 WebSocket 路由使用合成配对设备，在同一轮完成订阅、追问、中断。错轮、过期操作被拒绝，只有一轮，未创建额外终端。第二轮还核对了落盘的中断事件，服务仍存活。 |
| 原有 Windows 回归 | `tests/windows_control.py`、`tests/windows_tasks.py` 和 `tests/windows_interactions.py` 通过。外部官方 TUI 用例验证同轮追问、回答提问和取消审批。图形窗口专项没有批准真实命令。 |
| WSL2 回归 | Web 安装及构建、格式、严格 Clippy、67 项单测、windows-tasks、windows-live-status、prompts、stream 通过。Windows 构建有既有未使用代码警告，Web 构建有大分块提示。 |

图形专项使用单独的调试副本。为保护日常环境，该副本仅在测试时阻止 Windows 沙箱设置与外部配置导入、限制外网、启用辅助功能及记录脱敏方法名。首次测试遇到启动 OAuth 辅助通道与普通 RPC 混用、多个窗口及输出管道未释放，修正后重测。图形验证不等于未修改 release 版完整桌面体验。仓库中的 `--gui` 是手工测试，需在获准进行桌面首次设置的独立账号下运行。仅运行默认测试不会打开图形界面。

release SHA-256 为 `3798bf60a603bd29a045a89727db79838c3d689780969297c50866e391282046`，Web 修订 `ea6c9a14a19175acd8b5e750842fd7c1f6ba2f426b62220317702d0bc7bfd4d8`，19 项内嵌资源均核对。该独立候选不包含 P12、P15、P17 待验功能。真实登录与账号切换、系统沙箱安装、权限策略、工具、手机网络、休眠恢复和桌面升级仍需复验。P21 保持阻塞。

## 桌面退出后只读复连

2026-12-27，Windows 11，R10 `414c109`。本次 Windows 桌面和 JMux 使用同一个独立运行的 App Server。17:48 观察到两条运行中的轮次，因此验证方未关闭、重开或强制终止桌面。17:51 再次检查，桌面客户端、适配器和对应代理均已退出，原 App Server 和 JMux 进程未更换。

使用官方代理在退出后重新连接同一 Windows 套接字，初始化及当前账号会话列表读取成功。载入的线程由 9 条变为 2 条，主任务及其子任务仍为运行中。按 JMux 活动列表的账号和来源筛选，仅主任务作为独立记录返回。载入数量与持久历史数量不同。公网 HTTPS 和回环健康检查的启动标识一致，脚本及样式匹配 R10，未登录的 API 和 WebSocket 请求仍被拒绝。测试代理全部退出。

该证据限当前共享服务保持在线的情况。未代替已配对手机登录、发送、停止或审批，未验证电脑睡眠、重启、桌面工具依赖或从普通图标重新打开后的接入。P21 仍为 BLOCKED。

## 普通图标重开与共享入口复测

2026-12-27，18:31 通过普通图标重开 ChatGPT 后，桌面另起私有 App Server，原共享服务仍有活动任务。桌面提示「已在另一个应用中打开」。用户确认没有未保存草稿和独立任务并授权重开。通过「文件」中的「退出 ChatGPT」正常退出，保留原共享服务。18:39 使用同一 R10 程序的独立副本运行 codex-desktop，进程链确认桌面经适配器及官方代理连接原共享服务，活动任务仍在，用户确认恢复。没有改原图标、创建快捷方式或改全局环境。现有桌面使用的适配器及等待其输出关闭的辅助进程保留到桌面退出。

## 2026-12-30 候选 Y 的启动对照

[设计与边界](../plans/windows-desktop-tools.md)。在 Windows 11 x64 上使用已注册的主应用别名、隔离的用户配置与临时 CODEX_HOME。通过 Windows 进程信息核对主应用启动的长期进程，未记录认证请求、登录数据、实际用户名或 SSH 地址。

### 官方入口

Windows 主应用标识为 `OpenAI.Codex_2p2nqsd0c76g0!App`，别名为 `chatgpt-desktop.exe`。主窗口程序为包内 `app/ChatGPT.exe`。下方按参数分行展示首次启动观察到的本机命令，`<resources>` 代表安装包的 `app/resources`，`<home>` 代表当前 Codex 配置目录。

```text
"<resources>\codex.exe"
-c features.code_mode_host=true
app-server --analytics-default-enabled
-c plugins.codex-app-tools@openai-bundled.mcp_servers.codex_app.enabled=true
-c features.windows_sandbox_service=true
--plugin-mcp-launch-cwd unified-computer-use@openai-bundled cua_repl "<home>"
--mcp-launch-cwd node_repl "<resources>\cua_node\bin\node_repl.exe" "<home>"
--mcp-launch-cwd artifact_session "<resources>\cua_node\bin\node_repl.exe" "<home>"
```

再次启动同一配置时还观察到 `-c features.statsig_gates=true`。该开关由官方客户端下发。两次都没有单独的 `goal` 启动命令。

### JMux 共享入口

- X 版指定桥接程序后，桌面未传入上述沙箱开关与三组 MCP 工作目录。实测已有独立服务时，桌面启动时间晚于正在执行任务的服务，桥接仅启动 `app-server proxy --sock`，桌面参数也无法追加给旧进程。
- Y 版对已实测的 26.1218.14179.0 包补全缺项，显式值优先。归一化临时目录后，首次启动的程序和实参共 21 项一致。共享服务另需 `--listen unix://` 或 `--listen unix://<独立端点>`，桌面经代理连接。浏览器 CLI 配置指向桥接时，另加仅本次进程生效的官方程序路径覆盖。标准输入输出桥接、进程父子关系和用户授权状态仍有差异。
- 原生功能开关查询显示本机和两台已连接的 SSH 主机均有 `goals=true`、`defer_goal_tools=true`，两种桌面日志均出现 `thread/goal/get`。功能开启不证明特定模型、会话或菜单会展示目标操作。
- Windows 服务列出 `node_repl` 与 `cua_repl`。两台 SSH 主机均未列出它们。一台配置了 `npx -y chrome-devtools-mcp@latest`，工具数为 0，原生和共享日志都有初始化握手关闭记录。其非交互环境未在 PATH 找到 Chrome 或 Chromium，未见 DISPLAY 或 WAYLAND_DISPLAY。没有证据确定握手失败的唯一原因。另一台没有列出该 MCP。
- SSH 由官方桌面自行建立连接。JMux 手机端另用受管 SSH 连接运行 `codex app-server proxy`。没有向远端导出本地浏览器控制管道、屏幕或键盘权限。没有运行真实网页点击、鼠标移动、截屏或修改真实目标的验收。

### Y 版验证

- Windows x64 优化程序 SHA-256 为 `ec81f4a5650c411d75c0385e9957f740d7201ac287a5666aa3b3aa3b9c357e61`。静态核对 19 项 Web 资源。Windows 桌面及远程筛选测试 31 项通过，4 项需独立环境的测试未在该组运行。既有 Windows 未使用项告警仍在。
- 首次测试由 JMux 预建目录，因授予 SYSTEM 与管理员而被官方控制服务拒绝，报 `path is not private to the current user`。改由包内程序创建后复测通过。优化程序的隔离托盘验证覆盖默认端点已占用时旧服务保持在线、新桌面拥有单独的控制端点、重复打开、按开关保留或关闭桌面。另用临时驱动验证托盘退出后重新启动，能够找回已连接的独立桌面。
- 未安装到日常目录，未修改远端主机。没有实测从手机打开独立端点上的任务终端、Windows 10 和真实系统重启。Web 与 Linux 运行时代码未改动。
- Inno Setup 7.1.1 的无输出编译检查通过。回环验包的 UAC 请求未确认，已停止等待并核对临时规则为零。Y 版只交付未签名的独立程序和诊断脚本，未完成 Windows HTTP 资源和负例验证，未生成安装包。
