//! 由启动器完成调用者与管道验证。此进程仅转发一个 stdio 会话，禁止其他标准输出。
use super::CodexTasks;
use futures_util::{SinkExt, StreamExt};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::io::AsHandle,
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    time::{sleep_until, timeout, Instant},
};
use tokio_tungstenite::{
    client_async_with_config,
    tungstenite::{protocol::WebSocketConfig, Message},
};

const MAX_MESSAGE: usize = 64 * 1024 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_secs(30);

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn closed() -> io::Error {
    io::ErrorKind::BrokenPipe.into()
}

// 不经 Value 重新编码，不改变 JSON-RPC 的数字、字段顺序、请求 ID 或扩展字段。
fn packet(mut raw: Vec<u8>) -> io::Result<String> {
    if raw.len() > MAX_MESSAGE {
        return Err(invalid());
    }
    serde_json::from_slice::<serde::de::IgnoredAny>(&raw).map_err(|_| invalid())?;
    // 合法 JSON 字符串内换行必须是转义字符，字面 CR/LF 只可能是字段间的空白。
    raw.retain(|b| !matches!(*b, b'\r' | b'\n'));
    String::from_utf8(raw).map_err(|_| invalid())
}

fn line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    loop {
        let mut raw = Vec::new();
        if reader
            .by_ref()
            .take((MAX_MESSAGE + 2) as u64)
            .read_until(b'\n', &mut raw)?
            == 0
        {
            return Ok(None);
        }
        if raw.last() == Some(&b'\n') {
            raw.pop();
            if raw.last() == Some(&b'\r') {
                raw.pop();
            }
        }
        if raw.len() > MAX_MESSAGE {
            return Err(invalid());
        }
        if !raw.iter().all(u8::is_ascii_whitespace) {
            return packet(raw).map(Some);
        }
    }
}

// 复制管道句柄，避免阻塞标准流全局锁。两条线程均不进入 Tokio 的阻塞线程池，
// 对端停止读写时也不会拖住运行时退出。进程应在 forward 返回后直接退出。
fn input() -> io::Result<mpsc::Receiver<io::Result<String>>> {
    let pipe = File::from(io::stdin().as_handle().try_clone_to_owned()?);
    let (send, recv) = mpsc::channel(1);
    std::thread::Builder::new()
        .name("desktop-input".into())
        .spawn(move || {
            let mut reader = BufReader::new(pipe);
            loop {
                match line(&mut reader) {
                    Ok(Some(msg)) => {
                        if send.blocking_send(Ok(msg)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(_) => {
                        let _ = send.blocking_send(Err(invalid()));
                        break;
                    }
                }
            }
        })?;
    Ok(recv)
}

type Output = mpsc::Sender<(String, oneshot::Sender<io::Result<()>>)>;
fn output() -> io::Result<Output> {
    let mut pipe = File::from(io::stdout().as_handle().try_clone_to_owned()?);
    let (send, mut recv) = mpsc::channel::<(String, oneshot::Sender<io::Result<()>>)>(1);
    std::thread::Builder::new()
        .name("desktop-output".into())
        .spawn(move || {
            while let Some((msg, ack)) = recv.blocking_recv() {
                let result = pipe
                    .write_all(msg.as_bytes())
                    .and_then(|_| pipe.write_all(b"\n"))
                    .and_then(|_| pipe.flush())
                    .map_err(|_| closed());
                if ack.send(result).is_err() {
                    break;
                }
            }
        })?;
    Ok(send)
}

async fn timed<T>(op: impl std::future::Future<Output = io::Result<T>>) -> io::Result<T> {
    timeout(IO_TIMEOUT, op)
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}

pub(super) async fn forward(generation: [u32; 5]) -> io::Result<()> {
    let client = CodexTasks::new();
    let (pins, current) = client
        .resume_endpoint()
        .map_err(|_| io::ErrorKind::PermissionDenied)?;
    if current != generation {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut ws = timed(async {
        let raw = crate::codex::windows_control::connect_control(&client.socket_path)
            .await
            .map_err(|_| closed())?;
        let config = WebSocketConfig::default()
            .max_frame_size(Some(MAX_MESSAGE))
            .max_message_size(Some(MAX_MESSAGE));
        let (ws, _) = client_async_with_config("ws://localhost/", raw, Some(config))
            .await
            .map_err(|_| closed())?;
        Ok(ws)
    })
    .await?;
    drop(pins); // 官方代理已独立持有同代端点。
    let mut connected = None;
    let mut input = input()?;
    let output = output()?;
    let mut deadline = Instant::now() + IDLE;
    let mut probing = false;
    loop {
        tokio::select! {
            msg = input.recv() => {
                let Some(msg) = msg else {
                    let _ = timed(async { ws.close(None).await.map_err(|_| closed()) }).await;
                    return Ok(());
                };
                let frame = Message::text(msg?);
                timed(async { ws.send(frame).await.map_err(|_| closed()) }).await?;
            }
            frame = ws.next() => {
                deadline = Instant::now() + IDLE;
                probing = false;
                let Some(frame) = frame else {return Err(closed())};
                let raw = match frame.map_err(|_| closed())? {
                    Message::Text(data) => data.as_bytes().to_vec(),
                    Message::Binary(data) => data.to_vec(),
                    Message::Ping(_) => {
                        timed(async {ws.flush().await.map_err(|_| closed())}).await?;
                        continue;
                    }
                    Message::Pong(_) => continue,
                    Message::Close(_) => return Ok(()),
                    Message::Frame(_) => return Err(invalid()),
                };
                let msg = packet(raw)?;
                if connected.is_none() {
                    connected = super::desktop::mark_connected(generation).ok();
                }
                timed(async {
                    let (tx, rx) = oneshot::channel();
                    output.send((msg, tx)).await.map_err(|_| closed())?;
                    rx.await.map_err(|_| closed())?
                }).await?;
            }
            _ = sleep_until(deadline) => {
                if probing {return Err(io::ErrorKind::TimedOut.into());}
                timed(async {ws.send(Message::Ping(Default::default())).await.map_err(|_| closed())}).await?;
                deadline = Instant::now() + IO_TIMEOUT;
                probing = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_jsonl_framing() {
        let mut data =
            &b"\r\n{\"id\":\"x\",\"result\":\"a\\nb\"}\r\n{\"method\":\"initialized\"}"[..];
        assert_eq!(
            line(&mut data).unwrap().unwrap(),
            r#"{"id":"x","result":"a\nb"}"#
        );
        assert_eq!(
            line(&mut data).unwrap().unwrap(),
            r#"{"method":"initialized"}"#
        );
        assert!(line(&mut data).unwrap().is_none());
        assert!(packet(b"{}\n{}".to_vec()).is_err());
        assert_eq!(
            packet(b"{\r\n\"id\":1234567890123456789,\n\"params\":[]}".to_vec()).unwrap(),
            r#"{"id":1234567890123456789,"params":[]}"#
        );
    }
}
