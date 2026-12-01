//! Embeds the icon and the application manifest (common controls v6, PerMonitorV2 DPI).
fn main() {
    println!("cargo:rerun-if-changed=res/screenpaste.rc");
    println!("cargo:rerun-if-changed=res/app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("res/screenpaste.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("failed to embed the Windows resources");
    }
}
