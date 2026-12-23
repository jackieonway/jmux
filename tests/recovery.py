"""Run only against a private, disposable home and a private tmux server."""
import os, pathlib, shutil, socket, sqlite3, subprocess, sys, tempfile, time, urllib.request

binary = pathlib.Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory(prefix='jmux-rollback-') as tmp:
    home = pathlib.Path(tmp)
    private = home / '.jmux'
    db = private / 'jmux.db'
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        port = sock.getsockname()[1]
    env = dict(HOME=tmp, PATH=os.environ['PATH'], HOST='127.0.0.1', SERVER_PORT=str(port),
               PUBLIC_ORIGIN='https://jmux.test', RP_ID='jmux.test', JMUX_READ_ONLY='1', TMUX_TMPDIR=tmp)
    opts = dict(env=env, cwd=tmp, stdin=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    def run(*args, ok=True):
        proc = subprocess.run(args, **opts, stdout=subprocess.PIPE, timeout=10)
        assert (proc.returncode == 0) == ok, args
        return proc.stdout
    def tmux(*args):
        return run('tmux','-S',str(home/'sock'),'-f','/dev/null',*args)
    def start(save=False):
        with subprocess.Popen([binary,'start'], **opts, stdout=subprocess.DEVNULL) as proc:
            try:
                for _ in range(100):
                    assert proc.poll() is None
                    try:
                        with urllib.request.urlopen(f'http://127.0.0.1:{port}/health',timeout=1) as res:
                            assert res.status==200
                            break
                    except OSError: time.sleep(.05)
                else: raise TimeoutError('startup')
                assert b'not probed' in run(binary,'doctor')
                source = sqlite3.connect(db)
                try:
                    assert source.execute('PRAGMA quick_check').fetchone()==('ok',)
                    if save:
                        source.execute("INSERT INTO app_config(key,value) VALUES ('fixture','retained')")
                        source.commit()
                        dst=sqlite3.connect(home/'backup')
                        try: source.backup(dst)
                        finally: dst.close()
                    assert source.execute("SELECT value FROM app_config WHERE key='fixture'").fetchone()==('retained',)
                finally: source.close()
            finally:
                proc.terminate();proc.wait(timeout=5)
    run(binary,'doctor',ok=False)
    assert not db.exists()
    assert b'No network' in run(binary,'update','--check')
    tmux('new-session','-d','-s','keep','sleep 90')
    try:
        pid=tmux('display-message','-p','#{pane_pid}')
        start(True);start()
        private.rename(home/'failed');private.mkdir(mode=0o700)
        db.write_bytes(b'incompatible fixture')
        run(binary,'doctor',ok=False);run(binary,'start',ok=False)
        assert db.read_bytes()==b'incompatible fixture'
        private.rename(home/'broken');private.mkdir(mode=0o700)
        shutil.copyfile(home/'backup',db);db.chmod(0o600)
        start()
        assert pid==tmux('display-message','-p','#{pane_pid}')
        print('空库、重复启动、在线备份、损坏库拒启与同版本恢复通过，原独立窗格 PID 未变')
    finally: tmux('kill-server')
