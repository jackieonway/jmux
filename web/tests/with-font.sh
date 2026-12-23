#!/bin/bash
# WSL 下仅为测试进程挂接系统中文字体，不打包或复制字体。
set -eu
font=${JMUX_SC_FONT:-/mnt/c/Windows/Fonts/NotoSansSC-VF.ttf}
test -r "$font"
d=$(mktemp -d /tmp/jmux-font.XXXXXXXX)
trap 'rm -r "$d"' EXIT
ln -s "$font" "$d/SC.ttf"
printf '<fontconfig><include>/etc/fonts/fonts.conf</include><dir>%s</dir><cachedir>%s</cachedir></fontconfig>' "$d" "$d" > "$d/fonts.conf"
FONTCONFIG_FILE="$d/fonts.conf" "$@"
