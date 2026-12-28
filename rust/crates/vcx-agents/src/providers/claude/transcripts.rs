//! Where Claude keeps a conversation, so a process can `--resume` it.

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// His chats archive, which holds a closed session's transcript exact.
pub(super) fn archive() -> PathBuf {
    Path::new(&std::env::var("HOME").unwrap_or_default()).join("self/my-setup/macos/dream/chats.py")
}

/// A closed session's transcript of the default profile is deleted once `archive` holds it, so it is written back before
/// a resume, into the folder Claude reads for `cwd`: the archive's own path is where the session first ran, which a moved
/// project no longer is (29/11: ~/self/trading became ~/self/money/trading). Awaited, never blocking: a long transcript
/// takes seconds, and the worker's one thread still has the sent prompt to show (28/12: 12 s for 116 MB on a busy Mac).
pub(super) async fn restore(archive: &Path, id: &str, config: &Path, cwd: &str) {
    let _ = tokio::process::Command::new("/usr/bin/python3").arg("-I").arg(archive).args(["restore", id]).arg(transcript(config, cwd, id))
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().await;
}

/// Whether Claude keeps a transcript of this conversation, so the process can `--resume` it.
pub(super) fn saved(id: &str, config: &Path) -> bool {
    let kept: Vec<PathBuf> = std::fs::read_dir(config.join("projects")).into_iter().flatten().flatten().map(|project| project.path().join(format!("{id}.jsonl"))).filter(|file| file.exists()).collect();
    let (blank, spoken): (Vec<_>, Vec<_>) = kept.into_iter().partition(|file| is_blank(file));
    if spoken.is_empty() {
        // Claude finds no conversation to resume in it, yet refuses to start one under an id that has a file.
        blank.iter().for_each(|file| drop(std::fs::remove_file(file)));
    }
    !spoken.is_empty()
}

/// A transcript with only its titles, as a phone session taken at its first prompt leaves: each entry of the
/// conversation itself has a `uuid`.
fn is_blank(file: &Path) -> bool {
    std::fs::File::open(file).is_ok_and(|file| std::io::BufReader::new(file).lines().all(|line| line.is_ok_and(|line| !line.contains(r#""uuid":"#))))
}

/// Claude keeps a folder's sessions under `projects/` in the folder's path with each character but a letter or digit
/// as a dash.
fn transcript(config: &Path, cwd: &str, id: &str) -> PathBuf {
    let folder: String = cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    config.join("projects").join(folder).join(format!("{id}.jsonl"))
}

/// Claude resumes only the sessions kept under the folder it starts in, so a session whose folder is gone has its
/// transcript copied under the folder it starts in instead; a copy already there is the newer one and stays.
pub(super) fn carry(config: &Path, cwd: &str, folder: &Path, id: &str) {
    let (from, to) = (transcript(config, cwd, id), transcript(config, &folder.to_string_lossy(), id));
    if from != to && from.exists() && !to.exists() {
        let _ = to.parent().map(std::fs::create_dir_all);
        let _ = std::fs::copy(from, to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_anew_a_session_whose_transcript_has_only_titles_and_resumes_one_with_messages() {
        let config = std::env::temp_dir().join(format!("vcx-blank-transcript-{}", std::process::id()));
        let folder = config.join("projects").join("-work");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("titled.jsonl"), "{\"type\":\"custom-title\",\"sessionId\":\"titled\"}\n").unwrap();
        std::fs::write(folder.join("spoken.jsonl"), "{\"type\":\"custom-title\"}\n{\"type\":\"user\",\"uuid\":\"u-1\"}\n").unwrap();

        let found = ["titled", "spoken", "missing"].map(|id| saved(id, &config));
        let left = ["titled", "spoken"].map(|id| folder.join(format!("{id}.jsonl")).exists());

        std::fs::remove_dir_all(&config).unwrap();
        assert_eq!((found, left), ([false, true, false], [false, true]));
    }

    #[test]
    fn other_work_goes_on_while_a_slow_transcript_is_written_back() {
        let root = std::env::temp_dir().join(format!("vcx-slow-restore-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let archive = root.join("slow.py");
        std::fs::write(&archive, "import pathlib, sys, time\ntime.sleep(0.5)\npathlib.Path(sys.argv[3]).parent.mkdir(parents=True)\npathlib.Path(sys.argv[3]).write_text('restored')\n").unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();

        let (restored_first, written) = runtime.block_on(async {
            let restoring = restore(&archive, "s1", &root, "/work");
            tokio::pin!(restoring);
            let restored_first = tokio::select! {
                biased;
                () = &mut restoring => true,
                () = tokio::task::yield_now() => false,
            };
            if !restored_first {
                restoring.await;
            }
            (restored_first, std::fs::read_to_string(transcript(&root, "/work", "s1")))
        });

        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(written.unwrap(), "restored");
        assert!(!restored_first, "the restore held the thread");
    }

    #[test]
    fn a_session_whose_folder_is_gone_resumes_from_the_closest_folder_still_there() {
        let root = std::env::temp_dir().join(format!("vcx-carry-{}", std::process::id()));
        let (config, gone) = (root.join("config"), root.join("work/deleted/app"));
        std::fs::create_dir_all(root.join("work")).unwrap();
        let saved = transcript(&config, &gone.to_string_lossy(), "s1");
        std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
        std::fs::write(&saved, "conversation").unwrap();

        let folder = crate::process::standing(&gone);
        carry(&config, &gone.to_string_lossy(), folder, "s1");

        assert_eq!(folder, root.join("work"));
        assert_eq!(std::fs::read_to_string(transcript(&config, &folder.to_string_lossy(), "s1")).unwrap(), "conversation");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_transcript_goes_into_the_project_folder_claude_reads_for_the_working_directory() {
        let config = Path::new("/Users/me/.claude");

        let path = transcript(config, "/Users/me/.paperclip/money/trading", "68cb1430");

        assert_eq!(path, Path::new("/Users/me/.claude/projects/-Users-me--paperclip-money-trading/68cb1430.jsonl"));
    }
}
