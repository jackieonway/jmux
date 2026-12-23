# JMux 部署文档

本文只覆盖安装、配置、网络接入、配对、验证、备份与故障排查。开发、构建、测试和发布流程见 [DEVELOPMENT.md](DEVELOPMENT.md)；系统结构见 [ARCHITECTURE.md](ARCHITECTURE.md)。

## 1. 部署前准备

必需条件：

- Linux 或 WSL2 主机，长期运行，可访问 `tmux`。
- 一个域名，例如 `jmux.example.com`，并可将 A/AAAA 记录指向部署主机或代理。
- 443 端口对外可达，或由隧道/托管代理提供 HTTPS。
- 本机与移动设备使用同一 Codex App Server/CLI 用户环境；已有 tmux 会话可被发现。
- 反向代理必须支持 WebSocket Upgrade，因为 `/ws` 和 `/shell` 使用 WSS。

JMux 不支持裸 IP 作为 `PUBLIC_ORIGIN`，因为 WebAuthn Passkey 不能可靠绑定公网 IP。不要直接把 JMux 监听地址暴露到公网；保持默认 `HOST=127.0.0.1`，由反向代理接入。

## 2. 获取与安装

### 2.1 一键安装脚本

发布到 `https://github.com/jackieonway/jmux/` 后，推荐使用仓库根目录的 `scripts/install.sh`：

```bash
curl -fsSL https://raw.githubusercontent.com/jackieonway/jmux/main/scripts/install.sh | bash
```

脚本会：

- 检查 Linux/WSL2 与 CPU 架构。
- 从 GitHub Release 下载对应架构压缩包。
- 校验 `SHA256SUMS`。
- 安装 `jmux` 到 `/usr/local/bin` 或 `JMUX_INSTALL_DIR`。
- 交互式执行 `jmux setup`，写入 `~/.jmux/jmux.env`。
- 运行 `jmux doctor`。
- 检查 `/health/probe` 的 `clientIpSource`。
- 输出反向代理、配对和后续验证指引。

可用变量：

```bash
JMUX_VERSION=v1.0.0
JMUX_REPO=jackieonway/jmux
JMUX_INSTALL_DIR=$HOME/.local/bin
JMUX_NO_SERVICE=1
JMUX_FORCE=1
```

脚本只负责二进制安装、基础配置与诊断；反向代理证书、DNS、frp 服务端和防火墙仍需按本文后续章节配置。

### 2.2 从 GitHub Releases 安装预编译二进制

仓库配置了 GitHub Actions：手动运行 `workflow_dispatch` 会生成工作流制品；推送 `v*` 标签会同时创建 GitHub Release。每个 Release 包含 Linux 多架构压缩包和统一的 `SHA256SUMS`：

|压缩包|目标 CPU|目标系统|
|---|---|---|
|`jmux-linux-x86_64.tar.gz`|x86-64 / amd64|Linux musl|
|`jmux-linux-aarch64.tar.gz`|ARM64 / aarch64|Linux musl|
|`jmux-linux-armv7.tar.gz`|ARMv7 hard-float|Linux musl|
|`jmux-linux-riscv64.tar.gz`|RISC-V 64|Linux musl|
|`SHA256SUMS`|—|所有压缩包摘要|

安装时替换 `<OWNER>`、`<REPO>` 和 `<VERSION>` 为实际值，并按 CPU 选择 `ASSET`。例如版本 `v1.0.0` 的 x86-64 包：

```bash
set -euo pipefail
OWNER=<OWNER>
REPO=<REPO>
VERSION=<VERSION>
ASSET=jmux-linux-x86_64.tar.gz

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

curl -fL \
  "https://github.com/$OWNER/$REPO/releases/download/$VERSION/$ASSET" \
  -o "$tmp/$ASSET"
curl -fL \
  "https://github.com/$OWNER/$REPO/releases/download/$VERSION/SHA256SUMS" \
  -o "$tmp/SHA256SUMS"

cd "$tmp"
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf "$ASSET"
cd "${ASSET%.tar.gz}"
sudo install -m 0755 jmux /usr/local/bin/jmux
jmux version
```

先确认目标机器架构：

```bash
uname -m
```

对应关系：

|`uname -m`|ASSET|
|---|---|
|`x86_64` / `amd64`|`jmux-linux-x86_64.tar.gz`|
|`aarch64` / `arm64`|`jmux-linux-aarch64.tar.gz`|
|`armv7l`|`jmux-linux-armv7.tar.gz`|
|`riscv64`|`jmux-linux-riscv64.tar.gz`|

也可以使用 `gh` 下载指定架构：

```bash
gh release download <VERSION> \
  --repo <OWNER>/<REPO> \
  --pattern 'jmux-linux-x86_64.tar.gz' \
  --pattern 'SHA256SUMS'
```

不要从未验证来源下载并直接以服务身份运行。

## 3. 初始化配置

```bash
umask 077
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --service
jmux doctor
```

`setup` 写入 `~/.jmux/jmux.env` 并初始化 SQLite。`--service` 安装 systemd 用户服务；如果不使用 systemd，改为 `--no-service`。

关键参数：

|参数|说明|
|---|---|
|`--origin`|手机访问的 HTTPS origin，仅 `https://域名[:端口]`，无路径|
|`--rp-id`|WebAuthn relying party，等于域名或其父域|
|`--port`|本机监听端口，默认 3001|
|`--host`|本机监听 IP，默认 `127.0.0.1`|
|`--trusted-proxies`|允许连接 JMux 的代理 IP/CIDR；非 loopback 监听时必填|
|`--client-ip-header`|`none`、`x-real-ip`、`x-forwarded-for`、`cf-connecting-ip`|
|`--proxy-hops`|从 XFF 右端跳过多少层代理，1..8，默认 1|
|`--service`|安装并启动 systemd 用户服务|
|`--no-service`|只写配置，不安装服务|

也可直接编辑 `~/.jmux/jmux.env`。修改后重启服务：

```bash
jmux service restart
jmux status
```

## 4. systemd 用户服务

安装的服务单元位于 `~/.config/systemd/user/jmux.service`，执行 `jmux start`。启用 linger 可让用户在未登录图形会话时仍运行服务：

```bash
sudo loginctl enable-linger "$USER"
jmux service enable --now 2>/dev/null || true
systemctl --user enable --now jmux
systemctl --user status jmux
journalctl --user -u jmux -f
```

注意：`jmux service` 的子命令取决于当前二进制支持情况；若不支持 `enable`，直接使用 `systemctl --user`。停止服务只停止 JMux HTTP 实例，不要停止整个用户进程组。

## 5. 网络接入通用规则

JMux 对代理有三个硬性要求：

1. **Host**：转发原始公网 Host，或由可信代理设置 `X-Forwarded-Host`。
2. **协议**：转发 `X-Forwarded-Proto: https`；HTTP 应重定向到 HTTPS，不能把明文请求转给 JMux。
3. **客户端 IP**：若要按 IP 限流，代理设置 `X-Real-IP` 或 `X-Forwarded-For`，同时 JMux 配置 `TRUSTED_PROXIES` 和 `CLIENT_IP_HEADER`。

WebSocket 必须透传 `Upgrade`、`Connection`、`Origin` 和 `Sec-WebSocket-*` 头，并保持长连接超时足够长。

保持 `HOST=127.0.0.1`。若代理与 JMux 不在同一主机，设置 `HOST` 为该主机网卡 IP，并必须设置 `TRUSTED_PROXIES`；其他来源会被直接丢弃。

### 5.1 客户端 IP 归因

`/health/probe` 返回：

```json
{
  "clientIp": "...",
  "clientIpSource": "socket | header | unresolved"
}
```

`clientIpSource` 的含义：

- `socket`：连接 JMux 的代理或客户端 IP，未使用转发头。
- `header`：从可信代理转发头中取得的公网客户端 IP。
- `unresolved`：没有可用客户端 IP；请求会进入共享限流桶。

`CLIENT_IP_HEADER` 默认值为 `none`。如果代理转发了 `X-Forwarded-For`，必须显式设置：

```bash
jmux setup --yes \
  --origin https://my-jmux.example.com \
  --rp-id my-jmux.example.com \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1 \
  --service
```

`TRUSTED_PROXY_HOPS` 从 `X-Forwarded-For` 右侧开始计数。`1` 表示取最右侧地址，适合“手机 → frp/Caddy/nginx → JMux”这种单层可信代理。若还有 CDN 或其他代理追加 XFF，按实际链路增加该值。

若 `frpc`、Caddy 或 nginx 与 JMux 分机，除 `CLIENT_IP_HEADER` 外还必须设置：

```bash
--host 0.0.0.0
--trusted-proxies <PROXY_IP>/32
```

`<PROXY_IP>` 是实际连接 JMux 的代理源 IP，不是手机 IP。

个人单用户场景可以显式使用 `client-ip-header none`，此时 `/health/probe` 显示 `unresolved` 是预期结果，但多个用户会共享限流桶，更容易触发 429。

## 6. Caddy

### 6.1 同机 Caddy

Caddy 自动处理 HTTPS，并默认设置 `X-Forwarded-Proto` 和 `X-Forwarded-For`，通常保留原始 Host。

```caddyfile
jmux.example.com {
    encode zstd gzip
    reverse_proxy 127.0.0.1:3001
}
```

JMux 配置：

```bash
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1 \
  --service
```

Caddy 位于另一台机器并连接 JMux 时，给 JMux 设置：

```bash
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --host 0.0.0.0 \
  --trusted-proxies <CADDY_IP>/32 \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1
```

示例中的 `<CADDY_IP>` 必须是实际连接 JMux 的源 IP。

### 6.2 检查

```bash
curl -I https://jmux.example.com/health
curl https://jmux.example.com/health/probe
```

`/health/probe` 会显示识别到的 `clientIp` 和 `clientIpSource`。判断方法见 [5.1 客户端 IP 归因](#51-客户端-ip-归因)。若使用 frp，必须同时确认 `CLIENT_IP_HEADER` 和 `TRUSTED_PROXY_HOPS`；仅在 frp 配置 `X-Forwarded-Proto` 不会自动启用 IP 归因。

## 7. nginx

同机反向代理示例：

```nginx
server {
    listen 80;
    server_name jmux.example.com;
    return 301 https://$host$request_uri;
}

server {
    listen 443 ssl http2;
    server_name jmux.example.com;

    ssl_certificate     /etc/letsencrypt/live/jmux.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/jmux.example.com/privkey.pem;

    location / {
        proxy_pass http://127.0.0.1:3001;
        proxy_http_version 1.1;

        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto https;
        proxy_set_header X-Forwarded-Host $host;

        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_read_timeout 3600s;
        proxy_send_timeout 3600s;
        proxy_buffering off;
    }
}
```

nginx 的 `map` 也可用于更严格的 Connection 头：

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}
```

然后在 `location` 中使用 `proxy_set_header Connection $connection_upgrade;`。

JMux 配置：

```bash
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --client-ip-header x-real-ip \
  --service
```

如果 nginx 与 JMux 分机，配置 `--host`、`--trusted-proxies` 和 `--client-ip-header x-forwarded-for`。`$proxy_add_x_forwarded_for` 会在右侧追加 nginx 看到的客户端；JMux 的 `TRUSTED_PROXY_HOPS` 默认从右侧第 1 个取值，通常对应直接连接 nginx 的客户端。

## 8. frp

frp 适合没有公网入口、但有带公网 IP 服务器的场景。域名 A 记录指向 `frps` 主机，`frps` 开放控制端口与所需的 vhost HTTP/HTTPS 端口，`frpc` 在内网 JMux 主机运行。

frp 有两种常见接法。选择哪一种取决于 **TLS 在哪里终止**：

|方式|TLS 终止位置|frp 代理类型|适用|
|---|---|---|---|
|HTTP 子域代理|frps 前面的 CDN/反代，或 frps vhost HTTPS 层|`type = "http"`|上游已经处理 HTTPS，frpc 只转发 HTTP 到本地|
|`https2http` 插件|运行 `frpc` 的机器|`type = "https"` + `https2http`|证书和私钥在内网 JMux 主机，由 frpc 终止 HTTPS|

### 8.1 HTTP 子域代理

如果公网入口已经通过 CDN、负载均衡或 frps 的 HTTPS vhost 完成 TLS 终止，frpc 只把 HTTP 请求转给本机 JMux，可使用这种方式。

`frps.toml`：

```toml
bindPort = 7000
vhostHTTPPort = 80
vhostHTTPSPort = 443
subdomainHost = "example.com"
```

`frpc.toml`：

```toml
serverAddr = "FRP_SERVER_IP"
serverPort = 7000

[[proxies]]
name = "my-jmux-http"
type = "http"
localIP = "127.0.0.1"
localPort = 18787
subdomain = "my-jmux"

requestHeaders.set.X-Forwarded-Proto = "https"
```

对应公网域名为 `https://my-jmux.example.com`。若 `frpc` 与 JMux 在同一主机并保持 `HOST=127.0.0.1`，JMux 监听端口要与 `localPort` 一致：

```bash
jmux setup --yes \
  --origin https://my-jmux.example.com \
  --rp-id my-jmux.example.com \
  --port 18787 \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1 \
  --service
```

如果 `frpc` 与 JMux 不在同一主机，`localIP` 要改为 JMux 主机的可达 IP，并给 JMux 配置：

```bash
jmux setup --yes \
  --origin https://my-jmux.example.com \
  --rp-id my-jmux.example.com \
  --port 18787 \
  --host 0.0.0.0 \
  --trusted-proxies <FRPC_IP>/32 \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1
```

frp HTTP 代理默认添加 `X-Forwarded-For`；`requestHeaders.set.X-Forwarded-Proto = "https"` 只告诉 JMux 原始公网请求是 HTTPS，不会自动启用 IP 归因。JMux 侧必须显式设置 `--client-ip-header x-forwarded-for`。若该入口前面还有其他代理也添加 XFF，按实际链路调整 `--proxy-hops`。如果上游没有可靠提供真实客户端 IP，改用 `--client-ip-header none`，此时多个用户会共享限流桶。

### 8.2 `https2http` 插件

如果证书和私钥放在运行 `frpc` 的内网机器上，由 frpc 终止 HTTPS，再转发到本地 HTTP，可使用这种方式。

`frps.toml`：

```toml
bindPort = 7000
vhostHTTPSPort = 443
```

`frpc.toml`：

```toml
serverAddr = "FRP_SERVER_IP"
serverPort = 7000

[[proxies]]
name = "jmux"
type = "https"
customDomains = ["jmux.example.com"]

[proxies.plugin]
type = "https2http"
localAddr = "127.0.0.1:3001"
crtPath = "/path/to/fullchain.pem"
keyPath = "/path/to/privkey.pem"
hostHeaderRewrite = "jmux.example.com"

[proxies.plugin.headers]
X-Forwarded-Proto = "https"
```

证书与私钥放在运行 `frpc` 的机器上，并用最小权限保护。JMux 侧：

```bash
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --client-ip-header x-forwarded-for \
  --proxy-hops 1 \
  --service
```

只有在无法可靠获得客户端 IP 时才使用 `client-ip-header none`；那会让多个用户共享限流桶。不要盲目信任客户端提供的转发头。

frp 的 WebSocket/WSS 长连接需保持开启，不要设置过短超时。

## 9. 其他网络方式

### 9.1 Cloudflare Tunnel / cloudflared

配置 `config.yml`：

```yaml
tunnel: <TUNNEL_ID>
credentials-file: /path/to/<TUNNEL_ID>.json

ingress:
  - hostname: jmux.example.com
    service: http://127.0.0.1:3001
    originRequest:
      httpHostHeader: jmux.example.com
  - service: http_status:404
```

JMux 配置：

```bash
jmux setup --yes \
  --origin https://jmux.example.com \
  --rp-id jmux.example.com \
  --client-ip-header cf-connecting-ip \
  --service
```

只有在 Cloudflare 是唯一入口且头不可被客户端伪造时使用 `cf-connecting-ip`。

### 9.2 Tailscale / WireGuard

Tailscale 适合只给自己设备使用。若使用 MagicDNS 域名提供 HTTPS，可把该域名作为 `PUBLIC_ORIGIN` 和 `RP_ID`；若只是私有 IP 访问，则不满足 JMux 的 WebAuthn 域名要求。

在 JMux 主机直接监听私有 tailnet IP 时：

```bash
jmux setup --yes \
  --origin https://jmux.<tailnet-name>.ts.net \
  --rp-id jmux.<tailnet-name>.ts.net \
  --host <TAILSCALE_IP> \
  --trusted-proxies <TAILSCALE_IP>/32 \
  --client-ip-header none
```

该配置仅用于确认目标主机来源；若没有可信代理头，IP 级限流会退化为共享桶。

### 9.3 SSH 端口转发

SSH 本地转发不能给手机提供稳定 HTTPS 域名；建议只用于本机调试。手机需要公网/局域网可达的 HTTPS 域名时应使用 Caddy、nginx、frp 或隧道。

## 10. 首次配对

服务启动后：

```bash
jmux pair
```

在主机终端得到一次性配对码或配对链接。5 分钟内用手机打开 HTTPS 域名，按提示完成 Passkey 注册。配对码和二维码不得写入日志、聊天或报告。

管理设备：

```bash
jmux devices list
jmux devices revoke <id>
```

撤销后对应会话和 WebSocket 连接会失效。

## 11. 启用写能力

所有写能力默认关闭。先确认 HTTPS、代理头、WSS、登录、撤销和健康探测正常，再逐项启用：

```bash
# 编辑 ~/.jmux/jmux.env
JMUX_TASK_WRITE=1
JMUX_APPROVAL=1
JMUX_TERMINAL_WRITE=1
JMUX_UPLOAD=1
```

重启服务：

```bash
jmux service restart
curl https://jmux.example.com/api/jmux/capabilities
```

不要在共享 tmux 会话上开启通用写入。需要输入时使用 JMux 新建的专用 PTY。

### 11.1 手机通知

1. 使用 HTTPS 打开 JMux。iPhone、iPad 请先在 Safari 选择「添加到主屏幕」，再从主屏幕打开。确认没有通过 `JMUX_READ_ONLY=1` 或 `JMUX_PREFERENCES=0` 禁止偏好写入。
2. 在「设置 → 通知」点击「启用并测试本机通知」，允许系统通知，检查通知栏。旧版本只启用过本地提醒的设备也需要执行一次。每台设备单独订阅，退出登录或撤销设备后需重新启用。
3. 若测试请求失败，检查 JMux 服务端到手机浏览器推送域名（如 `web.push.apple.com`、`fcm.googleapis.com`、`updates.push.services.mozilla.com`）的 HTTPS 出站连接。若服务已接收但无横幅，检查系统通知权限、专注模式和浏览器设置。
4. 保持「会话完成通知」开启，发送一个任务后锁屏验证，再点击通知返回对应会话。停用本机通知只取消该设备的订阅。

## 12. 验证清单

```bash
jmux doctor
jmux status
curl -I https://jmux.example.com/health
curl -s https://jmux.example.com/health/probe | jq
curl -i https://jmux.example.com/api/auth/status
```

浏览器检查：

- `/health/probe` 的 `clientIpSource` 符合预期：需要精确限流时为 `header`，显式 `none` 时为 `unresolved`。
- 打开 `https://jmux.example.com/` 可加载 PWA。
- 完成 Passkey 配对与登录。
- 刷新后仍保持登录；另一设备撤销后实时断开。
- `/ws` 与 `/shell` 的 WSS Upgrade 成功。
- 旧标签页在版本更新后不能写。
- `capabilities` 只显示已批准能力。

## 13. 备份与升级

升级前记录版本、资源修订、二进制摘要和数据库配置。使用 SQLite 在线备份 API，不复制在线 WAL 单文件：

```bash
umask 077
sqlite3 "$HOME/.jmux/jmux.db" ".backup '$BACKUP_DIR/jmux.db'"
```

生产环境建议使用 Python `sqlite3.Connection.backup()`，并对备份执行 `PRAGMA integrity_check`。配置 `~/.jmux/jmux.env` 与上传目录按同样权限单独保管。

回退时使用匹配的安全二进制、配置和已验证备份；故障库及 WAL/SHM 隔离保存，不删除撤销记录。

## 14. 故障排查

|现象|检查|
|---|---|
|`PUBLIC_ORIGIN` 启动失败|必须是 `https://域名`，不能有路径，不能是裸 IP|
|403 跨站|代理未转发原始 Host/Origin，或 `RP_ID` 与域名不匹配|
|明文转发被拒|代理把 `X-Forwarded-Proto: http` 传给 JMux；HTTP 应重定向到 HTTPS|
|WebSocket 失败|代理未透传 Upgrade/Connection，或超时过短|
|`clientIpSource=unresolved`|可能是显式 `CLIENT_IP_HEADER=none`；也可能是 `CLIENT_IP_HEADER` 与实际代理头不一致、`TRUSTED_PROXY_HOPS` 取值位置错误，或代理不在 `TRUSTED_PROXIES`|
|所有请求 429|客户端 IP 未识别，多个用户共享限流桶|
|配对失败|域名、HTTPS 证书、RP ID 或浏览器 Passkey 支持异常|
|写请求 403|能力未启用，或旧页面的 boot/资源/协议标识过期|

查看服务日志：

```bash
journalctl --user -u jmux -f
```

修改配置后执行 `jmux service restart`，不要只刷新浏览器。
