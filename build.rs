// 嵌入 Windows 應用程式資訊清單：啟用 Common Controls 6（新版控制項外觀）與 Per-Monitor V2 DPI。
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest(new_manifest("WinTimer")).expect("無法嵌入資訊清單");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
