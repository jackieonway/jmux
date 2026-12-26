//! Windows Desktop 可能使用另一个 App Server。同用户的运行索引仅提供只读状态，
//! 项目、线程和工作区授权仍由当前控制端与 JMux 共同决定。
use super::*;
use rusqlite::{Connection, OpenFlags};
use std::{collections::HashMap, path::Path, time::Duration};

const INDEX: &str = "thread_history_1.sqlite";
const MAX_EXTERNAL: usize = 50;

struct Index {
    db: Connection,
    _pins: Vec<std::fs::File>,
}

fn open(home: &Path, name: &str, table: &str) -> Option<Index> {
    // 控制端点的句柄已固定所有祖先。禁止跟随链接，核对索引和 WAL 文件归属。
    // 只读取已经打开的 WAL 库，避免由查询创建共享内存或日志。
    let mut pins = Vec::new();
    for suffix in ["", "-wal", "-shm"] {
        let path = home.join(format!("{name}{suffix}"));
        let file = crate::workspace::windows::read_file(&path, Some(".codex"))?;
        if !crate::windows_data::owns_file(&file) {
            return None;
        }
        pins.push(file);
    }
    let db = Connection::open_with_flags(
        home.join(name),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .ok()?;
    db.busy_timeout(Duration::from_millis(60)).ok()?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")
        .ok()?;
    let actual:bool=db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name=?1 AND type='table' AND rootpage>0)",
        [table],|r|r.get(0)).ok()?;
    actual.then_some(Index { db, _pins: pins })
}

fn goals(home: &Path) -> Option<HashMap<String, String>> {
    let index = open(home, "goals_1.sqlite", "thread_goals")?;
    let mut stmt = index
        .db
        .prepare(
            "SELECT thread_id,status FROM thread_goals
        WHERE status IN ('active','paused','blocked','usageLimited','budgetLimited','complete')
        ORDER BY updated_at_ms DESC LIMIT 100",
        )
        .ok()?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .ok()?;
    Some(
        rows.filter_map(Result::ok)
            .filter(|(id, _)| validate_thread_id(id).is_ok())
            .collect(),
    )
}

fn running(home: &Path) -> Option<HashSet<String>> {
    let index = open(home, INDEX, "thread_turns")?;
    // 只认每条线程最后一轮。不能以最近更新、未加载或历史中任一未结束轮次推断运行。
    let mut stmt = index
        .db
        .prepare(
            "SELECT t.thread_id FROM thread_turns t
        WHERE t.status='inProgress' AND t.completed_at IS NULL AND t.started_at IS NOT NULL
        AND NOT EXISTS (SELECT 1 FROM thread_turns n WHERE n.thread_id=t.thread_id
            AND n.rollout_ordinal>t.rollout_ordinal)
        ORDER BY t.started_at DESC LIMIT ?1",
        )
        .ok()?;
    let ids = stmt
        .query_map([MAX_EXTERNAL as i64], |r| r.get::<_, String>(0))
        .ok()?;
    Some(
        ids.filter_map(Result::ok)
            .filter(|id| validate_thread_id(id).is_ok())
            .collect(),
    )
}

#[derive(Default)]
pub(super) struct Signals {
    pub running: HashSet<String>,
    pub goals: HashMap<String, String>,
}

pub(super) async fn candidates(include_goals: bool) -> Signals {
    tokio::task::spawn_blocking(move || {
        let client = CodexTasks::new();
        let (_pins, _) = client.resume_endpoint().ok()?;
        let home = client.socket_path.parent()?.parent()?;
        Some(Signals {
            running: running(home).unwrap_or_default(),
            goals: if include_goals {
                goals(home).unwrap_or_default()
            } else {
                HashMap::new()
            },
        })
    })
    .await
    .ok()
    .flatten()
    .unwrap_or_default()
}

pub(super) fn external(row: &Value, running: &HashSet<String>) -> bool {
    let status = row["status"]["type"].as_str().or(row["status"].as_str());
    let now = crate::util::now_ms() / 1000;
    status == Some("notLoaded")
        && row["id"].as_str().is_some_and(|id| running.contains(id))
        && row["updatedAt"]
            .as_i64()
            .is_some_and(|at| (now - 900..=now + 60).contains(&at))
}

#[test]
fn last_turn_only() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join(INDEX);
    assert!(running(&dir).is_none());
    let db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE thread_turns(thread_id TEXT,rollout_ordinal INTEGER,status TEXT,started_at INTEGER,completed_at INTEGER);").unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    db.execute(
        "INSERT INTO thread_turns VALUES (?1,1,'inProgress',10,NULL)",
        [&id],
    )
    .unwrap();
    let set = running(&dir).unwrap();
    let mut row = json!({"id":id,"status":"notLoaded","updatedAt":crate::util::now_ms()/1000});
    assert!(external(&row, &set));
    row["status"] = json!("idle");
    assert!(!external(&row, &set));
    row["status"] = json!("notLoaded");
    row["updatedAt"] = json!(1);
    assert!(!external(&row, &set));
    db.execute(
        "INSERT INTO thread_turns VALUES (?1,2,'completed',30,45)",
        [&id],
    )
    .unwrap();
    assert!(running(&dir).unwrap().is_empty());
    std::fs::hard_link(&path, dir.join("alias")).unwrap();
    assert!(running(&dir).is_none());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn goal_status_only() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let db = Connection::open(dir.join("goals_1.sqlite")).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE thread_goals(thread_id TEXT,status TEXT,updated_at_ms INTEGER);").unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    db.execute(
        "INSERT INTO thread_goals VALUES (?1,'active',1),('invalid','active',1)",
        [&id],
    )
    .unwrap();
    let visible = goals(&dir).unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[&id], "active");
    db.execute("UPDATE thread_goals SET status='paused'", [])
        .unwrap();
    assert_eq!(goals(&dir).unwrap()[&id], "paused");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
