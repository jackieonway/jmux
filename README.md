# JMux

JMux 是自托管的移动端 PWA，用于安全查看和控制长时间运行的 AI 编码会话。服务端是单个 Rust 二进制，内嵌前端资源与 SQLite；手机通过 HTTPS 访问，不需要在手机端安装原生应用。

## 选择会话入口

| 需要做什么 | 手机端入口 | 行为 |
| --- | --- | --- |
| 继续 Codex 对话、回答提问或审批 | Codex → 项目 → 任务 | 连接原 App Server 线程，按线程和轮次校验操作 |
| 开始新任务 | 新建 → Codex | 可留空初始提示，发送第一条消息时才启动模型轮次 |
| 使用 Claude 对话或独立 CLI | 新建 → Claude，或选择独立 Codex 终端 | JMux 管理专用终端，断线后可重新连接 |
| 查看主机上已有的 tmux 窗格 | 终端 → 共享窗格 | 只读查看，操作仍由原终端完成 |

新建时支持中文名称。输入 `$` 选择技能，`/` 查找命令，`@` 引用工作区文件。项目列表优先显示末级目录，重名时补充父目录。

每个账号最多同时运行 **16 个专用终端**。断开连接或归档后进程继续运行，选择「结束」才会释放名额。普通 Codex 任务不占用终端名额。

手机通过 HTTPS 和 Passkey 配对。服务默认监听 `127.0.0.1`，写权限按功能开放。设备撤销后实时连接会断开。可在设置中开启任务完成通知。

## 文档

| 文档 | 内容 |
| --- | --- |
| [部署与运维](docs/DEPLOYMENT.md) | 安装、反向代理、手机配对、权限、模型和故障排查 |
| [开发与发布](docs/DEVELOPMENT.md) | 构建、测试、CI 和发布流程 |
| [系统架构](docs/ARCHITECTURE.md) | 会话生命周期、协议、存储和安全边界 |
| [发布日志](CHANGELOG.md) | 已发布版本的变更 |

## 一键安装

GitHub Release 发布后，可在 Linux/WSL2 上执行：

```bash
curl -fsSL https://raw.githubusercontent.com/jackieonway/jmux/main/scripts/install.sh -o jmux-install.sh && bash jmux-install.sh
```

脚本会识别 CPU 架构、下载对应 Release 包、校验 SHA256、安装二进制、交互式写入 `~/.jmux/jmux.env`、运行 `jmux doctor`、检查 `/health/probe` 的客户端 IP 归因，并给出反向代理和配对指引。

常用变量：

```bash
JMUX_VERSION=v1.0.0              # 指定版本，默认 latest
JMUX_INSTALL_DIR=$HOME/.local/bin # 指定安装目录，默认 /usr/local/bin
JMUX_NO_SERVICE=1                # 不安装 systemd 用户服务
JMUX_FORCE=1                     # 覆盖已有二进制
```

## 快速开始

在 Linux 或 WSL2 上从源码构建需要 Rust 1.85+、Node 22+ 和 npm。按需安装 Codex 或 Claude CLI，准备支持 WebSocket 的 HTTPS 反向代理。查看已有共享窗格需要 tmux，一键安装脚本也会检查它。

```bash
# 从源码构建前端和单二进制
cd web && npm ci --no-audit --no-fund && npm run build && cd ..
cargo build --release --locked

# 初始化配置与 systemd 用户服务
./target/release/jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --service

# 检查部署配置
./target/release/jmux doctor

# 创建 Passkey 配对码
./target/release/jmux pair
```

按屏幕提示在手机上完成配对。部署时必须让反向代理正确传递 `Host`、`X-Forwarded-Proto` 和客户端 IP；配置示例见[部署文档](docs/DEPLOYMENT.md)。

## 常用命令

```text
jmux setup [--yes] [--origin <url>] [--rp-id <domain>] [--port <port>] [--host <ip>]
           [--trusted-proxies <list>] [--client-ip-header <header>] [--proxy-hops <n>]
           [--service | --no-service]
jmux start
jmux doctor
jmux pair
jmux status | info
jmux devices list
jmux devices revoke <id>
jmux service install|uninstall|start|stop|restart|status|logs [-f]
jmux diagnostics summary|list [--since 30m]
jmux diagnostics inspect <id>
jmux diagnostics clear --yes
jmux uninstall [--purge --yes]
jmux update --check
jmux help | version
```

`update --check` 只显示本机版本，不下载或自动升级。`uninstall` 默认保留数据；`--purge --yes` 会删除实例数据目录（默认 `~/.jmux/`），执行前请备份。

## 默认位置

|内容|路径|
|---|---|
|实例数据目录|`~/.jmux`（`JMUX_DATA_DIR` 可覆盖）|
|配置|`~/.jmux/jmux.env`（`JMUX_ENV_FILE` 可覆盖）|
|数据库|`~/.jmux/jmux.db`（`DATABASE_PATH` 可覆盖）|
|上传暂存|`~/.jmux/uploads`|
|systemd 用户服务|`~/.config/systemd/user/jmux.service`|

默认配置、数据库和上传暂存目录随实例数据目录一起移动。自定义路径见[部署文档](docs/DEPLOYMENT.md#31-实例数据与-cli-配置)。

## 许可

MIT，见 [LICENSE](LICENSE)。
