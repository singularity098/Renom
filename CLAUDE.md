# CLAUDE.md

Notes for Claude working on Renom. See `README.md` for what the project is.

## Git workflow

* Commit and push directly to `main`. Don't create feature branches or open pull requests unless the owner asks for one.
* Claude Code setups (the web version especially) may create their own working branch for the session. Even then, don't use that branch: commit on `main` and push `main`
(`git push origin HEAD:main`). Don't push the session branch.
* This is a solo project: branches and PRs add very little here and create unwanted overhead.

## Versions, builds and updates

(owner, 2026-12-23) The version is in `Cargo.toml`, the build is the `release.yml` run number (never
rename the file: that restarts the count), the channel release, dev or local (`APP_BUILD` /
`APP_CHANNEL` at compile time). `release.yml` runs `ci.yml`'s tests, then publishes main to the
rolling `dev` pre-release and a `v<version>` tag as a release (`.github/scripts/publish-release.sh`).
`crates/renom/src/update.rs` has the About line and the daily update check (off by default in local
builds): it only notifies and links, never downloads or installs. Its choices are the one thing that
outlasts a launch (`update.json` in the config dir). Keep Actions artifact names (Yoink follows
them). Never create a version tag or release without asking.

(owner, 2026-12-25) Everything about the update check (on/off, Releases/Dev builds, Check Now
with its answer, Get it) is in the About dialog, not in the settings, in every one of the owner's
desktop apps. Check Now checks at once, whatever the daily limit and the on/off say.

## Lunar Magma, About and the licence

- Lunar Magma is the name the owner publishes this software under (owner, 2026-12-21). The About dialog (`dialogs.slint`) shows its logo.
- The logo is three white layers in `assets/lunar-magma/` (moon, lunar, magma) that `LunarMagmaLogo` colours with the theme's paint; the README uses `lunar-magma-{dark,light}.svg` beside them.
- Renom is MIT. It uses Slint under its Royalty-free licence, which asks for attribution: keep the "Made with Slint" badge in the README and the line in the About dialog.
