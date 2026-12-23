//! Where a session's chat may be filed: the folders his Claude settings add, and whether it stands in a project yet. The
//! agent picks the project itself, with a `cd` read by `vcx_agents::directory`.

use serde_json::Value;
use std::path::Path;

const SELF_FOLDER: &str = "self";

/// The folders his Claude settings add (`permissions.additionalDirectories`): Claude Code keeps a `cd` that ends in one.
pub fn added_directories(home: &Path) -> Vec<String> {
    let Some(Value::Object(settings)) = std::fs::read(home.join(".claude/settings.json")).ok().and_then(|data| serde_json::from_slice(&data).ok()) else { return Vec::new() };
    let added = settings.get("permissions").and_then(|permissions| permissions.get("additionalDirectories")).and_then(Value::as_array);
    added.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Whether `cwd` is no project: `/`, his home, or the folder that holds his projects.
pub fn unfiled(cwd: &str, home: &Path) -> bool {
    let cwd = Path::new(cwd);
    cwd == Path::new("/") || cwd == home || cwd == home.join(SELF_FOLDER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_root_his_home_and_the_projects_folder_are_unfiled() {
        let home = Path::new("/Users/someone");

        let filed = ["/", "/Users/someone", "/Users/someone/self", "/Users/someone/self/atlas", "/tmp"].map(|cwd| unfiled(cwd, home));

        assert_eq!(filed, [true, true, true, false, false]);
    }
}
