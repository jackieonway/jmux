"""在 Windows 原生普通账号运行 python -X utf8 tests/windows_control.py。

仅在临时 CODEX_HOME 启动单独服务，不连接日常控制端点或在线模型。
"""
import argparse
import csv
import http.server
import threading
import uuid
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time


def candidate():
    result = subprocess.check_output([
        "cargo", "test", "--offline", "--locked", "--bin", "jmux",
        "-j", os.environ.get("CARGO_BUILD_JOBS", "1"), "--no-run", "--message-format=json",
    ], text=True)
    return next(row["executable"] for row in map(json.loads, result.splitlines())
                if row.get("executable") and row["target"]["name"] == "jmux")


class Responses(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", "0")))
        if self.server.live == "agent" and b"fixture-mobile-start" in body:
            self.server.child_ready.touch()
            self.server.release.wait(45)
            return
        if b"fixture-live-handoff" in body and self.server.live == "steer":
            # 第一轮由电脑上的官方客户端发起。保持请求在途，直至另一客户端中断。
            self.server.in_flight.set()
            self.server.release.wait(45)
            return
        if not self.path.startswith("/v1/responses"):
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def send(kind, **values):
            data = json.dumps(dict(values, type=kind))
            self.wfile.write(f"event: {kind}\ndata: {data}\n\n".encode())
            self.wfile.flush()

        send("response.created", response=dict(id=str(uuid.uuid4()), status="in_progress", output=[]))
        if self.server.live == "agent" and not self.server.in_flight.is_set() and b"fixture-live-handoff" in body:
            self.server.in_flight.set()
            # 先让测试驱动取得父线程标识，再由官方服务执行真实的子线程创建。
            assert self.server.parent_ready.wait(15), "未取得隔离父会话"
            item = dict(type="function_call", id="fc_agent", call_id="fixture_agent",
                        name="spawn_agent", arguments=json.dumps({"message": "fixture-child"}))
            for tool in json.loads(body)["tools"]:
                if tool.get("type") == "namespace" and any(t.get("name") == "spawn_agent" for t in tool.get("tools", [])):
                    item["namespace"] = tool["name"]
                    break
            send("response.output_item.added", output_index=0, item=item)
            send("response.output_item.done", output_index=0, item=item)
            send("response.completed", response=dict(id="resp_agent", status="completed", output=[item]))
            return
        if self.server.live in ("approval", "questions") and b"fixture-live-handoff" in body:
            if not self.server.in_flight.is_set():
                if self.server.live == "questions":
                    name = "request_user_input"
                    args = {"questions": [{"id": "color", "header": "Color", "question": "Choose",
                                           "options": [{"label": "Blue", "description": "Sky"},
                                                       {"label": "Green", "description": "Grass"}]}]}
                else:
                    # 只验证取消，测试不批准命令。
                    tools = [t.get("name") for t in json.loads(body)["tools"]]
                    name = "exec_command" if "exec_command" in tools else "shell_command"
                    args = {"cmd" if name == "exec_command" else "command": "Write-Output jmux-fixture",
                            "sandbox_permissions": "require_escalated", "justification": "fixture"}
                item = dict(type="function_call", id="fc_fixture", call_id="fixture_ask",
                            name=name, arguments=json.dumps(args))
                send("response.output_item.added", output_index=0, item=item)
                send("response.output_item.done", output_index=0, item=item)
                send("response.completed", response=dict(id="resp_fixture", status="completed", output=[item]))
                self.server.in_flight.set()
                return
            for entry in json.loads(body)["input"]:
                if entry.get("call_id") == "fixture_ask" and entry.get("type") == "function_call_output":
                    self.server.answers.append(entry["output"])
        outputs = []
        for index in range(getattr(self.server, "fixture_items", 1)):
            rid = str(uuid.uuid4())
            item = dict(type="message", id=rid, role="assistant",
                        content=[dict(type="output_text", text="fixture")])
            outputs.append(item)
            send("response.output_item.added", output_index=index, item=dict(item, content=[]))
            send("response.output_text.delta", output_index=index, content_index=0, item_id=rid, delta="fixture")
            send("response.output_item.done", output_index=index, item=item)
        send("response.completed", response=dict(id=rid, status="completed", output=outputs))


def run(binary, cli, trusted, case="codex::windows_control::isolated_control", restart=False, items=1, extra_env=None, timeout=75, live=None):
    base = Path(tempfile.mkdtemp(prefix="jp"))
    home = base / "h"
    home.mkdir()
    workspace = base / "work" if case.endswith(("::write_contract", "::terminal_contract", "::recovery_contract", "::automatic_contract")) else home
    workspace.mkdir(exist_ok=True)
    sock = home / "app-server-control" / "app-server-control.sock"
    server = terminal = None
    model = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Responses)
    model.fixture_items = items
    model.live = live
    model.child_ready = workspace / "child_ready"
    model.answers = []
    model.in_flight = threading.Event()
    model.parent_ready = threading.Event()
    model.release = threading.Event()
    threading.Thread(target=model.serve_forever, daemon=True).start()
    port = model.server_port
    try:
        assert len(str(sock).encode()) < 108, "请使用较短的本地临时目录"
        sid = next(csv.reader(subprocess.check_output(
            ["whoami", "/user", "/fo", "csv", "/nh"], text=True
        ).splitlines()))[-1]
        acl = ["icacls", str(home), "/inheritance:r", "/grant:r", f"*{sid}:(OI)(CI)F"]
        subprocess.run(acl, check=True, stdout=subprocess.DEVNULL)
        (home / "config.toml").write_text(f"""model_provider = "fixture"
model = "gpt-5"
check_for_update_on_startup = false
approval_policy = "{'on-request' if live == 'approval' else 'never'}"
{'features.default_mode_request_user_input = true' if live == 'questions' else ''}
sandbox_mode = "read-only"
[analytics]
enabled = false
[projects.'{workspace}']
trust_level = "trusted"
[model_providers.fixture]
name = "fixture"
base_url = "http://127.0.0.1:{port}/v1"
requires_openai_auth = false
wire_api = "responses"
request_max_retries = 0
stream_max_retries = 0
""", encoding="utf-8")
        env = {k: v for k, v in os.environ.items() if k.upper() in {
            "SYSTEMROOT", "WINDIR", "LOCALAPPDATA", "PATH", "TEMP", "TMP",
        }}
        env.update(JMUX_DATA_DIR=str(base / "private"), CODEX_HOME=str(home), USERPROFILE=str(home), HOME=str(home),
                   OPENAI_BASE_URL=f"http://127.0.0.1:{port}/v1", NO_PROXY="127.0.0.1,localhost",
                   HTTP_PROXY="http://127.0.0.1:1", HTTPS_PROXY="http://127.0.0.1:1")
        def start():
            nonlocal server
            server = subprocess.Popen([cli, "app-server", "--listen", "unix://"],
                                      env=env, cwd=workspace, stdin=subprocess.PIPE,
                                      stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            for _ in range(100):
                if sock.exists() or server.poll() is not None:
                    break
                time.sleep(.1)
            assert sock.exists() and server.poll() is None, "隔离控制端点启动失败"
        start()
        env.update(JMUX_TEST_CODEX_SOCKET=str(sock), JMUX_CLI_PATH=str(cli.parent))
        if not trusted:
            # 新版启动时重设控制目录 ACL。在临时端点就绪后增加校验器未接受的
            # OWNER RIGHTS 项，仍然仅限所有者，无需授权其他账号。
            assert not sock.parent.is_symlink() and not sock.parent.is_junction()
            subprocess.run(["icacls", str(sock.parent), "/grant", "*S-1-3-4:R"],
                           check=True, stdout=subprocess.DEVNULL)
            env["JMUX_TEST_UNTRUSTED"] = "1"
        else:
            # 先由独立的官方 TUI 创建线程。接续用例保留第一轮，其余用例等待完成。
            if live:
                assert not restart and case.endswith("::write_contract")
                env["JMUX_TEST_LIVE_TUI"] = live
            startup = subprocess.STARTUPINFO()
            startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
            startup.wShowWindow = 0
            seed = workspace
            if case.endswith("::automatic_contract"):
                seed = workspace / "temporary-worktree"
                seed.mkdir()
            terminal = subprocess.Popen(
                [cli, "--remote", "unix://", "--no-alt-screen",
                 "fixture-live-handoff" if live else "fixture-seed"],
                env=env, cwd=seed, creationflags=subprocess.CREATE_NEW_CONSOLE,
                startupinfo=startup,
            )
            for _ in range(200):
                assert terminal.poll() is None, "外部 CLI 提前退出"
                files = list(home.glob("sessions/*/*/*/*.jsonl"))
                if len(files) == 1 and (model.in_flight.is_set() if live else b'task_complete' in files[0].read_bytes()):
                    break
                time.sleep(.1)
            if live:
                assert model.in_flight.is_set(), "电脑端未发出请求"
            assert len(files) == 1, "没有可核对的外部线程"
            env["JMUX_TEST_CODEX_THREAD"] = str(uuid.UUID(files[0].stem[-36:]))
            model.parent_ready.set()
            print("外部 CLI 已创建线程", flush=True)
            if restart:
                terminal.terminate()
                terminal.wait(timeout=10)
                terminal = None
                server.terminate()
                server.wait(timeout=10)
                server.stdin.close()
                server = None
                # 上次进程退出后 AF_UNIX 文件可能仍在，不能用旧文件判断新服务就绪。
                sock.unlink(missing_ok=True)
                start()
                env["JMUX_TEST_STORED"] = "1"
        env["JMUX_WORKSPACE_HOME"] = str(workspace)
        if extra_env:
            env.update(extra_env)
        if case.endswith("::recovery_contract"):
            env["CLAUDE_CONFIG_DIR"] = str(home / "cc")
            env["JMUX_CLI_PATH"] = os.pathsep.join([str(home), str(cli.parent)])
        env["TMP"] = env["TEMP"] = str(base)
        subprocess.run([binary, "--ignored", "--exact",
                        case, "--nocapture", "--test-threads=1"],
                       env=env, cwd=workspace, check=True, timeout=180 if case.endswith("::recovery_contract") else timeout)
        if live:
            assert terminal.poll() is None, "接续时电脑端不应退出"
            if live == "questions":
                assert len(model.answers) == 1
                assert json.loads(model.answers[0]) == {"answers": {"color": {"answers": ["Blue"]}}}
    finally:
        model.release.set()
        if terminal is not None:
            terminal.terminate()
            terminal.wait(timeout=10)
        model.shutdown()
        model.server_close()
        if server is not None:
            server.terminate()
            server.wait(timeout=10)
            server.stdin.close()
        for attempt in range(30):
            try:
                shutil.rmtree(base)
                break
            except PermissionError:
                if attempt == 29:
                    raise
                time.sleep(.2)


if __name__ == "__main__":
    assert os.name == "nt"
    exe = candidate()
    args = argparse.ArgumentParser()
    args.add_argument("--cli", type=Path,
                      default=Path(os.environ["LOCALAPPDATA"]) / "Programs/OpenAI/Codex/bin/codex.exe")
    codex = args.parse_args().cli.resolve(strict=True)
    assert codex.name.lower() == "codex.exe"
    subprocess.run([exe, "missing_or_untrusted"], check=True)
    run(exe, codex, False)
    run(exe, codex, True)
