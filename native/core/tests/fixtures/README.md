# DR fixtures

Real answers of DR's **anonymous** API, trimmed to a few rows/items each (a few KB), for the snapshot tests in
`../snapshots.rs`. No login, token or personal data: the requests carry none, and the CDN session tokens inside DR's
HLS URLs (`aka_me_session_id`, `aka_sign`, ...) are replaced by `TOKEN`.

| file | DR call | parser |
|---|---|---|
| `page_home.json`, `page_series.json`, `page_episode.json` | `/page?path=…` (home, a series, an episode) | `api::catalog::to_page` |
| `next.json` | `/items/622108/next` | `catalog::parse_next` |
| `channels.json`, `event_channel.json` | `/lists/155156`, `/items/192100` | `schedules::parse_channels` |
| `schedules.json` | `/schedules?channels=…` (the day of the refresh) | `schedules::parse_schedules` |
| `search.json` | `/v2/search?term=matador` | `search::parse_search` |
| `videos_encrypted.json` | `/items/626929/videos` (PlayReady-labelled, AES-128 fMP4 HLS) | `playback::to_playback` |
| `videos_clear.json` | `/items/622108/videos` (unencrypted, Danish subtitles) | `playback::to_playback` |
| `master_*.m3u8`, `media_encrypted.m3u8` | the HLS masters/variant of those titles | `hls`, `playback::parse_master` |
| `subtitles_*.vtt` | the WebVTT files of those titles | `subtitles::parse_vtt` |

## Refresh

From `native/`, on a Danish IP (DR geo-blocks streams elsewhere):

    python3 core/tests/fixtures/refresh.py
    cargo insta review          # or: INSTA_UPDATE=always cargo test -p justin-dr-core --test snapshots

A snapshot that fails after a refresh **means DR changed its format** (or the catalogue moved on: home-page rows,
schedules and titles change daily, so expect a data-only diff then). Read the diff: a field that is now empty or
missing is a parser to fix; changed text is only new data and can be accepted. Titles 626929 and 622108 may
disappear from DR: pick others in `refresh.py` (`ENCRYPTED_TITLE`, `CLEAR_TITLE`) and update `ENCRYPTED_MASTER` /
`CLEAR_MASTER` in `snapshots.rs`.
