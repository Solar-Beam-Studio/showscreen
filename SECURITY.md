# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in ShowScreen or `code.showscreen.org`, please report it privately via [GitHub Security Advisories](https://github.com/Solar-Beam-Studio/showscreen/security/advisories/new) instead of opening a public issue.

We aim to acknowledge reports within 48 hours and publish fixes promptly.

## Security Model

- **End-to-end encrypted P2P by default**: sessions use QUIC (`iroh`) with mutual authenticated encryption. When relays are required behind strict NATs, relay traffic remains end-to-end encrypted.
- **Ephemeral 6-digit phone codes**: `code.showscreen.org` stores only a temporary mapping from a 6-digit code to an invite ticket in memory for 5 minutes and deletes it on first lookup. Screen frames, accessibility trees, inputs, and logs never pass through the code directory.
- **Offline mode**: pass `SHOWSCREEN_CODE_URL=off` or `--lan-only` to avoid any external directory or relay.
- **Host-enforced authorization**: every connection requires explicit approval with a 4-character verification code. Input control is disabled by default (`View Only`) and can be revoked instantly by pressing `Esc` twice.
- **AI safety boundaries**: password and secret UI nodes are redacted before leaving the host, and every AI action is recorded in the visible host audit log.
- **Verified downloads**: all release binaries are published with `SHA256SUMS.txt`, and the official install scripts (`install.sh` / `install.ps1`) enforce TLS 1.2+ and fail-closed SHA-256 verification before installing.
