use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf};

fn desktop() {
    // 使用现有图标的 PNG 数据生成单尺寸 Windows 图标，保留原 MSVC 清单。
    let png = include_bytes!("web/public/icon-192.png");
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("jmux.ico");
    let mut icon = vec![0, 0, 1, 0, 1, 0, 192, 192, 0, 0, 1, 0, 32, 0];
    icon.extend_from_slice(&(png.len() as u32).to_le_bytes());
    icon.extend_from_slice(&22u32.to_le_bytes());
    icon.extend_from_slice(png);
    fs::write(&path, icon).unwrap();
    let windows = tauri_build::WindowsAttributes::new_without_app_manifest().window_icon_path(path);
    let commands = tauri_build::AppManifest::new().commands(&["desktop"]);
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .windows_attributes(windows)
            .app_manifest(commands),
    )
    .expect("请先执行 npm run build:desktop 并检查本机管理权限");
}

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        desktop();
    }
    if env::var("TARGET").is_ok_and(|target| target.ends_with("windows-msvc")) {
        println!("cargo:rustc-link-arg-bin=jmux=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=jmux=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'");
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=web/dist");
    let root = PathBuf::from("web/dist")
        .canonicalize()
        .expect("请先构建 web");
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("bundle.json")).unwrap()).unwrap();
    assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    let revision = manifest["revision"].as_str().unwrap();
    assert!(revision.len() == 64 && revision.bytes().all(|b| b.is_ascii_hexdigit()));
    let mut code =
        format!("const REVISION:&str={revision:?};\nconst FILES:&[(&str,&str,&[u8])]=&[\n");
    for file in manifest["files"].as_array().unwrap() {
        let path = file["path"].as_str().unwrap();
        let mime = file["mime"].as_str().unwrap();
        let source = root
            .join(path.strip_prefix('/').unwrap())
            .canonicalize()
            .unwrap();
        assert!(source.starts_with(&root));
        assert_eq!(
            format!("{:x}", Sha256::digest(fs::read(&source).unwrap())),
            file["sha256"],
            "{path}"
        );
        code.push_str(&format!(
            "({path:?},{mime:?},include_bytes!({source:?})),\n"
        ));
    }
    code.push_str("];\n");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("ui.rs"),
        code,
    )
    .unwrap();
}
