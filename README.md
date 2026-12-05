<p>
  <img src="assets/icon-128.png" width="64" height="64" alt="ShowScreen icon" />
</p>

# ShowScreen

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/Solar-Beam-Studio/showscreen)](https://github.com/Solar-Beam-Studio/showscreen/releases/latest)
[![Website](https://img.shields.io/badge/download-showscreen.org-111318)](https://showscreen.org)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-4c566a)](https://showscreen.org)

Open-source, cross-platform peer-to-peer remote support built in Rust (a lightweight MIT alternative to TeamViewer and AnyDesk), with 6-digit phone codes and native AI debugging (MCP + CLI) on the helper's machine.

**Download for Windows, macOS, and Linux:** [showscreen.org](https://showscreen.org) · [GitHub Releases](https://github.com/Solar-Beam-Studio/showscreen/releases/latest)

```sh
# macOS & Linux (TLS 1.2+ and SHA-256 verified)
curl --proto '=https' --tlsv1.2 -fsSL https://showscreen.org/install.sh | sh
```

```powershell
# Windows (PowerShell, TLS 1.2+ and SHA-256 verified)
irm https://showscreen.org/install.ps1 | iex
```

| Feature | ShowScreen | TeamViewer / AnyDesk | RustDesk |
| --- | --- | --- | --- |
| Account or sign-up required | **Never** | Yes / commercial popups | Optional |
| 6-digit single-use phone codes | **Yes (5-min TTL, burned on use)** | Permanent 9-digit IDs | Permanent 9-digit IDs |
| Direct P2P QUIC + E2E encrypted relay | **Built-in (`iroh`)** | Proprietary relay | Self-hosted / relay |
| Native AI debugging (MCP + CLI) | **Built-in (`showscreen mcp`)** | No | No |
| Password-field redaction & double-Esc panic | **Host-enforced by default** | No | No |
| License | **MIT** | Proprietary | AGPL-3.0 |

### macOS (vanilla Sequoia, Apple Silicon)
![ShowScreen on vanilla macOS Sequoia](docs/macos-home.png)

### Windows 11 (vanilla, DirectX 12)
![ShowScreen on vanilla Windows 11](docs/windows-home.png)

### Linux (vanilla Ubuntu 24.04 LTS, GNOME)
![ShowScreen on vanilla Ubuntu 24.04](docs/linux-home.png)

### 6-digit phone code & Live P2P AI Viewer
![ShowScreen 6-Digit Phone Code on macOS](docs/macos-host.png)

![ShowScreen Live P2P Viewer with AI Highlight and Cursor](docs/viewer.png)

ShowScreen is designed for two people at once:
- **The person who needs help**: downloads one file from [showscreen.org](https://showscreen.org), clicks **Start sharing**, reads a **6-digit code** over the phone (`482 917`), and stays in full control at every second. No account, no admin installer, no background service.
- **The person giving help (and their AI)**: types the 6-digit code (or pastes an offline `SHOW-...` ticket), connects directly peer-to-peer with automatic end-to-end encrypted relay fallback, and can attach any local AI agent (**MCP** or **CLI**) with vision, accessibility tree reading, visual highlighting, cursor, and keyboard control, without installing any AI software or API keys on the remote computer.

## Why ShowScreen

- **6-digit phone codes + direct P2P**: short codes (`482 917`) live in memory on a tiny ephemeral directory (`code.showscreen.org`) for 5 minutes and are burned on first lookup. Zero screen pixels, clicks, or logs ever touch the server. Full offline `SHOW-...` tickets and `--lan-only` work with zero directory at all (`SHOWSCREEN_CODE_URL=off`).
- **Direct P2P + encrypted relay fallback**: built on QUIC (`iroh`). ~85-90% of sessions upgrade transparently to direct machine-to-machine P2P. When strict firewalls or mobile networks block direct connections, traffic stays end-to-end encrypted through a relay (public relays out of the box, or your own relay via `--relay https://...`).
- **Safety by default**:
  - One-time session code + 4-character verification code displayed on both screens.
  - Every connection requires explicit host approval.
  - Starts in **View only** by default; switch live between **View only**, **Guide** (draw boxes/labels without clicking), and **Full control**.
  - **Privacy Pause** replaces the stream with a blank shield while typing passwords.
  - **Password field guard**: the host automatically blocks AI keyboard input when a password field is focused and tells the AI to call `ask_user` instead.
  - **Instant kill switch**: press `Esc` twice on the host to drop back to View only, pause AI, and release all held keys.
  - **Distinct AI cursor + live activity log**: every human and AI action is labeled and visible to both sides.
- **Native AI debugging bridge (`showscreen mcp` and `showscreen ai`)**:
  - Works with Claude Code, Codex, Cursor, Glyphae, or any MCP-compatible client.
  - Helper chooses the AI policy live: **Off**, **Copilot** (vision + UI tree + highlight only), **Supervised** (each AI click/key shows a crosshair + 1-click Approve/Reject card), or **Auto** (live AI cursor, `Esc` freezes immediately).

## Quick start

Install with one command (verifies SHA-256 and adds the desktop app shortcut automatically):

```sh
# Linux & macOS
curl --proto '=https' --tlsv1.2 -fsSL https://showscreen.org/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://showscreen.org/install.ps1 | iex
```

Or download directly from [showscreen.org](https://showscreen.org) and launch the desktop app:

```sh
showscreen
```

Or run from the command line:

```sh
# Person sharing their screen (prints both a 6-digit phone code and an offline SHOW-... ticket)
showscreen host

# Helper connecting with a 6-digit code (GUI window + local AI bridge active)
showscreen join "482 917"

# Helper connecting headlessly (for pure AI / CLI debugging)
showscreen join 482917 --headless --ai-mode supervised
```

## Connect your AI (MCP)

Print the ready-to-paste MCP configuration for your AI client (or click **Copy MCP** inside the ShowScreen viewer bar):

```sh
showscreen mcp-config
```

```json
{
  "mcpServers": {
    "showscreen": {
      "command": "showscreen",
      "args": ["mcp"]
    }
  }
}
```

### Exposed AI tools

| Tool | What it does |
| --- | --- |
| `showscreen_status` | Live P2P/Relay path, latency, resolution, permission level, AI mode, recent audit log |
| `showscreen_screenshot` | Instant PNG frame from the viewer (supports pixel crop and downscale) |
| `showscreen_ui_tree` | Remote OS accessibility tree (active window, buttons, inputs, bounds; passwords redacted) |
| `showscreen_sysinfo` | Remote OS, architecture, displays, ShowScreen version |
| `showscreen_highlight` | Draw a labeled highlight box on the remote screen (works in Guide mode without clicking) |
| `showscreen_move_cursor` | Move the visible AI cursor |
| `showscreen_click` | Left/right/middle click or double-click at `(x, y)` |
| `showscreen_drag` | Drag from `(x1, y1)` to `(x2, y2)` |
| `showscreen_type` | Type UTF-8 text (blocked automatically on focused password fields) |
| `showscreen_press_key` | Press keys or shortcuts (`Enter`, `Ctrl+C`, `Cmd+Space`, `F5`) |
| `showscreen_scroll` | Vertical or horizontal scroll |
| `showscreen_clipboard_get` / `_set` | Read or write remote clipboard (Full control only) |
| `showscreen_ask_user` | Show a prompt banner on the remote screen so the user handles sensitive steps (like passwords) themselves |

Every tool is also callable directly from the shell:

```sh
showscreen ai status
showscreen ai shot /tmp/remote.png
showscreen ai tree
showscreen ai highlight 120 80 "Click Wi-Fi Settings"
showscreen ai click 190 148 --reason "Open Settings"
showscreen ai ask "Please type your Wi-Fi password and click Done"
```

## Self-hosted relay (optional)

ShowScreen works out of the box with zero servers to operate. If you want your own relay on a small VPS (for example to keep all fallback traffic in a specific region):

```sh
# Run an iroh-relay instance on your server, then pass:
showscreen --relay https://relay.your-domain.com
```

For local-network-only sessions with relays completely disabled:

```sh
showscreen --lan-only
```

## Build & verify locally

Requirements: Rust (edition 2024). On Linux: standard X11/Wayland/OpenGL development libraries (`libx11`, `libxtst`, `libwayland`, `libxkbcommon`).

```sh
./check.sh
cargo build --release
```

## License

MIT. See [LICENSE](LICENSE).
