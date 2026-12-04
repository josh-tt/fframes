fn main() {
    println!("cargo:rerun-if-changed=native/flucoma");
    let dst = cmake::Config::new("native/flucoma")
        .profile("Release")
        .define("CMAKE_MSVC_RUNTIME_LIBRARY", "MultiThreadedDLL")
        .define("FOONATHAN_MEMORY_BUILD_TOOLS", "OFF")
        .define("FOONATHAN_MEMORY_BUILD_EXAMPLES", "OFF")
        .define("FOONATHAN_MEMORY_BUILD_TESTS", "OFF")
        .define("FMT_INSTALL", "OFF")
        .build();
    println!("cargo:rustc-link-search=native={}/lib", dst.display());
    println!("cargo:rustc-link-lib=static=fframes_descriptors");
}
