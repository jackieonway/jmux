//! Windows 独立终端宿主。一个进程持有一个 Job 和一个 ConPTY。
//! 独立恢复通过显式配置启用，默认保留进程内策略。
mod recovery;
use super::{failed, AppError, Launch, Sessions};
use crate::{conpty, windows_data};
use hmac::{Hmac, Mac};
pub(super) use recovery::{Recovery, Remote};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    io,
    os::windows::io::{AsRawHandle, OwnedHandle},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer},
    time::{sleep, timeout},
};
use uuid::Uuid;
use windows_sys::Win32::{
    Storage::FileSystem::SECURITY_ANONYMOUS,
    System::{
        Pipes::GetNamedPipeServerProcessId,
        Threading::{GetProcessId, TerminateProcess},
    },
};

const HELLO: Duration = Duration::from_secs(3);
const START: Duration = Duration::from_secs(15);
const MAX_FRAME: usize = 128 * 1024;

#[derive(Serialize, Deserialize, Clone)]
struct Ticket {
    instance: String,
    owner: i64,
    session: String,
    key: [u8; 32],
    target: [u8; 32],
}

impl Ticket {
    // 名称允许修改，初始提示不存储。账号、CLI、项目代次和线程绑定必须与原进程一致。
    fn target(spec: &Launch, binding: Option<&super::codex::Binding>) -> io::Result<[u8; 32]> {
        let material = serde_json::to_vec(&(
            spec.user,
            &spec.cli,
            &spec.root,
            &spec.cwd,
            &spec.directory_id,
            &spec.permission,
            &spec.model,
            &spec.effort,
            binding,
        ))?;
        Ok(Sha256::digest(&material).into())
    }
    fn name(&self) -> io::Result<String> {
        let id = Uuid::parse_str(&self.session).map_err(|_| io::ErrorKind::InvalidInput)?;
        Ok(format!(r"\\.\pipe\jmux-pty-v2-{id}"))
    }

    fn proof(&self, role: u8, server: &[u8; 32], client: &[u8; 32]) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).expect("固定长度密钥");
        mac.update(b"jmux-pty-v2");
        mac.update(&[role]);
        mac.update(self.instance.as_bytes());
        mac.update(&self.owner.to_le_bytes());
        mac.update(self.session.as_bytes());
        mac.update(&self.target);
        mac.update(server);
        mac.update(client);
        mac
    }

    async fn accept(&self, pipe: &mut NamedPipeServer) -> io::Result<()> {
        let server = rand::random::<[u8; 32]>();
        let (mut client, mut proof) = ([0; 32], [0; 32]);
        pipe.write_all(&server).await?;
        pipe.read_exact(&mut client).await?;
        pipe.read_exact(&mut proof).await?;
        self.proof(0, &server, &client)
            .verify_slice(&proof)
            .map_err(|_| io::ErrorKind::PermissionDenied)?;
        pipe.write_all(&self.proof(1, &server, &client).finalize().into_bytes())
            .await
    }

    async fn authenticate(&self, pipe: &mut NamedPipeClient) -> io::Result<()> {
        let client = rand::random::<[u8; 32]>();
        let (mut server, mut proof) = ([0; 32], [0; 32]);
        pipe.read_exact(&mut server).await?;
        pipe.write_all(&client).await?;
        pipe.write_all(&self.proof(0, &server, &client).finalize().into_bytes())
            .await?;
        pipe.read_exact(&mut proof).await?;
        self.proof(1, &server, &client)
            .verify_slice(&proof)
            .map_err(|_| io::ErrorKind::PermissionDenied.into())
    }
}

async fn recv<R: AsyncRead + Unpin, T: serde::de::DeserializeOwned>(
    stream: &mut R,
) -> io::Result<T> {
    let len = stream.read_u32().await? as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

async fn send<W: AsyncWrite + Unpin, T: Serialize>(stream: &mut W, value: &T) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    stream.write_u32(bytes.len() as u32).await?;
    stream.write_all(&bytes).await
}

fn allowed(value: &Value, id: &str) -> bool {
    match value["type"].as_str() {
        Some("input") => value["data"]
            .as_str()
            .is_some_and(|data| data.len() <= 16384),
        Some("resize") => {
            value["cols"]
                .as_u64()
                .is_some_and(|n| (10..=500).contains(&n))
                && value["rows"]
                    .as_u64()
                    .is_some_and(|n| (3..=200).contains(&n))
        }
        Some("close") => value["sessionId"] == id,
        _ => false,
    }
}

async fn relay(pipe: &mut NamedPipeServer, sessions: &Sessions, ticket: &Ticket) -> io::Result<()> {
    let mut terminal = sessions
        .connect(ticket.owner, &ticket.session)
        .map_err(|_| io::ErrorKind::NotConnected)?;
    pipe.write_u8(1).await?;
    pipe.write_u32(terminal.terminal.pid).await?;
    let (mut input, mut output) = tokio::io::split(pipe);
    // read_exact 不可取消。把接收中的半帧保留到完整解析，输出不会打断它。
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    let read = async {
        loop {
            let value: Value = recv(&mut input).await?;
            if !allowed(&value, &ticket.session) || tx.send(value).await.is_err() {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
    };
    let handle = async {
        loop {
            tokio::select! {
                pending = rx.recv() => {
                    let Some(data) = pending else { return Ok(()) };
                    if !terminal.send(data,Arc::new(||true)) {
                        return Err(io::ErrorKind::WouldBlock.into());
                    }
                }
                bytes = terminal.read() => {
                    let Some(bytes) = bytes else { return Ok(()) };
                    timeout(Duration::from_secs(5), output.write_all(&bytes)).await??;
                }
            }
        }
    };
    tokio::select! { result=read=>result, result=handle=>result }
}

async fn broker(ticket: Ticket) -> io::Result<()> {
    let _running = windows_data::running_marker()?;
    let mut pipe = windows_data::private_pipe(&ticket.name()?)?;
    let sessions = Sessions::default();
    let id = Uuid::parse_str(&ticket.session).map_err(|_| io::ErrorKind::InvalidInput)?;
    let (spec, thread): (Launch, Option<super::codex::Binding>) = timeout(START, async {
        pipe.connect().await?;
        ticket.accept(&mut pipe).await?;
        recv(&mut pipe).await
    })
    .await??;
    if spec.user != ticket.owner || Ticket::target(&spec, thread.as_ref())? != ticket.target {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let slot = sessions
        .reserve_id(spec.user, id)
        .map_err(|_| io::ErrorKind::InvalidInput)?;
    match thread {
        Some(binding) => binding.launch(&sessions, slot, spec),
        None => sessions.launch_reserved(slot, spec),
    }
    .map_err(|_| io::ErrorKind::Other)?;
    loop {
        let _ = relay(&mut pipe, &sessions, &ticket).await;
        pipe.disconnect()?;
        // CLI 退出时，即使没有 HTTP 宿主连接，也必须回收代理。
        while !sessions.empty() {
            tokio::select! {
                result=pipe.connect()=> {
                    result?;
                    if matches!(timeout(HELLO,ticket.accept(&mut pipe)).await,Ok(Ok(()))) {
                        break;
                    }
                    pipe.disconnect()?;
                }
                _=sleep(Duration::from_millis(100))=>{}
            }
        }
        if sessions.empty() {
            return Ok(());
        }
    }
}

#[tokio::main(flavor = "current_thread")]
pub async fn run() -> io::Result<()> {
    let raw = std::env::var("JMUX_AGENT").map_err(|_| io::ErrorKind::InvalidInput)?;
    let ticket: Ticket = serde_json::from_str(&raw)?;
    Uuid::parse_str(&ticket.instance).map_err(|_| io::ErrorKind::InvalidInput)?;
    drop(raw);
    broker(ticket).await
}

// 仅在独立策略启用后由 HTTP 会话管理器保管。令牌不经过网页、参数或日志。
pub(crate) struct Agent {
    ticket: Ticket,
    process: Arc<OwnedHandle>,
}

/// 网页鉴权、设备撤销和限流仍由 HTTP 宿主负责。新连接只接收回放，不重发输入。
#[derive(Debug)]
pub(crate) struct Link {
    pipe: NamedPipeClient,
    pid: u32,
    session: String,
}

impl Link {
    pub(crate) async fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.pipe.read(bytes).await
    }

    pub(crate) async fn command(&mut self, frame: &Value) -> io::Result<()> {
        if !allowed(frame, &self.session) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        send(&mut self.pipe, frame).await
    }
}

impl Agent {
    pub(crate) fn id(&self) -> &str {
        &self.ticket.session
    }

    async fn dial(&self) -> io::Result<NamedPipeClient> {
        let name = self.ticket.name()?;
        let mut pipe = loop {
            if conpty::exited(&self.process, 0)? {
                return Err(io::ErrorKind::NotConnected.into());
            }
            match ClientOptions::new()
                .security_qos_flags(SECURITY_ANONYMOUS)
                .open(&name)
            {
                Ok(pipe) => break pipe,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    sleep(Duration::from_millis(25)).await
                }
                Err(e) => return Err(e),
            }
        };
        let mut pid = 0;
        // SAFETY: 两个句柄都在当前作用域内保持打开。进程退出或 ID 不符时拒绝握手。
        if unsafe {
            GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) == 0
                || pid != GetProcessId(self.process.as_raw_handle())
        } || conpty::exited(&self.process, 0)?
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.ticket.authenticate(&mut pipe).await?;
        Ok(pipe)
    }

    async fn open(
        &self,
        launch: Option<(&Launch, Option<&super::codex::Binding>)>,
    ) -> io::Result<Link> {
        let mut pipe = self.dial().await?;
        if let Some(spec) = launch {
            send(&mut pipe, &spec).await?;
        }
        if pipe.read_u8().await? != 1 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Link {
            pid: pipe.read_u32().await?,
            pipe,
            session: self.id().to_owned(),
        })
    }

    pub(crate) async fn attach(&self) -> io::Result<Link> {
        timeout(HELLO, self.open(None)).await?
    }
}

struct Starting(Option<Arc<OwnedHandle>>);
impl Drop for Starting {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            // SAFETY: 只终止本次创建且尚未完成交付的代理，关联 Job 由内核关闭。
            unsafe {
                TerminateProcess(h.as_raw_handle(), 1);
            }
        }
    }
}

impl Sessions {
    pub(crate) async fn launch_isolated(
        &self,
        instance: Uuid,
        spec: Launch,
    ) -> Result<(Agent, Link), AppError> {
        let slot = self.reserve(spec.user)?;
        let ticket = Ticket {
            instance: instance.to_string(),
            owner: spec.user,
            session: (slot.1).1.to_string(),
            key: rand::random(),
            target: Ticket::target(&spec, None).map_err(|_| failed())?,
        };
        let raw = serde_json::to_string(&ticket).map_err(|_| failed())?;
        let process = Arc::new(conpty::spawn_agent(&raw).map_err(|_| failed())?);
        let mut guard = Starting(Some(process.clone()));
        let agent = Agent {
            ticket,
            process: process.clone(),
        };
        let pipe = timeout(START, agent.open(Some((&spec, None))))
            .await
            .map_err(|_| failed())?
            .map_err(|_| failed())?;
        std::thread::Builder::new()
            .name("pty-agent-wait".into())
            .spawn(move || {
                let _ = conpty::exited(&process, u32::MAX);
                drop(slot);
            })
            .map_err(|_| failed())?;
        guard.0.take();
        Ok((agent, pipe))
    }
}

#[cfg(test)]
mod tests;
