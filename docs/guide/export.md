# Sound and export

## Processing

In this order, each with its own settings per album or per track:

1. DC removal and a rumble high-pass (20–30 Hz);
2. mono bass below 80–150 Hz;
3. declick and decrackle, each with a sensitivity;
4. de-essing (off by default);
5. a colour preset — Neutral, Warm, Bright, Club, Punch, Wide — with an intensity;
6. one normalising gain per album, its loudest peak to −1 dBFS; without it, a true-peak ceiling at −1 dBTP.

The same chain plays in the app and writes the export. The raw take is never changed.

## Analysis

Each track gets its tempo, beat grid, key and tuning. Rip warns when a side seems played at the wrong speed (33 for
45) or lasts much longer or shorter than the release says. It reports the speed; it never corrects it.

## Export

FLAC or ALAC, 24-bit at the capture rate, with ReplayGain 2 and the front cover embedded. Files are laid out as:

```
Album Artist/Album (Year)/A1 - Title.flac
```

A side's only track is `A - Title`. Tags include artist, album, title, track and disc numbers, date, label,
catalogue number, barcode, country, `MEDIA=Vinyl`, MusicBrainz and Discogs IDs, `VINYLTRACK`, `BPM` and
`INITIALKEY`.
