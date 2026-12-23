fn main() {
    println!("cargo:rerun-if-changed=res/notchneik.rc");
    println!("cargo:rerun-if-changed=res/notchneik.manifest");
    println!("cargo:rerun-if-changed=res/notchneik.ico");
    // Chỉ các bản build cho Windows mới có biểu tượng, manifest (DPI Per-Monitor V2) và phiên bản.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Thất bại với thông báo rõ ràng nếu không có rc.exe.
        embed_resource::compile("res/notchneik.rc", embed_resource::NONE);
        // MSVC: chỉ phân giải các DLL import không phải KnownDLLs (d2d1, dwrite,
        // dwmapi, winmm) từ System32, không bao giờ từ thư mục của exe.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        }
    }
}
