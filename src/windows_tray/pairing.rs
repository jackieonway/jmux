use super::*;
use qrcode::{Color, QrCode};
use std::cell::{Cell, RefCell};

pub(super) const TIMER: usize = 301;
const CODE: usize = 302;

struct Ticket {
    code: String,
    hash: String,
    expires: i64,
    qr: QrCode,
}
thread_local! {
    static TICKET:RefCell<Option<Ticket>>=const {RefCell::new(None)};
    static PENDING:Cell<u64>=const {Cell::new(0)};
    static VISIBLE:Cell<bool>=const {Cell::new(false)};
}

pub(super) fn cancel(hwnd: HWND) {
    VISIBLE.set(false);
    PENDING.set(PENDING.get().wrapping_add(1));
    if let Some(t) = TICKET.take() {
        unsafe {
            KillTimer(hwnd, TIMER);
        }
        if let Some(s) = state() {
            if s.db.cancel_pairing(&t.hash).is_err() {
                eprintln!("未能撤销未使用的配对请求。");
            }
        }
        text(hwnd, CODE, "");
    }
}
pub(super) fn hide(hwnd: HWND) {
    if VISIBLE.get() {
        home(hwnd);
    }
}
pub(super) fn open(hwnd: HWND) {
    let Some(s) = state() else {
        settings::open(hwnd);
        return;
    };
    if s.paused() {
        text(hwnd, VERSION, "请先恢复手机访问。");
        return;
    }
    page(hwnd, 532);
    VISIBLE.set(true);
    let seq = PENDING.get();
    settings::label(hwnd, TITLE, "配对新设备", [22, 16, 420, 32]);
    settings::label(
        hwnd,
        NOTE,
        "正在核对本机、HTTPS 域名和实时连接…",
        [22, 53, 414, 46],
    );
    button(hwnd, BACK, "取消", [22, 423, 132, 36]);
    button(hwnd, PAIR, "刷新配对码", [254, 423, 182, 36]);
    host().runtime.spawn(async move {
        let valid = windows_data::check_proxy(&s.boot_config).await;
        post(move |h| {
            if s.paused() || seq != PENDING.get() || !VISIBLE.get() {
                return;
            }
            if !valid {
                text(
                    h,
                    NOTE,
                    "检查失败，未生成配对码。请核对证书、本机端口、代理目标和 WebSocket 转发。",
                );
                return;
            }
            let Some(origin) = &s.boot_config.public_origin else {
                return;
            };
            let (code, hash, expires) = s.db.create_pairing_token(300_000);
            let uri = format!("{origin}/#/pair?code={code}");
            let Ok(qr) = QrCode::new(uri.as_bytes()) else {
                let _ = s.db.cancel_pairing(&hash);
                text(h, NOTE, "生成失败，请核对域名长度并重试。");
                return;
            };
            settings::edit(h, CODE, &code, [22, 373, 414, 30], ES_READONLY as u32);
            TICKET.set(Some(Ticket {
                code,
                hash,
                expires,
                qr,
            }));
            tick(h);
            unsafe {
                InvalidateRect(h, std::ptr::null(), 1);
                SetTimer(h, TIMER, 1000, None);
            }
        });
    });
}
pub(super) fn tick(hwnd: HWND) {
    let Some(s) = state() else { return };
    let now = crate::util::now_ms();
    let Some((remaining, used)) = TICKET.with_borrow(|slot| {
        let t = slot.as_ref()?;
        let check = s.db.verify_pairing_code(&t.code, now);
        Some((
            if check.valid {
                (t.expires - now + 999) / 1000
            } else {
                0
            },
            check.reason == Some("already_used"),
        ))
    }) else {
        return;
    };
    if remaining > 0 {
        text(
            hwnd,
            NOTE,
            &format!(
                "手机扫码或输入下方配对码，按提示创建通行密钥。\n剩余 {} 分 {:02} 秒，仅本次有效。",
                remaining / 60,
                remaining % 60
            ),
        );
    } else {
        cancel(hwnd);
        unsafe {
            InvalidateRect(hwnd, std::ptr::null(), 1);
        }
        text(
            hwnd,
            NOTE,
            if used {
                "设备已绑定。请在手机上打开终端或任务。"
            } else {
                "配对码已失效，请刷新。"
            },
        );
    }
}

pub(super) fn paint(hwnd: HWND) -> bool {
    TICKET.with_borrow(|slot| {
        let Some(t) = slot.as_ref() else { return false };
        let n = t.qr.width() as i32;
        let module = scale(hwnd, 250) / (n + 8);
        let width = module * (n + 8);
        let left = (scale(hwnd, 460) - width) / 2;
        let top = scale(hwnd, 105);
        // SAFETY: 窗口在本线程创建，使用成对 BeginPaint/EndPaint 与系统画刷。
        unsafe {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            let rect = RECT {
                left,
                top,
                right: left + width,
                bottom: top + width,
            };
            FillRect(dc, &rect, GetStockObject(WHITE_BRUSH) as HBRUSH);
            for y in 0..n {
                for x in 0..n {
                    if t.qr[(x as usize, y as usize)] == Color::Dark {
                        let left = left + (x + 4) * module;
                        let top = top + (y + 4) * module;
                        FillRect(
                            dc,
                            &RECT {
                                left,
                                top,
                                right: left + module,
                                bottom: top + module,
                            },
                            GetStockObject(BLACK_BRUSH) as HBRUSH,
                        );
                    }
                }
            }
            EndPaint(hwnd, &paint);
        }
        true
    })
}

#[test]
fn tray_cancel_and_consume() {
    let tmp = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let db = crate::db::Db::open(&tmp.join("jmux.db")).unwrap();
    let (code, hash, expires) = db.create_pairing_token(300_000);
    db.save_challenge("pending", "register", Some(&hash), 60_000);
    assert!(!db.verify_pairing_code(&code, expires).valid);
    db.cancel_pairing(&hash).unwrap();
    assert!(db
        .consume_challenge("pending", "register", crate::util::now_ms())
        .is_none());
    let register = |secret: &str| {
        db.consume_pairing_token_and_create_credential(secret, "sample", b"test", 0, "test", &[])
    };
    assert!(register(&code).is_err());
    let (fresh, _, _) = db.create_pairing_token(300_000);
    assert!(register(&fresh).is_ok());
    assert!(register(&fresh).is_err());
    drop(db);
    std::fs::remove_dir_all(tmp).unwrap();
}
