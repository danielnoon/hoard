"""Single-thread cost per item for a ladder and setting, per source and for a stated mix.
python3 estimate.py matrix.csv <codec> <speed_or_method> <quality> <ladder e.g. 256,512>"""
import csv, sys
rows = list(csv.DictReader(open(sys.argv[1])))
codec, sp, q, ladder = sys.argv[2], sys.argv[3], sys.argv[4], [int(x) for x in sys.argv[5].split(",")]
MIX = {  # assumed library mix, fractions of items
    "phone-12mp.jpg": 0.60,
    "camera-24mp.jpg": 0.10,
    "large-45mp.jpg": 0.05,
    "small-1280.jpg": 0.15,
    "screenshot.png": 0.05,
    "alpha-small.png": 0.03,
    "alpha-photo-31mp.png": 0.01,
    "logo-alpha.png": 0.01,
}
tot = 0.0
for im, w in MIX.items():
    rr = [r for r in rows if r["image"] == im]
    first = rr[0]
    long = max(int(first["src_w"]), int(first["src_h"]))
    cost = float(first["decode_ms"])
    out_b = 0
    for le in ladder:
        eff = le if le < long else max(x for x in {int(r["long_edge"]) for r in rr})
        m = [r for r in rr if int(r["long_edge"]) == eff and r["codec"] == codec and r["speed_or_method"] == sp and r["quality"] == q]
        if not m:
            print("missing", im, le); continue
        cost += float(m[0]["resize_ms"]) + float(m[0]["encode_ms"])
        out_b += int(m[0]["bytes"])
    tot += w * cost
    totb = globals().get("totb", 0) + w * out_b
    globals()["totb"] = totb
    print(f"{im}: {cost:.0f} ms/item, {out_b/1024:.1f} KiB/item")
print(f"mix-weighted single-thread cost: {tot:.0f} ms/item, {totb/1024:.1f} KiB/item")
