# Packaging

Distribution config for `rpic`. Tracks issue
[#2](https://github.com/milkway/rpic-lang/issues/2).

## How it fits together

A git tag `vX.Y.Z` triggers `.github/workflows/release.yml`, which:

1. **Binaries** — builds `rpic` for macOS (arm64/x86_64), Linux (x86_64,
   static musl) and Windows (x86_64), and uploads `.tar.gz`/`.zip` archives to
   the GitHub Release.
2. **Debian** — `cargo deb -p rpic-cli --target x86_64-unknown-linux-musl`
   produces a `.deb` of the same static binary (config lives in
   `crates/cli/Cargo.toml` under `[package.metadata.deb]`), installs it, runs
   it and uploads it.

`packaging/licenses/` holds the licences of the fonts the binary embeds (a
copy of `crates/render/fonts/LICENSE` and the two files of the
`ratex-katex-fonts` crate); every archive and the `.deb` ship them with
`LICENSE` and `ACKNOWLEDGMENTS.md`. Refresh them when those fonts change.

There is no MSI: the `cargo wix` job that was here never had a WiX source and
never produced one. On Windows the ways in are the `.zip` and Scoop.

After a release, regenerate the SHAs and refresh the manifests:

```sh
./packaging/update-hashes.sh 0.0.2     # fills packaging/dist/ from the release assets
```

To test the manifest rewrite without downloading release assets:

```sh
DIST_DIR=/tmp/rpic-packaging ./packaging/update-hashes.sh --dry-run 9.9.9
```

### Channels (status)

| Target | Install | Status |
|--------|---------|--------|
| **crates.io** | `cargo install rpic-cli` | ✅ published |
| **PyPI** | `pip install rpiclang` | ✅ published |
| **Homebrew** | `brew install milkway/rpic/rpic` | ✅ live — tap [milkway/homebrew-rpic](https://github.com/milkway/homebrew-rpic) |
| **Scoop** | `scoop install https://raw.githubusercontent.com/milkway/rpic-lang/main/packaging/scoop/rpic.json` | ✅ manifest filled (`scoop/rpic.json`) |
| **Debian** | download `.deb` from Releases, `sudo dpkg -i` | ✅ built per release |
| **winget** | `winget install milkway.rpic` | ✅ published since 0.22.0 — [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs/tree/master/manifests/m/milkway/rpic) |
| GitHub Releases | tarballs/zip/.deb | ✅ per tag |

Homebrew needs nothing by hand either, once the repository has the secret
`HOMEBREW_TAP_TOKEN` (a token that may write to `milkway/homebrew-rpic`): the
`homebrew` job of `release.yml` runs `.github/scripts/bump-formula.py`, which
sets the version, the URLs and the hash of each archive in `Formula/rpic.rb`,
and pushes. Without the secret the job warns and leaves the formula alone; by
hand it is `python3 .github/scripts/bump-formula.py <tap>/Formula/rpic.rb X.Y.Z`.

Scoop needs nothing by hand: the `scoop` job of `release.yml` runs the same
script once the archives of a tag are up and commits `packaging/scoop/rpic.json`
to `main` with the new version and the hash of the Windows zip (a pre-release
tag leaves it alone). The install line reads the manifest from `main`; the
`checkver`/`autoupdate` block is there for a bucket that runs Scoop's updater.

### winget

`milkway.rpic` is in
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs/tree/master/manifests/m/milkway/rpic)
since version 0.22.0 (the first submission, PR #473298, was made by hand with
[Komac](https://github.com/russellbanks/Komac), which runs on macOS and Linux
too). The package is the release zip, installed as a portable `rpic.exe`.

A new version is submitted by `.github/workflows/winget.yml`: it starts when
the Release workflow of a tag ends and runs the
[WinGet Releaser](https://github.com/marketplace/actions/winget-releaser)
action, which opens a pull request in `microsoft/winget-pkgs` from the fork
`milkway/winget-pkgs` with the repository secret `WINGET_TOKEN`. Microsoft's
validation and a moderator's approval come after that, so winget follows a
release by some days. To submit a tag again: *Actions → winget → Run workflow*
with the tag, or `gh workflow run winget.yml -f tag=vX.Y.Z`.

Never submit a version older than 0.21.1: up to 0.21.0 `rpic.exe` needs the
Visual C++ Redistributable, which the manifest does not declare; since 0.21.1
the C runtime is linked statically.

The manifests in `winget/` are an old hand-written reference (0.0.2) and are
not used by this flow.

## Manual checks

```sh
cargo install cargo-deb && cargo deb -p rpic-cli      # → target/debian/*.deb
```

## Alternative: cargo-dist

[`cargo-dist`](https://opensource.axo.dev/cargo-dist/) can generate the whole
release workflow plus shell/PowerShell/Homebrew installers from one config
(`dist init`). Considered as a follow-up to replace the hand-rolled workflow.
