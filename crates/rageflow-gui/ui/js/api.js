// Calls into RAGEFLOW Core through Tauri, plus small shared helpers.
// The UI never computes benchmark statistics: every figure shown comes from a
// Core command or event.

const T = window.__TAURI__;

export function invoke(cmd, args = {}) {
  if (!T || !T.core) return Promise.reject(new Error("RAGEFLOW's backend is not available (open the app, not the HTML file)."));
  return T.core.invoke(cmd, args).catch((e) => {
    throw new Error(typeof e === "string" ? e : (e && e.message) || String(e));
  });
}

export function listen(event, fn) {
  if (!T || !T.event) return Promise.resolve(() => {});
  return T.event.listen(event, (e) => fn(e.payload));
}

/** Folder or file picker through the dialog plugin. Returns a path or null. */
export async function pick({ directory = false, title = "", filters = undefined } = {}) {
  const opts = { directory, multiple: false, title, filters };
  if (T && T.dialog && T.dialog.open) return T.dialog.open(opts);
  return invoke("plugin:dialog|open", { options: opts });
}

// ---------------------------------------------------------------- formatting

/** A Core `Measured` value: {value: x} or {unavailable: reason}. */
export function measured(m) {
  if (m && Object.prototype.hasOwnProperty.call(m, "value")) return { ok: true, value: m.value };
  return { ok: false, reason: (m && m.unavailable) || "unavailable" };
}

export function num(v, digits = 1) {
  if (v === null || v === undefined || !Number.isFinite(v)) return null;
  return v.toLocaleString(undefined, { minimumFractionDigits: digits, maximumFractionDigits: digits });
}

export function fmt(v, digits = 1, unit = "") {
  const n = num(v, digits);
  return n === null ? "unavailable" : unit ? `${n} ${unit}` : n;
}

export function mib(v) {
  if (v === null || v === undefined || !Number.isFinite(v)) return "unavailable";
  return v >= 1024 ? `${num(v / 1024, 1)} GiB` : `${num(v, 0)} MiB`;
}

export function when(rfc) {
  if (!rfc) return "unknown";
  const d = new Date(rfc);
  return isNaN(d) ? rfc : d.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

export function flavorLabel(f) {
  return f === "vodka-rageflow" ? "VODKA-RAGEFLOW" : f === "upstream" ? "Upstream VODKA" : String(f || "unknown");
}

export function basename(p) {
  return String(p || "").split(/[\\/]/).filter(Boolean).pop() || String(p || "");
}

// ---------------------------------------------------------------- DOM

/** h("div.panel#id", {onclick}, ...children) */
export function h(spec, attrs, ...children) {
  if (attrs === null || typeof attrs !== "object" || attrs instanceof Node || Array.isArray(attrs)) {
    if (attrs !== undefined) children.unshift(attrs);
    attrs = {};
  }
  const m = spec.match(/^([a-z0-9]+)?((?:[.#][\w-]+)*)$/i);
  const el = document.createElement((m && m[1]) || "div");
  if (m && m[2]) {
    for (const part of m[2].match(/[.#][\w-]+/g)) {
      if (part[0] === ".") el.classList.add(part.slice(1));
      else el.id = part.slice(1);
    }
  }
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on") && typeof v === "function") el.addEventListener(k.slice(2), v);
    else if (k === "class") el.className += " " + v;
    else if (k === "value") el.value = v;
    else if (k === "checked") el.checked = !!v;
    else if (k === "html") throw new Error("no raw HTML");
    else el.setAttribute(k, v === true ? "" : v);
  }
  append(el, children);
  return el;
}

function append(el, children) {
  for (const c of children.flat(Infinity)) {
    if (c === null || c === undefined || c === false) continue;
    el.appendChild(c instanceof Node ? c : document.createTextNode(String(c)));
  }
}

export function clear(el, ...children) {
  while (el.firstChild) el.removeChild(el.firstChild);
  append(el, children);
  return el;
}

const SVG_NS = "http://www.w3.org/2000/svg";
const ICONS = {
  dashboard: ["M3 13h8V3H3z", "M13 21h8V11h-8z", "M3 21h8v-6H3z", "M13 9h8V3h-8z"],
  runtime: ["M4 4h16v6H4z", "M4 14h16v6H4z", "M8 7h.01", "M8 17h.01"],
  bench: ["M3 3v18h18", "M7 15l4-4 3 3 6-7"],
  tune: ["M4 6h10", "M18 6h2", "M4 12h4", "M12 12h8", "M4 18h12", "M20 18h0", "M16 4v4", "M10 10v4", "M18 16v4"],
  cpu: ["M7 7h10v10H7z", "M9 3v4", "M15 3v4", "M9 17v4", "M15 17v4", "M3 9h4", "M3 15h4", "M17 9h4", "M17 15h4"],
  gpu: ["M2 7h18v10H2z", "M6 17v3", "M20 10h2", "M7 12h.01", "M12 10a2 2 0 1 0 0 4 2 2 0 0 0 0-4z"],
  chip: ["M4 4h16v16H4z", "M9 9h6v6H9z"],
  play: ["M7 4l13 8-13 8z"],
  stop: ["M6 6h12v12H6z"],
  check: ["M5 12l5 5 9-11"],
  refresh: ["M20 11a8 8 0 1 0-2.3 5.7", "M20 5v6h-6"],
  plus: ["M12 5v14", "M5 12h14"],
  folder: ["M3 6h6l2 2h10v11H3z"],
  trash: ["M4 7h16", "M9 7V4h6v3", "M6 7l1 13h10l1-13"],
  back: ["M15 6l-6 6 6 6"],
  upload: ["M12 16V4", "M7 9l5-5 5 5", "M4 20h16"],
  download: ["M12 4v12", "M7 11l5 5 5-5", "M4 20h16"],
  shield: ["M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z", "M9 12l2 2 4-4"],
  activity: ["M3 12h4l3-8 4 16 3-8h4"],
  layers: ["M12 3l9 5-9 5-9-5z", "M3 13l9 5 9-5"],
  undo: ["M9 7H4v5", "M4 12a8 8 0 1 0 2.5-5.8L4 8"],
};

export function icon(name) {
  const s = document.createElementNS(SVG_NS, "svg");
  s.setAttribute("viewBox", "0 0 24 24");
  s.setAttribute("fill", "none");
  s.setAttribute("stroke", "currentColor");
  s.setAttribute("stroke-width", "1.8");
  s.setAttribute("stroke-linecap", "round");
  s.setAttribute("stroke-linejoin", "round");
  for (const d of ICONS[name] || []) {
    const p = document.createElementNS(SVG_NS, "path");
    p.setAttribute("d", d);
    s.appendChild(p);
  }
  return s;
}

export function badge(text, kind = "") {
  return h(`span.badge${kind ? "." + kind : ""}`, text);
}

export function panel(title, iconName, ...body) {
  return h("section.panel", h("div.panel-head", h("div.panel-title", iconName ? icon(iconName) : null, title)), ...body);
}

export function button(label, { kind = "", iconName = null, onclick, disabled = false, title } = {}) {
  const b = h(`button.btn${kind ? "." + kind.split(" ").join(".") : ""}`, { type: "button", title, disabled }, iconName ? icon(iconName) : null, label);
  if (onclick) {
    b.addEventListener("click", async (e) => {
      if (b.disabled) return;
      b.disabled = true;
      try { await onclick(e); } finally { if (b.isConnected) b.disabled = false; }
    });
  }
  return b;
}

export function field(label, input, hint) {
  return h("label.field", h("span", label), input, hint ? h("div.hint", hint) : null);
}

export function input(attrs = {}) {
  return h("input.input", { type: "text", spellcheck: "false", ...attrs });
}

export function select(options, value, attrs = {}) {
  const s = h("select.input", attrs);
  for (const o of options) {
    const [v, label] = Array.isArray(o) ? o : [o, o];
    const opt = h("option", { value: v }, label);
    if (String(v) === String(value)) opt.selected = true;
    s.appendChild(opt);
  }
  return s;
}

/** A path box with a Browse button. */
export function pathField(value, { directory = false, title = "", filters } = {}) {
  const inp = input({ value: value || "", placeholder: directory ? "Choose a folder" : "Choose a file" });
  const browse = button("Browse", {
    iconName: "folder",
    onclick: async () => {
      const p = await pick({ directory, title, filters });
      if (p) { inp.value = p; inp.dispatchEvent(new Event("input")); }
    },
  });
  const wrap = h("div.path-field", inp, browse);
  wrap.input = inp;
  return wrap;
}

export function empty(title, text, ...actions) {
  return h("div.empty", h("b", title), h("div", text), actions.length ? h("div.row.mt", { style: null }, ...actions) : null);
}

// ---------------------------------------------------------------- toasts & modal

export function toast(text, kind = "") {
  let host = document.querySelector(".toasts");
  if (!host) { host = h("div.toasts"); document.body.appendChild(host); }
  const t = h(`div.toast${kind ? "." + kind : ""}`, text);
  host.appendChild(t);
  setTimeout(() => { t.classList.add("out"); setTimeout(() => t.remove(), 300); }, kind === "bad" ? 9000 : 4500);
}

export function showError(e) {
  toast(e && e.message ? e.message : String(e), "bad");
}

/** Resolves with true when confirmed, false when closed. */
export function modal(title, body, { confirm = "Confirm", kind = "primary", cancel = "Cancel", canConfirm } = {}) {
  return new Promise((resolve) => {
    const ok = h("button.btn." + kind, { type: "button" }, confirm);
    const done = (v) => { back.remove(); document.removeEventListener("keydown", onKey); resolve(v); };
    const onKey = (e) => { if (e.key === "Escape") done(false); };
    const back = h("div.modal-back", h("div.modal", h("h2", title), body, h("div.foot", h("button.btn.ghost", { type: "button", onclick: () => done(false) }, cancel), ok)));
    ok.addEventListener("click", () => { if (!ok.disabled) done(true); });
    back.addEventListener("mousedown", (e) => { if (e.target === back) done(false); });
    if (canConfirm) {
      const update = () => { ok.disabled = !canConfirm(); };
      back.addEventListener("input", update);
      back.addEventListener("change", update);
      update();
    }
    document.addEventListener("keydown", onKey);
    document.body.appendChild(back);
  });
}
