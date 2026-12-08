# Changelog

All notable changes to soru are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- `soru push <dir> <target>` command line, with `--mode replace|overlay|add`, `-m`, `--dry-run` and `-y`. The push itself isn't implemented yet.
- Target syntax `<remote>[@<branch>]:<path>`, with `owner/repo` shorthand for GitHub and clear errors for malformed targets.
