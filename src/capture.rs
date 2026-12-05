use crate::codec::RawFrame;
use crate::protocol::{MonitorInfo, now_us};
use anyhow::{Context, Result, bail};

pub trait ScreenCapture: Send {
    fn capture(&mut self) -> Result<RawFrame>;
    fn monitors(&self) -> Vec<MonitorInfo>;
    fn bounds(&self) -> (i32, i32, u32, u32);
}

/// Cross-platform live screen capture powered by `xcap`
/// (Windows Graphics Capture / DXGI, macOS ScreenCaptureKit / CoreGraphics, Linux X11 / PipeWire).
pub struct SystemCapture {
    monitor_index: usize,
    monitors: Vec<MonitorInfo>,
    cached_bounds: (i32, i32, u32, u32),
}

impl SystemCapture {
    pub fn new(monitor_index: usize) -> Result<Self> {
        let all = xcap::Monitor::all().context(
            "unable to list displays (on macOS grant Screen Recording permission in System Settings; on Linux check PipeWire/X11)",
        )?;
        if all.is_empty() {
            bail!("no displays detected");
        }
        let mut infos = Vec::with_capacity(all.len());
        for (idx, m) in all.iter().enumerate() {
            infos.push(MonitorInfo {
                id: m.id().unwrap_or(idx as u32),
                name: m
                    .friendly_name()
                    .or_else(|_| m.name())
                    .unwrap_or_else(|_| format!("Display {}", idx + 1)),
                width: m.width().unwrap_or(1920),
                height: m.height().unwrap_or(1080),
                scale_factor: m.scale_factor().unwrap_or(1.0),
                is_primary: m.is_primary().unwrap_or(idx == 0),
            });
        }
        let chosen = if monitor_index < all.len() {
            monitor_index
        } else {
            infos.iter().position(|m| m.is_primary).unwrap_or(0)
        };
        let mon = &all[chosen];
        let bounds = (
            mon.x().unwrap_or(0),
            mon.y().unwrap_or(0),
            mon.width().unwrap_or(1920),
            mon.height().unwrap_or(1080),
        );
        Ok(Self {
            monitor_index: chosen,
            monitors: infos,
            cached_bounds: bounds,
        })
    }

    pub fn list_monitors() -> Vec<MonitorInfo> {
        let Ok(all) = xcap::Monitor::all() else {
            return Vec::new();
        };
        all.iter()
            .enumerate()
            .map(|(idx, m)| MonitorInfo {
                id: m.id().unwrap_or(idx as u32),
                name: m
                    .friendly_name()
                    .or_else(|_| m.name())
                    .unwrap_or_else(|_| format!("Display {}", idx + 1)),
                width: m.width().unwrap_or(1920),
                height: m.height().unwrap_or(1080),
                scale_factor: m.scale_factor().unwrap_or(1.0),
                is_primary: m.is_primary().unwrap_or(idx == 0),
            })
            .collect()
    }
}

impl ScreenCapture for SystemCapture {
    fn capture(&mut self) -> Result<RawFrame> {
        let all = xcap::Monitor::all().context("failed to refresh monitor list")?;
        let mon = all
            .get(self.monitor_index)
            .or_else(|| all.first())
            .context("target monitor is no longer available")?;
        let img = mon.capture_image().context("screen capture failed")?;
        let (width, height) = img.dimensions();
        self.cached_bounds = (mon.x().unwrap_or(0), mon.y().unwrap_or(0), width, height);
        Ok(RawFrame {
            width,
            height,
            rgba: img.into_raw(),
            captured_us: now_us(),
        })
    }

    fn monitors(&self) -> Vec<MonitorInfo> {
        self.monitors.clone()
    }

    fn bounds(&self) -> (i32, i32, u32, u32) {
        self.cached_bounds
    }
}

/// Deterministic animated test pattern source for headless QA, benchmarks, and end-to-end tests.
pub struct SyntheticCapture {
    width: u32,
    height: u32,
    tick: u32,
}

impl SyntheticCapture {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width: (width & !1).max(320),
            height: (height & !1).max(180),
            tick: 0,
        }
    }
}

impl ScreenCapture for SyntheticCapture {
    fn capture(&mut self) -> Result<RawFrame> {
        self.tick = self.tick.wrapping_add(1);
        let w = self.width;
        let h = self.height;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        // Clean light desktop surface (#F4F6FA)
        for px in rgba.chunks_exact_mut(4) {
            px.copy_from_slice(&[244, 246, 250, 255]);
        }
        // Top header bar (#1E293B)
        let bar_h = 44.min(h);
        for y in 0..bar_h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                rgba[i..i + 4].copy_from_slice(&[30, 41, 59, 255]);
            }
        }
        // Primary blue "Settings" mock button (center-left)
        fill_rect(&mut rgba, (w, h), (80, 120, 220, 56), [37, 99, 235, 255]);
        // Emerald "Fix Network" mock button
        fill_rect(&mut rgba, (w, h), (340, 120, 220, 56), [5, 150, 105, 255]);
        // Moving progress pulse to prove live frame updates
        let pulse_x = (self.tick * 12) % w.saturating_sub(80).max(1);
        fill_rect(
            &mut rgba,
            (w, h),
            (pulse_x, h - 24, 80, 10),
            [37, 99, 235, 255],
        );

        Ok(RawFrame {
            width: w,
            height: h,
            rgba,
            captured_us: now_us(),
        })
    }

    fn monitors(&self) -> Vec<MonitorInfo> {
        vec![MonitorInfo {
            id: 0,
            name: "Synthetic Test Display".to_string(),
            width: self.width,
            height: self.height,
            scale_factor: 1.0,
            is_primary: true,
        }]
    }

    fn bounds(&self) -> (i32, i32, u32, u32) {
        (0, 0, self.width, self.height)
    }
}

fn fill_rect(rgba: &mut [u8], dims: (u32, u32), rect: (u32, u32, u32, u32), color: [u8; 4]) {
    let (w, h) = dims;
    let (rx, ry, rw, rh) = rect;
    let x1 = (rx + rw).min(w);
    let y1 = (ry + rh).min(h);
    for y in ry.min(h)..y1 {
        for x in rx.min(w)..x1 {
            let i = ((y * w + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&color);
        }
    }
}
