use std::process::Command;
use std::path::Path;

fn main() {
    // Embed git commit info at build time for the version display
    let short_hash = git_output(&["rev-parse", "--short", "HEAD"])
        .unwrap_or_else(|| "unknown".to_string());

    let commit_date = git_output(&["log", "-1", "--format=%ci"])
        .unwrap_or_else(|| "unknown".to_string());

    // Get commit count from git. In shallow clones (CI), this returns 1,
    // so fall back to the BUILD_NUMBER file checked into the repo.
    let build_number_file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../BUILD_NUMBER");
    let git_count = git_output(&["rev-list", "--count", "HEAD"])
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);

    let commit_count = if git_count > 1 {
        // Full git history available (local dev) — also update the file
        let _ = std::fs::write(&build_number_file, format!("{}\n", git_count));
        git_count.to_string()
    } else {
        // Shallow clone (CI) — read from BUILD_NUMBER file
        std::fs::read_to_string(&build_number_file)
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "0".to_string())
    };

    println!("cargo:rustc-env=GIT_SHORT_HASH={}", short_hash);
    println!("cargo:rustc-env=GIT_COMMIT_DATE={}", commit_date);
    println!("cargo:rustc-env=GIT_COMMIT_COUNT={}", commit_count);

    // Re-run if BUILD_NUMBER changes
    println!("cargo:rerun-if-changed=../../BUILD_NUMBER");
}

fn git_output(args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .and_then(|o| if o.status.success() {
            String::from_utf8(o.stdout).ok()
        } else {
            None
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}
