use anyhow::{Context, Result, bail, ensure};
use data_encoding::BASE32_NOPAD;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const ALPN: &[u8] = b"showscreen/1";
pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_CONTROL_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_VIDEO_FRAME_BYTES: usize = 16 * 1024 * 1024;

pub fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}

/// Generates a random 128-bit session secret.
pub fn generate_secret() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    rand::fill(&mut bytes);
    bytes
}

/// Derives a 4-character human-verifiable SAS code from both peer IDs and the session secret.
/// Excludes visually ambiguous characters (0, O, 1, I, L).
pub fn derive_sas_code(host_id: &[u8], helper_id: &[u8], secret: &[u8; 16]) -> String {
    const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"showscreen-sas-v1");
    hasher.update(host_id);
    hasher.update(helper_id);
    hasher.update(secret);
    let hash = hasher.finalize();
    let b = hash.as_bytes();
    (0..4)
        .map(|i| ALPHABET[(b[i] as usize) % ALPHABET.len()] as char)
        .collect()
}

/// Self-contained copy/paste invite code created by the host ("Show my screen").
/// Encodes the iroh endpoint ticket plus a 128-bit ephemeral session secret.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionInvite {
    pub version: u32,
    pub ticket: String,
    pub secret_b32: String,
    #[serde(default)]
    pub host_label: String,
}

impl SessionInvite {
    pub fn new(ticket: String, secret: [u8; 16], host_label: String) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            ticket,
            secret_b32: BASE32_NOPAD.encode(&secret),
            host_label,
        }
    }

    pub fn secret_bytes(&self) -> Result<[u8; 16]> {
        let raw = BASE32_NOPAD
            .decode(self.secret_b32.trim().as_bytes())
            .context("invalid session secret encoding")?;
        ensure!(raw.len() == 16, "session secret must be 16 bytes");
        let mut out = [0u8; 16];
        out.copy_from_slice(&raw);
        Ok(out)
    }

    /// Encodes as a single clean copy/paste string prefixed with `SHOW-`.
    pub fn encode(&self) -> Result<String> {
        let json = serde_json::to_vec(self)?;
        let compressed = zstd::encode_all(json.as_slice(), 3)?;
        let body = base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            compressed,
        );
        Ok(format!("SHOW-{body}"))
    }

    /// Parses a `SHOW-...` invite string (ignoring accidental surrounding whitespace/newlines).
    pub fn decode(input: &str) -> Result<Self> {
        let cleaned: String = input.chars().filter(|c| !c.is_whitespace()).collect();
        let body = cleaned
            .strip_prefix("SHOW-")
            .or_else(|| cleaned.strip_prefix("show-"))
            .context("ShowScreen code must start with SHOW-")?;
        let compressed =
            base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, body)
                .context("invalid ShowScreen code")?;
        let json = zstd::decode_all(compressed.as_slice()).context("corrupted ShowScreen code")?;
        let invite: Self = serde_json::from_slice(&json).context("invalid ShowScreen payload")?;
        ensure!(
            invite.version == PROTOCOL_VERSION,
            "unsupported ShowScreen protocol version {}",
            invite.version
        );
        let _ = invite.secret_bytes()?;
        Ok(invite)
    }
}

/// Live permission level enforced strictly on the host side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PermissionLevel {
    /// Helper & AI can view the screen and read accessibility info; no input or overlays.
    #[default]
    ViewOnly,
    /// Helper & AI can view and draw visual highlight guides on screen; no mouse/keyboard clicks.
    Guide,
    /// Helper & AI can send mouse, keyboard, scroll and clipboard actions (subject to safety guards).
    Control,
}

impl PermissionLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::ViewOnly => "View only",
            Self::Guide => "Guide",
            Self::Control => "Full control",
        }
    }

    pub fn allows_annotations(self) -> bool {
        matches!(self, Self::Guide | Self::Control)
    }

    pub fn allows_input(self) -> bool {
        matches!(self, Self::Control)
    }
}

/// Helper-side policy governing what connected local AI agents are permitted to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AiMode {
    /// AI bridge refuses all requests.
    Off,
    /// AI can inspect screenshots, UI tree, sysinfo, and draw highlights (cannot click/type).
    #[default]
    Copilot,
    /// AI input actions enter a 1-click visual approval queue for the human helper.
    Supervised,
    /// AI executes input actions live with a visible labeled AI cursor (Esc stops immediately).
    Autonomous,
}

impl AiMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Copilot => "Copilot",
            Self::Supervised => "Supervised",
            Self::Autonomous => "Auto",
        }
    }
}

/// Provenance of every remote action so both sides can distinguish Human vs AI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Actor {
    Human { name: String },
    Ai { agent: String },
}

impl Actor {
    pub fn is_ai(&self) -> bool {
        matches!(self, Self::Ai { .. })
    }

    pub fn display_name(&self) -> String {
        match self {
            Self::Human { name } => {
                if name.trim().is_empty() {
                    "Helper".to_string()
                } else {
                    name.clone()
                }
            }
            Self::Ai { agent } => {
                if agent.trim().is_empty() {
                    "AI".to_string()
                } else {
                    format!("AI · {agent}")
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseBtn {
    Left,
    Right,
    Middle,
}

/// Portable, OS-independent key representation mapped to native OS events on the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyToken {
    Char(char),
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    Space,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Control,
    Alt,
    Shift,
    Meta,
    CapsLock,
    F(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum VideoCodecKind {
    H264 = 1,
    ZstdRgba = 2,
}

impl VideoCodecKind {
    pub fn from_u8(v: u8) -> Result<Self> {
        match v {
            1 => Ok(Self::H264),
            2 => Ok(Self::ZstdRgba),
            other => bail!("unknown video codec tag {other}"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::ZstdRgba => "Lossless",
        }
    }
}

/// Structured UI element from the remote OS accessibility tree.
/// Password fields are flagged and NEVER contain raw secret values.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UiNode {
    pub role: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[serde(default)]
    pub focused: bool,
    #[serde(default)]
    pub is_password: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UiTree {
    pub captured_us: u64,
    pub screen_width: u32,
    pub screen_height: u32,
    pub active_window: Option<String>,
    pub password_field_focused: bool,
    pub nodes: Vec<UiNode>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MonitorInfo {
    pub id: u32,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SysInfo {
    pub os: String,
    pub arch: String,
    pub showscreen_version: String,
    pub host_label: String,
    pub monitors: Vec<MonitorInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub ts_us: u64,
    pub actor: Actor,
    pub summary: String,
    pub blocked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub id: u64,
    /// Normalized screen coordinates (0.0..=1.0).
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub label: String,
    pub ttl_ms: u32,
    pub actor: Actor,
}

/// Reliable ordered messages carried over QUIC stream 0.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMessage {
    Hello {
        version: u32,
        secret_b32: String,
        helper_name: String,
        #[serde(default)]
        prefer_lossless: bool,
    },
    AwaitingApproval {
        sas_code: String,
        host_label: String,
    },
    Welcome {
        version: u32,
        host_label: String,
        sas_code: String,
        width: u32,
        height: u32,
        permission: PermissionLevel,
        ai_paused: bool,
        privacy_paused: bool,
        codec: VideoCodecKind,
        sysinfo: SysInfo,
    },
    Rejected {
        reason: String,
    },
    PermissionChanged {
        permission: PermissionLevel,
        ai_paused: bool,
        privacy_paused: bool,
    },
    PointerMove {
        x: f64,
        y: f64,
        actor: Actor,
    },
    MouseButton {
        button: MouseBtn,
        down: bool,
        x: Option<f64>,
        y: Option<f64>,
        actor: Actor,
    },
    Click {
        button: MouseBtn,
        x: f64,
        y: f64,
        double: bool,
        actor: Actor,
    },
    Drag {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        button: MouseBtn,
        actor: Actor,
    },
    Key {
        key: KeyToken,
        down: bool,
        actor: Actor,
    },
    KeyCombo {
        keys: Vec<KeyToken>,
        actor: Actor,
    },
    TypeText {
        text: String,
        actor: Actor,
    },
    Scroll {
        dx: f32,
        dy: f32,
        x: Option<f64>,
        y: Option<f64>,
        actor: Actor,
    },
    ReleaseAll,
    Annotate(Annotation),
    ClearAnnotations,
    AskUser {
        id: u64,
        message: String,
        actor: Actor,
    },
    AskUserReply {
        id: u64,
        done: bool,
        note: Option<String>,
    },
    GetUiTree {
        request_id: u64,
    },
    UiTreeResult {
        request_id: u64,
        tree: UiTree,
    },
    GetSysInfo {
        request_id: u64,
    },
    SysInfoResult {
        request_id: u64,
        info: SysInfo,
    },
    GetClipboard {
        request_id: u64,
    },
    ClipboardResult {
        request_id: u64,
        text: Option<String>,
    },
    SetClipboard {
        text: String,
        actor: Actor,
    },
    RequestKeyframe,
    Ping {
        ts_us: u64,
    },
    Pong {
        ts_us: u64,
        host_us: u64,
    },
    Audit(AuditEntry),
    ActionRejected {
        reason: String,
    },
}

/// Binary packet for one encoded video frame carried on an independent QUIC uni-stream.
#[derive(Debug, Clone)]
pub struct VideoPacket {
    pub sequence: u64,
    pub captured_us: u64,
    pub width: u32,
    pub height: u32,
    pub codec: VideoCodecKind,
    pub keyframe: bool,
    pub privacy_shield: bool,
    pub data: Vec<u8>,
}

impl VideoPacket {
    const HEADER_LEN: usize = 26;

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::HEADER_LEN + self.data.len());
        out.extend_from_slice(&self.sequence.to_be_bytes());
        out.extend_from_slice(&self.captured_us.to_be_bytes());
        out.extend_from_slice(&self.width.to_be_bytes());
        out.extend_from_slice(&self.height.to_be_bytes());
        out.push(self.codec as u8);
        let flags = (u8::from(self.keyframe)) | (u8::from(self.privacy_shield) << 1);
        out.push(flags);
        out.extend_from_slice(&self.data);
        out
    }

    pub fn decode(raw: &[u8]) -> Result<Self> {
        ensure!(
            raw.len() > Self::HEADER_LEN && raw.len() <= MAX_VIDEO_FRAME_BYTES,
            "invalid video packet length {}",
            raw.len()
        );
        let sequence = u64::from_be_bytes(raw[0..8].try_into().unwrap());
        let captured_us = u64::from_be_bytes(raw[8..16].try_into().unwrap());
        let width = u32::from_be_bytes(raw[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(raw[20..24].try_into().unwrap());
        let codec = VideoCodecKind::from_u8(raw[24])?;
        let flags = raw[25];
        ensure!(
            (16..=8192).contains(&width) && (16..=8192).contains(&height),
            "invalid frame dimensions {width}x{height}"
        );
        Ok(Self {
            sequence,
            captured_us,
            width,
            height,
            codec,
            keyframe: (flags & 1) != 0,
            privacy_shield: (flags & 2) != 0,
            data: raw[Self::HEADER_LEN..].to_vec(),
        })
    }
}

pub async fn write_control<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    msg: &ControlMessage,
) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let payload = serde_json::to_vec(msg)?;
    ensure!(
        payload.len() <= MAX_CONTROL_BYTES,
        "control message exceeds max size"
    );
    writer.write_u32(payload.len() as u32).await?;
    writer.write_all(&payload).await?;
    Ok(())
}

pub async fn read_control<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<ControlMessage> {
    use tokio::io::AsyncReadExt;
    let len = reader.read_u32().await? as usize;
    ensure!(
        len > 0 && len <= MAX_CONTROL_BYTES,
        "invalid control message size {len}"
    );
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    serde_json::from_slice(&buf).context("failed to deserialize control message")
}

/// Constant-time comparison for session secrets.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_roundtrip_and_whitespace_tolerance() {
        let secret = generate_secret();
        let invite = SessionInvite::new(
            "endpointaaabbbccc".to_string(),
            secret,
            "Marie's Laptop".to_string(),
        );
        let code = invite.encode().unwrap();
        assert!(code.starts_with("SHOW-"));
        let spaced = format!("  {}\n  ", code);
        let decoded = SessionInvite::decode(&spaced).unwrap();
        assert_eq!(decoded, invite);
        assert_eq!(decoded.secret_bytes().unwrap(), secret);
    }

    #[test]
    fn sas_code_is_deterministic_and_unambiguous() {
        let secret = [7u8; 16];
        let a = derive_sas_code(b"host-1", b"helper-1", &secret);
        let b = derive_sas_code(b"host-1", b"helper-1", &secret);
        let c = derive_sas_code(b"host-1", b"helper-2", &secret);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 4);
        assert!(!a.contains(['0', 'O', '1', 'I', 'L']));
    }

    #[test]
    fn video_packet_roundtrip() {
        let pkt = VideoPacket {
            sequence: 42,
            captured_us: 123_456,
            width: 1280,
            height: 720,
            codec: VideoCodecKind::H264,
            keyframe: true,
            privacy_shield: false,
            data: vec![0, 0, 0, 1, 0x67, 0x42],
        };
        let raw = pkt.encode();
        let back = VideoPacket::decode(&raw).unwrap();
        assert_eq!(back.sequence, 42);
        assert_eq!(back.width, 1280);
        assert_eq!(back.height, 720);
        assert_eq!(back.codec, VideoCodecKind::H264);
        assert!(back.keyframe);
        assert!(!back.privacy_shield);
        assert_eq!(back.data, pkt.data);
    }
}
