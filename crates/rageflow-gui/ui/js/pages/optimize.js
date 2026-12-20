// Optimization: the runtime configuration RAGEFLOW knows, per profile.
// Nothing is applied until the user reviews and confirms the changes, and
// experimental options need their own confirmation every time.

import { h, clear, invoke, panel, badge, button, field, input, select, pathField, toast, showError, modal } from "../api.js";

const STATUS = {
  supported: ["Supported", "ok"],
  experimental: ["Experimental", "warn"],
  caution: ["Reported problem", "bad"],
  blocked: ["Not settable", "bad"],
};
const CACHE = {
  none: ["No cache change", "ok", "Documented not to change pipelines."],
  "manifest-rekey": ["Pipelines re-described", "info", "The next start may re-describe pipelines; translations and driver blobs still load from disk."],
  "full-rebuild": ["Full shader rebuild", "bad", "Changes shader translations: the translation cache rebuilds and the first runs are cold (not scored)."],
  unknown: ["Cache effect unknown", "", "Not documented. A cold first run is caught by RAGEFLOW's cold-cache check and not scored."],
};
const SOURCE = {
  settings: "profile settings.ini",
  profile: "saved on profile",
  "launch-default": "RAGEFLOW launch default",
  "not-set": "not set (VODKA default)",
};

const ui = { profile: null, pending: new Map(), filter: "all" };

export default {
  title: "Optimization",
  subtitle: "Runtime settings and switches, per profile. Each says what it does, what it costs the shader cache, and how much is known. Nothing is applied on its own.",
  mount(root, { actions }) {
    const body = h("div");
    const side = h("div.stack");
    root.append(h("div.grid.opt-grid", body, side));

    async function load() {
      let profiles = [];
      try { profiles = await invoke("profiles"); } catch (e) { showError(e); }
      renderSide(profiles);
      if (!profiles.length) {
        clear(body, panel("No profiles yet", "tune", h("div.empty", h("b", "Import a profile first"),
          h("div", "A profile is RAGEFLOW's own copy of your VODKA settings, bindings and saves. Options are changed there, never in your VODKA data."))));
        return;
      }
      if (!profiles.includes(ui.profile)) { ui.profile = profiles[0]; ui.pending.clear(); }
      await renderOptions(profiles);
    }

    async function renderOptions(profiles) {
      clear(body, h("div.row", h("span.spin"), h("span.faint", "Reading the profile")));
      let opts;
      try { opts = await invoke("options", { profile: ui.profile }); } catch (e) { clear(body, h("div.notice.bad", e.message)); return; }
      const prof = select(profiles.map((p) => [p, p]), ui.profile);
      prof.addEventListener("change", async () => {
        if (ui.pending.size && !(await modal("Discard changes?", h("div.muted", `${ui.pending.size} change(s) on ${ui.profile} have not been applied.`), { confirm: "Discard", kind: "danger" }))) { prof.value = ui.profile; return; }
        ui.profile = prof.value; ui.pending.clear(); load();
      });
      const filter = h("div.seg", [["all", "All"], ["supported", "Supported"], ["experimental", "Experimental"], ["set", "Set on profile"]].map(([k, l]) =>
        h("button" + (ui.filter === k ? ".on" : ""), { type: "button", onclick: () => { ui.filter = k; renderOptions(profiles); } }, l)));
      const applyBtn = button("Review changes", { kind: "primary", iconName: "check", disabled: ui.pending.size === 0, onclick: () => review(opts) });
      const count = h("span.muted.small", ui.pending.size ? `${ui.pending.size} change(s) not applied` : "No changes");
      const refresh = () => { applyBtn.disabled = ui.pending.size === 0; count.textContent = ui.pending.size ? `${ui.pending.size} change(s) not applied` : "No changes"; };

      const shown = opts.filter((o) => ui.filter === "all" ? true
        : ui.filter === "supported" ? o.info.status === "supported"
        : ui.filter === "experimental" ? ["experimental", "caution"].includes(o.info.status)
        : o.source === "settings" || o.source === "profile");
      const rows = [];
      let area = null;
      for (const o of shown) {
        if (o.info.area !== area) { area = o.info.area; rows.push(h("tr.group-head", h("td", { colspan: 3 }, area))); }
        rows.push(optionRow(o, refresh));
      }
      clear(body, panel(`Profile ${ui.profile}`, "tune",
        h("div.row.wrap", field("Profile", prof), field("Show", filter), h("div.spacer"), count, applyBtn),
        h("div.notice.mt", "Every change applies the next time vodka.exe starts. Changes go to RAGEFLOW's copy of this profile, after a backup. Hover a cache badge for what it means. Nothing here is tested on your PC until you compare runs with and without it."),
        h("div.table-wrap.mt", h("table",
          h("thead", h("tr", h("th", "Option"), h("th", "Status and cache"), h("th", "Value (next start)"))),
          h("tbody", rows.length ? rows : h("tr", h("td.faint", { colspan: 3 }, "Nothing to show with this filter.")))))));
    }

    function optionRow(o, refresh) {
      const [label, kind] = STATUS[o.info.status];
      const [cacheLabel, cacheKind, cacheText] = CACHE[o.info.cache];
      const pend = ui.pending.get(o.info.key);
      const blocked = o.info.status === "blocked";
      const val = input({ value: pend !== undefined ? pend ?? "" : o.value ?? "", placeholder: o.source === "not-set" ? "default" : "", disabled: blocked });
      val.classList.add("opt-value");
      const cell = h("td" + (pend !== undefined ? ".opt-changed" : ""));
      const reset = button("Default", { kind: "small ghost", title: "Remove it from the profile so the default applies", disabled: blocked || (o.source !== "settings" && o.source !== "profile"), onclick: () => {
        ui.pending.set(o.info.key, null); val.value = ""; cell.classList.add("opt-changed"); refresh();
      } });
      val.addEventListener("input", () => {
        const v = val.value.trim();
        const orig = (o.source === "settings" || o.source === "profile") ? o.value : null;
        if ((v || null) === (orig ?? null) || (!v && orig === null)) { ui.pending.delete(o.info.key); cell.classList.remove("opt-changed"); }
        else { ui.pending.set(o.info.key, v || null); cell.classList.add("opt-changed"); }
        refresh();
      });
      clear(cell, h("div.row", val, reset), h("div.faint.small", pend === null ? "will be reset to default" : SOURCE[o.source]), o.info.values ? h("div.faint.small", `Values: ${o.info.values}`) : null);
      return h("tr.opt-row",
        h("td", h("div.row", h("span.opt-key", o.info.key), h("span.faint.small", o.info.kind === "setting" ? "settings.ini" : "environment")), h("div.opt-what", o.info.what), o.info.notes ? h("div.opt-notes", o.info.notes) : null),
        h("td", h("div.stack.tight", badge(label, kind), h("span", { title: cacheText }, badge(cacheLabel, cacheKind)))),
        cell);
    }

    async function review(opts) {
      const changes = [...ui.pending.entries()].map(([key, value]) => ({ key, value }));
      const info = (k) => opts.find((o) => o.info.key === k).info;
      const risky = changes.filter((c) => c.value !== null && ["experimental", "caution"].includes(info(c.key).status));
      const ack = h("input", { type: "checkbox" });
      const body = h("div.stack",
        h("div.muted", `These changes go to profile ${ui.profile}. A backup is taken first, and you can restore it.`),
        h("div.table-wrap", h("table", h("thead", h("tr", h("th", "Option"), h("th", "New value"), h("th", "Cache"))),
          h("tbody", changes.map((c) => h("tr", h("td.mono", c.key), h("td", c.value === null ? h("span.faint", "default") : h("span.mono", c.value)), h("td", badge(...CACHE[info(c.key).cache].slice(0, 2)))))))),
        h("div.notice", "Applies the next time vodka.exe starts. A game that is already running is not changed."),
        risky.length ? h("div.notice.warn",
          h("b", `${risky.length} option(s) are experimental or have a reported problem: ${risky.map((c) => c.key).join(", ")}.`),
          h("div", "They are off by default in VODKA and have no measured result on this PC. Compare runs with and without them before keeping them."),
          h("label.check.mt", ack, "I want these experimental options set on this profile")) : null);
      const ok = await modal("Apply changes?", body, { confirm: "Apply", canConfirm: () => !risky.length || ack.checked });
      if (!ok) return;
      try {
        const r = await invoke("apply_options", { profile: ui.profile, changes, confirmExperimental: risky.length > 0 && ack.checked });
        ui.pending.clear();
        toast(`Applied ${r.changed.length} change(s). Backup ${r.backup}. ${r.restart}`, "ok");
        load();
      } catch (e) { showError(e); }
    }

    async function renderSide(profiles) {
      const name = input({ placeholder: "e.g. main" });
      const from = pathField("", { directory: true, title: "VODKA data folder (holding 7952987A)" });
      const bindings = pathField("", { title: "bindings.ini", filters: [{ name: "bindings.ini", extensions: ["ini"] }] });
      const cands = h("div.stack.small");
      invoke("profile_candidates").then((c) => clear(cands, c.length
        ? c.map((x) => h("div.row", h("span.mono.ellipsis", { title: x.path }, x.path), h("div.spacer"), button("Use", { kind: "small", onclick: () => { from.input.value = x.path; } })))
        : h("div.faint", "No VODKA data folders found under %LOCALAPPDATA%."))).catch(() => clear(cands, h("div.faint", "Could not look for data folders.")));
      const imp = panel("Import a profile", "upload",
        h("div.stack",
          field("Name", name),
          field("From a VODKA data folder", from, "Only read. Leave empty for an empty profile."),
          h("div", h("div.faint.small", "Found on this PC"), cands),
          field("Bindings (optional)", bindings, "VODKA keeps bindings.ini in the game folder."),
          h("div.row", h("div.spacer"), button("Import", { kind: "primary", iconName: "upload", onclick: async () => {
            try {
              const p = await invoke("import_profile", { name: name.value.trim(), from: from.input.value.trim() || null, bindings: bindings.input.value.trim() || null });
              toast(`Profile ${p.name}: copied ${p.imported.copied.join(", ") || "nothing (empty profile)"}`, "ok");
              ui.profile = p.name; ui.pending.clear(); load();
            } catch (e) { showError(e); }
          } }))));
      const backups = h("div.stack.small");
      if (ui.profile && profiles.includes(ui.profile)) {
        try {
          const list = await invoke("option_backups", { profile: ui.profile });
          clear(backups, list.length ? list.slice(0, 12).map((b) => h("div.row", h("span.mono", b), h("div.spacer"), button("Restore", { kind: "small", iconName: "undo", onclick: async () => {
            if (!(await modal(`Restore ${b}?`, h("div.muted", `Profile ${ui.profile}'s settings.ini and saved variables go back to how they were before that change. The current ones are backed up first.`), { confirm: "Restore" }))) return;
            try { const undo = await invoke("restore_options", { profile: ui.profile, backup: b }); toast(`Restored. The previous state is backup ${undo}.`, "ok"); ui.pending.clear(); load(); } catch (e) { showError(e); }
          } }))) : h("div.faint", "No changes made yet."));
        } catch (e) { clear(backups, h("div.notice.bad", e.message)); }
      }
      clear(side, imp, panel("Backups", "undo", backups),
        panel("How options are used", "shield", h("div.muted.small",
          "Benchmarks that use this profile start from its settings.ini and get its saved variables. A scenario's own overrides win over the profile's. ",
          "RAGEFLOW never turns an option on by itself, and experimental options need your confirmation each time.")));
    }

    load();
    return () => {};
  },
};
