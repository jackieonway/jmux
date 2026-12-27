//! 离线读取项目。只有用户明确保存后才应用两份独立的授权列表。
use super::{settings::*, *};
use crate::codex::remote::{choices, Choice};
use std::cell::RefCell;

pub(super) const PROJECTS: usize = 401;
pub(super) const DESKTOP: usize = 402;
pub(super) const LIST: usize = 403;
pub(super) const LEVEL: usize = 404;
pub(super) const SAVE: usize = 407;
const LOCAL: usize = 408;
const AUTO: usize = 409;
const DETAIL: usize = 410;
const READ: &str = "JMUX_CODEX_REMOTE_WORKSPACES";
const CONTROL: &str = "JMUX_CODEX_REMOTE_CONTROL";
const NAMES: [&str; 3] = ["不开放", "只读", "允许控制"];

thread_local! {
    static EDITED:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
    static PROJECT_LIST: RefCell<Option<Vec<Choice>>>=const{RefCell::new(None)};
}

pub(super) fn desktop(hwnd: HWND) {
    text(hwnd, VERSION, "正在核对共享端点…");
    host().runtime.spawn(async {
        let status = match crate::codex::desktop::launch().await {
            Ok(()) => "已请求打开桌面，请核对原线程与轮次状态。",
            Err(_) => "无法打开 Codex，请检查官方桌面包。",
        };
        post(move |h| text(h, VERSION, status));
    });
}
pub(super) fn local_roots() -> Vec<String> {
    let mut all: Vec<_> = std::env::var("JMUX_WORKSPACE_HOME")
        .ok()
        .into_iter()
        .collect();
    if let Ok(raw) = std::env::var("JMUX_WORKSPACE_ROOTS") {
        all.extend(serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default());
    }
    all
}
fn display(row: &Choice) -> String {
    let origin = if row.extra { "额外根" } else { "项目" };
    let level = if row.available {
        NAMES[row.level]
    } else {
        "未连接"
    };
    format!("{level}  ·  {}  ·  {origin}  {}", row.host, row.path)
}
fn render(hwnd: HWND, rows: &[Choice], sel: usize) {
    // SAFETY: 列表框使用复制字符串的标准控件，窗口线程只更新自身的列表。
    unsafe {
        let list = GetDlgItem(hwnd, LIST as i32);
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        for row in rows {
            SendMessageW(list, LB_ADDSTRING, 0, wide(&display(row)).as_ptr() as isize);
        }
        SendMessageW(list, LB_SETCURSEL, sel, 0);
    }
}
fn index(hwnd: HWND) -> usize {
    unsafe { SendDlgItemMessageW(hwnd, LIST as i32, LB_GETCURSEL, 0, 0) as usize }
}
pub(super) fn select(hwnd: HWND) {
    PROJECT_LIST.with_borrow(|list| {
        if let Some(row) = list.as_ref().and_then(|rows| rows.get(index(hwnd))) {
            text(hwnd, DETAIL, &display(row));
        }
    });
}
pub(super) fn change(hwnd: HWND, level: usize) {
    let i = index(hwnd);
    PROJECT_LIST.with_borrow_mut(|list| {
        let Some(rows) = list.as_mut() else { return };
        let Some(row) = rows.get_mut(i) else { return };
        if !row.available && level != 0 {
            text(hwnd, NOTE, "请先在 Codex 桌面端核对这台主机。");
            return;
        }
        EDITED.set(true);
        row.level = level;
        render(hwnd, rows, i);
        text(
            hwnd,
            NOTE,
            &format!(
                "保存后可浏览 {} 项，可控制 {} 项。控制另需全局任务写入权限。",
                rows.iter().filter(|r| r.level != 0).count(),
                rows.iter().filter(|r| r.level == 2).count()
            ),
        );
    });
    select(hwnd);
}

pub(super) fn open(hwnd: HWND) {
    page(hwnd, 560);
    EDITED.set(false);
    PROJECT_LIST.set(None);
    label(hwnd, TITLE, "项目授权", [22, 12, 414, 31]);
    label(
        hwnd,
        0,
        "本机历史项目目录，每行一个。留空仅保留新建关联。",
        [22, 48, 424, 24],
    );
    control(
        hwnd,
        LOCAL,
        w!("EDIT"),
        &local_roots().join("\r\n"),
        [22, 75, 414, 64],
        WS_BORDER
            | WS_TABSTOP
            | WS_VSCROLL
            | (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32,
    );
    check(
        hwnd,
        AUTO,
        "登录自启时也打开 Codex 共享桌面",
        [22, 146, 414, 28],
        std::env::var("JMUX_CODEX_DESKTOP").as_deref() == Ok("1"),
    );
    label(
        hwnd,
        0,
        "远程项目和额外根    ·    只读取桌面已保存的配置",
        [22, 178, 420, 22],
    );
    control(
        hwnd,
        LIST,
        w!("LISTBOX"),
        "",
        [22, 202, 414, 94],
        WS_BORDER | WS_TABSTOP | WS_VSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32,
    );
    edit(
        hwnd,
        DETAIL,
        "正在读取…",
        [22, 302, 414, 24],
        ES_READONLY as u32,
    );
    for (i, label) in NAMES.iter().enumerate() {
        button(hwnd, LEVEL + i, label, [22 + 142 * i as i32, 335, 130, 32]);
    }
    let info = if std::env::var_os("JMUX_WORKSPACE_DRIVES").is_some() {
        "已有整盘历史授权仍生效，请在原配置核对。"
    } else {
        "浏览与控制分开授权，审批和附件仍受全局设置限制。"
    };
    label(hwnd, NOTE, info, [22, 377, 420, 54]);
    button(hwnd, BACK, "取消", [22, 439, 110, 35]);
    button(hwnd, SAVE, "保存并重启", [260, 439, 176, 35]);
    host().runtime.spawn_blocking(|| {
        let rows = choices();
        post(move |h| {
            if unsafe { GetDlgItem(h, LIST as i32) }.is_null() {
                return;
            }
            match &rows {
                None => text(h, DETAIL, "无法读取桌面配置，保留已有远程授权。"),
                Some(list) if list.is_empty() => text(h, DETAIL, "暂无已保存的远程项目。"),
                Some(list) => render(h, list, 0),
            }
            PROJECT_LIST.set(rows);
            select(h);
        });
    });
}

pub(super) fn remote_updates(rows: &[Choice], changes: &mut Updates) -> bool {
    for (key, threshold) in [(READ, 1), (CONTROL, 2)] {
        let ids: Vec<_> = rows
            .iter()
            .filter(|r| r.available && r.level >= threshold)
            .map(|r| r.id.as_str())
            .collect();
        if ids.len() > 128 {
            return false;
        }
        changes.insert(key.into(), (!ids.is_empty()).then(|| ids.join(",")));
    }
    true
}
pub(super) fn update_roots(changes: &mut Updates, paths: &[&str]) {
    changes.insert(
        "JMUX_WORKSPACE_HOME".into(),
        paths.first().map(|s| s.to_string()),
    );
    changes.insert(
        "JMUX_WORKSPACE_ROOTS".into(),
        (paths.len() > 1).then(|| serde_json::json!(paths[1..]).to_string()),
    );
}
pub(super) fn save(hwnd: HWND) {
    let mut changes = Updates::new();
    let local = input(hwnd, LOCAL);
    let paths: Vec<_> = local
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    update_roots(&mut changes, &paths);
    if checked(hwnd, AUTO) {
        changes.insert("JMUX_CODEX_DESKTOP".into(), Some("1".into()));
    } else if std::env::var("JMUX_CODEX_DESKTOP").as_deref() == Ok("1") {
        changes.insert("JMUX_CODEX_DESKTOP".into(), None);
    }
    let ok = !EDITED.get()
        || PROJECT_LIST.with_borrow(|list| {
            list.as_ref()
                .is_none_or(|rows| remote_updates(rows, &mut changes))
        });
    if !ok {
        text(hwnd, NOTE, "最多选择 128 个远程项目。");
        return;
    }
    apply(hwnd, SAVE, changes);
}

#[test]
fn project_permissions_are_explicit() {
    let mut values = Updates::new();
    let rows: Vec<_> = (0..4)
        .map(|i| Choice {
            id: i.to_string(),
            host: format!("host {i}"),
            path: "/work".into(),
            available: i != 3,
            extra: i == 2,
            level: i.min(2),
        })
        .collect();
    assert!(remote_updates(&rows, &mut values));
    assert_eq!(values[READ].as_deref(), Some("1,2"));
    assert_eq!(values[CONTROL].as_deref(), Some("2"));
    assert!(remote_updates(&[], &mut values));
    assert_eq!(values[READ], None);
    assert_eq!(values[CONTROL], None);
}
