// Iskra website: the playgrounds (a small desktop, Writer) and small helpers (menu, tabs, copy).
// Optional: every page reads fully without it. No network requests, no storage, no tracking.
document.documentElement.classList.add("js");
const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const h = (tag, attrs = {}, ...kids) => {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) k.startsWith("on") ? e.addEventListener(k.slice(2), v) : e.setAttribute(k, v);
  for (const k of kids) e.append(k);
  return e;
};

// Mobile menu
const menu = $(".menu");
if (menu) menu.addEventListener("click", () => {
  const nav = $(".top nav");
  menu.setAttribute("aria-expanded", nav.classList.toggle("open"));
});

// Tabs: [data-tabs] holds buttons with data-tab="id" for panels with id
for (const box of $$("[data-tabs]")) {
  const btns = $$("button[data-tab]", box);
  const show = (id) => btns.forEach((b) => {
    const on = b.dataset.tab === id;
    b.setAttribute("aria-selected", on);
    document.getElementById(b.dataset.tab).hidden = !on;
  });
  btns.forEach((b) => b.addEventListener("click", () => show(b.dataset.tab)));
  show(btns[0].dataset.tab);
}

// Copy buttons next to commands
for (const b of $$("[data-copy]")) b.addEventListener("click", async () => {
  try { await navigator.clipboard.writeText(document.getElementById(b.dataset.copy).innerText.trim()); b.textContent = "Copied"; }
  catch { b.textContent = "Select and copy"; }
  setTimeout(() => (b.textContent = "Copy"), 1600);
});

// ---------------------------------------------------------------- desktop playground
const desk = $("#desk");
if (desk) {
  let z = 10, n = 0;
  const toast = (msg) => {
    const t = h("div", { class: "toast", role: "status" }, msg);
    desk.append(t);
    setTimeout(() => t.remove(), 2400);
  };
  const clock = $(".clock", desk);
  const tick = () => {
    const d = new Date();
    clock.innerHTML = `${d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}<br>${d.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" })}`;
  };
  tick(); setInterval(tick, 20000);

  // History indicator: one click pauses, as in the real top bar
  const rec = $(".rec", desk);
  rec.addEventListener("click", () => {
    const off = rec.classList.toggle("off");
    rec.lastChild.textContent = off ? " History paused" : " History";
    rec.title = off ? "History is paused: nothing is recorded. Click to resume." : "History is recording. Click to pause.";
    toast(off ? "History paused. Nothing is recorded." : "History is recording again.");
  });

  const apps = {
    writer: { name: "Writer", cls: "a-writer", ic: "W", w: 420, hgt: 300, body: () => {
      const d = h("div", {});
      d.innerHTML = `<div style="background:#FBFAF7;color:#222;border-radius:6px;padding:16px 18px;font:14px/1.6 Georgia,serif;min-height:170px" contenteditable="true" spellcheck="false"><b style="font:600 17px 'Space Grotesk',sans-serif">Trip to Kraków</b><br>Day 1: Wawel and the old town. Day 2: Kazimierz. Type here, it is a real editable page.</div>`;
      return d;
    } },
    grid: { name: "Grid", cls: "a-grid", ic: "G", w: 400, hgt: 270, body: () => {
      const rows = [["Rent", 2400], ["Food", 1150], ["Transport", 320], ["Fun", 400]];
      const d = h("div", {});
      d.innerHTML = `<table style="width:100%;border-collapse:collapse;font:13px Inter">${rows.map(([k, v]) => `<tr><td style="border:1px solid #2C3039;padding:5px 8px">${k}</td><td style="border:1px solid #2C3039;padding:3px 6px"><input type="number" value="${v}" aria-label="${k}" style="width:100%;background:transparent;border:0;color:#ECEDEF;font:13px Inter;text-align:right"></td></tr>`).join("")}<tr><td style="border:1px solid #2C3039;padding:5px 8px;color:#FFB27F">=SUM(B1:B4)</td><td class="sum" style="border:1px solid #2C3039;padding:5px 8px;text-align:right;font-weight:700;color:#ECEDEF"></td></tr></table><p style="margin:10px 0 0;font-size:12px;color:#8E939D">Change a number: the formula recalculates.</p>`;
      const sum = () => ($(".sum", d).textContent = $$("input", d).reduce((a, i) => a + (+i.value || 0), 0).toLocaleString() + " zł");
      d.addEventListener("input", sum); sum();
      return d;
    } },
    stage: { name: "Stage", cls: "a-stage", ic: "S", w: 380, hgt: 270, body: () => {
      const slides = [["Our project", "Class 6B · 2026"], ["Why bees matter", "1/3 of our food needs pollination"], ["What we can do", "Plant flowers · no pesticides · a bee hotel"]];
      let i = 0;
      const d = h("div", {});
      const s = h("div", { style: "aspect-ratio:16/9;border-radius:8px;background:linear-gradient(135deg,#1F2229,#2A1F33);display:grid;place-content:center;text-align:center;padding:12px" });
      const show = () => (s.innerHTML = `<div style="font:700 20px 'Space Grotesk';color:#ECEDEF">${slides[i][0]}</div><div style="font-size:13px;color:#C9CCD3;margin-top:6px">${slides[i][1]}</div><div style="font-size:11px;color:#8E939D;margin-top:10px">${i + 1} / ${slides.length}</div>`);
      const nav = h("div", { style: "display:flex;gap:6px;margin-top:10px" },
        h("button", { class: "btn sm", onclick: () => { i = (i + slides.length - 1) % slides.length; show(); } }, "◀"),
        h("button", { class: "btn sm", onclick: () => { i = (i + 1) % slides.length; show(); } }, "▶"));
      show(); d.append(s, nav);
      return d;
    } },
    term: { name: "Terminal", cls: "a-term", ic: ">_", w: 440, hgt: 280, body: () => {
      const out = h("pre", { style: "margin:0;font:13px/1.6 ui-monospace,Menlo,monospace;color:#C9CCD3;white-space:pre-wrap;height:180px;overflow:auto" },
        "Try: help, iskra-snap list, ai \"hello\", neofetch\n");
      const inp = h("input", { "aria-label": "Command", style: "width:100%;margin-top:8px;background:#0E1014;border:1px solid #2C3039;border-radius:8px;color:#ECEDEF;padding:8px 10px;font:13px ui-monospace,Menlo,monospace", placeholder: "~ ❯ type a command" });
      const cmds = {
        help: "help · iskra-snap list · ai \"…\" · neofetch · mokutil --sb-state · clear",
        "iskra-snap list": "  1  as installed          2026-12-18\n  2  before pacman -Syu     2026-12-19",
        neofetch: "  ✦  iskra@laptop\n     OS: Iskra Linux (Arch)\n     Shell: fish · DE: COSMIC + Iskra\n     Memory: 0.4 GiB idle",
        "mokutil --sb-state": "SecureBoot enabled",
      };
      inp.addEventListener("keydown", (e) => {
        if (e.key !== "Enter") return;
        const c = inp.value.trim(); inp.value = "";
        if (c === "clear") { out.textContent = ""; return; }
        let r = cmds[c];
        if (!r && c.startsWith("ai")) r = "local · qwen3.5-2b · 127.0.0.1\n(This page is a demo: on Iskra the answer comes from the model you chose.)";
        out.textContent += `~ ❯ ${c}\n${r || `fish: Unknown command: ${c}`}\n`;
        out.scrollTop = out.scrollHeight;
      });
      const d = h("div", {}, out, inp);
      setTimeout(() => inp.focus(), 50);
      return d;
    } },
    history: { name: "History", cls: "a-hist", ic: "◷", w: 420, hgt: 260, body: () => {
      const items = [["09:12", "Writer", "Trip to Kraków.docx"], ["10:40", "Grid", "Budget 2027.xlsx"], ["11:05", "Chromium", "Train times"], ["13:30", "Stage", "Bees, class 6B.pptx"]];
      const d = h("div", {});
      d.innerHTML = `<div style="display:grid;gap:8px">${items.map(([t, a, f]) => `<div style="display:flex;gap:12px;align-items:center;padding:8px 10px;border-radius:9px;background:rgba(255,255,255,.04)"><span style="color:#FFB27F;font:600 12px Inter;width:42px">${t}</span><span style="color:#ECEDEF">${f}</span><span style="margin-left:auto;font-size:12px;color:#8E939D">${a}</span></div>`).join("")}</div><p style="margin:10px 0 0;font-size:12px;color:#8E939D">Click an entry on Iskra to bring that window back.</p>`;
      return d;
    } },
    snap: { name: "Snapshots", cls: "a-snap", ic: "↺", w: 380, hgt: 230, body: () => {
      const d = h("div", {});
      d.innerHTML = `<p style="margin:0 0 10px;color:#C9CCD3;font-size:13px">A snapshot is taken before every update. If an update breaks, pick the one before it in the boot menu.</p>`;
      const b = h("button", { class: "btn sm primary", onclick: () => toast("Snapshot 3 taken. (Demo: on Iskra this takes a second.)") }, "Take a snapshot now");
      d.append(b);
      return d;
    } },
  };

  const open = (id) => {
    const a = apps[id];
    const existing = $(`.win[data-app=${id}]`, desk);
    if (existing) { focus(existing); return; }
    const W = desk.clientWidth, H = desk.clientHeight;
    const w = Math.min(a.w, W - 24), hh = Math.min(a.hgt + 40, H - 100);
    const win = h("div", { class: "win", "data-app": id, role: "dialog", "aria-label": a.name,
      style: `width:${w}px;height:${hh}px;left:${Math.max(12, 110 + (n * 34) % Math.max(1, W - w - 130))}px;top:${44 + (n * 26) % Math.max(1, H - hh - 110)}px` });
    n++;
    const bar = h("div", { class: "win-bar" }, h("span", { class: `app-ic ${a.cls}`, style: "width:18px;height:18px;border-radius:5px;font-size:9px" }, a.ic), a.name,
      h("button", { class: "x", "aria-label": `Close ${a.name}`, onclick: () => { win.remove(); syncTask(); } }, "×"));
    win.append(bar, h("div", { class: "win-body" }, a.body()));
    win.addEventListener("pointerdown", () => focus(win));
    drag(win, bar);
    desk.append(win); focus(win); syncTask();
  };
  const focus = (win) => {
    $$(".win", desk).forEach((w) => w.classList.remove("focus"));
    win.classList.add("focus"); win.style.zIndex = ++z;
  };
  const drag = (win, bar) => {
    bar.addEventListener("pointerdown", (e) => {
      if (e.target.closest("button")) return;
      const sx = e.clientX - win.offsetLeft, sy = e.clientY - win.offsetTop;
      bar.setPointerCapture(e.pointerId);
      const move = (ev) => {
        win.style.left = Math.max(0, Math.min(desk.clientWidth - 80, ev.clientX - sx)) + "px";
        win.style.top = Math.max(28, Math.min(desk.clientHeight - 90, ev.clientY - sy)) + "px";
      };
      bar.addEventListener("pointermove", move);
      bar.addEventListener("pointerup", () => bar.removeEventListener("pointermove", move), { once: true });
    });
  };
  const tasks = $(".tasks", desk);
  const syncTask = () => {
    tasks.replaceChildren(...$$(".win", desk).map((w) => {
      const id = w.dataset.app;
      return h("button", { class: w.classList.contains("focus") ? "on" : "", onclick: () => focus(w) }, h("span", { class: `app-ic ${apps[id].cls}`, style: "width:18px;height:18px;border-radius:5px;font-size:9px" }, apps[id].ic), apps[id].name);
    }));
  };
  desk.addEventListener("pointerup", syncTask);
  $$("[data-open]", desk).forEach((b) => b.addEventListener("click", () => open(b.dataset.open)));

  // The Hub: apps, files, commands and questions in one field
  const hubBtn = $(".hubbtn", desk);
  let hub;
  const items = [
    ...Object.entries(apps).map(([id, a]) => ({ t: a.name, k: "App", go: () => open(id) })),
    { t: "Trip to Kraków.docx", k: "File", go: () => open("writer") },
    { t: "Budget 2027.xlsx", k: "File", go: () => open("grid") },
    { t: "Pause History", k: "Action", go: () => rec.click() },
    { t: "Take a snapshot", k: "Action", go: () => open("snap") },
    { t: "Dark or light: Iskra is graphite", k: "Setting", go: () => toast("Iskra has one look: graphite and ember.") },
  ];
  const closeHub = () => { hub?.remove(); hub = null; hubBtn.classList.remove("on"); };
  const openHub = () => {
    if (hub) return closeHub();
    hubBtn.classList.add("on");
    const inp = h("input", { "aria-label": "Ask or search", placeholder: "Ask, or search apps and files…" });
    const res = h("div", { class: "res", role: "listbox" });
    let sel = 0, list = [];
    const render = () => {
      const q = inp.value.trim().toLowerCase();
      list = items.filter((i) => !q || i.t.toLowerCase().includes(q));
      const kids = list.slice(0, 7).map((i, x) => h("button", { class: x === sel ? "sel" : "", onclick: () => { closeHub(); i.go(); } }, i.t, h("small", {}, i.k)));
      if (q && q.split(" ").length > 2) kids.push(h("div", { class: "answer" }, "✦ Ask the assistant: “", inp.value, "”. On Iskra this goes to the AI you chose, or nowhere if AI is off (the default)."));
      res.replaceChildren(...kids);
    };
    inp.addEventListener("input", () => { sel = 0; render(); });
    inp.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown") { sel = Math.min(sel + 1, Math.min(list.length, 7) - 1); render(); e.preventDefault(); }
      if (e.key === "ArrowUp") { sel = Math.max(sel - 1, 0); render(); e.preventDefault(); }
      if (e.key === "Enter" && list[sel]) { const i = list[sel]; closeHub(); i.go(); }
      if (e.key === "Escape") closeHub();
    });
    hub = h("div", { class: "hub" }, inp, res);
    desk.append(hub); render(); inp.focus();
  };
  hubBtn.addEventListener("click", openHub);
  desk.addEventListener("keydown", (e) => { if (e.key === "Escape") closeHub(); });
  $(".desk-bg", desk).addEventListener("pointerdown", closeHub);
  setTimeout(() => open("writer"), 300);
}

// ---------------------------------------------------------------- Writer playground
const paper = $("#paper");
if (paper) {
  const count = () => {
    const words = paper.innerText.trim().split(/\s+/).filter(Boolean).length;
    $("#wcount").textContent = `${words} words`;
    $("#pages").textContent = `Page 1 of ${Math.max(1, Math.ceil(words / 400))}`;
  };
  paper.addEventListener("input", count); count();
  const cmd = (c, v) => { paper.focus(); document.execCommand(c, false, v); count(); };
  $$("[data-cmd]").forEach((b) => b.addEventListener("click", () => cmd(b.dataset.cmd, b.dataset.val)));
  $("#style")?.addEventListener("change", (e) => cmd("formatBlock", e.target.value));

  // The AI chips: canned, so the page needs no network. On Iskra they go to the model you chose.
  const rewrite = (fn, label) => {
    const s = getSelection();
    if (!s.rangeCount || s.isCollapsed || !paper.contains(s.anchorNode)) { $("#ai-note").textContent = "Select some text first, then choose an AI action."; return; }
    const text = s.toString();
    const span = h("span", { class: "ai-mark", title: label }, fn(text));
    const r = s.getRangeAt(0); r.deleteContents(); r.insertNode(span);
    $("#ai-note").textContent = `${label}: done. This page fakes the answer; on Iskra it comes from the AI you chose, and Undo takes it back.`;
    count();
  };
  const PL = { the: "ten", trip: "wycieczka", day: "dzień", old: "stare", town: "miasto", and: "i", we: "my", will: "będziemy", visit: "zwiedzać", castle: "zamek", train: "pociąg", morning: "rano", in: "w", to: "do", a: "", of: "", is: "jest", our: "nasz", plan: "plan" };
  $("#ai-short")?.addEventListener("click", () => rewrite((t) => t.split(/(?<=[.!?])\s+/)[0].split(" ").slice(0, 12).join(" ").replace(/[,;:]?$/, "") + ".", "Shorten"));
  $("#ai-formal")?.addEventListener("click", () => rewrite((t) => "It is our intention that " + t.charAt(0).toLowerCase() + t.slice(1).replace(/\bwe'll\b/gi, "we shall").replace(/\bgonna\b/gi, "going to"), "More formal"));
  $("#ai-pl")?.addEventListener("click", () => rewrite((t) => t.replace(/[A-Za-z]+/g, (w) => (PL[w.toLowerCase()] ?? w)).replace(/\s{2,}/g, " "), "Translate to Polish (demo dictionary)"));

  $("#save")?.addEventListener("click", () => {
    const html = `<!doctype html><meta charset="utf-8"><title>Iskra Writer demo</title><body style="font:16px/1.6 Georgia,serif;max-width:720px;margin:40px auto">${paper.innerHTML}</body>`;
    const a = h("a", { href: URL.createObjectURL(new Blob([html], { type: "text/html" })), download: "iskra-writer-demo.html" });
    a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  });
}

// Print or save as PDF (docs)
for (const b of $$("[data-print]")) b.addEventListener("click", () => print());
