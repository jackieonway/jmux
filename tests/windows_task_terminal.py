"""在 Windows 普通用户原生控制台运行。只操作隔离夹具生成的测试线程。"""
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
    cli = parser.parse_args().cli.resolve(strict=True)
    assert cli.name.lower() == "codex.exe"
    binary = windows_control.candidate()
    available = subprocess.check_output([binary, "--ignored", "--list"], text=True)
    for case in ["terminal_contract", "home_conflict"]:
        test = f"codex::runtime::windows_tasks::terminal::{case}"
        assert f"{test}: test" in available, "找不到原生测试"
        windows_control.run(binary, cli, True, test,
                            restart=True, extra_env={"JMUX_TERMINAL_WRITE": "1", "JMUX_TASK_WRITE": "1"})
