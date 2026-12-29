"""验证系统快捷方式、登录命令与保存重启。不得用 SW_HIDE 遮住待验证的控制台。"""
import ctypes as c
from ctypes import wintypes as w
import os
from pathlib import Path
import shutil
import subprocess
import sys
import threading
import time
from types import SimpleNamespace

from windows_tauri import Screen, profile
from windows_tray import env_for, enum_proc, free_port, invoke, user, wait, windows

# 仅操作临时目录。真实登录时由 Explorer 启动，这里直接验证同一命令。
SHORTCUT = r"""
$ErrorActionPreference="Stop"
$base=(Get-Location).Path
$exe=Join-Path $base "JMux App\jmux.exe"
$link=Join-Path $base "JMux-test.lnk"
$shortcut=(New-Object -ComObject WScript.Shell).CreateShortcut($link)
$shortcut.TargetPath=Join-Path ([Environment]::SystemDirectory) "conhost.exe"
$shortcut.Arguments='--headless "'+$exe+'" tray'
$shortcut.WorkingDirectory=Split-Path $exe -Parent
$shortcut.IconLocation=$exe+",0"
$shortcut.Save()
"""

# 查询窗口所属进程的完整路径，避免操作用户的其他实例。
kernel = c.WinDLL("kernel32", use_last_error=True)
kernel.OpenProcess.restype = w.HANDLE
kernel.QueryFullProcessImageNameW.argtypes = [w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD)]
kernel.CloseHandle.argtypes = [w.HANDLE]
user.GetWindowTextW.argtypes = [w.HWND, w.LPWSTR, c.c_int]
user.GetClassNameW.argtypes = [w.HWND, w.LPWSTR, c.c_int]


def belongs(pid, exe):
    handle = kernel.OpenProcess(0x1000, False, pid)
    if not handle:
        return False
    try:
        name = c.create_unicode_buffer(32768)
        size = w.DWORD(len(name))
        return bool(kernel.QueryFullProcessImageNameW(handle, 0, name, c.byref(size))
                    and Path(name.value) == exe)
    finally:
        kernel.CloseHandle(handle)


def tray_pid(exe):
    found = set()

    @enum_proc
    def visit(hwnd, _):
        name = c.create_unicode_buffer(256)
        user.GetClassNameW(hwnd, name, len(name))
        if name.value.startswith("JMux.Desktop."):
            pid = w.DWORD()
            user.GetWindowThreadProcessId(hwnd, c.byref(pid))
            if belongs(pid.value, exe):
                found.add(pid.value)
        return True

    user.EnumWindows(visit, 0)
    assert len(found) <= 1
    return next(iter(found), None)


def check(binary, tmp):
    folder = Path(tmp)
    exe = folder / "JMux App" / "jmux.exe"
    exe.parent.mkdir()
    shutil.copy2(binary, exe)
    env = env_for(tmp)
    env.update(WINDIR=os.environ["SystemRoot"], JMUX_READ_ONLY="1")
    ps = shutil.which("powershell.exe")
    host = Path(env["SystemRoot"]) / "System32/conhost.exe"
    subprocess.run([exe, "setup", "--no-service", "--origin", "https://jmux.test",
                    "--rp-id", "jmux.test", "--port", free_port(), "--workspace", tmp],
                   cwd=tmp, env=env, capture_output=True, check=True, timeout=15)
    visible = set()
    stop = threading.Event()

    @enum_proc
    def console(hwnd, _):
        if user.IsWindowVisible(hwnd):
            name = c.create_unicode_buffer(256)
            user.GetClassNameW(hwnd, name, len(name))
            if name.value in ("ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"):
                title = c.create_unicode_buffer(4096)
                user.GetWindowTextW(hwnd, title, len(title))
                if tmp.lower() in title.value.lower() or title.value == "JMux-test":
                    visible.add(hwnd)
        return True

    def observe():
        while not stop.is_set():
            user.EnumWindows(console, 0)
            stop.wait(.05)

    def attach():
        pid = wait(lambda: tray_pid(exe), 20)
        return Screen(SimpleNamespace(pid=pid, poll=lambda: None if belongs(pid, exe) else 0))

    def finish(screen):
        pid = screen.proc.pid
        invoke(windows(pid)[0], 102)
        screen.click("确认退出")
        wait(lambda: not belongs(pid, exe))

    observer = threading.Thread(target=observe)
    observer.start()
    screen = None
    try:
        subprocess.run([ps, "-NoProfile", "-NonInteractive", "-Command", SHORTCUT],
                       cwd=tmp, check=True, timeout=20)
        subprocess.run([sys.executable, "-I", "-c", "import os; os.startfile('JMux-test.lnk')"],
                       cwd=tmp, env=env, check=True, timeout=20)
        screen = attach()
        screen.find("本机服务运行中")
        old = screen.proc.pid
        user.GetForegroundWindow.restype = w.HWND
        user.IsIconic.argtypes = [w.HWND]
        user.ShowWindow.argtypes = [w.HWND, c.c_int]
        handle = screen.handle()

        def foreground():
            return (user.IsWindowVisible(handle) and not user.IsIconic(handle)
                    and user.GetForegroundWindow() == handle)

        wait(foreground)
        user.ShowWindow(handle, 6)  # SW_MINIMIZE
        wait(lambda: user.IsIconic(handle))
        subprocess.run([sys.executable, "-I", "-c", "import os; os.startfile('JMux-test.lnk')"],
                       cwd=tmp, env=env, check=True, timeout=20)
        wait(foreground)
        assert tray_pid(exe) == old
        print("系统快捷方式首次启动、最小化后再次启动均显示原管理窗口并置前", flush=True)
        screen.click("环境变量")
        screen.click("编辑")
        screen.click("保存并启动")
        screen.click("确认并重启")
        wait(lambda: not belongs(old, exe), 20)
        screen.close()
        screen = attach()
        assert screen.proc.pid != old
        screen.find("本机服务运行中")
        finish(screen)
        print("保存重启后只有一个新实例，确认退出通过", flush=True)
        screen.close()
        screen = None
        with subprocess.Popen([host, "--headless", exe, "tray", "--autostart"],
                              cwd=tmp, env=env) as launcher:
            try:
                screen = attach()
                time.sleep(2)
                assert not windows(screen.proc.pid, "Tauri Window")
                screen.show()
                finish(screen)
                launcher.wait(10)
            finally:
                if launcher.poll() is None:
                    launcher.terminate()
        assert not visible, "启动期间出现可见控制台"
        print("自启静默、托盘唤回及三种入口控制台检查通过", flush=True)
    finally:
        stop.set()
        observer.join()
        if screen:
            screen.close()
        pid = tray_pid(exe)
        if pid and belongs(pid, exe):
            os.kill(pid, 1)
        time.sleep(2)


if __name__ == "__main__":
    with profile("jmux-entry-") as tmp:
        check(Path(sys.argv[1]).resolve(), tmp)
