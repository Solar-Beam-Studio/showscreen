use crate::protocol::{VideoCodecKind, VideoPacket, now_us};
use anyhow::{Context, Result, ensure};
use openh264::{
    OpenH264API,
    decoder::Decoder as H264Decoder,
    encoder::{
        BitRate, Encoder as H264Encoder, EncoderConfig, FrameRate, RateControlMode, UsageType,
    },
    formats::{RgbaSliceU8, YUVBuffer, YUVSource},
};

#[derive(Debug, Clone)]
pub struct RawFrame {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 pixels (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
    pub captured_us: u64,
}

impl RawFrame {
    /// Downscales (if wider than `max_width`) and ensures even dimensions for H.264 YUV420P.
    pub fn fit_even(&self, max_width: u32) -> RawFrame {
        let scale = if self.width > max_width {
            max_width as f64 / self.width as f64
        } else {
            1.0
        };
        let dst_w = (((self.width as f64 * scale) as u32) & !1).max(16);
        let dst_h = (((self.height as f64 * scale) as u32) & !1).max(16);
        if dst_w == self.width && dst_h == self.height {
            return self.clone();
        }
        let mut out = vec![0u8; (dst_w * dst_h * 4) as usize];
        let sw = self.width as usize;
        let sh = self.height as usize;
        let dw = dst_w as usize;
        let dh = dst_h as usize;
        for y in 0..dh {
            let sy = (y * sh) / dh;
            let src_row = sy * sw * 4;
            let dst_row = y * dw * 4;
            for x in 0..dw {
                let sx = (x * sw) / dw;
                let si = src_row + sx * 4;
                let di = dst_row + x * 4;
                out[di..di + 4].copy_from_slice(&self.rgba[si..si + 4]);
            }
        }
        RawFrame {
            width: dst_w,
            height: dst_h,
            rgba: out,
            captured_us: self.captured_us,
        }
    }

    /// Computes a fast sampled hash so static desktop frames can be throttled cleanly.
    pub fn visual_fingerprint(&self) -> u64 {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.width.to_le_bytes());
        hasher.update(&self.height.to_le_bytes());
        // Sample every 16th pixel (64-byte stride) for sub-millisecond change detection.
        let step = 64usize;
        let mut i = 0;
        while i + 4 <= self.rgba.len() {
            hasher.update(&self.rgba[i..i + 4]);
            i += step;
        }
        let h = hasher.finalize();
        u64::from_le_bytes(h.as_bytes()[0..8].try_into().unwrap())
    }
}

/// Generates a calm privacy-shield frame when the host pauses screen sharing (e.g. typing a password).
pub fn privacy_shield_frame(width: u32, height: u32) -> RawFrame {
    let w = (width & !1).max(640);
    let h = (height & !1).max(360);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            // Subtle calm slate gradient (#181C24 -> #222836)
            let t = y as f32 / h as f32;
            let r = (24.0 + t * 10.0) as u8;
            let g = (28.0 + t * 12.0) as u8;
            let b = (36.0 + t * 18.0) as u8;
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = 255;
        }
    }
    // Centered lock emblem box
    let bw = (w / 4).clamp(160, 320);
    let bh = (h / 5).clamp(90, 160);
    let bx = (w - bw) / 2;
    let by = (h - bh) / 2;
    for y in by..(by + bh) {
        for x in bx..(bx + bw) {
            let border = x < bx + 2 || x >= bx + bw - 2 || y < by + 2 || y >= by + bh - 2;
            let i = ((y * w + x) * 4) as usize;
            if border {
                rgba[i..i + 4].copy_from_slice(&[72, 130, 240, 255]);
            } else {
                rgba[i..i + 4].copy_from_slice(&[34, 41, 56, 255]);
            }
        }
    }
    RawFrame {
        width: w,
        height: h,
        rgba,
        captured_us: now_us(),
    }
}

pub struct VideoEncoder {
    kind: VideoCodecKind,
    h264: Option<H264Encoder>,
    dims: (u32, u32),
    bitrate_bps: u32,
    fps: f32,
    seq: u64,
    need_keyframe: bool,
}

impl VideoEncoder {
    pub fn new(kind: VideoCodecKind, bitrate_bps: u32, fps: f32) -> Result<Self> {
        Ok(Self {
            kind,
            h264: None,
            dims: (0, 0),
            bitrate_bps,
            fps,
            seq: 0,
            need_keyframe: true,
        })
    }

    pub fn kind(&self) -> VideoCodecKind {
        self.kind
    }

    pub fn request_keyframe(&mut self) {
        self.need_keyframe = true;
    }

    fn ensure_h264(&mut self, width: u32, height: u32) -> Result<&mut H264Encoder> {
        if self.h264.is_none() || self.dims != (width, height) {
            let cfg = EncoderConfig::new()
                .bitrate(BitRate::from_bps(self.bitrate_bps))
                .max_frame_rate(FrameRate::from_hz(self.fps))
                .usage_type(UsageType::ScreenContentRealTime)
                .rate_control_mode(RateControlMode::Quality)
                .adaptive_quantization(false)
                .background_detection(false)
                .skip_frames(true)
                .debug(false);
            let enc = H264Encoder::with_api_config(OpenH264API::from_source(), cfg)
                .context("failed to initialize OpenH264 encoder")?;
            self.h264 = Some(enc);
            self.dims = (width, height);
            self.need_keyframe = true;
        }
        Ok(self.h264.as_mut().unwrap())
    }

    pub fn encode(&mut self, frame: &RawFrame, privacy_shield: bool) -> Result<VideoPacket> {
        ensure!(
            frame.width.is_multiple_of(2) && frame.height.is_multiple_of(2),
            "encoded frames must have even dimensions"
        );
        self.seq += 1;
        match self.kind {
            VideoCodecKind::H264 => {
                let resized = self.h264.is_none() || self.dims != (frame.width, frame.height);
                let want_key = self.need_keyframe || resized || self.seq % 120 == 1;
                let enc = self.ensure_h264(frame.width, frame.height)?;
                if want_key {
                    enc.force_intra_frame();
                }
                let src =
                    RgbaSliceU8::new(&frame.rgba, (frame.width as usize, frame.height as usize));
                let yuv = YUVBuffer::from_rgb_source(src);
                let bitstream = enc.encode(&yuv).context("H.264 encode failed")?;
                let data = bitstream.to_vec();
                self.need_keyframe = false;
                let keyframe = want_key || contains_h264_idr(&data);
                Ok(VideoPacket {
                    sequence: self.seq,
                    captured_us: frame.captured_us,
                    width: frame.width,
                    height: frame.height,
                    codec: VideoCodecKind::H264,
                    keyframe,
                    privacy_shield,
                    data,
                })
            }
            VideoCodecKind::ZstdRgba => {
                let data = zstd::encode_all(frame.rgba.as_slice(), 1)?;
                self.need_keyframe = false;
                Ok(VideoPacket {
                    sequence: self.seq,
                    captured_us: frame.captured_us,
                    width: frame.width,
                    height: frame.height,
                    codec: VideoCodecKind::ZstdRgba,
                    keyframe: true,
                    privacy_shield,
                    data,
                })
            }
        }
    }
}

pub struct VideoDecoder {
    h264: Option<H264Decoder>,
}

impl VideoDecoder {
    pub fn new() -> Result<Self> {
        Ok(Self { h264: None })
    }

    pub fn decode(&mut self, pkt: &VideoPacket) -> Result<Option<RawFrame>> {
        match pkt.codec {
            VideoCodecKind::H264 => {
                if self.h264.is_none() {
                    self.h264 =
                        Some(H264Decoder::new().context("failed to initialize OpenH264 decoder")?);
                }
                let dec = self.h264.as_mut().unwrap();
                let Some(yuv) = dec.decode(&pkt.data).context("H.264 decode failed")? else {
                    return Ok(None);
                };
                let (w, h) = yuv.dimensions();
                let mut rgba = vec![0u8; w * h * 4];
                yuv.write_rgba8(&mut rgba);
                Ok(Some(RawFrame {
                    width: w as u32,
                    height: h as u32,
                    rgba,
                    captured_us: pkt.captured_us,
                }))
            }
            VideoCodecKind::ZstdRgba => {
                let expected = (pkt.width as usize) * (pkt.height as usize) * 4;
                let rgba = zstd::decode_all(pkt.data.as_slice())
                    .context("failed to decompress lossless frame")?;
                ensure!(
                    rgba.len() == expected,
                    "decoded lossless frame size mismatch ({} != {expected})",
                    rgba.len()
                );
                Ok(Some(RawFrame {
                    width: pkt.width,
                    height: pkt.height,
                    rgba,
                    captured_us: pkt.captured_us,
                }))
            }
        }
    }
}

fn contains_h264_idr(data: &[u8]) -> bool {
    data.windows(4)
        .any(|w| w[..3] == [0, 0, 1] && (w[3] & 0x1f) == 5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_frame(w: u32, h: u32) -> RawFrame {
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = ((x * 255) / w) as u8;
                rgba[i + 1] = ((y * 255) / h) as u8;
                rgba[i + 2] = 180;
                rgba[i + 3] = 255;
            }
        }
        RawFrame {
            width: w,
            height: h,
            rgba,
            captured_us: now_us(),
        }
    }

    #[test]
    fn h264_roundtrip_decodes_pixels() {
        let frame = test_frame(320, 180);
        let mut enc = VideoEncoder::new(VideoCodecKind::H264, 2_000_000, 30.0).unwrap();
        let mut dec = VideoDecoder::new().unwrap();
        let pkt = enc.encode(&frame, false).unwrap();
        assert!(pkt.keyframe);
        assert!(!pkt.data.is_empty());
        let decoded = dec.decode(&pkt).unwrap().expect("keyframe should decode");
        assert_eq!(decoded.width, 320);
        assert_eq!(decoded.height, 180);
        assert_eq!(decoded.rgba.len(), 320 * 180 * 4);
    }

    #[test]
    fn lossless_roundtrip_is_exact() {
        let frame = test_frame(160, 90);
        let mut enc = VideoEncoder::new(VideoCodecKind::ZstdRgba, 0, 30.0).unwrap();
        let mut dec = VideoDecoder::new().unwrap();
        let pkt = enc.encode(&frame, false).unwrap();
        let decoded = dec.decode(&pkt).unwrap().unwrap();
        assert_eq!(decoded.rgba, frame.rgba);
    }
}
