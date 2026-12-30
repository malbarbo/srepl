//! The memory of the process, which each system says in a way of its own.

use std::error::Error;

/// The memory of the process, in KiB.
#[cfg(target_os = "linux")]
pub fn resident() -> Result<usize, Box<dyn Error>> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"));
    let kib = line.and_then(|l| l.split_whitespace().next());
    Ok(kib.ok_or("no VmRSS")?.parse()?)
}

/// The memory of the process, in KiB.
#[cfg(target_os = "macos")]
pub fn resident() -> Result<usize, Box<dyn Error>> {
    let pid = std::process::id().to_string();
    let mut ps = std::process::Command::new("ps");
    let output = ps.args(["-o", "rss=", "-p", &pid]).output()?;
    Ok(String::from_utf8(output.stdout)?.trim().parse()?)
}

/// The memory of the process, in KiB.
#[cfg(windows)]
pub fn resident() -> Result<usize, Box<dyn Error>> {
    let mut list = std::process::Command::new("tasklist");
    let output = list.args(["/FO", "CSV", "/NH"]).output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    // "toy.exe","32","Console","1","18,452 K", where the comma is of the country.
    let pid = std::process::id().to_string();
    let mut lines = text.lines().map(|line| line.split("\",\""));
    let mut line = lines.find(|line| line.clone().nth(1) == Some(&pid));
    let memory = line.as_mut().and_then(|line| line.nth(4));
    let digits = memory.ok_or("the process is not in the list")?.chars();
    let digits: String = digits.filter(char::is_ascii_digit).collect();
    Ok(digits.parse()?)
}
