"""Slice Q19: in which DLL do the busy threads of a running client spend their time (Windows, x64; no symbols needed).

    python -I tools/scripts/perf_rips.py PROCESS_NAME [START_S] [SAMPLES]

Waits for the process, sleeps START_S, then for every thread that used CPU in a 1 s probe suspends it SAMPLES times (1 ms apart), reads its
instruction pointer and tallies the module that holds it. A thread inside nvoglv64.dll / nvwgf2umx.dll is the GL driver (inline or its worker).
"""
import ctypes
import subprocess
import sys
import time
from ctypes import wintypes

k32 = ctypes.WinDLL("kernel32", use_last_error=True)
psapi = ctypes.WinDLL("psapi", use_last_error=True)
k32.OpenThread.restype = wintypes.HANDLE
k32.OpenProcess.restype = wintypes.HANDLE
k32.SuspendThread.restype = wintypes.DWORD
k32.SuspendThread.argtypes = [wintypes.HANDLE]
k32.ResumeThread.argtypes = [wintypes.HANDLE]
k32.GetThreadContext.argtypes = [wintypes.HANDLE, ctypes.c_void_p]
k32.OpenThread.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
k32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
k32.CloseHandle.argtypes = [wintypes.HANDLE]
psapi.EnumProcessModules.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD, ctypes.POINTER(wintypes.DWORD)]
psapi.GetModuleFileNameExW.argtypes = [wintypes.HANDLE, wintypes.HMODULE, wintypes.LPWSTR, wintypes.DWORD]
psapi.GetModuleInformation.argtypes = [wintypes.HANDLE, wintypes.HMODULE, ctypes.c_void_p, wintypes.DWORD]
k32.ResumeThread.restype = wintypes.DWORD

THREAD_ALL = 0x0002 | 0x0008 | 0x0040  # suspend/resume, get context, query information
CONTEXT_CONTROL = 0x100001


class CONTEXT(ctypes.Structure):
    _fields_ = [("raw", ctypes.c_ubyte * 1232)]


def pid_of(name):
    out = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Process -Name {name} -ErrorAction SilentlyContinue | Select-Object -First 1).Id"],
                         capture_output=True, text=True).stdout.strip()
    return int(out) if out else None


def thread_ids(pid):
    out = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Process -Id {pid}).Threads | ForEach-Object {{ '{{0}} {{1}}' -f $_.Id, $_.TotalProcessorTime.TotalMilliseconds }}"],
                         capture_output=True, text=True).stdout.split("\n")
    return {int(a): float(b.replace(",", ".")) for a, b in (l.split() for l in out if l.strip())}


def modules(pid):
    h = k32.OpenProcess(0x0400 | 0x0010, False, pid)
    arr = (wintypes.HMODULE * 1024)()
    need = wintypes.DWORD()
    psapi.EnumProcessModules(h, ctypes.byref(arr), ctypes.sizeof(arr), ctypes.byref(need))
    mods = []
    for i in range(min(need.value // ctypes.sizeof(wintypes.HMODULE), 1024)):
        name = ctypes.create_unicode_buffer(260)
        psapi.GetModuleFileNameExW(h, arr[i], name, 260)
        info = (ctypes.c_uint64 * 3)()  # base, size, entry
        psapi.GetModuleInformation(h, arr[i], ctypes.byref(info), ctypes.sizeof(info))
        mods.append((info[0], info[0] + info[1], name.value.split("\\")[-1]))
    k32.CloseHandle(h)
    return mods


def main():
    name = sys.argv[1]
    start = float(sys.argv[2]) if len(sys.argv) > 2 else 40.0
    samples = int(sys.argv[3]) if len(sys.argv) > 3 else 300
    pid = None
    while pid is None:
        pid = pid_of(name)
        time.sleep(0.5)
    time.sleep(start)
    a = thread_ids(pid)
    time.sleep(1.0)
    b = thread_ids(pid)
    busy = [t for t in b if b[t] - a.get(t, 0.0) > 100]
    mods = modules(pid)
    for t in busy:
        h = k32.OpenThread(THREAD_ALL, False, t)
        if not h:
            print(f"thread {t}: cannot open")
            continue
        tally = {}
        ctx = CONTEXT()
        buf = ctypes.create_string_buffer(1232 + 16)
        addr = (ctypes.addressof(buf) + 15) & ~15
        for _ in range(samples):
            k32.SuspendThread(h)
            ctypes.memset(addr, 0, 1232)
            ctypes.c_uint32.from_address(addr + 0x30).value = CONTEXT_CONTROL  # ContextFlags
            ok = k32.GetThreadContext(h, ctypes.c_void_p(addr))
            rip = ctypes.c_uint64.from_address(addr + 0xF8).value if ok else 0
            k32.ResumeThread(h)
            m = next((n for lo, hi, n in mods if lo <= rip < hi), "?" if rip else "-")
            tally[m] = tally.get(m, 0) + 1
            time.sleep(0.001)
        k32.CloseHandle(h)
        top = sorted(tally.items(), key=lambda kv: -kv[1])[:5]
        print(f"thread {t}: {b[t] - a.get(t, 0.0):.0f} ms/s; " + ", ".join(f"{n} {100 * c / samples:.0f}%" for n, c in top))


main()
