# Page fixtures: licensing

The directories here contain snapshots of third-party web pages and their
resources (HTML, CSS, images, fonts, SVG files), recorded for offline
tests (see [docs/testing.md](../../docs/testing.md)). They are not swb's
work, swb's MIT License does not apply to them, and they are not part of
swb binaries. Each snapshot keeps the license of its source:

| Fixture | Source | License of the content |
|---------|--------|------------------------|
| `senko-net` | https://senko.net/ | Content of the site owner (the project owner). |
| `hacker-news` | https://news.ycombinator.com/ | Content of Y Combinator and of the users who posted it; Hacker News terms of use. |
| `wikipedia-web-browser` | https://en.wikipedia.org/wiki/Web_browser | Text under CC BY-SA 4.0 (Wikipedia contributors); images and other media under their own licenses (see each file's page on Wikimedia Commons); MediaWiki styles and scripts under the licenses of the MediaWiki project. |
| `ars-technica` | https://arstechnica.com/ | Content of Condé Nast (Ars Technica) and its authors; Ars Technica terms of use. Photos are replaced by placeholders and commercial fonts by DejaVu Sans (`just substitute`). |
| `bbc` | https://www.bbc.com/ | Content of the BBC; BBC terms of use. Photos are replaced by placeholders and commercial fonts by DejaVu Sans (`just substitute`). |
| `craigslist-posting` | https://www.craigslist.org/view/d/san-francisco-halloween-costume-anna/oDaX2VtmaDQQtbwFiCrkqH | Content of craigslist and of the user who posted it; craigslist terms of use. Photos are replaced by placeholders (`just substitute`). |
| `github-swb` | https://github.com/senko/swb (the page with JavaScript off, captured 2026-10-22) | Content of the repository's owner (the project owner); GitHub's markup and style sheets (Primer, MIT License) and GitHub's terms of use. The avatar is a placeholder (`just substitute`). |
| `osm-zagreb` | https://www.openstreetmap.org/ (the page with JavaScript off, captured 2026-11-17) | Markup, style sheets and texts of the OpenStreetMap website (source: openstreetmap-website, GPL-2.0); the Bootstrap and Bootstrap Icons style sheets (MIT), the Leaflet style sheet (BSD-2-Clause) and the MapLibre GL style sheet (BSD-3-Clause); the OpenStreetMap logo, CC BY-SA 2.0, by Ken Vermette (the license is from the OpenStreetMap Foundation's logo page, not from the fixture: the copyright page of the site is not in it). No map data and no tiles: the map needs JavaScript. The icon font is replaced by DejaVu Sans and the tracking pixel by a placeholder (`just substitute`). |
| `videojs` | https://videojs.org/ (the page with JavaScript off, captured 2026-11-20) | Markup, style sheets and texts of the Video.js website; the Tailwind CSS style sheet (MIT License); IBM Plex Mono and Instrument Sans (SIL Open Font License 1.1). The thumbnail of the player is a placeholder and the two commercial display fonts are replaced by DejaVu Sans (`just substitute`). No video. |
| `senko-clock` | https://senko.net/clock/ (JavaScript off; also `fixtures/js/senko-clock`, JavaScript on) | Content of the site owner (the project owner). |
| `super-on-and-off-road` | https://iso3200.net/super-on-and-off-road/ (JavaScript off; also `fixtures/js/super-on-and-off-road`, JavaScript on) | The racing game of its author, included with the author's permission and attribution; see `ATTRIBUTION.md` in both directories and [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md). |
| `senko-rts` | https://senko.net/vibecode-bench/2026/rts-opus-5.5.html (JavaScript off; also `fixtures/js/senko-rts`, JavaScript on) | Content of the site owner (the project owner). |
| `sunvale` | https://senko.net/vibecode-bench/2026/voxel-gpt-6.3-astra.html (JavaScript off; also `fixtures/js/sunvale`, JavaScript on; captured 2026-12-20) | Content of the site owner (the project owner): one HTML file with its script and an embedded WOFF2 font ("Vale", in a `data:` URL). |
| `youtube-watch` | https://www.youtube.com/watch?v=9RKrSF9d2SE (the page with JavaScript off, captured 2026-12-10) | Markup, style sheets and texts of YouTube and of the Google sign-in pages that the page loads; YouTube terms of service. Roboto is kept (a free font); Google Sans is replaced by DejaVu Sans and the raster images by placeholders (`just substitute`). The YouTube and Google names and logos are marks of Google. No video. |

The `reference/` files (Chromium's box dumps and screenshots) are derived
from these snapshots.
