use crate::protocol::{KeyToken, MouseBtn};
use anyhow::{Context, Result};
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

pub trait InputInjector: Send {
    fn move_pointer(&mut self, nx: f64, ny: f64, bounds: (i32, i32, u32, u32)) -> Result<()>;
    fn mouse_button(
        &mut self,
        button: MouseBtn,
        down: bool,
        pos: Option<(f64, f64)>,
        bounds: (i32, i32, u32, u32),
    ) -> Result<()>;
    fn click(
        &mut self,
        button: MouseBtn,
        nx: f64,
        ny: f64,
        double: bool,
        bounds: (i32, i32, u32, u32),
    ) -> Result<()>;
    fn drag(
        &mut self,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        button: MouseBtn,
        bounds: (i32, i32, u32, u32),
    ) -> Result<()>;
    fn key(&mut self, key: &KeyToken, down: bool) -> Result<()>;
    fn key_combo(&mut self, keys: &[KeyToken]) -> Result<()>;
    fn type_text(&mut self, text: &str) -> Result<()>;
    fn scroll(
        &mut self,
        dx: f32,
        dy: f32,
        pos: Option<(f64, f64)>,
        bounds: (i32, i32, u32, u32),
    ) -> Result<()>;
    /// Guaranteed cleanup so no modifier or mouse button stays stuck on disconnect or panic.
    fn release_all(&mut self);
}

fn norm_to_abs(nx: f64, ny: f64, bounds: (i32, i32, u32, u32)) -> (i32, i32) {
    let (bx, by, bw, bh) = bounds;
    let cx = nx.clamp(0.0, 1.0);
    let cy = ny.clamp(0.0, 1.0);
    let x = bx + (cx * (bw.saturating_sub(1) as f64)).round() as i32;
    let y = by + (cy * (bh.saturating_sub(1) as f64)).round() as i32;
    (x, y)
}

fn map_button(b: MouseBtn) -> Button {
    match b {
        MouseBtn::Left => Button::Left,
        MouseBtn::Right => Button::Right,
        MouseBtn::Middle => Button::Middle,
    }
}

fn map_key(k: &KeyToken) -> Key {
    match k {
        KeyToken::Char(c) => Key::Unicode(*c),
        KeyToken::Enter => Key::Return,
        KeyToken::Tab => Key::Tab,
        KeyToken::Escape => Key::Escape,
        KeyToken::Backspace => Key::Backspace,
        KeyToken::Delete => Key::Delete,
        KeyToken::Space => Key::Space,
        KeyToken::Up => Key::UpArrow,
        KeyToken::Down => Key::DownArrow,
        KeyToken::Left => Key::LeftArrow,
        KeyToken::Right => Key::RightArrow,
        KeyToken::Home => Key::Home,
        KeyToken::End => Key::End,
        KeyToken::PageUp => Key::PageUp,
        KeyToken::PageDown => Key::PageDown,
        KeyToken::Control => Key::Control,
        KeyToken::Alt => Key::Alt,
        KeyToken::Shift => Key::Shift,
        KeyToken::Meta => Key::Meta,
        KeyToken::CapsLock => Key::CapsLock,
        KeyToken::F(n) => match n {
            1 => Key::F1,
            2 => Key::F2,
            3 => Key::F3,
            4 => Key::F4,
            5 => Key::F5,
            6 => Key::F6,
            7 => Key::F7,
            8 => Key::F8,
            9 => Key::F9,
            10 => Key::F10,
            11 => Key::F11,
            _ => Key::F12,
        },
    }
}

/// Cross-platform OS input injector (Windows SendInput, macOS CGEvent, Linux X11/Wayland).
pub struct SystemInput {
    enigo: Enigo,
    held_keys: HashSet<Key>,
    held_buttons: HashSet<Button>,
}

impl SystemInput {
    pub fn new() -> Result<Self> {
        let enigo = Enigo::new(&Settings::default()).context(
            "failed to initialize OS input controller (on macOS grant Accessibility permission in System Settings)",
        )?;
        Ok(Self {
            enigo,
            held_keys: HashSet::new(),
            held_buttons: HashSet::new(),
        })
    }
}

impl InputInjector for SystemInput {
    fn move_pointer(&mut self, nx: f64, ny: f64, bounds: (i32, i32, u32, u32)) -> Result<()> {
        let (x, y) = norm_to_abs(nx, ny, bounds);
        self.enigo.move_mouse(x, y, Coordinate::Abs)?;
        Ok(())
    }

    fn mouse_button(
        &mut self,
        button: MouseBtn,
        down: bool,
        pos: Option<(f64, f64)>,
        bounds: (i32, i32, u32, u32),
    ) -> Result<()> {
        if let Some((nx, ny)) = pos {
            self.move_pointer(nx, ny, bounds)?;
        }
        let b = map_button(button);
        let dir = if down {
            self.held_buttons.insert(b);
            Direction::Press
        } else {
            self.held_buttons.remove(&b);
            Direction::Release
        };
        self.enigo.button(b, dir)?;
        Ok(())
    }

    fn click(
        &mut self,
        button: MouseBtn,
        nx: f64,
        ny: f64,
        double: bool,
        bounds: (i32, i32, u32, u32),
    ) -> Result<()> {
        self.move_pointer(nx, ny, bounds)?;
        let b = map_button(button);
        self.enigo.button(b, Direction::Click)?;
        if double {
            std::thread::sleep(std::time::Duration::from_millis(45));
            self.enigo.button(b, Direction::Click)?;
        }
        Ok(())
    }

    fn drag(
        &mut self,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        button: MouseBtn,
        bounds: (i32, i32, u32, u32),
    ) -> Result<()> {
        self.move_pointer(x1, y1, bounds)?;
        let b = map_button(button);
        self.held_buttons.insert(b);
        self.enigo.button(b, Direction::Press)?;
        let steps = 8;
        for step in 1..=steps {
            let t = step as f64 / steps as f64;
            let nx = x1 + (x2 - x1) * t;
            let ny = y1 + (y2 - y1) * t;
            let _ = self.move_pointer(nx, ny, bounds);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        self.held_buttons.remove(&b);
        self.enigo.button(b, Direction::Release)?;
        Ok(())
    }

    fn key(&mut self, key: &KeyToken, down: bool) -> Result<()> {
        let k = map_key(key);
        let dir = if down {
            self.held_keys.insert(k);
            Direction::Press
        } else {
            self.held_keys.remove(&k);
            Direction::Release
        };
        self.enigo.key(k, dir)?;
        Ok(())
    }

    fn key_combo(&mut self, keys: &[KeyToken]) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        for k in keys {
            let ek = map_key(k);
            self.held_keys.insert(ek);
            self.enigo.key(ek, Direction::Press)?;
        }
        for k in keys.iter().rev() {
            let ek = map_key(k);
            self.held_keys.remove(&ek);
            let _ = self.enigo.key(ek, Direction::Release);
        }
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<()> {
        self.enigo.text(text)?;
        Ok(())
    }

    fn scroll(
        &mut self,
        dx: f32,
        dy: f32,
        pos: Option<(f64, f64)>,
        bounds: (i32, i32, u32, u32),
    ) -> Result<()> {
        if let Some((nx, ny)) = pos {
            self.move_pointer(nx, ny, bounds)?;
        }
        if dy.abs() > 0.01 {
            self.enigo.scroll(dy.round() as i32, Axis::Vertical)?;
        }
        if dx.abs() > 0.01 {
            self.enigo.scroll(dx.round() as i32, Axis::Horizontal)?;
        }
        Ok(())
    }

    fn release_all(&mut self) {
        for k in self.held_keys.drain() {
            let _ = self.enigo.key(k, Direction::Release);
        }
        for b in self.held_buttons.drain() {
            let _ = self.enigo.button(b, Direction::Release);
        }
    }
}

/// Safe recording input injector for headless tests (never touches the live OS desktop).
#[derive(Debug, Clone)]
pub enum RecordedInput {
    Move(i32, i32),
    Button(MouseBtn, bool),
    Click(MouseBtn, i32, i32, bool),
    Drag(i32, i32, i32, i32),
    Key(KeyToken, bool),
    Combo(Vec<KeyToken>),
    Text(String),
    Scroll(f32, f32),
    ReleaseAll,
}

#[derive(Clone, Default)]
pub struct RecordingInput {
    pub events: Arc<Mutex<Vec<RecordedInput>>>,
}

impl InputInjector for RecordingInput {
    fn move_pointer(&mut self, nx: f64, ny: f64, bounds: (i32, i32, u32, u32)) -> Result<()> {
        let (x, y) = norm_to_abs(nx, ny, bounds);
        self.events.lock().unwrap().push(RecordedInput::Move(x, y));
        Ok(())
    }

    fn mouse_button(
        &mut self,
        button: MouseBtn,
        down: bool,
        pos: Option<(f64, f64)>,
        bounds: (i32, i32, u32, u32),
    ) -> Result<()> {
        if let Some((nx, ny)) = pos {
            self.move_pointer(nx, ny, bounds)?;
        }
        self.events
            .lock()
            .unwrap()
            .push(RecordedInput::Button(button, down));
        Ok(())
    }

    fn click(
        &mut self,
        button: MouseBtn,
        nx: f64,
        ny: f64,
        double: bool,
        bounds: (i32, i32, u32, u32),
    ) -> Result<()> {
        let (x, y) = norm_to_abs(nx, ny, bounds);
        self.events
            .lock()
            .unwrap()
            .push(RecordedInput::Click(button, x, y, double));
        Ok(())
    }

    fn drag(
        &mut self,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        _button: MouseBtn,
        bounds: (i32, i32, u32, u32),
    ) -> Result<()> {
        let (ax1, ay1) = norm_to_abs(x1, y1, bounds);
        let (ax2, ay2) = norm_to_abs(x2, y2, bounds);
        self.events
            .lock()
            .unwrap()
            .push(RecordedInput::Drag(ax1, ay1, ax2, ay2));
        Ok(())
    }

    fn key(&mut self, key: &KeyToken, down: bool) -> Result<()> {
        self.events
            .lock()
            .unwrap()
            .push(RecordedInput::Key(key.clone(), down));
        Ok(())
    }

    fn key_combo(&mut self, keys: &[KeyToken]) -> Result<()> {
        self.events
            .lock()
            .unwrap()
            .push(RecordedInput::Combo(keys.to_vec()));
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<()> {
        self.events
            .lock()
            .unwrap()
            .push(RecordedInput::Text(text.to_string()));
        Ok(())
    }

    fn scroll(
        &mut self,
        dx: f32,
        dy: f32,
        _pos: Option<(f64, f64)>,
        _bounds: (i32, i32, u32, u32),
    ) -> Result<()> {
        self.events
            .lock()
            .unwrap()
            .push(RecordedInput::Scroll(dx, dy));
        Ok(())
    }

    fn release_all(&mut self) {
        self.events.lock().unwrap().push(RecordedInput::ReleaseAll);
    }
}

/// Parses human-readable key names like "Enter", "Ctrl+C", "Cmd+Shift+P", "a".
pub fn parse_key_combo(spec: &str) -> Result<Vec<KeyToken>> {
    let mut out = Vec::new();
    for raw in spec.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = raw.to_ascii_lowercase();
        let tok = match lower.as_str() {
            "enter" | "return" => KeyToken::Enter,
            "tab" => KeyToken::Tab,
            "esc" | "escape" => KeyToken::Escape,
            "backspace" | "bksp" => KeyToken::Backspace,
            "del" | "delete" => KeyToken::Delete,
            "space" => KeyToken::Space,
            "up" => KeyToken::Up,
            "down" => KeyToken::Down,
            "left" => KeyToken::Left,
            "right" => KeyToken::Right,
            "home" => KeyToken::Home,
            "end" => KeyToken::End,
            "pageup" | "pgup" => KeyToken::PageUp,
            "pagedown" | "pgdn" => KeyToken::PageDown,
            "ctrl" | "control" => KeyToken::Control,
            "alt" | "option" | "opt" => KeyToken::Alt,
            "shift" => KeyToken::Shift,
            "cmd" | "command" | "meta" | "super" | "win" => KeyToken::Meta,
            "capslock" => KeyToken::CapsLock,
            f if f.starts_with('f') && f.len() <= 3 => {
                if let Ok(n) = f[1..].parse::<u8>()
                    && (1..=12).contains(&n)
                {
                    KeyToken::F(n)
                } else {
                    anyhow::bail!("unknown key '{raw}'")
                }
            }
            _ => {
                let mut chars = raw.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => KeyToken::Char(c),
                    _ => anyhow::bail!("unknown key '{raw}'"),
                }
            }
        };
        out.push(tok);
    }
    anyhow::ensure!(!out.is_empty(), "empty key specification");
    Ok(out)
}
