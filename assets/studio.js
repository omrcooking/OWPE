(() => {
  const send = (type, payload = {}) => {
    if (window.ipc && typeof window.ipc.postMessage === 'function') {
      window.ipc.postMessage(JSON.stringify({ type, ...payload }));
    }
  };

  let snapshot = null;
  let selectedMonitorId = null;
  let selectedWallpaperId = null;
  let activeFilter = 'all';
  let searchQuery = '';
  let previewReady = false;

  const $ = (id) => document.getElementById(id);

  const previewFrame = $('preview-frame');
  previewFrame.addEventListener('load', () => {
    previewReady = true;
    syncPreview();
  });

  function showError(msg) {
    $('error-text').textContent = msg;
    $('error-banner').hidden = false;
  }

  function clearError() {
    $('error-banner').hidden = true;
  }

  $('btn-dismiss-error').addEventListener('click', clearError);

  function selectedWallpaper() {
    if (!snapshot) return null;
    return snapshot.state.library.find((w) => w.id === selectedWallpaperId) || null;
  }

  function selectedMonitor() {
    if (!snapshot || !snapshot.monitors.length) return null;
    return snapshot.monitors.find((m) => m.id === selectedMonitorId) || snapshot.monitors[0];
  }

  function effectiveParamsFor(wp) {
    if (!wp) return { speed: 1, density: 0.6, volume: 0, fit: 'cover', palette: 'charcoal' };
    const mon = selectedMonitor();
    const key = snapshot?.state.settings.span_all_monitors ? 'span' : mon?.id;
    const assigned = key ? snapshot?.state.assignments[key] : null;
    if (assigned && assigned.wallpaper_id === wp.id) {
      return { ...wp.params, ...assigned.params };
    }
    return { ...wp.params };
  }

  function syncPreview() {
    const wp = selectedWallpaper();
    if (!wp) {
      $('preview-title').textContent = 'No wallpaper selected';
      $('preview-meta').textContent = '—';
      return;
    }
    $('preview-title').textContent = wp.title;
    $('preview-meta').textContent = wp.resolution;

    if (!previewReady || !previewFrame.contentWindow || !previewFrame.contentWindow.__OWPE_SET_STATE__) {
      return;
    }
    const params = effectiveParamsFor(wp);
    previewFrame.contentWindow.__OWPE_SET_STATE__({
      kind: wp.kind,
      source: wp.source,
      paused: false,
      fps: Math.min(30, snapshot?.state.settings.target_fps || 30),
      params
    });
  }

  // Draw crisp miniature schematic thumbnails for built-in procedural wallpapers
  function drawThumb(canvas, wp) {
    const ctx = canvas.getContext('2d');
    const w = canvas.width = 320;
    const h = canvas.height = 150;
    const palettes = {
      charcoal: { bg: '#161614', fg: '#E6E2D8', muted: '#3D3B36', accent: '#D94326' },
      paper:    { bg: '#F2EFE8', fg: '#1B1A18', muted: '#CFC9BC', accent: '#D94326' },
      slate:    { bg: '#14191F', fg: '#DCE3EA', muted: '#2A3642', accent: '#E07A3F' },
      amber:    { bg: '#12110E', fg: '#F0B44B', muted: '#332C1E', accent: '#E86A2C' },
      moss:     { bg: '#151A16', fg: '#D8E0D5', muted: '#2B362E', accent: '#C96A3B' }
    };
    const p = palettes[wp.params?.palette] || palettes.charcoal;
    ctx.fillStyle = p.bg;
    ctx.fillRect(0, 0, w, h);

    if (wp.kind !== 'shader') {
      ctx.strokeStyle = p.muted;
      ctx.lineWidth = 1;
      ctx.strokeRect(18, 18, w - 36, h - 36);
      ctx.fillStyle = p.fg;
      ctx.font = '600 12px "Cascadia Mono", Consolas, monospace';
      ctx.fillText(wp.kind.toUpperCase(), 28, h - 30);
      return;
    }

    if (wp.source === 'topo-contour') {
      for (let i = 0; i < 7; i++) {
        ctx.strokeStyle = i % 3 === 0 ? p.accent : p.fg;
        ctx.globalAlpha = i % 3 === 0 ? 0.85 : 0.35;
        ctx.lineWidth = i % 3 === 0 ? 1.5 : 1;
        ctx.beginPath();
        for (let x = 0; x <= w; x += 8) {
          const y = h * 0.5 + Math.sin(x * 0.02 + i * 0.6) * 26 + (i - 3) * 14;
          if (x === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
        }
        ctx.stroke();
      }
    } else if (wp.source === 'sun-study') {
      ctx.fillStyle = p.fg;
      ctx.globalAlpha = 0.12;
      for (let i = -3; i < 8; i++) {
        ctx.beginPath();
        ctx.moveTo(i * 44, 0);
        ctx.lineTo(i * 44 + 22, 0);
        ctx.lineTo(i * 44 - 24, h);
        ctx.lineTo(i * 44 - 46, h);
        ctx.closePath();
        ctx.fill();
      }
      ctx.globalAlpha = 0.85;
      ctx.strokeStyle = p.accent;
      ctx.beginPath();
      ctx.arc(w * 0.72, h * 0.52, 34, 0, Math.PI * 2);
      ctx.stroke();
    } else if (wp.source === 'oscilloscope') {
      ctx.strokeStyle = p.fg;
      ctx.lineWidth = 1.6;
      ctx.beginPath();
      for (let i = 0; i <= 180; i++) {
        const a = (i / 180) * Math.PI * 2;
        const x = w * 0.5 + Math.sin(a * 3 + 0.4) * 95;
        const y = h * 0.5 + Math.sin(a * 4) * 48;
        if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
      }
      ctx.stroke();
    } else if (wp.source === 'rain-glass') {
      ctx.fillStyle = p.muted;
      ctx.fillRect(0, h * 0.65, w, 1);
      for (let i = 0; i < 28; i++) {
        const x = (i * 37) % w;
        const y = 20 + ((i * 53) % (h - 30));
        ctx.strokeStyle = p.fg;
        ctx.globalAlpha = 0.35;
        ctx.beginPath();
        ctx.moveTo(x, y);
        ctx.lineTo(x, y - 24);
        ctx.stroke();
        ctx.fillStyle = i % 5 === 0 ? p.accent : p.fg;
        ctx.globalAlpha = 0.75;
        ctx.beginPath();
        ctx.arc(x, y, 2.2, 0, Math.PI * 2);
        ctx.fill();
      }
    } else if (wp.source === 'orrery') {
      const cx = w * 0.5, cy = h * 0.5;
      ctx.fillStyle = p.accent;
      ctx.beginPath();
      ctx.arc(cx, cy, 4, 0, Math.PI * 2);
      ctx.fill();
      for (let r = 16; r <= 56; r += 13) {
        ctx.strokeStyle = p.muted;
        ctx.beginPath();
        ctx.arc(cx, cy, r, 0, Math.PI * 2);
        ctx.stroke();
        const a = r * 0.14;
        ctx.fillStyle = p.fg;
        ctx.beginPath();
        ctx.arc(cx + Math.cos(a) * r, cy + Math.sin(a) * r, 2.6, 0, Math.PI * 2);
        ctx.fill();
      }
    } else {
      for (let y = 20; y < h; y += 22) {
        for (let x = 20; x < w; x += 22) {
          const a = Math.sin(x * 0.025) * Math.cos(y * 0.03) * Math.PI;
          ctx.strokeStyle = Math.abs(Math.sin(a)) > 0.88 ? p.accent : p.fg;
          ctx.globalAlpha = 0.65;
          ctx.beginPath();
          ctx.moveTo(x - Math.cos(a) * 7, y - Math.sin(a) * 7);
          ctx.lineTo(x + Math.cos(a) * 7, y + Math.sin(a) * 7);
          ctx.stroke();
        }
      }
    }
    ctx.globalAlpha = 1;
  }

  function renderMonitors() {
    const container = $('monitor-diagram');
    container.innerHTML = '';
    const monitors = snapshot.monitors;
    const vb = snapshot.virtual_bounds;
    const span = snapshot.state.settings.span_all_monitors;

    $('monitor-summary').textContent = span
      ? `SPAN · ${vb.width}×${vb.height} (${monitors.length} display${monitors.length === 1 ? '' : 's'})`
      : `${monitors.length} display${monitors.length === 1 ? '' : 's'} · ${vb.width}×${vb.height}`;

    const pad = 6;
    const boxW = container.clientWidth || 320;
    const boxH = container.clientHeight || 132;
    const scale = Math.min((boxW - pad * 2) / vb.width, (boxH - pad * 2) / vb.height);
    const totalW = vb.width * scale;
    const totalH = vb.height * scale;
    const offsetX = (boxW - totalW) * 0.5;
    const offsetY = (boxH - totalH) * 0.5;

    monitors.forEach((m) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      const assignKey = span ? 'span' : m.id;
      const assigned = snapshot.state.assignments[assignKey];
      const assignedWp = assigned ? snapshot.state.library.find((w) => w.id === assigned.wallpaper_id) : null;

      btn.className = 'monitor-tile' +
        ((selectedMonitorId === m.id || span) ? ' selected' : '') +
        (assignedWp ? ' has-wp' : '');
      btn.style.left = `${offsetX + (m.x - vb.x) * scale}px`;
      btn.style.top = `${offsetY + (m.y - vb.y) * scale}px`;
      btn.style.width = `${Math.max(76, m.width * scale - 4)}px`;
      btn.style.height = `${Math.max(54, m.height * scale - 4)}px`;

      btn.innerHTML = `
        <div class="monitor-tile-head">
          <span>${m.index} · ${m.name}</span>
          ${m.primary ? '<span class="mono">PRI</span>' : ''}
        </div>
        <div class="monitor-tile-res mono">${m.width}×${m.height}</div>
        <div class="monitor-tile-active">${assignedWp ? escapeHtml(assignedWp.title) : 'Windows Default'}</div>
      `;

      btn.addEventListener('click', () => {
        selectedMonitorId = m.id;
        renderAll();
      });
      container.appendChild(btn);
    });
  }

  function renderCatalog() {
    const grid = $('catalog-grid');
    grid.innerHTML = '';

    const q = searchQuery.trim().toLowerCase();
    const filtered = snapshot.state.library.filter((item) => {
      if (activeFilter !== 'all') {
        if (activeFilter === 'web') {
          if (item.kind !== 'web' && item.kind !== 'htmlproject') return false;
        } else if (item.kind !== activeFilter) {
          return false;
        }
      }
      if (!q) return true;
      return item.title.toLowerCase().includes(q)
        || item.subtitle.toLowerCase().includes(q)
        || (item.tags || []).some((t) => t.toLowerCase().includes(q));
    });

    $('catalog-count').textContent = `${filtered.length} of ${snapshot.state.library.length}`;

    if (filtered.length === 0) {
      grid.innerHTML = `
        <div class="empty-state" style="grid-column: 1 / -1;">
          <p>No wallpapers match the current filter.</p>
          <button type="button" class="btn" id="btn-reset-filter">Reset Filter</button>
        </div>
      `;
      $('btn-reset-filter').addEventListener('click', () => {
        activeFilter = 'all';
        searchQuery = '';
        $('search-input').value = '';
        document.querySelectorAll('.filter-tab').forEach((t) => {
          t.setAttribute('aria-pressed', t.dataset.filter === 'all' ? 'true' : 'false');
        });
        renderCatalog();
      });
      return;
    }

    const activeIds = new Set(Object.values(snapshot.state.assignments).map((a) => a.wallpaper_id));

    filtered.forEach((wp) => {
      const card = document.createElement('button');
      card.type = 'button';
      card.className = 'wp-card' + (wp.id === selectedWallpaperId ? ' selected' : '');
      const isLive = activeIds.has(wp.id);

      card.innerHTML = `
        <div class="wp-thumb">
          <canvas aria-hidden="true"></canvas>
          <span class="wp-thumb-label mono">${wp.kind === 'htmlproject' ? 'HTML' : wp.kind}</span>
          ${isLive ? '<span class="wp-thumb-live mono">LIVE</span>' : ''}
        </div>
        <div class="wp-meta">
          <span class="wp-title">${escapeHtml(wp.title)}</span>
          <span class="wp-sub">${escapeHtml(wp.subtitle)}</span>
        </div>
      `;

      drawThumb(card.querySelector('canvas'), wp);

      card.addEventListener('click', () => {
        selectedWallpaperId = wp.id;
        renderCatalog();
        renderInspector();
        syncPreview();
      });

      card.addEventListener('dblclick', () => {
        selectedWallpaperId = wp.id;
        applySelected();
      });

      grid.appendChild(card);
    });
  }

  function renderInspector() {
    const wp = selectedWallpaper();
    const mon = selectedMonitor();
    const span = snapshot.state.settings.span_all_monitors;

    $('target-monitor-label').textContent = span
      ? 'ALL DISPLAYS'
      : (mon ? `DISPLAY ${mon.index} · ${mon.width}×${mon.height}` : 'NO DISPLAY');

    if (!wp) {
      $('insp-title').textContent = 'Select a Wallpaper';
      $('insp-sub').textContent = 'Choose an item from the index';
      $('btn-apply').disabled = true;
      $('btn-remove-item').hidden = true;
      return;
    }

    $('insp-title').textContent = wp.title;
    $('insp-sub').textContent = wp.kind === 'shader'
      ? `Procedural · ${wp.source}`
      : wp.source;

    $('btn-apply').disabled = false;
    $('btn-apply').textContent = span
      ? 'Apply Across All Displays'
      : `Apply to Display ${mon ? mon.index : 1}`;
    $('btn-remove-item').hidden = !!wp.builtin;

    const params = effectiveParamsFor(wp);
    const isShader = wp.kind === 'shader';
    const isVideo = wp.kind === 'video';
    const isMedia = wp.kind === 'video' || wp.kind === 'image';

    $('field-speed').hidden = !(isShader || isVideo);
    $('field-density').hidden = !isShader;
    $('field-palette').hidden = !isShader;
    $('field-volume').hidden = !isVideo;
    $('field-fit').hidden = !isMedia;

    $('param-speed').value = params.speed;
    $('val-speed').textContent = `${Number(params.speed).toFixed(2)}x`;

    $('param-density').value = params.density;
    $('val-density').textContent = `${Math.round(params.density * 100)}%`;

    $('param-volume').value = params.volume;
    $('val-volume').textContent = `${Math.round(params.volume * 100)}%`;

    $('val-palette').textContent = params.palette || 'charcoal';
    document.querySelectorAll('.swatch').forEach((b) => {
      b.setAttribute('aria-pressed', b.dataset.palette === params.palette ? 'true' : 'false');
    });

    document.querySelectorAll('[data-fit]').forEach((b) => {
      b.setAttribute('aria-pressed', b.dataset.fit === params.fit ? 'true' : 'false');
    });
  }

  function renderEngineState() {
    const s = snapshot.state.settings;
    const activeCount = Object.keys(snapshot.state.assignments).length;

    $('btn-toggle-pause').textContent = snapshot.global_paused ? 'Resume All' : 'Pause All';
    $('btn-toggle-pause').disabled = activeCount === 0;
    $('btn-stop-all').disabled = activeCount === 0;

    $('val-fps').textContent = `${s.target_fps} FPS`;
    document.querySelectorAll('[data-fps]').forEach((b) => {
      b.setAttribute('aria-pressed', Number(b.dataset.fps) === s.target_fps ? 'true' : 'false');
    });

    $('sw-autopause').setAttribute('aria-checked', String(!!s.auto_pause_fullscreen));
    $('sw-span').setAttribute('aria-checked', String(!!s.span_all_monitors));
    $('sw-tray').setAttribute('aria-checked', String(!!s.minimize_to_tray));
    $('sw-autostart').setAttribute('aria-checked', String(!!snapshot.autostart));
  }

  function renderAll() {
    if (!snapshot) return;
    renderEngineState();
    renderMonitors();
    renderCatalog();
    renderInspector();
    syncPreview();
  }

  function applySelected() {
    const wp = selectedWallpaper();
    const mon = selectedMonitor();
    if (!wp || !mon) return;
    const target = snapshot.state.settings.span_all_monitors ? 'span' : mon.id;
    send('apply_wallpaper', {
      target,
      wallpaper_id: wp.id,
      params: effectiveParamsFor(wp)
    });
  }

  function pushParamPatch(patch) {
    const wp = selectedWallpaper();
    if (!wp) return;
    wp.params = { ...wp.params, ...patch };
    const mon = selectedMonitor();
    const target = snapshot.state.settings.span_all_monitors ? 'span' : mon?.id;
    if (target && snapshot.state.assignments[target]?.wallpaper_id === wp.id) {
      snapshot.state.assignments[target].params = {
        ...snapshot.state.assignments[target].params,
        ...patch
      };
    }
    syncPreview();
    send('update_params', {
      wallpaper_id: wp.id,
      target: target || '',
      params: effectiveParamsFor(wp)
    });
  }

  function escapeHtml(s) {
    return String(s).replace(/[&<>"']/g, (c) => ({
      '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'
    }[c]));
  }

  // Custom Title Bar window controls & drag
  document.querySelectorAll('.drag-region').forEach((el) => {
    el.addEventListener('mousedown', (e) => {
      if (e.button === 0 && e.detail === 1) {
        send('window_drag');
      }
    });
    el.addEventListener('dblclick', () => send('window_toggle_maximize'));
  });
  $('btn-win-min').addEventListener('click', () => send('window_minimize'));
  $('btn-win-max').addEventListener('click', () => send('window_toggle_maximize'));
  $('btn-win-close').addEventListener('click', () => send('window_close'));

  // Event wiring
  $('btn-apply').addEventListener('click', applySelected);
  $('btn-import-file').addEventListener('click', () => send('import_file'));
  $('btn-stop-all').addEventListener('click', () => send('stop_all'));
  $('btn-toggle-pause').addEventListener('click', () => send('toggle_pause_all'));

  $('btn-remove-item').addEventListener('click', () => {
    const wp = selectedWallpaper();
    if (!wp || wp.builtin) return;
    send('remove_wallpaper', { wallpaper_id: wp.id });
  });

  // URL Modal
  const urlModal = $('url-modal');
  $('btn-import-url').addEventListener('click', () => {
    urlModal.hidden = false;
    $('input-url').value = '';
    $('input-url-title').value = '';
    $('input-url').focus();
  });
  $('btn-cancel-url').addEventListener('click', () => { urlModal.hidden = true; });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !urlModal.hidden) urlModal.hidden = true;
  });
  $('url-form').addEventListener('submit', (e) => {
    e.preventDefault();
    const url = $('input-url').value.trim();
    const title = $('input-url-title').value.trim();
    if (!url) return;
    urlModal.hidden = true;
    send('import_url', { url, title });
  });

  // Filters & search
  document.querySelectorAll('.filter-tab').forEach((btn) => {
    btn.addEventListener('click', () => {
      activeFilter = btn.dataset.filter;
      document.querySelectorAll('.filter-tab').forEach((b) => {
        b.setAttribute('aria-pressed', b === btn ? 'true' : 'false');
      });
      renderCatalog();
    });
  });

  $('search-input').addEventListener('input', (e) => {
    searchQuery = e.target.value;
    renderCatalog();
  });

  // Sliders
  $('param-speed').addEventListener('input', (e) => {
    const v = parseFloat(e.target.value);
    $('val-speed').textContent = `${v.toFixed(2)}x`;
    pushParamPatch({ speed: v });
  });

  $('param-density').addEventListener('input', (e) => {
    const v = parseFloat(e.target.value);
    $('val-density').textContent = `${Math.round(v * 100)}%`;
    pushParamPatch({ density: v });
  });

  $('param-volume').addEventListener('input', (e) => {
    const v = parseFloat(e.target.value);
    $('val-volume').textContent = `${Math.round(v * 100)}%`;
    pushParamPatch({ volume: v });
  });

  document.querySelectorAll('.swatch').forEach((b) => {
    b.addEventListener('click', () => {
      const palette = b.dataset.palette;
      $('val-palette').textContent = palette;
      document.querySelectorAll('.swatch').forEach((s) => s.setAttribute('aria-pressed', s === b ? 'true' : 'false'));
      pushParamPatch({ palette });
      renderCatalog();
    });
  });

  document.querySelectorAll('[data-fit]').forEach((b) => {
    b.addEventListener('click', () => {
      const fit = b.dataset.fit;
      document.querySelectorAll('[data-fit]').forEach((s) => s.setAttribute('aria-pressed', s === b ? 'true' : 'false'));
      pushParamPatch({ fit });
    });
  });

  document.querySelectorAll('[data-fps]').forEach((b) => {
    b.addEventListener('click', () => {
      send('update_settings', { target_fps: Number(b.dataset.fps) });
    });
  });

  $('sw-autopause').addEventListener('click', () => {
    send('update_settings', { auto_pause_fullscreen: !snapshot.state.settings.auto_pause_fullscreen });
  });
  $('sw-span').addEventListener('click', () => {
    send('update_settings', { span_all_monitors: !snapshot.state.settings.span_all_monitors });
  });
  $('sw-tray').addEventListener('click', () => {
    send('update_settings', { minimize_to_tray: !snapshot.state.settings.minimize_to_tray });
  });
  $('sw-autostart').addEventListener('click', () => {
    send('set_autostart', { enabled: !snapshot.autostart });
  });

  window.addEventListener('resize', () => {
    if (snapshot) renderMonitors();
  });

  // Receive state snapshots from Rust
  window.__OWPE_SYNC__ = function(nextSnapshot) {
    snapshot = nextSnapshot;
    if (!selectedMonitorId && snapshot.monitors.length > 0) {
      selectedMonitorId = snapshot.monitors[0].id;
    }
    if (!selectedWallpaperId && snapshot.state.library.length > 0) {
      selectedWallpaperId = snapshot.state.library[0].id;
    }
    if (selectedWallpaperId && !snapshot.state.library.some((w) => w.id === selectedWallpaperId)) {
      selectedWallpaperId = snapshot.state.library[0]?.id || null;
    }
    renderAll();
  };

  window.__OWPE_ERROR__ = function(msg) {
    showError(msg);
  };

  send('init');
})();
