"""在 Windows 普通用户原生控制台运行。复验独立代理重启、崩溃与停止。"""
import argparse
import os
import subprocess
from pathlib import Path

import windows_control

if __name__ == "__main__":
    assert os.name == "nt"
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=Path, default=Path(os.environ["LOCALAPPDATA"])
                        / "Programs/OpenAI/Codex/bin/codex.exe")
    parser.add_argument("--agent", type=Path, help="本地候选 jmux.exe，复验非测试代理")
    parser.add_argument("--previous", type=Path, help="旧版 jmux.exe，复验数据库回退兼容")
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    assert cli.name.lower() == "codex.exe"
    binary = windows_control.candidate()
    available = subprocess.check_output([binary, "--ignored", "--list"], text=True)
    test = "windows_sessions::agent::recovery::tests::recovery_contract"
    assert f"{test}: test" in available, "找不到原生测试"
    options = {"JMUX_TERMINAL_WRITE": "1", "JMUX_TASK_WRITE": "1", "JMUX_PREFERENCES": "1"}
    for executable, key in [(args.agent,"JMUX_TEST_AGENT_BINARY"), (args.previous,"JMUX_TEST_PREVIOUS")]:
        if executable:
            path = executable.resolve(strict=True)
            assert path.name.lower() == "jmux.exe"
            options[key] = str(path)
    windows_control.run(binary, cli, True, test, restart=True, extra_env=options)
