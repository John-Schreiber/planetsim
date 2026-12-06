// planetsim Companion Field Desk — vanilla ES6 frontend

const state = {
  activeTab: "encyclopedia",
  topic: { kind: "index", id: "contents" },
  backStack: [],
  fwdStack: [],
  dirTab: "living",
  indexData: null,
  treeData: null,
  treeZoom: 1.0,
  treeLivingOnly: false,
  knobsData: null,
  knobCategory: "all",
  knobFilter: "",
  latestState: null,
  lastViewerTopicKey: null,
  followViewer: true,
};

const $ = (sel) => document.querySelector(sel);
const $$ = (sel) => Array.from(document.querySelectorAll(sel));

async function apiJson(url, opts) {
  const res = await fetch(url, opts);
  const text = await res.text();
  let data = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = { error: text || res.statusText };
  }
  if (!res.ok) {
    const err = new Error(data?.error || `HTTP ${res.status}`);
    err.status = res.status;
    err.payload = data;
    throw err;
  }
  return data;
}

// ---------------- Tabs ----------------

function switchTab(tab) {
  state.activeTab = tab;
  for (const b of $$(".tab-btn")) {
    const on = b.dataset.tab === tab;
    b.classList.toggle("active", on);
    b.setAttribute("aria-selected", on ? "true" : "false");
  }
  for (const p of $$(".tab-panel")) {
    p.classList.toggle("active", p.id === `tab-${tab}`);
  }
  if (tab === "tree" && !state.treeData) loadTree();
  if (tab === "knobs" && !state.knobsData) loadKnobs();
}

for (const btn of $$(".tab-btn")) {
  btn.addEventListener("click", () => switchTab(btn.dataset.tab));
}

// ---------------- Tooltip ----------------

const tipEl = $("#hover-tip");

function showTip(ev, text) {
  if (!text) return;
  tipEl.textContent = text;
  tipEl.classList.remove("hidden");
  moveTip(ev);
}

function moveTip(ev) {
  if (tipEl.classList.contains("hidden")) return;
  const pad = 14;
  const x = Math.min(window.innerWidth - tipEl.offsetWidth - 12, ev.clientX + pad);
  const y = Math.min(window.innerHeight - tipEl.offsetHeight - 12, ev.clientY + pad);
  tipEl.style.left = `${Math.max(8, x)}px`;
  tipEl.style.top = `${Math.max(8, y)}px`;
}

function hideTip() {
  tipEl.classList.add("hidden");
}

// ---------------- Rich Text Rendering ----------------

function renderSpans(spans) {
  const frag = document.createDocumentFragment();
  for (const sp of spans || []) {
    const hasLink = Boolean(sp.link_kind && sp.link_id);
    const el = document.createElement(hasLink ? "span" : "span");
    const cls = [`span-${sp.style || "plain"}`];
    if (hasLink) cls.push("rich-link");
    el.className = cls.join(" ");
    el.textContent = sp.text;
    if (sp.tip) {
      el.addEventListener("mouseenter", (e) => showTip(e, sp.tip));
      el.addEventListener("mousemove", moveTip);
      el.addEventListener("mouseleave", hideTip);
    }
    if (hasLink) {
      el.tabIndex = 0;
      el.setAttribute("role", "link");
      const open = () => openTopic(sp.link_kind, sp.link_id, true);
      el.addEventListener("click", open);
      el.addEventListener("keydown", (e) => {
        if (e.key === "Enter") open();
      });
    }
    frag.appendChild(el);
  }
  return frag;
}

// ---------------- Encyclopedia & Field Guide ----------------

async function openTopic(kind, id, pushHistory = true) {
  hideTip();
  $("#search-results").classList.add("hidden");
  try {
    const page = await apiJson(
      `/api/encyclopedia/topic/${encodeURIComponent(kind)}/${encodeURIComponent(id)}`
    );
    if (pushHistory && state.topic && (state.topic.kind !== kind || state.topic.id !== String(id))) {
      state.backStack.push(state.topic);
      state.fwdStack = [];
    }
    state.topic = { kind, id: String(id) };
    renderPage(page);
    updateNavButtons();
    if (state.activeTab !== "encyclopedia") {
      switchTab("encyclopedia");
    }
  } catch (err) {
    $("#page-title").textContent = "Entry Unavailable";
    $("#page-subtitle").textContent = err.message;
    $("#page-sections").innerHTML = "";
    $("#plate-figure").classList.add("hidden");
    $("#lineage-actions").classList.add("hidden");
  }
}

function updateNavButtons() {
  $("#guide-back").disabled = state.backStack.length === 0;
  $("#guide-fwd").disabled = state.fwdStack.length === 0;
  for (const pill of $$(".pill-btn")) {
    const active =
      state.topic.kind === pill.dataset.topicKind &&
      state.topic.id === pill.dataset.topicId;
    pill.classList.toggle("active", active);
  }
}

function renderPage(page) {
  $("#page-stamp").textContent = `Written at ${page.time_myr.toFixed(1)} Myr`;
  $("#page-title").textContent = page.title;

  const subEl = $("#page-subtitle");
  subEl.innerHTML = "";
  subEl.appendChild(renderSpans(page.subtitle));

  // Specimen plate & globe link actions
  const actionsEl = $("#lineage-actions");
  const plateFig = $("#plate-figure");
  if (page.lineage_id !== null && page.lineage_id !== undefined && page.is_living) {
    actionsEl.classList.remove("hidden");
    updateHighlightButton(page.lineage_id);
    $("#btn-highlight-range").onclick = () => toggleRangeHighlight(page.lineage_id);
    $("#btn-focus-globe").onclick = () => focusLineageOnGlobe(page.lineage_id);
  } else {
    actionsEl.classList.add("hidden");
  }

  if (page.plate_url) {
    plateFig.classList.remove("hidden");
    $("#plate-img").src = `${page.plate_url}?v=${Math.round(page.time_myr * 10)}`;
    $("#plate-caption").textContent = `Fig. — ${page.title}`;
  } else {
    plateFig.classList.add("hidden");
    $("#plate-img").removeAttribute("src");
  }

  // Section jumps
  const jumpsEl = $("#page-jumps");
  jumpsEl.innerHTML = "";
  (page.sections || []).forEach((sec, idx) => {
    const a = document.createElement("a");
    a.className = "jump-link";
    a.textContent = `§ ${sec.heading}`;
    a.addEventListener("click", () => {
      const target = $(`#sec-anchor-${idx}`);
      if (target) target.scrollIntoView({ behavior: "smooth", block: "start" });
    });
    jumpsEl.appendChild(a);
  });

  // Sections
  const secWrap = $("#page-sections");
  secWrap.innerHTML = "";
  (page.sections || []).forEach((sec, idx) => {
    const secEl = document.createElement("section");
    secEl.className = "folio-section";
    secEl.id = `sec-anchor-${idx}`;

    const h = document.createElement("h3");
    h.textContent = sec.heading;
    secEl.appendChild(h);

    for (const para of sec.paras || []) {
      const p = document.createElement("p");
      p.className = "folio-para";
      p.appendChild(renderSpans(para));
      secEl.appendChild(p);
    }

    if (sec.gallery && sec.gallery.length > 0) {
      const row = document.createElement("div");
      row.className = "gallery-row";
      for (const item of sec.gallery) {
        const card = document.createElement("div");
        card.className = "gallery-card";
        card.title = `Open ${item.name}`;
        const img = document.createElement("img");
        img.src = item.plate_url;
        img.alt = item.name;
        img.loading = "lazy";
        const cap = document.createElement("span");
        cap.textContent = item.name;
        card.appendChild(img);
        card.appendChild(cap);
        card.addEventListener("click", () => openTopic("lineage", item.lineage_id, true));
        row.appendChild(card);
      }
      secEl.appendChild(row);
    }

    secWrap.appendChild(secEl);
  });
}

function updateHighlightButton(lineageId) {
  const btn = $("#btn-highlight-range");
  if (!btn) return;
  const active = state.latestState?.highlighted_lineage_id === lineageId;
  btn.classList.toggle("active", active);
  btn.textContent = active ? "✕ Clear Range" : "◎ Highlight Range";
}

async function toggleRangeHighlight(lineageId) {
  const active = state.latestState?.highlighted_lineage_id === lineageId;
  const res = await apiJson("/api/command", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(
      active ? { action: "clear_range" } : { action: "highlight_range", lineage_id: lineageId }
    ),
  });
  if (state.latestState) {
    state.latestState.highlighted_lineage_id = res.highlighted_lineage_id;
  }
  updateHighlightButton(lineageId);
}

async function focusLineageOnGlobe(lineageId) {
  await apiJson("/api/command", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ action: "focus_lineage", lineage_id: lineageId }),
  });
}

// Nav & Index buttons
$("#guide-back").addEventListener("click", () => {
  const prev = state.backStack.pop();
  if (!prev) return;
  state.fwdStack.push(state.topic);
  openTopic(prev.kind, prev.id, false);
});

$("#guide-fwd").addEventListener("click", () => {
  const next = state.fwdStack.pop();
  if (!next) return;
  state.backStack.push(state.topic);
  openTopic(next.kind, next.id, false);
});

$("#guide-refresh").addEventListener("click", () => {
  openTopic(state.topic.kind, state.topic.id, false);
  loadDirectory();
});

for (const pill of $$(".pill-btn")) {
  pill.addEventListener("click", () => {
    openTopic(pill.dataset.topicKind, pill.dataset.topicId, true);
  });
}

$("#follow-viewer-toggle").addEventListener("change", (e) => {
  state.followViewer = e.target.checked;
});

// Search
let searchTimer = null;
$("#guide-search").addEventListener("input", (e) => {
  const q = e.target.value.trim();
  clearTimeout(searchTimer);
  if (!q) {
    $("#search-results").classList.add("hidden");
    return;
  }
  searchTimer = setTimeout(() => runSearch(q), 110);
});

$("#guide-search").addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    $("#search-results").classList.add("hidden");
  } else if (e.key === "Enter") {
    const first = $("#search-results .search-hit");
    if (first) first.click();
  }
});

async function runSearch(q) {
  try {
    const data = await apiJson(`/api/encyclopedia/search?q=${encodeURIComponent(q)}`);
    const box = $("#search-results");
    box.innerHTML = "";
    if (!data.hits || data.hits.length === 0) {
      box.innerHTML = `<div class="muted-note">No matches for "${q}"</div>`;
    } else {
      for (const h of data.hits) {
        const btn = document.createElement("button");
        btn.className = "search-hit";
        btn.innerHTML = `<span class="search-hit-title"></span><span class="search-hit-sub"></span>`;
        btn.querySelector(".search-hit-title").textContent = h.title;
        btn.querySelector(".search-hit-sub").textContent = h.subtitle;
        btn.addEventListener("click", () => {
          $("#guide-search").value = "";
          box.classList.add("hidden");
          openTopic(h.kind, h.id, true);
        });
        box.appendChild(btn);
      }
    }
    box.classList.remove("hidden");
  } catch (err) {
    console.warn("search error", err);
  }
}

document.addEventListener("click", (e) => {
  if (!e.target.closest(".search-wrap")) {
    $("#search-results").classList.add("hidden");
  }
});

// Directory
async function loadDirectory() {
  try {
    state.indexData = await apiJson("/api/encyclopedia/index");
    renderDirectory();
  } catch (err) {
    $("#directory-list").innerHTML = `<p class="muted-note">${err.message}</p>`;
  }
}

for (const b of $$(".dir-tab")) {
  b.addEventListener("click", () => {
    state.dirTab = b.dataset.dir;
    for (const x of $$(".dir-tab")) x.classList.toggle("active", x === b);
    renderDirectory();
  });
}

function renderDirectory() {
  const wrap = $("#directory-list");
  const idx = state.indexData;
  if (!idx) return;
  wrap.innerHTML = "";

  const addItem = (title, sub, kind, id) => {
    const btn = document.createElement("button");
    btn.className = "dir-item";
    const t = document.createElement("span");
    t.textContent = title;
    const s = document.createElement("span");
    s.className = "dir-item-sub";
    s.textContent = sub;
    btn.appendChild(t);
    btn.appendChild(s);
    btn.addEventListener("click", () => openTopic(kind, id, true));
    wrap.appendChild(btn);
  };

  if (state.dirTab === "living") {
    if (!idx.living.length) {
      wrap.innerHTML = `<p class="muted-note">No living species yet.</p>`;
      return;
    }
    for (const grp of idx.living) {
      const h = document.createElement("div");
      h.className = "dir-group-title";
      h.textContent = `${grp.class_name} (${grp.species.length})`;
      wrap.appendChild(h);
      for (const sp of grp.species) {
        addItem(sp.name, `${(sp.biomass * 100).toFixed(1)}%`, "lineage", sp.lineage_id);
      }
    }
  } else if (state.dirTab === "fossils") {
    if (!idx.extinct.length) {
      wrap.innerHTML = `<p class="muted-note">No extinct species recorded.</p>`;
      return;
    }
    for (const f of idx.extinct) {
      addItem(f.name, `${f.born_myr.toFixed(0)}–${f.died_myr.toFixed(0)} Myr`, "lineage", f.lineage_id);
    }
  } else if (state.dirTab === "traits") {
    for (const t of idx.traits) {
      const sub = t.discovered ? `${t.living_count} living` : "locked";
      addItem(t.name, sub, "trait", t.trait_id);
    }
  } else if (state.dirTab === "milestones") {
    for (const m of idx.milestones) {
      const sub = m.reached_myr !== null ? `${m.reached_myr.toFixed(0)} Myr` : "pending";
      addItem(m.title, sub, "milestone", m.key);
    }
  }
}

// ---------------- Clade Tree & History ----------------

async function loadTree() {
  try {
    state.treeData = await apiJson("/api/tree");
    renderTree();
  } catch (err) {
    console.warn("tree error", err);
  }
}

$("#tree-refresh").addEventListener("click", loadTree);
$("#tree-living-only").addEventListener("change", (e) => {
  state.treeLivingOnly = e.target.checked;
  renderTree();
});
$("#tree-zoom-in").addEventListener("click", () => {
  state.treeZoom = Math.min(3.5, state.treeZoom * 1.25);
  renderTree();
});
$("#tree-zoom-out").addEventListener("click", () => {
  state.treeZoom = Math.max(0.5, state.treeZoom / 1.25);
  renderTree();
});
$("#tree-zoom-reset").addEventListener("click", () => {
  state.treeZoom = 1.0;
  renderTree();
});

function renderTree() {
  const data = state.treeData;
  if (!data) return;
  $("#tree-summary").textContent = `${data.living_count} living · ${data.ever_count} ever · ${data.time_myr.toFixed(1)} Myr`;

  // Filter nodes if living-only
  let nodes = data.nodes || [];
  if (state.treeLivingOnly) {
    const byId = new Map(nodes.map((n) => [n.node, n]));
    const keep = new Set();
    for (const n of nodes) {
      if (n.alive) {
        let cur = n;
        while (cur && !keep.has(cur.node)) {
          keep.add(cur.node);
          cur = cur.parent !== null ? byId.get(cur.parent) : null;
        }
      }
    }
    nodes = nodes.filter((n) => keep.has(n.node));
  }

  // Order nodes depth-first from roots for tidy phylogenetic layout
  const childrenMap = new Map();
  const roots = [];
  const present = new Set(nodes.map((n) => n.node));
  for (const n of nodes) {
    if (n.parent === null || !present.has(n.parent)) {
      roots.push(n);
    } else {
      if (!childrenMap.has(n.parent)) childrenMap.set(n.parent, []);
      childrenMap.get(n.parent).push(n);
    }
  }
  const ordered = [];
  function dfs(n) {
    ordered.push(n);
    const kids = childrenMap.get(n.node) || [];
    kids.sort((a, b) => a.born_myr - b.born_myr);
    for (const k of kids) dfs(k);
  }
  roots.sort((a, b) => a.born_myr - b.born_myr);
  for (const r of roots) dfs(r);

  const rowIndex = new Map(ordered.map((n, i) => [n.node, i]));
  const maxT = Math.max(data.time_myr, 1.0);
  const padL = 28;
  const padR = 175;
  const padT = 36;
  const padB = 26;
  const rowH = Math.max(11, Math.min(20, Math.round(520 / Math.max(1, ordered.length))));
  const baseW = Math.max(760, $("#tree-scroll").clientWidth - 20);
  const width = Math.round(baseW * state.treeZoom);
  const height = Math.max(360, padT + padB + ordered.length * rowH);
  const xOf = (t) => padL + (t / maxT) * (width - padL - padR);
  const yOf = (i) => padT + (i + 0.5) * rowH;

  const svg = $("#tree-svg");
  svg.setAttribute("width", String(width));
  svg.setAttribute("height", String(height));
  svg.setAttribute("viewBox", `0 0 ${width} ${height}`);
  svg.innerHTML = "";

  const ns = "http://www.w3.org/2000/svg";
  const el = (tag, attrs = {}) => {
    const n = document.createElementNS(ns, tag);
    for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, String(v));
    return n;
  };

  // Era background bands
  (data.eras || []).forEach((era, idx) => {
    const x0 = xOf(era.start_myr);
    const x1 = xOf(era.end_myr);
    const w = Math.max(1, x1 - x0);
    svg.appendChild(
      el("rect", {
        x: x0,
        y: padT - 14,
        width: w,
        height: height - padT - padB + 14,
        fill: idx % 2 === 0 ? "rgba(180,155,115,0.08)" : "rgba(180,155,115,0.19)",
      })
    );
    if (w > 46) {
      const lbl = el("text", {
        x: x0 + 5,
        y: 18,
        fill: "#6b5b49",
        "font-size": 10.5,
        "font-family": "Palatino Linotype, Georgia, serif",
      });
      lbl.textContent = era.name;
      svg.appendChild(lbl);
    }
  });

  // Mass extinction lines
  for (const ev of data.events || []) {
    if (ev.kind === "mass_extinction") {
      const x = xOf(ev.time_myr);
      svg.appendChild(
        el("line", {
          x1: x,
          y1: padT - 14,
          x2: x,
          y2: height - padB,
          stroke: "#a33a28",
          "stroke-width": 1.4,
          "stroke-dasharray": "4,3",
        })
      );
    }
  }

  // Branches
  for (let i = 0; i < ordered.length; i++) {
    const n = ordered[i];
    const x0 = xOf(n.born_myr);
    const x1 = xOf(n.died_myr ?? data.time_myr);
    const y = yOf(i);

    if (n.parent !== null && rowIndex.has(n.parent)) {
      const py = yOf(rowIndex.get(n.parent));
      svg.appendChild(
        el("line", {
          x1: x0,
          y1: py,
          x2: x0,
          y2: y,
          stroke: "#8f7e67",
          "stroke-width": 1.1,
        })
      );
    }

    const stroke = n.alive
      ? `rgb(${n.color_rgb[0]},${n.color_rgb[1]},${n.color_rgb[2]})`
      : "#9c8d77";
    const sw = n.alive ? Math.min(4.2, 1.5 + Math.sqrt(n.biomass * 40)) : 1.1;

    const branch = el("line", {
      x1: x0,
      y1: y,
      x2: Math.max(x0 + 2, x1),
      y2: y,
      stroke,
      "stroke-width": sw,
      "stroke-linecap": "round",
      style: "cursor:pointer",
    });
    const tipText = n.alive
      ? `${n.name} (${n.class_name}) — living · born ${n.born_myr.toFixed(1)} Myr`
      : `${n.name} (${n.class_name}) — extinct ${n.born_myr.toFixed(1)}–${(n.died_myr ?? 0).toFixed(1)} Myr`;
    branch.addEventListener("mouseenter", (e) => showTip(e, tipText));
    branch.addEventListener("mousemove", moveTip);
    branch.addEventListener("mouseleave", hideTip);
    branch.addEventListener("click", () => openTopic("lineage", n.node, true));
    svg.appendChild(branch);

    if (n.alive || rowH >= 14) {
      const txt = el("text", {
        x: Math.max(x0 + 2, x1) + 5,
        y: y + 3.5,
        fill: n.alive ? "#241b13" : "#7e6e59",
        "font-size": n.alive ? 10.5 : 9.5,
        "font-family": "Palatino Linotype, Georgia, serif",
        style: "cursor:pointer",
      });
      txt.textContent = n.name;
      txt.addEventListener("click", () => openTopic("lineage", n.node, true));
      svg.appendChild(txt);
    }
  }

  // Event dots on branches
  for (const ev of data.events || []) {
    if (ev.node === null || !rowIndex.has(ev.node)) continue;
    const x = xOf(ev.time_myr);
    const y = yOf(rowIndex.get(ev.node));
    const fill =
      ev.kind === "milestone"
        ? "#e0a938"
        : ev.kind === "innovation"
        ? "#2d6e7e"
        : ev.kind === "convergence"
        ? "#3d7a47"
        : "#7b6a58";
    const dot = el("circle", { cx: x, cy: y, r: 3.1, fill, stroke: "#241b13", "stroke-width": 0.7 });
    dot.addEventListener("mouseenter", (e) => showTip(e, `${ev.time_myr.toFixed(1)} Myr: ${ev.text}`));
    dot.addEventListener("mousemove", moveTip);
    dot.addEventListener("mouseleave", hideTip);
    svg.appendChild(dot);
  }

  // Eras ledger
  const erasEl = $("#tree-eras-list");
  erasEl.innerHTML = "";
  for (const era of [...(data.eras || [])].reverse()) {
    const row = document.createElement("div");
    row.className = "ledger-row";
    row.innerHTML = `
      <div class="ledger-row-title">${era.name}${era.current ? " (present)" : ""}</div>
      <div class="ledger-row-sub">${era.start_myr.toFixed(1)} – ${era.end_myr.toFixed(1)} Myr</div>
    `;
    if (era.etymology) {
      const sub = document.createElement("div");
      sub.className = "ledger-row-sub";
      sub.textContent = era.etymology;
      row.appendChild(sub);
    }
    erasEl.appendChild(row);
  }

  // Milestones ledger
  const msEl = $("#tree-milestones-list");
  msEl.innerHTML = "";
  for (const m of data.milestones || []) {
    const row = document.createElement("div");
    row.className = "ledger-row";
    const title = document.createElement("div");
    title.className = "ledger-row-title";
    title.textContent = m.title;
    row.appendChild(title);

    const sub = document.createElement("div");
    sub.className = "ledger-row-sub";
    if (m.reached_myr !== null) {
      sub.textContent = `Reached at ${m.reached_myr.toFixed(1)} Myr `;
      if (m.node !== null && m.species_name) {
        const btn = document.createElement("button");
        btn.className = "ledger-link";
        btn.textContent = m.species_name;
        btn.addEventListener("click", () => openTopic("lineage", m.node, true));
        sub.appendChild(btn);
      }
    } else {
      sub.textContent = "Not yet reached";
    }
    row.appendChild(sub);
    msEl.appendChild(row);
  }
}

// ---------------- Telemetry & SSE ----------------

function renderState(s) {
  state.latestState = s;

  $("#hdr-time").textContent = `${s.time_myr.toFixed(1)} Myr`;
  $("#hdr-era").textContent = s.era;
  $("#hdr-species").textContent = `${s.species_alive} / ${s.species_ever}`;
  $("#hdr-pause-btn").textContent = s.paused ? "Resume" : "Pause";
  $("#tele-era-badge").textContent = s.era;

  if (state.topic.kind === "lineage") {
    updateHighlightButton(Number(state.topic.id));
  }

  // Bidirectional follow when 3D viewer opens a page
  if (state.followViewer && s.selected_topic) {
    const key = `${s.selected_topic.kind}:${s.selected_topic.id}`;
    if (key !== state.lastViewerTopicKey) {
      state.lastViewerTopicKey = key;
      if (state.topic.kind !== s.selected_topic.kind || state.topic.id !== s.selected_topic.id) {
        openTopic(s.selected_topic.kind, s.selected_topic.id, true);
      }
    }
  }

  const pGrid = $("#tele-planet-grid");
  const planetItems = [
    ["Time", `${s.time_myr.toFixed(2)} Myr`],
    ["Mean Temp", `${s.mean_temp_c.toFixed(1)} °C`],
    ["Pressure", `${s.pressure_bar.toFixed(3)} bar`],
    ["CO₂", `${s.co2_ppm.toFixed(0)} ppm`],
    ["Sea Level", `${s.sea_level_m >= 0 ? "+" : ""}${s.sea_level_m.toFixed(0)} m`],
    ["Land Area", `${(s.land_fraction * 100).toFixed(1)} %`],
    ["Land Rain", `${s.mean_land_precip_m_yr.toFixed(2)} m/yr`],
    ["Seed / Level", `${s.seed} / L${s.level}`],
  ];
  pGrid.innerHTML = planetItems
    .map(([k, v]) => `<div class="metric-cell"><div class="metric-k">${k}</div><div class="metric-v">${v}</div></div>`)
    .join("");

  const lGrid = $("#tele-life-grid");
  const lifeItems = [
    ["Status", s.paused ? "PAUSED" : s.unthrottled ? "UNTHROTTLED" : `×${s.pace_bias.toFixed(2)}`],
    ["O₂", `${(s.o2_bar * 1000).toFixed(1)} mbar`],
    ["CH₄", `${s.ch4_ppm.toFixed(1)} ppm`],
    ["Biomass", `${(s.biomass * 100).toFixed(2)} %`],
    ["Land Biomass", `${(s.land_biomass * 100).toFixed(2)} %`],
    ["Species", `${s.species_alive} alive (${s.species_ever} ever)`],
    ["Traits", `${s.traits_discovered} / ${s.traits_total}`],
    ["Milestones", `${s.milestones_reached} / ${s.milestones_total}`],
    ["Credits", `${s.credits.toFixed(0)} (+${s.income_myr.toFixed(1)}/Myr)`],
  ];
  lGrid.innerHTML = lifeItems
    .map(([k, v]) => `<div class="metric-cell"><div class="metric-k">${k}</div><div class="metric-v">${v}</div></div>`)
    .join("");

  // Inspected Place
  const inspEl = $("#tele-inspected");
  const focusBtn = $("#tele-focus-place");
  if (!s.inspected_place) {
    focusBtn.classList.add("hidden");
    inspEl.innerHTML = `<p class="crt-dim">Click any cell on the 3D globe to inspect its climate, rock, and resident species here.</p>`;
  } else {
    const p = s.inspected_place;
    focusBtn.classList.remove("hidden");
    focusBtn.onclick = () =>
      sendCommand({ action: "focus_place", lat: p.lat_deg, lon: p.lon_deg });
    const where = p.is_land
      ? `Land ${p.elevation_m.toFixed(0)} m · Rain ${p.precip_m_yr.toFixed(2)} m/yr · Soil ${(p.soil_fertility * 100).toFixed(0)}%`
      : `Sea ${(-p.elevation_m).toFixed(0)} m deep · Nutrients ${(p.sea_fertility * 100).toFixed(0)}%`;
    inspEl.innerHTML = `
      <div><strong>${p.coord_label}</strong> · ${p.temperature_c.toFixed(1)} °C</div>
      <div class="crt-dim">${where}</div>
      <div class="crt-dim">${p.ground_description || ""}</div>
      <div class="inspect-species-list"></div>
    `;
    const list = inspEl.querySelector(".inspect-species-list");
    if (!p.species || p.species.length === 0) {
      list.innerHTML = `<div class="crt-dim">Lifeless here.</div>`;
    } else {
      for (const sp of p.species) {
        const b = document.createElement("button");
        b.className = "inspect-species-btn";
        b.innerHTML = `<span>${sp.name} (${sp.habitat})</span><span>${(sp.share * 100).toFixed(0)}%</span>`;
        b.addEventListener("click", () => openTopic("lineage", sp.node, true));
        list.appendChild(b);
      }
    }
  }

  // Events
  const evEl = $("#tele-events");
  evEl.innerHTML = "";
  for (const ev of [...(s.recent_events || [])].reverse()) {
    const row = document.createElement("div");
    row.className = "event-line";
    const t = document.createElement("span");
    t.className = "event-time";
    t.textContent = `${ev.time_myr.toFixed(1)} Myr`;
    row.appendChild(t);
    if (ev.node !== null && ev.node !== undefined) {
      const b = document.createElement("button");
      b.className = "event-link";
      b.textContent = ev.text;
      b.addEventListener("click", () => openTopic("lineage", ev.node, true));
      row.appendChild(b);
    } else {
      const span = document.createElement("span");
      span.textContent = ev.text;
      row.appendChild(span);
    }
    evEl.appendChild(row);
  }
}

async function sendCommand(payload) {
  try {
    const res = await apiJson("/api/command", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    const fresh = await apiJson("/api/state");
    renderState(fresh);
    return res;
  } catch (err) {
    console.warn("command error", err);
  }
}

$("#hdr-pause-btn").addEventListener("click", () => sendCommand({ action: "toggle_pause" }));
$("#tele-toggle-pause").addEventListener("click", () => sendCommand({ action: "toggle_pause" }));
$("#tele-slow").addEventListener("click", () => sendCommand({ action: "speed", factor: 0.5 }));
$("#tele-fast").addEventListener("click", () => sendCommand({ action: "speed", factor: 2.0 }));
$("#tele-clear-range").addEventListener("click", () => sendCommand({ action: "clear_range" }));

function connectSse() {
  const dot = $("#sse-indicator");
  const badge = $("#tele-sse-badge");
  const es = new EventSource("/api/events");
  es.addEventListener("state", (ev) => {
    dot.classList.add("live");
    dot.classList.remove("err");
    badge.textContent = "SSE LINKED";
    try {
      renderState(JSON.parse(ev.data));
    } catch (err) {
      console.warn("bad sse payload", err);
    }
  });
  es.onerror = () => {
    dot.classList.remove("live");
    dot.classList.add("err");
    badge.textContent = "RECONNECTING…";
  };
}

// ---------------- Knobs Editor ----------------

async function loadKnobs() {
  try {
    state.knobsData = await apiJson("/api/knobs");
    renderKnobCategories();
    renderKnobsTable();
  } catch (err) {
    console.warn("knobs error", err);
  }
}

$("#knob-reload").addEventListener("click", loadKnobs);
$("#knob-filter").addEventListener("input", (e) => {
  state.knobFilter = e.target.value.trim().toLowerCase();
  renderKnobsTable();
});

function renderKnobCategories() {
  const cats = $("#knob-categories");
  cats.innerHTML = "";
  const all = [{ id: "all", label: "All" }, ...(state.knobsData?.categories || [])];
  for (const c of all) {
    const btn = document.createElement("button");
    btn.className = `pill-btn${state.knobCategory === c.id ? " active" : ""}`;
    btn.textContent = c.label;
    btn.addEventListener("click", () => {
      state.knobCategory = c.id;
      renderKnobCategories();
      renderKnobsTable();
    });
    cats.appendChild(btn);
  }
}

function fmtNum(v) {
  if (!Number.isFinite(v)) return String(v);
  if (v === 0) return "0";
  const a = Math.abs(v);
  if (a >= 1e5 || a < 1e-3) return v.toExponential(3);
  return Number(v.toPrecision(6)).toString();
}

function renderKnobsTable() {
  const tbody = $("#knobs-tbody");
  const cats = state.knobsData?.categories || [];
  let rows = [];
  for (const c of cats) {
    if (state.knobCategory === "all" || state.knobCategory === c.id) {
      rows.push(...c.knobs);
    }
  }
  if (state.knobFilter) {
    const q = state.knobFilter;
    rows = rows.filter(
      (k) =>
        k.key.toLowerCase().includes(q) ||
        k.name.toLowerCase().includes(q) ||
        k.doc.toLowerCase().includes(q)
    );
  }
  $("#knobs-count").textContent = `${rows.length} knobs`;
  tbody.innerHTML = "";

  for (const k of rows) {
    const tr = document.createElement("tr");
    tr.innerHTML = `
      <td>
        <div class="knob-name"></div>
        <div class="knob-doc"></div>
      </td>
      <td class="knob-key"></td>
      <td>
        <div class="knob-edit-cell">
          <input class="knob-input" type="text" />
          <button class="phosphor-btn small apply-btn">Set</button>
          <button class="phosphor-btn small reset-btn" title="Reset to default">↺</button>
        </div>
      </td>
      <td class="units-cell"></td>
      <td class="range-cell"></td>
      <td class="def-cell"></td>
      <td class="status-cell"></td>
    `;
    tr.querySelector(".knob-name").textContent = k.name;
    tr.querySelector(".knob-doc").textContent = k.doc;
    tr.querySelector(".knob-key").textContent = k.key;
    const input = tr.querySelector(".knob-input");
    input.value = fmtNum(k.value);
    tr.querySelector(".units-cell").textContent = k.units || "—";
    tr.querySelector(".range-cell").textContent = `[${fmtNum(k.min)}, ${fmtNum(k.max)}]`;
    tr.querySelector(".def-cell").textContent = fmtNum(k.default_value);
    const status = tr.querySelector(".status-cell");

    const submit = async (raw) => {
      const trimmed = raw.trim();
      const num = Number(trimmed);
      const body =
        trimmed !== "" && Number.isFinite(num)
          ? { key: k.key, value: num }
          : { key: k.key, text: trimmed };
      try {
        const res = await apiJson("/api/knobs", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(body),
        });
        k.value = res.value;
        input.value = fmtNum(res.value);
        status.className = "status-cell knob-status-ok";
        status.textContent = "saved";
      } catch (err) {
        status.className = "status-cell knob-status-err";
        status.textContent = err.message;
      }
    };

    tr.querySelector(".apply-btn").addEventListener("click", () => submit(input.value));
    tr.querySelector(".reset-btn").addEventListener("click", () => submit(String(k.default_value)));
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") submit(input.value);
    });
    tbody.appendChild(tr);
  }
}

// ---------------- Keyboard Shortcuts ----------------

document.addEventListener("keydown", (e) => {
  if (e.key === "/" && !["INPUT", "TEXTAREA"].includes(document.activeElement?.tagName)) {
    e.preventDefault();
    switchTab("encyclopedia");
    $("#guide-search").focus();
  }
});

// ---------------- Boot ----------------

(async function boot() {
  connectSse();
  try {
    const initial = await apiJson("/api/state");
    renderState(initial);
  } catch (err) {
    console.warn("initial state", err);
  }
  await Promise.all([openTopic("index", "contents", false), loadDirectory()]);
})();
