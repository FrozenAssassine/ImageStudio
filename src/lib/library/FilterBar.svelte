<script lang="ts">
  import type { PhotoRow } from "../api";
  import { app, LABELS, syncFolder, syncImport, openMergeDialog, rotateSelected } from "../state.svelte";

  let { visible }: { visible: PhotoRow[] } = $props();

  const flags: { id: typeof app.filter.flag; label: string; title: string }[] = [
    { id: "all", label: "Alle", title: "Alle anzeigen" },
    { id: "picked", label: "⚑", title: "Nur Picks (P)" },
    { id: "unflagged", label: "○", title: "Ohne Markierung" },
    { id: "notRejected", label: "Ohne ✕", title: "Abgelehnte ausblenden" },
    { id: "rejected", label: "✕", title: "Nur abgelehnte (X)" },
  ];
</script>

<div class="bar">
  <div class="seg">
    {#each flags as f}
      <button class:on={app.filter.flag === f.id} title={f.title} onclick={() => (app.filter.flag = f.id)}>{f.label}</button>
    {/each}
  </div>

  <div class="stars" title="Mindestbewertung">
    {#each [1, 2, 3, 4, 5] as s}
      <button class="ghost star" class:lit={app.filter.minRating >= s} onclick={() => (app.filter.minRating = app.filter.minRating === s ? 0 : s)}>★</button>
    {/each}
  </div>

  <div class="labels">
    {#each LABELS as l}
      <button
        class="dot"
        class:on={app.filter.label === l.id}
        style:background={l.color}
        title={l.name}
        aria-label={l.name}
        onclick={() => (app.filter.label = app.filter.label === l.id ? "" : l.id)}
      ></button>
    {/each}
  </div>

  <select bind:value={app.filter.type} title="Dateityp">
    <option value="all">Alle Typen</option>
    <option value="raw">Nur RAW</option>
    <option value="jpg">Nur JPEG/andere</option>
  </select>

  <input class="search" placeholder="Suchen (Name, Kamera, Film…)" bind:value={app.filter.text} />

  {#if app.source.kind === "folder"}
    {@const folder = (app.source as any).folder as string}
    <button
      class="sync-btn"
      title="Diesen Ordner auf der Festplatte neu einlesen und neue Bilder importieren"
      onclick={() => syncFolder(folder)}
    >
      <span class="sync-icon">⟳</span> Ordner neu laden
    </button>
  {:else if app.source.kind === "import"}
    {@const imp = app.imports.find(i => i.id === (app.source as any).id)}
    {#if imp}
      <button
        class="sync-btn"
        title="Diesen Quellordner auf der Festplatte neu einlesen und neue Bilder importieren"
        onclick={() => syncImport(imp.id)}
      >
        <span class="sync-icon">⟳</span> Quellordner neu laden
      </button>
      <button
        class="sync-btn"
        title="Diesen Import mit einem anderen Import zusammenführen"
        onclick={() => openMergeDialog(imp)}
      >
        <span class="sync-icon">⮀</span> Import kombinieren…
      </button>
    {/if}
  {/if}

  <span class="grow"></span>

  <span class="muted count">{visible.length} / {app.photos.length}</span>

  <select bind:value={app.sort} title="Sortierung">
    <option value="capture">Aufnahmezeit</option>
    <option value="filename">Dateiname</option>
    <option value="added">Hinzugefügt</option>
  </select>
  <button class="ghost" title="Sortierrichtung" onclick={() => (app.sortDesc = !app.sortDesc)}>{app.sortDesc ? "↓" : "↑"}</button>

  <button class="ghost" class:on={app.autoAdvance} title="Nach Markieren/Bewerten automatisch weiter (oder Shift halten)" onclick={() => (app.autoAdvance = !app.autoAdvance)}>
    Auto-weiter
  </button>

  {#if app.view === "grid"}
    <input type="range" min="90" max="360" step="10" bind:value={app.thumbSize} title="Miniaturgröße" class="size" />
  {/if}
  <div class="seg" title="Foto drehen">
    <button class="ghost" title="90° gegen den Uhrzeigersinn drehen (Taste [)" onclick={() => rotateSelected(false)}>⤾</button>
    <button class="ghost" title="90° im Uhrzeigersinn drehen (Taste ])" onclick={() => rotateSelected(true)}>⤿</button>
  </div>

  <div class="seg">
    <button class:on={app.view === "grid"} onclick={() => (app.view = "grid")} title="Raster (G)">▦</button>
    <button class:on={app.view === "loupe"} onclick={() => (app.view = "loupe")} title="Lupe (E)">▢</button>
  </div>
</div>

<style>
  .bar {
    height: 34px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 10px;
    border-bottom: 1px solid var(--line);
    background: var(--bg-2);
  }
  .seg {
    display: flex;
    gap: 1px;
  }
  .seg button {
    border-radius: 0;
    padding: 2px 8px;
    background: var(--panel);
  }
  .seg button:first-child {
    border-radius: 3px 0 0 3px;
  }
  .seg button:last-child {
    border-radius: 0 3px 3px 0;
  }
  .seg button.on {
    background: var(--sel);
  }
  .stars {
    display: flex;
  }
  .star {
    padding: 0 2px;
    color: var(--dim);
    font-size: 13px;
  }
  .star.lit {
    color: var(--text);
  }
  .labels {
    display: flex;
    gap: 4px;
  }
  .dot {
    width: 11px;
    height: 11px;
    padding: 0;
    border-radius: 50%;
    opacity: 0.45;
  }
  .dot.on,
  .dot:hover {
    opacity: 1;
    box-shadow: 0 0 0 2px var(--bg-2), 0 0 0 3px #888;
  }
  .search {
    width: 200px;
  }
  .count {
    font-variant-numeric: tabular-nums;
  }
  .size {
    width: 90px;
  }
  .sync-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 3px 9px;
    font-size: 12px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 4px;
    color: var(--text);
    cursor: pointer;
    white-space: nowrap;
    transition: background 0.1s, border-color 0.1s;
  }
  .sync-btn:hover {
    background: var(--sel);
    border-color: var(--hi);
    color: var(--hi);
  }
  .sync-icon {
    font-size: 13px;
    font-weight: bold;
  }
</style>
