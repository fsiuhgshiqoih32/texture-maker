fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icon.ico").set("FileDescription", "Texture Maker").set("ProductName", "Texture Maker").set("CompanyName", "PCL Studios").set("LegalCopyright", "Copyright (c) 2026 PCL Studios. MIT License.");
        if let Err(e) = r.compile() { println!("cargo:warning=building without an icon: {e}") }
    }
}
