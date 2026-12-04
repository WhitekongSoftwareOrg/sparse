use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    let mut files: Vec<_> = fs::read_dir("assets")
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|s| s == "gz"))
        .collect();
    files.sort();
    assert!(!files.is_empty());
    let mut list = String::from("&[\n");
    for file in files {
        let name = file
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap()
            .replace('-', " ");
        list.push_str(&format!(
            "({name:?}, include_bytes!({:?}) as &[u8]),\n",
            file.canonicalize().unwrap()
        ));
    }
    list.push(']');
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("scenes.rs"),
        list,
    )
    .unwrap();
}
