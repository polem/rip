# Install

## Desktop

Download the installer for your system from the [latest release](https://github.com/polem/rip/releases/latest):

| System | File |
|---|---|
| macOS (Apple silicon) | `Rip_<version>_aarch64.dmg` |
| Windows | `rip_<version>_x64-setup.exe` |
| Debian, Ubuntu | `rip_<version>_amd64.deb` |
| Other Linux | `rip_<version>_x86_64.AppImage` |

### macOS

The app is signed ad hoc, not notarised. If macOS says it is damaged, clear the quarantine flag once:

```sh
xattr -cr /Applications/Rip.app
```

### Linux

The AppImage needs FUSE 2 (`libfuse2`). Make it executable, then run it:

```sh
chmod +x rip_*_x86_64.AppImage
./rip_*_x86_64.AppImage
```

## iOS, macOS (native) and Android

The native apps are built from source for now: see [Development](./development).

## Library

Every app keeps its library in `~/Music/Rip`: `Takes` holds one folder per album with its `album.json`, its takes (24-bit FLAC)
and their levels; `Music` holds the exported files. The web app can open that same folder in Chrome or Edge.
