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
