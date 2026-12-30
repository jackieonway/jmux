"""由 wsl.exe 在默认用户的主目录运行。只输出每个文件最后一条用量事件的额度字段。"""
import datetime
import heapq
import json
import os
import re
import stat
import sys
from contextlib import contextmanager

uid = os.getuid()


@contextmanager
def opened(parent, name, directory=True):
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK
    fd = os.open(name, flags | (os.O_DIRECTORY if directory else 0), dir_fd=parent)
    try:
        meta = os.fstat(fd)
        if meta.st_uid != uid or not directory and (not stat.S_ISREG(meta.st_mode) or meta.st_nlink != 1):
            raise PermissionError()
        yield fd
    finally:
        os.close(fd)


@contextmanager
def day_folder(root, date):
    year, month, day = date.split("-")
    with opened(root, year) as y, opened(y, month) as m, opened(m, day) as d:
        yield d


def candidates(root):
    today = datetime.date.today()
    for i in range(int(sys.argv[1])):
        date = (today - datetime.timedelta(days=i)).isoformat()
        try:
            with day_folder(root, date) as folder, os.scandir(folder) as entries:
                for index, item in enumerate(entries):
                    if index >= 8192:
                        break
                    if re.fullmatch(r"rollout-\d{4}-\d\d-\d\dT\d\d-\d\d-\d\d-[a-fA-F0-9-]{36}\.jsonl", item.name):
                        yield item.stat(follow_symlinks=False).st_mtime_ns, date, item.name
        except OSError:
            continue


def project(data):
    for line in reversed(data.splitlines()):
        if b'"token_count"' not in line:
            continue
        try:
            event = json.loads(line)
        except (ValueError, RecursionError):
            continue
        payload = event.get("payload") if isinstance(event, dict) else None
        if not isinstance(payload, dict) or payload.get("type") != "token_count":
            continue
        stamp = event.get("timestamp")
        if not isinstance(stamp, str) or not re.fullmatch(r"[0-9T:.Z+-]{19,40}", stamp):
            continue
        limits = payload.get("rate_limits")
        result = {}
        if isinstance(limits, dict):
            if limits.get("rate_limit_reached_type") is not None:
                result["rate_limit_reached_type"] = True
            for key in ("primary", "secondary"):
                window = limits.get(key)
                if isinstance(window, dict):
                    result[key] = {k: window[k] for k in (
                        "used_percent", "window_minutes", "resets_at", "resets_in_seconds"
                    ) if type(window.get(k)) in (int, float)}
        print(json.dumps({"timestamp": stamp, "payload": {"type": "token_count", "rate_limits": result or None}}))
        return


with opened(None, ".codex") as home, opened(home, "sessions") as sessions:
    for _, date, name in heapq.nlargest(int(sys.argv[2]), candidates(sessions)):
        try:
            with day_folder(sessions, date) as folder, opened(folder, name, False) as fd:
                size = os.fstat(fd).st_size
                length = min(size, 2 * 1024 * 1024)
                data = os.pread(fd, length, size - length)
                project(data.partition(b"\n")[2] if size > length else data)
        except OSError:
            continue
