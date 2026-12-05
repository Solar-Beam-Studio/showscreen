use crate::protocol::{MonitorInfo, SysInfo, UiNode, UiTree, now_us};
use std::process::Command;

pub trait UiTreeProvider: Send + Sync {
    fn snapshot(&self, screen_width: u32, screen_height: u32) -> UiTree;
}

/// Sanitizes a UI node so password fields are always flagged and never leak their value.
pub fn sanitize_node(node: &mut UiNode) {
    let role_l = node.role.to_ascii_lowercase();
    let name_l = node.name.to_ascii_lowercase();
    if role_l.contains("password")
        || name_l.contains("password")
        || name_l.contains("mot de passe")
        || name_l.contains("passcode")
        || name_l.contains("pin code")
    {
        node.is_password = true;
    }
    if node.is_password {
        node.value = None;
    }
    if node.name.len() > 240 {
        node.name.truncate(240);
    }
    if let Some(v) = &mut node.value
        && v.len() > 240
    {
        v.truncate(240);
    }
}

pub fn collect_sysinfo(host_label: &str, monitors: Vec<MonitorInfo>) -> SysInfo {
    SysInfo {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        showscreen_version: crate::version().to_string(),
        host_label: host_label.to_string(),
        monitors,
    }
}

pub struct SystemUiTree;

impl UiTreeProvider for SystemUiTree {
    fn snapshot(&self, screen_width: u32, screen_height: u32) -> UiTree {
        let mut tree = platform_ui_tree(screen_width, screen_height);
        for n in &mut tree.nodes {
            sanitize_node(n);
        }
        tree.password_field_focused = tree.nodes.iter().any(|n| n.focused && n.is_password);
        tree
    }
}

/// Deterministic accessibility tree for headless tests (includes a focused/unfocused password field).
pub struct SyntheticUiTree {
    pub password_focused: std::sync::atomic::AtomicBool,
}

impl SyntheticUiTree {
    pub fn new(password_focused: bool) -> Self {
        Self {
            password_focused: std::sync::atomic::AtomicBool::new(password_focused),
        }
    }
}

impl UiTreeProvider for SyntheticUiTree {
    fn snapshot(&self, screen_width: u32, screen_height: u32) -> UiTree {
        let pw_focus = self
            .password_focused
            .load(std::sync::atomic::Ordering::Relaxed);
        let mut nodes = vec![
            UiNode {
                role: "button".to_string(),
                name: "Settings".to_string(),
                value: None,
                x: 80,
                y: 120,
                w: 220,
                h: 56,
                focused: false,
                is_password: false,
            },
            UiNode {
                role: "button".to_string(),
                name: "Fix Network".to_string(),
                value: None,
                x: 340,
                y: 120,
                w: 220,
                h: 56,
                focused: false,
                is_password: false,
            },
            UiNode {
                role: "password_text".to_string(),
                name: "Wi-Fi Password".to_string(),
                value: Some("super-secret-must-be-redacted".to_string()),
                x: 80,
                y: 220,
                w: 320,
                h: 40,
                focused: pw_focus,
                is_password: true,
            },
        ];
        for n in &mut nodes {
            sanitize_node(n);
        }
        UiTree {
            captured_us: now_us(),
            screen_width,
            screen_height,
            active_window: Some("ShowScreen Synthetic Desktop".to_string()),
            password_field_focused: nodes.iter().any(|n| n.focused && n.is_password),
            nodes,
            source: "synthetic".to_string(),
        }
    }
}

#[cfg(target_os = "linux")]
fn platform_ui_tree(screen_width: u32, screen_height: u32) -> UiTree {
    // Lightweight best-effort query of active window + AT-SPI2 nodes when available.
    // Never blocks or crashes on headless/Wayland systems without AT-SPI.
    let script = r#"
import json
out = {"active_window": None, "nodes": [], "source": "linux-atspi"}
try:
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi
    desktop = Atspi.get_desktop(0)
    def walk(obj, depth=0):
        if len(out["nodes"]) >= 120 or depth > 6:
            return
        try:
            role = obj.get_role_name() or ""
            name = obj.get_name() or ""
            states = obj.get_state_set()
            focused = states.contains(Atspi.StateType.FOCUSED) if states else False
            showing = states.contains(Atspi.StateType.SHOWING) if states else True
            if showing and (name or role in ("push button", "text", "password text", "entry", "menu item", "check box", "combo box")):
                comp = obj.get_component_iface()
                if comp:
                    ext = comp.get_extents(Atspi.CoordType.SCREEN)
                    if ext.width > 0 and ext.height > 0:
                        out["nodes"].append({
                            "role": role,
                            "name": name[:200],
                            "value": None,
                            "x": int(ext.x),
                            "y": int(ext.y),
                            "w": int(ext.width),
                            "h": int(ext.height),
                            "focused": bool(focused),
                            "is_password": "password" in role.lower(),
                        })
            count = min(obj.get_child_count(), 40)
            for i in range(count):
                child = obj.get_child_at_index(i)
                if child:
                    walk(child, depth + 1)
        except Exception:
            pass
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if not app:
            continue
        for j in range(app.get_child_count()):
            win = app.get_child_at_index(j)
            if not win:
                continue
            st = win.get_state_set()
            if st and st.contains(Atspi.StateType.ACTIVE):
                out["active_window"] = win.get_name() or app.get_name()
                walk(win, 0)
                break
        if out["active_window"]:
            break
except Exception:
    out["source"] = "linux-fallback"
print(json.dumps(out))
"#;

    let mut tree = UiTree {
        captured_us: now_us(),
        screen_width,
        screen_height,
        active_window: None,
        password_field_focused: false,
        nodes: Vec::new(),
        source: "linux-fallback".to_string(),
    };
    if let Ok(output) = Command::new("python3").args(["-c", script]).output()
        && output.status.success()
        && let Ok(parsed) = serde_json::from_slice::<serde_json::Value>(&output.stdout)
    {
        tree.active_window = parsed["active_window"].as_str().map(str::to_string);
        tree.source = parsed["source"]
            .as_str()
            .unwrap_or("linux-atspi")
            .to_string();
        if let Ok(nodes) = serde_json::from_value::<Vec<UiNode>>(parsed["nodes"].clone()) {
            tree.nodes = nodes;
        }
    }
    tree
}

#[cfg(target_os = "macos")]
fn platform_ui_tree(screen_width: u32, screen_height: u32) -> UiTree {
    let mut tree = UiTree {
        captured_us: now_us(),
        screen_width,
        screen_height,
        active_window: None,
        password_field_focused: false,
        nodes: Vec::new(),
        source: "macos-ax".to_string(),
    };
    let script = r#"
tell application "System Events"
    set frontApp to first application process whose frontmost is true
    set appName to name of frontApp
    set winTitle to ""
    try
        set winTitle to name of front window of frontApp
    end try
    return appName & " — " & winTitle
end tell
"#;
    if let Ok(out) = Command::new("osascript").args(["-e", script]).output()
        && out.status.success()
    {
        let title = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !title.is_empty() {
            tree.active_window = Some(title);
        }
    }
    tree
}

#[cfg(target_os = "windows")]
fn platform_ui_tree(screen_width: u32, screen_height: u32) -> UiTree {
    let mut tree = UiTree {
        captured_us: now_us(),
        screen_width,
        screen_height,
        active_window: None,
        password_field_focused: false,
        nodes: Vec::new(),
        source: "windows-uia".to_string(),
    };
    let ps = r#"
Add-Type -AssemblyName UIAutomationClient
$focused = [System.Windows.Automation.AutomationElement]::FocusedElement
$root = [System.Windows.Automation.AutomationElement]::RootElement
$res = @{ active_window = $null; nodes = @() }
if ($focused -ne $null) {
    $res.active_window = $focused.Current.Name
    $rect = $focused.Current.BoundingRectangle
    $res.nodes += @{
        role = $focused.Current.ControlType.ProgrammaticName
        name = $focused.Current.Name
        value = $null
        x = [int]$rect.X
        y = [int]$rect.Y
        w = [int]$rect.Width
        h = [int]$rect.Height
        focused = $true
        is_password = [bool]$focused.Current.IsPassword
    }
}
$res | ConvertTo-Json -Compress
"#;
    if let Ok(out) = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .output()
        && out.status.success()
        && let Ok(parsed) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
    {
        tree.active_window = parsed["active_window"].as_str().map(str::to_string);
        if let Ok(nodes) = serde_json::from_value::<Vec<UiNode>>(parsed["nodes"].clone()) {
            tree.nodes = nodes;
        }
    }
    tree
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn platform_ui_tree(screen_width: u32, screen_height: u32) -> UiTree {
    UiTree {
        captured_us: now_us(),
        screen_width,
        screen_height,
        active_window: None,
        password_field_focused: false,
        nodes: Vec::new(),
        source: "unsupported".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_nodes_are_always_redacted() {
        let provider = SyntheticUiTree::new(true);
        let tree = provider.snapshot(1280, 720);
        assert!(tree.password_field_focused);
        let pw = tree
            .nodes
            .iter()
            .find(|n| n.name == "Wi-Fi Password")
            .unwrap();
        assert!(pw.is_password);
        assert!(pw.value.is_none(), "password field value must never leak");
    }
}
