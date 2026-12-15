fn main() {
    #[cfg(windows)]
    {
        let icon = "../../assets/relay.ico";
        println!("cargo:rerun-if-changed={icon}");
        winresource::WindowsResource::new()
            .set_icon(icon)
            .set("ProductName", "Relay")
            .set("FileDescription", "Relay VPN client")
            .compile()
            .expect("Failed to embed Relay's Windows resources");
    }
}
