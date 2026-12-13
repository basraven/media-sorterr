# Privacy policy

media-sorterr is self-hosted software. It does not include telemetry, analytics,
crash reporting, or advertising.

## Data it stores

Plans, ledgers, caches, settings, and logs are written only to the configured
`state_dir` on the machine running the service. The operator controls that
directory and its backups.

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
