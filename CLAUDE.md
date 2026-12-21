# CLAUDE.md

Notes for Claude working on Renom. See `README.md` for what the project is.

## Git workflow

* Commit and push directly to `main`. Don't create feature branches or open pull requests unless the owner asks for one.
* Claude Code setups (the web version especially) may create their own working branch for the session. Even then, don't use that branch: commit on `main` and push `main`
(`git push origin HEAD:main`). Don't push the session branch.
* This is a solo project: branches and PRs add very little here and create unwanted overhead.

## Lunar Magma, About and the licence

- Lunar Magma is the name the owner publishes this software under (owner, 2026-12-21). The About dialog (`dialogs.slint`) shows its logo.
- The logo is three white layers in `assets/lunar-magma/` (moon, lunar, magma) that `LunarMagmaLogo` colours with the theme's paint; the README uses `lunar-magma-{dark,light}.svg` beside them.
- Renom is MIT. It uses Slint under its Royalty-free licence, which asks for attribution: keep the "Made with Slint" badge in the README and the line in the About dialog.
