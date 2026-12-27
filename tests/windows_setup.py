"""普通账号首次配置与负例。隔离用户、环境、CLI、端口和数据库。"""
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile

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

    setup = ["setup", "--no-service", "--origin", "https://jmux.test",
             "--rp-id", "jmux.test", "--workspace", str(project)]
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
    assert b"127.0.0.1:3001" in run("status")
    # 即使清空 PATH，已注册的 Codex 桌面包仍可提供 CLI。用不可运行的
    # 本地入口隔离版本探测失败场景，避免意外调用用户的桌面包。
    invalid_cli = root / "codex.exe"
    invalid_cli.write_bytes(b"invalid fixture")
    missing = run("doctor", code=1)
    invalid_cli.unlink()
    assert b"warn  codex" in missing and b"warn  claude" in missing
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
    # 独立数据目录，不继承已配置的主根。无效模式不得写入或覆盖配置。
    account = root / "account"
    opts = dict(JMUX_DATA_DIR=str(account))
    for mode in ("configured", "all", ""):
        run(*setup[:-2], "--workspace-mode", mode, code=1, **opts)
        assert not (account / "jmux.env").exists()
    run(*setup[:-2], "--workspace-mode", "account", **opts)
    saved_account = (account / "jmux.env").read_bytes()
    assert b"JMUX_WORKSPACE_MODE=account" in saved_account and b"JMUX_WORKSPACE_HOME" not in saved_account
    assert b"account" in run("doctor", **opts)
    run("doctor", JMUX_WORKSPACE_MODE="configured", code=1, **opts)
    run("setup", "--workspace-mode", "invalid", code=1, **opts)
    assert (account / "jmux.env").read_bytes() == saved_account
    assert b"configured" in report
    assert b"JMUX_WORKSPACE_MODE" in run("start", JMUX_WORKSPACE_MODE="invalid", code=1, **opts)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = str(sock.getsockname()[1])
    with subprocess.Popen([binary, "start", "--port", port], cwd=tmp,
                          env={**env, **opts, "JMUX_CODEX_DESKTOP": "0"},
                          stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as service:
        try:
            service.communicate(timeout=2)
            raise AssertionError("无主根的账号模式提前退出")
        except subprocess.TimeoutExpired:
            service.terminate()
            stdout, _ = service.communicate(timeout=5)
            assert ("listening on http://127.0.0.1:" + port).encode() in stdout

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
