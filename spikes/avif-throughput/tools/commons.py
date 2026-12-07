import json, sys, urllib.parse, urllib.request
UA = {"User-Agent": "hoard-benchmark-spike/0.1 (image codec benchmark)"}
def api(params):
    params = dict(params, format="json", formatversion="2")
    url = "https://commons.wikimedia.org/w/api.php?" + urllib.parse.urlencode(params)
    return json.load(urllib.request.urlopen(urllib.request.Request(url, headers=UA)))
q = sys.argv[1]; n = sys.argv[2] if len(sys.argv) > 2 else "10"
r = api({"action": "query", "generator": "search", "gsrsearch": q, "gsrnamespace": 6, "gsrlimit": n,
         "prop": "imageinfo", "iiprop": "size|mime|url|extmetadata", "iiextmetadatafilter": "LicenseShortName|Artist"})
for p in r.get("query", {}).get("pages", []):
    ii = p["imageinfo"][0]; md = ii.get("extmetadata", {})
    print(f'{ii["width"]}x{ii["height"]} {ii["size"]/1e6:.1f}MB {ii["mime"]} [{md.get("LicenseShortName",{}).get("value")}] {p["title"]}\n    {ii["url"]}')
