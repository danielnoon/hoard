# spike-avif-throughput (kept in history only)

The throwaway benchmark behind `docs/design/server.md` § Measured thumbnail cost, with
its raw results, run on 2026-12-06. It is committed once so the numbers can be
re-checked, and deleted in the next commit.

- `src/main.rs`: `matrix` (single-thread decode, resize, encode and SSIMULACRA2 per
  source, size and setting) and `throughput` (items per second and peak memory with N
  workers). Build with `--release`; `--no-default-features` leaves out rav1e's assembly.
- `results/matrix.csv`: the full matrix. Rows for WebP q20–q55 were appended from a
  second run (also in `matrix-webp-low.csv`), so their decode and resize columns come
  from that run.
- `results/throughput.txt`, `scaling.txt`, `asm-compare.txt`, `asm-target*.csv`: the
  throughput sweeps and the comparison without assembly. `load-matrix.log` is the load
  average during the matrix.
- `tools/`: the run scripts and the analysis (`analyse.py`, `per_image.py`,
  `estimate.py`, `matched_mix.py`). Paths in them point at the session scratchpad.

## Sources

All from Wikimedia Commons, CC0 as stated on each file page, downloaded by
`tools/fetch-images.sh` and not committed.

| Name here | Pixels | Bytes | Commons file |
|---|---|---|---|
| small-1280.jpg | 1280×960 | 0.5 MB | Commons' 1280 px rendering of `File:Mamões.jpg` |
| phone-12mp.jpg | 4032×3024 | 5.7 MB | `File:Mill Creek Canyon Earthworks, Double Ring Pond - 2.jpg` |
| camera-24mp.jpg | 6000×4000 | 12.1 MB | `File:Man playing an acoustic brazilian guitar (Violão) on Marco Zero Square, Refice, Pernambuco, Brazil.jpg` |
| large-45mp.jpg | 8256×5504 | 54 MB | `File:Jacques-Cartier River rapids below the Montagne de la Sautauriski.jpg` |
| alpha-photo-31mp.png | 5401×5722 RGBA | 15.1 MB | `File:Ficus lyrata indoor house second floor Transparent - July 2026.png` |
| alpha-small.png | 1028×1370 RGBA | 0.6 MB | `File:Little white dog on transparent background PNG.png` |
| screenshot.png | 2438×1254 RGBA | 0.3 MB | `File:Wikidata screenshot add reference choose ref type 2025 en.png` |
| logo-alpha.png | 4020×1601 RGBA | 0.1 MB | `File:Wikimania 2024 logo (transparent background, blue).png` |
