# Windows 对齐阶段验证记录

2026-12-26 · [P 台账](../tasks/windows-parity.md) · 交接 PENDING

本页保留按时间分轮的证据，当前各项状态见台账汇总。未修改防火墙，未安装或部署 JMux。

## 电脑端任务的同轮接续

Windows 11、官方 CLI 0.180.0，2026-12-26。两次运行 `python -X utf8 tests/windows_tasks.py`，每轮通过三项同轮接续及原有四组权限。模型使用回环桩。外部 TUI 用 `--remote unix://` 创建第一轮，JMux 在轮次进行中才连接，通过已配对的测试设备和实际 HTTP 路由写入，电脑端进程保持存活。未使用真实手机或用户任务。

| 加入时的状态 | 核对结果 |
| --- | --- |
| 执行中 | 订阅真实 Axum WebSocket 路由。追问后仍为原轮次，中断后收到同一 ID 的事件，错轮写入和过期追问均返回 409，未创建专用终端。 |
| 等待提问 | 先由独立连接读到 waitingOnUserInput，加入后回答，回环桩只收到一次匹配选项，原轮次完成。 |
| 等待审批 | 加入前已处于 waitingOnApproval，原请求可选接受和取消。按返回选项取消后原轮次中断，重复操作被拒绝。未同意执行命令。 |

首轮探测发现退出前需要释放事件订阅，补发请求期间的快照 GET 可能返回 409，按界面行为重读一次，写请求不重试。初次用未提供的拒绝选项得到 400，改按实际可选的取消操作核验中断。WSL2 独立副本格式、严格 Clippy、67 项单测及 windows-tasks、prompts、stream、windows-live-status 浏览器回归通过。

本机 Codex Desktop 26.1218.6710.0 的内置 App Server 与 CLI 守护进程分离，未发现可连接内置实例的官方本机端点。守护进程只能读到其历史，无法确认正在执行的轮次或回应原请求。未开启远程控制，未重启桌面客户端。

## 运行条件和版本

- 隔离工作树基线为 `7078030`。[来源摘要](windows-parity-source.sha256) 记录首版副本 39 项，未带入原工作树的 Android 文件。早期对照源码基于 `248d7cc` 加 P03 工作树，`2840801` 只调整回归测试与台账。
- 早期对照 Web 修订为 `6c4eefe10518ad33324d941fb2890b961a69ae85969cde83ab321963797fded4`。WSL2 Rust 1.99.1、Node 24.22.1，Windows 11 x64 26300 普通用户 MSVC 1.97.0。两端构建档位不同，不能据此签署同版交付。
- WSL2 release SHA-256 为 `f88267094768ba334bc662cba89b96bbb1abf667fa51b02e06a5ccd28abb463c`。Windows debug SHA-256 为 `bd1037533a7a53ad61f113b1f07f96fabb6dd6bf4947854beb48c425197fa06a`。Windows 测试副本已清理。
- 经授权通过签名有效的 OpenAI Windows 安装器安装 Codex 0.180.0，并将 npm Claude Code 2.1.76 更新到 2.1.358。移除旧 0.130.0-alpha.5、0.167.0-alpha.4.1 的非运行 CLI 与旧辅助程序。复查新进程命令解析和隔离配置 `jmux.exe doctor`，两者都识别为 exe，分别报告目标版本。桌面应用的运行进程未中断。

## Windows 11 与 P03 的实际边界

| 检查 | 结果 |
| --- | --- |
| 升级前 | 原独立路径的 CLI 仅接受 ws/wss 远程终端。临时 App Server 可以通过官方代理读写隔离夹具。 |
| 升级后首次探测 | `codex app-server daemon version` 连接默认 app-server-control.sock 返回系统错误 10050。独立普通 TUI 在隔离 CODEX_HOME 中生成真实线程并收到本地模型桩响应，未生成可接入的默认控制套接字。隔离目录的 `codex app-server daemon start` 明确报告 Windows 启动器限制子进程生存期，系统错误 5。未停止用户桌面、启动常驻服务或变更系统防护。 |
| 显式共享的隔离正例 | 运行 `python -X utf8 tests/windows_control.py`。在临时私有目录启动官方 `app-server --listen unix://`，外部官方 TUI 用 `--remote unix://` 创建并完成首轮，随后 JMux Windows 适配器通过官方代理初始化、读取模型、匹配已加载线程、核对首轮、订阅同一线程的新轮次 ID、重连并再次回读。只连接本地 Responses 桩。初测空线程尚未生成 rollout，后改用外部 TUI 已完成的首轮。 |
| 反例与缺口 | 缺端点、错误对象类型、额外 ACL、超时及不支持的方法错误映射通过。没有第二个真实登录账号证明不同所有者隔离。单独启动的测试服务只作验证，不能证明既有实例共享。当轮 P03 保持 BLOCKED。 |

### 当前用户守护进程复测

2026-12-26，Windows 11 普通用户。经授权在日常 Windows 账号启动 Codex 守护进程。从 WSL 直接调 PowerShell 仍报错误 5。改在该用户的 Windows Terminal 新窗口中执行下列官方命令，启动窗口退出后从独立进程反复复核。

```powershell
codex app-server daemon start
codex app-server daemon version
```

状态为 `running`，后端 `pid`，CLI、托管程序及 App Server 均为 `0.180.0`。默认控制套接字已存在，目录归当前用户。未修改桌面客户端、开机启动设置或防火墙。

在临时源码副本中对现有 Windows 适配器追加两个原生测试，执行 `cargo test --locked --offline --bin jmux` 并分别按以下名称过滤。没有向模型发送请求内容或读取私人对话正文。

- `local_daemon_readonly` 在临时线程测试前后分别运行，单轮两次独立握手。每次 `model/list` 返回 36 项，`thread/loaded/list` 在前后均为 0。
- `shared_ephemeral_readonly` 在同一守护进程创建临时空线程，通过两个新连接分别核对加载列表和 `thread/read` 的线程标识。2/2 成功，没有启动轮次，未生成历史文件路径。测试副本已清理，守护进程继续运行。

### 已运行守护进程与外部轮次

2026-12-26，Windows 11 普通账号再次确认 `codex app-server daemon version` 为 running，官方独立 CLI 和守护进程均为 0.180.0。使用此前启动且仍在运行的默认端点。没有另起 App Server，也没有接管 Desktop 内置实例。

- 独立探针客户端先通过官方代理建立本机连接，使用随机提供方名称，仅指向临时回环 Responses 桩。在本轮专用目录创建合成线程，发出合成首轮并等待完成。临时无历史线程不支持 resume，首次返回缺少 rollout。改用具有已完成首轮的可回收线程，核验提供方与线程标识后才继续。
- JMux 通过另一个连接读到相同线程并订阅。外部客户端触发第二轮，JMux 收到同一线程与轮次的开始、完成通知。断开后重新连接，按第二轮 ID 和 completed 状态验证。首次重连断言错用第一轮索引，修正后完整复测通过，回环桩确实收到了两次请求。两次测试均仅对本次新建且标识、目录、提供方匹配的线程执行归档及删除，随后确认无法再读取。未使用日常提示词或在线模型。
- 常规回归可执行 `python -X utf8 tests/windows_control.py`。该脚本使用隔离 HOME、独立官方 TUI 和回环桩。通过 `cargo test --offline --locked --bin jmux -- codex::windows_control windows_contract same_thread_distinct_accounts` 检查 ACL、不同所有者、超时、版本和不同账号的事件隔离。Windows 端用系统所有者文件、附加 Guests 限制 SID 的令牌验证实际拒绝，用不同 JMux 账号、相同设备标识和线程测试视图隔离。未创建额外 Windows 登录账号。

## 后续项目、历史与任务写入

Windows 11 用独立官方 App Server 与临时回环模型桩运行 `tests/windows_history.py`，覆盖 44 项历史、活动线程和控制进程重启后的分页及原线程恢复。一次复测误用终止进程遗留的套接字判断就绪，修正测试私有目录中的旧文件清理后连续两轮通过。

`tests/windows_tasks.py` 的四组原生测试覆盖全局只读和任务、终端开关。空白线程未被官方索引时，JMux 只保留本进程创建的最多 512 项归属记录，重启后未落盘的空白线程可能不可见。带提示任务使用八项合成技能和真实模型目录，核对已保存线程继续、重复操作、追问、中断与撤销。模型响应由本地桩生成。WSL2 严格 clippy、65 项测试、19 项嵌入资源和 11 组浏览器测试通过。

## Windows 附件回归

Windows 11 普通账号执行 private_staging，验证文件与目录 ACL、派发前拒绝改名、256 MiB 总量及多一字节拒绝、24 小时过期与其他会话保留。默认启动的定时器立即执行清理，此后每小时调用同一清理入口。测试采用回拨临时文件修改时间并直接调用清理入口。

原生独立控制台中的 Claude 夹具核对四件上传、第五件拒绝、跨会话拒绝、主动取消立即删除、清单单次交换和文件内容。官方 Codex 0.180.0 在临时工作区恢复历史线程，回读图片和三个普通附件的清单。整合过程中有一轮本机模型桩连接重置、带提示新建返回 OUTCOME_UNKNOWN，未自动重发，后续在新建临时环境中复验。Chromium 合成文件覆盖 10 MiB 单件、25 MiB 请求、边界多一字节、断线、未确认和双击。未验证实体手机的选择器。

## 早期自动化回归

- Windows 原生 `cargo build --locked --offline --bin jmux` 与原生测试程序构建通过，仍有未使用和不可达代码等告警。67 项中排除 3 项 TCP 后，在独立控制台串行执行其余常规测试退出 0。另行运行真实网卡及显式 CLI 夹具。独立配置 `python -X utf8 tests/windows_setup.py target/debug/jmux.exe` 通过。
- Windows 三个 TCP 测试 `repeated_socket_release`、`device_revocation_cancels_both_sockets`、`websocket_upgrades_fail_closed` 复测仍失败，出现 10060 超时及握手异常。独立 exe 的 `web/tests/binary.py` 也遇到回环连接超时。进程内 Upgrade 正例不能替代该结果。没有将故障归因为未经核实的防火墙规则。
- WSL2 执行 Web 的 `npm ci --no-audit --no-fund`、`npm run build`，Vite 提示大分块。Rust 的 `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked --bin jmux`、`cargo build --release --locked --offline` 和 `python3 web/tests/binary.py target/release/jmux candidate` 通过。中途一次 Unix 套接字释放断言失败，未改断言，后续两次均为 64/64。内嵌资源 19 项及负例通过。
- `JMUX_TEST_BIN` 指向 WSL2 release，`node web/tests/gate.cjs` 的 `--pty`、`--pty-restart`、`--pty-restart --systemd`、`--shared`、`--claude-chat`、`--mirrors` 分别通过。后面三组使用隔离网络和本机桩，测试账号在独立挂载命名空间内映射到空目录。另测 `python3 tests/terminal_admission.py`。共享测试首次误带额外网卡，去除后部分调试轮次在第三条流式回复超时，最终 release 原断言通过。Claude 的工作区确认首次因输入过早退出，夹具现核对临时目录和选中项后再确认。无 CLI 的共享任务入口曾误禁用，修正后启用 `JMUX_LAUNCH_TEST=1` 复测通过。
- 分阶段证据见[Claude](windows-claude.md)、[状态](windows-status.md)、[独立宿主](windows-host.md)、[只读镜像](windows-mirrors.md)。用户会话未接入测试。

## 界面对照与交接缺口

独立合成报告目录 `windows-parity-final` 含 index.html、matrix.json、compare.mjs、README.md 和 288 张图。3 个尺寸、2 种语言、2 种主题、8 个场景共 96 组。37 项行为检查通过，28 组三端截图逐像素一致，含 P19 的 24 组。未报横向溢出、底栏或输入区遮挡。少量圆角边缘波动、环境名和路径差异见索引。该次 Windows 截图尚缺任务、文件、配额和通知等入口。禁止将预检当作 P20 全量通过。

| 环境 | 本轮覆盖 | 仍缺 |
| --- | --- | --- |
| Windows 11 | 原生控制台、CLI、ConPTY、路径、档案、网卡、镜像和隔离协议 | 第二个 Windows 登录账号隔离、本机 TCP、真实账号与设备、休眠注销、安装回退、服务接回 |
| Windows 10 22H2 | 无主机 | 全量 |
| 原生 Linux | 无独立主机 | 全量 |
| WSL2 | 构建、单测、虚拟 Passkey、共享控制、真实 tmux、PTY、Claude 及本地 HTTPS/WSS | 同版真机、登录和交付验收 |

ADB 枚举到一台授权设备，未执行真实手机、第二设备、公网代理或推送验收。首版 W 台账的双 Windows 交接条件保持不变。P21 尚无可交付的四环境候选。
