fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=resources/app.rc");
        println!("cargo:rerun-if-changed=resources/cli.rc");
        println!("cargo:rerun-if-changed=resources/mierutok.ico");

        embed_resource::compile_for("resources/app.rc", ["mierutok-gui"], embed_resource::NONE)
            .manifest_optional()
            .unwrap();
        embed_resource::compile_for("resources/cli.rc", ["mierutok"], embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
