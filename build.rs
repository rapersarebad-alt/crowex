fn main() {
    // embed the icon and file details into Crowex.exe
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icon.ico")
            .set("ProductName", "Crowex")
            .set("FileDescription", "Crowex")
            .set("CompanyName", "Crowex")
            .set("LegalCopyright", "© 2026 Crowex")
            .set("OriginalFilename", "Crowex.exe");
        r.compile().expect("embedding Windows resources");
    }
}
