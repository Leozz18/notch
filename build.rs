fn main() {
    println!("cargo:rerun-if-changed=assets/notch.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/notch.ico")
        .set_language(0x0410)
        .set("ProductName", "Notch")
        .set("FileDescription", "Notch")
        .set("LegalCopyright", "© 2026 Leozz18, licenza MIT");
    r.compile().expect("icona e informazioni di versione");
}
