#!/usr/bin/env python3
"""Write RAGEFLOW's synthetic test inputs.

Everything here is made up: timings follow simple rules with a fixed seed, and
the line formats copy what VODKA v0.8.1 prints (crates/larp-gpu/src/host.rs,
hostmem.rs, cardmem.rs, dlssfg.rs; apps/larp/src/main.rs) and what PresentMon
1.x/2.x write. No game data, no real capture.

Usage: python3 -I scripts/make_fixtures.py crates/rageflow-core/tests/fixtures
"""
import random
import sys
from pathlib import Path

START = 1797778800  # 2026-12-20T15:00:00Z


def stamp(t):
    whole = int(t)
    frac = int(round((t - whole) * 1e6))
    if frac == 1_000_000:
        whole, frac = whole + 1, 0
    s = START + whole
    h, m, sec = (s // 3600) % 24, (s // 60) % 60, s % 60
    return f"2026-12-20T{h:02}:{m:02}:{sec:02}.{frac:06}Z"


def info(t, target, msg):
    return f"{stamp(t)}  INFO {target}: {msg}"


def warn(t, target, msg):
    return f"{stamp(t)}  WARN {target}: {msg}"


def frame_line(t, fps, prep, gpu, draws, making=0, dropped=0, copies_mb=11.0):
    ms = 1000.0 / fps
    return info(t, "larp_gpu::host",
                f"{fps:.1f} fps, {ms:.1f} ms/frame ({prep:.1f} ms preparing: copies 0.4 ms {copies_mb:.1f} MB; "
                f"{gpu:.1f} ms on the GPU; 0.2 ms copying back 1.0 MB), {draws:.0f} draws/frame; dropped per frame: "
                f"{dropped:.0f} without a host pipeline ({making} being made), 12 indirect executions")


def interval_line(t, frames_ms):
    xs = sorted(frames_ms)
    at = lambda q: xs[round((len(xs) - 1) * q)]
    steps = sorted(abs(a - b) for a, b in zip(frames_ms, frames_ms[1:])) or [0.0]
    st = lambda q: steps[round((len(steps) - 1) * q)]
    total = int(round(sum(frames_ms) * 1000))
    return info(t, "larp_gpu::host",
                f"times between presents over {len(xs)} frames: shortest {xs[0]:.1f} ms, median {at(.5):.1f}, "
                f"95th percentile {at(.95):.1f}, 99th {at(.99):.1f}, longest {xs[-1]:.1f}; change from one to the next: "
                f"median {st(.5):.1f} ms, 95th percentile {st(.95):.1f}, largest {st(1):.1f}; total interval {total} us")


def memory_line(t, used, budget, over=False):
    tail = ", as the card's use passes its budget" if over else ""
    return info(t, "larp_gpu::hostmem",
                f"the layer's memory on the host device, MB{tail}: on the card 6100: textures 3000; free in the "
                f"layer's heaps there 200; the system's count: the card's own memory in use {used} of a budget of "
                f"{budget}, the PC's shared with the card in use 310 of 16300; on the card and in no pool 900")


def hitch(t, dt, gpu, prep, copies_mb):
    return warn(t, "larp_gpu::host",
                f"hitch: frame interval exceeded threshold dt_ms={dt:.1f} present_ms=0.3 dlssfg_ms=0.0 "
                f"prep_ms={prep:.1f} pre_prep_ms=0.2 gpu_wait_ms={gpu:.1f} thin_wait_ms=0.0 reflex_ms=0.0 "
                f"frame_wait_ms=0.0 heapfeed_ms=0.0 pso_wait_ms=0.0 residency_ms=0.4 copies_ms=2.1 "
                f"copies_mb={copies_mb:.2f} copyback_ms=0.2 copyback_mb=0.50 draws=8800 making=0")


def frames(rng, seconds, base_ms, jitter, spikes):
    """Per-frame times (ms) and present times (s) for `seconds` of play."""
    out, t = [], 0.0
    while t < seconds:
        ms = max(5.0, rng.gauss(base_ms, jitter))
        if rng.random() < spikes:
            ms = rng.choice([55.0, 72.0, 110.0])
        out.append((t, ms))
        t += ms / 1000.0
    return out


def vodka_log(rng, presents, offset, cold_until=0.0, fg=False, pressure_at=None):
    lines = [info(0.0, "larp", "vodka build version=0.8.1 build=fixture"),
             info(0.5, "larp_gpu::pipeline", "pipelines: menu input enabled during startup, waiting at render phases")]
    if fg:
        lines.append(info(2.0, "larp_gpu::dlssfg",
                          "DLSS frame generation: running status=0x0 presented_each=2 most_generated=1 hudless=true"))
    second, window = 0, []
    for t, ms in presents:
        tt = t + offset
        window.append(ms)
        while tt >= offset + second + 1:
            second += 1
            ts = offset + second
            making = 3 if ts < offset + cold_until else 0
            fps = 1000.0 / (sum(window[-30:]) / len(window[-30:]))
            gpu = 1000.0 / fps * 0.8
            lines.append(frame_line(ts, fps, prep=rng.uniform(3.2, 4.4), gpu=gpu, draws=rng.uniform(7000, 9500),
                                    making=making, dropped=2.0 if making else 0.0))
            if second % 5 == 0:
                lines.append(interval_line(ts + 0.01, window))
                window = []
            if fg and second % 10 == 0:
                lines.append(info(ts + 0.04, "larp_gpu::dlssfg",
                                  "DLSS frame generation: running status=0x0 presented_each=2 most_generated=1 hudless=true"))
            if second % 10 == 0:
                over = pressure_at is not None and second >= pressure_at
                lines.append(memory_line(ts + 0.02, 7400 + second, 11264, over))
                if over:
                    lines.append(info(ts + 0.03, "larp_gpu::cardmem",
                                      "card memory: streamed textures 1 levels below the title's choice"))
        if ms >= 50:
            lines.append(hitch(tt, ms, gpu=ms * 0.7, prep=5.5, copies_mb=40.0))
    lines.append(info(presents[-1][0] + offset + 1, "larp", "the title exited"))
    return "\n".join(lines) + "\n"


def presentmon_v2(presents, pid=4242, fg=False):
    rows = ["Application,ProcessID,SwapChainAddress,PresentRuntime,SyncInterval,PresentFlags,AllowsTearing,"
            "PresentMode,FrameType,CPUStartTime,FrameTime,CPUBusy,CPUWait,GPULatency,GPUTime,GPUBusy,GPUWait,"
            "DisplayLatency,DisplayedTime"]
    for t, ms in presents:
        rows.append(f"vodka.exe,{pid},0x000001A2B3C4D000,DXGI,0,512,1,Hardware: Independent Flip,Application,"
                    f"{t * 1000:.4f},{ms:.4f},3.9,{ms - 3.9:.4f},1.2,{ms * 0.8:.4f},{ms * 0.8:.4f},0,{ms + 5:.4f},{ms:.4f}")
        if fg:
            rows.append(f"vodka.exe,{pid},0x000001A2B3C4D000,DXGI,0,512,1,Hardware: Independent Flip,Intel XeSS-FG,"
                        f"{t * 1000 + ms / 2:.4f},{ms / 2:.4f},0,0,0,0,0,0,{ms + 5:.4f},{ms / 2:.4f}")
    # Another process and a second swap chain that must be ignored.
    rows.append("explorer.exe,1000,0x0000000000001000,DXGI,1,0,0,Composed: Flip,Application,10.0,16.6,1,1,1,1,1,0,20,16.6")
    rows.append(f"vodka.exe,{pid},0x0000000000002000,DXGI,1,0,0,Composed: Flip,Application,5.0,900.0,1,1,1,1,1,0,20,900")
    return "\n".join(rows) + "\n"


def presentmon_v1(presents, pid=4242):
    rows = ["Application,ProcessID,SwapChainAddress,Runtime,SyncInterval,PresentFlags,AllowsTearing,PresentMode,"
            "WasBatched,DwmNotified,Dropped,TimeInSeconds,msInPresentAPI,msBetweenPresents,msBetweenDisplayChange,"
            "msUntilRenderComplete,msUntilDisplayed"]
    for t, ms in presents:
        rows.append(f"vodka.exe,{pid},0x000001A2B3C4D000,DXGI,0,512,1,Hardware: Independent Flip,0,0,0,"
                    f"{t:.6f},0.2,{ms:.3f},{ms:.3f},{ms * 0.8:.3f},{ms + 5:.3f}")
    return "\n".join(rows) + "\n"


MALFORMED = """this is not a VODKA line
2026-12-20T15:00:00Z  INFO larp: vodka build version=
\x00\x01\x02 binary garbage \xff
30.4 fps, 33.0 ms/frame (3.9 ms preparing
times between presents over 0 frames: shortest 1.0 ms, median 1.0, 95th percentile 1.0, 99th 1.0, longest 1.0; change from one to the next: median 0.0 ms, 95th percentile 0.0, largest 0.0; total interval 0 us
hitch: frame interval exceeded threshold present_ms=1.0
2026-13-45T99:99:99Z  INFO larp_gpu::host: nonsense fps, ms/frame
the card's own memory in use lots of a budget of some
"""


def main(out):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    rng = random.Random(3060)
    warm = frames(rng, 160, base_ms=34.0, jitter=2.0, spikes=0.004)
    (out / "vodka-city-warm.log").write_text(vodka_log(rng, warm, offset=8.0, pressure_at=120))
    (out / "presentmon-city-warm-v2.csv").write_text(presentmon_v2(warm))
    (out / "presentmon-city-warm-v1.csv").write_text(presentmon_v1(warm[:1200]))
    faster = frames(random.Random(3061), 160, base_ms=31.0, jitter=1.5, spikes=0.002)
    (out / "vodka-city-candidate.log").write_text(vodka_log(rng, faster, offset=8.0))
    cold = frames(random.Random(7), 80, base_ms=45.0, jitter=6.0, spikes=0.03)
    (out / "vodka-cold-cache.log").write_text(vodka_log(rng, cold, offset=30.0, cold_until=200))
    fg = frames(random.Random(8), 50, base_ms=34.0, jitter=2.0, spikes=0.0)
    (out / "vodka-frame-generation.log").write_text(vodka_log(rng, fg, offset=8.0, fg=True))
    (out / "presentmon-frame-generation-v2.csv").write_text(presentmon_v2(fg, fg=True))
    (out / "vodka-malformed.log").write_bytes(MALFORMED.encode("latin-1"))
    (out / "presentmon-not-a-capture.csv").write_text("name,value\nfoo,1\n")
    (out / "vodka-empty.log").write_text("")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "crates/rageflow-core/tests/fixtures")
