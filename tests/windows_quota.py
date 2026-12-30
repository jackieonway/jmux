"""Windows 11 离线配额契约。仅使用新建的临时 CLI 目录和本地套接字。"""
import csv
from datetime import datetime, timedelta, timezone
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import uuid

from windows_control import candidate


def run(binary, provider):
    assert os.name == "nt"
    cli = Path(os.environ["LOCALAPPDATA"]) / "Programs/OpenAI/Codex/bin/codex.exe"
    cli = Path(os.environ.get("JMUX_TEST_CODEX_CLI", cli))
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
            command = [binary, "--ignored", "--exact",
                       "windows_quota::tests::isolated_account_quota", "--nocapture"]
            subprocess.run(command, env=env, cwd=folder, check=True, timeout=30)
            # 同一官方控制端无法提供额度时，依然应先显示当前目录中的窗口。
            now = datetime.now(timezone.utc)
            day = home / "sessions" / now.strftime("%Y/%m/%d")
            day.mkdir(parents=True, exist_ok=True)
            rollout = day / f"rollout-{now:%Y-%m-%dT%H-%M-%S}-{uuid.uuid4()}.jsonl"
            reset = int(now.timestamp()) + 3600
            limits = {
                "primary": {"used_percent": 23.5, "window_minutes": 300, "resets_at": reset},
                "secondary": {"used_percent": 57, "window_minutes": 10080, "resets_at": reset + 86400},
            }
            event = {"timestamp": now.isoformat(timespec="milliseconds").replace("+00:00", "Z"),
                     "type": "event_msg", "payload": {"type": "token_count", "rate_limits": limits}}
            rollout.write_text(json.dumps(event) + "\n", encoding="utf-8")
            subprocess.run(command, env=dict(env, JMUX_TEST_ROLLOUT="1"), cwd=folder,
                           check=True, timeout=30)
            # 旧记录不能阻断实时查询。未登录时仍可显示上次采集时间和查询失败原因。
            event["timestamp"] = (now - timedelta(minutes=16)).isoformat(timespec="milliseconds")
            rollout.write_text(json.dumps(event) + "\n", encoding="utf-8")
            subprocess.run(command, env=dict(env, JMUX_TEST_ROLLOUT="stale"), cwd=folder,
                           check=True, timeout=30)
        finally:
            server.terminate()
            server.wait(timeout=10)
            server.stdin.close()


if __name__ == "__main__":
    binary = candidate()
    for provider in (False, True):
        run(binary, provider)
