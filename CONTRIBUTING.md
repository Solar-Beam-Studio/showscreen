# Contributing to ShowScreen

Contributions, bug reports, and platform improvements are welcome.

## Prerequisites

- Rust 1.85+ (edition 2024)
- Linux: standard X11 / Wayland / PipeWire development headers (`libx11`, `libxcb`, `libpipewire`, `libwayland`)
- macOS: Xcode Command Line Tools
- Windows: MSVC or `cargo-zigbuild`

## Running Checks Locally

Before opening a pull request, run the full check script:

```sh
./check.sh
```

This runs formatting (`cargo fmt --check`), Clippy (`cargo clippy --all-targets -- -D warnings`), all unit tests, and the full peer-to-peer + MCP end-to-end integration test (`tests/e2e.rs`).

## Architecture Overview

- `src/main.rs`: CLI entry point (`gui`, `host`, `join`, `mcp`, `ai`)
- `src/ui.rs` & `src/theme.rs`: native desktop GUI (`egui` / `eframe`) with Carbon Dark and Porcelain Light themes
- `src/transport.rs` & `src/protocol.rs`: QUIC peer-to-peer transport (`iroh`) and binary control/video framing
- `src/rendezvous.rs` & `worker/`: ephemeral 6-digit phone code directory (Cloudflare Durable Object)
- `src/capture.rs`, `src/codec.rs`, `src/input.rs`, `src/a11y.rs`: screen capture, H.264/lossless video, input injection, accessibility tree + password redaction
- `src/ai_bridge.rs`: helper-side local MCP server (`showscreen mcp`) and CLI bridge (`showscreen ai`) for AI agents

## Pull Requests

- Keep changes focused and covered by unit or E2E tests where possible.
- Never commit personal paths, tokens, or secrets.
- Release builds use `--remap-path-prefix` to keep binaries reproducible and path-clean.
