# Windows 专用 Claude 历史与归档验证

2026-12-26，P08。以 `57c0e20` 加本单元改动独立构建，Web 修订 `ac6d3a5338d2efdfd48241c782732dad7a108dbe161cfcc074ed76ed9eec2409`。普通账号 Windows 11 x64，系统构建 26300，MSVC Rust 1.97.0。

## 归属与授权

- 仅在终端授权开启时提供 `claudeHistory`。专用终端继续通过 `--session-id` 指定随机 UUID。JMux 复制原始进程句柄，按当前账号及 UUID 查找存活进程，重新核验项目目录，再读取 `CLAUDE_CONFIG_DIR` 或账号 `.claude` 中严格对应的 `projects/<项目编码>/<UUID>.jsonl`。不扫描邻近转录。
- 以句柄校验本地路径、文件所有者、创建时间、单链接、文件身份和祖先，拒绝重解析点。读取末尾最多 32 MiB 的完整记录，主线程消息逐条核验会话与目录。绑定缺失、文件轮换或身份不符时拒绝历史读取，保留专用终端入口。
- 每页最多 100 条。P08 的历史视图不建立可写连接，`claudeChat` 关闭。修改归档另需偏好授权和版本匹配。复用 `app_config` 内按账号、类型、UUID 隔离的归档列表快照，不保存聊天正文。恢复离线记录会清除归档状态，进程保持离线。二次确认删除只移除 JMux 记录。无需新建表或迁移。

## 实测记录

1. Windows 本机安装的 npm Claude Code 2.1.76 在临时 HOME、USERPROFILE、CLAUDE_CONFIG_DIR 及中文空格工作目录运行。使用随机 `--session-id`、`--strict-mcp-config`、空工具集及本机回环 Messages 模型桩，首次参数 `--bare` 在这个版本不可用。改用隔离环境并补充 Git 的命令目录后，CLI 退出 0，收到本地桩回复。文件路径与编码、user 和 assistant 的 sessionId 和 cwd 均匹配。本次没有使用用户历史、真实账号或在线模型。
2. Windows 运行 `cargo test --locked --offline --bin jmux windows_contract` 验证关闭路径。保持原生控制台标准流，将同一测试 exe 的过滤参数设为 `claude_binding_contract`。合成 CLI 经两个独立 ConPTY 在同一项目执行，核验 101 条消息分页、跨账号及伪造 UUID、同名文件替换、混入其他会话、终端回退、归档保活与容量、恢复、离线快照和删除保留原文件。测试使用完整 Axum 路由和临时数据库。关闭路径 1/1 通过，原生控制台双会话测试进程退出 0。原生构建仍有既有未使用及不可达代码告警。
3. WSL2 执行 `npm ci --no-audit --no-fund`、`npm run build`、`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked --bin jmux`，64 项通过。浏览器使用 `node web/tests/windows-claude.mjs`、`windows-terminal.mjs`、`terminals.mjs`、`capabilities.mjs` 和 `standalone-entry.mjs`。初轮并发测试遇到断开按钮出现早于 init 帧，新用例等待实际初始化，原有用例单独复测，五组全部通过。
4. 首次合入复验的临时副本误带另一阶段未完成的控制模块，缺 `verify_control` 导致编译失败。恢复为本单元独立基线后重新构建。真机、真实账号、跨系统同版结果归入 P21。

## P09 · 对话与原终端切换

2026-12-26，基线 `a21bd01` 加 P09。包含新旧 npm Claude 入口适配和独立的 Claude 新建选项。Web 修订 `526fcbe7c6e664e2948ddf038dee0fe1d04df39edfaa20ae67374c81271c649f`。

### Windows 11 实际 CLI 与本地模型桩

在原生控制台运行临时测试驱动，经 JMux 的 `conpty::spawn` 启动实际 Claude，80×24，隔离 HOME、USERPROFILE、CLAUDE_CONFIG_DIR、工作目录和随机会话 UUID。通过回环 Messages 桩返回合成结果，按真实 CLI 屏幕及 JSONL 记录核对。高级操作使用临时配置，未修改日常登录信息或模型偏好。

- npm Claude Code 2.1.76（Node + cli.js）和升级后的 2.1.358（bin/claude.exe）均显示就绪行，中文粘贴、提交和本地回复成功，各自转录仅一条对应中文用户记录。
- 2.1.76 的模型回执包含 ANSI 字体控制码，强度值后带冒号。2.1.358 先显示编号选择，确认模型后回执包含带空格的显示名。两版均有命令 UUID 及输出事件的 parentUuid。按这组关系回读原始模型参数，单独的命令回显不会解锁待确认状态。
- 2.1.358 在桩模型 4.5 上报告不使用该强度，按未生效处理。换用桩模型 4.6 后先等待编号确认，确认 `/effort medium` 得到有效输出事件。临时账号的默认强度随 CLI 设置更新。
- 2.1.358 执行两轮同目标的设置和清除，依次记录新的 `goal_status`、完成事件及 `commandRun.goal clear`。普通文本模型桩未提供停止钩子的结构化判定，CLI 报校验失败，人工命令清除仍产生明确回执。这里验证目标事件、暂停与重新设定的依据，不证明模型能自主判定目标完成。

### 自动化回归

- 原生 `cargo test --offline --locked --bin jmux windows_contract` 通过。将该测试 exe 从独立原生控制台分别以 `claude_binding_contract` 和 `windows_shell_test` 过滤运行，均退出 0。前者使用临时 Node CLI 和两个真实 ConPTY 验证中文一次、断开与独占、项目及用户技能、原始设置回执、目标事件、过期拒绝和归档。后者验证把 Claude 聊天绑定到 Codex 终端会被拒绝，并复测版本、来源、双设备竞争与撤销。
- `node web/tests/windows-claude-chat.mjs` 使用 Playwright、合成屏幕、模拟 WebSocket 和历史接口，验证双击只发送一次、断线及切屏保留待确认草稿、不双写、模型与强度回显和回执、技能派发、收起不发按键、提示变化中止、编号确认、连续单选和多选、目标暂停和恢复。另运行 `windows-claude.mjs`、`windows-terminal.mjs`、`claude-catalog.mjs`、`standalone-entry.mjs`，五组通过。单选与多选题的证据来自屏幕夹具。
- WSL2 的 `npm ci --no-audit --no-fund`、`npm run build`、`cargo fmt --check`、`cargo clippy --offline --locked --all-targets -- -D warnings` 和 `cargo test --offline --locked --bin jmux` 通过，Rust 64 项。原生构建仍有既有告警。无新增配置或数据库迁移。目标控制标记仅在当前 Windows 会话内保存，关闭终端后不恢复。真实账号、真实手机及四环境同版另验。
