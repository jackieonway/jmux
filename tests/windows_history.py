"""隔离 Windows 本地模型、控制端点与官方 TUI，用原生 Axum 路由核验浏览。"""
import argparse
import os
from pathlib import Path
from windows_control import candidate, run


if __name__ == "__main__":
    assert os.name == "nt"
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=Path, default=Path(os.environ["LOCALAPPDATA"])
                        / "Programs/OpenAI/Codex/bin/codex.exe")
    cli = parser.parse_args().cli.resolve(strict=True)
    assert cli.name.lower() == "codex.exe"
    binary = candidate()
    for restart in (False, True):
        run(binary, cli, True, "codex::history::windows_history::browse", restart, items=44)
