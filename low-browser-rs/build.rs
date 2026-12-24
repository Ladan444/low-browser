fn main() {
    println!("cargo:rerun-if-changed=assets/low-browser.ico");
    // Build scripts run on the host; this is the actual compilation target.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/low-browser.ico") // RT_GROUP_ICON ordinal 1
            .compile()
            .expect("compile LOW Browser's approved Windows icon resource");
    }
}
