use std::path::PathBuf;

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let icon_src = manifest_dir.join("icons").join("icon.ico");

    // MinGW 的 windres 无法打开含非 ASCII 字符的路径：先把图标复制到纯 ASCII 目录再编译资源。
    let ascii_dir = std::env::temp_dir().join("luma-build-assets");
    let _ = std::fs::create_dir_all(&ascii_dir);
    let icon_dst = ascii_dir.join("icon.ico");
    let icon_path = if icon_src.exists() && std::fs::copy(&icon_src, &icon_dst).is_ok() {
        icon_dst
    } else {
        icon_src
    };

    println!("cargo:rerun-if-changed=icons/icon.ico");

    let attributes = tauri_build::Attributes::new()
        .windows_attributes(tauri_build::WindowsAttributes::new().window_icon_path(icon_path));
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
