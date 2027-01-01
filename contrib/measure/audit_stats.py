"""The audit's arithmetic: no process, file or clock, so all of it is tested."""

import random
import statistics

MIB = 1024 * 1024
# What a change must pass to matter: a share of the baseline and an amount,
# both, in the metric's own unit. Agreed before any data was taken.
THRESHOLDS = {
    "startup_ms": (0.05, 5.0),
    "key_ms": (0.10, 17.0),
    "cli_ms": (0.10, 0.5),
    "bytes": (0.03, 3 * MIB),
    "cpu_percent": (0.0, 0.1),
    "per_second": (0.10, 0.0),
}
ROUNDS = 1000


def balanced_order(count, block):
    """Which of `count` versions goes when in `block`: a Williams square, in
    which each version follows each other one equally often (for an even
    count; an odd one alternates with the reverse)."""
    first = [0]
    low, high = 1, count - 1
    while len(first) < count:
        first.append(low if len(first) % 2 else high)
        if len(first) % 2 == 0:
            low += 1
        else:
            high -= 1
    row = [(place + block) % count for place in first]
    return row[::-1] if count % 2 and block // count % 2 else row


def describe(values):
    ordered = sorted(values)
    middle = statistics.median(ordered)
    said = {
        "n": len(ordered),
        "median": middle,
        "mean": statistics.fmean(ordered),
        "min": ordered[0],
        "max": ordered[-1],
        "mad": statistics.median(abs(value - middle) for value in ordered),
    }
    if len(ordered) >= 100:
        said["p95"] = statistics.quantiles(ordered, n=20, method="inclusive")[-1]
    return said


def _resampled(blocks, rng):
    picked = []
    for _ in blocks:
        block = rng.choice(blocks)
        picked.extend(rng.choices(block, k=len(block)))
    return statistics.median(picked)


def compare(before, after, kind):
    """`after` against `before`, each a list of blocks of samples.

    Whole blocks are resampled and then the samples in them: launches of one
    block share what the machine did meanwhile, and are not independent."""
    flat = [[value for block in side for value in block] for side in (before, after)]
    base, now = map(statistics.median, flat)
    rng = random.Random(481)
    spread = sorted(_resampled(after, rng) - _resampled(before, rng) for _ in range(ROUNDS))
    low, high = spread[int(0.025 * ROUNDS)], spread[int(0.975 * ROUNDS) - 1]
    return {
        "before": base,
        "after": now,
        "difference": now - base,
        "relative": (now - base) / base if base else None,
        "ci95": [low, high],
        "blocks": [len(before), len(after)],
        "verdict": verdict(base, low, high, kind),
    }


def verdict(base, low, high, kind):
    share, amount = THRESHOLDS[kind]
    limit = max(share * abs(base), amount)
    # More is better for throughput alone.
    worse, better = ("improvement", "regression") if kind == "per_second" else ("regression", "improvement")
    if low > limit:
        return worse
    if high < -limit:
        return better
    if -limit <= low and high <= limit:
        return "below threshold, interval excludes zero" if low > 0 or high < 0 else "within threshold"
    return "inconclusive"


def disturbed(seconds):
    """Why a block does not count, from what the machine did in each second of
    it (audit.py's `second`). None where it counts."""
    if not seconds:
        return "the machine was not watched"
    if any(one["compilers"] for one in seconds):
        return "a compiler ran"
    if sum(one["cpus_busy"] > 6 for one in seconds) > 0.1 * len(seconds):
        return "more than 6 CPUs were busy"
    if any(one["memory_pressure"] > 0 for one in seconds):
        return "memory was short"
    if seconds[-1]["swapped_in"] > seconds[0]["swapped_in"]:
        return "pages came back from swap"
    return None
