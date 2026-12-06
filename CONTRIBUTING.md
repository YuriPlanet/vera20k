# Contributing to VERA20K

Thank you for helping build VERA20K! Before opening a pull request, please read the contribution
terms below alongside [LEGAL.md](LEGAL.md) and [AGENTS.md](AGENTS.md).

## License terms for contributions

By submitting a pull request, you agree that:

- **Code, documentation, translations, scripts, and data (everything outside standalone VERA20K
  branding and `art/`):** Your original contributions — and any material for which you are
  authorized by the copyright holders to grant these terms — are licensed under the
  [GPLv3](LICENSE-GPL) together with the [Section 7 additional terms](LEGAL.md#additional-terms) in
  [LEGAL.md](LEGAL.md) (prohibiting misrepresentation of origin, requiring changed versions to be
  marked as changed and not presented as VERA20K, and granting no trademark rights).
- **Ported or third-party open-source material:** Any third-party or ported open-source material
  included in your submission (such as code derived from Phobos, Kratos, Ares, or FFmpeg) remains
  under its own compatible license, with all required copyright, license, and attribution notices
  preserved.
- **VERA20K branding:** Standalone VERA20K branding artwork is maintainer-managed and All Rights
  Reserved (not licensed under the GPLv3; see [LEGAL.md](LEGAL.md#vera20k-branding)). Pull requests
  should not add or modify VERA20K branding artwork unless arranged separately in writing with Halvor
  Nikolai Rusten.
- **Other original project art (`art/`):** Other original artwork you contribute to `art/` (outside
  `art/branding/`) is licensed under the terms in [LEGAL.md](LEGAL.md#vera20ks-own-art).
- **Copyright and credit:** You retain copyright in your own contributions and keep full credit for
  your work.

## Origin and cleanliness requirements

By submitting a pull request, you certify that:

1. Your submission is your own original work, or third-party material whose license is compatible
   with the applicable VERA20K license above and whose required copyright, license, and attribution
   notices are preserved in full.
2. You have the right to submit the contribution on the terms above.
3. Your submission does **not** include retail Red Alert 2 / Yuri's Revenge executables, retail
   game assets, or unauthorized proprietary third-party code.
4. Your submission does **not** include unauthorized third-party branding, logos, or promotional
   material.
5. Any AI-assisted changes you submit were directed, reviewed, and verified by you before opening
   the pull request.

## Trademarks and project boundaries

Contributing to VERA20K grants no rights to use the VERA20K name, logo, or official branding
(see [The VERA20K name](LEGAL.md#the-vera20k-name)). Maintainers review and decide which pull
requests are merged into the official repository.

## Development workflow

- Start a `feature/<topic>` branch from `origin/main` and target `main` in your pull request.
- Run focused tests covering your change and include concise validation notes in the PR description.
- Follow [AGENTS.md](AGENTS.md) for repository conventions, build commands, and review standards.
