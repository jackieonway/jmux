"""隔离 tmux 的终端准入反例。只向本次创建的合成读取器写入标记。"""
import fcntl
import os
import pathlib
import platform
import pty
import select
import shlex
import struct
import subprocess as sp
import sys
import tempfile
import termios
import time
import tty


def reader(name):
    tty.setraw(0)
    print('ready-' + name, flush=True)
    with open(name + '.input', 'ab', buffering=0) as output:
        while True:
            if name in ('before','direct'):
                if not pathlib.Path(name+'.release').exists():
                    time.sleep(0.02)
                    continue
                if name == 'before':
                    return
                os.execv(sys.executable,[sys.executable,__file__,'reader','direct-next'])
            chunk = os.read(0, 1024)
            if not chunk:
                break
            output.write(chunk)
            os.write(1, chunk)


def until(check, timeout=4):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if check():
            return
        time.sleep(0.02)
    raise AssertionError('等待隔离测试条件超时: ' + str(check.__code__.co_firstlineno))


def size(fd, cols, rows):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack('HHHH', rows, cols, 0, 0))


def run(root):
    socket = str(root / 'only-test.sock')
    cli = ['tmux', '-S', socket, '-f', '/dev/null']
    env = dict(HOME=str(root), PATH=os.environ['PATH'], TERM='xterm-256color', LANG='C.UTF-8', LC_ALL='C.UTF-8')
    proc = [sys.executable, str(pathlib.Path(__file__).resolve()), 'reader']
    children = []
    fds = []

    def tm(*args, check=True):
        return sp.run([*cli, *args], cwd=root, env=env, stdin=sp.DEVNULL, capture_output=True,
                      text=True, check=check, timeout=5).stdout.strip()

    def data(name):
        f = root / (name + '.input')
        return f.read_bytes() if f.exists() else b''

    def display(pane, fmt):
        return tm('display-message', '-p', '-t', pane, fmt)

    def attach(session):
        master, slave = pty.openpty()
        fds.append(master)
        size(master, 90, 30)
        child = sp.Popen([*cli, 'attach-session', '-t', session], stdin=slave, stdout=slave,
                         stderr=slave, cwd=root, env=env, start_new_session=True)
        os.close(slave)
        children.append(child)
        until(lambda: display(session, '#{session_attached}') == '1')
        return master, child

    try:
        print(platform.system(), platform.release(), tm('-V'))
        a = tm('new-session', '-d', '-s', 'base', '-P', '-F', '#{pane_id}', *proc, 'a')
        b = tm('split-window', '-d', '-t', a, '-P', '-F', '#{pane_id}', *proc, 'b')
        assert a.startswith('%') and b.startswith('%') and a != b
        until(lambda: (root / 'b.input').exists() and (root / 'a.input').exists())
        tm('new-session', '-d', '-s', 'group', '-t', 'base')
        master, grouped = attach('group')
        tm('select-pane', '-t', a)
        assert display('group', '#{pane_id}') == a
        # Barrier: switch after validation, before writing the attached PTY.
        tm('select-pane', '-t', b)
        os.write(master, b'group-probe')
        until(lambda: b'group-probe' in data('b'))
        assert not data('a')
        print('分组 PTY：切换焦点后标记进入 B（不准入）')
        tm('send-keys', '-t', a, '-l', 'explicit')
        until(lambda: data('a') == b'explicit')
        assert b'explicit' not in data('b')
        print('显式目标：切换焦点不影响 A')
        # Control-mode receives output from multiple panes. Compare the filtered stream.
        control = sp.Popen([*cli, '-C', 'attach-session', '-f', 'ignore-size', '-t', 'base'],
                           stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.DEVNULL, cwd=root,env=env,bufsize=0)
        children.append(control)
        until(lambda: display('base', '#{session_attached}') == '1')
        stream = bytearray()
        def received(marker):
            if select.select([control.stdout], [], [], 0.1)[0]:
                stream.extend(os.read(control.stdout.fileno(), 65536))
            return marker in stream
        until(lambda: received(b'%session-changed'))
        snapshot = tm('capture-pane','-p','-t',a)
        assert 'explicit' in snapshot and 'group-probe' not in snapshot
        tm('send-keys','-t',b,'-l','foreign-sample')
        until(lambda: received(b'foreign-sample'))
        control.stdin.write(f'send-keys -t {a} -l local-sample\n'.encode())
        until(lambda: received(b'local-sample'))
        frames = [line for line in stream.splitlines() if line.startswith(f'%output {a} '.encode())]
        assert b'local-sample' in b''.join(frames) and b'foreign-sample' not in b''.join(frames)
        print('控制流：初始快照与后续标记可见，按 pane 精确过滤排除 B')
        tm('set-buffer','-b','test','中文输入')
        tm('paste-buffer','-d','-b','test','-t',a)
        tm('send-keys','-t',a,'C-c','Tab')
        until(lambda:data('a').endswith('中文输入'.encode()+b'\x03\t'))
        old = data('a')
        tm('copy-mode','-t',a)
        assert display(a,'#{pane_in_mode}')=='1'
        tm('send-keys','-t',a,'-X','cancel')
        assert data('a')==old
        print('中文、Ctrl+C、Tab 原始字节正确；复制模式拒绝业务输入')
        assert display(a,'#{synchronize-panes}') in ['0','off']
        tm('set-window-option','-t',a,'synchronize-panes','on')
        control.stdin.write(f'send-keys -t {a} -l sync-probe\n'.encode())
        until(lambda:b'sync-probe' in data('b'))
        tm('set-window-option','-t',a,'synchronize-panes','off')
        print('显式目标：校验后开启同步，B 收到标记（不准入）')
        # Changing a window size in a group changes the shared desktop window too.
        tm('resize-window','-t','group','-x','103','-y','33')
        assert display('base','#{window_width}x#{window_height}')=='103x33'
        grouped.kill();grouped.wait(timeout=3)
        until(lambda:display('group','#{session_attached}')=='0')
        assert display('base','#{window_width}x#{window_height}')=='103x33'
        print('多客户端改尺寸：共享窗口受影响，异常退出后仍为修改值')
        pid=display(a,'#{pane_pid}')
        tm('respawn-pane','-k','-t',a,*proc,'replacement')
        until(lambda:(root/'replacement.input').exists())
        assert display(a,'#{pane_pid}')!=pid
        control.stdin.write(f'send-keys -t {a} -l generation-probe\n'.encode())
        until(lambda:b'generation-probe' in data('replacement'))
        print('显式目标：respawn 沿用 pane ID，新进程收到标记（不准入）')
        tm('kill-pane','-t',a)
        c=tm('split-window','-d','-t',b,'-P','-F','#{pane_id}',*proc,'c')
        assert c!=a
        until(lambda:(root/'c.input').exists())
        tm('send-keys','-t',a,'-l','gone',check=False)
        assert not data('c')
        print('删除重建：旧 pane ID 失效，未回退到 C')
        # A tmux-side pane_pid check does not guard a foreground child of a persistent shell.
        command = ' ; '.join(shlex.join([*proc,name]) for name in ['before','after'])
        tm('respawn-pane','-k','-t',c,'/bin/bash','-c',command+' ; :')
        until(lambda:(root/'before.input').exists())
        parent=display(c,'#{pane_pid}')
        child_pid=pathlib.Path(f'/proc/{parent}/task/{parent}/children').read_text().split()[0]
        assert os.readlink(f'/proc/{child_pid}/cwd')==str(root)
        (root/'before.release').touch()
        until(lambda:(root/'after.input').exists())
        assert display(c,'#{pane_pid}')==parent
        tm('if-shell','-F','-t',c,'#{==:#{pane_pid},'+parent+'}',f'send-keys -t {c} -l child-probe')
        until(lambda:b'child-probe' in data('after'))
        print('服务端 pane_pid 条件：前台子进程换代后仍命中（不准入）')
        # Even a direct pane process can exec a new program image without changing PID/starttime.
        tm('respawn-pane','-k','-t',c,*proc,'direct')
        until(lambda:(root/'direct.input').exists())
        direct=display(c,'#{pane_pid}')
        def generation():
            return pathlib.Path(f'/proc/{direct}/stat').read_text().rsplit(')',1)[1].split()[19]
        started=generation()
        (root/'direct.release').touch()
        until(lambda:(root/'direct-next.input').exists())
        assert display(c,'#{pane_pid}')==direct and generation()==started
        tm('if-shell','-F','-t',c,'#{==:#{pane_pid},'+direct+'}',f'send-keys -t {c} -l exec-probe')
        until(lambda:b'exec-probe' in data('direct-next'))
        print('直接进程：exec 后 PID、启动时间不变，新程序仍可接收输入')
    finally:
        for child in children:
            if child.poll() is None: child.kill()
            child.wait(timeout=3)
        for fd in fds: os.close(fd)
        if os.path.exists(socket): tm('kill-server',check=False)


if __name__=='__main__':
    if len(sys.argv)==3 and sys.argv[1]=='reader': reader(sys.argv[2])
    else:
        with tempfile.TemporaryDirectory(prefix='jmux-admission-') as tmp: run(pathlib.Path(tmp))
