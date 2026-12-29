# 登录 shell 的 PATH 可能不包含用户级安装目录。
shopt -s nullglob
cli=$(type -P claude)
if [[ $cli != /* || ! -x $cli ]]; then
    cli=
    for path in "$HOME"/{.local/bin,.claude/local,.claude/local/node_modules/.bin,.npm-global/bin,.bun/bin,.volta/bin,.local/share/pnpm}/claude \
        "$HOME"/.nvm/versions/node/*/bin/claude "$HOME"/.local/share/claude/versions/* \
        "$HOME"/{.vscode-server,.vscode-server-insiders,.vscode,.cursor-server,.cursor,.windsurf}/extensions/anthropic.claude-code-*/resources/native-binary/claude; do
        if [[ -f $path && -x $path ]]; then cli=$path; break; fi
    done
fi
[[ -n $cli ]] || exit 44
if (( $# == 0 )); then exit 0; fi
cd -- "${1:-${TMPDIR:-/tmp}}" || exit 45
shift
export PATH="${cli%/*}:$PATH"
exec "$cli" "$@"
