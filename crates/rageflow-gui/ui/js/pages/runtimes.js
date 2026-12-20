// Runtime manager: the vodka.exe builds RAGEFLOW can start.

import { h, clear, invoke, panel, badge, button, field, input, pathField, toast, showError, modal, when, flavorLabel } from "../api.js";
import { S, on, refreshRegistry } from "../app.js";

function verifyBadge(v) {
  if (!v) return badge("not checked this session");
  if (v.error) return badge("check failed", "bad");
  return v.ok ? badge("files unchanged", "ok") : badge("files changed", "bad");
}

function verifyDetail(v) {
  if (!v || v.ok || v.error) return v && v.error ? h("div.notice.bad.mt", v.error) : null;
  const rows = [["Missing (required)", v.missing_required], ["Missing", v.missing], ["Changed", v.changed], ["Added", v.added]].filter(([, l]) => l.length);
  return h("div.notice.bad.mt",
    h("b", "These files differ from what was recorded when the runtime was added. Runs refuse a changed runtime: update it or add it again."),
    h("ul", rows.map(([k, l]) => h("li", `${k}: `, h("span.mono", l.slice(0, 12).join(", ")), l.length > 12 ? ` and ${l.length - 12} more` : ""))));
}

export default {
  title: "Runtimes",
  subtitle: "VODKA and VODKA-RAGEFLOW builds RAGEFLOW starts directly. Registered folders are only read; copies live in RAGEFLOW's own folder.",
  mount(root, { actions }) {
    const verified = {};
    const list = h("div.card-list");
    const addBox = h("div");

    actions.append(
      button("Verify all", { iconName: "shield", onclick: async () => {
        try {
          const rs = await invoke("verify_runtime", { name: null });
          for (const r of rs) verified[r.name] = r;
          const bad = rs.filter((r) => !r.ok).map((r) => r.name);
          toast(bad.length ? `Changed: ${bad.join(", ")}` : `${rs.length} runtime(s) unchanged`, bad.length ? "bad" : "ok");
          render();
        } catch (e) { showError(e); }
      } }),
      button("Add runtime", { kind: "primary", iconName: "plus", onclick: () => { renderAdd(true); addBox.scrollIntoView({ behavior: "smooth" }); } }),
    );

    async function act(fn, ok) {
      try { await fn(); if (ok) toast(ok, "ok"); await refreshRegistry(); } catch (e) { showError(e); }
    }

    function card(rt, active) {
      const v = verified[rt.name];
      const managed = rt.ownership === "managed";
      const acts = h("div.acts",
        active ? badge("Active", "accent") : button("Set active", { kind: "small", onclick: () => act(() => invoke("set_active_runtime", { name: rt.name }), `${rt.name} is the active runtime`) }),
        button("Verify", { kind: "small", iconName: "shield", onclick: async () => {
          try { const [r] = await invoke("verify_runtime", { name: rt.name }); verified[rt.name] = r; } catch (e) { verified[rt.name] = { error: e.message }; }
          render();
        } }),
        managed ? button("Update", { kind: "small", iconName: "upload", onclick: () => updateDialog(rt) }) : null,
        managed && rt.previous ? button("Roll back", { kind: "small", iconName: "undo", onclick: async () => {
          const ok = await modal(`Roll back ${rt.name}?`, h("div.muted", `The current build is replaced by the one the last update replaced: version ${rt.previous.version || "unknown"}, build ${rt.previous.build_id || "no build ID"}.`), { confirm: "Roll back" });
          if (ok) act(() => invoke("rollback_runtime", { name: rt.name }), `${rt.name} rolled back`);
        } }) : null,
        button("Remove", { kind: "small danger", iconName: "trash", onclick: () => removeDialog(rt) }),
      );
      return h("section.panel.rt-card" + (active ? ".active" : ""),
        h("div",
          h("div.name", rt.name, verifyBadge(v)),
          h("div.meta",
            badge(flavorLabel(rt.flavor), "accent"),
            badge(managed ? "RAGEFLOW copy" : "Registered, read-only", managed ? "info" : ""),
            badge(`version ${rt.version || "unknown"}`),
            badge(rt.build_id ? `build ${rt.build_id}` : "no build ID"),
            badge(rt.cpu_x86_64_v3 ? "x86-64-v3" : "no x86-64-v3 marker"),
            rt.previous ? badge(`rollback: ${rt.previous.version || rt.previous.build_id || "available"}`) : null),
          h("div.path", rt.root),
          h("div.faint.small.mt", `${rt.files.length} files recorded · added ${when(rt.added_at)}${rt.source ? " · copied from " + rt.source : ""}`),
          verifyDetail(v)),
        acts);
    }

    function render() {
      const reg = S.registry || { runtimes: [] };
      if (reg.error) { clear(list, h("div.notice.bad", reg.error)); return; }
      if (!reg.runtimes.length) {
        clear(list, panel("No runtimes yet", "runtime", h("div.empty", h("b", "RAGEFLOW has no runtime to start"),
          h("div", "Add a folder that holds vodka.exe, D3D12\\D3D12Core.dll and shader-replace\\, such as an upstream VODKA release you extracted yourself, or a VODKA-RAGEFLOW build."))));
        renderAdd(true);
        return;
      }
      clear(list, reg.runtimes.map((rt) => card(rt, reg.active === rt.name)));
      if (!reg.active) list.prepend(h("div.notice.warn", "No runtime is selected. Choose Set active on the one the dashboard and benchmarks should use."));
    }

    async function updateDialog(rt) {
      const from = pathField("", { directory: true, title: "Folder with the new build" });
      const version = input({ placeholder: "found from vodka.exe --version if left empty" });
      const ok = await modal(`Update ${rt.name}`, h("div.stack",
        h("div.muted", "The new build is copied into RAGEFLOW's folder. The current one is kept so you can roll back."),
        field("New build folder", from), field("Version (optional)", version)), { confirm: "Update", canConfirm: () => from.input.value.trim() !== "" });
      if (ok) act(() => invoke("update_runtime", { name: rt.name, from: from.input.value.trim(), version: version.value.trim() || null }), `${rt.name} updated`);
    }

    async function removeDialog(rt) {
      const managed = rt.ownership === "managed";
      const del = h("input", { type: "checkbox" });
      const ok = await modal(`Remove ${rt.name}?`, h("div.stack",
        h("div.muted", managed
          ? "RAGEFLOW forgets this runtime. Its copy in RAGEFLOW's folder is deleted only if you tick the box."
          : "RAGEFLOW forgets this runtime. The folder is not RAGEFLOW's and is never deleted."),
        managed ? h("label.check", del, "Also delete RAGEFLOW's copy and its rollback copy") : null,
        h("div.mono.faint.small", rt.root)), { confirm: "Remove", kind: "danger" });
      if (ok) act(() => invoke("remove_runtime", { name: rt.name, deleteFiles: managed && del.checked }), `${rt.name} removed`);
    }

    let inspected = null;
    function renderAdd(open) {
      if (!open && !addBox.firstChild) return;
      const path = pathField("", { directory: true, title: "Folder holding vodka.exe" });
      const result = h("div");
      const name = input({ placeholder: "e.g. upstream-0.8.1 or rageflow-dev" });
      const version = input({ placeholder: "found from vodka.exe --version if left empty" });
      const mode = { copy: false };
      const modeSeg = h("div.seg",
        h("button.on", { type: "button", onclick: (e) => { mode.copy = false; setSeg(e.target); } }, "Register (read-only)"),
        h("button", { type: "button", onclick: (e) => { mode.copy = true; setSeg(e.target); } }, "Copy into RAGEFLOW"));
      function setSeg(btn) { for (const b of modeSeg.children) b.classList.toggle("on", b === btn); }
      const addBtn = button("Add runtime", { kind: "primary", iconName: "plus", disabled: true, onclick: async () => {
        try {
          const e = await invoke("add_runtime", { name: name.value.trim(), path: path.input.value.trim(), version: version.value.trim() || null, copy: mode.copy });
          toast(`${e.name} added${e.version ? ", version " + e.version : ""}`, "ok");
          clear(addBox);
          await refreshRegistry();
          if (!S.registry.active) { await invoke("set_active_runtime", { name: e.name }); await refreshRegistry(); }
        } catch (e) { showError(e); }
      } });
      const check = () => { addBtn.disabled = !(inspected && inspected.missing_required.length === 0 && name.value.trim()); };
      name.addEventListener("input", check);
      path.input.addEventListener("input", async () => {
        inspected = null; check();
        const p = path.input.value.trim();
        if (!p) { clear(result); return; }
        clear(result, h("div.row", h("span.spin"), h("span.faint", "Reading the folder")));
        try {
          const i = await invoke("inspect_runtime", { path: p });
          if (path.input.value.trim() !== p) return;
          inspected = i;
          if (!name.value.trim()) name.value = i.flavor === "vodka-rageflow" ? "rageflow" : "upstream";
          clear(result,
            h("div.row.wrap", badge(flavorLabel(i.flavor), "accent"), badge(i.markers.build_ids.length ? `build ${i.markers.build_ids.join(", ")}` : "no build ID"), badge(i.markers.cpu_x86_64_v3 ? "x86-64-v3" : "no x86-64-v3 marker")),
            h("div.table-wrap.mt", h("table", h("thead", h("tr", h("th", "Component"), h("th", "Status"), h("th", "What it is"))),
              h("tbody", i.components.map((c) => h("tr", h("td.mono", c.id), h("td", c.present ? badge("present", "ok") : badge(c.need === "required" ? "missing (required)" : "missing", c.need === "required" ? "bad" : "")), h("td.muted", c.what)))))),
            i.warnings.length ? h("div.notice.warn.mt", h("ul", i.warnings.map((w) => h("li", w)))) : null,
            i.missing_required.length ? h("div.notice.bad.mt", "This folder is not a complete runtime. Build or extract the full runtime first.") : null);
          check();
        } catch (e) { clear(result, h("div.notice.bad", e.message)); }
      });
      clear(addBox, panel("Add a runtime", "plus",
        h("div.form",
          h("div.full", field("Runtime folder (the one holding vodka.exe)", path)),
          h("div.full", result),
          field("Name", name, "Letters, digits, - and _."),
          field("Version (optional)", version),
          h("div.full", field("How RAGEFLOW keeps it", modeSeg, "Register: RAGEFLOW only reads the folder and records its file hashes. Copy: RAGEFLOW copies the runtime files into its own folder, which allows update and roll back. Personal data and launchers are never copied."))),
        h("div.row.mt", h("div.spacer"), button("Cancel", { kind: "ghost", onclick: () => clear(addBox) }), addBtn)));
    }

    root.append(list, h("div.mt", addBox),
      h("div.mt", panel("How RAGEFLOW starts a runtime", "shield", h("div.muted.small",
        "RAGEFLOW starts vodka.exe itself, from the runtime folder, with its own copy of your settings, bindings and saves and its own shader cache for each runtime. ",
        "It does not use, read or change America's Launcher or VODKA's launcher, and never writes into a registered folder, the game folder or your VODKA data."))));
    const off = on("registry", render);
    render();
    refreshRegistry();
    return () => off();
  },
};

