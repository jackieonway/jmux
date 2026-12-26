"""Windows 11 同轮接续。图形模式只在获准进行桌面首次设置的独立测试账号手工执行。"""
import csv
import ctypes
import http.server
import io
import json
import os
from pathlib import Path
import shutil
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
for ($i=0;$i -lt 75;$i++) {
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
    cmd = [binary, "--ignored", "--exact", "--nocapture"]
    with (root/"launch.log").open("wb") as log:
        subprocess.run([launcher, "codex-desktop"], env=env, cwd=work, stdout=log,
                       stderr=subprocess.STDOUT, check=True, timeout=20)
    lines = (root/"launch.log").read_text(encoding="utf-8").splitlines()
    assert any("已就绪" in line for line in lines)
    pid = next(int(line.split("PID=")[1]) for line in lines if "PID=" in line)
    print("已创建隔离的官方桌面窗口",pid,flush=True)
    powershell = Path(env["SYSTEMROOT"])/"System32/WindowsPowerShell/v1.0/powershell.exe"
    subprocess.run([powershell,"-NoProfile","-NonInteractive","-Command",UI],check=True,timeout=65,cwd=work,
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
    if len(sys.argv) == 5 and sys.argv[4] in ("server", "gui"):
        run(Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[4])
    else:
        import argparse
        parser = argparse.ArgumentParser()
        parser.add_argument("--gui", action="store_true", help="在独立测试账号打开英文桌面窗口，提交一条合成请求")
        parser.add_argument("--launcher", type=Path, help="测试指定候选 jmux.exe")
        args = parser.parse_args()
        subprocess.run(["cargo","build","--locked","--offline","--bin","jmux"],check=True)
        binary = windows_control.candidate()
        launcher = args.launcher.resolve(strict=True) if args.launcher else Path(binary).parent.parent / "jmux.exe"
        root = Path(tempfile.mkdtemp(prefix="jx"))
        try:
            sid = next(csv.reader(subprocess.check_output(["whoami","/user","/fo","csv","/nh"],text=True).splitlines()))[-1]
            subprocess.run(["icacls",root,"/inheritance:r","/grant:r",f"*{sid}:(OI)(CI)F"],check=True,stdout=subprocess.DEVNULL)
            subprocess.run([sys.executable,"-X","utf8",__file__,root,binary,launcher,
                            "gui" if args.gui else "server"],timeout=200,check=True)
        finally:
            for attempt in range(40):
                try:
                    shutil.rmtree(root)
                    break
                except PermissionError:
                    if attempt==39:
                        raise
                    time.sleep(.25)
