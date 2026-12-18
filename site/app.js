(() => {
  const html = document.documentElement;
  const themeBtn = document.getElementById("theme-toggle");
  const stageImg = document.getElementById("stage-img");
  const stageVideo = document.getElementById("stage-video");
  const stageOsBar = document.getElementById("stage-os-bar");
  const stageCaption = document.getElementById("stage-caption");
  const segBtns = [...document.querySelectorAll(".seg-btn")];
  const osTabs = [...document.querySelectorAll(".os-tab")];
  const osTipEl = document.getElementById("os-tip");
  const toggleOsTipBtn = document.getElementById("toggle-os-tip");

  const osLabels = {
    macos: "vanilla macOS Sequoia (Apple Silicon)",
    windows: "vanilla Windows 11 (DirectX 12)",
    linux: "vanilla Ubuntu 24.04 LTS (GNOME)",
  };

  const osTips = {
    windows: "<strong>Windows first run:</strong> Because v1.0 is an unsigned portable binary, SmartScreen may say <em>Windows protected your PC</em>. Click <strong>More info</strong>, then <strong>Run anyway</strong>. Runs without admin rights (UAC prompts require a manual host click).",
    macos: "<strong>macOS first run (Apple Silicon):</strong> Signed and notarized by Solar Beam. Open the .zip, drag <code>ShowScreen.app</code> to Applications, and grant Screen Recording once (plus Accessibility for AI/remote control).",
    linux: "<strong>Linux (x86_64, glibc 2.31+):</strong> Works on Wayland and X11 with zero root privileges or background daemon. The 1-line installer verifies SHA-256 and adds ShowScreen to your app launcher.",
  };

  let activeShot = "demo";
  let activeOS = "macos";

  function applyShot() {
    const theme = html.getAttribute("data-theme") || "dark";
    const isDemo = activeShot === "demo";
    if (stageVideo) {
      stageVideo.hidden = !isDemo;
      stageImg.hidden = isDemo;
      if (stageOsBar) stageOsBar.style.opacity = isDemo || activeShot === "viewer" ? "0.45" : "1";
      if (isDemo) {
        stageVideo.play().catch(() => {});
        stageCaption.textContent = "Walkthrough demo on a sample settings window · 6-digit code -> AI highlight & click";
        return;
      } else {
        stageVideo.pause();
      }
    }
    if (activeShot === "viewer") {
      stageImg.src = "/assets/screens/viewer.png";
      stageCaption.textContent = "Viewer layout on a sample settings window · AI highlight & cursor overlay";
      return;
    }
    if (activeOS === "windows") {
      stageImg.src = activeShot === "host" ? "/assets/screens/windows-host.png" : "/assets/screens/windows-home.png";
    } else if (activeOS === "linux") {
      stageImg.src =
        activeShot === "host"
          ? "/assets/screens/linux-host.png"
          : theme === "light"
            ? "/assets/screens/linux-home-light.png"
            : "/assets/screens/linux-home.png";
    } else {
      stageImg.src =
        activeShot === "host"
          ? theme === "light"
            ? "/assets/screens/macos-host-light.png"
            : "/assets/screens/macos-host.png"
          : theme === "light"
            ? "/assets/screens/macos-home-light.png"
            : "/assets/screens/macos-home.png";
    }
    stageCaption.textContent =
      activeShot === "host"
        ? `6-digit phone code live on ${osLabels[activeOS]} · Single use, 5-minute TTL`
        : `Captured live on ${osLabels[activeOS]} · Native Rust binary`;
  }

  function setTheme(theme) {
    html.setAttribute("data-theme", theme);
    try { localStorage.setItem("showscreen-theme", theme); } catch {}
    applyShot();
  }

  const saved = (() => { try { return localStorage.getItem("showscreen-theme"); } catch { return null; } })();
  if (saved === "light" || saved === "dark") {
    setTheme(saved);
  } else if (window.matchMedia && window.matchMedia("(prefers-color-scheme: light)").matches) {
    setTheme("light");
  }

  themeBtn.addEventListener("click", () => {
    setTheme(html.getAttribute("data-theme") === "dark" ? "light" : "dark");
  });

  function track(name, props) {
    try {
      if (window.zenhook && typeof window.zenhook.track === "function") {
        window.zenhook.track(name, props);
      }
    } catch {}
  }

  segBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      activeShot = btn.dataset.shot;
      segBtns.forEach((b) => {
        const on = b === btn;
        b.classList.toggle("active", on);
        b.setAttribute("aria-selected", on ? "true" : "false");
      });
      if (activeShot === "demo") track("demo_play");
      applyShot();
    });
  });

  function isMobile() {
    const ua = navigator.userAgent || "";
    if (/android|iphone|ipad|ipod|mobile/i.test(ua)) return true;
    return navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1;
  }

  function detectOS() {
    const ua = (navigator.userAgent || "").toLowerCase();
    if (ua.includes("win")) return "windows";
    if (ua.includes("mac")) return "macos";
    return "linux";
  }

  const mobile = isMobile();
  const os = mobile ? "macos" : detectOS();
  const primaryBtn = document.getElementById("primary-dl");
  const primaryLabel = document.getElementById("primary-dl-label");
  const installBar = document.getElementById("install-bar");
  const dlMeta = document.getElementById("dl-meta");
  const mobileNote = document.getElementById("mobile-note");
  const installPrompt = document.getElementById("install-prompt");
  const installCmd = document.getElementById("install-cmd");
  const copyInstall = document.getElementById("copy-install");
  const osCards = [...document.querySelectorAll("[data-os-card]")];

  function selectOS(target) {
    activeOS = target;
    osCards.forEach((c) => c.classList.toggle("highlighted", !mobile && c.dataset.osCard === target));
    osTabs.forEach((b) => {
      const on = b.dataset.stageOs === target;
      b.classList.toggle("active", on);
      b.setAttribute("aria-selected", on ? "true" : "false");
    });
    if (mobile) {
      primaryLabel.textContent = "Desktop builds";
      primaryBtn.setAttribute("href", "#downloads");
      primaryBtn.removeAttribute("download");
      if (installBar) installBar.hidden = true;
      if (dlMeta) dlMeta.hidden = true;
      if (mobileNote) mobileNote.hidden = false;
    } else if (target === "windows") {
      primaryLabel.textContent = "Download for Windows";
      primaryBtn.setAttribute("href", "/downloads/showscreen-windows-x64.exe");
      primaryBtn.setAttribute("download", "");
      installPrompt.textContent = "PS>";
      installCmd.textContent = "irm https://showscreen.org/install.ps1 | iex";
    } else if (target === "macos") {
      primaryLabel.textContent = "Download for macOS";
      primaryBtn.setAttribute("href", "/downloads/showscreen-macos-arm64.zip");
      primaryBtn.setAttribute("download", "");
      installPrompt.textContent = "$";
      installCmd.textContent = "curl --proto '=https' --tlsv1.2 -fsSL https://showscreen.org/install.sh | sh";
    } else {
      primaryLabel.textContent = "Download for Linux";
      primaryBtn.setAttribute("href", "/downloads/showscreen-linux-x86_64.tar.gz");
      primaryBtn.setAttribute("download", "");
      installPrompt.textContent = "$";
      installCmd.textContent = "curl --proto '=https' --tlsv1.2 -fsSL https://showscreen.org/install.sh | sh";
    }
    if (osTipEl) {
      osTipEl.innerHTML = osTips[target] || osTips.linux;
    }
    applyShot();
  }

  selectOS(os);
  if (window.location.hash === "#demo") {
    const demoBtn = segBtns.find((b) => b.dataset.shot === "demo");
    if (demoBtn) demoBtn.click();
  }
  if (toggleOsTipBtn && osTipEl) {
    toggleOsTipBtn.addEventListener("click", () => {
      osTipEl.hidden = !osTipEl.hidden;
    });
  }
  primaryBtn.addEventListener("click", () => {
    if (mobile) return;
    if (osTipEl) osTipEl.hidden = false;
    track("download", { os: activeOS, source: "hero" });
  });
  document.querySelectorAll("[data-dl-os]").forEach((a) => {
    a.addEventListener("click", () => {
      selectOS(a.dataset.dlOs);
      if (osTipEl) osTipEl.hidden = false;
      track("download", { os: a.dataset.dlOs, source: "card" });
    });
  });
  osTabs.forEach((btn) => {
    btn.addEventListener("click", () => {
      if (activeShot === "viewer" || activeShot === "demo") {
        activeShot = "home";
        segBtns.forEach((b) => {
          const on = b.dataset.shot === "home";
          b.classList.toggle("active", on);
          b.setAttribute("aria-selected", on ? "true" : "false");
        });
      }
      selectOS(btn.dataset.stageOs);
    });
  });
  copyInstall.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(installCmd.textContent);
      copyInstall.textContent = "Copied";
      track("copy_install", { os: activeOS, source: "hero" });
      setTimeout(() => { copyInstall.textContent = "Copy"; }, 1800);
    } catch {}
  });
  document.querySelectorAll("[data-os]").forEach((btn) => {
    btn.addEventListener("click", () => {
      selectOS(btn.dataset.os);
    });
  });

  const mcpSnippets = {
    claude: "claude mcp add showscreen -- showscreen mcp",
    cursor: '{\n  "mcpServers": {\n    "showscreen": {\n      "command": "showscreen",\n      "args": ["mcp"]\n    }\n  }\n}',
    codex: '[mcp_servers.showscreen]\ncommand = "showscreen"\nargs = ["mcp"]',
  };
  const mcpTabs = [...document.querySelectorAll(".mcp-tab")];
  const mcpTextEl = document.getElementById("mcp-snippet");
  let activeMcp = "claude";
  mcpTabs.forEach((tab) => {
    tab.addEventListener("click", () => {
      const key = tab.dataset.mcp;
      activeMcp = key;
      mcpTabs.forEach((t) => {
        const on = t === tab;
        t.classList.toggle("active", on);
        t.setAttribute("aria-selected", on ? "true" : "false");
      });
      if (mcpTextEl && mcpSnippets[key]) {
        mcpTextEl.querySelector("code").textContent = mcpSnippets[key];
      }
    });
  });

  const copyMcp = document.getElementById("copy-mcp");
  copyMcp.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(mcpTextEl.innerText);
      copyMcp.textContent = "Copied";
      track("copy_mcp", { client: activeMcp });
      setTimeout(() => { copyMcp.textContent = "Copy"; }, 1800);
    } catch {}
  });

  document.querySelectorAll(".copy-cmd").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const prev = btn.textContent;
      try {
        await navigator.clipboard.writeText(btn.dataset.cmd);
        btn.textContent = "Copied command";
        const cardOs = btn.closest("[data-os-card]")?.dataset.osCard || activeOS;
        track("copy_install", { os: cardOs, source: "card" });
        setTimeout(() => { btn.textContent = prev; }, 1800);
      } catch {}
    });
  });

  const starsEl = document.getElementById("gh-stars");
  if (starsEl) {
    fetch("https://api.github.com/repos/Solar-Beam-Studio/showscreen", {
      headers: { Accept: "application/vnd.github+json" },
    })
      .then((r) => (r.ok ? r.json() : null))
      .then((data) => {
        const count = data && typeof data.stargazers_count === "number" ? data.stargazers_count : 0;
        if (count >= 25) {
          starsEl.textContent = count >= 1000 ? `${(count / 1000).toFixed(1)}k` : String(count);
          starsEl.hidden = false;
        }
      })
      .catch(() => {});
  }
})();
