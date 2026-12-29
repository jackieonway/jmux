"""普通账号首次配置与负例。隔离用户、环境、CLI、端口和数据库。"""
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import threading

assert os.name == "nt"
binary = str(Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory(prefix="jmux-setup-") as tmp:
    root = Path(tmp)
    project = root / "测试 项目"
    project.mkdir()
    env = dict(SystemRoot=os.environ["SystemRoot"], LOCALAPPDATA=tmp,
               USERPROFILE=tmp, HOME=tmp, TEMP=tmp, TMP=tmp, PATH=tmp)
    data = root / "JMux/data"
    def run(*args, code=0, **extra):
        p = subprocess.run([binary, *args], env={**env, **extra}, cwd=tmp,
                           stdin=subprocess.DEVNULL, capture_output=True, timeout=20)
        assert p.returncode == code, (args[0], p.returncode)
        assert b"fixture-secret" not in p.stdout + p.stderr
        return p.stdout + p.stderr

    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = str(sock.getsockname()[1])
    setup = ["setup", "--no-service", "--origin", "https://jmux.test",
             "--rp-id", "jmux.test", "--workspace", str(project), "--port", port]
    run("doctor", code=1)
    run(*setup, "--rp-id", "wrong.invalid", code=1)
    run(*setup, "--origin", "https://fixture-secret@jmux.test", code=1)
    assert not (data / "jmux.env").exists()
    run(*setup, "--terminal-write", "1")
    database = data / "jmux.db"
    assert database.exists()
    identity = database.stat().st_ino
    run("setup", "--no-service")
    assert database.stat().st_ino == identity
    config = (data / "jmux.env").read_text(encoding="utf8")
    assert "JMUX_TERMINAL_WRITE=1" in config and str(project) in config
    assert f"127.0.0.1:{port}".encode() in run("status")
    # 损坏的 PATH 入口不能遮住可用的桌面包。没有桌面包时仍报告缺失。
    desktop_only = run("doctor", code=1)
    invalid_cli = root / "codex.exe"
    invalid_cli.write_bytes(b"invalid fixture")
    missing = run("doctor", code=1)
    invalid_cli.unlink()
    expected = b"ok    codex (exe)" if b"ok    codex (exe)" in desktop_only else b"warn  codex"
    assert expected in missing and b"warn  claude" in missing
    node = shutil.which("node.exe")
    assert node
    for cli,name,entry in [("codex","@openai/codex","bin/codex.js"),("claude","@anthropic-ai/claude-code","cli.js")]:
        pkg=root/"node_modules"/name
        (pkg/entry).parent.mkdir(parents=True,exist_ok=True)
        (pkg/"package.json").write_text('{"name":"%s","bin":{"%s":"%s"}}'%(name,cli,entry))
        (pkg/entry).write_text('console.log("fixture-cli 1.2.3")')
    env["PATH"]=tmp+os.pathsep+str(Path(node).parent)
    report = run("doctor", JMUX_READ_ONLY="1")
    assert b"skip" in report and b"false" in report
    if b"ok    codex (exe)" in desktop_only:
        assert b"ok    codex (exe)" in report
    else:
        assert b"ok    codex (npm) 1.2.3" in report
    # 模拟托盘创建的配置和一条在 TLS 握手时断开的公网入口，不连接真实站点。
    def respond(listener, health):
        with listener.accept()[0] as conn:
            conn.settimeout(5)
            conn.recv(4096)
            if health:
                conn.sendall(b'HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n'
                             b'{"product":"jmux","status":"ok","bootId":"fixture-secret"}')

    with socket.socket() as local, socket.socket() as public:
        threads=[]
        for listener in (local,public):
            listener.bind(("127.0.0.1",0))
            listener.listen()
            listener.settimeout(15)
            worker=threading.Thread(target=respond,args=(listener,listener is local),daemon=True)
            worker.start()
            threads.append(worker)
        (data/"jmux.env").write_text(
            f"PUBLIC_ORIGIN=https://localhost:{public.getsockname()[1]}\nRP_ID=localhost\n"
            f"SERVER_PORT={local.getsockname()[1]}\n",encoding="utf8")
        report=run("doctor","--check-proxy",code=1)
        for worker in threads:
            worker.join(2)
            assert not worker.is_alive()
        assert "公网 /health".encode() in report and b"TLS" in report
        assert "桌面版自动发现".encode() in report and b"JMUX_WORKSPACE_ROOTS" not in report
        (data/"jmux.env").write_text(config,encoding="utf8")
        print("无工作区的桌面配置、TLS 握手中断和启动标识脱敏通过")
    extra = root / "附加 项目"
    extra.mkdir()
    roots = json.dumps([str(extra)], ensure_ascii=False)
    run("setup", "--no-service", "--workspace-roots", roots)
    assert "工作区数量 2".encode() in run("doctor")
    saved = (data / "jmux.env").read_text(encoding="utf8")
    assert "JMUX_WORKSPACE_ROOTS=" + roots in saved
    for invalid in ["", "bad", "{}", json.dumps([str(project)]), json.dumps([str(root / "missing")])]:
        run("setup", "--no-service", "--workspace-roots", invalid, code=1)
        assert (data / "jmux.env").read_text(encoding="utf8") == saved
    extra.rename(root / "old")
    assert b"JMUX_WORKSPACE_ROOTS" in run("doctor", code=1)
    run("setup", "--no-service", "--workspace-roots", "[]")
    assert "工作区数量 1".encode() in run("doctor")
    unsafe = root / "acl-fixture"
    unsafe.mkdir()
    subprocess.run([str(Path(env["SystemRoot"]) / "System32/icacls.exe"),str(unsafe),
                    "/grant","*S-1-1-0:(R)"],check=True,capture_output=True)
    run(*setup,JMUX_DATA_DIR=str(unsafe),code=1)
    assert not list(unsafe.iterdir())
    with socket.socket() as s:
        s.bind(("127.0.0.1",0))
        s.listen()
        run("doctor", SERVER_PORT=str(s.getsockname()[1]),code=1)
    run("doctor",JMUX_WORKSPACE_HOME=str(root/"missing"),code=1)
    assert b"JMUX_PROXY_CA_FILE" in run("doctor","--check-proxy",JMUX_PROXY_CA_FILE=str(root/"missing-ca.pem"),code=1)
    run("doctor","--check-proxy",HOST="127.0.0.1",SERVER_PORT="1",code=1)
    assert b"Pairing code" not in run("pair",SERVER_PORT="1",code=1)
    other=root/"override"
    run(*setup,JMUX_DATA_DIR=str(other))
    assert (other/"jmux.db").is_file()
    print("首次配置、重复配置、路径、凭据脱敏、CLI 缺失、端口和配对前检查通过")
