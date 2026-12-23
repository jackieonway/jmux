# JMux

JMux 是自托管的移动端 PWA，用于安全查看和控制长时间运行的 AI 编码会话。服务端是单个 Rust 二进制，内嵌前端资源与 SQLite；手机通过 HTTPS 访问，不需要在手机端安装原生应用。

## 功能

- FIDO2 WebAuthn / Passkey 无密码认证，主机终端一次性配对。
- HTTP-only、SameSite=Strict 会话 Cookie；设备撤销立即断开会话和实时连接。
- Codex 同线程历史、实时消息与受约束控制；发送、追问、中断和审批绑定线程、轮次与视图。
- 只读观察已有 Claude/Codex tmux 窗格；需要输入时新建由 JMux 独占的专用 PTY。
- 移动端 PWA、主题、语言、状态页及可选的会话完成 Web Push 通知。
- 默认仅监听 `127.0.0.1`，生产要求 HTTPS 域名与匹配的 WebAuthn RP ID。
- 写能力默认关闭，通过 `JMUX_TASK_WRITE`、`JMUX_APPROVAL`、`JMUX_TERMINAL_WRITE`、`JMUX_UPLOAD` 等开关逐项开放；`JMUX_READ_ONLY=1` 可全局止损。

## 文档

- [发布日志](CHANGELOG.md)：版本功能、安装与部署说明。
- [架构文档](ARCHITECTURE.md)：系统结构、数据流、接口、安全边界与验收体系。
- [开发文档](DEVELOPMENT.md)：本地构建、测试、CI、发布流程与仓库约定。
- [部署文档](DEPLOYMENT.md)：下载、安装、systemd、Caddy/nginx/frp 等网络接入配置。

## 一键安装

GitHub Release 发布后，可在 Linux/WSL2 上执行：

```bash
curl -fsSL https://raw.githubusercontent.com/jackieonway/jmux/main/scripts/install.sh | bash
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

前置条件：Linux/WSL2、`tmux`、Node 22+（仅构建时需要）、一个指向部署主机的 HTTPS 域名，以及 Caddy/nginx/frp 等反向代理。

```bash
# 从源码构建前端和单二进制
cd web && npm ci --offline --no-audit --no-fund && npm run build && cd ..
cargo build --release --locked --offline

# 初始化配置与 systemd 用户服务
./target/release/jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --service

# 检查部署配置
./target/release/jmux doctor

# 创建 Passkey 配对码
./target/release/jmux pair

# 前台启动（已安装服务时通常不需要）
./target/release/jmux start
```

按屏幕提示在手机上完成配对。部署时必须让反向代理正确传递 `Host`、`X-Forwarded-Proto` 和客户端 IP；配置示例见[部署文档](DEPLOYMENT.md)。

## 常用命令

```bash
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

`update --check` 只显示本机版本，不下载或自动升级。`uninstall` 默认保留数据；`--purge --yes` 会删除 `~/.jmux/`，执行前请备份。

## 默认位置

|内容|路径|
|---|---|
|配置|`~/.jmux/jmux.env`（`JMUX_ENV_FILE` 可覆盖）|
|数据库|`~/.jmux/jmux.db`（`DATABASE_PATH` 可覆盖）|
|上传暂存|`~/.jmux/uploads`|
|systemd 用户服务|`~/.config/systemd/user/jmux.service`|

## 开发

本地构建、测试与发布流程见[开发文档](DEVELOPMENT.md)。系统结构见[架构文档](ARCHITECTURE.md)。

## 许可

MIT，见 [LICENSE](LICENSE)。
