//! 只按已核验的账号和线程复用。相同目录、名称或 PID 均不能代替线程身份。
use super::*;
use crate::codex::{runtime::stale, CodexTasks};
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Binding {
    pub(super) id: String,
    cwd: String,
    directory: String,
    endpoint: [u32; 5],
}
impl Binding {
    pub(super) fn launch(
        self,
        sessions: &Sessions,
        slot: Reservation,
        spec: Launch,
    ) -> Result<Value, AppError> {
        let dir = windows::open_thread(&spec.cwd).ok_or_else(stale)?;
        let (_held, endpoint) = CodexTasks::new().resume_endpoint()?;
        if self.cwd != spec.cwd
            || spec.cli != "codex"
            || dir.id != self.directory
            || spec.directory_id != self.directory
            || self.endpoint != endpoint
        {
            return Err(stale());
        }
        let program = provider_cli::resolve("codex")
            .filter(|p| p.script.is_none())
            .ok_or_else(failed)?;
        let id = Uuid::parse_str(&self.id).map_err(|_| stale())?;
        let args = vec![
            "resume".into(),
            "--remote".into(),
            "unix://".into(),
            id.to_string(),
        ];
        sessions.start(slot, spec, program, args, Some((self, dir)))
    }
    pub(super) fn valid(&self) -> bool {
        windows::open_thread(&self.cwd).is_some_and(|d| d.id == self.directory)
            && CodexTasks::new()
                .resume_endpoint()
                .is_ok_and(|(_, id)| id == self.endpoint)
    }
}

impl Sessions {
    pub(crate) fn resume_codex(
        &self,
        client: &CodexTasks,
        user: i64,
        thread: &str,
        dir: windows::Directory,
        permit: impl FnOnce() -> Result<(), AppError>,
    ) -> Result<Value, AppError> {
        // HTTP 中断不会立即取消阻塞任务，在实际创建进程处串行复核并复用。
        static LAUNCH: Mutex<()> = Mutex::new(());
        let _lock = LAUNCH.lock().map_err(|_| failed())?;
        let (_held, endpoint) = client.resume_endpoint()?;
        let cwd = dir.path.to_str().ok_or_else(stale)?.to_owned();
        permit()?;
        for ((owner, _), slot) in self.0.lock().unwrap().iter() {
            if *owner != user {
                continue;
            }
            let Some(term) = slot else { continue };
            let Some(binding) = &term.codex else { continue };
            if binding.id != thread || term.closed.load(Ordering::Acquire) {
                continue;
            }
            if binding.directory != dir.id || binding.endpoint != endpoint {
                return Err(stale());
            }
            return Ok(json!({"id":term.info.lock().unwrap()["id"],"threadId":thread}));
        }
        let program = provider_cli::resolve("codex")
            .filter(|p| p.script.is_none())
            .ok_or_else(|| AppError::new(503, "CODEX_CLI_NOT_FOUND", "找不到原生 Codex CLI。"))?;
        let id = Uuid::parse_str(thread).map_err(|_| stale())?;
        let args = vec![
            "resume".into(),
            "--remote".into(),
            "unix://".into(),
            id.to_string(),
        ];
        let binding = Binding {
            id: thread.into(),
            cwd: cwd.clone(),
            directory: dir.id.clone(),
            endpoint,
        };
        let spec = Launch {
            user,
            name: format!("Codex · {}", &thread[..8]),
            cli: "codex".into(),
            root: dir.path.clone(),
            cwd,
            directory_id: dir.id.clone(),
            prompt: String::new(),
            permission: "default".into(),
            model: String::new(),
            effort: String::new(),
        };
        let meta = self.start(
            self.reserve(user)?,
            spec,
            program,
            args,
            Some((binding, dir)),
        )?;
        Ok(json!({"id":meta["id"],"threadId":meta["codexThreadId"]}))
    }
}
