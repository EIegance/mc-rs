"""Slice Q19: which threads of a running client use the CPU (Windows). Run it while perf_bench.py plays a path.

    python -I tools/scripts/perf_threads.py PROCESS_NAME [START_S] [SECONDS]

Waits for the process (e.g. `mc-client` or `javaw`/`java`), sleeps START_S seconds, samples every thread's processor time, sleeps SECONDS, samples
again and prints the threads by CPU use over the window (ms of CPU per second of wall clock).
"""
import subprocess
import sys
import time

PS = "Get-Process -Name {name} -ErrorAction SilentlyContinue | Select-Object -First 1 | ForEach-Object {{ $_.Id; $_.Threads | ForEach-Object {{ '{{0}} {{1}}' -f $_.Id, $_.TotalProcessorTime.TotalMilliseconds }} }}"


def sample(name):
    out = subprocess.run(["powershell", "-NoProfile", "-Command", PS.format(name=name)], capture_output=True, text=True).stdout.split("\n")
    out = [l.strip() for l in out if l.strip()]
    if not out:
        return None, {}
    pid = out[0]
    return pid, {int(a): float(b.replace(",", ".")) for a, b in (l.split() for l in out[1:])}


def thread_name(tid):
    """The thread's description (Rust's `thread::Builder::name`, Java's thread names are not set), or ''."""
    import ctypes
    from ctypes import wintypes
    k = ctypes.WinDLL("kernel32", use_last_error=True)
    k.OpenThread.restype = wintypes.HANDLE
    h = k.OpenThread(0x0800, False, tid)  # THREAD_QUERY_LIMITED_INFORMATION
    if not h:
        return ""
    name = ctypes.c_wchar_p()
    try:
        if k.GetThreadDescription(h, ctypes.byref(name)) == 0 and name.value:
            return name.value
        return ""
    finally:
        k.CloseHandle(h)


def main():
    name = sys.argv[1]
    start = float(sys.argv[2]) if len(sys.argv) > 2 else 40.0
    secs = float(sys.argv[3]) if len(sys.argv) > 3 else 10.0
    pid = None
    while pid is None:
        pid, _ = sample(name)
        time.sleep(0.5)
    time.sleep(start)
    t0 = time.time()
    _, a = sample(name)
    time.sleep(secs)
    _, b = sample(name)
    dt = time.time() - t0
    rows = sorted(((b[t] - a.get(t, 0.0)) / dt, t) for t in b)
    total = sum(r[0] for r in rows)
    print(f"process {name} pid {pid}: {total:.0f} ms CPU per second over {dt:.1f} s, {len(b)} threads")
    for cpu, t in rows[::-1][:12]:
        print(f"  thread {t:6}: {cpu:7.1f} ms/s  {thread_name(t)}")


main()
