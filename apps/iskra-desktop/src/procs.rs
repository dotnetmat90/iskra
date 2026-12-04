//! What runs, for the top bar: CPU time and memory by process name, from Linux's /proc. Several
//! processes of one name (Chromium's) count as one, as in Windows' Task Manager.

use std::collections::HashMap;

/// A process name, its processes, and what they use.
#[derive(Debug, Clone, PartialEq)]
pub struct Proc {
    pub name: String,
    pub pids: Vec<u32>,
    /// % of the whole machine's CPU time since the last sample.
    pub cpu: u8,
    /// Resident memory, in MiB.
    pub mib: u64,
}

/// CPU ticks and resident KiB by pid, with the process name.
pub type Sample = HashMap<u32, (String, u64, u64)>;

#[cfg(not(target_os = "redox"))]
pub fn sample() -> Sample {
    let mut out = Sample::new();
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else { continue };
        // "pid (name) state ...": the name may hold spaces and brackets.
        let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else { continue };
        let name = stat[open + 1..close].to_string();
        let rest: Vec<&str> = stat[close + 1..].split_whitespace().collect();
        let tick = |i: usize| rest.get(i).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let ticks = tick(11) + tick(12); // utime, stime
        let status = std::fs::read_to_string(entry.path().join("status")).unwrap_or_default();
        let kib = status
            .lines()
            .find_map(|l| l.strip_prefix("VmRSS:"))
            .and_then(|v| v.split_whitespace().next()?.parse().ok())
            .unwrap_or(0);
        out.insert(pid, (name, ticks, kib));
    }
    out
}

#[cfg(target_os = "redox")]
pub fn sample() -> Sample {
    Sample::new()
}

/// The `n` names that used most CPU between `before` and `now` (then most memory), of
/// `machine_ticks` CPU ticks of all CPUs.
pub fn top(before: &Sample, now: &Sample, machine_ticks: u64, n: usize) -> Vec<Proc> {
    let mut by_name: HashMap<&str, (Vec<u32>, u64, u64)> = HashMap::new();
    for (pid, (name, ticks, kib)) in now {
        let used = before.get(pid).filter(|b| b.0 == *name).map_or(0, |b| ticks.saturating_sub(b.1));
        let e = by_name.entry(name).or_default();
        e.0.push(*pid);
        e.1 += used;
        e.2 += kib;
    }
    let mut list: Vec<Proc> = by_name
        .into_iter()
        .map(|(name, (mut pids, used, kib))| {
            pids.sort();
            let cpu = (used * 100 / machine_ticks.max(1)).min(100) as u8;
            Proc { name: name.to_string(), pids, cpu, mib: kib / 1024 }
        })
        .collect();
    list.sort_by(|a, b| b.cpu.cmp(&a.cpu).then(b.mib.cmp(&a.mib)).then(a.name.cmp(&b.name)));
    list.truncate(n);
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_by_name_and_ranks_by_cpu() {
        let s = |v: &[(u32, &str, u64, u64)]| -> Sample { v.iter().map(|&(p, n, t, k)| (p, (n.to_string(), t, k))).collect() };
        let before = s(&[(1, "chromium", 100, 0), (2, "chromium", 50, 0), (3, "foot", 10, 0), (9, "old", 500, 0)]);
        // Pid 4 is new (all of its time counts from 0 = none known); 9 ended; 3 is idle but big.
        let now = s(&[(1, "chromium", 130, 2048), (2, "chromium", 60, 1024), (3, "foot", 10, 409600), (4, "cc", 5, 10)]);
        let list = top(&before, &now, 100, 2);
        assert_eq!(list[0], Proc { name: "chromium".into(), pids: vec![1, 2], cpu: 40, mib: 3 });
        assert_eq!(list[1].name, "foot", "no CPU, so by memory: 400 MiB");
        assert_eq!(list.len(), 2);
    }
}
