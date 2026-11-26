fn main() -> Result<(), pax_kit::host::Error> {
    let app = pax_kit::init!()?;
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    return app.run_with(pax_kit::host::WindowOptions {
        size: (600.0, 600.0),
        ..Default::default()
    });
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    app.run()
}
