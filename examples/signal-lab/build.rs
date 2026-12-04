fn main() {
    // Windows reserves only 1 MiB for the entry thread by default. Keep the native
    // window on that thread, with space for the unoptimized player startup path.
    // The linker reserves address space and commits pages as they are used.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
        let stack = if msvc {
            "/STACK:16777216"
        } else {
            "-Wl,--stack,16777216"
        };
        println!("cargo:rustc-link-arg-bin=fframes-projects={stack}");
    }
}
