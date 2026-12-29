#!/usr/bin/env python3
"""Prints criterion's results as Markdown tables, one per benchmark group.

usage: bench-summary.py CRITERION_HOME

Reads the benchmark.json and estimates.json criterion writes for each
benchmark, and lists benchmarks in the order they ran.
"""

import json
import sys
from pathlib import Path

# what each group's element counts are, e.g. "1,756 files/s"
ELEMENTS = {
    "codegen/files": "files",
    "build/files": "files",
    "serve": "requests",
}


def format_time(ns: float) -> str:
    for unit, scale in (("s", 1e9), ("ms", 1e6), ("µs", 1e3)):
        if ns >= scale:
            return f"{ns / scale:.3g} {unit}"
    return f"{ns:.3g} ns"


def format_throughput(throughput: dict | None, ns: float, group: str) -> str:
    if not throughput:
        return ""
    per_second = 1e9 / ns
    if "Elements" not in throughput:  # Bytes (or BytesDecimal)
        (count,) = throughput.values()
        rate = count * per_second
        for unit, scale in (("GiB/s", 1 << 30), ("MiB/s", 1 << 20), ("KiB/s", 1 << 10)):
            if rate >= scale:
                return f"{rate / scale:.3g} {unit}"
        return f"{rate:.3g} B/s"
    unit = ELEMENTS.get(group, "elements")
    return f"{throughput['Elements'] * per_second:,.0f} {unit}/s"


def load(home: Path) -> list[dict]:
    results = []
    for path in home.glob("**/new/benchmark.json"):
        benchmark = json.loads(path.read_text())
        estimates_path = path.with_name("estimates.json")
        estimates = json.loads(estimates_path.read_text())
        # NB criterion reports the slope when it has one, else the mean
        estimate = estimates.get("slope") or estimates["mean"]
        ns = estimate["point_estimate"]
        interval = estimate["confidence_interval"]
        results.append(
            {
                "group": benchmark["group_id"],
                "name": benchmark["value_str"]
                or benchmark["function_id"]
                or benchmark["group_id"],
                "time": format_time(ns),
                "spread": (interval["upper_bound"] - interval["lower_bound"]) / 2 / ns,
                "throughput": format_throughput(benchmark["throughput"], ns, benchmark["group_id"]),
                "order": estimates_path.stat().st_mtime,
            }
        )
    return sorted(results, key=lambda r: r["order"])


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit(__doc__.strip().splitlines()[2])

    results = load(Path(sys.argv[1]))
    if not results:
        print("No benchmark results found.")
        return

    groups: dict[str, list[dict]] = {}
    for result in results:
        groups.setdefault(result["group"], []).append(result)

    for group, rows in groups.items():
        print(f"### {group}\n")
        print("| Benchmark | Time | ± | Throughput |")
        print("|:--|--:|--:|--:|")
        for row in rows:
            print(
                f"| {row['name']} | {row['time']} | {row['spread']:.1%} | {row['throughput']} |"
            )
        print()


if __name__ == "__main__":
    main()
