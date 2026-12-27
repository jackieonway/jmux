"""Windows 11 原生任务控制。仅在临时 CODEX_HOME 和回环桩上运行。"""
import argparse
import io
import os
from pathlib import Path
import time

import windows_control


class Delayed(windows_control.Responses):
    def do_POST(self):
        raw = self.rfile.read(int(self.headers.get("content-length", "0")))
        self.rfile = io.BytesIO(raw)
        if b"fixture-wait-for-interrupt" in raw:
            # 留出追问和中断窗口，不依赖真实模型速度。
            time.sleep(8)
        try:
            super().do_POST()
        except ConnectionError:
            if b"fixture-wait-for-interrupt" not in raw:
                raise


if __name__ == "__main__":
    assert os.name == "nt"
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=Path, default=Path(os.environ["LOCALAPPDATA"])
                        / "Programs/OpenAI/Codex/bin/codex.exe")
    parser.add_argument("--long-idle", action="store_true", help="保持空白任务订阅超过五分钟后再发送")
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    assert cli.name.lower() == "codex.exe"
    binary = windows_control.candidate()
    if not args.long_idle:
        for mode in ("steer", "questions", "approval"):
            print(f"电脑端官方 TUI 在途任务，JMux 同轮接续 {mode}", flush=True)
            windows_control.run(binary, cli, True, "codex::runtime::windows_tasks::write_contract",
                                live=mode, extra_env={"JMUX_TASK_WRITE": "1", "JMUX_TERMINAL_WRITE": "0",
                                                     "JMUX_APPROVAL": "1"})
        print("账号模式跨盘符目录绑定与重启后历史隔离", flush=True)
        windows_control.run(binary, cli, True, "codex::runtime::windows_tasks::write_contract",
                            restart=True, extra_env={"JMUX_WORKSPACE_MODE":"account",
                            "JMUX_TASK_WRITE":"1", "JMUX_TERMINAL_WRITE":"1"})
    windows_control.Responses = Delayed
    for read_only, terminal, task in [(0,1,1), (1,1,1), (0,0,1), (0,1,0)]:
        print(f"隔离任务回归 read_only={read_only} terminal={terminal} task={task}", flush=True)
        windows_control.run(binary, cli, True, "codex::runtime::windows_tasks::write_contract",
                            restart=True, timeout=400 if args.long_idle else 75, extra_env={
                                **({"JMUX_TEST_LONG_IDLE": "1"} if args.long_idle else {}),
                                "JMUX_READ_ONLY":str(read_only), "JMUX_TERMINAL_WRITE":str(terminal),
                                "JMUX_TASK_WRITE":str(task), "JMUX_UPLOAD":"1"})
