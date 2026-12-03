<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { open as openDialog, ask } from "@tauri-apps/plugin-dialog";
  import { api } from "./lib/api";
  import {
    app,
    visiblePhotos,
    reloadAll,
    mergePhotos,
    targetIds,
    setFlag,
    setRating,
    setLabel,
    toast,
    LABELS,
    baseName,
    rotateSelected,
  } from "./lib/state.svelte";
  import LibraryView from "./lib/library/LibraryView.svelte";
  import DevelopView from "./lib/develop/DevelopView.svelte";
  import ImportDialog from "./lib/dialogs/ImportDialog.svelte";
  import ExportDialog from "./lib/dialogs/ExportDialog.svelte";
  import MergeImportsDialog from "./lib/dialogs/MergeImportsDialog.svelte";
  import Filmstrip from "./lib/Filmstrip.svelte";
  import ContextMenu from "./lib/components/ContextMenu.svelte";
  import ModelsDialog from "./lib/dialogs/ModelsDialog.svelte";
  import { startMcp } from "./lib/mcp";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import {
    dev,
    undo,
    redo,
    copySettings,
    copySettingsOf,
    pasteSettings,
    flushThumb,
    redraw,
    commit,
    applyRetouch,
  } from "./lib/develop/dev.svelte";

  const visible = $derived(visiblePhotos());
  $effect(() => {
    (window as any).__visibleIds = visible.map((p) => p.id);
  });

  let libMenu = $state(false);
  let ready = $state(false);

  const ZOOMS = [0.8, 0.9, 1, 1.1, 1.15, 1.25, 1.35, 1.5, 1.75, 2];
  const DEFAULT_ZOOM = 1.15;
  async function setZoom(z: number, notify = true) {
    app.uiZoom = z;
    try {
      await getCurrentWebview().setZoom(z);
      localStorage.setItem("uiZoom", String(z));
    } catch (e) {
      console.warn(e);
    }
    if (notify) toast(`UI-Zoom ${Math.round(z * 100)} %`);
  }
  function stepZoom(d: number) {
    const i = ZOOMS.findIndex((z) => z >= app.uiZoom - 1e-3);
    setZoom(ZOOMS[Math.min(ZOOMS.length - 1, Math.max(0, (i < 0 ? 2 : i) + d))]);
  }

  onMount(() => {
    const unsubs: (() => void)[] = [];
    const z = Number(localStorage.getItem("uiZoom") ?? DEFAULT_ZOOM);
    if (z && z !== 1) setZoom(z, false);
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      stepZoom(e.deltaY < 0 ? 1 : -1);
    };
    window.addEventListener("wheel", onWheel, { passive: false });
    unsubs.push(() => window.removeEventListener("wheel", onWheel));
    (async () => {
      app.library = await api.appInit();
      await reloadAll();
      ready = true;
      unsubs.push(
        await listen<{ task: string; done: number; total: number }>("ai-progress", (e) => {
          if (dev.aiBusy) dev.aiBusy = { ...e.payload };
        }),
      );
      unsubs.push(
        await listen<{ library: string; ids: number[]; remaining: number }>("thumbs-ready", async (e) => {
          if (e.payload.library !== app.library.path) return;
          app.thumbsRemaining = e.payload.remaining;
          if (e.payload.ids.length) mergePhotos(await api.getPhotos(e.payload.ids));
        }),
      );
      unsubs.push(
        await listen<{ importId: number; done: number; total: number; added: number; finished: boolean; error: string | null }>(
          "import-progress",
          async (e) => {
            const p = e.payload;
            app.importProgress = p.finished ? null : { done: p.done, total: p.total };
            if (p.finished) {
              await reloadAll();
              if (app.source.kind !== "folder" && app.source.kind !== "import") {
                app.source = { kind: "last" };
              }
              app.view = "grid";
              toast(p.error ? `Import mit Fehlern: ${p.error}` : p.added > 0 ? `${p.added} neue Fotos importiert` : "Keine neuen Fotos gefunden (Ordner ist aktuell)");
            } else if (!app.imports.some((i) => i.id === p.importId)) {
              app.imports = await api.getImports();
            }
          },
        ),
      );
      unsubs.push(await startMcp());
    })();
    return () => unsubs.forEach((u) => u());
  });

  // keep a current photo
  $effect(() => {
    if (!ready) return;
    if (app.currentId == null || !visible.some((p) => p.id === app.currentId)) {
      if (visible.length && (app.currentId == null || !app.photos.some((p) => p.id === app.currentId))) {
        app.currentId = visible[0].id;
        app.selection = [visible[0].id];
      }
    }
  });

  function move(delta: number) {
    if (!visible.length) return;
    let i = visible.findIndex((p) => p.id === app.currentId);
    i = i < 0 ? 0 : Math.min(visible.length - 1, Math.max(0, i + delta));
    app.currentId = visible[i].id;
    app.selection = [visible[i].id];
  }

  function advanceIfNeeded(e: KeyboardEvent) {
    if (app.autoAdvance || e.shiftKey) move(1);
  }

  async function switchModule(m: "library" | "develop") {
    if (m === app.module) return;
    if (app.module === "develop") await flushThumb();
    app.module = m;
  }

  async function onKey(e: KeyboardEvent) {
    const t = e.target as HTMLElement;
    if (t && (t.tagName === "INPUT" || t.tagName === "SELECT" || t.tagName === "TEXTAREA")) return;
    if (app.importOpen || app.exportOpen || app.ctx || dev.modelsOpen) return;
    const k = e.key;
    const ctrl = e.ctrlKey || e.metaKey;
    const inDev = app.module === "develop";

    if (ctrl) {
      const zin = k === "+" || k === "=" || ["NumpadAdd", "Equal", "BracketRight"].includes(e.code);
      const zout = k === "-" || k === "_" || ["NumpadSubtract", "Minus", "Slash"].includes(e.code);
      const zreset = k === "0" || ["Digit0", "Numpad0"].includes(e.code);
      if (zin || zout || zreset) {
        e.preventDefault();
        if (zreset) setZoom(DEFAULT_ZOOM);
        else stepZoom(zout ? -1 : 1);
        return;
      }
    }
    if (ctrl) {
      const lk = k.toLowerCase();
      if (lk === "z" && inDev) {
        e.preventDefault();
        e.shiftKey ? redo() : undo();
      } else if (lk === "y" && inDev) {
        e.preventDefault();
        redo();
      } else if (lk === "c") {
        e.preventDefault();
        if (inDev) copySettings();
        else if (app.currentId != null) copySettingsOf(app.currentId);
      } else if (lk === "v") {
        e.preventDefault();
        if (app.clipboard) pasteSettings(inDev && dev.photoId != null ? [dev.photoId] : targetIds());
      } else if (lk === "a" && !inDev) {
        e.preventDefault();
        app.selection = visible.map((p) => p.id);
      } else if (lk === "d" && !inDev) {
        e.preventDefault();
        app.selection = app.currentId != null ? [app.currentId] : [];
      } else if (lk === "i" && e.shiftKey) {
        e.preventDefault();
        app.importOpen = true;
      } else if (lk === "e" && e.shiftKey) {
        e.preventDefault();
        app.exportOpen = true;
      }
      return;
    }

    switch (k) {
      case "ArrowRight":
        e.preventDefault();
        move(1);
        return;
      case "ArrowLeft":
        e.preventDefault();
        move(-1);
        return;
      case "ArrowDown":
        if (!inDev && app.view === "grid") {
          e.preventDefault();
          move(gridCols());
        }
        return;
      case "ArrowUp":
        if (!inDev && app.view === "grid") {
          e.preventDefault();
          move(-gridCols());
        }
        return;
      case "Home":
        move(-1e9);
        return;
      case "End":
        move(1e9);
        return;
    }

    const lk = k.toLowerCase();
    // culling keys (both modules)
    if (lk === "p") {
      await setFlag(targetIds(), 1);
      advanceIfNeeded(e);
      return;
    }
    if (lk === "x") {
      await setFlag(targetIds(), -1);
      advanceIfNeeded(e);
      return;
    }
    if (lk === "u") {
      await setFlag(targetIds(), 0);
      advanceIfNeeded(e);
      return;
    }
    if (/^[0-5]$/.test(k) && !e.altKey) {
      await setRating(targetIds(), Number(k));
      advanceIfNeeded(e);
      return;
    }
    const label = LABELS.find((l) => l.key && l.key === k);
    if (label) {
      await setLabel(targetIds(), label.id);
      return;
    }

    if (k === "[" || (!ctrl && e.code === "BracketLeft")) {
      e.preventDefault();
      await rotateSelected(false);
      return;
    }
    if (k === "]" || (!ctrl && e.code === "BracketRight")) {
      e.preventDefault();
      await rotateSelected(true);
      return;
    }

    if (lk === "g") {
      await switchModule("library");
      app.view = "grid";
    } else if (lk === "e") {
      await switchModule("library");
      app.view = "loupe";
    } else if (lk === "d" && !inDev) {
      switchModule("develop");
    } else if (k === " " && !inDev) {
      e.preventDefault();
      app.view = app.view === "grid" ? "loupe" : "grid";
    } else if (k === "Enter" && !inDev) {
      app.view = app.view === "grid" ? "loupe" : "grid";
    } else if (k === "Escape") {
      if (inDev) {
        if (dev.tool === "retouch" && dev.retouchStrokes.length) dev.retouchStrokes = [];
        else if (dev.tool === "clone" && dev.cloneSrc) { dev.cloneSrc = null; dev.cloneOffset = null; }
        else if (dev.addMode) dev.addMode = null;
        else if (dev.tool !== "none") dev.tool = "none";
        else if (dev.activeMask >= 0) dev.activeMask = -1;
      } else if (app.view === "loupe") app.view = "grid";
    } else if (k === "Tab") {
      e.preventDefault();
      const v = !(app.showLeft && app.showRight);
      app.showLeft = v;
      app.showRight = v;
    } else if (lk === "f" && !e.shiftKey) {
      app.showFilmstrip = !app.showFilmstrip;
    } else if (k === "Delete" && !inDev) {
      const ids = targetIds();
      if (!ids.length) return;
      const ok = await ask(`${ids.length} Foto(s) aus der Library entfernen?\nDie Dateien auf der Festplatte bleiben erhalten.`, {
        title: "Aus Library entfernen",
        kind: "warning",
      });
      if (ok) {
        await api.removePhotos(ids);
        await reloadAll();
      }
    } else if (inDev) {
      developKey(e, lk);
    }
  }

  function developKey(e: KeyboardEvent, lk: string) {
    if ("rmkqs".includes(lk)) dev.addMode = null;
    if (lk === "r") dev.tool = dev.tool === "crop" ? "none" : "crop";
    else if (lk === "m") dev.tool = e.shiftKey ? (dev.tool === "radial" ? "none" : "radial") : dev.tool === "linear" ? "none" : "linear";
    else if (lk === "k") dev.tool = dev.tool === "brush" ? "none" : "brush";
    else if (lk === "q") dev.tool = dev.tool === "retouch" ? "none" : "retouch";
    else if (lk === "s" && !e.ctrlKey) dev.tool = dev.tool === "clone" ? "none" : "clone";
    else if (e.key === "Enter" && dev.tool === "retouch") applyRetouch();
    else if (e.key === "Enter" && dev.tool === "crop") dev.tool = "none";
    else if (e.key === "\\" || (lk === "v" && e.shiftKey)) {
      dev.before = !dev.before;
      redraw();
    } else if (lk === "z") {
      dev.zoomK = 1;
      dev.zoom = dev.zoom === "fit" ? "100" : "fit";
    }
    else if (lk === "o") dev.showOverlay = !dev.showOverlay;
    else if (e.key === "[") dev.brush.size = Math.max(0.003, dev.brush.size / 1.15);
    else if (e.key === "]") dev.brush.size = Math.min(0.4, dev.brush.size * 1.15);
    else if (e.key === "Delete" && dev.activeMask >= 0) {
      dev.edits.masks.splice(dev.activeMask, 1);
      dev.activeMask = -1;
      dev.activeComp = -1;
      commit("Maske gelöscht");
    }
  }

  function gridCols() {
    return (window as any).__gridCols ?? 6;
  }

  async function pickLibrary(create: boolean) {
    libMenu = false;
    const dir = await openDialog({ directory: true, title: create ? "Ordner für neue Library wählen" : "Library-Ordner öffnen" });
    if (!dir || Array.isArray(dir)) return;
    if (!create && !(await api.libraryIsLibrary(dir))) {
      const ok = await ask("In diesem Ordner wurde keine Library gefunden. Hier eine neue anlegen?", { title: "Library öffnen" });
      if (!ok) return;
    }
    await openLibrary(dir);
  }

  async function openLibrary(path: string) {
    libMenu = false;
    await flushThumb();
    app.library = await api.libraryOpen(path);
    app.currentId = null;
    app.selection = [];
    app.source = { kind: "all" };
    dev.photoId = null;
    dev.info = null;
    await reloadAll();
    toast(`Library „${app.library.name}" geöffnet`);
  }
</script>

<svelte:window onkeydown={onKey} onclick={() => (libMenu = false)} />

<div class="shell">
  <header class="top">
    <div class="lib">
      <button
        class="ghost lib-btn"
        onclick={(e) => {
          e.stopPropagation();
          libMenu = !libMenu;
        }}
        title={app.library.path}
      >
        <span class="logo">◉</span>
        <span>{app.library.name || "Library"}</span>
        <span class="dim">▾</span>
      </button>
      {#if libMenu}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div class="menu" onclick={(e) => e.stopPropagation()}>
          <button class="ghost" onclick={() => pickLibrary(true)}>Neue Library…</button>
          <button class="ghost" onclick={() => pickLibrary(false)}>Library öffnen…</button>
          <button class="ghost" onclick={() => { libMenu = false; api.reveal(app.library.path + "\\library.db"); }}>
            Library-Ordner zeigen
          </button>
          {#if app.library.recent.length > 1}
            <div class="sep"></div>
            <div class="menu-label">Zuletzt verwendet</div>
            {#each app.library.recent.filter((r) => r !== app.library.path) as r}
              <button class="ghost" title={r} onclick={() => openLibrary(r)}>{baseName(r)} <span class="dim">{r}</span></button>
            {/each}
          {/if}
        </div>
      {/if}
    </div>

    <nav class="modules">
      <button class:on={app.module === "library"} onclick={() => switchModule("library")}>Bibliothek <span class="kbd">G</span></button>
      <button class:on={app.module === "develop"} onclick={() => switchModule("develop")} disabled={app.currentId == null}>
        Entwickeln <span class="kbd">D</span>
      </button>
    </nav>

    <div class="right">
      {#if app.importProgress}
        <span class="muted">Import {app.importProgress.done}/{app.importProgress.total}</span>
      {:else if app.thumbsRemaining > 0}
        <span class="muted">Vorschauen: {app.thumbsRemaining}</span>
      {/if}
      <button onclick={() => (app.importOpen = true)}>Importieren…</button>
      <button onclick={() => (app.exportOpen = true)} disabled={app.currentId == null}>Exportieren…</button>
    </div>
  </header>

  <main class="content">
    {#if app.module === "library"}
      <LibraryView {visible} />
    {:else}
      <DevelopView {visible} />
    {/if}
  </main>

  {#if app.showFilmstrip && (app.module === "develop" || app.view === "loupe")}
    <Filmstrip {visible} />
  {/if}

  {#if app.importOpen}<ImportDialog />{/if}
  {#if app.exportOpen}<ExportDialog {visible} />{/if}
  {#if app.mergeDialogOpen}<MergeImportsDialog />{/if}
  <ContextMenu />
  {#if dev.modelsOpen}<ModelsDialog />{/if}
  {#if app.toast}<div class="toast">{app.toast}</div>{/if}
</div>

<style>
  .shell {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  .top {
    height: 38px;
    flex: none;
    display: flex;
    align-items: center;
    padding: 0 8px;
    background: var(--bg);
    border-bottom: 1px solid var(--line);
    gap: 12px;
  }
  .lib {
    position: relative;
    width: 280px;
  }
  .lib-btn {
    display: flex;
    gap: 7px;
    align-items: center;
    font-weight: 600;
  }
  .logo {
    color: var(--text-2);
  }
  .menu {
    position: absolute;
    top: 30px;
    left: 0;
    z-index: 50;
    min-width: 260px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 4px;
    padding: 4px;
    display: flex;
    flex-direction: column;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
  }
  .menu button {
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 420px;
  }
  .menu .sep {
    height: 1px;
    background: var(--line);
    margin: 4px 0;
  }
  .menu-label {
    color: var(--dim);
    padding: 2px 9px;
    font-size: 11px;
  }
  .modules {
    flex: 1;
    display: flex;
    justify-content: center;
    gap: 2px;
  }
  .modules button {
    background: transparent;
    padding: 4px 14px;
  }
  .modules button.on {
    background: var(--panel-2);
  }
  .right {
    width: 280px;
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 6px;
  }
  .content {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .toast {
    position: fixed;
    bottom: 120px;
    left: 50%;
    transform: translateX(-50%);
    background: rgba(40, 40, 43, 0.96);
    border: 1px solid var(--line);
    padding: 7px 16px;
    border-radius: 4px;
    z-index: 100;
    pointer-events: none;
  }
</style>
