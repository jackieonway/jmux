#!/usr/bin/env bash
# JMux one-line installer and deployment guide.
set -Eeuo pipefail

REPO="${JMUX_REPO:-jackieonway/jmux}"
VERSION="${JMUX_VERSION:-latest}"
RELEASES_API="https://api.github.com/repos/$REPO/releases"
INSTALL_DIR="${JMUX_INSTALL_DIR:-/usr/local/bin}"
BIN="$INSTALL_DIR/jmux"
FORCE="${JMUX_FORCE:-0}"

info() { printf '\n\033[1;36m==>\033[0m %s\n' "$*"; }
ok()   { printf '\033[1;32m[OK]\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33m[WARN]\033[0m %s\n' "$*" >&2; }
die()  {
  printf '\033[1;31m[ERROR]\033[0m %s\n' "$*" >&2
  printf '\n修复建议：\n'
  printf '  1. 查看部署文档：https://github.com/%s/blob/main/docs/DEPLOYMENT.md\n' "$REPO"
  printf '  2. 检查 GitHub Release：https://github.com/%s/releases\n' "$REPO"
  printf '  3. 若反复失败，带上完整终端输出提交 Issue。\n'
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || die "缺少命令：$1。请先安装：$2"
}

check_prerequisites() {
  need_cmd curl 'curl'
  need_cmd tar 'tar'
  need_cmd sha256sum 'coreutils'
  need_cmd uname 'coreutils'
  need_cmd mktemp 'coreutils'
}

detect_arch() {
  local m
  m="$(uname -m)"
  case "$m" in
    x86_64|amd64) echo x86_64 ;;
    aarch64|arm64) echo aarch64 ;;
    armv7l|armv7) echo armv7 ;;
    riscv64) echo riscv64 ;;
    *) die "不支持的 CPU 架构：$m。当前支持 x86_64、aarch64、armv7、riscv64。" ;;
  esac
}

detect_os() {
  case "$(uname -s)" in
    Linux) ;;
    MINGW*|MSYS*|CYGWIN*) die "Windows 原生环境不支持。请使用 WSL2 Ubuntu。" ;;
    Darwin) die "macOS 不支持。请改用 Linux/WSL2 主机或虚拟机。" ;;
    *) die "未知系统：$(uname -s)。JMux 当前只支持 Linux。" ;;
  esac
}

resolve_version() {
  if [[ "$VERSION" != "latest" ]]; then
    echo "$VERSION"
    return
  fi
  curl -fsSL "$RELEASES_API/latest" \
    | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' \
    | head -n1
}

download_release() {
  local version="$1" asset="jmux-linux-$ARCH.tar.gz" base
  base="https://github.com/$REPO/releases/download/$version"
  TMP="$(mktemp -d)"
  trap 'rm -rf "$TMP"' EXIT

  info "下载 $asset ($version)"
  curl -fL --retry 3 "$base/$asset" -o "$TMP/$asset" \
    || die "下载失败：$base/$asset。请确认 tag $version 已发布且包含 $asset。"

  info "下载 SHA256SUMS"
  curl -fL --retry 3 "$base/SHA256SUMS" -o "$TMP/SHA256SUMS" \
    || die "下载失败：$base/SHA256SUMS。请确认 Release 包含校验文件。"

  info "校验 SHA256"
  (
    cd "$TMP"
    sha256sum --check --ignore-missing SHA256SUMS
  ) || die "SHA256 校验失败。不要继续安装；请重新下载或联系发布者。"

  info "解压"
  tar -xzf "$TMP/$asset" -C "$TMP"
  PKG_DIR="$TMP/jmux-linux-$ARCH"
  [[ -x "$PKG_DIR/jmux" ]] || die "压缩包缺少可执行文件 jmux。"
}

install_binary() {
  if [[ -e "$BIN" && "$FORCE" != "1" ]]; then
    warn "$BIN 已存在。设置 JMUX_FORCE=1 可覆盖。"
    echo "保留现有二进制，继续配置检查。"
    return
  fi

  info "安装到 $BIN"
  if [[ -w "$INSTALL_DIR" ]]; then
    install -m 0755 "$PKG_DIR/jmux" "$BIN"
  else
    need_cmd sudo 'sudo'
    sudo install -m 0755 "$PKG_DIR/jmux" "$BIN"
  fi
  "$BIN" version || die "jmux version 执行失败，二进制可能不兼容当前系统。"
}

check_environment() {
  need_cmd tmux 'tmux'
  command -v systemctl >/dev/null 2>&1 || warn "未检测到 systemctl；将跳过服务安装。"
  if [[ -n "${WSL_DISTRO_NAME:-}" ]]; then
    ok "检测到 WSL2：$WSL_DISTRO_NAME"
  fi
}

prompt() {
  local label="$1" default="${2:-}" value
  if [[ -n "$default" ]]; then
    read -r -p "$label [$default]: " value
    echo "${value:-$default}"
  else
    read -r -p "$label: " value
    echo "$value"
  fi
}

setup_config() {
  local origin rp_id port client_ip_header proxy_hops trusted_proxies service_flag
  info "初始化配置"
  origin="$(prompt '公网 HTTPS 域名，例如 https://jmux.example.com' "${PUBLIC_ORIGIN:-}")"
  [[ "$origin" =~ ^https://[A-Za-z0-9.-]+(:[0-9]+)?/?$ ]] \
    || die "PUBLIC_ORIGIN 必须是 https://域名[:端口]，不能是 IP，不能带路径。"
  rp_id="$(prompt 'WebAuthn RP ID，通常与域名相同' "${RP_ID:-${origin#https://}}")"
  port="$(prompt '本机监听端口' "${SERVER_PORT:-3001}")"
  client_ip_header="$(prompt '客户端 IP 头（none|x-forwarded-for|x-real-ip|cf-connecting-ip）' "${CLIENT_IP_HEADER:-x-forwarded-for}")"
  proxy_hops="$(prompt 'TRUSTED_PROXY_HOPS（通常 1）' "${TRUSTED_PROXY_HOPS:-1}")"
  trusted_proxies="$(prompt '非 loopback 部署时可信代理 IP/CIDR，留空表示同机反代' "${TRUSTED_PROXIES:-}")"
  service_flag="--no-service"
  if command -v systemctl >/dev/null 2>&1 && [[ "${JMUX_NO_SERVICE:-0}" != "1" ]]; then
    if [[ "$(prompt '安装 systemd 用户服务？y/N' "${JMUX_SERVICE:-N}")" =~ ^[Yy]$ ]]; then
      service_flag="--service"
    fi
  fi

  local args=(
    setup --yes
    --origin "$origin"
    --rp-id "$rp_id"
    --port "$port"
    --client-ip-header "$client_ip_header"
    --proxy-hops "$proxy_hops"
    "$service_flag"
  )
  if [[ -n "$trusted_proxies" ]]; then
    args+=(--trusted-proxies "$trusted_proxies")
  fi
  if [[ "$trusted_proxies" != "" ]]; then
    args+=(--host 0.0.0.0)
  fi

  "$BIN" "${args[@]}" \
    || die "jmux setup 失败。检查域名、RP_ID、端口、代理地址和 ~/.jmux/jmux.env。"

  ok "配置完成：$HOME/.jmux/jmux.env"
  cat <<'TIP'

下一步必须配置反向代理：
- Caddy/nginx/frp 必须转发原始 Host。
- 必须转发 X-Forwarded-Proto: https。
- 若使用 X-Forwarded-For，需与上面的 CLIENT_IP_HEADER 一致。
- WebSocket /ws 和 /shell 必须允许 Upgrade。

部署示例见：
TIP
  printf '  https://github.com/%s/blob/main/docs/DEPLOYMENT.md\n' "$REPO"
}

run_doctor() {
  info "运行 jmux doctor"
  "$BIN" doctor || die "doctor 未通过。按上面输出的 warn/fail 项修正配置与数据库。"
}

detect_client_ip() {
  info "客户端 IP 归因检查"
  command -v jq >/dev/null 2>&1 || {
    warn "未安装 jq，跳过自动解析。请手动检查 /health/probe。"
    return
  }
  local origin source
  origin="$(sed -n 's/^PUBLIC_ORIGIN=//p' "$HOME/.jmux/jmux.env" | head -n1)"
  if [[ -z "$origin" ]]; then
    warn "未找到 PUBLIC_ORIGIN，跳过 /health/probe。"
    return
  fi
  source="$(curl -fsSL "$origin/health/probe" 2>/dev/null | jq -r '.clientIpSource // "unknown"')" \
    || {
      warn "无法访问 $origin/health/probe。请检查反向代理、HTTPS 和 WSS 配置。"
      return
    }
  case "$source" in
    header) ok "clientIpSource=header，客户端 IP 归因正常。" ;;
    socket) warn "clientIpSource=socket，当前使用直连来源；若前面有代理，请检查 X-Forwarded-For。" ;;
    unresolved)
      warn "clientIpSource=unresolved。若这是单用户环境可接受；否则设置 CLIENT_IP_HEADER=x-forwarded-for、TRUSTED_PROXY_HOPS=1，并确认代理确实转发 XFF。"
      ;;
    *) warn "clientIpSource=$source，请检查 /health/probe。" ;;
  esac
}

print_pairing() {
  info "配对"
  echo "请在服务器终端运行："
  echo "  $BIN pair"
  echo "然后在手机打开你的 HTTPS 域名，5 分钟内完成 Passkey 配对。"
  echo "配对码和二维码不要写入日志、聊天或报告。"
}

main() {
  check_prerequisites
  detect_os
  ARCH="$(detect_arch)"
  ok "目标架构：$ARCH"

  VERSION="$(resolve_version)"
  [[ -n "$VERSION" ]] || die "无法获取最新版本。检查网络或设置 JMUX_VERSION=vX.Y.Z。"
  ok "版本：$VERSION"

  download_release "$VERSION"
  install_binary
  check_environment
  setup_config
  run_doctor
  detect_client_ip
  print_pairing

  info "安装结束"
  echo "验证命令："
  echo "  $BIN status"
  echo "  $BIN doctor"
  echo "  curl -s https://你的域名/health/probe | jq"
}

main "$@"
