fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/owpe-studio.ico");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Could not embed OWPE Studio icon resource: {e}");
        }
    }
    println!("cargo:rerun-if-changed=../../assets/owpe-studio.ico");
}
