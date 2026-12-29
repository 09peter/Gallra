fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/gallra.ico");
    // Embeds the icon and version information in gallra.exe. Only a Windows host builds it.
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/gallra.ico");
        res.set("FileDescription", "Gallra");
        res.set("ProductName", "Gallra");
        res.compile()
            .expect("cannot embed the icon and version information");
    }
}
