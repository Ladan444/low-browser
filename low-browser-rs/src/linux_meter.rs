//! Read-only Linux process-tree telemetry. RSS is an approximate summed resident
//! footprint (shared mappings can be counted more than once), not a hard cap.
//! Processes moved outside the visible descendant tree cannot be attributed.
use crate::model::AppEvent;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct Reading {
    pub cpu: Option<f64>,
    pub mib: f64,
    pub count: usize,
    pub partial: bool,
}
#[derive(Clone, Copy)]
struct Stat {
    parent: u32,
    start: u64,
    ticks: u64,
    pages: u64,
}
fn parse_stat(raw: &str) -> Option<Stat> {
    let tail = raw.rsplit_once(')')?.1;
    let f: Vec<_> = tail.split_whitespace().collect();
    let user: u64 = f.get(11)?.parse().ok()?;
    let system: u64 = f.get(12)?.parse().ok()?;
    Some(Stat {
        parent: f.get(1)?.parse().ok()?,
        start: f.get(19)?.parse().ok()?,
        ticks: user.checked_add(system)?,
        pages: f.get(21)?.parse().ok()?,
    })
}
fn stat(root: &Path, pid: u32) -> Option<Stat> {
    parse_stat(&fs::read_to_string(root.join(pid.to_string()).join("stat")).ok()?)
}
#[derive(Default)]
struct Sample {
    cpu: HashMap<(u32, u64), u64>,
    pages: u64,
    partial: bool,
}
fn descendants(
    root: &Path,
    pid: u32,
    seen: &mut HashSet<u32>,
    out: &mut Sample,
    first: Stat,
    depth: u8,
) {
    if depth >= 64 || seen.len() >= 4096 || !seen.insert(pid) {
        out.partial = true;
        return;
    }
    out.pages = match out.pages.checked_add(first.pages) {
        Some(n) => n,
        None => {
            out.partial = true;
            out.pages
        }
    };
    out.cpu.insert((pid, first.start), first.ticks);
    let tasks = root.join(pid.to_string()).join("task");
    let Ok(tasks) = fs::read_dir(tasks) else {
        out.partial = true;
        return;
    };
    let mut children = HashSet::new();
    for (i, entry) in tasks.enumerate() {
        if i >= 4096 {
            out.partial = true;
            break;
        }
        match entry
            .ok()
            .and_then(|e| fs::read_to_string(e.path().join("children")).ok())
        {
            Some(raw) => {
                for child in raw.split_whitespace() {
                    match child.parse::<u32>() {
                        Ok(c) => {
                            children.insert(c);
                        }
                        Err(_) => out.partial = true,
                    }
                }
            }
            None => out.partial = true,
        }
    }
    for child in children {
        match stat(root, child) {
            Some(s) if s.parent == pid => descendants(root, child, seen, out, s, depth + 1),
            _ => out.partial = true,
        }
    }
    if stat(root, pid).is_none_or(|now| now.start != first.start) {
        out.partial = true;
    }
}
// Some kernels or containers lack the optional per-thread "children"
// proc entry. Fall back to the PPID/starttime numeric metadata in stat.
// Never retain a process name, command line, environment or file contents
// from other processes; only selected descendants contribute to telemetry.
fn sample_by_ppid(root: &Path, pid: u32) -> Option<Sample> {
    let mut table = HashMap::<u32, Stat>::new();
    let mut partial = false;
    for entry in fs::read_dir(root).ok()? {
        let Ok(entry) = entry else {
            partial = true;
            continue;
        };
        let Ok(id) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if table.len() >= 32768 {
            partial = true;
            break;
        }
        match fs::read_to_string(entry.path().join("stat")) {
            Ok(raw) => match parse_stat(&raw) {
                Some(s) => {
                    table.insert(id, s);
                }
                None => partial = true,
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => partial = true,
        }
    }
    let initial = *table.get(&pid)?;
    let mut selected = HashSet::from([pid]);
    let mut stabilized = false;
    for _ in 0..64 {
        let old = selected.len();
        for (&candidate, s) in &table {
            if selected.contains(&s.parent) {
                selected.insert(candidate);
            }
        }
        if selected.len() == old {
            stabilized = true;
            break;
        }
        if selected.len() > 4096 {
            partial = true;
            break;
        }
    }
    let mut result = Sample {
        partial: partial || !stabilized,
        ..Default::default()
    };
    for id in selected {
        let expected = table.get(&id)?;
        // Validate that a reused numeric PID did not become an unrelated process.
        if stat(root, id)
            .is_none_or(|now| now.start != expected.start || now.parent != expected.parent)
        {
            result.partial = true;
            continue;
        }
        result.pages = result.pages.checked_add(expected.pages)?;
        result.cpu.insert((id, expected.start), expected.ticks);
    }
    if stat(root, pid).is_none_or(|s| s.start != initial.start) {
        return None;
    }
    Some(result)
}
fn sample(root: &Path, pid: u32) -> Option<Sample> {
    let mut s = Sample::default();
    descendants(root, pid, &mut HashSet::new(), &mut s, stat(root, pid)?, 0);
    if s.partial {
        sample_by_ppid(root, pid).or(Some(s))
    } else {
        Some(s)
    }
}
fn cpu(prev: &Sample, next: &Sample, elapsed: f64, hz: f64, cores: f64) -> Option<f64> {
    if prev.partial
        || next.partial
        || prev.cpu.len() != next.cpu.len()
        || elapsed <= 0.
        || hz <= 0.
        || cores <= 0.
    {
        return None;
    }
    let mut delta = 0u64;
    for (id, new) in &next.cpu {
        delta = delta.checked_add(new.checked_sub(*prev.cpu.get(id)?)?)?;
    }
    let value = delta as f64 / hz / elapsed / cores * 100.;
    value.is_finite().then_some(value.max(0.))
}
pub fn start(proxy: Arc<dyn Fn(AppEvent) + Send + Sync>, epoch: u64) -> mpsc::Sender<()> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("low-linux-meter".into())
        .spawn(move || {
            let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
            let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
            let cores = std::thread::available_parallelism()
                .ok()
                .map_or(0., |c| c.get() as f64);
            let root = PathBuf::from("/proc");
            let pid = std::process::id();
            let mut previous: Option<(Instant, Sample)> = None;
            loop {
                let at = Instant::now();
                let reading = if page_size <= 0 || hz <= 0 {
                    None
                } else if let Some(s) = sample(&root, pid) {
                    let usage = previous.as_ref().and_then(|(old, p)| {
                        cpu(
                            p,
                            &s,
                            at.duration_since(*old).as_secs_f64(),
                            hz as f64,
                            cores,
                        )
                    });
                    let reading = Reading {
                        cpu: usage,
                        mib: s.pages as f64 * page_size as f64 / 1048576.,
                        count: s.cpu.len(),
                        partial: s.partial,
                    };
                    previous = Some((at, s));
                    Some(reading)
                } else {
                    previous = None;
                    None
                };
                proxy(AppEvent::LinuxMeter(epoch, reading));
                if !matches!(
                    rx.recv_timeout(Duration::from_secs(2)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    break;
                }
            }
        });
    tx
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stat_parser_handles_spaces_and_parens() {
        let mut fields = vec!["0"; 22];
        fields[0] = "S";
        fields[1] = "42";
        fields[11] = "6";
        fields[12] = "4";
        fields[19] = "999";
        fields[21] = "3";
        let line = format!("123 (weird ) title) {}", fields.join(" "));
        let s = parse_stat(&line).unwrap();
        assert_eq!((s.parent, s.start, s.ticks, s.pages), (42, 999, 10, 3));
    }
    #[test]
    fn current_process_has_rss() {
        let s = sample(Path::new("/proc"), std::process::id()).unwrap();
        assert!(s.cpu.keys().any(|(pid, _)| *pid == std::process::id()));
        assert!(s.pages > 0);
    }
    #[test]
    fn actual_owned_child_is_in_tree() {
        let mut child = std::process::Command::new("sleep")
            .arg("1")
            .spawn()
            .unwrap();
        let pid = child.id();
        let sample = sample(Path::new("/proc"), std::process::id()).unwrap();
        let found = sample.cpu.keys().any(|(id, _)| *id == pid);
        assert!(child.wait().unwrap().success());
        assert!(found, "owned child not included");
    }
    #[test]
    fn reject_pid_reuse_unknown_and_partial() {
        let mut a = Sample::default();
        a.cpu.insert((1, 10), 100);
        let mut b = Sample::default();
        b.cpu.insert((1, 10), 150);
        assert_eq!(cpu(&a, &b, 1., 100., 1.), Some(50.));
        b.cpu.clear();
        b.cpu.insert((1, 20), 150);
        assert!(cpu(&a, &b, 1., 100., 1.).is_none());
        b.partial = true;
        assert!(cpu(&a, &b, 1., 100., 1.).is_none());
    }
}
