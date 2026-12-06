"""Bounded external monitor for the offline scale runner (stdlib only).

RSS/working-set samples are of the direct child, not a process tree. An RSS
budget is a sampled stop condition, not an OS-enforced hard memory limit.
"""
import os
import subprocess
import threading
import time
from pathlib import Path

MIB=1024*1024
DEFAULT_LOG_BYTES=64*MIB
MAX_TRACE=4096
POLL_SECONDS=.05
DRAIN_SECONDS=5


def linux_memory(pid):
    try:
        with open(f"/proc/{pid}/status",encoding="ascii",errors="replace") as f:
            text=f.read(65536)
        fields={}
        for line in text.splitlines():
            key,sep,value=line.partition(":")
            if sep and key in ("VmRSS","VmHWM"):
                parts=value.split()
                if len(parts)==2 and parts[1]=="kB":
                    fields[key]=int(parts[0])*1024
        if "VmRSS" in fields and fields["VmRSS"]>=0:
            peak=fields.get("VmHWM")
            return fields["VmRSS"],peak if peak is not None and peak>=fields["VmRSS"] else None
    except (OSError,ValueError):
        pass
    return None


class WindowsMemory:
    """GetProcessMemoryInfo uses a separate owned process query handle."""
    def __init__(self,pid):
        import ctypes as c
        from ctypes import wintypes as w

        class Counters(c.Structure):
            _fields_=[("cb",w.DWORD),("PageFaultCount",w.DWORD)]+[
                (name,c.c_size_t) for name in ("PeakWorkingSetSize","WorkingSetSize",
                    "QuotaPeakPagedPoolUsage","QuotaPagedPoolUsage","QuotaPeakNonPagedPoolUsage",
                    "QuotaNonPagedPoolUsage","PagefileUsage","PeakPagefileUsage")]
        self.ctypes=c
        self.counters=Counters
        kernel=c.WinDLL("kernel32",use_last_error=True)
        psapi=c.WinDLL("psapi",use_last_error=True)
        self.open_process=kernel.OpenProcess
        self.open_process.argtypes=[w.DWORD,w.BOOL,w.DWORD]
        self.open_process.restype=w.HANDLE
        self.close_handle=kernel.CloseHandle
        self.close_handle.argtypes=[w.HANDLE]
        self.close_handle.restype=w.BOOL
        self.query=psapi.GetProcessMemoryInfo
        self.query.argtypes=[w.HANDLE,c.POINTER(Counters),w.DWORD]
        self.query.restype=w.BOOL
        self.handle=self.open_process(0x0400|0x0010,False,pid)
        if not self.handle:
            self.handle=self.open_process(0x1000|0x0010,False,pid)
        if not self.handle:
            raise OSError(c.get_last_error(),"OpenProcess failed")

    def sample(self):
        c=self.ctypes
        data=self.counters()
        data.cb=c.sizeof(data)
        if not self.query(self.handle,c.byref(data),data.cb):
            return None
        rss=int(data.WorkingSetSize)
        peak=int(data.PeakWorkingSetSize)
        return rss,peak if peak>=rss else None

    def close(self):
        if self.handle:
            self.close_handle(self.handle)
            self.handle=None


class ProcessMemory:
    def __init__(self,pid):
        self.windows=None
        self.pid=pid
        self.source="unavailable"
        self.error=None
        if os.name=="nt":
            try:
                self.windows=WindowsMemory(pid)
                self.source="windows_working_set"
            except (OSError,AttributeError,ImportError) as exc:
                self.error=str(exc)
        elif Path("/proc/self/status").is_file():
            self.source="linux_proc_status"

    def sample(self):
        if self.windows:
            return self.windows.sample()
        if self.source=="linux_proc_status":
            return linux_memory(self.pid)
        return None

    def close(self):
        if self.windows:
            self.windows.close()


class MemoryTrace:
    """Fixed-size, progressively thinned wall-time trace; keep exact sampled
    maxima and first/last separately regardless of trace thinning."""
    def __init__(self,capacity=MAX_TRACE):
        if capacity<2:
            raise ValueError("memory trace capacity must be at least two")
        self.capacity=capacity
        self.trace=[]
        self.stride=1
        self.count=0
        self.missed=0
        self.first=None
        self.last=None
        self.peak=None
        self.os_peak=None

    def add(self,seconds,value):
        if value is None:
            self.missed+=1
            return
        rss,peak=value
        if rss<0 or (peak is not None and peak<rss):
            self.missed+=1
            return
        index=self.count
        self.count+=1
        row=dict(sample=index,seconds=round(seconds,6),rss_bytes=rss,os_peak_bytes=peak)
        if self.first is None:
            self.first=row
        self.last=row
        if self.peak is None or rss>self.peak["rss_bytes"]:
            self.peak=row
        if peak is not None:
            self.os_peak=peak if self.os_peak is None else max(self.os_peak,peak)
        if index%self.stride==0:
            if len(self.trace)>=self.capacity:
                self.stride*=2
                self.trace=[r for r in self.trace if r["sample"]%self.stride==0]
            if index%self.stride==0:
                self.trace.append(row)

    def observe_final_peak(self,value):
        if value is not None and value[1] is not None:
            peak=value[1]
            self.os_peak=peak if self.os_peak is None else max(self.os_peak,peak)

    def report(self,source,error,interval):
        return dict(source=source,status="observed" if self.count else "unavailable",
                    error=error,interval_seconds=interval,samples=self.count,
                    missed_samples=self.missed,trace_stride=self.stride,
                    trace=self.trace,first=self.first,last=self.last,peak=self.peak,
                    sampled_peak_rss_bytes=self.peak["rss_bytes"] if self.peak else None,
                    os_peak_observed_bytes=self.os_peak,
                    first_to_last_rss_change_bytes=(self.last["rss_bytes"]-self.first["rss_bytes"]
                                                   if self.count else None))


def capture(cmd,cwd,env,log,wall_seconds,log_bytes=DEFAULT_LOG_BYTES,
            rss_bytes=None,memory_interval=.25):
    """Capture at most log_bytes, preserving the prefix and failing closed.
    Drain the direct child's merged output concurrently to avoid pipe stalls.
    The OS peak is observed when available, not guaranteed to include final
    unsampled allocations. No child tree accounting or hard OS quota."""
    if wall_seconds<=0 or log_bytes<=0 or memory_interval<=0 or (
            rss_bytes is not None and rss_bytes<=0):
        raise ValueError("invalid resource budget")
    started=time.monotonic()
    trace=MemoryTrace()
    lock=threading.Lock()
    stop=threading.Event()
    state=dict(written=0,overflow=False,reader_error=None,accept=True)
    code=None
    reason=None
    error=None
    monitor=None
    with log.open("xb") as handle:
        try:
            proc=subprocess.Popen(cmd,cwd=cwd,env=env,stdout=subprocess.PIPE,
                                  stderr=subprocess.STDOUT)
        except OSError as exc:
            return dict(exit_code=None,stop_reason="launch_error",error=str(exc),
                        timed_out=False,seconds=time.monotonic()-started,
                        log_bytes=0,log_truncated=False,
                        memory=trace.report("unavailable",str(exc),memory_interval))

        def reader():
            try:
                with proc.stdout as stream:
                    while True:
                        data=stream.read1(65536)
                        if not data:
                            break
                        with lock:
                            if not state["accept"]:
                                continue
                            remaining=log_bytes-state["written"]
                            take=min(remaining,len(data))
                            if take:
                                handle.write(data[:take])
                                state["written"]+=take
                            if take<len(data):
                                state["overflow"]=True
                                stop.set()
            except (OSError,ValueError) as exc:
                with lock:
                    state["reader_error"]=str(exc)
                stop.set()

        worker=threading.Thread(target=reader,daemon=True)
        worker.start()
        monitor=ProcessMemory(proc.pid)
        next_sample=started
        consecutive_misses=0
        try:
            while True:
                now=time.monotonic()
                code=proc.poll()
                if code is None and now>=next_sample:
                    value=monitor.sample()
                    trace.add(now-started,value)
                    consecutive_misses=consecutive_misses+1 if value is None else 0
                    next_sample=now+memory_interval
                    if rss_bytes is not None and consecutive_misses>=3:
                        reason="memory_unavailable"
                    peak=trace.peak["rss_bytes"] if trace.peak else 0
                    if rss_bytes is not None and max(peak,trace.os_peak or 0)>rss_bytes:
                        reason="rss_limit"
                if state["overflow"]:
                    reason=reason or "log_limit"
                if state["reader_error"]:
                    reason=reason or "capture_error"
                if rss_bytes is not None and monitor.source=="unavailable":
                    reason=reason or "memory_unavailable"
                if code is not None or reason:
                    break
                if now-started>=wall_seconds:
                    reason="wall_limit"
                    break
                stop.wait(min(POLL_SECONDS,max(0.,wall_seconds-(now-started))))
            if reason and proc.poll() is None:
                proc.kill()
            code=proc.wait(timeout=DRAIN_SECONDS)
        except (OSError,subprocess.TimeoutExpired) as exc:
            reason=reason or "capture_error"
            error=str(exc)
        finally:
            if proc.poll() is None:
                try:
                    proc.kill()
                    proc.wait(timeout=DRAIN_SECONDS)
                except (OSError,subprocess.TimeoutExpired) as exc:
                    reason=reason or "capture_error"
                    error=error or str(exc)
            # Query the Windows handle while still held; Linux may already
            # have reaped the child. A missed final sample is not invented.
            trace.observe_final_peak(monitor.sample())
            monitor.close()
            worker.join(DRAIN_SECONDS)
            with lock:
                state["accept"]=False
                if worker.is_alive():
                    reason=reason or "capture_drain_timeout"
                if state["overflow"]:
                    reason=reason or "log_limit"
                if state["reader_error"]:
                    reason=reason or "capture_error"
                    error=error or state["reader_error"]
            if rss_bytes is not None:
                if not trace.count:
                    reason=reason or "memory_unavailable"
                elif max(trace.peak["rss_bytes"],trace.os_peak or 0)>rss_bytes:
                    reason=reason or "rss_limit"
        return dict(exit_code=code,stop_reason=reason,error=error,
                    timed_out=reason=="wall_limit",seconds=time.monotonic()-started,
                    log_bytes=state["written"],log_truncated=state["overflow"],
                    memory=trace.report(monitor.source,monitor.error,memory_interval))
