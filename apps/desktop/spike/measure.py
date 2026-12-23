#!/usr/bin/env python3
"""Run each spike, sample its memory and CPU in three phases, print a table.

Phases, in seconds from start:
  idle    tray only, window never opened. Sampled at 70 s; CPU over 10..70 s.
  open    window open from 75 s. Sampled at 90 s.
  closed  window closed at 95 s. Sampled at 115 s; CPU over 100..115 s.

Memory is what the system's own task list shows a person:
  macOS    physical footprint (Activity Monitor, "Memory")
  Windows  private working set (Task Manager, "Memory")
  Linux    proportional set size
A spike that uses a second process for its window has both counted.
"""

import base64
import json
import os
import platform
import re
import subprocess
import sys
import threading
import time

SYSTEM = platform.system()


def run(cmd):
    return subprocess.run(cmd, capture_output=True, text=True, timeout=60).stdout


def memory_mb(pid):
    try:
        if SYSTEM == "Darwin":
            m = re.search(r"Footprint:\s*([\d.]+)\s*(KB|MB|GB)", run(["footprint", str(pid)]))
            if not m:
                return None
            return float(m[1]) * {"KB": 1 / 1024, "MB": 1, "GB": 1024}[m[2]]
        if SYSTEM == "Windows":
            out = run([
                "powershell", "-NoProfile", "-Command",
                "(Get-CimInstance Win32_PerfRawData_PerfProc_Process "
                f"-Filter 'IDProcess={pid}').WorkingSetPrivate",
            ]).strip()
            return int(out) / 1048576 if out else None
        with open(f"/proc/{pid}/smaps_rollup") as f:
            return int(re.search(r"^Pss:\s+(\d+)", f.read(), re.M)[1]) / 1024
    except (OSError, ValueError, TypeError):
        return None


def cpu_seconds(pid):
    try:
        if SYSTEM == "Darwin":
            out = run(["ps", "-o", "time=", "-p", str(pid)]).strip()
            total = 0.0
            for part in out.split(":"):
                total = total * 60 + float(part)
            return total
        if SYSTEM == "Windows":
            out = run([
                "powershell", "-NoProfile", "-Command",
                f"(Get-Process -Id {pid}).TotalProcessorTime.TotalMilliseconds",
            ]).strip()
            return float(out.replace(",", ".")) / 1000
        with open(f"/proc/{pid}/stat") as f:
            fields = f.read().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
    except (OSError, ValueError, IndexError):
        return None


def windows_extra(pid):
    """Total working set and private bytes, beside the private working set."""
    out = run([
        "powershell", "-NoProfile", "-Command",
        f"$p=Get-Process -Id {pid}; '{{0}} {{1}}' -f $p.WorkingSet64,$p.PrivateMemorySize64",
    ]).split()
    return [round(int(v) / 1048576, 1) for v in out] if len(out) == 2 else None


def show(path):
    """Put a small copy of a screenshot in the log, where a session can read it."""
    small = path + ".small.jpg"
    try:
        if SYSTEM == "Darwin":
            subprocess.run(
                ["sips", "-Z", "700", "-s", "formatOptions", "40", path, "--out", small],
                capture_output=True, timeout=60,
            )
        else:
            script = (
                "Add-Type -AssemblyName System.Drawing;"
                f"$a=[System.Drawing.Image]::FromFile((Resolve-Path '{path}'));"
                "$h=[int]($a.Height*700/$a.Width);"
                "$b=New-Object System.Drawing.Bitmap $a,700,$h;"
                f"$b.Save((Join-Path (Get-Location) '{small}'),[System.Drawing.Imaging.ImageFormat]::Jpeg)"
            )
            subprocess.run(["powershell", "-NoProfile", "-Command", script], timeout=60)
        with open(small, "rb") as f:
            data = base64.b64encode(f.read()).decode()
        name = os.path.basename(path)
        for i in range(0, len(data), 4000):
            print(f"SHOT {name} {data[i:i + 4000]}")
        sys.stdout.flush()
    except (OSError, subprocess.TimeoutExpired) as e:
        print(f"no screenshot in log: {e}")


def screenshot(path):
    try:
        if SYSTEM == "Darwin":
            subprocess.run(["screencapture", "-x", "-t", "jpg", path], timeout=60)
        elif SYSTEM == "Windows":
            script = (
                "Add-Type -AssemblyName System.Windows.Forms,System.Drawing;"
                "$b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds;"
                "$i=New-Object System.Drawing.Bitmap $b.Width,$b.Height;"
                "$g=[System.Drawing.Graphics]::FromImage($i);"
                "$g.CopyFromScreen($b.Location,[System.Drawing.Point]::Empty,$b.Size);"
                f"$i.Save('{path}',[System.Drawing.Imaging.ImageFormat]::Jpeg)"
            )
            subprocess.run(["powershell", "-NoProfile", "-Command", script], timeout=60)
    except (OSError, subprocess.TimeoutExpired) as e:
        print(f"no screenshot: {e}")


def one(name, binary, shots):
    env = dict(os.environ, SPIKE_OPEN_AT="75", SPIKE_CLOSE_AT="95", SPIKE_NO_BROWSER="1")
    start = time.monotonic()
    proc = subprocess.Popen(
        [binary], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        errors="replace",
    )
    lines = []

    def read():
        for line in proc.stdout:
            lines.append((round(time.monotonic() - start, 1), line.rstrip()))

    reader = threading.Thread(target=read, daemon=True)
    reader.start()

    def until(t):
        time.sleep(max(0, start + t - time.monotonic()))

    def pids():
        found = [proc.pid]
        for _, line in list(lines):
            m = re.search(r"window process (\d+)", line)
            if m:
                found.append(int(m[1]))
        return found

    def total(f):
        values = [v for v in (f(p) for p in pids()) if v is not None]
        return sum(values) if values else None

    r = {}
    until(10)
    cpu0 = cpu_seconds(proc.pid)
    until(70)
    cpu1 = cpu_seconds(proc.pid)
    r["idle_mb"] = total(memory_mb)
    if SYSTEM == "Windows":
        r["idle_ws_private_mb"] = windows_extra(proc.pid)
    r["idle_cpu_ms_per_min"] = None if cpu0 is None or cpu1 is None else (cpu1 - cpu0) * 1000
    until(90)
    r["open_mb"] = total(memory_mb)
    if SYSTEM == "Windows":
        r["open_ws_private_mb"] = [windows_extra(p) for p in pids()]
    if shots:
        path = os.path.join(shots, f"{name}.jpg").replace(os.sep, "/")
        screenshot(path)
        show(path)
    until(100)
    cpu0 = cpu_seconds(proc.pid)
    until(115)
    cpu1 = cpu_seconds(proc.pid)
    r["closed_mb"] = total(memory_mb)
    r["closed_cpu_ms_per_min"] = None if cpu0 is None or cpu1 is None else (cpu1 - cpu0) * 4000
    r["alive"] = proc.poll() is None
    proc.kill()
    proc.wait()
    reader.join(5)
    r["log"] = [f"{t}s {line}" for t, line in lines[:40]]
    return r


def main():
    out_dir, binaries = sys.argv[1], sys.argv[2:]
    os.makedirs(out_dir, exist_ok=True)
    results = {}
    lock = threading.Lock()

    for rep in (1, 2):
        for binary in binaries:
            name = os.path.basename(binary).removesuffix(".exe")
            r = one(name, binary, out_dir if rep == 1 else None)
            with lock:
                results.setdefault(name, []).append(r)
            print(f"RUN {name} {rep}: {json.dumps(r)}", flush=True)

    with open(os.path.join(out_dir, "results.json"), "w") as f:
        json.dump(results, f, indent=1)

    keys = ["idle_mb", "idle_cpu_ms_per_min", "open_mb", "closed_mb", "closed_cpu_ms_per_min"]
    print("TABLE | spike | " + " | ".join(keys) + " |")
    for name, runs in results.items():
        cells = []
        for k in keys:
            vals = [r[k] for r in runs if r[k] is not None]
            cells.append(" / ".join(f"{v:.1f}" for v in vals) or "not read")
        print(f"TABLE | {name} | " + " | ".join(cells) + " |")


if __name__ == "__main__":
    main()
