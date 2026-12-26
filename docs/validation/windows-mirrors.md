# P18 · Windows 明确接入的只读镜像

## 本地使用与撤销

1. 由当前 Windows 普通用户在私有 `jmux.env` 增加 `JMUX_MIRROR_READ=1`。保持服务与本机命令使用同一数据目录、数据库和默认工作区，按既有流程启动 JMux，完成 Passkey 配对。变更已有服务配置时需按原有终端退出规则安排重启。
2. 打开新的原生控制台，运行 `.\jmux.exe mirror start claude` 或 `.\jmux.exe mirror start codex`。命令在 `JMUX_WORKSPACE_HOME` 启动新的交互式 CLI，使用该 CLI 的默认权限。只有这个新终端的输出会共享给当前实例所有者的已授权设备。不要在共享期间输入会被回显的敏感信息。
3. 在手机的终端列表刷新，按「终端类型 → 只读镜像」筛选。网页只提供观察、断开、复制、适配等操作。适配只改变手机视图。源端的本机输入、窗口尺寸和退出仍由本机控制台决定。镜像不占专用终端名额。
4. 在另一窗口执行 `.\jmux.exe mirror list` 查看标识。运行 `.\jmux.exe mirror remove <UUID>` 撤销对应接入，本机终端仍可继续使用。正常退出源 CLI 会自动撤销。发生进程崩溃时，失效登记不会产生可见的活动源。Claude 归档记录按代次保留，可以从归档列表管理。
5. 完全停用时先撤销仍在共享的来源，再删除开关或设为 `0` 并按原有退出规则重启。旧版本不提供 Windows 镜像，回退前先撤销来源。

## 授权与数据边界

- 镜像读取默认关闭，独立于 `JMUX_TERMINAL_WRITE`。Windows 仅声明 `mirrorRead`，保持 `tmuxDiscovery=false`。服务器核验来源所属账号、数据库、进程创建时间、UUID 及随机代次。设备撤销沿用现有通行密钥及连接注册表。发送前重查代次，200 毫秒轮询时发现撤销、退出或换代即关闭旧流。
- 只在 `app_config` 记录按账号隔离的来源元数据和 Claude 归档列表信息，不新增数据库表。镜像的最近 40 KiB 输出保存在当前桌面的私有内存映射，映射与互斥量 DACL 只允许当前用户。网页服务进程只以 `FILE_MAP_READ` 打开映射。控制台输入句柄仅存在于本地启动命令中，网页不具备输入、改名、缩放源终端、结束进程或代答权限。
- 浏览器使用 `/api/jmux/sessions` 和详情接口，按 `source=windows` 识别来源，使用 `/shell` 的 `mode=mirror`。不构造虚拟 tmux 身份。归档写入另需偏好权限、当前版本和完整代次。专用终端的权限检查独立保留。

## 2026-12-26 独立验证

基于 `a21bd01` 导出的本阶段隔离副本。Web 修订 `a4b2150b922d5da3641007a50cf3f79c827cb7b5e0238a78493e970c02c20300`，Windows debug 程序 SHA-256 `86878e97dd873656cc63f9f62c494deb4d4b6ae4292ec665ff8c4b6c66bfdc44`。这是阶段证据，四环境同候选仍归 P21。

### Windows 11 x64

普通账号，构建 26300，MSVC Rust 1.97.0、Node 24.22.1。使用临时私有数据库、独立控制台、两个合成 npm 入口、真实 ConPTY、Axum 内存监听器以及完整 Upgrade 和设备注册表。无在线模型或真实账号调用。在保留标准流的原生控制台运行同一测试程序的指定过滤器。

```powershell
cargo build --locked --offline --bin jmux
cargo test --locked --offline --bin jmux mirror_mapping_permissions
$env:JMUX_TEST_MIRROR_BINARY = (Resolve-Path .\target\debug\jmux.exe).Path
try {
    cargo test --locked --offline --bin jmux mirror_contract
} finally {
    Remove-Item Env:JMUX_TEST_MIRROR_BINARY
}
```

| 验收 | 实测 |
| --- | --- |
| ACL 与隔离 | `mirror_mapping_permissions` 1/1。映射和锁均只有所有者允许项，读者句柄无法创建写视图，重复创建同名发布者失败。复制同一登记到另一数据库、使用其他账号均不可读。 |
| 本机启动与撤销 | `mirror_contract` 在指定非测试程序和默认测试入口分别退出 0。未接入列表为空。依次运行 Claude 和 Codex 夹具，核验内容刷新、容量不变、按代次分别归档和恢复、设备撤销、换代、移除后源保活及异常退出后失效。 |
| 负例 | 旧启动标识、旧资源、假代次、错误目标均无法接入。输入、改尺寸、改名、关闭和审批均收到 `SHARED_READ_ONLY`。源尺寸不变，无输入记录。直接发起写请求返回 403。 |
| 既有行为 | `windows_contract`、`windows_shell_test::shell_contract` 及 `windows_sessions::agent` 分组均退出 0。Windows 编译仍有未使用项和不可达代码告警。 |

首次测试的内存监听器缺 `ConnectInfo`，补充后完成握手。第二次测试试图把旧登记写回以恢复已撤销映射，源按预期停止发布。改为创建真实第二代映射，并分别核验两代归档。复验通过。

### WSL2 与浏览器

- `npm ci --no-audit --no-fund`、`npm run build`、`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked --bin jmux` 和 `cargo build --locked --bin jmux` 通过，64 项 Rust 测试通过。
- 逐项使用 Node 执行 `web/tests/windows-mirrors.mjs`、`terminals.mjs`、`terminal-entry.mjs`、`windows-claude.mjs` 和 `capabilities.mjs`，均通过。新用例初次等待包含多个按钮的状态栏精确全文超时，改为等待仅在连接成功时出现的复制按钮，并校验真实初始化帧。
- `unshare -Urn sh -ec 'ip link set lo up; exec node web/tests/gate.cjs --mirrors'` 在隔离回环网络、虚拟 Passkey、真实 HTTPS/WSS、tmux 3.6 和专属测试 socket 下执行。Linux 后端发现合成 Codex 窗格并读取快照，五类写入被拒绝，源内容、尺寸及进程身份不变。最终复验首轮在配对页遮罩像素对比处失败，同一命令连续重跑两次通过。未使用独立原生 Linux 主机。

## P09 完成后的复验

再次从 `a144b2f` 导出副本，仅叠加 P18 的变更。保留升级后的 CLI 搜索顺序、Claude 专用交互权限、聊天绑定检查和配对页 `--disable-partial-raster` 选项。Web 修订 `cacfc07bd4ac47ef0f2aeeca67bb6a15ed3a23884b9793ad2016b67e3ecf1d57`，Windows debug 程序 SHA-256 `07b000bfd24cbbce4c0686fb299224cb05b08d36438a6c712ec6b7a5d3f373c0`。

- Windows 11 映射权限检查 1/1。按非测试程序和默认测试入口分别执行镜像完整流程，均退出 0。`windows_contract`、`claude_binding_contract`、`windows_shell_test::shell_contract`、`windows_sessions::agent` 依次在原生控制台复验，均退出 0。
- WSL2 重跑 Web 安装、构建、格式、Clippy、Rust 64 项、debug 构建和真实 tmux 的 `--mirrors` 用例，全部通过。五组浏览器用例另加 `windows-claude-chat.mjs`、`windows-terminal.mjs`、`standalone-entry.mjs`，共八组通过。
