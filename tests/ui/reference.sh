#!/bin/bash
# 从仓库根调用；安装只解包锁定依赖，构建、浏览器均在无外网命名空间。
set -euo pipefail
umask 077
out=${1:?指定全新私有输出目录}
state() { git --no-optional-locks -C dodomux status --porcelain | sha256sum; }
before=$(state)
tmp=$(mktemp -d /tmp/jmux-ref.XXXXXXXX)
trap 'rm -r -- "$tmp"; test "$(state)" = "$before" || { echo 上游状态变化; exit 1; }' EXIT
mkdir "$tmp"/{src,tools}
git -C dodomux archive 9b0905f | tar -x -C "$tmp/src"
cache=$(npm config get cache)
cli=$(which npm)
(
 export HOME="$tmp" npm_config_cache="$cache" npm_config_ignore_scripts=true npm_config_audit=false npm_config_fund=false
 cd "$tmp/tools"
 npm i --prefer-offline node-linux-x64@24.23.0 playwright@1.66.0-alpha-2026-11-18
 cd ../src
 ../tools/node_modules/node-linux-x64/bin/node "$cli" ci --prefer-offline
)
mkdir -m700 "$out"
bwrap --die-with-parent --new-session --unshare-all --clearenv --proc /proc --dev /dev --tmpfs /tmp \
 --ro-bind /usr/lib /usr/lib --symlink usr/lib /lib --symlink usr/lib64 /lib64 --ro-bind /usr/lib64 /usr/lib64 \
 --ro-bind /usr/bin/dash /bin/sh --ro-bind /usr/share/fonts/truetype /usr/share/fonts/truetype --ro-bind /etc/fonts /etc/fonts \
 --ro-bind /usr/share/fontconfig /usr/share/fontconfig --ro-bind /mnt/c/Windows/Fonts/NotoSansSC-VF.ttf /usr/share/fonts/SC.ttf \
 --ro-bind "$HOME/.cache/ms-playwright/chromium-1255" /browser --ro-bind "$tmp/tools/node_modules" /tools/node_modules \
 --bind "$tmp/src" /src --bind "$out" /output --ro-bind jmux/tests/ui/reference.cjs /tools/reference.cjs \
 --setenv JMUX_SCOPE "${2:-g1}" --setenv HOME /tmp --setenv PATH /tools/node_modules/node-linux-x64/bin:/bin --chdir /src \
 /bin/sh -ec 'test ! -e /run/docker.sock && test ! -e /home && test ! -e /proc/1/root/home || exit 1
 node node_modules/vite/bin/vite.js build && node /tools/reference.cjs'
