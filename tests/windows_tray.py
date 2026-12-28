"""隔离本机托盘窗口。仅按子进程 PID 查找和操作本次创建的窗口。"""
import ctypes as c
from ctypes import wintypes as w
import http.client
import os
import json
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time

user = c.WinDLL("user32",use_last_error=True)
user.GetDlgItem.restype = w.HWND
user.GetDlgItem.argtypes = [w.HWND,c.c_int]
user.GetWindowThreadProcessId.argtypes = [w.HWND,c.POINTER(w.DWORD)]
user.PostMessageW.argtypes = [w.HWND,w.UINT,w.WPARAM,w.LPARAM]
user.IsWindowVisible.argtypes = [w.HWND]
user.SendMessageW.argtypes = [w.HWND,w.UINT,w.WPARAM,w.LPARAM]
enum_proc = c.WINFUNCTYPE(w.BOOL,w.HWND,w.LPARAM)

def windows(pid, prefix="JMux.Desktop."):
    found=[]
    @enum_proc
    def visit(h,_):
        owner=w.DWORD()
        user.GetWindowThreadProcessId(h,c.byref(owner))
        if owner.value == pid:
            buf=c.create_unicode_buffer(256)
            user.GetClassNameW(w.HWND(h),buf,len(buf))
            if buf.value.startswith(prefix):
                found.append(h)
        return True
    user.EnumWindows(visit,0)
    return found

def wait(check, timeout=12):
    until=time.monotonic()+timeout
    while time.monotonic()<until:
        result=check()
        if result:
            return result
        time.sleep(.05)
    raise AssertionError("等待窗口状态超时")

def text(h,id):
    buf=c.create_unicode_buffer(1024)
    user.SendMessageW(user.GetDlgItem(h,id),13,len(buf),c.addressof(buf))
    return buf.value

def invoke(h,id):
    assert user.PostMessageW(h,0x111,id,0)

def env_for(tmp):
    return dict(SystemRoot=os.environ["SystemRoot"], USERPROFILE=tmp,HOME=tmp,APPDATA=tmp,
                LOCALAPPDATA=tmp,TEMP=tmp,TMP=tmp,PATH=tmp,JMUX_CODEX_DESKTOP="0")

def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1",0))
        return str(sock.getsockname()[1])

def boot_id(port):
    conn=http.client.HTTPConnection("127.0.0.1",int(port),timeout=3)
    try:
        conn.request("GET","/health")
        response=conn.getresponse()
        assert response.status==200
        return json.load(response)["bootId"]
    finally:
        conn.close()

def start(binary,env,*args):
    # Windows Terminal 接管后再隐藏 GetConsoleWindow 已经太晚。
    # 创建时就隐藏独立控制台，保留 ConPTY 所需的原生标准句柄。
    info = subprocess.STARTUPINFO()
    info.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    info.wShowWindow = subprocess.SW_HIDE
    return subprocess.Popen([binary,*args],env=env,cwd=env["TEMP"],
                            creationflags=subprocess.CREATE_NEW_CONSOLE, startupinfo=info)

def capture(h,name):
    # PrintWindow 只绘制当前测试进程的合成窗口，不采集桌面或其他应用。
    folder=os.environ.get("JMUX_CAPTURE_DIR")
    if not folder:
        return
    from PIL import Image
    gdi=c.WinDLL("gdi32",use_last_error=True)
    rect=w.RECT()
    hwnd=w.HWND(h)
    user.SetThreadDpiAwarenessContext(c.c_void_p(-4))
    assert user.GetClientRect(hwnd,c.byref(rect))
    width,height=rect.right,rect.bottom
    user.GetDC.restype=gdi.CreateCompatibleDC.restype=gdi.CreateCompatibleBitmap.restype=gdi.SelectObject.restype=c.c_void_p
    dc=w.HDC(user.GetDC(hwnd))
    mem=w.HDC(gdi.CreateCompatibleDC(dc))
    bitmap=w.HBITMAP(gdi.CreateCompatibleBitmap(dc,width,height))
    orig=w.HGDIOBJ(gdi.SelectObject(mem,bitmap))
    try:
        assert user.PrintWindow(hwnd,mem,3)
        gdi.SelectObject(mem,orig)
        info=(c.c_int32*10)(40,width,-height,(32<<16)+1)
        raw=(c.c_ubyte*(width*height*4))()
        assert gdi.GetDIBits(mem,bitmap,0,height,raw,info,0)==height
        Path(folder).mkdir(exist_ok=True,parents=True)
        Image.frombytes("RGB",(width,height),bytes(raw),"raw","BGRX").save(Path(folder)/(name+".png"))
    finally:
        gdi.DeleteObject(bitmap)
        gdi.DeleteDC(mem)
        user.ReleaseDC(hwnd,dc)


def check_tray(binary,tmp):
    env=env_for(tmp)
    port=free_port()
    codex=Path(tmp)/".codex"
    codex.mkdir()
    remote={"remote-projects":[{"hostId":h,"remotePath":"/project"} for h in ("first","second")],
            "codex-managed-remote-connections":[dict(hostId=h,hostname="user@"+h+".invalid",displayName=h,
            source="codex-managed",sshPort=22,identity=r"C:\fixture\test") for h in ("first","second")]}
    (codex/".codex-global-state.json").write_text(json.dumps(remote),encoding="utf8")
    subprocess.run([binary,"setup","--no-service","--origin","https://jmux.test","--rp-id","jmux.test",
                    "--workspace",tmp,"--port",port],env=env,cwd=tmp,check=True,capture_output=True)
    proc=start(binary,env,"tray","--native","--autostart")
    try:
        h=wait(lambda:windows(proc.pid))[0]
        wait(lambda:port in text(h,105))
        assert not user.IsWindowVisible(h)
        duplicate=subprocess.run([binary,"tray"],env=env,cwd=tmp,timeout=10,capture_output=True)
        assert duplicate.returncode==0
        wait(lambda:user.IsWindowVisible(h))
        assert windows(proc.pid)==[h]
        user.GetNextDlgTabItem.restype=w.HWND
        user.GetNextDlgTabItem.argtypes=[w.HWND,w.HWND,w.BOOL]
        assert user.GetNextDlgTabItem(h,user.GetDlgItem(h,103),False)==user.GetDlgItem(h,104)
        capture(h,"tray")
        original=boot_id(port)
        assert original
        for enabled in (1,0):
            invoke(h,109)
            checkbox=wait(lambda:user.GetDlgItem(h,214))
            assert text(h,206)==tmp
            assert user.SendMessageW(checkbox,0xf0,0,0)==1-enabled
            user.SendMessageW(checkbox,0xf1,enabled,0)
            invoke(h,201)
            wait(lambda:text(h,112)=="设置已生效。")
            assert proc.poll() is None and windows(proc.pid)==[h]
            assert boot_id(port)==original
            config=(Path(tmp)/"JMux/data/jmux.env").read_text(encoding="utf8").splitlines()
            assert f"JMUX_READ_ONLY={enabled}" in config
            invoke(h,111)
            wait(lambda:port in text(h,105))
        invoke(h,601)
        wait(lambda:user.GetDlgItem(h,605))
        assert not user.SendMessageW(user.GetDlgItem(h,604),0xf0,0,0)
        assert text(h,612)=="7000" and not text(h,605)
        capture(h,"network")
        invoke(h,111)
        wait(lambda:port in text(h,105))
        invoke(h,401)
        wait(lambda:"first" in text(h,410))
        assert text(h,408)==tmp
        invoke(h,405)
        wait(lambda:"只读" in text(h,410))
        assert user.SendMessageW(user.GetDlgItem(h,403),0x186,1,0)==1
        invoke(h,406)
        wait(lambda:"second" in text(h,410) and "允许控制" in text(h,410))
        capture(h,"projects")
        invoke(h,111)
        wait(lambda:port in text(h,105))
        assert "JMUX_CODEX_REMOTE" not in (Path(tmp)/"JMux/data/jmux.env").read_text(encoding="utf8")
        invoke(h,501)
        wait(lambda:user.GetDlgItem(h,504))
        invoke(h,504)
        wait(lambda:"diagnostics-" in text(h,112))
        report=next((Path(tmp)/"JMux/data").glob("diagnostics-*.json"))
        assert set(json.loads(report.read_text(encoding="utf8")))=={"version","webRevision","protocol","time","platform","paused","devices"}
        capture(h,"devices")
        invoke(h,111)
        wait(lambda:port in text(h,105))
        assert user.PostMessageW(h,0x10,0,0)
        wait(lambda:not user.IsWindowVisible(h))
        assert proc.poll() is None
        assert user.PostMessageW(h,user.RegisterWindowMessageW("TaskbarCreated"),0,0)
        assert user.PostMessageW(h,0x8002,1,0x202)
        wait(lambda:user.IsWindowVisible(h))
        assert port in text(h,105)
        invoke(h,102)
        assert proc.wait(12)==0
        print("静默托盘、重复启动唤起、关闭收起、托盘重建消息与退出通过")
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(5)

    manual=start(binary,env,"start")
    try:
        time.sleep(1)
        assert manual.poll() is None
        dup=subprocess.run([binary,"tray","--autostart"],cwd=tmp,env=env,capture_output=True,timeout=10)
        assert dup.returncode==1 and manual.poll() is None
        print("控制台和托盘互斥通过")
    finally:
        if manual.poll() is None:
            manual.terminate()
            manual.wait(5)


if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="jmux-tray-") as tmp:
        check_tray(str(Path(sys.argv[1]).resolve()),tmp)
