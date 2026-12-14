//! Embeds the icon and the version details shown by Windows Explorer.

fn main() {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    // GPUI uses the icon with resource id 1 for its windows.
    winresource::WindowsResource::new()
        .set_icon_with_id("assets/icon.ico", "1")
        .set("ProductName", "Uroboros")
        .set("FileDescription", "Uroboros")
        .compile()
        .expect("the Windows SDK resource compiler is available");
}
