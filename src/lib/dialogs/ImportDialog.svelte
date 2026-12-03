<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type ScanResult } from "../api";
  import { app, baseName, fmtBytes, toast } from "../state.svelte";

  let source = $state("");
  let mode = $state<"add" | "copy">("add");
  let dest = $state(localStorage.getItem("import.dest") ?? "");
  let pair = $state(localStorage.getItem("import.pair") !== "0");
  let recursive = $state(true);
  let scan = $state<ScanResult | null>(null);
  let scanning = $state(false);
  let error = $state("");

  const recentFolders = $derived.by(() => {
    const set = new Set<string>();
    if (app.source.kind === "folder") set.add(app.source.folder);
    for (const imp of app.imports) {
      if (imp.source) set.add(imp.source);
    }
    for (const p of app.photos) {
      if (p.folder) set.add(p.folder);
    }
    return [...set].slice(0, 5);
  });

  onMount(() => {
    if (!source) {
      if (app.source.kind === "folder") {
        source = app.source.folder;
        rescan();
      } else if (app.imports[0]?.source) {
        source = app.imports[0].source;
        rescan();
      }
    }
  });

  async function pickSource() {
    const d = await open({ directory: true, title: "Quellordner / Speicherkarte wählen" });
    if (d && !Array.isArray(d)) {
      source = d;
      await rescan();
    }
  }
  async function pickDest() {
    const d = await open({ directory: true, title: "Zielordner für Kopien" });
    if (d && !Array.isArray(d)) dest = d;
  }
  async function rescan() {
    if (!source) return;
    scanning = true;
    error = "";
    try {
      scan = await api.importScan(source, recursive, pair);
    } catch (e) {
      error = String(e);
      scan = null;
    } finally {
      scanning = false;
    }
  }
  async function start() {
    try {
      localStorage.setItem("import.dest", dest);
      localStorage.setItem("import.pair", pair ? "1" : "0");
      await api.importStart({ source, mode, dest: mode === "copy" ? dest : null, pairRawJpg: pair, recursive });
      app.importOpen = false;
      app.source = { kind: "last" };
      toast("Import gestartet…");
    } catch (e) {
      error = String(e);
    }
  }
  const newCount = $derived(scan ? scan.total - scan.already : 0);
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onclick={() => (app.importOpen = false)}>
  <div class="dialog" onclick={(e) => e.stopPropagation()}>
    <h2>Fotos importieren</h2>

    <div class="field">
      <span class="lab">Quelle</span>
      <div class="row">
        <input class="grow" readonly value={source} placeholder="Ordner oder Speicherkarte wählen…" />
        <button onclick={pickSource}>Durchsuchen…</button>
        {#if source}
          <button class="ghost" onclick={rescan} disabled={scanning} title="Diesen Ordner erneut prüfen">⟳ Neu prüfen</button>
        {/if}
      </div>
      {#if recentFolders.length > 0}
        <div class="recent-row">
          <span class="muted recent-label">Bisherige Ordner:</span>
          {#each recentFolders as rf}
            <button
              class="ghost pill-btn"
              class:on={source === rf}
              onclick={() => { source = rf; rescan(); }}
              title={rf}
            >
              {baseName(rf)}
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <div class="field">
      <span class="lab">Methode</span>
      <div class="row">
        <label><input type="radio" bind:group={mode} value="add" /> Hinzufügen (Dateien bleiben, wo sie sind)</label>
      </div>
      <div class="row">
        <label><input type="radio" bind:group={mode} value="copy" /> Kopieren nach Datum (JJJJ / JJJJ-MM-TT)</label>
      </div>
    </div>

    {#if mode === "copy"}
      <div class="field">
        <span class="lab">Ziel</span>
        <div class="row">
          <input class="grow" readonly value={dest} placeholder="Zielordner…" />
          <button onclick={pickDest}>Durchsuchen…</button>
        </div>
      </div>
    {/if}

    <div class="field">
      <span class="lab">Optionen</span>
      <label><input type="checkbox" bind:checked={recursive} onchange={rescan} /> Unterordner einbeziehen</label>
      <label><input type="checkbox" bind:checked={pair} onchange={rescan} /> RAW + JPEG mit gleichem Namen als ein Foto behandeln</label>
    </div>

    <div class="summary">
      {#if scanning}
        <span class="muted">Durchsuche…</span>
      {:else if scan}
        <span><b>{newCount}</b> neue Fotos</span>
        <span class="muted">{scan.raw} RAW · {scan.images} JPEG/HIF/andere{scan.pairs ? ` · ${scan.pairs} RAW+JPEG/HIF` : ""} · {fmtBytes(scan.bytes)}</span>
        {#if scan.already}<span class="muted">{scan.already} bereits in der Library (werden übersprungen)</span>{/if}
      {:else}
        <span class="muted">Unterstützt: RAF, CR2, CR3, NEF, ARW, DNG, ORF, RW2, Coolpix-RAW u. a. sowie JPEG, HIF, HEIC, PNG, TIFF</span>
      {/if}
    </div>
    {#if error}<div class="err">{error}</div>{/if}

    <div class="actions">
      <button class="ghost" onclick={() => (app.importOpen = false)}>Abbrechen</button>
      <button class="primary" disabled={!source || !newCount || (mode === "copy" && !dest)} onclick={start}>
        {newCount ? `Importieren (${newCount} neu)` : "Importieren"}
      </button>
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.55);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 80;
  }
  .dialog {
    width: 560px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 16px 18px;
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.6);
  }
  h2 {
    margin: 0 0 14px;
    font-size: 14px;
    font-weight: 600;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin-bottom: 12px;
  }
  .lab {
    color: var(--dim);
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  label {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  input[type="radio"] {
    accent-color: #bbb;
    margin: 0 4px 0 0;
  }
  .summary {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 10px;
    background: var(--bg-2);
    border-radius: 4px;
    min-height: 54px;
  }
  .err {
    color: var(--danger);
    margin-top: 8px;
  }
  .recent-row {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    margin-top: 4px;
  }
  .recent-label {
    font-size: 11px;
  }
  .pill-btn {
    padding: 1px 7px;
    font-size: 11px;
    border-radius: 12px;
    background: var(--bg-2);
    border: 1px solid var(--line);
    cursor: pointer;
  }
  .pill-btn.on,
  .pill-btn:hover {
    background: var(--sel);
    border-color: var(--hi);
    color: var(--hi);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 14px;
  }
</style>
