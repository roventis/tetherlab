fn main() {
    // Debug info only in debug builds so tests/first_click.rs can drive
    // real pointer clicks via ElementHandle; release exe stays lean.
    let debug = std::env::var("PROFILE").as_deref() == Ok("debug");
    let config = slint_build::CompilerConfiguration::new().with_debug_info(debug);
    slint_build::compile_with_config("ui/app.slint", config).expect("compile Slint UI");

    // Embed the TetherLab logo as the Windows exe icon resource
    // (assets/windows.rc -> assets/icon.ico, multi-size 16..256).
    // Gated on the *target* OS: build.rs itself runs on the host, so
    // CARGO_CFG_TARGET_OS is the correct check for cross builds
    // (Linux host -> x86_64-pc-windows-msvc via cargo-xwin).
    println!("cargo:rerun-if-changed=assets/windows.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // embed-resource drives rc.exe (native Windows) or llvm-rc
        // (cross). On Linux cross hosts llvm-rc often lives outside
        // PATH under /usr/lib/llvm-<ver>/bin; point RC at it if the
        // caller did not already configure a resource compiler.
        if std::env::var_os("RC").is_none() {
            if let Ok(entries) = std::fs::read_dir("/usr/lib") {
                let mut candidates: Vec<_> = entries
                    .filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| {
                        p.file_name()
                            .map(|n| n.to_string_lossy().starts_with("llvm-"))
                            .unwrap_or(false)
                    })
                    .map(|p| p.join("bin/llvm-rc"))
                    .filter(|p| p.exists())
                    .collect();
                candidates.sort();
                if let Some(rc) = candidates.pop() {
                    std::env::set_var("RC", rc);
                }
            }
        }
        // manifest_required: fail the build loudly rather than ship an
        // icon-less exe if no resource compiler is available.
        embed_resource::compile("assets/windows.rc", embed_resource::NONE)
            .manifest_required()
            .expect("embed Windows exe icon resource (assets/windows.rc)");
    }
}
