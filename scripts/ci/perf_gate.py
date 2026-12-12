#!/usr/bin/env python3
"""Performance budget gate for release builds of impro.

    xvfb-run -a dbus-run-session -- scripts/ci/perf_gate.py \
        --bin-dir DIR --budgets scripts/ci/perf-budgets.json --output perf.json \
        [--summary summary.md] [--budget-scale F]

On Windows (no display wrapper; GTK's DLLs on PATH or given with --gtk-bin):

    python scripts/ci/perf_gate.py --bin-dir target/release \
        --budgets scripts/ci/perf-budgets.json --output perf.json \
        [--gtk-bin C:/msys64/ucrt64/bin] [--project DIR] [--groups startup,idle]

DIR holds `impro` and `examples/{startup_floor,window_qa,graph_bench}` (the
layout of the CI `release-bin` artifact; execute bits are restored here if
missing). The caller provides the display and the session bus. The gate only
catches gross regressions: shared runners vary 1.5-3x, so budgets are loose and
the startup check also uses the ratio to an empty GTK window, which does not
depend on machine speed.

Metric groups: startup (impro and empty-window first paint), frames
(keyboard-to-paint and the graph draw benchmark), idle (CPU ticks over ten
seconds) and size (release binary). A group whose metric breaches its `fail`
budget is measured once more; only a second breach fails the gate.

On Windows DIR holds `impro.exe` and `examples/{startup_floor,perf_qa}.exe`
and the budgets come from the file's `windows` section. Groups there: startup
(first paint, its process CPU and the overhead over the empty window), editor
and terminal (`perf_qa` runs: CPU per tab switch or key, main-loop stalls,
terminal flood time), idle (time until background CPU settles, CPU of GIO's
`pool-0` thread, CPU over ten seconds forty seconds after start) and size.
Nothing sends OS-level input: `perf_qa` synthesises GDK events in-process.

Exit status: 0 pass (warnings allowed), 1 budget failure, 2 harness error.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time

STARTUP_RUNS = 10
IDLE_SETTLE_S = 3
IDLE_WINDOW_S = 10
RUN_TIMEOUT_S = 60
WINDOWS = sys.platform == 'win32'
EXE = '.exe' if WINDOWS else ''
# Windows: watch background CPU this long before the idle window, and call the
# process settled once no later one-second window exceeds this share of a core.
SETTLE_OBSERVE_S = 40
SETTLE_SHARE = 0.08
PERF_QA_TIMEOUT_S = 900


class HarnessError(Exception):
    """The measurement itself broke (missing binary, unparseable output)."""


def run_logged(command, env, label, timeout=RUN_TIMEOUT_S):
    try:
        process = subprocess.run(command, env=env, capture_output=True, text=True,
                                 timeout=timeout, check=False)
    except subprocess.TimeoutExpired as error:
        raise HarnessError(f'{label}: timed out after {timeout}s') from error
    except OSError as error:
        raise HarnessError(f'{label}: cannot start {command[0]}: {error}') from error
    if process.returncode != 0:
        tail = (process.stdout + process.stderr)[-1500:]
        raise HarnessError(f'{label}: exit status {process.returncode}\n{tail}')
    return process.stdout, process.stderr


def percentile(values, fraction):
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, int(round((len(ordered) - 1) * fraction)))]


if WINDOWS:
    import ctypes
    from ctypes import wintypes

    _KERNEL32 = ctypes.WinDLL('kernel32', use_last_error=True)
    _KERNEL32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
    _KERNEL32.OpenThread.restype = wintypes.HANDLE
    _KERNEL32.GetThreadDescription.argtypes = [wintypes.HANDLE,
                                               ctypes.POINTER(ctypes.c_wchar_p)]
    _KERNEL32.LocalFree.argtypes = [ctypes.c_void_p]
    _KERNEL32.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.c_void_p] * 4
    _KERNEL32.GetThreadTimes.argtypes = [wintypes.HANDLE] + [ctypes.c_void_p] * 4

    class _ThreadEntry(ctypes.Structure):
        _fields_ = [('dwSize', wintypes.DWORD), ('cntUsage', wintypes.DWORD),
                    ('th32ThreadID', wintypes.DWORD), ('th32OwnerProcessID', wintypes.DWORD),
                    ('tpBasePri', wintypes.LONG), ('tpDeltaPri', wintypes.LONG),
                    ('dwFlags', wintypes.DWORD)]

    def _cpu_seconds(query, handle):
        times = [wintypes.FILETIME() for _ in range(4)]
        if not query(handle, *(ctypes.byref(t) for t in times)):
            raise HarnessError(f'CPU times unavailable: error {ctypes.get_last_error()}')
        kernel, user = times[2], times[3]
        return sum(((t.dwHighDateTime << 32) | t.dwLowDateTime) / 1e7 for t in (kernel, user))

    def process_cpu_s(process):
        """Kernel plus user CPU seconds of a running Popen."""
        return _cpu_seconds(_KERNEL32.GetProcessTimes, wintypes.HANDLE(int(process._handle)))

    def thread_cpu_s(pid):
        """{thread id: (description, CPU seconds)} for the live threads of pid."""
        snapshot = _KERNEL32.CreateToolhelp32Snapshot(0x4, 0)  # TH32CS_SNAPTHREAD
        entry = _ThreadEntry()
        entry.dwSize = ctypes.sizeof(entry)
        ids = []
        found = _KERNEL32.Thread32First(snapshot, ctypes.byref(entry))
        while found:
            if entry.th32OwnerProcessID == pid:
                ids.append(entry.th32ThreadID)
            found = _KERNEL32.Thread32Next(snapshot, ctypes.byref(entry))
        _KERNEL32.CloseHandle(snapshot)
        result = {}
        for tid in ids:
            handle = _KERNEL32.OpenThread(0x0800, False, tid)  # QUERY_LIMITED_INFORMATION
            if not handle:
                continue
            name = ctypes.c_wchar_p()
            description = ''
            if _KERNEL32.GetThreadDescription(handle, ctypes.byref(name)) >= 0 and name.value:
                description = name.value
            if name:
                _KERNEL32.LocalFree(ctypes.cast(name, ctypes.c_void_p))
            try:
                result[tid] = (description, _cpu_seconds(_KERNEL32.GetThreadTimes, handle))
            except HarnessError:
                pass
            _KERNEL32.CloseHandle(handle)
        return result

    def stop_tree(process):
        # The terminal dock's shells and their console hosts belong to the tree.
        subprocess.run(['taskkill', '/T', '/F', '/PID', str(process.pid)],
                       capture_output=True, check=False)
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def settle_time(samples, share=SETTLE_SHARE):
    """End of the last one-second window whose CPU exceeded `share` of a core."""
    settled = 0.0
    start = 0
    for index, (at, cpu) in enumerate(samples):
        while samples[start][0] < at - 1.0:
            start += 1
        begin_at, begin_cpu = samples[max(0, start - 1)]
        if at - begin_at >= 0.5 and (cpu - begin_cpu) / (at - begin_at) > share:
            settled = at
    return settled


def json_line(out, label):
    for line in reversed(out.splitlines()):
        if line.startswith('{'):
            try:
                return json.loads(line)
            except ValueError as error:
                raise HarnessError(f'{label}: unparseable JSON: {line[:200]}') from error
    raise HarnessError(f'{label}: no JSON result line\n{out[-800:]}')


class Gate:
    def __init__(self, bin_dir, work, gtk_bin=None, project=None):
        self.impro = bin_dir / f'impro{EXE}'
        self.floor = bin_dir / 'examples' / f'startup_floor{EXE}'
        self.window_qa = bin_dir / 'examples' / 'window_qa'
        self.graph_bench = bin_dir / 'examples' / 'graph_bench'
        self.perf_qa = bin_dir / 'examples' / f'perf_qa{EXE}'
        needed = ((self.impro, self.floor, self.perf_qa) if WINDOWS else
                  (self.impro, self.floor, self.window_qa, self.graph_bench))
        for path in needed:
            if not path.is_file():
                raise HarnessError(f'missing binary: {path}')
            if not WINDOWS and not os.access(path, os.X_OK):
                path.chmod(path.stat().st_mode | 0o111)
        self.work = work
        if project is None:
            self.folder = work / 'project'
            self.folder.mkdir()
            (self.folder / 'hello.txt').write_text('hello\n')
        else:
            self.folder = project
        if WINDOWS:
            # Settings, recent files and the dock shell's profile data stay in `work`.
            appdata = work / 'appdata'
            appdata.mkdir()
            self.env = dict(os.environ, APPDATA=str(appdata), GIO_USE_VFS='local')
            # An MSYS or Git Bash SHELL would replace the dock's PowerShell.
            self.env.pop('SHELL', None)
            if gtk_bin:
                self.env['PATH'] = str(gtk_bin) + os.pathsep + self.env.get('PATH', '')
            return
        home = work / 'home'
        home.mkdir()
        self.env = dict(os.environ, HOME=str(home), GDK_BACKEND='x11',
                        GIO_USE_VFS='local')
        self.env.pop('WAYLAND_DISPLAY', None)
        if not self.env.get('DISPLAY'):
            raise HarnessError('DISPLAY is not set: run under xvfb-run -a dbus-run-session --')

    # ------------------------------------------------------------ startup
    def first_paint(self, command, label, with_cpu=False):
        png = self.work / 'paint.png'
        png.unlink(missing_ok=True)
        env = dict(self.env, IMPRO_QA_SCREENSHOT=str(png), IMPRO_QA_TIMING='1')
        out, err = run_logged(command, env, label)
        found = re.findall(r'^first-paint-ms=([\d.]+)\s*$', out + err, re.M)
        if not found:
            raise HarnessError(f'{label}: no first-paint-ms in output\n{(out + err)[-800:]}')
        if not png.is_file() or png.stat().st_size == 0:
            raise HarnessError(f'{label}: no screenshot written')
        if not with_cpu:
            return float(found[0])
        cpu = re.findall(r'^first-paint-cpu-ms=([\d.]+)\s*$', out + err, re.M)
        main = re.findall(r'^first-paint-main-cpu-ms=([\d.]+)\s*$', out + err, re.M)
        if not cpu or not main:
            raise HarnessError(f'{label}: no first-paint CPU in output\n{(out + err)[-800:]}')
        return float(found[0]), float(cpu[0]), float(main[0])

    def startup(self):
        app = [str(self.impro), str(self.folder)]
        floor = [str(self.floor)]
        # Warm-up: the first process of a session starts portals and bus services.
        self.first_paint(app, 'startup warm-up')
        self.first_paint(floor, 'startup_floor warm-up')
        app_ms, floor_ms, app_cpu, app_main, floor_cpu = [], [], [], [], []
        for run in range(STARTUP_RUNS):
            order = [('app', app), ('floor', floor)]
            if run % 2:
                order.reverse()
            for kind, command in order:
                label = f'startup {kind} run {run}'
                if WINDOWS:
                    value, cpu, main = self.first_paint(command, label, with_cpu=True)
                    (app_cpu if kind == 'app' else floor_cpu).append(cpu)
                    if kind == 'app':
                        app_main.append(main)
                else:
                    value = self.first_paint(command, label)
                (app_ms if kind == 'app' else floor_ms).append(value)
        median, floor_median = statistics.median(app_ms), statistics.median(floor_ms)
        result = {
            'startup_median_ms': median,
            'startup_p90_ms': percentile(app_ms, 0.9),
            'startup_floor_median_ms': floor_median,
            'startup_ratio': median / floor_median,
        }
        details = {'startup_samples_ms': app_ms, 'startup_floor_samples_ms': floor_ms}
        if WINDOWS:
            result.update({
                'startup_overhead_ms': median - floor_median,
                'startup_cpu_ms': statistics.median(app_cpu),
                'startup_main_cpu_ms': statistics.median(app_main),
            })
            details.update({'startup_cpu_samples_ms': app_cpu,
                            'startup_floor_cpu_samples_ms': floor_cpu})
        return result, details

    # ------------------------------------------- Windows in-process runs
    def run_perf_qa(self, *args):
        label = 'perf_qa ' + ' '.join(args)
        out, _ = run_logged([str(self.perf_qa), *args], self.env, label,
                            timeout=PERF_QA_TIMEOUT_S)
        return json_line(out, label)

    def editor(self):
        switch = self.run_perf_qa('switch', '3')
        typing = self.run_perf_qa('typing', '11000', '300', '6')
        big = self.run_perf_qa('big')
        return {
            'switch_cpu_ms': switch['warm']['per_switch']['cpu_ms'],
            'switch_rapid_cpu_ms': switch['rapid']['total_per_switch']['cpu_ms'],
            'switch_stall_p95_ms': switch['rapid']['stall_ms']['p95'],
            'switch_stall_max_ms': max(switch['rapid']['stall_ms']['max'],
                                       switch['warm']['stall_ms']['max']),
            'typing_cpu_ms_per_char': typing['burst']['per_char']['cpu_ms'],
            'typing_paced_cpu_ms_per_char': typing['paced']['per_char']['cpu_ms'],
            'typing_stall_p95_ms': typing['burst']['stall_ms']['p95'],
            'typing_stall_max_ms': max(typing['burst']['stall_ms']['max'],
                                       typing['paced']['stall_ms']['max']),
            'big_visible_highlight_ms': big['open']['visible_highlight_ms'],
            'big_edit_cpu_ms': big['edit']['cpu']['cpu_ms'],
            'big_stall_max_ms': max(big['open']['stall_ms'].get('max', 0),
                                    big['edit']['stall_ms'].get('max', 0),
                                    big['paced']['stall_ms'].get('max', 0)),
        }, {'perf_qa_switch': switch, 'perf_qa_typing': typing, 'perf_qa_big': big}

    def terminal(self):
        typing = self.run_perf_qa('terminal', '80', '6')
        flood = self.run_perf_qa('flood', '6000', '110')
        return {
            'terminal_cpu_ms_per_char': typing['per_char']['cpu_ms'],
            'terminal_stall_max_ms': typing['stall_ms']['max'],
            'flood_ms': flood['elapsed_ms'],
            'flood_stall_max_ms': flood['stall_ms']['max'],
        }, {'perf_qa_terminal': typing, 'perf_qa_flood': flood}

    # ------------------------------------------------------------- frames
    def frames(self):
        out, _ = run_logged([str(self.window_qa), 'performance'], self.env,
                            'window_qa performance', timeout=120)
        result = None
        for line in reversed(out.splitlines()):
            if line.startswith('{'):
                try:
                    result = json.loads(line)
                except ValueError as error:
                    raise HarnessError(f'window_qa: unparseable JSON: {line[:200]}') from error
                break
        if result is None:
            raise HarnessError(f'window_qa: no JSON result line\n{out[-800:]}')
        try:
            key_ms = [float(result[k]) for k in
                      ('open_to_paint_ms', 'switch_to_paint_ms', 'toggle_to_paint_ms')]
        except (KeyError, TypeError, ValueError) as error:
            raise HarnessError(f'window_qa: JSON lacks the paint timings: {result}') from error

        out, _ = run_logged([str(self.graph_bench)], self.env, 'graph_bench', timeout=180)
        block = out.split('[3000 nodes', 1)
        if len(block) != 2:
            raise HarnessError(f'graph_bench: no 3000-node section\n{out[-800:]}')
        text = block[1]
        draw = re.search(r'^\s+fit\s+hover=false\s+draw p50 ([\d.]+) ms', text, re.M)
        tick = re.search(r'^\s+layout tick p50 ([\d.]+) ms', text, re.M)
        if not draw or not tick:
            raise HarnessError(f'graph_bench: cannot find draw/tick lines\n{text[:800]}')
        return {
            'key_to_paint_ms': statistics.median(key_ms),
            'graph_draw_p50_ms': float(draw.group(1)),
            'graph_layout_tick_ms': float(tick.group(1)),
        }, {'key_to_paint_samples_ms': key_ms, 'window_qa_idle_ticks': result.get('idle_ticks')}

    # --------------------------------------------------------------- idle
    @staticmethod
    def cpu_ticks(pid):
        try:
            stat = Path(f'/proc/{pid}/stat').read_text()
        except OSError as error:
            raise HarnessError(f'idle: process {pid} is gone: {error}') from error
        fields = stat[stat.rindex(')') + 2:].split()
        return int(fields[11]) + int(fields[12])  # utime + stime

    def idle_windows(self):
        env = {k: v for k, v in self.env.items() if not k.startswith('IMPRO_QA_')}
        process = subprocess.Popen([str(self.impro), str(self.folder)], env=env,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        samples = []
        try:
            started = time.monotonic()
            while (at := time.monotonic() - started) < SETTLE_OBSERVE_S:
                if process.poll() is not None:
                    raise HarnessError(f'idle: impro exited early with {process.returncode}')
                samples.append((at, process_cpu_s(process)))
                time.sleep(0.25)
            threads = thread_cpu_s(process.pid)
            before = process_cpu_s(process)
            time.sleep(IDLE_WINDOW_S)
            idle = process_cpu_s(process) - before
        finally:
            stop_tree(process)
        pool = sum(cpu for name, cpu in threads.values() if name == 'pool-0')
        busiest = sorted(((cpu, name or str(tid)) for tid, (name, cpu) in threads.items()),
                         reverse=True)[:6]
        return {
            'settle_s': settle_time(samples),
            'pool0_cpu_ms': pool * 1000,
            'idle_cpu_ms': idle * 1000,
        }, {'cpu_timeline_s': [(round(a, 2), round(c, 3)) for a, c in samples[::4]],
            'busiest_threads_cpu_s': [(name, round(cpu, 3)) for cpu, name in busiest],
            'cpu_at_observation_end_s': round(samples[-1][1], 3) if samples else None}

    def idle(self):
        if WINDOWS:
            return self.idle_windows()
        env = {k: v for k, v in self.env.items() if not k.startswith('IMPRO_QA_')}
        process = subprocess.Popen([str(self.impro), str(self.folder)], env=env,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                   start_new_session=True)
        try:
            time.sleep(IDLE_SETTLE_S)
            if process.poll() is not None:
                raise HarnessError(f'idle: impro exited early with {process.returncode}')
            start = self.cpu_ticks(process.pid)
            time.sleep(IDLE_WINDOW_S)
            ticks = self.cpu_ticks(process.pid) - start
        finally:
            try:
                os.killpg(process.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
        return {'idle_cpu_ticks': float(ticks)}, {}

    # --------------------------------------------------------------- size
    def size(self):
        return {'binary_size_mib': self.impro.stat().st_size / 1048576}, {}


GROUPS = {
    'startup': ('startup_median_ms', 'startup_p90_ms', 'startup_floor_median_ms', 'startup_ratio'),
    'frames': ('key_to_paint_ms', 'graph_draw_p50_ms', 'graph_layout_tick_ms'),
    'idle': ('idle_cpu_ticks',),
    'size': ('binary_size_mib',),
}
WINDOWS_GROUPS = {
    'startup': ('startup_median_ms', 'startup_p90_ms', 'startup_floor_median_ms', 'startup_ratio',
                'startup_overhead_ms', 'startup_cpu_ms', 'startup_main_cpu_ms'),
    'editor': ('switch_cpu_ms', 'switch_rapid_cpu_ms', 'switch_stall_p95_ms', 'switch_stall_max_ms',
               'typing_cpu_ms_per_char', 'typing_paced_cpu_ms_per_char', 'typing_stall_p95_ms',
               'typing_stall_max_ms', 'big_visible_highlight_ms', 'big_edit_cpu_ms',
               'big_stall_max_ms'),
    'terminal': ('terminal_cpu_ms_per_char', 'terminal_stall_max_ms', 'flood_ms',
                 'flood_stall_max_ms'),
    'idle': ('settle_s', 'pool0_cpu_ms', 'idle_cpu_ms'),
    'size': ('binary_size_mib',),
}
if WINDOWS:
    GROUPS = WINDOWS_GROUPS


def classify(value, budget, scale):
    if budget is None:
        return 'info'
    if value > budget['fail'] * scale:
        return 'FAIL'
    if value > budget['warn'] * scale:
        return 'warn'
    return 'ok'


def fmt(value):
    if value is None:
        return '-'
    return f'{value:.2f}' if abs(value) < 100 else f'{value:.0f}'


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--bin-dir', type=Path, required=True)
    parser.add_argument('--budgets', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--summary', type=Path)
    parser.add_argument('--budget-scale', type=float, default=1.0,
                        help='multiply every warn/fail threshold (0.2 forces a red gate)')
    parser.add_argument('--gtk-bin', type=Path,
                        help='Windows: folder with the GTK DLLs, put first on PATH')
    parser.add_argument('--project', type=Path,
                        help='folder to open for startup and idle (default: a one-file folder)')
    parser.add_argument('--groups',
                        help=f'comma-separated subset of: {", ".join(GROUPS)}')
    args = parser.parse_args()
    if args.budget_scale <= 0:
        parser.error('--budget-scale must be positive')
    groups = dict(GROUPS)
    if args.groups:
        wanted = [g.strip() for g in args.groups.split(',') if g.strip()]
        unknown_groups = sorted(set(wanted) - set(GROUPS))
        if unknown_groups:
            parser.error(f'unknown groups {unknown_groups}; known: {", ".join(GROUPS)}')
        groups = {g: GROUPS[g] for g in wanted}

    try:
        spec = json.loads(args.budgets.read_text())
        if WINDOWS:
            spec = spec['windows']
        budgets = {m['name']: m for m in spec['metrics']}
    except (OSError, ValueError, KeyError) as error:
        print(f'harness error: cannot read budgets {args.budgets}: {error}', file=sys.stderr)
        return 2
    known = {name for names in GROUPS.values() for name in names}
    unknown = sorted(set(budgets) - known)
    if unknown:
        print(f'harness error: budgets name unknown metrics: {unknown}', file=sys.stderr)
        return 2
    if not args.bin_dir.is_dir():
        print(f'harness error: binary directory not found: {args.bin_dir}', file=sys.stderr)
        return 2

    work = Path(tempfile.mkdtemp(prefix='impro-perf-'))
    started = time.monotonic()
    attempts = {}
    values, details = {}, {}
    try:
        gate = Gate(args.bin_dir.resolve(), work, gtk_bin=args.gtk_bin,
                    project=args.project.resolve() if args.project else None)
        for group, names in groups.items():
            measure = getattr(gate, group)
            attempts[group] = []
            for attempt in (1, 2):
                result, extra = measure()
                breached = [n for n in names
                            if classify(result[n], budgets.get(n), args.budget_scale) == 'FAIL']
                attempts[group].append({'values': result, 'breached': breached})
                print(f'{group} attempt {attempt}: ' +
                      ', '.join(f'{n}={fmt(v)}' for n, v in result.items()), flush=True)
                if not breached:
                    break
                if attempt == 1:
                    print(f'{group}: budget breached by {breached}; measuring once more', flush=True)
            values.update(result)
            details.update(extra)
    except HarnessError as error:
        print(f'harness error: {error}', file=sys.stderr)
        return 2
    finally:
        shutil.rmtree(work, ignore_errors=True)

    rows, failed = [], []
    for names in groups.values():
        for name in names:
            budget = budgets.get(name)
            status = classify(values[name], budget, args.budget_scale)
            if status == 'FAIL':
                failed.append(name)
            rows.append({
                'name': name, 'value': values[name],
                'unit': budget['unit'] if budget else None,
                'baseline': budget['baseline'] if budget else None,
                'warn': budget['warn'] * args.budget_scale if budget else None,
                'fail': budget['fail'] * args.budget_scale if budget else None,
                'status': status,
            })
    elapsed = time.monotonic() - started
    result = {'provisional': spec.get('provisional', False), 'budget_scale': args.budget_scale,
              'elapsed_s': round(elapsed, 1), 'metrics': rows, 'attempts': attempts,
              'details': details}
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, indent=2) + '\n')

    lines = ['## Performance budget', '',
             '| metric | value | baseline | warn | fail | status |',
             '| --- | ---: | ---: | ---: | ---: | :---: |']
    for row in rows:
        unit = f' {row["unit"]}' if row['unit'] else ''
        lines.append(f'| `{row["name"]}` | {fmt(row["value"])}{unit} | {fmt(row["baseline"])} | '
                     f'{fmt(row["warn"])} | {fmt(row["fail"])} | {row["status"]} |')
    lines.append('')
    if spec.get('provisional'):
        lines.append('Budgets are provisional: recalibrate them from the first runs on this runner.')
    if args.budget_scale != 1.0:
        lines.append(f'Thresholds scaled by {args.budget_scale}.')
    if any(len(a) > 1 for a in attempts.values()):
        retried = ', '.join(g for g, a in attempts.items() if len(a) > 1)
        lines.append(f'Re-measured after a first breach: {retried}.')
    lines.append(f'Measured in {elapsed:.0f} s.')
    summary = '\n'.join(lines) + '\n'
    print(summary)
    if args.summary:
        with args.summary.open('a') as handle:
            handle.write(summary)

    if failed:
        print(f'FAIL budget breached twice: {", ".join(failed)}', file=sys.stderr)
        return 1
    print('PASS performance budgets')
    return 0


if __name__ == '__main__':
    sys.exit(main())
