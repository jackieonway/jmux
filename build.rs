use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf};

fn main() {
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
