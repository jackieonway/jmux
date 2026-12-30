"""Windows 11 同轮接续。图形模式只在获准进行桌面首次设置的独立测试账号手工执行。"""
import csv
import ctypes
import http.server
import io
import json
import os
from pathlib import Path
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import uuid

import windows_control

# 只调用本次新进程的可访问性控件。无全局按键、坐标点击、剪贴板或截图。
UI = r"""
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$id = [int]$env:TEST_GUI_PID
$p = Get-CimInstance Win32_Process -Filter "ProcessId=$id"
if ($p.Name -ne "ChatGPT.exe" -or !$p.CommandLine.Contains("--user-data-dir=$env:JMUX_TEST_DESKTOP_PROFILE")) {exit 7}
$element = [System.Windows.Automation.AutomationElement]
$condition = [System.Windows.Automation.PropertyCondition]::new($element::ProcessIdProperty,$id)
function Select-TestButton($items,$label) {
    @($items | Where-Object { $_.Current.ControlType.ProgrammaticName -eq "ControlType.Button" -and $_.Current.Name -eq $label })
}
$invoke = [System.Windows.Automation.InvokePattern]::Pattern
for ($i=0;$i -lt 120;$i++) {
    Start-Sleep -Milliseconds 500
    $wins=$element::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children,$condition)
    foreach($win in $wins){
        $items=$win.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
        $skip = @(Select-TestButton $items "Skip")
        if ($skip.Count -eq 1 -and ($items.Current.Name -contains "What type of work do you do?")) {
            $skip[0].GetCurrentPattern($invoke).Invoke();Start-Sleep -Seconds 2
            continue
        }
        if (!($items.Current.Name -contains "fixture")) {continue}
        $edit=@($items|Where-Object {$_.Current.ControlType.ProgrammaticName -eq "ControlType.Edit" -and $_.Current.Name -eq "Work with ChatGPT"})
        $send=@(Select-TestButton $items "Send")
        if ($edit.Count -ne 1 -or $send.Count -ne 1) {continue}
        $field=$edit[0].GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        if ($field.Current.Value.Trim()) {exit 8}
        $field.SetValue("fixture-live-handoff")
        Start-Sleep -Seconds 1
        if ($field.Current.Value -ne "fixture-live-handoff" -or !$send[0].Current.IsEnabled) {exit 9}
        $send[0].GetCurrentPattern($invoke).Invoke()
        exit 0
    }
}
exit 10
"""


class Model(windows_control.Responses):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", 0)))
        if b"fixture-live-handoff" in body:
            self.server.pending.set()
            self.server.release.wait(60)
            return
        self.rfile = io.BytesIO(body)
        super().do_POST()


def start_auto(root, launcher, env, work, sock, tray=False, stale=None):
    # 与普通启动相同，只在临时私有目录初始化配置。端口由系统分配，不使用现有配对设备。
    with socket.socket() as local:
        local.bind(("127.0.0.1", 0))
        port = str(local.getsockname()[1])
        subprocess.run([launcher, "setup", "--no-service", "--origin", "https://jmux.test",
                        "--rp-id", "jmux.test", "--host", "127.0.0.1", "--port", port,
                        "--workspace", work, "--terminal-write", "0"],
                       cwd=work, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                       check=True, timeout=20)
    log_path = root/"launch.log"
    args = ["tray", "--native", "--autostart"] if tray else ["start"]
    launch_env = dict(env, JMUX_TASK_WRITE="1", JMUX_TERMINAL_WRITE="0")
    if not tray:
        launch_env["JMUX_CODEX_DESKTOP"] = "1" if stale is None else "0"
    with log_path.open("wb") as log:
        app = subprocess.Popen([launcher, *args], cwd=work, env=launch_env,
                               stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT,
                               creationflags=subprocess.CREATE_NO_WINDOW)
    deadline = time.monotonic() + 40
    while time.monotonic() < deadline:
        assert app.poll() is None, "jmux start 提前退出"
        output = log_path.read_text(encoding="utf-8", errors="replace")
        if stale is not None and "已启动 Codex 本地共享服务。" in output:
            assert sock.stat().st_ino != stale
            return app, None
        pid = re.search(r"桌面启动进程 PID=([1-9][0-9]*)\n", output)
        if pid and sock.exists() and f"listening on http://127.0.0.1:{port}\n" in output:
            return app, int(pid.group(1))
        time.sleep(.1)
    if stale is not None:
        raise AssertionError("jmux start 未恢复异常退出留下的控制端点")
    raise AssertionError("jmux start 未同时确认本机监听、隔离控制端点及桌面启动进程")


def check_tray_exit(app, pid, win, job, sock, close_desktop):
    import windows_tray as tray
    win.OpenProcess.restype = ctypes.c_void_p
    desktop = ctypes.c_void_p(win.OpenProcess(0x101000, 0, pid))
    assert desktop.value
    try:
        member = ctypes.c_int()
        assert win.IsProcessInJob(desktop, job, ctypes.byref(member)) and member.value
        hwnd = tray.wait(lambda: tray.windows(app.pid))[0]
        tray.invoke(hwnd, 109)
        toggle = tray.wait(lambda: tray.user.GetDlgItem(hwnd, 215))
        assert tray.user.SendMessageW(toggle, 0xf0, 0, 0) == 1
        close = tray.user.GetDlgItem(hwnd, 216)
        assert close and tray.user.SendMessageW(close, 0xf0, 0, 0) == 0
        if close_desktop:
            tray.user.SendMessageW(close, 0xf5, 0, 0)
            tray.invoke(hwnd, 201)
            tray.wait(lambda: "设置已生效" in tray.text(hwnd, 112))
        tray.invoke(hwnd, 111)
        tray.wait(lambda: tray.user.GetDlgItem(hwnd, 402))
        # 等本次控制端点真正收到首个共享响应，首次启动可能仍在加载桌面。
        win.CreateFileW.restype = win.OpenMutexW.restype = ctypes.c_void_p
        endpoint = ctypes.c_void_p(win.CreateFileW(str(sock), 0x80, 7, None, 3, 0x200000, None))
        info = (ctypes.c_uint32 * 13)()
        try:
            assert win.GetFileInformationByHandle(endpoint, ctypes.byref(info))
        finally:
            win.CloseHandle(endpoint)
        generation = [info[i] for i in (7, 11, 12, 2, 1)]
        marker = tray.wait(lambda: win.OpenMutexW(0x100000, 0, rf"Local\JMux.Codex.{generation}"), 55)
        win.CloseHandle(ctypes.c_void_p(marker))
        # 再点一次打开，单实例转交不能覆盖首次启动的桌面身份。
        tray.invoke(hwnd, 402)
        tray.wait(lambda: "桌面已接入" in tray.text(hwnd, 107), 35)
        assert tray.user.PostMessageW(hwnd, 0x10, 0, 0)
        time.sleep(.5)
        assert app.poll() is None and win.WaitForSingleObject(desktop, 0) == 258
        tray.invoke(hwnd, 102)
        assert app.wait(45) == 0
        assert win.WaitForSingleObject(desktop, 5000) == (0 if close_desktop else 258)
        print("托盘默认共享、重复打开、收起和退出后" + ("关闭" if close_desktop else "保留") + "共享桌面通过", flush=True)
    finally:
        win.CloseHandle(desktop)


def run(root, binary, launcher, mode):
    # 独立子进程组。测试失效或退出时只回收本组内的桌面、服务和代理。
    win = ctypes.WinDLL("kernel32", use_last_error=True)
    win.CreateJobObjectW.restype = ctypes.c_void_p
    job = ctypes.c_void_p(win.CreateJobObjectW(None, None))
    info = ctypes.create_string_buffer(144)
    struct.pack_into("I", info, 16, 0x2000)  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    if not win.SetInformationJobObject(job, 9, info, 144) or not win.AssignProcessToJobObject(job, ctypes.c_void_p(-1)):
        raise ctypes.WinError(ctypes.get_last_error())
    home, data, work = root/"c", root/"d", root/"work"
    for sub in [home, data, work, root/"home", root/"r", root/"l", root/"temp"]:
        sub.mkdir()
    sock = home/"app-server-control/app-server-control.sock"
    assert len(str(sock).encode()) < 108
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model)
    server.pending = threading.Event()
    server.release = threading.Event()
    server.live = None
    threading.Thread(target=server.serve_forever, daemon=True).start()
    (home/"config.toml").write_text(f"""model_provider = "fixture"
model = "gpt-5"
approval_policy = "never"
sandbox_mode = "read-only"
check_for_update_on_startup = false
[analytics]
enabled = false
[model_providers.fixture]
name = "fixture"
requires_openai_auth = false
base_url = "http://127.0.0.1:{server.server_port}/v1"
wire_api = "responses"
""", encoding="utf-8")
    env = {k:v for k,v in os.environ.items() if k.upper() in {
        "WINDIR","SYSTEMROOT","PATH","COMSPEC","SYSTEMDRIVE","PATHEXT","PROGRAMDATA","PROGRAMFILES",
        "PROGRAMFILES(X86)","NUMBER_OF_PROCESSORS","PROCESSOR_ARCHITECTURE","USERNAME","USERDOMAIN"}}
    system = Path(env["SYSTEMROOT"])
    env["PATH"] = os.pathsep.join(map(str, [system/"System32", system]))
    env.update(USERPROFILE=str(root/"home"), HOME=str(root/"home"), LOCALAPPDATA=str(root/"l"),
               APPDATA=str(root/"r"), TEMP=str(root/"temp"), TMP=str(root/"temp"),
               CODEX_ELECTRON_USER_DATA_PATH=str(data), CODEX_HOME=str(home), HTTP_PROXY="http://127.0.0.1:1",
               HTTPS_PROXY="http://127.0.0.1:1", NO_PROXY="127.0.0.1,localhost",
               JMUX_DATA_DIR=str(root/"private"), JMUX_WORKSPACE_HOME=str(work), JMUX_TEST_DESKTOP_PROFILE=str(data))
    if mode == "recovery":
        cli = Path(os.environ["JMUX_TEST_RECOVERY_CLI"])
        env["JMUX_CLI_PATH"] = str(cli.parent)
        def reject_duplicate():
            result = subprocess.run([launcher, "codex-desktop", "serve"], env=env, cwd=work,
                                    capture_output=True, timeout=10)
            assert result.returncode != 0
        # 非桌面程序无权通过缺少输入管道的配置查询入口转发启动参数。
        probe = subprocess.run([launcher, "app-server", "--print-startup-config"],
                               env=dict(env, JMUX_DESKTOP_LINK="[0,0,0,0,0]"), cwd=work,
                               stdin=subprocess.DEVNULL, capture_output=True, timeout=10)
        assert probe.returncode != 0 and not probe.stdout and b"pipe verification failed" in probe.stderr
        sock.parent.mkdir()
        sock.write_bytes(b"keep")
        reject_duplicate()
        assert sock.read_bytes() == b"keep"
        sock.unlink()
        sock.parent.rmdir()
        with subprocess.Popen([cli, "app-server", "--listen", "unix://"], env=env, cwd=work,
                              stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as old:
            try:
                for _ in range(120):
                    if sock.exists() or old.poll() is not None:
                        break
                    time.sleep(.1)
                stale = sock.stat().st_ino
                reject_duplicate()
                assert old.poll() is None and sock.stat().st_ino == stale
            finally:
                old.kill()
        assert sock.stat().st_ino == stale
        # 仅对临时目录添加 OWNER RIGHTS，验证拒绝连接仍不足以跳过归属校验。
        subprocess.run(["icacls", sock.parent, "/grant", "*S-1-3-4:R"], check=True, stdout=subprocess.DEVNULL)
        reject_duplicate()
        assert sock.stat().st_ino == stale
        subprocess.run(["icacls", sock.parent, "/remove:g", "*S-1-3-4"], check=True, stdout=subprocess.DEVNULL)
        app, _ = start_auto(root, launcher, env, work, sock, stale=stale)
        current = sock.stat().st_ino
        reject_duplicate()
        assert app.poll() is None and sock.stat().st_ino == current
        print("普通文件、活跃端点、不可信权限保护和异常退出后的共享服务恢复通过", flush=True)
        return
    if mode == "tray-occupied":
        import windows_tray as tray
        with subprocess.Popen([launcher, "codex-desktop", "serve"], cwd=work, env=env,
                              stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                              creationflags=subprocess.CREATE_NO_WINDOW) as old:
            try:
                tray.wait(sock.exists, 20)
                original = sock.stat().st_ino
                app, pid = start_auto(root, launcher, env, work, sock, True)
                isolated = tray.wait(lambda: next((home/"jmux-control").glob("*.sock"), None), 35)
                check_tray_exit(app, pid, win, job, isolated, True)
                assert old.poll() is None and sock.stat().st_ino == original
                print("默认服务仍在线，共享桌面已使用独立端点", flush=True)
            finally:
                old.terminate()
        return
    if mode in ("auto", "auto-gui", "tray-exit", "tray-keep"):
        app, pid = start_auto(root, launcher, env, work, sock, mode.startswith("tray-"))
        if mode.startswith("tray-"):
            check_tray_exit(app, pid, win, job, sock, mode == "tray-exit")
            return
        print("jmux start 已监听回环端口并创建隔离控制端点和桌面启动进程", flush=True)
        if mode == "auto":
            return
    else:
        app = subprocess.Popen([launcher,"codex-desktop","serve"], env=env, cwd=work,
                               stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                               creationflags=subprocess.CREATE_NO_WINDOW)
        for _ in range(120):
            if sock.exists() or app.poll() is not None:
                break
            time.sleep(.1)
        assert sock.exists() and app.poll() is None
        duplicate = subprocess.run([launcher, "codex-desktop", "serve"], cwd=work, env=env,
                                   capture_output=True, timeout=8)
        assert duplicate.returncode != 0 and app.poll() is None and sock.exists()
        fake = subprocess.run([launcher, "app-server"], cwd=work, input=b"{}\n", capture_output=True, timeout=8,
                              env=dict(env, JMUX_DESKTOP_LINK="[0,0,0,0,0]"))
        assert fake.returncode != 0 and not fake.stdout
        print("内置 CLI 独立启动、重复服务和非桌面管道拒绝通过", flush=True)
        if mode == "server":
            return
        with (root/"launch.log").open("wb") as log:
            subprocess.run([launcher, "codex-desktop"], env=env, cwd=work, stdout=log,
                           stderr=subprocess.STDOUT, check=True, timeout=20)
        lines = (root/"launch.log").read_text(encoding="utf-8").splitlines()
        assert any("已就绪" in line for line in lines)
        pid = next(int(line.split("PID=")[1]) for line in lines if "PID=" in line)
    cmd = [binary, "--ignored", "--exact", "--nocapture"]
    print("已创建隔离的官方桌面窗口",pid,flush=True)
    powershell = Path(env["SYSTEMROOT"])/"System32/WindowsPowerShell/v1.0/powershell.exe"
    subprocess.run([powershell,"-NoProfile","-NonInteractive","-Command",UI],check=True,timeout=100,cwd=work,
                   env=dict(env, TEST_GUI_PID=str(pid)))
    assert server.pending.wait(35), "桌面发起的测试请求未到达本地模型桩"
    files = list(home.glob("sessions/*/*/*/*.jsonl"))
    assert len(files)==1
    with files[0].open("rb") as f:
        cwd = Path(json.loads(f.readline())["payload"]["cwd"]).resolve(strict=True)
    assert cwd.is_relative_to(root.resolve()) and not cwd.is_relative_to(home.resolve())
    env.update(JMUX_WORKSPACE_HOME=str(cwd), JMUX_TEST_LIVE_TUI="steer", JMUX_TASK_WRITE="1",
               JMUX_TERMINAL_WRITE="0", JMUX_TEST_CODEX_THREAD=str(uuid.UUID(files[0].stem[-36:])),
               JMUX_TEST_CODEX_SOCKET=str(sock))
    subprocess.run(cmd+["codex::runtime::windows_tasks::write_contract"],env=env,cwd=work,check=True,timeout=45)
    assert app.poll() is None
    with files[0].open("rb") as f:
        assert b'turn_aborted' in f.read()
    server.release.set()
    print("桌面真实发起，JMux 追问与中断，原进程仍在运行",flush=True)


if __name__ == "__main__":
    assert os.name=="nt" and ctypes.sizeof(ctypes.c_void_p)==8
    if len(sys.argv) == 5 and sys.argv[4] in ("server", "gui", "auto", "auto-gui", "tray-exit", "tray-keep", "tray-occupied", "recovery"):
        run(Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[4])
    else:
        import argparse
        parser = argparse.ArgumentParser()
        parser.add_argument("--auto", action="store_true", help="使用原命令 jmux start 在隔离环境启动服务和桌面，可配合 --gui 验证同轮接续")
        parser.add_argument("--gui", action="store_true", help="在独立测试账号打开英文桌面窗口，提交一条合成请求")
        tray_mode = parser.add_mutually_exclusive_group()
        tray_mode.add_argument("--tray-occupied", dest="tray", action="store_const", const="tray-occupied", help="默认端点已占用时核对独立共享服务")
        tray_mode.add_argument("--tray-exit", dest="tray", action="store_const", const="tray-exit", help="验证打开退出联动后关闭共享桌面")
        tray_mode.add_argument("--tray-keep", dest="tray", action="store_const", const="tray-keep", help="验证默认退出时保留共享桌面")
        parser.add_argument("--launcher", type=Path, help="测试指定候选 jmux.exe")
        parser.add_argument("--recovery", type=Path, metavar="CODEX_EXE", help="用指定的 Codex 模拟共享服务异常退出，需指定 --launcher")
        args = parser.parse_args()
        if args.tray and args.launcher and not args.recovery:
            binary = args.launcher.resolve(strict=True)
        elif args.recovery:
            if not args.launcher or args.gui or args.auto or args.tray:
                parser.error("--recovery 仅与 --launcher 配合使用")
            os.environ["JMUX_TEST_RECOVERY_CLI"] = str(args.recovery.resolve(strict=True))
            binary = args.launcher.resolve(strict=True)
        else:
            subprocess.run(["cargo","build","--locked","--offline","--bin","jmux"],check=True)
            binary = windows_control.candidate()
        launcher = args.launcher.resolve(strict=True) if args.launcher else Path(binary).parent.parent / "jmux.exe"
        root = Path(tempfile.mkdtemp(prefix="jx"))
        try:
            sid = next(csv.reader(subprocess.check_output(["whoami","/user","/fo","csv","/nh"],text=True).splitlines()))[-1]
            subprocess.run(["icacls",root,"/inheritance:r","/grant:r",f"*{sid}:(OI)(CI)F"],check=True,stdout=subprocess.DEVNULL)
            mode = "recovery" if args.recovery else "gui" if args.gui else "server"
            if args.auto:
                mode = "auto-gui" if args.gui else "auto"
            if args.tray:
                mode = args.tray
            subprocess.run([sys.executable,"-X","utf8",__file__,root,binary,launcher,mode],
                           timeout=240,check=True)
        finally:
            for attempt in range(40):
                try:
                    shutil.rmtree(root)
                    break
                except PermissionError:
                    if attempt==39:
                        raise
                    time.sleep(.25)
