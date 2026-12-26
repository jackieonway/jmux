# Windows x64 单实例验收记录

2026-12-26。基线 `ee19475`，台账初始化 `f1897fb`，功能分支 `feature/windows-x64`，以下覆盖工作区未提交实现。未达到交付条件。本报告按[任务台账](../tasks/windows-x64.md)逐项区分真实系统、进程内测试、浏览器模拟与设备验收。

## 环境和候选

- Windows 10 22H2 x64 无可用测试主机或虚拟机，以下整列待验。
- Windows 11 家庭版 26H2 x64，26300.10251，普通权限。MSVC 14.51.36231、SDK 10.0.26100.0、Rust 1.97.0、Node 24.22.1、Python 3.14.2。使用本地隔离目录和离线 Cargo 缓存，编译目标 x86_64-pc-windows-msvc。CLI 版本探测使用独立测试目录。
- WSL2 Ubuntu，Linux 6.18.58.1，Node 24.22.1。最终 Web 修订 `6a3f1e56d6e4e19780722da23c33df8ba130f9295772f5361cb6dc9b853f6b04`。Windows 安装包用数字签名核验通过的 Inno Setup 6.7.3 编译。构建与测试命令见[开发文档](../DEVELOPMENT.md)。
- 手机为小米 15（24129PN74C，Android 17，系统浏览器），用户手动扫码并完成真实 Passkey 绑定。第二设备为同一台 Windows 11 上的独立 Chrome 测试配置，通过虚拟 WebAuthn 验证器注册独立凭据。未使用第二台实体手机。

| 本地候选文件 | SHA-256 |
| --- | --- |
| `target/windows-x64/qa/jmux.exe`，最终 B | `6abffa320eaa78a87ae938638d7c2eee2695b7f65f68f1aa10095435043ddde8` |
| `target/windows-x64/qa/JMux-1.0.0-B-x64.exe`，最终四菜单安装包 | `2f5d59633755c1adba89cf52d02fa56b50d09a4d7d0e8a64e8a666aa74228f4e` |
| `target/windows-x64/qa/JMux-1.0.0-A-x64.exe`，初始安装包 | `277738ec22a7205cfa97003b4a91d8310339d01110e98cc4d6a3f521e16458c1` |
| `target/windows-x64/qa/previous-B.exe`，四菜单修订前的升级演练包 | `1dc289eb124fb4da0f9c3871d67427412d3cef2f0d4cba60ab26fd27f3b8470a` |
| `target/release/jmux`，Linux | `426492a4f5b216e945de93825ea2b4c2cd9c8389761e9d68bf2c1dc62aea33e1` |

两个 B 包均显示 1.0.0-B，用文件名和摘要区分。A 的 exe 摘要为 `5de2685acdc3c6c7afbb31ed157523668bc75e9bb5ddb09d796f12f725e57fed`，早期 B 的 exe 摘要为 `12fcb8c43598fe843b66c8d0402e6a4e406eaae1e3b5e7afebdde7b94d899e68`。前两版使用 Web 修订 `7bfab00cc6bb8807c0317485edfa023eca357fdbb304158fd4c35abfbdc06def`。候选未签名，仅用于验证，未发布。

## 复验结果

| 项目 | Windows 10 22H2 | Windows 11 |
| --- | --- | --- |
| W01 构建、资源 | 未验证 | 最终 B 原生 52/52 通过，MSVC Release、独立副本 /health、19 项资源、404 与平台隔离通过。需本机回环权限 |
| W02 CLI | 未验证 | 原生 Codex 0.130.0-alpha.5、npm Claude 2.1.76 和参数环境夹具通过。真实反向安装组合及日常账号对照仍缺 |
| W03 ConPTY | 未验证 | 真实 CLI 中文、Ctrl+C、重连与双树回收已测。Codex Tab 与缩放重绘有反馈。Claude Tab 未观察到独立画面变化，夹具已验证原始字节 |
| W04 工作区 | 未验证 | 原生边界、联接、替换、手动路径和分页通过。HTTPS 实测 account 仍限根，四个盘符或越界输入返回 400 |
| W05 会话 | 未验证 | 16 个终端、拒绝第 17 个、并行预留、同 PID 接回、224 KiB 回放、跨账号单测、崩溃回收通过 |
| W06 HTTP | 未验证 | 测试 CLI 通过真实 HTTPS 发起创建，重复 operationId 返回原 ID，未支持 kind 返回 400，容量满返回 409、PTY_LIMIT_REACHED、16/16 |
| W07 WebSocket | 未验证 | 三个原 TCP 失败用例均已通过。真实 WSS 竞争、撤销、接管、改名、结束和进程内滞留输入丢弃通过 |
| W08 前端 | 未验证 | 最终 B 在小米手机显示终端、Codex、状态、设置。Codex 页新建已连接，同时两个 CLI 存活时该页只列出一个 Codex。状态页四个进度条、两种 CLI 和 2/16 容量正确，369 CSS 像素宽度无横向溢出 |
| W09 配置 | 未验证 | 真实 HTTPS、扫码、两设备重启保留、重复配置、私有 ACL、端口和错误诊断通过。使用普通账号下的隔离目录，未新建系统账号 |
| W10 安装 | 未验证 | 隔离目录安装、快捷方式、运行时拦截、取消退出、确认、A 升早期 B、卸载、重装、回退 A、A 升最终 B 和最终卸载通过 |
| W11 实机 | 未验证 | 手机中文、键盘、飞行模式、锁屏唤醒、设备竞争、故障重启和高输出已测。未执行 Windows 系统注销、主机休眠及全套最终 B 单版本重放 |

## Windows 11 验证过程

1. **回环故障**。首轮 49/52 通过，独立 exe 在 127.0.0.1 监听但连接超时。Windows Filtering Platform 在本轮测试端口记录 5 次入站 classifyDrop，命中过滤器 69706，Windows 防火墙 Query User，层 ALE_AUTH_RECV_ACCEPT_V4。经用户授权，只为隔离目录内四个 JMux 程序路径添加源、目标均为 127.0.0.1 的临时 TCP 入站允许。未更改默认防护、其他程序规则或原有服务。通过 `cargo test --locked --bin jmux --no-run` 构建，复制到固定路径再由普通用户的原生控制台完整运行 52 项，退出 0。独立 exe 校验指定 `JMUX_TEST_EXE_DIR`，初始 A、早期 B 和最终 B 都通过。Windows 编译仍有未使用和不可达代码警告。
2. **隔离代理**。本地自签 HTTPS 在手机上因证书不受信任而终止，未安装 CA。按用户指定，使用 WSL 现有 FRP 的同类 my- 子域配置和独立临时进程，不修改现有代理。入口 HTTP 重定向至 HTTPS，代理沿用 X-Forwarded-Proto=https。Windows 应用仅监听回环。doctor --check-proxy 确认同一 bootId 和两个 Upgrade 未登录时返回 401。两端登录后的实际 WSS 单独验证。此轮反向代理位于 WSL，JMux、CLI、ConPTY 和工作区全部在原生 Windows。
3. **真实手机和 CLI**。A 包通过快捷方式启动。用户扫描 JMux 生成的二维码并绑定，确认中文输入和软键盘。Codex 在飞行模式和锁屏后接回原 PID 11176，原标记可见，Tab 和 Ctrl+C 均改变画面。手机接管 Claude 前后通过另一设备回放核对原输入。Windows QA 试图抢占时收到 SESSION_BUSY_OR_GONE，接收终端字节为 0。手机撤销已接入的 Windows QA 设备后，电脑失去登录，手机可重新连接。关闭 Claude 后 Codex 仍可接入。真实程序使用独立测试配置、非敏感工作区和本地测试环境，没有向在线模型发送指令。没有确认日常账号的登录态。
4. **升级和故障**。A 运行时启动升级，安装器退出 1 且 exe 摘要不变。Ctrl+C 清单同时列出两种 CLI，取消后 PID 11176 和 38076 保持。确认后服务退出 0。在停止状态制作 SQLite 一致性副本，核对配置和配对公钥集合。A 升早期 B 后数据库 quick_check 为 ok，两个登录设备保留、旧终端数 0。早期 B 两个真实 CLI 均接收手机中文，再模拟仅宿主异常退出，所跟踪子进程剩余 0，重启后无失效会话。
5. **高输出与安装回退**。早期 B 使用 Node 夹具建立 16 个真实 ConPTY，手机在超过回放上限的中文及 ANSI 输出后看到末尾标记。连续两次 Tab 间断开重连，回显序号为 1 和 2，没有第 3 次回显。确认停服后，卸载、重装早期 B、退回 A，配置、两个设备公钥集合和数据库检查均保持。最终 A 升新版 B，手机重新加载资源后通过四菜单实测，两个真实 CLI 均可创建并自动连接，撤销第二个测试凭据后只剩手机。功能验证跨版本，未把前版的演练记作新版已全量通过。
6. **清理**。已停止测试实例，卸载本轮安装并确认注册项、快捷方式、程序均不存在。临时 FRP 域名恢复 404，现有预览和隧道继续运行。已移除 ADB 临时端口。首次自动删除规则后复查仍有 4 条，随后按授权逐条核对名称、路径、地址和方向并删除，复查 0 条。已清理 Windows 临时目录和测试数据库。手机密码管理器可能留有测试域名的通行密钥，服务端测试数据库已删除。

## Linux 与浏览器回归

- Web 使用 `npm ci --no-audit --no-fund` 和 `npm run build`，TypeScript 与构建通过。执行 `node web/tests/windows-terminal.mjs` 与 `node web/tests/launch-projects.mjs`。覆盖缺一个 CLI、完整中文路径、权限提醒、双击、504 后查列表、刷新、旋转、断线接回、撤销和旧协议页面。模拟使用本地服务和 Playwright，未连接真实设备。
- 在仓库根运行 `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked --bin jmux`、`cargo build --release --locked` 和 `python3 web/tests/binary.py target/release/jmux candidate`。全部通过，61 项 Rust 单测、19 项资源及负例。
- 设置 `JMUX_TEST_BIN="$PWD/target/release/jmux"`，依次运行 `node web/tests/gate.cjs` 的 `--pty`、`--pty-restart`、`--pty-restart --systemd`、`--shared`、`--claude-chat`，另运行 `python3 tests/terminal_admission.py`。最终 W11 候选五组 gate、项目展示及终端准入全部通过。配对页两次截图偶发不等，旧页面复测也遇到该问题。共享用例曾超时，复跑通过。未放宽断言。
- 共享和 Claude 测试使用无外网路由的单独网络和挂载命名空间，使用临时账号目录和本地模型桩。映射 root 后默认账号目录 /root 不可浏览，测试命名空间内绑定临时 passwd 指向空目录。Claude 用例另创建无外部连接的 dummy 接口供浏览器在线状态判断，恢复自动重连。命名空间销毁后原系统不变。

## 两套系统分别复验

每项使用同一候选文件和非敏感项目。逐系统记录完整系统版本、用户权限、源和制品摘要、测试时间、操作、预期与实际结果，失败时保留脱敏的错误码。请勿记录配对码、凭据、真实会话内容或未经处理的截图。

1. 按开发文档构建并独立复制 exe，验证健康响应、资源摘要、404、拒绝 Linux 专有命令与 Claude 配置不变。运行全部原生测试，包括单列的三项网络测试。
2. 按部署文档配置单根目录与隔离代理，核对 HTTPS 指向正确启动标识，未授权 Upgrade 被拒绝。用两台设备独立配对。核对只读优先、设备撤销、旧 bootId、错误 Origin 和旧资源版本拒绝。
3. 分别用本机已登录的两种 CLI 检查程序来源、用户配置、真实模型、三种权限、空白与带提示启动、中文路径与目录替换。执行中文输入、Tab、Ctrl+C、缩放、全屏重绘、改名、软键盘弹收和旋转。
4. 以非敏感 PID 标记核对断网、刷新、锁屏、睡眠及高输出后的接回。禁止旧输入重放。第二设备竞争失败，撤销首台后可接管，结束 A 不影响 B。
5. 演练确认与取消退出、宿主崩溃、用户注销及重启，核对无孤儿、无历史会话复活。逐系统按[安装与退回步骤](../DEPLOYMENT.md#windows-候选安装和退回演练)验证 A、B 和数据备份。未完成前保留 PENDING。
