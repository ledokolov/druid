// Сборка: на Windows вшиваем в druid.exe значок и сведения о программе.
fn main() {
    println!("cargo:rerun-if-changed=packaging/icons/druid.ico");
    println!("cargo:rerun-if-env-changed=DRUID_UPDATE_URL");
    println!("cargo:rerun-if-env-changed=DRUID_UPDATE_PUBKEY");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/icons/druid.ico")
            .set("FileDescription", "Druid")
            .set("ProductName", "Druid")
            .set("CompanyName", "Druid")
            .set("LegalCopyright", "© Druid");
        if let Err(e) = res.compile() {
            println!("cargo:warning=значок не вшит: {e}");
        }
    }
}
