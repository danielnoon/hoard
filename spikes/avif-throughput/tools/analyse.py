"""Summaries of matrix.csv for the spike-avif-throughput write-up."""
import csv, sys, statistics
from collections import defaultdict

rows = list(csv.DictReader(open(sys.argv[1])))
for r in rows:
    for k in ("src_w", "src_h", "src_bytes", "long_edge", "w", "h", "bytes"):
        r[k] = int(r[k])
    for k in ("decode_ms", "resize_ms", "encode_ms", "ssimulacra2"):
        r[k] = float(r[k])

images = sorted({r["image"] for r in rows})
sizes = sorted({r["long_edge"] for r in rows})

print("## Decode and resize (ms)")
print("image | pixels | decode | " + " | ".join(f"resize {s}" for s in sizes))
for im in images:
    rr = [r for r in rows if r["image"] == im]
    d = rr[0]
    res = {r["long_edge"]: r["resize_ms"] for r in rr}
    print(f'{im} | {d["src_w"]}x{d["src_h"]} | {d["decode_ms"]:.0f} | ' + " | ".join(f'{res[s]:.1f}' if s in res else "-" for s in sizes))

def key(r):
    return (r["codec"], r["speed_or_method"], r["quality"])

configs = sorted({key(r) for r in rows}, key=lambda k: (k[0], int(k[1]), float(k[2])))

def table(metric, fmt, agg_name, agg):
    print(f"\n## {agg_name} {metric} by setting and long edge, over images")
    print("setting | " + " | ".join(str(s) for s in sizes))
    for c in configs:
        cells = []
        for s in sizes:
            v = [r[metric] for r in rows if key(r) == c and r["long_edge"] == s]
            cells.append(fmt(agg(v)) if v else "-")
        print(f"{c[0]} s/m{c[1]} q{c[2]} | " + " | ".join(cells))

table("encode_ms", lambda x: f"{x:.0f}", "Mean", statistics.mean)
table("bytes", lambda x: f"{x/1024:.1f}K", "Mean", statistics.mean)
table("ssimulacra2", lambda x: f"{x:.1f}", "Mean", statistics.mean)

# Matched quality: for each AVIF setting and size, per image, the WebP quality whose
# score is closest (interpolated) to the AVIF score; compare bytes and time.
print("\n## AVIF vs WebP at matched SSIMULACRA2 (per image, interpolated WebP), means over images")
print("avif setting | long edge | avif score | avif KiB | webp KiB (interp) | size ratio avif/webp | avif ms | webp ms (interp) | time ratio")
def interp(points, target):
    pts = sorted(points)  # (score, bytes, ms)
    if target <= pts[0][0]:
        return pts[0][1], pts[0][2], target < pts[0][0] - 0.5
    if target >= pts[-1][0]:
        return pts[-1][1], pts[-1][2], target > pts[-1][0] + 0.5
    for a, b in zip(pts, pts[1:]):
        if a[0] <= target <= b[0]:
            t = (target - a[0]) / (b[0] - a[0]) if b[0] != a[0] else 0
            return a[1] + t * (b[1] - a[1]), a[2] + t * (b[2] - a[2]), False
for c in [c for c in configs if c[0] == "avif"]:
    for s in sizes:
        acc = []
        for im in images:
            a = [r for r in rows if key(r) == c and r["long_edge"] == s and r["image"] == im]
            wp = [(r["ssimulacra2"], r["bytes"], r["encode_ms"]) for r in rows
                  if r["codec"] == "webp" and r["long_edge"] == s and r["image"] == im]
            if not a or not wp:
                continue
            a = a[0]
            wb, wm, clipped = interp(wp, a["ssimulacra2"])
            acc.append((a["ssimulacra2"], a["bytes"], wb, a["encode_ms"], wm, clipped))
        if not acc:
            continue
        n_clip = sum(1 for x in acc if x[5])
        print(f"{c[0]} s{c[1]} q{c[2]} | {s} | {statistics.mean(x[0] for x in acc):.1f} | "
              f"{statistics.mean(x[1] for x in acc)/1024:.1f} | {statistics.mean(x[2] for x in acc)/1024:.1f} | "
              f"{statistics.mean(x[1]/x[2] for x in acc):.2f} | {statistics.mean(x[3] for x in acc):.0f} | "
              f"{statistics.mean(x[4] for x in acc):.0f} | {statistics.mean(x[3]/x[4] for x in acc):.1f}"
              + (f" (clipped {n_clip})" if n_clip else ""))
