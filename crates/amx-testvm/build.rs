// Compiles the Pawn abstract machine (vendor/amx.c) for the test target.
fn main() {
    println!("cargo:rerun-if-changed=vendor");
    let mut build = cc::Build::new();
    build
        .file("vendor/amx.c")
        .include("vendor")
        // The plain C interpreter: no JIT, no assembler core, no loading of
        // extension modules, and 8-bit strings, as both servers use.
        .define("AMX_NODYNALOAD", None)
        .define("AMX_ANSIONLY", None)
        .define("NDEBUG", None)
        .define("HAVE_STDINT_H", None)
        // Upstream code; its warnings are not ours to fix.
        .warnings(false);
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        build.define("LINUX", None);
    }
    build.compile("amx");
}
