use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/owpe.ico");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Could not embed OWPE Setup icon resource: {e}");
        }
    }
    println!("cargo:rerun-if-changed=../../assets/owpe.ico");
    println!("cargo:rerun-if-env-changed=OWPE_PAYLOAD_ZIP");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let embedded_path = out_dir.join("embedded_payload.zip");

    if let Ok(payload_src) = env::var("OWPE_PAYLOAD_ZIP") {
        let src = PathBuf::from(&payload_src);
        if src.is_file() {
            fs::copy(&src, &embedded_path).expect("copy OWPE_PAYLOAD_ZIP into OUT_DIR");
            println!("cargo:rerun-if-changed={}", src.display());
            println!("cargo:rustc-cfg=owpe_embedded_payload");
            return;
        }
    }

    // Empty placeholder when building without embedded payload (uses sibling release files)
    let _ = fs::write(&embedded_path, b"");
}
