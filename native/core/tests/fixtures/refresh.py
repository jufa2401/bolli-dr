#!/usr/bin/env python3
"""Refresh the DR fixtures of the justin-dr-core snapshot tests from DR's live, ANONYMOUS API and trim them hard.

    python3 core/tests/fixtures/refresh.py        (from native/)
    cargo insta review                            (or INSTA_UPDATE=always cargo test -p justin-dr-core --test snapshots)

Needs a Danish IP (DR geo-blocks the streams). Only anonymous requests are made: no token, no cookie, no login.
The CDN session tokens inside DR's HLS URLs (aka_me_session_id, aka_sign, ...) are replaced by placeholders.
"""
import gzip, json, os, re, urllib.request, urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
CDN = "https://production-cdn.dr-massive.com/api"
PROD = "https://production.dr-massive.com/api"
PAGE = "item_detail_expand=all&list_page_size=24&max_list_prefetch=3&device=web_browser&lang=da&ff=idp%2Cldp%2Crpt&geoLocation=dk&isDeviceAbroad=false&sub=Anonymous&segments=drtv%2Coptedout"
SHORT = "device=web_browser&lang=da&sub=Anonymous&segments=drtv%2Coptedout"
VIDEOS = "delivery=stream%2Cprogressive&resolution=HD-1080&device=hbbtv&sub=Anonymous&lang=da"
ENCRYPTED_TITLE = "626929"  # fails on the TV when the proxy does not decrypt: PlayReady-labelled, AES-128 fMP4
CLEAR_TITLE = "622108"
SERIES_PATH = "/serie/pagten_625273"
EPISODE_PATH = "/episode/frank-and-kastaniegaarden_-klar-laeg-an-skyd_622108"


def get(url):
    req = urllib.request.Request(url, headers={"Accept-Encoding": "gzip", "User-Agent": "justin-dr-fixtures"})
    with urllib.request.urlopen(req, timeout=30) as r:
        data = r.read()
        return (gzip.decompress(data) if r.headers.get("Content-Encoding") == "gzip" else data).decode("utf-8")


def trim_lists(v, keep=2):
    """Every `items` list is cut to its first `keep` entries, at any depth"""
    if isinstance(v, dict):
        return {k: (trim_lists(x, keep)[:keep] if k == "items" and isinstance(x, list) else trim_lists(x, keep)) for k, x in v.items()}
    if isinstance(v, list):
        return [trim_lists(x, keep) for x in v]
    return v


def trim_page(p):
    entries = p.get("entries", [])
    with_items = [e for e in entries if e.get("type") == "ListEntry" and e["list"].get("items")]
    paged = [e for e in entries if e.get("type") == "ListEntry" and not e["list"].get("items") and e["list"]["paging"].get("next")]
    custom = [e for e in entries if e.get("type") == "CustomEntry"]
    live = [e for e in entries if str(e.get("template", "")).startswith("DREPG")]
    p["entries"] = with_items[:2] + paged[:1] + custom[:1] + live[:1]
    return trim_lists(p)


def trim_search(s):
    for k, v in s.items():
        if isinstance(v, dict) and "items" in v:
            v["items"] = v["items"][:2]
    return s


def scrub(text):
    return re.sub(r"(aka_me_session_id|aka_me_pasthr|aka_sign)=[^&\"\s]+", r"\1=TOKEN", text)


def trim_media(text):
    head, segs, cur = [], [], []
    for line in text.splitlines():
        if line.startswith("#EXTINF"):
            cur = [line]
        elif cur and not line.startswith("#"):
            segs.append(cur + [line])
            cur = []
        elif not segs and line.strip():
            head.append(line)
    return scrub("\n".join(head + [l for s in segs[:6] for l in s] + ["#EXT-X-ENDLIST"]) + "\n")


def trim_vtt(text, cues=8):
    blocks = text.replace("\r\n", "\n").split("\n\n")
    return "\n\n".join(blocks[: cues + 1]).rstrip("\n") + "\n"


def write(name, data):
    text = data if isinstance(data, str) else json.dumps(data, ensure_ascii=False, separators=(",", ":")) + "\n"
    with open(os.path.join(HERE, name), "w", encoding="utf-8") as f:
        f.write(text)
    print(f"{name:34} {len(text):6} B")


def main():
    page = lambda path: json.loads(get(f"{CDN}/page?path={urllib.parse.quote(path, safe='')}&{PAGE}"))
    write("page_home.json", trim_page(page("/")))
    write("page_series.json", trim_page(page(SERIES_PATH)))
    write("page_episode.json", trim_page(page(EPISODE_PATH)))
    write("next.json", trim_lists(json.loads(get(f"{CDN}/items/{CLEAR_TITLE}/next?{SHORT}"))))
    channels = json.loads(get(f"{CDN}/lists/155156?page_size=24&sub=Anonymous&device=web_browser&lang=da"))
    channels["items"] = channels["items"][:3]
    write("channels.json", channels)
    write("event_channel.json", json.loads(get(f"{CDN}/items/192100?sub=Anonymous&device=web_browser&lang=da")))
    import datetime
    now = datetime.datetime.now(datetime.timezone.utc)
    sched = json.loads(get(f"{CDN}/schedules?channels=20875%2C20876&date={now:%Y-%m-%d}&hour={now:%H}&duration=6&device=web_browser&lang=da"))
    sched = sched[:2]
    for b in sched:
        b["schedules"] = b["schedules"][:2]
    write("schedules.json", sched)
    write("search.json", trim_search(json.loads(get(f"{CDN}/v2/search?term=matador&sessionId=fixture&include=tv%2Cmovies&group=true&max_results=24&device=web_browser&lang=da&sub=Anonymous&segments=drtv%2Coptedout"))))
    enc = json.loads(get(f"{PROD}/items/{ENCRYPTED_TITLE}/videos?{VIDEOS}"))
    write("videos_encrypted.json", enc)
    clear = json.loads(get(f"{PROD}/items/{CLEAR_TITLE}/videos?{VIDEOS}"))
    write("videos_clear.json", clear)
    enc_master = enc[0]["url"]
    master = get(enc_master)
    write("master_encrypted.m3u8", scrub(master))
    top = [l for l in master.splitlines() if l and not l.startswith("#") and "video_5500." in l][0]
    write("media_encrypted.m3u8", trim_media(get(urllib.parse.urljoin(enc_master, top))))
    write("master_clear.m3u8", scrub(get(clear[0]["url"])))
    write("subtitles_foreign.vtt", trim_vtt(get(enc[0]["subtitles"][0]["link"])))
    write("subtitles_danish.vtt", trim_vtt(get(clear[0]["subtitles"][0]["link"])))


if __name__ == "__main__":
    main()
