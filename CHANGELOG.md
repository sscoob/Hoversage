# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-05

### Added

- Windows tray app showing live AI subscription usage on hover.
- Pure native Rust UI (Win32, Direct2D, DirectWrite); no WebView2 or Electron.
- Auto-detected providers: Claude Code, Codex, Google Antigravity, GitHub Copilot, Gemini CLI.
- Local-only, in-memory credential handling; tokens are never logged or persisted.
