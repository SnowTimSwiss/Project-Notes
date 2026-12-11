//! Unter Windows: Programmsymbol und Versionsangaben in die .exe (Explorer, Taskleiste, Startmenü).
fn main() {
    println!("cargo:rerun-if-changed=../packaging/windows/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../packaging/windows/icon.ico");
        res.set("ProductName", "Project Notes");
        res.set("FileDescription", "Project Notes");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Windows-Ressourcen fehlen: {e}");
        }
    }
}
