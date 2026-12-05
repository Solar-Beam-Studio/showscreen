# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in ShowScreen or `code.showscreen.org`, please report it privately via [GitHub Security Advisories](https://github.com/Solar-Beam-Studio/showscreen/security/advisories/new) instead of opening a public issue.

We aim to acknowledge reports within 48 hours and publish fixes promptly.

## Security Model & Boundaries

- **End-to-end encrypted P2P by default**: sessions use QUIC (`iroh`) with mutual authenticated encryption. When relays are required behind strict NATs, relay traffic remains end-to-end encrypted. Pass `--lan-only` or `--relay https://...` to avoid public relays.
- **Ephemeral 6-digit phone codes (`code.showscreen.org`)**: stores a temporary 6-digit code to `SHOW-...` ticket mapping in memory for 5 minutes (Cloudflare Durable Object), rate-limited per `/64` prefix, and burns it on first lookup. Screen frames, accessibility trees, inputs, and logs never touch the directory. Note that the `SHOW-...` endpoint ticket and requester IP transit Cloudflare briefly during code exchange; pass `SHOWSCREEN_CODE_URL=off` to bypass the directory completely and use offline `SHOW-...` tickets.
- **Host-enforced authorization**: every connection requires explicit host approval with a 4-character check code. Input control starts disabled (`View Only`) and pressing `Esc` twice freezes control immediately.
- **AI safety boundaries (important nuance)**:
  - Accessibility-tree values for password fields are scrubbed to `[REDACTED]` before leaving the host, and AI text input is blocked while a password field is focused.
  - **Screen frames sent to vision models are not pixel-redacted.** Before opening terminals with `.env` files, API tokens, or password managers, toggle **Privacy Shield** or switch AI mode to **Off**.
  - Every human and AI action is logged live on the host.
- **Downloads & installers**: release builds publish `SHA256SUMS.txt` on both `showscreen.org` and GitHub Releases. The optional `install.sh` / `install.ps1` scripts enforce TLS 1.2+ and fail-closed SHA-256 verification against `SHA256SUMS.txt` (protecting transfer integrity; detached cryptographic signing and OS code-signing/notarization are planned for future releases).
