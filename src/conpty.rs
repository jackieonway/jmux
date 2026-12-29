//! Windows 原生终端。Job 由宿主独占，创建时原子绑定，不存在未受控的子进程窗口。
use crate::provider_cli::{private, Program};
use std::{
    env,
    ffi::OsStr,
    fs::File,
    io::{self, Read},
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    thread,
};
use windows_sys::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{Console::*, JobObjects::*, Pipes::CreatePipe, Threading::*},
};

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn hresult(hr: i32) -> io::Result<()> {
    if hr < 0 {
        Err(io::Error::other(format!("ConPTY HRESULT {hr:#x}")))
    } else {
        Ok(())
    }
}

fn wide(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut w: Vec<_> = value.encode_wide().collect();
    if w.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    w.push(0);
    Ok(w)
}

fn environment(agent: Option<&str>, remote: bool) -> Vec<u16> {
    let mut vars = env::vars_os()
        .filter(|(key, _)| {
            if remote {
                return [
                    "SystemRoot",
                    "WINDIR",
                    "USERPROFILE",
                    "HOMEDRIVE",
                    "HOMEPATH",
                    "PROGRAMDATA",
                ]
                .iter()
                .any(|name| key.eq_ignore_ascii_case(name));
            }
            !private(key) && !key.eq_ignore_ascii_case("TERM")
        })
        .collect::<Vec<_>>();
    vars.push(("TERM".into(), "xterm-256color".into()));
    if let Some(bootstrap) = agent {
        vars.push(("JMUX_AGENT".into(), bootstrap.into()));
        for name in [
            "JMUX_CLI_PATH",
            "JMUX_WORKSPACE_HOME",
            "JMUX_WORKSPACE_ROOTS",
        ] {
            if let Some(value) = env::var_os(name) {
                vars.push((name.into(), value));
            }
        }
    }
    vars.sort_by_cached_key(|(k, _)| k.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (k, v) in vars {
        block.extend(k.encode_wide());
        block.push(61);
        block.extend(v.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

/// 子代理需要自己的原生控制台和独立的标准流。只传一次性引导材料，
/// 不继承宿主文件句柄、控制台事件或服务端私有环境。
pub fn spawn_agent(bootstrap: &str) -> io::Result<OwnedHandle> {
    #[cfg(not(test))]
    let (path, args) = (env::current_exe()?, vec!["--pty-agent".into()]);
    #[cfg(test)]
    let (path, args) = match env::var_os("JMUX_TEST_AGENT_BINARY") {
        Some(path) if Path::new(&path).is_absolute() => (path.into(), vec!["--pty-agent".into()]),
        Some(_) => return Err(io::ErrorKind::InvalidInput.into()),
        None => (
            env::current_exe()?,
            vec![
                "--exact".into(),
                "windows_sessions::agent::tests::agent_entry".into(),
            ],
        ),
    };
    let program = Program {
        exe: path,
        script: None,
    };
    let exe = wide(program.exe.as_os_str())?;
    let mut line = program.command_line(&args)?;
    let block = environment(Some(bootstrap), false);
    let mut pi = PROCESS_INFORMATION::default();
    let info = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: 0,
        ..Default::default()
    };
    // SAFETY: 所有字符串均以 NUL 结尾。创建成功后两个返回句柄各移交一次。
    unsafe {
        check(CreateProcessW(
            exe.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT,
            block.as_ptr().cast(),
            null(),
            &info,
            &mut pi,
        ))?;
        drop(OwnedHandle::from_raw_handle(pi.hThread));
        Ok(OwnedHandle::from_raw_handle(pi.hProcess))
    }
}

fn pipe() -> io::Result<(File, File)> {
    let (mut r, mut w) = (null_mut(), null_mut());
    // SAFETY: 成功时两个不可继承的新句柄分别移交给 File。
    unsafe {
        check(CreatePipe(&mut r, &mut w, null(), 0))?;
        Ok((File::from_raw_handle(r), File::from_raw_handle(w)))
    }
}

pub(crate) fn new_job() -> io::Result<OwnedHandle> {
    // SAFETY: 匿名 Job 只有一个所有者，失败路径同样关闭句柄。
    unsafe {
        let h = CreateJobObjectW(null(), null());
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(h);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        check(SetInformationJobObject(
            h,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        ))?;
        Ok(job)
    }
}

struct Attributes(Vec<usize>);
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: 仅对已初始化的列表调用，底层存储在调用期间有效。
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) }
    }
}

pub struct Console(HPCON);
impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: Console 独占 HPCON，输出线程持续读到 EOF。
        unsafe { ClosePseudoConsole(self.0) }
    }
}
impl Console {
    pub fn resize(&self, cols: i16, rows: i16) -> io::Result<()> {
        if cols <= 0 || rows <= 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // SAFETY: 借用期间句柄保持打开。
        hresult(unsafe { ResizePseudoConsole(self.0, COORD { X: cols, Y: rows }) })
    }
}

pub struct Child {
    pub job: OwnedHandle,
    pub input: File,
    pub console: Console,
    pub process: OwnedHandle,
    pub pid: u32,
}
pub fn exited(process: &OwnedHandle, timeout: u32) -> io::Result<bool> {
    // SAFETY: 持有进程句柄，等待不占用终端读写线程。
    match unsafe { WaitForSingleObject(process.as_raw_handle(), timeout) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(io::Error::last_os_error()),
    }
}

pub fn spawn(
    program: &Program,
    args: &[String],
    cwd: &Path,
    mut output: impl FnMut(&[u8]) + Send + 'static,
) -> io::Result<Child> {
    // 在重定向的宿主上，子进程可能继承宿主流，禁止把终端内容送入日志。
    use std::io::IsTerminal;
    if !(io::stdin().is_terminal() && io::stdout().is_terminal() && io::stderr().is_terminal()) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "请从 Windows 原生控制台启动 JMux",
        ));
    }
    if !cwd.is_absolute() || !program.exe.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut line = program.command_line(args)?;
    let exe = wide(program.exe.as_os_str())?;
    let dir = wide(cwd.as_os_str())?;
    let env = environment(
        None,
        matches!(
            program.exe.file_name().and_then(OsStr::to_str),
            Some("ssh.exe" | "wsl.exe")
        ),
    );
    let job = new_job()?;
    let (reader, input) = pipe()?;
    let (mut out, writer) = pipe()?;
    thread::Builder::new()
        .name("conpty-output".into())
        .spawn(move || {
            let mut buf = [0; 16384];
            while let Ok(n) = out.read(&mut buf) {
                if n == 0 {
                    break;
                }
                output(&buf[..n]);
            }
        })?;
    let mut hpc = 0;
    // SAFETY: 管道均有效，系统在创建成功后持有自己的端点。
    hresult(unsafe {
        CreatePseudoConsole(
            COORD { X: 100, Y: 30 },
            reader.as_raw_handle(),
            writer.as_raw_handle(),
            0,
            &mut hpc,
        )
    })?;
    let console = Console(hpc);
    drop((reader, writer));
    let mut bytes = 0;
    let mut pi = PROCESS_INFORMATION::default();
    let job_handle = job.as_raw_handle();
    // SAFETY: 列表按指针宽度对齐，Job、HPCON、参数及环境的生命周期覆盖 CreateProcessW。
    // PSEUDOCONSOLE 属性直接接收 HPCON，JOB_LIST 接收 HANDLE 数组指针。
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes);
        if bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let attrs = buf.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(attrs, 2, 0, &mut bytes))?;
        let _attrs = Attributes(buf);
        check(UpdateProcThreadAttribute(
            attrs,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            hpc as *const _,
            size_of::<HPCON>(),
            null_mut(),
            null(),
        ))?;
        check(UpdateProcThreadAttribute(
            attrs,
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            (&raw const job_handle).cast(),
            size_of::<HANDLE>(),
            null_mut(),
            null(),
        ))?;
        let mut info = STARTUPINFOEXW::default();
        info.StartupInfo.cb = size_of_val(&info) as u32;
        info.lpAttributeList = attrs;
        check(CreateProcessW(
            exe.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            env.as_ptr().cast(),
            dir.as_ptr(),
            &info.StartupInfo,
            &mut pi,
        ))?;
        drop(OwnedHandle::from_raw_handle(pi.hThread));
        Ok(Child {
            job,
            input,
            console,
            process: OwnedHandle::from_raw_handle(pi.hProcess),
            pid: pi.dwProcessId,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        sync::mpsc,
        time::{Duration, Instant},
    };
    fn node() -> Program {
        let exe = env::split_paths(&env::var_os("PATH").unwrap())
            .map(|d| d.join("node.exe"))
            .find(|p| p.is_absolute() && p.is_file())
            .unwrap();
        Program { exe, script: None }
    }
    const TREE: &str = r#"
const sub=require('child_process').spawn(process.execPath,['-e','setInterval(()=>{},1000)'],{stdio:'ignore'});
if (!process.stdin.isTTY || !process.stdout.isTTY || Object.keys(process.env).some(k=>/^JMUX_|^JWT_SECRET$|^DATABASE_PATH$/i.test(k))) process.exit(2);
process.stdin.setRawMode(true);
process.stdout.write('SUB='+sub.pid+';');
process.stdin.on('data',b=>{process.stdout.write('HEX='+b.toString('hex')+';');if(b.includes(113)) process.exit()});
setInterval(()=>process.stdout.write('SIZE='+process.stdout.columns+';'+('x'.repeat(2048))+'\r\n'),10)
"#;
    fn until(rx: &mpsc::Receiver<Vec<u8>>, needle: &str) -> String {
        let end = Instant::now() + Duration::from_secs(10);
        let mut buf = vec![];
        loop {
            buf.extend(
                rx.recv_timeout(end.saturating_duration_since(Instant::now()))
                    .unwrap_or_else(|_| {
                        panic!(
                            "等待 {needle} 超时，夹具输出 {} 字节，开头 {:?}",
                            buf.len(),
                            String::from_utf8_lossy(&buf[..buf.len().min(160)])
                        )
                    }),
            );
            let s = String::from_utf8_lossy(&buf);
            if s.contains(needle) {
                return s.into_owned();
            }
            if buf.len() > 64000 {
                buf.drain(..32000);
            }
        }
    }
    fn start() -> (Child, OwnedHandle, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel();
        let child = spawn(
            &node(),
            &["-e".into(), TREE.into()],
            &env::temp_dir(),
            move |b| {
                let _ = tx.send(b.to_owned());
            },
        )
        .unwrap();
        if exited(&child.process, 1000).unwrap() {
            let mut code = 0;
            unsafe {
                GetExitCodeProcess(child.process.as_raw_handle(), &mut code);
            }
            panic!(
                "夹具提前退出 {code:#x} {:?}",
                rx.try_iter().collect::<Vec<_>>()
            );
        }
        let text = until(&rx, "SUB=");
        let pid = text
            .split("SUB=")
            .nth(1)
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        // SAFETY: 仅请求对本次夹具所创建子进程的等待权限。
        let sub = unsafe {
            OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        assert!(!sub.is_null());
        (child, unsafe { OwnedHandle::from_raw_handle(sub) }, rx)
    }
    #[test]
    fn host_exit() {
        use std::{fs, process::Command};
        if let Some(path) = env::var_os("JMUX_TEST_HOST_PATH") {
            let (child, sub, _) = start();
            // SAFETY: sub 仍然存活且本测试独占该句柄。
            let pid = unsafe { GetProcessId(sub.as_raw_handle()) };
            fs::write(&path, format!("{} {}", child.pid, pid)).unwrap();
            for _ in 0..200 {
                if !Path::new(&path).exists() {
                    std::process::exit(42)
                }
                thread::sleep(Duration::from_millis(50));
            }
            panic!("宿主测试超时")
        }
        let path = env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let mut host = Command::new(env::current_exe().unwrap())
            .args(["--exact", "conpty::tests::host_exit"])
            .env("JMUX_TEST_HOST_PATH", &path)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let ids = loop {
            if let Ok(s) = fs::read_to_string(&path) {
                if s.split_whitespace().count() == 2 {
                    break s;
                }
            }
            assert!(host.try_wait().unwrap().is_none() && Instant::now() < deadline);
            thread::sleep(Duration::from_millis(30));
        };
        let handles: Vec<_> = ids
            .split_whitespace()
            .map(|v| {
                // SAFETY: 只打开本次隔离测试创建的两个进程，取得可等待句柄。
                let h = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, v.parse().unwrap()) };
                assert!(!h.is_null());
                unsafe { OwnedHandle::from_raw_handle(h) }
            })
            .collect();
        fs::remove_file(path).unwrap();
        assert_eq!(host.wait().unwrap().code(), Some(42));
        for h in handles {
            assert!(exited(&h, 5000).unwrap())
        }
    }

    #[test]
    fn trees() {
        let (a, sub, _) = start();
        let (mut b, second, rx) = start();
        assert_ne!(a.pid, b.pid);
        drop(a.job);
        assert!(exited(&a.process, 5000).unwrap() && exited(&sub, 5000).unwrap());
        assert!(!exited(&second, 0).unwrap());
        b.console.resize(119, 35).unwrap();
        until(&rx, "SIZE=119;");
        for (bytes, hex) in [("中", "e4b8ad"), ("\t", "09"), ("\x03", "03")] {
            b.input.write_all(bytes.as_bytes()).unwrap();
            until(&rx, &format!("HEX={hex}"));
        }
        b.input.write_all(b"q").unwrap();
        assert!(exited(&b.process, 5000).unwrap());
        drop(b);
        assert!(exited(&second, 5000).unwrap());
    }
    #[test]
    fn invalid_exe_releases_output() {
        let (tx, rx) = mpsc::channel::<()>();
        let p = Program {
            exe: env::temp_dir().join("jmux-no-such-cli.exe"),
            script: None,
        };
        assert!(spawn(&p, &[], &env::temp_dir(), move |_| {
            let _ = &tx;
        })
        .is_err());
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }
}
