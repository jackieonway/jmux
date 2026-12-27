"""离线子进程夹具，无网络连接，测试命令行、配置与实例归属。"""
import ctypes
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

SOURCE=r'''
using System;
using System.IO;
using System.Threading;
using System.Diagnostics;
class Fake {
    public static int Main(string[] args) {
        if (args.Length==1 && args[0]=="external") {
            Thread.Sleep(60000);
            return 0;
        }
        if (args.Length!=2 || args[0]!="-c" || File.ReadAllText(args[1]).Contains("isolated-test")
            || Environment.GetEnvironmentVariable("JMUX_FRPC_AUTH")!="\"isolated-test\""
            || Environment.GetEnvironmentVariable("JMUX_FAKE_FRPC")!=null) return 1;
        string mode=File.ReadAllText("frpc.mode");
        if (mode=="conflict") {
            Console.WriteLine("proxy already exists");
            Thread.Sleep(15000);
        }
        if (mode=="wait") {
            File.WriteAllText("frpc.pid",Process.GetCurrentProcess().Id.ToString());
            Thread.Sleep(60000);
        }
        return 1;
    }
}
'''

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="jmux-tunnel-") as tmp:
        base=Path(tmp)
        exe=base/"frpc.exe"
        (base/"fixture.cs").write_text(SOURCE,encoding="utf8")
        csc=Path(os.environ["SystemRoot"])/"Microsoft.NET/Framework64/v4.0.30319/csc.exe"
        subprocess.run([csc,"/nologo","/out:frpc.exe","fixture.cs"],cwd=base,check=True)
        external=subprocess.Popen([exe,"external"],cwd=tmp)
        try:
            subprocess.run([sys.argv[1],"--ignored","--exact",
                            "windows_tray::tunnel::tests::managed_lifecycle","--test-threads=1"],
                           env={**os.environ,"JMUX_FAKE_FRPC":str(exe)},timeout=25,check=True)
            assert external.poll() is None
            pid=int((base/"frpc.pid").read_text())
            time.sleep(.3)
            kernel=ctypes.windll.kernel32
            kernel.OpenProcess.restype=ctypes.c_void_p
            handle=kernel.OpenProcess(0x100000,False,pid)
            if handle:
                try:
                    assert kernel.WaitForSingleObject(ctypes.c_void_p(handle),3000)==0
                finally:
                    kernel.CloseHandle(ctypes.c_void_p(handle))
            assert not (base/"frpc.toml").exists()
            print("冲突、离线恢复、仅回收受管进程和临时配置通过")
        finally:
            external.terminate()
            external.wait(5)
