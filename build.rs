fn main() {
    // Embeds the violet lens and version details into yank.exe (Explorer
    // shows both). If the Windows resource compiler isn't available this
    // only warns; Yank still builds. The tray icons don't need this.
    println!("cargo:rerun-if-changed=assets/yank.ico");
    #[cfg(windows)]
    {
        let version = env!("CARGO_PKG_VERSION");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/yank.ico");
        res.set("ProductName", "Yank");
        res.set("FileDescription", "Yank replay recorder");
        res.set("ProductVersion", version);
        res.set("FileVersion", version);
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the exe icon: {e}");
        }
    }
}
