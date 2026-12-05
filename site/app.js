(() => {
  const html = document.documentElement;
  const themeBtn = document.getElementById("theme-toggle");
  const stageImg = document.getElementById("stage-img");
  const stageCaption = document.getElementById("stage-caption");
  const segBtns = [...document.querySelectorAll(".seg-btn")];

  const captions = {
    home: "Native Rust app · Carbon Dark & Porcelain Light themes",
    host: "Read a 6-digit phone code · Expires in 5 minutes, single use",
    viewer: "Direct QUIC P2P stream · Pixel-aligned AI highlight & cursor",
  };

  let activeShot = "home";

  function applyShot() {
    const theme = html.getAttribute("data-theme") || "dark";
    if (activeShot === "home") {
      stageImg.src = theme === "light" ? "/assets/screens/home-light.png" : "/assets/screens/home.png";
    } else if (activeShot === "host") {
      stageImg.src = theme === "light" ? "/assets/screens/host-light.png" : "/assets/screens/host.png";
    } else {
      stageImg.src = "/assets/screens/viewer.png";
    }
    stageCaption.textContent = captions[activeShot];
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

  segBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      activeShot = btn.dataset.shot;
      segBtns.forEach((b) => {
        const on = b === btn;
        b.classList.toggle("active", on);
        b.setAttribute("aria-selected", on ? "true" : "false");
      });
      applyShot();
    });
  });

  function detectOS() {
    const ua = (navigator.userAgent || "").toLowerCase();
    if (ua.includes("win")) return "windows";
    if (ua.includes("mac")) return "macos";
    return "linux";
  }

  const os = detectOS();
  const primaryBtn = document.getElementById("primary-dl");
  const primaryLabel = document.getElementById("primary-dl-label");
  const installPrompt = document.getElementById("install-prompt");
  const installCmd = document.getElementById("install-cmd");
  const copyInstall = document.getElementById("copy-install");
  const osCards = [...document.querySelectorAll("[data-os-card]")];

  function selectOS(target) {
    osCards.forEach((c) => c.classList.toggle("highlighted", c.dataset.osCard === target));
    if (target === "windows") {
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
  }

  selectOS(os);
  copyInstall.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(installCmd.textContent);
      copyInstall.textContent = "Copied";
      setTimeout(() => { copyInstall.textContent = "Copy"; }, 1800);
    } catch {}
  });
  document.querySelectorAll("[data-os]").forEach((btn) => {
    btn.addEventListener("click", () => {
      selectOS(btn.dataset.os);
    });
  });

  const copyMcp = document.getElementById("copy-mcp");
  const mcpText = document.getElementById("mcp-snippet").innerText;
  copyMcp.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(mcpText);
      copyMcp.textContent = "Copied";
      setTimeout(() => { copyMcp.textContent = "Copy"; }, 1800);
    } catch {}
  });

  document.querySelectorAll(".copy-cmd").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const prev = btn.textContent;
      try {
        await navigator.clipboard.writeText(btn.dataset.cmd);
        btn.textContent = "Copied command";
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
        if (count > 0) {
          starsEl.textContent = count >= 1000 ? `${(count / 1000).toFixed(1)}k` : String(count);
          starsEl.hidden = false;
        }
      })
      .catch(() => {});
  }
})();
