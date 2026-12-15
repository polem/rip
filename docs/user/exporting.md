# Exporting

On an album's page, click **Export**. Every side's take must be on this computer.

Rip processes each track through the album's sound settings and writes:

```
~/Music/Rip/Music/
└── Album Artist/
    └── Album (Year)/
        ├── A1 - Title.flac
        ├── A2 - Title.flac
        └── B1 - Title.flac
```

- **FLAC** or **ALAC** (`.m4a`), 24-bit at the recording's rate;
- tags: artist, album, title, track and disc numbers, date, label, catalogue number, barcode, `MEDIA=Vinyl`,
  Discogs and MusicBrainz IDs, `VINYLTRACK`, `BPM`, `INITIALKEY`, ReplayGain;
- the front cover embedded.

The progress shows on the album and in the Records list, with the time left. Once done the album reads
**Exported** and **Play** plays the files. Changing the album afterwards offers **Export again**.
