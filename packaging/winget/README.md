# Winget packaging

Package identifier: **`mediasorterr.MediaSorterr`**

The release workflow publishes portable Windows ZIPs, so the winget package uses:

```yaml
InstallerType: zip
NestedInstallerType: portable
NestedInstallerFiles:
  - RelativeFilePath: media-sorterr-<version>-x86_64-pc-windows-msvc/media-sorterr.exe
    PortableCommandAlias: media-sorterr
```

## First submission (manual)

Winget automation requires the package to exist in
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs) first. Submit
version `0.1.3` once:

```powershell
wingetcreate new https://github.com/basraven/media-sorterr/releases/download/v0.1.3/media-sorterr-0.1.3-x86_64-pc-windows-msvc.zip
```

Reference manifests are in
`manifests/m/mediasorterr/MediaSorterr/0.1.3/` if you prefer to open the PR manually.
The identifier and publisher must stay `mediasorterr.MediaSorterr` / `MediaSorterr`.

## Automated updates

After the first version is merged:

1. Create a **classic** PAT with `public_repo` and `workflow` scopes.
2. Fork `microsoft/winget-pkgs` as `basraven` (the action syncs this fork).
3. Add the PAT as repository secret `WINGET_TOKEN`.

`.github/workflows/winget.yml` then runs after each successful
`release artifacts` workflow and opens a `winget-pkgs` PR for the new version.
You can also run it manually with a tag:

```bash
gh workflow run winget.yml -f tag=v0.1.4
```

## Notes

- The package is unsigned until SignPath signing is configured. SmartScreen still
  evaluates the executable inside the ZIP; see [docs/SIGNING.md](../../docs/SIGNING.md).
- `winget-releaser` keeps the latest 5 versions.
- If a release has no Windows ZIP, the workflow fails; rerun after the artifact
  workflow completes.
