# sshsync

Sync and manage SSH keys and hosts across Windows, WSL and your other devices.

- **Desktop app** (`sshsync-gui`): hosts, networks and keys on a node canvas or as a list.
- **CLI** (`sshsync`): the same model from the terminal.

## Install

Download the latest release from the [Releases](../../releases/latest) page:

| Platform              | File                                |
| --------------------- | ----------------------------------- |
| Windows (x64)         | `sshsync_<version>_x64-setup.exe`   |
| macOS (Apple silicon) | `sshsync_<version>_aarch64.dmg`     |
| macOS (Intel)         | `sshsync_<version>_x64.dmg`         |
| CLI only              | `sshsync-<target>[.exe]`            |

The installers are not code-signed yet:

- **Windows:** SmartScreen may show "Windows protected your PC". Choose *More info → Run anyway*.
- **macOS:** right-click the app and choose *Open* the first time.

## Updates

The desktop app checks GitHub for a newer release at startup and offers to install it. Set
`SSHSYNC_NO_UPDATE_CHECK=1` to turn that off.

The CLI updates itself:

```sh
sshsync update --check   # only report
sshsync update           # download, verify the checksum and replace the binary
```

## Build from source

```sh
cargo build -p sshsync              # CLI (any platform)
cargo run -p sshsync-gui            # desktop app (Windows or macOS)
```

- **Windows:** the desktop app needs Visual Studio Build Tools with the Windows 11 SDK.
- **macOS:** the desktop app needs Xcode.
- **Plain `cargo build`:** builds only the core library and the CLI.

## Releasing

1. Bump `version` in the root `Cargo.toml`.
2. Commit.
3. Push a tag `vX.Y.Z`.

The release workflow then builds the installers and CLI binaries and publishes them as a GitHub
release.

## License

Apache-2.0
