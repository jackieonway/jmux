"""Windows 11 离线配额契约。仅使用新建的临时 CLI 目录和本地套接字。"""
import csv
import os
from pathlib import Path
import subprocess
import tempfile
import time

from windows_control import candidate


def run(binary, provider):
    assert os.name == "nt"
    cli = Path(os.environ["LOCALAPPDATA"]) / "Programs/OpenAI/Codex/bin/codex.exe"
    assert cli.is_file()
    with tempfile.TemporaryDirectory(prefix="jq") as folder:
        home = Path(folder)
        socket = home / "app-server-control/app-server-control.sock"
        assert len(str(socket).encode()) < 108
        sid = next(csv.reader(subprocess.check_output(
            ["whoami", "/user", "/fo", "csv", "/nh"], text=True
        ).splitlines()))[-1]
        subprocess.run(["icacls", folder, "/inheritance:r", "/grant:r", f"*{sid}:(OI)(CI)F"],
                       check=True, stdout=subprocess.DEVNULL)
        (home / "config.toml").write_text(
            'check_for_update_on_startup=false\n[analytics]\nenabled=false\n',
            encoding="utf-8",
        )
        if provider:
            (home / "config.toml").write_text(
                'model_provider="fixture"\ncheck_for_update_on_startup=false\n'
                '[analytics]\nenabled=false\n[model_providers.fixture]\nname="fixture"\n'
                'base_url="http://127.0.0.1:1/v1"\nwire_api="responses"\n'
                'requires_openai_auth=false\n', encoding="utf-8",
            )
        env = {k: v for k, v in os.environ.items() if k.upper() in {
            "SYSTEMROOT", "WINDIR", "PATH", "TEMP", "TMP",
        }}
        env.update(HOME=folder, USERPROFILE=folder, LOCALAPPDATA=folder,
                   CODEX_HOME=folder, JMUX_CLI_PATH=str(cli.parent),
                   JMUX_TEST_CODEX_SOCKET=str(socket),
                   OPENAI_BASE_URL="http://127.0.0.1:1/v1",
                   HTTP_PROXY="http://127.0.0.1:1", HTTPS_PROXY="http://127.0.0.1:1")
        if provider:
            env["JMUX_TEST_PROVIDER"] = "1"
        server = subprocess.Popen([cli, "app-server", "--listen", "unix://"],
                                  cwd=folder, env=env, stdin=subprocess.PIPE,
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            for _ in range(100):
                if socket.exists() or server.poll() is not None:
                    break
                time.sleep(.1)
            assert socket.exists() and server.poll() is None
            subprocess.run([binary, "--ignored", "--exact",
                            "windows_quota::tests::isolated_account_quota", "--nocapture"],
                           cwd=folder, env=env, check=True, timeout=30)
        finally:
            server.terminate()
            server.wait(timeout=10)
            server.stdin.close()


if __name__ == "__main__":
    binary = candidate()
    for provider in (False, True):
        run(binary, provider)
