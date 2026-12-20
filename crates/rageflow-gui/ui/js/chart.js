// A small canvas line chart: smooth lines, soft fills, hover readout, and an
// "unavailable" overlay. It draws the points it is given and nothing else.

import { h } from "./api.js";

const COLORS = {
  accent: ["#ff5a5f", "rgba(255, 90, 95, 0.22)"],
  orange: ["#ff8a3d", "rgba(255, 138, 61, 0.20)"],
  blue: ["#60a5fa", "rgba(96, 165, 250, 0.18)"],
  violet: ["#a78bfa", "rgba(167, 139, 250, 0.18)"],
  green: ["#34d399", "rgba(52, 211, 153, 0.16)"],
  cyan: ["#22d3ee", "rgba(34, 211, 238, 0.16)"],
  gray: ["#8b93a7", "rgba(139, 147, 167, 0.12)"],
};

export class LineChart {
  /**
   * opts: { unit, yMin, yMax, xLabel(x) -> string, digits, fill, height class }
   * series: [{ name, color, points: [[x, y], ...] }]
   */
  constructor(opts = {}) {
    this.opts = { unit: "", digits: 1, fill: true, xLabel: (x) => `${x.toFixed(0)} s`, ...opts };
    this.series = [];
    this.el = h("div.chart" + (opts.size ? "." + opts.size : ""));
    this.canvas = h("canvas");
    this.tip = h("div.chart-tip");
    this.tip.style.display = "none";
    this.overlay = h("div.overlay");
    this.el.append(this.canvas, this.overlay, this.tip);
    this.hover = null;
    this.canvas.addEventListener("mousemove", (e) => { const r = this.canvas.getBoundingClientRect(); this.hover = e.clientX - r.left; this.draw(); });
    this.canvas.addEventListener("mouseleave", () => { this.hover = null; this.tip.style.display = "none"; this.draw(); });
    this.ro = new ResizeObserver(() => this.draw());
    this.ro.observe(this.el);
    this.unavailable(null);
  }

  /** Show a reason instead of the chart, or clear it with null. */
  unavailable(title, text = "") {
    this.na = title;
    this.overlay.replaceChildren();
    if (title) this.overlay.append(h("div", h("b", title), text));
    this.draw();
  }

  set(series) {
    this.series = series.filter((s) => s && s.points);
    this.draw();
  }

  draw() {
    if (this._raf) return;
    this._raf = requestAnimationFrame(() => { this._raf = null; this.paint(); });
  }

  paint() {
    const c = this.canvas;
    const dpr = window.devicePixelRatio || 1;
    const w = this.el.clientWidth, hgt = this.el.clientHeight;
    if (!w || !hgt) return;
    if (c.width !== Math.round(w * dpr) || c.height !== Math.round(hgt * dpr)) { c.width = Math.round(w * dpr); c.height = Math.round(hgt * dpr); }
    const g = c.getContext("2d");
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, hgt);
    const pad = { l: 44, r: 12, t: 10, b: 22 };
    const pw = w - pad.l - pad.r, ph = hgt - pad.t - pad.b;
    const all = this.series.flatMap((s) => s.points.filter((p) => Number.isFinite(p[0]) && Number.isFinite(p[1])));
    const hasData = !this.na && all.length > 1;
    let x0 = 0, x1 = 1, y0 = this.opts.yMin ?? 0, y1 = this.opts.yMax ?? 1;
    if (hasData) {
      x0 = Math.min(...all.map((p) => p[0])); x1 = Math.max(...all.map((p) => p[0]));
      if (x1 === x0) x1 = x0 + 1;
      const ys = all.map((p) => p[1]);
      if (this.opts.yMin === undefined) y0 = Math.min(0, Math.min(...ys));
      if (this.opts.yMax === undefined) { y1 = Math.max(...ys) * 1.12; if (y1 <= y0) y1 = y0 + 1; }
    }
    const nice = niceStep((y1 - y0) / 4);
    y1 = Math.ceil(y1 / nice) * nice;
    const X = (x) => pad.l + ((x - x0) / (x1 - x0)) * pw;
    const Y = (y) => pad.t + ph - ((y - y0) / (y1 - y0)) * ph;
    // grid
    g.strokeStyle = "rgba(255,255,255,0.05)"; g.lineWidth = 1;
    g.fillStyle = "#5c6478"; g.font = "11px Segoe UI, system-ui, sans-serif"; g.textAlign = "right"; g.textBaseline = "middle";
    for (let y = y0; y <= y1 + 1e-9; y += nice) {
      const py = Math.round(Y(y)) + 0.5;
      g.beginPath(); g.moveTo(pad.l, py); g.lineTo(w - pad.r, py); g.stroke();
      if (hasData) g.fillText(fmtTick(y), pad.l - 8, py);
    }
    if (!hasData) { if (!this.na) this.overlay.replaceChildren(h("div", h("b", "Waiting for data"))); return; }
    if (!this.na && this.overlay.firstChild) this.overlay.replaceChildren();
    g.textAlign = "center"; g.textBaseline = "top";
    for (let i = 0; i <= 4; i++) { const x = x0 + ((x1 - x0) * i) / 4; g.fillText(this.opts.xLabel(x), Math.min(Math.max(X(x), pad.l + 16), w - pad.r - 16), hgt - pad.b + 6); }
    for (const s of this.series) {
      const pts = s.points.filter((p) => Number.isFinite(p[0]) && Number.isFinite(p[1]));
      if (pts.length < 2) continue;
      const [line, fill] = COLORS[s.color] || COLORS.accent;
      g.beginPath();
      pts.forEach((p, i) => {
        const px = X(p[0]), py = Y(p[1]);
        if (i === 0) g.moveTo(px, py);
        else if (pts.length < 400) {
          const q = pts[i - 1]; const mx = (X(q[0]) + px) / 2;
          g.bezierCurveTo(mx, Y(q[1]), mx, py, px, py);
        } else g.lineTo(px, py);
      });
      if (this.opts.fill && s.fill !== false) {
        g.save();
        g.lineTo(X(pts[pts.length - 1][0]), Y(y0)); g.lineTo(X(pts[0][0]), Y(y0)); g.closePath();
        const grad = g.createLinearGradient(0, pad.t, 0, pad.t + ph);
        grad.addColorStop(0, fill); grad.addColorStop(1, "rgba(0,0,0,0)");
        g.fillStyle = grad; g.fill(); g.restore();
        g.beginPath();
        pts.forEach((p, i) => {
          const px = X(p[0]), py = Y(p[1]);
          if (i === 0) g.moveTo(px, py);
          else if (pts.length < 400) { const q = pts[i - 1]; const mx = (X(q[0]) + px) / 2; g.bezierCurveTo(mx, Y(q[1]), mx, py, px, py); }
          else g.lineTo(px, py);
        });
      }
      g.strokeStyle = line; g.lineWidth = 2; g.lineJoin = "round"; g.shadowColor = line; g.shadowBlur = 6;
      g.stroke(); g.shadowBlur = 0;
    }
    if (this.hover !== null) {
      const hx = x0 + ((this.hover - pad.l) / pw) * (x1 - x0);
      const rows = [];
      for (const s of this.series) {
        let best = null;
        for (const p of s.points) if (Number.isFinite(p[1]) && (!best || Math.abs(p[0] - hx) < Math.abs(best[0] - hx))) best = p;
        if (best) rows.push([s, best]);
      }
      if (rows.length) {
        const px = X(rows[0][1][0]);
        g.strokeStyle = "rgba(255,255,255,0.18)"; g.setLineDash([3, 4]); g.beginPath(); g.moveTo(px, pad.t); g.lineTo(px, pad.t + ph); g.stroke(); g.setLineDash([]);
        for (const [s, p] of rows) { const [line] = COLORS[s.color] || COLORS.accent; g.fillStyle = line; g.beginPath(); g.arc(X(p[0]), Y(p[1]), 3.5, 0, Math.PI * 2); g.fill(); }
        this.tip.replaceChildren(h("div.faint", this.opts.xLabel(rows[0][1][0])), ...rows.map(([s, p]) => h("div", `${s.name}: ${p[1].toFixed(this.opts.digits)}${this.opts.unit ? " " + this.opts.unit : ""}`)));
        this.tip.style.display = "block";
        this.tip.style.left = `${Math.min(Math.max(px, 70), w - 70)}px`;
        this.tip.style.top = `${pad.t + 34}px`;
      }
    }
  }

  destroy() { this.ro.disconnect(); }
}

function niceStep(raw) {
  if (!(raw > 0)) return 1;
  const p = Math.pow(10, Math.floor(Math.log10(raw)));
  const m = raw / p;
  return (m <= 1 ? 1 : m <= 2 ? 2 : m <= 2.5 ? 2.5 : m <= 5 ? 5 : 10) * p;
}

function fmtTick(v) {
  const a = Math.abs(v);
  return a >= 1000 ? `${(v / 1000).toFixed(a >= 10000 ? 0 : 1)}k` : a >= 10 || v === 0 ? v.toFixed(0) : String(Number(v.toFixed(2)));
}

/** A tiny sparkline for stat tiles. */
export function sparkline(canvas, values, color = "accent") {
  const dpr = window.devicePixelRatio || 1;
  const w = canvas.clientWidth, hgt = canvas.clientHeight;
  if (!w || !hgt) return;
  canvas.width = Math.round(w * dpr); canvas.height = Math.round(hgt * dpr);
  const g = canvas.getContext("2d");
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, w, hgt);
  const v = values.filter(Number.isFinite);
  if (v.length < 2) return;
  const lo = Math.min(...v), hi = Math.max(...v);
  const span = hi - lo || 1;
  const [line, fill] = COLORS[color] || COLORS.accent;
  const X = (i) => (i / (v.length - 1)) * w;
  const Y = (y) => hgt - 3 - ((y - lo) / span) * (hgt - 6);
  g.beginPath(); v.forEach((y, i) => (i ? g.lineTo(X(i), Y(y)) : g.moveTo(X(i), Y(y))));
  g.lineTo(w, hgt); g.lineTo(0, hgt); g.closePath();
  const grad = g.createLinearGradient(0, 0, 0, hgt); grad.addColorStop(0, fill); grad.addColorStop(1, "rgba(0,0,0,0)");
  g.fillStyle = grad; g.fill();
  g.beginPath(); v.forEach((y, i) => (i ? g.lineTo(X(i), Y(y)) : g.moveTo(X(i), Y(y))));
  g.strokeStyle = line; g.lineWidth = 1.6; g.stroke();
}
