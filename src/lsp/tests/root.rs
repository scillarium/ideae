use super::project_root;
use std::path::Path;

#[test]
fn dependencies_share_the_project_server() {
    let base = std::env::temp_dir().join(format!("ideae-root-{}", std::process::id()));
    let vendored = base.join("vendor/dep/src");
    std::fs::create_dir_all(&vendored).unwrap();
    std::fs::write(base.join("Cargo.toml"), "").unwrap();
    std::fs::write(base.join("vendor/dep/Cargo.toml"), "").unwrap();
    // Two web apps side by side, no package.json above them.
    for app in ["apps/a", "apps/b"] {
        std::fs::create_dir_all(base.join(app).join("node_modules/lib")).unwrap();
        std::fs::write(base.join(app).join("package.json"), "").unwrap();
        std::fs::write(base.join(app).join("node_modules/lib/package.json"), "").unwrap();
    }
    let file = vendored.join("lib.rs");
    assert_eq!(project_root("rust-analyzer", &file, &base), base);
    let ts = "typescript-language-server";
    assert_eq!(project_root(ts, &base.join("apps/a/node_modules/lib/x.d.ts"), &base), base.join("apps/a"));
    assert_eq!(project_root(ts, &base.join("apps/b/src.ts"), &base), base.join("apps/b"));
    assert_eq!(project_root("rust-analyzer", &base.join("_"), Path::new(&base)), base);
    let _ = std::fs::remove_dir_all(&base);
}
