#!/usr/bin/env bash
# Write the release notes for the Release workflow (.github/workflows/release.yml)
# to file $1: a short list of what changed since the previous release, then a few
# lines on which installer to run, since a release holds only the
# installers, and a link to the license. Both of its paths use them: a dev
# build, and a release promoted from a dev build (PROMOTED_FROM set to the dev
# build's tag).
#
# GitHub turns every line break in release notes into a visible one, so each
# paragraph and list item is a single line.
#
# Environment: GITHUB_REPOSITORY, GH_TOKEN, COMMIT (the full sha the installers
# were built from), for a release PROMOTED_FROM, and LAUNCHER=1 when the desktop
# launcher's installers are beside the game's. Run from a checkout with history
# back to the previous release.
set -euo pipefail
out="$1"
repo_url="https://github.com/$GITHUB_REPOSITORY"

# The previous release is the newest published one. A dev build counts releases
# of either kind; a release counts releases only, so its list spans every dev
# build since the previous release. Drafts never count.
list=(--exclude-drafts)
if [ -n "${PROMOTED_FROM:-}" ]; then
  list+=(--exclude-pre-releases)
fi
prev_tag="$(gh release list --repo "$GITHUB_REPOSITORY" "${list[@]}" \
  --limit 1 --json tagName --jq '.[0].tagName // empty')"
base=""
if [ -n "$prev_tag" ]; then
  git fetch --quiet --no-tags origin "+refs/tags/$prev_tag:refs/tags/$prev_tag"
  base="$(git rev-parse --verify "refs/tags/$prev_tag^{commit}")"
fi

# What changed: each change merged into main since then, newest first, named by
# its pull request's title (or its commit subject without one), without a
# conventional-commit prefix or a trailing (#123). A change that touches only
# the game's, Android's or the launcher's Cargo manifests and lock files, such
# as a version bump or a dependency update, is left out. A few at most, then a
# link to the rest.
CHANGES_LIMIT=8
changes=()
if [ -n "$base" ]; then
  while read -r sha; do
    if ! git diff-tree --no-commit-id --name-only -r -m --first-parent "$sha" \
        | grep -qvxE '(src/|android/lib_main/|android/lib_mappic/)?Cargo\.toml|Cargo\.lock|integrations/launcher/src-tauri/Cargo\.(toml|lock)'; then
      continue
    fi
    title="$(gh api "repos/$GITHUB_REPOSITORY/commits/$sha/pulls" \
      --jq '.[0].title // empty' 2>/dev/null || true)"
    if [ -z "$title" ]; then
      title="$(git log -1 --format=%s "$sha")"
    fi
    # Capitalize ASCII initials and preserve UTF-8 bytes, including on macOS awk.
    changes+=("$(sed -E 's/^[a-z]+(\([^)]*\))?!?: //; s/ \(#[0-9]+\)$//' <<< "$title" \
      | LC_ALL=C awk '{ print toupper(substr($0, 1, 1)) substr($0, 2) }')")
  done < <(git rev-list --first-parent "$base..$COMMIT")
fi

{
  if [ -z "${PROMOTED_FROM:-}" ]; then
    echo "**Development build** of commit [\`${COMMIT:0:7}\`]($repo_url/commit/$COMMIT): newer than the latest release, but tested less."
    echo
  fi
  if [ "${#changes[@]}" -gt 0 ]; then
    echo "### Changes since $prev_tag"
    echo
    for ((i = 0; i < ${#changes[@]} && i < CHANGES_LIMIT; i++)); do
      echo "- ${changes[$i]}"
    done
    if [ "${#changes[@]}" -gt "$CHANGES_LIMIT" ]; then
      echo "- [and $((${#changes[@]} - CHANGES_LIMIT)) more]($repo_url/compare/$prev_tag...$COMMIT)"
    fi
    echo
  fi
  cat <<'EOF'
You need your own copy of Yuri's Revenge.

- **Windows:** run the game's `-setup.exe`. If SmartScreen warns, click More info, then Run anyway.
- **macOS:** open the `macos-arm64.dmg` (Apple Silicon) or `macos-x64.dmg` (Intel) and drag VERA20K into Applications.
- **Linux:** make the `linux-x64.AppImage` (most PCs) or `linux-arm64.AppImage` (64-bit ARM systems, such as a Raspberry Pi 5 with 64-bit Raspberry Pi OS) executable and start it.
EOF
  if [ "${LAUNCHER:-}" = 1 ]; then
    echo '- **Launcher (optional):** the `vera20k-launcher` files install a desktop launcher for online games, which starts the game you installed: its `-setup.exe` for Windows, its `macos-universal.dmg` for any Mac, or its `linux-x64.deb` for Ubuntu 22.04 or later, Debian 12 or later and systems based on them, such as Mint (install it with `sudo apt install ./` and the file name).'
  fi
  echo
  echo "Source code is free software under the [GNU GPL version 3]($repo_url/blob/$COMMIT/LICENSE-GPL) (see [LEGAL.md]($repo_url/blob/$COMMIT/LEGAL.md))."
} > "$out"
cat "$out"
