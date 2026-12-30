# JMux 开发文档

本文面向开发者和维护者，覆盖本地构建、测试、CI、发布流程与仓库约定。部署、反向代理、安装和运维请见 [DEPLOYMENT.md](DEPLOYMENT.md)；系统结构请见 [ARCHITECTURE.md](ARCHITECTURE.md)。

## 1. 开发环境

必需：

- Rust 1.85+
- Node 22+
- npm
- tmux（共享窗格与相关集成测试）
- Python 3（部分恢复、PTY 与准入测试）
- Linux / WSL2

前端是唯一的 React/TypeScript/Vite/Tailwind 实现。Rust 服务通过 `build.rs` 内嵌 `web/dist`，所以构建 Rust 二进制前必须先构建 Web。

### Windows x64 原生构建验证

在 Windows 10 22H2 和 Windows 11 上分别准备 MSVC x64 工具、Windows SDK、Rust 的 `x86_64-pc-windows-msvc` 工具链、Node 和 Python 3。普通账号从仓库根目录运行 PowerShell。若使用已构建的同版本 `web/dist`，可直接从 Cargo 命令开始。

```powershell
Push-Location web
npm.cmd ci --no-audit --no-fund
npm.cmd run build
Pop-Location
cargo build --release --locked
python -X utf8 web/tests/binary.py target/release/jmux.exe candidate
Get-FileHash target/release/jmux.exe -Algorithm SHA256
```

脚本把 exe 单独复制到临时目录，仅保留系统根目录，重设用户目录、PATH 和临时目录，使用随机回环端口和只读模式。它核对健康检查、清单中所有资源的 MIME 与摘要、重定向及 404，并检查 systemd 操作被拒绝和模拟 Claude 配置保持原样。双系统分别记录版本、工具、摘要和实际结果，详见[验收台账](tasks/windows-x64.md)。

Windows 防火墙可能按程序路径拦截本机回环 TCP。若确认发生此情形，可以设置 `$env:JMUX_TEST_EXE_DIR` 为尚不存在的绝对目录，让 binary.py 每次使用固定副本路径。该脚本拒绝已存在的目录，并在退出时清理本次创建的副本。原生单测可先通过 cargo test --locked --bin jmux --no-run 编译，再将生成的测试 exe 复制到固定的测试路径，从原生控制台运行。规则变更须另行授权，测试后检查实际撤销结果。

用 `cargo test --locked --bin jmux provider_cli` 验证参数、查找顺序和缺失程序。Windows 另需 Node 在 PATH，测试会在临时目录生成 npm 入口，核对中文工作目录、完整参数及环境。可设置无敏感内容的 `JMUX_FAKE_SECRET`、`JWT_SECRET` 和 `DATABASE_PATH` 测试过滤。

在原生 Windows 控制台使用 `cargo test --locked --bin jmux conpty::tests`，保持标准输入、输出和错误流连接控制台。夹具依赖 Node，包含持续输出、独立进程树、缩放与输入、宿主退出和失败清理。宿主重定向标准流时可能使 CLI 失去终端，驱动会拒绝启动。真实 CLI 的交互验收另行进行。

运行 `python -X utf8 tests/windows_setup.py target/release/jmux.exe` 验证私有数据目录、重复配置和错误退出码。运行 `cargo test --locked --bin jmux windows_` 验证进程表、启动限额和双设备协议。后者使用进程内 Axum Listener 做 WebSocket 握手，不经过系统 TCP。另运行 `node web/tests/windows-terminal.mjs` 测试模拟平台和目录响应。

在 Windows 普通账号依次执行 `python -X utf8 tests/windows_control.py`、`python -X utf8 tests/windows_history.py` 和 `python -X utf8 tests/windows_tasks.py`。各脚本在临时工作区和 CODEX_HOME 启动独立官方控制端点及回环模型桩。最后一项分别测试写入开启、全局只读、仅终端写关闭、仅任务写关闭。

`python -X utf8 tests/windows_tasks.py` 默认还会让官方 Windows CLI 先发起任务，分别在执行、等待提问和等待审批时通过 JMux 加入。只接受同一线程和轮次，验证错轮拒绝、追问、中断、回答回读、取消审批和重放拒绝。此时 JMux 的终端写入关闭。测试不操作日常桌面，不自动批准命令。

在隔离的 Windows 用户目录、工作区和 `CODEX_HOME` 下设置 `JMUX_CODEX_DESKTOP=0`，分别验证没有端点时后台启动、已有普通服务和已有 daemon 时复用。用 `doctor` 核对仅安装编辑器扩展时的 Claude 版本。运行 `node web/tests/windows-project-labels.mjs` 验证桌面项目名称、子目录归组、跨主机隔离、排序及改名刷新。运行 `node web/tests/windows-remote-new.mjs` 验证本机缺失、远程可用和提供方切换。跨机验收需用已授权的 Linux 和 Windows SSH 测试主机，检查缺少 CLI、目录替换、创建、终端输入及权限撤销。

自动启动专项运行 `python -X utf8 tests/windows_desktop.py --auto`，用独立配置和临时回环端口，仅执行原服务启动命令。测试进程标准流被重定向，显式设置 `JMUX_CODEX_DESKTOP=1`。具备独立桌面测试条件时再加 `--gui`。

托盘后台服务恢复运行 `python -X utf8 tests/windows_desktop.py --service-recovery`。测试用独立 Codex 目录核对缺失端点启动、就绪端点复用，以及同用户残留 socket 拒绝连接后的重新启动。可用 `JMUX_TEST_STARTUP_CLI` 指定可信的测试 Codex 程序。

桌面共享专项在 Windows 原生运行 `cargo test --locked --bin jmux desktop_` 和 `python -X utf8 tests/windows_desktop.py`。前者核对启动协商、不可用端点和 JSONL 消息边界，后者隔离 PATH 和用户目录，验证桌面包内置服务、重复启动和非桌面管道拒绝。`--gui` 需要允许首次桌面设置的独立 Windows 测试账号及英文可交互桌面，使用系统可访问性控件在临时窗口提交合成请求。详见[桌面共享验证](validation/windows-desktop-share.md)。

Windows 手机能读历史但一直显示「同步中」时，先检查 `/ws` 是否在 `server_hello` 后为当前视图的 `task.subscribe` 返回 `task.snapshot`。只有 HTTP 成功不能证明可发送。运行 `python -X utf8 tests/windows_tasks.py --long-idle`，用隔离 App Server 和真实 Axum WebSocket 路由验证过期视图拒绝、历史线程首发和空白会话保持订阅 310 秒后的发送、追问与中断。默认模式等待 11 秒，覆盖前端 10 秒的订阅超时。测试通过内存传输完成 Upgrade，不占用系统 TCP 端口。

Windows 项目列表在前台每 5 秒刷新。桌面端与 JMux 控制端可能使用不同实例。只有控制端报告未加载、当前账号及工作区均可见、本机 thread_history_1.sqlite 最新轮次仍在执行且线程在 15 分钟内更新时，才显示「外部运行中」。该状态只读，不能给外部任务发消息或代为操作。索引版本不匹配、缺少 WAL / SHM 或长期没有更新时可能漏报。活动索引最多检查 50 条，运行 `cargo test --locked --bin jmux last_turn_only` 及任务、历史回归。

Windows 从 goals_1.sqlite 读取最近 100 条目标状态，详情通过当前线程的 `thread/goal/get` 获取。已保存线程按原权限编辑，外部运行时只读。目标进行中可以没有正在执行的轮次。用 `python -X utf8 tests/windows_interactions.py` 和 `node web/tests/windows-live-status.mjs` 检查目标与任务的独立状态和操作回读。

Windows 先读取与控制端相同的 `CODEX_HOME/sessions`，按事件时间选取最新的 `token_count.rate_limits`。没有可用窗口、采样已超过 15 分钟、采样时间比主机快超过 1 分钟或任一窗口已到重置时间时，调用 `account/rateLimits/read` 读取 `rateLimits`，认证失败时只读诊断账号类型。全过程共用 3 秒。运行 `python -X utf8 tests/windows_quota.py` 及 `node web/tests/windows-quota.mjs`，详见[额度验证](validation/windows-quota.md)。

文件读取回归使用 `cargo test --locked --bin jmux -- workspace::windows windows_image_scope windows_contract`。在 Windows 原生控制台单独执行 `cargo test --locked --bin jmux claude_binding_contract`，再运行 `python -X utf8 tests/windows_tasks.py`。该夹具把测试工作区与 CLI 私有目录分开。浏览器用例见 `web/tests/windows-files.mjs` 和 `web/tests/document-preview.mjs`。

在原生控制台执行 `python -X utf8 tests/windows_task_terminal.py`，在已构建的 Web 目录执行 `node tests/windows-task-terminal.mjs`，验证同目录两个线程、终端复用、重叠目录保护及归档删除，详见[实测记录](validation/windows-task-terminal.md)。

附件回归在相同的临时环境运行 `cargo test --locked --bin jmux private_staging`、`cargo test --locked --bin jmux claude_binding_contract`、`python -X utf8 tests/windows_tasks.py` 和 `node web/tests/windows-uploads.mjs`。原生夹具用随机私有目录验证容量、过期清理和重放。浏览器以合成 File 验证选择器、请求正文大小、断线和转录回执。

Windows 状态页枚举当前登录会话可见的所有盘符。容量尚未返回或不可用时显示未知，状态展示不授予文件访问权限。原生运行 `cargo test --locked --bin jmux -- windows_disks`，手机模拟使用 `node web/tests/windows-disks.mjs`。

### Windows 桌面远程项目

Windows 托盘版在 Codex 页读取桌面保存的 WSL 项目及备注。原生 WSL 项目和同一发行版的桌面发现连接通过本机 wsl.exe 读取 Linux Codex App Server。桌面显式关闭的原生 WSL 连接会从项目列表中隐藏。发行版和控制服务需已运行。桌面本地项目中以 \\wsl.localhost 或 \\wsl$ 开头的根由 Windows Codex App Server 的会话目录读取，支持同一项目的多个根和子目录。两类项目均可查看未归档、归档及历史，浏览权限限于桌面保存的目录。未归档列表中，项目没有会话时仍显示备注名。Windows 项目列表以当前桌面项目和会话归属为准。迁移到 UNC 项目前已明确分配的盘符会话仍归入同一项目。Codex 项目行的「新建会话」使用桌面当前保存的根。多个根可在创建页切换。获得任务写权限的配对设备可在原生 WSL 或 WSL UNC 项目中创建会话，目录通过对应控制端点核验。历史会话卡片中的原目录表示会话发生时的工作目录。

托盘启动时根据 Codex 当前账号与已保存主机自动列出项目。验证时用 `python -X utf8 tests/windows_remote_control.py --mode automatic`，夹具使用独立控制端点、本机代理与模拟模型，覆盖无固定项目、目录新建、归档、恢复、删除二次确认、重复提交和只读保护。只在隔离环境运行，测试会永久删除夹具创建的临时会话。浏览器回归使用 `windows-remote-archive.mjs`、`windows-remote-new.mjs`、`windows-remote-parity.mjs` 和 `matrix.mjs`。下载、通知和终端恢复分别使用 `windows-downloads.mjs`、`tests/windows_notifications.py`、`tests/windows_recovery.py`。真实跨机访问需单独验收。

以下项目范围配置仅适用于显式 CLI 启动。桌面入口无需手动填写项目标识。

在 Windows 上执行 `jmux codex-remote list`，仅从当前 `CODEX_HOME` 的桌面配置读取项目。每行依次为工作区标识、主机代号、连接配置状态、标签、远程目录。该命令不连接主机。单独确认要给已配对设备开放的项目，在现有启动环境设置 `JMUX_CODEX_REMOTE_WORKSPACES`，值为选中行的第一列，多个值用英文逗号分隔，最多 128 项。保留原有本地工作区设置和 `jmux start` 命令。缺省、空值、通配符和错误格式均关闭远程入口。移除配置并重启即可撤销，主机、端口、身份文件路径或项目目录变更后需重新核对标识。

在 Codex 的未归档列表直接展开项目。本地使用普通文件夹，远程使用带地球角标的文件夹，名称右侧显示桌面的主机显示名。显示名缺失、重复或不合适时使用主机代号。同名项目分别按本地路径或远程工作区标识分组。未归档和已归档分别统计。只显示筛选后仍有会话的项目，空目录仍可用于新建和文件选择。搜索和状态统计覆盖本地及已读取的远程会话，项目折叠时也显示计数和运行标记，失联或读取失败时在列表外提示。详见[验证记录](validation/windows-remote-workspaces.md#r10-空项目和远程归档)。

未归档列表在前台每 12 秒按主机汇总已授权会话，最多同时访问两台主机。旧服务按项目读取。使用 Windows 系统 OpenSSH，通过已信任主机上的 `codex app-server proxy` 访问运行中的服务。SSH 仅支持桌面保存的 Codex 管理型连接、显式用户名与身份文件。WSL 通过系统 `wsl.exe --distribution-id` 接入桌面已保存的发行版。运行 `cargo test --locked --bin jmux wsl_saved_projects` 和 `node web/tests/windows-remote-new.mjs` 验证发行版隔离、同名重装及已保存项目选择。实机另核对默认用户、Linux CLI、跨页列表和 Claude 检测。缺少主机配置、信任或正在运行的服务时，请先用桌面端核实。JMux 不会代为建立信任、安装或启动远端服务。当前标签下的会话列表自动读取全部可用分页，已归档与未归档分别加载。桌面托管主机先展示首批，随后按游标补齐。同一主机内按线程标识去重，首批标识和游标未变时复用已读取的旧页，手动刷新会重新获取。显式授权的旧版项目按主机在一次查询中读取所有页，沿用连接超时和目录授权。远程会话及归档先取最近 20 条记录，旧格式先取最近 3 轮。点击「更早消息」才向前读取一页，工具调用也计入条数。可写视图的轮次、状态和内容版本未变化时，刷新不重复传输正文。

远程会话的图片预览工具可以显示当前线程专属的 Codex 图片。服务端根据已验证的 imageView 条目和连接提供的 Codex 目录定位 visualizations/年/月/日/线程标识/图片。如果 imageView 指向当前工作目录之外的普通文件，只有同一远程主机上已授权浏览和控制的工作区根覆盖该文件时才读取。例如 WSL 的已授权根可以覆盖挂载盘上的临时截图。读取前后复核授权，不接受浏览器传入的文件路径。普通文件浏览、下载及 Markdown 引用不能借此访问私有目录。原图已删除、属于其他线程或超过 10 MiB 时仍可能显示「图片不可用」。

在本地或远程 Codex 对话里展开「子智能体」，点名称进入同一个会话界面。子任务与主任务使用相同的权限和功能开关，草稿、附件、轮次和审批各自独立。返回后继续编辑父会话草稿。需要可用的父视图及同一授权目录下可核验的父子关系。远端沿用原工作区，不在本机创建替代会话。链接映射仅保存在当前服务内存中，最近 128 条可在连接回收后复用。服务重启或记录淘汰后可从父会话再次进入。嵌套访问上限为 16 级。

桌面配置优先使用同用户的 .codex-global-state.sqlite，未迁移的桌面才读取旧 JSON。项目变动后重新核对标识和授权。

原生运行 `cargo test --locked --bin jmux -- codex::remote`，浏览器运行 `node web/tests/windows-remote.mjs`。两者均不需要真实连接。实机与模拟结果见[远程项目验收记录](validation/windows-remote.md)。

#### 试用远程控制

保留上述工作区配置。在同一启动环境中，令 `JMUX_CODEX_REMOTE_CONTROL` 包含允许操作的标识，格式同 `JMUX_CODEX_REMOTE_WORKSPACES`。只有两个列表的交集可以接入。还需 `JMUX_TASK_WRITE=1`，处理审批和工具提问时再开 `JMUX_APPROVAL=1`。任务写入和审批是全局开关，对本地任务也生效。`JMUX_READ_ONLY=1` 优先。配置完成后仍用 `jmux.exe start`。删除远程控制列表并重启，可保留远程浏览。无数据库迁移。

已配对的所有者设备打开「Codex → 带地球角标的项目 → 会话」，已授权会话自动接入控制。使用与本地相同的时间线和 Markdown 展示，不把远程文件链接交给本地处理。进入后台会暂停轮询。操作包括续写已有会话、向当前轮次追加、确认停止、处理当前轮次明确下发的审批和提问。「退出控制」只释放手机视图，任务可以继续执行。重新连接时先核对原线程，操作结果未知时不自动重发。远端未运行 App Server 或未补发审批时，请在原端处理。

在 Windows 上运行 `python -X utf8 tests/windows_remote_control.py --cli <codex.exe绝对路径>`，使用临时用户目录、官方本机代理和本地模型桩测试控制协议。在仓库根目录执行 `node web/tests/windows-remote-control.mjs` 测试手机界面。详见[远程控制验证记录](validation/windows-remote-control.md)。

#### 已授权远程对话

新版的可写远程项目直接进入本地同款会话页。模型和思考强度、目标管理、斜杠命令、技能、审批、工作区文件和时间线都绑定所选主机与会话。运行中可追加，模型更改适用于新轮次。清空命令在原远端工作目录新建空白会话。切到后台会释放视图，重新进入前台会重新同步。旧服务继续使用文本控制页。

在已有控制和上传权限下，图片经远端协议发送。普通附件在远端工作目录的独立随机 `.jmux-upload-*` 子目录保存，发送后保留供任务读取，请按工作区策略管理。文件浏览和预览默认限定在当前会话目录。Windows 工作区面板还可切到同主机的其他已授权根。缺少长度或不支持安全创建目录的旧服务会限制预览或上传。远端协议不提供本地句柄锁、硬链接数和 ACL 信息。只向可信设备开放可信远端工作区。远程对话不复用本机终端、归档写入或下载入口。详见[验证记录](validation/windows-remote-workspaces.md#r08-远程对话)。

#### 会话工作区切换盘符

在 Windows 会话里点文件夹图标，先显示当前会话目录。反复点顶部的 ↑ 路径可逐级返回。到达盘根或已授权目录的最上层后，再点一次进入盘符页。可以切到其他已授权盘查看文件、插入文件或文件夹引用，重新打开仍在原会话目录。部分授权的盘只列出允许的目录。未授权的盘不可进入。

本机 Codex 和 Claude 共用这些规则。远程 Windows 只使用同一连接已允许操作的工作区，Linux 仍按原目录规则浏览。切盘不改变任务目录、下载权限或终端目标。旧服务缺少盘符信息时保持原来的上级边界。

#### 新建任务时选择目录

在 Windows 原生运行 `cargo test --locked --bin jmux -j 1 -- workspace::windows codex::remote::catalog --test-threads=1`，检查多根、目录身份、会话切盘及远程附加根校验。手机端目录交互另用 `node web/tests/windows-files.mjs` 复验。

Windows 先选择盘符，再进入已授权的目录。选择盘根时直接使用该目录。所有已挂载盘符会出现在本机盘符页。未开放的盘符不可进入。若要额外开放本地固定盘根，在启动环境设置 `JMUX_WORKSPACE_DRIVES=C:,D:` 或 `JMUX_WORKSPACE_DRIVES=*`，保留原本的默认工作区配置。此操作会同时扩大本地会话和文件的授权范围。移除开关并重启即可撤销。

Windows 上的新建 Codex 任务支持远程来源。先选桌面保存的 SSH 主机，再选工作区。Windows 按已授权盘符展开，Linux 保留主目录、上级、隐藏目录与分页。需要开放 Linux 的 `/` 或远程 Windows 的盘根时，用以下格式在主机上配置额外根。将示例中的标识换成 `jmux codex-remote list` 中该主机的已有项目标识。

```json
[{"workspaceId":"Linux 主机的项目标识","path":"/"},{"workspaceId":"Windows 主机的项目标识","path":"D:\\"}]
```

把数组作为 `JMUX_CODEX_REMOTE_ROOTS` 的单行值。重新运行列表命令，将新增根的独立标识加入浏览和控制两个授权列表。只配置额外根不会自动放开权限。新建需要当前设备、任务写入授权及所选目录。初始提示可留空，空白任务不会启动模型。技能和文件建议由所选主机的 App Server 提供。切换主机或目录时清除绑定的技能和文件引用。子目录与项目标识的关联保存在原有 app_config，移除授权后不再查询。回退旧版本无需迁移数据库。详见[工作区验证记录](validation/windows-remote-workspaces.md)。

### Windows 托盘验证

Windows 版本需要在 web 目录先构建手机资源，再执行 `npm run build:desktop`。在原生 Windows MSVC 工具链运行 `cargo build --locked -j 1`。默认管理窗口需要 WebView2，使用 `python.exe -X utf8 tests/windows_tauri.py target/debug/jmux.exe` 验证，详见[桌面构建说明](../web/desktop/README.md)。后续 Win32 兼容测试专门指定 `--native`。

用 `node web/tests/windows-desktop.mjs` 检查管理窗口交互。原生验收另需确认权限保存前后 PID 不变，后续操作遵守新值，自动打开共享桌面在下次启动生效。修改环境变量前先确认待退出终端，重启后对照 `jmux.exe doctor --check-proxy` 和 `jmux.exe codex-remote list` 核实实际配置。

D 版起，安装快捷方式、登录自启、设置重启都通过系统目录的 `conhost.exe --headless` 启动，无需捆绑其他程序。用 `python.exe -X utf8 tests/windows_entry.py target/release/jmux.exe` 复验隔离快捷方式、保存重启和静默启动命令。该测试不会写入真实登录自启项。另在安装后从开始菜单观察首次配置与已配置界面，核对当前用户 Run 值，保留其他安装路径的登记。回退到 C 或更早版本前先关闭自启，回退后按原选择重新启用。

原生运行 `python -X utf8 tests/windows_tray.py target/debug/jmux.exe`。用独立用户目录和临时端口检查托盘与控制台互斥、重复打开、关闭收起和托盘重建消息。可选 `JMUX_CAPTURE_DIR` 仅保存合成管理窗口，需安装 Pillow。运行 `tray_startup_owns_only_its_value` 测试时只创建测试专用空键，结束即移除。

在隔离 Windows 测试环境运行 `python -X utf8 tests/windows_wizard.py target/debug/jmux.exe 临时证书目录`。该目录需包含临时 CA 的 `ca.pem`、为 localhost 签发的 `server.pem` 和对应 `server.key`。需本机 Chrome、Node 和 Playwright（可用 `JMUX_TEST_PLAYWRIGHT` 指定包位置）。额外传入由 `cargo test --no-run` 生成的测试 exe 可分别验证向导和隔离协议。此模式下配置端口不提供本地 HTTP。临时 HTTPS 代理经独立桥接端口和标准流将请求送入 Axum 内存监听器，模拟固定网卡与受信 frpc 分机部署。依次检查证书失败、403、421、502、非 JMux 响应、启动标识不匹配和两个 Upgrade 的错误提示，最后以虚拟通行密钥注册。正式程序不编入夹具。可再运行 `tests/windows_setup.py`，验证无工作区的桌面配置以及 TLS 握手中断时的脱敏诊断。报告中应区别真实监听与隔离协议。严禁保存配对页截图、测试密钥及浏览器凭据。

### Windows Tauri 资源采样

在 Windows 11 x64 的独立测试环境执行以下命令，使用默认保留断言的 Python 3。先用 `--smoke` 验证计数器和当前用户的窗口交互。请保持测试会话解锁，避免手动操作测试窗口。

```powershell
python.exe -X utf8 tests/windows_resources.py <旧版程序路径> --baseline
python.exe -X utf8 tests/windows_resources.py target/release/jmux.exe
```

每轮重新建立临时目录，绑定空闲回环端口，使用相同的只读单根配置，不连接真实项目和外部代理。旧版控制台取一次 5 分钟对照。托盘版测三轮，每轮预热 60 秒，在隐藏托盘和打开偏好设置两种状态下分别每秒取样 5 分钟。每 10 次收起重开、取消配对检查、暂停与恢复后冷却 20 秒，记录 3 组资源。测试过程会自动确认自身的暂停对话框。

用进程句柄、PID 和创建时间核对身份。取 PROCESS_MEMORY_COUNTERS_EX2 的 PrivateWorkingSetSize，P95 取升序第 285 项。CPU 为用户态和内核态时间增量除以实际秒数和逻辑处理器数。字节数为文件逻辑长度。用系统进程快照找出归属该实例的 WebView2 子树，用 PID 和创建时间核对每个子进程。主进程、WebView2 和同秒私有工作集合计分别计算。CPU 采样不含两次快照间已退出子进程的尾部消耗。控制台宿主及测试驱动不计入合计。最初静默托盘和已使用窗口后的冷却状态分别列出。专用终端和真实手机配对另测。脚本仅输出统计，按台账另行检查趋势并记录偏差。缺失计数器、错过采样和场景切换失败都须重测，可用 `--round 1` 等补测完整的一轮。

### 本地验证个人页面和归档

构建 Web 后运行 `node web/tests/capabilities.mjs`、`node web/tests/codex-archive.mjs`、`node web/tests/windows-claude.mjs` 和 `node web/tests/windows-remote-archive.mjs`。测试通过临时回环 HTTP 服务使用模拟账户和会话，覆盖个人入口、独立设置、归档操作及本机能力恢复。在原生 Windows 运行 `python -X utf8 tests/windows_desktop.py --service-recovery`，用临时 `CODEX_HOME` 验证本机 App Server 退出后的运行中恢复。验证候选 exe 时使用临时回环端口和独立 JMux 数据目录，待隔离测试通过后再覆盖安装。

### Windows 当前用户候选包

先构建两套 Web 资源及 Windows x64 程序，使用包含简体中文语言包的 Inno Setup 7.1.1 或更新版本。从仓库根目录运行 `.\windows\package.ps1 -Candidate T -Compiler "安装目录\ISCC.exe" -ExpectedSha256 <程序摘要>`。脚本先执行 binary.py，通过后再编译，输出 `target\windows-x64\JMux-<版本>-T-x64.exe` 和两份 SHA-256。记录源代码标识、Web 修订、文件摘要和测试系统。候选 A 保留旧控制台入口，B 和 C 直接进入托盘，从 D 起使用无可见控制台的系统宿主。向导使用 `web/public/icon-192.png`，多尺寸安装图标 `windows/jmux.ico` 和完成页插图 `windows/wizard.png` 均来自项目的 JMux 标志。

O 版起使用原生 x64 安装向导，避免 32 位进程访问系统目录时重定向到缺少 conhost.exe 的目录。安装器以当前用户身份写入 `jmux.exe`、`firewall.ps1` 和开始菜单快捷方式。运行中的实例持有互斥量，安装器禁止自动关闭进程或重新启动服务。安装包不包含账号配置、数据库、私钥或配对信息。旧版隔离安装记录见[候选报告](validation/windows-x64.md)。

P 版起使用 Windows 自带的 .NET Framework 4.x 编译器构建卸载入口。安装目录中的 `uninstall.exe` 会核对当前用户的安装记录和同目录的 Inno 卸载文件，再打开与 Windows「已安装的应用」相同的向导。普通静默卸载保留数据。交互向导使用 `/SILENT /NORESTART /JMUXUI=1` 替代 Inno 的通用确认和完成弹窗。换目录升级额外传入 `/JMUXKEEPDATA=1`，禁止删除数据。

Q 版在卸载器检查互斥量前以及删除程序前检查占用。交互卸载通过已登记摘要的卸载入口查询同用户、同会话、指定程序路径的进程。托盘请求复用菜单退出命令，Codex 共享连接还需核对父进程、启动时间和官方 MSIX 安装路径。确认后才请求正常关闭，随后再次检查占用。静默卸载遇到占用直接中止。验证时覆盖用户取消、关闭被拒、仅后台运行、同名但不同路径的程序、旧镜像仍在使用，以及数据文件短暂和持续锁定。清理程序只向卸载向导返回失败步骤和错误信息，不输出配置内容。

R 版运行 `python -X utf8 tests/windows_desktop.py --tray-exit`，使用独立用户目录、CODEX_HOME 和 Electron 配置验证托盘启动。省略 `JMUX_CODEX_DESKTOP` 应默认打开共享桌面，显式设为 `0` 时不打开。验证收起、取消退出、配置重启、确认退出和普通窗口共存。仅允许向本次测试启动的进程发出退出请求。

本次安装包需分别在 Windows 10 和 11 的隔离环境验证。验证两个卸载入口、取消卸载、默认保留、主动清空、静默保留和换目录升级，检查外部自定义路径和目录链接的目标未被删除。检查自选目录、原地升级、换目录时确认或取消旧版卸载，跳过、同意、拒绝及取消防火墙授权均可保留程序。静默安装不弹窗，升级清理旧版防火墙快捷方式。按[同机与跨机配置](DEPLOYMENT.md#windows-防火墙与-frp)验证回环访问、受信代理访问、其他来源被拒和改回同机后撤销局域网规则。卸载前后核对规则的程序路径、地址、端口和归属，同时保留其他应用的规则。

## 2. 仓库结构

```text
.github/workflows/
  ci.yml              日常 CI：Web、fmt、clippy、test、release build、资源校验
  build-release.yml   Linux 多架构候选制品与 GitHub Release
docs/                 系统架构、部署与开发文档
scripts/install.sh    用户侧一键安装脚本
src/                  Rust 服务与 CLI
tests/                服务端/CLI/恢复/隔离测试
web/                  React/TypeScript/Vite/Tailwind 前端与前端测试
web/public/           PWA 图标、manifest、xterm.js 与许可证
```

`target/`、`web/node_modules/`、`web/dist/` 均为构建产物，不提交。

## 3. 本地构建

```bash
cd web
npm ci --no-audit --no-fund
npm run build
cd ..

cargo build --release --locked
sudo install -m 0755 target/release/jmux /usr/local/bin/jmux
jmux version
```

离线构建在依赖缓存完整时可使用：

```bash
cd web
npm ci --offline --no-audit --no-fund
npm run build
cd ..
cargo build --release --locked --offline
```

## 4. 本地检查

从仓库根目录运行。先按[本地构建](#3-本地构建)生成 Web 资源和发布二进制。修改前端后重新构建，再校验二进制内嵌的资源。

### 4.1 基础检查

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
python3 web/tests/binary.py target/release/jmux candidate
python3 tests/recovery.py target/release/jmux
python3 tests/terminal_admission.py
```

### 4.2 浏览器与终端回归

Windows、Linux 和 WSL2 的独立 Codex 终端卡片与「更多操作 → 打开终端」都直接进入专用终端并尝试一次连接。手动断开后需点击连接，返回列表释放当前连接。若终端被占用或进程已退出，先检查其他设备和列表状态。Claude 卡片沿用转录绑定判断，镜像始终只读，任务绑定终端从相应任务进入。

浏览器测试依赖 Playwright、Chromium 和中文字体。端到端用例使用隔离的 HOME、临时数据库、虚拟 Passkey 和本地模型桩。下列命令按需选择，使用调试版时先运行 `cargo build --locked` 并省略 `JMUX_TEST_BIN`。

```bash
export JMUX_TEST_BIN="$PWD/target/release/jmux"

# 项目列表、归档、消息和移动端输入
node web/tests/projects.mjs
node web/tests/launch-projects.mjs
node web/tests/codex-archive.mjs
node web/tests/activity.mjs
node web/tests/keyboard.mjs
node web/tests/terminal-entry.mjs
# 三端模拟，独立 Codex 卡片与操作菜单自动连接、返回释放、独占冲突和撤销
node web/tests/standalone-entry.mjs
node web/tests/task-workspace.mjs
node web/tests/notifications.mjs
node web/tests/prompts.mjs
node web/tests/presentation.mjs
node web/tests/claude-catalog.mjs

# 独占输入、HTTP 进程异常退出、用户服务重启和账号名额限制
node web/tests/gate.cjs --pty
node web/tests/gate.cjs --pty-restart
node web/tests/gate.cjs --pty-restart --systemd
JMUX_LIMIT_TEST=1 node web/tests/gate.cjs --pty-restart
```

`--systemd` 用例会创建并清理临时用户单元。两项重启测试均核对原进程、离线输出回放和结束后的资源回收。名额测试验证前 16 个终端均可创建，第 17 个请求返回明确提示。

工作区用例在模拟的 HTTPS 来源验证安装引导、Git 差异、只读文件预览和返回原草稿。Linux 上运行 `cargo test --locked --bin jmux reads_only_the_current_directory_and_requested_file` 验证实际 Git 读操作。部署时在已授权的 SSH 和 WSL 测试工作区分别核对主机、分支、同名项目、私有路径和断线恢复，并在 iOS 与 Android 实机验证主屏幕安装、Passkey 及输入键盘。

### 4.3 真实 CLI 与本地模型桩

按用例安装所需 CLI 和 tmux，并确保系统支持 `unshare -Urn`。测试账号与日常账号分开。提问测试只在隔离的 Codex App Server 启用默认模式提问。

```bash
export JMUX_TEST_BIN="$PWD/target/release/jmux"
node tests/claude-probe.cjs
JMUX_STRESS=1 node tests/shared.cjs
unshare -Urn sh -ec 'ip link set lo up && exec node web/tests/gate.cjs --claude'
unshare -Urn sh -ec 'ip link set lo up && exec node web/tests/gate.cjs --claude-chat'
unshare -Urn sh -ec 'ip link set lo up && exec node web/tests/gate.cjs --claude-questions'
JMUX_QUESTION_TEST=1 unshare -Urn sh -ec 'ip link set lo up && exec node web/tests/gate.cjs --shared'
JMUX_LAUNCH_TEST=1 unshare -Urn sh -ec 'ip link set lo up && exec node web/tests/gate.cjs --shared'

cd web
JMUX_SAVED_TEST=1 bash tests/dual.sh
JMUX_TERMINAL_TEST=1 bash tests/dual.sh
JMUX_VISUAL_TEST=1 bash tests/dual.sh
```

## 5. CI

### 5.1 `ci.yml`

触发：

- 普通 push
- pull request
- 手动触发

检查内容：

- `scripts/install.sh` 语法
- `npm ci`
- `tsc --noEmit`
- `npm run build`
- `cargo fmt --check`
- `cargo clippy --locked --all-targets -- -D warnings`
- `cargo test --locked --bin jmux`
- `cargo build --release --locked`
- `python3 web/tests/binary.py target/release/jmux candidate`

日常改动必须让该工作流通过。

### 5.2 `build-release.yml`

触发：

- 在 `dev` 修改发行工作流或手动运行时，构建并校验候选制品。
- 推送 `v*` 标签时，校验完成后发布 GitHub Release。

流程：

1. 构建 Web 资源并上传为 workflow artifact。
2. 并行构建 4 个 Linux 架构：

   - `x86_64-unknown-linux-musl`
   - `aarch64-unknown-linux-musl`
   - `armv7-unknown-linux-musleabihf`
   - `riscv64gc-unknown-linux-musl`

3. 每个架构生成：

   - `jmux-linux-<arch>.tar.gz`
   - `jmux-linux-<arch>.sha256`

4. 汇总 `SHA256SUMS`。
5. 推送标签时，从根目录 `CHANGELOG.md` 提取与标签同名的二级标题下的内容作为 GitHub Release 正文。找不到对应内容时停止发布。

交叉编译使用工作流指定版本的 `cargo-zigbuild` 和 Zig。x86_64 任务额外运行 Rust 测试，并启动 musl 二进制核对版本和内嵌资源。其他架构仅交叉构建，不在 CI 内模拟执行。

## 6. 发布流程

维护者需要已登录 GitHub CLI：

```bash
gh auth status
```

发布步骤：

1. 在 `dev` 核对 `Cargo.toml` 和锁文件中的版本，先更新根目录 `CHANGELOG.md`。二级标题以版本标签开头，例如 `## v1.0.0 — 首次公开发布`。
2. 本地验证修改和锁定依赖，推送 `dev` 并确认 CI 通过。
3. 将已验证的提交合入 `main`，核对 CI 和候选制品。
4. 获得发布授权后，在已验证的 `main` 提交上创建并推送标签。

```bash
git tag -a v1.0.0 -m 'JMux v1.0.0'
git push origin v1.0.0
```

5. 确认 `build-release` 完成。
6. 在 Release 页面核对四个架构包与 `SHA256SUMS`。

手动运行 `build-release` 可只生成 workflow artifacts，不创建 Release，适合发布前验证。

## 7. 发布包内容

每个架构压缩包包含：

```text
jmux
README.md
CHANGELOG.md
docs/
  ARCHITECTURE.md
  DEPLOYMENT.md
  DEVELOPMENT.md
LICENSE
VERSION
install.sh
```

`install.sh` 与仓库根目录 `scripts/install.sh` 相同，供用户从 Release 包内或 raw URL 使用。

## 8. 开发边界

- 不提交数据库、配置、密钥、证书、配对码或私有验证图。
- 不在 CI 中连接在线模型、真实用户服务或生产代理。
- 浏览器和 CLI 测试使用隔离 HOME、临时端口、本地模型桩与虚拟 Passkey。
- 发布前运行 `cargo fmt --check`、`clippy -D warnings`、测试和静态资源校验。
- 修改前端后必须重新构建 `web/dist`，因为 Rust 二进制依赖其中的摘要清单。

### Windows 隧道离线验证

在独立测试用户下运行 `cargo test --locked -j 1 --bin jmux -- managed_credentials --test-threads=1`，使用随机测试项核对当前用户凭据读写与删除。用 `cargo test --locked -j 1 --bin jmux --no-run` 输出的测试程序绝对路径执行 `python -X utf8 tests/windows_tunnel.py <测试程序路径>`。夹具用系统 .NET Framework 4 的 csc 在临时目录生成离线子进程，检查同名冲突、离线退出、进程归属和模板清理。实际 frps 连接与手机访问另行验证。
