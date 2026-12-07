"""Per-image AVIF vs matched-WebP for given settings: python3 per_image.py matrix.csv speed quality sizes"""
import csv, sys
rows = list(csv.DictReader(open(sys.argv[1])))
sp, q = sys.argv[2], sys.argv[3]
sizes = sys.argv[4].split(",")
print("image | size | avif ms | avif B | score | webp B@match | ratio")
for im in sorted({r["image"] for r in rows}):
    for s in sizes:
        a = [r for r in rows if r["image"] == im and r["long_edge"] == s and r["codec"] == "avif" and r["speed_or_method"] == sp and r["quality"] == q]
        w = sorted((float(r["ssimulacra2"]), int(r["bytes"])) for r in rows if r["image"] == im and r["long_edge"] == s and r["codec"] == "webp")
        if not a:
            continue
        a = a[0]; t = float(a["ssimulacra2"])
        wb = None
        for x, y in zip(w, w[1:]):
            if x[0] <= t <= y[0]:
                f = (t - x[0]) / (y[0] - x[0]) if y[0] != x[0] else 0
                wb = x[1] + f * (y[1] - x[1])
        ratio = f"{int(a['bytes'])/wb:.2f}" if wb else "out of range"
        print(f"{im} | {s} | {float(a['encode_ms']):.0f} | {a['bytes']} | {t:.1f} | {wb and round(wb)} | {ratio}")
