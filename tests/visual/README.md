# Playwright visual/end-to-end checks

Start the GUI first:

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

- desktop hamburger collapses/restores the sidebar,
- mobile hamburger opens the drawer and the close control is present,
- the review queue shows place-aware labels and contact-sheet/cluster minis,
- the first cluster is visible above the fold at 1440×900,
- the destination-tree/review-focus drawer opens,
- the command palette navigates to System,
- no horizontal overflow, page errors, console errors, or failed requests.
