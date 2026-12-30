# JMux 部署文档

本文只覆盖安装、配置、网络接入、配对、验证、备份与故障排查。开发、构建、测试和发布流程见 [DEVELOPMENT.md](DEVELOPMENT.md)；系统结构见 [ARCHITECTURE.md](ARCHITECTURE.md)。

下文的安装脚本和 systemd 操作适用于 Linux / WSL。Windows x64 仍在[原生验收](DEVELOPMENT.md#windows-x64-原生构建验证)阶段，使用普通用户和隔离数据目录，跳过服务安装。不要在 Windows 上启用 Linux 的 Claude 额度采集脚本。

Windows 的「环境变量 → 命令行 → CLI 搜索路径」可以留空。安装版启动时自动选取支持 `app-server proxy --sock` 的原生 `codex.exe`，并在这里显示实际路径。仅安装 Codex 桌面版也可使用其内置程序，无需自行创建 `packages` 目录。安装或升级 CLI 后重启 JMux 重新查找。可手动输入可信的绝对目录，也可以点击「选择文件夹」将目录加到最前面。多个目录用分号分隔。取消选择会保留原值，选择后点击「保存环境变量并重启」才生效。清空并保存即可恢复自动查找。

启动和 `doctor` 依次检查手动目录（`JMUX_CLI_PATH`）、当前 Codex 用户目录下的 `packages/app-server-daemon/current/bin` 和 `packages/standalone/current/bin`、PATH、已知安装目录和当前用户注册的 Codex 桌面包。已知目录包括 `%LOCALAPPDATA%\Programs\OpenAI\Codex\bin`、`%LOCALAPPDATA%\OpenAI\Codex\bin`、`%APPDATA%\npm` 和用户的 `.local\bin`。同组先查直接安装的程序，再查官方 npm 包内的原生程序。只有 JavaScript 入口时仍可用于普通终端。Claude Code 的 `bin/claude.exe` 直接运行，旧版 `cli.js` 交给 Node，忽略 cmd 和 ps1 脚本。CLI 检查不验证登录或共享服务是否在线。

Claude Code 优先使用手动目录和 PATH，也检查用户级安装、npm、常见包管理器、Claude 版本目录及 VS Code、Cursor、Windsurf 的 Anthropic 扩展内置程序。仅有编辑器扩展时也可以新建专用终端。自定义位置可填入 CLI 搜索路径。

**Windows 连接 WSL**　安装版只识别当前 Windows 用户仍注册的发行版。ChatGPT 桌面端在未登录配置中开启 WSL 自动连接后，即使未固定项目，JMux 也能查询该发行版的会话。明确关闭自动连接后，已保存的项目也不会触发连接。没有该设置时，JMux 继续按桌面端已保存的 WSL 项目识别发行版。手机 Codex 页按「WSL · 发行版名称」区分来源，展示该发行版默认 Linux 用户的可见会话。进入「新建 → 选择目录 → 远程」，选择对应的 WSL 主机，默认进入目录浏览器。可从主目录或根目录浏览该账号可访问的目录、直接输入绝对路径，也可从「已保存的项目」快速跳转。首次访问可能唤醒发行版。关闭再开启 WSL 连接后，保持项目页在前台即可自动重新发现主机。读取失败时提示会显示对应主机，连接恢复后自动消失。

需要支持 `--distribution-id` 的 WSL、发行版中的 Bash、Linux 版 Codex 和已运行的 App Server。无需配置 SSH。连接失败时，在对应发行版的默认账号下检查 `codex app-server daemon version`，或确认普通 App Server 已监听 `unix://`。独立命令行模式可用 `jmux.exe codex-remote list` 查看项目标识，继续按原有读写清单授权。重装发行版后需重新核对授权。

**远程 Claude**　在手机「新建 → 选择目录 → 远程」选好主机和目录，等待 Claude 显示「远程可用」再创建。JMux 通过 Codex 已保存的 SSH 身份或 WSL 发行版默认用户查询目标账号的 Claude Code，本机可以不安装 Claude。目录浏览依赖远程 Codex 控制服务，创建需该工作区可写并开启任务写入和终端控制。Linux 主机需要 Bash，Windows 主机需要 PowerShell。检测失败时重选目录可重试。选择 Claude 后读取目标账号的模型和思考强度，可留空使用 CLI 默认值。交互通过独立 SSH 或 WSL 终端进行，退出 JMux 时连接结束。

Windows 开始菜单和托盘版自动识别可用固定盘及 Codex 已保存的受管主机，首次启动无需选择工作区。以下目录限制仅用于独立命令行模式。使用命令行可通过 `setup --no-service --workspace "C:\work"` 指定。仅配置 `JMUX_WORKSPACE_HOME` 时仍是单根。需要更多目录时，在私有 `jmux.env` 中添加 `JMUX_WORKSPACE_ROOTS`，值为一行 JSON 字符串数组。也可用 `setup --workspace-roots` 传入相同 JSON。路径中的反斜杠需要按 JSON 规则转义。

```dotenv
JMUX_WORKSPACE_HOME=C:\work
JMUX_WORKSPACE_ROOTS=["D:\\项目 甲","C:\\其他工作区"]
```

运行 `doctor` 核对工作区数量，重启后在手机「新建 → 选择目录」先选择盘符，再进入已开放的目录。可见盘符不代表整盘可访问。未指定默认根时不能浏览或启动专用终端。附加根必须是目录，不能使用整个盘符、重复目录、网络路径或设备路径，所有根及子目录都拒绝联接和符号链接。附加配置无效时拒绝保存或启动。根或目录被替换后旧选择失效，需核实路径、重启并重新选择。需要开放整个本地固定盘时，另设 `JMUX_WORKSPACE_DRIVES=D:,E:`，或用 `*` 开放所有可用固定盘。这会同时扩大历史会话和文件的访问范围。清空开放盘符和附加工作区后重启即可恢复单根。目录设置约束 JMux 的浏览和启动范围，CLI 仍按实际账号和所选权限运行。

Windows 有授权工作区且未联动桌面时，JMux 启动会复用当前用户已就绪的官方 daemon 或普通 `codex app-server --listen unix://` 端点。未启用桌面联动且端点不存在时，自动使用已检测到的兼容 `codex.exe` 静默启动普通 App Server。仅安装 CLI 也可使用，无需另装 daemon。从 U 版起，若可信的共享端点连续两次拒绝连接，JMux 会尝试启动 Codex，由 Codex 自行恢复端点。若端点仍能连接、状态不确定或权限检查失败，JMux 会保留原端点。请核对 Windows 用户、`CODEX_HOME` 和端点权限，勿手动删除套接字。已单独启动的桌面实例不会自动接入。仅显式设置 `JMUX_TASK_WRITE=1` 才允许任务发送与中断，新建还需 `JMUX_TERMINAL_WRITE=1`。手动编辑配置文件后需重启 JMux，`JMUX_READ_ONLY=1` 优先。

**Windows 安装版默认开启「自动打开共享桌面」**。首次配置完成后，从快捷方式启动或登录自启时都生效。升级保留已保存的开关。首次切换前请保存工作并完全退出普通桌面应用。安装版和交互式启动（含 `start --interactive`）默认打开共享桌面。登录时首次连接失败后，托盘分别等待 3、8、15 秒再尝试，期间手机服务可用。无需另装 CLI 或执行额外命令。三个进程应使用同一个 Windows 用户和 Codex 目录。已有桌面窗口不会迁移，仍可能显示「外部运行中」。

安装版优先使用已核验的 Windows 主应用执行别名，别名不可用时使用包内程序。首次创建共享端点时由官方桌面提供浏览器授权环境、工具开关和运行参数。浏览器运行时指向当前 JMux 桥接时，仅在该服务中覆盖为官方 CLI，不改写配置文件。Y 版起，托盘启动共享桌面时若已有独立服务，保留它及其运行中任务，在同一账号下为新桌面另建私有端点。升级前请保存工作并完全退出原窗口和 JMux，安装后从 JMux 打开共享桌面。无需为了清理旧端点强制结束 Codex。浏览器插件和网页搜索仍受账号、组织策略与端侧授权限制。SSH 项目以目标主机的 MCP 工具与会话能力为准，不会自动获得本机浏览器、屏幕或键盘权限。

共享端点不可用时，安装版继续运行 JMux，可稍后从「会话」重试。交互式命令行启动可回退到普通桌面。未安装受支持的桌面包时照常启动 JMux。共享端点更换后先核对任务，再重新打开桌面，不会自动改道或重发消息。非交互式 `jmux.exe start` 默认不拉起窗口，设 `JMUX_CODEX_DESKTOP=1` 可在用户桌面会话中显式开启。设为 `0` 可关闭自动打开桌面窗口，后台共享服务仍会启动。

**V 版起，「偏好设置 → 退出时关闭 ChatGPT」默认关闭，升级后也默认保留 ChatGPT。** 开关与「自动打开共享桌面」独立，保存后立即生效。开启后请先保存工作，确认退出 JMux 时才会请求退出由本次托盘程序打开、已接入共享的 ChatGPT 桌面。启动环境设置 `JMUX_CLOSE_CODEX_DESKTOP=1` 可强制开启，设为 `0` 关闭。普通 ChatGPT 窗口、其他实例和独立控制服务保持运行。收起窗口和保存配置触发的重启会保留共享桌面。若 Codex 拒绝退出，请手动退出。首次从旧版升级时，请先完全退出旧版打开的 Codex 桌面，再启动新版。

若单独打开 ChatGPT 正常，但联动启动提示「无法加载组织设置」，先关闭「自动打开共享桌面」，保留 ChatGPT 独立运行。此时手机仍可使用已就绪的本机控制服务，但无法接管独立桌面正在执行的任务。FRP 手机入口与桌面访问组织服务是两条连接。保留报错窗口，在报错电脑以当前用户运行 `powershell.exe -NoProfile -File .\windows\diagnose-desktop.ps1`，核对程序版本、桥接及代理进程、系统代理开关和本次启动的故障标记。只有 `LogScope=CurrentLaunch` 表示已定位当前启动日志。脚本仅在本地打印摘要，未命中日志不表示服务正常。请勿发送原始配置、登录信息或日志。

单独诊断时，`jmux.exe codex-desktop serve` 以前台方式启动内置服务，`jmux.exe codex-desktop` 单独打开桌面。保留这两个兼容入口，不需要全局设置桌面变量。手机仍使用原 HTTPS、配对、目录和操作权限。处理审批或工具提问还需 `JMUX_APPROVAL=1`。

**从 Windows 电脑发起，离开后用手机继续**。在已授权的项目目录用同一 Windows 用户、相同 `CODEX_HOME` 打开 Windows Terminal，默认端点与共享桌面一致时运行 `codex --remote unix://`。若桌面使用独立端点，以上命令仍指向旧服务，应从共享桌面创建任务，JMux 的任务终端自动绑定当前端点。启动任务后保持电脑唤醒、JMux 和共享服务在线。在已配对的手机上打开「Codex」，选中同一会话即可追问或中断。处理待审批或工具提问还需 `JMUX_APPROVAL=1`，选项以控制端实际返回为准。

需要手动连接时，在 JMux 的「会话」页点「打开共享桌面」。端点缺失或确认拒绝连接时，JMux 会尝试通过官方桌面启动共享服务。控制服务就绪后，已连接的手机会收到能力更新通知，可重新选择本地目录。看到「共享已连接」后，从该窗口开始新一轮任务，手机就能在权限范围内追加指令、中断并处理共享服务提供的审批。已有普通窗口无法切换时，请在当前任务完成后完全退出 Codex，再从这里打开。

手机显示「外部运行中」时，JMux 会向当前共享服务复核线程和工作目录。该服务尚未接入的活动轮次只能查看进度、起草消息。等原客户端完成或在原客户端停止后，再从手机继续会话。不要在另一实例上同时恢复同一线程。

Windows 打开任务终端需 `JMUX_TERMINAL_WRITE=1`，归档、恢复和确认删除需 `JMUX_TASK_WRITE=1`。请把项目放在 Codex 配置目录之外。若项目目录与 `CODEX_HOME` 重叠且锁定了配置目录，JMux 会拒绝删除，需在本机管理线程。删除结果未确认时先核对本机会话和归档列表，详见[验收记录](validation/windows-task-terminal.md)。

要在 Windows 发送图片或普通附件，需显式设置 `JMUX_UPLOAD=1`。Codex 同时要求任务写入，Claude 同时要求终端写入与有效转录绑定。关闭上传后已发文件仍按 24 小时策略清理。

Windows 只读镜像默认关闭。需要时在私有 `jmux.env` 设置 `JMUX_MIRROR_READ=1`，按原有终端退出规则重新启动服务，再通过本机 `jmux mirror start codex` 或 `jmux mirror start claude` 明确启动共享来源。用 `jmux mirror list` 查询标识，`jmux mirror remove <UUID>` 只撤销共享。详见[本地接入、权限和回退](validation/windows-mirrors.md)。

Windows 状态页优先读取最近的 Codex 配额记录。点击「刷新」会立即查询 Windows 控制服务，同时重新读取 WSL 记录。服务商不支持实时查询时，额度和采样时间只随新的会话额度事件更新。超过 15 分钟或窗口到达重置时间时，刷新会自动查询当前控制服务。看到「等待更新」时，请查看采样时间和查询提示。「上次已用」只表示当时的用量。「等待新周期数据」表示已到重置时间，需等待新记录。

安装版会单独显示 ChatGPT 已保存、已注册且正在运行的 WSL 发行版额度。需要发行版内有 /usr/bin/python3，采样目录为默认用户的 ~/.codex/sessions。Windows 和各发行版的窗口分别显示，不合计。

Windows 上的 Claude 额度采集可在设置页启用。已有自定义状态栏时保留原配置。更换配置目录、卸载或回退前，先在设置页停用采集，再检查状态栏。程序路径变化时需重新确认。详见[采集设置验证](validation/windows-quota.md)。

### Windows 托盘

运行 `jmux.exe tray` 打开 Tauri 本机管理窗口。需要当前用户可用的 Microsoft Edge WebView2 Runtime，离线机器请提前准备微软官方安装包。窗口不能创建时可用 `jmux.exe tray --native` 打开兼容管理页，或使用 `jmux.exe start`。切换模式前先退出已有实例。管理页面只读取本机内嵌资源，WebView2 资料位于私有数据目录的 webview 子目录。关闭窗口收起到通知区域，单击图标恢复，右键菜单可退出。有专用终端时先确认清单。与控制台共用当前用户和数据库的运行互斥，重复打开会唤回窗口。通过“登录后自动启动”管理当前用户 Run 项，`tray --autostart` 遵循「自动打开共享桌面」设置。使用进程级自定义数据路径时应在原启动环境管理自启。原有 `start` 命令继续使用控制台。

首次配置填写手机访问的 HTTPS 地址和本机端口，核对自动提取的通行密钥域名后点击「保存并启动」。已有域名与 RP ID 变更可能影响原有通行密钥。进程环境覆盖配置文件的值须从启动环境调整。

在「权限设置」确认终端控制、任务写入、审批与提问、文件上传或全局只读的调整后，后续操作立即使用新权限。自动打开共享桌面在下次启动生效。「环境变量」用于修改监听与代理、CLI 搜索路径和接入方式。保存环境变量会重启并结束专用终端，请先保存工作。

点击“配对设备”后，托盘直接用运行中服务的启动标识核对公网 HTTPS 的 `/health`，无须从本机网卡绕回受信代理。两个实时入口的未登录检查也通过后才生成二维码及手动码。五分钟内仅可用一次。刷新、取消、关闭窗口或锁屏会撤销本窗口未使用的配对码。

**升级到 J 版时请先核对已配对设备。** 托盘启动时，原有的 `JMUX_WORKSPACE_HOME`、附加目录、盘符和远程项目列表不再缩小范围，已有配对设备也能查看新增范围的历史。设置页没有这些字段，升级时保留原文件中的设置。旧版 `JMUX_WORKSPACE_MODE` 已停用，`JMUX_CODEX_REMOTE_WORKSPACES` 和 `JMUX_CODEX_REMOTE_CONTROL` 仍用于独立 CLI 的远程项目范围。它们不参与配对或 TLS 校验。需要限制目录的实例请继续使用 `jmux.exe start`。

「会话」列出本机专用终端。通过 FRP 打开浏览器的 Codex 页可查看本机和已连接远端的项目与归档。无需复制项目标识。新建时可选择本机固定盘、远程 Linux 主目录或根目录、远程 Windows 盘符。Windows 安装版按 ChatGPT 桌面端设置的项目名称和顺序展示本机、SSH 和 WSL 会话。改名或调序后点击「刷新」同步。点击项目右侧的「＋」新建会话，自动选择对应主机和项目根目录。目录失效时需重新选择。没有明确归属的会话按同一主机下最具体的项目根目录匹配，未匹配时按实际目录分组。搜索支持项目名称和工作目录。打开「更多操作」或向左滑动空闲会话可归档。在「已归档」中打开同一菜单即可恢复或永久删除，删除需再次确认。请先核对主机和目录。需要已配对设备、任务写入权限和支持相应操作的远程 Codex。全局只读、正在运行、等待审批或列表过期时不能提交。归档结果未确认时，请对照未归档和已归档列表，避免重复提交。提示可手动关闭，刷新或 10 秒后自动清除。提示消失不代表操作已成功。加载某台主机更早的会话会暂停该主机首页轮询，手动刷新回到最新一页。「打开共享桌面」会尝试复用控制端点，原窗口的在途线程仍以实际归属为准。

概览的“暂停访问”保留正在执行的任务和专用终端，拒绝除健康检查外的新访问，断开已有连接，作废登录、待用配对及挑战。暂停状态保存在当前数据库，重启后仍有效。请用同一数据目录打开托盘并恢复访问，再从手机使用原通行密钥重新登录。已提交的操作须先核对结果。

“设备与诊断”按具体凭据撤销选中的设备。导出仅在私有数据目录创建 JSON 文件，包含程序及协议版本、Web 修订、采样时间、平台、暂停状态和绑定数量。

状态页的 Codex 窗口按返回的周期命名，显示已用与剩余比例、重置倒计时和浏览器本地时区的绝对时间。进度条表示已用比例。优先显示 Windows 本机 Codex 的“本地记录”，保留原采样时间。没有可用的本地窗口时才向控制端发起“实时查询”。超过 15 分钟或已重置的窗口隐藏比例。若刚切换账号，本地记录可能仍来自上一账号，请核对采样时间和托盘进程使用的 `CODEX_HOME`。远程主机的用量不会自动叠加。

### Windows 单实例验证步骤

从原生控制台运行，保留标准输入、输出与错误流。勿将配置、二维码或配对码放入日志。先使用普通账号、空数据目录、非敏感项目和隔离代理。下例域名需替换为已配置 HTTPS 的实际测试域名。

```powershell
.\jmux.exe setup --no-service --workspace "C:\work" --origin https://jmux.test --rp-id jmux.test --terminal-write 1
.\jmux.exe doctor
.\jmux.exe start
```

在另一窗口执行 `jmux.exe doctor --check-proxy`。程序会比对本机和 HTTPS 地址的 /health 启动标识，检查 /ws 与 /shell 的未登录 Upgrade 请求均收到 401。通过后运行 `jmux.exe pair` 再次检查并显示二维码。实际登录连接、配对与撤销需用手机核验。常规 doctor 只检查本地，服务已启动时请使用带探测的命令。CLI 版本探测失败、配置错误或端口占用时会返回非零退出码。

- Windows 默认将 jmux.env、jmux.db 放在 `%LOCALAPPDATA%\JMux\data`，进程的 JMUX_DATA_DIR 可指定绝对路径。JMUX_ENV_FILE 与 DATABASE_PATH 可分别指定私有文件位置。进程环境优先于配置文件，数据目录和配置文件位置由启动环境确定。快捷方式与控制台应使用同一配置。
- 新建目录仅授权当前账号、管理员和系统账号。已有权限过宽时拒绝使用，保留原文件及权限。先检查目录、配置和数据库 ACL，完成一致性备份再处理。重复执行 setup 不清除数据库。
- 保持回环监听和可信代理边界。未启用写入时不允许操作终端。`JMUX_READ_ONLY=1` 优先于写入设置。服务退出、升级、崩溃或注销会终止专用进程，手机网络断开只释放连接。

`doctor --check-proxy` 和 `pair` 默认校验公共 HTTPS 证书。使用私有证书的组织可在本机设置 `JMUX_PROXY_CA_FILE` 为 PEM 格式的 CA 公共证书绝对路径，仅影响 Windows 的代理检查和配对前探测。客户端仍需独立信任证书。不要填写私钥。公共域名无需此配置。

本机 Claude、本机 Codex 和远程 Codex 的初始提示均可留空。选好工作目录后，可输入 `$` 选技能、`/` 选命令或 `@` 引用文件。本机 Claude 支持项目和用户目录的技能及命令，开头选中的技能会转换为 Claude 的斜杠命令。远程 Codex 只从已选主机获取建议。

### Windows 覆盖安装

升级前先通过托盘退出 JMux。若 H 或更早的安装器替换 `jmux.exe` 时提示 `DeleteFile failed; code 5`，取消安装，不要跳过文件，改用 I 或更新的安装包。Codex 桌面可能在托盘退出后继续使用共享转发进程。I 版安装器会尝试在同一目录给仍在使用的程序改名，让原连接继续使用旧文件。未能改名时会停止升级，请保存工作并退出使用共享连接的 Codex 桌面后重试。

若看到 `jmux.exe.previous-<摘要>.old`，待原进程退出后，下次升级或卸载会核对内容摘要并清理。

P 版起可从安装目录打开 `uninstall.exe`，也可从 Windows「已安装的应用」卸载。默认保留 `%LOCALAPPDATA%\JMux\data`。如需彻底清理，勾选「同时删除我的所有 JMux 数据」，再点「卸载并删除」。此操作会永久删除默认目录中的配置、配对、数据库、备份、缓存和诊断记录，并清理本实例配置对应的托管 FRP 凭据。外部自定义数据目录、项目和 Codex、Claude 自身的会话文件不在清理范围内。静默卸载和换目录升级保留数据。更换安装位置不会移动默认数据目录。

Q 版卸载遇到占用时会尝试显示进程和 PID。先保存专用终端和 Codex 中的工作，再决定是否请求退出。关闭共享窗口可能中断手机连接和运行中的任务。若 Codex 仍在后台运行，请从系统托盘退出后重试。向导不会强制结束进程。清理数据时会短暂重试文件占用，持续失败会显示目录、失败步骤和可用的系统错误。取消卸载无法恢复已删除的数据。

### Windows 防火墙与 FRP

安装向导可输入目录或点击「浏览」选择本地文件夹。默认安装到 `%LOCALAPPDATA%\Programs\JMux`，请使用当前用户可写且其他普通用户无法修改的目录。原目录升级会沿用已有设置。更换位置时，安装器先打开旧版卸载向导，需要本人确认。旧版卸载会清理原路径管理的防火墙规则和登录启动项，保留默认数据目录中的配置和配对。新位置安装完成后，按需重新开启登录启动，并在「环境变量」中重试授权。静默安装无法自动迁移已有安装。

安装完成页默认勾选「启动 JMux」和「创建桌面快捷方式」，可分别取消。已存在的同名快捷方式会保留。静默安装跳过这两项。手动启动会显示管理窗口，已有实例时会唤回原窗口。登录启动保持静默。

「允许本机代理通过 Windows 防火墙连接 JMux」默认不勾选。勾选后，Windows 会按需请求管理员确认。O 版起由安装目录中的 `jmux.exe` 请求授权，仅在后台执行内嵌的防火墙脚本。确认后为当前安装路径的 `jmux.exe` 添加 `JMux Loopback` 入站 TCP 规则，来源和目标均为 `127.0.0.1`。跳过、取消或失败时程序仍会安装，完成页显示结果。静默安装跳过授权。卸载时只删除本次安装管理的规则，清理失败可重试或取消卸载。

**frpc 与 JMux 同机**时，保持 `HOST=127.0.0.1` 和 `SERVER_PORT=3001`，将 frpc 的 `localIP` 设为 `"127.0.0.1"`、`localPort` 设为 `3001`。可使用已有 HTTPS 代理，也可在「环境变量 → 接入方式」中选择「由 JMux 管理 frpc」。两种方式均需配置公网 HTTPS 和 WebSocket 转发。

**frpc 在另一台局域网电脑上**时，先停用本机托管的 frpc，选择「使用已有 HTTPS 代理」并保存。例如 JMux 电脑地址为 `192.168.28.20`，运行 frpc 的电脑地址为 `192.168.28.1`。在 JMux 的「环境变量」中按下例填写，或把相同字段写入私有 `jmux.env` 后重启。

```dotenv
SERVER_PORT=3001
CLIENT_IP_HEADER=x-real-ip
HOST=0.0.0.0
TRUSTED_PROXIES=192.168.28.1
```

在安装版管理窗口切换到局域网监听、更换局域网监听地址、端口或受信代理，以及切回本机回环时，点击「保存环境变量并重启」会请求更新防火墙。规则更新成功后程序自动重启。取消授权或更新失败时，程序尝试回退这次配置并保留原进程。「环境变量 → Windows 防火墙 → 重试授权」仅按当前生效配置同步规则，不保存页面修改，也不重启服务。

在另一台电脑的 `frpc.toml` 现有 `[[proxies]]` 项中指定 JMux 电脑的实际地址和端口。

```toml
localIP = "192.168.28.20"
localPort = 3001
```

- `TRUSTED_PROXIES` 填 JMux 收到连接时看到的来源地址。授权后的 `JMux LAN FRP` 规则只允许这些来源连接当前程序的指定 TCP 端口。`0.0.0.0` 监听所有 IPv4 网卡，不能用作 frpc 的目标地址。
- 仅在可信入口覆盖客户端传入的 `X-Real-IP` 时使用 `x-real-ip`。若链路只提供 `X-Forwarded-For`，改用 `x-forwarded-for` 并核对代理跳数。无法保证请求头可信时使用 `none`。
- JMux 只管理本机规则。若另一台电脑限制出站，需在该机允许 frpc 连接 JMux 的 TCP 3001 端口和 frps 服务端。局域网内这段 HTTP 为明文，仅在可信网络使用。
- 保存并重启后，在 frpc 电脑上检查 TCP 连通性（Windows PowerShell 可用 `Test-NetConnection 192.168.28.20 -Port 3001`），再在托盘的「环境变量 → 代理检查」验证公网入口。独立 CLI 的 `doctor --check-proxy` 和 `pair` 还需要能从本机读取 `/health`。固定网卡仅允许 frpc 访问时，优先从托盘检查和配对。切回同机时恢复回环监听并清空受信代理，按生效配置更新防火墙以删除局域网规则。

### Nginx 终止 HTTPS 时的配对排查

连接顺序为手机或 JMux 电脑 → Nginx 的 HTTPS 站点 → frps 的 HTTP 虚拟主机端口或 TCP 隧道映射端口 → frpc → JMux。Nginx 向后端发送 HTTP，保留公网 Host、`X-Forwarded-Proto: https` 和 WebSocket Upgrade 头。frpc 的目标使用 JMux 电脑的局域网地址。证书留在 Nginx。检查域名时，必须从 JMux 电脑也能通过 HTTPS 访问同一个站点。

在故障 Windows 电脑的 PowerShell 中替换示例域名后运行。使用 `curl.exe` 避免 Windows PowerShell 的别名。命令不跟随重定向，也不忽略证书错误。

```powershell
Resolve-DnsName jmux.example.com -Type A
curl.exe --noproxy "*" --http1.1 --max-time 10 -sS -o NUL -w "HTTP %{http_code}" "https://jmux.example.com/health"
```

| 结果 | 处理 |
| --- | --- |
| `curl (35)`、HTTP 000 | TLS 握手未完成。检查 DNS、443 的实际监听服务、Nginx 域名匹配、证书链和网关回访路径。尚未收到 JMux 的 HTTP 响应。 |
| 解析包含 `198.18.0.0/15` | 这是测试保留网段，可能来自本机 TUN 或路由器的 Fake-IP。用 `Find-NetRoute -RemoteIPAddress 198.18.0.1` 和 `Get-DnsClientServerAddress -AddressFamily IPv4` 确认网卡与解析来源。在提供 Fake-IP 的设备上让此完整域名使用真实解析和可达路由。刷新缓存后复测。仅设置直连规则或 `--noproxy` 不能保证改变系统解析。 |
| 403、421 | 检查来源是否为受信 frpc、原始协议是否标为 HTTPS、公网 Host 是否保留。 |
| 502、503、504 | 检查 Nginx 的上游、frps 端口、frpc 在线状态、局域网目标和入站规则。 |
| 200 仍无法配对 | 托盘还要核对 JMux 响应和本机启动标识。确认代理不缓存 `/health`，`/ws` 和 `/shell` 保留升级头，未登录探测预期返回 401。 |

如果无法管理 DNS，可在 Windows 桌面「环境变量 → 监听与代理 → 入口解析 IP」填写实际 HTTPS 入口的 IP（`JMUX_ORIGIN_IP`）。先按下面的 PowerShell 命令验证同一条路线。输入完整的手机入口和从域名管理后台或运维方确认的真实 IPv4。测试网段、JMux 的 HTTP 端口和 frpc 的内网地址不能代替 HTTPS 入口。

```powershell
$u=[uri](Read-Host '手机入口网址（含 https://）'); $ip=[ipaddress](Read-Host 'Nginx 真实 IPv4'); curl.exe --noproxy '*' --resolve "$($u.DnsSafeHost):$($u.Port):$($ip.IPAddressToString)" --http1.1 --max-time 10 -sS -o NUL -w 'HTTP %{http_code}' "$($u.GetLeftPart([UriPartial]::Authority))/health"
```

仅在直连正常且确认目标为预期 JMux 后使用。保留原 HTTPS 域名和 RP ID。保存前先完成专用终端任务，保存会重启服务。该字段仅作用于 JMux 的代理检查，仍按原域名发送 TLS SNI、Host 和 Origin，并验证证书及启动标识。不会改动系统 hosts、手机 DNS 或防火墙。入口或 IP 更换后需重新核对，清空并保存可恢复系统解析。如果真实地址仍无法完成握手，先检查 Nginx 的实际监听和站点证书，或请网络管理员核对分流。

### Windows 候选安装和退回演练

在独立普通测试账号安装 A，确认程序目录为 `%LOCALAPPDATA%\Programs\JMux`，配置仍位于数据目录。快捷方式在缺配置时提示下一步。建立两个非敏感终端后启动 B 安装程序，运行标识应阻止文件替换。在 JMux 控制台按 Ctrl+C 查看受影响终端，回车取消并确认原连接、PID 和输入均可用。再次按 Ctrl+C 并输入 YES，待终端树回收且服务退出后继续。不要通过关闭窗口或强行终止进程执行正常升级。

停服后备份私有数据目录及显式覆盖的配置和数据库，保留同一时刻的 SQLite 相关文件。升级 B 后检查配置、数据库、已配对与已撤销设备，旧终端不应复活。卸载时保留用户数据，重装验证仍可读。另用隔离数据验证选择删除后默认目录已清空，重装后须重新配对。回退时先停 B、另存 B 的数据，再装 A。如有不兼容，恢复 A 对应的一致性备份并重新核对设备状态。任何一步失败时停止后续替换，保留证据和备份。

## 1. 部署前准备

必需条件：

- 可长期运行的 Linux 或 WSL2 主机。使用一键安装脚本或查看已有共享窗格时需安装 `tmux`。
- 一个域名，例如 `jmux.example.com`，并可将 A/AAAA 记录指向部署主机或代理。
- 443 端口对外可达，或由隧道/托管代理提供 HTTPS。
- 在主机上安装所需 CLI。服务账号需要能访问对应的配置、工作目录和 Codex App Server。
- 反向代理必须支持 WebSocket Upgrade，因为 `/ws` 和 `/shell` 使用 WSS。

JMux 不支持裸 IP 作为 `PUBLIC_ORIGIN`，因为 WebAuthn Passkey 不能可靠绑定公网 IP。不要直接把 JMux 监听地址暴露到公网；保持默认 `HOST=127.0.0.1`，由反向代理接入。

## 2. 获取与安装

### 2.1 一键安装脚本

发布到 `https://github.com/jackieonway/jmux/` 后，推荐使用仓库根目录的 `scripts/install.sh`：

```bash
curl -fsSL https://raw.githubusercontent.com/jackieonway/jmux/main/scripts/install.sh -o jmux-install.sh && bash jmux-install.sh
```

脚本会：

- 检查 Linux/WSL2 与 CPU 架构。
- 从 GitHub Release 下载对应架构压缩包。
- 校验 `SHA256SUMS`。
- 安装 `jmux` 到 `/usr/local/bin` 或 `JMUX_INSTALL_DIR`。
- 交互式执行 `jmux setup`，写入 `~/.jmux/jmux.env`。
- 运行 `jmux doctor`。
- 检查 `/health/probe` 的 `clientIpSource`。
- 输出反向代理、配对和后续验证指引。

可用变量：

```bash
JMUX_VERSION=v1.0.0
JMUX_REPO=jackieonway/jmux
JMUX_INSTALL_DIR=$HOME/.local/bin
JMUX_NO_SERVICE=1
JMUX_FORCE=1
```

脚本只负责二进制安装、基础配置与诊断；反向代理证书、DNS、frp 服务端和防火墙仍需按本文后续章节配置。

### 2.2 从 GitHub Releases 安装预编译二进制

仓库配置了 GitHub Actions：手动运行 `workflow_dispatch` 会生成工作流制品；推送 `v*` 标签会同时创建 GitHub Release。每个 Release 包含 Linux 多架构压缩包和统一的 `SHA256SUMS`：

|压缩包|目标 CPU|目标系统|
|---|---|---|
|`jmux-linux-x86_64.tar.gz`|x86-64 / amd64|Linux musl|
|`jmux-linux-aarch64.tar.gz`|ARM64 / aarch64|Linux musl|
|`jmux-linux-armv7.tar.gz`|ARMv7 hard-float|Linux musl|
|`jmux-linux-riscv64.tar.gz`|RISC-V 64|Linux musl|
|`SHA256SUMS`|—|所有压缩包摘要|

以下以 `jackieonway/jmux` 的 `v1.0.0` x86-64 包为例。安装前确认仓库、版本和 CPU 架构，按需修改变量。

```bash
set -euo pipefail
OWNER=jackieonway
REPO=jmux
VERSION=v1.0.0
ASSET=jmux-linux-x86_64.tar.gz

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

curl -fL \
  "https://github.com/$OWNER/$REPO/releases/download/$VERSION/$ASSET" \
  -o "$tmp/$ASSET"
curl -fL \
  "https://github.com/$OWNER/$REPO/releases/download/$VERSION/SHA256SUMS" \
  -o "$tmp/SHA256SUMS"

cd "$tmp"
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf "$ASSET"
cd "${ASSET%.tar.gz}"
sudo install -m 0755 jmux /usr/local/bin/jmux
jmux version
```

先确认目标机器架构：

```bash
uname -m
```

对应关系：

|`uname -m`|ASSET|
|---|---|
|`x86_64` / `amd64`|`jmux-linux-x86_64.tar.gz`|
|`aarch64` / `arm64`|`jmux-linux-aarch64.tar.gz`|
|`armv7l`|`jmux-linux-armv7.tar.gz`|
|`riscv64`|`jmux-linux-riscv64.tar.gz`|

也可以使用 `gh` 下载指定架构：

```bash
gh release download v1.0.0 \
  --repo jackieonway/jmux \
  --pattern 'jmux-linux-x86_64.tar.gz' \
  --pattern 'SHA256SUMS'
```

不要从未验证来源下载并直接以服务身份运行。

## 3. 初始化配置

```bash
umask 077
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --service
jmux doctor
```

`setup` 写入 `~/.jmux/jmux.env` 并初始化 SQLite。`--service` 安装 systemd 用户服务；如果不使用 systemd，改为 `--no-service`。

关键参数：

|参数|说明|
|---|---|
|`--origin`|手机访问的 HTTPS origin，仅 `https://域名[:端口]`，无路径|
|`--rp-id`|WebAuthn relying party，等于域名或其父域|
|`--port`|本机监听端口，默认 3001|
|`--host`|本机监听 IP，默认 `127.0.0.1`|
|`--trusted-proxies`|允许连接 JMux 的代理 IP/CIDR；非 loopback 监听时必填|
|`--client-ip-header`|`none`、`x-real-ip`、`x-forwarded-for`、`cf-connecting-ip`|
|`--proxy-hops`|从 XFF 右端跳过多少层代理，1..8，默认 1|
|`--service`|安装并启动 systemd 用户服务|
|`--no-service`|只写配置，不安装服务|

也可直接编辑 `~/.jmux/jmux.env`。修改后重启服务：

```bash
jmux service restart
jmux status
```

### 3.1 实例数据与 CLI 配置

同一用户下的可信实例可以使用日常登录账号的 `HOME`。Claude 默认读取 `~/.claude` 和 `~/.claude.json`，Codex 默认读取 `~/.codex`。如日常终端使用 `CLAUDE_CONFIG_DIR` 或 `CODEX_HOME`，请为服务设置相同的路径。共享配置也会共享登录状态、权限、插件、钩子和会话历史。

- `JMUX_DATA_DIR` 指向实例的私有数据目录，默认 `$HOME/.jmux`。使用根目录以外的绝对路径。不同实例使用不同目录，运维命令与其管理的服务使用相同目录。
- 启动前设置 `JMUX_DATA_DIR` 或直接指定 `JMUX_ENV_FILE`。默认配置、数据库、PTY 套接字和上传文件均归属实例目录。显式指定的 `DATABASE_PATH` 优先。
- `JMUX_WORKSPACE_HOME` 用于解析工作区相对起点。新建页从运行账号的系统主目录开始浏览。专用 CLI 继承服务的 `HOME`。
- 调整 `HOME` 前先备份配置，固定原数据目录，并核对存活会话。旧 Claude 历史不会自动合并，回退时需恢复原配置和环境。

## 4. systemd 用户服务

安装的服务单元位于 `~/.config/systemd/user/jmux.service`，执行 `jmux start`。启用 linger 可让用户在未登录图形会话时仍运行服务：

```bash
sudo loginctl enable-linger "$USER"
systemctl --user enable --now jmux
systemctl --user status jmux
journalctl --user -u jmux -f
```

管理自定义实例时，将命令中的 `jmux` 替换为实际单元名。停止服务时只操作对应的 HTTP 服务单元。

### 4.1 专用终端的后台运行

Linux systemd 用户服务新建 Claude、Codex 专用终端时使用 `/usr/bin/systemd-run --user --scope`。需要可用的用户服务管理器和创建临时 scope 的权限。保留默认 `KillMode=control-group` 即可。可用以下命令查看独立会话。

```bash
systemctl --user list-units 'jmux-pty-*.scope'
```

每个账号的专用终端上限为 16 个。达到上限后列表和新建入口会显示已用名额。断开连接或归档会保持进程运行，需要选择「结束」才能释放名额。普通 Codex 任务不计入限额。

关闭页面、断开终端或重启 HTTP 服务后，已独立运行的会话可继续执行任务。要停止任务，请在对应终端选择「结束」。重启时保留相同的数据库和 `JMUX_DATA_DIR`。资源版本变化时先刷新网页。主机重启、关闭 WSL 或停止整个用户管理器仍会终止进程。

首次升级前检查 `systemctl --user status jmux.service`。旧版创建的终端仍可能属于原服务的控制组，升级无法自动迁移这些进程。直接运行 `jmux start` 时使用独立进程会话，外部管理器若终止整个控制组，组内终端也会退出。

## 5. 网络接入通用规则

JMux 对代理有三个硬性要求：

1. **Host**：转发原始公网 Host，或由可信代理设置 `X-Forwarded-Host`。
2. **协议**：转发 `X-Forwarded-Proto: https`；HTTP 应重定向到 HTTPS，不能把明文请求转给 JMux。
3. **客户端 IP**：若要按 IP 限流，代理设置 `X-Real-IP` 或 `X-Forwarded-For`，同时 JMux 配置 `TRUSTED_PROXIES` 和 `CLIENT_IP_HEADER`。

WebSocket 必须透传 `Upgrade`、`Connection`、`Origin` 和 `Sec-WebSocket-*` 头，并保持长连接超时足够长。

保持 `HOST=127.0.0.1`。若代理与 JMux 不在同一主机，设置 `HOST` 为该主机网卡 IP，并必须设置 `TRUSTED_PROXIES`；其他来源会被直接丢弃。

### 5.1 客户端 IP 归因

`/health/probe` 返回：

```json
{
  "clientIp": "...",
  "clientIpSource": "socket | header | unresolved"
}
```

`clientIpSource` 的含义：

- `socket`：连接 JMux 的代理或客户端 IP，未使用转发头。
- `header`：从可信代理转发头中取得的公网客户端 IP。
- `unresolved`：没有可用客户端 IP；请求会进入共享限流桶。

`CLIENT_IP_HEADER` 默认值为 `none`。如果代理转发了 `X-Forwarded-For`，必须显式设置：

```bash
jmux setup --yes \
  --origin https://my-jmux.example.com \
  --rp-id my-jmux.example.com \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1 \
  --service
```

`TRUSTED_PROXY_HOPS` 从 `X-Forwarded-For` 右侧开始计数。`1` 表示取最右侧地址，适合“手机 → frp/Caddy/nginx → JMux”这种单层可信代理。若还有 CDN 或其他代理追加 XFF，按实际链路增加该值。

若 `frpc`、Caddy 或 nginx 与 JMux 分机，除 `CLIENT_IP_HEADER` 外还必须设置：

```text
--host 0.0.0.0
--trusted-proxies <PROXY_IP>/32
```

`<PROXY_IP>` 是实际连接 JMux 的代理源 IP，不是手机 IP。

个人单用户场景可以显式使用 `client-ip-header none`，此时 `/health/probe` 显示 `unresolved` 是预期结果，但多个用户会共享限流桶，更容易触发 429。

## 6. Caddy

### 6.1 同机 Caddy

Caddy 自动处理 HTTPS，并默认设置 `X-Forwarded-Proto` 和 `X-Forwarded-For`，通常保留原始 Host。

```caddyfile
jmux.example.com {
    encode zstd gzip
    reverse_proxy 127.0.0.1:3001
}
```

JMux 配置：

```bash
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1 \
  --service
```

Caddy 位于另一台机器并连接 JMux 时，给 JMux 设置：

```bash
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --host 0.0.0.0 \
  --trusted-proxies "${CADDY_IP:?请先设置 CADDY_IP}/32" \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1
```

示例中的 `CADDY_IP` 必须是实际连接 JMux 的源 IP。

### 6.2 检查

```bash
curl -I https://jmux.example.com/health
curl https://jmux.example.com/health/probe
```

`/health/probe` 会显示识别到的 `clientIp` 和 `clientIpSource`。判断方法见 [5.1 客户端 IP 归因](#51-客户端-ip-归因)。若使用 frp，必须同时确认 `CLIENT_IP_HEADER` 和 `TRUSTED_PROXY_HOPS`；仅在 frp 配置 `X-Forwarded-Proto` 不会自动启用 IP 归因。

## 7. nginx

同机反向代理示例：

```nginx
server {
    listen 80;
    server_name jmux.example.com;
    return 301 https://$host$request_uri;
}

server {
    listen 443 ssl http2;
    server_name jmux.example.com;

    ssl_certificate     /etc/letsencrypt/live/jmux.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/jmux.example.com/privkey.pem;

    location / {
        proxy_pass http://127.0.0.1:3001;
        proxy_http_version 1.1;

        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto https;
        proxy_set_header X-Forwarded-Host $host;

        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_read_timeout 3600s;
        proxy_send_timeout 3600s;
        proxy_buffering off;
    }
}
```

nginx 的 `map` 也可用于更严格的 Connection 头：

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}
```

然后在 `location` 中使用 `proxy_set_header Connection $connection_upgrade;`。

JMux 配置：

```bash
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --client-ip-header x-real-ip \
  --service
```

如果 nginx 与 JMux 分机，配置 `--host`、`--trusted-proxies` 和 `--client-ip-header x-forwarded-for`。`$proxy_add_x_forwarded_for` 会在右侧追加 nginx 看到的客户端；JMux 的 `TRUSTED_PROXY_HOPS` 默认从右侧第 1 个取值，通常对应直接连接 nginx 的客户端。

## 8. frp

frp 适合没有公网入口、但有带公网 IP 服务器的场景。域名 A 记录指向 `frps` 主机，`frps` 开放控制端口与所需的 vhost HTTP/HTTPS 端口，`frpc` 可在 JMux 主机或可访问它的内网电脑运行。

frp 有两种常见接法。选择哪一种取决于 **TLS 在哪里终止**：

|方式|TLS 终止位置|frp 代理类型|适用|
|---|---|---|---|
|HTTP 子域代理|frps 前面的 CDN 或 Nginx 等反向代理|`type = "http"`|上游已经处理 HTTPS，frpc 只转发 HTTP 到本地|
|`https2http` 插件|运行 `frpc` 的机器|`type = "https"` + `https2http`|证书和私钥在 frpc 主机，由 frpc 终止 HTTPS|

### 8.1 HTTP 子域代理

Windows 托盘的「环境变量 → 接入方式」默认沿用已有 HTTPS 代理。要改由托盘管理隧道，请先配置外部 HTTPS、WebSocket 和 frps 的 HTTP 子域转发，拒绝公网明文访问。只在可信电脑上选取已核验、支持 TOML 和环境模板的 frpc.exe，填写完整路径、frps 主机、控制端口、与手机域名首段一致的子域名和令牌。保存后按提示重启。程序不捆绑 frpc，也不自动创建域名或证书。Windows 的网络授权见[防火墙与 FRP](#windows-防火墙与-frp)。

配置文件保存 `JMUX_FRPC_ENABLED`（1 启用）、`JMUX_FRPC_PATH`、`JMUX_FRPC_SERVER`、`JMUX_FRPC_PORT`、`JMUX_FRPC_SUBDOMAIN`。令牌存放在当前用户 Windows 凭据管理器，按实例及目标区分，仅通过子进程环境交给所选程序。不要给不可信程序或可被他人替换的路径授权。变更目标时重新输入令牌。停用前保留原程序路径，取消勾选并保存可移除对应凭据，必要时在凭据管理器中核查 `JMux/frpc/` 对应项。

只有托盘模式管理子进程。先核对本机回环服务，再连接隧道。连接失败将退避重试，同名冲突时停止，请检查子域名与已有代理，修正后重新启动。配对前还会重新核验 HTTPS、启动标识和实时连接。退出只关闭本次受管进程。

如果公网入口已经通过 CDN、负载均衡或 Nginx 完成 TLS 终止，frpc 只把 HTTP 请求转给 JMux，可使用这种方式。下例假设反代和 frps 在同一台主机，代理上游为 `http://127.0.0.1:8080`。仅允许反代访问这个端口。

`frps.toml`：

```toml
bindPort = 7000
vhostHTTPPort = 8080
subdomainHost = "example.com"
```

`frpc.toml`：

```toml
serverAddr = "FRP_SERVER_IP"
serverPort = 7000

[[proxies]]
name = "my-jmux-http"
type = "http"
localIP = "127.0.0.1"
localPort = 18787
subdomain = "my-jmux"

requestHeaders.set.X-Forwarded-Proto = "https"
```

对应公网域名为 `https://my-jmux.example.com`。若 `frpc` 与 JMux 在同一主机并保持 `HOST=127.0.0.1`，JMux 监听端口要与 `localPort` 一致：

```bash
jmux setup --yes \
  --origin https://my-jmux.example.com \
  --rp-id my-jmux.example.com \
  --port 18787 \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1 \
  --service
```

如果 `frpc` 与 JMux 不在同一主机，`localIP` 要改为 JMux 主机的可达 IP，并给 JMux 配置：

```bash
jmux setup --yes \
  --origin https://my-jmux.example.com \
  --rp-id my-jmux.example.com \
  --port 18787 \
  --host 0.0.0.0 \
  --trusted-proxies "${FRPC_IP:?请先设置 FRPC_IP}/32" \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1
```

frp HTTP 代理默认添加 `X-Forwarded-For`。`requestHeaders.set.X-Forwarded-Proto = "https"` 只告诉 JMux 原始公网请求是 HTTPS，不会自动启用 IP 归因。使用该地址头时，JMux 侧需显式设置 `--client-ip-header x-forwarded-for`。若该入口前面还有其他代理也添加 XFF，按实际链路调整 `--proxy-hops`。如果上游没有可靠提供真实客户端 IP，改用 `--client-ip-header none`，此时多个用户会共享限流桶。

### 8.2 `https2http` 插件

如果证书和私钥放在运行 `frpc` 的内网机器上，由 frpc 终止 HTTPS，再转发到本地 HTTP，可使用这种方式。

`frps.toml`：

```toml
bindPort = 7000
vhostHTTPSPort = 443
```

`frpc.toml`：

```toml
serverAddr = "FRP_SERVER_IP"
serverPort = 7000

[[proxies]]
name = "jmux"
type = "https"
customDomains = ["jmux.example.com"]

[proxies.plugin]
type = "https2http"
localAddr = "127.0.0.1:3001"
crtPath = "/path/to/fullchain.pem"
keyPath = "/path/to/privkey.pem"
hostHeaderRewrite = "jmux.example.com"

requestHeaders.set.X-Forwarded-Proto = "https"
```

证书与私钥放在运行 `frpc` 的机器上，并用最小权限保护。JMux 侧：

```bash
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1 \
  --service
```

只有在无法可靠获得客户端 IP 时才使用 `client-ip-header none`；那会让多个用户共享限流桶。不要盲目信任客户端提供的转发头。

frp 的 WebSocket/WSS 长连接需保持开启，不要设置过短超时。

## 9. 其他网络方式

### 9.1 Cloudflare Tunnel / cloudflared

配置 `config.yml`：

```yaml
tunnel: <TUNNEL_ID>
credentials-file: /path/to/<TUNNEL_ID>.json

ingress:
  - hostname: jmux.example.com
    service: http://127.0.0.1:3001
    originRequest:
      httpHostHeader: jmux.example.com
  - service: http_status:404
```

JMux 配置：

```bash
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --client-ip-header cf-connecting-ip \
  --service
```

只有在 Cloudflare 是唯一入口且头不可被客户端伪造时使用 `cf-connecting-ip`。

### 9.2 Tailscale / WireGuard

Tailscale 适合只给自己设备使用。若使用 MagicDNS 域名提供 HTTPS，可把该域名作为 `PUBLIC_ORIGIN` 和 `RP_ID`；若只是私有 IP 访问，则不满足 JMux 的 WebAuthn 域名要求。

在 JMux 主机直接监听私有 tailnet IP 时：

```bash
jmux setup --yes \
  --origin "https://jmux.${TAILNET_NAME:?请先设置 TAILNET_NAME}.ts.net" \
  --rp-id "jmux.$TAILNET_NAME.ts.net" \
  --host "${TAILSCALE_IP:?请先设置 TAILSCALE_IP}" \
  --trusted-proxies "${TAILSCALE_IP:?请先设置 TAILSCALE_IP}/32" \
  --client-ip-header none
```

该配置仅用于确认目标主机来源；若没有可信代理头，IP 级限流会退化为共享桶。

### 9.3 SSH 端口转发

SSH 本地转发不能给手机提供稳定 HTTPS 域名；建议只用于本机调试。手机需要公网/局域网可达的 HTTPS 域名时应使用 Caddy、nginx、frp 或隧道。

## 10. 首次配对

服务启动后：

```bash
jmux pair
```

在主机终端得到一次性配对码或配对链接。5 分钟内用手机打开 HTTPS 域名，按提示完成 Passkey 注册。配对码和二维码不得写入日志、聊天或报告。

管理设备：

```bash
jmux devices list
jmux devices revoke "${CREDENTIAL_ID:?请先指定要撤销的设备凭据 ID}"
```

撤销后对应会话和 WebSocket 连接会失效。

## 11. 启用写能力

所有写能力默认关闭。先确认 HTTPS、代理头、WSS、登录、撤销和健康探测正常，再逐项启用：

```bash
# 编辑 ~/.jmux/jmux.env
JMUX_TASK_WRITE=1
JMUX_APPROVAL=1
JMUX_TERMINAL_WRITE=1
JMUX_UPLOAD=1
```

执行 `jmux service restart` 后，在已登录的浏览器中检查 `/api/jmux/capabilities` 返回的能力开关。

不要在共享 tmux 会话上开启通用写入。需要输入时使用 JMux 新建的专用 PTY。

### 11.1 手机通知

1. 使用 HTTPS 打开 JMux。iPhone、iPad 请先在 Safari 选择「添加到主屏幕」，再从主屏幕打开。确认没有通过 `JMUX_READ_ONLY=1` 或 `JMUX_PREFERENCES=0` 禁止偏好写入。
2. 在「设置 → 通知」点击「启用并测试本机通知」，允许系统通知，检查通知栏。旧版本只启用过本地提醒的设备也需要执行一次。每台设备单独订阅，退出登录或撤销设备后需重新启用。
3. 若测试请求失败，检查 JMux 服务端到手机浏览器推送域名（如 `web.push.apple.com`、`fcm.googleapis.com`、`updates.push.services.mozilla.com`）的 HTTPS 出站连接。若服务已接收但无横幅，检查系统通知权限、专注模式和浏览器设置。
4. 保持「会话完成通知」开启，发送一个任务后锁屏验证，再点击通知返回对应会话。停用本机通知只取消该设备的订阅。

## 12. 验证清单

```bash
jmux doctor
jmux status
curl -I https://jmux.example.com/health
curl -s https://jmux.example.com/health/probe | jq
curl -i https://jmux.example.com/api/auth/status
```

浏览器检查：

- `/health/probe` 的 `clientIpSource` 符合预期：需要精确限流时为 `header`，显式 `none` 时为 `unresolved`。
- 打开 `https://jmux.example.com/` 可加载 PWA。
- 完成 Passkey 配对与登录。
- 刷新后仍保持登录；另一设备撤销后实时断开。
- `/ws` 与 `/shell` 的 WSS Upgrade 成功。
- 旧标签页在版本更新后不能写。
- `capabilities` 只显示已批准能力。
- 用测试账号核对文件引用、技能、命令、模型切换和目标状态。Claude 目标依赖 CLI 的 `/goal` 与转录事件。

## 13. 备份与升级

升级前记录版本、资源修订、二进制摘要和数据库配置。使用 SQLite 在线备份 API，不复制在线 WAL 单文件：

```bash
umask 077
sqlite3 "$HOME/.jmux/jmux.db" ".backup '$BACKUP_DIR/jmux.db'"
```

生产环境建议使用 Python `sqlite3.Connection.backup()`，并对备份执行 `PRAGMA integrity_check`。配置 `~/.jmux/jmux.env` 与上传目录按同样权限单独保管。

回退时使用匹配的安全二进制、配置和已验证备份；故障库及 WAL/SHM 隔离保存，不删除撤销记录。

## 14. 故障排查

|现象|检查|
|---|---|
|`PUBLIC_ORIGIN` 启动失败|必须是 `https://域名`，不能有路径，不能是裸 IP|
|403 跨站|代理未转发原始 Host/Origin，或 `RP_ID` 与域名不匹配|
|明文转发被拒|代理把 `X-Forwarded-Proto: http` 传给 JMux；HTTP 应重定向到 HTTPS|
|WebSocket 失败|代理未透传 Upgrade/Connection，或超时过短|
|`clientIpSource=unresolved`|可能是显式 `CLIENT_IP_HEADER=none`；也可能是 `CLIENT_IP_HEADER` 与实际代理头不一致、`TRUSTED_PROXY_HOPS` 取值位置错误，或代理不在 `TRUSTED_PROXIES`|
|所有请求 429|客户端 IP 未识别，多个用户共享限流桶|
|配对失败|域名、HTTPS 证书、RP ID 或浏览器 Passkey 支持异常|
|写请求 403|检查账号和对应的能力开关|
|写请求 409，`CLIENT_STALE`|刷新页面，核对服务启动标识、前端资源和协议版本|
|新建终端 409，`PTY_LIMIT_REACHED`|查看已用名额，结束不再使用的专用终端，包括仍在运行的归档终端|

查看服务日志：

```bash
journalctl --user -u jmux -f
```

修改配置后执行 `jmux service restart`，不要只刷新浏览器。

### Claude 专用会话启动排查

以服务账号核对 `HOME`、`CLAUDE_CONFIG_DIR` 和网关配置，运行 `claude auth status`。新目录首次启动时，在终端核对路径并自行确认信任。不要把密钥写入仓库或排查记录。

Claude 专用终端建立后观察两秒；期间退出会返回 `CLAUDE_STARTUP_EXIT`，新建页保留表单供重试。计划模式的输入框可通过 `shift+tab to cycle` 状态提示识别。配额采集脚本仅保存用量，不回显会话元数据。

### CLI 路径与模型列表排查

先比较终端与服务的可执行文件、账号和配置路径。下面的命令只输出路径相关变量。

```bash
command -v claude codex node tmux
claude --version
codex --version
unit=jmux.service
pid=$(systemctl --user show "$unit" -p MainPID --value)
if [ "$pid" -gt 0 ]; then
  readlink "/proc/$pid/exe"
  tr '\0' '\n' < "/proc/$pid/environ" | rg '^(HOME|PATH|JMUX_DATA_DIR|JMUX_DISCOVERED_CLI_PATH|JMUX_CLI_PATH|JMUX_ENV_FILE|CODEX_HOME|CLAUDE_CONFIG_DIR)='
fi
```

`/proc` 显示进程启动时的环境，另需核对实际的 `jmux.env`。切勿分享完整环境、Cookie 或密钥。

1. **找不到 CLI**。标准用户单元在安装时记录工具目录。只替换二进制不会更新旧单元。可在配置中设置 `JMUX_CLI_PATH=/home/your-user/.local/bin:/home/linuxbrew/.linuxbrew/bin`，按实际位置填写可信的绝对目录，以冒号分隔。该值优先于 `JMUX_DISCOVERED_CLI_PATH`，不展开 `~` 或 Shell 变量。修改后重启对应服务。若需重新生成标准单元，先备份现有单元，再从永久安装路径运行 `jmux service install`。
2. **Claude 列表不完整**。登录后查看 `GET /api/jmux/claude/models`。JMux 通过 CLI 的 `stream-json` 初始化协议获取目录，缓存 5 分钟。探测失败会返回 503，新建时仍可选择 CLI 默认模型。使用网关时核对同一配置下的 `CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY` 和 `cache/gateway-models.json`。在同一账号下刷新 CLI 目录后再核对接口。
3. **Claude 实际模型与选择不同**。计划模式可能把 `haiku` 别名转到 Sonnet。新建或切换时，JMux 优先读取服务环境和 Claude 用户配置 `settings.json` 的 `env` 中对应的 `ANTHROPIC_DEFAULT_HAIKU_MODEL`、`ANTHROPIC_DEFAULT_SONNET_MODEL` 或 `ANTHROPIC_DEFAULT_OPUS_MODEL`。有有效映射时传完整模型 ID，否则传别名。选择「CLI 默认」时省略模型参数。Claude 的 `/model` 可能要求确认并修改后续会话默认值，页面按最近的成功回执或实际回复显示模型。
4. **Codex 任务可见但终端打不开**。任务列表通过 App Server 套接字读取，启动终端还需要服务账号能执行 `codex`。JMux 先检查配置和服务的 PATH，找不到时依次检查 `$HOME/.local/bin/codex` 和 `${CODEX_HOME:-$HOME/.codex}/packages/standalone/current/bin/codex`。若返回 `CODEX_CLI_NOT_FOUND`，请确认文件有执行权限，或用 `JMUX_CLI_PATH` 指定可信安装目录。
5. **Codex 模型缺失**。检查 `GET /api/providers/models`、App Server 的 `model/list` 结果和服务账号对 `$CODEX_HOME/app-server-control/app-server-control.sock` 的访问权限。界面只显示可见模型。推理强度取决于所选模型声明的能力。

### 工作区外的 APK 产物目录

若构建产物不在会话工作目录内，可在服务进程环境变量 `JMUX_APK_ROOTS` 中指定允许下载 APK 的绝对目录（Linux 用冒号分隔），重启生效。默认不开放；禁止根目录、符号链接、多硬链接和受保护目录。只放行 `.apk`，不扩大其他文件的下载范围。
