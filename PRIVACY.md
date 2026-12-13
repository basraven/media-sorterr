# Privacy policy

media-sorterr is self-hosted software. It does not include telemetry, analytics,
crash reporting, or advertising.

## Data it stores

Plans, caches, and thumbnails are written to a disposable work directory (the OS
temp directory by default). Run records and web-console settings are written to
`<archive_root>/.media-sorterr/` on the machine running the service. Logs go to
stderr. The operator controls these locations and their backups.

## Network connections

The program makes network requests only when the operator enables or configures
them:

- **Reverse geocoding** (`geocoding.enabled`): GPS coordinates are sent to the
  configured Nominatim-compatible endpoint to obtain place names. Results are
  cached locally.
- **Notifications** (`notifications.ntfy.enabled`): job status messages are sent
  to the configured ntfy server.
- **Remote inference** (`inference.backend = "remote"`): image features or images
  are sent to the configured worker URL for analysis.
- **Browser access**: the embedded web console is served on the configured bind
  address and only contacts that same origin.

No other information is transferred to systems not specified by the user or the
person installing or operating the software.

## Third-party services

When enabled, the operator's chosen Nominatim, ntfy, and inference endpoints have
their own privacy policies. The project does not operate these services.

## Contact

Open an issue at https://github.com/basraven/media-sorterr/issues.
