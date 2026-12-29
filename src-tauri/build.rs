use std::collections::BTreeMap;
use std::path::Path;
use std::{env, fs};

fn main() {
    texts();
    tauri_build::build()
}

/// Notifications and the tray say what the window says: the texts Rust shows itself
/// are copied from the UI's dictionaries into a table (`app/texts.rs` reads it).
fn texts() {
    const PREFIXES: [&str; 5] = [
        "alerts.",
        "tray.",
        "error.watch.",
        "error.gql.",
        "overview.needsYou.session.",
    ];
    let dir = Path::new("../src/shared/locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<_> = fs::read_dir(dir)
        .expect("src/shared/locales")
        .map(|entry| entry.expect("locale file").path())
        .collect();
    files.sort();
    let mut table = String::from("&[\n");
    for path in files {
        let language = path.file_stem().unwrap().to_str().unwrap();
        let json = fs::read_to_string(&path).unwrap();
        let dictionary: BTreeMap<String, String> =
            serde_json::from_str(&json).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        table += &format!("({language:?}, &[\n");
        for (key, text) in &dictionary {
            if PREFIXES.iter().any(|prefix| key.starts_with(prefix)) {
                table += &format!("({key:?}, {text:?}),\n");
            }
        }
        table += "]),\n";
    }
    table += "]\n";
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("texts.rs");
    fs::write(out, table).unwrap();
}
