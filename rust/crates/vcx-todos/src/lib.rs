//! A project's todos: the top-level `- [ ] ` lines of its `TODO.md`. A done one leaves for the `DONE.md` beside it, under
//! the day it moved and the section it stood in, with the lines indented under it. VCX's windows and workers all write
//! these files: each change holds a lock on the project's folder, and `DONE.md` is written first, so a stop between the
//! two writes repeats a todo rather than loses it, and the next pass finds it already there.

mod project;

use std::fs::{self, File};
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Path, PathBuf};

const FILE: &str = "TODO.md";
const DONE_FILE: &str = "DONE.md";
const OPEN: [&str; 2] = ["- [ ] ", "* [ ] "];
const TICKED: [&str; 4] = ["- [x] ", "- [X] ", "* [x] ", "* [X] "];
const FENCES: [&str; 2] = ["```", "~~~"];
/// Markdown marks dropped from a row: the panel shows plain text.
const MARKS: [&str; 3] = ["**", "__", "`"];
const BOLD: &str = "**";
/// Where an item's description ends, outside parentheses: the rest is its detail.
const BREAKS: [&str; 3] = [": ", ". ", "; "];
/// The opening words that stand for a whole line are at least this long: one common word names nothing.
const SHORTEST_OPENING: usize = 12;
/// How often a change starts over when an agent wrote the file while it was worked out.
const TRIES: usize = 5;

/// The project a folder belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// As it is written: `VCX`, `S14`, `Stele`.
    pub name: String,
    pub file: PathBuf,
}

/// An open item as the panel shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Todo {
    /// Its line in the file, from 1.
    pub line: usize,
    /// The whole line after its box, which `Project::tick` takes back.
    pub text: String,
    /// Its leading bold part, else its text up to the first sentence end or colon outside parentheses.
    pub description: String,
}

/// Where the line a Session task names stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Standing {
    Open,
    Done,
    /// No line starts with these words, or several do.
    Unclear,
}

impl Project {
    /// `None` outside his projects.
    pub fn of(cwd: &Path) -> Option<Self> {
        let (folder, name) = project::of(cwd)?;
        Some(Self { name, file: named(&folder, FILE) })
    }

    pub fn open(&self) -> Vec<Todo> {
        open_todos(&fs::read_to_string(&self.file).unwrap_or_default())
    }

    /// Puts `- [ ] text` after the last open item and the lines indented under it; at the end of a file with none; in a
    /// new file titled after the project when there is none.
    pub fn add(&self, text: &str) -> Result<(), String> {
        let _held = self.lock()?;
        let line = format!("{}{text}", OPEN[0]);
        self.rewrite(|current| {
            if current.is_empty() {
                return Ok(Some(format!("# {}: todo\n\n{line}\n", self.name)));
            }
            let mut lines: Vec<&str> = current.lines().collect();
            let place = items(current).iter().rfind(|item| !item.ticked).map_or(lines.len(), |item| item.lines.end);
            lines.insert(place, &line);
            Ok(Some(lines.join("\n") + "\n"))
        })
    }

    /// Moves the open todo whose whole text is `text`, the one at `line` when several read the same.
    pub fn tick(&self, line: usize, text: &str) -> Result<(), String> {
        self.move_out(|items| {
            let mut same = items.iter().filter(|item| !item.ticked && item.text == text);
            let first = same.clone().next().ok_or("This todo changed in TODO.md: nothing was ticked.")?;
            Ok(vec![same.find(|item| item.lines.start + 1 == line).unwrap_or(first).lines.start])
        })
    }

    /// Moves the one open todo that `opening` names. `Unclear` moves nothing.
    pub fn finish(&self, opening: &str) -> Result<Standing, String> {
        let mut standing = self.standing(opening);
        if standing == Standing::Open {
            self.move_out(|items| {
                let named: Vec<usize> = items.iter().filter(|item| !item.ticked && opens(item.text, opening)).map(|item| item.lines.start).collect();
                standing = if named.len() == 1 { Standing::Done } else { Standing::Unclear };
                Ok(if named.len() == 1 { named } else { Vec::new() })
            })?;
        }
        Ok(standing)
    }

    /// Moves every item ticked in the file. One with a step still open under it stays until that step is ticked.
    pub fn sweep(&self) -> Result<(), String> {
        if !items(&fs::read_to_string(&self.file).unwrap_or_default()).iter().any(|item| item.ticked && !item.has_open_step) {
            return Ok(());
        }
        self.move_out(|items| Ok(items.iter().filter(|item| item.ticked && !item.has_open_step).map(|item| item.lines.start).collect()))
    }

    pub fn standing(&self, opening: &str) -> Standing {
        let named = |file: &Path, ticked: bool| {
            let text = fs::read_to_string(file).unwrap_or_default();
            items(&text).iter().filter(|item| item.ticked == ticked && opens(item.text, opening)).count()
        };
        match named(&self.file, false) {
            1 => Standing::Open,
            0 if named(&self.done_file(), true) > 0 => Standing::Done,
            _ => Standing::Unclear,
        }
    }

    pub fn any_completed(&self, mut matches: impl FnMut(&str) -> bool) -> bool {
        let done = fs::read_to_string(self.done_file()).unwrap_or_default();
        items(&done).iter().any(|item| item.ticked && matches(item.text))
    }

    fn done_file(&self) -> PathBuf {
        named(self.folder(), DONE_FILE)
    }

    fn folder(&self) -> &Path {
        self.file.parent().unwrap_or(Path::new("/"))
    }

    /// Held until the returned file is dropped, against every other window and worker.
    fn lock(&self) -> Result<File, String> {
        let failed = |error| format!("{} could not be locked: {error}", self.folder().display());
        let folder = File::open(self.folder()).map_err(failed)?;
        folder.lock().map_err(failed)?;
        Ok(folder)
    }

    fn move_out(&self, mut chosen: impl FnMut(&[Item]) -> Result<Vec<usize>, String>) -> Result<(), String> {
        let _held = self.lock()?;
        let today = jiff::Zoned::now().date().to_string();
        self.rewrite(|current| {
            let all = items(current);
            let starts = chosen(&all)?;
            let moved: Vec<&Item> = all.iter().filter(|item| starts.contains(&item.lines.start)).collect();
            if let Some(item) = moved.iter().find(|item| item.has_open_step) {
                return Err(format!("\"{}\" still has an open step under it in TODO.md.", description(item.text)));
            }
            if moved.is_empty() {
                return Ok(None);
            }
            let lines: Vec<&str> = current.lines().collect();
            let done = self.done_file();
            write(&done, &recorded(&read(&done)?, &self.name, &today, &lines, &moved))?;
            Ok(Some(without(&lines, &moved)))
        })
    }

    /// Writes what `change` makes of the file, started over when someone who takes no lock (an agent, an editor) wrote
    /// it meanwhile.
    fn rewrite(&self, mut change: impl FnMut(&str) -> Result<Option<String>, String>) -> Result<(), String> {
        for _ in 0..TRIES {
            let current = read(&self.file)?;
            let Some(written) = change(&current)? else { return Ok(()) };
            if read(&self.file)? == current {
                return write(&self.file, &written);
            }
        }
        Err(format!("{} keeps changing: try again.", self.file.display()))
    }
}

/// A top-level box of the file, open or ticked.
struct Item<'a> {
    /// Its own line and those indented under it, from 0.
    lines: Range<usize>,
    ticked: bool,
    text: &'a str,
    /// The heading it stands under, the file's title left out.
    section: &'a str,
    has_open_step: bool,
}

fn items(text: &str) -> Vec<Item<'_>> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    let (mut section, mut fenced, mut at) = ("", false, 0);
    while at < lines.len() {
        let line = lines[at];
        let start = at;
        at += 1;
        if FENCES.iter().any(|fence| line.starts_with(fence)) {
            fenced = !fenced;
        }
        if fenced {
            continue;
        }
        if line.starts_with("##") {
            section = line.trim_start_matches('#').trim();
        }
        let open = after(line, &OPEN);
        let Some(text) = open.or_else(|| after(line, &TICKED)) else { continue };
        at = end_of(&lines, at);
        let has_open_step = lines[start + 1..at].iter().any(|line| after(line.trim_start(), &OPEN).is_some());
        found.push(Item { lines: start..at, ticked: open.is_none(), text, section, has_open_step });
    }
    found
}

/// Past the indented lines from `at` on, a blank one between two of them included.
fn end_of(lines: &[&str], mut at: usize) -> usize {
    loop {
        let next = at + lines[at..].iter().take_while(|line| line.trim().is_empty()).count();
        if !lines.get(next).is_some_and(|line| line.starts_with([' ', '\t'])) {
            return at;
        }
        at = next + 1;
    }
}

fn after<'a>(line: &'a str, marks: &[&str]) -> Option<&'a str> {
    marks.iter().find_map(|mark| line.strip_prefix(mark))
}

/// Whether `opening` is the item's whole text, its description, or its first words cut between two words.
fn opens(item: &str, opening: &str) -> bool {
    let (whole, opening) = (plain(item), plain(opening));
    if opening.is_empty() {
        return false;
    }
    let cut = whole.strip_prefix(opening.as_str());
    opening == whole || opening == plain(&description(item))
        || opening.chars().count() >= SHORTEST_OPENING && cut.is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
}

fn plain(text: &str) -> String {
    let bare = MARKS.iter().fold(text.to_owned(), |text, mark| text.replace(mark, ""));
    bare.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn open_todos(text: &str) -> Vec<Todo> {
    let open = items(text).into_iter().filter(|item| !item.ticked);
    open.map(|item| Todo { line: item.lines.start + 1, text: item.text.to_owned(), description: description(item.text) }).filter(|todo| !todo.description.is_empty()).collect()
}

fn description(item: &str) -> String {
    let item = item.trim();
    let lead = item.strip_prefix(BOLD).and_then(|rest| rest.split_once(BOLD)).map(|(bold, _)| bold);
    let plain = MARKS.iter().fold(lead.unwrap_or(item).to_owned(), |text, mark| text.replace(mark, ""));
    let mut depth = 0usize;
    let end = plain.char_indices().find(|&(at, letter)| {
        match letter {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && BREAKS.iter().any(|stop| plain[at..].starts_with(stop))
    });
    let cut = end.map_or(plain.as_str(), |(at, _)| &plain[..at]);
    cut.trim().trim_end_matches(['.', ':', ';']).trim_end().to_owned()
}

/// `done` with the moved items at its end; one an interrupted move already put there today is not repeated.
fn recorded(done: &str, name: &str, today: &str, lines: &[&str], moved: &[&Item]) -> String {
    let day = format!("## {today}");
    let already = done.find(&day).map_or("", |at| &done[at..]);
    let mut heading = done.lines().rfind(|line| line.starts_with("## ")).unwrap_or_default().to_owned();
    let mut written = if done.is_empty() { format!("# {name}: done\n\nVCX moves a done todo here from TODO.md, under the day it moved.\n") } else { done.to_owned() };
    if !written.ends_with('\n') {
        written.push('\n');
    }
    for item in moved {
        let mut block = vec![format!("{}{}", TICKED[0], item.text)];
        block.extend(lines[item.lines.start + 1..item.lines.end].iter().map(|line| (*line).to_owned()));
        let block = block.join("\n") + "\n";
        if already.contains(&format!("\n{block}")) {
            continue;
        }
        let own = if item.section.is_empty() { day.clone() } else { format!("{day}: {}", item.section) };
        if heading != own {
            written.push_str(&format!("\n{own}\n\n"));
            heading = own;
        }
        written.push_str(&block);
    }
    written
}

/// The file without the moved items, nor the second of two blank lines one stood between.
fn without(lines: &[&str], moved: &[&Item]) -> String {
    let mut left: Vec<&str> = Vec::new();
    let mut joined = false;
    for (at, line) in lines.iter().enumerate() {
        if moved.iter().any(|item| item.lines.contains(&at)) {
            joined = true;
            continue;
        }
        let doubled = joined && line.trim().is_empty() && left.last().is_none_or(|last| last.trim().is_empty());
        joined = joined && doubled;
        if !doubled {
            left.push(line);
        }
    }
    left.join("\n") + "\n"
}

/// The folder's file of that name whatever its case (`todo.md`), else the one a first todo creates.
fn named(folder: &Path, name: &str) -> PathBuf {
    fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path())
        .find(|path| path.is_file() && path.file_name().is_some_and(|own| own.to_string_lossy().eq_ignore_ascii_case(name)))
        .unwrap_or_else(|| folder.join(name))
}

/// Empty when there is no such file; any other failure stops the change rather than starting the file over.
fn read(file: &Path) -> Result<String, String> {
    match fs::read_to_string(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        result => result.map_err(|error| format!("{} could not be read: {error}", file.display())),
    }
}

/// Replaced in one step, so no reader sees half a file; a link keeps pointing at the file it names.
fn write(file: &Path, text: &str) -> Result<(), String> {
    let file = fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    let draft = file.with_extension(format!("md.{}.tmp", std::process::id()));
    let written = fs::write(&draft, text)
        .and_then(|()| fs::metadata(&file).map_or(Ok(()), |own| fs::set_permissions(&draft, own.permissions())))
        .and_then(|()| fs::rename(&draft, &file));
    written.map_err(|error| {
        let _ = fs::remove_file(&draft);
        format!("{} could not be written: {error}", file.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str, todo: &str) -> Project {
        let folder = std::env::temp_dir().join(format!("vcx-todos-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(FILE), todo).unwrap();
        Project { name: "ABC".into(), file: folder.join(FILE) }
    }

    fn todo(project: &Project) -> String {
        fs::read_to_string(&project.file).unwrap()
    }

    /// `DONE.md` from its first day on, that day written `DAY`.
    fn done(project: &Project) -> String {
        let text = fs::read_to_string(project.done_file()).unwrap_or_default();
        let days = text.find("## ").map_or("", |at| &text[at..]);
        days.replace(&jiff::Zoned::now().date().to_string(), "DAY")
    }

    #[test]
    fn moves_a_ticked_todo_with_its_indented_lines_under_its_day_and_section() {
        let project = project("sweep", "# Todo\n\n- [ ] First\n\n## Later\n\n- [x] Second: why\n  - [x] a step\n\n  a note\n\n- [ ] Third\n");

        project.sweep().unwrap();

        assert_eq!(todo(&project), "# Todo\n\n- [ ] First\n\n## Later\n\n- [ ] Third\n");
        assert_eq!(done(&project), "## DAY: Later\n\n- [x] Second: why\n  - [x] a step\n\n  a note\n");
    }

    #[test]
    fn checks_only_completed_project_items_outside_code_blocks() {
        let project = project("completed", "- [ ] Open task\n");
        fs::write(project.done_file(), "- [x] Finished task\n- [ ] Pending task\n~~~\n- [x] Example task\n~~~\n").unwrap();

        assert!(project.any_completed(|line| line == "Finished task"));
        assert!(!project.any_completed(|line| line != "Finished task"));
    }

    #[test]
    fn leaves_a_ticked_todo_with_an_open_step_and_a_box_inside_a_code_block() {
        let text = "- [x] Parent\n  - [ ] still open\n\n```\n- [x] an example\n```\n";
        let project = project("kept", text);

        project.sweep().unwrap();

        assert_eq!((todo(&project).as_str(), done(&project).as_str()), (text, ""));
    }

    #[test]
    fn finishes_only_the_one_open_todo_the_opening_words_name() {
        let project = project("finish", "- [ ] **Send the invoice** to Sam: by Friday\n- [ ] Read the first paper\n- [ ] Read the first paper again\n");

        assert_eq!(project.finish("Send the inv"), Ok(Standing::Unclear), "cut inside a word");
        assert_eq!(project.finish("Read"), Ok(Standing::Unclear), "one common word");
        assert_eq!(project.finish("Read the first"), Ok(Standing::Unclear), "two lines open with it");
        assert_eq!(project.finish("Send the invoice to Sam"), Ok(Standing::Done));

        assert_eq!(todo(&project), "- [ ] Read the first paper\n- [ ] Read the first paper again\n");
        assert_eq!(project.standing("Send the invoice"), Standing::Done);
    }

    #[test]
    fn ticks_the_line_clicked_when_two_read_the_same_and_none_once_it_changed() {
        let project = project("tick", "- [ ] Call\n  Sam\n- [ ] Call\n  Alex\n");

        project.tick(3, "Call").unwrap();
        let changed = project.tick(1, "Call Sam");

        assert_eq!(todo(&project), "- [ ] Call\n  Sam\n");
        assert_eq!(done(&project), "## DAY\n\n- [x] Call\n  Alex\n");
        assert!(changed.is_err());
    }

    #[test]
    fn does_not_repeat_a_todo_an_interrupted_move_already_recorded() {
        let project = project("interrupted", "- [x] First\n- [ ] Second\n");
        project.sweep().unwrap();
        let recorded = done(&project);
        fs::write(&project.file, "- [x] First\n- [ ] Second\n").unwrap();

        project.sweep().unwrap();

        assert_eq!((todo(&project).as_str(), done(&project)), ("- [ ] Second\n", recorded));
    }

    #[test]
    fn keeps_every_todo_when_several_sessions_write_at_once() {
        const EACH: usize = 40;
        let text: String = (0..EACH).map(|at| format!("- [ ] Todo number {at} here\n")).collect();
        let project = project("together", &text);

        std::thread::scope(|scope| {
            for at in 0..EACH {
                let project = &project;
                scope.spawn(move || project.finish(&format!("Todo number {at} here")).unwrap());
                scope.spawn(move || project.add(&format!("Added {at}")).unwrap());
            }
        });

        let (left, moved) = (todo(&project), done(&project));
        for at in 0..EACH {
            assert_eq!(moved.matches(&format!("- [x] Todo number {at} here\n")).count(), 1);
            assert_eq!(left.matches(&format!("- [ ] Added {at}\n")).count(), 1);
        }
        assert_eq!((left.lines().count(), moved.matches("- [x] ").count()), (EACH, EACH));
    }

    #[test]
    fn lists_only_the_top_level_open_items_in_plain_text() {
        let text = "# Todo\n\n## Now\n\n- [x] Done one\n- [ ] **Sam**: the `recon` rows\n  - [ ] a nested step\n* [ ] Second\n";

        let listed: Vec<(usize, String)> = open_todos(text).into_iter().map(|todo| (todo.line, todo.description)).collect();

        assert_eq!(listed, [(6, "Sam".to_owned()), (8, "Second".to_owned())]);
    }

    #[test]
    fn shows_only_the_description_before_an_item_detail() {
        let items = [
            "**The bank's daily statement as a second check** (noted 2026-12-10: not yet). v0 compares",
            "Pass the director a provisional password: administrator login director@example.fr, and",
            "Replace the 15 s revision polling with Realtime.",
            "The client's answers on the rules (asked 01/12: twice). Then the prices",
            "Read the terms of https://filings.xbrl.org before any script touches it.",
        ];

        let descriptions: Vec<String> = items.iter().map(|item| description(item)).collect();

        assert_eq!(descriptions, [
            "The bank's daily statement as a second check",
            "Pass the director a provisional password",
            "Replace the 15 s revision polling with Realtime",
            "The client's answers on the rules (asked 01/12: twice)",
            "Read the terms of https://filings.xbrl.org before any script touches it",
        ]);
    }

    #[test]
    fn adds_a_todo_after_the_last_open_item_and_its_indented_lines() {
        let project = project("add", "# Todo\n\n- [ ] First\n  detail\n- [x] Done\n\n## Parked\n\nNotes\n");

        project.add("Second").unwrap();

        assert_eq!(todo(&project), "# Todo\n\n- [ ] First\n  detail\n- [ ] Second\n- [x] Done\n\n## Parked\n\nNotes\n");
    }

    #[test]
    fn starts_a_todo_file_titled_after_the_project_when_there_is_none() {
        let project = project("new", "");
        fs::remove_file(&project.file).unwrap();

        project.add("Fix the planning").unwrap();

        assert_eq!(todo(&project), "# ABC: todo\n\n- [ ] Fix the planning\n");
    }

    #[test]
    fn finds_a_lowercase_todo_file() {
        let project = project("case", "");
        fs::rename(&project.file, project.folder().join("todo.md")).unwrap();

        assert_eq!(named(project.folder(), FILE).file_name().unwrap(), "todo.md");
    }
}
