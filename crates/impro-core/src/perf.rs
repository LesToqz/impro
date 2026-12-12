//! CPU time and memory of the running process, for QA timing and the performance harnesses.
//!
//! Windows reports CPU time from `GetProcessTimes`/`GetThreadTimes`, which advance in whole
//! scheduler ticks (about 15.6 ms), so measure intervals that are long compared with a tick.
use std::time::Duration;

/// CPU time (user + kernel) used by every thread of this process so far.
pub fn process_cpu() -> Duration {
    imp::process_cpu()
}

/// CPU time (user + kernel) used by the calling thread so far.
pub fn thread_cpu() -> Duration {
    imp::thread_cpu()
}

/// Resident memory of this process in KiB (the working set on Windows), when known.
pub fn resident_kib() -> Option<u64> {
    imp::resident_kib()
}

/// Milliseconds as a float, the unit every harness prints.
pub fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[cfg(windows)]
mod imp {
    use std::time::Duration;
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{GetCurrentProcess, GetCurrentThread, GetProcessTimes, GetThreadTimes},
        },
    };

    fn hundred_ns(time: &FILETIME) -> u64 {
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
    }
    const ZERO: FILETIME = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };

    pub fn process_cpu() -> Duration {
        let (mut created, mut exited, mut kernel, mut user) = (ZERO, ZERO, ZERO, ZERO);
        // SAFETY: the pseudo handle of the current process is always valid; the out
        // pointers reference live locals.
        let ok = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        };
        if ok == 0 {
            return Duration::ZERO;
        }
        Duration::from_nanos((hundred_ns(&kernel) + hundred_ns(&user)) * 100)
    }

    pub fn thread_cpu() -> Duration {
        let (mut created, mut exited, mut kernel, mut user) = (ZERO, ZERO, ZERO, ZERO);
        // SAFETY: as above, with the pseudo handle of the calling thread.
        let ok = unsafe {
            GetThreadTimes(
                GetCurrentThread(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        };
        if ok == 0 {
            return Duration::ZERO;
        }
        Duration::from_nanos((hundred_ns(&kernel) + hundred_ns(&user)) * 100)
    }

    pub fn resident_kib() -> Option<u64> {
        // SAFETY: a zeroed counters struct with its size set is what the call expects.
        unsafe {
            let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            (K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) != 0)
                .then_some(counters.WorkingSetSize as u64 / 1024)
        }
    }
}

#[cfg(unix)]
mod imp {
    use std::time::Duration;

    fn clock(id: libc::clockid_t) -> Duration {
        let mut value = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `value` is a valid out pointer; both clocks exist on every supported Unix.
        if unsafe { libc::clock_gettime(id, &mut value) } != 0 {
            return Duration::ZERO;
        }
        Duration::new(value.tv_sec as u64, value.tv_nsec as u32)
    }

    pub fn process_cpu() -> Duration {
        clock(libc::CLOCK_PROCESS_CPUTIME_ID)
    }

    pub fn thread_cpu() -> Duration {
        clock(libc::CLOCK_THREAD_CPUTIME_ID)
    }

    pub fn resident_kib() -> Option<u64> {
        std::fs::read_to_string("/proc/self/status")
            .ok()?
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_time_advances_with_work() {
        let (process, thread) = (process_cpu(), thread_cpu());
        let started = std::time::Instant::now();
        let mut x = 0u64;
        // Spin well past one Windows scheduler tick so the coarse counters move.
        while started.elapsed() < Duration::from_millis(80) {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
        }
        std::hint::black_box(x);
        assert!(process_cpu() > process);
        assert!(thread_cpu() > thread);
        assert!(process_cpu() >= thread_cpu());
    }

    #[test]
    fn resident_memory_is_reported_where_supported() {
        if cfg!(any(windows, target_os = "linux")) {
            assert!(resident_kib().is_some_and(|kib| kib > 0));
        }
    }
}
