---
name: release
description: "Check, start or resume a VERA20K release across the engine, desktop launcher, Android APK and Google Play bundle. Also use for a single dev build, promotion, release notes or download verification."
---

# Release

## One coordinated release

- `$release status X.Y.Z` checks readiness without making changes. Stay read-only for
  planning, a future date or a request to wait.
- `$release start X.Y.Z` starts the desktop draft and an Android test build from the same
  engine commit. Include Google Play preparation in the plan. Stop before publishing
  any release unless the maintainer has authorized that step. GitHub Actions runs,
  artifacts and the draft's timestamped Git tag can be public.
- `$release resume X.Y.Z` picks up the verified runs and drafts within the existing
  authorization. Follow narrower requests (desktop only, APK only, dev build, etc.).
  Never treat a request to prepare a Play bundle as permission to publish an APK.

The [engine workflow](../../../.github/workflows/release.yml) builds the launcher too.
The official APK requires a **published** engine release. GitHub goes live first.
For a coordinated rollout, hold `downloads` until the signed APK passes device checks
and is public. Play testing and review have their own timeline.

### Read-only checks

Set `VERSION` to `X.Y.Z` and `TAG` to `vX.Y.Z`. Check active runs, drafts and pending
approvals for each requested product. Filter by workflow so unrelated CI cannot
hide release work.

```bash
ENGINE=YuriPlanet/vera20k
SHELL_REPO=YuriPlanet/vera20k-shell
ENGINE_MAIN=$(gh api "repos/$ENGINE/commits/main" --jq .sha)
SHELL_MAIN=$(gh api "repos/$SHELL_REPO/commits/main" --jq .sha)
printf 'Engine main %s\nShell main %s\n' "$ENGINE_MAIN" "$SHELL_MAIN"
for repo in "$ENGINE" "$SHELL_REPO"; do
  gh release list -R "$repo" --limit 30 --json tagName,isDraft,isPrerelease,isLatest
done
fields=workflowName,event,headBranch,headSha,status,conclusion,createdAt,url
gh run list -R "$ENGINE" -w nightly-tests.yml -b main --limit 5 --json "$fields"
gh run list -R "$ENGINE" -w release.yml --json "$fields"
gh run list -R "$ENGINE" -w downloads.yml --json "$fields"
gh run list -R "$SHELL_REPO" -w android-apk.yml -e workflow_dispatch --json "$fields"
gh run list -R "$SHELL_REPO" -w android-release.yml -e workflow_dispatch --json "$fields"
gh workflow view android-release.yml -R "$SHELL_REPO" --ref "$SHELL_MAIN" --yaml
```

1. Compare remote tags, GitHub Latest and `https://downloads.vera20k.org/latest.json`.
   Page further if needed. Even a failed publish job can leave a tag or release.
   Recover `ENGINE_SHA` and `SHELL_SHA` from the exact tested tags, runs and artifacts.
   Keep both pins on resume even if main moved. Reuse matching work and leave
   unrelated drafts and approvals alone.
2. Before a new candidate, read the newest completed nightly test run of engine `main`
   (`gh run view RUN -R "$ENGINE"` lists its jobs and errors). Only `success` is a pass:
   a platform that runs out of time ends the run as `cancelled`.
   - Failed or timed-out tests would stop the release too. Check each against
     `$ENGINE_MAIN` and land a fix for any that is still broken before dispatching,
     repaired like a [confirmed defect](recovery.md#fix-a-confirmed-defect) on a
     `feature/<topic>` branch.
   - A job that was "not acquired by Runner" tested nothing. Report that platform as
     untested and go on. The release retries dropped runners.
   - With no run from the last two days, say so and go on.

   A pass covers only its own commit, so the release still tests what landed since.
3. For new candidates set `ENGINE_SHA=$ENGINE_MAIN` and `SHELL_SHA=$SHELL_MAIN`.
   Confirm the intended changes landed, including compatible Android bridges. At
   the engine commit run `python3 -m tools.version_sync --check` with Python 3.11+.
   All ten entries must match the request and exceed every stable engine tag.
4. Check both shell workflows at the selected revision. Play needs `include_play` in
   `android-release.yml` dispatch inputs and bundle checks in `android-apk.yml`.
   If required code is missing, hold the affected build and report what must land.
   Never dispatch an unsupported input or silently omit a requested channel. Check
   website routing, signing identity and Play Console readiness separately.

### Start or resume

Start only missing work. Skip completed steps, including candidate creation when
resuming a promotion or a published release. Dispatch a new desktop candidate from
engine `main`. For a coordinated start, record the shell pin in its run title for
[automatic recovery](recovery.md). Omit `test_shell_sha` for desktop alone.
The input records the intended test. Still dispatch the test APK below.

```bash
gh workflow run release.yml -R "$ENGINE" --ref main -f publish=draft -f test_shell_sha="$SHELL_SHA"
```

Capture the run URL and ID. Check `gh run view "$RUN" -R "$ENGINE" --json headSha,event,headBranch,url`
against the selected engine commit and branch. A nightly can dispatch the same SHA
with `publish=prerelease`. Before sharing an approval link, match the initiating actor
and the run's **Release plan** summary (version, commit, tag and `publish=draft` for
a coordinated start). If dispatch is uncertain, identify the run before retrying or
continuing. Pass that exact engine SHA to the shell.

```bash
gh workflow run android-apk.yml -R "$SHELL_REPO" --ref main -f engine_ref="$ENGINE_SHA"
```

Check the shell run's `headSha` against `SHELL_SHA` and its engine checkout against
`ENGINE_SHA`. Resolve any drift before signing or promotion. This test APK uses a
disposable debug certificate. Never uninstall a player's official app to run it.

At each handoff report the version, both commits, exact runs and tags, tests passed
or missing, what is public and the next action or approval with its link. Keep APK
and Play status separate.

## Desktop page style

Keep exactly eight installers from the same engine commit and version. GitHub adds
source archives automatically. Android downloads belong on the shell release page.

| Product | Windows | macOS | Linux |
| --- | --- | --- | --- |
| Game | x64 setup | Apple Silicon and Intel DMGs | x64 and ARM64 AppImages |
| Launcher (`vera20k-launcher-*`) | x64 setup | Universal DMG | x64 Debian/Ubuntu `.deb` |

Rewrite the draft from `.github/release/notes.sh` in plain player language. Use
about 5 to 9 bullets under the first "Changes" heading. Check each against the PR
description, lead with visible changes, group small fixes and omit internal work.
Keep the "All changes" link, install lines and license line. Avoid commit lists,
tables, checksums and extra legal text. Use one line per paragraph or bullet and
contributor logins without `@`. Finalize the bullets before publication. Installed
games show the signed manifest's copy even after later page edits.

## Desktop dev build

Each release runner collects a gameplay profile on its own OS and CPU architecture
with the retail fixture from `RETAIL_GAME_DATA_URL`. Its build log shows the LLVM
counter summary, the merged profile hash and the final game binary hash. The
installer checks compare the packaged executable with that final build (the Mach-O
UUID on Macs, where signing changes the binary). Profile collection and the
optimized rebuild are required for a new dev build.

`nightly.yml` can publish a dev build from main at 18:00 UTC on days main has changed.
Check `gh workflow list -R "$ENGINE" --all` for its state. For a standalone dev build
omit `test_shell_sha` from the desktop command above. Use `publish=none` for tests and artifacts without a tag,
or `publish=prerelease` only for an explicitly requested public dev build.

1. Tell the maintainer when the run starts. Only they approve the three `sign and notarize`
   jobs in `macos-signing` through Review deployments, including on nightlies. These cover
   both game images and the launcher's universal image.
2. Monitor each candidate, including early failed jobs, with
   `python3 -m tools.release_recovery status` (Python 3.11+). Follow the
   [recovery loop](recovery.md) on failure. Only verified infrastructure faults
   qualify for same-commit retries. For a confirmed code defect, fix it, validate
   it, get independent review, merge the repair and restart from the corrected
   commit within the maintainer's authorization. Continue with the new run.
   Tell the maintainer when signing needs approval again.
3. Check all jobs including the launcher, installer and updater tests. Verify five game
   and three launcher files and, when created, the dev tag (`DEV_TAG`) and its commit.
   Also check the three `symbols-vera20k-...` Actions artifacts have `metadata.json`,
   `README.txt` and their PDB/dSYM/debug file, and that no installer carries one.
   Exercise the packaged game and launcher together, including updating from the previous
   release. Record the exact build played and any platform gaps. A coordinated start
   ends here unless further steps were authorized.

## Promote tested desktop installers

1. Verify `DEV_TAG` resolves to the tested engine SHA and names the tested dev build.
   Promotion requires a **published prerelease**. With publication authorized, publish
   the verified dev draft if needed
   (`gh release edit "$DEV_TAG" -R "$ENGINE" --draft=false --prerelease --latest=false`).
   Using the maintainer's login, create the stable tag only if absent.
   Reuse a matching tag on resume. Stop on any conflict and never retarget a tag.

   ```bash
   git fetch origin tag "$DEV_TAG"
   git tag -a "$TAG" -m "VERA20K $TAG" "$DEV_TAG^{commit}"
   git push origin "refs/tags/$TAG"
   gh workflow run release.yml -R "$ENGINE" --ref main -f promote="$DEV_TAG"
   ```

2. Promotion verifies the tag, provenance, Mac signatures, stapled notarization tickets
   and Gatekeeper acceptance. It copies the tested bytes under plain filenames to a
   stable **draft**. Compare all eight with the candidate. Replace the change list using
   `gh release edit "$TAG" -R "$ENGINE" --notes-file "$NOTES"` and read the rendered notes.
3. When authorized to make this stable release public, run
   `gh release edit "$TAG" -R "$ENGINE" --draft=false --latest`.
   Verify Latest, all eight assets and `gh attestation verify "$FILE" --repo "$ENGINE"`
   for each. Identify the `downloads.yml` run for this tag. For a coordinated release,
   leave it waiting while preparing the APK.

## Android from the same stable tag

Confirm the engine tag is published and resolves to the tested commit on engine main.
A dev tag produces a **public Android prerelease** after signing. Never use one to
stage a private draft.

Resume an existing draft at its recorded shell SHA. Before a **new** signing run,
recheck shell main. If it moved, review the changes and revalidate the new shell
against the tested engine before dispatch. For APK and Play together run this once
when supported. For APK alone omit `-f include_play=true`. The combined workflow
always includes APK signing. For Play alone follow the shell's local bundle instructions.

```bash
gh workflow run android-release.yml -R "$SHELL_REPO" --ref main -f engine_ref="$TAG" -f include_play=true
```

1. Check both commits in the run and send the exact `android-signing` approval link
   to the maintainer. Only they approve the `sign` job. A stable tag produces a shell
   draft named `android-vX.Y.Z-YYYYMMDD-HHMMSS`. Match the engine and shell SHAs in
   its notes and the APK's `assets/README.txt`. From the matching shell checkout, use
   the draft's UTC timestamp to verify the APK.

   ```bash
   CODE=$(python3 android/release/apk.py version-code "$STAMP")
   gh attestation verify "$APK" --repo "$SHELL_REPO"
   python3 android/release/apk.py verify "$APK" --version "$VERSION" --version-code "$CODE"
   ```

2. On ARM64, test a fresh import and relaunch on a clean device or profile. Separately
   update an older official install in place and verify imported files, settings and a
   save survive. Compare the full `Multiplayer build` with the packaged desktop game
   and play a private cross-platform match. Report any untested steps before publishing.
3. For Play, follow the shell's `android/play/README.md` to verify the separate
   `android-play-unsigned` artifact from this run. Both packages must carry `org.vera20k`,
   the same version and a shared `versionCode` above earlier releases on both channels.
   Keep the unsigned AAB off release pages. Verify the Play app signing certificate
   against `android/release/certificate.sha256` for in-place updates. Use a separate
   upload key. Enrollment, key changes, signing, upload to a named testing track and
   production rollout each need appropriate authorization. Report the actual Play
   Console status. Test the Play install and reuse the tested bundle across tracks.
4. With the signed APK tested and publication authorized, publish the verified shell
   draft with `gh release edit "$ANDROID_TAG" -R "$SHELL_REPO" --draft=false --latest`.
   Check its public APK and release page before updating the desktop manifest.

## Website and installed updates

1. Approve `downloads` only when authorized to roll out player updates. For a coordinated
   release first confirm the signed APK passed device tests and is public. Verify
   `DOWNLOAD_RUN` is the stable desktop release's `downloads.yml` run (event `release`,
   exact tag and commit). Use Review deployments on that run or the following command.

   ```bash
   gh api -X POST "repos/YuriPlanet/vera20k/actions/runs/$DOWNLOAD_RUN/pending_deployments" \
     -F "environment_ids[]=$(gh api repos/YuriPlanet/vera20k/environments/downloads --jq .id)" \
     -f state=approved -f comment="$TAG"
   ```

2. Check that it passed. Verify `https://downloads.vera20k.org/latest.json` against the
   release's `manifest.json.sig` and `.github/release/update-key.pub`. Check tag, commit,
   multiplayer build, notes, all five `files` and three `launcher_files` against the
   release. Both game and launcher take their update offers from that signed manifest.
   The site can fall back to GitHub. Verify every redirect below starts with
   `https://downloads.vera20k.org/releases/vX.Y.Z/`.

   ```bash
   for p in windows macos macos-x64 linux linux-arm64; do
     curl -s -o /dev/null -w '%{redirect_url}\n' "https://vera20k.org/download/$p"
   done
   ```

3. Check `https://vera20k.org/download/android` separately against the published
   shell APK for this version and engine commit. Report missing website support or a
   stale download. Keep deployments and announcements separate unless requested.
4. Give the website the browser build that plays this version's recordings. Without it
   <https://vera20k.org/replays> leaves out every online match played on this version.
   Build it from the stable tag, whose commit the recordings name, and download it:

   ```bash
   gh workflow run wasm.yml -R "$ENGINE" --ref "$TAG"
   gh run download "$WASM_RUN" -R "$ENGINE" -n vera20k-wasm -D wasm-dist
   ```

   Check that `wasm-dist/pkg/engine.json` names this version and commit. Publishing it
   (`publish-engine.mjs`, described under "Replays" in the website's README) changes the
   live site, so it needs the same authorization as `downloads`. Then watch one match of
   this version from that page.

## After release

In a PR, raise the ten tracked engine, Android bridge and launcher manifest and lockfile
versions above the release with `python3 -m tools.version_sync --set X.Y.Z`. Verify
with `python3 -m tools.version_sync --check`, then merge it as described below. This
enables future dev builds.
PR CI and `release.yml` reject mismatched versions.

## Merging the release's own PRs

A repair or version PR that an authorized release session opened for this release, from
this repository and with the maintainer's login, does not wait for a GitHub approval,
because GitHub lets nobody approve their own PR. Merge it once the independent review is
clean and `gh pr checks "$PR" -R "$ENGINE" --required`, run just before, lists
`Plan checks` and `Quick checks` as passed and `Rust gate` as passed or, for a PR without
Rust changes, as skipping.

```bash
gh pr merge "$PR" -R "$ENGINE" --squash --admin --match-head-commit "$REVIEWED_SHA"
```

`--admin` skips the checks as well, so never use it past a red, pending or missing check
or an open change request. An unattended automation has no such authority and waits for
the maintainer.

## Release safeguards

Dev builds run from `main`. The `macos-signing` environment allows only that exact
branch to read the Apple credentials.
The separate signing job must pass before updater tests or publication. Stable
promotion keeps the notarized installer bytes unchanged. See
[Mac signing](../../../.github/release/macos/README.md) for environment setup and
resuming a submission that outlasted the job. A patch release from another branch
needs a separate, explicitly authorized signing policy. Do not widen the environment
to an arbitrary branch pattern.

The repository ruleset `Release tags` lets only repository admins create, move or delete a tag
other than a dev build's (`v*-*`), so nobody else can publish a release under a version
number. The workflow's token is not an admin and makes only dev build tags.
`gh api repos/YuriPlanet/vera20k/rulesets` lists it.

GitHub locks published tags and installers. A deleted release's version number
cannot be used again. For an authorized rollback make the previous release Latest
and roll `latest.json` back per [Stop a bad release](../../../.github/release/downloads.md#stop-a-bad-release).
Fix forward with a new version.

## Only with the maintainer's yes

- Deleting a release or a tag.
- Changing the `Release tags` ruleset.
- Stopping a release by rolling `latest.json` back.
- Deleting dev builds by hand. The workflow prunes published dev builds past the newest ten.
