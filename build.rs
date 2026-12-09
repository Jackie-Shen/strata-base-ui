fn main() -> std::io::Result<()> {
    let icon = "assets/strata.ico";
    println!("cargo:rerun-if-changed={icon}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon_with_id(icon, "1")
            .compile()?;
    }
    Ok(())
}
