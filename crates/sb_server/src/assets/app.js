(() => {
  const state = {
    overview: null,
    activeNoteId: null,
    activeNoteDetail: null,
    filterFolder: null,
    filterTag: null,
    searchQuery: "",
    viewMode: "live",
    dirty: false,
    saveTimer: null,
    draftPreviewTimer: null,
    searchTimer: null,
    liveActiveBlockIdx: null,
    livePendingCaret: null,
    autocomplete: {
      open: false,
      targetEl: null,
      triggerStart: 0,
      kind: null, // "wiki" | "tag"
      items: [],
      selectedIndex: 0,
      onApply: null,
    },
    capabilities: { native_in_app_window: false },
  };

  const els = {
    shell: document.getElementById("workspace-shell"),
    toggleSidebarBtn: document.getElementById("toggle-sidebar-btn"),
    vaultStats: document.getElementById("vault-stats"),
    searchForm: document.getElementById("search-form"),
    searchInput: document.getElementById("search-input"),
    clearSearchBtn: document.getElementById("clear-search-btn"),
    newNoteBtn: document.getElementById("new-note-btn"),
    dailyNoteBtn: document.getElementById("daily-note-btn"),
    emptyDailyBtn: document.getElementById("empty-daily-btn"),
    captureBtn: document.getElementById("capture-btn"),
    templatesBtn: document.getElementById("templates-btn"),
    graphBtn: document.getElementById("graph-btn"),
    snapshotsBtn: document.getElementById("snapshots-btn"),
    emptyNewNoteBtn: document.getElementById("empty-new-note-btn"),
    newFolderBtn: document.getElementById("new-folder-btn"),
    importBtn: document.getElementById("import-btn"),
    emptyImportBtn: document.getElementById("empty-import-btn"),
    exportBtn: document.getElementById("export-btn"),
    reindexBtn: document.getElementById("reindex-btn"),
    themeBtn: document.getElementById("theme-btn"),
    activeFilterBar: document.getElementById("active-filter-bar"),
    activeFilterLabel: document.getElementById("active-filter-label"),
    clearFilterBtn: document.getElementById("clear-filter-btn"),
    allNotesBtn: document.getElementById("all-notes-btn"),
    folderTree: document.getElementById("folder-tree"),
    tagList: document.getElementById("tag-list"),
    noteList: document.getElementById("note-list"),
    notesCountBadge: document.getElementById("notes-count-badge"),
    emptyState: document.getElementById("empty-state"),
    editorContainer: document.getElementById("editor-container"),
    editorTitle: document.getElementById("editor-title"),
    pinNoteBtn: document.getElementById("pin-note-btn"),
    editorTags: document.getElementById("editor-tags"),
    editorBody: document.getElementById("editor-body"),
    liveEditorPane: document.getElementById("live-editor-pane"),
    liveBlocks: document.getElementById("live-blocks"),
    notePreview: document.getElementById("note-preview"),
    noteFolderBadge: document.getElementById("note-folder-badge"),
    moveNoteBtn: document.getElementById("move-note-btn"),
    saveNoteBtn: document.getElementById("save-note-btn"),
    deleteNoteBtn: document.getElementById("delete-note-btn"),
    saveStatus: document.getElementById("save-status"),
    panesWrapper: document.getElementById("panes-wrapper"),
    backlinksList: document.getElementById("backlinks-list"),
    backlinksCount: document.getElementById("backlinks-count"),
    outgoingList: document.getElementById("outgoing-list"),
    outgoingCount: document.getElementById("outgoing-count"),
    embedsList: document.getElementById("embeds-list"),
    embedsCount: document.getElementById("embeds-count"),
    autocompleteMenu: document.getElementById("autocomplete-menu"),
    toastRegion: document.getElementById("toast-region"),
    folderDialog: document.getElementById("folder-dialog"),
    folderForm: document.getElementById("folder-form"),
    folderPathInput: document.getElementById("folder-path-input"),
    renameFolderDialog: document.getElementById("rename-folder-dialog"),
    renameFolderForm: document.getElementById("rename-folder-form"),
    renameFolderSource: document.getElementById("rename-folder-source"),
    renameFolderTarget: document.getElementById("rename-folder-target"),
    moveDialog: document.getElementById("move-dialog"),
    moveForm: document.getElementById("move-form"),
    moveFolderSelect: document.getElementById("move-folder-select"),
    moveFolderCustom: document.getElementById("move-folder-custom"),
    captureDialog: document.getElementById("capture-dialog"),
    captureForm: document.getElementById("capture-form"),
    captureTextInput: document.getElementById("capture-text-input"),
    captureTargetSelect: document.getElementById("capture-target-select"),
    templatesDialog: document.getElementById("templates-dialog"),
    templatesForm: document.getElementById("templates-form"),
    templateSelect: document.getElementById("template-select"),
    templateNoteTitle: document.getElementById("template-note-title"),
    templateNoteFolder: document.getElementById("template-note-folder"),
    createSampleTemplateBtn: document.getElementById("create-sample-template-btn"),
    graphDialog: document.getElementById("graph-dialog"),
    graphStats: document.getElementById("graph-stats"),
    graphFilterActiveChk: document.getElementById("graph-filter-active-chk"),
    graphSvg: document.getElementById("graph-svg"),
    graphList: document.getElementById("graph-list"),
    snapshotsDialog: document.getElementById("snapshots-dialog"),
    snapshotsList: document.getElementById("snapshots-list"),
    snapshotViewerFrame: document.getElementById("snapshot-viewer-frame"),
    importDialog: document.getElementById("import-dialog"),
    importForm: document.getElementById("import-form"),
    importFileInput: document.getElementById("import-file-input"),
    importPolicySelect: document.getElementById("import-policy-select"),
    remoteDialog: document.getElementById("remote-dialog"),
    remoteDialogTitle: document.getElementById("remote-dialog-title"),
    remoteDialogUrl: document.getElementById("remote-dialog-url"),
    remoteDialogWarning: document.getElementById("remote-dialog-warning"),
    remoteDialogFrameWrap: document.getElementById("remote-dialog-frame-wrap"),
    remoteDialogSystemBtn: document.getElementById("remote-dialog-system-btn"),
    remoteDialogCloseBtn: document.getElementById("remote-dialog-close-btn"),
  };

  let remoteDialogCurrentUrl = "";

  async function api(path, options = {}) {
    const resp = await fetch(path, options);
    if (!resp.ok) {
      let msg = `HTTP ${resp.status}`;
      try {
        const errBody = await resp.json();
        if (errBody && errBody.error) msg = errBody.error;
      } catch (_) {}
      throw new Error(msg);
    }
    if (resp.status === 204) return null;
    const ct = resp.headers.get("content-type") || "";
    if (ct.includes("application/json")) return resp.json();
    return resp;
  }

  function showToast(message) {
    const div = document.createElement("div");
    div.className = "toast";
    div.textContent = message;
    els.toastRegion.appendChild(div);
    setTimeout(() => div.remove(), 3500);
  }

  function escapeHtml(str) {
    return str
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function initTheme() {
    const saved = localStorage.getItem("sb-theme");
    const prefersDark = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
    const theme = saved || (prefersDark ? "dark" : "light");
    document.documentElement.setAttribute("data-theme", theme);
  }

  function toggleTheme() {
    const current = document.documentElement.getAttribute("data-theme") || "light";
    const next = current === "dark" ? "light" : "dark";
    document.documentElement.setAttribute("data-theme", next);
    localStorage.setItem("sb-theme", next);
  }

  async function loadHealthAndOverview() {
    try {
      const health = await api("/api/health");
      state.capabilities.native_in_app_window = Boolean(health.native_in_app_window);
    } catch (_) {}
    await refreshOverview();
  }

  async function refreshOverview() {
    const overview = await api("/api/overview");
    state.overview = overview;
    els.vaultStats.textContent = `${overview.note_count} note${overview.note_count === 1 ? "" : "s"}`;
    renderFolderTree(overview.folders);
    renderTags(overview.tags);
    await refreshNoteList();
  }

  function renderFolderTree(rootNode) {
    els.folderTree.innerHTML = "";
    const renderNode = (node, depth) => {
      const row = document.createElement("div");
      row.className = "folder-row";
      if (state.filterFolder !== null && state.filterFolder === node.path) {
        row.classList.add("active");
      }
      row.style.paddingLeft = `${6 + depth * 14}px`;
      row.setAttribute("role", "treeitem");
      row.setAttribute("aria-selected", String(state.filterFolder === node.path));

      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "folder-btn";
      const labelSpan = document.createElement("span");
      labelSpan.textContent = node.path === "" ? "📁 / (Root)" : `📁 ${node.name}`;
      const countSpan = document.createElement("span");
      countSpan.className = "badge";
      countSpan.textContent = String(node.note_count);
      btn.appendChild(labelSpan);
      btn.appendChild(countSpan);
      btn.addEventListener("click", () => {
        state.filterFolder = node.path;
        renderFolderTree(state.overview.folders);
        updateFilterBar();
        refreshNoteList();
      });
      row.appendChild(btn);

      if (node.path !== "") {
        const renBtn = document.createElement("button");
        renBtn.type = "button";
        renBtn.className = "folder-del-btn";
        renBtn.title = `Rename / move folder ${node.path}`;
        renBtn.setAttribute("aria-label", `Rename or move folder ${node.path}`);
        renBtn.textContent = "✎";
        renBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          els.renameFolderSource.value = node.path;
          els.renameFolderTarget.value = node.path;
          els.renameFolderDialog.showModal();
          els.renameFolderTarget.focus();
          els.renameFolderTarget.select();
        });
        row.appendChild(renBtn);

        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "folder-del-btn";
        delBtn.title = `Delete folder ${node.path}`;
        delBtn.setAttribute("aria-label", `Delete folder ${node.path}`);
        delBtn.textContent = "✕";
        delBtn.addEventListener("click", async (e) => {
          e.stopPropagation();
          const ok = confirm(`Delete folder "${node.path}" and all notes inside it?`);
          if (!ok) return;
          try {
            await api("/api/folders", {
              method: "DELETE",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({ path: node.path, recursive: true }),
            });
            if (state.filterFolder === node.path) state.filterFolder = null;
            if (state.activeNoteDetail && state.activeNoteDetail.note.folder_path.startsWith(node.path)) {
              clearActiveEditor();
            }
            showToast(`Deleted folder ${node.path}`);
            await refreshOverview();
          } catch (err) {
            showToast(err.message);
          }
        });
        row.appendChild(delBtn);
      }

      els.folderTree.appendChild(row);
      for (const child of node.children || []) {
        renderNode(child, depth + 1);
      }
    };
    renderNode(rootNode, 0);
  }

  function renderTags(tags) {
    els.tagList.innerHTML = "";
    if (!tags || tags.length === 0) {
      const span = document.createElement("span");
      span.className = "muted small-text";
      span.textContent = "No tags yet";
      els.tagList.appendChild(span);
      return;
    }
    for (const t of tags) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "tag-chip" + (state.filterTag === t.tag ? " active" : "");
      btn.textContent = `#${t.tag} (${t.count})`;
      btn.addEventListener("click", () => {
        state.filterTag = state.filterTag === t.tag ? null : t.tag;
        renderTags(state.overview.tags);
        updateFilterBar();
        refreshNoteList();
      });
      els.tagList.appendChild(btn);
    }
  }

  function updateFilterBar() {
    const parts = [];
    if (state.filterFolder !== null) {
      parts.push(`Folder: ${state.filterFolder === "" ? "/" : state.filterFolder}`);
    }
    if (state.filterTag) {
      parts.push(`Tag: #${state.filterTag}`);
    }
    if (state.searchQuery) {
      parts.push(`Search: "${state.searchQuery}"`);
    }
    if (parts.length === 0) {
      els.activeFilterBar.classList.add("hidden");
    } else {
      els.activeFilterLabel.textContent = parts.join(" · ");
      els.activeFilterBar.classList.remove("hidden");
    }
  }

  async function refreshNoteList() {
    const params = new URLSearchParams();
    if (state.filterFolder !== null && state.filterFolder !== "") {
      params.set("folder", state.filterFolder);
    }
    if (state.filterTag) {
      params.set("tag", state.filterTag);
    }

    let items = [];
    if (state.searchQuery.trim() !== "") {
      params.set("q", state.searchQuery.trim());
      items = await api(`/api/search?${params.toString()}`);
    } else {
      let summaries = await api(`/api/notes?${params.toString()}`);
      if (state.filterFolder === "") {
        summaries = summaries.filter((n) => n.folder_path === "");
      }
      items = summaries;
    }

    els.notesCountBadge.textContent = String(items.length);
    els.noteList.innerHTML = "";
    if (items.length === 0) {
      const li = document.createElement("li");
      li.className = "muted small-text";
      li.textContent = "No matching notes.";
      els.noteList.appendChild(li);
      return;
    }

    for (const item of items) {
      const li = document.createElement("li");
      li.className = "note-item";
      li.tabIndex = 0;
      li.setAttribute("role", "option");
      li.setAttribute("aria-selected", String(item.id === state.activeNoteId));

      const title = document.createElement("div");
      title.className = "note-item-title";
      title.textContent = (item.pinned ? "📌 " : "") + item.title;
      li.appendChild(title);

      const meta = document.createElement("div");
      meta.className = "note-item-meta";
      const folderSpan = document.createElement("span");
      folderSpan.textContent = item.folder_path ? `📁 ${item.folder_path}` : "📁 /";
      meta.appendChild(folderSpan);
      if (item.tags && item.tags.length > 0) {
        const tagSpan = document.createElement("span");
        tagSpan.textContent = item.tags.slice(0, 3).map((t) => `#${t}`).join(" ");
        meta.appendChild(tagSpan);
      }
      li.appendChild(meta);

      if (item.snippet) {
        const snip = document.createElement("div");
        snip.className = "note-item-snippet";
        snip.textContent = item.snippet;
        li.appendChild(snip);
      }

      const openHandler = () => openNote(item.id);
      li.addEventListener("click", openHandler);
      li.addEventListener("keydown", (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          openHandler();
        }
      });
      els.noteList.appendChild(li);
    }
  }

  async function openNote(id) {
    if (state.dirty && state.activeNoteId && state.activeNoteId !== id) {
      await saveCurrentNote();
    }
    const detail = await api(`/api/notes/${id}`);
    state.activeNoteId = id;
    state.liveActiveBlockIdx = null;
    renderNoteDetail(detail);
    await refreshNoteList();
  }

  function updatePinButton(pinned) {
    els.pinNoteBtn.setAttribute("aria-pressed", String(Boolean(pinned)));
    els.pinNoteBtn.classList.toggle("btn-pinned", Boolean(pinned));
    els.pinNoteBtn.textContent = pinned ? "Pinned" : "Pin";
  }

  function renderNoteDetail(detail) {
    state.activeNoteDetail = detail;
    state.dirty = false;
    els.emptyState.classList.add("hidden");
    els.editorContainer.classList.remove("hidden");

    els.editorTitle.value = detail.note.title;
    els.editorTags.value = (detail.note.tags || []).join(", ");
    els.editorBody.value = detail.note.body;
    els.noteFolderBadge.textContent = detail.note.folder_path ? detail.note.folder_path : "/";
    els.saveStatus.textContent = `Saved · rev ${detail.note.revision}`;
    updatePinButton(detail.note.pinned);

    els.notePreview.innerHTML = detail.html_preview;
    wirePreviewInteractions(els.notePreview);
    renderBacklinks(detail.backlinks || []);
    renderOutgoingLinks(detail.outgoing_links || []);
    renderEmbeds(detail.embeds || []);

    if (state.viewMode === "live") {
      renderLiveBlocks();
    }
  }

  function clearActiveEditor() {
    state.activeNoteId = null;
    state.activeNoteDetail = null;
    state.dirty = false;
    state.liveActiveBlockIdx = null;
    els.editorContainer.classList.add("hidden");
    els.emptyState.classList.remove("hidden");
    els.liveBlocks.innerHTML = "";
    els.backlinksList.innerHTML = "";
    els.outgoingList.innerHTML = "";
    els.embedsList.innerHTML = "";
    els.backlinksCount.textContent = "0";
    els.outgoingCount.textContent = "0";
    els.embedsCount.textContent = "0";
  }

  // =========================================================================
  // Obsidian-Style Live Preview Block / Line Hybrid Editor
  // =========================================================================

  function parseMarkdownBlocks(text) {
    const lines = text.replace(/\r\n/g, "\n").split("\n");
    const blocks = [];
    let i = 0;

    while (i < lines.length) {
      const line = lines[i];
      const trimmed = line.trimStart();

      // Multi-line fenced code block
      if (trimmed.startsWith("```") || trimmed.startsWith("~~~")) {
        const fence = trimmed.startsWith("```") ? "```" : "~~~";
        const start = i;
        i += 1;
        while (i < lines.length && !lines[i].trimStart().startsWith(fence)) {
          i += 1;
        }
        if (i < lines.length) i += 1;
        blocks.push({
          startLine: start,
          endLine: i - 1,
          kind: "code",
          rawText: lines.slice(start, i).join("\n"),
        });
        continue;
      }

      // Multi-line pipe table (header + separator row)
      if (
        trimmed.startsWith("|") &&
        i + 1 < lines.length &&
        /^\s*\|?[\s:-]+\|[\s|:-]*$/.test(lines[i + 1])
      ) {
        const start = i;
        i += 2;
        while (i < lines.length && lines[i].trimStart().startsWith("|")) {
          i += 1;
        }
        blocks.push({
          startLine: start,
          endLine: i - 1,
          kind: "table",
          rawText: lines.slice(start, i).join("\n"),
        });
        continue;
      }

      // Individual line block (gives exact Obsidian per-line cursor reveal)
      blocks.push({
        startLine: i,
        endLine: i,
        kind: "line",
        rawText: line,
      });
      i += 1;
    }

    if (blocks.length === 0) {
      blocks.push({ startLine: 0, endLine: 0, kind: "line", rawText: "" });
    }
    return { lines, blocks };
  }

  function resolveNoteIdByTarget(target) {
    const clean = target.trim().toLowerCase();
    const notes = state.overview?.notes || [];
    const byTitle = notes.find((n) => n.title.toLowerCase() === clean);
    if (byTitle) return byTitle.id;
    const byPath = notes.find(
      (n) =>
        n.relative_path.toLowerCase() === clean ||
        n.relative_path.toLowerCase() === `${clean}.md` ||
        n.slug.toLowerCase() === clean
    );
    return byPath ? byPath.id : null;
  }

  function renderInlineMarkdownHtml(raw) {
    // Protect inline code spans first so markers inside backticks stay literal
    const codeSpans = [];
    let s = raw.replace(/`([^`\n]+)`/g, (_, code) => {
      const idx = codeSpans.length;
      codeSpans.push(`<code>${escapeHtml(code)}</code>`);
      return `\u0000CODE${idx}\u0000`;
    });

    s = escapeHtml(s);

    // Explicit embeds @[label](url) / ![embed](url)
    s = s.replace(
      /@\[([^\]]*)\]\((https?:\/\/[^\s)]+)\)|!\[(embed|video|embed:[^\]]*)\]\((https?:\/\/[^\s)]+)\)/g,
      (_, l1, u1, l2, u2) => {
        const url = u1 || u2;
        const label = (l1 || l2 || url).trim() || url;
        return `<a href="${url}" class="embed-link" data-embed-url="${url}">Embedded: ${label}</a>`;
      }
    );

    // Standard Markdown links [label](url)
    s = s.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, (_, label, url) => {
      return `<a href="${url}" class="embed-link" data-embed-url="${url}">${label}</a>`;
    });

    // Wiki links [[target|alias]] or [[target]]
    s = s.replace(/\[\[([^\]|]+?)(?:\|([^\]]+?))?\]\]/g, (_, rawTarget, alias) => {
      const target = rawTarget.trim();
      const display = (alias || target).trim();
      const resolvedId = resolveNoteIdByTarget(target);
      if (resolvedId) {
        return `<a href="#note-${resolvedId}" class="wiki-link resolved" data-note-id="${resolvedId}" data-wiki-target="${target}">${display}</a>`;
      }
      return `<a href="#create-${target}" class="wiki-link unresolved" data-wiki-target="${target}" title="Note not found yet: ${target}">${display}</a>`;
    });

    // Bold, italic, strikethrough
    s = s.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
    s = s.replace(/~~([^~]+)~~/g, "<del>$1</del>");
    s = s.replace(/(^|[^*])\*([^*\n]+)\*/g, "$1<em>$2</em>");

    // Inline #tags
    s = s.replace(/(^|[\s(])#([a-zA-Z][a-zA-Z0-9_/-]{0,63})/g, '$1<span class="tag-chip">#$2</span>');

    // Restore code spans
    s = s.replace(/\u0000CODE(\d+)\u0000/g, (_, idx) => codeSpans[Number(idx)] || "");
    return s;
  }

  function renderBlockToHtml(block) {
    const raw = block.rawText;
    if (block.kind === "code") {
      const lines = raw.split("\n");
      const inner = lines.slice(1, lines[lines.length - 1].trimStart().startsWith("```") || lines[lines.length - 1].trimStart().startsWith("~~~") ? -1 : undefined);
      return `<pre><code>${escapeHtml(inner.join("\n"))}</code></pre>`;
    }

    if (block.kind === "table") {
      const rows = raw.split("\n").filter((r) => r.trim().length > 0);
      const parseCells = (row) =>
        row
          .trim()
          .replace(/^\|/, "")
          .replace(/\|$/, "")
          .split("|")
          .map((c) => c.trim());
      const header = parseCells(rows[0] || "");
      const bodyRows = rows.slice(2).map(parseCells);
      const thead = `<thead><tr>${header.map((c) => `<th>${renderInlineMarkdownHtml(c)}</th>`).join("")}</tr></thead>`;
      const tbody = `<tbody>${bodyRows
        .map((r) => `<tr>${r.map((c) => `<td>${renderInlineMarkdownHtml(c)}</td>`).join("")}</tr>`)
        .join("")}</tbody>`;
      return `<table>${thead}${tbody}</table>`;
    }

    const trimmed = raw.trim();
    if (trimmed === "") {
      return "&nbsp;";
    }
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      return "<hr />";
    }
    const headingMatch = raw.match(/^(#{1,6})\s+(.*)$/);
    if (headingMatch) {
      const level = headingMatch[1].length;
      return `<h${level}>${renderInlineMarkdownHtml(headingMatch[2])}</h${level}>`;
    }
    const quoteMatch = raw.match(/^>\s?(.*)$/);
    if (quoteMatch) {
      return `<blockquote>${renderInlineMarkdownHtml(quoteMatch[1])}</blockquote>`;
    }
    const taskMatch = raw.match(/^(\s*)[-*+]\s+\[([ xX])\]\s*(.*)$/);
    if (taskMatch) {
      const checked = taskMatch[2].toLowerCase() === "x";
      return `<div class="live-task-row ${checked ? "checked" : ""}" style="padding-left:${taskMatch[1].length * 8}px"><input type="checkbox" data-line="${block.startLine}" ${checked ? "checked" : ""} aria-label="Toggle task item" /><span>${renderInlineMarkdownHtml(taskMatch[3])}</span></div>`;
    }
    const bulletMatch = raw.match(/^(\s*)[-*+]\s+(.*)$/);
    if (bulletMatch) {
      return `<div style="padding-left:${10 + bulletMatch[1].length * 8}px">• ${renderInlineMarkdownHtml(bulletMatch[2])}</div>`;
    }
    const numMatch = raw.match(/^(\s*)(\d+\.)\s+(.*)$/);
    if (numMatch) {
      return `<div style="padding-left:${10 + numMatch[1].length * 8}px"><strong>${escapeHtml(numMatch[2])}</strong> ${renderInlineMarkdownHtml(numMatch[3])}</div>`;
    }
    return `<p>${renderInlineMarkdownHtml(raw)}</p>`;
  }

  function autoSizeTextarea(ta) {
    ta.style.height = "auto";
    ta.style.height = `${Math.max(26, ta.scrollHeight)}px`;
  }

  function replaceBlockTextInSource(block, newBlockText) {
    const lines = els.editorBody.value.replace(/\r\n/g, "\n").split("\n");
    const replacementLines = newBlockText.split("\n");
    lines.splice(block.startLine, block.endLine - block.startLine + 1, ...replacementLines);
    els.editorBody.value = lines.join("\n");
    scheduleAutosave();
  }

  function toggleTaskCheckboxAtLine(lineIdx) {
    const lines = els.editorBody.value.replace(/\r\n/g, "\n").split("\n");
    const line = lines[lineIdx];
    if (line == null) return;
    if (/\[ \]/.test(line)) {
      lines[lineIdx] = line.replace("[ ]", "[x]");
    } else if (/\[[xX]\]/.test(line)) {
      lines[lineIdx] = line.replace(/\[[xX]\]/, "[ ]");
    }
    els.editorBody.value = lines.join("\n");
    scheduleAutosave();
    renderLiveBlocks();
  }

  function renderLiveBlocks() {
    if (state.viewMode !== "live" || !state.activeNoteId) return;
    const { blocks } = parseMarkdownBlocks(els.editorBody.value);
    if (state.liveActiveBlockIdx !== null && state.liveActiveBlockIdx >= blocks.length) {
      state.liveActiveBlockIdx = blocks.length - 1;
    }

    els.liveBlocks.innerHTML = "";
    let activeTextarea = null;

    blocks.forEach((block, idx) => {
      const wrap = document.createElement("div");
      const isActive = idx === state.liveActiveBlockIdx;
      wrap.className = "live-block" + (isActive ? " is-active" : "");
      wrap.dataset.blockIdx = String(idx);

      if (isActive) {
        const ta = document.createElement("textarea");
        ta.className = "live-block-input";
        ta.rows = Math.max(1, block.rawText.split("\n").length);
        ta.value = block.rawText;
        ta.setAttribute("aria-label", `Editing Markdown line ${block.startLine + 1}`);

        ta.addEventListener("input", () => {
          autoSizeTextarea(ta);
          replaceBlockTextInSource(block, ta.value);
          // Recompute block endLine if user pasted newlines
          block.endLine = block.startLine + ta.value.split("\n").length - 1;
          handleAutocompleteInput(ta, (updatedText) => {
            replaceBlockTextInSource(block, updatedText);
            block.endLine = block.startLine + updatedText.split("\n").length - 1;
          });
        });

        ta.addEventListener("keydown", (e) => {
          if (handleAutocompleteKeydown(e)) return;

          const start = ta.selectionStart;
          const end = ta.selectionEnd;
          const val = ta.value;

          if (e.key === "ArrowUp" && start === end) {
            const beforeCaret = val.slice(0, start);
            if (!beforeCaret.includes("\n") && idx > 0) {
              e.preventDefault();
              closeAutocomplete();
              state.liveActiveBlockIdx = idx - 1;
              state.livePendingCaret = "end";
              renderLiveBlocks();
              return;
            }
          }

          if (e.key === "ArrowDown" && start === end) {
            const afterCaret = val.slice(start);
            if (!afterCaret.includes("\n") && idx + 1 < blocks.length) {
              e.preventDefault();
              closeAutocomplete();
              state.liveActiveBlockIdx = idx + 1;
              state.livePendingCaret = "start";
              renderLiveBlocks();
              return;
            }
          }

          if (e.key === "Enter" && !e.shiftKey && block.kind === "line") {
            e.preventDefault();
            closeAutocomplete();
            const before = val.slice(0, start);
            const after = val.slice(end);

            // Empty bullet/task item -> exit list cleanly instead of adding another empty marker
            const emptyListMatch = before.match(/^(\s*(?:[-*+] \[[ xX]\]|[-*+]|\d+\.)\s+)$/);
            if (emptyListMatch && after.trim() === "") {
              replaceBlockTextInSource(block, "");
              state.livePendingCaret = 0;
              renderLiveBlocks();
              return;
            }

            let nextPrefix = "";
            const taskPrefix = before.match(/^(\s*[-*+]\s+)\[[ xX]\]\s+/);
            const bulletPrefix = before.match(/^(\s*[-*+]\s+)/);
            const numPrefix = before.match(/^(\s*)(\d+)\.\s+/);
            if (taskPrefix) nextPrefix = `${taskPrefix[1]}[ ] `;
            else if (bulletPrefix) nextPrefix = bulletPrefix[1];
            else if (numPrefix) nextPrefix = `${numPrefix[1]}${Number(numPrefix[2]) + 1}. `;

            const newLines = `${before}\n${nextPrefix}${after}`;
            replaceBlockTextInSource(block, newLines);
            state.liveActiveBlockIdx = idx + 1;
            state.livePendingCaret = nextPrefix.length;
            renderLiveBlocks();
            return;
          }

          if (e.key === "Backspace" && start === 0 && end === 0 && block.kind === "line" && idx > 0) {
            const prevBlock = blocks[idx - 1];
            if (prevBlock.kind === "line") {
              e.preventDefault();
              closeAutocomplete();
              const allLines = els.editorBody.value.replace(/\r\n/g, "\n").split("\n");
              const joinCol = allLines[prevBlock.startLine].length;
              allLines[prevBlock.startLine] = allLines[prevBlock.startLine] + allLines[block.startLine];
              allLines.splice(block.startLine, 1);
              els.editorBody.value = allLines.join("\n");
              scheduleAutosave();
              state.liveActiveBlockIdx = idx - 1;
              state.livePendingCaret = joinCol;
              renderLiveBlocks();
              return;
            }
          }

          if (e.key === "Escape") {
            e.preventDefault();
            closeAutocomplete();
            state.liveActiveBlockIdx = null;
            renderLiveBlocks();
          }
        });

        ta.addEventListener("blur", () => {
          // Delay briefly so clicks on autocomplete or toolbar register first
          setTimeout(() => {
            if (state.autocomplete.open) return;
            const active = document.activeElement;
            if (active && active.classList && active.classList.contains("live-block-input")) return;
            if (state.liveActiveBlockIdx === idx) {
              state.liveActiveBlockIdx = null;
              renderLiveBlocks();
            }
          }, 120);
        });

        wrap.appendChild(ta);
        activeTextarea = ta;
      } else {
        const rendered = document.createElement("div");
        rendered.className = "live-block-rendered" + (block.rawText.trim() === "" ? " is-blank" : "");
        rendered.innerHTML = renderBlockToHtml(block);

        rendered.querySelectorAll('input[type="checkbox"]').forEach((chk) => {
          chk.addEventListener("click", (e) => {
            e.stopPropagation();
            toggleTaskCheckboxAtLine(Number(chk.getAttribute("data-line")));
          });
        });

        rendered.querySelectorAll("a.wiki-link").forEach((anchor) => {
          anchor.addEventListener("click", async (e) => {
            if (e.altKey) return;
            e.preventDefault();
            e.stopPropagation();
            const noteId = anchor.getAttribute("data-note-id");
            const target = anchor.getAttribute("data-wiki-target");
            if (noteId) {
              await openNote(noteId);
            } else if (target && confirm(`Note "${target}" does not exist yet. Create it now?`)) {
              await createNote(target, state.activeNoteDetail?.note.folder_path || "");
            }
          });
        });

        rendered.querySelectorAll("a.embed-link").forEach((anchor) => {
          anchor.addEventListener("click", (e) => {
            if (e.altKey) return;
            e.preventDefault();
            e.stopPropagation();
            const url = anchor.getAttribute("data-embed-url") || anchor.getAttribute("href");
            if (url) openInAppViewer(url);
          });
        });

        wrap.addEventListener("click", () => {
          state.liveActiveBlockIdx = idx;
          state.livePendingCaret = "end";
          renderLiveBlocks();
        });

        wrap.appendChild(rendered);
      }

      els.liveBlocks.appendChild(wrap);
    });

    if (activeTextarea) {
      autoSizeTextarea(activeTextarea);
      activeTextarea.focus();
      const len = activeTextarea.value.length;
      if (state.livePendingCaret === "start") {
        activeTextarea.setSelectionRange(0, 0);
      } else if (state.livePendingCaret === "end") {
        activeTextarea.setSelectionRange(len, len);
      } else if (typeof state.livePendingCaret === "number") {
        const pos = Math.min(len, Math.max(0, state.livePendingCaret));
        activeTextarea.setSelectionRange(pos, pos);
      }
      state.livePendingCaret = null;
    }
  }

  // Clicking empty whitespace below blocks in Live mode edits the last line (or creates one)
  els.liveEditorPane.addEventListener("click", (e) => {
    if (e.target === els.liveEditorPane || e.target === els.liveBlocks) {
      const { blocks } = parseMarkdownBlocks(els.editorBody.value);
      state.liveActiveBlockIdx = Math.max(0, blocks.length - 1);
      state.livePendingCaret = "end";
      renderLiveBlocks();
    }
  });

  // =========================================================================
  // Accessible [[Wiki Link]] & #tag Autocomplete
  // =========================================================================

  function closeAutocomplete() {
    state.autocomplete.open = false;
    state.autocomplete.items = [];
    els.autocompleteMenu.classList.add("hidden");
    els.autocompleteMenu.innerHTML = "";
  }

  function handleAutocompleteInput(textarea, onApplyCallback) {
    const caret = textarea.selectionStart;
    const before = textarea.value.slice(0, caret);

    const wikiMatch = before.match(/\[\[([^\]\n]*)$/);
    const tagMatch = !wikiMatch ? before.match(/(?:^|[\s(])#([a-zA-Z0-9_/-]*)$/) : null;

    if (wikiMatch) {
      const q = wikiMatch[1].toLowerCase();
      const notes = state.overview?.notes || [];
      const matches = notes
        .filter((n) => n.title.toLowerCase().includes(q) || n.relative_path.toLowerCase().includes(q))
        .slice(0, 8)
        .map((n) => ({ label: n.title, hint: n.folder_path || "/", insert: `[[${n.title}]]` }));
      if (matches.length === 0) {
        closeAutocomplete();
        return;
      }
      openAutocomplete(textarea, caret - wikiMatch[0].length, "wiki", matches, onApplyCallback);
      return;
    }

    if (tagMatch) {
      const q = tagMatch[1].toLowerCase();
      const tags = state.overview?.tags || [];
      const matches = tags
        .filter((t) => t.tag.toLowerCase().includes(q))
        .slice(0, 8)
        .map((t) => ({ label: `#${t.tag}`, hint: `${t.count}`, insert: `#${t.tag}` }));
      if (matches.length === 0) {
        closeAutocomplete();
        return;
      }
      const triggerLen = tagMatch[1].length + 1; // `#` + query
      openAutocomplete(textarea, caret - triggerLen, "tag", matches, onApplyCallback);
      return;
    }

    closeAutocomplete();
  }

  function openAutocomplete(textarea, triggerStart, kind, items, onApplyCallback) {
    state.autocomplete = {
      open: true,
      targetEl: textarea,
      triggerStart,
      kind,
      items,
      selectedIndex: 0,
      onApply: onApplyCallback,
    };

    const rect = textarea.getBoundingClientRect();
    els.autocompleteMenu.style.left = `${Math.min(window.innerWidth - 280, Math.max(12, rect.left + 16))}px`;
    els.autocompleteMenu.style.top = `${Math.min(window.innerHeight - 250, rect.bottom + 4)}px`;
    renderAutocompleteItems();
    els.autocompleteMenu.classList.remove("hidden");
  }

  function renderAutocompleteItems() {
    els.autocompleteMenu.innerHTML = "";
    state.autocomplete.items.forEach((item, idx) => {
      const li = document.createElement("li");
      li.className = "autocomplete-item";
      li.setAttribute("role", "option");
      li.setAttribute("aria-selected", String(idx === state.autocomplete.selectedIndex));

      const left = document.createElement("span");
      left.textContent = item.label;
      const right = document.createElement("span");
      right.className = "muted small-text";
      right.textContent = item.hint;
      li.appendChild(left);
      li.appendChild(right);

      li.addEventListener("mousedown", (e) => {
        e.preventDefault();
        applyAutocompleteItem(idx);
      });
      els.autocompleteMenu.appendChild(li);
    });
  }

  function applyAutocompleteItem(idx) {
    const ac = state.autocomplete;
    const item = ac.items[idx];
    const ta = ac.targetEl;
    if (!item || !ta) return;

    const caret = ta.selectionStart;
    const before = ta.value.slice(0, ac.triggerStart);
    const after = ta.value.slice(caret);
    const updated = `${before}${item.insert}${after}`;
    const nextCaret = before.length + item.insert.length;

    ta.value = updated;
    ta.focus();
    ta.setSelectionRange(nextCaret, nextCaret);
    if (ac.onApply) ac.onApply(updated);
    closeAutocomplete();
  }

  function handleAutocompleteKeydown(e) {
    if (!state.autocomplete.open) return false;
    const total = state.autocomplete.items.length;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      state.autocomplete.selectedIndex = (state.autocomplete.selectedIndex + 1) % total;
      renderAutocompleteItems();
      return true;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      state.autocomplete.selectedIndex = (state.autocomplete.selectedIndex - 1 + total) % total;
      renderAutocompleteItems();
      return true;
    }
    if (e.key === "Enter" || e.key === "Tab") {
      e.preventDefault();
      applyAutocompleteItem(state.autocomplete.selectedIndex);
      return true;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      closeAutocomplete();
      return true;
    }
    return false;
  }

  // =========================================================================
  // Preview Links, Backlinks, Embeds & Remote Actions
  // =========================================================================

  function wirePreviewInteractions(container) {
    container.querySelectorAll("a.wiki-link").forEach((anchor) => {
      anchor.addEventListener("click", async (e) => {
        e.preventDefault();
        const noteId = anchor.getAttribute("data-note-id");
        const target = anchor.getAttribute("data-wiki-target");
        if (noteId) {
          await openNote(noteId);
        } else if (target) {
          const create = confirm(`Note "${target}" does not exist yet. Create it now?`);
          if (create) {
            await createNote(target, state.activeNoteDetail?.note.folder_path || "");
          }
        }
      });
    });

    container.querySelectorAll("a.embed-link").forEach((anchor) => {
      anchor.addEventListener("click", (e) => {
        e.preventDefault();
        const url = anchor.getAttribute("data-embed-url") || anchor.getAttribute("href");
        if (url) openInAppViewer(url);
      });
    });
  }

  function renderBacklinks(backlinks) {
    els.backlinksCount.textContent = String(backlinks.length);
    els.backlinksList.innerHTML = "";
    if (backlinks.length === 0) {
      const li = document.createElement("li");
      li.className = "muted small-text";
      li.textContent = "No notes link here yet.";
      els.backlinksList.appendChild(li);
      return;
    }
    for (const bl of backlinks) {
      const li = document.createElement("li");
      li.className = "link-card";
      const btn = document.createElement("button");
      btn.type = "button";
      btn.textContent = bl.source_title;
      btn.addEventListener("click", () => openNote(bl.source_id));
      li.appendChild(btn);

      const pathDiv = document.createElement("div");
      pathDiv.className = "muted small-text";
      pathDiv.textContent = bl.source_path;
      li.appendChild(pathDiv);

      if (bl.snippet) {
        const snip = document.createElement("div");
        snip.className = "snippet";
        snip.textContent = bl.snippet;
        li.appendChild(snip);
      }
      els.backlinksList.appendChild(li);
    }
  }

  function renderOutgoingLinks(links) {
    els.outgoingCount.textContent = String(links.length);
    els.outgoingList.innerHTML = "";
    if (links.length === 0) {
      const li = document.createElement("li");
      li.className = "muted small-text";
      li.textContent = "Use [[Note Title]] to link notes.";
      els.outgoingList.appendChild(li);
      return;
    }
    for (const l of links) {
      const li = document.createElement("li");
      li.className = "link-card";
      const btn = document.createElement("button");
      btn.type = "button";
      if (l.resolved_note_id) {
        btn.textContent = l.resolved_title || l.raw_target;
        btn.addEventListener("click", () => openNote(l.resolved_note_id));
      } else {
        btn.textContent = `${l.raw_target} (unresolved — click to create)`;
        btn.addEventListener("click", () =>
          createNote(l.raw_target, state.activeNoteDetail?.note.folder_path || "")
        );
      }
      li.appendChild(btn);
      els.outgoingList.appendChild(li);
    }
  }

  function renderEmbeds(embeds) {
    els.embedsCount.textContent = String(embeds.length);
    els.embedsList.innerHTML = "";
    if (embeds.length === 0) {
      const div = document.createElement("div");
      div.className = "muted small-text";
      div.textContent = "Add web/video/schedule links or @[embed](https://...) in your note.";
      els.embedsList.appendChild(div);
      return;
    }

    for (const embed of embeds) {
      const card = document.createElement("div");
      card.className = "embed-card";

      const head = document.createElement("div");
      head.className = "embed-card-head";
      const title = document.createElement("div");
      title.className = "embed-title";
      title.textContent = embed.title || embed.provider;
      const badge = document.createElement("span");
      badge.className = "badge";
      badge.textContent = formatEmbedKind(embed.kind);
      head.appendChild(title);
      head.appendChild(badge);
      card.appendChild(head);

      const urlDiv = document.createElement("div");
      urlDiv.className = "embed-url";
      urlDiv.textContent = embed.url;
      card.appendChild(urlDiv);

      const previewBox = document.createElement("div");
      card.appendChild(previewBox);

      const actions = document.createElement("div");
      actions.className = "embed-actions";

      const previewBtn = document.createElement("button");
      previewBtn.type = "button";
      previewBtn.className = "btn-secondary btn-sm";
      previewBtn.textContent = "Preview";
      previewBtn.addEventListener("click", () => inspectAndRenderEmbed(embed, previewBox, title));
      actions.appendChild(previewBtn);

      const openAppBtn = document.createElement("button");
      openAppBtn.type = "button";
      openAppBtn.className = "btn-secondary btn-sm";
      openAppBtn.textContent = "Open in App";
      openAppBtn.addEventListener("click", () => openInAppViewer(embed.url, embed));
      actions.appendChild(openAppBtn);

      const sysBtn = document.createElement("button");
      sysBtn.type = "button";
      sysBtn.className = "btn-primary btn-sm";
      sysBtn.textContent = "System Browser";
      sysBtn.addEventListener("click", () => openInSystemBrowser(embed.url));
      actions.appendChild(sysBtn);

      const snapBtn = document.createElement("button");
      snapBtn.type = "button";
      snapBtn.className = "btn-ghost btn-sm";
      snapBtn.title = "Explicit opt-in: save a local HTML snapshot under .second-brain/snapshots";
      snapBtn.textContent = "Save Snapshot";
      snapBtn.addEventListener("click", () => saveSnapshot(embed.url));
      actions.appendChild(snapBtn);

      card.appendChild(actions);
      els.embedsList.appendChild(card);
    }
  }

  function formatEmbedKind(kind) {
    switch (kind) {
      case "you_tube": return "YouTube";
      case "vimeo": return "Vimeo";
      case "direct_video": return "Video";
      case "schedule_or_calendar": return "Schedule / Calendar";
      default: return "Web Page";
    }
  }

  async function inspectAndRenderEmbed(embed, container, titleEl) {
    container.innerHTML = `<div class="muted small-text">Inspecting remote page (in memory)…</div>`;
    try {
      const preview = await api("/api/remote/inspect", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ url: embed.url }),
      });

      if (preview.title && titleEl) {
        titleEl.textContent = preview.title;
      }

      container.innerHTML = "";
      if (preview.description) {
        const desc = document.createElement("p");
        desc.className = "small-text muted";
        desc.textContent = preview.description;
        container.appendChild(desc);
      }

      if (!preview.reachable) {
        const warn = document.createElement("div");
        warn.className = "warning-banner";
        warn.textContent = preview.blocked_reason || "Remote page is currently unavailable.";
        container.appendChild(warn);
        return;
      }

      if (preview.embed && preview.embed.kind === "direct_video" && preview.embed.embed_url) {
        const wrap = document.createElement("div");
        wrap.className = "embed-inline-player";
        const video = document.createElement("video");
        video.controls = true;
        video.preload = "metadata";
        video.src = preview.embed.embed_url;
        wrap.appendChild(video);
        container.appendChild(wrap);
        return;
      }

      if (preview.embeddable_in_iframe && (preview.embed?.embed_url || preview.final_url)) {
        const wrap = document.createElement("div");
        wrap.className = "embed-inline-player";
        const iframe = document.createElement("iframe");
        iframe.src = preview.embed.embed_url || preview.final_url;
        iframe.title = preview.title || embed.url;
        iframe.setAttribute("sandbox", "allow-scripts allow-same-origin allow-presentation allow-popups");
        iframe.setAttribute("referrerpolicy", "no-referrer");
        wrap.appendChild(iframe);
        container.appendChild(wrap);
      } else {
        const warn = document.createElement("div");
        warn.className = "warning-banner";
        warn.textContent = preview.blocked_reason || "Inline embedding is blocked by the remote site.";
        container.appendChild(warn);
      }
    } catch (err) {
      container.innerHTML = "";
      const warn = document.createElement("div");
      warn.className = "warning-banner";
      warn.textContent = `Preview unavailable: ${err.message}`;
      container.appendChild(warn);
    }
  }

  async function openInAppViewer(url, embed = null) {
    if (state.capabilities.native_in_app_window) {
      try {
        const res = await api("/api/remote/open-app", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ url }),
        });
        if (res.opened_in_app) {
          showToast("Opened page in in-app window");
          return;
        }
      } catch (err) {
        showToast(err.message);
      }
    }

    remoteDialogCurrentUrl = url;
    els.remoteDialogTitle.textContent = embed?.title || "In-App Remote Viewer";
    els.remoteDialogUrl.textContent = url;
    els.remoteDialogWarning.classList.add("hidden");
    els.remoteDialogFrameWrap.innerHTML = `<div class="muted" style="padding:16px">Checking page compatibility…</div>`;
    els.remoteDialog.showModal();

    try {
      const preview = await api("/api/remote/inspect", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ url }),
      });
      els.remoteDialogTitle.textContent = preview.title || embed?.title || "In-App Remote Viewer";
      els.remoteDialogFrameWrap.innerHTML = "";

      if (!preview.reachable) {
        els.remoteDialogWarning.textContent = preview.blocked_reason || "Remote page is unavailable.";
        els.remoteDialogWarning.classList.remove("hidden");
        return;
      }

      if (preview.embed?.kind === "direct_video" && preview.embed.embed_url) {
        const video = document.createElement("video");
        video.controls = true;
        video.src = preview.embed.embed_url;
        els.remoteDialogFrameWrap.appendChild(video);
        return;
      }

      if (preview.embeddable_in_iframe) {
        const iframe = document.createElement("iframe");
        iframe.src = preview.embed?.embed_url || preview.final_url;
        iframe.title = preview.title || url;
        iframe.setAttribute("sandbox", "allow-scripts allow-same-origin allow-forms allow-popups allow-presentation");
        iframe.setAttribute("referrerpolicy", "no-referrer");
        els.remoteDialogFrameWrap.appendChild(iframe);
      } else {
        els.remoteDialogWarning.textContent =
          preview.blocked_reason ||
          "This page cannot be embedded inside a browser iframe. Click 'Open in System Browser'.";
        els.remoteDialogWarning.classList.remove("hidden");
      }
    } catch (err) {
      els.remoteDialogFrameWrap.innerHTML = "";
      els.remoteDialogWarning.textContent = `Unable to open inline: ${err.message}`;
      els.remoteDialogWarning.classList.remove("hidden");
    }
  }

  async function openInSystemBrowser(url) {
    try {
      await api("/api/remote/open-external", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ url }),
      });
      showToast("Opened link in system browser");
    } catch (err) {
      showToast(err.message);
    }
  }

  async function saveSnapshot(url) {
    try {
      const res = await api("/api/remote/snapshot", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ url }),
      });
      showToast(`Saved offline snapshot: ${res.saved_path}`);
    } catch (err) {
      showToast(`Snapshot failed: ${err.message}`);
    }
  }

  // =========================================================================
  // Notes CRUD, Live Draft Render, Daily Notes, Templates, Capture, Graph
  // =========================================================================

  async function createNote(title = "Untitled Note", folderPath = null) {
    const targetFolder = folderPath !== null ? folderPath : (state.filterFolder || "");
    try {
      const detail = await api("/api/notes", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          title,
          folder_path: targetFolder,
          tags: state.filterTag ? [state.filterTag] : [],
          body: `# ${title}\n\n`,
        }),
      });
      state.activeNoteId = detail.note.id;
      state.liveActiveBlockIdx = 1;
      renderNoteDetail(detail);
      await refreshOverview();
      els.editorTitle.focus();
      els.editorTitle.select();
      showToast(`Created "${detail.note.title}"`);
    } catch (err) {
      showToast(err.message);
    }
  }

  async function openDailyNote() {
    try {
      const detail = await api("/api/daily", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({}),
      });
      state.activeNoteId = detail.note.id;
      state.liveActiveBlockIdx = null;
      renderNoteDetail(detail);
      await refreshOverview();
      showToast(`Opened Daily Note ${detail.note.title}`);
    } catch (err) {
      showToast(err.message);
    }
  }

  async function saveCurrentNote() {
    if (!state.activeNoteId) return;
    clearTimeout(state.saveTimer);
    const title = els.editorTitle.value.trim() || "Untitled Note";
    const tags = els.editorTags.value
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const body = els.editorBody.value;

    els.saveStatus.textContent = "Saving…";
    try {
      const detail = await api(`/api/notes/${state.activeNoteId}`, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ title, tags, body }),
      });
      state.dirty = false;
      state.activeNoteDetail = detail;
      els.notePreview.innerHTML = detail.html_preview;
      wirePreviewInteractions(els.notePreview);
      renderBacklinks(detail.backlinks || []);
      renderOutgoingLinks(detail.outgoing_links || []);
      renderEmbeds(detail.embeds || []);
      els.saveStatus.textContent = `Saved · rev ${detail.note.revision}`;
      await refreshOverview();
    } catch (err) {
      els.saveStatus.textContent = "Save failed";
      showToast(err.message);
    }
  }

  function scheduleDraftPreview() {
    if (state.viewMode !== "split" || !state.activeNoteId) return;
    clearTimeout(state.draftPreviewTimer);
    state.draftPreviewTimer = setTimeout(async () => {
      try {
        const folder_path = state.activeNoteDetail?.note.folder_path || "";
        const res = await api("/api/markdown/render", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ folder_path, body: els.editorBody.value }),
        });
        els.notePreview.innerHTML = res.html_preview;
        wirePreviewInteractions(els.notePreview);
      } catch (_) {}
    }, 180);
  }

  function scheduleAutosave() {
    if (!state.activeNoteId) return;
    state.dirty = true;
    els.saveStatus.textContent = "Unsaved changes…";
    scheduleDraftPreview();
    clearTimeout(state.saveTimer);
    state.saveTimer = setTimeout(() => {
      saveCurrentNote();
    }, 650);
  }

  function setViewMode(mode) {
    state.viewMode = mode;
    els.panesWrapper.className = `panes-wrapper mode-${mode}`;
    document.querySelectorAll(".view-tabs .tab-btn").forEach((btn) => {
      const active = btn.getAttribute("data-mode") === mode;
      btn.classList.toggle("active", active);
      btn.setAttribute("aria-selected", String(active));
    });
    closeAutocomplete();
    if (mode === "live") {
      renderLiveBlocks();
    } else if (mode === "split" || mode === "reading") {
      scheduleDraftPreview();
    }
  }

  function openMoveNoteDialog() {
    if (!state.activeNoteId) return;
    els.moveFolderSelect.innerHTML = "";
    const addFolderOptions = (node) => {
      const opt = document.createElement("option");
      opt.value = node.path;
      opt.textContent = node.path === "" ? "/ (Root)" : node.path;
      if (state.activeNoteDetail?.note.folder_path === node.path) {
        opt.selected = true;
      }
      els.moveFolderSelect.appendChild(opt);
      for (const child of node.children || []) {
        addFolderOptions(child);
      }
    };
    if (state.overview?.folders) {
      addFolderOptions(state.overview.folders);
    }
    els.moveFolderCustom.value = "";
    els.moveDialog.showModal();
  }

  function insertMarkdownSnippet(insertText, wrapText) {
    const activeLiveTa = document.querySelector(".live-block-input");
    const ta = state.viewMode === "live" && activeLiveTa ? activeLiveTa : els.editorBody;
    if (state.viewMode === "live" && !activeLiveTa) {
      const { blocks } = parseMarkdownBlocks(els.editorBody.value);
      state.liveActiveBlockIdx = Math.max(0, blocks.length - 1);
      state.livePendingCaret = "end";
      renderLiveBlocks();
      return;
    }

    const start = ta.selectionStart;
    const end = ta.selectionEnd;
    const val = ta.value;
    const selected = val.slice(start, end);
    const replacement = wrapText
      ? `${wrapText}${selected || "text"}${wrapText}`
      : `${insertText}${selected}`;

    ta.value = val.slice(0, start) + replacement + val.slice(end);
    ta.focus();
    ta.setSelectionRange(start + replacement.length, start + replacement.length);
    if (ta.classList.contains("live-block-input")) {
      ta.dispatchEvent(new Event("input"));
    } else {
      scheduleAutosave();
    }
  }

  async function openTemplatesDialog() {
    els.templateSelect.innerHTML = "";
    const templates = await api("/api/templates");
    if (templates.length === 0) {
      const opt = document.createElement("option");
      opt.value = "";
      opt.textContent = "No templates found in templates/";
      els.templateSelect.appendChild(opt);
    } else {
      for (const t of templates) {
        const opt = document.createElement("option");
        opt.value = t.id;
        opt.textContent = `${t.title} (${t.relative_path})`;
        els.templateSelect.appendChild(opt);
      }
    }
    els.templateNoteTitle.value = "";
    els.templateNoteFolder.value = state.filterFolder || "";
    els.templatesDialog.showModal();
  }

  async function openSnapshotsDialog() {
    els.snapshotViewerFrame.classList.add("hidden");
    els.snapshotViewerFrame.src = "about:blank";
    await refreshSnapshotsList();
    els.snapshotsDialog.showModal();
  }

  async function refreshSnapshotsList() {
    const items = await api("/api/remote/snapshots");
    els.snapshotsList.innerHTML = "";
    if (items.length === 0) {
      const p = document.createElement("p");
      p.className = "muted small-text";
      p.textContent = "No offline snapshots saved yet.";
      els.snapshotsList.appendChild(p);
      return;
    }
    for (const snap of items) {
      const row = document.createElement("div");
      row.className = "snapshot-row";

      const info = document.createElement("div");
      const name = document.createElement("div");
      name.style.fontWeight = "600";
      name.textContent = snap.filename;
      const meta = document.createElement("div");
      meta.className = "muted small-text";
      meta.textContent = `${(snap.size_bytes / 1024).toFixed(1)} KB · ${new Date(snap.created_at).toLocaleString()}`;
      info.appendChild(name);
      info.appendChild(meta);
      row.appendChild(info);

      const btns = document.createElement("div");
      btns.className = "meta-group";
      const viewBtn = document.createElement("button");
      viewBtn.type = "button";
      viewBtn.className = "btn-secondary btn-sm";
      viewBtn.textContent = "View";
      viewBtn.addEventListener("click", () => {
        els.snapshotViewerFrame.src = `/api/remote/snapshots/${encodeURIComponent(snap.filename)}`;
        els.snapshotViewerFrame.classList.remove("hidden");
      });

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "btn-danger btn-sm";
      delBtn.textContent = "Delete";
      delBtn.addEventListener("click", async () => {
        await api(`/api/remote/snapshots/${encodeURIComponent(snap.filename)}`, { method: "DELETE" });
        els.snapshotViewerFrame.classList.add("hidden");
        await refreshSnapshotsList();
        showToast("Deleted saved snapshot");
      });

      btns.appendChild(viewBtn);
      btns.appendChild(delBtn);
      row.appendChild(btns);
      els.snapshotsList.appendChild(row);
    }
  }

  async function openGraphDialog() {
    await refreshGraphView();
    els.graphDialog.showModal();
  }

  async function refreshGraphView() {
    const params = new URLSearchParams();
    if (els.graphFilterActiveChk.checked) {
      if (state.filterFolder) params.set("folder", state.filterFolder);
      if (state.filterTag) params.set("tag", state.filterTag);
    }
    const graph = await api(`/api/graph?${params.toString()}`);
    els.graphStats.textContent = `${graph.nodes.length} notes · ${graph.edges.length} connections`;

    // Build accessible adjacency list
    els.graphList.innerHTML = "";
    const byId = new Map(graph.nodes.map((n) => [n.id, n]));
    for (const node of graph.nodes) {
      const li = document.createElement("li");
      li.className = "link-card";
      const btn = document.createElement("button");
      btn.type = "button";
      btn.textContent = node.title;
      btn.addEventListener("click", async () => {
        els.graphDialog.close();
        await openNote(node.id);
      });
      li.appendChild(btn);
      const sub = document.createElement("div");
      sub.className = "muted small-text";
      sub.textContent = `${node.folder_path || "/"} · ${node.outgoing_count} out · ${node.backlink_count} in`;
      li.appendChild(sub);
      els.graphList.appendChild(li);
    }

    // Build clean radial/force-adjusted SVG graph
    const svg = els.graphSvg;
    svg.innerHTML = "";
    const width = 720;
    const height = 440;
    const cx = width / 2;
    const cy = height / 2;
    const positions = new Map();
    const count = Math.max(1, graph.nodes.length);

    graph.nodes.forEach((n, idx) => {
      const angle = (idx / count) * Math.PI * 2 - Math.PI / 2;
      const radius = count === 1 ? 0 : Math.min(175, 70 + count * 10);
      positions.set(n.id, {
        x: cx + Math.cos(angle) * radius,
        y: cy + Math.sin(angle) * radius,
      });
    });

    const ns = "http://www.w3.org/2000/svg";
    const edgeEls = [];
    for (const edge of graph.edges) {
      const p1 = positions.get(edge.source);
      const p2 = positions.get(edge.target);
      if (!p1 || !p2) continue;
      const line = document.createElementNS(ns, "line");
      line.setAttribute("x1", p1.x.toFixed(1));
      line.setAttribute("y1", p1.y.toFixed(1));
      line.setAttribute("x2", p2.x.toFixed(1));
      line.setAttribute("y2", p2.y.toFixed(1));
      line.setAttribute("class", "graph-edge");
      svg.appendChild(line);
      edgeEls.push({ edge, line });
    }

    for (const node of graph.nodes) {
      const pos = positions.get(node.id);
      if (!pos) continue;
      const g = document.createElementNS(ns, "g");
      g.setAttribute("class", "graph-node");
      g.setAttribute("tabindex", "0");
      g.setAttribute("role", "button");
      g.setAttribute("aria-label", `Open note ${node.title} (${node.backlink_count} backlinks)`);

      const circle = document.createElementNS(ns, "circle");
      circle.setAttribute("cx", pos.x.toFixed(1));
      circle.setAttribute("cy", pos.y.toFixed(1));
      circle.setAttribute("r", String(Math.min(16, 7 + node.backlink_count + node.outgoing_count)));
      g.appendChild(circle);

      const label = document.createElementNS(ns, "text");
      label.setAttribute("x", (pos.x + 12).toFixed(1));
      label.setAttribute("y", (pos.y + 4).toFixed(1));
      label.textContent = node.title.length > 22 ? node.title.slice(0, 21) + "…" : node.title;
      g.appendChild(label);

      const highlight = (active) => {
        for (const item of edgeEls) {
          const hit = item.edge.source === node.id || item.edge.target === node.id;
          item.line.classList.toggle("highlighted", active && hit);
        }
      };
      g.addEventListener("mouseenter", () => highlight(true));
      g.addEventListener("mouseleave", () => highlight(false));
      g.addEventListener("focus", () => highlight(true));
      g.addEventListener("blur", () => highlight(false));
      g.addEventListener("click", async () => {
        els.graphDialog.close();
        await openNote(node.id);
      });
      g.addEventListener("keydown", async (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          els.graphDialog.close();
          await openNote(node.id);
        }
      });
      svg.appendChild(g);
    }
    void byId;
  }

  // =========================================================================
  // Event Bindings
  // =========================================================================

  els.toggleSidebarBtn.addEventListener("click", () => {
    const collapsed = els.shell.classList.toggle("sidebar-collapsed");
    els.toggleSidebarBtn.setAttribute("aria-expanded", String(!collapsed));
  });

  els.themeBtn.addEventListener("click", toggleTheme);

  els.searchInput.addEventListener("input", () => {
    state.searchQuery = els.searchInput.value;
    els.clearSearchBtn.classList.toggle("hidden", state.searchQuery === "");
    updateFilterBar();
    clearTimeout(state.searchTimer);
    state.searchTimer = setTimeout(() => refreshNoteList(), 180);
  });

  els.searchForm.addEventListener("submit", (e) => {
    e.preventDefault();
    refreshNoteList();
  });

  els.clearSearchBtn.addEventListener("click", () => {
    els.searchInput.value = "";
    state.searchQuery = "";
    els.clearSearchBtn.classList.add("hidden");
    updateFilterBar();
    refreshNoteList();
  });

  els.clearFilterBtn.addEventListener("click", () => {
    state.filterFolder = null;
    state.filterTag = null;
    state.searchQuery = "";
    els.searchInput.value = "";
    els.clearSearchBtn.classList.add("hidden");
    updateFilterBar();
    renderFolderTree(state.overview.folders);
    renderTags(state.overview.tags);
    refreshNoteList();
  });

  els.allNotesBtn.addEventListener("click", () => {
    state.filterFolder = null;
    state.filterTag = null;
    updateFilterBar();
    renderFolderTree(state.overview.folders);
    renderTags(state.overview.tags);
    refreshNoteList();
  });

  els.newNoteBtn.addEventListener("click", () => createNote("Untitled Note"));
  els.emptyNewNoteBtn.addEventListener("click", () => createNote("Untitled Note"));
  els.dailyNoteBtn.addEventListener("click", openDailyNote);
  els.emptyDailyBtn.addEventListener("click", openDailyNote);

  els.captureBtn.addEventListener("click", () => {
    els.captureTextInput.value = "";
    els.captureDialog.showModal();
    els.captureTextInput.focus();
  });

  els.captureForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const text = els.captureTextInput.value.trim();
    if (!text) return;
    try {
      const detail = await api("/api/capture", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ text, target: els.captureTargetSelect.value }),
      });
      els.captureDialog.close();
      if (state.activeNoteId === detail.note.id) {
        renderNoteDetail(detail);
      }
      await refreshOverview();
      showToast(`Captured to ${detail.note.title}`);
    } catch (err) {
      showToast(err.message);
    }
  });

  els.templatesBtn.addEventListener("click", openTemplatesDialog);
  els.createSampleTemplateBtn.addEventListener("click", async () => {
    try {
      const detail = await api("/api/notes", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          title: "Meeting Notes",
          folder_path: "templates",
          tags: ["meeting"],
          body: "# {{title}} ({{date}})\n\n## Agenda\n- \n\n## Action Items\n- [ ] \n",
        }),
      });
      els.templatesDialog.close();
      state.activeNoteId = detail.note.id;
      renderNoteDetail(detail);
      await refreshOverview();
      showToast("Created starter template under templates/");
    } catch (err) {
      showToast(err.message);
    }
  });

  els.templatesForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const template_id = els.templateSelect.value;
    const title = els.templateNoteTitle.value.trim();
    if (!template_id || !title) {
      showToast("Select a template and enter a note title.");
      return;
    }
    try {
      const detail = await api("/api/notes/from-template", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          template_id,
          title,
          folder_path: els.templateNoteFolder.value.trim(),
        }),
      });
      els.templatesDialog.close();
      state.activeNoteId = detail.note.id;
      renderNoteDetail(detail);
      await refreshOverview();
      showToast(`Created "${detail.note.title}" from template`);
    } catch (err) {
      showToast(err.message);
    }
  });

  els.graphBtn.addEventListener("click", openGraphDialog);
  els.graphFilterActiveChk.addEventListener("change", refreshGraphView);
  els.snapshotsBtn.addEventListener("click", openSnapshotsDialog);

  els.pinNoteBtn.addEventListener("click", async () => {
    if (!state.activeNoteId || !state.activeNoteDetail) return;
    const nextPinned = !state.activeNoteDetail.note.pinned;
    try {
      const detail = await api(`/api/notes/${state.activeNoteId}`, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ pinned: nextPinned }),
      });
      state.activeNoteDetail = detail;
      updatePinButton(detail.note.pinned);
      await refreshOverview();
      showToast(nextPinned ? "Note pinned to top" : "Note unpinned");
    } catch (err) {
      showToast(err.message);
    }
  });

  els.newFolderBtn.addEventListener("click", () => {
    els.folderPathInput.value = state.filterFolder ? `${state.filterFolder}/` : "";
    els.folderDialog.showModal();
  });

  els.folderForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const path = els.folderPathInput.value.trim();
    if (!path) return;
    try {
      await api("/api/folders", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ path }),
      });
      els.folderDialog.close();
      showToast(`Created folder "${path}"`);
      await refreshOverview();
    } catch (err) {
      showToast(err.message);
    }
  });

  els.renameFolderForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const source_path = els.renameFolderSource.value.trim();
    const target_path = els.renameFolderTarget.value.trim();
    if (!source_path || !target_path) return;
    try {
      await api("/api/folders/move", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ source_path, target_path }),
      });
      els.renameFolderDialog.close();
      if (state.filterFolder === source_path) state.filterFolder = target_path;
      if (state.activeNoteId) {
        const detail = await api(`/api/notes/${state.activeNoteId}`);
        renderNoteDetail(detail);
      }
      await refreshOverview();
      showToast(`Moved folder to "${target_path}"`);
    } catch (err) {
      showToast(err.message);
    }
  });

  els.moveNoteBtn.addEventListener("click", openMoveNoteDialog);

  els.moveForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!state.activeNoteId) return;
    const custom = els.moveFolderCustom.value.trim();
    const target_folder = custom !== "" ? custom : els.moveFolderSelect.value;
    try {
      const detail = await api(`/api/notes/${state.activeNoteId}/move`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ target_folder }),
      });
      els.moveDialog.close();
      renderNoteDetail(detail);
      await refreshOverview();
      showToast(`Moved note to "${detail.note.folder_path || "/"}"`);
    } catch (err) {
      showToast(err.message);
    }
  });

  els.saveNoteBtn.addEventListener("click", saveCurrentNote);

  els.deleteNoteBtn.addEventListener("click", async () => {
    if (!state.activeNoteId) return;
    const title = els.editorTitle.value || "this note";
    if (!confirm(`Delete "${title}"?`)) return;
    try {
      await api(`/api/notes/${state.activeNoteId}`, { method: "DELETE" });
      clearActiveEditor();
      await refreshOverview();
      showToast(`Deleted "${title}"`);
    } catch (err) {
      showToast(err.message);
    }
  });

  els.editorTitle.addEventListener("input", scheduleAutosave);
  els.editorTags.addEventListener("input", scheduleAutosave);
  els.editorBody.addEventListener("input", () => {
    scheduleAutosave();
    handleAutocompleteInput(els.editorBody, () => scheduleAutosave());
  });
  els.editorBody.addEventListener("keydown", (e) => {
    handleAutocompleteKeydown(e);
  });

  document.querySelectorAll(".view-tabs .tab-btn").forEach((btn) => {
    btn.addEventListener("click", () => setViewMode(btn.getAttribute("data-mode")));
  });

  document.querySelectorAll(".fmt-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      insertMarkdownSnippet(btn.getAttribute("data-insert") || "", btn.getAttribute("data-wrap"));
    });
  });

  els.exportBtn.addEventListener("click", () => {
    window.location.href = "/api/export/zip";
  });

  els.importBtn.addEventListener("click", () => els.importDialog.showModal());
  els.emptyImportBtn.addEventListener("click", () => els.importDialog.showModal());

  els.importForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const file = els.importFileInput.files?.[0];
    if (!file) return;
    const policy = els.importPolicySelect.value;
    try {
      const buf = await file.arrayBuffer();
      const summary = await api(`/api/import/zip?policy=${encodeURIComponent(policy)}`, {
        method: "POST",
        headers: { "Content-Type": "application/zip" },
        body: buf,
      });
      els.importDialog.close();
      els.importFileInput.value = "";
      await refreshOverview();
      showToast(`Imported ${summary.imported_notes} note(s), skipped ${summary.skipped_notes}`);
    } catch (err) {
      showToast(`Import failed: ${err.message}`);
    }
  });

  els.reindexBtn.addEventListener("click", async () => {
    try {
      const res = await api("/api/reindex", { method: "POST" });
      await refreshOverview();
      showToast(`Reindexed ${res.reindexed_notes} note(s)`);
    } catch (err) {
      showToast(err.message);
    }
  });

  els.remoteDialogSystemBtn.addEventListener("click", () => {
    if (remoteDialogCurrentUrl) openInSystemBrowser(remoteDialogCurrentUrl);
  });

  els.remoteDialogCloseBtn.addEventListener("click", () => {
    els.remoteDialogFrameWrap.innerHTML = "";
    els.remoteDialog.close();
  });

  document.querySelectorAll(".modal-cancel").forEach((btn) => {
    btn.addEventListener("click", () => {
      btn.closest("dialog")?.close();
    });
  });

  // Global keyboard shortcuts
  document.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "d") {
      e.preventDefault();
      openDailyNote();
    } else if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "c") {
      e.preventDefault();
      els.captureTextInput.value = "";
      els.captureDialog.showModal();
      els.captureTextInput.focus();
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      els.searchInput.focus();
      els.searchInput.select();
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") {
      e.preventDefault();
      createNote("Untitled Note");
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      saveCurrentNote();
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "e") {
      e.preventDefault();
      const order = ["live", "source", "split", "reading"];
      const next = order[(order.indexOf(state.viewMode) + 1) % order.length];
      setViewMode(next);
    } else if (e.altKey && e.key.toLowerCase() === "m") {
      e.preventDefault();
      openMoveNoteDialog();
    }
  });

  initTheme();
  loadHealthAndOverview();
})();
