//! What the Mac was doing when something went wrong, and the bounded logs it is written to.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::SystemTime;

const LOG_LIMIT: u64 = 1_000_000;
const TOP_PROCESSES: usize = 3;

/// The load average over the last minute.
pub fn load() -> f64 {
    let mut load = [0.0; 3];
    // SAFETY: getloadavg writes at most the three numbers it is given room for.
    unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    load[0]
}

/// The processes using the most CPU, as `rustc 99%`.
pub fn busiest() -> Vec<String> {
    let listed = Command::new("/bin/ps").args(["-Arco", "pcpu=,comm="]).stderr(Stdio::null()).output().map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default();
    listed.lines().take(TOP_PROCESSES).filter_map(|line| line.trim().split_once(' ')).map(|(cpu, name)| format!("{} {}%", name.trim(), cpu.parse::<f64>().unwrap_or_default() as i64)).collect()
}

/// The local time to the second, with dashes for colons so it names a file.
pub fn stamp() -> String {
    let seconds = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|elapsed| elapsed.as_secs() as libc::time_t).unwrap_or_default();
    // SAFETY: localtime_r fills the zeroed tm it is given from a valid time.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&seconds, &mut tm) };
    format!("{:04}-{:02}-{:02}T{:02}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// Adds `line` to the log at `path`, which starts over beside its previous file once it is large.
pub fn log(path: &Path, line: &str) {
    if fs::metadata(path).is_ok_and(|metadata| metadata.len() > LOG_LIMIT) {
        let _ = fs::rename(path, path.with_extension("log.1"));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}
