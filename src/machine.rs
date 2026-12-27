//! The computer Melete runs on, as far as its limits go by it: how many cores and how much
//! memory it may use. Read from the system; nothing is stored or sent.

/// What the computer has, or the share of it Melete's container may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Machine {
    /// Processor cores.
    pub cores: usize,
    /// Memory in bytes; None when it can't be read.
    pub memory: Option<u64>,
}

/// Looks at the computer now.
pub fn here() -> Machine {
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    Machine {
        // Counts a container's processor limit too.
        cores: std::thread::available_parallelism().map_or(1, usize::from),
        memory: memory(&read("/proc/meminfo"), &read("/sys/fs/cgroup/memory.max")),
    }
}

/// The memory `/proc/meminfo` gives, or the container's limit (`memory.max`: bytes, or "max"
/// for none) when that's less.
fn memory(meminfo: &str, limit: &str) -> Option<u64> {
    let total = meminfo.lines().find_map(|line| {
        let kib = line.strip_prefix("MemTotal:")?.trim().strip_suffix("kB")?;
        kib.trim().parse::<u64>().ok()?.checked_mul(1024)
    });
    let limit = limit.trim().parse::<u64>().ok();
    total.into_iter().chain(limit).min()
}

/// How many videos a computer with `cores` converts on its processor at once when nobody chose
/// a number: half as many as it has cores, at least one and at most `at_most`. A 1080p film
/// takes about 0.6 of a fast desktop core to keep up with, so around two cores of an old or
/// low-power computer, and one conversion too many makes every one of them stop and start.
pub fn conversions(cores: usize, at_most: usize) -> usize {
    (cores / 2).clamp(1, at_most.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_computers_convert_fewer_at_once() {
        for (cores, at_once) in [(0, 1), (1, 1), (2, 1), (4, 2), (6, 3), (8, 4), (32, 4)] {
            assert_eq!(conversions(cores, 4), at_once, "{cores} cores");
        }
        assert_eq!(conversions(4, 0), 1);
    }

    #[test]
    fn memory_is_the_computers_or_the_containers_limit() {
        let meminfo = "MemTotal:        8000000 kB\nMemFree:          500000 kB\n";
        let all = Some(8_000_000 * 1024);
        assert_eq!(memory(meminfo, "max\n"), all);
        assert_eq!(memory(meminfo, ""), all);
        assert_eq!(memory(meminfo, "2147483648\n"), Some(2_147_483_648));
        // A limit above what there is limits nothing.
        assert_eq!(memory(meminfo, "99999999999999"), all);
        assert_eq!(memory("", ""), None);
        assert_eq!(memory("MemTotal: lots", "max"), None);
    }

    #[test]
    fn this_computer_can_be_read() {
        let machine = here();
        assert!(machine.cores >= 1);
        assert!(machine.memory.is_some_and(|m| m > 1 << 20));
    }
}
