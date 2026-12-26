# JMux 第一阶段任务台账 · Windows x64 单实例

> 后续任务见 [Windows x64 功能与界面对齐台账](windows-parity.md)。本台账继续记录首版单实例的范围、验收和阻塞。P01–P21 独立跟踪后续扩展，首版的排除项及进程退出预期仅适用于首版。

## 1. 项目概览

### 项目名称

JMux 原生 Windows 单实例。对应[跨平台方案](../CROSS_PLATFORM.md)第一阶段。W01–W11 是该阶段内部的执行单元，默认按编号推进。若单元受阻，可继续依赖已满足的独立单元，保留受阻项和恢复条件。

### 项目目标

普通 Windows 用户仅安装本机 JMux，即可用手机经 HTTPS/WSS 配对、选项目、启动已登录的 Codex 和 Claude CLI、独占操作专用终端，并在 JMux 存活期间断线接回原进程。

### 背景

建账时仓库为 `jmux/`，检视基线 `dev` 的 `ee19475`。已有 Rust 单二进制、React 前端、Passkey、SQLite 和 Linux PTY Broker。当前终端入口、连接及部分工作区调用限于 Linux。Windows 尚未完成原生构建与实机验收。执行前重新核对源码和工作区，历史测试仅作参考。

### 成功标准

- **Windows 10 22H2 x64 与 Windows 11 x64 均完整验收**。两套系统分别以普通账号完成原生构建、真实 CLI、工作区、手机交互、故障回收、安装、升级、卸载和回退验证。运行期间无需 WSL 或第二个实例。
- 交付可独立运行的 `jmux.exe`、当前用户 Inno Setup 安装包、可复现的验证步骤和脱敏证据。两个 CLI 在各系统均能创建、列出、连接、输入、缩放、改名、重连、结束。
- Linux / WSL 原有专用终端、重启恢复、Codex 结构化任务、Claude 聊天与共享只读行为无回归。保持原有 Linux 发布方式。
- W01–W11 全部验收，状态和交接记录可追溯，临时资源清理完毕。发布、部署另行授权。

## 2. 全局约束

### 技术栈

Rust、Tokio、Axum、rusqlite 内嵌 SQLite，单套 React / TypeScript / Vite / Tailwind 前端与 xterm.js。Windows 使用 `x86_64-pc-windows-msvc`、ConPTY、Job Object 和 Inno Setup。遵循 [Cargo.toml](../../Cargo.toml) 的 Rust 版本约束和锁文件。

### 架构约束

- 每个环境独立安装 JMux，只管理本机 CLI。第一阶段不依赖实例列表、`instanceId` 或环境切换。保留既有协议版本、`bootId`、`assetRevision`、`sessionId` 与 `operationId` 的职责。
- 按平台编译终端后端，共用参数构造、协议和鉴权。Windows 由主进程持有会话，Linux 保留 `--pty-agent`、Unix Socket、SQLite 归属、存活检测与 systemd 独立 scope。
- Windows 仅提供原始专用终端。手机断线、锁屏、休眠不主动结束 CLI。JMux 退出、升级、崩溃或 Windows 用户注销后终端结束，重启不恢复。

### 业务约束

仅一个已配置的本地工作区及子目录。CLI 使用当前登录用户自己的配置与凭据，JMux 数据独立。目录限制约束 JMux 浏览与启动，CLI 后续访问取决于自身权限和系统账号。保留受限、默认、完全访问三种选择，明确完全访问的影响，禁止自动提权。

### 安全与合规

保留 Passkey、Origin、设备撤销、版本与资源检查、账号归属及服务端写权限复核。`JMUX_READ_ONLY` 优先，终端写入须显式启用。共享 tmux 始终只读。禁止复制凭据、向 CLI 传递 JMux 密钥、提交用户配置、配对码、证书、真实终端内容或私人截图。

### 工程与执行规则

- 遵守 [AGENTS.md](../../AGENTS.md)。执行者首次运行时核对远端与最新 `dev`，按规则建立功能分支。保护所有执行前已有改动，禁止代为暂存、还原或贮藏。每个 W 单元对应一个可独立评审的本地提交，纯验证单元可用独立报告作为交付物。
- 同步更新[架构](../ARCHITECTURE.md)、[开发](../DEVELOPMENT.md)及[部署](../DEPLOYMENT.md)中受影响的说明。每单元完成时回填实际提交、验收记录、临时资源与交接增量，再移动指针。遇阻记录具体环境、失败步骤和恢复条件，不以跳过代替通过。
- Web 变更先在 `web/` 执行 `npm ci --no-audit --no-fund` 和 `npm run build`，再从仓库根构建 Rust。按变更运行 `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked --bin jmux`。交付用 `cargo build --release --locked`，不提交构建目录。
- 下文“双系统”均指 Windows 10 22H2 x64 与 Windows 11 x64。每项 Windows 验收分别记录系统版本、构建标识、命令或操作、预期、实际、证据位置。原生测试、模拟、真实 CLI、真实手机与部署分列。可先推进具备条件的实现与验证。到验收时仍缺任一系统或必要实机证据，则将受影响的单元标为 `BLOCKED`，记录已完成项及待补证据。
- CI 用隔离用户目录、临时端口、数据库、tmux socket、模拟 CLI 和虚拟 Passkey，不访问真实用户服务、在线模型或生产代理。真实 CLI 与手机验收在隔离的人工验收环境进行，使用非敏感项目。每个单元的长期测试随实现保留，一次性验证材料只在第 8 节登记。

### 禁止扩展范围

不做多实例管理、远程实例管理、跨环境调用或 macOS 移植。Windows 暂不做独立 Broker、Desktop 接管、结构化任务或聊天、审批、Goal、历史恢复、文件预览与传输、多工作区、托盘、自启动、自动更新。禁止改动同级项目、复制 DodoMux 源码或品牌、直接提交到 `main`、擅自发版或部署。

## 3. 阶段状态汇总

| 编号 | 名称 | 状态 | 依赖 | 提交 | 预期交付 |
| --- | --- | --- | --- | --- | --- |
| W01 | Windows 原生构建与资源嵌入 | BLOCKED | - | - | 双系统独立二进制基线 |
| W02 | 统一 CLI 解析与启动参数 | BLOCKED | W01 | - | 两种 CLI 的解析器和参数测试 |
| W03 | 验证 ConPTY 与进程树回收 | BLOCKED | W02 | - | 可复用的 Windows 终端驱动及选型记录 |
| W04 | 限制 Windows 本地工作区 | BLOCKED | W01 | - | 原生目录校验与目录响应契约 |
| W05 | 实现进程内会话表与回放 | BLOCKED | W03、W04 | - | 会话注册、独占连接、回放及限额 |
| W06 | 明确能力和新建请求分流 | BLOCKED | W02、W05 | - | 平台能力与终端 HTTP 接口 |
| W07 | 接通受鉴权的终端 WebSocket | BLOCKED | W05、W06 | - | 共用终端协议及撤销测试 |
| W08 | 适配手机新建、列表与终端界面 | BLOCKED | W04、W06、W07 | - | 按能力展示的单实例手机流程 |
| W09 | 完成普通账号首次配置与诊断 | BLOCKED | W02、W04、W07 | - | 首次启动、诊断与配对流程 |
| W10 | 制作当前用户安装包并验证升级 | BLOCKED | W08、W09 | - | Inno Setup 安装包与升级回退记录 |
| W11 | 验收双系统真实手机流程与 Linux 回归 | BLOCKED | W10 | - | 可复核的候选版本验收报告 |

阶段状态仅用 `NOT_STARTED`、`IN_PROGRESS`、`BLOCKED`、`COMPLETED`。汇总与详情同步更新，完成后填入实际提交或报告引用及输出摘要。

## 4. 阶段详情

### W01 · Windows 原生构建与资源嵌入

#### 状态
BLOCKED

#### 目标
在双系统构建单个 `jmux.exe`，以只读配置启动并提供嵌入的手机页面。

#### 范围
条件编译、启动链路和静态资源验证。

#### 排除项
暂不开启 Windows 终端写入，不开发安装器。

#### 输入
[构建脚本](../../build.rs)、[主入口](../../src/main.rs)、[转录搜索](../../src/transcript.rs)、[工作区](../../src/workspace.rs)、[资源校验](../../web/tests/binary.py)。

#### 执行要求
修复非 Linux 分支无条件引用 `open_child` 等问题，未支持操作明确拒绝。隔离 systemd、tmux、`/proc` 和依赖 Shell 的 Claude 额度采集、修复与写入路径。复用 Web 构建产物，核对 Windows 所需系统环境变量。

#### 预期产出
平台编译修复、可重复运行的 Windows 二进制资源检查及构建说明。

#### 验收标准
- [ ] 双系统原生 MSVC 编译通过，单独复制 exe 后在隔离目录启动，`/health` 返回 200，首页和清单资源的 MIME、摘要匹配，未知资源返回 404。
- [ ] 无需 WSL、tmux 或 systemd，未支持操作不会改写 Claude 配置。Linux 构建和原资源校验仍通过。

#### 风险
仅模拟条件编译可能遗漏原生链接、路径或 Web 嵌入问题。

#### 依赖
无前置单元。双系统、MSVC、Windows SDK、Rust、Node.js、Python。

#### 备注
记录两套系统完整版本、工具版本和编译命令。

2026-12-26，执行基线 f1897fb 加 W01 工作区。Windows 10 22H2 x64 缺少可用宿主或镜像，全部未验证。Windows 11 家庭版 26H2 x64 26300.10251，普通权限，Rust 1.97.0 MSVC 14.51.36231，SDK 10.0.26100.0，Python 3.14.2。WSL Node 24.22.1 执行 npm ci 与 npm run build，Web 修订 1382de2854ad489524cf92743d10945e4165a46730493487313e3bf6d813707f。复制同版 dist 和源码到本地隔离目录后运行 cargo build --release --locked（离线缓存）。独立候选 `target/windows-x64/w01/jmux.exe` SHA-256 为 `5c5cb3f2c0394d796b5ca1ff995bfbb44d36c710b47493838eb45a2eb2b740e8`。

| 验收 | 结果 | 证据与恢复 |
| --- | --- | --- |
| 双系统原生构建、独立 HTTP | PARTIAL | Windows 11 按开发文档运行 binary.py，systemd 拒绝通过，exe 已监听 127.0.0.1，但 /health TCP 超时。随机端口和 18472 同样失败，独立 Rust TCP 探针也超时，Python 对照 200，原因未定。原生 cargo test 首轮 30/36，修正数据库句柄清理后 33/36，剩余 repeated_socket_release、device_revocation_cancels_both_sockets、websocket_upgrades_fail_closed 连接超时。新增 embedded_asset_contract 和已有健康测试进程内通过，不能替代独立 HTTP。需在回环可用的两系统重新执行。 |
| Linux 构建与平台隔离 | PARTIAL | WSL cargo fmt --check、clippy --locked --all-targets -- -D warnings、test --locked --bin jmux 56 项及新增资源单测、build --release --locked、binary.py 19 项及负例通过。Windows 额度模块已排除，需完成双系统配置不变校验。 |

未提交路径为 src/{cli,main,push,state,tmux,workspace}.rs、src/routes/mod.rs、web/tests/binary.py、docs/{ARCHITECTURE,DEVELOPMENT,DEPLOYMENT}.md 和本台账。

**Win11 复验**　最终 B 52/52、独立 HTTP 及 19 项资源通过，需回环授权。各轮版本与实际操作见[复验记录](../validation/windows-x64.md)。

---

### W02 · 统一 CLI 解析与启动参数

#### 状态
BLOCKED

#### 目标
确保诊断、版本探测、可用模型探测和真正启动使用同一程序及用户配置。

#### 范围
程序解析、权限、模型、思考强度、提示词及子进程环境。

#### 排除项
不代装 CLI、不替用户登录、不接入新模型服务。

#### 输入
[配置](../../src/config.rs)、[命令分发](../../src/main.rs)、[诊断](../../src/cli.rs)、[现有启动参数](../../src/dedicated.rs)、[Claude 探测](../../src/tmux.rs)。

#### 执行要求
显式配置优先，再查用户 PATH 和已知位置，补查 `%LOCALAPPDATA%\OpenAI\Codex\bin\codex.exe`。同一优先级先原生程序，再支持已验证的 npm 入口。诊断命令也加载搜索配置。使用独立参数和工作目录，禁止将用户输入拼入 Shell，剥离服务私密变量。

#### 预期产出
可供终端和诊断复用的解析结果、参数构造代码、记录 argv 与环境的永久测试夹具。

#### 验收标准
- [ ] 双系统实测 Codex 与 Claude 版本，覆盖原生程序和 npm 入口。对照普通用户 CLI 的配置来源，诊断报告的程序与启动所用程序一致。
- [ ] 覆盖缺一个、两个均缺、路径冲突、中文、空格、引号、特殊符号和长提示词。参数无拆分或静默截断，超限明确失败，子进程看不到 JMux 密钥。
- [ ] 三种权限选项按 CLI 分别映射，不支持的配置明确报错，Linux 独立安装目录回退仍有效。

#### 风险
npm 包装脚本可能再次解析参数，Windows 命令行长度与现有字符上限不同。

#### 依赖
W01。双系统可用的原生和 npm 安装样本。

#### 备注
仅记录程序版本和脱敏的解析来源。

2026-12-26，Windows 11 同 W01，f1897fb 加 W01–W02 工作区。隔离 setup --no-service 后 doctor 实测原生 Codex 0.130.0-alpha.5 和 npm Claude 2.1.76。cargo test --locked --bin jmux provider_cli 3/3，含 Node 模拟双方包入口、缺失与冲突、中文路径、长提示词、特殊字符、假密钥过滤、三种权限和超长拒绝。Linux fmt、clippy、59 项单测及 JMUX_TEST_BIN=target/debug/jmux node web/tests/gate.cjs --pty 通过。真实另一种安装方式、日常账号登录配置对照、Windows 10 及实际 ConPTY 参数仍待验收。未提交 src/{provider_cli,main,cli,tmux,dedicated}.rs、开发和部署文档及本台账。

**Win11 复验**　原生 Codex 与 npm Claude 交互通过，另一安装组合及日常账号未验。各轮版本与实际操作见[复验记录](../validation/windows-x64.md)。

---

### W03 · 验证 ConPTY 与进程树回收

#### 状态
BLOCKED

#### 目标
以真实 CLI 确认终端库或直接系统调用能满足交互和进程管理要求。

#### 范围
单会话创建、读写、缩放、退出、失败回收与 Job 归属。

#### 排除项
不接浏览器、会话列表或数据库。

#### 输入
W02 启动参数、[Linux PTY 行为参照](../../src/dedicated.rs)、[依赖清单](../../Cargo.toml)。

#### 执行要求
在受控测试目录启动两种 CLI。每会话独立 ConPTY 与 Job Object，子进程执行前加入 Job，开启 `KILL_ON_JOB_CLOSE`。失败则回收并拒绝启动。避免读写、结束和等待子进程相互阻塞。

#### 预期产出
Windows 终端驱动、带子进程的持续输出测试程序、双系统选型记录。选型写入第 6 节。

#### 验收标准
- [ ] 双系统下两个真实 CLI 均识别交互终端，中文输入、Tab、Ctrl+C、缩放与全屏重绘可用。
- [ ] 同时运行两个测试进程树，结束一个不影响另一个。模拟启动中断、CLI 退出和宿主异常退出后，相关后代进程和句柄均释放。
- [ ] 用同一组验收结果说明选型，原型中保留可复用驱动与回归测试，登记一次性探针。

#### 风险
仅能执行 `--version` 无法证明交互可用，Job 嵌套或阻塞管道会影响退出。

#### 依赖
W02。双系统和已配置的真实 CLI。

#### 备注
此单元只通过隔离的原生测试入口操作终端。

2026-12-26，f1897fb 加 W01–W03 工作区。Windows 11 同 W01。原生控制台（Start-Process，未重定向）运行 cargo test --locked --bin jmux --no-run 生成的测试 exe。conpty::tests::{trees,host_exit,invalid_exe_releases_output} 分别退出 0。Node 夹具确认双树、中文、Tab、Ctrl+C、尺寸、主动关闭、根进程退出、宿主跳过析构退出和创建失败。WSL 重定向标准流曾使子进程失去 TTY，现拒绝该情形。未验证双系统真实登录 CLI 全屏重绘和 Windows 10 进程回收。未提交 Cargo.toml、Cargo.lock、src/{main,conpty}.rs、文档及本台账。

**Win11 复验**　真实 CLI 中文与重连、两树回收通过，Claude Tab 独立反馈待补。各轮版本与实际操作见[复验记录](../validation/windows-x64.md)。

---

### W04 · 限制 Windows 本地工作区

#### 状态
BLOCKED

#### 目标
让浏览、搜索、返回上一级和创建进程都受同一根目录约束。

#### 范围
Windows 目录访问、目录建议接口与启动前复核接口。

#### 排除项
不变更 Linux 目录策略，不开放文件内容读取或跨环境路径。

#### 输入
[目录接口](../../src/routes/providers.rs)、[工作区](../../src/workspace.rs)、[根目录配置](../../src/config.rs)。

#### 执行要求
要求明确配置本地根目录，以句柄核验根及路径组件，拒绝越界、UNC、设备路径和未验证重解析点。为启动提供可复核的目录身份。扩展 `/api/providers/fs/dir-suggestions`，保留旧字段并返回完整当前路径、父路径和子项目名称及路径。

#### 预期产出
Windows 目录实现、接口字段说明、路径与替换竞态的永久回归用例。

#### 验收标准
- [ ] 双系统盘符、中文、空格、分页、手动路径可用，根的父路径为空。`scope=account`、不同盘符、父目录越界及目录联接无法扩大范围。
- [ ] 选择后删除、替换或改为联接，启动复核拒绝。未配置根时拒绝浏览和创建。现有 Linux 目录测试通过。

#### 风险
只比较字符串前缀或只在选择时校验，无法识别目录被替换。

#### 依赖
W01。Windows 测试卷与可创建目录联接的隔离目录。

#### 备注
目录 API 字段与样例供 W08 直接使用。

2026-12-26，Windows 11 同 W01，f1897fb 加 W01–W04 工作区。cargo test --locked --bin jmux workspace::windows 2/2。首次仅请求属性时未阻止改名，增加 FILE_LIST_DIRECTORY 后复测通过。覆盖本地盘、中文空格、手动输入、分页、父路径、联接、删除替换、持有期间改名、设备及越界路径。Linux fmt、clippy 与 59 项测试通过。Windows 10 缺系统，鉴权 HTTP 下 scope 及缺配置测试待 W07；Windows 写入仍关闭。未提交 src/workspace/windows.rs、src/workspace.rs、src/routes/providers.rs、Cargo.toml、架构与部署文档和本台账。

**Win11 复验**　原生边界、联接、替换与真实 HTTPS 越界拒绝通过。各轮版本与实际操作见[复验记录](../validation/windows-x64.md)。

---

### W05 · 实现进程内会话表与回放

#### 状态
BLOCKED

#### 目标
将已验证的 Windows 驱动封装为可按账号管理的专用终端。

#### 范围
新建、列出、独占连接、断开、改名、结束、后台读取、容量回收。

#### 排除项
不做跨 JMux 重启恢复，不改变 Linux Broker 所有权模型。

#### 输入
[服务状态](../../src/state.rs)、[会话管理](../../src/dedicated.rs)、[容量常量和响应](../../src/routes/providers.rs)、W03 与 W04 接口。

#### 执行要求
启动前复核目录身份，按账号原子预留名额。使用进程内活跃表，按所有者和会话 ID 访问。无客户端时继续排空输出，保留约 192–256 KiB 有界回放，慢读端不得拖停 CLI。所有退出路径只释放一次资源。

#### 预期产出
会话管理实现、并发限额、输出截断、所有权和退出竞态测试。

#### 验收标准
- [ ] 双系统同账号第 16 个存活终端成功，第 17 个拒绝。并行创建不越限，启动失败和退出立即归还名额。
- [ ] 第二个写入者被拒绝，断线后可接回原 PID，其他账号不可读写或改名。结束 A 不影响 B，重启 JMux 列表不含失效项。
- [ ] 连续输出超过缓冲上限且无人读取时进程继续运行，回放有界，含中文和控制序列的画面可恢复且可再次输入。

#### 风险
回放与实时流交界可能丢失或重复输出，取消创建可能遗留预留名额。

#### 依赖
W03、W04。原生驱动和受控目录接口。

#### 备注
Windows 活跃表为准，禁止用历史 SQLite 记录重建进程。

2026-12-26，Windows 11 同 W01，f1897fb 加 W01–W05 工作区。原生控制台测试 exe 过滤 windows_sessions，3 项通过，独立复跑退出 0。40 个并发预留恰好 16 个成功；16 个真实 ConPTY 运行 Node 夹具，拒绝第 17 个，验证跨账号不可连接、独占与改名、同 PID 重连、中文高输出后再输入、结束单个会话保留其余、最终名额释放。回放上限 224 KiB。缺 Windows 10 全部证据、真实全屏重绘及进程重启演练。未提交 src/{windows_sessions,main,state}.rs、架构文档与台账。

**Win11 复验**　16 个并发终端、高输出回放、原 PID 重连与崩溃回收通过。各轮版本与实际操作见[复验记录](../validation/windows-x64.md)。

---

### W06 · 明确能力和新建请求分流

#### 状态
BLOCKED

#### 目标
使请求意图、可用 CLI、权限与实际执行路径一致。

#### 范围
能力查询、服务端路由守卫、专用会话列表和创建、重复请求处理。

#### 排除项
不新增 `mode` 请求字段，不改变省略 `kind` 时 Linux 的兼容规则。

#### 输入
[能力与守卫](../../src/capabilities.rs)、[新建接口](../../src/routes/providers.rs)、[操作去重](../../src/operations.rs)、[任务运行时](../../src/codex/runtime.rs)、[路由](../../src/main.rs)。

#### 执行要求
在 `GET /api/jmux/capabilities` 保留已有字段，增加 `platform`、`providers.<cli>.available` 与 `providers.<cli>.kinds`。Windows 可用 CLI 仅声明 `terminal`，能力中的 `tmuxDiscovery`、`terminalRecovery`、`claudeChat` 为 false。Windows 禁用结构化任务、审批、Goal、历史、转录、文件与上传能力，直接调用同样受限。按 `POST /api/providers/dedicated` 的 `kind` 分流，沿用 `operationId` 去重。W07 接通前对外保持 Windows 写入关闭。

#### 预期产出
HTTP 契约、能力矩阵、路由测试和兼容性说明。

#### 验收标准
- [ ] 显式 `kind=terminal` 携带或不携带提示词都进入对应 CLI 专用终端。`kind=codex` 仅在支持的 Codex 实例且任务、终端双权限满足时可用，支持空白任务。
- [ ] 无 `kind` 时 Windows 仅走终端，Linux 保留旧提示词推断。类型未知、CLI 不匹配或无权限时拒绝，未创建进程。
- [ ] 用隔离后端验证缺少单一 CLI 只禁用相应入口，只读优先。相同操作不会重复启动，超过名额返回 409、`PTY_LIMIT_REACHED`、`active` 和 `limit`。

#### 风险
现有服务端可能优先根据提示词分流，环境开关也可能意外启用未完成路由。

#### 依赖
W02、W05。W05 的可注入会话后端和 W02 的探测结果。

#### 备注
`terminalRecovery` 代表服务重启后可接回进程，Windows 为 false。

2026-12-26，f1897fb 加 W01–W06 工作区。Windows 11 同 W01。cargo test --locked --bin jmux windows_contract 进程内验证能力、空列表与 7 种禁用路径，dispatch_matrix 覆盖类型与提示词组合。Linux clippy 和 61 项单测通过，含 operations 去重。W05 验证独立后端容量。Windows 写入本步未开放，双系统实际创建、重试和 409 仍待补。未提交 src/{capabilities,main,ws}.rs、src/routes/providers.rs、架构文档和本台账。

**Win11 复验**　HTTPS 分流、去重及第 17 个 409 和 16/16 通过。各轮版本与实际操作见[复验记录](../validation/windows-x64.md)。

---

### W07 · 接通受鉴权的终端 WebSocket

#### 状态
BLOCKED

#### 目标
让 Windows 会话安全接入现有 `/shell`，与 Linux 共用准入和消息处理。

#### 范围
平台连接适配、协议校验、心跳、撤销、断开和限流。

#### 排除项
不开放共享窗格写入，不更改 Codex 审批通道。

#### 输入
[终端协议](../../src/ws.rs)、[连接注册表](../../src/connections.rs)、[设备撤销](../../src/routes/auth.rs)、[安全检查](../../src/security.rs)、W05 会话接口。

#### 执行要求
保留 `shellProtocolVersion=2`。核验 Origin、Passkey、服务启动标识、资源版本、归属和能力。在 `admission` 锁内做授权复核与非阻塞入队，锁外做阻塞 I/O。撤销或解绑后废弃该连接未执行的输入。接通后按能力和开关启用 Windows 写入。

#### 预期产出
Windows 通道适配、共用协议处理、两设备竞争及撤销竞态的自动化测试。

#### 验收标准
- [ ] 双系统与 Linux 均拒绝错误 Origin、旧版本、旧 bootId、错误归属、禁写及越界帧。合法输入、缩放、改名、心跳、结束均按原协议生效。
- [ ] 模拟连接半断开、慢写和设备撤销，确认旧连接停止读写、积压输入不落到新连接，另一有效设备可接入原进程。
- [ ] Linux PTY、普通重启、systemd 重启与共享只读测试通过。

#### 风险
锁内等待管道会阻塞设备失效，连接关闭与显式结束混淆会误杀进程。

#### 依赖
W05、W06。隔离 HTTPS/WSS、虚拟 Passkey、双连接测试夹具。

#### 备注
断开仅解除连接。显式结束须匹配当前会话 ID。

2026-12-26，f1897fb 加 W01–W07 工作区。Windows 11 同 W01，控制台测试 exe 过滤 windows_ 退出 0。通过 Axum Listener 和 tokio duplex 走真实路由与 WebSocket Upgrade，验证 scope=account 仍限根、模拟 Codex 创建去重、错误 Origin、旧协议及版本、越界输入和尺寸、会话 ID、竞争、心跳、改名、撤销后第二设备接入、显式结束。另测工作线程暂停后解绑，旧排队输入废弃。WSL clippy、调试构建与 gate.cjs --pty、--pty-restart、--pty-restart --systemd 通过，普通重启首轮配对截图不稳定，复跑通过。Windows TCP、真实 HTTPS/WSS、Windows 10 和手机仍未通过。未提交 src/{ws,capabilities,main,windows_sessions,windows_shell_test}.rs 与台账。

**Win11 复验**　52 项全过，手机和桌面竞争、撤销与 WSS 接管通过。各轮版本与实际操作见[复验记录](../validation/windows-x64.md)。

---

### W08 · 适配手机新建、列表与终端界面

#### 状态
BLOCKED

#### 目标
用户可选择可用 CLI 和本地目录，确认权限后直接进入原始终端。

#### 范围
前端类型、首页列表、目录选择、创建确认和错误恢复、专用终端入口。

#### 排除项
不加入多实例入口，不开放 Windows 结构化聊天和任务。

#### 输入
[前端类型](../../web/src/transport/read.ts)、[新建页](../../web/src/screens/New.tsx)、[终端来源](../../web/src/features/terminalSources.ts)、[专用会话](../../web/src/screens/DedicatedSession.tsx)、[终端组件](../../web/src/features/Terminal.tsx)、[应用框架](../../web/src/app/shell.tsx)。

#### 执行要求
使用服务端返回的完整路径和名称，手动输入交回服务端校验。依据能力控制入口和请求，缺少模型目录时保留 CLI 默认模型。确认与结果核对依据 `kind`，Windows 两个 CLI 创建和列表打开均进入 `#/dedicated/{id}/terminal`。创建结果未知只查列表，断线不重发输入。

#### 预期产出
前端适配、长期保留的浏览器用例及 Linux 兼容性回归。

#### 验收标准
- [ ] 模拟选择 `C:\work\项目目录` 后提交的 cwd 与服务端值逐字一致，无重复盘符。缺一个 CLI 不影响另一个。完全访问确认页说明权限影响。
- [ ] Windows 两个入口均自动连接，隐藏未支持功能且不调用对应接口。Linux 仅能力与转录归属都满足时进入 Claude 聊天。
- [ ] 测试双击、超时、刷新、旋转、重连、撤销和旧响应兼容。Web 构建通过，重建二进制后检查嵌入版本。

#### 风险
旧页面会按 CLI 类型进入聊天，路径拼接和后台轮询可能引入错误。

#### 依赖
W04、W06、W07。可控的能力与目录响应、隔离服务、Playwright。

#### 备注
模拟页面验收与 W11 真实手机验收分开记录。

2026-12-26，f1897fb 加 W01–W08 工作区。npm ci --no-audit --no-fund、npm run build、node web/tests/windows-terminal.mjs 和 launch-projects.mjs 通过。Playwright 模拟双入口、缺单个 CLI、中文路径与 directoryId、权限确认、双击、504 未知、刷新旋转、重连、撤销，无调用未支持接口。Windows 11 测试二进制 embedded_asset_contract 通过，Web 7bfab00cc6bb8807c0317485edfa023eca357fdbb304158fd4c35abfbdc06def。真实 HTTPS/WSS 验收待补。未提交 web/src/{app/shell.tsx,transport/read.ts,screens/{DedicatedSession,New,Settings,Terminals}.tsx}、web/tests/windows-terminal.mjs 和台账。

**Win11 复验**　小米实机四菜单、两种 CLI 与资源状态已核验。各轮版本与实际操作见[复验记录](../validation/windows-x64.md)。

---

### W09 · 完成普通账号首次配置与诊断

#### 状态
BLOCKED

#### 目标
在没有现成 JMux 配置的 Windows 用户环境中完成配置、启动和配对。

#### 范围
私有用户目录、权限检查、工作区、CLI 诊断、域名代理、终端写入和配对。

#### 排除项
不代建公网入口、代装 CLI 或安装系统服务。

#### 输入
[CLI](../../src/cli.rs)、[配置](../../src/config.rs)、[数据库](../../src/db.rs)、[启动](../../src/main.rs)、[状态采集](../../src/status.rs)、[部署手册](../DEPLOYMENT.md)。

#### 执行要求
衔接 `setup --no-service`、`doctor`、`start` 和 `pair`。检查当前用户数据目录的访问权限，默认绑定回环地址。区分验证通过、失败与未探测。确认 HTTPS/WSS 可达、域名和 RP ID 配置后引导配对。重复配置保留数据。

#### 预期产出
首次使用引导、诊断输出及退出码测试、当前用户目录与代理配置说明。

#### 验收标准
- [ ] 双系统均可从干净的普通账号完成首次配置和扫码配对，重启保留配置及登录设备。服务、诊断和配对读取同一数据目录。
- [ ] 缺 CLI、目录无权访问、错误域名、端口冲突或代理未验证时给出准确状态，未探测不报成功。默认不监听公网。
- [ ] 核对 CLI 配置内容未变，JMux 私有文件无其他普通账号的意外读写授权，日志与诊断不暴露凭据。

#### 风险
快捷方式的工作目录和环境变量可能与交互式终端不同，导致读错配置。

#### 依赖
W02、W04、W07。普通账号、临时私有目录、隔离代理和配对设备。

#### 备注
首次配置的交互形式按 Q1 处理。

2026-12-26，Windows 11 同 W01，f1897fb 加 W01–W09 工作区。普通权限隔离目录运行 python -X utf8 tests/windows_setup.py target/debug/jmux.exe 通过，覆盖默认与指定数据目录、ACL 拒绝、配置保留、只读、无 CLI、端口、错误域名、代理失败与配对阻断。实测 doctor 两种主机 CLI 版本成功，未探测项明确跳过。独立 exe TCP 仍超时，未通过 HTTPS、真实配对及重启保留，缺 Windows 10。未提交 src/{windows_data,main,cli,config}.rs、src/workspace/windows.rs、Cargo.toml、tests/windows_setup.py、开发与部署文档和台账。

**Win11 复验**　隔离目录、ACL、扫码配对及重启保留通过，未新建系统账号。各轮版本与实际操作见[复验记录](../validation/windows-x64.md)。

---

### W10 · 制作当前用户安装包并验证升级

#### 状态
BLOCKED

#### 目标
使普通账号可完成安装、启动、受控退出、覆盖升级和卸载。

#### 范围
安装脚本、快捷方式、运行中会话确认、用户数据保留、可重复打包与回退。

#### 排除项
不加托盘、自启动、在线更新或生产发布工作流。

#### 输入
W01 的独立 exe、W05 会话表、W09 配置路径、[开发文档](../DEVELOPMENT.md)、[部署手册](../DEPLOYMENT.md)。

#### 执行要求
先核验独立 exe，再用 Inno Setup 打包。程序目录与数据目录分离。主动退出及覆盖升级前列出受影响终端，用户取消时保持运行，确认后回收进程树再替换文件。以隔离候选 A、B 验证升级和回退。

#### 预期产出
可提交的安装脚本、打包说明、升级与回退步骤、双系统测试记录。安装包与摘要保存在交付目录，记录位置。

#### 验收标准
- [ ] 双系统均以普通账号安装、从快捷方式启动、配对并创建会话。取消退出和升级时原 PID 仍可用，确认后仅相关进程结束。
- [ ] A 升级至 B 后配置、设备配对和数据库保留，旧终端不复活。卸载默认保留数据，重装可读取。完成 B 回退 A 演练。
- [ ] 无新增公网监听或对 CLI 配置的修改，未改变 Linux 发布包与标签触发逻辑。

#### 风险
正在运行的 exe 被锁定，强制升级可能导致任务丢失或数据不可读。

#### 依赖
W08、W09。双系统普通测试账号、Inno Setup、两个可区分的隔离候选包和备份。

#### 备注
归档版本与摘要，不将二进制提交入库。

2026-12-26，Windows 11 同 W01，f1897fb 加 W01–W10 工作区。原生控制台过滤 windows_、conpty::tests、workspace::windows、provider_cli、embedded_asset_contract 分别退出 0。16 会话下测试取消退出保活、确认退出回收、暂停新建。已写当前用户安装及打包脚本。Python 独立 exe 回环校验未通过，且未发现 ISCC.exe，按本单元前置条件不编包。Windows 10 未验证。需要在两系统通过独立 exe 校验后编译 A/B，实测快捷方式、升级取消、保留数据、卸载、重装与退回。未提交 windows/{jmux.iss,package.ps1}、src/{main,windows_data,windows_sessions}.rs、开发与部署文档和台账。

**Win11 复验**　普通用户安装、快捷方式、升级、卸载、重装及回退分轮通过。各轮版本与实际操作见[复验记录](../validation/windows-x64.md)。

---

### W11 · 验收双系统真实手机流程与 Linux 回归

#### 状态
BLOCKED

#### 目标
用同一候选版本证明两套 Windows 系统均能独立完成真实手机操作，Linux 既有能力保持。

#### 范围
真实 HTTPS/WSS、两种真实 CLI、手机长连接及故障恢复，核对安装与回归证据。

#### 排除项
不推进多实例，不向正式用户分发。

#### 输入
W01–W10 的结果、W10 安装包及摘要、[部署验证清单](../DEPLOYMENT.md)、[既有测试入口](../DEVELOPMENT.md)。

#### 执行要求
逐系统记录第 9 节矩阵。在真实手机上分别运行两个 CLI，用可核对的进程标识及非敏感输出检查恢复。两个设备独立配对。对候选代码执行 Linux / WSL 回归，失败则定位责任单元，修复后复验受影响项目。

#### 预期产出
可长期复用的实机测试清单、按操作系统区分的脱敏验收报告和回归结果索引。

#### 验收标准
- [ ] 双系统均完成扫码、选择项目、两种终端、中文输入、键盘弹收、旋转、改名、断网重连、锁屏睡眠唤醒、高输出和关闭 A 保留 B。原进程可继续输入且旧输入不重放。
- [ ] 第二个写入者遭拒。退出登录或撤销设备后失效端无法继续读写，有效端仍可接管。模拟崩溃、Windows 注销和服务重启，确认无孤儿或失效会话。
- [ ] 第 9 节两列完整通过。Linux / WSL 的 PTY、服务重启、结构化任务、Claude 聊天与只读镜像证据齐全，未执行项不可填通过。

#### 风险
仅浏览器模拟、仅测一个操作系统或测试了不同版本会造成误判。

#### 依赖
W10。两套 Windows、已登录的两个 CLI、真实手机与第二台已配对设备、可达的 HTTPS/WSS、可验证 systemd 的 Linux / WSL。

#### 备注
报告记录候选版本和证据位置，不包含终端私密内容。

2026-12-26，双系统手机、代理和安装候选证据不齐，详见[单实例验收记录](../validation/windows-x64.md)。Windows 10 无测试主机，Windows 11 首轮 49/52 项通过，真实 TCP 三项失败。缺安装包、双设备配对、真实 CLI 操作和升级回退，保留 PENDING。Linux 最终候选回归通过。未提交 docs/validation/windows-x64.md 及本台账，上游改动仍在各单元列出的工作区文件。

**Win11 复验**　真实手机及桌面凭据通过主流程，Windows 注销、主机休眠及最终版全量重放待补。各轮版本与实际操作见[复验记录](../validation/windows-x64.md)。

## 5. 当前执行指针

- 当前单元 `W01`，状态 `BLOCKED`。W01–W11 已逐项执行可用部分，均有待补条件。
- 本轮按用户要求先验证 Win11，W01 独立运行及 52 项原生测试已通过。Win11 尚需补齐另一 CLI 安装组合、日常登录态、Windows 注销和主机休眠等证据。双系统指针保留 W01，等待 Windows 10 22H2 x64。
- 仅执行第一阶段单实例，按依赖顺序继续可执行的实现和验证，缺失验收时保留阻塞。
- 执行分支 `feature/windows-x64`，已 fetch 并确认 dev 与 origin/dev 均为 ee19475。
- 执行前受保护的基线文件为未跟踪的 `android/` 和 `docs/CROSS_PLATFORM.md`。
- 最近验证与阻塞记录见各单元备注和[最终候选验收记录](../validation/windows-x64.md)。本地仅提交台账基线 `f1897fb`。按执行技能第 7 步，受阻项保留未提交，未暂存受保护路径。

## 6. 决策日志

| 日期 | 决策 | 依据 | 影响 |
| --- | --- | --- | --- |
| 2026-12-26 | 仅创建 Windows 单实例台账 | 用户指定方案第一阶段 | 多实例管理属于第二阶段，单独规划 |
| 2026-12-26 | Windows 10 22H2 x64 与 Windows 11 x64 均完整验收 | 用户明确选择 | 原生构建、CLI、手机及安装矩阵双列独立通过 |
| 2026-12-26 | 沿用现有 `kind` 与终端协议 v2 | 方案与当前代码 | 显式终端优先，保留 Linux 旧请求兼容 |
| 2026-12-26 | 进程内持有 ConPTY，Job 管理进程树 | 方案已定 | 断线保活，Windows 重启不恢复原终端 |
| 2026-12-26 | 暂按现有命令行引导、当前用户私有目录与隔离候选 A/B 演练 | 建账默认假设，见 Q1–Q3 | 实施单元可按默认值推进，采纳或变更时记入本表 |
| 2026-12-26 | 用户授权连续执行 W01–W11，逐单元验收并在通过后独立本地提交，允许验证和清理 | 当前请求 | 遇阻继续可执行项，禁止发布、部署和扩大范围 |
| 2026-12-26 | 采用 Q1–Q3 推荐默认值，保留用户调整入口 | 无阻塞决策 | CLI 引导、当前用户私有目录、候选 A/B |
| 2026-12-26 | 暂用 windows-sys 直接调用 ConPTY，PROC_THREAD_ATTRIBUTE_JOB_LIST 创建时入 Job，关闭 Job 回收整树 | Windows 11 三项夹具通过，仍需双系统真实 CLI | 原生控制台验证，写权限仍关闭 |
| 2026-12-26 | 用户要求优先验 Win11，使用小米手机和电脑 Chrome 独立凭据，经 my- 临时 FRP 验证 | 真实扫码、键盘、断线由用户协同 | 验收结束已清理临时安装、回环授权及隧道 |
| 2026-12-26 | 恢复 Codex、状态菜单 | 手机反馈 | Codex 限本机终端，状态用 Windows API 采集，不扩展多实例和结构化任务 |

## 7. 待决问题

| 编号 | 问题 | 候选项 | 推荐默认值 | 阻塞 | 影响 | 负责人 | 状态 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Q1 | 首次引导形式 | 复用 CLI 分步引导 / 安装器采集后调用 CLI | 复用 CLI，快捷方式在缺配置时显示下一步 | NO | W09、W10 | 执行者 | OPEN |
| Q2 | Windows 默认数据位置 | 当前用户 `%LOCALAPPDATA%\JMux\data` / 用户目录 `.jmux` | 前者，保留显式路径优先级并验证 ACL | NO | W09、W10 | 执行者 | OPEN |
| Q3 | 升级演练基线 | 两个本地候选 A/B / 已有可用 Windows 历史包加候选包 | 用版本可区分的本地 A/B，记录来源与摘要 | NO | W10 | 执行者 | OPEN |

当前无 `Blocking: YES` 决策。NO 表示可按默认值推进并记录。实际缺少必需的系统、设备或服务时记录为相应单元的验证阻塞，不降低验收要求。

## 8. 临时验证产物

| 路径或资源 | 创建单元 | 用途 | 清理动作 | 状态 |
| --- | --- | --- | --- | --- |
| `%TEMP%\jmux-w01-01a2b060` | W01 | Windows 本地编译、原生夹具、临时账号目录、诊断日志 | 已核验候选摘要，删除整个隔离副本并确认路径不存在 | CLEANED |
| `D:\jmux-qa-01a2b060-win11` | W11 | Win11 单独复验、临时源码、构建及测试资源 | 已移除隔离目录、证书、测试数据及日志 | CLEANED |
| `my-jmux-w11-01a2b060` 及 `/run/user/1000/jmux-w11-01a2b060.toml` | W11 | 用户指定 my- 前缀的临时 FRP | 已停止测试客户端并删除模板，域名 404 | CLEANED |
| 当前用户 `JMux.Windows.x64_is1` 安装及 JMux 快捷方式 | W10 | 隔离路径安装、升级和回退 | 已卸载，注册项和快捷方式均无残留 | CLEANED |
| `JMux-Loopback-QA-01a2b060-0..3` | W11 | 用户授权的 4 条 Win11 JMux 验证进程 127.0.0.1 至 127.0.0.1 TCP 入站规则 | 首次自动清理未生效，授权范围内逐条删除，复核 0 条 | CLEANED |
| ADB reverse tcp:18764 和 forward tcp:53926、tcp:57647 | W11 | 小米 USB 测试页和限定目标检查 | 已逐项撤销 | CLEANED |
| `%LOCALAPPDATA%\jmux-qa-01a2b060` | W01 | 在普通用户目录验证 exe 及回环连接 | 已移除空目录 | CLEANED |
| `/tmp/jmux-vendor-01a2b060` | W01 | Windows 构建依赖备用缓存 | 空目录已删除，改用锁定的本地包缓存 | CLEANED |
| `web/tests/.windows-gate-probe.cjs` | W08 | 只统计配对页像素差异位置，不保存图片 | 探针已删除，未存图 | CLEANED |
| `/tmp/jmux-gate-4wauAw`、`/tmp/jmux-gate-62IrQ8` | W07 | Linux Claude 夹具退出后重建的临时配置 | 已删除并确认目录为空 | CLEANED |

执行时逐项登记一次性脚本、临时账号或目录、数据库副本、代理、测试证书、调试进程、临时安装、私有原始日志。状态仅用 `ACTIVE` 或 `CLEANED`，清理后记录结果。不得删除用户原有资源。永久回归用例、脱敏报告与交付包由对应单元和第 9 节追踪。

本次已清理所有登记项目。长期测试、脱敏记录和 target 下候选文件保留。

## 9. 交接与发布检查清单

### 交接状态

`PENDING`

每个单元完成后更新本节。全部验收通过、交付资料齐全且临时产物无 `ACTIVE` 项时方可改为 `READY_FOR_HANDOFF`。

### 部署与发布步骤

- [ ] 记录候选提交、版本、架构、Web 资源修订、独立 exe 与安装包路径和 SHA-256 摘要。验证清洁安装与可复现的本地打包步骤，按需记录签名情况。
- [ ] 先验证 Web 和独立 exe，再验证 Inno Setup 安装包、快捷方式、首次配置、扫码、升级和卸载。交接安装与运维文档、已知限制和双系统验收报告。
- [ ] 核对 Linux 原有四架构发布流程未改变。按仓库规则准备合入 `dev`。后续合并、创建发布标签、外部分发和部署分别按授权处理。

本轮候选仅供本地验收，独立 exe、Inno Setup A/B 安装包、Web 修订和摘要见[报告](../validation/windows-x64.md)。最终版已在 Win11 安装并核验四个菜单。Linux 发布工作流没有变化。未发布、未部署。

### 配置与环境变化

- [ ] 记录双系统版本、Windows SDK、MSVC、Inno Setup、两种 CLI 的版本及解析方式。确认普通账号继承 CLI 登录状态，JMux 自有目录权限正确。
- [ ] 核对 `JMUX_DATA_DIR`、`JMUX_ENV_FILE`、`DATABASE_PATH`、`JMUX_CLI_PATH`、`JMUX_WORKSPACE_HOME` 的实际优先级。记录单根目录边界及缺失配置的处理。
- [ ] 默认 `HOST=127.0.0.1`、`SERVER_PORT=3001`，按部署配置 `PUBLIC_ORIGIN`、`RP_ID`、可信代理及 WebSocket Upgrade。仅按需开启 `JMUX_TERMINAL_WRITE=1`，验证 `JMUX_READ_ONLY=1` 优先，未实现功能无法通过环境变量强开。
- [ ] 确认 HTTPS 证书和代理由部署环境提供，不开放公网端口、不自动改写 Claude 设置、不要求 WSL。

本轮新增 Windows 的可选 JMUX_PROXY_CA_FILE（本次 FRP 使用公开信任链，未安装手机 CA）、setup --workspace、--terminal-write、doctor --check-proxy 及控制台退出确认。采用 Q1–Q3 默认值，运行配置优先级及私有目录说明见[部署文档](../DEPLOYMENT.md#windows-单实例验证步骤)。W07 已接入写开关，须显式允许，JMUX_READ_ONLY 优先。

### 数据库与数据迁移

- [x] 沿用 SQLite。没有新增迁移、表结构或回填，Windows 活跃终端仅保存在进程内。
- [ ] 升级前备份私有配置和一致性数据库副本。核对升级、卸载保留、重装和回退后的设备配对与配置，验证数据目录与安装目录分离。

### 验证与清理汇总

每个单元分别填入结果、候选标识与脱敏证据位置。双系统验收不得合并为一条通过记录。

| 验收项 | Windows 10 22H2 x64 | Windows 11 x64 |
| --- | --- | --- |
| W01 独立运行、资源与平台隔离 | 未验证，缺系统 | 最终 B 52/52、独立 HTTP 及 19 项资源通过，需回环授权 |
| W02 原生与 npm 解析、凭据隔离、参数 | 缺系统，未验证 | 原生 Codex 与 npm Claude 交互通过，另一安装组合及日常账号未验 |
| W03 两个真实 CLI、缩放、进程树回收 | 缺系统，未验证 | 真实 CLI 中文与重连、两树回收通过，Claude Tab 独立反馈待补 |
| W04 路径、根目录、联接与替换 | 缺系统，未验证 | 原生边界、联接、替换与真实 HTTPS 越界拒绝通过 |
| W05 并发限额、保活、回放、异常释放 | 缺系统，未验证 | 16 个并发终端、高输出回放、原 PID 重连与崩溃回收通过 |
| W06 能力、新建分流、权限和去重 | 缺系统，未验证 | HTTPS 分流、去重及第 17 个 409 和 16/16 通过 |
| W07 独占、协议、旧连接及撤销 | 缺系统，未验证 | 52 项全过，手机和桌面竞争、撤销与 WSS 接管通过 |
| W08 目录选择、自动连接、降级 | 缺系统，未验证 | 小米实机四菜单、两种 CLI 与资源状态已核验 |
| W09 首次配置、ACL、HTTPS/WSS、配对 | 缺系统，未验证 | 隔离目录、ACL、扫码配对及重启保留通过，未新建系统账号 |
| W10 安装、升级取消与确认、重装、回退 | 缺系统，未验证 | 普通用户安装、快捷方式、升级、卸载、重装及回退分轮通过 |
| W11 手机双设备、断网、睡眠、崩溃与注销 | 缺系统，未验证 | 真实手机及桌面凭据通过主流程，Windows 注销、主机休眠及最终版全量重放待补 |

- [x] Linux / WSL 回归通过。基线 f1897fb 加工作区实现，最终 Release 摘要、命令、隔离环境和测试波动见[验收记录](../validation/windows-x64.md)。fmt、clippy、61 项单测及 19 项资源与负例通过。
- [x] 以 JMUX_TEST_BIN 指定最终 target/release/jmux，执行 `node web/tests/gate.cjs --pty`、`node web/tests/gate.cjs --pty-restart`、`node web/tests/gate.cjs --pty-restart --systemd`，核对 PTY、普通及 systemd 重启恢复。另跑 `node web/tests/gate.cjs --shared`、`node web/tests/gate.cjs --claude-chat`、`node web/tests/launch-projects.mjs` 和 `python3 tests/terminal_admission.py`，覆盖旧流程。
- [ ] 汇总自动化、原生、真实手机及隔离部署证据。清理第 8 节临时项，复核工作区与受保护路径，确认仓库不含私有材料和构建产物。

### 发布后检查与回退计划

- [ ] 获准发布后检查健康接口、页面版本、配对和撤销、CLI 缺失提示、目录边界、两个终端的输入与重连、残留进程及权限。记录异常与回退触发条件。
- [ ] 出现越权、数据不兼容、进程泄漏或核心交互失败时优先停用终端写入，通知存在活跃会话及停止影响，确认后停服。恢复已验证的兼容包，必要时配套恢复升级前数据并复核已撤销设备不能重新登录。无旧版本时停用候选并保留私有数据。Windows 终端进程无法通过回退恢复。

## 10. 变更日志

| 版本 | 日期 | 变更 |
| --- | --- | --- |
| v0.1 | 2026-12-26 | 创建第一阶段 Windows 单实例任务台账，拆分 W01–W11，按用户确认列入双系统完整验收。 |
| v0.2 | 2026-12-26 | W01 缺 Windows 10 环境及 Windows 11 独立 HTTP 证据，未提交。按授权继续可独立验证的 W02。 |
| v0.3 | 2026-12-26 | W02 部分验收，保持阻塞。真实版本两种入口及参数夹具通过，待补安装组合、账号对照。 |
| v0.4 | 2026-12-26 | W03 部分验收，保持阻塞。原生控制台 3 项夹具通过，缺真实 CLI 交互。 |
| v0.5 | 2026-12-26 | W04 部分验收，保持阻塞。目录单测 2 项通过，HTTP 待测。 |
| v0.6 | 2026-12-26 | W05 部分验收，保持阻塞。进程内 3 项通过，待补真实重绘和重启。 |
| v0.7 | 2026-12-26 | W06 部分验收，保持阻塞。能力与分流合同通过，缺实际 HTTP 创建证据。 |
| v0.8 | 2026-12-26 | W07 部分验收，保持阻塞。进程内双设备撤销通过，系统网络未通过。 |
| v0.9 | 2026-12-26 | W08 部分验收，保持阻塞。浏览器模拟与测试二进制嵌入通过，独立网络未通过。 |
| v0.10 | 2026-12-26 | W09 部分验收，保持阻塞。本地配置、ACL 与失败退出码通过，缺 HTTPS 和配对。 |
| v0.11 | 2026-12-26 | W10 部分验收，保持阻塞。退出夹具通过，安装与回退受阻。 |
| v0.12 | 2026-12-26 | W11 添加脱敏报告。最终 Linux 回归通过，Windows 11 系统网络及 Windows 10 环境阻塞，指针返回 W01，交接 PENDING。 |
| v0.13 | 2026-12-26 | Win11 原生 52 项、手机真实扫码双端、安装和回退复验，补齐 Codex 与状态两个菜单，更新矩阵并清理资源。跨版本及系统未验项保留 BLOCKED。 |
| v0.14 | 2026-12-26 | 增加[功能与界面对齐台账](windows-parity.md)入口，修正状态枚举中的重复项。W01–W11 状态、执行指针及实测记录不变。 |
