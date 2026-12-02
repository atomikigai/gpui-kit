"""Summarize GPUI draw timings from the gallery-interaction Cortana Perf artifacts.

Run: python3 tests/perf/gallery_frames.py <suite artifact directory>
"""

import argparse
import math
from pathlib import Path
from statistics import median


def draw_timings(log):
    launch = None
    frames = []
    for line in log.read_text().splitlines():
        if line.startswith("gallery-launch "):
            launch = float(line.split()[1])
        if line.startswith("cortana-frame "):
            _, timestamp, action, draw, _, _, prepaint, _ = line.split()
            if action == "draw":
                frames.append((float(timestamp), int(draw) / 1000, int(prepaint) / 1000))
    if launch is None or not frames:
        raise ValueError(f"Missing launch or draw timings in {log}")
    first_draw = frames[0][0]
    # Exclude the 350 ms settling period at the start of the scrolling workload.
    scrolling = [frame for frame in frames if frame[0] >= first_draw + 0.350]
    return 1000 * (first_draw - launch), scrolling


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("artifacts", type=Path)
    args = parser.parse_args()
    variants = sorted(path for path in args.artifacts.iterdir() if path.is_dir())
    for variant in variants:
        logs = sorted(variant.glob("run-*/app.log"))
        if not logs:
            continue
        trials = [draw_timings(log) for log in logs]
        starts = [first for first, _ in trials]
        print(f"{variant.name}: {len(starts)} launches, first draw median "
              f"{median(starts):.2f} ms, range {min(starts):.2f}–{max(starts):.2f} ms")
        if not variant.name.startswith("table-scroll"):
            continue
        draws = sorted(draw for _, frames in trials for _, draw, _ in frames)
        prepaints = [prepaint for _, frames in trials for _, _, prepaint in frames]
        if not draws:
            raise ValueError("No draws during table scrolling")
        print(f"  {len(draws)} draws, median {median(draws):.2f} ms, "
              f"p95 {draws[math.ceil(0.95 * len(draws)) - 1]:.2f} ms, "
              f"prepaint median {median(prepaints):.2f} ms")


if __name__ == "__main__":
    main()
