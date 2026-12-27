# JMux 任务台账 · Windows x64 功能与界面对齐

## 1. 项目概览

### 项目名称

Windows x64 单实例与 Linux、WSL2 的功能及手机界面对齐。编号 P，与[首版 W01–W11](windows-x64.md)分开维护。

### 项目目标

在 Windows 原生 JMux 上用同一套手机界面完成项目选择、Codex 任务、Claude 对话、终端、文件、状态和通知操作。相同授权、数据和运行条件下，用户能找到相同的入口，得到相同的结果、错误反馈与恢复路径。现有 Windows 终端功能须继续可用。

### 背景

2026-12-26 建账时仓库为 `jmux/`，分支 `feature/windows-x64`，HEAD `f1897fb` 仅含首版台账基线，Windows 实现及验证材料仍在工作区。首版 W01–W11 均为 `BLOCKED`，指针 W01。Windows 11 原生 52/52 和小米 15 主流程有[分轮证据](../validation/windows-x64.md)，Windows 10 22H2 缺测试主机。日常登录态、另一 CLI 安装组合、主机休眠、系统注销、同一候选全量复验仍有缺口。P 的验证不能自动关闭 W。

首版 Windows 最终 B 与 Linux 候选内嵌同一修订 `6a3f1e56d6e4e19780722da23c33df8ba130f9295772f5361cb6dc9b853f6b04` 的 19 项 Web 资源。建账前用 Chromium、390 × 844、简体中文、浅色主题和模拟接口对照 8 个场景共 24 张截图。三端显式打开独立 Codex 终端后截图相同。下表为复现依据，截图和模拟测试只证明当时的页面行为。

| 场景 | 首版 Windows | Linux / WSL2 基线与目标 | 责任单元 |
| --- | --- | --- | --- |
| 终端列表 | 只有专用终端 | 统一搜索、筛选、归档、只读镜像和操作菜单 | P08、P18 |
| Codex 页 | 本机 Codex 终端列表 | 项目、活动及历史线程、归档、打开终端，服务离线仍能找到专用终端 | P03–P07 |
| 新建 Codex | 单根、仅终端、CLI 默认模型 | 明确区分任务和独立终端，按权限提供模型、强度、技能和文件引用 | P02、P05、P10 |
| 点独立 Codex 卡片 | 自动连接 | Linux / WSL2 原先需再点连接，三端统一自动连接 | P19 |
| 更多操作 → 打开终端 | 显式连接界面相同 | 保留输入、复制、适配、改名、结束和独占，补服务重启接回 | P16、P17、P19 |
| 点 Claude 卡片 | 直接进入终端 | 转录已绑定时进入聊天，可切换终端，提供历史、目标、提问和附件 | P08–P12 |
| 状态 | 资源、容量、CLI 检测 | 补网络、Codex 与 Claude 配额，保留容量及程序可用性 | P13、P14 |
| 设置 | 主题、语言、设备、诊断 | 补配额采集、完成通知及推送 | P14、P15 |

### 成功标准

- P01–P21 每项都有提交或验收报告、测试命令和证据。P20 覆盖上表及新增交互，P21 用同一源码和 Web 修订分别验收 Windows 10 22H2 x64、Windows 11 x64、原生 Linux、WSL2。首版双系统交接条件同时满足。
- 已授权且上游支持的场景无缺失入口、静默降级、错误目标或未解释的界面差异。不可用、只读、过期、撤销和断线均有可复现的负例。缺系统、外部接口或真机证据时明确阻塞，禁止用隐藏入口判为对齐。
- 允许差异限于系统标识、路径语法、原生数据来源、用户明确配置的目录范围及镜像接入方式。Windows 明确接入，Linux / WSL2 发现 tmux。布局、用户操作与只读保护仍须对齐。新例外需记录依据并获确认。

## 2. 全局约束

### 技术栈

沿用 Rust、Tokio、Axum、SQLite、单套 React / TypeScript / Vite / Tailwind、xterm.js、Passkey、HTTPS/WSS。Windows 目标 `x86_64-pc-windows-msvc`，ConPTY、Job Object、当前用户 Inno Setup。保持同一可执行文件交付，独立代理可用同一文件的内部子命令。Linux / WSL2 共用 Linux 后端，分别验收。

### 架构约束

- 这是单实例后续范围。首版的进程内终端、单根和禁用高级能力是升级输入，原记录保留。[跨平台方案](../CROSS_PLATFORM.md)中的多实例切换仍独立规划。每个平台只管理本机、当前用户的 CLI、数据和会话。
- 复用现有页面、任务模型与传输协议。服务端按实现、运行时探测、配置和当前授权声明能力。前端按能力加载，操作系统名称仅用于平台适配。旧响应保留既有行为，新能力缺省关闭。按单元同时更新服务端路由、能力、前端、测试和文档，禁止一次放开 Windows 全部接口。
- 保护 `/api/jmux/capabilities`、`/ws`、`/shell`、`bootId`、资源修订、协议版本、视图绑定及 `operationId` 语义。不可确定的写入先查状态，断线及重启均不重发输入或审批。共享观察连接不可转为写入者。

### 业务约束

- 用户确认的三个决定见第 6 节。CLI 登录沿用本机用户自己的配置。保留受限、默认、完全访问的说明与确认，目录选择范围约束 JMux 的浏览和启动，不能宣称限制 CLI 自身权限。
- 保留单账号 16 个专用终端上限，包含创建预留、存活的归档终端及任务绑定终端。镜像不重复占用名额。服务重启接回原进程，明确结束、注销、升级退出另行验收。

### 安全与合规

- 按[项目规则](../../AGENTS.md)复核 Passkey、Origin、设备版本、撤销、账号、当前授权及目标身份。全局只读优先。终端输入只发往 JMux 创建且独占的专用 PTY。共享窗格不得写入、调尺寸或代答。Codex 共享写操作只走受支持的 App Server。
- 文件按句柄核验目录及对象身份。拒绝跨账号、越界、UNC、设备路径和未验证的重解析点。私有运行数据、IPC、暂存及备份仅当前用户可访问。禁止复制凭据、向 CLI 泄漏 JMux 密钥或保存私有终端截图、真实提示词与会话正文。
- CI 使用隔离用户目录、临时数据库、端口、tmux socket、本地模型桩和虚拟 Passkey。真实账号、手机、代理和推送另走获准的隔离验收，保留脱敏结果。

### 工程与执行规则

- 每个 P 是一个可单独评审的本地提交，纯验证可用一份报告。跨平台传输、数据读写、进程存活和原生验收各有独立失败条件，故分成 21 个单元。不得为凑数量合并无关改动。依赖为完成前置，遇阻记录原因、已测内容和恢复条件，可转到已满足依赖的单元。
- 首次执行先按第 5 节保护现场。遵循分支规则，不在 main 开发。原首版未提交修改不能混入 P 提交。每次回填汇总与详情、提交或报告、指针、风险、临时资源、交接清单和变更日志。适用行为变化同步[架构](../ARCHITECTURE.md)、[开发](../DEVELOPMENT.md)、[部署](../DEPLOYMENT.md)。
- 每个实现单元保留可重复的正反例。前端变更先在 web 执行 `npm ci --no-audit --no-fund && npm run build`，再构建 Rust。按范围运行 `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked --bin jmux`，记录平台、版本和已知告警。Windows 专属实现至少有原生验证。最终四环境矩阵见 P21。既有首版负例改为能力关闭必拒绝、开启按授权处理的双向用例。

### 禁止事项

不新增跨环境调用、实例切换、任意外部进程接管、常驻系统服务或自动提权。不复制同级项目代码或品牌。不代为暂存、还原或贮藏执行前改动。此台账不授予实施、发布、部署、推送、变更防火墙或中断用户会话的授权。

## 3. 阶段状态汇总

| 编号 | 名称 | 状态 | 依赖 | 提交 | 预期交付 |
| --- | --- | --- | --- | --- | --- |
| P01 | 对齐能力契约与入口判断 | COMPLETED | - | 3195082、248d7cc | 能力矩阵、兼容解析及路由契约测试 |
| P02 | 支持显式多工作区 | COMPLETED | P01 | 0b5bef9 | 多根解析、选择器及原生路径回归 |
| P03 | 验证并接入 Codex 本机控制通道 | COMPLETED | P01 | d87d4bb、c3c290b | 传输适配、协议夹具与 Windows 原生可行性记录 |
| P04 | 恢复 Codex 项目与历史浏览 | COMPLETED | P02、P03 | 5f8e15d、4aea366 | 项目页、只读详情和双游标回归 |
| P05 | 接通 Codex 新建与轮次写入 | COMPLETED | P04 | 9a64814、9499cee、e989c04、e6f9fff | 新建与轮次控制链路、协议及浏览器测试 |
| P06 | 对齐 Codex 审批、提问和目标 | COMPLETED | P05 | b32b7a0、f432308 | 交互卡片、命令适配与竞争测试 |
| P07 | 绑定 Codex 会话终端与归档操作 | COMPLETED | P05 | 5b2f3e9 | 线程归属校验、终端选择与归档回归 |
| P08 | 绑定 Claude 转录与历史归档 | COMPLETED | P02 | a21bd01 | 转录定位、历史接口、归档列表及隔离夹具 |
| P09 | 接通 Claude 对话与交互工具 | COMPLETED | P08 | a144b2f、2840801 | 聊天入口、控制接口、转录回执及交互夹具 |
| P10 | 对齐工作区引用与文件预览 | COMPLETED | P05、P09 | 7577194 | Windows 文件读取接口、引用与预览用例 |
| P11 | 对齐上传和附件派发 | COMPLETED | P10 | - | 两条附件链路与限额、清理测试 |
| P12 | 对齐下载与手机保存 | IN_PROGRESS | P10 | - | Windows 下载流、票据和移动端保存回归 |
| P13 | 统一资源、连接与容量展示 | COMPLETED | P01 | 63aa531 | 统一状态响应、展示与采样测试 |
| P14 | 接入服务配额与采集设置 | COMPLETED | P03、P13 | cac5bb9、4b61284 | 配额采样、设置页及配置恢复测试 |
| P15 | 恢复通知偏好和完成推送 | IN_PROGRESS | P05、P08 | - | 完成监听、偏好接口与推送生命周期测试 |
| P16 | 隔离 Windows 终端宿主 | COMPLETED | P01 | cbe1511 | 同一 exe 内部代理入口、IPC 适配及原生进程树测试 |
| P17 | 服务重启接回与安装回退 | IN_PROGRESS | P07、P09、P16 | - | 恢复流程、安装回退兼容测试及更新后的退出提示 |
| P18 | 明确接入只读镜像 | COMPLETED | P08、P16 | 0509571 | Windows 明确接入路径、只读适配、列表与授权测试 |
| P19 | 统一独立 Codex 卡片自动连接 | COMPLETED | P01 | 57c0e20 | 统一入口与三端浏览器回归 |
| P20 | 建立逐页与逐操作对照回归 | BLOCKED | P06、P11、P12、P14、P15、P17、P18、P19 | - | 可重复运行的自动化矩阵、脱敏对照索引及差异清单 |
| P21 | 验收同一候选四环境实机矩阵 | BLOCKED | P20 | - | 拟交付 `docs/validation/windows-parity.md`，含矩阵、失败复现及回退证据 |
| R01 | Windows 桌面远程项目只读浏览 | COMPLETED | P02、P03、P04 | 6bccf46 | 位置与工作区选择、只读会话及验证记录 |
| R02 | Windows 远程会话控制试用版 | COMPLETED | R01、P05、P06 | dfc0293 | 显式接入、轮次操作和隔离验证 |
| R03 | 本地与远程项目同列表 | COMPLETED | R02 | 275aa8c | 统一项目行、来源角标、筛选与回归 |
| R05 | 状态页展示 Windows 全部盘符 | COMPLETED | P13 | 9c00c26 | 每个盘符独立采样，无介质、无权限或慢盘显示未知 |
| R04 | 远程对话复用本地时间线和输入布局 | COMPLETED | R03 | 3b8c812 | 授权会话自动接入，复用 TaskHistory、Markdown、软键盘辅助和底部输入区，未授权保留只读 |
| R07 | 同步桌面 SQLite 项目与远程运行统计 | COMPLETED | R04 | bca7e7a | 优先读取桌面 SQLite，按主机合并已授权目录，前台轮询并显示折叠项目的数量、运行和等待标记 |
| R06 | 按目标平台选择盘符、根目录并创建远程会话 | COMPLETED | R07 | 2b2495f | 本地与远程分开选择，支持盘根、Linux 根目录与远程新建，按目录授权并绑定当前设备 |
| R08 | 远程任务复用本地对话与操作 | COMPLETED | R06 | 3860926 | 已授权远程会话复用本地会话页、模型与强度、目标、附件、命令、文件、审批及时间线 |
| R09 | 会话工作区逐级返回和切换盘符 | COMPLETED | R08 | 062f2ca | Windows 会话的路径上箭头可逐级到盘符页，支持已授权跨盘预览和引用，保持会话原目录及 Linux 操作不变 |
| R10 | 隐藏空项目并合并展示远程归档 | COMPLETED | R09 | 414c109 | 按当前标签和筛选结果展示至少有一条会话的项目，保留目录选择，远程归档只读且按账号和工作区隔离 |
| R11 | 远程会话按需分页加载历史 | COMPLETED | R10 | 39af49a | 远程可写、只读与归档先读取最新一页，点「更早消息」才请求上一页，保留阅读位置和已加载内容 |
| R12 | 本地与远程子智能体复用主会话控制 | COMPLETED | R11 | 832cf73 | 从父会话进入完整子会话，沿用原平台的发送、追加、停止、审批和工具，独立绑定草稿及轮次 |
| R13 | 修复远程会话工具图片 | COMPLETED | R12 | 78038f6 | 只允许已核验的当前线程工具图片，保留普通目录边界 |
| R14 | 修复同主机已授权目录中的工具图片 | COMPLETED | R13 | - | 仅对核实的图片工具条目按同主机授权范围取图 |

状态仅用 `NOT_STARTED`、`IN_PROGRESS`、`BLOCKED`、`COMPLETED`。各单元的外部条件见输入与验收标准。提交列填写实际提交号或纯验证报告引用。

## 4. 阶段详情

### P01 · 对齐能力契约与入口判断

#### 状态
COMPLETED

#### 目标
让同一页面在能力相同时选择同一路由。

#### 范围
能力响应、前端类型、路由与请求授权。

#### 排除项
不提前开放业务接口。

#### 输入
[`src/capabilities.rs`](../../src/capabilities.rs)、[`src/main.rs`](../../src/main.rs)、[`web/src/transport/read.ts`](../../web/src/transport/read.ts)、[`web/src/app/shell.tsx`](../../web/src/app/shell.tsx)、[`web/tests/windows-terminal.mjs`](../../web/tests/windows-terminal.mjs)。

#### 执行要求
逐项列出任务读写、聊天、镜像、文件、通知、配额、恢复与提供方能力。分开表达 CLI 存在、控制通道可用和用户授权。保留原始终端降级路径。

#### 预期产出
能力矩阵、兼容解析及路由契约测试。同步更正架构文档能力表中“终端控制仅 Linux”的过时说明。

#### 验收标准
- [x] 模拟首版 Windows、Linux 旧响应、新版完整、单 CLI 缺失、全局只读五组，逐一断言菜单、可用操作及实际请求。
- [x] 直接请求关闭的接口仍被拒绝，旧启动标识和资源修订不能写入，设备撤销即时生效。

#### 风险
旧字段缺失可能误开能力。

#### 依赖
无前置 P 单元。需能读取首版工作区与现有测试。

#### 备注
从首版已验证部分起步，先核对实际源码和候选摘要。

2026-12-26 · 首版重建 Web 修订为 6a3f1e56…，摘要一致。Node 24.22.1 下 npm ci、npm run build、node web/tests/{capabilities,windows-terminal,launch-projects}.mjs 分别通过（能力 6 组）。WSL2 Rust 1.99.1 fmt、严格 clippy、cargo test --locked --bin jmux 61/61。Win11 26300 普通用户 MSVC 1.97.0 从隔离副本运行 cargo test --offline --locked --bin jmux windows_contract，再原生控制台逐个运行 windows_contract、stale_build_cannot_save_preferences、windows_shell_test 退出均为 0，覆盖接口关闭、旧资源、旧启动、撤销和独占。原生 18 条既有编译告警，Vite 大块告警。

P01 补充回归：WSL2 在没有可见 Codex CLI 但有同用户控制端点时，任务创建曾误用独立终端准入判断。改为校验提供方 codex 类型、读写和控制通道。7 组 capabilities.mjs 及隔离回环环境 JMUX_LAUNCH_TEST=1 node web/tests/gate.cjs --shared 通过，覆盖空任务、中文、技能、引用和目标。

### P02 · 支持显式多工作区

#### 状态
COMPLETED

#### 目标
让用户在授权的本地根之间选择项目。

#### 范围
配置、诊断、目录选择、目录身份及启动复核。

#### 排除项
不扩大至整台电脑或网络共享。

#### 输入
[`src/config.rs`](../../src/config.rs)、[`src/workspace/windows.rs`](../../src/workspace/windows.rs)、[`src/routes/providers.rs`](../../src/routes/providers.rs)、[`web/src/screens/New.tsx`](../../web/src/screens/New.tsx)、[`tests/windows_setup.py`](../../tests/windows_setup.py)。

#### 执行要求
兼容 `JMUX_WORKSPACE_HOME`。多个根显式配置，以稳定根身份和目录句柄复核，切换根时清空旧选择。保留手输、搜索、分页、隐藏目录与完整路径。

#### 预期产出
多根解析、选择器及原生路径回归。

#### 验收标准
- [x] 旧单根配置行为不变。设置两个不同盘符或同盘不同根，中文空格、同名子目录、51 项分页、手动路径的提交值与服务端一致。
- [x] 根被移除、目录被替换、旧 directoryId、越界、联接、UNC 和设备路径均拒绝，scope=account 不能扩大范围。

#### 风险
盘符别名与大小写可能混淆身份。

#### 依赖
P01。

#### 备注
配置命名见 Q1。

2026-12-26 · 隔离副本 3195082，Web fa462e58…，npm ci、构建与 node web/tests/{windows-workspaces,windows-terminal,launch-projects}.mjs 分别通过。WSL2 fmt、严格 clippy、cargo test 61/61。Win11 原生 cargo test --offline --locked --bin jmux workspace 3/3，debug 构建及 python -X utf8 tests/windows_setup.py target/debug/jmux.exe 通过。重定向首测 503，改用原生控制台 windows_shell_test 退出 0。双根同名、实际 ConPTY 启动、分页、范围与替换拒绝均覆盖。

### P03 · 验证并接入 Codex 本机控制通道

#### 状态
COMPLETED

#### 目标
让 Windows 能对同一用户的 App Server 发起请求并订阅事件。

#### 范围
一次性 RPC、持久连接、握手、重连及诊断。

#### 排除项
不接管任意桌面进程，不开放公网控制口。

#### 输入
[`src/codex.rs`](../../src/codex.rs)、[`src/codex/runtime.rs`](../../src/codex/runtime.rs)、[`src/codex/events.rs`](../../src/codex/events.rs)、[`src/provider_cli.rs`](../../src/provider_cli.rs)、[`src/codex/fixture.rs`](../../src/codex/fixture.rs)。

#### 执行要求
核实目标版本官方支持的本机传输与共享范围，记录 CLI 版本和端点归属。替换非 Unix 离线分支，保留 Linux Unix socket。验证可看到同一已知线程与轮次事件。

#### 预期产出
传输适配、协议夹具与 Windows 原生可行性记录。

#### 验收标准
- [x] 原生普通账号完成初始化、模型读取、已知线程读取和事件订阅，断开可重连，事件无跨用户泄漏。
- [x] 无端点、错误所有者、版本不兼容与超时给出明确状态。若无法共享既有线程，记录 BLOCKED，独立新服务仅作验证。

#### 风险
上游可能不提供与 Unix 相同的共享端点。

#### 依赖
P01。

#### 备注
Q2 仅约定探测顺序，真实可用性待验。

2026-12-26 · Q2 优先探测本机共享端点。Win11 x64 26300 普通用户，%LOCALAPPDATA%\\OpenAI\\Codex\\bin\\codex.exe --version 为 0.130.0-alpha.5。现有 App Server 未暴露 app-server-control.sock，未发现受支持的同实例控制地址。--remote unix:// 返回 invalid remote address，仅支持 ws/wss。未接管桌面进程。隔离运行 python -X utf8 tests/windows_control.py，原生 AF_UNIX + 官方 app-server proxy --sock 通过初始化、非空 model/list、临时线程跨连接回读、已落盘线程恢复、同一 turn/started、重连、超时、宽 ACL 和伪造端点拒绝。空线程起初没有 rollout，等待本地测试轮次落盘后通过。按验收约定单独启动的服务仅作验证，不能证明既有用户线程或不同登录用户间的隔离。恢复需同用户已运行且明确提供共享控制的实例和可对照的授权测试线程。未提交 src/codex.rs、src/codex/runtime.rs、src/codex/windows_control.rs、src/windows_data.rs 的 verify_private_dir、tests/windows_control.py。

2026-12-26 · 升级至 Windows 0.180.0 后，外部 TUI 在隔离 App Server 创建并完成首轮，随后 JMux 验证同一线程和轮次事件。日常端点仍报 10050，隔离普通 TUI 未提供默认套接字，后台启动受宿主限制报系统错误 5。未完成不同真实用户隔离。按本单元规则保留阻塞，详见[实测与恢复条件](../validation/windows-parity.md)。未提交文件中的目录验证函数现为 verify_private_dir，文件所有者复用 P08 owns_file。

2026-12-26 · 已从当前用户的 Windows Terminal 启动官方守护进程，默认端点恢复。JMux 临时原生测试读取模型 36 项，跨连接回读空白临时线程 2/2。现有 Desktop 仍运行独立 App Server。尚未核验该账号既有外部线程的轮次订阅及不同用户隔离，保持 BLOCKED。详见[守护进程复测](../validation/windows-parity.md#当前用户守护进程复测)。

2026-12-26 · 已解除阻塞。Win11 普通用户 0.180.0 当前运行的默认守护进程上，外部客户端先创建测试线程和完成首轮，JMux 独立订阅第二轮、核对轮次并重连，回收两次临时线程。Windows 端点和账号回归 5 项通过，另由 python -X utf8 tests/windows_control.py 运行隔离 TUI 正反例均通过。受限 SID、错误所有者和不同 JMux 账号分别测试，未使用第二个 Windows 交互账号。WSL2 fmt、严格 clippy、65/65。详见[原生复测](../validation/windows-parity.md#已运行守护进程与外部轮次)。

2026-12-26 · Windows 11 新增 `jmux codex-desktop`，明确从此入口启动时优先复用同用户可信端点，未就绪则回到普通桌面。可用 `jmux codex-desktop serve` 在前台单独运行桌面包内置程序。使用独立资料目录、官方图形窗口、回环模型桩和 JMux 实际任务路由，在同一轮完成发送、追问和中断。验证版阻止 Windows 沙箱安装与外部导入，保留用户桌面。既有独立进程不迁移，手机、真实登录与升级验收仍归 P21。见[桌面共享验证](../validation/windows-desktop-share.md)。

2026-12-27 · Windows 交互式 `jmux start` 自动选择当前用户的共享控制端点，无端点时由官方桌面包内置程序在本地提供服务。缺少桌面包、授权目录或明确关闭时保留原有启动方式。已经运行的普通桌面不会自动切换。独立目录原生启动、图形发起同轮追问及中断、WSL2 严格检查和测试通过。见[启动验证](../validation/windows-desktop-share.md#原启动命令自动接入)。

### P04 · 恢复 Codex 项目与历史浏览

#### 状态
COMPLETED

#### 目标
从 Codex 页按项目找到当前账号的线程。

#### 范围
活动线程、已保存与归档目录、历史详情、订阅及搜索。

#### 排除项
不发送、不恢复运行、不修改归档。

#### 输入
[`src/codex/history.rs`](../../src/codex/history.rs)、[`src/routes/codex_tasks.rs`](../../src/routes/codex_tasks.rs)、[`web/src/screens/Projects.tsx`](../../web/src/screens/Projects.tsx)、[`web/src/screens/Conversation.tsx`](../../web/src/screens/Conversation.tsx)、[`web/tests/projects.mjs`](../../web/tests/projects.mjs)、[`web/tests/history.mjs`](../../web/tests/history.mjs)。

#### 执行要求
复用双游标和项目分组，按线程去重，同名目录显示可区分路径。服务不可用时保留独立终端入口和错误提示。

#### 预期产出
项目页、只读详情和双游标回归。

#### 验收标准
- [x] 已知两项目、同名目录、跨页重复线程、归档、空列表和部分请求失败的计数与 Linux 基线一致。
- [x] 查看已保存线程、翻页、起草及返回均不启动轮次或恢复线程，未授权目录不泄露内容。

#### 风险
Windows 路径分隔符和盘符影响分组。

#### 依赖
P02、P03。

#### 备注
与 P07 的会话终端分开验收。

2026-12-26 · P03 尚不能从既有 Windows 实例读出已授权线程。双游标与项目浏览需在此基础上验证。

2026-12-26 · Win11 0.180.0 运行 python -X utf8 tests/windows_history.py。真实 TUI 与本地模型桩 44 条输出，已加载和重启后的保存线程均经 Axum 分页验证，无新增轮次、已保存始终未加载；跨账号、目录替换、凭据冲突与视图释放均有拒绝证据。WSL2 65/65、fmt、严格 clippy、debug 19 项资源。npm ci/build 和 10 组浏览器通过（含 windows-projects、projects、history）。第一次 history 仍使用失效 header 选择器，按实际分段控件修正后复测。

2026-12-26 · Windows 11 Codex 0.180.0 桌面端有运行轮次时，守护进程返回未加载。补充只读索引并按账号、工作区和轮次时效复核，真实只读抽查一条外部运行记录，列表与详情一致。原生最新轮次、硬链接拒绝、写入保护、四组任务和两组历史回归通过。手机显示待复验。

### P05 · 接通 Codex 新建与轮次写入

#### 状态
COMPLETED

#### 目标
从空白或初始提示开始任务并继续原线程。

#### 范围
任务新建、模型、思考强度、技能、发送、追问、中断与历史恢复。

#### 排除项
不处理审批或文件读写。

#### 输入
[`src/routes/providers.rs`](../../src/routes/providers.rs)、[`src/codex/runtime.rs`](../../src/codex/runtime.rs)、[`src/codex/actions.rs`](../../src/codex/actions.rs)、[`src/codex/options.rs`](../../src/codex/options.rs)、[`web/src/screens/New.tsx`](../../web/src/screens/New.tsx)、[`web/src/screens/Conversation.tsx`](../../web/src/screens/Conversation.tsx)、[`web/tests/task-interactions.mjs`](../../web/tests/task-interactions.mjs)。

#### 执行要求
保留 kind=terminal 及旧请求兼容。显式 kind=codex 核对终端与任务权限。重查模型、强度和技能，发送到已保存线程前复核目录、线程和末轮。

#### 预期产出
新建与轮次控制链路、协议及浏览器测试。

#### 验收标准
- [x] 空白任务不创建轮次、不占 PTY。带提示只发一次，独立终端带提示不分流。模型失效保留草稿，技能上限 8 项。
- [x] 已保存线程首次发送恢复原 ID。发送、追问、中断命中指定轮次，旧视图、不同目录、重复提交和撤销均无额外写入。

#### 风险
服务重连后可能命中错误轮次。

#### 依赖
P04。

#### 备注
初始 @ 文件引用由 P10 补齐。

2026-12-26 · 缺少 P04 可信线程列表及工作目录归属。WSL2 创建回归已通过，Windows 任务写入保持关闭。

2026-12-26 · Windows 11 26300、官方 Codex 0.180.0、回环模型桩，tests/windows_tasks.py 四组权限全部通过，空白与带提示不占终端，重连、原线程首发、追问、中断、撤销、旧视图与目录拒绝、8 项技能和模型失效均核验。P04 测试端点残留已修正，历史连续两轮通过。WSL2 fmt、严格 clippy、65/65、嵌入资源 19 项、Web 构建与 11 组浏览器通过。详见[验证记录](../validation/windows-parity.md)。

2026-12-26 · 附件整合回归捕获官方 0.180.0 跨秒差异。thread/read 创建时间比 thread/start 早 1 秒，导致新建后首发前拒绝。现用同连接首次原线程回读建立精确时间基准，保留 UUID、账号、目录和提供方校验。Win11 连续四轮四组共 16/16，WSL2 fmt、严格 clippy、65/65、资源 19 项通过。

2026-12-26 · 手机试用发现 Windows 事件路由误拒绝任务订阅，页面只能读取 HTTP 快照。现只接通任务订阅和取消，校验实例所有者、目录和视图，并在读取快照前记录轮次版本。Windows 11 官方 Codex 0.180.0 隔离环境通过真实 Axum WebSocket 握手、已保存线程首发、旧视图拒绝、等待 11 秒及 310 秒后发送、追问和中断。纯修复副本另跑默认四组权限通过。WSL2 严格 clippy、67 项单测、19 项嵌入资源和 5 组浏览器通过。共享控制回归首轮等第三条流式回复超时，原断言重跑通过。手机端实际发送仍待用户复验，P21 保持阻塞。

2026-12-26 · 同轮接续复验。Windows 11 官方 Codex 0.180.0 通过 `codex --remote unix://` 发起首轮，在执行中、等待输入、等待审批三种状态下由 JMux 后加入。同一轮追问、中断、答题和取消审批均已核对，错轮与重放被拒绝。隔离测试两轮通过。独立 Codex Desktop 使用另一 App Server，已有轮次直接接管仍 BLOCKED，恢复需桌面端提供受支持的同实例端点。手机实测待 P21。

### P06 · 对齐 Codex 审批、提问和目标

#### 状态
COMPLETED

#### 目标
让任务内交互绑定原始请求和轮次。

#### 范围
审批卡、两类提问、Goal 与内置命令。

#### 排除项
不向镜像发送按键。

#### 输入
[`src/codex/actions.rs`](../../src/codex/actions.rs)、[`src/codex/prompts.rs`](../../src/codex/prompts.rs)、[`src/codex/events.rs`](../../src/codex/events.rs)、[`web/src/features/Prompts.tsx`](../../web/src/features/Prompts.tsx)、[`web/src/features/GoalBar.tsx`](../../web/src/features/GoalBar.tsx)、[`web/tests/prompts.mjs`](../../web/tests/prompts.mjs)、[`web/tests/task-interactions.mjs`](../../web/tests/task-interactions.mjs)。

#### 执行要求
保留请求令牌审批与助手消息提问的不同授权。按服务端选项验证单选、多选和文字，核对目标的变更回执。

#### 预期产出
交互卡片、命令适配与竞争测试。

#### 验收标准
- [x] 原请求审批、拒绝、助手问题回复和允许的多选各命中一次，草稿保留。过期请求、错误轮次和并发第二次答复被拒绝。
- [x] Goal 创建、编辑、暂停、继续、删除及 /review 按当前基线逐项回读。只读、审批关闭与任务写关闭分别验证。

#### 风险
同一轮不同提问可能混用授权。

#### 依赖
P05。

#### 备注
按协议事件验收，界面点击本身不能证明成功。

2026-12-26 · 缺少 P05 可核对轮次，未向 Windows Codex 发送审批、问题或目标命令。

2026-12-26 · Windows 11 官方 0.180.0 隔离控制端四组权限逐次核对 Goal、清空与审查回执；原生双工协议夹具对端核对审批、单选、多选、文本、助手提问和并发第二次拒绝。官方问答未声明多选，仅夹具授权。Web 5 组含目标附件还原，WSL2 严格 clippy、65 项和 19 项资源通过。见[交互验证](../validation/windows-interactions.md)。

2026-12-26 · Windows 11 只读对照两条目标状态，含一条进行中。官方端点四组交互回归通过，设置、暂停、继续、删除后核对列表及目标回读。浏览器 windows-live-status 覆盖已保存线程、外部只读、切换线程和迟到响应。手机操作仍待复验。

### P07 · 绑定 Codex 会话终端与归档操作

#### 状态
COMPLETED

#### 目标
保证每个线程的终端与归档操作始终指向选中的记录。

#### 范围
会话终端复用、项目页终端选择、归档、恢复、确认删除。

#### 排除项
不按目录猜测线程，不删除真实用户数据做测试。

#### 输入
[`src/routes/codex_tasks.rs`](../../src/routes/codex_tasks.rs)、[`src/windows_sessions.rs`](../../src/windows_sessions.rs)、[`web/src/features/TerminalChoices.tsx`](../../web/src/features/TerminalChoices.tsx)、[`web/tests/terminal-entry.mjs`](../../web/tests/terminal-entry.mjs)、[`web/tests/codex-archive.mjs`](../../web/tests/codex-archive.mjs)。

#### 执行要求
验证 Windows CLI 在同一控制服务恢复指定线程的方式。绑定账号、视图、根目录和线程。归档写入前重新确认所属目录和权限。

#### 预期产出
线程归属校验、终端选择与归档回归。

#### 验收标准
- [x] 同目录两个线程不会串接。重复打开同一线程复用一个终端，不占第二名额，绑定终端不出现在普通列表，不创建新线程。
- [x] 一次性测试线程完成归档、恢复及二次确认删除。旧视图、跨账号、未归档目标删除均拒绝。

#### 风险
CLI 可能支持恢复但不支持连接原控制服务。

#### 依赖
P05。

#### 备注
不能证明同线程时拒绝并记录阻塞。

2026-12-26 · 缺少 P05 的真实线程身份，无法验收绑定终端、复用、归档与删除。独立终端由 P19 单独验证。

2026-12-26 · Win11 0.180.0 原生两项、关闭及旧协议两项通过。并发复用同线程，两条同目录任务的 CLI 回放、数量及归档版本逐项核验。命名线程真实归档、恢复和确认删除完成。工作区位于 CODEX_HOME 内的负例在操作前拒绝。WSL2 fmt、严格 clippy、65/65、资源 19 项和整合浏览器 5 组通过。见[线程终端验证](../validation/windows-task-terminal.md)。

### P08 · 绑定 Claude 转录与历史归档

#### 状态
COMPLETED

#### 目标
在正确的 Claude 会话读取历史并管理归档。

#### 范围
CLI 会话标识、转录归属、历史分页、归档快照与恢复。

#### 排除项
不基于目录相同或时间最近推断转录。

#### 输入
[`src/provider_cli.rs`](../../src/provider_cli.rs)、[`src/windows_sessions.rs`](../../src/windows_sessions.rs)、[`src/dedicated.rs`](../../src/dedicated.rs)、[`src/transcript.rs`](../../src/transcript.rs)、[`src/routes/phone.rs`](../../src/routes/phone.rs)、[`src/routes/providers.rs`](../../src/routes/providers.rs)、[`web/src/screens/Terminals.tsx`](../../web/src/screens/Terminals.tsx)。

#### 执行要求
核验当前账号、进程、会话 UUID 与转录文件身份。抽取可复用的专用会话读取逻辑，限定访问 CLI 配置目录的用途。

#### 预期产出
转录定位、历史接口、归档列表及隔离夹具。

#### 验收标准
- [x] 同目录两个 Claude 会话、伪造 ID、文件轮换、分页及绑定缺失均不串记录，无可靠绑定时仍能打开原终端。
- [x] 归档后进程保活且计入容量，离线快照仍可查。恢复不重启进程，二次确认删除只移除 JMux 记录。

#### 风险
Windows CLI 安装方式可能改变配置目录。

#### 依赖
P02。

#### 备注
P09 验证聊天写入，P18 验证镜像记录。

2026-12-26 · 见[历史与归档验证](../validation/windows-claude.md)。Win11 普通账号 Claude Code 2.1.76 + 回环桩核对本机记录结构，ConPTY 合成双会话 claude_binding_contract 及 windows_contract 通过，伪造、跨账号、轮换、分页、归档保活和删除均覆盖。WSL2 64/64、严格 clippy、fmt、5 组浏览器通过。

### P09 · 接通 Claude 对话与交互工具

#### 状态
COMPLETED

#### 目标
点击已绑定的 Claude 会话进入聊天并可切换原终端。

#### 范围
输入、回执、模型与强度、技能、命令、提问、目标及终端切换。

#### 排除项
不对未绑定转录或镜像写入。

#### 输入
[`web/src/screens/DedicatedSession.tsx`](../../web/src/screens/DedicatedSession.tsx)、[`web/src/features/ClaudeQuestion.tsx`](../../web/src/features/ClaudeQuestion.tsx)、[`web/src/features/ClaudeTools.tsx`](../../web/src/features/ClaudeTools.tsx)、[`src/routes/providers.rs`](../../src/routes/providers.rs)、[`web/tests/claude-chat.cjs`](../../web/tests/claude-chat.cjs)、[`web/tests/claude-questions.cjs`](../../web/tests/claude-questions.cjs)、[`web/tests/claude-catalog.mjs`](../../web/tests/claude-catalog.mjs)。

#### 执行要求
复用现有对话组件和独占协议。只有就绪提示及焦点核验通过才发送。按原始事件确认目标与模型切换，无法识别时提供原始终端。

#### 预期产出
聊天入口、控制接口、转录回执及交互夹具。

#### 验收标准
- [x] 中文发送一次，断线及视图切换无重发、无双写。等待回执时保留草稿，聊天与终端互切释放旧连接。
- [x] 模型与强度、技能、编号确认、单题及多题、目标暂停和恢复均核对同会话回执。提示变化停止操作，收起面板不发按键。

#### 风险
ConPTY 重绘可能改变提示识别。

#### 依赖
P08。

#### 备注
真实 CLI 与屏幕夹具分别记录。

2026-12-26 · 见[对话验证](../validation/windows-claude.md)。Windows 11 普通账号 ConPTY + 真实 Claude 2.1.76、2.1.358 与本地模型桩验证中文一次、编号、模型和强度正反例、目标回执。多题为屏幕夹具，未验证模型自主完成。provider_cli 4/4，WSL2 64/64、严格 clippy、fmt、Web 构建和 5 组浏览器通过。附加回归发现配对截图局部重绘及 Claude 强度误依赖 Codex，保留整图逐字节断言并禁用局部光栅化，修正强度判断。gate.cjs --pty、--pty-restart、--pty-restart --systemd 和隔离 --claude-chat 分轮通过。

补充验证时，Linux Claude 2.1.341 在进入临时目录信任页时曾忽略方向键。夹具现在核对当前测试目录、初始拒绝项与最终选中项后才确认。WSL2 release 的 --claude-chat 完整通过，包括收发、拒绝、目标控制。

### P10 · 对齐工作区引用与文件预览

#### 状态
COMPLETED

#### 目标
在新建、对话和目标中查找并预览授权文件。

#### 范围
句柄读取、@ 建议、消息图片、文本、图片、HTML 和 PDF。

#### 排除项
不派发附件或下载票据。

#### 输入
[`src/workspace.rs`](../../src/workspace.rs)、[`src/transcript.rs`](../../src/transcript.rs)、[`src/workspace/windows.rs`](../../src/workspace/windows.rs)、[`src/codex/images.rs`](../../src/codex/images.rs)、[`web/src/features/Suggestions.tsx`](../../web/src/features/Suggestions.tsx)、[`web/src/features/WorkspaceFile.tsx`](../../web/src/features/WorkspaceFile.tsx)、[`web/src/features/RichPreview.tsx`](../../web/src/features/RichPreview.tsx)、[`web/tests/document-preview.mjs`](../../web/tests/document-preview.mjs)。

#### 执行要求
复用引用排序及搜索限制，草稿显示短名，提交还原路径。消息图片按原消息与线程重查。保留 HTML 沙箱及本地 PDF.js，按现有保护目录策略读取。

#### 预期产出
Windows 文件读取接口、引用与预览用例。

#### 验收标准
- [x] 两类 CLI 的中文、空格、同名文件及目录可搜索、引用并正确还原。5 MiB 边界和超限、图片缩放、HTML 禁外联、PDF 翻页通过。
- [x] 跨根、目录替换、多硬链接、伪造消息路径及跨线程图片拒绝，临时链接和日志不含视图凭据。

#### 风险
校验后按路径重开可能读取另一个对象。

#### 依赖
P05、P09。

#### 备注
保留当前线程生成图片的受限来源规则。

2026-12-26 · P09 已完成，仍缺 P05 的线程与视图授权。不能以 Claude 单侧访问替代两类 CLI 文件边界。

2026-12-26 · Windows 11 原生工作区、消息图片和关闭契约共 6 项通过，ConPTY 在原生控制台执行 claude_binding_contract 通过，tests/windows_tasks.py 四组通过。包含两类 CLI 同名文件、5 MiB 边界、目录替换、多硬链接、跨线程与陈旧视图。WSL2 fmt、严格 clippy、65 项、资源 19 项通过。Web 构建和 8 组浏览器通过，windows-files.mjs 加测目标引用、HTML 外联、PDF、缩放与凭据。原生仍有未使用代码和 Vite 大分块告警。

### P11 · 对齐上传和附件派发

#### 状态
COMPLETED

#### 目标
从手机向正确的 Codex 轮次或 Claude 会话添加附件。

#### 范围
原生选择器、私有暂存、派发、回执和清理。

#### 排除项
不放宽上传限制或复用别人的附件。

#### 输入
[`src/uploads.rs`](../../src/uploads.rs)、[`src/codex/actions.rs`](../../src/codex/actions.rs)、[`src/routes/providers.rs`](../../src/routes/providers.rs)、[`web/src/screens/Conversation.tsx`](../../web/src/screens/Conversation.tsx)、[`web/src/screens/DedicatedSession.tsx`](../../web/src/screens/DedicatedSession.tsx)。

#### 执行要求
落实 Windows 私有 ACL 和容量限制，上传开关叠加任务写或终端写权限。未派发立即清理，已派发或未知结果按原有过期策略清理。

#### 预期产出
两条附件链路与限额、清理测试。

#### 验收标准
- [x] 两类 CLI 分别测试图片和普通文件，单次 4 件、每件 10 MiB、JSON 25 MiB、暂存 256 MiB 的边界和超限。
- [x] 撤销、取消、失败和未知结果不重复派发。启动与定时清理验证 24 小时过期，其他会话附件不受影响。

#### 风险
PWA 文件选择器受浏览器实现影响。

#### 依赖
P10。

#### 备注
P21 分别验证浏览器标签页与安装版。

2026-12-26 · P10 的跨根和文件身份约束未验收，上传与附件派发仍关闭。

2026-12-26 · 见[原生附件验证](../validation/windows-parity.md#Windows-附件回归)。Win11 暂存和关闭契约、独立控制台 Claude、官方 Codex 4 轮共 16 组通过，覆盖 ACL、换名拒绝、取消与未知结果、双链路、过期与 256 MiB 限额。浏览器四组含精确 4 件、10 MiB、25 MiB 和多一字节，WSL2 fmt、严格 clippy、65/65、资源 19 项。PWA 真机选择器另由 P21 验证。

### P12 · 对齐下载与手机保存

#### 状态
IN_PROGRESS

#### 目标
从两类会话安全下载原始文件。

#### 范围
下载票据、断点续传、校验下载、APK 的 ZIP 保存与分享。

#### 排除项
不暴露任意本地路径，不引入跨环境挂载。

#### 输入
[`src/main.rs`](../../src/main.rs)、[`src/routes/phone.rs`](../../src/routes/phone.rs)、[`src/routes/providers.rs`](../../src/routes/providers.rs)、[`src/workspace.rs`](../../src/workspace.rs)、[`web/src/features/WorkspaceFile.tsx`](../../web/src/features/WorkspaceFile.tsx)、[`web/tests/document-preview.mjs`](../../web/tests/document-preview.mjs)。

#### 执行要求
复用 5 分钟设备绑定票据、HEAD、单段 Range、UTF-8 文件名与流式读取。显式附加 APK 目录仍需授权。

#### 预期产出
Windows 下载流、票据和移动端保存回归。

#### 验收标准
- [ ] 超过预览上限的文件仍能原样下载。中文名、单段续传、原始摘要、64 MiB 校验与 ZIP 上限、分享支持和取消均有断言。
- [ ] 过期、设备撤销、跨账号、文件替换和越界均失败。手机保存后核对字节，不能只验 HTTP 成功。

#### 风险
浏览器可能改变文件名或阻止保存。

#### 依赖
P10。

#### 备注
使用无敏感内容的合成测试文件。

2026-12-26 · 缺 P10 的安全文件读取及票据校验，未获手机落盘和字节一致性证据。

### P13 · 统一资源、连接与容量展示

#### 状态
COMPLETED

#### 目标
使状态页同时表达资源及终端可用性。

#### 范围
网络速率、资源、容量、CLI 检测、采样时效与页面布局。

#### 排除项
不在本单元配置配额采集。

#### 输入
[`src/routes/status.rs`](../../src/routes/status.rs)、[`src/routes/windows_status.rs`](../../src/routes/windows_status.rs)、[`src/status.rs`](../../src/status.rs)、[`web/src/screens/Status.tsx`](../../web/src/screens/Status.tsx)、[`web/tests/status.mjs`](../../web/tests/status.mjs)。

#### 执行要求
按可用字段分别渲染，去除容量与网络互斥逻辑。补 Windows 网络采样，在 Linux 与 WSL2 保留网络并显示同等容量及 CLI 信息。

#### 预期产出
统一状态响应、展示与采样测试。

#### 验收标准
- [x] 三端同一组数据渲染相同资源顺序、单位、阈值和容量。分别测无 CLI、空闲、2/16、16/16 和计数器重置。
- [x] 首次采样、数据缺失、过期及刷新失败明确显示未知或过期，不虚报零值或可用。

#### 风险
网卡切换可能造成速率跳变。

#### 依赖
P01。

#### 备注
真实系统数值允许不同。

2026-12-26 · 见[原生及浏览器报告](../validation/windows-status.md)。Win11 实际网卡 1/1、接口和容量等 3/3，WSL2 严格 clippy、fmt、64/64，npm ci 和 build 后 node web/tests/status.mjs 与 windows-terminal.mjs 通过。

### P14 · 接入服务配额与采集设置

#### 状态
COMPLETED

#### 目标
在状态页查看两类配额，能主动启停 Claude 采集。

#### 范围
Codex 配额窗口、Claude 采集适配、设置和撤销。

#### 排除项
不默认改写既有 CLI 设置，不上传配额内容。

#### 输入
[`src/status.rs`](../../src/status.rs)、[`src/routes/windows_status.rs`](../../src/routes/windows_status.rs)、[`src/main.rs`](../../src/main.rs)、[`web/src/screens/Status.tsx`](../../web/src/screens/Status.tsx)、[`web/src/screens/Settings.tsx`](../../web/src/screens/Settings.tsx)、[`web/tests/status.mjs`](../../web/tests/status.mjs)。

#### 执行要求
使用受支持的本机数据源。仅在明确启用后配置 Claude 采集，保留既有用户配置和可恢复副本。无安全共存方式时提示原因。

#### 预期产出
配额采样、设置页及配置恢复测试。

#### 验收标准
- [x] Codex 和 Claude 分别覆盖有效、过期、禁用、无授权与来源异常。配额、重置时间和告警与基线一致。
- [x] 首次安装无副作用，启用、重复启用、路径变更、关闭和回退可验证，用户后续修改不被覆盖，采集失败不影响启动。

#### 风险
上游版本、脚本路径及用户自定义状态栏可能冲突。

#### 依赖
P03、P13。

#### 备注
Q3 约定冲突处理。

2026-12-26 · P13 已完成，缺 P03 的可信 Codex 配额来源。保留现有 Claude 设置，不修改日常配置。

2026-12-26 · Windows 11 整合后原生 7 项、官方 App Server 未登录 1 项均通过，覆盖脱敏认证、有效和异常样本、真实 exe 处理合成状态栏输入、BOM 恢复与用户改动保护。WSL2 严格 clippy、65/65、资源 19 项、浏览器 5 组均通过。Claude 首次启动未就绪，登录后自动采集待 P21。见[配额报告](../validation/windows-quota.md)。

2026-12-26 · Windows 11 已从本机近期事件读到有效 Codex 额度窗口。与 Linux 复用解析，缺窗口时再查询控制端及诊断认证类型。原生 5 项、隔离账号 2 组、WSL2 严格 clippy、68 项单测、19 项资源和 12 组浏览器回归通过。详见[额度验证](../validation/windows-quota.md)。手机显示待复验。

### P15 · 恢复通知偏好和完成推送

#### 状态
IN_PROGRESS

#### 目标
用户能选择设备接收本机任务与会话完成提醒。

#### 范围
设置、设备订阅、两种完成事件、后台展示与点击返回。

#### 排除项
不发送正文、历史事件或中断通知。

#### 输入
[`src/push.rs`](../../src/push.rs)、[`src/main.rs`](../../src/main.rs)、[`src/routes/settings.rs`](../../src/routes/settings.rs)、[`web/src/features/Notifications.tsx`](../../web/src/features/Notifications.tsx)、[`web/sw.js`](../../web/sw.js)、[`web/tests/notifications.mjs`](../../web/tests/notifications.mjs)。

#### 执行要求
复用 VAPID、既有端点校验、设备版本和偏好。Windows 监听正确线程及已绑定转录，只处理新完成事件。

#### 预期产出
完成监听、偏好接口与推送生命周期测试。

#### 验收标准
- [ ] 授权、拒绝、暂停、测试、订阅和取消可复现。两种 CLI 各触发一次完成，重复事件、重连和旧转录不重复提醒。
- [ ] 撤销、退出和失效订阅停止投递。分别记录推送端接受、手机后台展示与点击进入正确会话的证据。

#### 风险
网关响应不能证明手机展示。

#### 依赖
P05、P08。

#### 备注
自动化仅用本地桩，实机投递见 P21。

2026-12-26 · P08 已完成，缺 P05 的完成事件及双端去重验证，未申请通知权限或真实投递。

### P16 · 隔离 Windows 终端宿主

#### 状态
COMPLETED

#### 目标
让专用 CLI 生命周期能独立于 HTTP 服务。

#### 范围
独立持有 ConPTY 和 Job 的本机代理、私有 IPC 与进程回收。

#### 排除项
不提前声明重启恢复，不提供远程监听。

#### 输入
[`src/main.rs`](../../src/main.rs)、[`src/cli.rs`](../../src/cli.rs)、[`src/conpty.rs`](../../src/conpty.rs)、[`src/windows_sessions.rs`](../../src/windows_sessions.rs)、[`src/dedicated.rs`](../../src/dedicated.rs)、[`src/ws.rs`](../../src/ws.rs)、[`src/windows_shell_test.rs`](../../src/windows_shell_test.rs)。

#### 执行要求
先用隔离原生夹具证明宿主边界。限定当前用户、实例及会话身份，绑定随机会话标识，避免仅靠 PID。保留独占、限流和有界回放。

#### 预期产出
同一 exe 内部代理入口、IPC 适配及原生进程树测试。

#### 验收标准
- [x] 两个独立树均可中文输入、调整尺寸和高输出回放，关闭 A 不影响 B。仅停止测试 HTTP 宿主后原 CLI PID 存活。
- [x] 跨用户、跨实例、伪造或失效标识均拒绝。代理异常退出、CLI 退出或明确关闭时对应进程树回收，失败启动释放名额。

#### 风险
Job 继承或控制台退出可能连带结束代理。

#### 依赖
P01。

#### 备注
P17 完成接回前保留首版默认策略。

2026-12-26 · 见[宿主验证](../validation/windows-host.md)。Windows 11 26300 普通账号，cargo test --offline --locked --bin jmux windows_sessions::agent 及 JMUX_TEST_AGENT_BINARY 指向非测试 debug exe 均 4/4，含独立 HTTP 进程退出、双树回放、缩放、中文及异常回收。跨用户防护使用受限 Guests SID 令牌与不同 JMux 账号，未使用第二个 Windows 交互登录。

### P17 · 服务重启接回与安装回退

#### 状态
IN_PROGRESS

#### 目标
重启后接回原进程，并明确区分重启、停用和升级。

#### 范围
登记、重建、接管、过期清理、退出确认及安装器联动。

#### 排除项
不承诺系统重启或用户注销后恢复原进程。

#### 输入
[`src/db.rs`](../../src/db.rs)、[`src/windows_data.rs`](../../src/windows_data.rs)、[`src/windows_sessions.rs`](../../src/windows_sessions.rs)、[`src/ws.rs`](../../src/ws.rs)、[`windows/jmux.iss`](../../windows/jmux.iss)、[`windows/package.ps1`](../../windows/package.ps1)、[`web/tests/pty-restart.cjs`](../../web/tests/pty-restart.cjs)、[`tests/terminal_admission.py`](../../tests/terminal_admission.py)。

#### 执行要求
验证归属、进程代次和 IPC 身份后再恢复。刷新 bootId、能力及设备权限，清退旧写入者，保留任务绑定和归档。首版进程内会话升级前明确提示并确认结束。

#### 预期产出
恢复流程、安装回退兼容测试及更新后的退出提示。

#### 验收标准
- [ ] 普通重启与 HTTP 宿主崩溃后独立 Codex、绑定线程和 Claude 均接回原 PID、原会话和回放，输入不重发。16 个名额正确，第 17 个返回 409。
- [ ] 旧设备、陈旧登记和复用 PID 均无法接管。验证取消退出保活、确认全部停止、代理死亡、注销、升级与回退无孤儿、无假活。

#### 风险
首版依赖宿主退出即回收，验收预期需按版本区分。

#### 依赖
P07、P09、P16。

#### 备注
恢复开关只在完整路径可用时声明，见 Q4。

2026-12-26 · P09、P16 已完成，仍缺 P07 的绑定身份、全部停止与双 Windows 安装回退。HTTP 默认保留进程内模式。

### P18 · 明确接入只读镜像

#### 状态
COMPLETED

#### 目标
让用户观察明确接入的 Windows 本机终端。

#### 范围
显式接入与移除、身份校验、镜像列表、类型筛选、只读快照及归档。

#### 排除项
不自动抓取桌面窗口，不模拟 tmux，不接管外部终端。

#### 输入
[`src/realtime.rs`](../../src/realtime.rs)、[`src/ws.rs`](../../src/ws.rs)、[`src/tmux.rs`](../../src/tmux.rs)、[`src/windows_sessions.rs`](../../src/windows_sessions.rs)、[`web/src/features/terminalSources.ts`](../../web/src/features/terminalSources.ts)、[`web/src/features/TerminalChoices.tsx`](../../web/src/features/TerminalChoices.tsx)、[`web/tests/terminals.mjs`](../../web/tests/terminals.mjs)。

#### 执行要求
使用独立的镜像能力，保留 tmuxDiscovery 的原意。给出普通用户可复现的本地接入和撤销步骤，按源身份及代次验证。读者不能抢占或释放写入者。

#### 预期产出
Windows 明确接入路径、只读适配、列表与授权测试。

#### 验收标准
- [x] 未接入源不可见。接入后列表可筛选、查看和刷新，Claude 镜像归档按代次区分。撤销、退出或换代立即停止旧流。
- [x] 直接发送输入、缩放、改名、关闭、审批均被拒绝，源端尺寸和内容无变化。Linux / WSL2 原有 tmux 发现与只读约束通过。

#### 风险
仅复制可写入口或返回空列表无法满足镜像目标。

#### 依赖
P08、P16。

#### 备注
仅对接入源验收，来源边界见 Q5。

2026-12-26 · 见[镜像操作与验证](../validation/windows-mirrors.md)。普通账号 Windows 11，真实镜像命令、双 CLI 合成入口、DACL、只读映射、代次、跨实例、跨账号、撤销、退出与写拒绝均通过。WSL2 64/64、Web 8 组、隔离 tmux gate --mirrors 通过，独立原生 Linux 留至 P21。

### P19 · 统一独立 Codex 卡片自动连接

#### 状态
COMPLETED

#### 目标
在三端从列表点独立 Codex 卡片直接接入。

#### 范围
列表路由、自动连接、冲突、返回及恢复。

#### 排除项
不改变镜像、Claude 默认聊天和任务绑定终端的规则。

#### 输入
[`web/src/screens/Terminals.tsx`](../../web/src/screens/Terminals.tsx)、[`web/src/screens/DedicatedSession.tsx`](../../web/src/screens/DedicatedSession.tsx)、[`web/src/features/terminalSources.ts`](../../web/src/features/terminalSources.ts)、[`web/src/features/Terminal.tsx`](../../web/src/features/Terminal.tsx)、[`web/tests/windows-terminal.mjs`](../../web/tests/windows-terminal.mjs)、[`web/tests/terminal-entry.mjs`](../../web/tests/terminal-entry.mjs)。

#### 执行要求
点卡片与更多操作里的打开终端统一进入专用终端路由。检查普通列表、搜索结果、刷新和返回，不创建额外终端。

#### 预期产出
统一入口与三端浏览器回归。

#### 验收标准
- [x] 三端点击独立 Codex 卡片均只初始化一次并显示已连接，无需再点连接。手动断开后不立即抢回，返回列表无残留写连接。
- [x] 第二设备遇占用显示冲突，不接收终端字节或抢占。缺权限、CLI 退出、设备撤销均有反馈，Claude 与镜像入口回归通过。

#### 风险
误用 provider 条件可能把镜像变成专用连接。

#### 依赖
P01。

#### 备注
这是用户确认的 Linux / WSL2 交互变化，可在 P01 后独立开展。

2026-12-26 · 基于 63aa531，npm ci、npm run build，Web b47a7875…，cargo build --locked --offline 与 python3 web/tests/binary.py target/debug/jmux candidate 通过 19 项。分别执行 node web/tests/{standalone-entry,terminal-entry,windows-terminal,terminals,claude-catalog}.mjs 通过，三端模拟双设备、权限、断开、搜索、刷新、菜单和退出。附加 gate.cjs --pty 在配对页第 312 行遮掩图比较中止，定位到输入框外单像素差异，保留原断言，单列复测。

### P20 · 建立逐页与逐操作对照回归

#### 状态
BLOCKED

#### 目标
用可复现的界面和请求断言证明三种环境的行为一致。

#### 范围
第 1 节八场景、任务详情、审批、目标、归档、文件、通知、目录、断线、错误及权限降级。

#### 排除项
模拟结果不充当原生、实机或部署通过。

#### 输入
[`web/tests/server.mjs`](../../web/tests/server.mjs)、[`web/tests/windows-terminal.mjs`](../../web/tests/windows-terminal.mjs)、[`web/tests/terminals.mjs`](../../web/tests/terminals.mjs)、[`web/tests/projects.mjs`](../../web/tests/projects.mjs)、[`web/tests/launch-projects.mjs`](../../web/tests/launch-projects.mjs)、[`web/tests/task-interactions.mjs`](../../web/tests/task-interactions.mjs)、[`web/tests/status.mjs`](../../web/tests/status.mjs)、[`web/tests/notifications.mjs`](../../web/tests/notifications.mjs)、[`web/tests/terminal-entry.mjs`](../../web/tests/terminal-entry.mjs) 及各单元长期用例。

#### 执行要求
固定字体、时间、数据与能力。基准 390 × 844，补 320 宽、844 × 390 横屏、深浅色和中英文。各场景比较可见控件、焦点、请求、落点和结果，原图保留差异定位。

#### 预期产出
可重复运行的自动化矩阵、脱敏对照索引及差异清单。

#### 验收标准
- [ ] 八场景至少 24 张同条件基准图，三端每个扩展场景均有正例和不可用状态断言。无横向溢出、遮挡、空入口或越权请求。
- [ ] 差异逐项记录预期、实际、依据和责任单元。仅允许第 1 节列明的差异，交互结果不一致或无法解释的差异为零。

#### 风险
仅比较截图可能遗漏事件目标和写入次数。

#### 依赖
P06、P11、P12、P14、P15、P17、P18、P19。

#### 备注
临时截图登记第 8 节，长期仅保留合成夹具及必要基准。

2026-12-26 · 前置 P06、P11、P12、P14、P15、P17 缺失。仅做可独立推进的合成预检，报告 windows-parity-final 有 96 组 288 图，37 项检查通过。缺失入口和未覆盖操作见[阶段报告](../validation/windows-parity.md)。

### P21 · 验收同一候选四环境实机矩阵

#### 状态
BLOCKED

#### 目标
证明真实服务、两种 CLI、设备及版本升级满足对齐目标。

#### 范围
四环境独立报告、普通用户安装与故障演练、手机及双设备、Linux 回归。

#### 排除项
不向生产环境部署，不自动更改 W 台账结论。

#### 输入
第 9 节、[首版 W01–W11](windows-x64.md) 与[原生验收记录](../validation/windows-x64.md)、P20 对照索引。

#### 执行要求
同一源码修订和同一 Web 资源构建各平台，记录 OS、架构、CLI 来源及版本、权限、SHA-256、命令和脱敏结果。双 Windows 用普通用户，原生 Linux 与 WSL2 分列，一台真实手机和独立第二设备经 HTTPS/WSS 配对。

#### 预期产出
拟交付 `docs/validation/windows-parity.md`，含矩阵、失败复现及回退证据。

#### 验收标准
- [ ] 四环境均完成两类 CLI 登录核验、项目操作、任务及聊天、文件落盘、推送展示、中文软键盘、旋转、锁屏断网、撤销、竞争和原进程重连。
- [ ] Windows 10/11 分别通过休眠、注销、崩溃及安装升级退回。Linux / WSL2 验证普通及适用的 systemd 重启、tmux 只读和原功能。缺项不得以其他平台或旧版本代填。

#### 风险
环境或上游能力缺失可能阻塞最终验收。

#### 依赖
P20。

#### 备注
W 首版缺口按原契约单列，P 的重启预期按新契约验证。

2026-12-26 · P20 未完成，另缺 Windows 10、独立原生 Linux 和双设备同版验收。Windows 11 本机 TCP 三项失败。已记录[部分矩阵与失败复现](../validation/windows-parity.md)，未作发布、安装或部署验收。

### R01 · Windows 桌面远程项目只读浏览

- 状态 COMPLETED。依赖 P02、P03、P04。用户于 2026-12-27 追加，独立于 P01–P21。
- 输入为 Windows 桌面已保存的项目与 SSH 连接。先在既有远端 App Server 核验，再实现来源、工作区和会话选择。
- 验收要求包含原生只读查询、未授权与跨工作区拒绝、移动浏览器切换隔离、本地原流程回归。交付接口、界面、配置说明和脱敏记录。
- 范围限显式允许的远程项目。远程写入、终端、文件、主机配置编辑和对外部署均不在本单元范围内。
- Windows 11 核验两个已配置主机、6 个工作区、104 条未归档会话，另 1 项缺少连接。原生测试 5 项、浏览器 7 组及 WSL2 隔离测试 67 项通过。见[验证记录](../validation/windows-remote.md)。未部署，真实手机结果待补。

### R02 · Windows 远程会话控制试用版

- 状态 COMPLETED，依赖 R01、P05、P06。用户于 2026-12-27 追加远程控制试用版，授权实现与隔离测试。
- 按工作区单独开放控制，复用桌面管理的 SSH 目标与运行中的 App Server。显式接入后可发送、追加、停止、处理审批与工具提问。设备、视图、轮次隔离及移动浏览器见[验证记录](../validation/windows-remote-control.md)。
- Windows 11 两套官方 Codex 各 4 个隔离场景通过，移动浏览器模拟 8 组和 WSL2 的 67 项通过。生成单独 Windows x64 试用包。P21 仍缺临时程序的回环 HTTP、真实 SSH 写入和手机验证，未切换已有服务。

### R03 · 本地与远程项目同列表

- 状态 COMPLETED。依赖 R02。用户于 2026-12-27 以截图补充界面要求，取代先选择来源再选择工作区的流程。
- 在一个列表按项目分组，本地使用普通文件夹，远程增加地球角标和桌面主机显示名。展开远程项目才读取会话。复用筛选和会话卡片，本地归档与远程控制分别处理。
- Windows 原生 8 项、浏览器 8 组和 WSL2 67 项回归通过。产出 Windows x64 试用程序和示例预览，详见[项目列表验证](../validation/windows-project-list.md)。P21 的网络和实机缺口继续保留。

### R05 · 状态页展示 Windows 全部盘符

- 状态 COMPLETED，依赖 P13。用户于 2026-12-27 提出，范围与界面标准见[方案](../plans/windows-remote-workspaces.md)。
- 每个盘符独立采样，无介质、无权限或慢盘显示未知。Windows 11 的 windows_disks 两项通过，系统枚举与状态页均为 2 个盘符。windows-disks.mjs 和 status.mjs 通过，已检查 390×844 示例，另有 320×720 和横屏预览。
- 仅验收上述实现与测试，真实手机验证另列 P21。保留 R03 试用版作为回退。

### R04 · 远程对话复用本地时间线和输入布局

- 状态 COMPLETED，依赖 R03。用户于 2026-12-27 提出，范围与界面标准见[方案](../plans/windows-remote-workspaces.md)。
- 授权会话自动接入，复用 TaskHistory、Markdown、软键盘辅助和底部输入区，未授权保留只读。Windows 原生远程投影测试通过，windows-remote、windows-remote-control 浏览器回归通过。复核了 393×852 的只读、对话、运行和审批预览。
- 仅验收上述实现与测试，真实手机验证另列 P21。保留 R03 试用版作为回退。

### R07 · 同步桌面 SQLite 项目与远程运行统计

- 状态 COMPLETED，依赖 R04。用户于 2026-12-27 提出，范围与界面标准见[方案](../plans/windows-remote-workspaces.md)。
- 优先读取桌面 SQLite，按主机合并已授权目录，前台轮询并显示折叠项目的数量、运行和等待标记。确认用户报告的项目只存在于当前 SQLite。两台 Linux 远端的已有连接只读核验共 127 条会话，4 条运行中。Windows 11 SQLite 迁移、项目边界、汇总路由鉴权与撤销测试通过。windows-remote.mjs 覆盖同名、折叠、失联、切换与重试。
- 仅验收上述实现与测试，真实手机验证另列 P21。保留 R03 试用版作为回退。

### R06 · 按目标平台选择盘符、根目录并创建远程会话

- 状态 COMPLETED，依赖 R07。用户于 2026-12-27 提出，范围与界面标准见[方案](../plans/windows-remote-workspaces.md)。
- 本地与远程分开选择，支持盘根、Linux 根目录与远程新建，按目录授权并绑定当前设备。windows-remote-new、windows-workspaces、windows-tasks、windows-terminal、windows-files 浏览器回归通过。Windows 11 原生 16 项及隔离代理 4 个场景通过，WSL2 的 67 项通过。新入口已核对，真实 Windows SSH 主机尚未验证。详见[验证记录](../validation/windows-remote-workspaces.md)。
- 仅验收上述实现与测试，真实手机验证另列 P21。保留 R03 试用版作为回退。

### R08 · 远程任务复用本地对话与操作

- 状态 COMPLETED，依赖 R06。用户于 2026-12-27 提出，范围与界面标准见[方案](../plans/windows-remote-workspaces.md)。
- 已授权远程会话复用本地会话页、模型与强度、目标、附件、命令、文件、审批及时间线。Windows 11 原生 21 项、隔离 App Server 四场景、浏览器十组和 WSL2 67 项通过。见[验证记录](../validation/windows-remote-workspaces.md#r08-远程对话)。独立远程 Shell、跨目录文件与归档未开放，真实手机和独立远端写入未验。
- 仅验收上述实现与测试，真实手机验证另列 P21。保留 R03 试用版作为回退。

### R09 · 会话工作区逐级返回和切换盘符

- 状态 COMPLETED，依赖 R08。用户于 2026-12-27 提出，范围与界面标准见[方案](../plans/windows-remote-workspaces.md)。
- Windows 会话的路径上箭头可逐级到盘符页，支持已授权跨盘预览和引用，保持会话原目录及 Linux 操作不变。见[验证记录](../validation/windows-remote-workspaces.md#r09-会话工作区盘符)。本地 Codex、Claude 及远程 Windows 浏览器模拟通过，真实远端 Windows 和配对手机操作仍待复核。
- 仅验收上述实现与测试，真实手机验证另列 P21。保留 R08 试用版作为回退。

### R10 · 隐藏空项目并合并展示远程归档

- 状态 COMPLETED，依赖 R09。用户于 2026-12-27 提出，范围与界面标准见[方案](../plans/windows-remote-workspaces.md)。
- 按当前标签和筛选结果展示至少有一条会话的项目，保留目录选择，远程归档只读且按账号和工作区隔离。详见[复验记录](../validation/windows-remote-workspaces.md#r10-空项目和远程归档)。原 P21 实机矩阵仍待补齐。
- 仅验收上述实现与测试，真实手机验证另列 P21。保留 R09 试用版作为回退。

### R11 · 远程会话按需分页加载历史

- 状态 COMPLETED，依赖 R10。用户于 2026-12-27 提出，交互与边界见[方案](../plans/windows-remote-workspaces.md)。
- 远程可写、只读与归档先读取最新一页，点「更早消息」才请求上一页，保留阅读位置和已加载内容。旧服务继续显示已有的最近一页。归档保持只读，历史分页不触发会话恢复。
- 以[复验记录](../validation/windows-remote-workspaces.md#r11-远程历史分页)的协议、界面和原生程序验证为准。真实手机操作另列 P21，未据此通过整体验收。

### R12 · 本地与远程子智能体复用主会话控制

- 状态 COMPLETED，依赖 R11。用户于 2026-12-27 提出，交互与边界见[方案](../plans/windows-remote-workspaces.md)。
- 从父会话进入完整子会话，沿用原平台的发送、追加、停止、审批和工具，独立绑定草稿及轮次。不单凭 UUID 接入，按账号和工作区逐级校验，不能将子任务写入转给父会话。
- 以[复验记录](../validation/windows-remote-workspaces.md#r12-子智能体详情)的协议、界面和原生程序验证为准。真实手机操作另列 P21，未据此通过整体验收。

### R13 · 修复远程会话工具图片

- 状态 COMPLETED，依赖 R12。用户于 2026-12-27 要求修复并部署，详见[方案](../plans/windows-remote-workspaces.md)。
- 远端只按当前线程的图片工具条目读取对应图片，复核账号、目录、标识和类型。Windows 到 Linux 的 6 张原图比对通过，普通文件仍无私有目录访问权。见[验证记录](../validation/windows-remote-workspaces.md#r13-远程会话工具图片)。
- 已按授权切换原手机试用，保留 R12 备份和到期时间，真实手机渲染另列 P21。

### R14 · 修复同主机已授权目录中的工具图片

- 状态 COMPLETED，依赖 R13。用户于 2026-12-27 补充手机截图，详见[方案](../plans/windows-remote-workspaces.md)。
- 核对仅由已绑定会话提供的图片路径，拒绝跨主机、无权限和撤销后的读取。复验两张实际图片的 HTTP 路由、摘要与浏览器解码，并回归原工作区及 R13 图片。见[验证记录](../validation/windows-remote-workspaces.md#r14-同主机已授权目录中的工具图片)。
- 已切换原试用实例，未扩大授权范围，真实手机操作仍按 P21 单列。

## 5. 当前执行指针

- 追加单元 R01、R02、R03、R05、R04、R07、R06、R08、R09、R10、R11、R12、R13、R14 已完成。手机实测和原 P 阶段的缺口仍按原条件分别验收。

- 当前单元 **P12**，状态 `IN_PROGRESS`。见第 4 节备注与第 9 节。
- 首次执行记录 `git status --short --branch`、`git worktree list`、本地及远端基线。当前工作区包含大量首版已修改及未跟踪文件，单独检出 f1897fb 会缺少实现。优先从已有首版可追溯提交建立后续工作区。尚无该提交时，先在隔离副本核验必要源码和差异，保留来源清单，不把原改动计入 P 提交。若无法安全分离，记录具体路径和恢复条件，继续独立验证。
- W01 的 Windows 10 缺口不阻止 P01 或独立开发，仍约束最终交接。P01 后优先验证 P03，P02、P13、P16 和 P19 可独立推进，检查第 3 节依赖后再调整顺序。遇阻回填第 4 节备注及第 9 节证据。
- 执行分支（Execution Branch）为 `feature/windows-parity`，独立工作树 `../jmux-parity`。原分支 `feature/windows-x64@f1897fb`，已 fetch，dev 与 origin/dev 均为 ee19475。
- 受保护基线文件（Protected Baseline Files）包括原工作区 [39 个文件及摘要](../validation/windows-parity-source.sha256)、android/ 全部及原台账。仅首版隔离副本 7078030 作为本地对照，不计入 P 提交。隔离工作树初始无其他改动。

## 6. 决策日志

| 日期 | 决策 | 依据 | 影响 |
| --- | --- | --- | --- |
| 2026-12-26 | 单独建 P 台账，原 W 状态和首版验收预期保留 | 用户要求按对照结论规划，首版明确排除高级功能 | 单实例后续扩展不占用多实例阶段 |
| 2026-12-26 | Windows 仅对明确接入的本机终端提供只读镜像，保留 Linux tmux 发现 | 用户确认 | P18 不承诺任意外部终端发现 |
| 2026-12-26 | 默认保留单根，允许显式配置多个本地工作区 | 用户确认 | P02、P10–P12 按授权根验收 |
| 2026-12-26 | 三端点独立 Codex 终端卡片统一自动连接，保留独占和冲突提示 | 用户确认 | P19 同步改变 Linux 与 WSL2 的既有交互 |
| 2026-12-26 | 默认沿用首版双 Windows 验收，另列 Linux 与 WSL2，采用同版实测 | 既有双系统要求及本次对齐范围 | P20 模拟与 P21 实机独立记录 |
| 2026-12-26 | Q1–Q5 采用下表建议作为规划假设，未确认的上游可用性由原生测试决定 | 避免将设计选项记成已实现事实 | 执行时记录实际选择及偏差，不能据此跳过验收 |
| 2026-12-26 | 用户授权连续执行 P01–P21，逐阶段测试、本地提交，受阻转到依赖满足的单元 | 保护原现场，按第 5 节采用独立副本，优先 Win11，Q1–Q5 按默认执行 | 不合并、推送、发布、部署或改防火墙 |
| 2026-12-26 | 用户授权并行，P02、P13、P16 在独立临时副本验证，P03 优先原生探测 | P01 已通过 | 主工作树按阶段串行集成及提交 |
| 2026-12-26 | 用户追加授权升级本机 Windows Codex、Claude 后重测 P03 | 保持独立版 Codex 与现有 npm Claude 安装方式，不中断运行中的桌面会话 | P03、P09 分别核验 |
| 2026-12-26 | 用户授权清理旧 Windows 客户端和 CLI | 仅移除核实的非运行旧版文件，保留用户数据和正在运行的桌面包 | 官方 CLI 0.180.0 与 Claude Code 2.1.358 由 doctor 回读 |
| 2026-12-26 | Q2 用同用户本地控制套接字，Q4 暂留内部代理，Q5 用本机命令显式接入 | P03 升级复验、P16 和 P18 原生证据 | 测试用独立 App Server 不等同于既有实例，P17 前不开放恢复 |
| 2026-12-26 | Q3 沿用原设置优先的建议 | P14 被 P03 阻塞 | 未写入用户状态栏或配额设置 |
| 2026-12-26 | 用户授权实施 Windows Codex 守护进程启动 | 当前用户 Windows Terminal 启动，默认套接字复测成功 | 保持运行，未启用远程控制或变更 Desktop |
| 2026-12-27 | 用户要求先验证 ChatGPT 远程项目，若可行则先选本地或远程再选工作区 | 两个既有 SSH 连接均已实测可读 | 仅 R01 例外允许查询已授权项目的远程 App Server，沿用原执行授权，保留既有未提交改动 |
| 2026-12-27 | 用户要求在支持远程控制时做一个试用版 | 仅 R02 允许对另行授权的 SSH 工作区接入控制 | 隔离会话验证，提供本地压缩包，不自动部署、授权或操作真实任务 |
| 2026-12-27 | 用户要求项目名旁区分本地与远程 | R03 取消来源分段和下拉选择 | 保留原有授权、启动、任务与控制边界 |
| 2026-12-27 | R10 · 隐藏空项目并合并展示远程归档 | 按实机反馈调整 | 按当前标签和筛选结果展示至少有一条会话的项目，保留目录选择，远程归档只读且按账号和工作区隔离 |
| 2026-12-27 | R11 · 远程会话按需分页加载历史 | 按用户反馈调整 | 远程可写、只读与归档先读取最新一页，点「更早消息」才请求上一页，保留阅读位置和已加载内容 |
| 2026-12-27 | R12 · 本地与远程子智能体复用主会话控制 | 按用户反馈调整 | 从父会话进入完整子会话，沿用原平台的发送、追加、停止、审批和工具，独立绑定草稿及轮次 |
| 2026-12-27 | R13 · 修复远程会话工具图片 | 用户要求修改并部署 | 仅对当前线程已记录的图片工具开放专用读取，不扩展普通目录访问范围 |
| 2026-12-27 | R14 · 同主机工具图片 | 根据第二次实机反馈补齐 | 允许读取当前会话目录以外、同主机已授权根内的工具图片。普通目录与文件访问保持不变 |
| 2026-12-27 | R09 · 会话工作区逐级返回和切换盘符 | 按实机反馈调整 | Windows 会话的路径上箭头可逐级到盘符页，支持已授权跨盘预览和引用，保持会话原目录及 Linux 操作不变 |
| 2026-12-27 | R08 · 远程任务复用本地对话与操作 | 按实机反馈调整 | 已授权远程会话复用本地会话页、模型与强度、目标、附件、命令、文件、审批及时间线 |
| 2026-12-27 | 授权手机试用至北京时间 22:00，本次忽略共享锁直接验证 | 7 个已连接项目的浏览和控制、两台 Linux 的 /、本机固定盘及原本地范围 | 沿用配对，临时回环规则、独立代理与进程授权到期撤销，不更改正式部署 |
| 2026-12-27 | R06 · 按目标平台选择盘符、根目录并创建远程会话 | 按实机反馈调整 | 本地与远程分开选择，支持盘根、Linux 根目录与远程新建，按目录授权并绑定当前设备 |
| 2026-12-27 | R07 · 同步桌面 SQLite 项目与远程运行统计 | 按实机反馈调整 | 优先读取桌面 SQLite，按主机合并已授权目录，前台轮询并显示折叠项目的数量、运行和等待标记 |
| 2026-12-27 | R04 · 远程对话复用本地时间线和输入布局 | 按实机反馈调整 | 授权会话自动接入，复用 TaskHistory、Markdown、软键盘辅助和底部输入区，未授权保留只读 |
| 2026-12-27 | R05 · 状态页展示 Windows 全部盘符 | 按实机反馈调整 | 每个盘符独立采样，无介质、无权限或慢盘显示未知 |

## 7. 待决问题

| 编号 | 问题 | 选项 | 推荐默认值 | Blocking | 影响 | 负责人 | 状态 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Q1 | 如何表达附加工作区 | 环境变量 JSON 数组 / 独立配置文件 | 保留 `JMUX_WORKSPACE_HOME`，拟增 `JMUX_WORKSPACE_ROOTS` 数组，仅显式配置时生效 | NO | P02 配置兼容 | 执行者 | OPEN |
| Q2 | 如何选择 Windows Codex 控制通道 | 现有本机共享端点 / 官方支持的其他同实例传输 | 优先探测现有共享端点，用已知线程和事件证明归属 | NO | P03、P07 可行性 | 执行者 | OPEN |
| Q3 | Claude 已有自定义状态栏如何处理 | 可逆共存 / 保留原设置并提示手动接入 | 仅明确启用后尝试可逆共存，无法安全共存时保留原设置并提示 | NO | P14 用户配置 | 执行者 | OPEN |
| Q4 | 如何区分重启和主动停用 | 重启保活并单设全部停止 / 每次退出询问 | 服务重启保活，全部停止与升级展示受影响会话并确认，注销回收 | NO | P16、P17 退出行为 | 执行者 | OPEN |
| Q5 | 只读源如何显式接入 | 本机启动时注册 / 已授权来源主动注册 | 先用明确的本机启动命令登记独立只读源，提供移除步骤 | NO | P18 来源识别 | 执行者 | OPEN |

无 `Blocking: YES` 业务决策。NO 项按建议推进并回填决定。缺少主机、上游能力或验证授权属于执行条件，受影响单元须记录 `BLOCKED` 和恢复方式。

## 8. 临时验证产物

| 路径或资源 | 创建单元 | 用途 | 清理动作 | 状态 |
| --- | --- | --- | --- | --- |
| WSL2 与 Windows 临时目录下的 jmux-r01-01a2b136 | R01 | 隔离构建和只读验证 | 已清理临时副本、进程及记录 | CLEANED |
| WSL2 和 Windows 临时目录下的 jmux-r02-01a2b136 | R02 | 原生编译、隔离代理及页面回归 | 已清理测试目录和进程，试用压缩包与示例预览作为用户交付物保留 | CLEANED |
| WSL2 与 Windows 临时目录下的 jmux-r03-01a2b136 | R03 | 独立构建和移动预览 | 已删除测试副本，保留试用包与示例预览 | CLEANED |
| R04–R07 独立构建和移动验证 | R06 | 合成预览、Windows x64 试用和候选程序 | 试用程序和合成预览保留在本地 target 下，隔离副本随 R08 清理 | CLEANED |
| 2026-12-27 15:31 新版手机试用，沿用 JMux-Phone-01a2b136 和 jmux-win-01a2b136 | P21 | 试用 PID 48948，回环 TCP 17443，动态规则监护 23556，代理监护 572464，正常退出监护 49612，空闲复核 53324 | 北京时间 22:00 自动撤销网络入口，保留原配对和回退程序。HTTPS 与本机启动标识、资源一致，未登录拒绝通过，15:58 正常切换 R08，原监护和入口已退 | CLEANED |
| 2026-12-27 15:58 R08 临时试用，沿用 JMux-Phone-01a2b136 和 jmux-win-01a2b136 | P21 | 试用 PID 54628，回环 TCP 17443。动态规则监护 49160，代理监护 602140，正常退出监护 33824，空闲复核 52464 | 北京时间 22:00 撤销 HTTPS 和动态规则并请求正常退出。保留原配对和备份。16:40 已按授权切换 R09，旧实例和该轮监护已退出 | CLEANED |
| R08 独立副本与测试环境 | R08 | 临时目录内构建、隔离代理与浏览器测试 | 删除构建副本、试验日志、代理配置副本，保留本地 R08 程序、摘要和合成截图 | CLEANED |
| R09 Windows 手机试用，沿用 JMux-Phone-01a2b136 和 jmux-win-01a2b136 | P21 | 16:40:22 试用进程 23532，回环 TCP 17443。退出监护 36896，空闲复核 25940。16:49:38 起入口监护 656728 | 16:50 尚待管理员确认，随后恢复并补验 HTTPS 与资源一致。17:38 按授权正常关闭指定专用终端并切换 R10，保留配对、已保存历史和回退程序 | CLEANED |
| R10 Windows 手机试用，沿用 JMux-Phone-01a2b136 和 jmux-win-01a2b136 | P21 | 17:38:47 试用进程 31036，回环 TCP 17443。退出监护 47800，空闲复核 49200。17:40:25 入口监护 700973，17:41:19 动态规则监护 31996 | 入口和单端口规则均已核验。19:17 按授权关闭 18:32 打开的专用终端并正常切换 R12，旧进程及监护已退出 | CLEANED |
| R12 Windows 手机试用，沿用 JMux-Phone-01a2b136 和 jmux-win-01a2b136 | P21 | 19:17:41 试用进程 44848，回环 TCP 17443。退出监护 31244、动态规则监护 3208，19:18:01 入口监护 830073 | 入口和资源一致，保留原配对与授权。19:59 正常切换 R13，旧监护已退。共享桌面及其控制服务继续运行 | CLEANED |
| R13 Windows 手机试用，沿用 JMux-Phone-01a2b136 和 jmux-win-01a2b136 | P21 | 19:59:09 试用进程 28964、正常退出监护 45148，动态规则监护 22308，19:59:13 入口监护 857386 | 20:38 正常切换 R14，旧服务与监护已退。保留原配对与备份 | CLEANED |
| R13 独立验证目录 JMux-R13-9R27xFei 和 WSL2 副本 | R13 | 隔离构建、代理、只读核对 | 清理测试输入、临时源码和构建中间文件，程序及摘要保留在本地 target | CLEANED |
| R14 Windows 手机试用，沿用 JMux-Phone-01a2b136 和 jmux-win-01a2b136 | P21 | 20:38:54 试用进程 50028、正常退出监护 10404，动态规则监护 28824，20:38:57 入口监护 883842 | 双端 127.0.0.1 TCP 17443，北京时间 22:00 到期撤销网络入口并请求正常退出，保留原配对和备份 | ACTIVE |
| R14 独立验证目录 JMux-R14-LYXmA0qB 和 WSL2 副本 | R14 | 隔离构建、代理、实际图片路由及浏览器复验 | 清理测试输入、图片、临时源码和构建中间文件，程序及摘要保留在本地 target | CLEANED |
| 临时目录 JMux-R10-xC0ePPVi 及 WSL2 独立副本 | R10 | 原生构建、隔离代理与只读检查 | 移除测试副本与构建中间文件，程序、摘要和合成截图保留在本地 target | CLEANED |
| 临时目录 独立 R11 验证副本 | R11 | 共用原生构建目录 JMux-R11-EnqNDyjm 和隔离 WSL2 源码 | 程序、摘要和合成截图保留在本地 target。原生中间文件已清理，桌面启动辅助进程占用空目录，随桌面退出释放 | ACTIVE |
| 临时目录 独立 R12 验证副本 | R12 | 共用原生构建目录 JMux-R11-EnqNDyjm 和隔离 WSL2 源码 | 程序、摘要和合成截图保留在本地 target。原生中间文件已清理，桌面启动辅助进程占用空目录，随桌面退出释放 | ACTIVE |
| Windows 临时目录 JMux-R09-18a1L4Bf 与 WSL2 独立副本 | R09 | 构建、隔离代理与移动端回归 | 移除副本、脚本和测试数据，交付程序、校验及合成截图保留在 target 下 | CLEANED |
| `/tmp/jmux-parity-01a2b136`、Windows `%LOCALAPPDATA%\Temp\jmux-parity-01a2b136` | P01 | 台账辅助脚本、日志、原生构建与隔离测试 | 已停止测试进程并确认两个目录移除 | CLEANED |
| 临时目录 jmux-p02-01a2b136、jmux-parity-p13-01a2b136（/tmp 与 Windows %LOCALAPPDATA%\Temp 下） | P02、P13 | 并行测试 | 各自清除后复核 | CLEANED |
| Windows %LOCALAPPDATA%\Temp\jmux-p16-01a2b136 | P16 | 并行验证 | 无存活进程，已删除副本 | CLEANED |
| /tmp 与 Windows %LOCALAPPDATA%\Temp 下的 jmux-p08-01a2b136 | P08 | 并行隔离测试 | 已清理并复核 | CLEANED |
| `/tmp/jmux-parity-p19-01a2b136` | P19 | 并行隔离测试 | 已确认删除 | CLEANED |
| Windows %USERPROFILE%\.jmux-p03-01a2b136 | P03 | 普通 CLI 自动共享探测 | 仅停止该隔离目录的测试进程并删除 | CLEANED |
| `/tmp/jmux-parity-comparison-01a2b136` | P20 前置检查 | 合成数据对照 | 清理构建副本 | CLEANED |
| /tmp 与 Windows %LOCALAPPDATA%\Temp 下的 jmux-p09-01a2b136 | P09 | 聊天验证 | 清理并复核 | CLEANED |
| /tmp 与 Windows %LOCALAPPDATA%\Temp 下的 jmux-p18-01a2b136 | P18 | 镜像验证 | 已清理并复核 | CLEANED |
| /tmp/jmux-parity-compare-40-01a2b136、/tmp/jmux-parity-final-01a2b136 | P20 前置检查 | 像素归因与复验 | 已清理，合成报告保留在本地可视化目录 | CLEANED |
| Windows `%LOCALAPPDATA%\Temp\jmux-control-01a2b136-live` | P03 | 原生守护进程连接测试 | 测试目录及临时输出已删除，线程已卸载 | CLEANED |
| `/tmp/jmux-parity-live2` 与 Windows `%LOCALAPPDATA%\Temp\jmux-parity-live2` | P03 | 原生和跨阶段测试及日志 | 完成后删除本轮副本 | ACTIVE |
| /tmp 与 Windows 临时目录中的 jmux-p04-01a2b136、jmux-parity-p14-01a2b136 和 /tmp/jmux-p04-browser-01a2b136 | P04、P14 | 同步验证 | 均已复查清理 | CLEANED |
| /tmp 与 Windows 临时目录下 jmux-p06-01a2b136、jmux-p07-01a2b136，另有 /tmp/jmux-p10-browser-01a2b136 | P06、P07、P10 | 独立实现与验证 | 三处均已复核清理 | CLEANED |
| /tmp 与 Windows 临时目录下 jmux-p15-01a2b136 | P15 | 本地推送桩 | 复测后清理 | ACTIVE |
| /tmp、Windows 临时目录及 ~/.cache 中的 jmux-p12-01a2b136，/tmp 和 Windows 临时目录的 jmux-p17-01a2b136 | P12、P17 | 原生和浏览器验证 | 待独立复核 | ACTIVE |
| /tmp 和 Windows 临时目录下 jmux-p05-01a2b136、/tmp/jmux-p05-browser-01a2b136 | P05 | 独立回归 | 浏览器和原生副本均已清理 | CLEANED |
| /tmp 和 Windows 临时目录的 jmux-p03-accounts-01a2b136、jmux-owner-01a2b136 | P03 | 账号与端点验证 | 已移除并复查 | CLEANED |

仅用 `ACTIVE`、`CLEANED`。登记一次性脚本、测试账号目录、数据库、临时代理、IPC、证书、浏览器资料、截图和安装副本。写明归属、清理方法及复查结果，禁止记录凭据。长期单测、可复用合成夹具、脱敏报告随对应单元交付。首版产物仍由 W 台账管理，不删除既有用户材料。

## 9. 交接与发布检查清单

### 交接状态

PENDING

全部单元通过、首版验收缺口有独立结论且满足交接条件、临时项无 ACTIVE、交付材料复核完成后才可改为 `READY_FOR_HANDOFF`。每个单元结束时追加实际证据、配置变化及回退影响。

### 部署与发布步骤

- [ ] 确认基线、版本、变更日志、候选摘要和 Web 修订一致。先按第 2 节构建 Web，再在各环境执行 `cargo build --release --locked`，以 `python3 web/tests/binary.py target/release/jmux candidate` 检查 Linux，Windows 原生 Python 指向对应 jmux.exe，按开发文档复核隔离副本与资源。
- [ ] 更新 windows/package.ps1 和 windows/jmux.iss 所需兼容逻辑，双 Windows 普通账号验证安装、快捷方式、升级取消和确认、卸载保留数据、重装及回退。维持 Linux 四架构制品与现有 CI。
- [ ] 先隔离验证，核对旧页面、旧资源、Service Worker 更新、HTTPS/WSS 和代理下载行为。发布、部署均另行授权，禁止自动替换现有服务。

### 配置与环境变化

- R01 增加 `jmux codex-remote list` 和 `JMUX_CODEX_REMOTE_WORKSPACES`。默认关闭，按项目配置，已配对的所有者设备只读。无需迁移数据库。移除开关并重启可撤销，见[启用步骤](../DEVELOPMENT.md#windows-桌面远程项目)。
- R02 增加 `JMUX_CODEX_REMOTE_CONTROL`，默认关闭，仅与 R01 交集生效。沿用任务、审批及全局只读开关，不迁移数据库，移除远程控制授权并重启即可退回浏览。
- R03 不新增配置。主机显示名仅用于展示，沿用原工作区授权和数据格式，可换回 R02。
- R10 · 按当前标签和筛选结果展示至少有一条会话的项目，保留目录选择，远程归档只读且按账号和工作区隔离。回退时保留原授权和数据库。
- R11 · 远程可写、只读与归档先读取最新一页，点「更早消息」才请求上一页，保留阅读位置和已加载内容。旧服务继续显示已有的最近一页。归档保持只读，历史分页不触发会话恢复。回退 R10 程序和内嵌 Web，无数据迁移。
- R12 · 从父会话进入完整子会话，沿用原平台的发送、追加、停止、审批和工具，独立绑定草稿及轮次。不单凭 UUID 接入，按账号和工作区逐级校验，不能将子任务写入转给父会话。回退 R11 程序和内嵌 Web，无数据迁移。
- R13 · Windows 试用程序和摘要位于本地 target/x86_64-pc-windows-msvc/remote-control-R13。无需额外配置或数据迁移。回退时使用 R12 备份，保留原授权期限。
- R14 · 试用程序和摘要位于本地 target/x86_64-pc-windows-msvc/remote-control-R14。无需数据迁移，回退时使用 R13 备份并保留原授权期限。
- R09 · Windows 会话的路径上箭头可逐级到盘符页，支持已授权跨盘预览和引用，保持会话原目录及 Linux 操作不变。回退时保留原授权和数据库。
- R08 · 已授权远程会话复用本地会话页、模型与强度、目标、附件、命令、文件、审批及时间线。回退时保留原授权和数据库。
- R06 · 本地与远程分开选择，支持盘根、Linux 根目录与远程新建，按目录授权并绑定当前设备。回退时保留原授权和数据库。
- R07 · 优先读取桌面 SQLite，按主机合并已授权目录，前台轮询并显示折叠项目的数量、运行和等待标记。回退时保留原授权和数据库。
- R04 · 授权会话自动接入，复用 TaskHistory、Markdown、软键盘辅助和底部输入区，未授权保留只读。回退时保留原授权和数据库。
- R05 · 每个盘符独立采样，无介质、无权限或慢盘显示未知。回退时保留原授权和数据库。

- [ ] 保留 `JMUX_DATA_DIR`、`JMUX_ENV_FILE`、`DATABASE_PATH`、`JMUX_CLI_PATH`、`CODEX_HOME`、`CLAUDE_CONFIG_DIR` 和 Windows 默认私有目录。记录 Q1 最终配置名、格式、无效根处理及删除配置的降级行为。`JMUX_APK_ROOTS` 仅按显式授权处理。
- [ ] 核对 `JMUX_READ_ONLY` 优先、`JMUX_TERMINAL_WRITE`、`JMUX_TASK_WRITE`、`JMUX_APPROVAL`、`JMUX_UPLOAD`、`JMUX_PREFERENCES`，保持未授权能力关闭。`JMUX_SESSION_WRITE` 不得借此启用。补充控制端点、代理 IPC、镜像注册、采集和推送诊断。
- [ ] 记录 Windows 用户 ACL、代理协议升级策略、CLI 最低已验版本、Claude 采集变更与撤销步骤。禁止自动申请通知权限、放开公网监听或改系统防护。

### 数据库与数据迁移

- [ ] 复核 src/db.rs 的 app_config、设备、归档、通知偏好、VAPID 及订阅数据。盘点代理归属、根身份、线程与转录绑定是否需持久化。建账时未确定新增表或迁移，执行时记录实际 schema、兼容版本和回滚顺序。
- [ ] 首版 Windows 活跃终端仅在进程内，升级前列出并确认结束。旧记录不能证明进程存活。不得从同名目录回填归属、导入私人历史或复制 CLI 凭据。
- [ ] 以停写一致性备份演练空库、旧库、重复升级及退回，核对 SQLite 完整性、配对、归档、偏好、订阅及跨账号隔离。若无迁移也须记录实测依据。

### 验证与清理汇总

下表仅记录 P 的最终候选。每格补结果、对应报告章节和证据日期。原生环境、模拟协议、浏览器、真机和部署分列，未执行保持待验。

| 验收组 | Windows 10 22H2 x64 | Windows 11 x64 | 原生 Linux | WSL2 |
| --- | --- | --- | --- | --- |
| 候选、安装或启动、嵌入资源、配对与撤销 | 待验 | 待验 | 待验 | 待验 |
| 工作区、项目、模型、任务、历史、审批和目标 | 待验 | 待验 | 待验 | 待验 |
| Claude 聊天、转录、归档、提问与工具 | 待验 | 待验 | 待验 | 待验 |
| 引用、预览、上传、下载落盘及边界 | 待验 | 待验 | 待验 | 待验 |
| 资源、配额、通知、后台展示与点击 | 待验 | 待验 | 待验 | 待验 |
| 只读镜像、独占、断线、重启接回、升级回退 | 待验 | 待验 | 待验 | 待验 |
| 真实手机、PWA、键盘、锁屏、第二设备、权限降级 | 待验 | 待验 | 待验 | 待验 |

- [ ] 记录自动化命令及版本。以 `JMUX_TEST_BIN` 指向候选，分别执行 `node web/tests/gate.cjs` 的 `--pty`、`--pty-restart`、`--pty-restart --systemd`、`--shared`、`--claude-chat` 适用用例，另跑 `python3 tests/terminal_admission.py` 及 P20 矩阵。保留首次失败与复测原因。
- [ ] 核对 W 的遗留项、P21 报告、未跟踪文件与敏感内容。停止测试实例及代理，回收进程、端口、任务和临时规则，核对第 8 节全部关闭。

- P01 · 新增能力版本及字段，保留旧版解析。无迁移，回退须匹配 Web。

- P02 · Q1 采用 JMUX_WORKSPACE_ROOTS JSON 数组与 --workspace-roots，移除或 [] 后重启回到单根。无迁移。

- P13 · 增加 Windows 网络、Linux 容量与 CLI 检测，未知及过期按字段展示。无新增配置与迁移。

- P16 · 新增同一 exe 内部代理及私有管道。P17 前保留进程内默认策略，无配置或数据迁移。

- P19 · 独立 Codex 专用卡片直接尝试一次独占连接，手动断开不抢回。回退匹配 Web 即可。

- P03 早期记录（已解除） · 既有 Windows 控制通道未获验证，保持任务接口关闭，不设置公网监听，不改变原 CLI。

- P08 · claudeHistory 需可靠绑定，归档复用 app_config 快照，不保存对话正文，无新配置与迁移。

- P09 · Claude 聊天需终端授权与有效转录，新增识别官方 npm 原生入口和 Windows 独立版路径。无数据迁移，目标标记不跨会话。

- P18 · Q5 本机 mirror start/list/remove，JMUX_MIRROR_READ=1 显式开启，默认关闭。app_config 仅登记元数据，无新增表。回退先撤销。

- 本轮 8 个单元完成，13 个阻塞。WSL2 release 内嵌资源 19 项、Rust 64/64、6 组 gate 通过。Windows 11 原生常规测试除 3 项回环 TCP 外通过。Windows 端独立程序回环超时，防火墙未变更。已通过、未验证与回退条件分别见[阶段报告](../validation/windows-parity.md)。
- 首版工作树保护清单已复核 39/39，原暂存区为空。无新增数据库表。P03 已验证默认守护进程，P04、P05 按账号、工作区及开关开放任务控制。

- P03 · 官方代理连接已有本机套接字，新增 codexTransport 诊断，无配置或迁移。

- P04 · 实例所有者按授权根读项目与历史，支持离线独立终端。历史凭据移入请求头，旧接口兼容，无迁移。

- P05 · JMUX_TASK_WRITE=1 允许轮次控制，新建另需终端写。只读优先。空白线程未索引前凭本次创建证明，进程重启即失效，无持久化变更。

- P14 · 仅实例所有者可读取配额，Claude 采集显式启用。切换目录或回退前停用，保留自定义状态栏。

- P10 · 只允许当前工作目录内的预览，额外保护私有配置目录，独立 download 标志在 Windows 等待 P12，无迁移。

- P06 · JMUX_APPROVAL 仅授权原始请求，助手问题和目标按任务写控制。回退关闭对应开关，无数据迁移。

- P07 · 同一官方控制端点按 UUID 复用，计入 16 个名额。归档恢复与删除需要当前目录及版本，拒绝风险目录删除，失败不重发。

- P05 · 修正首发时间基准，不放宽比较、不重发请求，无迁移。

- P11 · JMUX_UPLOAD 与 CLI 写权限叠加。Windows Claude 一次性清单，未交换 60 秒回收，已派发或结果未知保留 24 小时。回退先禁上传。

- P05 · 修复 Windows 任务订阅，沿用原有任务读写权限，未放开共享窗格。无需迁移。

- P04 复验跨进程运行状态。外部运行只读，控制端授权范围不变。无迁移，回退使用匹配的程序及 Web。

- P06 恢复已保存线程的目标详情与编辑，区分目标进度和轮次状态。无迁移，回退使用匹配的程序及 Web。

- P14 按 Linux 规则读取本机 Codex 额度，未改登录与采集配置。无迁移，回退使用匹配的程序及 Web。

- P05 · 电脑端需连接相同的本地守护进程才能由手机接续。补充测试和说明，无配置变更与迁移。

- P03 · 桌面共享需从本机命令启动，不新增常驻服务或公网端口。退出测试窗口后从原图标启动即可回退。无持久配置和数据迁移。

- P03 · Windows 交互式启动默认优先共享。设置 JMUX_CODEX_DESKTOP=0 并重启可退回原启动方式。已有服务或在用会话保留，无数据迁移。

### 发布后检查与回退计划

- [ ] 获准上线后核对健康响应、版本、配对、旧连接失效、控制通道、任务归属、下载、配额、推送与原进程接回。发现越权、错误目标、重复写入或孤儿进程时立即停用相关能力并记录影响范围。
- [ ] 退回前冻结新建、列出活跃终端并获确认，停止不兼容代理，恢复匹配的程序、Web、配置与必要的数据库备份，撤销新增采集配置。复查设备撤销状态，避免旧备份恢复已失效授权。首版程序不能接回新版代理会话。

## 10. 变更日志

| 版本 | 日期 | 变更 |
| --- | --- | --- |
| v0.1 | 2026-12-26 | 按三端对照结果及三项用户决定建立 P01–P21，保留 W01–W11 与现有验证历史。 |
| v0.2 | 2026-12-26 | 完成隔离与 39 项摘要核对，记录执行授权。 |
| v0.3 | 2026-12-26 | P01 COMPLETED，新增能力版本及字段，保留旧版解析。无迁移，回退须匹配 Web。 |
| v0.4 | 2026-12-26 | P02 COMPLETED，Q1 采用 JMUX_WORKSPACE_ROOTS JSON 数组与 --workspace-roots，移除或 [] 后重启回到单根。无迁移。 |
| v0.5 | 2026-12-26 | P13 COMPLETED，增加 Windows 网络、Linux 容量与 CLI 检测，未知及过期按字段展示。无新增配置与迁移。 |
| v0.6 | 2026-12-26 | P16 COMPLETED，新增同一 exe 内部代理及私有管道。P17 前保留进程内默认策略，无配置或数据迁移。 |
| v0.7 | 2026-12-26 | P19 COMPLETED，独立 Codex 专用卡片直接尝试一次独占连接，手动断开不抢回。回退匹配 Web 即可。 |
| v0.8 | 2026-12-26 | P03 BLOCKED，既有 Windows 控制通道未获验证，保持任务接口关闭，不设置公网监听，不改变原 CLI。 |
| v0.9 | 2026-12-26 | P08 COMPLETED，claudeHistory 需可靠绑定，归档复用 app_config 快照，不保存对话正文，无新配置与迁移。 |
| v0.10 | 2026-12-26 | P09 COMPLETED，Claude 聊天需终端授权与有效转录，新增识别官方 npm 原生入口和 Windows 独立版路径。无数据迁移，目标标记不跨会话。 |
| v0.11 | 2026-12-26 | P18 COMPLETED，Q5 本机 mirror start/list/remove，JMUX_MIRROR_READ=1 显式开启，默认关闭。app_config 仅登记元数据，无新增表。回退先撤销。 |
| v0.12 | 2026-12-26 | 补测 P01 的仅控制服务场景，修复任务入口误禁用。 |
| v0.13 | 2026-12-26 | P09 复测加强临时工作区的信任选项断言，修正上轮版本号重复。 |
| v0.14 | 2026-12-26 | 升级并复查 Windows 两种 CLI，登记 P03 既有端点阻塞、依赖影响和 P20、P21 部分证据。保留 PENDING。 |
| v0.15 | 2026-12-26 | 更新 Windows 原生守护进程的启动、跨连接实测与剩余验收范围。 |
| v0.16 | 2026-12-26 | P03 COMPLETED，官方代理连接已有本机套接字，新增 codexTransport 诊断，无配置或迁移。 |
| v0.17 | 2026-12-26 | P04 COMPLETED，实例所有者按授权根读项目与历史，支持离线独立终端。历史凭据移入请求头，旧接口兼容，无迁移。 |
| v0.18 | 2026-12-26 | P05 COMPLETED，JMUX_TASK_WRITE=1 允许轮次控制，新建另需终端写。只读优先。空白线程未索引前凭本次创建证明，进程重启即失效，无持久化变更。 |
| v0.19 | 2026-12-26 | P14 COMPLETED，仅实例所有者可读取配额，Claude 采集显式启用。切换目录或回退前停用，保留自定义状态栏。 |
| v0.20 | 2026-12-26 | P10 COMPLETED，只允许当前工作目录内的预览，额外保护私有配置目录，独立 download 标志在 Windows 等待 P12，无迁移。 |
| v0.21 | 2026-12-26 | P06 COMPLETED，JMUX_APPROVAL 仅授权原始请求，助手问题和目标按任务写控制。回退关闭对应开关，无数据迁移。 |
| v0.22 | 2026-12-26 | P07 COMPLETED，同一官方控制端点按 UUID 复用，计入 16 个名额。归档恢复与删除需要当前目录及版本，拒绝风险目录删除，失败不重发。 |
| v0.23 | 2026-12-26 | P05 COMPLETED，修正首发时间基准，不放宽比较、不重发请求，无迁移。 |
| v0.24 | 2026-12-26 | P11 COMPLETED，JMUX_UPLOAD 与 CLI 写权限叠加。Windows Claude 一次性清单，未交换 60 秒回收，已派发或结果未知保留 24 小时。回退先禁上传。 |
| v0.24.1 | 2026-12-26 | P05 复验修正 Windows 实时任务订阅和历史快照竞争。 |
| v0.24.2 | 2026-12-26 | P04 复验跨进程运行状态。外部运行只读，控制端授权范围不变。 |
| v0.24.3 | 2026-12-26 | P06 恢复已保存线程的目标详情与编辑，区分目标进度和轮次状态。 |
| v0.24.4 | 2026-12-26 | P14 按 Linux 规则读取本机 Codex 额度，未改登录与采集配置。 |
| v0.24.5 | 2026-12-26 | P05 补验电脑官方 CLI 发起、JMux 后加入的在途轮次和待处理请求。 |
| v0.24.6 | 2026-12-26 | P03 接入 Windows 桌面版共享启动方式，已运行的私有桌面实例维持原权限。 |
| v0.24.7 | 2026-12-27 | P03 复验改为沿用 jmux start，自动优先共享，不能共享时沿用普通桌面。 |
| v0.24.8 | 2026-12-27 | 追加 R01 并完成桌面远程项目核验和本地、远程工作区选择，单独授权只读，未切换试用程序。 |
| v0.24.9 | 2026-12-27 | R02 完成 Windows 远程控制试用版。官方代理与本地模型隔离验证通过，实际远程写入和手机接续未验。 |
| v0.24.10 | 2026-12-27 | R03 完成本地与远程项目同列表，统一筛选及状态标记。保留原手机入口，未部署。 |
| R05-验收 | 2026-12-27 | 状态页展示 Windows 全部盘符。Windows 11 的 windows_disks 两项通过，系统枚举与状态页均为 2 个盘符。windows-disks.mjs 和 status.mjs 通过，已检查 390×844 示例，另有 320×720 和横屏预览。 |
| R04-验收 | 2026-12-27 | 远程对话复用本地时间线和输入布局。Windows 原生远程投影测试通过，windows-remote、windows-remote-control 浏览器回归通过。复核了 393×852 的只读、对话、运行和审批预览。 |
| R07-验收 | 2026-12-27 | 同步桌面 SQLite 项目与远程运行统计。确认用户报告的项目只存在于当前 SQLite。两台 Linux 远端的已有连接只读核验共 127 条会话，4 条运行中。Windows 11 SQLite 迁移、项目边界、汇总路由鉴权与撤销测试通过。windows-remote.mjs 覆盖同名、折叠、失联、切换与重试。 |
| R06-验收 | 2026-12-27 | 按目标平台选择盘符、根目录并创建远程会话。windows-remote-new、windows-workspaces、windows-tasks、windows-terminal、windows-files 浏览器回归通过。Windows 11 原生 16 项及隔离代理 4 个场景通过，WSL2 的 67 项通过。新入口已核对，真实 Windows SSH 主机尚未验证。详见[验证记录](../validation/windows-remote-workspaces.md)。 |
| R08-验收 | 2026-12-27 | 远程任务复用本地对话与操作。Windows 11 原生 21 项、隔离 App Server 四场景、浏览器十组和 WSL2 67 项通过。见[验证记录](../validation/windows-remote-workspaces.md#r08-远程对话)。独立远程 Shell、跨目录文件与归档未开放，真实手机和独立远端写入未验。 |
| R09-验收 | 2026-12-27 | 会话工作区逐级返回和切换盘符。见[验证记录](../validation/windows-remote-workspaces.md#r09-会话工作区盘符)。本地 Codex、Claude 及远程 Windows 浏览器模拟通过，真实远端 Windows 和配对手机操作仍待复核。 |
| R10-验收 | 2026-12-27 | 隐藏空项目并合并展示远程归档。详见[复验记录](../validation/windows-remote-workspaces.md#r10-空项目和远程归档)。原 P21 实机矩阵仍待补齐。 |
| R10-复测 | 2026-12-27 | [桌面退出后只读复连](../validation/windows-desktop-share.md#桌面退出后只读复连)通过。原独立 App Server 和手机入口保持在线，主任务与子任务继续运行。真实手机写入未验，P21 仍为 BLOCKED。 |
| R11-验收 | 2026-12-27 | 远程会话按需分页加载历史。见[验证记录](../validation/windows-remote-workspaces.md#r11-远程历史分页)。原 P21 实机矩阵仍待补齐。 |
| R12-验收 | 2026-12-27 | 本地与远程子智能体复用主会话控制。见[验证记录](../validation/windows-remote-workspaces.md#r12-子智能体详情)。原 P21 实机矩阵仍待补齐。 |
| R12-复测 | 2026-12-27 | [桌面重开](../validation/windows-desktop-share.md#普通图标重开与共享入口复测)后用户确认同一会话恢复。R12 试用版已切换，真实手机子任务操作仍待核对。 |
| R13-验收 | 2026-12-27 | [远程工具图片](../validation/windows-remote-workspaces.md#r13-远程会话工具图片)实源 6 张核验通过，已切换原试用实例。手机渲染未验。 |
| R14-验收 | 2026-12-27 | [同主机已授权目录中的工具图片](../validation/windows-remote-workspaces.md#r14-同主机已授权目录中的工具图片)实源及浏览器复验通过，已切换原试用实例。手机渲染未验。 |
