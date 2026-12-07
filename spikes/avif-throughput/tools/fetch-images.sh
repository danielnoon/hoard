#!/bin/bash
# Downloads the spike's CC0 / public-domain test originals from Wikimedia Commons.
set -eu
D=/tmp/claude-1000/s/897977967926/scratchpad/images
mkdir -p "$D"
UA='hoard-benchmark-spike/0.1 (image codec benchmark)'
B=https://upload.wikimedia.org/wikipedia/commons
dl() { curl -sSfL -A "$UA" -o "$D/$1" "$2"; echo "ok $1"; sleep 1; }
dl small-1280.jpg "$B/thumb/9/9a/Mam%C3%B5es.jpg/1280px-Mam%C3%B5es.jpg"
dl phone-12mp.jpg "$B/c/cc/Mill_Creek_Canyon_Earthworks%2C_Double_Ring_Pond_-_2.jpg"
dl camera-24mp.jpg "$B/e/e0/Man_playing_an_acoustic_brazilian_guitar_%28Viol%C3%A3o%29_on_Marco_Zero_Square%2C_Refice%2C_Pernambuco%2C_Brazil.jpg"
dl large-45mp.jpg "$B/c/c2/Jacques-Cartier_River_rapids_below_the_Montagne_de_la_Sautauriski.jpg"
dl alpha-photo-31mp.png "$B/1/10/Ficus_lyrata_indoor_house_second_floor_Transparent_-_July_2026.png"
dl alpha-small.png "$B/2/2f/Little_white_dog_on_transparent_background_PNG.png"
dl screenshot.png "$B/0/00/Wikidata_screenshot_add_reference_choose_ref_type_2025_en.png"
dl logo-alpha.png "$B/9/9e/Wikimania_2024_logo_%28transparent_background%2C_blue%29.png"
file "$D"/* | cut -c1-160
du -sh "$D"
