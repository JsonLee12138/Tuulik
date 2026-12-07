fn main() {
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    tauri_build::build();
}
