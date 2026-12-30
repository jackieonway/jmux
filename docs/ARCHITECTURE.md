# JMux 统一架构文档

> 本文描述 JMux 的当前架构、边界与运行机制。实现细节以源码为准。

## 1. 系统定位

JMux 是自托管的移动端 PWA，通过浏览器安全查看和控制长时间运行的 AI 编码会话。核心边界是：

- 已存在的 tmux 窗格中的 Claude Code、Codex 只可观察，不向其注入按键、尺寸变化或审批答案。
- Codex 通过同一 App Server 线程共享历史、实时消息和受约束控制；写操作必须绑定线程、轮次和视图。
- 需要交互输入时，只使用 JMux 新建并独占的专用 PTY；不接管共享窗格，不把专用终端描述成原生共享。
- 单二进制交付：Rust 服务内嵌前端资源、SQLite 和 JMux 管理命令。主机另行安装所需的 Codex 或 Claude CLI 及其运行环境。Linux 发布制品覆盖 x86-64、ARM64、ARMv7 与 RISC-V 64。
- 前端只有 React/TypeScript/Vite/Tailwind 实现，构建结果由 Rust 服务内嵌。

Windows 托盘版读取桌面保存的 WSL 项目。启用的原生 WSL 连接通过当前用户注册的发行版 GUID 访问 Linux 控制端点，并按桌面名称分组。识别出的本机 WSL 别名按桌面保存的工作区根过滤。WSL UNC 项目通过 Windows 控制端点读取会话和创建任务，新建前核验所选项目根。历史读取前后复核会话归属。

Windows x64 与 Linux 共用 Web 资源、鉴权及四个底部菜单。Windows 的 Codex 页按启动模式和账号展示本机 App Server 的项目、活动线程和历史记录，控制服务离线时仍能打开独立终端。状态页从 `/api/jmux/status` 获取 Windows CPU 短时采样、物理内存、工作区磁盘、开机时长、网络收发速率、当前账号终端容量和程序检测结果。无法采样时显示未知。Windows 只访问本机资源与 CLI，不启动 tmux、systemd 或 Linux PTY 代理。

### 平台能力与新建意图

`/api/jmux/capabilities` 保留原协议、资源和启动标识，另返回 platform、providers（各 CLI 的 available 与 kinds）和 capabilities 内的 tmuxDiscovery、terminalRecovery、claudeHistory、claudeChat。available 表示找到本地入口，登录和运行状态由实际 CLI 决定。Windows 为可用 CLI 声明 terminal，为获准访问工作区的实例所有者声明 codex 任务，可核验的专用 Claude 终端提供历史和对话，任务浏览仅向实例所有者的授权设备开放，上传需显式授权，自动共享发现关闭。可用 `JMUX_MIRROR_READ=1` 开启[本机明确接入的只读镜像](validation/windows-mirrors.md)，用户在本机启动来源，服务端只有读取快照的句柄。Linux 上 Codex App Server 与本地可执行程序分别判断。

`POST /api/providers/dedicated` 显式 terminal 即使带初始提示也创建原始终端。codex 用于 Linux、WSL2 和 Windows 上的 Codex 任务，需同时允许任务与终端写入。省略 kind 时 Linux 保留按提示推断的规则，Windows 使用终端。类型未知或不匹配时拒绝。操作沿用 operationId 去重，Windows 创建需提交目录接口最近返回的 cwd（current）和 directoryId。

Windows 的实例所有者可从状态页读取当前 Codex 控制服务的额度窗口。常规采样优先读取同一 CODEX_HOME 下最新的本地额度事件。手动刷新会强制查询控制端，成功后页面继续轮询实时来源，优先使用 rateLimitsByLimitId.codex 的窗口，兼容 rateLimits。没有可用窗口、采样超过 15 分钟、采样时间异常或窗口已到重置时间时，查询控制端的 `account/rateLimits/read`。实时查询失败时保留原始采样时间和来源，附带查询失败原因。Windows 安装版还为已配对且有任务读取权限的所有者单独展示正在运行的 WSL 发行版额度。采样前后均核对桌面授权，固定脚本仅输出默认用户的额度字段，按发行版独立计算。Claude 采集需在设置中主动开启，独立进程通过标准输入接收状态栏数据，仅保存额度、重置时间和采集状态。详见[配额边界与回退](validation/windows-quota.md)。

### Windows 专用终端

服务进程持有每个会话的 ConPTY 和独立 Job。创建进程时即纳入 Job，关闭最后一个 Job 句柄会回收整棵进程树。会话表按用户与 UUID 隔离，创建中和活跃终端合计每账号最多 16 个。每次连接独占一个会话，断开只释放连接。后台持续排空输出，保留最近 224 KiB 字节，重连从同一缓冲区继续读取。默认模式不在 SQLite 重建活跃终端，服务退出后无法恢复原进程。Linux 仍由原有 PTY 代理管理。

同一 Windows 程序保留内部 `--pty-agent` 入口。代理使用独立控制台、当前用户专属的本地命名管道和双向握手，每个代理独占一棵进程树。开启实验选项 `JMUX_WINDOWS_PTY_RECOVERY=1` 后核对登记和进程身份才能接回。HTTP 默认仍采用上述进程内策略，`terminalRecovery` 保持关闭。实现边界与测试命令见[独立终端宿主验证](validation/windows-host.md)。

Windows 的专用 Claude 通过启动时指定的 `--session-id`、真实进程句柄、工作区身份与转录文件身份绑定。列表仅为已核验的会话返回 `claudeSessionId`。授权后点击已绑定的卡片进入聊天，未绑定时使用原始终端。聊天使用 `/shell` 的专用模式和 `purpose=claude`，与终端共用同一个独占名额，建连及派发输入前均校验转录绑定。模型与强度依据同会话原命令及其子事件确认，只有读取到相应的原生目标事件后才能标注暂停或删除状态。归档仅保存当前账号的列表快照，离线时可查看标题和项目。详见[原生历史和归档验证](validation/windows-claude.md)。

Windows 选择远程目录后，通过 `GET /api/jmux/codex-remote/{workspace}/claude` 检测目标主机。选择 Claude 时，`GET .../models?cli=claude` 通过无 PTY 的 SSH 或 WSL 在目标账号下执行 Claude 初始化请求，复用本机模型解析逻辑，隔离本机网关配置。指定模型或强度时创建前重新校验。项目快捷新建按当前主机授权重新取得目录标识。`POST .../start` 以 `cli=claude` 创建独占 SSH 或 WSL 终端，省略 cli 时保持 Codex 任务行为。SSH 复用 Codex 保存的主机、密钥和系统 OpenSSH 严格主机校验。WSL 将桌面端的 `remote-wsl:<发行版>` 与当前用户 Lxss 注册表匹配，以发行版 GUID 和注册的默认 UID 参与工作区标识计算。系统 `wsl.exe` 按 GUID 调用 Linux 程序，目录和提示词以独立参数传递。创建前重新检查 CLI、远程目录身份、当前设备及任务和终端写权限。SSH 禁用转发和本地转义命令，复用专用终端的限额和设备撤销，连接与输入时复核远端授权。远程终端不绑定本机 Claude 转录或本地恢复代理。

### Windows Codex 控制端点

Windows 使用当前用户原生 Codex CLI 的 `app-server proxy --sock` 转发本机 AF_UNIX 上的 WebSocket，默认位置为 `CODEX_HOME/app-server-control/app-server-control.sock`。逐级固定本地路径，通过句柄检查目录与套接字的所有者、DACL、重解析类型及链接数。Windows 启动时复用已就绪的 daemon 或普通 App Server。已授权工作区且端点不存在时，使用选中的兼容 CLI 启动普通 App Server。图形窗口独立控制，已有的私有 stdio 实例无法接入。控制探测仅做一次限时模型查询，`codexTransport` 分别返回 ready、offline、timeout、untrusted、unsupported 或 failed。业务入口和写入另按能力授权。代理断开时不得重发输入。

任务浏览要求实例所有者及可核验的本地目录。服务端按当前 Codex 账号和目录句柄过滤列表、详情与历史，校验已有视图绑定，历史翻页使用 `X-JMux-View`。已保存线程只读浏览不恢复线程。模型、目标、归档写入、任务终端与普通任务列表的能力单独声明。运行中断线保留终端入口，已绑定任务不自动切换端点。

Windows 的任务创建和轮次写入需显式开启 `JMUX_TASK_WRITE=1`，新建另需 `JMUX_TERMINAL_WRITE=1`。空白任务不分配终端，首轮落盘前仅凭本次创建的线程标识、账号、创建时间、提供方与目录身份核验。模型、思考强度和最多八项技能在服务端复核，模型失效后保留草稿。已保存线程发送前重新确认原目录和末轮。

Windows 的原请求审批与阻塞提问单独受 `JMUX_APPROVAL=1` 控制，服务端核对令牌、原轮次和服务器下发的选项。助手消息内的异步问题、目标和内置命令使用任务写权限。异步答复绑定最近一题，目标变更回读原线程，`/clear` 新建空白任务还需要终端写权限。见[交互验证](validation/windows-interactions.md)。

桌面托管主机的 `POST /api/jmux/codex-remote/{workspace}/{thread}/archived` 只接受归档、恢复及已确认删除。沿用任务写入权限和设备操作标识。写入前复核主机、当前账号、线程、工作目录、空闲状态与归档版本，调用官方线程接口后最多四次只读核对未归档与已归档列表。归档或恢复回执丢失时，重连原主机并核对同一账号范围、线程和目录。删除需明确回执，不能只凭列表缺项判定成功。不会通过文件路径删除会话。外部客户端仍可能在检查与写入之间修改状态，未确认结果时不自动重发。

### Windows 文件引用与预览

初始输入沿用选目录时的根与目录身份。Codex 绑定线程与当前视图，Claude 绑定当前账号的专用进程与已核验转录。文件接口只接受当前工作目录及其下级，拒绝跨根、私有配置、设备路径、重解析点和多硬链接。搜索保留名称排序、深度与数量限制。预览从已核验的文件句柄读取，限 5 MiB。图片请求在服务端复查原消息与附件索引，线程可视化目录仅允许对应线程。视图凭据随请求头或正文传递。

Windows 的[线程终端与归档](validation/windows-task-terminal.md)沿用已验证的控制端点。任务终端用 `codex resume --remote unix:// <UUID>`，按账号和线程串行复用，端点或根目录换代时拒绝。列表隐藏绑定终端，容量仍计入。归档校验视图和末轮，恢复及删除再次核对当前账号的归档列表、目录对象和版本。删除必须另有明确确认。

Windows 附件写入私有数据目录下的 uploads，按线程或会话标识分目录。暂存时固定目录及文件句柄并核对 ACL。Codex 在控制请求实际派发时释放暂存，Claude 先返回一次性暂存标识。页面确认原连接仍可写后，按账号、设备、版本和专用会话交换清单，未派发时取消或在 60 秒后清理。已派发和结果未知的文件保留 24 小时，启动及每小时复查。总容量 256 MiB，每次最多四件，单件 10 MiB，整个 JSON 请求 25 MiB。

### Windows 本机管理与资源边界

`tray` 在现有服务进程内保留 Win32 托盘消息循环与数据库互斥。Tauri 2 的事件循环在首次打开管理页时创建。关窗默认销毁 WebView，托盘、原有终端和本机服务继续运行。启动项使用 `tray --autostart`，常规静默启动无需创建管理页面。管理页只使用软件渲染，使图形子进程占用可控。WebView2 用户目录位于经权限检查的私有数据目录内。存量用户安装前应核对运行时和磁盘余量，实测成本参见[桌面验证](validation/windows-desktop.md#d10)。

托盘默认请求打开 Codex 共享桌面。每次启动用独立标识关联官方桌面主进程和已收到共享响应的桥接进程。配置重启在托盘进程之间传递该标识、PID 和进程创建时间。正常退出时核对共享标识、当前用户、MSIX 程序路径和创建时间，再通过 Windows Restart Manager 仅请求该桌面正常退出。

`web/desktop` 和手机端共享 React、TypeScript 与 Tailwind 工具链，产物分开。桌面静态文件由 Tauri 内嵌，管理命令只对 management 窗口授予，限制本机来源和页面导航。Rust 端接收封闭的操作列表，按现有设备、目录和配置规则再次校验。命令无法访问任意文件或启动任意外部命令。网络配置仅向前端返回非凭据字段，受管隧道仅使用当前用户保存的凭据。登录票据、线程正文和用户输入不进入资源测试报告。

桌面端与 CLI 共用配置文件，使用受信任的启动方式选择目录范围。只有托盘进程自动识别本机固定盘、当前账号的 Codex 会话和已保存的有效受管主机，手机请求无法改变这一策略。管理页通过「环境变量」维护指定字段，进程启动环境优先。终端控制、任务写入、审批与提问、文件上传和全局只读由「权限设置」单独保存，后续操作按新值校验。监听地址、端口、可信代理及目录变更在重启后加载。

Windows 托盘暂停操作与设备撤销共用连接准入写锁。通过数据库事务更新会话版本、清除未使用的配对和挑战并记录 `windows_phone_paused`。清除任务视图及下载票据后通知 WebSocket 重验。旧令牌在恢复后仍失效。单设备操作只匹配完整凭据标识，保留其他设备。

安装器按安装目录生成规则标识，当前用户安装完成后单独请求网络授权。防火墙脚本仅维护对应程序路径的回环规则及按服务端口和受信代理限定的局域网规则。卸载先核对路径再清理。非回环监听还会在服务层检查连接来源，客户端 IP 请求头只参与地址归因。

### Windows 本地目录契约

`GET /api/providers/fs/dir-suggestions` 的 Windows 托盘模式自动识别当前账号目录及可用固定磁盘。独立 CLI 使用主根 `JMUX_WORKSPACE_HOME` 和显式配置的 `JMUX_WORKSPACE_ROOTS` 附加根，按 rootId 选择并复核目录身份，忽略扩大范围的 `scope=account`。空前缀或 `~` 表示根，其他前缀必须为已有目录的本地完整路径。返回的 data 保留 home、suggestions、exact、hasMore、fullAccessEnabled，并提供 current、parent、directoryId 与 entries。每项含 name、path。根目录 parent 为 null，分页每页 50 项。

```json
{"home":"C:\\work","current":"C:\\work","parent":null,"entries":[{"name":"项目","path":"C:\\work\\项目"}],"suggestions":["C:\\work\\项目"],"directoryId":"示例身份摘要","exact":true,"hasMore":false,"fullAccessEnabled":true}
```

`JMUX_WORKSPACE_DRIVES` 可把指定固定盘根加入本机根列表。盘符可见不代表整盘可读。会话文件面板切盘时仅在本机或同一远程连接的已授权根内导航，任务目录保持不变。远程附加根由已有项目标识和路径派生新的标识，分别按浏览和控制列表检查。

创建前以当前目录返回的 directoryId 重新核验卷、各级文件编号与创建时间。浏览和启动时持有禁止删除和写共享的目录句柄，拒绝重解析点、网络盘、设备路径和越界。CLI 启动后的文件权限仍由系统及 CLI 权限模式决定。

## 2. 仓库结构

```text
jmux/
  docs/                 系统架构、部署与开发文档
  src/                  Rust 服务、CLI、认证、数据库、实时、Codex、tmux、PTY、状态采集
    routes/             HTTP 处理器，按 auth/jmux/settings/providers 等领域分组
    codex/              App Server RPC、历史、动作、事件、图片、选项与提示协议
    tmux/               窗格发现、进程代际校验、审批状态机
  web/                  React/TypeScript/Vite/Tailwind 4 前端
    src/app/            应用壳、导航、登录状态与路由
    src/screens/        配对、终端、项目、会话、对话、专用会话、状态、设置
    src/features/       时间线、输入器、审批、工具、终端、帮助器等
    src/transport/      服务端读取、Passkey、任务请求、版本兼容
    tests/              前端、真实 CLI、PTY、回滚和截图矩阵测试
  web/public/           PWA 图标、manifest、xterm.js 与许可证
  tests/                默认壳、共享会话、恢复、图标、准入与界面取证脚本
```

## 3. 构建与运行形态

### 3.1 Rust 服务

- 包：`jmux` 1.0.0，Rust edition 2021，声明最低 Rust 1.85，MIT。
- 主要依赖：Tokio、Axum、rusqlite（bundled SQLite）、serde、p256、sha2/hmac、tokio-tungstenite、chrono、pulldown-cmark、qrcode、image、libc。
- 入口 `src/main.rs`：解析 CLI/环境 → 加载 env 文件 → 运行 CLI 或校验生产配置 → 打开数据库 → 构造 `AppState` → 构建 Axum 路由 → 监听 TCP → 启动后台清理任务 → 优雅退出。
- 默认绑定 `127.0.0.1:3001`，生产要求 HTTPS `PUBLIC_ORIGIN` 和匹配 `RP_ID`；公网访问由反向代理、隧道或 systemd 之外的部署层提供。
- 后台任务每小时清理过期上传、配对/challenge、审计与视口事件。

### 3.2 前端与资源嵌入

- 前端构建：`npm run build` 执行 `tsc --noEmit`、`vite build`、`node bundle.mjs`，生成 `web/dist` 与带 SHA256 的 `bundle.json`。
- 构建：先执行 `npm run build`，再 `cargo build --release --locked`；`build.rs` 校验清单版本、资源摘要并生成 `ui.rs`，把所有静态文件 `include_bytes!` 进二进制。
- 每条写请求必须携带 `x-jmux-boot`、`x-jmux-assets`、`x-jmux-protocol`，与当前进程、资源修订和协议版本一致；旧标签页不能写入新版本。

### 3.3 CLI

`jmux` 支持 `setup`、`start`、`pair`、`status|info`、`devices list|revoke`、`service install|uninstall|start|stop|restart|status|logs`、`doctor`、`diagnostics summary|list|inspect|clear`、`uninstall`、`update --check`、`help|version`。`pair` 生成 5 分钟、单次消费的配对码；`update --check` 只报告本机版本，不下载升级。

## 4. 配置与安全边界

### 4.1 配置

配置保存在 `~/.jmux/jmux.env`（可由 `JMUX_ENV_FILE` 覆盖），数据库默认 `~/.jmux/jmux.db`。关键变量：

|变量|作用|
|---|---|
|`PUBLIC_ORIGIN`|手机访问的 HTTPS origin，仅 scheme + host[:port]，必须为域名|
|`RP_ID`|WebAuthn relying party，等于 origin 主机或其父域|
|`HOST` / `SERVER_PORT`|本地监听地址与端口|
|`TRUSTED_PROXIES`|可信代理 IP/CIDR；非 loopback 监听时必填|
|`CLIENT_IP_HEADER`|`none`、`x-real-ip`、`x-forwarded-for`、`cf-connecting-ip`|
|`TRUSTED_PROXY_HOPS`|代理追加 XFF 的跳数，1..8|
|`DATABASE_PATH`|SQLite 路径|
|`JMUX_TMUX_SOCKETS`|显式 tmux socket 清单，最多 8 项|
|`JMUX_SESSION_DAYS`|会话天数，1..365，默认 30|
|`JMUX_DATA_DIR`|实例私有目录，默认 `$HOME/.jmux`，保存配置、数据库、套接字和上传内容|
|`JMUX_WORKSPACE_HOME`|解析工作区路径时的起点，默认使用服务的 `HOME`。新建页的账号目录由系统账号决定|
|`JMUX_CLI_PATH`|优先搜索的可信 CLI 目录，未设置时使用安装阶段记录的 `JMUX_DISCOVERED_CLI_PATH`|
|`JMUX_SESSION_WATCH_POLLING`|强制轮询转录变化|
|`JMUX_LIVE_NOTIFY`|关闭窗格输入提醒|
|`JMUX_CUSTOM_TERMINAL_AGENTS`|自定义终端 agent 定义|

### 4.2 能力开关

`GET /api/jmux/capabilities` 返回实际能力。写能力遵循“构建与操作员双重许可”：

|能力|开关|默认|说明|
|---|---|---|---|
|任务写|`JMUX_TASK_WRITE=1`|关|Codex 发送、追问、中断与内置命令|
|审批|`JMUX_APPROVAL=1`|关|Codex 原请求答复|
|终端控制|`JMUX_TERMINAL_WRITE=1`|关|Linux、WSL2 与 Windows，仅限独占专用 PTY|
|会话写|`JMUX_SESSION_WRITE=1`|关|移动会话写路径当前保持禁用|
|上传|`JMUX_UPLOAD=1`|关|Codex 还需任务写；专用 Claude 还需终端控制|
|偏好|`JMUX_PREFERENCES=0` 关闭|开|设置与语言偏好|
|全局只读|`JMUX_READ_ONLY=1`|关|覆盖并停用所有修改能力，登录/注销/设备撤销仍可用|

`JMUX_SESSION_WRITE` 不会重新开启旧写路径；共享 tmux 即使在写开关打开时也不能写入。

#### 能力响应与路由

`capabilities.contractVersion=1` 时逐项声明。缺省能力保持关闭，旧响应沿用首版平台行为。启动和服务重连均重新解析。控制通道探测只用于即时提示和模型入口，服务端每次请求仍校验授权、当前设备与目标。

|响应字段|Linux / WSL2|Windows 原生|
|---|---|---|
|providers.*.available / kinds|分别解析本机 CLI 和启动类型|已安装 CLI 可选 terminal，获准读任务时提供 codex|
|taskRead / codexControl|项目入口 / 600 ms 内 model/list 成功|实例所有者及有效授权根 / 2 秒内 model/list 成功|
|taskWrite / approval|按各自配置|任务所有者按各自开关授权|
|taskTerminal / taskArchive|按原有任务入口和写权限|控制服务就绪且具备终端写或任务写，分别授权|
|terminalWrite / preferences|按配置|按配置|
|mirrorRead / tmuxDiscovery|提供只读镜像|显式授权后提供只读快照，tmuxDiscovery 保持关闭|
|claudeHistory|提供专用 Claude 历史|需终端授权及可靠绑定，管理归档另需偏好授权|
|claudeChat|仅专用 Claude|需终端授权与存活的已绑定进程|
|fileRead / upload|需可靠绑定，上传另受配置约束|工作区和会话身份匹配，上传需开启相应写入与上传开关|
|notifications / quota|可读取，修改需偏好授权|配额限实例所有者，通知待验证|
|terminalRecovery|支持恢复|关闭|

### 4.3 边缘防护

Axum 中间件顺序为 `client_meta → no_store → origin_guard → transport_guard → session_slide → capabilities.guard`。职责：

- 解析直连客户端 IP，按可信代理配置归因；不可归因流量共享限流。
- 所有响应 `Cache-Control: no-store`；HTTPS origin 配置后返回 HSTS。
- 校验 Host、Origin、转发协议；拒绝跨站和明文转发请求。
- 登录 Cookie 为 `HttpOnly; Secure; SameSite=Strict; Path=/`，活动会话过半滑动续期；设备撤销立即失效。
- 写请求验证登录、能力、进程 boot/资源/协议版本；缺项返回 403 `CONTROL_DISABLED`。
- WebSocket 升级前校验 Origin 与 Passkey 会话；连接期间每 5 秒复查会话和设备有效性。

## 5. 数据与持久化

SQLite 由 `src/db.rs` 管理，启动时执行幂等 schema。主要表：

|表|用途|
|---|---|
|`users`、`user_notification_preferences`|用户、语言与通知偏好；数据库触发器强制关闭不可用的 live-stop|
|`passkey_credentials`、`pairing_tokens`、`auth_challenges`|Passkey 设备、配对码与一次性挑战|
|`vapid_keys`、`push_subscriptions`、`push_devices`|Web Push 密钥、订阅与登录设备版本绑定|
|`projects`、`sessions`、`scan_state`|项目/会话缓存与扫描状态|
|`app_config`|JWT secret、设备版本、专用终端归属等键值|
|`viewport_events`|诊断与布局事件，保留 7 天|
|`completion_notification_policy`、`completion_notification_targets`、`completion_notification_outbox`|完成通知策略与本地 outbox|
|`fleet_installations`、`fleet_ssh_tunnels`|安装与隧道记录|

发布前必须用 SQLite 在线备份 API 导出，不能复制在线 WAL 单文件；恢复时隔离故障库、保留撤销记录，未知操作不重放。

## 6. HTTP 与 WebSocket 接口

### 6.1 路由分组

- 公共：`/health`、`/health/probe`。
- `/api/auth`：状态、配对验证、Passkey 注册/登录选项与验证、设备列表/撤销、当前用户、注销；旧 `/login`、`/register` 永久移除。
- `/api/jmux`：能力、诊断、Codex 任务列表/目录/详情/历史/技能/模型/目标/图片/文件/消息/命令/中断/提示答复、状态与配额、Claude 会话详情/图片/文件/技能/发送/模型/提示/输入/别名/关闭。
- `/api/settings`：访问信息、语言、通知偏好、完成通知策略、Push VAPID/订阅/测试。
- `/api/providers`：模型、专用会话列表/创建/历史/技能/文件/附件/图片、目录建议。
- 实时：`/ws` 事件流；`/shell` 专用终端桥。

### 6.2 `/ws` 事件流

- 连接后发送 `server_hello`，包含协议版本、boot ID 和服务时间。
- 客户端消息：`task.subscribe`、`task.unsubscribe`、`discovery.subscribe`、`pane.subscribe` 及对应取消；`chat.*` 返回 `PROTOCOL_UNSUPPORTED`。
- 服务端事件：任务快照/增量/失效、发现快照/增量/心跳、窗格 attached/output/invalidated、`jmux_event`。
- 广播超过 64 KiB 时改为 `resync`，客户端必须重新取状态。
- 订阅只在内存中存在；重连后按 HTTP 快照重建，不把增量当完整状态。

### 6.3 `/shell` 专用终端

- 握手使用 `shellProtocolVersion=2`，并核对 boot ID、资源修订和终端能力。
- 共享窗格只提供只读快照；`input`、`resize` 只作用于 JMux 独占创建的新会话。
- 单活动连接，第二连接看到忙碌；断开保留 CLI 工作。尺寸租约在最后连接释放后保留 5 秒，外部尺寸变化不覆盖本地租约。
- 输入单条最多 16 KiB，resize 限制 `cols 10..500`、`rows 3..200`；发送超时 3 秒，写缓冲 512 KiB。

### 6.4 连接预算

`connections.rs` 全局最多 64 条 WS，每设备最多 8 条；帧和消息 256 KiB。授权和入队由读写锁串行化，设备撤销时立即失效。

## 7. 核心子系统

### 7.1 认证与会话

- `jmux pair` 生成 256-bit 配对码，5 分钟、单次消费；注册挑战绑定配对码哈希。
- `webauthn.rs` 实现 P-256 ES256 验证所需的最小 CBOR/WebAuthn 流程，校验 challenge、origin、RP ID、签名和 counter。
- `jwt.rs` 使用内置 HS256 紧凑 token，不引入 JWT crate；token 绑定用户、设备与会话版本。
- 登录、注册、挑战、配对与限流状态存于 SQLite；撤销设备时删除对应会话并清理 Cookie。

### 7.2 Codex 原生共享

- 连接同用户 `${CODEX_HOME:-$HOME/.codex}/app-server-control/app-server-control.sock`，不是所有 CLI 进程都连接该实例。
- `runtime.rs` 维护线程运行时、视图绑定、轮次与修订；陈旧视图、busy 状态和 URL 错误分别返回明确错误。
- `history.rs` 提供活动线程和当前账号未归档目录的分页接口。前端分别遍历两个游标，按线程 ID 去重，活动状态优先；未读完或失败时显示部分统计。「已归档 Codex 会话」单独从 App Server 读取归档目录，写权限开启后可恢复或确认后永久删除；服务端先检查目标仍属于当前账号的归档目录。会话终端按账号和线程复用，不出现在通用终端首页或选择器。
- `notLoaded` 是已保存的就绪线程。读取历史、订阅 JMux 视图和起草消息不会唤醒它；发送时由 `actions.rs` 恢复指定线程，复核工作目录、状态和末轮后再发起新轮。
- `actions.rs` 按线程、轮次、视图和请求 ID 校验发送/追问/中断/命令；拒绝过期目标，不猜审批赢家。
- `prompts.rs` 只按服务端 questions 投影卡片，使用原请求 ID 答复；缺省单值，显式 multiSelect 且白名单选项才允许多选。
- `events.rs` 不转发原始 daemon packet，不发布原始事件到全局总线；只投影可消费的 Task 事件，失效时要求重新订阅。
- `images.rs` 依据 `X-JMux-View` 绑定的线程重新读取原消息，再从同一条消息解析图片引用。除工作目录外，Markdown 图片还可读取 `$CODEX_HOME/visualizations/YYYY/MM/DD/<当前线程 UUID>/` 内的生成图。不接受客户端传入的文件路径，拒绝跨线程、符号链接、多硬链接和无效图片。
- `options.rs` 提交前重查模型和技能，最多 8 个技能；选项失效时保留草稿。

Codex 有两种提问通道。`item/tool/requestUserInput` 使用原请求令牌及审批权限。`agentMessage.questions` 随助手消息到达，JMux 只显示最新轮次中尚无后续用户回复的提问。在没有阻塞请求时弹出选项或文本框，提交时按当前线程和轮次发送 `send_user_message_question_reply`，沿用任务写入权限并保留输入框草稿。

### 7.3 tmux 观察与专用 PTY

- 项目页保留 `TerminalChoices`，可选共享窗格、专用 PTY 或创建独立终端。共享 Codex 窗格只提供镜像。
- 会话页的终端按钮直接请求 `POST /api/jmux/codex-tasks/{id}/terminal`。需要终端控制权限，服务端核对视图、线程、工作目录和登录状态；优先复用当前账号绑定该线程的 PTY，否则用 `codex resume --remote unix://<控制套接字> <线程 UUID>` 接入同一 App Server。此操作会恢复已保存的线程，不按目录匹配，不自动发送提示或创建新线程。
- `tmux.rs` 发现窗格、校验 socket、进程代际、PID 启动时间和祖先链；每次动作前重新验证，目标换代即拒绝。
- `realtime.rs` 仅在订阅时采集；watch channel 只保存完整状态，不拼接部分增量。
- `tmux/approval.rs` 把屏幕视为证据而非请求 ID，必须同时匹配活动工具记录；当前不向共享窗格发送审批答案。
- `dedicated.rs` 在 Linux 用 `openpty` 创建新终端，master 只由独立 broker 持有，slave 连接受限选项启动的指定 CLI；工作进程结束即关闭通道。
- 每个账号最多 16 个存活的专用终端。Claude、独立 Codex 终端及绑定 Codex 线程的 PTY 共用限额。已绑定的线程可复用原终端。达到上限时返回 HTTP 409 和 `PTY_LIMIT_REACHED`，附带 `active` 和 `limit`。统计包含仍运行的归档终端，排除仅保留的归档记录。
- 每个专用会话由一个单线程 `--pty-agent` 进程运行。手机断开时它继续读取输出，保留最近约 192 至 256 KiB 回放数据。重新连接只接入原进程，已有控制端时拒绝第二个写入者。明确结束会话或 CLI 退出后释放套接字和登记记录。
- Linux systemd 用户服务通过 `systemd-run --user --scope` 把新会话放入独立控制组。HTTP 服务重启时后台进程继续持有 PTY。客户端收到新的 `server_hello.bootId` 后重新校验账号、能力和资源版本，同版本页面保留路由及草稿。终端输入不自动重发。
- 专用终端只接受本机私有目录中的 UUID Unix socket；服务端复核数据库归属、握手、登录、版本和开关。

### 7.4 Claude 对话与终端

- 按进程证据读取 Claude 转录；无绑定显示不可用，不按目录猜测会话。
- 共享 tmux 窗格只读。转录和屏幕内容用于展示，交互输入仅发往当前账号拥有的专用 PTY。
- 专用 Claude 以 `claudeSessionId` 和会话所有者核对转录。对话页从 PTY 读取提示状态，只有识别到空输入行和就绪栏才放行普通发送；文本或附件发出后等待转录确认。顶部终端按钮切换视图，底部工具栏提供附件、技能与命令、文件、草稿展开和连接状态；模型摘要打开模型与思考强度设置。页面按转录中最近的模型切换成功回执或实际回复更新摘要。编号提示在输入框上方展示原始上下文与选项，可切换原始提示。「收起提示」只折叠面板，不发送终端按键。切到终端页时释放对话页的连接，点击「连接」后由终端接手，切回对话再重新连接。
- 专用 Claude 识别到 AskUserQuestion 的选项和自由输入项后直接展示提问面板。选项、文字和多选答案由用户确认提交。每一步核对同一终端的题目、焦点和输入回显，状态变化时停止操作，可从原始提示继续。多题由 Claude 逐题推进并保留最终提交确认。
- Codex 和专用 Claude 共用文件预览与引用、技能和命令面板、模型选择器及目标栏。模型目录明确提供 `ultra` 才能选用，不映射为 `max`。Claude 的 `/effort` 可能同步更新 CLI 默认设置。
- Claude 目标使用原生 `/goal`，不另建后台调度器。暂停时中断当前轮并清除原生目标，观察到同会话的清除记录后才按事件 ID 保存暂停状态；继续时重新设置目标，计时从该次启动开始。删除仅隐藏已完成、已清除或暂停的目标，不删除转录。审批等待时禁止操作目标。
- 终端显示普通编号确认时可逐项选择。无法识别的交互由用户在原始终端处理。
- Claude 共享窗格与专用终端都支持左滑或更多菜单归档。归档只改变当前账号的列表可见性，按专用终端 UUID 或共享窗格 ID 和进程代次区分；归档时保存列表快照，终端离线后仍能从「已归档」找到记录。恢复移除归档状态，不会重启已退出的终端；删除仅从当前账号的 JMux 列表移除该记录，不停止进程或删除原始转录。旧版归档若终端已离线且没有快照，则无法补建离线记录。终端和 Codex 主标签各显示未归档记录。「个人 → 已归档」按 Codex 和 Claude 分开查询。归档列表以紧凑行展示标题、项目和类型；会话操作通过卡片右上角入口或左滑打开底部弹层，删除在弹层内二次确认。

### 7.5 上传、工作区与操作去重

- `JMUX_UPLOAD=1` 时每次最多 4 个文件、每个 10 MiB、完整 JSON 25 MiB；暂存目录限 256 MiB。
- PNG/JPEG/GIF/WebP 解码并限制尺寸与并发数；其他文件保存在私有目录，通过路径交给 Codex 按需读取。
- 未派发上传立即清除；已派发或结果未知保留至 24 小时过期，启动和每小时清理。
- `workspace.rs` 在打开前固定路径组件，禁止“验证后再按名重开”的竞态；可逐级浏览至 `/` 或手动输入绝对路径。目录建议每页 50 条，可显示隐藏目录，不跟随符号链接。
- Codex 消息、目标和专用 Claude 对话使用同一个 `@` 建议组件。从当前工作目录或指定子目录递归匹配文件和目录名，按精确、前缀、子串、有序字符排列，提交时使用绝对路径。每次最多访问 30000 项，深度 24，返回前 100 项；默认不深入依赖和构建目录，指定子目录后可单独检索。
- `operations.rs` 对同一目标串行化写操作，内存保留最多 600 秒、每组 512 条去重记录；重启不保留，未知结果不自动重放。

### 7.6 状态与通知

- 三端状态页分别展示系统资源、网络、专用终端容量、CLI 检测和已提供的配额窗口。资源和容量使用率达到 90% 提示临界，达到 100% 提示已用尽。系统资源和容量样本超过 60 秒或刷新失败时标为过期。配额样本超过 15 分钟只显示上次用量，不参与告警。窗口到达重置时间后隐藏上个周期的比例。
- Windows 从 IP Helper 的 GetIfTable2 读取工作中硬件接口，Linux 与 WSL2 从 /proc/net/dev 读取并过滤回环及常见虚拟接口。服务端按网卡身份分别计算累计字节增量再求和，首次采样、网卡变化、计数器回退、间隔不足 100 毫秒或超过 60 秒均显示未知。
- 状态接口的 terminals 仅统计当前账号，包含存活的归档终端和任务绑定终端。Windows 计入启动预留，Linux 创建锁被占用或无法核实监听状态时返回未知。CLI 检测复用启动时的程序查找逻辑，不代表已登录或控制通道可用。
- 资源 90% 为本地占用提示阈值，未接入推送；保存通知偏好不等于告警已投递。
- Claude 配额通过安装 status-line 脚本采集；脚本安装失败只降级采集，不阻塞服务启动。
- `push.rs` 使用设备订阅、公钥和 VAPID 向浏览器推送服务发送加密消息，只包含事件类型与导航 ID，不包含消息正文。只接受已知推送域名的 HTTPS 端点，不跟随重定向，404/410 移除失效订阅。发送前检查设备版本和账号偏好，退出或撤销后不再向该绑定发送。
- Codex 监听 JMux 已接入线程的 `turn/completed`，中断不通知；离开页面后运行中的轮次最多保留 6 小时监听。Claude 在有订阅时每 4 秒检查存活的专用终端及有转录绑定的共享窗格，基于新追加的助手结束记录通知，不回放历史。服务重启期间的结束事件不会补发。
- `web/sw.js` 在后台显示通知，点击后打开对应会话；测试接口只向当前请求指定且已绑定的端点发送。推送网关接受请求不等于手机已展示通知。

## 8. 前端架构

- 技术栈：React 19、TypeScript 5.9、Vite 8、Tailwind CSS 4、react-markdown/remark-gfm；生产二进制不携带 Node。
- `app/shell.tsx` 负责四个底部导航入口、认证、主题、语言、深链和全局浮层；路由使用 hash 形式。
- 触屏设备的终端、Codex、状态和个人主标签使用浏览器页面滚动，底部导航固定，各标签单独记忆位置。会话详情保持时间线独立滚动。
- Codex 项目列表分两行展示项目名和主机或本地目录，每个项目项之间留出间距。对话输入框右侧提供展开和收起按钮，底部工具按钮间隔 8 CSS 像素，发送按钮位于底部右侧。
- Windows 远程账号目录通过 App Server 读取当前账号索引，首批最多 100 条。后续一次 SSH 或 WSL 连接最多取四页，每页校验游标、路径和会话归属。手机锁屏时取消目录及列表请求，解锁、网络恢复或手动刷新时重新发现已授权主机。前台每 6 秒重新读取主机目录，主机列表未变化时保留现有分页队列。未归档列表每 12 秒刷新，目录或单台主机读取失败时 4 秒后重试，归档页也会重试失败的主机。远程控制刷新遇到旧视图失效时，重新接入同一工作区的原线程，以新快照恢复写入权限。未确认的发送、审批及归档操作不自动重发。
- `app/viewport.ts` 优先使用实际可见区域和键盘边界。竖屏触摸输入且浏览器未报告明显缩小时，显示可微调的键盘避让栏。调整值按窗口宽度保存在本机；最近一次输入的布局数值仅保留在本页内存，供「设置 → 键盘布局诊断」查看。
- 「个人」从认证接口读取 JMux 用户名和当前绑定设备，提供归档、设备管理、退出登录和独立设置页面。设置页管理外观、语言、通知与配额采集。
- Windows 本机控制服务运行期间定期探测 App Server，端点缺失或同用户套接字明确拒绝连接时按启动锁尝试恢复。在线状态变化通知已连接客户端。手机在 Codex 或其归档页前台也定期复核能力，从断线恢复时重新读取本机列表。
- `features/` 包含时间线、Markdown、代码复制、草稿与附件、技能/模型选择、审批卡、工具面板、终端与安装提示。
- `transport/` 封装服务端读取、Passkey、任务请求与版本兼容；写请求统一携带 boot/asset/protocol 头。
- 主题、语言、字体和图标均为独立实现；保留 JMux 品牌，不复制上游品牌、文案、图标、字体或测试夹具。

### 8.1 移动端目录与消息编辑

- 启用任务写入后，新建页的 Codex 任务显式传递 `kind=codex`。空白任务只创建并命名线程，不启动模型轮次，也不占 PTY 名额。独立 Codex 终端仍走专用终端入口。名称支持中文，任务未填名称时默认取可用的目录名。
- 本机 Codex 和 Claude 通过 `/api/providers/initial/{kind}` 查询技能和工作区文件。服务端校验账号、终端能力、客户端版本和工作目录。远程 Codex 通过 `/api/jmux/codex-remote/{workspace}/initial/{kind}` 读取目标主机的技能或文件名，需要设备配对、任务写入能力、可写工作区和有效的目录标识。初始提示可留空。新建线程在索引前通过同一连接回读并绑定账号、线程、目录、创建时间和模型提供方。Codex 首轮重新校验技能 ID，`/goal` 和 `/review` 使用原生命令。Windows 安装版为已授权的本地、SSH 及 WSL 会话附加 `desktopProject`。按主机核对 `thread-project-assignments` 与 `thread-project-membership-host-ids`，缺少有效归属时按最长的完整项目根路径匹配。名称取自 `local-projects.name` 或 `remote-projects.label`，顺序取自 `project-order`。仅返回分组标识、名称与顺序，真实工作目录和操作授权保持独立。无匹配时显示末级目录，重名时补充区分所需的父目录。
- 新建会话默认从运行账号的系统主目录开始浏览，不把服务进程的隔离 `HOME` 或 `JMUX_WORKSPACE_HOME` 当成表单默认值。目录弹层中的浏览与搜索不修改待提交路径，直至点击「使用此目录」。最终路径仍由服务端校验。
- 消息编辑保留系统原生文本框和文件选择器。无键盘尺寸信号时不主动缩小页面，可在输入框聚焦时手动开启键盘避让。`@` 引用在草稿中显示短名和标签，未编辑的引用在提交时还原为完整路径。
- Codex 的 `/` 工具栏打开非模态技能／内置命令搜索；模型摘要打开独立选择区。运行中选择模型只修改本机下一轮草稿，不会切换正在运行的轮次。历史气泡只隐藏可识别的桌面附件包装，保留原始会话数据与图片；无法识别的文本照常展示。
- Codex 的模型选择为独立卡片：模型列表与当前／默认标识在上方，推理强度仅显示所选模型支持的选项；`/goal` 使用专用目标表单，保留与现有会话绑定的命令请求和保存结果。设置页逐行布局主题、语言和配额开关。
- Codex 会话的工作区面板复用已绑定的文件浏览、近期图片和专用终端入口。切换项目进入新会话表单。Git 读取通过当前线程视图验证账号、工作目录和授权，本机在已核验的目录执行，远程共享会话沿用已保存的 SSH 或 WSL 连接及其现有能力检查。Git 操作只读取当前目录内的分支、暂存区、工作区差异和未跟踪文件名。按需读取单文件差异，限制文件数、并发、输出和耗时，关闭外部差异程序、文本转换、文件监视器和已配置的清理过滤器。不可浏览的私有路径不返回给客户端。
- 安装版独立窗口直接接收文本框和原生文件控件的触摸，不使用脚本代理唤起系统选择器。编辑时补测视口变化，返回前台清理手动避让状态。iOS 浏览器和安装版在键盘弹出时，使用文档滚动位置和可视视口偏移定位对话，让输入栏贴近键盘上沿。键盘收起后恢复常规布局。
- Claude 对话页断线后仅重新连接原 PTY，不重发输入。前台重试间隔为 1、2、4、8、15 秒，恢复网络或返回前台时主动探测。服务端每 25 秒发送心跳，连续 50 秒收不到客户端帧时释放独占连接，保留后台进程。

### 8.2 手机工作区文件

Claude 和 Codex 的文件列表及本地文档链接支持预览不超过 5 MiB 的 UTF-8 文本和 PNG、JPEG、GIF、WebP 图片。会话工作目录内可手动打开 `.env` 和下载普通文件；额外的 APK 产物目录由 `JMUX_APK_ROOTS` 显式指定。对话链接与文件详情使用同一个服务端返回的可下载大小决定按钮，下载按原始字节传输，不套用预览上限。保留会话校验、禁止符号链接和多硬链接、受保护目录限制及禁止缓存。预览图片支持双指缩放、拖动和按钮复位。

下载先通过鉴权 POST 获取绑定用户、设备和会话版本的 5 分钟临时地址，系统下载器用 GET 获取文件，可用 HEAD 和单段 Range 重试。服务端固定文件描述符，按 256 KiB 分块读取，返回 UTF-8 文件名并请求代理关闭响应缓冲，默认不在页面中构建完整 Blob。文件详情另提供 64 MiB 以内的校验下载，保存前核对响应类型及完整字节数。目录路径及视图凭据不放入 URL。HTML/HTM 支持源码、交互和全屏预览。独立的 iframe 沙箱允许内嵌脚本、事件、样式和数据图片，不开放同源权限、表单、弹窗或顶层导航。CSP 禁用外部脚本和网络请求。片段路由在预览内部更新；PDF 使用本地打包的 PDF.js 按页渲染、翻页和缩放。两类预览同样限制 5 MiB。

**移动端兼容**：不超过 64 MiB 的 APK 可选择「打包为 ZIP 下载」。页面以鉴权 POST 直接接收，显示进度，30 秒无数据可重试；按文件原名封装为无损 ZIP，收齐预期字节后才显示保存链接，支持文件分享的浏览器另有「分享 ZIP」。中途关闭详情会取消接收。PDF 使用兼容版 PDF.js；缺少 Worker 或 Promise.withResolvers 时在页面线程处理，普通渲染失败时也会尝试此路径。错误码 PDF-OPEN / PDF-PAGE 分别表示打开或页面绘制失败。

## 9. 验收体系

1. 纯逻辑与 Rust 单元测试；
2. Axum 全中间件与 in-process HTTP 契约；
3. 隔离 HOME、tmux、Unix socket、回环 HTTPS/WSS、真实 CLI 与本地模型桩；
4. Chromium 虚拟 Passkey、真实 Service Worker、截图矩阵与端到端流程。

本地桩、合成响应、虚拟认证器和隔离 CLI 不能替代在线模型、真实设备或生产部署验收。

构建和回归命令集中在[开发文档](DEVELOPMENT.md#4-本地检查)。上线前按[部署清单](DEPLOYMENT.md#12-验证清单)核对实际网络和设备。

## 10. 发布与回退

1. 记录版本、协议/资源修订、二进制与锁文件摘要，保存匹配的安全二进制与配置。
2. 停止接收写操作，确认无未知结果动作；列出专用终端，不停止整个进程组。
3. 用 SQLite 在线备份 API 导出数据库，目标目录权限 `umask 077`，配置单独保管。
4. 在独立目录用候选版本验证表结构、索引、登录和设备归属；不把在线 WAL 当单文件复制。
5. 切换时先只读启动，确认 HTTPS、代理头、WSS、健康探测、未认证 401、跨站 403、登录/撤销，再逐项开放能力。
6. 回退保留同源同库，等待 Service Worker `controllerchange` 并核对唯一缓存修订后再刷新、重认账号。
7. 故障库及 WAL/SHM 隔离；不可确认撤销记录时不开放旧版写入；未知操作不重放。

## 11. 运维边界

- 浏览器脚本使用隔离测试目录、虚拟 Passkey、本地模型桩和临时 HTTPS/WSS；不得连接用户日常服务或凭据。
- 日志去掉查询串、Cookie、请求和响应正文；配对码、二维码和挑战不得写入日志或报告。
- `doctor` 只读检查目录、数据库和部署配置；`uninstall` 默认保留数据，`--purge --yes` 才删除实例数据目录。
- 终止流程只停止 JMux HTTP 实例；不要停止整个进程组、复制存活 socket 或复活已撤销设备。
- 任何真实写能力开放前，先确认动作去重、目标隔离、撤销断流、资源回收和回滚路径。
