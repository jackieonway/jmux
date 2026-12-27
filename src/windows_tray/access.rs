//! 仅在本机管理绑定。诊断文件按允许字段构造，不读取配置原文、日志或会话。
use super::{settings::label, *};
pub(super) const DEVICES: usize = 501;
pub(super) const PAUSE: usize = 502;
pub(super) const REVOKE: usize = 503;
pub(super) const EXPORT: usize = 504;
const LIST: usize = 505;

thread_local! {
    static KEYS:std::cell::RefCell<Vec<String>>=const{std::cell::RefCell::new(Vec::new())};
}
pub(super) fn toggle(hwnd: HWND) {
    let Some(s) = state() else {
        text(hwnd, VERSION, "本机服务尚未启动。");
        return;
    };
    let pause = !s.paused();
    if pause
        && unsafe {
            MessageBoxW(hwnd,w!("暂停会断开手机连接并使旧登录失效。正在运行的终端和任务会保留。恢复后需要重新登录。"),w!("暂停手机访问"),MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2)
        } != IDYES
    {
        return;
    }
    if let Err(e) = s.set_paused(pause) {
        text(hwnd, VERSION, &e);
        return;
    }
    text(
        hwnd,
        VERSION,
        if pause {
            "已暂停。任务和终端仍在运行。"
        } else {
            "已恢复，请在手机上重新登录。"
        },
    );
    refresh(hwnd);
}
pub(super) fn open(hwnd: HWND) {
    let Some(s) = state() else {
        settings::open(hwnd);
        return;
    };
    page(hwnd, 400);
    label(hwnd, TITLE, "设备与诊断", [22, 16, 420, 32]);
    let devices = s.db.list_credentials();
    label(
        hwnd,
        0,
        &format!("已绑定 {} 台设备    ·    按绑定时间显示", devices.len()),
        [22, 59, 420, 24],
    );
    let list = control(
        hwnd,
        LIST,
        w!("LISTBOX"),
        "",
        [22, 92, 416, 126],
        WS_TABSTOP | WS_BORDER | WS_VSCROLL | LBS_NOINTEGRALHEIGHT as u32,
    );
    let mut keys = Vec::new();
    for (index, d) in devices.iter().enumerate() {
        let time = chrono::DateTime::from_timestamp_millis(d.created_at)
            .map(|v| {
                v.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let clean: String = d
            .device_name
            .chars()
            .filter(|c| !c.is_control())
            .take(40)
            .collect();
        let line = wide(&format!("{}   {time}   {clean}", index + 1));
        unsafe {
            SendMessageW(list, LB_ADDSTRING, 0, line.as_ptr() as isize);
        }
        keys.push(d.id.clone());
    }
    KEYS.set(keys);
    label(
        hwnd,
        NOTE,
        "诊断仅含版本、设备数量、资源修订和访问状态。",
        [22, 232, 420, 46],
    );
    button(hwnd, BACK, "返回", [22, 290, 102, 36]);
    button(hwnd, REVOKE, "撤销所选设备", [134, 290, 148, 36]);
    button(hwnd, EXPORT, "导出诊断", [292, 290, 146, 36]);
}

pub(super) fn revoke(hwnd: HWND) {
    let Some(s) = state() else { return };
    let index = unsafe { SendDlgItemMessageW(hwnd, LIST as i32, LB_GETCURSEL, 0, 0) } as usize;
    let Some(id) = KEYS.with_borrow(|keys| keys.get(index).cloned()) else {
        text(hwnd, NOTE, "请先选择要撤销的设备。");
        return;
    };
    let message = wide(&format!(
        "确认撤销列表中第 {} 台设备？再次使用时需要重新配对。",
        index + 1
    ));
    if unsafe {
        MessageBoxW(
            hwnd,
            message.as_ptr(),
            w!("撤销绑定"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    } != IDYES
    {
        return;
    }
    let ok = s.revoke_phone(&id);
    open(hwnd);
    text(
        hwnd,
        NOTE,
        if ok {
            "该设备已撤销。"
        } else {
            "设备已变化，已刷新列表。"
        },
    );
}

fn diagnostic(s: &AppState) -> serde_json::Value {
    serde_json::json!({"version":config::RUNNING_VERSION,"webRevision":crate::asset_revision(),
        "protocol":config::PROTOCOL_VERSION,"time":crate::util::now_ms(),"platform":"windows",
        "paused":s.paused(),"devices":s.db.list_credentials().len()})
}
pub(super) fn export(hwnd: HWND) {
    let Some(s) = state() else { return };
    text(hwnd, NOTE, "正在导出…");
    host().runtime.spawn_blocking(move || {
        use std::io::Write;
        let save = || -> io::Result<String> {
            windows_data::prepare(false)?;
            let name = format!("diagnostics-{}.json", crate::util::now_ms());
            let mut out = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(config::data_dir().join(&name))?;
            out.write_all(diagnostic(&s).to_string().as_bytes())?;
            Ok(format!("已保存到数据目录  {name}"))
        };
        let message = save().unwrap_or_else(|_| "导出失败，请检查数据目录权限。".into());
        post(move |h| text(h, NOTE, &message));
    });
}

#[test]
fn tray_pause_and_revoke() {
    use crate::auth::{generate_token, get_authenticated_session};
    let (s, dir) = crate::tests::test_state();
    let owner = s.db.ensure_owner_user();
    let issue = |id: &str| {
        let (code, _, _) = s.db.create_pairing_token(10000);
        s.db.consume_pairing_token_and_create_credential(
            &code,
            id,
            b"fixture-private-key",
            0,
            "fixture-device",
            &[],
        )
        .unwrap();
        generate_token(&s, &owner, Some(id.into()))
    };
    let first = issue("fixture-one");
    issue("fixture-two");
    assert!(s.db.logout_device(owner.id, Some("fixture-two")));
    let second = generate_token(&s, &owner, Some("fixture-two".into()));
    let (pair, _, _) = s.db.create_pairing_token(60000);
    let report = diagnostic(&s).to_string();
    for value in [
        "fixture",
        pair.as_str(),
        &first,
        &second,
        dir.to_str().unwrap(),
    ] {
        assert!(!report.contains(value));
    }
    assert!(!s.revoke_phone("fixture"));
    assert!(s.revoke_phone("fixture-one"));
    assert!(get_authenticated_session(&s, &first).is_none());
    assert!(get_authenticated_session(&s, &second).is_some());
    s.set_paused(true).unwrap();
    assert!(!s.db.verify_pairing_code(&pair, crate::util::now_ms()).valid);
    assert!(s.paused());
    assert_eq!(
        s.db.get_config("windows_phone_paused").as_deref(),
        Some("1")
    );
    s.set_paused(false).unwrap();
    assert!(get_authenticated_session(&s, &second).is_none());
    assert!(
        get_authenticated_session(&s, &generate_token(&s, &owner, Some("fixture-two".into())))
            .is_some()
    );
    drop(s);
    std::fs::remove_dir_all(dir).unwrap();
}
