//! Tells this bundle's running processes that their program changed.

use crate::Outcome;
use crate::places::program;
use std::path::Path;
use std::process::Command;

pub fn update(installed: &Path, worker: bool, app: bool) -> Outcome {
    if !worker && !app {
        return Ok(());
    }
    let output = Command::new("/bin/ps").args(["-axo", "pid=,comm="]).output().map_err(|error| format!("cannot run ps: {error}"))?;
    // ~/Applications can be a link to the folder the app was opened from: ps names it by either path.
    let resolved = installed.canonicalize().unwrap_or_else(|_| installed.to_owned());
    for (pid, image) in String::from_utf8_lossy(&output.stdout).lines().filter_map(|line| line.trim().split_once(' ')) {
        let runs = |name: &str| runs_from(Path::new(image.trim()), installed, &resolved, name);
        let part = match () {
            () if worker && runs("vcx-worker") => "worker",
            () if app && runs("vcx-rust") => "app",
            () => continue,
        };
        // SAFETY: the pid runs a program of this bundle, which takes SIGUSR1 as "the build at your path changed".
        if pid.parse().is_ok_and(|pid| unsafe { libc::kill(pid, libc::SIGUSR1) } == 0) {
            println!("updating {part} {pid}");
        }
    }
    Ok(())
}

fn runs_from(image: &Path, installed: &Path, resolved: &Path, name: &str) -> bool {
    if !image.ends_with(name) {
        return false;
    }
    // A session opened before a rename can still use a link at the old app path.
    let target = program(resolved, name);
    image == target || image == program(installed, name) || image.canonicalize().is_ok_and(|path| path == target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn recognizes_a_running_app_by_its_old_link_but_never_a_separate_preview() {
        let root = std::env::temp_dir().join(format!("vcx-links-{}", std::process::id()));
        let installed = root.join("VCX.app");
        let preview = root.join("VCX Webstone.app");
        let old = root.join("VCX Rust.app");
        for app in [&installed, &preview] {
            fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
            fs::write(program(app, "vcx-rust"), b"").unwrap();
        }
        symlink(&installed, &old).unwrap();
        let resolved = installed.canonicalize().unwrap();

        assert!(runs_from(&program(&old, "vcx-rust"), &installed, &resolved, "vcx-rust"));
        assert!(!runs_from(&program(&preview, "vcx-rust"), &installed, &resolved, "vcx-rust"));
        assert!(!runs_from(&program(&old, "vcx-rust"), &installed, &resolved, "vcx-worker"));
        fs::remove_dir_all(root).unwrap();
    }
}
