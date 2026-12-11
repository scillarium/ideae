use super::*;

#[test]
fn lines_of_one_commit_share_what_is_known_of_it() {
    let base = std::env::temp_dir().join(format!("ideae-blame-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let script = "git init -q -b main .; git config user.email t@t; git config user.name Ann; printf 'one\\ntwo\\nthree\\n' > f.txt; git add f.txt; git commit -qm first
            git config user.name Bob; printf 'one\\nTWO\\nthree\\n' > f.txt; git commit -qam second
            git config user.name Cy; printf 'one\\r\\nTWO\\r\\n  three\\r\\n' > f.txt; git commit -qam endings";
    assert!(Command::new("bash").arg("-ec").arg(script).current_dir(&base).status().unwrap().success());
    let lines = blame(&base, &base.join("f.txt"));
    let told: Vec<(&str, &str)> = lines.iter().map(|l| l.as_ref().map(|l| (l.author.as_str(), l.summary.as_str())).unwrap()).collect();
    assert_eq!(told, [("Ann", "first"), ("Bob", "second"), ("Ann", "first")]);
    assert!(std::sync::Arc::ptr_eq(lines[0].as_ref().unwrap(), lines[2].as_ref().unwrap()));
    assert!(lines[0].as_ref().unwrap().time > 0 && lines[1].as_ref().unwrap().hash.len() == 40);
    let _ = std::fs::remove_dir_all(&base);
}
