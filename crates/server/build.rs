// 確保 Nuxt 輸出資料夾存在，讓尚未建置前端時也能編譯後端。
fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/.output/public");
    let _ = std::fs::create_dir_all(&dir);
    println!("cargo:rerun-if-changed=../../web/.output/public");
}
