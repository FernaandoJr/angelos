fn main() {
    println!("cargo:rerun-if-changed=assets/angelos.ico");
    println!("cargo:rerun-if-changed=assets/app-icons");
    println!("cargo:rerun-if-changed=installer/angelos.rc");
    #[cfg(windows)]
    embed_resource::compile_for("installer/angelos.rc", ["angelos"], embed_resource::NONE)
        .manifest_required()
        .expect("embed the Angelos Windows icon");
}
