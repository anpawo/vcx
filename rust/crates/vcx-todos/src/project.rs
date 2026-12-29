//! Which project a folder belongs to: the deepest repository or `.fleet` sub-project holding it, a worktree standing for
//! the repository of its group its name names, else the one it was cut from, else its top folder under `~/self`, as
//! Fleet names a card.

use std::fs;
use std::path::{Path, PathBuf};

/// Under the home folder.
const PROJECTS: &str = "self";
/// A project name this short is an acronym (VCX, S14, ABC) and is written in capitals.
const LONGEST_ACRONYM: usize = 4;
/// How deep under a group's top folder a worktree's name is matched against repositories (`s14/acme/trade-recon`).
const SUB_PROJECT_DEPTH: usize = 3;

/// The project folder `cwd` belongs to and how it is written; `None` outside his projects.
pub(crate) fn of(cwd: &Path) -> Option<(PathBuf, String)> {
    let root = vcx_config::homes::home_directory().join(PROJECTS);
    let folder = checkout(project(cwd, &root)?, &root);
    let name = label(&folder.file_name().unwrap_or_default().to_string_lossy());
    Some((folder, name))
}

/// The project folder of `cwd`: the deepest repository or folder a `.fleet` names, below the top folder under `root`,
/// else that top folder. `None` outside `root` or at it.
fn project(cwd: &Path, root: &Path) -> Option<PathBuf> {
    let folder = fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_owned());
    let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
    let parts: Vec<String> = folder.strip_prefix(&root).ok()?.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
    let at = |depth: usize| root.join(parts[..depth].iter().collect::<PathBuf>());
    let mut found = (!parts.is_empty()).then(|| at(1))?;
    for depth in 2..=parts.len() {
        let dir = at(depth);
        let named = (1..depth).any(|above| {
            let base = at(above);
            fs::read_to_string(base.join(".fleet")).is_ok_and(|text| text.lines().map(str::trim).any(|name| !name.is_empty() && base.join(name) == dir))
        });
        if named || dir.join(".git").exists() {
            found = dir;
        }
    }
    Some(found)
}

/// A worktree's project: the repository of its group (the top folder under `root`) whose whole name its folder and
/// branch name (`acmecapital-local-stele` on `local/acme-with-stele` is `stele`), the one naming most words; on a
/// tie or none, the repository it was cut from, as Fleet files it. `found` when it is no linked worktree.
fn checkout(found: PathBuf, root: &Path) -> PathBuf {
    let pointer = fs::read_to_string(found.join(".git")).unwrap_or_default();
    let Some(gitdir) = pointer.trim().strip_prefix("gitdir: ") else { return found };
    let Some((main, _)) = gitdir.split_once("/.git/worktrees/") else { return found };
    let repository = project(&found.join(main), root).unwrap_or_else(|| found.clone());
    let branch = fs::read_to_string(found.join(gitdir).join("HEAD")).unwrap_or_default();
    let named = words(&format!("{} {branch}", found.file_name().unwrap_or_default().to_string_lossy()));
    named_repository(&repository, root, &named).unwrap_or(repository)
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|letter: char| !letter.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

fn named_repository(repository: &Path, root: &Path, named: &[String]) -> Option<PathBuf> {
    let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
    let top = root.join(repository.strip_prefix(&root).ok()?.components().next()?);
    let mut scored: Vec<(usize, PathBuf)> = repositories(&top, SUB_PROJECT_DEPTH).into_iter().filter_map(|folder| {
        let own = words(&folder.file_name()?.to_string_lossy());
        (!own.is_empty() && own.iter().all(|word| named.contains(word))).then_some((own.len(), folder))
    }).collect();
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    match scored.as_slice() {
        [(first, _), (second, _), ..] if first == second => None,
        [(_, folder), ..] => Some(folder.clone()),
        [] => None,
    }
}

/// The repositories (a `.git` folder, not a worktree's `.git` file) below `folder`, down to `depth` levels.
fn repositories(folder: &Path, depth: usize) -> Vec<PathBuf> {
    if depth == 0 {
        return Vec::new();
    }
    let children = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    children.filter(|path| path.is_dir() && !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'))).flat_map(|path| {
        let own = path.join(".git").is_dir().then(|| path.clone());
        own.into_iter().chain(repositories(&path, depth - 1))
    }).collect()
}

/// How the project is written: `VCX`, `S14`, `Stele`.
fn label(name: &str) -> String {
    if name.chars().count() <= LONGEST_ACRONYM {
        return name.to_uppercase();
    }
    let mut letters = name.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("vcx-todos-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn picks_the_sub_project_a_fleet_file_lists_over_its_top_folder() {
        let root = folder("fleet");
        fs::create_dir_all(root.join("my-apps/.git")).unwrap();
        fs::create_dir_all(root.join("my-apps/vcx/rust")).unwrap();
        fs::write(root.join("my-apps/.fleet"), "fleet\nvcx\n").unwrap();

        let found = project(&root.join("my-apps/vcx/rust"), &root);

        assert_eq!(found, Some(fs::canonicalize(root.join("my-apps/vcx")).unwrap()));
    }

    fn worktree(root: &Path, name: &str, branch: &str) -> PathBuf {
        let gitdir = root.join("s14/acme/trade-recon/.git/worktrees").join(name);
        fs::create_dir_all(&gitdir).unwrap();
        fs::write(gitdir.join("HEAD"), format!("ref: refs/heads/{branch}\n")).unwrap();
        let folder = root.join("s14/worktrees").join(name);
        fs::create_dir_all(folder.join("src")).unwrap();
        fs::write(folder.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
        folder.join("src")
    }

    #[test]
    fn reads_a_worktree_todos_from_the_repository_its_name_names_else_the_one_it_was_cut_from() {
        let root = folder("worktree");
        for repository in ["s14/stele/.git", "s14/fix-gateway/.git", "s14/acme/trade-recon/.git"] {
            fs::create_dir_all(root.join(repository)).unwrap();
        }
        let stele = worktree(&root, "acmecapital-local-stele", "local/acme-with-stele");
        let cash = worktree(&root, "acmecapital-fix-historical-cash", "fix/historical-cash");

        let found = |cwd: &Path| project(cwd, &root).map(|found| checkout(found, &root));

        assert_eq!(found(&stele), Some(fs::canonicalize(root.join("s14/stele")).unwrap()));
        assert_eq!(found(&cash), Some(fs::canonicalize(root.join("s14/acme/trade-recon")).unwrap()));
    }

    #[test]
    fn has_no_project_outside_his_projects_or_at_their_root() {
        let root = folder("outside");

        assert_eq!(project(&root, &root), None);
        assert_eq!(project(Path::new("/tmp"), &root), None);
    }
}
