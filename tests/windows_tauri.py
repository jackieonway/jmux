"""仅使用隔离进程的 UI Automation 元素。不向桌面全局发送按键，不打开调试端口。"""
from windows_tray import boot_id, capture, env_for, free_port, invoke, start, user, wait, windows
from contextlib import contextmanager
import base64
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

AUTOMATION = r"""
$ErrorActionPreference="Stop"
$ProgressPreference="SilentlyContinue"
[Console]::InputEncoding=[Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$element=[System.Windows.Automation.AutomationElement]
$all=[System.Windows.Automation.Condition]::TrueCondition
$scope=[System.Windows.Automation.TreeScope]::Descendants
$invoke=[System.Windows.Automation.InvokePattern]::Pattern
$toggle=[System.Windows.Automation.TogglePattern]::Pattern
$button=[System.Windows.Automation.ControlType]::Button
while($null -ne ($line=[Console]::ReadLine())){
  $r=ConvertFrom-Json $line
  $ok=$false
  for($attempt=0;$attempt -lt 60;$attempt++){
    try {
      $win=$element::FromHandle([IntPtr][long]$r.hwnd)
      if($win.Current.ProcessId -ne $r.pid -or $win.Current.ClassName -ne "Tauri Window"){Start-Sleep -Milliseconds 100;continue}
      $items=$win.FindAll($scope,$all)
      $target=$null
      foreach($item in $items){
        if($item.Current.Name -eq $r.name){
          if($null -ne $r.checked){
            if(!$item.Current.IsEnabled -or !$item.GetCurrentPropertyValue($element::IsTogglePatternAvailableProperty)){continue}
            if([int]$item.GetCurrentPattern($toggle).Current.ToggleState -eq [int]$r.checked){$target=$item;break}
            continue
          }
          if(!$r.click){$target=$item;break}
          if($item.Current.ControlType -eq $button -and $item.Current.IsEnabled){$target=$item}
        }
      }
      if($target){$ok=$true;break}
    }catch{}
    Start-Sleep -Milliseconds 100
  }
  if($ok -and $r.click){
    try{
      if($null -ne $r.checked){$target.GetCurrentPattern($toggle).Toggle()}
      else{$target.GetCurrentPattern($invoke).Invoke()}
    }catch{$ok=$false}
  }
  if($ok){[Console]::WriteLine("ok")}else{[Console]::WriteLine("missing")}
}
"""

@contextmanager
def profile(prefix):
    """WebView2 异步关闭用户资料文件，只对本次创建的目录等待解锁。"""
    folder = tempfile.TemporaryDirectory(prefix=prefix)
    try:
        yield folder.name
    finally:
        for attempt in range(61):
            try:
                folder.cleanup()
                break
            except PermissionError:
                if attempt == 60:
                    raise
                time.sleep(.5)


class Screen:
    def __init__(self, proc):
        self.proc = proc
        self.connect()

    def connect(self):
        self.driver = subprocess.Popen(
            ["powershell.exe", "-NoProfile", "-NonInteractive", "-EncodedCommand",
             base64.b64encode(AUTOMATION.encode("utf-16le")).decode("ascii")],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")

    def close(self):
        self.driver.stdin.close()
        try:
            self.driver.wait(4)
        except subprocess.TimeoutExpired:
            self.driver.terminate()
            self.driver.wait(5)

    def handle(self):
        assert self.proc.poll() is None
        return wait(lambda: windows(self.proc.pid, "Tauri Window"), 20)[0]

    def find(self, name, click=False, checked=None):
        payload = dict(pid=self.proc.pid, hwnd=self.handle(), name=name, click=click, checked=checked)
        # 快速重建时 UIA 会缓存已释放的 WebView 树。只允许重连后重读，绝不重试点击。
        for attempt in range(1 if click else 2):
            if attempt:
                self.close()
                self.connect()
                payload["hwnd"] = self.handle()
            self.driver.stdin.write(json.dumps(payload)+"\n")
            self.driver.stdin.flush()
            if self.driver.stdout.readline().strip()=="ok":
                return
        raise AssertionError(name)

    def click(self, name):
        self.find(name, True)

    def read_only(self, enabled):
        self.find("全局只读", click=True, checked=not enabled)
        self.find("更改访问权限")
        self.click("确认")
        self.find("全局只读", checked=enabled)

    def snap(self, name):
        time.sleep(.45)
        capture(self.handle(), "tauri-"+name)

    def hide(self):
        self.click("关闭")
        wait(lambda: not windows(self.proc.pid, "Tauri Window"))

    def show(self):
        invoke(windows(self.proc.pid)[0],101)
        self.find("本机服务运行中")

    def cycle(self):
        self.hide()
        self.show()
        self.click("配对设备")
        self.click("取消配对")
        self.click("暂停访问")
        self.click("确认")
        self.click("恢复访问")
        self.click("确认")
        self.find("本机服务运行中")


def verify(binary,tmp,configured):
    env=env_for(tmp)
    env.update(COMPUTERNAME="Test-PC",WINDIR=os.environ["SystemRoot"])
    if configured:
        port=free_port()
        subprocess.run([binary,"setup","--no-service","--origin","https://jmux.test",
                        "--rp-id","jmux.test","--port",port,"--workspace",tmp],
                       cwd=tmp,env=env,check=True,capture_output=True)
    proc=start(binary,env,"tray")
    screen=Screen(proc)
    try:
        h=wait(lambda:windows(proc.pid))[0]
        if not configured:
            screen.find("首次配置")
            screen.find("保存并启动")
            invoke(h,102)
            screen.click("确认退出")
            assert proc.wait(12)==0
            assert not (Path(tmp)/"JMux/data/jmux.env").exists()
            print("首次向导通过",flush=True)
            return
        screen.find("本机服务运行中")
        screen.snap("overview")
        screen.click("切换主题")
        screen.snap("dark")
        screen.click("切换主题")
        screen.click("工作区")
        screen.find("主工作区")
        screen.find(tmp)
        screen.find("远程项目")
        screen.snap("workspace")
        screen.click("设备管理")
        screen.find("还没有配对设备")
        screen.click("环境变量")
        screen.find("手机入口")
        screen.find("命令行与工作区")
        screen.click("权限设置")
        original=boot_id(port)
        assert original
        for enabled in (True,False):
            screen.read_only(enabled)
            assert proc.poll() is None and windows(proc.pid)==[h]
            assert boot_id(port)==original
            config=(Path(tmp)/"JMux/data/jmux.env").read_text(encoding="utf8").splitlines()
            assert f"JMUX_READ_ONLY={int(enabled)}" in config
        screen.click("偏好设置")
        screen.click("导出报告")
        report=wait(lambda:next((Path(tmp)/"JMux/data").glob("diagnostics-*.json"),None))
        assert set(json.loads(report.read_text(encoding="utf8")))=={"version","webRevision","protocol","time","platform","paused","devices"}
        screen.click("退出 JMux")
        screen.click("取消")
        screen.click("概览")
        screen.hide()
        print("六页、主工作区、全局只读切换保持服务实例、诊断、取消退出、关闭收起通过",flush=True)
        subprocess.run([binary,"tray"],cwd=tmp,env=env,timeout=12,check=True,capture_output=True)
        screen.find("本机服务运行中")
        assert windows(proc.pid)==[h] and len(windows(proc.pid,"Tauri Window"))==1
        screen.cycle()
        screen.click("偏好设置")
        screen.click("退出 JMux")
        screen.find("没有正在运行的专用终端。")
        assert not windows(proc.pid,"#32770")
        screen.click("确认退出")
        assert proc.wait(12)==0
        print("重复启动唤回、配对取消、暂停恢复和确认退出通过",flush=True)
    finally:
        screen.close()
        if proc.poll() is None:
            if windows(proc.pid):
                invoke(windows(proc.pid)[0],102)
            try:
                proc.wait(8)
            except subprocess.TimeoutExpired:
                proc.terminate()
                proc.wait(5)
        time.sleep(2)

def verify_exit(test_exe, tmp):
    env = env_for(tmp)
    env.update(WINDIR=os.environ["SystemRoot"], JMUX_TEST_EXIT="1", JMUX_TEST_NODE=shutil.which("node.exe"),
               PUBLIC_ORIGIN="https://jmux.test", RP_ID="jmux.test",
               JMUX_WORKSPACE_HOME=tmp,COMPUTERNAME="Test-PC")
    proc = start(test_exe, env, "--ignored", "--exact",
                 "windows_sessions::tests::exit_window_fixture", "--test-threads=1")
    screen = Screen(proc)
    try:
        screen.find("本机服务运行中")
        terminal_id = (Path(tmp) / "terminal.id").read_text()
        screen.click("偏好设置")
        screen.click("首次配置")
        screen.click("保存并启动")
        screen.find("codex · WinCheck · " + terminal_id)
        screen.find("确认并重启")
        screen.click("取消")
        assert not (Path(tmp) / "JMux/data/jmux.env").exists()
        screen.click("权限设置")
        screen.read_only(True)
        screen.read_only(False)
        screen.click("偏好设置")
        screen.click("退出 JMux")
        screen.find("将结束 1 个专用终端")
        assert not windows(proc.pid, "#32770")
        screen.find("codex · WinCheck · " + terminal_id)
        screen.snap("exit-review")
        screen.click("取消")
        for marker in ["cancel", "rename"]:
            if marker == "rename":
                h = windows(proc.pid)[0]
                invoke(h, 102)
                screen.find("将结束 1 个专用终端")
                invoke(h, 102)
                assert not windows(proc.pid, "#32770")
            (Path(tmp) / marker).touch()
            wait(lambda: (Path(tmp) / (marker+".ok")).is_file())
        screen.click("确认退出")
        screen.find("终端清单已变化，请取消后重新核对。")
        assert proc.poll() is None and not windows(proc.pid, "#32770")
        screen.click("取消")
        screen.click("退出 JMux")
        screen.find("将结束 1 个专用终端")
        screen.find("codex · Renamed · " + terminal_id)
        screen.click("确认退出")
        assert proc.wait(15) == 0
        print("真实 ConPTY 权限切换与取消后回显、重复托盘请求、改名拒绝与单次确认退出通过",flush=True)
    finally:
        screen.close()
        if proc.poll() is None:
            proc.terminate()
            proc.wait(8)
        time.sleep(2)


if __name__=="__main__":
    for configured in [False,True]:
        with profile("jmux-tauri-") as tmp:
            verify(str(Path(sys.argv[1]).resolve()),tmp,configured)

    if len(sys.argv)>2:
        with profile("jmux-tauri-exit-") as tmp:
            verify_exit(str(Path(sys.argv[2]).resolve()),tmp)
