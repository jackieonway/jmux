"""远程控制契约。用临时 CODEX_HOME 下的官方本机代理替代 SSH，不连接真实主机。"""
import argparse
import os
from pathlib import Path
import subprocess

import windows_control

CASE = "codex::remote::live_test::write_contract"
AUTO_CASE = "codex::remote::routes_test::automatic_contract"
MODES = ("steer", "questions", "approval", "stored", "agent", "automatic")


if __name__ == "__main__":
    assert os.name == "nt"
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=Path, default=Path(os.environ["LOCALAPPDATA"])
                        / "Programs/OpenAI/Codex/bin/codex.exe")
    parser.add_argument("--mode", choices=MODES)
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    assert cli.is_file() and cli.name.lower() == "codex.exe"
    binary = windows_control.candidate()
    available = subprocess.check_output([binary, "--ignored", "--list"], text=True)
    assert f"{CASE}: test" in available, "找不到远程控制原生用例"
    for mode in ([args.mode] if args.mode else MODES):
        if mode == "automatic":
            assert f"{AUTO_CASE}: test" in available, "找不到桌面自动发现原生用例"
            print("隔离远程自动发现、目录新建、归档、恢复、确认删除及只读保护", flush=True)
            windows_control.run(
                binary, cli, True, AUTO_CASE, restart=True, items=25,
                extra_env={"JMUX_REMOTE_TEST_PROXY": str(cli), "JMUX_TASK_WRITE": "1",
                           "JMUX_TERMINAL_WRITE": "0"},
            )
            continue
        print(f"桌面官方 TUI 首轮，手机远程路由接续 {mode}", flush=True)
        windows_control.run(
            binary, cli, True, CASE, live=None if mode == "stored" else mode,
            restart=mode == "stored", items=25 if mode == "stored" else 1,
            extra_env={"JMUX_REMOTE_TEST_PROXY": str(cli), "JMUX_TASK_WRITE": "1",
                       "JMUX_APPROVAL": "1", "JMUX_TERMINAL_WRITE": "0"},
        )
