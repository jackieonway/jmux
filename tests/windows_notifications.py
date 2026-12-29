"""Windows 原生 Codex 完成事件，仅本地模型和测试进程内的推送桩。"""
import argparse
import os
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
    windows_control.run(binary, cli, True, "push::windows_test::codex_contract",
                        extra_env={"JMUX_READ_ONLY":"0","JMUX_PREFERENCES":"1",
                                   "JMUX_TERMINAL_WRITE":"1","JMUX_TASK_WRITE":"1"})
