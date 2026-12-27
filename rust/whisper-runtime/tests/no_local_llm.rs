use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn source_code_never_mentions_the_local_llm_runtime() {
    // O nome é montado em partes para este arquivo não casar consigo mesmo.
    let needle = ["olla", "ma"].concat();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("../../src-tauri/src"), &mut files);
    assert!(!files.is_empty(), "no source files found");
    for file in files {
        let text = fs::read_to_string(&file).unwrap_or_default().to_lowercase();
        assert!(!text.contains(&needle), "{} mentions a local LLM runtime", file.display());
    }
}
