//! VCX is Rust, and JavaScript, HTML and CSS for its page. Its dictation alone is Swift, as the library that runs the
//! speech model on the Neural Engine is.

use std::process::Command;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
const CODE: [&str; 4] = ["rs", "js", "css", "html"];
/// Everything else that is no program: texts, data, images and the bundle's own files.
const DATA: [&str; 15] = ["md", "txt", "toml", "lock", "json", "jsonl", "csv", "plist", "strings", "icns", "png", "jpg", "gif", "svg", "gitignore"];
/// Files allowed one by one, by their whole path.
const FILES: [&str; 3] = [".github/workflows/release.yml", "LICENSE", "rust/template/chart/LICENSE-lightweight-charts"];
const DICTATION: &str = "dictation/";
const DICTATION_KINDS: [&str; 2] = ["swift", "resolved"];

#[test]
fn no_other_language_enters_the_tree() {
    let listed = Command::new("git").args(["-C", ROOT, "ls-files"]).output().unwrap();
    let files = String::from_utf8(listed.stdout).unwrap();
    assert!(files.contains("rust/Cargo.toml"), "git listed no source");

    let others: Vec<&str> = files
        .lines()
        .filter(|file| {
            let kind = file.rsplit_once('.').map_or("", |(_, kind)| kind);
            !CODE.contains(&kind) && !DATA.contains(&kind) && !FILES.contains(file) && !(file.starts_with(DICTATION) && DICTATION_KINDS.contains(&kind))
        })
        .collect();

    assert!(others.is_empty(), "neither Rust nor the page: {others:#?}");
}
