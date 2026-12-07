"""Mix-weighted AVIF bytes vs WebP bytes interpolated to each AVIF thumbnail's score.
python3 matched_mix.py matrix.csv speed quality ladder"""
import csv, sys
sys.path.insert(0, "")
rows = list(csv.DictReader(open(sys.argv[1])))
sp, q, ladder = sys.argv[2], sys.argv[3], sys.argv[4].split(",")
MIX = {"phone-12mp.jpg": 0.60, "camera-24mp.jpg": 0.10, "large-45mp.jpg": 0.05, "small-1280.jpg": 0.15,
       "screenshot.png": 0.05, "alpha-small.png": 0.03, "alpha-photo-31mp.png": 0.01, "logo-alpha.png": 0.01}
ta = tw = 0.0
for im, wgt in MIX.items():
    for s in ladder:
        a = [r for r in rows if r["image"] == im and r["long_edge"] == s and r["codec"] == "avif" and r["speed_or_method"] == sp and r["quality"] == q][0]
        t = float(a["ssimulacra2"])
        pts = sorted((float(r["ssimulacra2"]), int(r["bytes"])) for r in rows if r["image"] == im and r["long_edge"] == s and r["codec"] == "webp")
        wb = None
        for x, y in zip(pts, pts[1:]):
            if x[0] <= t <= y[0]:
                f = (t - x[0]) / (y[0] - x[0]) if y[0] != x[0] else 0
                wb = x[1] + f * (y[1] - x[1])
        if wb is None:
            wb = pts[0][1] if t < pts[0][0] else pts[-1][1]
            print("clipped", im, s)
        ta += wgt * int(a["bytes"]); tw += wgt * wb
print(f"avif {ta/1024:.1f} KiB/item, matched webp {tw/1024:.1f} KiB/item, ratio {ta/tw:.3f}")
