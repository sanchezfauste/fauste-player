# Remote control API

The HTTP/JSON API lets other programs read and operate Fauste Player: a
web page, a phone app, a station's automation. The design is the
[remote control spec](../superpowers/specs/2026-10-01-remote-control-design.md).
This page describes what is implemented: reading, operating and editing
over HTTP, live events over Server-Sent Events, OSC, and Settings → Remote.
Automation (the Log and the Music fill) is reached as the
[automation remote spec](../superpowers/specs/2026-12-02-automation-remote-control-design.md)
describes: the two columns are players, plus the resources under
`/automation` (see [Automation](#automation)).

**Changes in 0.16 (breaking, no client used the API yet):** `/players`
lists the Log and the Music fill with a `role`, and their `position` is
`null`; `playlist` is `null` for the Log; a Log's `next` may have
`entry: null`; `/playlists` lists the Music fill's list with
`role: "music_fill"`. OSC's numbered addresses still count only the
numbered players.

## Overview

- Base path `/api/v1`. Bodies and answers are JSON (`application/json`,
  UTF-8). Request bodies must be JSON **objects**.
- Resources are addressed by the model's ids, `u64` numbers that persist
  across restarts. A path id that is not a number names nothing: `404`.
- Requests that act answer `202 Accepted` with `{"revision": n}`.
  `revision` is the conductor's model version, which rises with every model
  change. The command is queued, and its effect shows in the next reads.
- **Same rules as the console.** Every request becomes the commands the
  interface would send. A transport action whose button is greyed out
  (availability, R28) is refused with `409`, and so is a player CUE, a
  `cue-entry` or a cart cue without a Cue route; one that would start a pre-listen on a sounding on-air output (the console would ask, on-air pre-listen spec CA6) is refused with `409 cue_on_air` unless the body says `"force": true`. The commands are then applied to
  a copy of the current snapshot (a dry run): a refusal there is answered
  `404` (an unknown id) or `409` with the model's reason, and nothing is
  queued. A refusal is still possible if another operator changes the state
  between the snapshot and the conductor applying the command. The interface
  then shows its usual notice. The same race applies to `cue_on_air`: if
  something starts on the on-air output after the check, the command reaches
  the model, which asks on the console instead (nothing goes on air); the
  remote client has already been answered `202`. MIDI has the same window.
- **Desired values.** On/off settings take the value wanted (`{"on": true}`).
  If it is already in that state, nothing is sent and the answer is still
  `202`. Otherwise an idempotent model command (`SetCue`, …) is sent. It is
  resolved when the conductor applies it, so a retried request, or two
  clients asking for the same value at once, never undo each other.
- **Volume** is fader travel `0.0`–`1.0`, with the on-screen fader's curve:
  `dB = 192 × (travel^(1/8) − 1)`, 0 dB at `1.0` and silence at `0.0` (`0.9`
  is about −2.5 dB, `0.5` about −15.9 dB, `0.1` about −48 dB). Before
  version 0.8 the curve was linear in dB over 60 dB, so a client that
  computes dB from a travel must use the new law.

## Resources

**Player**

| Field | Meaning |
|---|---|
| `id` | Player id |
| `role` | `player`, `log` (the Log column: Play on it starts automation) or `music_fill` |
| `position` | 1-based, in display order, for `player`; `null` for `log` and `music_fill` (not numbered) |
| `transport` | `stopped`, `playing` or `paused` |
| `fading`, `stop_after_current` | Booleans |
| `mode` | `single` or `continuous` |
| `fader` | Fader travel 0–1 |
| `fader_locked` | `true` while the fader is held at 100 % because the player's Main output is bit-perfect; such a player also starts every track hard, without a crossfade |
| `playlist` | Id of the playlist shown in the player; `null` for the Log, whose day is `/automation/log` |
| `current`, `next` | `null` or `{entry, track}`. For the Log, `current` is the Music fill's song while a music fill row is current; `next` is the next row of the block on air, else the Log's next item's track, with `entry: null` while its block is not loaded |
| `cue` | `null` or `{entry}` (pre-listening) |
| `elapsed_secs`, `remaining_secs` | As the countdown computes them: the position in track seconds, and cue-out minus it. `null` without a current entry |
| `normalization` | `null` while the player is stopped; otherwise `{gain_db, status}`, the loudness normalization the current entry started with (see below) |

**Normalization** (loudness normalization spec N23): `gain_db` is the fixed
gain in dB (0 for every status but the two `applied`/`limited_*` ones) and
`status` one of `applied`, `limited_true_peak` (a boost held back by the
true-peak ceiling), `limited_max_boost` (held back by the maximum boost),
`off` (normalization is off), `excluded` (the track is excluded),
`not_measured` (no measurement yet), `silent` (nothing above the gate) or
`bit_perfect` (the output is bit-perfect, so the source plays at unity
gain). A source keeps the gain it started with while it plays: a change of
the settings, the measurement or the edit applies to the next one. The value
is the gain the source was started with (for a scheduled transition, the one
the engine reports having started). `config.loudness` itself is not
exposed: station configuration stays local.

The Log is shown as the desktop header shows it: `transport` is
`playing` while a Log row is on air or a music fill row is current,
`paused` while the Log paused, else `stopped`; `stop_after_current` is the
Log's Stop at end.

**Playlist summary:** `id`, `role` (`playlist`, or `music_fill` for the
Music fill's list), `name`, `entry_count`. **Playlist:** the
summary plus `entries`, each with `id`, `track`, `repeat`, `stop_after`,
`on_air` (ids of players playing it), `next_on` (players that will play it
next) and `cued_on` (players pre-listening it).

**Track**

| Field | Meaning |
|---|---|
| `id`, `title`, `artist`, `album`, `duration_secs` | |
| `kind` | `music`, `jingle`, `effect`, `ad`, `voice` or `hourly_id` |
| `file_state` | `ok`, `missing` or `unreadable` |
| `analyzed` | Whether background analysis has finished |
| `format` | `null` or `{sample_rate, channels, bits, bitrate}`; `bitrate` is the average bit rate in bit/s, `null` when unknown (an older analysis until the bit-rate-only pass reads it, or a file that reports none) and for DSD |
| `markers` | `cue_in`, `intro_end`, `outro_start`, `segue_start`, `cue_out`, each `null` or `{secs, source}` with `source` `auto` or `manual` |
| `loudness` | `null` until the analysis measured the file; otherwise `{integrated_lufs, true_peak_dbtp}`, with `integrated_lufs` `null` for a silent file |
| `loudness_edit` | `{excluded, trim_db}`: the operator's per-track setting (`PUT /tracks/{id}/loudness`) |

The file path is never exposed.

**Cartwall:** `shown_page`, `pages` (each `id`, `name`, `rows`, `cols`,
`carts`), `playing` (in firing order: `cart`, `elapsed_secs`,
`remaining_secs`, `normalization` as for a Player, never `null`) and `cue` (`null` or a cart id). **Cart:** `id`, `index`
(row-major, 0-based in its page), `name`, `kind` (`jingle`, `effect` or
`spot`), `looped`, `exclusive`, `color` (`null` or `red`, `orange`, `amber`,
`green`, `teal`, `blue`, `violet`, `pink`), `track` (`null` or a Track).

**State:** `revision`, `players`, `playlists` (summaries) and `cartwall`.

## Routes

### Reading

| Method and path | Returns |
|---|---|
| `GET /state` | State |
| `GET /players` | Players, in display order: the Log and the Music fill first, then the numbered players. The Log's own list is never served: `/playlists` leaves it out and `/playlists/{id}` answers 404 for it (its day is `/automation/log`) |
| `GET /players/{id}` | Player |
| `GET /playlists` | Playlist summaries |
| `GET /playlists/{id}` | Playlist |
| `GET /tracks/{id}` | Track |
| `GET /tracks/{id}/cover` | The cover thumbnail, `image/png` |
| `GET /tracks/{id}/peaks[?buckets=n]` | `{bucket_secs, full_scale: 32767, peaks: [[min, max, rms], …]}`; with `buckets`, at most `n` buckets, each merging a whole group (lowest min, highest max, RMS of the RMS): a 4 h recording has 1.44 million buckets of 10 ms |
| `GET /cartwall` | Cartwall |
| `GET /events` | The event stream (see [Events](#events-sse)) |

The cover and peaks come from the interface's media cache, or else from the
analysis cache on disk. A track not analysed yet answers `404 not_analyzed`
and is never analysed for a request. A track the model calls analysed but
whose cache has no entry of the current analysis version (one an earlier
version analysed that no player shows) is analysed when asked, once at a
time, on a thread at the analysis pool's low priority, and the result is
cached; the model keeps what it had until the operator asks for the new
analysis. The request waits for it (there is no timeout, and a client that
disconnects does not stop it). An analysed track without a cover, whose
file is missing, or whose file cannot be decoded, answers `404 not_found`.

### Operating

| Method and path | Body | Effect |
|---|---|---|
| `POST /players/{id}/play` | — | Play/Next |
| `POST /players/{id}/pause` | — | Pause / resume |
| `POST /players/{id}/stop` | — | Stop |
| `POST /players/{id}/fade-stop` | — | Fade stop |
| `POST /players/{id}/restart` | — | Back to the current entry's cue-in (R23) |
| `POST /players/{id}/previous` | — | Back to the previous entry (R24) |
| `PUT /players/{id}/cue` | `{"on": bool, "force": bool?}` | Pre-listen the next entry, or stop pre-listening. `force` (default false) starts it even on a sounding on-air output; the pre-listen is then confirmed and is not stopped when something starts there |
| `PUT /players/{id}/next` | `{"entry": id}` | Choose the next entry. The entry on air is accepted: it plays once more from its cue-in when the current pass ends |
| `POST /players/{id}/cue-entry` | `{"entry": id, "force": bool?}` | Pre-listen an entry; `force` as for `cue` |
| `POST /players/{id}/seek` | `{"secs": f64}` | Seek within the cue range of what is playing; on a stopped player, set where Play starts the next entry (rule 3a), before its cue-out; a start before its cue-in is raised to the cue-in, as on the local wave. `400` outside the range (on a stopped player: at or after the cue-out or not a number); `409` when there is nothing to seek or, on a stopped player, when the next entry's file is missing or unreadable |
| `PUT /players/{id}/volume` | `{"fader": f32}` | Fader travel 0–1. On a player whose fader is locked (`fader_locked`), a value below 1 is `409 unavailable` with the model's reason; exactly 1 is accepted and changes nothing |
| `PUT /players/{id}/mode` | `{"mode": "single" \| "continuous"}` | |
| `PUT /players/{id}/stop-after-current` | `{"on": bool}` | `409` in single mode unless the current entry repeats |
| `PUT /players/{id}/playlist` | `{"playlist": id}` | Show that playlist in the player |
| `PUT /entries/{id}/repeat` | `{"on": bool}` | R26 |
| `PUT /entries/{id}/stop-after` | `{"on": bool}` | R27 |
| `POST /carts/{id}/fire` | — | As the cart button: fires it, or stops it if it plays |
| `POST /carts/{id}/stop` | — | |
| `PUT /carts/{id}/cue` | `{"on": bool, "force": bool?}` | Pre-listen a cart; `force` as for a player's `cue` |
| `POST /cartwall/stop-all` | — | |
| `PUT /cartwall/shown` | `{"page": id}` | Show a cart page |

The Log and the Music fill take these routes like any player; the model
gives them their automation meaning (Play on the Log starts automation;
Pause, Stop, Fade stop and Stop at end stop it). On the Log, `next` is
`409 use_automation_next` (its next is an item: `PUT /automation/next`)
and `previous` is unavailable; neither automation player shows another
playlist (`409`). The Music fill's list cannot be renamed or deleted
(`409 filler_playlist`); its rows follow the model's rules (rows the fill
generated may be replaced).

On a player whose Main output is bit-perfect, `play` and `previous` are
accepted as usual and start the track hard, without a crossfade
(bit-perfect rate and fader spec BR16). Neither protocol has a separate
crossfade operation.

### Editing

Editing reuses tracks already loaded: an inserted entry or a cart refers
to the same library track, with its markers and analysis
(`InsertTracks`, `EditCart`). Files cannot be added remotely. A page or
cart edit is a single command, so a full queue (`503`) never leaves it
half applied.

| Method and path | Body | Effect |
|---|---|---|
| `POST /playlists` | `{"name"}` | Create a playlist |
| `PATCH /playlists/{id}` | `{"name"}` | Rename it |
| `DELETE /playlists/{id}` | — | Delete it (refused while it is on air) |
| `POST /playlists/{id}/entries` | `{"track": id, "index": n}` | Insert a loaded track; an index past the end is the end |
| `DELETE /entries/{id}` | — | Remove an entry (refused while on air) |
| `POST /entries/{id}/move` | `{"playlist": id, "index": n}` | Move it, also to another playlist (allowed while on air: only removal is refused, rule 13) |
| `POST /entries/{id}/duplicate` | — | Duplicate it |
| `POST /cartwall/pages` | `{"name"}` | Create a cart page |
| `PATCH /cartwall/pages/{id}` | `{"name"?, "rows"?, "cols"?}` | Rename or resize it, within `limits.max_cart_rows` and `limits.max_cart_cols` |
| `DELETE /cartwall/pages/{id}` | — | Delete it |
| `PUT /cartwall/pages/{id}/carts/{index}` | `{name, kind, looped, exclusive, track: id \| null, color?: name \| null}` | Set up a cart; `kind` is `jingle`, `effect` or `spot`. Keeping its track does not stop it; a new track or `null` does (C8). `color` is one of the Cart's colour names; `null` removes the colour and leaving it out keeps it; another value (an upper-case name included) is `400` (cart colour spec CC9) |
| `PUT /tracks/{id}/markers/{kind}` | `{"secs": f64 \| null}` | Set a marker by hand, or with `null` let analysis fill it again; `kind` is `cue-in`, `intro-end`, `outro-start`, `segue-start` or `cue-out` |
| `POST /tracks/{id}/markers/reset` | — | Drop every manual marker and analyse again |
| `PUT /tracks/{id}/loudness` | `{"excluded": bool, "trim_db": f32}` | Exclude the track from loudness normalization, or trim its gain (loudness normalization spec N24). Both fields are required; another field or a wrong type is `400`; a trim beyond ± `loudness.max_trim_db` or not a number is `409 unavailable` with the model's reason, so a client that echoes a stored trim set before the maximum was lowered must limit it first. Allowed while the track plays: it applies the next time the track is loaded |

Names are trimmed and must not be empty.

### Automation

Times are local, as the desktop shows them: `YYYY-MM-DDTHH:MM:SS`
without an offset; dates `YYYY-MM-DD`. Without automation (no Log yet)
these routes answer `404`.

| Method and path | Body | Returns or does |
|---|---|---|
| `GET /automation` | — | `{revision, log_player, music_fill_player, running, stop_at_end, mode, on_air, fill_current, next, next_block, fill_rotation, starved}`: `on_air` is the item on air for the Log (`{date, block, index}`) or `null`; `next` is `{date, block, index, by_hand, starts_at, kind, track}` (`kind` `track`, `category` or `music_fill`); `next_block` is `{date, block, start}`; `fill_rotation` is the rotation the Music fill plays (`{id, name}`, the default one when none was chosen) |
| `GET /automation/log` | — | `{revision, rows}`: the Log column's rows, yesterday's last block to tomorrow's first. A row is `{"type": "block", date, block, start, origin, status, total_secs, overrun_secs, count}` or `{"type": "item", date, block, index, kind, track, category, rotation, length_secs, time_critical, status, starts_at, late, nothing_to_play}`; `status` is `aired`, `on_air`, `next`, `missed` or `coming`; `origin` is `template`, `changed` or `date_only` |
| `GET /automation/log/{date}` | — | One date's Log, as the Automation window builds it, for any date |
| `PUT /automation/next` | `{"date", "block": id, "index": n, "revision"?: n}` | The Log's next item, chosen by hand (an item of yesterday, today or tomorrow); an item that does not exist is `404`. With `revision`, a model that changed since is `409 stale` and nothing changes |
| `DELETE /automation/next` | — | The Log's next follows the clock again |
| `GET /rotations` | — | `[{id, name, default}]` |
| `PUT /automation/rotation` | `{"rotation": id \| null}` | The rotation the Music fill plays; `null` is the default |
| `POST /automation/log/{date}/edits` | one edit, plus `"revision"?: n` | Edits that date's Log as the desktop Log does. The body is one of `{"insert": {"block", "index", "items": [{"track": id, "time_critical"?: bool} \| {"category": id, "time_critical"?: bool} \| {"music_fill": rotation_id}]}}`, `{"remove": {"block", "index"}}`, `{"move": {"from": {"block", "index"}, "to": {"block", "index"}}}` (also to another block), `{"hard_start": {"block", "index", "on"}}`, `{"set_start": {"block", "start": "HH:MM:SS"}}`, `{"add_block": {"start": "HH:MM:SS"}}`, `{"remove_block": {"block"}}` or `{"revert": {"block"}}` (back to the template). Today and later only (`409 past_date`); the row on air and the rows before it cannot change (`409 row_locked`); an unknown block, item, track, category or rotation is `404`; an empty insert, a bad time or date, more than one edit, an unknown key or an item field of another kind (`time_critical` on a `music_fill`) is `400`; a stale `revision` is `409 stale`. Files cannot be inserted |
| `GET /automation/as-run[?since=seq]` | — | The as-run entries the model keeps (yesterday and today, also from before a restart), oldest first, from `seq` on: `{seq, date, scheduled, started, track, item, source, outcome}` with `source` `schedule` or `filler` and `outcome` `aired` or `missed` |

## Events (SSE)

`GET /api/v1/events` is a Server-Sent Events stream
(`text/event-stream`). Each event has `event: <type>`, `id: <revision>` and
one line of JSON `data`.

| Event | Data |
|---|---|
| `state` | The whole State, always first |
| `player` | A Player whose state, entries or settings changed |
| `playlist` | A Playlist whose name or entries changed (or a new one) |
| `playlist-removed` | `{id}` |
| `cartwall` | The Cartwall, when pages, carts, the page shown, carts playing or the cart cue changed |
| `track` | A Track of some playlist or cart whose metadata, markers, loudness measurement or loudness edit changed (for example when analysis finishes) |
| `position` | `{players: [{id, elapsed_secs, remaining_secs}], carts: [{cart, elapsed_secs, remaining_secs}]}`, every `events.position_interval_ms` while a player or cart plays |
| `resync` | The whole State again, after the client fell behind |
| `automation` | The `/automation` document, when it changes |
| `log` | `{revision}`: the Log's rows changed; read `/automation/log` again. Sent also when the clock alone changes them (a status, a `late` flag, midnight) |
| `as_run` | One new as-run entry, as `/automation/as-run` gives it |

- Events carry whole resources, not patches. A moving position alone is not
  a `player` change; `position` reports it.
- A change in the number of players sends a `state`.
- `automation`, `log` and `as_run` are compared on every publisher cycle
  (50 ms) while a client listens, not only when the model changes; the
  first look after the first client connects tells nothing.
- **Reconnection.** The server keeps no history: every connection, with or
  without `Last-Event-ID`, starts with a full `state`.
- **Slow clients.** The publisher never waits. A client more than 256
  events behind gets `resync` and carries on.
- **Keep-alive.** A `:keepalive` comment every 15 s.
- **Topics.** `?topics=player,position` limits the stream to those types;
  `state` and `resync` are always sent.
- **Token.** Browsers' `EventSource` cannot set headers, so this route also
  accepts `?token=<token>`. No other route does.
- More than `http.max_event_clients` open streams answer `503 busy`.

```sh
curl -sN 'http://127.0.0.1:7380/api/v1/events?topics=player,position'
```

```js
const events = new EventSource('http://studio-pc:7380/api/v1/events?token=' + token);
events.addEventListener('player', (e) => update(JSON.parse(e.data)));
```

## OSC

OSC 1.0 over UDP, on `osc.bind`:`osc.port` (default `127.0.0.1:7381`).
Packets are accepted only from `osc.allowed_sources`. OSC has no
authentication, so keep it on a trusted network. Players and carts are
numbered from 1 in screen order: `n` is a player's position, `c` a cart of
the page shown, `p` a page.

**Input**

| Address | Arguments | Effect |
|---|---|---|
| `/fauste/player/{n}/play` (also `pause`, `stop`, `fade-stop`, `restart`, `previous`) | none, or a number | Acts with no argument or a number above 0, so a surface that sends 1 on press and 0 on release acts once |
| `/fauste/player/{n}/cue` | a number or boolean | Cue on (above 0, true) or off. There is no force: a CUE that would ask is refused (logged as `cue_on_air`) |
| `/fauste/player/{n}/volume` | `f` 0–1 | Fader travel. Refused below 1 while the player's fader is locked (bit-perfect output), like an unavailable action |
| `/fauste/log/{action}`, `/fauste/music/{action}` | as for a player | The Log and the Music fill, with every player action above (`play` on the Log starts automation) |
| `/fauste/log/stop-after-current`, `/fauste/music/stop-after-current` | a number or boolean | Stop at end on (above 0, true) or off |
| `/fauste/cart/{c}/fire` | as `play` | Fire a cart of the page shown |
| `/fauste/cartwall/page/{p}/cart/{c}/fire` | as `play` | Fire a cart of a given page |
| `/fauste/cartwall/stop-all` | as `play` | Stop every cart |
| `/fauste/cartwall/page/next`, `/fauste/cartwall/page/previous` | as `play` | Change the page shown |
| `/fauste/subscribe` | none, or `i` port | Subscribe this address (on that port, or the packet's source port) |
| `/fauste/unsubscribe` | none, or `i` port | Unsubscribe |

Bundles are accepted. Their messages act in order, on arrival (time tags
are ignored). An unavailable action, an unknown address or a malformed
packet is dropped with a log line, at most one per source per second.

**Output to subscribers**

| Address | Type |
|---|---|
| `/fauste/player/{n}/transport` | `s`: `stopped`, `playing` or `paused` |
| `/fauste/player/{n}/fading`, `/cueing`, `/stop-after-current` | `i` 0/1 |
| `/fauste/player/{n}/volume` | `f` fader travel |
| `/fauste/player/{n}/volume-locked` | `i` 0/1: 1 while the fader is held at 100 % (bit-perfect output) |
| `/fauste/player/{n}/title`, `/artist` | `s` (empty without a current entry) |
| `/fauste/player/{n}/elapsed`, `/remaining` | `f` seconds |
| `/fauste/player/{n}/next/entry` | `h` (int64) entry id, -1 for none |
| `/fauste/player/{n}/next/title`, `/next/artist` | `s` |
| `/fauste/cart/{c}/playing` | `i` 0/1, for the page shown |
| `/fauste/cart/{c}/name` | `s`, for the page shown |
| `/fauste/cartwall/page` | `i` 1-based page shown |
| `/fauste/log/…`, `/fauste/music/…` | Every `/fauste/player/{n}/…` address above, for the Log and the Music fill |
| `/fauste/log/running` | `i` 0/1: automation runs |
| `/fauste/log/next/start`, `/fauste/log/next-block/start` | `s` local `HH:MM:SS` (empty for none) |

A new subscriber gets every address once, then only values that change.
Times follow `events.position_interval_ms`. A change in the player count or
the page shown sends everything again. An address that no longer exists
(a removed player, a cart beyond a smaller grid) is sent its empty value
once (`""`, `0`, `0.0`; `-1` for an entry id) so a surface does not keep
showing it. A subscription ends after
`osc.subscription_ttl_secs` unless the client subscribes again, and at most
`osc.max_subscribers` are kept.

OSC carries nothing of loudness normalization (loudness normalization spec
N24, N25): the gain is fixed per track and set in the interface or with
`PUT /tracks/{id}/loudness`. MIDI has no action for it either.

## Errors

Errors carry `{"error": code, "message": text}`.

| Status | `error` | When |
|---|---|---|
| 400 | `bad_request` | Malformed JSON, a body that is not an object, a value out of range |
| 401 | `unauthorized` | Token missing or wrong |
| 403 | `forbidden_origin` | An `Origin` not in `cors_origins`, or a `Host` that is not loopback on a loopback bind |
| 404 | `not_found` | Unknown id, path or cover |
| 404 | `not_analyzed` | Cover or peaks of a track not analysed yet |
| 405 | `method_not_allowed` | A route that exists with another method |
| 408 | (empty) | The request took longer than `request_timeout_ms` |
| 409 | `unavailable` | The action is not available now, or the model refuses it |
| 409 | `cue_on_air` | A pre-listen would be heard on air while something plays there; send `"force": true` to start it anyway |
| 409 | `use_automation_next` | `PUT /players/{log}/next`: the Log's next is an item |
| 409 | `filler_playlist` | Renaming or deleting the Music fill's list, or an edit the model refuses on it |
| 409 | `stale` | A request with a `revision` the model has moved past |
| 409 | `row_locked` | A Log edit of the row on air or a row before it |
| 409 | `past_date` | A Log edit of a date before today |
| 413 | `payload_too_large` | Body over `max_body_bytes` |
| 415 | `unsupported_media_type` | A body that is not `application/json` |
| 503 | `busy` | The command queue is full |

## Security

- **Token.** When `bind` is not a loopback address, a token is mandatory.
  Without one the server does not start, and the error is logged and shown
  in the status. With a token, every request needs
  `Authorization: Bearer <token>`. The comparison does not stop at the first
  differing byte. With a loopback bind and no token, no authentication is
  asked for.
- **Browsers.** A page open in the operator's browser can reach
  `127.0.0.1`. Therefore, whatever the bind:
  - a request whose `Origin` is not in `cors_origins` is refused with `403`;
  - bodies must be `application/json`, which makes browsers send a CORS
    preflight first;
  - on a loopback bind, the `Host` header must be `localhost` or a
    loopback address (against DNS rebinding).
- **CORS.** Preflights from listed origins are answered for `GET`, `POST`,
  `PUT`, `PATCH` and `DELETE`, with the `Authorization` and `Content-Type`
  headers.
- **Limits.** Request timeout, body size, and 64 requests in flight
  across the whole server (the rest wait their turn; an open event stream
  does not count).
- **Logging.** A refused request is logged at most once per second per
  source address.
- There is no TLS. Beyond a trusted network, a reverse proxy terminates
  HTTPS.

## Configuration

`config.remote`, loaded leniently and validated with the rest of the
configuration (see [Persistence and configuration](persistence.md)):

| Field | Default | Range / rule |
|---|---|---|
| `http.enabled` | `false` | |
| `http.bind` | `"127.0.0.1"` | An IPv4 or IPv6 literal, else `127.0.0.1` with a warning |
| `http.port` | `7380` | 1024–65535 |
| `http.token` | `""` | Empty, or at least 16 characters (a shorter one is dropped with a warning) |
| `http.cors_origins` | `[]` | `http://` or `https://` origins with no path; `"*"` only with a token |
| `http.max_event_clients` | `16` | 1–256 |
| `http.request_timeout_ms` | `10000` | 1000–120000 |
| `http.max_body_bytes` | `65536` | 1024–1048576 |
| `osc.enabled` | `false` | |
| `osc.bind` | `"127.0.0.1"` | An IPv4 or IPv6 literal, else `127.0.0.1` with a warning |
| `osc.port` | `7381` | 1024–65535; moved off the HTTP port on the same bind |
| `osc.allowed_sources` | `["127.0.0.1/32", "::1/128"]` | IP addresses or CIDR subnets; invalid ones dropped with a warning. IPv4 seen through a dual-stack socket counts as IPv4 |
| `osc.max_subscribers` | `16` | 1–256 |
| `osc.subscription_ttl_secs` | `60` | 5–3600 |
| `events.position_interval_ms` | `250` | 50–5000 |

## Implementation

- Crate `fp-remote`, whose only workspace dependency is `fp-model`:
  - `control`: the `RemoteControl` trait (`model`, `playback`, `send`,
    `cover`, `peaks`), `Playback` and `WaveformData`;
  - `dto`: the JSON contract, built from a snapshot and the playback
    telemetry (pure);
  - `api`: `Operation` → `Vec<Command>`, with availability, desired values
    and the dry run (pure);
  - `http`: the axum router, its handlers, the JSON body extractor, the
    guard (token, `Origin`, `Host`), and the CORS, body-limit, timeout and
    concurrency layers;
  - `events`: the snapshot diff into resource events, and the position
    event (pure);
  - `http/events`: the SSE stream;
  - `osc`: OSC addresses into operations, the values table, and the
    subscribers with what each was last sent (pure);
  - `osc_server`: the UDP loop;
  - `throttle`: one log line per source per second;
  - `server`: the `fp-remote` thread.
- `fp_remote::spawn` starts one thread with a tokio `current_thread`
  runtime. Every 250 ms the thread compares `config.remote.http` and
  `config.remote.osc` in the model snapshot with what it is running, and
  restarts the server whose settings changed. A change from Settings
  therefore applies with no restart. The status of each server (`Off`,
  `Listening(addr)`, `Error(…)`) is published through `ArcSwap` and read
  with `RemoteHandle::status`.
- A publisher task looks for a new snapshot every 50 ms. It diffs it into
  events on a `broadcast` channel of 256, and every `position_interval_ms`
  it adds a `position` while something plays. It does no work while nobody
  listens. SSE streams and the OSC socket read that channel.
- A server whose address could not be bound (in use, no permission) is
  tried again every 2 s, so a port freed later is taken without a restart.
  The failure is logged once, again when its reason changes, and every
  5 minutes while it lasts (`BIND_LOG_EVERY`).
- Settings → Remote (`ui/settings/remote.rs`) edits `config.remote` through
  `UpdateConfig`, and reads each server's state from
  `RemoteHandle::status_cell`, an `ArcSwap` the remote thread publishes.
  It generates tokens with `getrandom` (32 bytes, base64url).
- Stopping a server ends its event streams, gives open requests two
  seconds, then aborts it. Dropping the handle stops both servers and joins
  the thread.
- `fp-app::remote::Bridge` implements `RemoteControl` over the
  `ConductorHandle` (snapshot, telemetry, non-blocking `send`), the media
  cache and the analysis cache. Covers and peaks are read in
  `spawn_blocking`; a cache miss analyses the file there, one at a time
  (`Bridge::on_demand`). `spawn_with` and `Timing` shorten the poll and bind
  retry intervals for tests.
- Tests: the pure modules directly; the router through
  `tower::ServiceExt::oneshot` with the recording `FakeControl`; the server
  on free loopback ports; SSE through `oneshot` and over TCP; OSC with UDP
  sockets on `127.0.0.1:0`; an `fp-app` integration test that plays through
  the real conductor.

## Examples

```sh
curl -s http://127.0.0.1:7380/api/v1/state
curl -s -X POST http://127.0.0.1:7380/api/v1/players/12/play
curl -s -X PUT -H 'Content-Type: application/json' \
     -d '{"fader": 0.8}' http://127.0.0.1:7380/api/v1/players/12/volume
curl -s -H "Authorization: Bearer $TOKEN" http://studio-pc:7380/api/v1/players
```
