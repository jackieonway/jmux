"""原生 Windows x64，使用隔离数据目录及子进程句柄测量 release 版。"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import hashlib
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import sys
import time

from windows_tauri import Screen, profile
from windows_tray import env_for, free_port, invoke, start, text, user, wait, windows

kernel = c.WinDLL("kernel32", use_last_error=True)
kernel.CreateToolhelp32Snapshot.restype = w.HANDLE
kernel.K32GetProcessMemoryInfo.argtypes = [w.HANDLE, c.c_void_p, w.DWORD]
kernel.GetProcessId.argtypes = [w.HANDLE]
kernel.OpenProcess.restype = w.HANDLE
user.GetGuiResources.argtypes = [w.HANDLE, w.DWORD]


class ProcessEntry(c.Structure):
    _fields_ = [
        ("size", w.DWORD), ("usage", w.DWORD), ("pid", w.DWORD),
        ("heap", c.c_size_t), ("module", w.DWORD), ("threads", w.DWORD),
        ("parent", w.DWORD), ("priority", w.LONG), ("flags", w.DWORD),
        ("exe", w.WCHAR * 260),
    ]


def processes(pid):
    snapshot = w.HANDLE(kernel.CreateToolhelp32Snapshot(2, 0))
    assert snapshot.value != c.c_void_p(-1).value
    item = ProcessEntry(c.sizeof(ProcessEntry))
    tree = {}
    threads = None
    try:
        ok = kernel.Process32FirstW(snapshot, c.byref(item))
        while ok:
            if item.pid == pid:
                threads = item.threads
            tree.setdefault(item.parent, []).append((item.pid, item.exe.lower()))
            ok = kernel.Process32NextW(snapshot, c.byref(item))
    finally:
        kernel.CloseHandle(snapshot)
    assert threads
    children = {}
    stack = [pid]
    while stack:
        for child, name in tree.get(stack.pop(), []):
            if child not in children:
                children[child] = name
                stack.append(child)
    return threads, children


class Memory(c.Structure):
    # PROCESS_MEMORY_COUNTERS_EX2，PrivateUsage 是提交量，私有工作集为下一项。
    _fields_ = [("size", w.DWORD), ("faults", w.DWORD), ("peak", c.c_size_t),
                ("rss", c.c_size_t), ("quota_pagefile_commit", c.c_size_t * 7),
                ("private_ws", c.c_size_t), ("shared_commit", c.c_uint64)]


class Meter:
    def __init__(self, proc):
        self.proc = proc
        self.handle = w.HANDLE(int(proc._handle))
        self.created, _ = self.times()

    def times(self):
        assert self.proc.poll() is None and kernel.GetProcessId(self.handle) == self.proc.pid
        ts = (c.c_uint64 * 4)()
        assert kernel.GetProcessTimes(self.handle, *(c.byref(ts, 8*i) for i in range(4)))
        return ts[0], (ts[2] + ts[3]) / 1e7

    def read(self):
        created, cpu = self.times()
        assert self.created == created
        m = Memory(c.sizeof(Memory))
        if not kernel.K32GetProcessMemoryInfo(self.handle, c.byref(m), m.size):
            raise c.WinError(c.get_last_error())
        assert 0 < m.private_ws <= m.rss, "系统未提供有效的私有工作集"
        return m.private_ws, cpu

    def webview(self, tree):
        # 只有本程序的 WebView2 子树计入合计。控制台宿主与采样驱动不计入。
        memory, cpus = 0, {}
        for pid, name in tree.items():
            if name != "msedgewebview2.exe":
                continue
            h = w.HANDLE(kernel.OpenProcess(0x1000, False, pid))
            if not h.value:
                if c.get_last_error() == 87:
                    continue
                raise c.WinError(c.get_last_error())
            try:
                ts = (c.c_uint64 * 4)()
                assert kernel.GetProcessTimes(h, *(c.byref(ts, 8*i) for i in range(4)))
                if ts[0] < self.created or ts[1]:
                    continue
                m = Memory(c.sizeof(Memory))
                if not kernel.K32GetProcessMemoryInfo(h, c.byref(m), m.size):
                    raise c.WinError(c.get_last_error())
                memory += m.private_ws
                cpus[pid, ts[0]] = (ts[2]+ts[3])/1e7
            finally:
                kernel.CloseHandle(h)
        return memory, cpus

    def snapshot(self, folder):
        threads, tree = processes(self.proc.pid)
        handles = w.DWORD()
        assert kernel.GetProcessHandleCount(self.handle, c.byref(handles))
        children = sorted(tree.values())
        assert "jmux.exe" not in children
        cache = folder / "JMux/data/webview"
        files = {}
        for p in folder.rglob("*"):
            try:
                if p.is_file():
                    files[p] = p.stat().st_size
            except FileNotFoundError:
                continue
        return dict(handles=handles.value, threads=threads, children=children,
                    gdi=user.GetGuiResources(self.handle, 0),
                    user=user.GetGuiResources(self.handle, 1),
                    files=len(files), bytes=sum(files.values()),
                    dumps=sum(1 for p in files if p.suffix==".dmp"),
                    pma=sum(v for p,v in files.items() if p.suffix==".pma"),
                    cache=sum(v for p,v in files.items() if p.is_relative_to(cache)),
                    private_ws=self.read()[0], webview_ws=self.webview(tree)[0])

    def sample(self, duration, check, opened=False):
        check()
        _, initial = self.read()
        _, previous = self.webview(processes(self.proc.pid)[1])
        begin = time.monotonic()
        samples, web, combined, child_cpu = [], [], [], 0
        for i in range(1, duration+1):
            time.sleep(max(0, begin+i-time.monotonic()))
            check()
            memory, cpu = self.read()
            view, current = self.webview(processes(self.proc.pid)[1])
            if opened:
                assert view > 0
            child_cpu += sum(v-previous.get(k,0) for k,v in current.items())
            previous = current
            elapsed = time.monotonic()-begin
            assert abs(elapsed-i) < 1, "采样超时，请重跑"
            samples.append(memory)
            web.append(view)
            combined.append(memory+view)

        def stats(series, seconds):
            return dict(median=statistics.median(series),
                        p95=sorted(series)[math.ceil(.95*duration)-1],
                        cpu_seconds=round(seconds, 6),
                        cpu_pct=round(100*seconds/elapsed/os.cpu_count(), 6))

        return dict(count=len(samples), seconds=round(elapsed, 3),
                    main=stats(samples,cpu-initial), webview=stats(web,child_cpu),
                    total=stats(combined,cpu-initial+child_cpu))


def measure(binary, tmp, smoke, baseline):
    port = free_port()
    env = env_for(tmp)
    env.update(PUBLIC_ORIGIN="https://jmux.test", RP_ID="jmux.test",
               SERVER_PORT=port, HOST="127.0.0.1", JMUX_WORKSPACE_HOME=tmp,
               JMUX_READ_ONLY="1")
    warmup, duration, cooldown = (1, 2, 1) if smoke else (60, 300, 20)
    args = ["start"] if baseline else ["tray", "--autostart"]
    proc = start(binary, env, *args)
    screen = None
    try:
        meter = Meter(proc)
        print(json.dumps(dict(pid=proc.pid, created=meter.created, port=port)), flush=True)
        folder = Path(tmp)
        if not baseline:
            h = wait(lambda: windows(proc.pid))[0]
            wait(lambda: port in text(h, 105))
        time.sleep(warmup)
        result = dict(start=meter.snapshot(folder))
        if baseline:
            result["console"] = meter.sample(duration, lambda: None)
            result["end"] = meter.snapshot(folder)
            return result

        def tray():
            assert not user.IsWindowVisible(h) and not windows(proc.pid,"Tauri Window")

        assert windows(proc.pid) == [h]
        result["tray"] = meter.sample(duration, tray)
        print(json.dumps(dict(tray=result["tray"])), flush=True)
        screen=Screen(proc)
        screen.show()
        screen.click("偏好设置")
        screen.find("导出报告")
        front=screen.handle()
        # 只调整本次测试窗口的层序，空闲期保持可见，不抢占当前桌面。
        assert user.SetWindowPos(w.HWND(front),w.HWND(1),0,0,0,0,0x13)
        assert user.IsWindowVisible(front)
        user.EnableWindow(w.HWND(front),False)

        def settings():
            assert user.IsWindowVisible(front) and windows(proc.pid,"Tauri Window")==[front]

        try:
            result["settings"] = meter.sample(duration,settings,True)
        finally:
            if proc.poll() is None and windows(proc.pid,"Tauri Window")==[front]:
                user.EnableWindow(w.HWND(front),True)
        print(json.dumps(dict(settings=result["settings"])), flush=True)
        screen.find("导出报告")
        screen.hide()
        time.sleep(cooldown)
        result["cycles"] = [meter.snapshot(folder)]
        for group in range(3):
            screen.show()
            for _ in range(1 if smoke else 10):
                screen.cycle()
                time.sleep(.5)
            screen.hide()
            time.sleep(cooldown)
            tray()
            assert windows(proc.pid) == [h]
            result["cycles"].append(meter.snapshot(folder))
            print(json.dumps(dict(group=group+1, snapshot=result["cycles"][-1])), flush=True)
        invoke(h, 102)
        screen.click("确认退出")
        assert proc.wait(12) == 0
        result["stopped_bytes"] = sum(p.stat().st_size for p in folder.rglob("*") if p.is_file())
        return result
    finally:
        if screen:
            screen.close()
        if proc.poll() is None:
            own=windows(proc.pid)
            if own:
                invoke(own[0],102)
                try:
                    proc.wait(10)
                except subprocess.TimeoutExpired:
                    pass
            if proc.poll() is None:
                proc.terminate()
                proc.wait(5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("exe", type=Path)
    parser.add_argument("--smoke", action="store_true", help="仅验证脚本，不能作为测量结果")
    parser.add_argument("--baseline", action="store_true", help="无托盘的旧版控制台基线")
    parser.add_argument("--round",type=int,choices=[1,2,3],help="仅重测未完成的一轮")
    args = parser.parse_args()
    binary = args.exe.resolve()
    print(json.dumps(dict(os=sys.getwindowsversion().build, cpus=os.cpu_count(),
                          sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                          size=binary.stat().st_size, smoke=args.smoke)), flush=True)
    rounds = [args.round] if args.round else range(1,2 if args.smoke or args.baseline else 4)
    for i in rounds:
        with profile("jmux-metrics-") as tmp:
            result = measure(binary, tmp, args.smoke, args.baseline)
            print(json.dumps(dict(run=i, **result)), flush=True)
