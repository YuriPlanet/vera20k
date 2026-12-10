# Mac signing in the Release workflow

Dev builds run from `main`. Each Mac build job, Apple Silicon (`macos-arm64`) and
Intel (`macos-x64`), creates an ad-hoc-signed staging image, and the desktop
launcher's build (`launcher-installers.yml`) an unsigned universal one
(`launcher-macos`); the separate `macos-sign` job, once for each, signs its app with
Developer ID, notarizes its final disk image, staples the ticket and verifies it. Updater tests and publication use
only those final images. Stable promotion reuses their exact bytes.
The app is signed in a normal staging folder and then copied back onto the image;
its signature is verified again after that copy.

Stable promotion checks the exact downloaded installer again on macOS before
creating the draft release. It requires the disk image's valid signature and
stapled Apple ticket, plus valid signatures and Gatekeeper acceptance for the
contained app. Old unnotarized dev builds are refused. This check needs no Apple
credentials, does not run the app and does not modify or re-notarize the installer:

```sh
python3 .github/release/macos/notarize.py verify <installer.dmg>
python3 .github/release/macos/notarize.py verify <launcher.dmg> --app "VERA 20 000 LAUNCHER.app"
```

The `macos-signing` GitHub environment must allow **only the exact `main` branch**
through its deployment branch policy. A condition inside workflow YAML is not a
replacement for this server-side restriction. Its required reviewer is the
maintainer: every job that uses it, in nightlies and `macos-signing-check.yml`
too, waits until the maintainer approves it on the run's page, so a run nobody
approved never sees the Apple secrets. Approve only a run you asked for. Do not
add Apple secrets to repository scope or the build job.

The environment holds:

- `MACOS_SIGNING_KEYCHAIN`: base64 of a dedicated, encrypted `.keychain-db` with
  only the Developer ID Application identity, its intermediate certificate and
  a `notarytool` profile named `VERA20k-notary`.
- `MACOS_SIGNING_KEYCHAIN_PASSWORD`: that keychain's password.
- Variables `MACOS_SIGNING_IDENTITY` (the certificate's SHA-1 identifier) and
  `APPLE_TEAM_ID` (its developer team).

The script unlocks the temporary keychain through Security.framework so the
password never enters command arguments. Its subprocesses do not inherit either
secret. It restores the runner's keychain search list and deletes the temporary
keychain even on failure; no application code runs while it is loaded.
The temporary copy's signing permissions are refreshed on the runner, with the
keychain password supplied on stdin. A signature on a copy of a system binary
checks actual private-key access before opening the release image; it is not run.

Apple documents transferring file-based keychains between Macs:
<https://support.apple.com/guide/keychain-access/kyca1121/mac>.
GitHub documents environment branch protection:
<https://docs.github.com/en/actions/reference/workflows-and-actions/deployments-and-environments>.

To check renewed credentials or diagnose signing independently of a game rebuild,
dispatch `macos-signing-check.yml` from `main` with `build_run` set to a completed
main-branch Release run and `target` set to the image to sign, whose unsigned
artifact is `<target>-unsigned`. It verifies the source run,
uses the same signing script, and produces an artifact without publishing a release.

## A submission that takes longer than the job

The job waits up to 2 hours: a team's first submissions took Apple 30 minutes to
several hours on 2026-10-31. A timeout or rejection stops publication and saves
the signed image and its submission/status JSON in the `<target>-notarization`
workflow artifact. No keychain or password is included. Resume the recorded
submission instead of repeatedly uploading the same image:

```sh
xcrun notarytool wait <submission-id> --keychain-profile VERA20k-notary --keychain <private-keychain> --timeout 48h
xcrun stapler staple <signed-image.dmg>
xcrun stapler validate <signed-image.dmg>
spctl --assess --type open --context context:primary-signature --verbose=4 <signed-image.dmg>
```

Only use the last three commands after Apple reports `Accepted`. The first
notarization for a new developer can take much longer than routine submissions.
