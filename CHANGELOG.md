# 发布日志

## v1.0.0 — 首次公开发布

JMux 让你用手机继续 Linux 或 WSL2 主机上的 Codex 和 Claude Code 会话。服务端用一个 Rust 二进制提供 Web 界面和 SQLite 存储。手机通过 HTTPS 和 Passkey 配对，可以从浏览器使用，也可以添加到主屏幕。

### 会话与终端

- **Codex** 按项目查看任务、历史和实时输出。支持新建空白任务、追问、中断、审批、回答提问和归档。可以从任务打开原线程的终端，也可以单独启动 Codex CLI。
- **Claude Code** 支持新建专用会话、选择模型和思考强度、管理目标，以及回答单选、多选和多题表单。需要补充说明时可直接输入文字。
- **后台运行** 关闭页面或断网后，专用终端继续运行。重新连接时回放最近的输出。使用 systemd 用户服务时，新建终端运行在独立控制组中，可以跨 HTTP 服务重启恢复连接。
- **已有 tmux 窗格** 支持只读查看。需要交互时，请使用 JMux 创建的专用终端。每个账号最多同时运行 16 个专用终端，普通 Codex 任务不占用名额。断开或归档会保留进程，选择「结束」可释放名额。

### 手机端操作

- 项目名称支持中文，列表优先显示末级目录，同名项目补充父目录。
- 初始提示和聊天输入支持用 `$` 选择技能、`/` 查找命令、`@` 引用文件。可以发送附件、预览文本、图片、HTML 和 PDF，或下载工作区文件。
- 支持深浅主题、中英文、软键盘避让，以及按设备开启任务完成通知。

### 下载与首次使用

1. 在 Linux 或 WSL2 主机上安装需要使用的 Codex 或 Claude Code，并确认该账号能正常运行 CLI。Codex 结构化任务需要可访问的 App Server。
2. 从[首版下载页](https://github.com/jackieonway/jmux/releases/tag/v1.0.0)选择与主机匹配的压缩包，并下载同一版本的 `SHA256SUMS`。

   | 主机架构 | 压缩包 |
   | --- | --- |
   | x86-64 | `jmux-linux-x86_64.tar.gz` |
   | ARM64 | `jmux-linux-aarch64.tar.gz` |
   | ARMv7 硬浮点 | `jmux-linux-armv7.tar.gz` |
   | RISC-V 64 | `jmux-linux-riscv64.tar.gz` |

3. 在下载目录运行 `sha256sum --check --ignore-missing SHA256SUMS`，确认所选压缩包校验通过后再解压。按[部署指南](https://github.com/jackieonway/jmux/blob/v1.0.0/docs/DEPLOYMENT.md)配置 HTTPS 域名、WebSocket 反向代理和 WebAuthn RP ID。
4. 运行 `jmux doctor` 检查配置，再运行 `jmux pair` 配对手机。服务默认监听 `127.0.0.1`。按需开启任务写入、终端控制、审批和上传权限。撤销设备会断开该设备的实时连接。

主机重启、关闭 WSL 或停止整个用户服务管理器会结束后台终端。会话历史与存活进程分开管理，重新打开历史记录不会恢复已经退出的进程。
