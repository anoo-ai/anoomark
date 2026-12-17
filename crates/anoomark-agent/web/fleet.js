// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC
// Fleet page. First draft by Gemini 3.8 Flash (agy); reviewed by the maintainer.
"use strict";
const TOKEN_KEY = 'anoomark.token';
const REFRESH_INTERVAL_MS = 15000;

const tokenInput = document.getElementById('token-input');
const tokenForm = document.getElementById('token-form');
const forgetBtn = document.getElementById('forget-token');
const refreshBtn = document.getElementById('refresh-btn');
const summaryLine = document.getElementById('summary-line');
const updatedTime = document.getElementById('updated-time');
const liveStatus = document.getElementById('live-status');
const agentsContainer = document.getElementById('agents-container');

tokenInput.value = sessionStorage.getItem(TOKEN_KEY) || '';

tokenForm.addEventListener('submit', (e) => {
  e.preventDefault();
  sessionStorage.setItem(TOKEN_KEY, tokenInput.value.trim());
  liveStatus.textContent = 'Token saved.';
  fetchFleet();
});

forgetBtn.addEventListener('click', () => {
  sessionStorage.removeItem(TOKEN_KEY);
  tokenInput.value = '';
  liveStatus.textContent = 'Token forgotten.';
  fetchFleet();
});

refreshBtn.addEventListener('click', () => fetchFleet());

function formatRelativeTime(ms, nowMs) {
  if (!ms) return 'never';
  const diffSec = Math.max(0, Math.floor((nowMs - ms) / 1000));
  if (diffSec < 60) return `${diffSec}s ago`;
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin} min ago`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 24) return `${diffHr} hr ago`;
  const diffDays = Math.floor(diffHr / 24);
  return `${diffDays}d ago`;
}

function agentNeedsAttention(agent) {
  if (!agent.reachable) return true;
  return (agent.printers || []).some(
    (p) => p.state === 'offline' || p.state === 'error'
  );
}

function renderFleet(data) {
  const agents = Array.isArray(data.agents) ? [...data.agents] : [];
  const nowMs = data.generated_ms || Date.now();

  let totalSites = agents.length;
  let totalPrinters = 0;
  let attentionCount = 0;

  agents.forEach((a) => {
    if (!a.reachable) {
      attentionCount += 1;
    }
    (a.printers || []).forEach((p) => {
      totalPrinters += 1;
      if (a.reachable && (p.state === 'offline' || p.state === 'error')) {
        attentionCount += 1;
      }
    });
  });

  summaryLine.textContent = `${totalSites} sites, ${totalPrinters} printers: ${attentionCount} need attention`;

  agents.sort((a, b) => {
    const aAttn = agentNeedsAttention(a) ? 0 : 1;
    const bAttn = agentNeedsAttention(b) ? 0 : 1;
    if (aAttn !== bAttn) return aAttn - bAttn;
    return (a.site || '').localeCompare(b.site || '');
  });

  while (agentsContainer.firstChild) {
    agentsContainer.removeChild(agentsContainer.firstChild);
  }

  agents.forEach((agent) => {
    const card = document.createElement('article');
    card.className = 'card';

    const header = document.createElement('div');
    header.className = 'card-header';

    const info = document.createElement('div');
    const title = document.createElement('div');
    title.className = 'site-title';
    title.textContent = agent.site || 'Unknown site';
    info.appendChild(title);

    if (agent.url) {
      const url = document.createElement('div');
      url.className = 'site-url';
      url.textContent = agent.url;
      info.appendChild(url);
    }

    const metaParts = [];
    if (agent.version) metaParts.push(`v${agent.version}`);
    if (agent.role) metaParts.push(agent.role);
    if (metaParts.length > 0) {
      const meta = document.createElement('div');
      meta.className = 'site-meta';
      meta.textContent = metaParts.join(' • ');
      info.appendChild(meta);
    }

    header.appendChild(info);

    const statusBadge = document.createElement('div');
    statusBadge.className = 'big-status';

    if (!agent.reachable) {
      statusBadge.classList.add('status-unreachable');
      statusBadge.textContent = 'Unreachable';
      if (agent.error) {
        const why = document.createElement('div');
        why.className = 'site-meta';
        why.textContent = agent.error;
        info.appendChild(why);
      }
    } else if (agentNeedsAttention(agent)) {
      statusBadge.classList.add('status-attention');
      statusBadge.textContent = 'Attention';
    } else {
      statusBadge.classList.add('status-ok');
      statusBadge.textContent = 'OK';
    }

    header.appendChild(statusBadge);
    card.appendChild(header);

    const printers = agent.printers || [];
    if (printers.length === 0) {
      const empty = document.createElement('p');
      empty.className = 'no-printers';
      empty.textContent = agent.reachable
        ? 'No printers reported.'
        : 'Printers unavailable (site unreachable).';
      card.appendChild(empty);
    } else {
      const tableWrapper = document.createElement('div');
      tableWrapper.className = 'table-wrapper';

      const table = document.createElement('table');
      const thead = document.createElement('thead');
      const trHead = document.createElement('tr');

      ['Printer', 'State', 'Problems', 'Queued', 'Last printed'].forEach((h) => {
        const th = document.createElement('th');
        th.textContent = h;
        trHead.appendChild(th);
      });
      thead.appendChild(trHead);
      table.appendChild(thead);

      const tbody = document.createElement('tbody');
      printers.forEach((p) => {
        const row = document.createElement('tr');

        const tdName = document.createElement('td');
        tdName.textContent = p.name || 'Unnamed';
        row.appendChild(tdName);

        const tdState = document.createElement('td');
        const badge = document.createElement('span');
        const st = p.state || 'unknown';
        badge.className = `badge badge-${st}`;
        badge.textContent = st;
        tdState.appendChild(badge);
        row.appendChild(tdState);

        const tdProb = document.createElement('td');
        const probs = Array.isArray(p.problems) && p.problems.length > 0
          ? p.problems.join(', ')
          : '-';
        tdProb.textContent = probs;
        row.appendChild(tdProb);

        const tdQueued = document.createElement('td');
        tdQueued.textContent = typeof p.queued === 'number' ? String(p.queued) : '0';
        row.appendChild(tdQueued);

        const tdLast = document.createElement('td');
        tdLast.textContent = formatRelativeTime(p.last_success_ms, nowMs);
        row.appendChild(tdLast);

        tbody.appendChild(row);
      });

      table.appendChild(tbody);
      tableWrapper.appendChild(table);
      card.appendChild(tableWrapper);
    }

    agentsContainer.appendChild(card);
  });
}

async function fetchFleet() {
  const token = sessionStorage.getItem(TOKEN_KEY);
  const headers = {};
  if (token) {
    headers['Authorization'] = `Bearer ${token}`;
  }

  try {
    const res = await fetch('/v1/fleet', { headers });
    if (res.status === 401) {
      liveStatus.textContent = 'That token was not accepted.';
      return;
    }
    if (!res.ok) {
      let msg = `HTTP ${res.status}`;
      try {
        const errJson = await res.json();
        if (errJson && errJson.error) msg = errJson.error;
      } catch {
        /* non-json response */
      }
      liveStatus.textContent = `Error: ${msg}`;
      return;
    }
    const data = await res.json();
    liveStatus.textContent = '';
    renderFleet(data);
    const timeStr = new Date().toLocaleTimeString('en-GB');
    updatedTime.textContent = `Updated ${timeStr}`;
  } catch (err) {
    liveStatus.textContent = `Network error: ${err.message}`;
  }
}

fetchFleet();

setInterval(() => {
  if (document.visibilityState === 'visible') {
    fetchFleet();
  }
}, REFRESH_INTERVAL_MS);
