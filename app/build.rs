use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=res/notchneik.rc");
    println!("cargo:rerun-if-changed=res/notchneik.manifest");
    println!("cargo:rerun-if-changed=res/notchneik.ico");
    // Chỉ các bản build cho Windows mới có biểu tượng, manifest (DPI Per-Monitor V2) và phiên bản.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Tự động lấy phiên bản từ Cargo.toml để không phải sửa thủ công notchneik.rc.
        let ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
        let maj = std::env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_else(|_| "0".into());
        let min = std::env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_else(|_| "0".into());
        let pat = std::env::var("CARGO_PKG_VERSION_PATCH").unwrap_or_else(|_| "0".into());
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
        let manifest_dir = manifest_dir.replace('\\', "/");
        let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");
        let rc = std::fs::read_to_string("res/notchneik.rc").expect("read res/notchneik.rc");
        let rc = rc
            .replace("@VER_NUM@", &format!("{maj},{min},{pat},0"))
            .replace("@VER_STR@", &ver)
            .replace("\"notchneik.ico\"", &format!("\"{manifest_dir}/res/notchneik.ico\""))
            .replace("\"notchneik.manifest\"", &format!("\"{manifest_dir}/res/notchneik.manifest\""));
        let out_rc = Path::new(&out_dir).join("notchneik.rc");
        std::fs::write(&out_rc, rc).expect("write generated notchneik.rc");
        // Chỉ nhúng resource/manifest vào binary chính, không nhúng vào các binary test.
        embed_resource::compile_for(&out_rc, ["notchneik"], embed_resource::NONE);
        // MSVC: chỉ phân giải các DLL import không phải KnownDLLs (d2d1, dwrite,
        // dwmapi, winmm) từ System32, không bao giờ từ thư mục của exe.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        }
    }
}
