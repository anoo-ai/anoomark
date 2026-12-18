// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC
// Label review page. First draft by Gemini 4 Neon (agy); reviewed by the
// maintainer (see docs/ai-provenance.md).
"use strict";

(() => {
  const TOKEN_KEY = "anoomark.token";
  const $ = (id) => document.getElementById(id);

  const els = {
    authForm: $("auth-form"),
    tokenInput: $("token-input"),
    forgetBtn: $("forget-btn"),
    signedIn: $("signed-in"),
    status: $("status"),
    app: $("app"),
    templateSelect: $("template-select"),
    fixedNote: $("fixed-note"),
    versionsWrap: $("versions-wrap"),
    versionsBody: $("versions-body"),
    sampleForm: $("sample-form"),
    panes: $("panes"),
    paneApproved: $("pane-approved"),
    paneSelected: $("pane-selected"),
    reviewSection: $("review-section"),
    reviewNote: $("review-note"),
    authorWarn: $("author-warn"),
    approveBtn: $("approve-btn"),
    checkWarn: $("check-warn"),
    overrideWrap: $("override-wrap"),
    overrideCheck: $("override-check"),
    rejectBtn: $("reject-btn"),
  };

  const state = {
    token: "",
    me: null,
    templates: [],
    currentName: "",
    isFixed: false,
    approvedVersion: null,
    versions: [],
    selectedVersion: null,
    selectedMeta: null,
    fields: [],
    dpi: 203,
    blobUrls: new Map(),
    debounceTimer: null,
    previewSeq: 0,
    // Label check report of the selected version, from its preview.
    selectedCheck: null,
  };

  function setStatus(msg, kind = "") {
    els.status.textContent = msg || "";
    els.status.className = kind ? `status ${kind}` : "status";
  }

  function revokeBlob(key) {
    const prev = state.blobUrls.get(key);
    if (prev) {
      URL.revokeObjectURL(prev);
      state.blobUrls.delete(key);
    }
  }

  function revokeAllBlobs() {
    for (const url of state.blobUrls.values()) URL.revokeObjectURL(url);
    state.blobUrls.clear();
  }

  async function api(path, options = {}) {
    const headers = {
      Authorization: `Bearer ${state.token}`,
      Accept: "application/json",
    };
    const init = { method: options.method || "GET", headers };
    if (options.body !== undefined) {
      headers["Content-Type"] = "application/json";
      init.body = JSON.stringify(options.body);
    }
    let res;
    try {
      res = await fetch(path, init);
    } catch {
      const err = new Error("Network error: could not reach the server.");
      err.status = 0;
      throw err;
    }
    let data = null;
    try {
      data = await res.json();
    } catch {
      data = null;
    }
    if (res.status === 401) {
      const err = new Error("That token was not accepted.");
      err.status = 401;
      throw err;
    }
    if (!res.ok) {
      const err = new Error((data && data.error) || `Request failed (${res.status}).`);
      err.status = res.status;
      throw err;
    }
    return data;
  }

  function clearApp() {
    revokeAllBlobs();
    state.me = null;
    state.templates = [];
    state.currentName = "";
    state.versions = [];
    state.selectedVersion = null;
    state.selectedMeta = null;
    state.fields = [];
    els.signedIn.textContent = "";
    els.templateSelect.replaceChildren();
    els.versionsBody.replaceChildren();
    els.sampleForm.replaceChildren();
    els.paneApproved.replaceChildren();
    els.paneSelected.replaceChildren();
    els.reviewSection.classList.add("hidden");
    els.app.classList.add("hidden");
  }

  async function connect() {
    setStatus("");
    try {
      const me = await api("/v1/me");
      state.me = me;
      const roles = Array.isArray(me.roles) && me.roles.length ? me.roles.join(", ") : "no roles";
      els.signedIn.textContent = `Signed in as ${me.name} (${roles})`;
      await loadTemplates();
      els.app.classList.remove("hidden");
    } catch (err) {
      clearApp();
      setStatus(err.message, "error");
    }
  }

  async function loadTemplates(keepSelection = false) {
    const prevName = keepSelection ? state.currentName : "";
    const data = await api("/v1/templates");
    state.templates = Array.isArray(data.templates) ? data.templates : [];
    els.templateSelect.replaceChildren();

    if (!state.templates.length) {
      const opt = document.createElement("option");
      opt.value = "";
      opt.textContent = "No templates available";
      els.templateSelect.appendChild(opt);
      els.versionsWrap.classList.add("hidden");
      els.fixedNote.classList.add("hidden");
      return;
    }

    for (const tpl of state.templates) {
      const opt = document.createElement("option");
      opt.value = tpl.name;
      const hasDrafts = Array.isArray(tpl.drafts) && tpl.drafts.length > 0;
      opt.textContent = hasDrafts ? `${tpl.name} - draft waiting` : tpl.name;
      els.templateSelect.appendChild(opt);
    }

    const target = state.templates.some((t) => t.name === prevName) ? prevName : state.templates[0].name;
    els.templateSelect.value = target;
    await loadTemplateDetails(target);
  }

  async function loadTemplateDetails(name) {
    state.currentName = name;
    state.isFixed = false;
    state.approvedVersion = null;
    state.versions = [];
    state.selectedVersion = null;
    state.selectedMeta = null;
    state.fields = [];
    els.fixedNote.classList.add("hidden");
    els.versionsWrap.classList.add("hidden");
    els.reviewSection.classList.add("hidden");

    const enc = encodeURIComponent(name);
    let data;
    try {
      data = await api(`/v1/templates/${enc}`);
    } catch (err) {
      if (err.status === 404) {
        state.isFixed = true;
        els.fixedNote.classList.remove("hidden");
        const listed = state.templates.find((t) => t.name === name);
        renderSampleForm(listed && Array.isArray(listed.fields) ? listed.fields : []);
        await renderPreviews();
        return;
      }
      setStatus(err.message, "error");
      return;
    }

    state.approvedVersion = data.approved_version ?? null;
    state.versions = (Array.isArray(data.versions) ? data.versions : [])
      .slice()
      .sort((a, b) => b.version - a.version);

    const drafts = state.versions.filter((v) => v.state === "draft");
    let defaultVer = null;
    if (drafts.length) {
      defaultVer = drafts[0].version;
    } else if (state.approvedVersion != null) {
      defaultVer = state.approvedVersion;
    } else if (state.versions.length) {
      defaultVer = state.versions[0].version;
    }

    renderVersionTable(defaultVer);
    if (defaultVer != null) {
      await selectVersion(defaultVer);
    } else {
      renderSampleForm([]);
      await renderPreviews();
    }
  }

  function renderVersionTable(selectedVer) {
    els.versionsBody.replaceChildren();
    els.versionsWrap.classList.remove("hidden");

    for (const v of state.versions) {
      const tr = document.createElement("tr");
      if (v.version === selectedVer) tr.classList.add("selected");

      const tdVer = document.createElement("td");
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "ver-btn";
      btn.textContent = `v${v.version}`;
      btn.setAttribute("aria-pressed", String(v.version === selectedVer));
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        selectVersion(v.version);
      });
      tdVer.appendChild(btn);

      const tdState = document.createElement("td");
      const badge = document.createElement("span");
      badge.className = `badge ${v.state || ""}`;
      badge.textContent = v.state || "";
      tdState.appendChild(badge);

      const tdAuthor = document.createElement("td");
      tdAuthor.textContent = v.author || "";

      const tdCreated = document.createElement("td");
      tdCreated.textContent = v.created_ms ? new Date(v.created_ms).toLocaleString() : "";

      const tdNote = document.createElement("td");
      tdNote.textContent = v.note || "";

      const tdReviewer = document.createElement("td");
      tdReviewer.textContent = v.reviewer || "";

      const tdRevNote = document.createElement("td");
      tdRevNote.textContent = v.review_note || "";

      tr.append(tdVer, tdState, tdAuthor, tdCreated, tdNote, tdReviewer, tdRevNote);
      tr.addEventListener("click", () => selectVersion(v.version));
      els.versionsBody.appendChild(tr);
    }
  }

  async function selectVersion(version) {
    state.selectedVersion = version;
    state.selectedCheck = null;
    state.selectedMeta = state.versions.find((v) => v.version === version) || null;
    renderVersionTable(version);
    renderReviewBox();

    const enc = encodeURIComponent(state.currentName);
    try {
      const detail = await api(`/v1/templates/${enc}/versions/${encodeURIComponent(String(version))}`);
      if (detail.meta) state.selectedMeta = detail.meta;
      renderReviewBox();
      const fields = (detail.template && Array.isArray(detail.template.fields)) ? detail.template.fields : [];
      state.fields = fields;
      renderSampleForm(fields);
      await renderPreviews();
    } catch (err) {
      setStatus(err.message, "error");
    }
  }

  function defaultFieldValue(f) {
    if (f.default !== null && f.default !== undefined && f.default !== "") {
      return String(f.default);
    }
    const base = f.numeric ? "0123456789" : "SAMPLE";
    return typeof f.max_length === "number" && f.max_length > 0 ? base.slice(0, f.max_length) : base;
  }

  function renderSampleForm(fields) {
    els.sampleForm.replaceChildren();

    for (const f of fields) {
      const wrap = document.createElement("div");
      wrap.className = "field";
      const id = `field-${f.name}`;
      const lbl = document.createElement("label");
      lbl.htmlFor = id;
      lbl.textContent = f.required ? `${f.name} *` : f.name;

      const inp = document.createElement("input");
      inp.type = "text";
      inp.id = id;
      inp.dataset.fieldName = f.name;
      inp.value = defaultFieldValue(f);
      if (typeof f.max_length === "number" && f.max_length > 0) inp.maxLength = f.max_length;
      inp.addEventListener("input", schedulePreview);

      wrap.append(lbl, inp);
      els.sampleForm.appendChild(wrap);
    }

    const dpiWrap = document.createElement("div");
    dpiWrap.className = "field";
    const dpiLbl = document.createElement("label");
    dpiLbl.htmlFor = "dpi-select";
    dpiLbl.textContent = "DPI";
    const dpiSel = document.createElement("select");
    dpiSel.id = "dpi-select";
    for (const d of [203, 300, 600]) {
      const opt = document.createElement("option");
      opt.value = String(d);
      opt.textContent = `${d} DPI`;
      if (d === state.dpi) opt.selected = true;
      dpiSel.appendChild(opt);
    }
    dpiSel.addEventListener("change", () => {
      state.dpi = Number(dpiSel.value);
      schedulePreview();
    });
    dpiWrap.append(dpiLbl, dpiSel);
    els.sampleForm.appendChild(dpiWrap);
  }

  function collectSampleData() {
    const data = {};
    for (const inp of els.sampleForm.querySelectorAll("input[data-field-name]")) {
      data[inp.dataset.fieldName] = inp.value;
    }
    return data;
  }

  function schedulePreview() {
    clearTimeout(state.debounceTimer);
    state.debounceTimer = setTimeout(() => {
      renderPreviews();
    }, 300);
  }

  function fillPane(paneEl, blobKey, title, result, errorText, emptyText) {
    revokeBlob(blobKey);
    paneEl.replaceChildren();

    const h3 = document.createElement("h3");
    h3.textContent = title;
    paneEl.appendChild(h3);

    if (emptyText) {
      const p = document.createElement("p");
      p.className = "pane-empty";
      p.textContent = emptyText;
      paneEl.appendChild(p);
      return;
    }
    if (errorText) {
      const p = document.createElement("p");
      p.className = "pane-error";
      p.textContent = errorText;
      paneEl.appendChild(p);
      return;
    }

    const frame = document.createElement("div");
    frame.className = "svg-frame";
    const blob = new Blob([result.svg || ""], { type: "image/svg+xml" });
    const url = URL.createObjectURL(blob);
    state.blobUrls.set(blobKey, url);

    const img = document.createElement("img");
    img.src = url;
    img.alt = `${title} label preview`;
    frame.appendChild(img);
    paneEl.appendChild(frame);

    const size = document.createElement("p");
    size.className = "meta-line";
    size.textContent = `Size: ${result.width_mm} × ${result.height_mm} mm`;
    paneEl.appendChild(size);

    if (result.check) renderCheck(paneEl, result.check);

    if (Array.isArray(result.warnings) && result.warnings.length) {
      const ul = document.createElement("ul");
      ul.className = "warnings";
      for (const w of result.warnings) {
        const li = document.createElement("li");
        li.textContent = String(w);
        ul.appendChild(li);
      }
      paneEl.appendChild(ul);
    }

    const det = document.createElement("details");
    const sum = document.createElement("summary");
    sum.textContent = "Show ZPL";
    const pre = document.createElement("pre");
    pre.textContent = result.zpl || "";
    det.append(sum, pre);
    paneEl.appendChild(det);
  }

  function checkErrors(check) {
    return check && Array.isArray(check.findings)
      ? check.findings.filter((f) => f.severity === "error").length
      : 0;
  }

  // The preflight check: barcodes read back, quiet zones, edges, bar widths, GS1 data.
  function renderCheck(paneEl, check) {
    const findings = Array.isArray(check.findings) ? check.findings : [];
    const errors = checkErrors(check);
    const warnings = findings.length - errors;
    const symbols = Array.isArray(check.symbols) ? check.symbols.length : 0;
    const box = document.createElement("div");
    box.className = `check ${errors ? "fail" : warnings ? "warn" : "pass"}`;
    const head = document.createElement("p");
    const read = symbols ? `${check.symbols_read} of ${symbols} barcode(s) read back` : "no barcodes";
    if (errors) {
      head.textContent = `Label check: ${errors} error(s), ${warnings} warning(s); ${read}.`;
    } else if (warnings) {
      head.textContent = `Label check passed with ${warnings} warning(s); ${read}.`;
    } else {
      head.textContent = `Label check passed; ${read}.`;
    }
    box.appendChild(head);
    if (findings.length) {
      const ul = document.createElement("ul");
      for (const f of findings) {
        const li = document.createElement("li");
        li.textContent = `${f.severity === "error" ? "Error" : "Warning"} (${f.code}): ${f.message}`;
        ul.appendChild(li);
      }
      box.appendChild(ul);
    }
    paneEl.appendChild(box);
  }

  async function fetchPreview(version) {
    const payload = {
      template: state.currentName,
      data: collectSampleData(),
      dpi: state.dpi,
    };
    if (version !== undefined) payload.version = version;
    return api("/v1/preview", { method: "POST", body: payload });
  }

  async function renderPreviews() {
    if (!state.currentName) return;
    const seq = ++state.previewSeq;

    if (state.isFixed) {
      els.panes.classList.add("single");
      els.paneSelected.classList.add("hidden");
      revokeBlob("selected");
      try {
        const res = await fetchPreview(undefined);
        if (seq !== state.previewSeq) return;
        fillPane(els.paneApproved, "approved", "Current label", res);
      } catch (err) {
        if (seq !== state.previewSeq) return;
        fillPane(els.paneApproved, "approved", "Current label", null, err.message);
      }
      return;
    }

    const sameAsApproved =
      state.approvedVersion != null && state.selectedVersion === state.approvedVersion;

    if (sameAsApproved) {
      els.panes.classList.add("single");
      els.paneSelected.classList.add("hidden");
      revokeBlob("selected");
      const title = `Approved (v${state.approvedVersion})`;
      try {
        const res = await fetchPreview(undefined);
        if (seq !== state.previewSeq) return;
        fillPane(els.paneApproved, "approved", title, res);
      } catch (err) {
        if (seq !== state.previewSeq) return;
        fillPane(els.paneApproved, "approved", title, null, err.message);
      }
      return;
    }

    els.panes.classList.remove("single");
    els.paneSelected.classList.remove("hidden");

    const approvedTitle = state.approvedVersion != null ? `Approved (v${state.approvedVersion})` : "Approved";
    const selState = state.selectedMeta ? state.selectedMeta.state : "";
    const selTitle = `Selected (v${state.selectedVersion}${selState ? `, ${selState}` : ""})`;

    const approvedPromise = state.approvedVersion != null
      ? fetchPreview(undefined).then((r) => ({ ok: true, r }), (e) => ({ ok: false, e }))
      : Promise.resolve({ empty: true });

    const selectedPromise = state.selectedVersion != null
      ? fetchPreview(state.selectedVersion).then((r) => ({ ok: true, r }), (e) => ({ ok: false, e }))
      : Promise.resolve({ empty: true });

    const [ap, sp] = await Promise.all([approvedPromise, selectedPromise]);
    if (seq !== state.previewSeq) return;
    state.selectedCheck = sp.ok ? sp.r.check || null : null;
    updateApproveState();

    if (ap.empty) {
      fillPane(els.paneApproved, "approved", approvedTitle, null, null, "No approved version yet.");
    } else if (ap.ok) {
      fillPane(els.paneApproved, "approved", approvedTitle, ap.r);
    } else {
      fillPane(els.paneApproved, "approved", approvedTitle, null, ap.e.message);
    }

    if (sp.empty) {
      fillPane(els.paneSelected, "selected", selTitle, null, null, "No version selected.");
    } else if (sp.ok) {
      fillPane(els.paneSelected, "selected", selTitle, sp.r);
    } else {
      fillPane(els.paneSelected, "selected", selTitle, null, sp.e.message);
    }
  }

  function renderReviewBox() {
    const meta = state.selectedMeta;
    const roles = (state.me && Array.isArray(state.me.roles)) ? state.me.roles : [];
    const canApproveRole = roles.includes("admin") || roles.includes("approve");
    const isAuthor = Boolean(state.me && meta && state.me.name === meta.author);

    if (!meta || meta.state !== "draft" || (!canApproveRole && !isAuthor)) {
      els.reviewSection.classList.add("hidden");
      return;
    }

    els.reviewSection.classList.remove("hidden");
    els.reviewNote.value = "";
    els.approveBtn.textContent = `Approve version ${meta.version}`;
    els.approveBtn.disabled = isAuthor || !canApproveRole;
    els.authorWarn.classList.toggle("hidden", !isAuthor);
    els.rejectBtn.textContent = isAuthor ? "Withdraw" : "Reject";
    els.rejectBtn.disabled = false;
    els.overrideCheck.checked = false;
    updateApproveState();
  }

  // Errors from the label check hold the Approve button until the approver
  // ticks "Approve anyway" and writes why. The agent checks this again.
  function updateApproveState() {
    const meta = state.selectedMeta;
    if (!meta || meta.state !== "draft" || els.reviewSection.classList.contains("hidden")) return;
    const roles = (state.me && Array.isArray(state.me.roles)) ? state.me.roles : [];
    const canApproveRole = roles.includes("admin") || roles.includes("approve");
    const isAuthor = Boolean(state.me && state.me.name === meta.author);
    const errors = checkErrors(state.selectedCheck);
    const blocked = errors > 0 && !(els.overrideCheck.checked && els.reviewNote.value.trim());
    els.checkWarn.classList.toggle("hidden", !errors);
    els.checkWarn.textContent = errors
      ? `The label check found ${errors} error(s) with this sample data. Fix the template, or tick "Approve anyway" and say why in the note.`
      : "";
    els.overrideWrap.classList.toggle("hidden", !errors || isAuthor || !canApproveRole);
    els.approveBtn.disabled = isAuthor || !canApproveRole || blocked;
  }

  async function submitReview(action) {
    const v = state.selectedVersion;
    const name = state.currentName;
    if (v == null || !name) return;

    const withdrawing = action === "reject" && els.rejectBtn.textContent === "Withdraw";
    if (action === "approve") {
      const ok = window.confirm(`Approve version ${v} of ${name}? Jobs will print it from now on.`);
      if (!ok) return;
    }

    els.approveBtn.disabled = true;
    els.rejectBtn.disabled = true;
    setStatus("");

    try {
      const enc = encodeURIComponent(name);
      await api(`/v1/templates/${enc}/versions/${encodeURIComponent(String(v))}/${action}`, {
        method: "POST",
        body: action === "approve"
          ? {
            note: els.reviewNote.value,
            data: collectSampleData(),
            dpi: state.dpi,
            override_check: els.overrideCheck.checked,
          }
          : { note: els.reviewNote.value },
      });
      await loadTemplates(true);
      const label = action === "approve"
        ? `Version ${v} approved.`
        : (withdrawing ? `Version ${v} withdrawn.` : `Version ${v} rejected.`);
      setStatus(label, "ok");
    } catch (err) {
      setStatus(err.message, "error");
      renderReviewBox();
    }
  }

  els.authForm.addEventListener("submit", (e) => {
    e.preventDefault();
    const token = els.tokenInput.value.trim();
    if (!token) return;
    state.token = token;
    sessionStorage.setItem(TOKEN_KEY, token);
    connect();
  });

  els.forgetBtn.addEventListener("click", () => {
    sessionStorage.removeItem(TOKEN_KEY);
    state.token = "";
    els.tokenInput.value = "";
    clearApp();
    setStatus("Token cleared.");
  });

  els.templateSelect.addEventListener("change", () => {
    if (els.templateSelect.value) {
      setStatus("");
      loadTemplateDetails(els.templateSelect.value);
    }
  });

  els.approveBtn.addEventListener("click", () => submitReview("approve"));
  els.reviewNote.addEventListener("input", updateApproveState);
  els.overrideCheck.addEventListener("change", updateApproveState);
  els.rejectBtn.addEventListener("click", () => submitReview("reject"));

  const saved = sessionStorage.getItem(TOKEN_KEY);
  if (saved) {
    state.token = saved;
    els.tokenInput.value = saved;
    connect();
  }
})();
