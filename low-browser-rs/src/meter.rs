//! Windows process-tree telemetry. Active while monitoring or enforcing a budget.
use crate::model::AppEvent;
use std::{
    collections::{HashMap, HashSet},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE},
    System::{Diagnostics::ToolHelp::*, ProcessStatus::*, Threading::*},
};

struct Owned(HANDLE);
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns one handle returned by a successful Win32 call.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[derive(Default)]
struct ProcessTree {
    edges: Vec<(u32, u32)>,
    ids: HashSet<u32>,
}
impl ProcessTree {
    fn collect(&mut self, root: u32) {
        self.ids.clear();
        self.ids.insert(root);
        loop {
            let n = self.ids.len();
            for &(parent, pid) in &self.edges {
                if self.ids.contains(&parent) {
                    self.ids.insert(pid);
                }
            }
            if self.ids.len() == n {
                return;
            }
        }
    }
}
fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}
#[derive(Default)]
struct Sample {
    cpu: HashMap<(u32, u64), u64>,
    bytes: u64,
    count: usize,
    partial: bool,
}
fn sample(tree: &mut ProcessTree) -> Option<Sample> {
    // SAFETY: all pointers below are bounded local output buffers with the
    // sizes required by ToolHelp and PSAPI. Handles never escape this thread.
    unsafe {
        let snap = Owned(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?);
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        Process32FirstW(snap.0, &mut entry).ok()?;
        tree.edges.clear();
        loop {
            tree.edges
                .push((entry.th32ParentProcessID, entry.th32ProcessID));
            if Process32NextW(snap.0, &mut entry).is_err() {
                break;
            }
        }
        tree.collect(std::process::id());
        let mut result = Sample {
            count: tree.ids.len(),
            cpu: HashMap::with_capacity(tree.ids.len()),
            ..Default::default()
        };
        for &pid in &tree.ids {
            let Ok(handle) = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
                false,
                pid,
            ) else {
                result.partial = true;
                continue;
            };
            let proc = Owned(handle);
            let mut mem = PROCESS_MEMORY_COUNTERS_EX::default();
            let size = std::mem::size_of_val(&mem) as u32;
            mem.cb = size;
            if GetProcessMemoryInfo(proc.0, std::ptr::from_mut(&mut mem).cast(), size).is_ok() {
                result.bytes += mem.PrivateUsage as u64;
            } else {
                result.partial = true;
            }
            let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
            if GetProcessTimes(proc.0, &mut start, &mut end, &mut kernel, &mut user).is_ok() {
                result
                    .cpu
                    .insert((pid, ticks(start)), ticks(kernel) + ticks(user));
            } else {
                result.partial = true;
            }
        }
        Some(result)
    }
}
fn usage(a: &Sample, b: &Sample, elapsed: f64, cores: u32) -> Option<f64> {
    if elapsed <= 0. || cores == 0 || b.cpu.is_empty() {
        return None;
    }
    let mut delta = 0;
    for (id, time) in &b.cpu {
        delta += time.checked_sub(*a.cpu.get(id)?)?;
    }
    Some((delta as f64 / 100_000. / elapsed / f64::from(cores)).min(100.))
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct Reading {
    pub cpu: Option<f64>,
    pub mib: f64,
    pub count: usize,
    pub partial: bool,
}
impl Reading {
    fn from(current: &Sample, cpu: Option<f64>) -> Self {
        Self {
            cpu,
            mib: current.bytes as f64 / 1048576.,
            count: current.count,
            partial: current.partial,
        }
    }
}
pub fn start(proxy: Arc<dyn Fn(AppEvent) + Send + Sync>, epoch: u64) -> mpsc::Sender<()> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("low-meter".into())
        .spawn(move || {
            let mut tree = ProcessTree::default();
            let mut previous: Option<(Instant, Sample)> = None;
            // SAFETY: ALL_PROCESSOR_GROUPS is the documented aggregate selector.
            let cores = unsafe { GetActiveProcessorCount(0xffff) };
            loop {
                let now = Instant::now();
                let message = if let Some(current) = sample(&mut tree) {
                    let cpu = previous.as_ref().and_then(|(at, p)| {
                        usage(p, &current, now.duration_since(*at).as_secs_f64(), cores)
                    });
                    let msg = Some(Reading::from(&current, cpu));
                    previous = Some((now, current));
                    msg
                } else {
                    previous = None;
                    None
                };
                proxy(AppEvent::Meter(epoch, message));
                if !matches!(
                    rx.recv_timeout(Duration::from_secs(1)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    break;
                }
            }
        });
    tx
}
#[cfg(test)]
pub(crate) fn benchmark() -> (f64, u128, u128) {
    let mut tree = ProcessTree::default();
    let mut times = Vec::with_capacity(30);
    let mut mib = 0.;
    for _ in 0..30 {
        let start = Instant::now();
        let data = sample(&mut tree).unwrap();
        times.push(start.elapsed().as_micros());
        mib = Reading::from(&data, None).mib;
    }
    times.sort_unstable();
    (mib, times[14], times[28])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_each_descendant_once() {
        let mut tree = ProcessTree {
            edges: vec![(3, 4), (1, 3), (1, 5), (5, 3), (9, 2)],
            ..Default::default()
        };
        tree.collect(1);
        assert_eq!(tree.ids, HashSet::from([1, 3, 4, 5]));
        tree.collect(9);
        assert_eq!(tree.ids, HashSet::from([9, 2]));
    }
    #[test]
    fn cpu_normalizes_and_rejects_recycled_pid() {
        let mut a = Sample::default();
        a.cpu.insert((1, 10), 100);
        let mut b = Sample::default();
        b.cpu.insert((1, 10), 10_000_100);
        assert_eq!(usage(&a, &b, 2., 4), Some(12.5));
        b.cpu.insert((1, 11), 500);
        assert_eq!(usage(&a, &b, 2., 4), None);
    }
    #[test]
    fn measures_current_process() {
        let s = sample(&mut ProcessTree::default()).unwrap();
        assert!(s.bytes > 0 && s.cpu.keys().any(|k| k.0 == std::process::id()));
    }
}
