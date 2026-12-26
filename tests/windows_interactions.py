"""Windows 11 目标、审核、原请求和助手问题回归。仅使用临时控制端点。"""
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
    for read_only, approval, task in [(0,1,1), (1,1,1), (0,0,1), (0,1,0)]:
        print(f"隔离交互回归 read_only={read_only} approval={approval} task={task}", flush=True)
        windows_control.run(binary, cli, True, "codex::runtime::windows_interactions::interaction_contract",
                            extra_env={
                                "JMUX_READ_ONLY":str(read_only), "JMUX_TERMINAL_WRITE":"1",
                                "JMUX_APPROVAL":str(approval), "JMUX_TASK_WRITE":str(task)})
