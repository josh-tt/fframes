fn main() {
    println!("cargo:rerun-if-changed=native/flucoma");
    // flucoma-sys supplies the linked allocator. Its debug-fill ABI depends on
    // CMAKE_BUILD_TYPE, so both sets of headers must use the same profile.
    let profile = match std::env::var("PROFILE").as_deref() {
        Ok("release") => "Release",
        _ => "RelWithDebInfo",
    };
    let dst = cmake::Config::new("native/flucoma")
        .profile(profile)
        .define("CMAKE_MSVC_RUNTIME_LIBRARY", "MultiThreadedDLL")
        .define("FOONATHAN_MEMORY_BUILD_TOOLS", "OFF")
        .define("FOONATHAN_MEMORY_BUILD_EXAMPLES", "OFF")
        .define("FOONATHAN_MEMORY_BUILD_TESTS", "OFF")
        .define("FMT_INSTALL", "OFF")
        .build();
    println!("cargo:rustc-link-search=native={}/lib", dst.display());
    println!("cargo:rustc-link-lib=static=fframes_descriptors");
}
