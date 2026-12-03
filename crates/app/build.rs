//! Tells the app which Rune it was built with, from the workspace's Cargo.lock, for Settings › About.

fn main() {
    let lock = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock");
    println!("cargo:rerun-if-changed={lock}");
    let text = std::fs::read_to_string(lock).unwrap_or_default();
    let rune = text
        .split("[[package]]")
        .find(|p| p.lines().any(|l| l == "name = \"rune\""));
    let field = |key: &str| {
        rune.and_then(|p| p.lines().find_map(|l| l.strip_prefix(key)))
            .map(|v| v.trim_matches('"').to_owned())
    };
    let version = field("version = ").unwrap_or_else(|| "unknown".into());
    // `git+https://github.com/anomalyco/rune?rev=<sha>#<sha>`: the commit after the `#`.
    let rev: String = field("source = ")
        .and_then(|s| {
            s.rsplit_once('#')
                .map(|(_, sha)| sha.chars().take(7).collect())
        })
        .unwrap_or_default();
    let shown = if rev.is_empty() {
        version
    } else {
        format!("{version} ({rev})")
    };
    println!("cargo:rustc-env=CLANKA_RUNE={shown}");
}
