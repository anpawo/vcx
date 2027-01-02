//! A window's one name, worked out the same way by the app, its command line and its worker.

use std::fs;
use std::path::Path;

/// A window with no task label or goal is named by its prompt's first words, at most this long.
const NAME_CHARS: usize = 24;
const NAME_WORDS: usize = 3;
const UNNAMED: &str = "VCX session";
/// The agent is asked for at most this many characters; a longer line is cut.
pub const LONGEST_TASK: usize = 40;

/// The window's one name, the same in its sidebar card, `--sessions`, `--send`, Fleet and the Claude app: its Fleet
/// label's first words, else its task goal's, else its prompt's first words that carry meaning.
pub fn window(context: Option<&str>, goal: Option<&str>, prompt: Option<&str>) -> String {
    given(context, goal, prompt).unwrap_or_else(|| UNNAMED.to_owned())
}

/// `window`, or `None` while nothing names it yet.
pub fn given(context: Option<&str>, goal: Option<&str>, prompt: Option<&str>) -> Option<String> {
    let label = |text: Option<&str>| text.map(|text| words(text.split_whitespace(), usize::MAX)).filter(|name| !name.is_empty());
    label(context).or_else(|| label(goal)).or_else(|| prompt.map(|prompt| words(meaningful(prompt), NAME_CHARS)).filter(|name| !name.is_empty()))
}

/// The first line of the task file, trimmed and cut; `None` while the agent has written none.
pub fn task(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.chars().take(LONGEST_TASK).collect())
}

fn words<'a>(words: impl Iterator<Item = &'a str>, limit: usize) -> String {
    let mut name = String::new();
    for word in words.take(NAME_WORDS) {
        if !name.is_empty() && name.chars().count() + 1 + word.chars().count() > limit {
            break;
        }
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(word);
    }
    name.trim_end_matches([',', ';', ':', '.']).to_owned()
}

/// The prompt's words less punctuation, short words and the little words of English and French, so
/// "dans m, c quoi les fichiers de clôtures par mail ?" names itself "fichiers clôtures mail", not "dans m, c".
pub fn meaningful(prompt: &str) -> impl Iterator<Item = &str> {
    prompt.split(|c: char| c.is_whitespace() || (c.is_ascii_punctuation() && !"-'/".contains(c))).filter(|word| {
        let lower = word.to_lowercase();
        let stem = lower.rsplit(['\'', '’']).next().unwrap_or_default();
        stem.chars().count() >= MEANINGFUL_CHARS && !STOP_WORDS.contains(&stem)
    })
}

const MEANINGFUL_CHARS: usize = 3;
const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "these", "those", "from", "into", "what", "why", "how", "when", "where", "who", "which", "can", "could", "should", "would",
    "you", "your", "are", "was", "were", "has", "have", "had", "not", "but", "all", "any", "its", "our", "out", "now", "just", "also", "then", "there", "here", "please",
    "does", "did", "will", "about", "make", "get", "see", "look", "let", "yes", "maybe", "probably", "still", "again", "very", "les", "des", "une", "dans", "pour", "par",
    "sur", "avec", "sans", "que", "qui", "quoi", "est", "sont", "pas", "plus", "mais", "donc", "car", "aussi", "ensuite", "encore", "probablement", "juste", "tout",
    "tous", "toutes", "cette", "ces", "mon", "mes", "ton", "tes", "son", "ses", "nos", "vos", "leur", "lui", "elle", "elles", "ils", "eux", "nous", "vous", "ete", "été",
    "sais", "fait", "faire", "peux", "veux", "faut", "comme", "quand", "alors", "bien",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_window_by_its_task_label_else_by_its_first_prompt() {
        assert_eq!(window(Some("Rust app slice four"), Some("Port the app"), Some("hello")), "Rust app slice");
        assert_eq!(window(None, None, Some("rebuild the whole thing in rust today")), "rebuild whole thing");
        assert_eq!(window(None, None, Some("internationalization considerations everywhere")), "internationalization");
        assert_eq!(window(Some(""), None, None), UNNAMED);
    }

    #[test]
    fn prefers_the_fleet_label_to_a_stale_task_goal_and_the_goal_to_the_prompt() {
        assert_eq!(window(Some("Student data"), Some("Fix Faustine hours, driving rules"), Some("x")), "Student data");
        assert_eq!(window(None, Some("Fix Faustine hours, driving rules"), Some("x")), "Fix Faustine hours");
    }

    #[test]
    fn names_an_unlabelled_window_by_the_words_of_its_prompt_that_carry_meaning() {
        assert_eq!(window(None, None, Some("dans m, c quoi les fichiers de clôtures par mail ?")), "fichiers clôtures mail");
        assert_eq!(window(None, None, Some("c'est probablement lui, la question est: je sais qu'il a ensuite ete prof, est ce que tu trouves ça ?")), "question prof trouves");
        assert_eq!(window(None, None, Some("ok ?")), UNNAMED);
    }

    #[test]
    fn reads_the_first_line_of_the_task_file_trimmed_and_cut() {
        let folder = std::env::temp_dir().join(format!("vcx-task-file-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (short, long, blank) = (folder.join("short"), folder.join("long"), folder.join("blank"));
        fs::write(&short, "  Add a task bar to VCX  \nmore\n").unwrap();
        fs::write(&long, "x".repeat(LONGEST_TASK + 5)).unwrap();
        fs::write(&blank, "\n").unwrap();

        let read = [task(&short), task(&long).map(|task| task.len().to_string()), task(&blank), task(&folder.join("missing"))];

        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(read, [Some("Add a task bar to VCX".into()), Some(LONGEST_TASK.to_string()), None, None]);
    }
}
