# Playwright visual/end-to-end checks

Start the GUI with at least one analyzed plan first:

```bash
./target/debug/media-sorterr --config config/test-content.toml serve
```

Run from this directory:

```bash
npm install
MEDIA_SORTER_URL=http://127.0.0.1:8888 \
CHROMIUM_EXECUTABLE=/usr/bin/chromium \
npm test
```

Screenshots are written to the repository’s `.local/visual/` directory. The
check asserts:

- there is no persistent sidebar; the top-bar **Options** button opens a compact
  menu containing only **Runs** and **Settings** plus quick actions,
- Runs shows editable Landing/Archive storage cards and the folder picker opens,
- folder picker and Settings path fields auto-complete existing folders,
- mobile Options menu stays within the viewport,
- the run review shows place-aware labels, contact-sheet/cluster minis, and a
  visible single planned folder tree with folders and files,
- the first cluster is visible above the fold at 1440×900,
- the review-focus drawer opens,
- the command palette navigates to Settings,
- Settings shows basic panels first, collapses advanced settings, keeps both
  storage folders editable with no duplicate fields, and preserves dependency
  behavior and hints,
- legacy hashes (`jobs`, `history`, `system`) map onto Runs/Settings,
- no horizontal overflow, page errors, console errors, or failed requests.
