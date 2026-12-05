# Changelog

All notable changes to ShowScreen are documented in this file.

## [1.0.0] - 2026-12-05

### Added
- Peer-to-peer QUIC remote support (`iroh`) with automatic end-to-end encrypted relay fallback (`--lan-only` and `--relay` flags).
- Ephemeral 6-digit phone codes via `code.showscreen.org` (5-minute TTL, single-use burn) alongside offline `SHOW-...` invite tickets.
- Host-enforced safety controls: explicit approval modal with 4-character verification code, `View Only` / `Guide` / `Full Control` levels, Privacy Pause shield, automatic password-field AI redaction, double-Esc panic revoke, and live audit log.
- Built-in Model Context Protocol server (`showscreen mcp`) and agent CLI (`showscreen ai`) for Claude Code, Codex, Cursor, and Glyphae.
- Native Carbon Dark and Porcelain Light UI themes with 1-click theme switcher.
- Cross-platform app icon across Linux (`hicolor` 512px PNG + SVG + window icon), macOS (`AppIcon.icns`), Windows (embedded multi-size `.ico`), and web.
- Hardened 1-line installers (`install.sh` / `install.ps1`) enforcing TLS 1.2+ and fail-closed SHA-256 verification.
- Native Windows DirectX 12 (`wgpu` + WARP software fallback) and Linux `glibc 2.31+` portable release builds.
