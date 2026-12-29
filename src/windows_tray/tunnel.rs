//! 用户选择的本机 frpc。配置只包含环境模板，令牌不写入 TOML、命令行或日志。
use super::{settings::*, *};
use std::{
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use windows_sys::Win32::{Security::Credentials::*, System::JobObjects::AssignProcessToJobObject};

pub(super) const NETWORK: usize = 601;
pub(super) const SAVE: usize = 602;
pub(super) const STATUS: usize = 603;
const ENABLE: usize = 604;
const SECRET: usize = 605;
pub(super) const KEYS: [&str; 4] = [
    "JMUX_FRPC_PATH",
    "JMUX_FRPC_SERVER",
    "JMUX_FRPC_PORT",
    "JMUX_FRPC_SUBDOMAIN",
];
static MESSAGE: Mutex<&str> = Mutex::new("已有 HTTPS 代理");
pub(super) fn status() -> String {
    MESSAGE.lock().unwrap().to_string()
}
fn report(value: &'static str) {
    *MESSAGE.lock().unwrap() = value;
    post(move |h| text(h, STATUS, value));
}

#[derive(Clone)]
struct Config {
    exe: PathBuf,
    host: String,
    port: u16,
    subdomain: String,
}
fn value(key: &str) -> String {
    std::env::var(key).unwrap_or_default()
}
fn dns(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}
impl Config {
    fn parse([exe, host, port, subdomain]: [String; 4], origin: &str) -> Result<Self, String> {
        let path = PathBuf::from(&exe);
        if !path.is_absolute()
            || exe.as_bytes().get(1) != Some(&b':')
            || !path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("frpc.exe"))
            || !path.is_file()
        {
            return Err("请选择可信的本机 frpc.exe 完整路径。".into());
        }
        let port = port
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or("控制端口无效。")?;
        if !dns(&host)
            || !dns(&subdomain)
            || subdomain.contains('.')
            || !reqwest::Url::parse(origin)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .is_some_and(|name| name.starts_with(&(subdomain.clone() + ".")))
        {
            return Err("请核对服务端域名、子域名和手机访问地址。".into());
        }
        Ok(Self {
            exe: path,
            host,
            port,
            subdomain,
        })
    }
    fn target(&self) -> io::Result<String> {
        let hash = Sha256::digest(
            serde_json::json!([
                instance_key()?,
                self.exe,
                self.host,
                self.port,
                self.subdomain
            ])
            .to_string(),
        );
        Ok(format!("JMux/frpc/{hash:x}"))
    }
    fn template(&self, local: &config::DeploymentConfig) -> String {
        let address = if local.bind_host == "localhost" {
            "127.0.0.1"
        } else {
            local.bind_host.trim_matches(['[', ']'])
        };
        format!(
            r#"# JMux managed proxy
serverAddr = "{}"
serverPort = {}
transport.tls.enable = true
auth.method = "token"
auth.token = {{{{ .Envs.JMUX_FRPC_AUTH }}}}
loginFailExit = true
[[proxies]]
name = "jmux-{}"
type = "http"
localIP = "{}"
localPort = {}
subdomain = "{}"
requestHeaders.set.X-Forwarded-Proto = "https"
"#,
            self.host, self.port, self.subdomain, address, local.port, self.subdomain
        )
    }
}

fn read_secret(name: &str) -> io::Result<Option<Vec<u8>>> {
    let mut ptr = null_mut();
    // SAFETY: 凭据缓冲区属于系统，复制后立即归还。
    unsafe {
        if CredReadW(wide(name).as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) == 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
                return Ok(None);
            }
            return Err(e);
        }
        let value = if (*ptr).CredentialBlobSize > 0 && !(*ptr).CredentialBlob.is_null() {
            Some(
                std::slice::from_raw_parts(
                    (*ptr).CredentialBlob,
                    (*ptr).CredentialBlobSize as usize,
                )
                .to_vec(),
            )
        } else {
            None
        };
        CredFree(ptr.cast());
        Ok(value)
    }
}
fn store_secret(name: &str, secret: Option<&[u8]>) -> io::Result<()> {
    let mut target = wide(name);
    // SAFETY: 名称和凭据只在同步调用期间借用，作用域为当前 Windows 用户。
    unsafe {
        let result = match secret {
            Some(bytes) => {
                let mut user = wide("JMux");
                let cred = CREDENTIALW {
                    Type: CRED_TYPE_GENERIC,
                    Persist: CRED_PERSIST_LOCAL_MACHINE,
                    TargetName: target.as_mut_ptr(),
                    UserName: user.as_mut_ptr(),
                    CredentialBlob: bytes.as_ptr().cast_mut(),
                    CredentialBlobSize: bytes.len() as u32,
                    ..Default::default()
                };
                CredWriteW(&cred, 0)
            }
            None => CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0),
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

// 即使 frpc.exe 已移走，也能按原配置定位本实例的凭据。
pub(crate) fn remove_tunnel_secret() -> io::Result<()> {
    let pairs = config::read_env_file(&config::env_file_path())?;
    let [Some(exe), Some(host), Some(port), Some(subdomain)] = KEYS.map(|key| {
        pairs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }) else {
        return Ok(());
    };
    let config = Config {
        exe: exe.into(),
        host: host.clone(),
        port: port.parse().map_err(|_| io::ErrorKind::InvalidData)?,
        subdomain: subdomain.clone(),
    };
    match store_secret(&config.target()?, None) {
        Err(e) if e.raw_os_error() == Some(ERROR_NOT_FOUND as i32) => Ok(()),
        result => result,
    }
}

pub(super) fn open(hwnd: HWND) {
    page(hwnd, 534);
    label(hwnd, TITLE, "网络接入", [22, 14, 420, 30]);
    check(
        hwnd,
        ENABLE,
        "使用本机 frpc（关闭时使用已有 HTTPS 代理）",
        [22, 48, 416, 32],
        value("JMUX_FRPC_ENABLED") == "1",
    );
    for (i, caption) in ["可信 frpc.exe 绝对路径", "frps 地址", "控制端口", "子域名"]
        .iter()
        .enumerate()
    {
        let [x, y, w] = [
            [22, 85, 416],
            [22, 141, 286],
            [322, 141, 116],
            [22, 197, 416],
        ][i];
        label(hwnd, 0, caption, [x, y, w, 22]);
        let mut old = value(KEYS[i]);
        if i == 2 && old.is_empty() {
            old = "7000".into()
        }
        edit(hwnd, 610 + i, &old, [x, y + 22, w, 28], 0);
    }
    label(
        hwnd,
        0,
        "令牌（留空仅复用相同配置的已保存凭据）",
        [22, 260, 416, 22],
    );
    edit(hwnd, SECRET, "", [22, 286, 416, 28], ES_PASSWORD as u32);
    label(
        hwnd,
        NOTE,
        &format!(
            "{}  ·  {}\n仅转发到本机回环地址。修改后将重启 JMux。",
            status(),
            value("PUBLIC_ORIGIN")
        ),
        [22, 332, 418, 78],
    );
    button(hwnd, BACK, "取消", [22, 424, 110, 34]);
    button(hwnd, SAVE, "保存并重启", [260, 424, 178, 34]);
}
pub(super) fn save(hwnd: HWND) {
    let enabled = checked(hwnd, ENABLE);
    let values = std::array::from_fn(|i| input(hwnd, 610 + i));
    let secret = input(hwnd, SECRET);
    text(hwnd, SECRET, "");
    apply_with(hwnd, SAVE, move || save_config(enabled, values, secret));
}
pub(super) fn save_config(
    enabled: bool,
    values: [String; 4],
    secret: String,
) -> Result<(), String> {
    let mut changes = Updates::new();
    changes.insert(
        "JMUX_FRPC_ENABLED".into(),
        Some(if enabled { "1" } else { "0" }.into()),
    );
    let previous = Config::parse(KEYS.map(value), &value("PUBLIC_ORIGIN"))
        .ok()
        .and_then(|s| s.target().ok());
    let failure = || "无法访问当前用户凭据存储。".to_string();
    if !enabled {
        validate_save(&changes)?;
        if let Some(name) = previous {
            let _ = store_secret(&name, None);
        }
        return Ok(());
    }
    let config = Config::parse(values.clone(), &value("PUBLIC_ORIGIN"))?;
    let target = config.target().map_err(|_| failure())?;
    let old = read_secret(&target).map_err(|_| failure())?;
    for (key, val) in KEYS.into_iter().zip(values) {
        changes.insert(key.into(), Some(val));
    }
    if !secret.is_empty() {
        store_secret(&target, Some(secret.as_bytes())).map_err(|_| failure())?;
    } else if old.is_none() {
        return Err("首次启用或变更目标时请填写令牌。".into());
    }
    if let Err(e) = validate_save(&changes) {
        if !secret.is_empty() {
            store_secret(&target, old.as_deref()).map_err(|_| failure())?
        }
        return Err(e);
    }
    if let Some(previous) = previous.filter(|n| n != &target) {
        let _ = store_secret(&previous, None);
    }
    Ok(())
}

struct RuntimeFile(PathBuf);
impl Drop for RuntimeFile {
    fn drop(&mut self) {
        let _ = cleanup(&self.0);
    }
}
fn cleanup(path: &Path) -> io::Result<()> {
    if path.try_exists()? {
        let file = std::fs::File::open(path)?;
        if !windows_data::owns_file(&file)
            || !std::fs::read_to_string(path)?.starts_with("# JMux managed proxy\n")
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        drop(file);
        std::fs::remove_file(path)?;
    }
    Ok(())
}
fn runtime_file(path: PathBuf, template: &str) -> io::Result<RuntimeFile> {
    use std::io::Write;
    cleanup(&path)?;
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)?;
    file.write_all(template.as_bytes())?;
    Ok(RuntimeFile(path))
}

async fn run_once(
    cfg: &Config,
    local: &config::DeploymentConfig,
    file: &RuntimeFile,
    secret: &[u8],
) -> io::Result<bool> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let token = std::str::from_utf8(secret).map_err(|_| io::ErrorKind::InvalidData)?;
    let mut command = tokio::process::Command::new(&cfg.exe);
    command
        .arg("-c")
        .arg(&file.0)
        .env_clear()
        .current_dir(file.0.parent().unwrap())
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for key in ["SystemRoot", "WINDIR", "TEMP", "TMP", "USERPROFILE"] {
        if let Some(v) = std::env::var_os(key) {
            command.env(key, v);
        }
    }
    // 环境变量为带引号的 TOML 字符串，配置模板本身不含凭据。
    command.env("JMUX_FRPC_AUTH", serde_json::json!(token).to_string());
    let job = crate::conpty::new_job()?;
    let mut child = command.spawn()?;
    // SAFETY: 只关联此次启动的进程句柄，Job 随本次尝试释放。
    if unsafe {
        AssignProcessToJobObject(
            job.as_raw_handle(),
            child.raw_handle().ok_or(io::ErrorKind::NotFound)?,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut online = false;
    let poll = tokio::time::sleep(Duration::from_secs(2));
    tokio::pin!(poll);
    let mut logging = true;
    loop {
        tokio::select! {
            // 同时退出时先消费已写入的冲突诊断。
            biased;
            line=lines.next_line(), if logging=>{
                if let Some(line)=line? {
                    if conflict(&line){
                        let _=child.kill().await;
                        return Ok(true)
                    }
                }else{logging=false}
            },
            _=child.wait()=>return Ok(false),
            _=&mut poll=>{
                let ok=windows_data::check_proxy(local, None).await.is_ok();
                if ok!=online || !ok{report(if ok {"手机入口已核验"}else{"等待 HTTPS 入口，请检查域名"});}
                online=ok;
                poll.as_mut().reset(tokio::time::Instant::now()+Duration::from_secs(if ok{60}else{15}));
            }
        }
    }
}
fn conflict(line: &str) -> bool {
    let s = line.to_ascii_lowercase();
    s.contains("already exists") || s.contains("already in use")
}
pub(super) async fn manage(cfg: config::DeploymentConfig, boot: String) {
    let Ok(key) = instance_key() else { return };
    let path = config::data_dir().join(format!("{key}.toml"));
    if cleanup(&path).is_err() {
        report("运行文件冲突，未启动隧道");
        return;
    }
    if value("JMUX_FRPC_ENABLED") != "1" {
        return;
    }
    if !config::is_loopback_bind_host(&cfg.bind_host) {
        report("仅允许本机回环转发");
        return;
    }
    let Ok(settings) = Config::parse(
        KEYS.map(value),
        cfg.public_origin.as_deref().unwrap_or_default(),
    ) else {
        report("请检查 frpc 和地址");
        return;
    };
    let Some(secret) = settings
        .target()
        .ok()
        .and_then(|key| read_secret(&key).ok().flatten())
    else {
        report("请重新填写隧道凭据");
        return;
    };
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3))
        .build()
    else {
        return;
    };
    let Ok(file) = runtime_file(path, &settings.template(&cfg)) else {
        report("无法创建私有运行文件");
        return;
    };
    let host = if cfg.bind_host.contains(':') {
        "[::1]"
    } else {
        "127.0.0.1"
    };
    let mut wait = 2;
    loop {
        if windows_data::health(&client, &format!("http://{host}:{}", cfg.port))
            .await
            .is_ok_and(|id| id == boot)
        {
            report("正在连接专用隧道…");
            match run_once(&settings, &cfg, &file, &secret).await {
                Ok(true) => {
                    report("代理同名冲突，已停止");
                    break;
                }
                Ok(false) => report("隧道断开，等待重试"),
                Err(_) => {
                    report("frpc 启动失败，请检查路径");
                    break;
                }
            }
        } else {
            report("本机检查未通过，等待重试");
        }
        tokio::time::sleep(Duration::from_secs(wait)).await;
        wait = (wait * 2).min(60);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn managed_credentials() {
        let target = format!("JMux/test/{}", uuid::Uuid::new_v4());
        assert!(read_secret(&target).unwrap().is_none());
        store_secret(&target, Some(b"isolated-test")).unwrap();
        let value = read_secret(&target);
        store_secret(&target, None).unwrap();
        assert_eq!(value.unwrap().unwrap(), b"isolated-test");
        assert!(read_secret(&target).unwrap().is_none());
    }

    #[tokio::test]
    #[ignore = "由 tests/windows_tunnel.py 创建隔离进程"]
    async fn managed_lifecycle() {
        let exe = std::env::var("JMUX_FAKE_FRPC").unwrap();
        let origin = "https://test.example.invalid";
        let inputs = [exe, "example.invalid".into(), "7000".into(), "test".into()];
        let cfg = Config::parse(inputs.clone(), origin).unwrap();
        let mut invalid = inputs;
        invalid[1] = "server\"\nextra".into();
        assert!(Config::parse(invalid, origin).is_err());
        let mut local = config::read_deployment_config(&Default::default()).config;
        local.public_origin = Some(origin.into());
        let path = cfg.exe.with_extension("toml");
        let template = cfg.template(&local);
        assert!(template.contains("{{ .Envs.JMUX_FRPC_AUTH }}"));
        assert!(!template.contains("isolated-test"));
        std::fs::write(&path, "foreign").unwrap();
        assert!(runtime_file(path.clone(), &template).is_err());
        std::fs::write(&path, "# JMux managed proxy\nstale").unwrap();
        let file = runtime_file(path.clone(), &template).unwrap();
        assert_eq!(std::fs::read_to_string(&file.0).unwrap(), template);
        for (mode, expected) in [("conflict", true), ("offline", false), ("conflict", true)] {
            std::fs::write(cfg.exe.with_extension("mode"), mode).unwrap();
            let result = run_once(&cfg, &local, &file, b"isolated-test")
                .await
                .unwrap();
            assert_eq!(result, expected);
        }
        std::fs::write(cfg.exe.with_extension("mode"), "wait").unwrap();
        let own = cfg.exe.with_extension("pid");
        {
            let run = run_once(&cfg, &local, &file, b"isolated-test");
            tokio::pin!(run);
            tokio::select! {
                _=&mut run=>panic!("测试进程提前退出"),
                _=tokio::time::sleep(Duration::from_millis(1300))=>{}
            }
            assert!(own.is_file());
        }
        drop(file);
        assert!(!path.exists());
    }
}
