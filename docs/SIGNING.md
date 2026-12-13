# Windows code signing

Windows binaries are unsigned by default, so SmartScreen shows
"unrecognized app" until the binary earns reputation. Signing replaces
"Unknown Publisher" with a verified publisher; it does not grant an instant
reputation bypass.

> Microsoft removed the EV-specific SmartScreen bypass in August 2024. EV and OV
> certificates now build reputation the same way. Do not buy an EV certificate
> expecting day-one silence.

## SignPath Foundation (free for OSS)

[SignPath Foundation](https://signpath.io/solutions/open-source-community) signs
qualifying open-source projects at no cost:

- OSI-approved license (this project is GPL-3.0-only);
- public repository and GitHub Actions releases;
- no malware/PUP;
- approval-based onboarding.

SignPath provides OV-level signing with the key held in their HSM. The private key
never touches a GitHub runner. The project's public policy is
[`CODE_SIGNING_POLICY.md`](../CODE_SIGNING_POLICY.md).

### Onboarding

1. Apply at https://signpath.io/solutions/open-source-community and wait for
   approval.
2. Install the [SignPath GitHub App](https://github.com/apps/signpath) on
   `basraven/media-sorterr`.
3. In SignPath, create/open the project and signing policy. Create an artifact
   configuration whose root is a **PE file** (`media-sorterr.exe`). The workflow
   uploads the raw executable with `archive: false`, so no ZIP root is needed.
   A ready-to-paste configuration is in
   [`packaging/signpath/artifact-configuration.xml`](../packaging/signpath/artifact-configuration.xml):

   ```xml
   <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
     <pe-file>
       <authenticode-sign/>
     </pe-file>
   </artifact-configuration>
   ```

   Suggested names: project `media-sorterr`, signing policy `release-signing`,
   artifact configuration `windows-exe`.
4. Add the repository secret `SIGNPATH_API_TOKEN`.
5. Add repository variables:
   - `SIGNPATH_ORGANIZATION_ID`
   - `SIGNPATH_PROJECT_SLUG`
   - `SIGNPATH_SIGNING_POLICY_SLUG`
   - `SIGNPATH_ARTIFACT_CONFIGURATION_SLUG`

`release-artifacts.yml` checks these values. When present, it uploads the Windows
exe, submits a SignPath signing request, downloads the signed exe, and packages
that. When absent it falls back to the optional PFX certificate, then to an
unsigned binary.

All jobs in the signing workflow run on GitHub-hosted runners, which the
SignPath OSS policy requires.

## Current status and reapplication

The project is currently **unsigned**. SignPath Foundation declined the first
application because the repository is new. The plan is to **reapply later
("recertify later")** once there is a longer release history, downloads, and
community use.

Unsigned is a supported state: if SignPath and the PFX secrets are absent, the
release workflow skips signing and still builds/publishes all artifacts. Missing
signing never fails the build; users only see the Windows SmartScreen warning.

## If SignPath declines the project as too new

SignPath Foundation requires an established, released project with verifiable
reputation; a brand-new repository is often declined. There is no other free
Authenticode program for individuals. Options:

1. **Reapply later** after several releases, downloads, stars, and a stable
   history. Keep the code-signing policy and privacy policy current, and add
   Windows version metadata. This remains the free path.
2. **Certum Open Source Code Signing** — roughly €25/year (card) or €49/year
   (cloud). It is OV-level, removes "Unknown Publisher", and builds SmartScreen
   reputation. Confirm unattended CI signing support before buying.
3. **Azure Artifact Signing** — $9.99/month, CI-friendly, but individual identity
   validation is currently limited to the US/Canada; EU individuals need an
   organization.
4. **Microsoft Store / MSIX** — the Store signs packages, and Store installs avoid
   SmartScreen prompts, but requires MSIX packaging and a Store account.
5. **Unsigned** — keep checksums and instructions; winget still works but
   SmartScreen warns until reputation grows.

Sigstore, self-signed certificates, and GPG signatures do not affect SmartScreen.

## Fallback: PFX certificate

If you already own an Authenticode certificate that can be exported as PFX, set:

- `WINDOWS_CERTIFICATE` — base64-encoded PFX
- `WINDOWS_CERTIFICATE_PASSWORD`

The workflow signs with SHA-256 and a DigiCert timestamp before zipping. Cloud
HSM signing (SignPath, Azure Artifact Signing, DigiCert KeyLocker) is preferred
over exporting a private key into CI.

## Expectations

- A valid signature removes "Unknown Publisher".
- SmartScreen reputation is per certificate/binary and grows with clean downloads.
- New releases can still warn until reputation is established.
- Winget validates hashes but does not bypass SmartScreen or Mark-of-the-Web.
