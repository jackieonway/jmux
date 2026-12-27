//! 配对码只在当前管理窗口存活。代数使较晚返回的网络检查失效。
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};

#[derive(Default)]
struct Pairing {
    generation: u64,
    active: Option<(String, String)>,
}
static SESSION: Mutex<Pairing> = Mutex::new(Pairing {
    generation: 0,
    active: None,
});

pub(super) fn cancel() {
    let mut session = SESSION.lock().unwrap();
    session.generation = session.generation.wrapping_add(1);
    if let Some((_, hash)) = session.active.take() {
        if let Some(s) = state() {
            if s.db.cancel_pairing(&hash).is_err() {
                eprintln!("无法撤销未使用的配对请求。");
            }
        }
    }
}

pub(super) fn status(s: &AppState) -> Value {
    let session = SESSION.lock().unwrap();
    let Some((code, _)) = &session.active else {
        return json!("expired");
    };
    let check = s.db.verify_pairing_code(code, crate::util::now_ms());
    json!(if check.valid {
        "waiting"
    } else if check.reason == Some("already_used") {
        "used"
    } else {
        "expired"
    })
}

fn png(url: &str) -> Option<String> {
    let qr = qrcode::QrCode::new(url).ok()?;
    let size = qr.width();
    let image = image::GrayImage::from_fn((size as u32 + 8) * 6, (size as u32 + 8) * 6, |x, y| {
        let (x, y) = ((x / 6) as usize, (y / 6) as usize);
        let inside = 4..size + 4;
        let black =
            inside.contains(&x) && inside.contains(&y) && qr[(x - 4, y - 4)] == qrcode::Color::Dark;
        image::Luma([if black { 0 } else { 255 }])
    });
    let mut data = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut data, image::ImageOutputFormat::Png)
        .ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(data.into_inner())
    ))
}

pub(super) async fn issue(s: Arc<AppState>) -> Result<Value, String> {
    cancel();
    let generation = SESSION.lock().unwrap().generation;
    let origin = s
        .boot_config
        .public_origin
        .as_deref()
        .ok_or("请先配置手机入口。")?;
    if s.paused() || !windows_data::check_proxy(&s.boot_config).await {
        return Err("检查失败，未生成配对码。请核对本机端口、HTTPS、代理和实时连接。".into());
    }
    let mut session = SESSION.lock().unwrap();
    if s.paused() || generation != session.generation {
        return Err("配对已取消。".into());
    }
    let (code, hash, expires) = s.db.create_pairing_token(300_000);
    let Some(image) = png(&format!("{origin}/#/pair?code={code}")) else {
        let _ = s.db.cancel_pairing(&hash);
        return Err("无法生成二维码。".into());
    };
    let data = json!({"image":image,"code":code,"expires":expires});
    session.active = Some((code, hash));
    Ok(data)
}
